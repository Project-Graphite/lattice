# How Lattice works

```mermaid
flowchart LR
    F[Agents' own files] -- read only --> I[Session index]
    B[Beacon, inside Lattice or its own app] -- live state and requests --> L[Lattice]
    I --> L
    L -- ConPTY --> A[Claude Code, Codex, Antigravity, shells]
    A <-- live conversation --> L
    L -- HTTPS --> S[Strata]
    L <-- local pipe --> T[Slate, Duet]
```

Lattice reads the session files each agent already keeps and never writes to them. A small index in
`%LOCALAPPDATA%\Lattice` remembers what was read, so later starts only read what changed, and
which words were said in which message, to search them. The conversations themselves stay in the agents' own
files. On Linux that folder is `~/.local/share/lattice`.

A conversation also connects to the agent itself, for what isn't in those files yet. Claude Code loads a small plugin
that Lattice hands it for that one session: it passes on the words as they are written and brings your answer to a
request back, over a connection that only your account can open. Through it, Claude Code can also read the last
commands of your terminals, the open tabs and the problems, and read and use the web pages you have open, signed in
as you are. It only reaches the workspace its session is in, never a private tab, and it asks by the same permission
rules as for its other tools. While it uses a page, its icon stands on the tab and its name in the page's bar, with a
button that stops it from using that page. It can also run a command in a terminal tab instead of out of sight, such as
a dev server, where you can watch it, type into it and stop it. Your rules for its shell commands count there too. It
draws the board of its own session through the same plugin, without asking, because that changes nothing outside Lattice.

On Windows, the pages of [Playwright's MCP server](https://github.com/microsoft/playwright-mcp) open in Lattice when
Claude Code uses it there, instead of in a browser window of their own. They stand together in a layout named **Playwright** in
the workspace of the session, which goes when the last of them is closed. They have a profile of their own, so nothing you
are signed in to is within its reach. A test run that starts its own browser, such as `npx playwright test`, still opens
that browser. Set `playwright_in_tabs` to `false` in the [settings file](settings.md) to go without this.

Codex and Antigravity have no board and none of these tools. They run as `codex app-server` and `agy acp` while their
session is in the conversation. All three are the programs on your PC, with the sign-in they already have. Switch
**Live conversations** off in **Settings > Agents** to go without it.

Beacon's engine starts with Lattice and listens for the agents you connected in **Settings > Agents**.
Only one engine runs at a time: when the Beacon app is open, Lattice uses that one and leaves the
alerts to it, and when the app closes, Lattice takes over. Set `beacon_inside` to `false` in the
[settings file](settings.md) to leave it to the app alone: running Claude Code sessions still show
up, but they can't be answered from here while the app is closed.

With the Slate or Duet mod on, that app connects over a named pipe that only your Windows account can open and that
asks for a token, new at every start. [Connecting another program](connection.md) describes it.

It is one process written in Rust and drawn on the GPU with [GPUI](https://www.gpui.rs). Nothing
animates while the window is minimized.
