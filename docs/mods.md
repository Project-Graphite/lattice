# Lattice mods

A mod adds to Lattice without rebuilding it. It is a folder with one file, `mod.json`, in
`%LOCALAPPDATA%\Lattice\mods\<folder name>\` (or `%LATTICE_DATA%\mods\` when that variable is set).
Scripts and other files the mod needs sit beside `mod.json`.

Lattice reads the mods folder when it starts and again whenever something in it changes. A new mod is
**off**. Nothing in it runs until you turn it on under **Your own** in **Customise > Mods**, where Lattice first lists
every program it may run and every address and path it may open. If a later change alters what it
runs or opens, which title goes with which, or any file beside `mod.json`, it turns off and asks again.

## Check a mod

```powershell
& "C:\path\to\lattice.exe" --check-mod "C:\path\to\the\mod\folder" | Out-String
```

It prints either what the mod may run, or the problem with the file and field, such as
`my-mod/mod.json: panels[0].every: needs to be a whole number from 10 to 86400`.

## The file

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

### `pages`: a web page with its own button

```json
{ "title": "DevDocs", "url": "https://devdocs.io", "icon": "book" }
```

`url` starts with `https://` or `http://`. The page opens in a web tab.

### `commands`: a program you start yourself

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

### `panels`: a side panel of rows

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

### `tables`: who sits together

```json
{ "title": "Reviews", "run": ["pwsh", "-File", "seats.ps1"], "every": 15 }
```

The round table seats all your agents together. This command says which of them work on one thing,
and those sit round a table of their own. It runs when you open the round table and, with `every`
(seconds, at least 10), again while Lattice is in front and an agent works or such a table is still
there. It never runs while the round table is switched off. It runs in the mod's folder and has one
minute to finish.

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

### `places`: a folder or file you open often

```json
{ "title": "Notes", "path": "~/notes" }
```

A folder becomes the folder you work in; a file opens in a tab. They appear in search.

### `look`: colours and size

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

A mod cannot change how Lattice works inside: views of its own design, new agents, changes to the
session list or the terminal. For those, use **Customise > Ask an agent > The app itself**, which changes a
copy of Lattice's source.
