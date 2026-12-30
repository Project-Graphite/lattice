# Working on Lattice

```powershell
cargo run
cargo test
cargo clippy --all-targets -- -D warnings
.\scripts\notices.ps1
.\scripts\setup.ps1
.\scripts\file-icons.ps1
```

Run `notices.ps1` after changing dependencies to regenerate the third-party notices. `setup.ps1`
builds the Windows installer in `dist`. Pushing a tag matching the version in `Cargo.toml` (such as
`v0.2.0`) builds and publishes a release using the tag message as the release notes.
`file-icons.ps1 -Version 5.41.0` fetches that version of the Material Icon Theme and rewrites the icons and
names in `assets/file-icons`; nothing is fetched while Lattice is built or runs.

Set `LATTICE_DATA` to isolate a test run from your settings and tabs, and set `BEACON_HOME` to give
it its own Beacon engine. The keeper of such a run ends 30 seconds after its Lattice, with its terminals, and never opens
Lattice again.

On Windows, `lattice.exe --keepers` returns the number of sessions that are still running as its exit code, and
`lattice.exe --stop-keepers` stops them. The uninstaller uses both.

| Path | What it is |
|---|---|
| `src/agents/` | Reads each agent's sessions, conversations, usage, limits, models and permission modes, and starts them |
| `src/direct/`, `src/socket.rs`, `assets/claude/` | Live conversation connections: Claude Code's plugin and socket, Codex and Antigravity protocols, session copying and side questions |
| `assets/tools.json`, `src/tools.rs`, `src/tools/`, `src/ui/session/desk.rs` | The tools every agent gets, described once: Claude Code's plugin and the MCP server for Codex and Antigravity both read them |
| `src/ui/web/agent.rs`, `src/ui/web/input.rs`, `src/engine/watch.rs` | How an agent reads and uses a web tab: page text, mouse and keyboard input, and the page's log |
| `src/board.rs`, `src/board/`, `src/ui/session/board.rs`, `src/ui/session/board/`, `src/ui/session/following.rs`, `src/ui/session/figures.rs` | Visual board beside a conversation: data model, storage, folding, comments, answers, pictures, two pictures compared, earlier versions, the shared board of the round table, keyboard, cards that open a file or follow a terminal, pull request, helper or background command, and rendering |
| `src/setup/` | Reads and updates each agent's configuration through the agent's CLI |
| `src/terminal/` | Terminal emulation: ConPTY, screen buffer, input, links, command markers, prompt selection and question detection |
| `src/keeper/`, `src/terminal/kept.rs`, `src/ui/session/kept.rs`, `src/ui/workspace/returning.rs` | The process that keeps terminals running while Lattice restarts, its messages, and how sessions return to their tabs (Windows) |
| `src/screen/` | A terminal's screen as text that another terminal can read back (Windows) |
| `src/ui/`, `src/ui/parts.rs` | Main window, panels, tabs and shared UI components |
| `src/ui/viewer/` | Code and file viewer: text, history, conflicts, formats, HTML pages, tables, images and hex |
| `src/pages.rs`, `src/ui/viewer/html.rs`, `src/engine/sealed.rs` | An HTML file shown as a page: which files it may read, its web view, and what shuts it in |
| `src/office/`, `assets/office/` | Reads and renders Word, PowerPoint and Excel files as pages |
| `src/lsp/` | Discovers, starts and communicates with language servers and project Prettier installations |
| `src/files/`, `src/finder.rs`, `src/search.rs` | File operations, safe saving, filename search and full-text search |
| `src/ui/workspace/`, `src/docks.rs` | Workspace state, panel docking and cross-window dragging |
| `src/scopes.rs`, `src/ui/windows.rs`, `src/ui/desk.rs` | Session-to-workspace mapping, open windows and active workspace state |
| `src/panes.rs`, `src/groups.rs` | Split pane layout, tab drop targets and session groups |
| `src/councils.rs`, `src/councils/` | Detects child agents started by another session from running processes |
| `src/seats.rs` | Round table seating and per-session helpers |
| `src/ui/table.rs`, `src/ui/table/` | Round table page: tables, places, the work that crosses a table, and the board agents share |
| `src/ui/play.rs`, `src/ui/toss.rs` | Round table physics: throwing, shaking and stacking characters, toys, knocks and character reactions |
| `src/ui/companions.rs`, `src/ui/companions/` | Companions along the bottom of the window and how the pets are drawn |
| `src/installing.rs` | Official install commands, sign-in flows and sign-in status for each agent |
| `src/live.rs` | Live session state from Beacon or Claude Code's files |
| `src/beacon.rs` | Embedded Beacon engine and client |
| `src/alerts.rs`, `src/risk.rs`, `src/away.rs` | Alert rules, destructive-command detection and away alerts to your phone |
| `src/shortcut.rs`, `src/autostart.rs`, `src/tray.rs`, `src/tray_menu.rs`, `src/frame.rs` | Global shortcut, autostart, system tray icon and window placement |
| `src/ui/restarting.rs`, `src/ui/session/at_rest.rs` | What counts as work, and waiting for it before Lattice restarts or closes |
| `src/linux/`, `src/system.rs` | Platform layer for Windows and Linux: each file in `src/linux/` replaces the matching file on Linux |
| `src/worktime.rs` | Working and waiting time totals from Beacon's history |
| `src/remote.rs` | Local named pipe server for Slate and Duet |
| `src/discord.rs` | Discord Rich Presence integration |
| `src/features.rs`, `src/custom.rs`, `src/mods.rs` | Optional features, user customisations and the Lattice mod format |
| `src/shared_mods.rs` | Host integration for shared Graphite mods: state, views, responses and notifications |
| `src/ask.rs`, `src/versions.rs`, `assets/briefs/` | Asking an agent to build a mod or custom Lattice build, and switching builds with rollback |
| `src/updates.rs` | Release checks, update downloads and verification |
| `examples/mods/` | Example mods to start from |
| `src/strata.rs`, `src/git.rs` | Strata and Git clients |
| `src/browsers.rs` | Installed browser discovery, profiles, bookmarks and history |
| `src/bookmarks.rs`, `src/bookmarks/sources.rs` | Lattice's own bookmarks, and reading them from Chromium and Firefox profiles |
| `src/extensions.rs` | Installed browser extension discovery and copies used in web tabs |
| `src/mixer.rs`, `src/mixer/starts.rs` | Names the sound of Lattice, its pages and its agents in the Windows volume mixer and in SteelSeries Sonar |
| `src/build_output.rs` | Parses errors and warnings from compilers, linters and test runners |
| `src/log_text.rs`, `src/pictures.rs` | Strips ANSI escape codes from output, captures page screenshots and extracts app icons |
| `assets/` | App icon, themes and third-party licence texts |
| `assets/themes/` | One file for each colour theme. A new one also needs a line in `themes!` in `src/settings.rs` and its name in `docs/settings.md`; `cargo test theme` lists every colour that breaks a rule |
| `scripts/`, `scripts/linux/` | Build, install, packaging and third-party notice scripts for Windows and Linux |
