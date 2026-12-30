# Lattice's settings file

The Settings page covers the most common options. Every setting is also stored in `settings.json` inside
`%LOCALAPPDATA%\Lattice` (Windows) or `~/.local/share/lattice` (Linux). Open it under **Settings > General > Settings
file** with **Open settings.json**.

- Changes apply as soon as you save in Lattice, or when you return to Lattice after editing in another app.
- Omitted settings use their defaults and are written back the next time Lattice saves.
- If the file is invalid, Lattice reports the error and keeps your previous settings. Changing anything on the Settings
  page moves the invalid file to `settings.json.bad` and writes a fresh one.
- If the file is invalid on startup, Lattice also moves it to `settings.json.bad` and restores the backup from the last
  update (or defaults if none exists).

Restarting has no setting. You choose between **Restart when idle** and **Restart now** in the
[update banner](install.md#update). The same goes for closing: while something works, you choose between
**Keep running** and **Stop and close** [when you close Lattice](install.md#close).

## Only in the file

| Setting | Default | What it does |
| --- | --- | --- |
| `reuse_preview_tabs` | `true` | Files, diffs and past sessions you only preview share one tab. Links always open in tabs of their own |
| `playwright_in_tabs` | `true` | When Claude Code uses Playwright's MCP server, its pages open in Lattice in their own layout. Applies to new sessions. Windows only |
| `terminal_history` | `5000` | How many lines of output each terminal keeps. More lines use more memory |
| `editor.indent_guides` | `true` | Shows vertical lines at each indent level |
| `editor.sticky_headers` | `true` | Keeps the current function or class at the top while you scroll |
| `editor.line_numbers` | `true` | Shows line numbers |
| `editor.auto_close` | `true` | Adds the closing bracket or quote as you type |
| `editor.brackets` | `true` | Colours brackets by depth |
| `beacon_inside` | `true` | Runs Beacon inside Lattice when the standalone Beacon app is closed. When off, running Claude Code sessions still appear, and you answer requests in Lattice only while the Beacon app is open (otherwise in the terminal) |
| `language.servers` | `{}` | Your own [language servers](#language-servers) |

The editor's switches are also in the **…** menu of an open file.

Beacon keeps two settings in `config.json`, in `%LOCALAPPDATA%\Beacon` on Windows or `~/.local/share/beacon` on
Linux, and reads them when it starts. If the file doesn't exist, create it with only the lines you want:

| Setting | Default | What it does |
| --- | --- | --- |
| `stall_minutes` | `10` | A working session shows **No response** after this many minutes without activity. Sessions waiting for their own background work are not counted |
| `clear_finished_minutes` | `10` | Clears finished sessions from the list after this many minutes. `0` keeps them |

## Also on the Settings page

| Setting | Default | What it does |
| --- | --- | --- |
| `appearance` | `"system"` | `"system"`, `"dark"` or `"light"` |
| `theme` | `"soft_graphite"` | Colour theme: `"graphite"`, `"soft_graphite"`, `"black"` (true black for OLED screens), `"fog"`, `"workbench"`, `"lamplight"`, `"moss"`, `"dusk"`, `"patrol"`, `"paper"`, `"void_cyan"`, `"ember"` (both true black too), `"reef"`, `"arcade"`, `"lime"`, `"catppuccin"`, `"gruvbox"`, `"nord"`, `"tokyo_night"`, `"high_contrast"`, `"signal"` (for red-green colour blindness) or `"own"` (custom). Each has dark and light versions |
| `own_theme` | `{ "dark": { "background": "#11161D", "accent": "#7FB4D8" }, "light": { "background": "#F2F5F8", "accent": "#2A5C80" } }` | Background and accent colours for your custom theme; Lattice derives all other colours from them |
| `your_messages` | `null` | Background colour for your messages, such as `"#50505A"`. `null` uses the theme default. A colour that neither light nor dark text can be read on is shown a little lighter or darker |
| `your_words` | `null` | Text colour for your messages. `null` picks a readable colour automatically. A colour that is hard to read on the background is shown lighter or darker, and **Settings > Look** says so. Links, quotes, lists and tables in your messages follow it |
| `accent` | `"of_the_theme"` | Accent colour for buttons, links, highlights and your messages: `"of_the_theme"`, `"graphite"`, `"frost"`, `"sage"`, `"steel"`, `"iris"`, `"rose"`, `"clay"` or `"amber"` |
| `corners` | `"usual"` | Corner style: `"sharp"`, `"usual"` or `"round"` |
| `icons` | `"lucide"` | Side bar icon set: `"lucide"` or `"material"` (Google Material Symbols) |
| `file_icons` | `"usual"` | File and folder icons: `"usual"` (one colour) or `"material"` (the coloured icons of the Material Icon Theme for VS Code) |
| `compact` | `false` | Uses tighter spacing in the side bar, status bar, start page and session list |
| `layout` | `"automatic"` | How a window is arranged: `"automatic"` follows its shape, `"wide"` keeps panels beside your work, `"tall"` puts them below it |
| `motion` | `"usual"` | Animations: `"off"`, `"calm"`, `"usual"` or `"lively"`. Disabled when your system requests reduced motion |
| `working_mark` | `"lap"` | Activity indicator for a working agent: `"lap"`, `"sweep"`, `"breath"` or `"bars"` |
| `code_font` | `null` | Font for terminals, code and files. Set to `null` for the default, or name any installed monospace font |
| `zoom` | `100` | Window zoom in percent, from `50` to `200` |
| `shell` | `null` | The shell for new terminals. `null` uses the default |
| `terminal_font_size` | `13.0` | Terminal text size, from `8` to `28` |
| `terminal_line_spacing` | `1.0` | Terminal line spacing, from `1.0` to `1.6` |
| `terminal_cursor` | `"block"` | Terminal cursor: `"block"`, `"bar"` or `"underline"`. Programs can override it |
| `conversation_first` | `false` | Opens new sessions, and sessions you continue, in the conversation instead of the terminal |
| `live_view` | `true` | Connects conversation view directly to the agent to stream replies, answer requests and change models; when off, shows saved history only and offers no voice calls. Changes apply on next start for open Claude Code and Antigravity sessions. When on, each Antigravity terminal runs standalone (not via shared `agy server`) so sessions can switch between terminal and conversation view |
| `tell_open_file` | `true` | Shares the open file and selected lines with the agent beside a conversation or Claude Code terminal. Click the eye icon to exclude it |
| `ctrl_enter_sends` | `false` | When on, `Ctrl+Enter` sends a message and `Enter` starts a new line. When off, `Enter` sends it and `Ctrl+Enter` sends it immediately, even during a turn |
| `conversation_text_size` | `14.0` | Conversation text size, from `10` to `32` |
| `conversation_line_spacing` | `1.6` | Conversation line spacing, from `1.0` to `2.4` |
| `editor.text_size` | `13.0` | Editor text size, from `8` to `32` |
| `editor.word_wrap` | `false` | Wraps long lines |
| `editor.whitespace` | `false` | Shows spaces and tabs |
| `editor.blame` | `false` | Shows who last changed the current line |
| `editor.minimap` | `false` | Shows a small overview of the file beside the text |
| `editor.autosave` | `"after_pause"` | Saves files automatically: `"off"`, `"after_pause"` or `"on_leave"`. The word beside **Save** at the top of a file opens the same choice. Lattice's settings and the files of your mods are always saved by hand |
| `editor.autosave_moved` | `true` | Managed by Lattice: remembers that `"off"` from before autosave was the default has been changed once. Turn autosave off again and it stays off |
| `editor.save_before_claude` | `true` | Saves unsaved files before a Claude Code session started in Lattice reads or changes them, and all unsaved files in its folder before it searches or runs a command. Requires `live_view` |
| `language.format_on_save` | `false` | Formats files when you save, but not on autosave |
| `language.organise_on_save` | `false` | Sorts imports and removes unused ones when you save, but not on autosave |
| `language.inlay_hints` | `false` | Shows types and parameter names in the code |
| `language.code_lens` | `false` | Shows how often each item is used |
| `agent_args` | `{}` | Extra arguments for `"claude"`, `"codex"` and `"antigravity"`, each a list |
| `trust_folders` | `false` | Answers yes when Claude Code, Codex or Antigravity asks whether to trust the folder a session starts in, for every account and in WSL. It also allows files that `CLAUDE.md` imports from outside the folder and trusts the project's own hooks in Codex, so code and commands a project brings along can run without asking. Permissions during a session stay as they are. Rules of your organization and folders you declined stay as they are. Claude Code still asks in your home folder and at the top of a drive, and any agent still asks when you start it by typing its command in a terminal. Turning it off takes back nothing that Claude Code or Codex saved |
| `status_line` | `false` | Shows the model, context and plan limits under the prompt of Claude Code sessions started in Lattice. Your own status line, in Claude Code's or the project's settings, takes priority |
| `open_started` | `false` | Opens Claude Code and Codex sessions started outside Lattice in a background tab |
| `keep_closed` | `false` | Keeps working agents and their tasks running without asking when you close a tab. When you close Lattice, it asks whether to wait for them |
| `keep_awake` | `false` | Prevents the PC from sleeping while an agent or its tasks are running. The display can still turn off |
| `sleep_after` | `"hour"` | Puts idle Claude Code sessions to sleep while keeping their tabs: `"never"`, `"half_hour"`, `"hour"` or `"three_hours"`. Requires `live_view`. Sessions with pending work or a scheduled wake-up stay awake |
| `companions` | `"nobody"` | Animated companions along the bottom of the window while sessions run: `"nobody"`, `"characters"` (round table agents), `"bears"`, `"pups"`, `"cats"`, `"foxes"`, `"bunnies"`, `"penguins"` or `"mixed"` |
| `table_place` | `"plain"` | Where the round table stands: `"plain"`, `"library"`, `"garden"` or `"space"` |
| `table_toy` | `"paper_ball"` | The toy on the round table: `"paper_ball"`, `"paper_plane"`, `"rubber_ball"` or `"balloon"` |
| `notify_needs_you` | `true` | Notifies you when a session needs you |
| `notify_finished` | `false` | Notifies you when a session finishes |
| `sounds` | `false` | Plays a sound with notifications |
| `pill` | `"while_working"` | When the floating pill is shown: `"while_working"`, `"when_needed"`, `"always"` or `"never"` |
| `pill_opens` | `"on_click"` | How the pill opens: `"on_click"` or `"on_hover"` |
| `pill_size` | `"medium"` | Pill size: `"small"`, `"medium"` or `"large"` |
| `pill_place` | `"where_dragged"` | Pill position: `"where_dragged"`, `"top_left"`, `"top"`, `"top_right"`, `"bottom_left"`, `"bottom"` or `"bottom_right"` |
| `pill_compact` | `false` | Shows only marks and counts in the pill, and one line for each session in its panel |
| `pill_look` | `"solid"` | Pill look: `"solid"`, `"clear"` for no background, or `"edge"` for a tab at the edge of the screen |
| `pill_opacity` | `60` | How visible the pill is while nothing needs you, in percent from `10` to `100` |
| `pill_signal` | `"label"` | What the pill does when an agent needs you: `"colour"`, `"pulse"`, or `"label"` for the pulse and the session's name |
| `pill_repeat_seconds` | `60` | Seconds until the pulse repeats while an agent waits. `0` never repeats it |
| `pill_label_seconds` | `4` | Seconds the session's name stays beside the pill |
| `pill_stays_open` | `false` | Keeps the panel open while agents work, without taking the focus |
| `pill_reveals` | `false` | Shows the hidden pill when you point at its place on the edge of the screen |
| `pill_over_games` | `false` | Shows the pill over full-screen apps |
| `pill_avoids` | `[]` | Screens where the pill is not placed |
| `shortcut` | `"ctrl-alt-space"` | The global shortcut that opens the pill. `null` turns it off |
| `keep_running` | `false` | Keeps Lattice in the tray every time you close the window, without asking. When off, Lattice [asks while something works](install.md#close) |
| `links_in` | `"lattice"` | Where links open: `"lattice"`, `"windows"` (your default browser), or a browser chosen under **Settings > Web** |
| `start_page` | `true` | Shows the start page in new web tabs instead of your home page |
| `home_page` | `"https://www.google.com"` | Home page URL |
| `bookmark_bar` | `null` | The bookmark bar in web tabs: `"always"`, `"start_page"` to show it only there, or `"never"`. `null` shows it once you have bookmarks |
| `suggest_from` | `[]` | Browser profiles whose bookmarks and history provide address suggestions |
| `extensions` | `[]` | Browser extensions enabled in web tabs, each given as its folder path in the browser profile. Windows only |
| `pages_in_sonar` | `false` | Shows the sound of web pages as Lattice in SteelSeries Sonar. Page sound is then less isolated from the rest of the browser. Applies after you restart Lattice. Windows only |
| `strata_url` | `"https://strata.project-graphite.com"` | URL of your Strata instance |
| `folders` | `[]` | Folders shown first in the list |
| `workspaces.keep_apart` | `true` | Shows only a workspace's own sessions, agents, groups, alerts and folders. With `false`, every workspace shows everything, unless you choose **Only this workspace's sessions** in its menu |
| `workspaces.shared` | `[]` | What all workspaces still share: `"groups"`, `"recent_alerts"`, `"folders"`, `"search"` and `"table"` for the round table |
| `workspaces.strip` | `"layouts"` | The top bar of the window: `"layouts"` of the workspace on screen, `"workspaces"` for every workspace and layout in the window, or `"hidden"` |
| `workspaces.alerts` | `"needs_you"` | Alerts from workspaces that are not on screen: `"needs_you"` when an agent there needs you, `"everywhere"` for all alerts, `"on_screen"` for none |
| `check_updates` | `true` | Checks for new versions automatically |

## Kept by other parts of Lattice

| Setting | Default | What it does |
| --- | --- | --- |
| `fetch_by_itself` | `false` | Fetches from the remote automatically in the background (also configurable in the Git panel) |
| `language.trusted` | `{}` | Folders where you allowed or denied language servers |
| `discord.agents` | `true` | Shows active agents on Discord when the Discord mod is enabled. Configure this and the nine settings below under **Customise > Mods** |
| `discord.models` | `false` | Shows active agent models |
| `discord.tokens` | `false` | Shows today's token usage |
| `discord.time` | `true` | Shows how long Lattice has been open |
| `discord.pictures` | `true` | Shows the Lattice icon with a status badge while an agent is working or waiting |
| `discord.link` | `true` | Adds a link button to Lattice's page (visible to others, hidden on your own profile) |
| `discord.folder` | `false` | Shows the open folder name |
| `discord.branch` | `false` | Shows the Git branch of a session in that folder |
| `discord.title` | `false` | Shows the title of the session that has worked the longest |
| `discord.only_at_work` | `false` | Hides Discord status when no agent is working or needs you |
| `custom.off` | `[]` | Features disabled in **Customise** |
| `custom.built_in_mods` | `[]` | Built-in mods enabled in **Customise** |
| `custom.duet_apart` | `true` | Managed by Lattice: keeps Duet's toggle separate from Slate's |
| `custom.mods` | `{}` | Custom mods and their approved permissions |
| `custom.rail` | `[]` | Icon order in the side bar |
| `custom.areas` | `{}` | Panel positions: `"left"`, `"right"`, `"bottom"` or `"hidden"` |
| `custom.ends` | `{}` | Side bar icons placed at the `"top"` or `"bottom"` |
| `custom.shortcuts` | `{}` | Customised keyboard shortcuts |

## Shared with the other Graphite apps

On Windows, Lattice, Beacon, Duet and Slate share the screen, position and display time of notifications. The settings are in `%LOCALAPPDATA%\Graphite\notifications.json`, and [the notifications page](https://github.com/Project-Graphite/modules/tree/main/notifications#settings) describes it.

## Language servers

Lattice finds common language servers automatically. To add another one, or one in a different location, give
it a name, a command and the file extensions it handles:

```json
"language": {
  "servers": {
    "my-server": { "command": ["my-language-server", "--stdio"], "extensions": ["abc"] }
  }
}
```

It replaces the default server for those files. Like any other server, it starts only after you trust the
folder.
