# Install Lattice

## Windows

Download `Lattice-Setup-<version>.exe` from the
[newest release](https://github.com/Project-Graphite/lattice/releases/latest) and open it. It needs
Windows 11 and no administrator rights. The setup file isn't code signed yet, so Windows may say it
doesn't know the publisher; choose **More info**, then **Run anyway**. Each release also carries
[proof of where it was built](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations):
`gh attestation verify <file> --repo Project-Graphite/lattice --signer-repo Project-Graphite/actions`.

## Linux

Download `lattice-<version>-linux-x86_64.tar.gz` from the
[newest release](https://github.com/Project-Graphite/lattice/releases/latest), then:

```sh
tar -xzf lattice-*-linux-x86_64.tar.gz
sh lattice-*-linux-x86_64/install.sh
```

It installs for you alone, without `sudo`, into `~/.local/lib/lattice`, adds Lattice to your applications
and puts `lattice` in `~/.local/bin`. It needs glibc 2.36 or later (Debian 12, Ubuntu 24.04, Fedora 37),
WebKitGTK 4.1 and a graphics driver with Vulkan or OpenGL, and says which library is missing.

Most things work as on Windows. These don't:

- On a Wayland desktop Lattice runs through XWayland, and the shortcut that works in every program is not
  available. Bind a key to `lattice` in your desktop's settings instead: it brings the open window forward.
- Zoom applies the next time Lattice starts.
- Web tabs run on WebKitGTK and can't be saved as a picture.
- Files you copy in Lattice paste in Lattice, not in your file manager.
- Beacon can't jump to an agent's own window and doesn't notice when you step away.
- The tray icon needs a desktop that shows them. GNOME needs its AppIndicator extension.
- WSL, Slate and Duet are for Windows only.

## Set up your agents

The first time Lattice starts, it shows Claude Code, Codex and Antigravity and what each one still needs.
**Install** shows the official command of its maker and runs it in a terminal in that window, only after you
press **Run it**. **Sign in** opens the agent's own sign-in, and **Connect** is described below. Then pick a
folder and start your first session. When everything is ready already, the window doesn't open. It opens once by
itself. After that you find it under **Settings > Agents > Set up**, or as **Set up your agents** in the command
palette.

Then a short tour points at the main parts of the window, in five steps at most. You can keep working while it is open.
**Skip** ends it, and it doesn't come back by itself. To see it again, press `Ctrl+K` and choose **Take the tour**.

If you use Claude Code or Codex only through its extension in VS Code, VS Code Insiders, Cursor, Windsurf or
Antigravity, there is nothing to install: Lattice uses the program inside the newest version of that extension. One you
installed yourself comes first. In WSL the agent has to be installed in the distribution itself.

## Connect your agents

The start page lists the agents it found that aren't connected yet, with the file each one keeps its
settings in. **Connect** connects them all, backs those files up first and has Codex trust the new hooks.
**Show the changes** shows every line before anything is written, and **Not now** puts the list away.

**Settings > Agents** connects, repairs and disconnects each agent. If you already use the Beacon app, its
connections work here as they are.

Lattice knows a Claude Code account by its folder: the usual one, the one `CLAUDE_CONFIG_DIR` points to,
those in `~/.claude-profiles` and any you add under **Settings > Agents > Another Claude folder**. The past
sessions of all of them are listed, and one goes on under the account it belongs to. For Codex, Lattice
follows `CODEX_HOME`.

## Update

When a new version is out, a bar at the bottom of the window offers it. **Update** downloads it, checks
it and puts it in place while you keep working, and it starts the next time you open Lattice or when you
choose **Restart now**. If the new version doesn't start, the one you had comes back. **Settings > About**
looks for a new version straight away and switches the automatic look off.

## Remove

Uninstall Lattice in Windows' settings. That also disconnects your agents, unless the Beacon app is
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

Your own copy of Strata works too: change the address in **Settings > Web**. It has to start with
`https://`, unless it runs on this PC.

Strata gives and takes only plain text here, so pages and notes written elsewhere open read only. Choose
**Edit as text** to change one. You don't see its formatting, images and tables here, but Strata keeps
them. Your own copy of Strata needs version 2.1.1 or later for that.
