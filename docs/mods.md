# Lattice mods

A mod adds features to Lattice without rebuilding it. It is a folder with a `mod.json` file. There are two kinds:

- [**A mod for every Graphite app**](#mods-for-every-graphite-app) is a program, or an app already on your PC. The same
  folder works in every app that supports [the mods standard](https://github.com/Project-Graphite/modules/tree/main/mods).
- [**A mod for Lattice alone**](#mods-for-lattice-alone) adds pages, commands, panels, tables and places, or changes the look.

Both are listed under **Customise > Mods**. New mods are **off**, and nothing in them runs until you turn them on there.

## Mods for every Graphite app

These mods are in `%LOCALAPPDATA%\Graphite\mods`, on Linux in `$XDG_DATA_HOME/graphite/mods` or
`~/.local/share/graphite/mods`, or where the variable `GRAPHITE_MODS` points. All apps share that folder. Each
app keeps its own switches and permissions.

Add one from the list under **Add a mod**, from GitHub with its address or `owner/name`, or by copying its folder there.

- Before you turn a mod on, its card shows what it runs, what it may read and do in Lattice, and which passwords or keys it
  needs.
- If those permissions change, or any file of a mod you copied there yourself, the mod turns off until you agree again.
- Its settings, new versions and **Remove** are on the same card. You choose when to update.

| In the mod | In Lattice |
|---|---|
| `keys` | Commands in search (`Ctrl+K`), with a title that matches their current state. Give one a shortcut under **Customise > Shortcuts** |
| `widgets` | Side panels. Arrange them under **Customise > Side bar** |
| `widgets` with `page` | A side panel with a button in its header that opens it as a tab. Wide tabs show the list and the open item side by side |
| Views | Rows, texts, conversations, bars, choices and text fields in the panel. Unknown rows are skipped. Pictures are not loaded, and links in text open only if they lead to a web page |
| Notices | Lattice's own notification cards. Notices about what you already have open are not shown. When a mod updates a notice, its card changes silently, and closed cards stay closed. Buttons that need holding or confirming appear in the panel only. On Linux, buttons with a text field also appear in the panel only, notices for when nobody uses the PC are not shown, and a closed card returns when the mod updates it |

If a mod cannot accept a text yet, it stays in the panel as **Waiting** with the reason, even after a restart. Lattice tries
again when the mod shows something new, at least 5 seconds apart. If sending fails or delivery is uncertain, choose **Send
again** or **Take back**.

### What a mod can read

| Topic | Value |
|---|---|
| `workspace` | `{"name", "folders"}` of the workspace in the front window, or `null` without a window |
| `sessions` | A list of `{"id", "title", "agent", "state"}`: running sessions first, then the most recent, up to 60. `state` is `null` for sessions that are not running |

### What a mod can do

| Act | With | What happens |
|---|---|---|
| `session.start` | `agent` (`claude`, `codex` or `antigravity`), `folder` and, when it should start with a message, `text` | Opens a session in Lattice. The reply comes as soon as the session is requested, not when the agent finishes |
| `session.say` | `id`, `text` | Sends a message to a session running in Lattice. While the agent works, Lattice holds it until the turn ends and replies `{"at_turn_end": true}` |
| `session.show` | `id` | Brings Lattice to the front with that session |
| `terminal.open` | `folder`, or nothing for the current folder | Opens a terminal in Lattice |
| `terminal.run` | `folder`, `run` (a list with the program and its arguments) and `title` | Runs the program in a terminal tab with that name |
| `open` | `link`: `https://`, or `http://localhost:` or `http://127.0.0.1:` and a port | Opens the page in your browser, or in a web tab if it is on this PC |
| `notify` | `title`, `text` | Shows a notification card |

Starting and messaging an agent follows [the rules for other programs](connection.md). Messages can have up to 8,000
characters and cannot start with `!`, because that would run as a command.

### More for Lattice

`for.lattice` in `mod.json` takes the fields of [a mod for Lattice alone](#the-file), except `name`, `about` and `icon`:

```json
{
  "name": "Dice",
  "about": "Throws a die and shows what fell",
  "run": "dice.py",
  "with": "python",
  "for": { "lattice": { "pages": [{ "title": "Rules", "url": "https://example.com/dice" }] } }
}
```

The same card shows what it may run and open, and Lattice asks again if that changes. `only_in` then applies to the mod's
keys and panels too.

## Mods for Lattice alone

They are in `%LOCALAPPDATA%\Lattice\mods\<folder name>\` (or `%LATTICE_DATA%\mods\` when that variable is set).
Scripts and other files the mod needs sit beside `mod.json`.

Lattice reads this folder when it starts and whenever something in it changes. New mods are **off**. Before you turn one on
in **Customise > Mods**, Lattice lists every program it may run and every address and path it may open. If any of that
changes later, including titles and files beside `mod.json`, the mod turns off and asks again.

### Check a mod

```powershell
& "C:\path\to\lattice.exe" --check-mod "C:\path\to\the\mod\folder" | Out-String
```

It prints either what the mod may run, or the problem with the file and field, such as
`my-mod/mod.json: panels[0].every: needs to be a whole number from 10 to 86400`.

### The file

```json
{
  "name": "My mod",
  "about": "One plain sentence.",
  "icon": "puzzle",
  "only_in": [],
  "pages": [],
  "commands": [],
  "panels": [],
  "tables": [],
  "places": [],
  "look": {}
}
```

Only `name` is required. Unknown fields are errors.

`only_in` lists folders, such as `["~/work/shop"]`. The mod's pages, commands, panels and places then appear
only in workspaces that contain one of these folders or are inside one. Without it, they appear in every workspace.
`tables` and `look` always apply to all of Lattice.

Icons: `bell`, `book`, `bookmark`, `file`, `folder`, `gauge`, `globe`, `list`, `package`,
`pull-request`, `puzzle`, `sparkles`, `star`, `table`, `terminal`, `zap`.

#### `pages`: a web page with its own button

```json
{ "title": "DevDocs", "url": "https://devdocs.io", "icon": "book" }
```

`url` starts with `https://` or `http://`. The page opens in a web tab.

#### `commands`: a program you start yourself

```json
{ "title": "Fetch", "run": ["git", "fetch"], "folder": "current", "in": "quietly", "keys": "ctrl-shift-u" }
```

| Field | Meaning |
|---|---|
| `title` | The name in search (`Ctrl+K`) |
| `run` | The program, then each argument on its own. There is no shell: use `["pwsh", "-File", "x.ps1"]` for a script |
| `folder` | Where it runs. Left out: the mod's folder. `current`: the folder chosen in Lattice. Otherwise a path; `~` is your home folder |
| `in` | `terminal` (the default) opens a terminal tab. `quietly` shows the first line it prints, or its problem, in the message bar, and stops it after a minute |
| `keys` | An optional shortcut, such as `ctrl-shift-u` or `alt-f5` |

#### `panels`: a side panel of rows

```json
{ "title": "My pull requests", "run": ["pwsh", "-File", "list.ps1"], "every": 300, "allows": ["gh"] }
```

The command runs when the panel opens, when you press refresh and, with `every` (seconds, at least
10), again while the panel is visible. It never runs while the panel is closed or Lattice is in the
background. It has one minute to finish. `folder` works as for commands. `allows` names the programs
the rows' buttons may run.

It prints JSON, either a list of rows or `{ "rows": [...] }`:

```json
[
  {
    "title": "Fix the login page",
    "detail": "web-app, opened 2 days ago",
    "state": "good",
    "icon": "pull-request",
    "actions": [
      { "label": "Open", "url": "https://example.com/pull/1" },
      { "label": "Check out", "run": ["gh", "pr", "checkout", "1"], "folder": "current" },
      { "label": "Notes", "path": "~/notes/pr-1.md" },
      { "label": "Session", "session": "the id of an agent session" }
    ]
  }
]
```

Only `title` is required. `state` is `good`, `busy`, `warning` or `bad`. An action has a `label` and
one of `run`, `url`, `path` or `session`. A `run` action whose program is not in `allows` is refused.
Its result shows in the message bar.

#### `tables`: who sits together

```json
{ "title": "Reviews", "run": ["pwsh", "-File", "seats.ps1"], "every": 15 }
```

The round table seats all your agents together. This command gives agents working on the same thing a table
of their own. It runs when you open the round table and, with `every`
(seconds, at least 10), again while Lattice is in front and an agent works or such a table is still
there. It never runs while the round table is switched off. It runs in the mod's folder and has one
minute to finish.

Lattice automatically seats agents that a session starts from its shell as a council, without a mod. If your
table has the same `head` session as that council, yours is shown instead.

It prints JSON, either a list of tables or `{ "tables": [...] }`:

```json
[
  {
    "title": "Review of the login page",
    "head": { "session": "the id of an agent session" },
    "guests": [
      { "session": "the id of another session" },
      { "agent": "codex", "model": "gpt-5.5", "title": "Reads the diff", "folder": "C:\\work\\shop" }
    ],
    "over": false
  }
]
```

| Field | Meaning |
|---|---|
| `title` | The name of the table. Left out: the `title` in `mod.json` |
| `head` | Who leads, drawn at the head of the table. It can be left out |
| `guests` | Everyone else at the table |
| `over` | `true` when they are finished. The table then moves to **Earlier**, below the others |

`head` and each guest need a `session` or an `agent` (`claude`, `codex` or `antigravity`). A session
Lattice knows is drawn with its own model, state and helpers, and a click opens it. `title` is what
it does at this table. `model`, `account` and `folder` fill in what Lattice does not know.

#### `places`: a folder or file you open often

```json
{ "title": "Notes", "path": "~/notes" }
```

A folder becomes the folder you work in; a file opens in a tab. They appear in search.

#### `look`: colours and size

```json
{
  "dark": { "background": "#101418", "surface": "#161b22" },
  "light": { "background": "#f5f7fa" },
  "size": 110,
  "density": "compact",
  "radius": 10,
  "hide": ["status-bar", "overview-limits"]
}
```

| Field | Meaning |
|---|---|
| `dark`, `light` | Colours over the theme chosen in Settings, as `#rrggbb`: `background`, `surface`, `raised`, `overlay`, `outline`, `outline_strong`, `text`, `muted`, `positive`, `warning`, `danger` |
| `size` | The size of the whole window's content in percent, from 80 to 160 |
| `density` | `compact` or `comfortable`: the space in the side rail, status bar, start page and list of sessions |
| `radius` | How round corners are, from 0 to 16. `6` is the usual look |
| `hide` | Parts to hide: `status-bar`, `workspace-button` (the workspace's name in the status bar), `workspace-strip` (the strip at the top), `overview-start`, `overview-groups`, `overview-table`, `overview-recent`, `overview-limits` |

Look changes need no extra permission and apply while the mod is on. If two mods set the same thing, the
one later in the alphabet wins. What you choose under **Settings > Look** wins over
a mod; **Usual** there leaves it to the mods.

## What a mod cannot do

Mods cannot change how Lattice itself works, such as custom panel designs, new agents, or changes to the
session list or terminal. For those, use **Customise > Ask an agent > The app itself**, which changes a
copy of Lattice's source.
