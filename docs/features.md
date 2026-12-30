# What Lattice does

[Sessions](#sessions) · [Conversations](#conversations) · [The message box](#the-message-box) · [Reviewing changes](#reviewing-changes) · [Workspaces and tabs](#workspaces-and-tabs) · [Terminals](#terminals) · [Files and code](#files-and-code) · [Git](#git) · [Web tabs](#web-tabs) · [Alerts](#alerts) · [Usage and setup](#usage-and-setup) · [Look and feel](#look-and-feel) · [Mods](#mods) · [Screens](#screens)

## Sessions

- **One list for every agent.** Claude Code, Codex and Antigravity sessions appear together with their state, folder and branch.
- **Search everything that was said.** Results show the words, who said them and when, and open the conversation at that message. You can also filter by agent or state.
- **Delegated jobs stay with their session.** A job that an agent started without a window, such as `claude -p`, `codex exec` or `agy -p`, stands under the session that started it. The arrow and the number beside a session unfold its jobs, and a folded session shows how many work and whether one needs you. Jobs follow their session through groups, search, filters and workspaces, unless you pin or archive a job on its own. Jobs whose starter is unknown or deleted are under **Other jobs** at the end. Claude Code writes down who started a job. For Codex and Antigravity, Lattice has to see the job run, so it can miss short ones and those from before. Turn off **Show delegated jobs** in the filter to hide them all.
- **Organise.** Rename, pin, archive or delete sessions, one at a time or several with `Ctrl` or `Shift`. **Mark as unread** keeps a session in sight until you open it again. New names reach Claude Code and Codex too.
- **Export.** **Copy or save** gives you the whole conversation as Markdown.
- **Delete session…** deletes a session and its conversation. Its delegated jobs stay unless you choose to delete them too. Claude Code sessions go to the recycle bin, Codex and Antigravity CLI use their own delete commands, and Antigravity app sessions are removed from Lattice only. Files the session changed stay untouched.
- **Pick up where you left off.** Write in the message box of an older session and send it. Nothing starts before that. **Terminal** in the header opens the session in its terminal without sending anything. If the folder is now on another branch, or the session's worktree is gone, the conversation says so and has a button to fix it.
- **Agents work on through a restart.** On Windows, Claude Code, Codex and Antigravity in terminals keep running while Lattice restarts or updates, or if it crashes, also inside WSL. After a crash, Lattice opens again by itself, at most once in ten minutes. Each session is back in its tab, as a conversation or as a terminal, with your unsent message and any open question. An agent you started by typing its command goes on with its terminal. Lattice never opens a session a second time while it runs.
- **Interrupted sessions resume.** When a session does end with Lattice while its agent works, for example because the PC was off, or on Linux, it resumes the next time Lattice opens, two at a time, with its account, folder, model and permissions. The agent is told what stopped and checks what is already done before it goes on. A session that waited for you waits again until you press **Resume**, which stands in place of **Send** while the message box is empty. So does a session that was interrupted a third time in a row. You can also write something new and send that instead. The line below the message box says since when the session is stopped and, if it couldn't resume, why: sign-in, folder, plan limit, open elsewhere or the session itself. The cross beside it drops the interrupted work. Unsent messages come back in the message box. A draft keeps its pictures.
- **Sessions open somewhere else.** If a session is open in VS Code, another terminal or another Lattice, the message box says where. **Bring it here** waits until it is closed there, then opens it here and sends nothing. **Cancel** stops the wait. **Show it** brings its window to the front, if Beacon follows the session.
- **Terminals go on through a restart.** On Windows, your terminals and scripts keep running in the same way. Each terminal is back in its tab with the same screen, down to a half-typed line. Closing Lattice still ends them. After that, after the PC was off, and on Linux, a terminal opens again empty in its folder. Lattice never runs your command a second time. Commands an agent runs in a tab go on too, and the agent finds them under the same numbers.
- **Background sessions.** Run a Claude Code session in the background, in its own worktree if you like. It continues after you close its tab or Lattice.
- **Close a tab without stopping the agent.** Lattice asks whether an agent at work should stop or continue. The list then says **Runs without a tab**.
- **Close Lattice while something works.** Lattice names what still runs and asks once. **Keep running** hides it in the system tray, where it says what it is waiting for and closes by itself when nothing is left. **Stop and close** ends everything at once. An agent that needs an answer keeps Lattice open and notifies you, and a file with unsaved edits keeps it open too. Open Lattice again to end the wait. On Linux, and without a tray, the window is minimised instead and its title says what it is waiting for. [What keeps it open](install.md#close).
- **Idle sessions sleep.** After an hour, an idle Claude Code session stops its process to free memory. Its tab stays open, and clicking, typing or sending a message wakes it. Sessions with active work, background work or an unsent message stay awake.
- **What each agent is doing.** Every session says what it is doing or waiting for, with the time: `Thinking`, ``Running `cargo test` ``, `Waiting for 3 agents`, ``Allow `git push`? `` or `Finished`. The words and marks are the same in tabs, the session list, conversations and the floating pill.

  | Mark | Meaning |
  | --- | --- |
  | Moving squares | At work |
  | Clock | Waiting for its own agents, commands or a set time, and continues by itself |
  | Diamond | Needs you |
  | Tick | Finished; green until you have seen it |
  | Small square | Stopped by you |
  | Triangle | Failed or not responding |
  | Dash or moon | Ended or asleep |

  Claude Code names the agents and commands it waits for. Codex tells how many agents it waits for, and Antigravity only that it waits.
- **Status at a glance.** Each session shows its progress and context usage, which turns yellow and then red as it fills up. You can also see its model, effort, cost at list price and pull request.
- **Ask an agent for a new conversation.** Say "start a Codex session that checks the tests" and the agent opens it in a tab behind the others, once you allow it. It is a conversation of your own, not a delegated job, and says at the top which one started it. [How it works](how-it-works.md#what-agents-can-do-in-lattice).
- **Switch agents.** **Resume with another agent…** starts a session of another agent in the same folder and gives it the conversation so far.
- **WSL.** Run your agents and repositories in Linux and Lattice on Windows. Sessions, files, search, terminals, scripts, Git and pull requests all work inside your running distributions. Pull requests need the GitHub CLI inside the distribution.

## Conversations

Sessions open in the terminal by default. Under **Settings > Agents**, set **New sessions open in** to **Conversation** to start there instead. `Ctrl+Shift+I` switches between the two. If a session takes more than ten seconds to start, a line above the message box offers its terminal.

- **Easy to read.** Your messages stand out, the agent's steps fold into one line that says what it is doing, and the answer stays in full. Text appears as it is written.
- **Open any step** to see the diff in colour, the command output, or the image the agent viewed.
- **Find what was said.** `Ctrl+F` searches your messages and the agent's answers. Click the wrench beside the arrows to search its tool calls, thoughts and notes along the way too. Lattice remembers the choice.
- **Pictures.** Click one to enlarge or save it. The pictures you sent and the ones the agent viewed are browsed separately.
- **Diagrams and files.** Mermaid flowcharts and sequence diagrams are drawn in your theme's colours. File names open the file, folder names open in the **Files** panel, and review findings open at their line.
- **Right-click a message** to copy it, save an answer as Markdown, go back to it or copy the session up to it. With text selected, the menu copies the selection, adds it to your message, or opens it in the browser.
- **Answer requests in place.** Permissions, questions, plans and MCP forms wait above the message box. **Always allow…** lets you edit the rule for Claude Code first. On a Claude Team or Enterprise account, your organisation's rule can turn these cards off. Claude Code then asks in its terminal, and the conversation shows that it waits, with the terminal's choices and **Show the terminal**.
- **Edit a change before you allow it.** **Open the whole change** shows it in the full file. With Claude Code, you can remove parts or type over the text, and **Allow** applies your version once.
- **Write notes to the agent.** Use the plus beside a line, or `Shift+Alt+K`, to comment on a file or a diff. Notes go with your next message. **Read the plan** opens a plan as a document, where you can comment before approving it.
- **Follow background work.** The line below the message box counts plan steps, helpers and background commands. Click it to open a helper's conversation, watch a command's output or stop either one. Antigravity's helpers and commands are view-only.
- **A board beside the conversation.** An agent can draw a task board, table, comparison, timeline, diagram, chart or progress bars, show a picture, ask you a question and update it all as work moves on. A card can follow a terminal, a pull request's checks, a helper or a background command. Its mark then changes by itself, and stays as it was when Lattice can't tell. Each session keeps its own, also after the session or Lattice was closed, and the agent is told that it still stands. A copy of a session starts with the board as it is, without comments and without answers the agent hasn't dealt with. A board runs nothing and loads nothing from the web.
- **Read a board your way.** Click a heading to fold it, and a dot shows when something inside has changed. What you folded stays folded after an update and a restart. Right-click to copy a card or the whole board, or to open the terminal or pull request a card follows. Only the agent changes what the board says.
- **Look back at earlier boards.** The clock at the top of a board shows what it said before. Step through the versions with the arrows or with `[` and `]`, and press **Back to now** to return. Lattice keeps a version when the agent draws another board, removes it, or has changed at least a third of it, and three things or more, since the last one. Values of bars and charts and notes don't count. It keeps the newest 20, up to 512 KB, for as long as the session exists. An earlier version can be read, folded and copied. It takes no answers or comments, and its marks no longer change. If the board changes meanwhile, the version stays open and says that there is a newer board. A board the agent removed is behind the same button.
- **Open a file from the board.** A card, a step or a bar can name a file, a line in it or what changed in it, in small letters below its words. Click it and it opens as a link in the conversation does. For changes, Lattice shows what isn't committed yet, or everything the session changed when there is nothing. A file that is gone says so.
- **Comment on a card.** Point at a card or a heading, press **Comment**, write, and press `Enter`. The comment goes to the agent from there, in either view, and what you typed in the message box or the terminal stays as it is. The card shows it as **Queued** until the current turn ends, then **Sent**, then **Answered**, and it goes when a later turn begins. Click a queued one to change it, or a sent one to see it in the conversation, where the card's name stands above your words and leads back to the card. If it couldn't go, it says **Not sent** with **Try again**. A Codex or Antigravity terminal takes a comment once its prompt is empty.
- **Answer a question on the board.** An agent can put a decision there, with two to four choices, a few words of why for each and the one it recommends. Click a choice and it goes to the agent like a comment. Your choice stays marked, and you can change it until it is sent. With two or more questions waiting, your choices stay on the board until you press **Send 3 answers**, and go as one message. Questions you left open keep waiting, and you can answer them later. If the board is closed, a dot on its button shows that a question or an unsent answer waits. An answer is not a permission: the agent still asks before it does what needs one.
- **Pictures on the board.** An agent can show a drawing or a screenshot with a line below it, and a click opens it large. A board shows PNG, JPEG, GIF, WebP, BMP, ICO and SVG files from the session's folder, from folders you gave the agent with `--add-dir` in Lattice's settings, and from Claude Code's temporary folder. It holds up to six, of 16 MB and 24 million pixels each. A picture that is missing or not allowed says so. In an earlier version, a picture whose file has changed says that too, because Lattice keeps no copies.
- **Compare two pictures.** An agent can show how something looked before and after in one frame. Drag the line across it, or select it and use `Left` and `Right`. Both pictures get the same width and start at the top, also when their sizes differ. **Open large** shows them with the same line over the whole window. A pair counts as two of the six pictures.
- **Go back.** Return to before any of your messages. Lattice lists the files that changed since then and lets you keep or undo those changes. The original session stays in the list, and **Redo file changes** restores them.
- **Copy a session,** in full or up to any message. Codex copies and goes back by whole turns.
- **Talk with Claude Code.** **Call** in the message box, the tab's menu or `Ctrl+K` starts Claude Code's own voice call. A line above the message box shows how long it runs, with **Mute** and **Hang up**, and a green phone marks the tab and the session in the floating pill. What you both say appears as spoken words, apart from what you typed. There is one call at a time, and closing the tab ends it. The button shows only when your Claude Code offers calls.
- **Ask a side question** with `/btw`. Claude Code or Codex answers without adding it to the session.

## The message box

- **Add context.** Type `@` for files, rules, terminals, web pages or earlier conversations. Paste, drop or attach images. Antigravity also accepts audio, video and PDFs up to 20 MB.
- **Share the open file.** The agent is told which file and lines you are looking at. Click the eye to leave them out.
- **Add your selection** from a file, conversation or terminal with `Alt+K`.
- **Set the model, effort and permissions** in the menus below the text. They open over the conversation. The choices come from the agent you have installed.
- **Use commands.** Type `/` for the agent's commands. `/usage`, `/context` and `/status` open a panel over the conversation, and commands such as `/mcp` and `/permissions` open that agent under **Settings > Agents**.
- **Queue messages.** A message sent while the agent works waits for the turn to end. `Ctrl+Enter` or **Send now** sends it right away. Claude Code then stops what it is writing and reads the message, and a command or helper that is running goes on in the background. This needs Claude Code 2.1.275 or later: an older one still queues the message, and Lattice says so. Codex and Antigravity take the message into the running turn. Drag waiting messages to reorder them, or edit them with the pencil.
- **Stop at any time.** `Esc` stops the turn and puts waiting messages back in the box.
- **Accept suggestions.** When Claude Code suggests your next message, `Tab` accepts it.
- **Ask from anywhere.** Press `Ctrl+I` on a file, selection, diff, web page or terminal to ask a new or running session about it. Options that skip permission checks are marked in red and never remembered.

Claude Code keeps running in its terminal while you use conversation view. Codex and Antigravity switch to conversation view when you send a message there, and the header button switches them back.

## Reviewing changes

- **See what a session changed.** One tab shows every edit the session and its helpers made, without your own.
- **Keep or undo** a single change, a file or everything. You can also see only what changed since one of your messages.
- **Review an answer.** The line under an answer opens the files it edited. **Undo** reverts those edits and leaves files that may hold other changes untouched.
- **Mark changes in the editor.** A thin line shows what an agent changed and you haven't committed yet.

## Workspaces and tabs

- **One workspace per project.** Each keeps its own folders, tabs, layouts, panels, sessions, groups and search. Agents and terminals keep running in the workspaces you aren't looking at.
- **Open any folder.** The lists for a workspace (`Ctrl+Alt+N`) and for the current folder always end with **Choose a folder on this PC…**, which opens your system's own folder window. **Add a folder from this PC…** in a workspace's menu adds one to it.
- **See who needs you.** The workspace name in the status bar shows what is working or waiting elsewhere. Give a workspace a colour to recognise it quickly.
- **Several windows.** Give each workspace its own window with `Ctrl+Alt+M`. All windows come back after **Quit and restore all windows next time**.
- **Choose what workspaces share** under **Settings > Workspaces**, or pick **Show every session here** in a workspace's menu.
- **Try something quickly.** **New scratch workspace** creates an empty folder in `Scratch` in your user folder.
- **Everything is a tab.** Sessions, terminals, files, diffs, web pages and usage share one strip. Pin tabs, reopen closed ones with `Ctrl+Shift+T`, and go back and forward with `Alt+Left` and `Alt+Right`.
- **Previews reuse one tab.** Files, diffs and past sessions you only look at share a tab with an italic title until you edit or double-click it. Every link opens in a tab of its own.
- **Choose where a link opens.** Right-click a link in a conversation, board, plan, request, changelog, preview or shared session to open it in a new tab, in the background, in a new window, to the left, to the right or below, in a tab group, in a private tab or in another browser. Links to files offer the same places, and also their default app and the file list. Links to folders open a terminal, a workspace or the file list.
- **Open selected text in the browser.** Select an address without a link, or any words, in a conversation, file or terminal and press `Ctrl+Alt+G`. An address opens and anything else is searched for on Google. The right-click menu of a conversation, a file and, on Windows, a web page offers it too, as **Open in browser** or **Search the web**.
- **Tab groups.** Right-click a tab, or tabs selected with `Ctrl` or `Shift` and a click, and choose **New tab group…**. Give it a name and colour, then drag tabs in and out. Click its label to fold it into one tab. Its menu can also move, duplicate or close the whole group.
- **Side by side.** A tab group can show up to four of its tabs at once, such as a web page beside its code. Choose **Side by side** in the menu of its label. In a tall window they stand one above the other.
- **Duplicate a tab.** Web pages, terminals, diffs and file histories open a second time with **Duplicate** in the tab's menu.
- **Split panes.** Drag a tab to the edge of a pane to split it, or to the middle to move it there. A tab's menu does both too.
- **Drag between windows.** Pull a tab, session, file or workspace out to open it in its own window. Whatever runs in it keeps running.
- **Tall windows.** On an upright monitor the side panels move below your work, panes stack, a board sits above its conversation, and the round table grows into the height. Everything goes back when the window is wide again. **Settings > Look > Window layout** can keep it wide or tall.
- **Layouts.** Save several arrangements of panes and panels per workspace and switch with `Ctrl+Alt+L`.
- **Groups.** These are lists in the side panel, not in the tab strip, and they stay after their tabs close. **Save to Groups** in a tab group's menu makes one. Keep related sessions, terminals, files, folders and pages together with a layout of their own. Open one with `Ctrl+Shift+1` to `9`, or message every listening session in it at once. **Import VS Code session groups** copies the ones from Claude Code's panel.
- **Scroll without a wheel.** Everything that doesn't fit shows a scroll bar. Drag it, click beside it to jump there, or use the arrow keys, `PageUp`, `PageDown`, `Home` and `End`.
- **Side bar.** Drag icons to the top, bottom, left or right, or hide the ones you don't use. **Reset the layout** restores the default.

## Terminals

- **Native terminals** with links, selection, scrollback, image paste and file drop.
- **Open files from output.** `Ctrl`+click a name such as `src/main.rs:12:4` to open it at that line, or a folder to show it in the **Files** panel. Right-click a link or a file name for the same menu as other links. Anywhere else, a right click pastes, or copies what you selected.
- **Command results.** In PowerShell, bash and zsh, a mark beside each command shows whether it passed, its exit code and how long it took. Click it to copy the output, run the command again or ask an agent why it failed.
- **Find your way.** `Ctrl+F` searches the output, and `Ctrl+Up` and `Ctrl+Down` move between commands.
- **List problems** with `Ctrl+Shift+M`. Lattice reads the output of rustc, tsc, ESLint, C and C++ compilers, .NET, pytest and Go.
- **Terminal history.** Each terminal keeps its last 5,000 lines (configurable in the [settings file](settings.md)), and Lattice never edits your shell profile files.

## Files and code

- **Files.** Create, rename, move, copy and paste, including to and from File Explorer on Windows. Deleted files go to the recycle bin, and you can undo.
- **Folders outside the workspace.** A link to one shows it at the top of the **Files** panel without changing your workspace. Its menu goes up a folder or adds it to the workspace, and the cross closes it. With the **Files** panel turned off, the folder opens in File Explorer or your file manager.
- **File icons.** Choose **Default** or the coloured icons of the [Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme) under **Settings > Look**. They follow the file name, its ending or the folder name in the **Files** panel, tabs, search, Git, conversations and groups, with the set's own variants on light themes.
- **Find anything.** `Ctrl+P` opens files by name, `Ctrl+Shift+P` lists every command, and `Ctrl+Shift+F` searches and replaces inside files with a preview and undo.
- **Editor.** Multiple cursors, folding, sticky headers, coloured brackets, an optional minimap and the usual VS Code line shortcuts.
- **Saving.** Lattice saves a file when you pause. The top of the file says whether it is saved or why it couldn't be. Click there to choose **Autosave**: by hand, after a pause or when you leave the tab. Autosave never formats the text, and a file that changed on disk is left for you to decide. Lattice's settings and the files of your mods are always saved by hand. `Ctrl+Alt+S` saves every file with unsaved changes in all windows, leaves out one that changed on disk and names it.
- **Your work is kept.** Unsaved text and commit messages survive closing, crashes and updates. So do the title and description of a pull request, a question for an agent, unsent notes on lines and plans, a request under **Customise** and what you typed in a mod's settings, except keys and passwords. Each comes back where you wrote it, until you use or empty it. A question about anything but a single file, a note on a plan and what you typed in a mod's settings are kept for 30 days. A note on a file with secrets, such as `.env`, lasts only until Lattice closes. Closing the tab of a file with unsaved changes offers **Save**, and a file that cannot be saved stays open. If a file also changes on disk, both versions are shown side by side.
- **Changes in the gutter.** Click a mark to see the old lines, undo or stage them, or ask an agent about them.
- **Code help.** Completions, definitions, references, rename, quick fixes and formatting come from the language servers already on your PC. If one is missing, a button copies the command that installs it.
- **Trust comes first.** A language server can run code from your project, so Lattice asks once per folder.
- **Snippets and Prettier.** Use your own snippets, those from VS Code and the project's, and format with the project's Prettier.
- **Many formats.** Images, Markdown, HTML, CSV and notebooks have their own views. Very large files open read-only, and binary files open as hex.
- **HTML pages.** An `.html` or `.htm` file opens as its page. Switch to the source or see both side by side: the page follows what you type and what an agent changes, saved or not. Its scripts run, but it is shut in. It can load pictures, styles, scripts and fonts from the opened project, or from its own folder if it is in none, but no files with secrets, such as `.env`, and nothing from `.git`. It has no camera, microphone, location, clipboard, notifications or downloads, and none of the sign-ins of your web tabs. Closing the tab forgets what it stored. Links open in Lattice, and a button opens the file in a web tab.
- **Office files.** Read and search Word documents, PowerPoint slides and Excel workbooks without Office, including tracked changes, speaker notes and formulas. They open read-only, and nothing in them can run or load from the web. Older `.doc`, `.xls` and `.ppt` files and files with a password need their own app.
- **File history.** Compare and restore earlier commits, or the copies Lattice keeps as you and your agents work. Autosave leaves one for every five minutes. Files over 1 MB, files Git ignores and files with secrets, such as `.env`, have no copies.
- **Scripts and tests.** `Ctrl+Shift+R` lists what the folder can run: `package.json`, Cargo, Go, .NET, pytest, Make, just, Deno, Composer, VS Code tasks and PowerShell scripts. See what passed and how long it took, and ask an agent about failures.

## Git

- Stage files, single changes or selected lines, then commit, amend, undo, revert, stash, push or pull.
- Merge, rebase and pick what to keep in each conflict, or ask an agent to resolve it.
- Create and manage branches, start worktrees for agents and browse the commit graph.
- Work with several repositories side by side, each with its branch, changes and unpushed commits.
- Create and follow pull requests and their checks with the GitHub CLI.
- Let Claude Code or Codex draft the commit message or pull request in the repository's style. You can edit it before anything is committed or sent.
- Discarded new files go to the recycle bin, and files that still contain conflict markers can't be staged.

## Web tabs

- Pages open on Microsoft Edge's engine on Windows and WebKitGTK on Linux, with find, zoom, downloads, private tabs and a start page.
- Developer tools open beside the page with `F12`, or below it in a tall window.
- On Windows, extensions from Edge, Chrome or another Chromium browser can run in web tabs. Turn them on under **Settings > Web**.
- Open one page, or every link, in any other installed browser and profile.
- On Windows, right-click a link in a page to open it in a new tab, elsewhere in Lattice or in another browser. Links from a private tab stay private and never offer another browser.
- On Windows, the volume mixer shows the sound of Lattice, its pages and its agents as **Lattice**. SteelSeries Sonar does so for agents, and for pages when you turn on **Show page sound as Lattice in Sonar** under **Settings > Web**.
- **Bring in your bookmarks** from Edge, Chrome, Brave or Firefox under **Settings > Web**. Choose a browser and profile, see how many bookmarks it has, then copy them with their folders and order. Bringing them in again adds only what is new and leaves out what you removed in Lattice. **Undo** takes them out again. Your browser's own bookmarks never change.
- The **bookmark bar** sits below the address, and what does not fit is in a menu at its end. Show it always, only on the start page or never. `Ctrl+Alt+D` switches it.
- Press a bookmark to open it in the tab, or use the middle button or `Ctrl` to open it in the background. Right-click it to open it elsewhere, rename, edit or remove it. Drag it along the bar or into a folder.
- The star at the address, or `Ctrl+D`, bookmarks the page or edits its bookmark. The address bar finds your bookmarks.
- Bookmarks that run a script and pages of the browser itself, such as `edge://settings`, are left out. Lattice also reads LibreWolf, Waterfox, Zen and Floorp on Windows, and Chromium and Vivaldi on Linux. It does not read Opera, browsers installed with Flatpak, or Vivaldi on Windows.
- Suggestions from your browsers' own bookmarks and history are off by default.
- Claude Code, Codex and Antigravity can open, read and use pages when you ask them to, and on Windows read a page's errors and failed requests.

## Alerts

- **[Beacon](https://github.com/Project-Graphite/beacon) is built in.** Answer Claude Code's permissions, questions and plans, and review the full command or change before you allow it.
- **Destructive commands** are marked and need a second press. Notifications only offer **Allow** when they show the whole request.
- **A floating pill** shows a mark for each session over any program, and names whoever needs you. Open it with `Ctrl+Alt+Space`, and place it under **Settings > Alerts** or by dragging. It remembers its place for each arrangement of your screens.
- **Its panel** groups your sessions, answers requests, and opens a session with its plan, steps and a box for the next prompt. Type to filter, or use [its keys](shortcuts.md#floating-pill). Snooze one session or all of them, and hide what you are done with.
- **Compact** makes the pill as small as it gets, with one line for each session in the panel. Right-click the pill to switch.
- **Notifications** use [the shared Graphite cards](https://github.com/Project-Graphite/modules/tree/main/notifications) on Windows, in the colours of your theme, and your desktop's own on Linux. Drag a card to choose where they appear, or pick the screen in **Settings > Alerts**.
- **Alerts after closing Lattice.** Turn on **When Lattice is closed** under **Settings > Alerts**. The menu of the tray icon can then snooze and acknowledge, and on Windows, pointing at the icon shows how many need you. If you only want to wait for the agents that work now, choose **Keep running** when you close Lattice.
- **Codex and Antigravity** show their progress here and ask their questions in their own terminal or conversation.

## Usage and setup

- **Usage.** See tokens by day, agent and model, remaining plan limits, extra usage spending on a Claude plan, and how long agents worked or waited for you.
- **Agent setup.** Open an agent under **Settings > Agents** for its connection, extra arguments, MCP servers, plugins, skills, hooks, permissions, instructions, sandbox and account, for you and for a project. Turn items on or off, add or remove them, or open the file behind them.
- **Trusted folders.** Agents ask once per folder whether to trust it. If you only work in projects you know, turn on **Trust folders automatically** under **Settings > Agents**. Code and commands a project brings along, such as its hooks, can then run without asking.
- **Secrets stay hidden.** Lattice shows key names, never their values. Viewing the list never starts any servers or hooks.
- **Settings.** Search all settings in your own words. In a wide window, the sections of Settings and Customise stand side by side in two or three columns. Less common options are in the [settings file](settings.md).

## Look and feel

- **Themes.** Choose from 21 colour themes, each with a dark and a light version: calm ones, colourful ones, well-known palettes ([Catppuccin](https://github.com/catppuccin/palette), [Gruvbox](https://github.com/morhetz/gruvbox), [Nord](https://github.com/nordtheme/nord) and [Tokyo Night](https://github.com/tokyo-night/tokyo-night-vscode-theme)) and two that are easier to see. **Black**, **Void Cyan** and **Ember** are true black for OLED screens. **Signal** is made for people who can't tell red from green. Or make your own from a background and an accent.
- **Details.** Set the accent, message colours with a live sample, corners, spacing, code font, icons and zoom.
- **Motion.** Choose Off, Calm, Default or Lively. When your system requests reduced motion, Lattice disables animations.
- **Round table.** Your agents appear as characters who type while they work, raise a hand when they need you and doze when idle. Click one to open its session, stroke it or throw it. Knock on the table to make everything on it hop, sweep the pointer quickly along a row, shake somebody until they are dizzy, or set one down on another's head. An agent that needs you neither sways nor gets stacked. Click the toy to switch between a paper ball, a paper plane, a rubber ball and a balloon. Set the table in a plain room, a library, a garden or space. Agents that another session started sit together as a council: the task crosses the table to them, their pages pile up while they work, and each answer goes to the lead's shelf as a book. A large council sits in rows, each at a table of its own. A [mod](mods.md#tables-who-sits-together) can add tables of its own.
- **A shared board at the round table.** Agents put the work the others should know about on one board, and read it before they start something, so that nobody does it twice. It stands beside the characters, or below them when there is little room, as soon as an agent puts something there. Each agent changes only its own items. An agent that put nothing there shows with its task and state **Told by Lattice**. Click an item to open its session, or press **Comment** to write to the agent whose work it is. If the agent takes its work off the board while you write, your words move to its message box. The button in the page's header folds the board away. Items of an agent that has left the table turn grey, and go after a day or when its session is archived or deleted. The board shows the same sessions as the round table does.
- **Companions.** Under **Settings > Look**, let agents, bears, pups, cats, foxes, bunnies or penguins walk along the bottom of the window, one for each running session. Stroke them, shake them, throw them, stack them, give them a treat or throw the ball. Off by default.

## Mods

Mods add panels, commands, notifications, pages and looks. Add them from a list or from GitHub, or make your own by hand or with an agent. A mod runs nothing until you allow it, and asks again when its files change. See [Mods](mods.md).

These are built in and off by default:

- **Strata and notes.** Open [Strata](https://strata.project-graphite.com) in a tab, or search and edit its notes, pages and to-dos beside your work.
- **Slate.** See your sessions, usage and limits on a tablet with [Slate](https://github.com/Project-Graphite/slate), and open, continue or start sessions from it. Turn on the **Lattice** mod in Slate and put one of its widgets on the tablet.
- **Duet.** Start, continue, message or interrupt sessions from your phone with [Duet](https://github.com/Project-Graphite/duet). Turn on the **Agents** mod in Duet as well.
- **Discord.** Show on your profile that you use Lattice and which agents are working. You choose the details. Folder, branch and session title are off by default.

You can also ask an agent to change Lattice itself, switch to the version it builds and go back if you change your mind.

## Screens

<p align="center">
  <img src="../.images/panes.png" width="900" alt="A Claude Code conversation waiting for permission to push a branch, next to the diff of the file it changed, with a Markdown preview in the bottom area">
</p>
<p align="center">
  <img src="../.images/layouts.png" width="900" alt="The layout picker: small pictures of the three layouts of a workspace, six arrangements of panes to start a new one with, and a folder to open">
</p>
<p align="center">
  <img src="../.images/editor.png" width="440" alt="The editor beside search results, with a change since the last commit opened to show the old line and buttons to ask an agent, undo or stage it">
  <img src="../.images/ask.png" width="440" alt="Asking an agent about one line of a file: a question, quick choices, a list of new and running sessions to send it to, and the model and permissions of a new one">
</p>
<p align="center">
  <img src="../.images/overview.png" width="440" alt="The overview: buttons that start Claude Code, Codex, Antigravity or a terminal in the chosen folder, three running sessions with one waiting for an answer, recent sessions to pick up again and the plan limits">
  <img src="../.images/groups.png" width="440" alt="Two groups in the side panel, each holding sessions, a terminal, files and folders">
</p>
<p align="center">
  <img src="../.images/usage.png" width="440" alt="Token usage for 30 days split by agent, with plan limits and a table of models">
  <img src="../.images/customise.png" width="440" alt="The Customise page: nine themes and one of your own, with the side bar, features, shortcuts and mods in the list beside them">
</p>
<p align="center">
  <img src="../.images/light.png" width="440" alt="A conversation in the light theme">
  <img src="../.images/look.png" width="440" alt="The Look page in Settings: nine accents, the colour of your messages and their text, sharp, default or round corners, Lucide or Material icons, spacing, zoom, four motion settings and four activity indicators">
</p>

The projects and sessions in these pictures are made up.
