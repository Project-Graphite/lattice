# Connecting another program

Other programs on the same PC can use this connection to follow Lattice's sessions, open and start them, and send them
messages. [Slate](https://github.com/Project-Graphite/slate) uses it, and so does
[Duet](https://github.com/Project-Graphite/duet) while its **Agents** mod is on. It is available on Windows only.

The connection is active only while Lattice is running and either the **Slate** or **Duet** mod is enabled under
**Customise > Mods**. Lattice identifies Slate and Duet by the connecting process name (or its parent process, for Duet's
Agents mod) and blocks whichever mod is turned off. Any other program is allowed while either mod is enabled. This check
is a preference, not a security boundary: any program running under your user account can read the token.

**Customise > Mods** shows what Lattice sees of Slate and Duet. While that page is on screen, it looks every two seconds.

| Shown | When |
| :--- | :--- |
| **Not installed** | The app is not in its usual folder and not running. |
| **Not open** | The app is installed but not running. |
| **Nothing shown** | The app is running but has no `subscribe` request open. Slate opens one while the tablet shows a Lattice widget, Duet while the phone shows your agents. |
| **Connected** | The app has a `subscribe` request open. |

## Opening the connection

Lattice writes a text file named `endpoint` in `LATTICE_DATA` (or `%LOCALAPPDATA%\Lattice` if unset), with one value per
line. The file is created when the connection opens and deleted when it closes, so read it fresh before each connection.

| Line | Value |
| :--- | :--- |
| 1 | Named pipe path, such as `\\.\pipe\lattice-1f0c...`. |
| 2 | Auth token (64 hexadecimal characters). |
| 3 | [Protocol version](#version) as a whole number. Lattice 0.10 and earlier omit this line, which means version `1`. |

Ignore any line after those.

1. Open the pipe for reading and writing. If it is busy, wait and retry.
2. Send `LAT1` immediately followed by the 64-character token, with no separator or trailing newline. Lattice closes the
   connection if the token does not match.
3. Send one request as a single line of UTF-8 JSON (up to 128 KiB) and read the single-line JSON reply. Each connection
   handles one request.

The pipe opens only for the Windows user who runs Lattice. Keep the token out of logs.

## Requests

| Request | What it does |
| :--- | :--- |
| `{"op":"subscribe"}` | Sends a `snapshot` immediately and another after each change until the connection closes. |
| `{"op":"open","id":"...","resume":false}` | Opens a session. Set `"resume":true` to continue it, with an optional `"text"` message. |
| `{"op":"start","agent":"claude","folder":"..."}` | Starts `claude`, `codex` or `antigravity` in a folder, with an optional `"text"` first message. |
| `{"op":"say","id":"...","text":"..."}` | Sends a message to a session running in Lattice. |
| `{"op":"interrupt","id":"..."}` | Stops the current turn of a session running in Lattice. |

Every reply includes `ok`. When `ok` is `false`, `error` contains a user-facing message. Unrecognised requests fail the
same way.

Pass `"quiet":true` to `open` or `start` to avoid bringing Lattice to the front. Messages can be up to 8,000 characters
and cannot start with `!`, which agents run as a shell command. If a turn is running or waiting for input, Lattice queues
the message for the end of the turn (one per turn) and replies `{"ok":true,"at_turn_end":true}`. Queued messages are
dropped if the terminal closes.

To prevent an agent from prompting itself or another agent, Lattice refuses `say`, `interrupt` and any message-bearing
request from programs running inside an agent session. It also refuses them when the parent process cannot be identified
(for example, if the parent process has already exited).

## What a snapshot holds

Each line is a full snapshot rather than a diff, so the latest line is always complete. The connection closes when Lattice
stops or the mod is turned off.

| Field | Value |
| :--- | :--- |
| `takes` | Extra capabilities supported by this version: `text`, `say` and `interrupt`. |
| `sessions` | Running sessions first, then past sessions. |
| `folders` | Suggested folders for starting a new session. |
| `agents` | Available agents: `claude`, `codex` and `antigravity`. |
| `days` | Daily token totals for the last 30 days, oldest first. |
| `models` | Most-used models, each with `agent`, `name` and `tokens`. |
| `limits` | Plan limits, each with `name` and `windows` (`name`, `used` percentage, and `resets` as a Unix timestamp in milliseconds or `null`). |

Each session includes `id`, `agent`, `title`, `folder`, `branch`, `model` and `at` (last update time in milliseconds).
Running sessions also include `state`, `standing`, `doing` and `terminal` (`true` when Lattice hosts the terminal). Past
sessions include `pinned` and `resumable` (`true` when `open` can resume the session).

`state` is `Needs you`, `Failed`, `Stalled`, `Working`, `Finished` or `Idle`. A session that waits for its own agents,
commands or a set time is `Working` there. `standing` says it more precisely:

| Field | Value |
| :--- | :--- |
| `group` | `busy`, `waiting` (continues by itself), `needs_you`, `done`, `stopped` (by the user), `trouble` or `ready` |
| `words` | What the session is doing or waiting for, such as `Running cargo test` or `Waiting for 3 agents` |
| `short` | The same in one or two words |
| `since` | Unix timestamp in milliseconds at which this began, or `0` when unknown |

## Version

The protocol version covers everything on this page and increments only on breaking changes (removed or redefined fields
and requests).

- Lattice may add new requests and fields without raising the version. Ignore unknown fields.
- If line 3 of `endpoint` is higher than the version your client supports, tell the user to update your program instead
  of guessing.

| Version | Lattice | Change |
| :--- | :--- | :--- |
| 1 | Every release so far | First version. |
