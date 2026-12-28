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
[newest release](https://github.com/Project-Graphite/lattice/releases/latest), then:

```sh
tar -xzf lattice-*-linux-x86_64.tar.gz
sh lattice-*-linux-x86_64/install.sh
```

This installs Lattice for your user only, without `sudo`, in `~/.local/lib/lattice`. It adds Lattice to your applications
and the `lattice` command to `~/.local/bin`.

It needs glibc 2.36 or later (Debian 12, Ubuntu 24.04, Fedora 37), WebKitGTK 4.1 and a graphics driver with Vulkan or
OpenGL. The installer names any library that is missing.

A few things differ from Windows:

- **Global shortcut.** On Wayland, Lattice runs through XWayland. Bind a key to `lattice` in your desktop's settings to
  bring its window forward.
- **Zoom** applies the next time Lattice starts.
- **Web tabs** run on WebKitGTK and can't be saved as a picture.
- **Copied files** paste inside Lattice only, not in your file manager.
- **Beacon** can't jump to an agent's own window or notice when you step away.
- **Tray icon.** Your desktop has to support tray icons. GNOME needs its AppIndicator extension.
- **WSL, Slate and Duet** are for Windows only.

## Set up your agents

The first time Lattice starts, it shows Claude Code, Codex and Antigravity and what each one still needs:

- **Install** shows the maker's official command and runs it in a terminal in that window once you press **Run installer**.
- **Sign in** opens the agent's own sign-in.
- **Connect** links the agent to Lattice, as described below.

Then pick a folder and start your first session. You can open this window again under **Settings > Agents > Set up**, or
with **Set up your agents** in the command palette.

A short tour then shows the main parts of the window in up to five steps. You can keep working while it is open, or choose
**Skip** to end it. To see it again, press `Ctrl+K` and choose **Take the tour**.

If you use Claude Code or Codex through its extension in VS Code, VS Code Insiders, Cursor, Windsurf or Antigravity,
Lattice uses the program inside the newest version of that extension. One you installed yourself takes priority. In WSL,
install the agent in the distribution itself.

## Connect your agents

The start page lists agents that aren't connected yet, with the settings file of each one.

- **Connect** backs up those files, connects every listed agent and has Codex trust the new hooks.
- **Show the changes** shows every line before anything is written.
- **Not now** hides the list.

Connect, repair or disconnect each agent later under **Settings > Agents**. Connections made by the Beacon app work here
as they are.

Lattice finds Claude Code accounts by their folder: the default one, the one in `CLAUDE_CONFIG_DIR`, those in
`~/.claude-profiles` and any you add under **Settings > Agents > Another Claude folder**. Past sessions of every account
are listed, and each one continues under its own account. For Codex, Lattice follows `CODEX_HOME`.

## Update

When a new version is available, a bar at the bottom of the window offers it. **Update** downloads, checks and installs it
while you keep working. It starts when you choose **Restart now**, or the next time you open Lattice. If the new version
doesn't start, Lattice goes back to the previous one.

Under **Settings > About** you can check for updates yourself or turn off automatic checks.

## Remove

On Windows, uninstall Lattice in **Settings > Apps**. This also disconnects your agents, unless the Beacon app is
installed and still uses the connection. Your settings stay in `%LOCALAPPDATA%\Lattice` until you delete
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

On Linux it needs Rust 1.100 or later and the packages in `scripts/linux/packages.txt`, which are named as
on Debian and Ubuntu. This makes the same archive a release has, in `dist`:

```sh
sudo apt install $(cat scripts/linux/packages.txt)
sh scripts/linux/package.sh
```

## Connect Strata's notes

Switch **Strata and notes** on in **Customise > Mods** first. The Strata tab uses its own sign-in. The notes panel needs an access token:

1. Open the notes panel with `Ctrl+J` and choose **Create a token**.
2. Give it `items:read`, `items:write`, `spaces:read` and `account:read`.
3. Paste it into the panel. Windows Credential Manager, or your keyring on Linux, keeps it for that
   address only.

To use a self-hosted Strata, change the address in **Settings > Web**. It has to start with `https://`, unless it runs on
this PC.

Lattice edits plain text, so formatted pages and notes open read-only. Choose **Edit as text** to change one. Strata
keeps the formatting, images and tables. A self-hosted Strata needs version 2.1.1 or later for this.
