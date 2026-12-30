# How Lattice works

```mermaid
flowchart LR
    F[Agents' own files] -- read only --> I[Session index]
    B[Beacon, inside Lattice or its own app] -- live state and requests --> L[Lattice]
    I --> L
    L -- ConPTY --> A[Claude Code, Codex, Antigravity]
    L <-- local pipe --> K[Keeper]
    K -- ConPTY --> C[Shells, scripts]
    A <-- live conversation --> L
    L -- HTTPS --> S[Strata]
    L <-- local pipe --> T[Slate, Duet]
```

## Sessions

Lattice reads the session files each agent already keeps and never writes to them. A small index in
`%LOCALAPPDATA%\Lattice` (`~/.local/share/lattice` on Linux) makes later starts and searches fast. The conversations
themselves stay in the agents' own files.

Claude Code writes the session that started a delegated job into the job's own file, and Codex does the same for its helper
threads. Other Codex and Antigravity jobs name no starter. While an agent works, Lattice therefore looks every few seconds
at which agents run and which session started them, and keeps the pair of job and starter in its index, up to 5,000 pairs.
When more than one job could be the right one, it keeps nothing.

## Conversations

Conversation view also connects directly to the agent. For Claude Code, Lattice loads a small session plugin that streams
output as it is written and sends your responses back over a local connection restricted to your user account.

Codex and Antigravity connect through `codex app-server` and `agy acp` in conversation view. Antigravity takes a moment to
start, so Lattice starts `agy acp` when you begin to write the message that moves a session here. It opens the session only
once you send, and ends a minute after your last key if you don't. All three run the agent binaries already installed on
your PC using your existing sign-ins. Turn off **Live conversations** under **Settings > Agents** to disconnect
conversation view from the agents, which also takes away the tools below.

## What agents can do in Lattice

Every agent gets the same tools. Claude Code has them through the session plugin. Codex and Antigravity have them through
an MCP server that Lattice adds to the sessions it starts, without changing their settings files. Codex has it in its
terminal and in conversation view, Antigravity only in conversation view. With them, an agent can:

- read recent terminal commands, open tabs and listed problems
- run a command in a terminal tab (such as a dev server) where you can watch output, type input and stop it
- start a new conversation with Claude Code, Codex or Antigravity when you ask for one, as if you had pressed plus and sent
  the first message
- open a file beside the conversation at a line, or show what changed in it
- read and interact with your open web tabs, using your existing sign-ins: find words, wait for them, click, type and
  scroll. On Windows it also drags and takes a picture of the screen, one thing, the whole page or the page at the size
  of a phone
- read the errors, warnings and failed requests of a web tab since the agent first used it, on Windows
- run JavaScript in a page of this computer, such as `http://localhost:3000`. Other addresses are refused
- draw and update a visual board for that session. A card on it can follow a terminal the agent opened, the checks of a
  pull request, or a helper or background command of the session, and Lattice then keeps its mark current. A card, step
  or bar can open a file or what changed in it, by the same rules as a link in the conversation. A question on it sends
  your choice to the agent as a message and runs nothing. A picture on it comes from the session's folders on this PC,
  never from the web or a network path, and a link that leads out of those folders is refused. Two pictures can be shown
  as before and after. Lattice keeps earlier versions of the board beside it, for you to look back at. The agent can't
  read or change them
- put its own work on the board all agents at the round table share, change it and take it away, and read everybody's.
  From each other session it reads there, it gets the agent, the title, the folder and the items, or the title and what
  Lattice shows it is doing. It gets only sessions that the round table of its own workspace shows, and it can't change
  the work of another agent
- close the web tabs and terminals it opened itself, until you click or type in one, pin it or use its address bar. Your
  own tabs stay open

Claude Code hears that its board still stands with every message, and Codex and Antigravity when Lattice starts,
resumes or takes over their session. Lattice tells Codex in the description of its tools and Antigravity in its system
prompt. Antigravity in its own terminal has none of these tools.

Access is limited to the session's workspace and never includes private tabs. Each agent asks for permission by its own
rules. Claude Code never asks about the board, which cannot change anything outside Lattice, or before it closes what it
opened. It always asks before it runs JavaScript in a page unless you made a rule that allows it. While an agent is using a web tab, its icon appears on
the tab and a stop button appears in the address bar.

A conversation an agent starts is yours. It opens in a tab behind the others, in the same workspace, with your account and
settings for new sessions. It sends nothing back and goes on when the first one ends. A step in the first conversation
leads to the new one, and **Started by** at the top of the new one leads back.

Lattice's request shows the agent, the folder and the whole message. You are not asked when the first conversation skips all
checks, when you allowed the tool before, or when an automatic mode decides for you, the same as for a command in a
terminal tab.

The new conversation asks first, or is read-only in Codex, when:

- your new sessions may do more than the conversation that asks, or Lattice can't tell
- its folder is not inside the folder of the conversation that asks. In WSL only the same folder counts as inside
- it is another agent, and your arguments for it in Lattice set more than its permissions, model and effort

It only plans if the first one only plans. If the first one skips all checks, the new one starts as your own would. Lattice
refuses to start another agent with an argument that asking first doesn't hold back, such as `--allowedTools` in Claude
Code or `--search` in Codex, and names it. Rules you saved in the agent's own settings apply as in any session.

The message can't begin with `/` or `!`, or have an `@` in front of a name, because Claude Code loads a file named that way
by itself. Email addresses are fine. A conversation can start three others until you write in it again, and one that an
agent started can't start any before you have written in it. A copy of a conversation keeps its count, a start that fails
doesn't use one up, and Lattice keeps count through a restart.

The plugin also tells Lattice when a voice call starts, is muted or ends. Claude Code runs the call itself: it uses the
microphone and speakers, and Lattice never handles the sound.

On a Claude Team or Enterprise account, a rule of your organisation passes some events over the plugin, and Claude Code
may say so in the session. Lattice respects the rule: you answer permission questions in the terminal, a blocked step has
no **Allow one more try**, and Claude isn't reminded of its board. Lattice still shows what the session does, what it
waits for and what it leaves running. A command you stop yourself in Claude Code's `/tasks` stays listed until your next
message.

On Windows, pages opened by [Playwright's MCP server](https://github.com/microsoft/playwright-mcp) open in Lattice when
Claude Code uses it. They share a **Playwright** layout (which closes with the last page) and an isolated profile without
your sign-ins. When Claude Code closes Playwright's browser, all pages of that session close. Standalone test runs that launch their own browser, such as `npx playwright test`, continue to open that
browser. Set `playwright_in_tabs` to `false` in the [settings file](settings.md) to disable this.

## Requests and alerts

Beacon's engine starts with Lattice and tracks the agents you connected in **Settings > Agents**. Only one engine runs at
a time: when the standalone Beacon app is open, Lattice connects to it and lets it handle alerts. Set `beacon_inside` to
`false` in the [settings file](settings.md) to use the standalone app only; running Claude Code sessions still appear in
Lattice, and you can answer them in Lattice while the Beacon app is open.

## Other apps

With the Slate or Duet mod on, that app connects over a named pipe that only your Windows account can open. It needs a
token that changes at every start. See [Connecting another program](connection.md).

## Terminals on Windows

Your shells and scripts, agents in terminals, and commands an agent runs in a tab, run in the keeper, a second
`lattice.exe` without a window, so they go on when Lattice restarts or crashes. Lattice starts it with the first terminal.
The keeper holds each terminal's screen and history in memory only and sends them again when Lattice is back. The values a
script takes from `tasks.json` stay in memory too: Lattice saves an open script without them. The keeper ends 30 seconds
after Lattice is gone if no terminal is left. When you close Lattice, it ends with its terminals.

Lattice and the keeper talk over a named pipe that only your Windows account can open, with a token that changes at every
start of the keeper. If the keeper can't start, a new terminal runs in Lattice itself and ends with it. If it stops
answering, the terminal says **No response** and offers **Try again** and **Stop session**.

With each terminal the keeper holds a note in memory. For an agent it says the session, its folder and account, whether you
read it as a conversation, and the address and key through which the agent reaches Lattice. Lattice opens the same address
again after a restart and accepts only that key, and the agent connects again within about four seconds.

If Lattice crashes while the keeper holds terminals, the keeper opens it again after two seconds. After a restart it
waits 30 seconds for Lattice first. It does this at most once in ten minutes, and never while Windows shuts down. If
Lattice doesn't stay open, the keeper says how many sessions are still running and offers **Open Lattice** and
**Stop sessions**. A terminal that was loading in two crashes isn't loaded a third time by itself: its tab offers
**Load anyway** and **Stop session**. If a Lattice is open that can't show the terminals, such as an older version, the
keeper says so and offers **Keep running** and **Stop sessions**.

After an update, the keeper of the version before goes on with its terminals until the last one ends. New terminals run in
the new version's keeper if it speaks another version of their messages, and in the same keeper if not. With two keepers,
the newest one that still holds a terminal opens Lattice again after a crash. A keeper that Lattice started as
administrator is only reached by a Lattice that runs as administrator.

Before Lattice resumes a session, by itself or because you ask, it checks that the first one is gone: the keeper has to
answer that it doesn't hold it, or be gone itself, and no program may still have it open. For that Lattice looks at the
agents running on the PC and in WSL, their commands, and the session files they use. If one has it open, Lattice says
**Session open elsewhere**. Without an answer, the tab says **No response**. In both cases it isn't opened a second time.
**Bring it here** asks the same question every second and opens the session once nothing has it open.

Sessions that Lattice drives without a terminal, such as a Codex conversation that you go on with in Lattice, run in Lattice
itself and end with it.

## Performance

Lattice is written in Rust and drawn on the GPU with [GPUI](https://www.gpui.rs). Animations stop while the
window is minimised.

Closing Lattice ends every agent, terminal and script, except Claude Code's background sessions. So it asks first while
something works, and can [stay in the tray until it is done](install.md#close). On Linux, a restart ends them too, because
they are child processes of Lattice there.
