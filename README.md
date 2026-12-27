<p align="center"><img src=".images/icon.png" width="96" alt="Lattice"></p>

<h1 align="center">Lattice</h1>

<p align="center">Claude Code, Codex and Antigravity in one native window on Windows or Linux, next to your terminals,<br>folders, Git and the web.</p>

<p align="center">
  <img src=".images/tour.webp" width="900" alt="A short tour of Lattice: the overview with one agent waiting, allowing its request, reading a conversation, sending it a new message and watching the answer arrive, and the round table">
</p>

One coding agent is easy to keep an eye on. I use three, and I kept touring my own terminals to find the one that had stopped ten minutes ago to ask me something.

Lattice puts Claude Code, Codex and Antigravity in one list and says who's working, who's done and who's waiting for you. The things you'd have open around them anyway, terminals, files, Git and web pages, sit in the same window.

| ![A conversation: the message in a band of its own, the steps folded into one line, the answer in full and a message box below](.images/conversation.png) | ![The round table: four agents as little characters, one raising a hand and three working, with idle ones at the bar below](.images/table.png) |
| --- | --- |
| A terminal gives you the answer, the thinking and every command as one wall of text. Here the steps fold into a line and the answer stays. | These are the agents. They raise a hand when they need you. I can't defend this one, I just like it. |

It's one program written in Rust, with no account and no tracking. It reads the session files your agents already keep and never writes to them. The projects in these pictures are made up, so the plums are fine.

You bring the agents: Lattice doesn't come with any. The short introduction is on [the project page](https://project-graphite.com/lattice). The rest of this file is the long one: every feature and shortcut, and how it all works.

## What it does

- **Every agent, one list.** Sessions from Claude Code, Codex and Antigravity appear together with their state, folder and branch. Search their titles and everything that was said in them, filter by agent or by state, rename, pin, archive, delete, read the conversation or continue it. A result shows the words, who said them and when, and opens the conversation at that message. Choose several with `Ctrl` or `Shift`, with the mouse or the keys, to group, archive, delete or mark them together: **Mark as unread** keeps one in sight until you open it again. A new name reaches Codex too, and Claude Code while the session is open in Lattice or as soon as you continue it here; an empty one brings the agent's own title back, and archiving a Codex session archives it in Codex as well. **Copy or save** in its menu gives the whole conversation as Markdown, without what only the agent was told. When you continue a Claude Code session on this PC and its folder is on another branch by now, a line says so until your next message, with a button that switches back. When the worktree of a Claude Code or Codex session on this PC is gone, its conversation says so, with a button that makes it again. **Delete session** in a session's menu removes it for good, with its conversation: one of Claude Code goes to the recycle bin, and Codex and Antigravity delete theirs with their own command. What it changed in your files stays. Delegated and headless runs stay hidden until you ask for them.
- **A terminal, and a conversation when you want one.** A session starts in its terminal. `Ctrl+Shift+I`, or the button in its header, shows the same session as a conversation, and takes you back. What you said stands on a band of its own, everything the agent did on the way folds into one line, and its answer stays in full and appears while it is written. When Claude Code makes room by summarising what was said, the summary folds into one line too. Open a step to see the change in colour, the command with its output, or the picture the agent looked at. A click opens a picture large, with the others of the conversation beside it, and there you can save it. A flowchart or a sequence diagram that an agent writes in Mermaid is drawn in the colours of your theme once the answer is complete. Point at it to see its code. Other kinds of diagram stay code. File names in an answer open the file, and the findings of a review are a list that opens each one at its line. Point at a message to see when it was said, to fold its long code, to keep long lines on one line or to put a command in a terminal, where it waits for your `Enter`. `Ctrl+F` also looks in the steps. Requests, questions, plans and the forms of MCP servers wait above the message box, where you allow, deny or choose. What Claude Code asks before it starts, such as whether you trust a folder, waits there too. What the agent offers to allow from now on is written out there, with where that is kept when Lattice knows it. For Claude Code, **Always allow…** lets you change the rule first. A step that the agent's own check blocked stays in view, and you can allow it one more try. The line below the box says whether the agent works, waits for you or has finished, with the cost and how full its context is, and what is left of your plan once a limit is near. A click on how full it is shows what fills it, with a button that compacts the conversation. Codex takes your own prompts and `/init` there too, and what it warns about shows above the box. If Lattice closed while an agent was at work, the conversation offers to go on. **Settings > Text** sets the size of the text and the space between lines, and **Settings > Agents** can show the conversation first in every session. A Claude Code session that has been idle for an hour goes to sleep: its program ends and gives its memory back, its tab stays, and a click, a key or a message wakes it where it was. One that still runs or plans something, or holds a message you haven't sent, stays awake. **Settings > Agents** says after how long, and can keep the PC awake while an agent works or something it started still runs. Lattice knows what Antigravity, and Codex in its own terminal, still run only while their conversation is on screen. A session's menu puts it to sleep right away, or turns on Claude Code's Remote Control.
- **A message box that knows its agent.** Type `@` for a file or `/` for a command, and paste, drop or pick pictures. `@` also finds rules files further up, a terminal with what it printed, an open web page or an earlier conversation once you type part of its name. Antigravity takes recordings, films and PDFs of up to 20 MB too. A file dragged from the **Files** panel is named in the text. A long paste becomes a chip above it: a click puts it in the box as text. When a file is open beside the conversation, the agent is told which one it is and which lines you selected. The eye under the text shows it, and a click leaves it out. Claude Code in its terminal is told the same, with the eye in the header. What Claude Code proposes as your next message stands grey in the empty box: `Tab` takes it, and typing makes it go. `Alt+K` adds what you look at to the message: a file or its selected lines, words you selected in a conversation as a quote, or the output you selected in a terminal. Below the text you change what the agent may do without asking, its model and how long it thinks. The agent itself says what there is to choose, a faster mode or Ultracode included where it has one. `/usage`, `/context` and `/status` open a small panel over the box: what is left of your plan, what fills the context, and the model, folder, account and servers of the session. `/mcp`, `/plugin`, `/skills`, `/hooks`, `/permissions`, `/memory`, `/sandbox` and `/output-style` open **Settings > Agent setup** at the right list. Other commands of Claude Code with a menu open its terminal. A message sent while the agent works waits for the turn to end, and `Ctrl+Enter` sends it right away. **Send now** beside a message that already waits does the same, and so does `Ctrl+Enter` in an empty box for the first of them. **Send all now** sends everything that waits as one message. Drag a waiting message to change the order, and the pencil puts it back in the box to change it. When a message you sent from Lattice failed, you can change it or send it again, with everything that was in it. `Esc` stops the turn and gives you back what was still waiting. Claude Code keeps running in its terminal the whole time, and saves a model or effort you pick as the usual one for new sessions, as it does when you type `/model`. Codex and Antigravity can't be in two places at once: when you send from the conversation, the session moves there from its terminal, and the button in the header moves it back.
- **What runs beside the answer.** While there are any, the line below the message box counts the steps of the agent's plan, its helpers and the commands it runs in the background. A click lists them: open a helper to read its conversation, open a command to see what it prints as it comes, and stop either one. Antigravity gives no way to stop them from outside, so there you only read. A command that holds Claude Code up can go on in the background: point at it and press the button.
- **A board the agent keeps for you.** When the work has several parts to follow, compare or keep in view, Claude Code draws a board beside the conversation or the terminal, on its own and without asking, and draws it again as things change. It can hold a task board, a table, a comparison, a timeline, a flowchart or a sequence diagram, in the colours of your theme. What is new on it lights up for a moment. Drag its edge to make it wider, and double-click the edge to bring its usual width back. Close it and it stays closed: the button in the session's header brings it back and has a dot when the board has changed. Each session keeps its own board, also after Lattice restarts, and Claude Code is reminded of it when it continues a session or has summarised it. A board holds only words, marks and drawings. It runs nothing and loads nothing from the web, and a link on it opens as a tab when you click it.
- **Review what a session changed.** One tab shows every change a session and its helpers made to your files, without your own edits. Keep or undo a single change, a file or everything, see only what changed since one of your messages, and put back what you undid. Open it from the session's menu or header, or with **Review what this session changed** in the search. Under an answer that edited files a line opens to show them. A click on a file opens it, **Review** shows what the answer changed, and **Undo** takes it back. A file that may hold other edits too stays as it is. In an open file a thin line marks what an agent changed and you haven't committed yet. Point at the change to **Keep** or **Undo** it, and click the line to see what was there before.
- **Go back, copy a session, ask on the side.** Point at one of your messages in a conversation, or go to it with `Ctrl+Up`, to go back to before it. Lattice first lists the files the session changed since then, and you keep them as they are or undo those changes with it. What you or another session wrote in them stays, and a file that can't go back safely is named and left as it is. The tab goes on in a copy that ends before the message, or in a new session when it was the first, your message is back in the box, and the whole session stays in the list. **Bring the file changes back** undoes the undoing. Beside it, you copy the session up to an answer, or up to before a message, which then waits in the box of the copy. Codex goes back and copies by whole turns, so a message you sent while it worked stays with the turn it joined. **Copy this session** in a session's menu or in the search copies all of it. **Ask a side question** in the same places, or `/btw` in the message box, asks Claude Code or Codex about the session without making it part of it: the answer is not kept unless you add it to your message, and nothing is changed on the way.
- **Change an edit before you allow it.** **Open the whole change** on a request shows what the agent wants to do in the whole file. For Claude Code you can refuse a part of it or type over the text, and **Allow** applies what you see there, this one time.
- **Notes on lines and plans.** The plus beside a line of a file or a diff, or `Shift+Alt+K`, writes a note to the agent. Notes wait at the message box and go with your next message, each with its place and its lines. A change that still waits for **Allow** takes no notes. **Read the plan** opens a plan as a document: choose words in it to write a note on them, then send your notes so the agent keeps planning, or approve it.
- **Background sessions.** Let a Claude Code session run in the background, in its own worktree if you like: it keeps going when you close its tab or Lattice. When you close the tab of any other agent at work, or of one that started something that still runs, it can stop or go on without a tab. The session list then says **Runs without a tab**, and opens it again. Attach to it, here or in Windows Terminal, read what it printed, stop it or remove it from the session list, or send one you already have there.
- **How full it is.** Each session shows how much of its context window is used, and turns yellow and then red as it nears the point where the agent summarises older conversation. Its header says what the agent does now, how many of its tasks are done and for how long it has worked, and afterwards how long it took and the first line of its answer. It also says how hard the model thinks, when the session started, what it would cost at list price and which pull request it opened. Its details add the lines it changed, and its menu copies the command that resumes it or opens it in Windows Terminal. **Settings > Agents** can put the model, the context and your plan limits under Claude Code's own prompt, unless you have a status line of your own.
- **WSL.** Keep your repositories and agents in Linux and Lattice on Windows. Sessions, background sessions, folders, files, search, terminals, scripts, Git and pull requests work inside your running distributions, and each one is offered when you start something new. Lattice shows which Claude Code sessions there work, need you or finished, wherever you started them, and notifies you. It stays quiet about one whose own window you are looking at. Their permission prompts are answered in the session itself, in its terminal or its conversation. When WSL loses its connection to drive C, Claude Code can't start there: a bar says so, and **Repair** connects the drive again while everything keeps running. Pull requests need the GitHub CLI inside the distribution. A distribution stays awake while a session runs in it and Lattice is open, and Lattice does not start a stopped one just to look.
- **Ask from anywhere.** Press `Ctrl+I` on a file, selected lines, a diff, a web page or a terminal, say what you want, and send it to a new session of any agent or to one that is already running. Lattice adds what you were looking at, so you don't have to describe it. Type `@` to name files and folders, and pick the model and what a new session may do without asking you. The choices are the ones the agent you have installed knows, and one that skips the permission checks is marked in red and never remembered. **Continue in another agent…** in the menu of a session or its tab starts a session of another agent in the same folder and gives it the conversation so far: what was said, and one line for each step.
- **Tabs for everything.** Sessions, terminals, files, diffs, web pages and usage share one strip of tabs, which grows a second row when the first is full and comes back when you reopen the app. `Ctrl+Shift+T` brings back what you closed, whatever kind of tab it was, and a tab's menu closes the ones beside it or copies its path. **Pin tab** in that menu keeps a tab small at the start of its row. Closing the others, closing all and the middle button leave it open, and it is still there after a restart. `Alt+Left` and `Alt+Right`, or the side buttons of the mouse, go back and forward through every file and place you visited in the workspace, and open a file again if you closed it. Things you only glance at, such as files, diffs, past sessions and links, reuse one tab with an italic title until you edit or double-click it.
- **Workspaces.** Keep each project to itself, with its own folders, tabs, layouts, split panes and side panels, and its own agents, session history, groups, recent alerts and search. While you work in one, the others stay out of sight, and so does a closed one: its sessions wait for it instead of turning up in another project. The name at the left of the status bar opens the list of workspaces, says what works or waits in each, and shows an amber dot when an agent in another one needs you. Terminals and agents keep running in the ones you are not looking at. Give a workspace a colour from its menu, and its name in the status bar, a line at the top of the window and its layouts wear it. Opening a session, or choosing a folder, of another workspace takes you there. Open a folder as a workspace from that list, search, the new tab page or the file list, move a tab to another one from its menu, and reopen a closed one with its tabs and layouts.
- **A window for each workspace.** Work on one project in one window, another in a second, and try things out in a third. Each window has its own tabs and side panels, and shows only what belongs to its workspace. A session belongs where you started it, or else to the workspace that holds its folder. **Show every session here** in the workspace's menu brings the rest in, sessions of no workspace included. Notifications and the pill follow the workspaces on screen, and an agent that needs you still reaches you from any of them. **Settings > Workspaces** changes all of this: click or drag what every workspace should share from one box to the other, and pick what the strip at the top holds from small pictures of the window. **Settings > Alerts** says which alerts cross over. A mod can belong to the workspaces of certain folders. `Ctrl+Alt+M` moves a workspace to a window of its own and its menu moves it back, while its terminals and agents keep running. **New scratch workspace** makes an empty folder in `Scratch` in your user folder. Every window comes back after **Quit Lattice**. Closing one of several windows closes its workspaces, and the last ten closed can be reopened.
- **Drag things between windows.** Pull a tab, a session from the list, a file or a whole workspace out of the window and let go: it opens in a window of its own right there, on whichever screen you are, and what runs in it keeps running. Over another Lattice window it lands as it does inside one: in a row of tabs, in the middle of a pane, or at an edge that splits it. A label beside the pointer says what letting go will do, and `Esc` cancels. A session that is already open moves instead of opening twice. A tab with its own window still belongs to its workspace, as one more layout of it, so its session stays with its project and the window you took it from stays as it was. Without the mouse, use **Move to its own window** in the tab's menu or press `Ctrl+Alt+Shift+M`; the menu also names your other windows.
- **Layouts.** Give a workspace several arrangements of tabs, panes and side panels. `Ctrl+Alt+L` shows each as a small picture of its panes and swaps the whole window to the one you pick. Start a new one there with one to four panes, and each empty pane offers a new tab, a terminal or a recent session. The layouts of the workspace you are in line up along the top of the window, where you can drag a tab onto one, and they close and come back with their workspace.
- **Split panes.** Drag a tab to the edge of a pane to split it, to the middle to move it there, or into another row of tabs. Sessions, files and folders drag in too. Drag a divider to resize and double-click it to even the panes out.
- **Groups.** Keep sessions of any agent, terminals with a command to run, files, folders, pages and fresh agent starts together. Each group has a layout of its own, so opening one from the Groups panel, the overview, search or `Ctrl+Shift+1` to `9` swaps the window to its panes, and swapping back finds everything where you left it. What already runs elsewhere moves along without stopping. You can also add a group's tabs to the layout you are in, or make a group of the tabs you have open. Drag anything in from its list or its tab. The menu of a session, file or tab says which groups it is in, with a check beside each one, and a click there puts it in or takes it out. You name a group before it is made. A group shows when something inside needs you, and can message every session in it that is listening. **Bring in VS Code's session groups** copies the ones you made in Claude Code's panel there, and running it again only adds what is new.
- **Real terminals.** A native terminal on the system's own console, with links, selection, scrollback, image paste and file drop. `Ctrl`+click a file name such as `src/main.rs:12:4` to open it at that line. `Ctrl+F` finds text in everything it printed, and `Ctrl+Up` and `Ctrl+Down` go from one command to the next. In PowerShell, bash and zsh a mark beside each command shows whether it passed, its exit code and how long it took. Click it to copy the output, run the command again, or ask an agent why it failed. `Ctrl+Shift+M` lists the problems that rustc, tsc, ESLint, C and C++ compilers, .NET, pytest and Go printed, and opens each at its line. Lattice sets the marks up as it starts the shell and leaves your profile files alone. Each terminal keeps its last 5,000 lines, or as many as you set in the [settings file](docs/settings.md).
- **Beacon built in.** [Beacon](https://github.com/Project-Graphite/beacon) runs inside Lattice. You can answer Claude Code's permission prompts, questions and plan approvals, see the change or command before you allow it, message a session, keep one or all of them quiet, hide one until it moves again, and look back at recent alerts. Commands that can destroy something are marked and need a second press, and a notification only offers Allow when it shows the whole request. **With Lattice closed**, in **Settings > Alerts**, keeps the alerts coming from the tray and after you sign in. Notifications are [the cards every Graphite app shows](https://github.com/Project-Graphite/modules/tree/main/notifications), not Windows' own: drag one to where you want them all, and a permission request stays until you answer it. On Linux your desktop shows them. A floating pill shows what waits for you over any program, and `Ctrl+Alt+Space` opens it. Pick a corner, or the middle of the top or bottom edge, for it in **Settings > Alerts**, or drag it anywhere. Codex and Antigravity show their progress here and ask their questions in their own terminal. If the Beacon app is open, Lattice joins it instead.
- **Round table.** See your agents as little characters. Each model has its own look, types or scribbles while it works, raises a hand when it needs you and dozes when idle. They look at your pointer, and the others cheer with whoever finishes. There is a paper ball to throw: whoever is free throws it back, and whoever works only flinches. The helpers a Claude Code session starts stand beside it. Click any character to open its session. When a session starts other agents from its shell (`claude -p`, `codex exec` or `agy -p`), they sit together as a council with the caller at the head, and the council moves to **Earlier** once the last of them is done. A [mod](docs/mods.md#tables-who-sits-together) can seat sessions that work on one thing round a table of their own.
- **Company.** In **Settings > Look**, let the agents, or bears, pups and cats, live along the bottom of the window, one for each running session. They walk while it works, sleep when it is done and raise a paw when it needs you. Click one to open its session, or pick it up and throw it. It does nothing for your work, and nobody is there until you ask.
- **Side bar.** Put any icon at the top or the bottom of the side bar, on the right or below the tabs: drag it, right-click it, or arrange them all in **Customise > Side bar**. Hide the ones you don't use, Customise included, and right-click the bar to bring them back. Settings always stays. Terminals at the bottom have their own row of tabs. Buttons in the title bar open and close each side, and **Reset the layout** brings the standard one back. Zoom the whole window with `Ctrl+=` and `Ctrl+-`.
- **Files.** Create, rename, duplicate, move, copy and paste, also to and from Windows Explorer, delete to the recycle bin and undo, with Git colours on changed, new, ignored and conflicted files. Folders stay open when you come back to a project. Jump to the `.agents` and `.archive` folders that apply to the current folder.
- **Find anything.** `Ctrl+P` opens a file by name; add `:line:column` to land there, or type `>` for a command, `@` for a symbol in the open file, `#` for one in the project and `:` for a line. `Ctrl+Shift+P` lists every command with its keys, the ones you used last first. `Ctrl+Shift+F` searches inside files with case, whole word and regular expression options and include and exclude patterns, and replaces with a preview and undo. With a regular expression, `$1` and `\n` work in the replacement.
- **Editor.** Multiple cursors, find and replace, folding, sticky headers and the usual VS Code line shortcuts, with a selection that grows by what the code means. The name under the cursor is marked wherever else it appears. The gutter shows what changed since the last commit; click a mark to see the old lines, undo them, stage them or ask an agent about them. Unsaved text is kept through closing, crashes and updates, and saved when a Claude Code session you started here is about to read or change the file. Changes made on disk, by you or an agent, appear in place, and if you have unsaved edits too, both versions are shown side by side. A file deleted on disk stays open and is only written back when you save it. The path above the text opens what lies beside each folder and ends with the function you are in, which opens the file's outline. Brackets are coloured by depth. A minimap shows the whole file in small beside the text, with what changed and what is wrong marked; it is off until you turn it on in the editor options. Images, Markdown, CSV and notebooks have their own views, very large files open read-only and binary files open as hex.
- **Office files.** Word documents, PowerPoint slides and Excel workbooks open in a tab, without Office. Documents show their pages, numbering, tables, notes, comments and tracked changes, which you can view as made, accepted or rejected. Slides show their layouts, charts and speaker notes. Workbooks show number formats, conditional colours, charts, frozen rows and the formula behind a cell, and only load the rows you look at. Search them, select text to ask an agent about it, or open the file in its own app. They are read only, a change on disk appears in place, and nothing in them can run or load from the web. The older `.doc`, `.xls` and `.ppt` types and files with a password need their own app.
- **Code help.** Completions, hover, go to definition, type definition and implementation, references, rename with a preview, quick fixes, formatting, organising imports, also on save, problems and symbols, from the language server already on your PC. A project's own Prettier formats the files it handles, with the project's config and ignore file. A definition or all references also open in a panel over the text, so you can look without leaving the file. **Turn code lens on or off** adds how often something is used to the end of the line that declares it, when the server counts that; click it to see where. Lattice downloads nothing: when it finds no server, a button in the file's status bar copies the command that installs one. A server can run code from your project, so Lattice asks once per folder whether you trust it. It starts with the first file that needs it and stops a few minutes after the last one closes. Your own snippets are suggested too: those you write with **Edit snippets for this kind of file**, those VS Code already has, and a project's `.vscode` ones.
- **Git.** Stage files, single changes or only the lines you select, commit, amend, undo, revert, stash, push, pull and read diffs that keep up with the file. Merge or rebase, pick what to keep in each conflict, and continue or give up. A new file you discard goes to the recycle bin, and a file with conflict markers left in it cannot be staged. An agent can solve the conflicts of a file for you, or review what is not committed, a commit or the whole branch: the request is already written, and you change it before you send it. Find, create, rename and delete branches, start a worktree for an agent, and see the commit graph. When the open folder holds several repositories, or the workspace has more folders, each one is listed with its branch, changes and what is left to push or pull. With the GitHub CLI signed in, see the branch's pull request and its checks, create one, and open others as worktrees. Claude Code or Codex can write the commit message, and a pull request's title and description, in the style of the repository; they can only answer with text, and you change it as you like before anything is committed or sent.
- **File history.** A file's commits and the copies Lattice keeps as you and your agents change it, or the history of the selected lines. Compare any version and put it back.
- **Scripts and tests.** The Scripts panel (`Ctrl+Shift+R`) lists what the current folder can run: `package.json`, Cargo, Go, .NET, pytest, Make, just, Deno, Composer, VS Code tasks and PowerShell scripts. Run one with a click or from search, see which passed and how long they took, open the problems it printed at their lines, and when one fails, ask an agent about it with the command and the end of its output already filled in.
- **Strata, as a mod.** [Strata](https://strata.project-graphite.com) opens in its own tab. The notes panel beside your work searches and browses it, shows today's to-dos, edits notes and pages, keeps some of them with a folder, file or session, and takes a selection from a file or terminal.
- **The web.** Pages open in tabs on Microsoft Edge's engine, which Windows already has, with find, zoom, downloads, private tabs and a start page. On Windows the developer tools stand beside the page, where their edge can be dragged: open them from the page's menu, with `F12`, `Ctrl+Shift+I`, or **Inspect** on something in the page. On Linux they are the ones of WebKit. Extensions you have in Edge, Chrome or another Chromium browser can run in these tabs too, on Windows: switch them on under **Settings > Web**, then open one from the puzzle piece beside the page. Send one page, or every link, to Edge, Chrome or any other installed browser and profile instead. Suggestions from their bookmarks and history are off until you turn them on. Claude Code can read and use a page you have open when you ask it to, or open one itself.
- **Usage.** Tokens per day, agent and model, how much of each plan limit is left, also where a plan limits one model or family by itself, what you spent on top of a Claude plan, and how long agents worked or waited for you, by day and by project. A session's details show its plan, steps, tokens and time, and the plans, walkthroughs and other documents Antigravity wrote in it.
- **Themes that are easy on the eyes.** Nine sets of colours, each with a dark and a light side, for the window, the terminal and code: near-black Graphite, the softer usual one, true black for an OLED screen, a middle grey, warm brown and cream, green-grey, plum, a plain grey with VS Code's code colours, and navy with yellow. A tenth is **Your own**, made from a background and an accent you pick. Words, code and buttons keep enough contrast to read in every one of them, which a test checks. Pick any colour for your own messages and for the text in them. Choose the accent, how round the corners are, how close things sit and the font for code, from pictures of each, and draw the side bar with Lucide or Material icons.
- **Motion you can set.** New messages, permission questions, the search and reordered sessions move into place in a fraction of a second. Choose calm, usual, lively or none, and the mark that shows an agent at work. When the system asks for less motion, Lattice stays still.
- **What each agent is set up with.** **Settings > Agent setup** lists the MCP servers, plugins, skills, hooks, permissions, instructions, output style, sandbox and account of Claude Code, Codex or Antigravity, for you and for a project, and says where each one comes from. Each list opens with a click. Switch things on and off, add and remove them, install a plugin, sign in and out, or open the file behind a row. What an agent has no way to change is only shown. Lattice asks the agent's own program to make a change, and writes a file itself only for Antigravity's hooks, rules and settings and for instructions that do not exist yet. Of a key it shows the name, never the value, of an address only the scheme, host and port, and looking at a list starts none of the servers or hooks in it.
- **Settings that show what they do.** The usual values are meant to be left alone, so the ten pages hold only what people often change, each in its own place: what you see is under **Look** and **Text**, and how things behave is on the page of what they belong to. The editor's page has a piece of real code that changes as you switch things on, you pick a theme from small pictures of the window, and you put the pill where you want it on a small screen. Type what you want to change, in your own words, and every setting that matches shows up from all pages, ready to change there. What few people change is in a [settings file](docs/settings.md), which Lattice follows as soon as you save it.
- **Customise.** Change the look, arrange the side bar, turn features on or off, change shortcuts, and switch on mods, all on one page. Strata, Slate, Duet and Discord are built in and off at first: Lattice works without them, and each says what it needs. Add [mods](docs/mods.md) from a list or from GitHub: they bring panels, commands and notifications, and the same one runs in the other Graphite apps too. Or make your own for pages, commands, panels, folders and looks, by hand or by asking an agent. You can also ask an agent to change Lattice itself and switch to the version it builds, with a way back. A mod runs nothing until you allow it, and has to ask again when its files change.
- **On a tablet, as a mod.** [Slate](https://github.com/Project-Graphite/slate) shows the sessions, usage and limits on a tablet, and can open, continue or start a session here.
- **On a phone, as a mod.** [Duet](https://github.com/Project-Graphite/duet), a phone and PC companion app, can also start or continue a session with a first message, send more messages to a session that Lattice runs, and interrupt it. For that, switch on the **Agents** mod in Duet.
- **On your Discord profile, as a mod.** Others see that you use Lattice, since when, which agents are working and whether one waits for an answer. Under the mod in **Customise** you see your profile as they do and choose what is on it: models, tokens used today, pictures, a link to Lattice, or nothing at all while no agent works. The folder, its branch and the title of a session stay off it until you add them.

## Screens

<p align="center">
  <img src=".images/panes.png" width="900" alt="A Claude Code conversation waiting for permission to push a branch, next to the diff of the file it changed, with a Markdown preview in the bottom area">
</p>
<p align="center">
  <img src=".images/layouts.png" width="900" alt="The layout picker: small pictures of the three layouts of a workspace, six arrangements of panes to start a new one with, and a folder to open">
</p>
<p align="center">
  <img src=".images/editor.png" width="440" alt="The editor beside search results, with a change since the last commit opened to show the old line and buttons to ask an agent, undo or stage it">
  <img src=".images/ask.png" width="440" alt="Asking an agent about one line of a file: a question, quick choices, a list of new and running sessions to send it to, and the model and permissions of a new one">
</p>
<p align="center">
  <img src=".images/overview.png" width="440" alt="The overview: buttons that start Claude Code, Codex, Antigravity or a terminal in the chosen folder, three running sessions with one waiting for an answer, recent sessions to pick up again and the plan limits">
  <img src=".images/groups.png" width="440" alt="Two groups in the side panel, each holding sessions, a terminal, files and folders">
</p>
<p align="center">
  <img src=".images/usage.png" width="440" alt="Token usage for 30 days split by agent, with plan limits and a table of models">
  <img src=".images/customise.png" width="440" alt="The Customise page: nine themes and one of your own, the accent and the colour of your messages, with the side bar, features, shortcuts and mods on the pages beside it">
</p>
<p align="center">
  <img src=".images/light.png" width="440" alt="A conversation in the light theme">
  <img src=".images/look.png" width="440" alt="The Look page in Settings: nine accents, the colour of your messages and their text, sharp, usual or round corners, Lucide or Material icons, spacing, zoom, four kinds of motion and four marks for an agent at work">
</p>

The projects and sessions in these pictures are made up.

## How it works

```mermaid
flowchart LR
    F[Agents' own files] -- read only --> I[Session index]
    B[Beacon, inside Lattice or its own app] -- live state and requests --> L[Lattice]
    I --> L
    L -- ConPTY --> A[Claude Code, Codex, Antigravity, shells]
    A <-- live conversation --> L
    L -- HTTPS --> S[Strata]
    L <-- local pipe --> T[Slate, Duet]
```

Lattice reads the session files each agent already keeps and never writes to them. A small index in
`%LOCALAPPDATA%\Lattice` remembers what was read, so later starts only read what changed, and
which words were said in which message, to search them. The conversations themselves stay in the agents' own
files. On Linux that folder is `~/.local/share/lattice`.

A conversation also connects to the agent itself, for what isn't in those files yet. Claude Code loads a small plugin
that Lattice hands it for that one session: it passes on the words as they are written and brings your answer to a
request back, over a connection that only your account can open. Through it, Claude Code can also read the last
commands of your terminals, the open tabs and the problems, and read and use the web pages you have open, signed in
as you are. It only reaches the workspace its session is in, never a private tab, and it asks by the same permission
rules as for its other tools. While it uses a page, its icon stands on the tab and its name in the page's bar, with a
button that stops it from using that page. It can also run a command in a terminal tab instead of out of sight, such as
a dev server, where you can watch it, type into it and stop it. Your rules for its shell commands count there too. It
draws the board of its own session through the same plugin, without asking, because that changes nothing outside Lattice.

On Windows, the pages of [Playwright's MCP server](https://github.com/microsoft/playwright-mcp) open in Lattice when
Claude Code uses it there, instead of in a browser window of their own. They stand together in a layout named **Playwright** in
the workspace of the session, which goes when the last of them is closed. They have a profile of their own, so nothing you
are signed in to is within its reach. A test run that starts its own browser, such as `npx playwright test`, still opens
that browser. Set `playwright_in_tabs` to `false` in the [settings file](docs/settings.md) to go without this.

Codex and Antigravity have no board and none of these tools. They run as `codex app-server` and `agy acp` while their
session is in the conversation. All three are the programs on your PC, with the sign-in they already have. Switch
**Live conversations** off in **Settings > Agents** to go without it.

Beacon's engine starts with Lattice and listens for the agents you connected in **Settings > Agents**.
Only one engine runs at a time: when the Beacon app is open, Lattice uses that one and leaves the
alerts to it, and when the app closes, Lattice takes over. Set `beacon_inside` to `false` in the
[settings file](docs/settings.md) to leave it to the app alone: running Claude Code sessions still show
up, but they can't be answered from here while the app is closed.

With the Slate or Duet mod on, that app connects over a named pipe that only your Windows account can open and that
asks for a token, new at every start. [Connecting another program](docs/connection.md) describes it.

It is one process written in Rust and drawn on the GPU with [GPUI](https://www.gpui.rs). Nothing
animates while the window is minimized.

## Install

### Windows

Download `Lattice-Setup-<version>.exe` from the
[newest release](https://github.com/Project-Graphite/lattice/releases/latest) and open it. It needs
Windows 11 and no administrator rights. The setup file isn't code signed yet, so Windows may say it
doesn't know the publisher; choose **More info**, then **Run anyway**. Each release also carries
[proof of where it was built](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations):
`gh attestation verify <file> --repo Project-Graphite/lattice --signer-repo Project-Graphite/actions`.

### Linux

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

### Set up your agents

The first time Lattice starts, it shows Claude Code, Codex and Antigravity and what each one still needs.
**Install** shows the official command of its maker and runs it in a terminal in that window, only after you
press **Run it**. **Sign in** opens the agent's own sign-in, and **Connect** is described below. Then pick a
folder and start your first session. When everything is ready already, the window doesn't open. It opens once by
itself. After that you find it under **Settings > Agents > Set up**, or as **Set up your agents** in the command
palette.

If you use Claude Code or Codex only through its extension in VS Code, VS Code Insiders, Cursor, Windsurf or
Antigravity, there is nothing to install: Lattice uses the program inside the newest version of that extension. One you
installed yourself comes first. In WSL the agent has to be installed in the distribution itself.

### Connect your agents

The start page lists the agents it found that aren't connected yet, with the file each one keeps its
settings in. **Connect** connects them all, backs those files up first and has Codex trust the new hooks.
**Show the changes** shows every line before anything is written, and **Not now** puts the list away.

**Settings > Agents** connects, repairs and disconnects each agent. If you already use the Beacon app, its
connections work here as they are.

Lattice knows a Claude Code account by its folder: the usual one, the one `CLAUDE_CONFIG_DIR` points to,
those in `~/.claude-profiles` and any you add under **Settings > Agents > Another Claude folder**. The past
sessions of all of them are listed, and one goes on under the account it belongs to. For Codex, Lattice
follows `CODEX_HOME`.

### Update

When a new version is out, a bar at the bottom of the window offers it. **Update** downloads it, checks
it and puts it in place while you keep working, and it starts the next time you open Lattice or when you
choose **Restart now**. If the new version doesn't start, the one you had comes back. **Settings > About**
looks for a new version straight away and switches the automatic look off.

### Remove

Uninstall Lattice in Windows' settings. That also disconnects your agents, unless the Beacon app is
installed and still uses the connection. Your settings stay in `%LOCALAPPDATA%\Lattice` until you delete
that folder.

On Linux, run `sh ~/.local/lib/lattice/install.sh --remove`. Your settings stay in
`~/.local/share/lattice`.

### Build it yourself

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

### Connect Strata's notes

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

## Shortcuts

Inside a terminal, plain `Ctrl` keys go to the program, so use the second form shown. `Alt+Left` and
`Alt+Right` go to the program too, and in a web page they go through that page's own history.

| Keys | Action |
|---|---|
| `Ctrl+K`, `Ctrl+Shift+K` | Search open tabs, sessions, actions, files and folders |
| `Ctrl+I`, `Ctrl+Alt+I` | Ask an agent about what is open or selected. There, `Alt+M` picks the model and `Alt+P` the permissions |
| `Alt+K` | Add what is open or selected to the message of the session you used last |
| `Ctrl+Shift+I` | Switch a session between its terminal and the conversation |
| `Alt+M`, `Alt+E`, `Alt+P` | In a conversation, pick the model, the effort and what the agent may do. `Shift+Tab` goes to the next of these modes |
| `Ctrl+Enter`, `Esc` | In a conversation, send right away while the agent works, or stop it |
| `Alt+Y`, `Alt+N`, `Alt+1` to `Alt+9` | In a conversation, allow or deny the request, or choose an answer |
| `Enter`, `Shift+Enter` | In a message, send it or start a new line. **Settings > Agents** can make `Ctrl+Enter` send it instead. `Ctrl+A` selects all of it, `Ctrl+Shift+Left` and `Right` select word by word, and `Ctrl+Shift+Up` and `Down` select to its start and end. The same keys work in the prompt of Claude Code, Codex and Antigravity in a terminal, where you can then type over it, delete, cut or copy it |
| `Ctrl+N`, `Ctrl+Shift+N` | New tab: choose an agent, a terminal or a web page. It starts in the workspace's folder unless you choose another |
| `Ctrl+T`, `Ctrl+Alt+T` | New terminal |
| `Ctrl+Shift+T` | Reopen the last closed tab |
| `Ctrl+W`, `Ctrl+Shift+W` | Close the tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Go through tabs in the order you used them |
| `Ctrl+PageDown`, `Ctrl+PageUp`, `Ctrl+1` to `Ctrl+9` | Move between tabs in the order they stand |
| `Alt+Left`, `Alt+Right`, or the side buttons of the mouse | Go back and forward through the files and places you visited |
| `Ctrl+\`, `Ctrl+Alt+\` | Split right |
| `Ctrl+Shift+\` | Split down |
| `Ctrl+Alt+Left`, `Right`, `Up`, `Down` | Move between panes |
| `Ctrl+Alt+L` | See the layouts of the workspace, swap to one, start a new one or go to another workspace |
| `Ctrl+Alt+N` | Open a workspace. `Ctrl+Enter` on a folder in search does the same |
| `Ctrl+Alt+PageDown`, `Ctrl+Alt+PageUp`, `Ctrl+Alt+1` to `Ctrl+Alt+9` | Move between workspaces, back to the layout you left |
| `Ctrl+Alt+W` | Close the layout, or the workspace with its layouts |
| `Ctrl+Alt+Shift+N` | Open a workspace in a new window |
| `Ctrl+Alt+M` | Move the workspace to its own window |
| `Ctrl+Alt+Shift+M` | Move the tab to its own window |
| `Ctrl+Shift+U` | Groups |
| `Ctrl+F` | In a terminal or a conversation, find text in it |
| `Ctrl+Up`, `Ctrl+Down` | In a terminal, go to the command above or below. In a conversation, go to your message above or below |
| Middle click | In a terminal or a conversation, scroll by moving the mouse up or down. A click, a key or the wheel ends it |
| `Ctrl+Shift+A`, `Ctrl+Shift+L` | In a terminal, select everything or clear it |
| `Ctrl+Shift+M` | In a terminal, list the problems in the output |
| `Ctrl+Shift+1` to `Ctrl+Shift+9` | Swap to a group |
| `Ctrl+B`, `Ctrl+Shift+B` | Show or hide the left side |
| `Ctrl+Alt+B` | Show or hide the right side |
| ``Ctrl+` `` | Show or hide the bottom area |
| ``Ctrl+Shift+` `` | New terminal at the bottom |
| `Ctrl+J`, `Ctrl+Shift+J` | Show or hide notes |
| `Ctrl+Shift+Y` | Send the selection to Strata |
| `Ctrl+Shift+S`, `E`, `G`, `R` | Sessions, files, Git, scripts |
| `Enter`, `Space`, `F2`, `Delete` | In the session list, open and go to it, open and stay, rename, delete |
| `Ctrl+P`, `Ctrl+Alt+P` | Open a file by name |
| `Ctrl+Shift+P` | Run a command |
| `Ctrl+Shift+F` | Search inside files. `F4` and `Shift+F4` step through the results |
| `Ctrl+=`, `Ctrl+-`, `Ctrl+0` | Zoom in, zoom out, normal size |
| `A`, `D` | Allow or deny the first request on the overview or in the pill |
| `Ctrl+Alt+Space` | Open the pill from any program. Change it in Settings |

In the Git panel, `Ctrl+Enter` commits. In a file:

| Keys | Action |
|---|---|
| `Ctrl+S` | Save |
| `Ctrl+F`, `Ctrl+H`, `F3`, `Shift+F3` | Find, replace, next, previous |
| `Ctrl+G` | Go to a line |
| `Ctrl+D`, `Ctrl+Shift+L` | Select the next match, every match |
| `Ctrl+Alt+Shift+Up`, `Down` | Add a cursor above or below |
| `Alt+Up`, `Alt+Down`, `Shift+Alt+Up`, `Shift+Alt+Down` | Move or copy the line |
| `Ctrl+Shift+K` | Delete the line |
| `Ctrl+Enter`, `Ctrl+Shift+Enter` | Insert a line below or above |
| `Ctrl+/`, `Ctrl+L`, `Ctrl+M` | Comment, select the line, jump to the matching bracket |
| `Shift+Alt+Right`, `Shift+Alt+Left` | Select more or less around the cursor |
| `Ctrl+Shift+[`, `Ctrl+Shift+]`, `Ctrl+Alt+[`, `Ctrl+Alt+]` | Fold, unfold, fold all, unfold all |
| `Alt+Z`, `Ctrl+Shift+V` | Word wrap, preview |
| `Alt+F5`, `Shift+Alt+F5` | Next or previous change since the last commit |
| `Alt+J`, `Shift+Alt+J` | Next or previous change of an agent |
| `Alt+Enter`, `Shift+Alt+Enter` | Keep or undo the change of an agent at the cursor |
| `Shift+Alt+K` | Write a note to the agent on the line or the selected lines |
| `F12`, `Alt+F12`, `Ctrl+F12`, `Shift+F12`, `F2` | Go to definition, peek at it, implementation, references, rename |
| `Ctrl+.`, `Shift+Alt+F`, `Shift+Alt+O` | Quick fixes, format, organise imports |
| `Ctrl+Space` | Suggestions |
| `F8`, `Shift+F8`, `Ctrl+Shift+M` | Next, previous and all problems |
| `Ctrl+Shift+O`, `Ctrl+Alt+O` | Symbols in the file, in the project |

Change any of them in **Customise > Shortcuts**. Hold `Shift` while Lattice starts, or start it
with `--plain`, to open it with all your changes and mods switched off.

## Open files from a terminal

`lattice` works in every terminal and agent inside Lattice, and hands what you name to the window that has
its folder open:

```powershell
lattice src\main.rs
lattice src\main.rs:120:8
lattice .
```

The last one opens the folder as a workspace. In WSL, use `lattice.exe`. In other
terminals on Windows, use the full path: `%LOCALAPPDATA%\Programs\Lattice\lattice.exe`.

To open things from Windows Explorer, turn on **Settings > General > Open with Lattice**, then right-click a
file, a folder or the space inside one. On Windows 11 it is under **Show more options**.

## Develop

```powershell
cargo run
cargo test
cargo clippy --all-targets -- -D warnings
.\scripts\notices.ps1
.\scripts\setup.ps1
```

`notices.ps1` rewrites the third-party notices and has to run after a dependency changes. `setup.ps1`
makes the setup file in `dist`. Pushing a tag such as `v0.2.0`, with the version from `Cargo.toml`,
builds and publishes a release with the tag's message as its notes.

Set `LATTICE_DATA` to a folder to keep a test run away from your own settings and tabs, and
`BEACON_HOME` to another to give it its own Beacon engine.

| Path | What it is |
|---|---|
| `src/agents/` | Reads each agent's sessions, conversations, usage, limits, models and permission modes, and starts them |
| `src/direct/`, `src/socket.rs`, `assets/claude/` | The live connection of a conversation: Claude Code's plugin and the socket it talks through, the Codex and Antigravity protocols, and how each agent copies a session and answers a side question |
| `src/board.rs`, `src/ui/session/board.rs` | The board beside a conversation: what stands on it, where it is kept and how it is drawn |
| `src/setup/` | What each agent is set up with: reads it and changes it through the agent's own program |
| `src/terminal/` | The terminal: ConPTY, screen, keys, links, the marks beside commands, selecting in an agent's prompt and reading what it asks |
| `src/ui/`, `src/ui/parts.rs` | The window, panels and tabs, and the small pieces they share |
| `src/ui/viewer/` | The editor: text, history, conflicts, formats, tables, images and hex |
| `src/office/`, `assets/office/` | Reads Word, PowerPoint and Excel files and draws them as pages |
| `src/lsp/` | Finds language servers and a project's own Prettier, starts them and talks to them |
| `src/files/`, `src/finder.rs`, `src/search.rs` | File operations and safe writing, finding files by name, searching inside them |
| `src/ui/workspace/`, `src/docks.rs` | What a workspace keeps, which panel sits where, and dragging between windows |
| `src/scopes.rs`, `src/ui/windows.rs`, `src/ui/desk.rs` | Which workspace a session belongs to, the open windows, and what each window shows |
| `src/panes.rs`, `src/groups.rs` | How the window splits and where a dragged tab lands; what a group holds |
| `src/councils.rs`, `src/councils/` | Which running agents another session started, found from the processes of this computer |
| `src/seats.rs` | Who sits at the round table and at its bar, and each session's helpers |
| `src/ui/play.rs`, `src/ui/toss.rs` | The paper ball and what the characters do about it, and how something is picked up, thrown and bounces |
| `src/installing.rs` | The official install command of each agent, its sign-in, and whether it is signed in |
| `src/live.rs` | Running sessions, from Beacon or from Claude Code's own files |
| `src/beacon.rs` | Runs Beacon's engine inside Lattice and talks to it |
| `src/alerts.rs`, `src/risk.rs`, `src/away.rs` | What to alert about, which requests can destroy something, alerts to a phone |
| `src/shortcut.rs`, `src/autostart.rs`, `src/tray.rs`, `src/frame.rs` | The shortcut that works everywhere, starting by itself, the tray icon and window placement |
| `src/linux/`, `src/system.rs` | What differs between Windows and Linux: each file in `src/linux/` stands in for the one of the same name |
| `src/worktime.rs` | How long agents worked and waited, from Beacon's history |
| `src/remote.rs` | The local pipe that Slate and Duet connect to |
| `src/discord.rs` | Tells the Discord app what your profile shows |
| `src/features.rs`, `src/custom.rs`, `src/mods.rs` | The features that can be switched off, your changes, and the mod format |
| `src/shared_mods.rs` | What Lattice gives the mods of every Graphite app, and how their views, answers and notices are read |
| `src/ask.rs`, `src/versions.rs`, `assets/briefs/` | Asking an agent for a mod or a change, and swapping versions with a way back |
| `src/updates.rs` | Looks for a new release, downloads it and checks it |
| `examples/mods/` | Two mods to start from |
| `src/strata.rs`, `src/git.rs` | The clients for Strata and Git |
| `src/browsers.rs` | Finds installed browsers and their profiles, bookmarks and history |
| `src/extensions.rs` | Finds the extensions of installed browsers and keeps the copies that run in web tabs |
| `src/build_output.rs` | Reads the problems that compilers, linters and tests print |
| `src/log_text.rs`, `src/pictures.rs` | Takes terminal codes out of a program's output, and takes page screenshots and program icons |
| `assets/` | The icon, the themes and licence texts that packages leave out |
| `scripts/`, `scripts/linux/` | Builds, installs, makes the setup file, the Linux archive and the third-party notices |

## Credits

Beacon's engine and its rules for alerts and risky commands come from
[Beacon](https://github.com/Project-Graphite/beacon), also part of Project Graphite.

Built on [gpui-kit](https://crates.io/crates/gpui-kit), [alacritty_terminal](https://github.com/alacritty/alacritty)
and [wry](https://github.com/tauri-apps/wry), with [Lucide](https://lucide.dev) icons
and, for the side bar, [Material Symbols](https://github.com/google/material-design-icons) by Google.
The code colours of the Workbench theme follow the default themes of [Visual Studio Code](https://github.com/microsoft/vscode).
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) lists everything inside with its licence.

## Legal

MIT licensed, without a warranty; see [LICENSE](LICENSE). Read what Lattice connects to and keeps in
[PRIVACY.md](PRIVACY.md), and how to report a security problem in [SECURITY.md](SECURITY.md).

Lattice is an independent project. Anthropic, OpenAI, Google and Microsoft did not make it and do not
endorse it. Claude, Codex, Gemini, Antigravity, Windows, Edge and the other product names belong to
their owners and are used only to say what Lattice works with. The agents are not included: they come
from their makers, and you use them under their own terms.

Part of [Project Graphite](https://project-graphite.com).
