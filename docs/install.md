# Install Lattice

## Windows

1. Download `Lattice-Setup-<version>.exe` from the
   [latest release](https://github.com/Project-Graphite/lattice/releases/latest) and open it. It needs Windows 11, and no
   administrator rights.
2. The installer isn't code signed yet, so if Windows warns you about the publisher, choose **More info**, then
   **Run anyway**.

To verify where a release
[was built](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations),
run `gh attestation verify <file> --repo Project-Graphite/lattice --signer-repo Project-Graphite/actions`.

## Linux

Download `lattice-<version>-linux-x86_64.tar.gz` from the
[latest release](https://github.com/Project-Graphite/lattice/releases/latest), then:

```sh
tar -xzf lattice-*-linux-x86_64.tar.gz
sh lattice-*-linux-x86_64/install.sh
```

This installs Lattice for your user only, without `sudo`, in `~/.local/lib/lattice`. It adds Lattice to your applications
and the `lattice` command to `~/.local/bin`.

It needs glibc 2.36 or later (Debian 12, Ubuntu 24.04, Fedora 37), WebKitGTK 4.1 and a graphics driver with Vulkan or
OpenGL. The installer names any library that is missing.

Linux notes:

- **Global shortcut.** On Wayland, Lattice runs through XWayland. Bind a shortcut to `lattice` in your desktop settings to
  bring the window forward.
- **Zoom.** Changes apply the next time Lattice starts.
- **Web tabs.** Pages run on WebKitGTK (saving a page as an image is Windows-only).
- **Copied files.** File copy and paste works within Lattice.
- **Tray icon.** Requires a desktop that supports tray icons (on GNOME, install the AppIndicator extension).
- **Windows-only features.** WSL, Slate, Duet, jumping to an external agent window and away-from-PC detection are Windows-only.

## Set up your agents

The first time Lattice starts, it lists Claude Code, Codex and Antigravity and what each one still needs:

- **Install** shows the official install command and runs it in a built-in terminal when you choose **Run installer**.
- **Sign in** opens the agent's sign-in flow.
- **Connect** links the agent to Lattice, as described below.
- **Try again** appears when an agent doesn't answer within 15 seconds. Lattice ends the program it asked.

If every agent is ready, setup is skipped. Otherwise pick a folder and start your first session. You can reopen setup from
search (`Ctrl+K`) with **Set up your agents**.

After setup, a short tour highlights the main parts of the window in up to five steps while you keep working. Choose
**Skip** to end it. If you already have tabs open or used an earlier version, a line at the bottom offers the tour instead.
Replay it from search with **Take the tour**.

If you use Claude Code or Codex only through its extension in VS Code, VS Code Insiders, Cursor, Windsurf or Antigravity,
there is nothing extra to install: Lattice uses the program inside the newest version of that extension. A standalone
install takes priority. In WSL, install the agent inside the distribution.

## Connect your agents

**Finish setting up** on the start page lists what is still missing: no agent installed, an agent that is signed out or one
that isn't connected yet. The cross on a line hides it for good. For an agent that isn't connected:

- **Connect** backs up its settings file, adds the hooks and marks them as trusted in Codex.
- **Preview changes** shows every line before anything is written.

Connect, repair or disconnect each agent later under **Settings > Agents**. Connections made by the Beacon app work here
as they are.

Lattice finds Claude Code accounts by their folder: the default one, the one in `CLAUDE_CONFIG_DIR`, those in
`~/.claude-profiles` and any you add under **Settings > Agents > Claude Code > Another Claude folder**. Past sessions of
every account are listed, and each one continues under its own account. For Codex, Lattice follows `CODEX_HOME`.

## Update

When a new version is available, a banner appears at the bottom of the window. **Update** downloads, verifies and installs
it while you keep working. The new version runs when you choose **Restart now** or reopen Lattice. If it fails to start,
Lattice rolls back to the previous version.

On Windows, agents and commands in terminals go on while Lattice restarts, so it doesn't wait for them.

While something works that would end, **Restart when idle** waits for it and then restarts by itself. The banner shows whom it
waits for, and **Cancel** ends the wait. Lattice waits for:

- agents at work without a terminal, and on Linux every agent, with their helpers, background commands and scheduled wake-ups
- on Linux, commands in terminals
- a question from such an agent, for up to five minutes
- typing, unsaved files, notes or messages, downloads, calls and open dialogs

Then it counts down five seconds, and goes back to waiting if work starts. [Closing Lattice](#close) ends the wait. If you restart at
once, sessions that were interrupted [go on by themselves](features.md#sessions).

Under **Settings > About**, you can choose **Check for updates** or turn off **Check automatically**.

**What's new** in the banner opens the changelog in **Settings > About**, with the release notes of each version. Once
loaded, you can read them offline.

## Close

With nothing at work, closing the window closes Lattice. While something works, Lattice asks:

- **Keep running** hides Lattice in the system tray until nothing is left, then closes it after a countdown of five
  seconds. The icon says, for example, **Closes when idle · 2 agents working, 1 command running**. Its menu has
  **Open Lattice**, which ends the wait, and **Stop and close**.
- **Stop and close** ends agents and commands and closes at once. Interrupted sessions
  [go on by themselves](features.md#sessions) when you open Lattice again.
- **Cancel** changes nothing.

Closing ends every terminal, so Lattice waits for all agents and commands, for the same reasons as **Restart when idle**. The
other differences:

- An agent's question keeps Lattice open until you answer it. Lattice notifies you, also with the Beacon module off,
  unless you turned off **Notify when an agent needs me**.
- Files with unsaved edits, unsaved notes and downloads keep it open.
- A call ends when the window hides. The question says so.
- A command that never ends, such as a development server, keeps Lattice open until you stop it.
- A prompt or message you have not sent doesn't keep it open.

On Linux, or when Windows shows no tray, the window is minimised instead, and its title says what Lattice is waiting for.

To hide Lattice in the tray every time you close it, turn on **When I close Lattice** under **Settings > General**. It
then stays there without asking until you choose **Quit**.

## Remove

On Windows, uninstall Lattice in **Settings > Apps**. This also disconnects your agents, unless the Beacon app is
installed and still uses the connection. If Lattice crashed and its terminals are still running, the uninstaller says how
many and stops them when you go on. Your settings stay in `%LOCALAPPDATA%\Lattice` until you delete
that folder.

On Linux, run `sh ~/.local/lib/lattice/install.sh --remove`. Your settings stay in
`~/.local/share/lattice`.

## Build it yourself

Needs Rust 1.100 or later and Visual Studio Build Tools with the C++ workload.

```powershell
.\scripts\install.ps1
```

This builds the app and Beacon's helper, copies both to `%LOCALAPPDATA%\Programs\Lattice` and adds a
Start menu shortcut. It can run while Lattice is open.

On Linux, you need Rust 1.100 or later and the packages listed in `scripts/linux/packages.txt` (using Debian and Ubuntu
package names). This builds the release archive in `dist`:

```sh
sudo apt install $(cat scripts/linux/packages.txt)
sh scripts/linux/package.sh
```

## Connect Strata's notes

Turn on **Strata and notes** in **Customise > Mods** first. The Strata tab uses its own sign-in. The notes panel needs an access token:

1. Open the notes panel with `Ctrl+J` and choose **Create a token**.
2. Give it `items:read`, `items:write`, `spaces:read` and `account:read`.
3. Paste it into the panel. Windows Credential Manager (or your Linux keyring) stores it for that address only.

To use a self-hosted Strata instance, change the address in **Settings > Web**. It must start with `https://` unless it runs
locally.

Lattice edits plain text, so formatted pages and notes open read-only. Choose **Edit as text** to change one. Strata
keeps the formatting, images and tables. A self-hosted Strata needs version 2.1.1 or later for this.
