# Lattice's settings file

The Settings page holds what people often change. Everything is also in one file, `settings.json`, in
`%LOCALAPPDATA%\Lattice` (on Linux in `~/.local/share/lattice`). Open it with **Settings > General >
Open the settings file**.

Lattice uses the file as soon as you save it in Lattice. If you change it in another program, Lattice
reads it when you come back to its window. When the file has a mistake, Lattice says where and keeps the
settings it had. If you then change something on the Settings page, the file with the mistake is renamed
to `settings.json.bad` and a new one is written. When the mistake is there as Lattice starts, it says
where, renames the file in the same way and starts with the copy it kept at the last update, or with the
usual settings when there is none.

A line you leave out has its usual value, and Lattice adds it again the next time it saves the file.

## Only in the file

| Setting | Usual value | What it does |
| --- | --- | --- |
| `reuse_preview_tabs` | `true` | Files, diffs, past sessions and links you only look at share one tab |
| `playwright_in_tabs` | `true` | The pages of Playwright's MCP server open in Lattice, in a layout of their own, when Claude Code in Lattice uses it. Counts for sessions you start afterwards. Windows only |
| `terminal_history` | `5000` | How many lines a terminal remembers after they scroll away. More lines use more memory |
| `editor.indent_guides` | `true` | Thin lines that show how far the text is indented |
| `editor.sticky_headers` | `true` | The function or class you are in stays at the top while you scroll |
| `editor.line_numbers` | `true` | Numbers beside the lines |
| `editor.auto_close` | `true` | Typing an opening bracket or quote adds the closing one |
| `editor.brackets` | `true` | Brackets have a colour for how deep they are |
| `beacon_inside` | `true` | Runs Beacon inside Lattice when the Beacon app is closed. Without it, running Claude Code sessions show up but can't be answered here |
| `language.servers` | `{}` | Your own [language servers](#language-servers) |

The editor's switches are also in the **…** menu of an open file.

Beacon keeps two times in its own file, `config.json` in `%LOCALAPPDATA%\Beacon` (on Linux in
`~/.local/share/beacon`). It reads them when it starts. If the file isn't there, create it with only the lines you want:

| Setting | Usual value | What it does |
| --- | --- | --- |
| `stall_minutes` | `10` | A working session that says nothing for this long counts as stalled. One that only waits for its own background work doesn't |
| `clear_finished_minutes` | `10` | A finished session leaves the list after this long. `0` keeps it |

## Also on the Settings page

| Setting | Usual value | What it does |
| --- | --- | --- |
| `appearance` | `"system"` | `"system"`, `"dark"` or `"light"` |
| `theme` | `"soft_graphite"` | The colours: `"graphite"`, `"soft_graphite"`, `"black"` for OLED screens, `"fog"`, `"lamplight"`, `"moss"`, `"dusk"`, `"workbench"`, `"patrol"` or `"own"` for the one you make. Each has a dark and a light side |
| `own_theme` | `{ "dark": { "background": "#11161D", "accent": "#7FB4D8" }, "light": { "background": "#F2F5F8", "accent": "#2A5C80" } }` | The background and accent of your own theme. Lattice works out every other colour from them |
| `your_messages` | `null` | The colour behind the messages you sent, such as `"#50505A"`. `null` is the theme's own |
| `your_words` | `null` | The colour of their text. `null` is whatever reads best. A colour that can't be read there is made lighter or darker |
| `accent` | `"of_the_theme"` | The colour of buttons, links, marks and your own messages: `"of_the_theme"`, `"graphite"`, `"frost"`, `"sage"`, `"steel"`, `"iris"`, `"rose"`, `"clay"` or `"amber"` |
| `corners` | `"usual"` | How round corners are: `"sharp"`, `"usual"` or `"round"` |
| `icons` | `"lucide"` | The icons of the side bar: `"lucide"` or `"material"`, Google's Material Symbols |
| `compact` | `false` | Less space in the side rail, the status bar, the start page and the list of sessions |
| `motion` | `"usual"` | The animations: `"off"`, `"calm"`, `"usual"` or `"lively"`. When the system asks for less motion, they stay off |
| `working_mark` | `"lap"` | The small mark of an agent at work: `"lap"`, `"sweep"`, `"breath"` or `"bars"` |
| `code_font` | `null` | The font of terminals, code and files. `null` is the usual one; otherwise the name of any installed font whose letters are all as wide |
| `zoom` | `100` | The size of the whole window in percent, from `50` to `200` |
| `shell` | `null` | The program a new terminal starts |
| `terminal_font_size` | `13.0` | The size of a terminal's text, from `8` to `28` |
| `terminal_line_spacing` | `1.0` | How far apart a terminal's rows are, from `1.0` to `1.6` |
| `terminal_cursor` | `"block"` | The cursor of a terminal: `"block"`, `"bar"` or `"underline"`. A program can still choose its own |
| `conversation_first` | `false` | After your first message, a session shows the conversation instead of its terminal |
| `live_view` | `true` | A conversation connects to its agent: words appear as they are written, and you answer requests and change the model there. Off, it reads the saved history. An open Claude Code or Antigravity session follows a change the next time it starts. While it is on, Antigravity runs on its own in each terminal instead of through a shared `agy server`, so a session can move between the terminal and the conversation |
| `tell_open_file` | `true` | A message from a conversation, or from Claude Code in its terminal, tells the agent which file, and which selected lines, are open beside it. An eye under the message box or in the terminal's header shows it, and a click leaves that file out |
| `ctrl_enter_sends` | `false` | `Ctrl+Enter` sends a message and `Enter` starts a new line. Off, `Enter` sends it, and `Ctrl+Enter` sends it right now, during a turn as well |
| `conversation_text_size` | `14.0` | The size of the text in a conversation, from `10` to `32` |
| `conversation_line_spacing` | `1.6` | How far apart the lines of a conversation are, from `1.0` to `2.4` |
| `editor.text_size` | `13.0` | The size of the text in files, from `8` to `32` |
| `editor.word_wrap` | `false` | Long lines continue on the next one |
| `editor.whitespace` | `false` | Shows spaces and tabs |
| `editor.blame` | `false` | Shows who changed the line you are on |
| `editor.minimap` | `false` | The whole file in small beside the text |
| `editor.autosave` | `"off"` | `"off"`, `"after_pause"` or `"on_leave"` |
| `editor.save_before_claude` | `true` | Saves an open file with unsaved text when a Claude Code session you started in Lattice is about to read or change it, and those in the session's folder before it searches or runs a command. It needs `live_view` |
| `language.format_on_save` | `false` | Tidies a file when you save it |
| `language.organise_on_save` | `false` | Sorts the imports and removes unused ones when you save |
| `language.inlay_hints` | `false` | Shows types and parameter names in the code |
| `language.code_lens` | `false` | Shows how often something is used |
| `agent_args` | `{}` | Extra arguments for `"claude"`, `"codex"` and `"antigravity"`, each a list |
| `status_line` | `false` | Claude Code sessions you start in Lattice show the model, context and plan limits under the prompt. A status line of your own, in Claude Code's or the project's settings, stays |
| `open_started` | `false` | A Claude Code or Codex session that starts outside Lattice opens as a tab behind the one you are in |
| `keep_closed` | `false` | Closing the tab of an agent at work, or of one that started something that still runs, keeps it running without asking, until you close Lattice |
| `keep_awake` | `false` | Keeps the PC from going to sleep by itself while an agent works or something it started still runs. The screen can still turn off |
| `sleep_after` | `"hour"` | How long a Claude Code session is idle before Lattice ends its program and keeps its tab: `"never"`, `"half_hour"`, `"hour"` or `"three_hours"`. It needs `live_view`, and a session with work or a wake-up of its own ahead stays awake |
| `companions` | `"nobody"` | Who walks along the bottom of the window while sessions run: `"nobody"`, `"characters"` for the agents of the round table, `"bears"`, `"pups"`, `"cats"` or `"mixed"`. You can pick them up and throw them |
| `notify_needs_you` | `true` | A notification when a session needs you |
| `notify_finished` | `false` | A notification when a session finishes |
| `sounds` | `false` | Notifications make a sound |
| `pill` | `"while_working"` | `"while_working"`, `"when_needed"`, `"always"` or `"never"` |
| `pill_opens` | `"on_click"` | `"on_click"` or `"on_hover"` |
| `pill_size` | `"medium"` | `"small"`, `"medium"` or `"large"` |
| `pill_place` | `"where_dragged"` | `"where_dragged"`, `"top_left"`, `"top"`, `"top_right"`, `"bottom_left"`, `"bottom"` or `"bottom_right"` |
| `shortcut` | `"ctrl-alt-space"` | Opens the pill from any program. `null` turns it off |
| `keep_running` | `false` | Closing the window keeps Lattice in the tray |
| `links_in` | `"lattice"` | Where links open: `"lattice"`, `"windows"` for the browser Windows uses, or the one you picked on the Web page |
| `start_page` | `true` | A new web tab shows the start page instead of your home page |
| `home_page` | `"https://www.google.com"` | The address of your home page |
| `suggest_from` | `[]` | The browser profiles whose bookmarks and history suggest addresses |
| `extensions` | `[]` | The extensions of your browsers that also run in web tabs, each as its folder in the browser's profile. Windows only |
| `strata_url` | `"https://strata.project-graphite.com"` | The address of your Strata |
| `folders` | `[]` | Folders that come first in the list |
| `workspaces.keep_apart` | `true` | A workspace shows only its own sessions, agents, groups, alerts and folders. With `false`, every workspace shows everything, unless you choose **Show only its own sessions** in its menu |
| `workspaces.shared` | `[]` | What to show from every workspace anyway: `"groups"`, `"recent_alerts"`, `"folders"`, `"search"` and `"table"` for the round table |
| `workspaces.strip` | `"layouts"` | The strip at the top of the window: `"layouts"` of the workspace on screen, `"workspaces"` for every workspace and layout in the window, or `"hidden"` |
| `workspaces.alerts` | `"needs_you"` | What the pill and notifications tell you about workspaces that are not on screen: `"needs_you"` when an agent there needs you, `"everywhere"` for everything, `"on_screen"` for nothing |
| `check_updates` | `true` | Looks for a new version by itself |

## Kept by other parts of Lattice

| Setting | Usual value | What it does |
| --- | --- | --- |
| `fetch_by_itself` | `false` | Fetches from the remote in the background. Switch it in the Git panel |
| `language.trusted` | `{}` | The folders where you allowed or refused language servers |
| `discord.agents` | `true` | With the Discord mod on, your profile names the agents that work. Switch this and the nine below under the mod in **Customise** |
| `discord.models` | `false` | Also names their models |
| `discord.tokens` | `false` | Also shows how many tokens you used today |
| `discord.time` | `true` | Shows for how long Lattice is open |
| `discord.pictures` | `true` | Shows Lattice's icon, with a mark while an agent works or waits for you |
| `discord.link` | `true` | Adds a button that opens Lattice's page. You don't see it on your own profile |
| `discord.folder` | `false` | Shows the name of the folder you have open |
| `discord.branch` | `false` | Shows the branch of a session in that folder |
| `discord.title` | `false` | Shows the title of the session that has worked the longest |
| `discord.only_at_work` | `false` | Shows nothing while no agent works or waits for you |
| `custom.off` | `[]` | What you turned off in **Customise** |
| `custom.built_in_mods` | `[]` | The built-in mods you turned on |
| `custom.duet_apart` | `true` | Written by Lattice: Duet has a switch of its own, apart from Slate's |
| `custom.mods` | `{}` | Your own mods and what you allowed them |
| `custom.rail` | `[]` | The order of the icons in the side bar |
| `custom.areas` | `{}` | Where you moved panels: `"left"`, `"right"`, `"bottom"` or `"hidden"` |
| `custom.ends` | `{}` | The icons you moved to the other end of the side bar: `"top"` or `"bottom"` |
| `custom.shortcuts` | `{}` | The shortcuts you changed |

## Shared with the other Graphite apps

On Windows, where notifications show and how long they stay is the same for Lattice, Beacon, Duet and Slate. It is in `%LOCALAPPDATA%\Graphite\notifications.json`, and [the notifications' own page](https://github.com/Project-Graphite/modules/tree/main/notifications#settings) describes it.

## Language servers

Lattice finds the usual language servers by itself. To use another one, or one that lives elsewhere, give
it a name, its command and the file endings it is for:

```json
"language": {
  "servers": {
    "my-server": { "command": ["my-language-server", "--stdio"], "extensions": ["abc"] }
  }
}
```

It then takes the place of the usual server for those files. Like any other, it starts only after you
trust the folder.
