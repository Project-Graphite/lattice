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

## Sessions

Lattice reads the session files each agent already keeps and never writes to them. A small index in
`%LOCALAPPDATA%\Lattice` (`~/.local/share/lattice` on Linux) makes later starts and searches fast. The conversations
themselves stay in the agents' own files.

## Conversations

A conversation also connects to the agent itself. For Claude Code, Lattice loads a small plugin for that one session. It
passes on text as it is written and sends your answers back, over a connection only your account can open. Claude Code
can also use it to:

- read the last commands of your terminals, the open tabs and the listed problems
- read and use the web pages you have open, signed in as you are
- run a command in a terminal tab, such as a dev server, where you can watch it, type into it and stop it
- draw the board of its own session

It only reaches the workspace its session is in, and never a private tab. The same permission rules apply as for its other
tools, except for the board, which changes nothing outside Lattice. While it uses a page, its icon is on the tab and a
button in the page's bar stops it.

On Windows, pages from [Playwright's MCP server](https://github.com/microsoft/playwright-mcp) open in Lattice when Claude
Code uses it there. They share a layout named **Playwright**, which closes with the last page, and a profile of their own
without your sign-ins. A test run that starts its own browser, such as `npx playwright test`, still opens that browser.
Set `playwright_in_tabs` to `false` in the [settings file](settings.md) to turn this off.

Codex and Antigravity run as `codex app-server` and `agy acp` while their session is in the conversation, without the
board and the tools above. All three agents are the programs on your PC, with the sign-in they already have. Turn off
**Live conversations** in **Settings > Agents** to disconnect conversations from the agents.

## Requests and alerts

Beacon's engine starts with Lattice and listens for the agents you connected in **Settings > Agents**. Only one engine runs
at a time: while the Beacon app is open, Lattice uses that one and leaves the alerts to it. Set `beacon_inside` to `false`
in the [settings file](settings.md) to use only the app. Running Claude Code sessions still show up, but you can answer
them in Lattice only while the app is open.

## Other apps

With the Slate or Duet mod on, that app connects over a named pipe that only your Windows account can open. It needs a
token that changes at every start. See [Connecting another program](connection.md).

## Performance

Lattice is one process written in Rust and drawn on the GPU with [GPUI](https://www.gpui.rs). Animations stop while the
window is minimised.
