const ANSWER_WITHIN = 600000

let waiting = []
let wake = () => {}
let ended = false
let program = ''
let address = ''
let isInFront = false
let running = ''
let left = ''

function tell(said) {
  const last = waiting.at(-1)
  const joins = last && 'piece' in said && last.k === said.k && last.at === said.at && last.agent === said.agent
  if (joins) last.piece += said.piece
  else waiting.push(said)
  wake()
}

function about(said, agent) {
  return agent === undefined ? said : { ...said, agent }
}

function chunk(e, piece) {
  const at = `${e.turnId}/${e.index}/${piece.index}`
  if (piece.kind === 'text') tell(about({ k: 'text', at, piece: piece.text }, e.agentId))
  if (piece.kind === 'thinking') tell(about({ k: 'thinking', at, piece: piece.text }, e.agentId))
  if (piece.kind === 'tool') tell(about({ k: 'tool', at, id: piece.id, name: piece.name }, e.agentId))
  if (piece.kind === 'input') tell(about({ k: 'input', at, piece: piece.json }, e.agentId))
}

async function measure($) {
  const { context, rateLimits, cost } = await $.session.usage()
  tell({ k: 'usage', tokens: context.tokens, window: context.window, percent: context.percent, limits: rateLimits, usd: cost?.usd })
}

async function write($, token) {
  while (!ended) {
    if (waiting.length === 0) await new Promise((resolve) => (wake = resolve))
    const lines = waiting.splice(0).map((said) => `${JSON.stringify(said)}\n`)
    await $.process.send({ token, text: lines.join('') })
  }
}

async function obey($, asked) {
  if (asked.k === 'front') isInFront = asked.on
  if (asked.k === 'stop' && running) await $.turn.abort({ turnId: running })
  if (asked.k === 'measure') await measure($)
}

async function read($, token) {
  while (true) {
    const piece = await $.process.read({ token })
    if ('exit' in piece) return
    if (piece.stream !== 'stdout') continue
    const lines = (left + piece.text).split('\n')
    left = lines.pop()
    for (const line of lines) await obey($, JSON.parse(line)).catch(() => {})
  }
}

async function connect($) {
  const { token } = await $.process.open({ argv: [program, '--bridge'] })
  waiting.unshift({ address, id: await $.session.id(), model: await $.session.model() })
  await Promise.race([read($, token), write($, token)]).catch(() => {})
  ended = true
  isInFront = false
}

async function ask($, asked) {
  const stdin = `${JSON.stringify({ address, ...asked })}\n`
  const { exitCode, stdout } = await $.process.run([program, '--bridge'], { stdin, timeoutMs: ANSWER_WITHIN })
  return exitCode === 0 && stdout ? JSON.parse(stdout) : undefined
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    address = (await $.env.get('LATTICE_BRIDGE')) ?? ''
    program = (await $.env.get('LATTICE_PROGRAM')) ?? ''
    const isInside = await $.env.get('CLAUDECODE')
    if (address && program && !isInside) void connect($)
    return started
  })

  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined) {
      running = e.turnId
      tell({ k: 'turn', at: e.turnId })
    }
    return next(e)
  })

  on('turn.step', async function* ($, e, next) {
    tell(about({ k: 'step', at: `${e.turnId}/${e.index}`, model: e.model, effort: e.effort }, e.agentId))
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
      tell({ k: 'done', at: e.turnId, reason: e.reason, ms: e.durationMs })
      void measure($).catch(() => {})
    }
    return completed
  })

  on('session.state', ($, e, next) => {
    tell({ k: 'state', status: e.status, waits: e.waitingFor })
    return next(e)
  })

  for (const door of ['prompt', 'response', 'tool-result', 'command', 'delivery', 'notice', 'queue']) {
    on('session.append', { door }, async ($, e, next) => {
      const kept = await next(e)
      tell(about({ k: 'row', door }, e.agentId))
      return kept
    })
  }

  on('config.set', async ($, e, next) => {
    const set = await next(e)
    if (e.key === 'model') tell({ k: 'model', model: await $.session.model() })
    return set
  })

  on('tool.check', async ($, e, next) => {
    const verdict = await next(e)
    if (!isInFront || verdict.decision !== 'ask' || e.approver !== 'person' || e.op) return verdict
    const answer = await ask($, { ask: e.tool, input: e.input, id: e.tool_use_id, reason: verdict.reason }).catch(() => undefined)
    return answer?.decision ? answer : verdict
  })

  on('tool.call', { tool: 'AskUserQuestion' }, async ($, e, next) => {
    if (!isInFront) return next(e)
    const answer = await ask($, { ask: 'AskUserQuestion', input: { questions: e.questions }, id: e.tool_use_id }).catch(() => undefined)
    return answer?.answers ? { result: { questions: e.questions, answers: answer.answers } } : next(e)
  })
}
