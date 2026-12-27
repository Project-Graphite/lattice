# Connecting another program

This page describes the connection that other programs on the same PC can use to follow Lattice's sessions, open and
start them, and send them messages. [Slate](https://github.com/Project-Graphite/slate) uses it, and so does
[Duet](https://github.com/Project-Graphite/duet) through its **Agents** mod, which has to be on there. It is for Windows; on
Linux Lattice has no mods that use it.

It exists only while Lattice is open and at least one of the **Slate** and **Duet** mods is on, under
**Customise > Mods**. Lattice knows Slate and Duet by the name of the program that connects, or of the one that
started it, as Duet does with its Agents mod, and refuses the one whose mod is off. That is a preference, not a
protection: any program that runs as you can read the token. Any other program is let in while either mod is on.

## Opening the connection

`endpoint` is a text file in `LATTICE_DATA` when it is set, otherwise in `%LOCALAPPDATA%\Lattice`, with one value on each
line. It is written when the connection opens and removed when it closes, so read it again before every connection.

| Line | Value |
| :--- | :--- |
| 1 | Name of the pipe, such as `\\.\pipe\lattice-1f0c...`. |
| 2 | Token: 64 hexadecimal characters. |
| 3 | [Version of the connection](#version), a whole number. Lattice 0.10 and earlier do not write it, which means version `1`. |

Ignore any line after those.

1. Open the pipe for reading and writing. When it is busy, wait for it and try again.
2. Send the 4 characters `LAT1` followed by the 64 characters of the token, with nothing between or after them. Lattice
   closes the connection when the token is wrong.
3. Send one request as a line of JSON in UTF-8, up to 128 KiB, and read the reply, also a line of JSON. Each connection
   takes one request.

The pipe opens only for the Windows user who runs Lattice. Keep the token out of logs.

## Requests

| Request | What it does |
| :--- | :--- |
| `{"op":"subscribe"}` | Replies with a `snapshot` now and another after every change, until the connection closes. |
| `{"op":"open","id":"...","resume":false}` | Opens a session. With `"resume":true` it continues it, and `"text"` is its next message. |
| `{"op":"start","agent":"claude","folder":"..."}` | Starts `claude`, `codex` or `antigravity` in a folder, with `"text"` as its first message. |
| `{"op":"say","id":"...","text":"..."}` | Types a message into a session that Lattice runs. |
| `{"op":"interrupt","id":"..."}` | Stops the current turn of a session that Lattice runs. |

Every reply has `ok`. When it is `false`, `error` holds a sentence for the user. A request Lattice does not know fails
this way.

`open` and `start` take `"quiet":true` to leave Lattice's window where it is. A message has up to 8000 characters and
cannot start with `!`, because agents run that as a command. While a turn runs or the agent waits for an answer, Lattice
holds a message and types it when the turn ends, one for each turn, and replies `{"ok":true,"at_turn_end":true}`. It
drops held messages when the terminal closes.

Lattice refuses `say`, `interrupt` and any request with a message from a program that runs inside an agent session, so
that an agent cannot prompt itself or another one. It also refuses them when it can't tell what started the program,
such as when the program that did has ended.

## What a snapshot holds

Each line is a complete picture, not a difference, so the newest line is always enough. When the connection closes,
Lattice has stopped or the mod was switched off.

| Field | Value |
| :--- | :--- |
| `takes` | What this version understands beyond opening and starting: `text`, `say` and `interrupt`. |
| `sessions` | Running sessions first, then past ones. |
| `folders` | Folders to offer for a new session. |
| `agents` | Agents that can be started: `claude`, `codex` and `antigravity`. |
| `days` | Tokens used on each of the last days, oldest first. |
| `models` | The models used most, each with `agent`, `name` and `tokens`. |
| `limits` | Plan limits, each with a `name` and its `windows`: `name`, `used` in percent and `resets` in milliseconds since 1 January 1970 UTC, or `null`. |

A session has `id`, `agent`, `title`, `folder`, `branch`, `model` and `at`, the time of its last change in milliseconds. A
running one also has `state`, `doing` and `terminal`, which is `true` when Lattice runs its terminal. A past one has
`pinned` and `resumable`, which is `true` when `open` can continue it.

## Version

The version covers everything on this page. It goes up only when something here is removed or changes its meaning.

- Lattice can add requests and fields at any time without a new version. Ignore a field you do not know.
- When line 3 of `endpoint` is higher than the version you were written for, tell the user that your program needs an
  update instead of guessing.

| Version | Lattice | Change |
| :--- | :--- | :--- |
| 1 | Every release so far | First version. |
