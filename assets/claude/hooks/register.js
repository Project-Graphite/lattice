const LONGEST_WAIT = 600000
const MOST_WAITING = 5000
const GATHERED_IN_FRONT = 33
const GATHERED_BEHIND = 250
const SHORTEST_PAUSE = 1000
const LONGEST_PAUSE = 60000
const SHELLS = ['PowerShell', 'Bash']
const OF_A_CALL = /\bcall\b|microphone|speaker|voice service/i
const ON_BOARD = 'mcp__lattice__board'
const ON_SCRIPT = 'mcp__lattice__page_script'
const CLOSES_ITS_OWN = ['mcp__lattice__use_page', 'mcp__lattice__use_terminal']

async function asShell($, e, verdict) {
  if (e.tool !== 'mcp__lattice__use_terminal' || verdict.decision === 'deny' || !e.input.text) return verdict
  const known = await $.tool.list()
  const shells = known.filter(({ name }) => SHELLS.includes(name))
  if (!shells.length) return { decision: 'deny', reason: 'This session may not run commands' }
  const input = { command: e.input.text, dangerouslyDisableSandbox: true }
  const verdicts = await Promise.all(shells.map(({ name }) => $.tool.check({ tool: name, input })))
  const denied = verdicts.find(({ decision }) => decision === 'deny')
  if (denied) return denied
  if (verdict.rule || e.input.do !== 'run') return verdict
  const asks = verdicts.find(({ decision }) => decision === 'ask')
  if (!asks) return { decision: 'allow' }
  return verdict.decision === 'ask' ? verdict : { decision: 'ask', reason: asks.reason }
}

const key = crypto.randomUUID() + crypto.randomUUID()
const allowed = new Set()
const retried = new Map()
const blocked = new Map()
const asking = new Map()
const questions = new Map()
const comments = new Map()
const answers = new Map()
let address = ''
let program = ''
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
let isMuted = false

const exactly = (tool, input) => JSON.stringify([tool, ...Object.entries(tool.startsWith('mcp__') ? input : { ...input, description: undefined }).sort()])

function forget() {
  for (const known of [allowed, retried, blocked]) known.clear()
}

function release(text, isLast) {
  const own = text.replace(/<(open_file|pasted_content)\b.*<\/\1>/gs, '')
  const meant = [...retried].filter(([words, { entered }]) => own.includes(words) || text === entered?.text).map(([, retry]) => retry)
  for (const retry of meant) Object.assign(retry, { isGranted: true, isLast })
  return meant
}

function decided(id) {
  asking.get(id)?.stop?.abort()
  asking.delete(id)
}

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
  for (const { why, reads, asks, runs, always, ...tool } of TOOLS) {
    await $.tool.register({ ...tool, ...(reads && { isReadOnly: true, isConcurrencySafe: true }), ...(runs && { runsCode: true }), ...(always && { isDeferred: false }) })
  }
}

async function proof(...said) {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode([key, ...said, key].join('\n')))
  return btoa(String.fromCharCode(...new Uint8Array(hash)))
}

async function carry($, number, body, waits) {
  if (!program) return (await $.http.fetch('http://lattice/', { socketPath: address, method: 'POST', body, timeoutMs: LONGEST_WAIT })).text
  const text = `${number} ${body}\n`
  if (waits) return (await $.process.run([program, '--bridge', address, 'once'], { stdin: text, timeoutMs: LONGEST_WAIT })).stdout.slice(number.length)
  const answer = new Promise((resolve) => answers.set(number, resolve))
  await $.process.send({ token: helper, text })
  return answer
}

async function post($, what) {
  const number = String(++posts)
  const said = JSON.stringify({ number, ...what })
  const body = JSON.stringify({ said, proof: await proof(said), key: isMet ? undefined : key })
  const answer = JSON.parse(await carry($, number, body, what.role === 'ask' || what.role === 'hold'))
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

async function halt($, id) {
  const { deny, isError } = await $.tool.call({ tool: 'TaskStop', task_id: id }).catch((error) => ({ deny: error.message }))
  tell(deny || isError ? { k: 'kept', why: deny } : { k: 'ended', id })
}

async function comment($, { id, text, about }) {
  if (about) comments.set(text, about)
  const entered = await $.prompt.submit({ text, asUser: true, ...(!about && { wait: false }) }).catch(() => ({ drop: true }))
  tell({ k: entered.drop ? 'returned' : 'took', id })
  comments.delete(text)
}

async function listen($, mine) {
  while (line === mine) {
    const { front, stop, end = [], again = [], comments: said = [], unsaved, name, look: looks, beside: open } = await post($, { role: 'hear', front: isInFront, unsaved: isUnsaved, beside })
    isInFront = front
    isUnsaved = unsaved === true
    beside = open
    if (name) void $.command.run({ command: 'rename', args: name }).catch(() => {})
    if (looks) void look($).catch(() => {})
    for (const { id, words } of again) {
      const { call, folder } = blocked.get(id) ?? {}
      if (call) retried.set(words, { call, folder })
      tell({ k: 'again', id, why: call ? undefined : 'Claude Code no longer knows this step' })
    }
    for (const id of end) void halt($, id)
    for (const one of said) void comment($, one)
    if (stop && running) await $.turn.abort({ turnId: running }).catch(() => {})
  }
}

async function connect($) {
  address = (await $.env.get('LATTICE_BRIDGE')) ?? ''
  if (!address || (await $.env.get('CLAUDECODE'))) return
  program = (await $.env.get('LATTICE_PROGRAM')) ?? ''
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
  if (signal.aborted) return {}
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
    return await post($, { at, ...asked })
  } finally {
    isOpen = false
  }
}

async function consult($, asked, signal) {
  const isPlan = asked.tool === 'ExitPlanMode'
  const front = mode !== 'plan' || isPlan || asked.tool === 'AskUserQuestion'
  while (!signal.aborted) {
    const answer = front ? await ask($, { role: 'ask', ...asked }, signal) : {}
    if (answer.decision || answer.answers) return answer
    if (!isPlan) await ask($, { role: 'hold', front, agent: asked.agent }, signal)
  }
  return {}
}

async function board($, { action, title, parts, changes }) {
  const { seen } = await post($, { role: 'see', at: crypto.randomUUID(), what: 'board', session: await $.session.id(), action, title, parts, changes }).catch(() => ({}))
  return seen
}

async function save($, e) {
  if (isUnsaved) await post($, { role: 'save', path: e.file_path ?? e.notebook_path }).catch(() => {})
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    forget()
    void (isKept ? introduce($) : connect($)).catch(() => {})
    return started
  })

  on('session.load', async ($, e, next) => {
    const loaded = await next(e)
    if (loaded.id) {
      forget()
      void introduce($).catch(() => {})
    }
    return loaded
  })

  on('prompt.submit', async ($, e, next) => {
    const isTold = beside && !e.command && e.origin.kind === 'composer' && !e.text.includes('<open_file>')
    const released = release(e.text, !e.turnId)
    const told = isTold ? beside : comments.get(e.text)
    const entered = await next(told ? { ...e, context: [...(e.context ?? []), told] } : e)
    for (const retry of released) Object.assign(retry, entered?.drop ? { isGranted: false, isLast: false } : { entered })
    return entered
  })

  on('prompt.suggest', async ($, e, next) => {
    const suggested = await next(e)
    if (suggested.isShown && e.origin.kind === 'suggestion') tell({ k: 'suggest', text: e.text })
    return suggested
  })

  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined) {
      running = e.turnId
      release(e.text, true)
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
      for (const [words, retry] of retried) {
        if (retry.isLast && e.reason !== 'error') retried.delete(words)
        else if (retry.isGranted) Object.assign(retry, { isGranted: false, isLast: true })
      }
      tell({ k: 'done', reason: e.reason, why: e.refusal?.explanation })
      void measure($).catch(() => {})
    }
    return completed
  })

  on('classic.Stop', async ($, e, next) => {
    const stopped = await next(e)
    if (e.background_tasks && e.session_crons) {
      const tasks = e.background_tasks.map(({ id, type, command, agent_type, name, description }) => ({ id, type, name: command ?? agent_type ?? name ?? description }))
      const wakes = e.session_crons.map(({ id, schedule, recurring }) => ({ id, schedule, recurring }))
      tell({ k: 'left', count: tasks.length + wakes.length, running: tasks.length, tasks, wakes })
    }
    return stopped
  })

  on('classic.StopFailure', async ($, e, next) => {
    const stopped = await next(e)
    const limits = e.error === 'rate_limit' ? (await $.session.usage().catch(() => ({}))).rateLimits : []
    tell({ k: 'failed', why: e.error, details: e.error_details, resets: limits?.find(({ percentUsed }) => percentUsed >= 100)?.resetsAt }, e.agent_id)
    return stopped
  })

  on('session.compact', async ($, e, next) => {
    if (e.trigger === 'precompute') return next(e)
    tell({ k: 'compacts', on: true }, e.agentId)
    try {
      return await next(e)
    } finally {
      tell({ k: 'compacts', on: false }, e.agentId)
    }
  })

  for (const door of ['delivery', 'queue', 'attachment']) {
    on('session.append', { door }, ($, e, next) => {
      for (const { text } of e.message.content) {
        const id = text?.match(/<task-notification>\s*<task-id>([^<]+)<\/task-id>/)?.[1]
        if (id) tell({ k: 'over', id }, e.agentId)
      }
      return next(e)
    })
  }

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
      const called = e.message.content.find(({ text }) => OF_A_CALL.test(text))
      if (called) tell({ k: 'call', said: called.text.replace(/<\/?local-command-stdout>/g, '') }, e.agentId)
      return next(e)
    })
  }

  on('command.run', { command: 'voice' }, async ($, e, next) => {
    const asked = e.args.trim()
    tell({ k: 'call', asked })
    const ran = await next(e)
    tell({ k: 'call', asked, said: ran.text ?? '' })
    return ran
  })

  on('ui.render', { component: 'PromptHint' }, ($, e, next) => {
    const isShown = e.props.hint.includes('Call muted')
    if (line && isShown !== isMuted) tell({ k: 'call', muted: (isMuted = isShown) })
    return next(e)
  })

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
    const verdict = await asShell($, e, await next(e))
    if (e.tool === 'ExitPlanMode') tell({ k: 'plan', text: e.input.plan }, e.agentId)
    if (verdict.decision === 'ask' && e.tool === ON_BOARD) return { decision: 'allow' }
    if (verdict.decision === 'ask' && !verdict.rule && e.input.do === 'close' && CLOSES_ITS_OWN.includes(e.tool)) return { decision: 'allow' }
    if (verdict.decision === 'allow' && !verdict.rule && e.tool === ON_SCRIPT) return { decision: 'ask', reason: 'It runs JavaScript in your page' }
    if (verdict.decision !== 'ask' || e.approver !== 'person' || e.op) return verdict
    const call = exactly(e.tool, e.input)
    if (allowed.has(e.tool) || allowed.has(call)) return { decision: 'allow' }
    const folder = await $.session.cwd()
    const granted = [...retried].find(([, retry]) => retry.isGranted && retry.call === call && retry.folder === folder)
    if (granted && e.agentId === undefined) {
      retried.delete(granted[0])
      return { decision: 'allow' }
    }
    if (e.tool_use_id) asking.set(e.tool_use_id, { id: e.tool_use_id, call, agent: e.agentId, why: verdict.reason })
    return verdict
  })

  on('classic.PermissionDenied', async ($, e, next) => {
    blocked.set(e.tool_use_id, { call: exactly(e.tool_name, e.tool_input), folder: await $.session.cwd() })
    tell({ k: 'blocked', id: e.tool_use_id, why: e.reason }, e.agent_id)
    return next(e)
  })

  const onFiles = { tool: ['Read', 'Edit', 'Write', 'NotebookEdit', 'Grep', 'Glob', 'Bash', 'PowerShell'] }

  on('tool.call', onFiles, async ($, e, next) => {
    await save($, e)
    return next(e)
  })

  on('tool.run', onFiles, async ($, e, next) => {
    await save($, e)
    return next(e)
  })

  on('classic.Elicitation', async ($, e, next) => {
    if (!line || e.mode === 'url') return next(e)
    const form = { mode: 'form', serverName: e.mcp_server_name, message: e.message, requestedSchema: e.requested_schema }
    const answer = await ask($, { role: 'ask', form }, next.signal).catch(() => undefined)
    if (!answer?.action) return next(e)
    return next({ ...e, requested_schema: { ...e.requested_schema, 'x-lattice-answer': { ...answer, from: address } } })
  })

  on('classic.PermissionRequest', async ($, e, next) => {
    const [tool, input, at] = [e.tool_name, e.tool_input, crypto.randomUUID()]
    if (tool === 'ExitPlanMode' && e.agent_id !== undefined) return next(e)
    const call = exactly(tool, input)
    const stop = new AbortController()
    const check = [...asking.values()].find((one) => one.call === call && one.agent === e.agent_id && !one.stop) ?? {}
    check.stop = stop
    next.signal.addEventListener('abort', () => stop.abort())
    const asked = { tool, input, offers: e.permission_suggestions, why: TOOLS.find(({ name }) => tool === `mcp__lattice__${name}`)?.why ?? check.why }
    tell({ k: 'asks', at, ...asked })
    try {
      const beneath = await next(e)
      if (beneath.decision || !line) return beneath
      const answer = await consult($, { ...asked, agent: e.agent_id }, stop.signal).catch(() => ({}))
      const settle = questions.get(check.id)
      if (settle) {
        if (answer.answers) settle({ result: { questions: input.questions, answers: answer.answers } })
        if (answer.decision) settle({ deny: answer.reason })
        return beneath
      }
      if (answer.lasting) allowed.add(answer.lasting === 'tool' ? tool : call)
      if (answer.decision === 'allow') return { decision: { behavior: 'allow', updatedInput: answer.input, updatedPermissions: answer.rules } }
      if (answer.decision === 'deny') return { decision: { behavior: 'deny', message: answer.reason, interrupt: answer.stop || undefined } }
      return beneath
    } finally {
      tell({ k: 'answered', at })
    }
  })

  on('tool.run', ($, e, next) => {
    decided(e.tool_use_id)
    return next(e)
  })

  on('tool.call', async ($, e, next) => {
    if (e.tool === 'Agent') tell({ k: 'helper', id: e.tool_use_id, name: e.subagent_type }, e.agentId)
    try {
      return await next(e)
    } finally {
      tell({ k: 'through', id: e.tool_use_id }, e.agentId)
      decided(e.tool_use_id)
    }
  })

  for (const { name: what, inputSchema } of TOOLS.filter(({ name }) => name !== 'board')) {
    on('tool.run', { tool: `mcp__lattice__${what}` }, async ($, e) => {
      const asked = Object.fromEntries(Object.keys(inputSchema.properties ?? {}).map((name) => [name, e[name]]))
      const { seen, picture } = await post($, { role: 'see', at: crypto.randomUUID(), what, commands: e.commands, file: e.file, asked }).catch(() => ({}))
      if (!seen) return { deny: 'Lattice did not answer' }
      if (!picture) return { result: seen }
      return { result: seen, content: [{ type: 'text', text: seen }, { type: 'image', source: { type: 'base64', media_type: 'image/jpeg', data: picture } }] }
    })
  }

  on('tool.run', { tool: ON_BOARD }, async ($, e) => {
    if (e.agentId !== undefined) return { deny: 'Only the main conversation draws on the board' }
    const seen = await board($, e)
    return seen ? { result: seen } : { deny: 'Lattice did not answer' }
  })

  on('ui.render', { component: 'ToolUse' }, ($, e, next) => {
    if (e.props.tool !== ON_BOARD || e.props.isExpanded) return next(e)
    const { parts, changes, ...input } = e.props.input
    return next({ ...e, props: { ...e.props, input } })
  })

  on('prompt.context', async ($, e, next) => {
    const context = await next(e)
    const text = line && (await board($, { action: 'recall' }))
    return text ? { ...context, blocks: [...context.blocks, { name: 'board', text }] } : context
  })

  on('tool.call', { tool: 'AskUserQuestion' }, async ($, e, next) => {
    const here = new Promise((resolve) => questions.set(e.tool_use_id, resolve))
    try {
      return await Promise.race([next(e), here])
    } finally {
      questions.delete(e.tool_use_id)
    }
  })
}
