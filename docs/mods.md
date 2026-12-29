# Lattice mods

A mod adds features to Lattice without rebuilding it. It is a folder with a `mod.json` file. There are two kinds:

- [**Shared Graphite mods**](#mods-for-every-graphite-app) are standalone programs or integrations with apps on your PC.
  The same folder works in every app that supports
  [the Graphite mods standard](https://github.com/Project-Graphite/modules/tree/main/mods).
- [**Lattice-only mods**](#mods-for-lattice-alone) add web pages, commands, side panels, round tables, folder or file
  shortcuts, and visual customisations.

Both are listed under **Customise > Mods**. New mods are **off**, and nothing in them runs until you turn them on there.

## Mods for every Graphite app

These mods are in `%LOCALAPPDATA%\Graphite\mods`, on Linux in `$XDG_DATA_HOME/graphite/mods` or
`~/.local/share/graphite/mods`, or where the variable `GRAPHITE_MODS` points. All apps share that folder. Each
app keeps its own switches and permissions.

Add a mod from the list under **Add a mod**, from GitHub (URL or `owner/name`), or by copying its folder into the mods
directory.

- Before you enable a mod, its card lists what it runs, what it can read or do in Lattice, and any credentials it needs.
- If a mod's permissions change, or if any file changes in a manually added mod, Lattice disables it until you approve it
  again.
- Settings, updates and **Remove** are on the same card. Updates only install when you choose them.

| In the mod | In Lattice |
|---|---|
| `keys` | Commands in search (`Ctrl+K`) with dynamic titles. Assign shortcuts under **Customise > Shortcuts** |
| `widgets` | Side panels, arranged under **Customise > Side bar** |
| `widgets` with `page` | A side panel with a header button to open it as a tab. Wide tabs show the list and open item side by side |
| Views | Rows, text, conversations, progress bars, selectors and text inputs. Unknown row types are skipped, images are not loaded, and only web links open |
| Notices | Shown as Lattice notification cards. Notices for an item already open are suppressed, updates edit the card silently, and dismissed cards stay closed. Hold-to-confirm and confirmation actions appear in the panel only. On Linux, reply inputs appear in the panel only, away-from-PC notices are skipped, and updating a dismissed notice reopens it |

If a mod cannot accept a message right away, it stays in the panel as **Waiting** with the reason, including across
restarts. Lattice retries automatically when the mod updates, at most once every 5 seconds. If sending fails or delivery is
unconfirmed, choose **Send again** or **Take back**.

### What a mod can read

| Topic | Value |
|---|---|
| `workspace` | `{"name", "folders"}` of the workspace in the front window, or `null` without a window |
| `sessions` | A list of `{"id", "title", "agent", "state"}`: running sessions first, then the most recent, up to 60. `state` is `Needs you`, `Failed`, `Stalled`, `Working` (also while a session waits for its own background work), `Finished` or `Idle`, and `null` for sessions that are not running |

### What a mod can do

| Action | Parameters | What happens |
|---|---|---|
| `session.start` | `agent` (`claude`, `codex` or `antigravity`), `folder`, optional `text` | Starts a session in Lattice and replies immediately, before the agent finishes |
| `session.say` | `id`, `text` | Sends a message to a session running in Lattice. While a turn is active, Lattice queues it for the end of the turn and replies `{"at_turn_end": true}` |
| `session.show` | `id` | Brings Lattice to the front and opens that session |
| `terminal.open` | Optional `folder` (defaults to the current folder) | Opens a terminal tab in Lattice |
| `terminal.run` | `folder`, `run` (program and arguments list), `title` | Runs the program in a named terminal tab |
| `open` | `link` (`https://`, `http://localhost:<port>` or `http://127.0.0.1:<port>`) | Opens the URL in your browser, or in a web tab for local addresses |
| `notify` | `title`, `text` | Shows a notification card |

Starting and messaging an agent follows [the rules for other programs](connection.md). Messages can have up to 8,000
characters and cannot start with `!`, because that would run as a command.

### More for Lattice

`for.lattice` in `mod.json` takes the fields of [a mod for Lattice alone](#the-file), except `name`, `about` and `icon`:

```json
{
  "name": "Dice",
  "about": "Throws a die and shows the result",
  "run": "dice.py",
  "with": "python",
  "for": { "lattice": { "pages": [{ "title": "Rules", "url": "https://example.com/dice" }] } }
}
```

The same card shows what it may run and open, and Lattice asks again if that changes. `only_in` then applies to the mod's
keys and panels too.

## Mods for Lattice alone

Lattice-only mods live in `%LOCALAPPDATA%\Lattice\mods\<folder name>\` (or `%LATTICE_DATA%\mods\` when set), with any
supporting scripts and files beside `mod.json`.

Lattice watches this folder and reloads it on changes. New mods start disabled. Before you enable one in
**Customise > Mods**, Lattice lists every program it can run and every URL or path it can open. If any file, title or
permission changes later, the mod is disabled until you approve it again.

### Check a mod

```powershell
& "C:\path\to\lattice.exe" --check-mod "C:\path\to\the\mod\folder" | Out-String
```

This prints either the mod's permissions or the exact file and field with an error, such as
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

#### `commands`: a custom command

```json
{ "title": "Fetch", "run": ["git", "fetch"], "folder": "current", "in": "quietly", "keys": "ctrl-shift-u" }
```

| Field | Meaning |
|---|---|
| `title` | Name shown in search (`Ctrl+K`) |
| `run` | Program followed by its arguments. Runs directly without a shell; use `["pwsh", "-File", "x.ps1"]` for a script |
| `folder` | Working directory. Defaults to the mod folder; use `current` for Lattice's active folder, or a path (`~` expands to your home folder) |
| `in` | `terminal` (default) opens a terminal tab. `quietly` runs in the background (1-minute timeout) and shows the first line of output or any error in the message bar |
| `keys` | Optional shortcut, such as `ctrl-shift-u` or `alt-f5` |

#### `panels`: a side panel of rows

```json
{ "title": "My pull requests", "run": ["pwsh", "-File", "list.ps1"], "every": 300, "allows": ["gh"] }
```

The command runs when the panel opens, when you click refresh, and at the interval set in `every` (seconds, minimum 10) while the panel is
visible. It pauses when the panel is closed or Lattice is in the background, and times out after one minute. `folder` works
the same as for `commands`. `allows` lists the programs that row action buttons may run.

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

The round table seats all your agents together. This command groups agents working on the same task at their own table.
It runs when you open the round table and at the interval set in `every` (seconds, minimum 10) while Lattice is in front and an agent is
working or a custom table is visible. It does not run when the round table is disabled, runs in the mod's folder, and
times out after one minute. If a run fails, the last tables stay, and **Details** above them shows what the command
printed.

Lattice automatically seats child agents started from a session's shell as a council. If your table has the same `head`
session as a council, yours replaces it. The session list shows a delegated job without a known starter under the `head` of the
table where it is a guest.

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
| `title` | Table name (defaults to `title` in `mod.json`) |
| `head` | Optional lead agent, drawn at the head of the table |
| `guests` | Other agents at the table |
| `over` | Set `true` when finished to move the table under **Earlier** |

`head` and each guest require a `session` ID or an `agent` (`claude`, `codex` or `antigravity`). Known sessions use their
real model, state and helpers, and clicking opens them. `title` describes the agent's role at the table; `model`,
`account` and `folder` provide fallback details.

#### `places`: folder and file shortcuts

```json
{ "title": "Notes", "path": "~/notes" }
```

Appears in search (`Ctrl+K`). Choosing a folder switches your working folder; choosing a file opens it in a tab.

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
| `dark`, `light` | Colour overrides over your chosen theme (`#rrggbb`): `background`, `surface`, `raised`, `overlay`, `outline`, `outline_strong`, `text`, `muted`, `positive`, `warning`, `danger` |
| `size` | Window content zoom in percent (`80` to `160`) |
| `density` | `compact` or `comfortable`: spacing in the side bar, status bar, start page and session list |
| `radius` | Corner roundness in pixels (`0` to `16`; default `6`) |
| `hide` | UI elements to hide: `status-bar`, `workspace-button` (workspace name in the status bar), `workspace-strip` (top bar), `overview-start`, `overview-groups`, `overview-table`, `overview-recent`, `overview-limits` |

Visual overrides require no extra permission and apply while the mod is enabled. If two mods set the same field, the one
later alphabetically wins. Choices you make under **Settings > Look** override mods; leave a setting on **Default** to
let mods control it.

## Changing Lattice itself

For deeper changes such as custom panel layouts, new agents, or modifying the session list or terminal, use
**Customise > Ask an agent > The app itself**. Lattice clones its source so an agent can edit and build a custom version
you can switch to and roll back anytime.
