# Web UI Quick Start

Use the Web interface to create a working Group, start Agents and follow their work.

## 1. Open CCCC

Run `cccc`, in a new terminal if you have just installed it, then open
[http://127.0.0.1:8848/](http://127.0.0.1:8848/).
This starts the daemon and Web interface. Keep the terminal running.
If the Group list fails to load, choose **Refresh Page** to try again.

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

The middle of the new Group lists the agent CLIs found on that computer. Press one
to add and start it. This first Agent is the **foreman** and can work alone.

For an independent review, press another. For example, Codex can check a change that
Claude Code suggests. You can also press the same one again for a second Agent on the
same CLI. The list goes away once the Group has two Agents or a message.

A listed CLI is installed, but it may not be signed in. If an Agent's terminal still
needs you while it starts, for example to trust the folder or to sign in, a notice says so:
in the empty chat and, once you have sent a message, below the message that waits for it.
Select it to open that terminal. When the terminal itself reports what it is waiting for,
the notice names it and stays beside the Agents until that Agent is ready.

If startup stops before the Agent is ready, look for its name under **Start Group** in the
empty chat or below a message waiting for it. Select the notice to open that Agent's terminal.
If CCCC knows which sign-in or setup step is needed, the notice names it.

**More options…** opens the full form, where you can set the agent ID, the command or
a saved profile, or choose a Web Model or an existing session. **+** in the Agent bar
above the message box opens the same form at any time. If a new Group finds no CLI to add,
choose **How to get one** for installation help, then **Check again** after you install it.

For CLI Runtimes, CCCC sets up the Agent's CCCC MCP tools each time it starts the
Agent, so no separate setup command is needed. DeepSeek Harness is the exception:
run `cccc setup --runtime deepseek` once before its first start.

## 4. Start and communicate

Agents you add by pressing a CLI start at once. For others, choose **Start Group** in
the middle of the page, or from the Group status button in the header. To inspect or
control one Agent, open it from the Agent bar.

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

- **Project Context** (clipboard button in the header): **Tasks** >
  **Task board** shows the Group's goal and **Constraints** above the board.
  **AGENTS.md** edits repository instructions.
  **Agent State** shows
  each Agent's latest saved report; it is not a live process monitor. **Skills**
  shows this Group's generated skill candidates.
- **Files**: browse the workspace, preview supported files and inspect changes.
  Desktop editing and file operations are available subject to your access.
- **Presentation**: pin up to four resources for quick access and reading.
- **Settings and more**: adjust appearance or open settings. Select **This group**
  or **This instance** before changing configuration.

## 6. Open CCCC from your phone

CCCC keeps running on your computer, and the phone opens it there. On the computer, open
**Settings and more → Open on your phone**, or **Settings → This instance → Web Access**, and
follow its four steps:

1. **Choose how to connect.** **Same Wi-Fi** and **Tailscale** use plain HTTP: the page opens,
   but the phone gets no system notifications. **Away from home** uses Remote Access with a CCCC
   account (Linux, macOS and Windows x64): a fixed HTTPS address that opens from other networks
   and can send notifications. If the way you chose is not set up yet, the guide takes you to its
   settings.
2. **Open this address on the phone.** Scan the code or copy the address. The code holds only
   the address, not a sign-in. When CCCC cannot find an address the phone can use, it says why
   instead; if CCCC runs in WSL, see [WSL networking](../web-ui.md#wsl-networking).
3. **Sign in on this phone.** **Only the group …** creates a token for the open Group alone;
   move it to the phone privately, once. While Remote Access is connected and its address is
   the one in step 2, **Administrator (one-time link)** copies a link that works once within two
   minutes and signs in as an administrator after **Sign In** is chosen. Send it only to your own
   device.
4. **Turn on notifications on the phone and test.** Notifications need the HTTPS address, so
   this step is for **Away from home**. On an iPhone or iPad, sign in in Safari first, add the
   page to your Home Screen with **Open as Web App** on, and open it from the icon. Then open
   **Settings → This instance → Notifications**, choose **Enable notifications** and allow them;
   if **Finish enabling** appears, choose it too. Choose **Send a test to this device** and lock
   the screen right away.

This works only while the computer is on and awake. You can change when it sleeps while
plugged in, in the system's power settings; if CCCC runs in WSL, use the ones in Windows. For
other setups and the security details, see [Remote Access](../web-ui.md#remote-access).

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
CCCC. To use another Web port, run `cccc --port 9000`.

**An Agent does not start:** read the error shown when you try to start it,
then follow [Agent won't start?](../faq.md#agent-wont-start).

**The project is not listed:** create a Group or run `cccc attach .` in its
project directory. Paths refer to the CCCC host, not the device displaying the
browser. Use an absolute path or one starting with `~`; Browse can help find it.

## Next steps

- [What to use CCCC for](/guide/use-cases)
- [Web UI Guide](/guide/web-ui)
- [Voice Secretary](/guide/voice-secretary)
- [IM Bridge](/guide/im-bridge/)
