# Lattice mods

A mod adds to Lattice without rebuilding it. It is a folder with one file, `mod.json`, and there are two kinds:

- [**A mod for every Graphite app**](#mods-for-every-graphite-app) is a program, or an app that is already on your PC. The
  same folder runs in every app that knows [the mods standard](https://github.com/Project-Graphite/modules/tree/main/mods),
  without a change.
- [**A mod for Lattice alone**](#mods-for-lattice-alone) adds pages, commands, panels, tables and places, or changes the look.

Both are on one page, **Customise > Mods**. A new mod is **off**, and nothing in it runs until you turn it on there.

## Mods for every Graphite app

They are in `%LOCALAPPDATA%\Graphite\mods`, on Linux in `$XDG_DATA_HOME/graphite/mods` or
`~/.local/share/graphite/mods`, or where the variable `GRAPHITE_MODS` points. Every app shares that folder. Whether a mod is
on, and what you agreed to, is kept for each app separately.

Add one from the list under **Add a mod**, from GitHub with its address or `owner/name`, or by putting its folder there
yourself. Before you turn it on, its card says what it runs, what it may read and do in Lattice, and which passwords or keys
it asks for. When that changes, or any file of a mod you put there yourself, it is off until you agree again. Its settings,
its newer version and **Remove** are on the same card. Nothing updates by itself.

| In the mod | In Lattice |
|---|---|
| `keys` | Commands in search (`Ctrl+K`), with the title for what is on now. Give one a shortcut under **Customise > Shortcuts** |
| `widgets` | Side panels. **Customise > Side bar** says where each one is |
| `widgets` with `page` | A side panel too, with a button in its header that opens it as a tab. In a wide tab, what you open in the list stays beside it |
| Views | Rows, texts, conversations, bars, choices and text fields in the panel. A row Lattice does not know is left out. Pictures are not loaded, and a link in a text opens only when it leads to a web page |
| Notices | Lattice's own notification cards. One about what is open in front of you is not shown. When a mod changes one, its card changes without a sound, and one you closed stays closed. A button that has to be held or asks first is in the panel only. On Linux, so is a button with a text field, and Lattice cannot tell there when nobody uses the PC or that you closed a card: a notice for when nobody uses the PC is not shown, and a closed one comes back when the mod changes it |

A text that a mod cannot take yet stays in the panel as **Waiting** with the reason, also after a restart. Lattice tries it
again when the mod shows something new, but waits at least 5 seconds between two tries. When nobody can tell whether it
arrived, or it failed, you choose **Send again** or **Take back**.

### What a mod can read

| Topic | Value |
|---|---|
| `workspace` | `{"name", "folders"}` of the workspace in the front window, or `null` without a window |
| `sessions` | A list of `{"id", "title", "agent", "state"}`: the running ones, then the latest others, 60 at most. `state` is `null` for a session that does not run |

### What a mod can do

| Act | With | What happens |
|---|---|---|
| `session.start` | `agent` (`claude`, `codex` or `antigravity`), `folder` and, when it should start with a message, `text` | A session opens in Lattice. The answer comes when it is asked for, not when the agent is done |
| `session.say` | `id`, `text` | The message goes to a session that runs in Lattice. While the agent works, Lattice keeps it until the turn ends and answers `{"at_turn_end": true}` |
| `session.show` | `id` | Lattice comes to the front with that session |
| `terminal.open` | `folder`, or nothing for the folder you work in | A terminal opens in Lattice |
| `terminal.run` | `folder`, `run` (a list with the program and its arguments) and `title` | The program runs in a terminal tab with that name |
| `open` | `link`: `https://`, or `http://localhost:` or `http://127.0.0.1:` and a port | The page opens in your browser, one on this PC in a web tab |
| `notify` | `title`, `text` | A notification card |

Starting and messaging an agent goes by [the rules for other programs](connection.md). A message has at most 8,000
characters, and one that starts with `!` is refused, because it would run as a command.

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

What it may run and open is on the same card, and a change to it asks again. `only_in` then holds for the mod's keys and
panels too.

## Mods for Lattice alone

They are in `%LOCALAPPDATA%\Lattice\mods\<folder name>\` (or `%LATTICE_DATA%\mods\` when that variable is set).
Scripts and other files the mod needs sit beside `mod.json`.

Lattice reads the mods folder when it starts and again whenever something in it changes. A new mod is
**off**. Nothing in it runs until you turn it on in **Customise > Mods**, where Lattice first lists
every program it may run and every address and path it may open. If a later change alters what it
runs or opens, which title goes with which, or any file beside `mod.json`, it turns off and asks again.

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

Only `name` is required. A field Lattice does not know is an error.

`only_in` lists folders, such as `["~/work/shop"]`. The mod's pages, commands, panels and places then show
only in workspaces that hold one of these folders or lie inside one. Left out, they show in every workspace.
Its `tables` and `look` always count for the whole of Lattice.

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

The round table seats all your agents together. This command says which of them work on one thing,
and those sit round a table of their own. It runs when you open the round table and, with `every`
(seconds, at least 10), again while Lattice is in front and an agent works or such a table is still
there. It never runs while the round table is switched off. It runs in the mod's folder and has one
minute to finish.

Agents that a session starts from its shell need no mod: Lattice seats them as a council by itself.
When a table of yours has the same `head` session as such a council, yours is shown instead.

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

A look change asks for nothing new: it applies while the mod is on. When two mods set the same
thing, the one later by name wins. What you choose under **Settings > Look** wins over
a mod; **Usual** there leaves it to the mods.

## What a mod cannot do

A mod cannot change how Lattice works inside: a look of its own for its panels, new agents, changes to the
session list or the terminal. For those, use **Customise > Ask an agent > The app itself**, which changes a
copy of Lattice's source.
