# Web UI Quick Start

Use the Web interface to create a working Group, start Agents and follow their work.

## 1. Open CCCC

Run `cccc`, then open [http://127.0.0.1:8848/](http://127.0.0.1:8848/).
This starts the daemon and Web interface. Keep the terminal running.

## 2. Create a Group

Click **+ New** in the sidebar. Choose a project directory on the machine running
CCCC, give the Group a name, and create it. **Browse** lets you select a directory
without typing its full path. Group administration requires administrator access.

Alternatively, attach the current directory from a terminal:

```bash
cd /path/to/your/project
cccc attach .
```

Select the Group in the sidebar. Its name and run status appear in the header.
The pencil beside the name edits the Group's name and description.

## 3. Add an Agent

For a CLI Runtime other than DeepSeek Harness, first install its CLI on the
machine running CCCC and complete its own sign-in or provider setup if required.

Choose **Add Agent** in the middle of the new Group. Select an installed Runtime
such as Claude Code, set an agent ID, review the configuration and add the Agent.
This first Agent is the **foreman** and can work alone.

For an independent review, use **+** in the Agent bar above the message box to
add a second Agent. For example, Codex can check a change that Claude Code
suggests. Give the second Agent its own ID.

For CLI Runtimes, CCCC sets up the Agent's CCCC MCP tools each time it starts the
Agent, so no separate setup command is needed. DeepSeek Harness is the exception:
run `cccc setup --runtime deepseek` once before its first start.

## 4. Start and communicate

Choose **Start Group** in the middle of the page, or from the Group status button
in the header, to launch enabled Agents. To inspect or control one Agent, open it
from the Agent bar.

Open **Messages**. If the Group sends to the foreman by default and the
foreman is running, you can try a starter before the first message.

- With just the foreman running, choose **Try one agent** to ask what the
  project does and what small improvement to make first.
- With two or more Agents running, choose **Check each other** to ask one
  Agent for a suggestion and another to look for counterexamples. Look for
  the foreman's conclusion and the evidence behind it.
- To plan work for several Agents, choose **Share out work** and add a
  description of the job. This asks for a plan only.

Use **Send** or **Send + Reply** and leave the message box, attachments and
recipient list empty. Clicking a starter fills in a draft. Review or edit it,
then send it when you're ready.

You can also write your own message. Choose recipients with the buttons above
the input, enter your text and click **Send** or press `Ctrl+Enter` / `Cmd+Enter`.
Use an Agent's ID or `@foreman` for directed work and `@all` for a message
that every enabled Agent needs.

Typing `@` or `#` inserts references into the text. References do not replace the
recipient controls. A selected remote `#Group` includes its Connect identity for
your local Agents to use; it does not directly send a remote message.

Switch to **Terminals** to see several Agents at once. The page arrows show the
remaining Agents. Return to **Messages** to read replies or continue the discussion.

## 5. Keep the work organized

- **Project Context** (clipboard button in the header): **Tasks** opens the board
  with an expandable coordination brief. **AGENTS.md** edits repository instructions.
  **Agent State** shows
  each Agent's latest saved report; it is not a live process monitor. **Skills**
  shows this Group's generated skill candidates.
- **Files**: browse the workspace, preview supported files and inspect changes.
  Desktop editing and file operations are available subject to your access.
- **Presentation**: pin up to four resources for quick access and reading.
- **Settings and more**: adjust appearance or open settings. Select **This group**
  or **This instance** before changing configuration.

## Common controls

| Action | Control |
| --- | --- |
| Switch Group | Sidebar Group list |
| Edit Group name | Pencil beside the current Group name |
| Start / pause delivery / stop Group | Group status button |
| Add or inspect an Agent | Agent bar near the composer |
| Search messages | Search button in the Group header |
| Reply | **Reply** below a message |
| Send | **Send**, `Ctrl+Enter` or `Cmd+Enter` |
| Insert a line break | `Enter` |
| Mention suggestions | Type `@` or `#`; use arrows, then `Tab` / `Enter` |
| Close the current menu/dialog | `Escape` |

## Troubleshooting

**The page does not load:** check `cccc daemon status` and the terminal running
CCCC. To use another Web port, run `CCCC_WEB_PORT=9000 cccc`.

**An Agent does not start:** open its Runtime inspector and read the reported
error. Check that the CLI is installed and signed in on the CCCC host
(`cccc doctor` shows which Runtime CLIs it finds), then start the Agent again.

**The project is not listed:** create a Group or run `cccc attach .` in its
project directory. Paths refer to the CCCC host, not the device displaying the
browser. Use an absolute path or one starting with `~`; Browse can help find it.

## Next steps

- [Workflows](/guide/workflows)
- [Web UI Guide](/guide/web-ui)
- [Voice Secretary](/guide/voice-secretary)
- [IM Bridge](/guide/im-bridge/)
