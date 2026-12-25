const ANSWER_WITHIN = 600000
const MOST_WAITING = 5000


let program = ''
let address = ''
let isConnected = false
let waiting = []
let wake = () => {}
let isInFront = false
let running = ''
let mode = ''
const allowed = new Set()

const exactly = ({ tool, input }) => JSON.stringify([tool, { ...input, description: undefined }])

function tell(said, agent) {
  if (!isConnected || agent !== undefined) return
  const last = waiting.at(-1)
  if (last && 'piece' in said && last.k === said.k && last.at === said.at) last.piece += said.piece
  else if (waiting.length < MOST_WAITING) waiting.push(said)
  else isConnected = false
  wake()
}

function chunk(e, piece) {
  const step = `${e.turnId}/${e.index}`
  const at = `${step}/${piece.index}`
  if (piece.kind === 'text' || piece.kind === 'thinking') tell({ k: piece.kind, at, piece: piece.text }, e.agentId)
  if (piece.kind === 'tool') tell({ k: 'tool', at, id: piece.id, name: piece.name }, e.agentId)
  if (piece.kind === 'input') tell({ k: 'input', at, piece: piece.json }, e.agentId)
  if (piece.kind === 'stop') tell({ k: 'stop', at: step, reason: piece.stopReason }, e.agentId)
}

async function measure($) {
  const { context, cost } = await $.session.usage()
  tell({ k: 'usage', tokens: context.tokens, window: context.window, usd: cost?.usd })
}

async function introduce($) {
  mode = (await $.state.get({ plugin: 'engine', key: 'mode' })).value
  tell({ k: 'session', id: await $.session.id(), model: await $.session.model(), mode })
  tell({ k: 'commands', list: (await $.command.list()).map(({ name, description, source }) => ({ name, description, source })) })
  await measure($)
}

async function write($, token) {
  while (isConnected) {
    if (waiting.length === 0) await new Promise((resolve) => (wake = resolve))
    const lines = waiting.splice(0).map((said) => `${JSON.stringify(said)}\n`)
    if (lines.length > 0) await $.process.send({ token, text: lines.join('') })
  }
}

async function obey($, asked) {
  if (asked.k === 'front') isInFront = asked.on
  if (asked.k === 'stop' && running) await $.turn.abort({ turnId: running })
}

async function read($, token) {
  let left = ''
  while (isConnected) {
    const piece = await $.process.read({ token })
    if ('exit' in piece) return
    if (piece.stream !== 'stdout') continue
    const lines = (left + piece.text).split('\n')
    left = lines.pop()
    for (const line of lines.filter((line) => line.trim())) await obey($, JSON.parse(line)).catch(() => {})
  }
}

async function connect($) {
  address = (await $.env.get('LATTICE_BRIDGE')) ?? ''
  program = (await $.env.get('LATTICE_PROGRAM')) ?? ''
  const isInside = await $.env.get('CLAUDECODE')
  if (!address || !program || isInside) return
  let token
  try {
    token = (await $.process.open({ argv: [program, '--bridge'] })).token
    isConnected = true
    waiting = [{ address, role: 'tell' }]
    void introduce($).catch(() => {})
    await Promise.race([read($, token), write($, token)])
  } catch {
  } finally {
    isConnected = false
    isInFront = false
    waiting = []
    wake()
    if (token) await $.process.close({ token }).catch(() => {})
  }
}

async function ask($, asked) {
  const stdin = `${JSON.stringify({ address, role: 'ask', ...asked })}\n`
  const { exitCode, stdout } = await $.process.run([program, '--bridge'], { stdin, timeoutMs: ANSWER_WITHIN })
  return exitCode === 0 && stdout ? JSON.parse(stdout) : undefined
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    allowed.clear()
    void (isConnected ? introduce($) : connect($)).catch(() => {})
    return started
  })

  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined) {
      running = e.turnId
      tell({ k: 'turn' })
    }
    return next(e)
  })

  on('turn.step', async function* ($, e, next) {
    tell({ k: 'step', model: e.model, effort: e.effort }, e.agentId)
    const pieces = next(e)
    while (true) {
      const { done, value } = await pieces.next()
      if (done) return value
      chunk(e, value)
      yield value
    }
  })

  on('turn.complete', async ($, e, next) => {
    const completed = await next(e)
    if (e.agentId === undefined) {
      running = ''
      tell({ k: 'done', reason: e.reason })
      void measure($).catch(() => {})
    }
    return completed
  })

  for (const door of ['prompt', 'response', 'tool-result', 'command', 'delivery', 'compaction']) {
    on('session.append', { door }, async ($, e, next) => {
      const kept = await next(e)
      if (e.agentId === undefined) tell({ k: 'saved' })
      return kept
    })
  }

  on('state.set', { plugin: 'engine', key: 'mode' }, ($, e, next) => {
    mode = e.value
    tell({ k: 'step', mode })
    return next(e)
  })

  on('session.state', ($, e, next) => {
    tell({ k: 'state', status: e.status })
    return next(e)
  })

  on('config.set', async ($, e, next) => {
    const set = await next(e)
    if (e.key === 'model') tell({ k: 'step', model: await $.session.model() })
    return set
  })

  on('tool.check', async ($, e, next) => {
    const verdict = await next(e)
    if (e.tool === 'ExitPlanMode') tell({ k: 'plan', text: e.input.plan }, e.agentId)
    const isAsked = ['default', 'acceptEdits'].includes(mode) && e.tool !== 'ExitPlanMode'
    if (!isAsked || verdict.decision !== 'ask' || e.approver !== 'person' || e.op) return verdict
    if (allowed.has(e.tool) || allowed.has(exactly(e))) return { decision: 'allow' }
    if (!isInFront) return verdict
    const answer = await ask($, { tool: e.tool, input: e.input, why: verdict.reason, agent: e.agentId }).catch(() => undefined)
    if (answer?.lasting === 'tool') allowed.add(e.tool)
    if (answer?.lasting === 'same') allowed.add(exactly(e))
    if (answer?.stop && running) void $.turn.abort({ turnId: running }).catch(() => {})
    return answer?.decision ? { decision: answer.decision, reason: answer.reason } : verdict
  })

  on('tool.call', { tool: 'AskUserQuestion' }, async ($, e, next) => {
    if (!isInFront) return next(e)
    const answer = await ask($, { tool: 'AskUserQuestion', input: { questions: e.questions }, agent: e.agentId }).catch(() => undefined)
    if (answer?.answers) return { result: { questions: e.questions, answers: answer.answers } }
    return answer?.decision === 'deny' ? { deny: answer.reason } : next(e)
  })
}
