<p align="center"><img src=".images/icon.png" width="96" alt="Lattice"></p>

<h1 align="center">Lattice</h1>

<p align="center">Claude Code, Codex and Antigravity in one native window on Windows or Linux, alongside your terminals, folders, Git and the web.</p>

<p align="center">
  <img src=".images/tour.webp" width="900" alt="A tour of Lattice showing an agent waiting for permission, a conversation and the round table">
</p>

One coding agent is easy to keep an eye on. I use three, and I kept touring my own terminals to find the one that had stopped ten minutes ago to ask me something.

That's why I made Lattice.

## What's in the window

All your sessions share one list. You can see who's still working and who needs you. If you remember something an agent said last week but have no idea which session it was in, search for the words and jump straight to the message.

A session opens in its terminal, or in its conversation if you choose that in **Settings > Agents**. Press `Ctrl+Shift+I` to switch between them. Everything the agent did along the way folds into one line, leaving the answer in full. Open a step to see exactly what changed or what a command printed.

You can keep a file open beside the conversation and look through the Git changes as you go. Claude Code, Codex and Antigravity can also work with a visual board, terminals and web tabs inside Lattice, and Claude Code with Playwright's pages on Windows.

There's a round table where the agents sit as little characters and raise a hand when they need you. I can't defend this one, I just like it.

<p align="center">
  <img src=".images/conversation.png" width="440" alt="A conversation: your message, the steps folded into one line and the answer in full">
  <img src=".images/table.png" width="440" alt="The round table: four agents as little characters at one table, three working and one done, and six more at the bar">
</p>

## Install

### Windows 11

Download `Lattice-Setup-<version>.exe` from the [latest release](https://github.com/Project-Graphite/lattice/releases/latest) and open it. You don't need administrator rights. The installer isn't code signed yet, so if Windows warns you about the publisher, choose **More info**, then **Run anyway**.

### Linux

Download `lattice-<version>-linux-x86_64.tar.gz` from the [latest release](https://github.com/Project-Graphite/lattice/releases/latest) and run these commands in the download folder.

```sh
tar -xzf lattice-*-linux-x86_64.tar.gz
sh lattice-*-linux-x86_64/install.sh
```

You bring your own agents. The first time you open Lattice, it helps you install and sign in to any that still need setting up, then shows you around in a few steps.

## Read more

[Installation and setup](docs/install.md) · [Features](docs/features.md) · [Shortcuts](docs/shortcuts.md) · [Settings](docs/settings.md) · [Mods](docs/mods.md)

[How Lattice works](docs/how-it-works.md) · [Connecting another program](docs/connection.md) · [Working on Lattice](docs/develop.md)

## Credits

Lattice uses [Beacon](https://github.com/Project-Graphite/beacon), [gpui-kit](https://crates.io/crates/gpui-kit), [alacritty_terminal](https://github.com/alacritty/alacritty) and [wry](https://github.com/tauri-apps/wry), with icons from [Lucide](https://lucide.dev), [Material Symbols](https://github.com/google/material-design-icons) and the [Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme), and themes based on [Catppuccin](https://github.com/catppuccin/palette), [Gruvbox](https://github.com/morhetz/gruvbox), [Nord](https://github.com/nordtheme/nord) and [Tokyo Night](https://github.com/tokyo-night/tokyo-night-vscode-theme). See [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) for licences.

Lattice is an independent project, neither made nor endorsed by Anthropic, OpenAI, Google or Microsoft.

[MIT licence](LICENSE) · [Privacy](PRIVACY.md) · [Security](SECURITY.md)

Part of [Project Graphite](https://project-graphite.com).
