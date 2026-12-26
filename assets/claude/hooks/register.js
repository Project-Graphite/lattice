const LONGEST_WAIT = 600000
const MOST_WAITING = 5000
const GATHERED_IN_FRONT = 33
const GATHERED_BEHIND = 250
const SHORTEST_PAUSE = 1000
const LONGEST_PAUSE = 60000

const key = crypto.randomUUID() + crypto.randomUUID()
const allowed = new Set()
const answers = new Map()
let address = ''
let helper = ''
let posts = 0
let isMet = false
let isKept = false
let pause = SHORTEST_PAUSE
let line
let waiting = []
let sent = Promise.resolve()
let wake = () => {}
let isInFront = false
let isUnsaved = false
let beside
let running = ''
let status = ''
let mode = ''

const exactly = ({ tool, input }) => JSON.stringify([tool, { ...input, description: undefined }])

function tell(said, agent) {
  if (!line || agent !== undefined) return
  const last = waiting.at(-1)
  if (last && 'piece' in said && last.k === said.k && last.at === said.at) last.piece += said.piece
  else if (waiting.length < MOST_WAITING) waiting.push(said)
  else line = undefined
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

async function look($) {
  const { context } = await $.session.usage({ breakdown: 'summary' })
  const kinds = context.breakdown?.categories.filter(({ kind }) => kind === 'used') ?? []
  tell({ k: 'fills', list: kinds.map(({ name, tokens }) => [name, tokens]) })
  const servers = (await $.state.get({ plugin: 'engine', key: 'servers' })).value ?? []
  tell({ k: 'servers', list: servers.map(({ name, state }) => [name, state]) })
}

async function introduce($) {
  mode = (await $.state.get({ plugin: 'engine', key: 'mode' })).value
  tell({ k: 'session', id: await $.session.id(), model: await $.session.model(), mode })
  if (running) tell({ k: 'turn' })
  if (status) tell({ k: 'state', status })
  tell({ k: 'commands', list: (await $.command.list()).map(({ name, description, source }) => ({ name, description, source })) })
  await measure($)
}

async function proof(...said) {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode([key, ...said, key].join('\n')))
  return btoa(String.fromCharCode(...new Uint8Array(hash)))
}

async function carry($, number, body) {
  if (!helper) return (await $.http.fetch('http://lattice/', { socketPath: address, method: 'POST', body, timeoutMs: LONGEST_WAIT })).text
  const answer = new Promise((resolve) => answers.set(number, resolve))
  await $.process.send({ token: helper, text: `${number} ${body}\n` })
  return answer
}

async function post($, what) {
  const number = String(++posts)
  const said = JSON.stringify({ number, ...what })
  const body = JSON.stringify({ said, proof: await proof(said), key: isMet ? undefined : key })
  const answer = JSON.parse(await carry($, number, body))
  if (answer.proof !== (await proof(said, answer.said))) throw new Error('This answer is not from Lattice')
  isMet = true
  pause = SHORTEST_PAUSE
  return JSON.parse(answer.said)
}

async function relay($) {
  let left = ''
  while (true) {
    const piece = await $.process.read({ token: helper })
    if ('exit' in piece) return
    if (piece.stream !== 'stdout') continue
    const lines = (left + piece.text).split('\n')
    left = lines.pop()
    for (const line of lines) {
      const [number] = line.split(' ', 1)
      answers.get(number)?.(line.slice(number.length))
      answers.delete(number)
    }
  }
}

function send($) {
  sent = sent.then(async () => {
    const list = waiting.splice(0)
    if (list.length > 0) await post($, { role: 'tell', list })
  })
  return sent
}

async function write($, mine) {
  while (line === mine) {
    if (waiting.length === 0) await new Promise((resolve) => (wake = resolve))
    await $.clock.sleep(isInFront ? GATHERED_IN_FRONT : GATHERED_BEHIND)
    await send($)
  }
}

async function listen($, mine) {
  while (line === mine) {
    const { front, stop, unsaved, name, look: looks, beside: open } = await post($, { role: 'hear', front: isInFront, unsaved: isUnsaved, beside })
    isInFront = front
    isUnsaved = unsaved === true
    beside = open
    if (name) void $.command.run({ command: 'rename', args: name }).catch(() => {})
    if (looks) void look($).catch(() => {})
    if (stop && running) await $.turn.abort({ turnId: running }).catch(() => {})
  }
}

async function connect($) {
  address = (await $.env.get('LATTICE_BRIDGE')) ?? ''
  if (!address || (await $.env.get('CLAUDECODE'))) return
  const program = await $.env.get('LATTICE_PROGRAM')
  isKept = true
  while (true) {
    try {
      if (program) helper = (await $.process.open({ argv: [program, '--bridge', address] })).token
      const mine = (line = {})
      void introduce($).catch(() => {})
      await Promise.race([listen($, mine), write($, mine), ...(helper ? [relay($)] : [])])
    } catch {
    } finally {
      line = undefined
      isInFront = false
      isUnsaved = false
      beside = undefined
      waiting = []
      sent = Promise.resolve()
      wake()
      await (helper ? $.process.close({ token: helper }) : post($, { role: 'leave' })).catch(() => {})
      answers.forEach((resolve) => resolve(''))
      answers.clear()
      helper = ''
    }
    await $.clock.sleep(pause)
    pause = Math.min(pause * 2, LONGEST_PAUSE)
  }
}

async function ask($, asked, signal) {
  await send($)
  if (signal.aborted) return
  const at = crypto.randomUUID()
  let isOpen = true
  const withdraw = async () => {
    while (isOpen) {
      await post($, { role: 'unask', at })
      await $.clock.sleep(GATHERED_BEHIND)
    }
  }
  signal.addEventListener('abort', () => void withdraw().catch(() => {}))
  try {
    return await post($, { role: 'ask', at, ...asked })
  } finally {
    isOpen = false
  }
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    allowed.clear()
    void (isKept ? introduce($) : connect($)).catch(() => {})
    return started
  })

  on('session.load', async ($, e, next) => {
    const loaded = await next(e)
    if (loaded.id) {
      allowed.clear()
      void introduce($).catch(() => {})
    }
    return loaded
  })

  on('prompt.submit', ($, e, next) => {
    const isTold = beside && !e.command && e.origin.kind === 'composer' && !e.text.includes('<open_file>')
    return next(isTold ? { ...e, context: [...(e.context ?? []), beside] } : e)
  })

  on('prompt.suggest', async ($, e, next) => {
    const suggested = await next(e)
    if (suggested.isShown && e.origin.kind === 'suggestion') tell({ k: 'suggest', text: e.text })
    return suggested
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
      tell({ k: 'done', reason: e.reason, why: e.refusal?.explanation })
      void measure($).catch(() => {})
    }
    return completed
  })

  on('classic.Stop', async ($, e, next) => {
    const stopped = await next(e)
    if (e.background_tasks && e.session_crons) tell({ k: 'left', count: e.background_tasks.length + e.session_crons.length })
    return stopped
  })

  for (const door of ['prompt', 'response', 'tool-result', 'command', 'delivery', 'compaction']) {
    on('session.append', { door }, async ($, e, next) => {
      const kept = await next(e)
      if (e.agentId === undefined) tell({ k: 'saved' })
      if (door === 'command') tell({ k: 'left' }, e.agentId)
      return kept
    })
  }

  for (const door of ['command', 'notice']) {
    on('session.append', { door }, ($, e, next) => {
      const said = e.message.content.find(({ text }) => text?.startsWith('<local-command-stdout>'))
      if (said) tell({ k: 'ran', text: said.text }, e.agentId)
      return next(e)
    })
  }

  on('state.set', { plugin: 'engine', key: 'mode' }, ($, e, next) => {
    mode = e.value
    tell({ k: 'step', mode })
    return next(e)
  })

  on('session.state', ($, e, next) => {
    status = e.status
    tell({ k: 'state', status })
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
    const asked = { tool: e.tool, input: e.input, why: verdict.reason, agent: e.agentId }
    const answer = await ask($, asked, next.signal).catch(() => undefined)
    if (answer?.lasting === 'tool') allowed.add(e.tool)
    if (answer?.lasting === 'same') allowed.add(exactly(e))
    if (answer?.stop && running) void $.turn.abort({ turnId: running }).catch(() => {})
    return answer?.decision ? { decision: answer.decision, reason: answer.reason } : verdict
  })

  on('tool.call', { tool: ['Read', 'Edit', 'Write', 'NotebookEdit', 'Grep', 'Glob', 'Bash', 'PowerShell'] }, async ($, e, next) => {
    if (isUnsaved) await post($, { role: 'save', path: e.file_path ?? e.notebook_path }).catch(() => {})
    return next(e)
  })

  on('classic.Elicitation', async ($, e, next) => {
    if (!line || e.mode === 'url') return next(e)
    const form = { mode: 'form', serverName: e.mcp_server_name, message: e.message, requestedSchema: e.requested_schema }
    const answer = await ask($, { form }, next.signal).catch(() => undefined)
    if (!answer?.action) return next(e)
    return next({ ...e, requested_schema: { ...e.requested_schema, 'x-lattice-answer': { ...answer, from: address } } })
  })

  on('tool.call', { tool: 'AskUserQuestion' }, async ($, e, next) => {
    if (!isInFront) return next(e)
    const asked = { tool: 'AskUserQuestion', input: { questions: e.questions }, agent: e.agentId }
    const answer = await ask($, asked, next.signal).catch(() => undefined)
    if (answer?.answers) return { result: { questions: e.questions, answers: answer.answers } }
    return answer?.decision === 'deny' ? { deny: answer.reason } : next(e)
  })
}
