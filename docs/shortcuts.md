# Shortcuts

Where two shortcuts are listed, use the second one in a terminal, because plain `Ctrl` keys go to the program there.
`Alt+Left` and `Alt+Right` also go to the program in a terminal, and to the page's own history in a web tab.

| Keys | Action |
|---|---|
| `Ctrl+K`, `Ctrl+Shift+K` | Search open tabs, sessions, actions, files and folders |
| `Ctrl+I`, `Ctrl+Alt+I` | Ask an agent about what is open or selected. There, `Alt+M` picks the model and `Alt+P` the permissions |
| `Alt+K` | Add what is open or selected to the message of the session you used last |
| `Ctrl+Shift+I` | Switch a session between its terminal and the conversation |
| `Alt+M`, `Alt+E`, `Alt+P` | In a conversation, pick the model, the effort and what the agent may do. `Shift+Tab` goes to the next of these modes |
| `Ctrl+Enter`, `Esc` | In a conversation, send right away while the agent works, or stop it |
| `Alt+Y`, `Alt+N`, `Alt+1` to `Alt+9` | In a conversation, allow or deny the request, or choose an answer |
| `Enter`, `Shift+Enter` | Send the message or start a new line. **Settings > Agents** can make `Ctrl+Enter` send instead |
| `Ctrl+A`, `Ctrl+Shift+Left`, `Right`, `Up`, `Down` | In a message or an agent's prompt in a terminal, select all of it, word by word, or to its start or end |
| `Ctrl+N`, `Ctrl+Shift+N` | New tab: choose an agent, a terminal or a web page. It starts in the workspace's folder unless you choose another |
| `Ctrl+T`, `Ctrl+Alt+T` | New terminal |
| `Ctrl+Shift+T` | Reopen the last closed tab |
| `Ctrl+W`, `Ctrl+Shift+W` | Close the tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Go through tabs in the order you used them |
| `Ctrl+PageDown`, `Ctrl+PageUp`, `Ctrl+1` to `Ctrl+9` | Move between tabs from left to right |
| `Alt+Left`, `Alt+Right`, or the side buttons of the mouse | Go back and forward through the files and places you visited |
| `Ctrl+\`, `Ctrl+Alt+\` | Split right |
| `Ctrl+Shift+\` | Split down |
| `Ctrl+Alt+Left`, `Right`, `Up`, `Down` | Move between panes |
| `Ctrl+Alt+L` | Switch layouts, start a new one or go to another workspace |
| `Ctrl+Alt+N` | Open a workspace. `Ctrl+Enter` on a folder in search does the same |
| `Ctrl+Alt+PageDown`, `Ctrl+Alt+PageUp`, `Ctrl+Alt+1` to `Ctrl+Alt+9` | Move between workspaces |
| `Ctrl+Alt+W` | Close the layout, or the workspace with its layouts |
| `Ctrl+Alt+Shift+N` | Open a workspace in a new window |
| `Ctrl+Alt+M` | Move the workspace to its own window |
| `Ctrl+Alt+Shift+M` | Move the tab to its own window |
| `Ctrl+Shift+U` | Groups |
| `Ctrl+F` | In a terminal or a conversation, find text in it |
| `Ctrl+Up`, `Ctrl+Down` | In a terminal, go to the command above or below. In a conversation, go to your message above or below |
| Middle click | In a terminal or a conversation, scroll by moving the mouse. Click, press a key or use the wheel to stop |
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

Change any shortcut under **Customise > Shortcuts**. To start Lattice without your changes and mods, hold `Shift` while it
opens, or start it with `--plain`.

## Open files from a terminal

Use `lattice` in any terminal or agent inside Lattice to open a file or folder in its window:

```powershell
lattice src\main.rs
lattice src\main.rs:120:8
lattice .
```

The last one opens the folder as a workspace. In WSL, use `lattice.exe`. In other
terminals on Windows, use the full path: `%LOCALAPPDATA%\Programs\Lattice\lattice.exe`.

To open files and folders from Windows Explorer, turn on **Settings > General > Open with Lattice**, then right-click one
and choose **Show more options**.
