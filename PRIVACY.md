# Lattice privacy policy

Last updated: 30 December 2026

This policy covers Lattice for Windows and Linux, published by Project Graphite at
<https://github.com/Project-Graphite/lattice>.

## In short

Lattice runs on your PC without a Lattice account, analytics, advertising or tracking.
Project Graphite receives no data unless you use Strata or suggest a change on GitHub.
Lattice connects to the internet only as described below.

## What Lattice connects to

| Where | When | What is sent |
|---|---|---|
| GitHub | Lattice checks for updates shortly after startup and every 12 hours. Turn off automatic checks in **Settings > About**. | GitHub sees your IP address when Lattice requests the latest release information. The request includes no name, ID or usage data. |
| GitHub | When you open **Settings > About** or choose **What's new** | A request for the release notes |
| GitHub | When you choose **Update** | A request for the setup file or the Linux archive |
| GitHub | When you ask an agent to change Lattice itself | A request for the source code |
| GitHub, through the GitHub CLI | Only when `gh` is installed and signed in. Checks run at most once a minute while the Git panel shows a GitHub repository, about once a minute while a card on a session's board or on the round table's follows a pull request, and when you select a pull request action. | `gh` requests the repository's pull requests and sends what you enter when creating one. It uses its existing sign-in credentials without sharing them with Lattice. |
| Anthropic or OpenAI, through Claude Code or Codex | Only when you select the button to generate a commit message or pull request | For commits, the agent receives staged changes. If nothing is staged, it receives all changes, including new file contents. For pull requests, it receives the branch changes. Other inputs include changed file names, recent commit messages, the repository's pull request template and your text. Lattice starts the agent with its existing sign-in and never sees the credentials. |
| Anthropic, OpenAI or Google | Only when you press **Run installer** to install Claude Code, Codex or Antigravity | Lattice shows the provider's install command before you run it. The command downloads the agent from `claude.ai`, `chatgpt.com` or `antigravity.google`. The provider controls what else the command sends. |
| Your repository's remote, through Git | When you select **Fetch**, **Pull** or **Push**. Background requests require you to enable them in the Git panel. | Git sends commits you push and requests new commits. It uses its existing credentials without sharing them with Lattice. |
| Strata | When you use the Strata tab or the notes panel | Your sign-in or access token, and the notes, searches and to-dos you work with |
| Google, through Antigravity | Only if you have Antigravity sessions. Checks run every 15 minutes while Lattice is open and when you open Usage. Turn off **Usage** or **Antigravity** in **Customise** to stop them. | Lattice runs `agy usage` to check your plan limits. Antigravity uses its existing credentials without sharing them with Lattice. |
| Anthropic, through Claude Code | Only if you have Claude Code sessions. Checks run every 15 minutes while you use Lattice, every 5 minutes while a session is working and when you press the button in Usage. Turn off **Usage** or **Claude Code** in **Customise** to stop them. | Lattice runs `claude` to check plan limits and spending without using tokens. Claude Code uses its existing credentials without sharing them with Lattice. |
| Anthropic, through Claude Code | Only when you press **Call** | Claude Code starts its own voice call with its existing sign-in. Claude Code uses the microphone and speakers and exchanges the sound with Anthropic. The sound never passes through Lattice. Claude Code saves the words of the call with the session, and Lattice shows them in the conversation. |
| OpenAI or Google, through Codex or Antigravity | When you open the agent's model list while making a request or in a conversation | Lattice runs `codex debug models` or `agy models` to list the models available to your account. Lattice never sees your sign-in credentials. |
| Your phone alert service | Only if you enable phone alerts in **Settings > Alerts** | The session title, project, pending action and start of the request. Webhooks also receive the session ID and time. If you set an access token, Lattice includes it. |
| Discord, through its app on this PC | Only if you enable the **Discord** mod in **Customise** | Your use of Lattice, its version, when you started using it, which agents are working or waiting for a reply and how many. Optional details include models, today's token count, open folder name, session branch and session title. You can turn off any of these details in the mod. Discord shows this information on your profile to people who can see your activity and loads activity images from GitHub. |
| Your tablet or phone, through Slate or Duet | Only if you enable the **Slate** or **Duet** mod in **Customise** | The app on your PC receives each session's title, agent, folder, branch, model, status and current activity. It also receives available starting folders, token usage by day and model, and plan limits. The app can share these with your tablet or phone under its own privacy policy. |
| Web pages | When you open a web tab with a page | Standard browser requests. Address bar searches go to Google. The start page and suggestions also request site icons directly from the sites. |
| Sites an HTML file names | When you open an `.html` or `.htm` file, which shows it as a page | The page's scripts run. It can load from and send to any `https` site its author chose, as in a browser, including what is in the page and what you type in it. It has none of the cookies or sign-ins of your web tabs. |

Apart from the connections above, your sessions, terminals, folders, usage and limits stay on this PC.
With the **Slate** or **Duet** mod enabled, your tablet or phone receives sessions, folders, usage and
limits through that app. It can also open, resume or start sessions on this PC.

Mods can run programs and open pages. Lattice shows what each mod wants to run before you decide.
The mod stays inactive until you allow it.

## Programs you run from Lattice

Claude Code, Codex, Antigravity, Git, language servers and programs you start in a terminal follow
their own policies on what they send and to whom. Lattice adds nothing to what they send.

While **Live conversations** is on, Claude Code, Codex and Antigravity can use Lattice to read
terminals, open tabs, problems and web pages in their workspace. On Windows this includes pictures of
a page, its errors and its failed requests. They can also use pages, run JavaScript in pages of this
computer and run commands in terminal tabs. Each agent's own permission rules apply. What an agent
reads becomes part of the conversation sent to its model. Private tabs are excluded.

Pages Claude Code opens with Playwright use a separate profile from your web tabs.
If you resume a session with another agent, that agent reads the conversation so far.

## What Lattice reads

- To list and display sessions, Lattice reads local session files from Claude Code, Codex and
  Antigravity and Claude Code's background session records.
- To show which agent started another at the round table, Lattice reads the command, folder and start
  time of Claude Code, Codex and Antigravity processes and the session ID they pass to child processes.
  It reads the agent's environment and those of its parent processes, keeping only the session ID
  from them. It checks every 3 seconds while Lattice is in the foreground and an agent is working,
  and when you open the round table. Turn off **Round table** in **Customise** to stop these checks.
- What agents put on the round table's shared board. When an agent reads that board, it also gets the
  title, folder and current task of the other sessions at its table, and sends them to its provider
  like anything else it reads.
- The folders you open.
- On Windows, Lattice looks at which programs play sound, so the volume mixer can show its own sound and
  that of its pages and agents as Lattice. It never records sound or changes its volume.
- Lattice checks Claude Code and Codex extension names in VS Code and editors based on it.
  This lets it use a bundled agent if you haven't installed the agent separately.
- Lattice asks each agent for its sign-in status when it starts and while **Set up your agents** is open. While an agent is
  signed out, Lattice asks again when you return to its window.
- Lattice reads snippets from your VS Code folder. It reads session groups from VS Code's Claude Code
  panel only when you import them.
- If you use WSL, Lattice reads sessions for these agents in running WSL distributions.
  While Claude Code runs there, Lattice checks its active and background session records every
  2 seconds and reads the end of a conversation for the notification.
- For suggestions, Lattice reads another browser's bookmarks and history only if you enable them.
  This data stays on your PC and is never sent anywhere.
- When you choose a browser under **Bring in bookmarks**, Lattice reads its bookmarks and shows how
  many there are. When you confirm, Lattice copies them, along with the site icons the browser already has.
  It writes nothing to the browser and requests nothing from the sites.
- When you open settings, Lattice checks which extensions your browsers have and copies the ones
  you enable. Each extension controls what it does in web tabs and what it sends.

## What Lattice keeps

| Where | What |
|---|---|
| `%LOCALAPPDATA%\Lattice` | Settings, workspaces and their sessions, windows, open tabs, groups, mods and unsaved text. Session boards stay until the agent removes them or you delete the session. Up to 20 earlier versions of each stay until you delete the session, and so does the work its agent put on the round table's shared board. Lattice indexes sessions and their text and keeps the last 50 alerts with session titles and the start of each request. It also keeps the release notes it loaded, so you can read them offline. |
| `%LOCALAPPDATA%\Lattice` | For 7 days each, Lattice keeps images pasted into messages, copies of conversations resumed with another agent, messages saved to files because they exceed command length limits and instructions for agents you ask to change Lattice. |
| `%LOCALAPPDATA%\Lattice` | The model and mode of open Antigravity terminals, plus a copy of any settings file used to start them (7 days). Copies of Codex and Antigravity session databases in WSL. |
| `%LOCALAPPDATA%\Lattice` | Cookies and history for web tabs and pages opened by Playwright, plus copies of enabled browser extensions and the data they save. |
| `%LOCALAPPDATA%\Lattice` | Your bookmarks and the icons of their sites, and which bookmarks of your browsers were already brought in |
| `%LOCALAPPDATA%\Lattice` | Compressed earlier versions of text files you open or edit. Limits are 50 versions per file, 30 days and 100 MB total. Lattice excludes files that appear to contain secrets or that Git ignores. |
| `%LOCALAPPDATA%\Beacon` | Beacon's settings and its history of what your agents did |
| Windows Credential Manager, or your keyring on Linux | The Strata access token |
| Each agent's own settings | The connection to Beacon, only for the agents you connect in **Settings > Agents** |

On Linux the first two folders are `~/.local/share/lattice` and `~/.local/share/beacon`.

Uninstall Lattice in Windows Settings or run `install.sh --remove` on Linux. Uninstalling also
disconnects your agents. Then delete both data folders and the `Lattice/Strata` entry in Credential
Manager or your keyring. If Beacon is also installed, keep its folder and connection. Beacon still
uses both.

Web tabs run on Microsoft Edge WebView2, part of Windows, which has
[its own privacy terms](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy),
or on WebKitGTK on Linux. Private tabs keep nothing once closed, except pages you
bookmark there.

## Changes and questions

Changes to this policy are listed in this file's history. For questions, open an issue at
<https://github.com/Project-Graphite/lattice/issues>.
