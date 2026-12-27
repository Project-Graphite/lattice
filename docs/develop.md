# Work on Lattice

```powershell
cargo run
cargo test
cargo clippy --all-targets -- -D warnings
.\scripts\notices.ps1
.\scripts\setup.ps1
```

`notices.ps1` rewrites the third-party notices and has to run after a dependency changes. `setup.ps1`
makes the setup file in `dist`. Pushing a tag such as `v0.2.0`, with the version from `Cargo.toml`,
builds and publishes a release with the tag's message as its notes.

Set `LATTICE_DATA` to a folder to keep a test run away from your own settings and tabs, and
`BEACON_HOME` to another to give it its own Beacon engine.

| Path | What it is |
|---|---|
| `src/agents/` | Reads each agent's sessions, conversations, usage, limits, models and permission modes, and starts them |
| `src/direct/`, `src/socket.rs`, `assets/claude/` | The live connection of a conversation: Claude Code's plugin and the socket it talks through, the Codex and Antigravity protocols, and how each agent copies a session and answers a side question |
| `src/board.rs`, `src/ui/session/board.rs` | The board beside a conversation: what stands on it, where it is kept and how it is drawn |
| `src/setup/` | What each agent is set up with: reads it and changes it through the agent's own program |
| `src/terminal/` | The terminal: ConPTY, screen, keys, links, the marks beside commands, selecting in an agent's prompt and reading what it asks |
| `src/ui/`, `src/ui/parts.rs` | The window, panels and tabs, and the small pieces they share |
| `src/ui/viewer/` | The editor: text, history, conflicts, formats, tables, images and hex |
| `src/office/`, `assets/office/` | Reads Word, PowerPoint and Excel files and draws them as pages |
| `src/lsp/` | Finds language servers and a project's own Prettier, starts them and talks to them |
| `src/files/`, `src/finder.rs`, `src/search.rs` | File operations and safe writing, finding files by name, searching inside them |
| `src/ui/workspace/`, `src/docks.rs` | What a workspace keeps, which panel sits where, and dragging between windows |
| `src/scopes.rs`, `src/ui/windows.rs`, `src/ui/desk.rs` | Which workspace a session belongs to, the open windows, and what each window shows |
| `src/panes.rs`, `src/groups.rs` | How the window splits and where a dragged tab lands; what a group holds |
| `src/councils.rs`, `src/councils/` | Which running agents another session started, found from the processes of this computer |
| `src/seats.rs` | Who sits at the round table and at its bar, and each session's helpers |
| `src/ui/play.rs`, `src/ui/toss.rs` | The paper ball and what the characters do about it, and how something is picked up, thrown and bounces |
| `src/installing.rs` | The official install command of each agent, its sign-in, and whether it is signed in |
| `src/live.rs` | Running sessions, from Beacon or from Claude Code's own files |
| `src/beacon.rs` | Runs Beacon's engine inside Lattice and talks to it |
| `src/alerts.rs`, `src/risk.rs`, `src/away.rs` | What to alert about, which requests can destroy something, alerts to a phone |
| `src/shortcut.rs`, `src/autostart.rs`, `src/tray.rs`, `src/frame.rs` | The shortcut that works everywhere, starting by itself, the tray icon and window placement |
| `src/linux/`, `src/system.rs` | What differs between Windows and Linux: each file in `src/linux/` stands in for the one of the same name |
| `src/worktime.rs` | How long agents worked and waited, from Beacon's history |
| `src/remote.rs` | The local pipe that Slate and Duet connect to |
| `src/discord.rs` | Tells the Discord app what your profile shows |
| `src/features.rs`, `src/custom.rs`, `src/mods.rs` | The features that can be switched off, your changes, and the mod format |
| `src/shared_mods.rs` | What Lattice gives the mods of every Graphite app, and how their views, answers and notices are read |
| `src/ask.rs`, `src/versions.rs`, `assets/briefs/` | Asking an agent for a mod or a change, and swapping versions with a way back |
| `src/updates.rs` | Looks for a new release, downloads it and checks it |
| `examples/mods/` | Two mods to start from |
| `src/strata.rs`, `src/git.rs` | The clients for Strata and Git |
| `src/browsers.rs` | Finds installed browsers and their profiles, bookmarks and history |
| `src/extensions.rs` | Finds the extensions of installed browsers and keeps the copies that run in web tabs |
| `src/build_output.rs` | Reads the problems that compilers, linters and tests print |
| `src/log_text.rs`, `src/pictures.rs` | Takes terminal codes out of a program's output, and takes page screenshots and program icons |
| `assets/` | The icon, the themes and licence texts that packages leave out |
| `scripts/`, `scripts/linux/` | Builds, installs, makes the setup file, the Linux archive and the third-party notices |
