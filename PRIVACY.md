# Lattice privacy policy

Last updated: 27 December 2026

This policy covers Lattice for Windows and Linux, published by Project Graphite at
<https://github.com/Project-Graphite/lattice>.

## In short

Lattice runs on your PC and has no account, no analytics, no advertising and no tracking. Project
Graphite receives nothing from it, unless you use Strata or suggest a change on GitHub yourself.
Lattice goes on the internet only for the things listed below.

## What Lattice connects to

| Where | When | What is sent |
|---|---|---|
| GitHub | Shortly after Lattice starts and every 12 hours, to look for a new version. Switch it off in **Settings > About**. | A plain request for the newest release. Like every web request it shows your IP address. It holds no name, id or usage. |
| GitHub | When you choose **Update** | A request for the setup file or the Linux archive |
| GitHub | When you ask an agent to change Lattice itself | A request for the source code |
| GitHub, through the GitHub CLI | Only if `gh` is installed and signed in: at most once a minute while the Git panel shows a GitHub repository, and when you press a pull request button | `gh` asks for that repository's pull requests with its own sign-in, and sends what you type when you create one. Lattice doesn't see the sign-in. |
| Anthropic or OpenAI, through Claude Code or Codex | Only when you press the button that lets an agent write a commit message or a pull request | For a commit message, the staged changes, or every change with the contents of new files when nothing is staged. For a pull request, the changes on its branch. Also the names of the changed files, recent commit messages, the repository's pull request template and what you typed. Lattice starts the agent's own program with the sign-in it already has, and doesn't see that sign-in. |
| Anthropic, OpenAI or Google | Only when you press **Run it** to install Claude Code, Codex or Antigravity | The maker's own install command, which Lattice shows you first, downloads the agent from `claude.ai`, `chatgpt.com` or `antigravity.google`. What else it sends is up to the maker. |
| Your repository's remote, through Git | When you press **Fetch**, **Pull** or **Push**, and in the background only if you turn that on in the Git panel | Git sends the commits you push and asks for new ones, with the sign-in it already has. Lattice doesn't see that sign-in. |
| Strata | When you use the Strata tab or the notes panel | Your sign-in or access token, and the notes, searches and to-dos you work with |
| Google, through Antigravity's own program | Every 15 minutes while Lattice is open and when you open Usage, only if you have Antigravity sessions. Switch **Usage** or **Antigravity** off in **Customise** to stop it. | Lattice runs `agy usage`, which asks for your plan limits with the sign-in Antigravity already has. Lattice doesn't see that sign-in. |
| Anthropic, through Claude Code's own program | Every 15 minutes while you use Lattice, every 5 while a session works, and when you press the button in Usage, only if you have Claude Code sessions. Switch **Usage** or **Claude Code** off in **Customise** to stop it. | Lattice runs `claude` with a question about your plan limits and what you spent. It uses the sign-in Claude Code already has and no tokens. Lattice doesn't see that sign-in. |
| OpenAI or Google, through Codex's or Antigravity's own program | When you open the list of models for that agent while asking it something or in a conversation | Lattice runs `codex debug models` or `agy models`, which ask for the models your account can use. Lattice doesn't see the sign-in. |
| The service you choose for alerts on your phone | Only if you turn this on in **Settings > Alerts** | The session's title and project, what it waits for and the start of the request. A webhook also gets the session's id and the time. Your access token goes with it, if you set one. |
| Discord, through its app on this PC | Only with the **Discord** mod on in **Customise** | That you use Lattice, its version, since when, how many agents are working or waiting for an answer, and which ones. Only if you switch them on under the mod: their models, how many tokens you used today, the name of your open folder, the branch of a session in it and the title of a session. You can switch any of it off there. Discord shows it on your profile to the people who can see your activity, and gets the pictures on it from GitHub. |
| Your tablet or phone, through Slate or Duet | Only with the **Slate** or **Duet** mod on in **Customise** | Lattice gives the app on your PC your sessions with their title, agent, folder, branch, model, state and what a running one is doing, the folders you can start in, your token use by day and model, and your plan limits. The app can pass these to your tablet or phone, under its own privacy policy. |
| Web pages | When you open one in a tab | What any browser sends. Words you type in the address bar go to Google as a search. The start page and suggestions also get your sites' icons, from the sites themselves. |

Everything else stays on the PC: your agents' sessions, terminals, folders, usage and limits. The
exception is the **Slate** and **Duet** mods. With one on, your tablet or phone gets your sessions,
folders, usage and limits through that app, and can open, continue or start a session on this PC.

Mods can run programs and open pages. A mod does nothing until you allow it, and Lattice shows what it
wants to run first.

## Programs you run from Lattice

Claude Code, Codex, Antigravity, Git, language servers and anything you start in a terminal are
programs of their own. What they send, and to whom, is up to them and their own policies. Lattice does
not add to it. In a live conversation Claude Code can read the terminals, open tabs, problems and web pages of its
workspace through Lattice, by its own permission rules, and run commands in terminal tabs. What it reads becomes part of the conversation that it sends to
its model. Private tabs are left out. Pages that
Claude Code opens with Playwright have a profile of their own, apart from your web tabs. When you continue a session in another agent, that agent reads the conversation so far.

## What Lattice reads

- The session files that Claude Code, Codex and Antigravity keep on your PC, and what Claude Code
  notes about its background sessions, to list and show them.
- The command, folder and start time of the Claude Code, Codex and Antigravity programs that run on
  your PC, and the session id those agents give to what they start, to seat an agent beside the one
  that started it. For that id Lattice reads the environment of the agent and of the programs above it,
  and keeps nothing else of it. It looks every 3 seconds while Lattice is in front and an agent works,
  and when you open the round table. Switch **Round table** off in **Customise** to stop it.
- The folders you open.
- The names of the Claude Code and Codex extensions of VS Code and the editors built on it, to use the agent
  inside them when you haven't installed it on its own.
- Whether each agent is signed in, which Lattice asks the agent's own program while **Set up your agents** is open
  and at the first start.
- In VS Code's own folder, your snippets. Also the session groups of its Claude Code panel, only when
  you bring them in.
- In a running WSL distribution, the sessions of the same agents, if you use WSL. While Claude Code runs
  there, Lattice reads its notes about running and background sessions every 2 seconds, and the end of a
  conversation to put it in the notification.
- The bookmarks and history of your other browsers, only if you turn on their suggestions. They are
  used on the PC and are not sent anywhere.
- Which extensions those browsers have, when you open the settings. The ones you switch on are copied.
  What they do in a web tab, and what they send, is up to them, as in any browser.

## What Lattice keeps

| Where | What |
|---|---|
| `%LOCALAPPDATA%\Lattice` | Settings, workspaces with the sessions started in them, windows, open tabs, groups, mods, text you haven't saved yet, the board of each session that has one (until its agent removes it or you delete the session), pictures you paste into a message, a copy of a conversation you continue in another agent, messages to an agent that had to go in a file because they were too long for a command and the instructions for an agent you ask to change Lattice (7 days each), the last 50 alerts with the title of the session and the start of what it asked, the model and mode of open Antigravity terminals, with a copy of a settings file you start them with (7 days), an index of your sessions and of the words said in them, the web tabs' cookies and history, those of the pages Playwright opened, a copy of each browser extension you switch on and what it saves, copies of the session databases that Codex and Antigravity keep in WSL, and compressed earlier copies of text files you open or change (50 per file, 30 days, 100 MB in all; files that look like secrets or that Git ignores are left out) |
| `%LOCALAPPDATA%\Beacon` | Beacon's settings and its history of what your agents did |
| Windows Credential Manager, or your keyring on Linux | The Strata access token |
| Each agent's own settings | The connection to Beacon, only for the agents you connect in **Settings > Agents** |

On Linux the first two folders are `~/.local/share/lattice` and `~/.local/share/beacon`.

To remove all of it, uninstall Lattice in Windows' settings, or with `install.sh --remove` on Linux,
which also disconnects your agents. Then delete the two folders and the `Lattice/Strata` entry in
Credential Manager or your keyring. When the Beacon app is installed too, it keeps using the connection
and its folder, so they stay.

Web tabs run on Microsoft Edge WebView2, part of Windows, which has
[its own privacy terms](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy),
or on WebKitGTK on Linux. Private tabs keep nothing once closed.

## Changes and questions

Changes to this policy are listed in this file's history. For questions, open an issue at
<https://github.com/Project-Graphite/lattice/issues>.
