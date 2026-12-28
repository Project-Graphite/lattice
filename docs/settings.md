# Lattice's settings file

The Settings page has the options people change most. Every option is also in `settings.json`, in
`%LOCALAPPDATA%\Lattice` on Windows or `~/.local/share/lattice` on Linux. Open it with **Settings > General >
Settings file**.

- Changes apply as soon as you save the file in Lattice, or when you return to Lattice after editing it in another program.
- Settings you leave out use their default. Lattice adds them again the next time it saves the file.
- If the file has a mistake, Lattice shows where it is and keeps the settings it had. If you then change something on the
  Settings page, the file is renamed to `settings.json.bad` and a new one is written.
- If the mistake is there when Lattice starts, the file is also renamed. Lattice then uses the copy from the last update,
  or the defaults when there is none.

## Only in the file

| Setting | Default | What it does |
| --- | --- | --- |
| `reuse_preview_tabs` | `true` | Files, diffs, past sessions and links you only preview share one tab |
| `playwright_in_tabs` | `true` | When Claude Code uses Playwright's MCP server, its pages open in Lattice in their own layout. Applies to new sessions. Windows only |
| `terminal_history` | `5000` | How many lines of output each terminal keeps. More lines use more memory |
| `editor.indent_guides` | `true` | Shows vertical lines at each indent level |
| `editor.sticky_headers` | `true` | Keeps the current function or class at the top while you scroll |
| `editor.line_numbers` | `true` | Shows line numbers |
| `editor.auto_close` | `true` | Adds the closing bracket or quote as you type |
| `editor.brackets` | `true` | Colours brackets by depth |
| `beacon_inside` | `true` | Runs Beacon inside Lattice when the Beacon app is closed. When off, running Claude Code sessions still show up, but you answer them in their own terminal |
| `language.servers` | `{}` | Your own [language servers](#language-servers) |

The editor's switches are also in the **…** menu of an open file.

Beacon keeps two settings in `config.json`, in `%LOCALAPPDATA%\Beacon` on Windows or `~/.local/share/beacon` on
Linux, and reads them when it starts. If the file doesn't exist, create it with only the lines you want:

| Setting | Default | What it does |
| --- | --- | --- |
| `stall_minutes` | `10` | Marks a working session as stalled after this many minutes without activity. Sessions waiting for their own background work are not counted |
| `clear_finished_minutes` | `10` | Clears finished sessions from the list after this many minutes. `0` keeps them |

## Also on the Settings page

| Setting | Default | What it does |
| --- | --- | --- |
| `appearance` | `"system"` | `"system"`, `"dark"` or `"light"` |
| `theme` | `"soft_graphite"` | The colours: `"graphite"`, `"soft_graphite"`, `"black"` for OLED screens, `"fog"`, `"lamplight"`, `"moss"`, `"dusk"`, `"workbench"`, `"patrol"` or `"own"` for the one you make. Each has a dark and a light side |
| `own_theme` | `{ "dark": { "background": "#11161D", "accent": "#7FB4D8" }, "light": { "background": "#F2F5F8", "accent": "#2A5C80" } }` | The background and accent of your own theme. Lattice derives every other colour from them |
| `your_messages` | `null` | The colour behind the messages you sent, such as `"#50505A"`. `null` is the theme's own |
| `your_words` | `null` | The colour of the text in your messages. `null` picks the most readable one. Colours with too little contrast are made lighter or darker |
| `accent` | `"of_the_theme"` | The colour of buttons, links, marks and your own messages: `"of_the_theme"`, `"graphite"`, `"frost"`, `"sage"`, `"steel"`, `"iris"`, `"rose"`, `"clay"` or `"amber"` |
| `corners` | `"usual"` | Corner style: `"sharp"`, `"usual"` or `"round"` |
| `icons` | `"lucide"` | The icons of the side bar: `"lucide"` or `"material"`, Google's Material Symbols |
| `compact` | `false` | Uses less space in the side bar, status bar, start page and session list |
| `motion` | `"usual"` | Animations: `"off"`, `"calm"`, `"usual"` or `"lively"`. They stay off when your system asks for less motion |
| `working_mark` | `"lap"` | The activity indicator of a working agent: `"lap"`, `"sweep"`, `"breath"` or `"bars"` |
| `code_font` | `null` | The font of terminals, code and files. `null` uses the default, or enter the name of any installed monospaced font |
| `zoom` | `100` | Window zoom in percent, from `50` to `200` |
| `shell` | `null` | The shell for new terminals. `null` uses the default |
| `terminal_font_size` | `13.0` | Terminal text size, from `8` to `28` |
| `terminal_line_spacing` | `1.0` | Terminal line spacing, from `1.0` to `1.6` |
| `terminal_cursor` | `"block"` | Terminal cursor: `"block"`, `"bar"` or `"underline"`. Programs can override it |
| `conversation_first` | `false` | Shows the conversation instead of the terminal after your first message |
| `live_view` | `true` | Connects conversations directly to the agent, so text appears as it is written and you can answer requests and change the model there. When off, conversations show the saved history. Open Claude Code and Antigravity sessions follow a change the next time they start. While on, each Antigravity terminal runs separately instead of through a shared `agy server`, so sessions can move between the terminal and the conversation |
| `tell_open_file` | `true` | Tells the agent which file and selected lines are open beside the conversation or Claude Code's terminal. Click the eye under the message box or in the terminal's header to leave the file out |
| `ctrl_enter_sends` | `false` | When on, `Ctrl+Enter` sends a message and `Enter` starts a new line. When off, `Enter` sends it and `Ctrl+Enter` sends it immediately, even during a turn |
| `conversation_text_size` | `14.0` | Conversation text size, from `10` to `32` |
| `conversation_line_spacing` | `1.6` | Conversation line spacing, from `1.0` to `2.4` |
| `editor.text_size` | `13.0` | Editor text size, from `8` to `32` |
| `editor.word_wrap` | `false` | Wraps long lines |
| `editor.whitespace` | `false` | Shows spaces and tabs |
| `editor.blame` | `false` | Shows who last changed the current line |
| `editor.minimap` | `false` | Shows a small overview of the file beside the text |
| `editor.autosave` | `"off"` | Saves files automatically: `"off"`, `"after_pause"` or `"on_leave"` |
| `editor.save_before_claude` | `true` | Saves unsaved files before a Claude Code session started in Lattice reads or changes them, and all unsaved files in its folder before it searches or runs a command. Requires `live_view` |
| `language.format_on_save` | `false` | Formats files when you save |
| `language.organise_on_save` | `false` | Sorts imports and removes unused ones when you save |
| `language.inlay_hints` | `false` | Shows types and parameter names in the code |
| `language.code_lens` | `false` | Shows how often each item is used |
| `agent_args` | `{}` | Extra arguments for `"claude"`, `"codex"` and `"antigravity"`, each a list |
| `status_line` | `false` | Shows the model, context and plan limits under the prompt of Claude Code sessions started in Lattice. Your own status line, in Claude Code's or the project's settings, takes priority |
| `open_started` | `false` | Opens Claude Code and Codex sessions started outside Lattice in a background tab |
| `keep_closed` | `false` | Keeps an agent running without asking when you close its tab while it, or something it started, is still working. It stops when you close Lattice |
| `keep_awake` | `false` | Keeps the PC awake while an agent, or something it started, is working. The screen can still turn off |
| `sleep_after` | `"hour"` | Puts idle Claude Code sessions to sleep after this time and keeps their tab: `"never"`, `"half_hour"`, `"hour"` or `"three_hours"`. Requires `live_view`. Sessions with pending work or a scheduled wake-up stay awake |
| `companions` | `"nobody"` | Characters along the bottom of the window while sessions run: `"nobody"`, `"characters"` for the round table's agents, `"bears"`, `"pups"`, `"cats"` or `"mixed"` |
| `notify_needs_you` | `true` | Notifies you when a session needs you |
| `notify_finished` | `false` | Notifies you when a session finishes |
| `sounds` | `false` | Plays a sound with notifications |
| `pill` | `"while_working"` | When the floating pill is shown: `"while_working"`, `"when_needed"`, `"always"` or `"never"` |
| `pill_opens` | `"on_click"` | How the pill opens: `"on_click"` or `"on_hover"` |
| `pill_size` | `"medium"` | Pill size: `"small"`, `"medium"` or `"large"` |
| `pill_place` | `"where_dragged"` | Pill position: `"where_dragged"`, `"top_left"`, `"top"`, `"top_right"`, `"bottom_left"`, `"bottom"` or `"bottom_right"` |
| `shortcut` | `"ctrl-alt-space"` | The global shortcut that opens the pill. `null` turns it off |
| `keep_running` | `false` | Keeps Lattice in the tray when you close the window |
| `links_in` | `"lattice"` | Where links open: `"lattice"`, `"windows"` for the browser Windows uses, or the one you picked on the Web page |
| `start_page` | `true` | Shows the start page in new web tabs instead of your home page |
| `home_page` | `"https://www.google.com"` | The address of your home page |
| `suggest_from` | `[]` | Browser profiles whose bookmarks and history are used for address suggestions |
| `extensions` | `[]` | Browser extensions that also run in web tabs, each given as its folder in the browser's profile. Windows only |
| `strata_url` | `"https://strata.project-graphite.com"` | The address of your Strata |
| `folders` | `[]` | Folders shown first in the list |
| `workspaces.keep_apart` | `true` | Shows only a workspace's own sessions, agents, groups, alerts and folders. With `false`, every workspace shows everything, unless you choose **Only this workspace's sessions** in its menu |
| `workspaces.shared` | `[]` | What all workspaces still share: `"groups"`, `"recent_alerts"`, `"folders"`, `"search"` and `"table"` for the round table |
| `workspaces.strip` | `"layouts"` | The top bar of the window: `"layouts"` of the workspace on screen, `"workspaces"` for every workspace and layout in the window, or `"hidden"` |
| `workspaces.alerts` | `"needs_you"` | Alerts from workspaces that are not on screen: `"needs_you"` when an agent there needs you, `"everywhere"` for all alerts, `"on_screen"` for none |
| `check_updates` | `true` | Checks for new versions automatically |

## Kept by other parts of Lattice

| Setting | Default | What it does |
| --- | --- | --- |
| `fetch_by_itself` | `false` | Fetches from the remote automatically in the background. Also in the Git panel |
| `language.trusted` | `{}` | The folders where you allowed or refused language servers |
| `discord.agents` | `true` | With the Discord mod on, shows which agents are working. Change this and the nine settings below under the mod in **Customise** |
| `discord.models` | `false` | Shows their models |
| `discord.tokens` | `false` | Shows how many tokens you used today |
| `discord.time` | `true` | Shows how long Lattice has been open |
| `discord.pictures` | `true` | Shows Lattice's icon, with a mark while an agent works or waits for you |
| `discord.link` | `true` | Adds a button that opens Lattice's page. Other people see it; it is hidden on your own profile |
| `discord.folder` | `false` | Shows the name of the folder you have open |
| `discord.branch` | `false` | Shows the branch of a session in that folder |
| `discord.title` | `false` | Shows the title of the session that has worked the longest |
| `discord.only_at_work` | `false` | Shows nothing while no agent works or waits for you |
| `custom.off` | `[]` | What you turned off in **Customise** |
| `custom.built_in_mods` | `[]` | The built-in mods you turned on |
| `custom.duet_apart` | `true` | Set by Lattice: Duet has its own switch, separate from Slate's |
| `custom.mods` | `{}` | Your own mods and the permissions you gave them |
| `custom.rail` | `[]` | The order of the icons in the side bar |
| `custom.areas` | `{}` | Where you moved panels: `"left"`, `"right"`, `"bottom"` or `"hidden"` |
| `custom.ends` | `{}` | The icons you moved to the other end of the side bar: `"top"` or `"bottom"` |
| `custom.shortcuts` | `{}` | The shortcuts you changed |

## Shared with the other Graphite apps

On Windows, Lattice, Beacon, Duet and Slate share the position and display time of notifications. The settings are in `%LOCALAPPDATA%\Graphite\notifications.json`, and [the notifications page](https://github.com/Project-Graphite/modules/tree/main/notifications#settings) describes it.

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
