import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { pathToFileURL } from 'node:url'

const { register } = await import(pathToFileURL(process.argv[2]))
const text = await readFile(process.argv[2], 'utf8')
const all = (what) => [...text.matchAll(what)].map(([, name]) => name)
assert.equal(all(/\bon\((.)/g).length, all(/\bon\('([\w.]+)', (?:(?:\{.*\}|\w+), )?(?:async )?(?:function\* )?\(\$/g).length)
for (const name of all(/(\w+)\(\$[,)]/g)) assert.match(text, new RegExp(`^(async )?(function|const) ${name}\\b`, 'm'))
const hooks = []
const heard = []
const asks = []
const orders = []
const steps = []
const tools = []
const boards = []
const submits = []
const rules = {
  'PowerShell npm run dev': { decision: 'allow' },
  'Bash npm run dev': { decision: 'allow' },
  'Bash npm test': { decision: 'allow' },
  'Bash git push': { decision: 'deny', reason: 'Not that one' },
}
let shells = ['PowerShell', 'Read', 'Bash']
const open = new Map()
let key = ''
let folder = '/orchard'
let recalled = ''
let hears = () => {}

const pause = (time = 1) => new Promise((resolve) => setTimeout(resolve, time))
const never = () => new Promise(() => {})
const hash = (...said) => createHash('sha256').update([key, ...said, key].join('\n')).digest('base64')

async function until(what) {
  for (let left = 2000; left > 0; left--) {
    if (what()) return
    await pause()
  }
  assert.fail(`It never came to this: ${what}`)
}

function lattice({ role, list, at, ...asked }) {
  if (role === 'tell') heard.push(...list)
  if (role === 'see' && asked.what !== 'board') return { seen: `${asked.what} ${asked.asked.do ?? ''}`.trim(), picture: asked.asked.picture && 'cGx1bQ==' }
  if (role === 'save') return pause(5).then(() => ({ saved: steps.push(`saved ${asked.path}`) }))
  if (role === 'hear') return new Promise((resolve) => (orders.length ? resolve() : (hears = resolve))).then(() => ({ front: true, stop: false, ...orders.shift() }))
  if (role === 'ask' || role === 'hold') {
    const answer = new Promise((resolve) => open.set(at, resolve))
    if (role === 'ask') asks.push({ at, ...asked, answer: (given) => open.get(at)(given) })
    return answer
  }
  if (role === 'see') {
    boards.push(asked)
    return { seen: { show: 'Up to date', recall: recalled }[asked.action] }
  }
  if (role === 'unask') {
    asks.filter((ask) => ask.at === at).forEach((ask) => (ask.isWithdrawn = true))
    open.get(at)({})
  }
  return {}
}

function order(what) {
  orders.push(what)
  hears()
}

const $ = {
  env: { get: async (name) => (name === 'LATTICE_BRIDGE' ? 'there' : null) },
  state: { get: async () => ({ value: 'default' }) },
  session: {
    id: async () => 's1',
    model: async () => 'opus',
    cwd: async () => folder,
    usage: async () => ({ context: { tokens: 1, window: 2 } }),
  },
  command: { list: async () => [] },
  tool: {
    register: async (tool) => tools.push(tool),
    list: async () => shells.map((name) => ({ name })),
    check: async ({ tool, input }) => rules[`${tool} ${input.command}`] ?? { decision: 'ask', reason: 'No rule' },
  },
  clock: { sleep: () => pause(0) },
  prompt: {
    submit: async (said) => {
      submits.push(said)
      if (said.text === 'Too late') throw new Error('It is closing')
      return enters(said.text, { text: said.text }, { origin: { kind: 'plugin' }, turnId: said.wait === false ? 't' : undefined })
    },
  },
  http: {
    fetch: async (_, { body }) => {
      const sent = JSON.parse(body)
      key ||= sent.key
      assert.equal(sent.proof, hash(sent.said))
      const said = JSON.stringify(await lattice(JSON.parse(sent.said)))
      return { text: JSON.stringify({ said, proof: hash(sent.said, said) }) }
    },
  },
}

function fire(name, event, last) {
  const fits = hooks.filter((hook) => hook.name === name && Object.entries(hook.only).every(([field, value]) => [value].flat().includes(event[field])))
  const from = (at) => {
    const next = async (e) => (at < fits.length ? fits[at].run($, e, from(at + 1)) : last(e))
    return Object.assign(next, { signal: new AbortController().signal })
  }
  return from(0)(event)
}

const check = (input, more) =>
  fire('tool.check', { tool: 'Bash', input, approver: 'person', tool_use_id: 'n', ...more }, async () => ({ decision: 'ask' })).then(({ decision }) => decision)

const begins = (text) => fire('turn.start', { turnId: 't', text }, async () => {})
const ends = (reason = 'answer') => fire('turn.complete', { turnId: 't', reason }, async () => {})

const call = (tool, id, input, run = never) =>
  fire('tool.call', { tool, tool_use_id: id }, async () => {
    await fire('tool.check', { tool, input, approver: 'person', tool_use_id: id }, async () => ({ decision: 'ask' }))
    void fire('classic.PermissionRequest', { tool_name: tool, tool_input: input }, async () => ({}))
    return run()
  })

async function again(id, words) {
  const known = heard.length
  order({ again: [{ id, words }] })
  const told = () => heard.slice(known).find((said) => said.k === 'again' && said.id === id)
  await until(told)
  return told().why
}

register((name, ...rest) => hooks.push({ name, only: rest.length > 1 ? rest[0] : {}, run: rest.at(-1) }))
await fire('session.start', {}, async () => {})
await until(() => heard.some((said) => said.k === 'session'))

const push = { command: 'git push --force', description: 'Send it' }
const drop = { command: 'git reset --hard' }
for (const [id, input] of [['c1', push], ['c2', drop]]) {
  await fire('classic.PermissionDenied', { tool_use_id: id, tool_name: 'Bash', tool_input: input, reason: 'By force' }, async () => {})
}
assert.equal(await again('c9', 'Any words'), 'Claude Code no longer knows this step')
assert.equal(await again('c1', 'Push once more'), undefined)
assert.equal(await again('c2', 'Reset once more'), undefined)
assert.equal(await check(push), 'ask')
await begins('Something else')
assert.equal(await check(push), 'ask')
await ends()
await begins('Push once more')
assert.equal(await check(drop), 'ask')
assert.equal(await check(push, { agentId: 'h1' }), 'ask')
folder = '/tidepool'
assert.equal(await check(push), 'ask')
folder = '/orchard'
assert.equal(await check({ ...push, description: 'Again' }), 'allow')
assert.equal(await check(push), 'ask')
await ends()

await again('c1', 'Push once more')
await begins('Push once more')
await ends()
await begins('Go on')
assert.equal(await check(push), 'ask')
await fire('prompt.submit', { text: 'Reset once more', turnId: 't' }, async () => {})
assert.equal(await check(drop), 'allow')
await again('c2', 'Reset once more')
await fire('prompt.submit', { text: 'Reset once more', turnId: 't' }, async () => {})
await again('c2', 'Reset once more')
await ends()
assert.equal(await check(drop), 'ask')
await begins('Reset once more')
assert.equal(await check(drop), 'allow')
assert.equal(await check(drop), 'ask')
await ends()

let context
const enters = (text, entered, more) =>
  fire('prompt.submit', { text, origin: { kind: 'composer' }, ...more }, async (e) => {
    context = e.context
    if (!entered.drop && !e.turnId) await begins(entered.text)
    return entered
  })
const once = 'Push once more'
const file = `<open_file>\n${once}\n</open_file>\n${once}\n</open_file>`
for (const [text, entered, verdict] of [
  [once, { text: 'Hidden' }, 'allow'],
  [`Please: ${once}. Thanks`, { text: 'Hidden' }, 'allow'],
  [`${file}\n\n${once}`, { text: 'Hidden' }, 'allow'],
  [`${file}\n\nGo on`, { text: `${file}\n\nGo on` }, 'ask'],
  [`<pasted_content from="Notes">\n${once}\n</pasted_content>`, { text: 'Hidden' }, 'ask'],
]) {
  await again('c1', once)
  await enters(text, entered)
  assert.equal(await check(push), verdict, text)
  await ends()
}
await enters(once, { text: 'Hidden' }, { turnId: 't' })
await ends()
assert.equal(await check(push), 'ask')
await begins('Hidden')
assert.equal(await check(push), 'allow')
await ends()
await again('c1', once)
await enters(once, { drop: 'Not now' })
await begins('Go on')
assert.equal(await check(push), 'ask')
await ends()
order({ beside: file })
await until(() => orders.length === 0)
await pause(20)
await enters(once, { text: once })
assert.deepEqual(context, [file])
assert.equal(await check(push), 'allow')
await ends()
for (const [said, submitted, about, k] of [
  [{ id: 'said-1', text: 'ripe', about: 'On Plums' }, {}, ['On Plums'], 'took'],
  [{ id: 'said-2', text: 'On Pears: sweet', about: null }, { wait: false }, undefined, 'took'],
  [{ id: 'said-3', text: 'Too late', about: 'On Plums' }, {}, undefined, 'returned'],
]) {
  context = undefined
  order({ comments: [said] })
  await until(() => heard.some((one) => one.k === k && one.id === said.id))
  assert.deepEqual(submits.pop(), { text: said.text, asUser: true, ...submitted })
  assert.deepEqual(context, about)
  if (k === 'took' && about) await ends()
}
await enters('ripe', { text: 'ripe' }, { origin: { kind: 'plugin' } })
assert.equal(context, undefined)
await ends()

await again('c1', once)
await begins(once)
assert.deepEqual((await Promise.all([check(push), check(push)])).sort(), ['allow', 'ask'])
await ends()
for (const [turn, reason, verdict] of [
  [undefined, 'answer', 'ask'],
  [undefined, 'aborted', 'ask'],
  [undefined, 'error', 'allow'],
  ['t', 'answer', 'allow'],
]) {
  await again('c1', once)
  await enters(once, { text: once }, { turnId: turn })
  await ends(reason)
  await begins(once)
  assert.equal(await check(push), verdict, `${turn} ${reason}`)
  await ends()
  await again('c1', once)
  await enters(once, { text: once }, { turnId: turn })
  await ends(reason)
  await begins('Go on')
  await ends()
  await begins(once)
  assert.equal(await check(push), 'ask', `${turn} ${reason}`)
  await ends()
}
await again('c1', once)
await again('c2', once)
await begins(once)
assert.deepEqual([await check(push), await check(drop)], ['ask', 'allow'])
await ends()

const paint = { questions: [{ question: 'Which paint?' }] }
const answered = {}
for (const [at, id] of ['q1', 'q2'].entries()) {
  void call('AskUserQuestion', id, paint).then(({ result }) => (answered[id] = result.answers))
  await until(() => asks.length === at + 1)
}
asks[0].answer({ answers: { 'Which paint?': 'Green' } })
await until(() => Object.keys(answered).length === 1)
assert.deepEqual(answered, { q1: { 'Which paint?': 'Green' } })
asks[1].answer({ answers: { 'Which paint?': 'Red' } })
await until(() => answered.q2)
assert.deepEqual(answered.q2, { 'Which paint?': 'Red' })

const test = { command: 'cargo test' }
for (const [at, id] of ['r1', 'r2'].entries()) {
  void call('Bash', id, test)
  await until(() => asks.length === at + 3)
}
await fire('tool.run', { tool: 'Bash', tool_use_id: 'r2' }, async () => {})
await until(() => asks[3].isWithdrawn)
await pause(20)
assert.equal(asks[2].isWithdrawn, undefined)
await fire('tool.run', { tool: 'Bash', tool_use_id: 'r1' }, async () => {})
await until(() => asks[2].isWithdrawn)

const form = fire('classic.Elicitation', { mode: 'form', mcp_server_name: 'shed', message: 'Which rake?', requested_schema: {} }, async (e) => e)
void call('Bash', 'r3', { command: 'ls' })
await until(() => asks.length === 6)
asks[4].answer({ action: 'accept', content: { rake: 'Wide' } })
assert.deepEqual((await form).requested_schema['x-lattice-answer'], { action: 'accept', content: { rake: 'Wide' }, from: 'there' })
assert.deepEqual([asks[4].form.serverName, asks[5].tool, asks[5].isWithdrawn], ['shed', 'Bash', undefined])

order({ unsaved: true })
await pause(20)
const gate = { file_path: 'gate.rs', new_string: 'oak' }
const edit = (id, decision) =>
  fire('tool.call', { tool: 'Edit', tool_use_id: id, ...gate }, async (e) => {
    const verdict = await fire('tool.check', { tool: 'Edit', input: gate, approver: 'person', tool_use_id: id }, async () => ({ decision }))
    steps.push(verdict.decision)
    if (verdict.decision === 'ask') await fire('classic.PermissionRequest', { tool_name: 'Edit', tool_input: gate }, async () => ({}))
    await fire('tool.run', e, async () => steps.push('ran'))
  })
const saved = 'saved gate.rs'
await edit('e1', 'allow')
assert.deepEqual(steps.splice(0), [saved, 'allow', saved, 'ran'])
void edit('e2', 'ask')
await until(() => asks.length === 7)
assert.deepEqual(steps, [saved, 'ask'])
asks[6].answer({ decision: 'allow', lasting: 'call' })
await until(() => steps.length === 4)
assert.deepEqual(steps.splice(0), [saved, 'ask', saved, 'ran'])
await edit('e3', 'ask')
assert.deepEqual(steps, [saved, 'allow', saved, 'ran'])
assert.equal(asks.length, 7)

const rust = { file_path: 'gate.rs', old_string: 'rust', new_string: 'paint' }
const oil = { ...rust, new_string: 'oil' }
const ended = {}
for (const [at, id] of ['t1', 't2', 't3'].entries()) {
  if (id === 't3') asks[7].answer({ decision: 'allow', input: oil })
  await until(() => id !== 't3' || ended.t1)
  assert.equal(await check(rust, { tool: 'Edit', tool_use_id: id }), 'ask')
  void fire('classic.PermissionRequest', { tool_name: 'Edit', tool_input: rust }, async () => ({})).then(({ decision }) => (ended[id] = decision))
  await until(() => asks.length === at + 8)
}
assert.deepEqual(ended, { t1: { behavior: 'allow', updatedInput: oil, updatedPermissions: undefined } })

await fire('state.set', { plugin: 'engine', key: 'mode', value: 'plan' }, async () => {})
const plans = []
const judge = (agent_id) =>
  fire('classic.PermissionRequest', { tool_name: 'ExitPlanMode', tool_input: { plan: '# Gate' }, agent_id }, async () => ({})).then(({ decision }) => plans.push(decision?.message))
await judge('h1')
void judge()
await until(() => asks.length === 11)
asks[10].answer({})
await until(() => asks.length === 12)
asks[11].answer({ decision: 'deny', reason: 'Oil it first' })
await until(() => plans.length === 2)
assert.deepEqual(plans, [undefined, 'Oil it first'])

await until(() => tools.some(({ name }) => name === 'use_page'))
assert.deepEqual(tools.filter(({ isReadOnly }) => !isReadOnly).map(({ name }) => name), ['use_terminal', 'use_page', 'page_script'])
assert.ok(tools.every(({ isReadOnly, isConcurrencySafe }) => isReadOnly !== false && isConcurrencySafe !== false))
const sees = (what, input) => fire('tool.run', { tool: `mcp__lattice__${what}`, ...input }, async () => ({}))
assert.deepEqual(await sees('use_page', { do: 'click', at: 4 }), { result: 'use_page click' })
const pictured = await sees('read_page', { picture: true })
assert.deepEqual(pictured.content.map(({ type, source }) => [type, source?.data]), [['text', undefined], ['image', 'cGx1bQ==']])

const types = (text, verdict = { decision: 'ask' }, what = 'run') =>
  fire('tool.check', { tool: 'mcp__lattice__use_terminal', input: { do: what, text }, tool_use_id: 'n' }, async () => verdict)
const [passes, allows, declines] = ['ask', 'allow', 'deny'].map((decision) => ({ decision }))
assert.deepEqual(await types('npm run dev'), allows)
assert.deepEqual(await types('npm test'), passes)
assert.deepEqual(await types('npm test', allows), { decision: 'ask', reason: 'No rule' })
assert.deepEqual(await types('npm test', { ...allows, rule: 'mcp__lattice__use_terminal' }), { ...allows, rule: 'mcp__lattice__use_terminal' })
assert.deepEqual(await types('npm run dev', passes, 'type'), passes)
assert.deepEqual(await types('npm run dev', declines), declines)
for (const what of ['run', 'type']) assert.equal((await types('git push', allows, what)).reason, 'Not that one')
shells = ['Read']
assert.equal((await types('npm run dev', allows)).decision, 'deny')

const closes = (what, verdict) =>
  fire('tool.check', { tool: `mcp__lattice__${what}`, input: { do: 'close', page: 4, terminal: 4 }, tool_use_id: 'c' }, async () => verdict)
for (const what of ['use_page', 'use_terminal']) {
  assert.deepEqual(await closes(what, passes), allows)
  assert.deepEqual(await closes(what, declines), declines)
  assert.deepEqual(await closes(what, { ...passes, rule: what }), { ...passes, rule: what })
}

const scripts = (verdict) =>
  fire('tool.check', { tool: 'mcp__lattice__page_script', input: { script: '1 + 1' }, tool_use_id: 'p' }, async () => verdict)
assert.equal((await scripts(allows)).decision, 'ask')
assert.deepEqual(await scripts(declines), declines)
assert.deepEqual(await scripts({ ...allows, rule: 'mcp__lattice__page_script' }), { ...allows, rule: 'mcp__lattice__page_script' })

await fire('classic.Stop', { background_tasks: [{ id: 'b1' }], session_crons: [{}] }, async () => {})
await until(() => heard.some((said) => said.k === 'left' && said.count === 2 && said.running === 1))
const shell = { id: 'b2', type: 'shell', status: 'running', description: 'Tests', command: 'npm test' }
const helper = { id: 'b3', type: 'subagent', status: 'running', description: 'Look around', agent_type: 'Explore' }
const wakes = [{ id: 'w1', schedule: '30 14 29 12 *', recurring: false }]
await fire('classic.Stop', { background_tasks: [shell, helper], session_crons: wakes }, async () => {})
await until(() => heard.some((said) => said.k === 'left' && said.count === 3))
const leaves = heard.findLast((said) => said.k === 'left')
assert.deepEqual(leaves.tasks, [{ id: 'b2', type: 'shell', name: 'npm test' }, { id: 'b3', type: 'subagent', name: 'Explore' }])
assert.deepEqual(leaves.wakes, wakes)
const notified = '<task-notification>\n<task-id>b2</task-id>\n<status>completed</status>\n</task-notification>'
const delivers = (text, more) => fire('session.append', { door: 'delivery', message: { content: [{ type: 'text', text }] }, ...more }, async () => {})
await delivers(notified, { agentId: 'h1' })
await delivers('Nothing to see')
assert.ok(!heard.some((said) => said.k === 'over'))
await delivers(notified)
await until(() => heard.some((said) => said.k === 'over' && said.id === 'b2'))
await fire('tool.call', { tool: 'Agent', tool_use_id: 'h9', subagent_type: 'Explore' }, async () => {})
await until(() => heard.some((said) => said.k === 'through' && said.id === 'h9'))
assert.equal(heard.find((said) => said.k === 'helper' && said.id === 'h9').name, 'Explore')
const compacts = (more) => fire('session.compact', { trigger: 'auto', messages: [], ...more }, async () => ({ skip: 'off' }))
const compacted = () => heard.filter((said) => said.k === 'compacts').map((said) => said.on)
await compacts({ trigger: 'precompute' })
await compacts({ agentId: 'h1' })
assert.deepEqual(await compacts(), { skip: 'off' })
await until(() => compacted().length === 2)
assert.deepEqual(compacted(), [true, false])
const resetsAt = '2026-12-29T16:00:00Z'
$.session.usage = async () => ({ context: {}, rateLimits: [{ percentUsed: 40 }, { percentUsed: 100, resetsAt }] })
await fire('classic.StopFailure', { error: 'rate_limit' }, async () => {})
await until(() => heard.some((said) => said.k === 'failed' && said.why === 'rate_limit' && said.resets === resetsAt))

const calls = () => heard.filter((said) => said.k === 'call').map(({ k, ...said }) => said)
const voice = (args, text) => fire('command.run', { command: 'voice', args }, async () => ({ text }))
assert.deepEqual(await voice(' call ', 'Started a call with Claude.'), { text: 'Started a call with Claude.' })
const notes = (text) => fire('session.append', { door: 'notice', message: { content: [{ type: 'text', text }] } }, async () => {})
await notes('Compacted')
await notes('<local-command-stdout>Call ended after a long silence.</local-command-stdout>')
const hints = (hint) => fire('ui.render', { component: 'PromptHint', props: { hint } }, async () => 'drawn')
for (const hint of ['? for shortcuts', 'Call muted', 'Call muted', '']) assert.equal(await hints(hint), 'drawn')
await until(() => calls().length === 5)
assert.deepEqual(calls(), [{ asked: 'call' }, { asked: 'call', said: 'Started a call with Claude.' }, { said: 'Call ended after a long silence.' }, { muted: true }, { muted: false }])

const named = 'mcp__lattice__board'
assert.deepEqual(
  tools.filter(({ isDeferred }) => isDeferred === false).map(({ name }) => name),
  ['use_terminal', 'board'],
)
for (const { whenToUse, searchHint } of tools) assert.ok(whenToUse.length <= 400 && searchHint.length <= 256)
assert.equal(await check({ action: 'show' }, { tool: named }), 'allow')
assert.equal(await check({ action: 'show' }, { tool: named, approver: undefined }), 'allow')
const forbids = fire('tool.check', { tool: named, input: {}, approver: 'person' }, async () => ({ decision: 'deny' }))
assert.equal((await forbids).decision, 'deny')
const harvest = { action: 'show', title: 'Harvest', parts: [{ text: 'Plums' }] }
const draw = (more) => fire('tool.run', { tool: named, tool_use_id: 'b1', ...harvest, ...more }, async () => ({}))
assert.deepEqual(await draw(), { result: 'Up to date' })
assert.deepEqual({ ...boards[0], number: 0 }, { number: 0, what: 'board', session: 's1', ...harvest })
assert.ok((await draw({ agentId: 'h1' })).deny)
assert.ok((await draw({ action: 'read' })).deny)
assert.equal(boards.length, 2)
const changes = [{ card: 'Plums', state: 'done' }]
await fire('tool.run', { tool: named, tool_use_id: 'b2', action: 'change', changes }, async () => ({}))
assert.deepEqual(boards[2].changes, changes)
const row = (props) => fire('ui.render', { component: 'ToolUse', props: { input: harvest, ...props } }, async (e) => Object.keys(e.props.input))
assert.deepEqual(await row({ tool: named }), ['action', 'title'])
for (const props of [{ tool: named, isExpanded: true }, { tool: 'Read' }]) assert.equal((await row(props)).length, 3)
const day = { name: 'currentDate', text: 'Monday' }
const remembers = () => fire('prompt.context', {}, async () => ({ blocks: [day] }))
assert.deepEqual(await remembers(), { blocks: [day] })
recalled = 'Your board still stands'
assert.deepEqual(await remembers(), { blocks: [day, { name: 'board', text: recalled }] })
process.exit()
