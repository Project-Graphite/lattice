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
- open a file beside the conversation at a line, or show what changed in it
- read and interact with your open web tabs, using your existing sign-ins: find words, wait for them, click, type and
  scroll. On Windows it also drags and takes a picture of the screen, one thing, the whole page or the page at the size
  of a phone
- read the errors, warnings and failed requests of a web tab since the agent first used it, on Windows
- run JavaScript in a page of this computer, such as `http://localhost:3000`. Other addresses are refused
- draw and update a visual board for that session. A card on it can follow a terminal the agent opened or the checks of a
  pull request, and Lattice then keeps its mark current
- close the web tabs and terminals it opened itself, until you click or type in one, pin it or use its address bar. Your
  own tabs stay open

Access is limited to the session's workspace and never includes private tabs. Each agent asks for permission by its own
rules. Claude Code never asks about the board, which cannot change anything outside Lattice, or before it closes what it
opened. It always asks before it runs JavaScript in a page unless you made a rule that allows it. While an agent is using a web tab, its icon appears on
the tab and a stop button appears in the address bar.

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

Your shells and scripts, and commands an agent runs in a tab, run in the keeper, a second `lattice.exe` without a window,
so they go on when Lattice restarts or crashes. Lattice starts it with the first terminal. The keeper holds each
terminal's screen and history in memory only and sends them again when Lattice is back. The values a script takes from
`tasks.json` stay in memory too: Lattice saves an open script without them. The keeper ends 30 seconds after Lattice is
gone if no terminal is left. When you close Lattice, it ends with its terminals.

Lattice and the keeper talk over a named pipe that only your Windows account can open, with a token that changes at every
start of the keeper. If the keeper can't start, a new terminal runs in Lattice itself and ends with it. If it stops
answering, the terminal says **No response** and offers **Try again** and **Stop session**.

If Lattice crashes while the keeper holds terminals, the keeper opens it again after two seconds. After a restart it
waits 30 seconds for Lattice first. It does this at most once in ten minutes, and never while Windows shuts down. If
Lattice doesn't stay open, the keeper says how many sessions are still running and offers **Open Lattice** and
**Stop sessions**. A terminal that was loading in two crashes isn't loaded a third time by itself: its tab offers
**Load anyway** and **Stop session**. If a Lattice is open that can't show the terminals, such as an older version, the
keeper says so and offers **Keep running** and **Stop sessions**.

After an update, the keeper of the version before goes on with its terminals until the last one ends. New terminals run in
the new version's keeper if it speaks another version of their messages, and in the same keeper if not. With two keepers,
the newest one that still holds a terminal opens Lattice again after a crash. A keeper that
Lattice started as administrator is only reached by a Lattice that runs as administrator.

Agents that Lattice starts run in Lattice itself. An agent whose command you type runs in your shell and goes on with it.
Before Lattice resumes a session, it checks that no program still has it open: the agents running on the PC and in WSL,
their commands, and the session files they use. If one does, or if the keeper doesn't answer, the session isn't opened a
second time.

## Performance

Lattice is written in Rust and drawn on the GPU with [GPUI](https://www.gpui.rs). Animations stop while the
window is minimised.

Agents and the commands they run in tabs are child processes of Lattice and end with it, except Claude Code's background
sessions. On Linux, so are your terminals and scripts. Closing Lattice ends all of them, so it asks first while something
works, and can [stay in the tray until it is done](install.md#close).
