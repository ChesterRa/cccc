# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/), and versions follow SemVer/PEP 440.

## [Unreleased]

## [0.4.98]

### Added

- Members can list instructions on tasks that wait on you. Ready steps appear under **Waiting for
  you**, where you can open the task's details, read the follow-up, answer the member with text
  and files, and choose **Mark this step done** to end the wait and ask CCCC to notify the
  assignee or the foreman.
- In **Waiting for you** on the Web, snooze a request or step to take it out of the
  current count for up to a week. Open **Snoozed** to change the time or bring it back early.
- An answer to a question can carry files picked with **Attach file**, so a phone can attach them
  too.
- **Settings and more → Open on your phone** opens a four-step guide at the top of **Web Access**:
  choose how to connect, scan or copy a suggested address, sign in on the phone, and turn on
  notifications. The guide never suggests 0.0.0.0 and says why when it has no address to suggest.
- **Settings → Notifications** can send a test to this device. CCCC tries to send it five seconds
  after you ask and allows one test every 30 seconds.
- `CCCC_LEDGER_INDEX_MIB` raises the base budget for ledger indexes kept in memory, so several
  large Groups busy at once can keep their indexes instead of rebuilding them on every switch.
  The default is unchanged (#311).

### Changed

- On `create` and `update`, the updated MCP tool `cccc_task` rejects the entire call if it receives
  an unknown top-level argument. Previously, it could silently drop that argument and apply the
  other changes.
- A terminal member's working ring follows only the state the member reports, so every device
  shows the same state. A running member whose terminal reports nothing shows as running.
- CCCC uses DeepSeek Harness 0.4.0-rc.2. Run `cccc setup --runtime deepseek` once after updating.
- The default Home Screen icon is opaque.
- The FAQ and Web guides match the current Web, including choosing recipients, relaunching a
  member, using a separate account for one agent, and opening CCCC on a phone.
- The help shows a local foreman where to check a silent member's reported state.

### Fixed

- The control strings that OMP and Droid send at startup no longer force the Web to replay
  the entire retained terminal buffer. A fresh view can use a snapshot with up to 512 lines of
  scrollback. For a terminal kept running through the update, relaunch the member when it is idle
  to use the new behavior.
- The Web now stops a stalled **Waiting for you** check after 10 seconds and tries again.
  Previously, one stalled check could block all later checks and leave the list out of date without
  warning.
- A `.ts`, `.mts` or `.cts` file that holds UTF-8 text opens as text. Before, the Web offered a
  video player for `.ts` and `.mts` files sent by agents and only a download for `.cts`.

### Security

- In v0.4.97 and earlier, opening a one-time administrator sign-in link signed in at once, so an
  app that previewed the link could use it up and receive a cookie holding an administrator
  access token. The page now asks you to choose **Sign In** first. The release notes say how to
  replace your administrator tokens. A used or invalid link gets its own message and does not sign
  out a page that is already open. If signing in gets no answer within 10 seconds, you can choose
  **Sign In** again or **Cancel**.

## [0.4.97]

### Changed

- Chat, **Waiting for you** and IM put the question before its background. In the Web UI, long
  explanations start open and can be folded without losing a draft.
- The forwarding dialog shows member names from the destination Group.
- Ctrl+Enter or Cmd+Enter saves a brief or task and can create a task. Escape in task search
  clears the query first. A shadow shows which way to scroll for more tabs or task filters.
- The built-in team review now tells the foreman to record one approved Group rule at a time
  and link each change to the message that authorized it.
- The operations guide explains how to wait for a compatible daemon and when to schedule
  updates with a systemd timer.

### Fixed

- When a member's name matches the label shown for another member with a shared name,
  CCCC distinguishes both recipients before and after sending.
- Dropping a folder could prevent a message from being sent. Folders the browser identifies
  during a drop or paste are skipped with a notice. A file tab's close button stays within
  a narrow panel. Thanks to waterbang for the fixes in dweb-channel/4c.
- Canceling an edited brief asks before discarding changes. Brief fields are read-only while
  saving. The task panel labels the count of reports with blockers.
- When no microphone was selected and none can be found, CCCC asks you to connect one.

## [0.4.96]

### Changed

- Read-only exhibits now apply the terminal setting to recent output and history as well as live
  terminals. Exhibits also refuse requests for developer diagnostics.
- When you save a different runtime without restarting an agent, the Web UI distinguishes the
  current runtime from the one saved for the next start. The confirmation for **Relaunch** and
  **New session** names the replacement runtime.
- The message box marks the default recipient and explains that typing an @mention in the text
  does not select a recipient. The IM guide explains when messages go to the lead.
- The task board labels the objective and current focus. The task panel shows agents by name.
- Editing only one agent's notes can now notify just that agent. The automatic review reminder
  after ten completed tasks has been removed.

### Fixed

- A running terminal can reconnect after you save a different runtime for the next start.
- Once CCCC confirms that an earlier managed session has stopped, an agent saved as a Web Model
  can collect pending messages without a pause and re-enable. A late worker handing back a message
  checks that its channel still holds the claim.
- Task edits survive a status change made from the same editor when nothing else has changed.
  A refused save brings the reason into view.
- Closing an edited quick reply or Agent Notes asks before discarding changes. Escape keeps an
  edited runtime profile open. Numeric settings can be cleared and retyped.
- Warnings about retired runtimes follow the default recipient. When a proxy returns an error
  page and delivery is uncertain, chat shows the same notice with or without a file.

## [0.4.95]

### Added

- Say how you want something done from now on, even as a question, and the lead agent is asked to
  record it in the Group's constraints before it replies. A line under your message shows the words
  it recorded, and **Remove** takes them back.
- A limit written in a Codex agent's start command now applies: with `--sandbox read-only` or
  `--sandbox workspace-write`, the commands it runs and the patches it applies follow that sandbox.
  CCCC does not start an agent whose limit it cannot keep, such as a setting that asks for
  approval, and the error says what to write instead. The guide shows how to limit one agent with
  Codex or Claude Code.

### Changed

- The text in an agent's **Agent Notes** now comes with the first message the agent gets each time
  it starts.
- With unattended mode on, Chet can see the Group's constraints when it judges a message for you.
- Constraints have room of their own in what an agent gets when it resumes.
- **Settings → Guidance** starts with who each text is for: the Group, one agent or the project. In
  **Project Context** > **Tasks**, the key beside **Edit** now says **Constraints**.
- **Reset Group** keeps your agents' notes, the active constraints, and the Group's settings for
  messages, reminders, terminals and skills. The Web confirmation lists what stays and what you
  need to set up again.
- When CCCC has stopped trying to reopen an agent's saved conversation, a line under your waiting
  message says so and leads to the agent's page.
- The task form says that saving an assignment does not tell the agent.
- The FAQ covers switching account or service when a plan runs out, giving agents a proxy, sharing
  skills between agents, and work that looks done without an answer in chat.
- When CCCC cannot find the Runtime that Chet is set to use, Chet's panel names it and says to
  choose one you have installed or to correct its command. The Runtime lists for Chet and the Voice
  Secretary show first what CCCC finds on its computer.
- When Claude Code does not trust Chet's folder yet, Chet's panel names the folder, says how to
  trust it, and says which waiting messages you should not send again.
- **User-related** also shows what Chet wrote in the Group, such as an answer it gave for you and
  why.
- The use cases say what to prepare before you leave your Groups alone for a night, how to let
  Claude Code wait for your plan's limit to reset, how to have Chet turn on stand-ups where work is
  unfinished, and what to ask Chet and look at when you get back.

### Fixed

- When Chet's turn for a Group message fails, for example at a usage limit, the other Group messages
  now wait instead of failing one after another. Chet tries one of them after a minute, then at
  longer intervals of up to half an hour, and goes on once it completes any turn. Its panel shows
  how many wait and when it tries again. The message that failed is not sent to Chet again.
- Turning unattended mode off while messages to you were waiting for Chet no longer delays an
  agent's own message to Chet in the same Group, which could take up to half a minute longer.
- After Claude Code retired Chet's idle session, CCCC could send private text or a Group message to
  the old session for about ten seconds. CCCC now checks the session before handing over those
  messages. If an update kept the old Chet running on Claude Code, let its work and any call finish,
  then select **Relaunch** once to get this fix.
- When you replied in a Group to a message Chet sent to a member, Chet could receive only the first
  100 characters of the original. Chet can now read the full message and look up the answers it gave
  on your behalf.
- An agent that CCCC runs on Claude Code can use the Group terminal again after it restarts into
  its old conversation.
- A Codex agent keeps its conversation when `OPENAI_BASE_URL` is set or changed on the computer for
  another tool. An address set for the agent itself still counts as a change.

## [0.4.94]

### Changed

- In unattended mode, Chet first reads the Groups with an open request for your reply, the longest
  wait before the others. Messages from one Group stay in order, and after three turns for these
  Groups a Group with only ordinary messages gets one, if any is waiting. A request that you answer
  or a member cancels while it waits loses its priority. Before, Chet read messages about as they
  came, so with many Groups a question could be read last.
- What Chet receives in unattended mode now includes the Group's goal, its current focus and up to
  five of the sender's open tasks, when they are set. What Chet may decide is unchanged.
- Direct access and your device's address suggest ordinary network adapters before common proxy, VPN,
  virtual machine and container ones. An address you saved stays as it is (#268).
- Four errors that agents read now say what happened and what to use instead: CCCC could not be
  reached, an agent's program is too old, the Claude Code launcher is too old, and a question given
  to the tool that sends files.
- Getting started says where to look when a new terminal cannot find a `cccc` installed with pip.

### Fixed

- When the settings of the systemd service that runs CCCC show that stopping it would also end the
  agents, `cccc daemon stop --keep-agents` stops nothing and says why. Before, it reported them as
  kept and they were gone. If it cannot identify the service or read its settings, it goes on, and
  systemd may still stop them (#307).
- Chet on Claude Code keeps taking Group messages after you write to it while it is using a tool,
  after you send it a long text while it is busy, and when a message reaches it while it is still
  starting. Before, that message could stay queued and hold back every Group message behind it. A
  message that Claude Code takes into the running turn now shows that turn's answer.
- Chet on Claude Code starts again for later messages after Claude Code has put its idle session
  away. Before, if no other session was running in the background, CCCC could not confirm that the
  session had ended, and Chet stayed away. When a Group message starts Chet again, its page no longer
  says **Some records may not have been saved** by mistake.
- Feishu messages still arrive when CCCC skips an attachment whose ID contains a slash (#308).

## [0.4.93]

### Added

- An agent's question to you can carry up to 10 files. They appear above the options in Messages and
  in **Waiting for you**, also on a phone. The terminal interface says how many files a question has
  and to open the Web for them. Agents add them with `question_files` in `cccc_message_send`; the
  daemon's `send_files` accepts a `question`.

### Changed

- Updating in the Web is now one decision. The version, **Update, keep agents running** and
  **Update and restart agents**, and what each one does are together, also on a phone. The first
  choice says beforehand that nothing is updated if your agents or Group terminals cannot be kept.
- After an update that kept agents running, the result says that they go on with the CCCC tools
  they started with until you restart them.
- The notice about an outdated page now says so in plain words, and the Update page in Settings
  offers the same refresh. It asks first when something may be unsaved: an unsent message or reply,
  a changed file or another settings section you have opened. For the same reason the page no longer
  refreshes by itself to load a newer version while a changed setting may be unsaved.
- On a computer, the line about a new release at the bottom of the sidebar waits until you close
  the notice at the top. Both buttons now say **Update**.
- Agents are now asked to make each question complete on its own, because it may be all you see.
- Agents are now asked to keep track of the taste and design choices left to them and, at
  delivery, to point out the few you might change, with what they passed over.
- When a computer has no agent CLI to add, an empty Group now says so, links to how to get one and
  can check again. Before, its only button led to a form that could not be submitted. If another look
  finds none either, it says how to start CCCC so that it sees the new CLI.
- **Getting started** is now one path from installing CCCC to two agents checking each other, with a
  Chinese version. **What to use CCCC for** replaces the use cases and workflows pages: five things to
  do, each with a message to copy.
- **Best practices** begins with a worked check by a second agent: whom to write to, where the answer
  should go, and three things to ask. The FAQ says when CCCC fits and when it does not, and what to do
  when Pi did not accept a message.
- The guide says who gets a message: in the Web UI you read the whole chat, while each message goes
  only to the agents it is addressed to.
- The steps for connecting a session you opened yourself now say what you will see: Codex may ask you
  to review hooks when it opens, and the session's own terminal may ask you to confirm when it first
  receives or answers a message.
- The update guide says that a Claude Code agent which resumes its earlier session after an update may
  still work from the old tool descriptions, and how to move it on.

### Fixed

- Selecting the quote in a reply opens the message it answers, also when a filter hides that message
  or it is older than the loaded history. Before, it only said that the original was not loaded.
- If you're at the bottom of the chat, the newest message stays in view when you open a file beside
  the chat or move the divider between them. Before, it could slide away, and with it the question
  you were about to answer.
- Task search now matches several words in any order, even across fields such as the title and
  checklist. Before, the words had to stand next to each other. Agents search the same way.
- An agent whose Claude Code, OpenCode or Pi is too old no longer keeps the rest of the Group from
  starting. The page names it, and **How to update** opens the steps. Its saved conversation is left
  as it was, so it goes on after the update; before, CCCC could mark it as impossible to resume and
  leave the agent out of later starts without saying so.
- When an agent's program ends before it is ready, the empty chat and the newest message waiting for
  it say so until it is started again, and open its terminal at the end of its output. Before, only a
  short pop-up did.
- When a CLI such as GitHub Copilot is still waiting for you to trust a folder or sign in, a notice
  below the waiting message opens its terminal. Before, the chat showed nothing once you had sent
  your first message.
- When Pi refuses a chat message before starting, for example because it cannot find a model or an API
  key, the message is marked as not delivered, with the reason, and can be retried. Once Pi is set up, an
  agent whose first message was refused can be restarted; before, it needed a new session.
- Opening Settings, a terminal, an attachment or search for the first time while CCCC cannot be
  reached no longer ends on the browser's error page or covers an unsent answer with an error. The
  page stays and says why. Once CCCC is back, trying again may refresh it, and then that part can
  open; if you have an unsent answer, it offers **Refresh Page** instead.
- Opening CCCC no longer offers to create your first Group while the list is still loading. If the
  list cannot be read, the page says so and offers to refresh; before, it kept asking you to create
  one.
- While a page opens, a Group no longer carries a "?" before its count of requests has been read, and
  **Waiting for you** says that it is loading rather than that nothing can be read or nothing waits.
- A conversation of fewer than 80 messages opens on its newest messages at once, as longer ones do,
  and a question for you no longer shows its plain text, partly in English, before its choices.
- If the Group list fails to load while CCCC restores drafts, new plain-text drafts now survive a
  successful reload of the same tab. Before, they were lost.
- An agent's terminal no longer says **Connection Lost** before it has tried to connect.
- Terminal text shown for a stopped agent, or read by another agent, no longer has stray letters such
  as `B` from character-set codes.
- DeepSeek Harness is offered for quick add only once it is installed. With Node and npm alone, one
  press added an agent that could not start.

## [0.4.92]

### Added

- A dot beside a Group's name shows that an agent has sent you a message there that you have
  not seen yet, and the phone's menu button shows it too. Reading the message clears the dot
  on your other screens as well. A page left open on its own does not clear it.
- **Settings and more** on a computer now has **Open on your phone**. It opens the page where you
  link an account, turn on remote access and scan the code.

### Changed

- The Group list now also shows how many running agents report an error, for example at a
  usage limit, including in Groups you do not have open and on a phone. The note goes away
  when the agent starts working again.
- The line under a Group's name now says how many agents are online. It used to say that they
  were running, also when none of them was working.
- The Account and Web Access pages now say, before you link a CCCC account, that it lets you
  open CCCC on this computer from your phone. Once it does, Web Access also says that the
  computer has to stay on and awake.
- On a phone, the messages page offers to set up notifications even before anyone asks
  for your reply. **Not now** hides the offer in that browser.
- With other instances in CCCC Connect, **Waiting for you** no longer carries the name of the
  instance you are on. When the list is empty, it says to open the others to check theirs.

### Fixed

- **User-related** could say there were no results when agents had exchanged many messages
  since the last one to or from you. It now looks further back automatically and tells you
  when only recent messages have been checked.
- **User-related** could also say "No results" after you chose a sender who had recently
  written only to other agents. It now looks further back in the selected senders' messages.
- **All** on the task board now counts archived tasks when **Show archived** is on.
- If an agent's terminal was waiting for you while it started, for example to trust the
  folder, the hint on the messages page guessed that it needed a sign-in, and disappeared
  once you sent a message, although that message was still waiting. When the terminal
  reports what it is waiting for, as Kimi Code's does, the hint now names it and stays
  until the agent is ready.
- On the Group you have open, the number of requests waiting for your reply was hard to
  read: dark on brown, or light on amber in the dark theme.
- A Group created elsewhere, for example by an agent or from the command line, could stay
  missing from the list on a page that was already open.
- With CCCC open in two tabs of one browser, archiving or reordering Groups in one tab could be
  undone by the other.
- A terminal could keep showing an old screen as if it were live after your phone or laptop had
  slept or changed networks. It now notices within seconds and catches up. If an
  agent's or the Group's terminal is then read-only, **Take control** lets you type again.
- What agents published to Presentation while the page was in the background or offline did not
  appear until you reloaded the page.
- The New, Chet and Voice buttons could disappear for some seconds when you came back to a page
  before its connection did.
- On a computer without an administrator token, the **Web Access** page showed the default
  address and port instead of the ones you had saved.
- Inside WSL, choosing **Private network** on the **Web Access** page did not say that Windows
  also has to let other devices in. The note is back.

### Security

- Updated `serde_json`, `url`, `h2` and `webpki-root-certs` to versions with published security
  fixes. In `serde_json`, specially made data could stop the program that read it.

## [0.4.91]

### Added

- Managed Remote Access, the public address that comes with a CCCC account, can now be
  turned on in CCCC for Windows x64.
- Once Remote Access is connected, **Web Access** in a window at least 640 pixels wide shows
  how to open CCCC on your phone, with a QR code for the public address and where to find the
  token you sign in with. The Web quick start and the READMEs now cover this too.

- A new Group now lists the agent CLIs found on that computer. Press one to add and start
  it, without filling in a form, and press another, or the same one again, for a second
  agent. The full form is still there under **More options…** and **+**. If an
  agent's terminal still needs you before your first message, the empty chat says so and
  takes you there.
- Both the desktop settings menu and the phone menu now include **Help and feedback**. It
  opens a public page with links to GitHub Issues and the Telegram community. The only URL
  parameter is the page language.

### Changed

- Agents are now told to chat like a text message and deliver like a contract:
  short, direct messages, with rigor kept for code, tests, figures, permissions and
  anything you will run. Message receipts repeat the reminder.
- Agents are now asked to write the `insight` on messages to each other as one sharp line
  that points at a choice, instead of a longer higher-level comment.
- The instructions, tool descriptions and help agents receive have been edited so that
  each rule has one main place. Repeated guidance is shorter, and a few unclear points
  are now stated, such as a linked task being created even when its message is not sent.
- Claude Code and Codex agents that CCCC runs also keep a copy of CCCC's working rules
  in their standing instructions, so a long conversation is less likely to lose them when
  it is compacted. Your own instructions stay in place. Conversations that already exist
  may keep working as before until you start a new one, and so does Claude Code started
  through a Windows batch file.
- The coordination brief's form puts the goal and constraints first and folds the optional
  current focus and project background. It says "Unsaved" only after you change something.
- After you change the constraints in the coordination brief, agents that CCCC starts now
  get one line with a later message, telling them to read the current ones. Before, only
  sessions you opened yourself on this computer did. It does not wake an agent or stop work
  in progress, and Web models and sessions on other computers do not get it.
- The summary agents read when they start or resume work now lists all of the Group's
  constraints if they all fit, instead of at most six.
- In Messages, a message waiting for Claude Code confirmation or Hermes setup can now
  take you straight to the member's terminal. So can one that could not be delivered because
  the member's terminal is not ready, for example while Codex waits for you to sign in. A
  member's current error can also appear under a message another member sent them in the
  same Group.

### Fixed

- When a remote browser needs the first Admin Access Token, the Web UI now asks for the
  host's one-time code instead of showing an empty Group list.
- If an open Group page loses contact with CCCC and repeated checks fail, it now warns
  that the page is out of date. At a loopback address it also shows how to start CCCC.
- Following a revised file's path in Messages could leave the previous text on screen.
  The viewer now reads it again and checks a complete text file before downloading, so
  you can review a change on disk before taking the file.
- On a phone, the sidebar now closes when the Group you just created opens.
- In CCCC Connect, the open remote instance now has its own **Waiting for you**
  list where you can answer requests. The sidebar identifies the instance its list covers.
- When the connection drops as you send, the "could not confirm" warning and the restored
  draft now go away once your message appears in the Group. A draft you have edited stays.
- On a phone, the number of requests waiting for you now also shows while a file, the file
  list or a diff covers the screen.
- The Remote Access panel no longer squeezes its status text into a narrow column on tablets
  and small windows.
- On Linux, Chet running on Grok now stays up while CCCC is stopped for a restart or
  update that keeps agents. Its Grok process ended about ten seconds after CCCC stopped,
  which also cancelled an answer in progress. Restart Chet after updating to pick up this
  fix.
- When Chet cannot start because its Claude Code is too old, the Web now gives its version
  and the one Chet needs. A missing program no longer offers to replace the saved
  conversation. For other failures the Web no longer points to host logs, which may not
  hold the reason.
- Saving the coordination brief in the Web now writes only the fields you changed. Before,
  it sent every field back, which could undo a constraint an agent had changed while the
  form was open.
- On Windows, when Claude Code starts through a batch file, as an npm installation does,
  Chet and the voice secretary now get their instructions in a file. A batch command
  line cannot reliably carry line breaks.
- An agent's direct message that named no recipient could go to every member of a
  conversation it already had, if you had added members to that conversation and set its
  default recipient to everyone. CCCC now refuses the message.
- When an agent's first direct message is refused because it names no other conversation, or
  because `insight` is missing or invalid, CCCC no longer leaves an empty Group behind.
- When a Codex session still looks offline after you resume it, the Web now says to send
  one message there and then refresh the status.

## [0.4.90]

### Added

- In Messages, the latest message you sent to an agent can show **! Member error**
  while the agent reports an error and has yet to post again. For a reply request,
  the mark appears beside the reply count while you wait for that reply. Open the
  mark to see any available error details.

### Changed

- Before you switch an agent’s runtime, CCCC reminds you to check how far the work
  got. It won’t automatically resend messages the previous runtime received or may
  have received.
- The startup notice for terminals such as OMP now asks you to finish setup,
  including choosing a model, before using **Done, send now**.

### Fixed

- On Windows, a Codex session that you opened yourself from an npm installation
  could show as connected while every message to it was rejected before it
  reached Codex. CCCC now uses the running `codex.exe` when it can verify that
  this program owns the session. Send one prompt in each open Codex session
  after updating.
- CCCC now registers a Codex session you opened yourself before it checks whether
  the session can receive messages, so a slow check no longer keeps a registered
  session out of the list. It also ignores subagent prompts that carry the parent
  session's ID.
- On Windows, a Codex session that you opened yourself could be missing from CCCC
  because PowerShell took too long to pass its events on. CCCC now reads them
  directly. If you already enabled the Codex integration, run
  `cccc sessions enable --runtime codex` once with the new version, then trust
  the changed hook in Codex with `/hooks`. Updating CCCC alone leaves the
  existing hook command in place.
- Standalone installations can run `cccc update` before the first start. If you
  are upgrading from 0.4.88 or 0.4.89 and see a missing `cccc-web.lock` error,
  run `cccc daemon start`, then `cccc daemon stop`, then `cccc update`.
- The Feishu bridge retries temporary failures such as HTTP 503 when it asks
  Feishu for a connection address again.

## [0.4.89]

### Added

- OMP 19.8.14 or newer is an agent runtime, in its terminal or over ACP. Your own OMP
  sessions can join a Group after `cccc sessions enable --runtime omp` and a restart of
  any open OMP sessions.

### Changed

- A Group can now start even when CCCC confirms that an individual agent failed before
  its process started. On a partial start, the result and the `group.start` event list
  the affected agents and reasons in `failed_actors`. If any of these failures occur
  and CCCC records no successful starts and finds no agent already running, the call
  fails with `actors_not_started`.
- Without `--group` or `CCCC_GROUP_ID`, CLI commands in a Group's terminal use
  the Group chosen in that terminal, at first its own, instead of the shared default.
  `cccc active` and `cccc status` show the default Group for commands such as
  `cccc send`.

### Fixed

- The chat bridge guides point to `last_error` in `cccc im status` when a configured
  bridge fails to start, and examples quote `"@foreman"` and `"@all"` for PowerShell.
- Guide steps name **This instance** where the setting is, and ask for an Admin Access
  Token before opening CCCC to other devices.
- The guide says that Codex loads up to 32 KiB of project instructions by default, and
  how to load more.

## [0.4.88]

### Added

- Quoting a message in Telegram, Discord or WeCom keeps up to 100 characters of
  the quoted text with yours, when the platform sends it. The agent sees a short
  preview and can read the rest of what was kept.

### Changed

- For standalone installations, when CCCC runs with its Web, `cccc update` from the
  same installation asks it to keep managed agents and Group terminals running and to
  bring the Web back. If the first check fails, or if only the daemon runs and an
  agent or a Group terminal is running, the update does not start. `--stop-agents`
  stops them for the update.
- If CCCC recognizes a chat attachment but cannot download it, it still submits the
  text and the other files, adds a line for each missing file, and tries to say
  so in the chat.
  Mattermost still holds back the whole post.
- The error for a missing agent command says which `PATH` to check. The `cccc doctor`
  summary and the help for `cccc runtime list` say that they describe the current
  terminal.
- Longer Web errors that close by themselves can stay visible for up to a minute.
  Very long text scrolls separately from the close button.

### Fixed

- On seven chat apps, CCCC sent no explanation when it rejected a message because the
  `/send` name matched no single agent, the Group had no agent for it, or it
  addressed Chet. The bot now tries to reply.
- The Slack and Feishu bridges could stay on a dead connection, for example after
  the computer slept. They now try to reconnect when it goes silent.
- A chat bridge that reported an error while CCCC started, for example before the
  network was up, stayed stopped. CCCC now tries again up to seven times.
- On an instance without access tokens, the Web refused `cccc im` commands that change
  a bridge and `cccc space auth` actions. They now work on the same computer, as the
  same user, with the same `CCCC_HOME` and connected directly to the Web on localhost.
- The daemon now verifies the Web instance before it forwards a bridge change. A
  rejection or a missing reply no longer overwrites the bridge's saved state. When the
  Web is confirmed offline, a stop still disables automatic startup, except on
  Mattermost.
- `cccc space auth status` failed with "CCCC Web is not reachable" while the Web was
  running.
- With Claude as the voice secretary, a task that could not start after Claude's
  background service had exited could hold up all later voice tasks, even after a
  restart. CCCC now recognizes that the earlier Claude job had already stopped.

## [0.4.87]

### Changed

- If a new version exits before its Web server starts listening, the next start can
  now restore 0.4.80 to 0.4.86 on Linux and on Macs with Apple silicon, and
  0.4.85 and 0.4.86 elsewhere. Before, only 0.4.85.
- Long messages to chat apps end a part at a line break or a space where they
  can. WeCom parts hold up to 5,120 characters.
- CCCC no longer requests mass notifications in Discord and Slack when agents
  repeat group mentions. Individual mentions can still notify people.

### Fixed

- Ctrl+V in a terminal in the Web on Windows and Linux could paste twice. It
  also works now where the page may not read the clipboard.
- Ctrl+C in a terminal used to leave the selection in place after copying, so a
  second press copied again. It now clears the selection after a successful copy,
  and the next press sends an interrupt. On a Mac, Ctrl+C and Ctrl+V now
  go to the program, and Cmd+C and Cmd+V copy and paste.
- In an authorized Telegram supergroup, a reply that mentions the bot outside a
  forum topic stays in the same chat. Feishu replies outside a topic use the
  chat's existing authorization.
- Messages that mention the robot in a WeCom group did not reach CCCC.
- Weixin messages lost underscores in paths, web addresses and code.
- Agents in Slack read `<`, `>` and `&` as they were typed. Thanks to
  @xfurqan0 (#306).
- Text sent to Slack is escaped as Slack asks. The Slack guide, settings and
  replies put the bot's name before a command, and one mention is handled once.
- If CCCC skips a file for Discord, for example because it is too large, it still
  tries to send the text and other files. When it can mark the original request,
  it now asks for ❌ instead of ✅.

### Security

- In v0.4.86 and earlier, the Slack bridge could send its bot token to an external
  host when it downloaded a file shared through another app in an authorized chat.
  The bridge now skips external files and starts authenticated downloads only from
  `https://files.slack.com`. The release notes say how to replace the token.

## [0.4.86]

### Added

- When a newer release is out, administrators see it at the bottom of the
  sidebar, and as a small square on the menu key on phones. It stays after the
  notice at the top is closed. Selecting it checks again and offers the update.
  The terminal interface shows the newer version beside the current one.
- The Update page marks a program built from source. When a check there or with
  `/update` finds a stable release that is not older, it gives the command that
  installs it without overwriting that build. A release build you compiled
  yourself can also check on a schedule once you turn that on.
- If a release update ends before the new version's Web opens, the next start of
  CCCC restores the previous version and starts it, instead of refusing to start
  until you run a recovery command. If the new version had opened, the next start
  finishes the update. This release can restore 0.4.85. CCCC does this once for
  an update and only when it can tell what happened; otherwise it asks you to
  start again later or prints the recovery command as before. The
  Linux service example now restarts CCCC after a failure, so a service does this
  without someone having to restart it by hand.

### Changed

- CCCC checks for a new release shortly after it starts, unless it had an answer
  within the last hour, and about once a day after that. A check that gets no
  answer is repeated after about an hour instead of a day.
- An empty chat offers starter messages when the default recipient is the
  running foreman. With two or more agents running, you can ask one to suggest
  an improvement and another to look for counterexamples. Choosing a starter
  fills an empty draft without sending it. The getting-started guides follow
  the same path.
- When a CCCC-managed agent reports an error, such as reaching a quota limit,
  an agent waiting for its reply can now get a reminder at the next one-minute
  check after about 30 seconds. The usual delay is 15 minutes by default. The
  reminder says the error may be unrelated to the request.
- The operations guide adds a Linux service example that starts CCCC when you
  sign in, with steps to check and disable it, and points to the Windows and
  macOS startup settings.

### Fixed

- After a check in the Web or with `/update` found no newer release, the notice
  from an earlier scheduled check could remain. Both now show the same result.
- `cccc actor add`, `update` and `switch` with `--scope`, and `cccc group
  use`, could select the wrong checkout when two directories shared a Git
  remote. These commands now reject a directory that is not attached to the
  Group. They also recognize attached directories in imported Groups whose
  saved project keys differ from those computed locally.
- An agent's reply could quote the start of a message to agents who could not
  read that message themselves. A reply now carries the quote only when its
  author and every agent it reaches can read the original.
- If a recipient exited or was disabled after delivery, the sender could miss
  its reply reminder. A running sender can now receive it at the usual deadline
  even while the recipient is unavailable.
- The operations guide recommended `KillMode=mixed` for a systemd service and
  `cccc daemon stop --keep-agents` for keeping agents. Together they end the
  agents. The guide now says so and points to updating from the Web.

## [0.4.85]

### Added

- On Windows, managed agents, Chet, Group terminals and the browser windows of
  ChatGPT Web Model agents can keep running while CCCC restarts or updates, as
  on Linux. Choose **Keep agents and Group terminals
  running** when you restart or update from the Web, or run
  `cccc daemon stop --keep-agents`. The first update from 0.4.84 or earlier
  still stops them.
- On Windows, you can restart and update CCCC from the Web and the terminal
  interface. The Web returns at the same address.
- On macOS, keeping agents running across a restart now keeps Group terminals
  too.
- A workflow checks managed Claude Code and Codex agents on Windows and macOS
  with a published CCCC package and a local model stub: the first reply, then
  another in the same conversation after CCCC restarts and after an update. It
  runs when the installers or the check change, or by hand for chosen versions.

### Changed

- **Forward** can send a message to another member of the same Group, with the
  files you tick. Choose the recipients yourself: `@all` is no longer selected
  by default. The recipient sees who wrote the original text.

### Fixed

- On Windows, the first message to a managed Codex agent could remain in
  Codex's input box during a slow start. CCCC now presses End before Enter for
  managed Codex agents, and for Chet when it uses Codex.
- When Codex runs an agent, Chet or the voice secretary, it now waits for
  CCCC's tools to start. A slow start could leave the first message after
  launch or restart without a reply. If the tools fail to start, CCCC reports
  an error and leaves the agent stopped.
- On Windows, a script that reads the output of `cccc daemon start` no longer
  waits until the daemon stops.
- Opening a ChatGPT Web Model window at the moment its browser closed with the
  last window could fail with an error. CCCC now confirms that this browser has
  ended and opens the window in a new one.
- Installing and updating on Windows is faster. Windows PowerShell slowed the
  download and unpacking by drawing their progress.
- After an update from the Web or the terminal interface, if the new version
  cannot open the Web, for example because its port is in use, CCCC now prints
  the recovery command right away. Before, it did so only when agents were kept
  running.
- On Windows, managed Claude agents could lose system variables such as
  `SystemRoot` when the launching shell spelled them in uppercase. CCCC now
  recognizes those names regardless of case and respects a member's `Path`
  override when locating programs.
- On Windows, messages could stay waiting for a Grok Build agent in terminal
  mode even though Grok was ready. Grok draws its input box differently in a
  terminal it does not recognize, and CCCC now accepts both forms.
- On Windows, an agent invited to a Group terminal could add its command to a
  line you had not finished typing. CCCC now refuses the write until you submit
  or cancel that line. It cannot tell which program is in front there, so keys
  you press in a full-screen program can also hold back the agent until you
  press Enter or Ctrl+C.
- After `cccc daemon stop --keep-agents`, a failed start could stop the agents
  and Chet it had reattached. If startup fails before the Web starts listening,
  for example because its port is in use, CCCC now leaves them running for the
  next start.
- With systemd's default stop behavior, restarting CCCC with a managed Claude
  agent could hit the service timeout and block the next startup. CCCC can now
  confirm that the agent has ended even if Claude Code's background service
  stopped at the same time.
- If Claude Code's background service returns during a stop, CCCC can repeat
  the stop request for the same agent. Previously the service could restart it.
- The operations and Docker guides explain how to recover when CCCC refuses to
  start with `has unconfirmed old work`, and how to set up a systemd service.
- Replying to a message that quotes another one now shows the answered
  message's own text above the composer instead of the text it quoted.
- Replying to a long message no longer fails when the quoted excerpt would end
  in the middle of an emoji.
- Updating with a command closes the Web and does not start it again. The
  installers and the Web's Update page now say how to bring it back.
- After an update, the Windows installer now tries to restart a daemon that was
  running before it cleans up the old files. If the cleanup fails, it names the
  backup folder to delete. A failed rollback no longer starts the new version
  that did not pass its check.

## [0.4.84]

### Changed

- When a task card quotes a checklist item, opening that card brings the
  quoted item into view and marks its row. Other matches open the task
  at the top as usual.
- When you open a done or archived task with an outcome, the outcome
  appears just below the status.
- The Docker guide and Compose file keep agent CLI sign-ins, settings and
  conversations in a `cccc-home` volume, so replacing the container no longer
  discards them. Before you replace a container that ran without this volume,
  copy its home directory into the volume as the guide shows; signing in again
  does not restore its conversations.
- Docker Compose now requires `WORKSPACE_PATH`. Leaving it out used to give
  agents the `docker` directory, including `docker/.env`, as their workspace.
- Linux CI pins Claude Code 2.1.354 for empty-session and managed turn checks.

### Fixed

- If a teammate changes the task you have open while you search for
  something else, its card and editor now show the change. Text you have
  not saved is kept.
- Claude agents again use the Claude token, gateway address and model names
  set in the environment CCCC is started from, for example with
  `docker run -e ANTHROPIC_AUTH_TOKEN`. Since 0.4.38 they had not received
  them and could report **Not logged in**. Chet and Voice Secretary on Claude
  use them too. An agent's own environment variables, its Profile and Claude
  settings files still come first: if one of them sets a credential or an
  address, none of these variables are passed on. If you are signed in to a
  Claude subscription and that environment also sets a Claude token, or an
  `ANTHROPIC_API_KEY` you have approved in Claude Code, agents can now use
  that instead of the subscription, and usage can be billed elsewhere.
  When an agent resumes a conversation, earlier messages can go to that
  gateway or account too.
- Error messages from Claude no longer repeat the session's credentials in an
  agent's status, live output or Chet's history when a gateway quotes them.
- The Docker guide no longer says that CCCC translates `OPENAI_BASE_URL` into
  Codex's `openai_base_url` setting, and shows how to sign in to Codex with an
  API key.

## [0.4.83]

### Added

- Task search now also matches checklist item text, including completed
  items, both on the task board and for agents listing tasks with a
  query. A task is listed once however many of its items match. When
  only the checklist matches, the card quotes the first matching item.
- The task editor can hide completed checklist items. **Hide completed**
  appears when a checklist has both completed and open items. Every task
  opens with all of its items shown, and saving keeps the whole
  checklist.

### Changed

- While a Web Model agent is **Waiting to connect** with its browser
  session open, the status line can show the last page check and its
  time, for example **ChatGPT input not ready**. Choose **Check page** to
  check again.
- If a Claude Code agent's terminal closes before CCCC can confirm
  delivery to it, its status now says **Startup not finished** instead of
  **Confirmation closed**. A closed terminal does not say why it closed.
- When you select a new handoff recipient, the task editor explains that
  they can edit the task after you save. Handing off doesn't
  automatically send a message or change the assignee.
- The `query` description for `cccc_task` now lists the searchable
  fields, including checklist text, and says that a nonblank search
  includes done tasks by default.

### Fixed

- When the task you have open on the task board stops matching the
  search, assignee filter or **Waiting user** filter, it now leaves the
  list when you close the editor. Previously it stayed until you searched
  again, and with more than one page **Show N more** could offer 0 more
  and the next page could land behind the open task.

## [0.4.82]

### Changed

- After an update or restart to a different version, the result now
  explains how to reopen any Group terminals it kept running. A terminal
  left open still runs under the program it started with.
- `cccc update --help` now says that installing an update stops the agents
  of a running daemon, while checking for updates leaves them running, and
  lists the three commands that keep agents running on Linux or native arm64
  macOS.
- `cccc space ingest` help now says only the work lane accepts content.
  Following the old help to ingest into the memory lane always failed. The help
  for retrying and canceling jobs says the job ID selects the job. Retry help
  also explains that legacy memory jobs cannot be retried.
- When `cccc setup --runtime codex` or `cccc setup --runtime antigravity` needs
  to run a missing CLI, it now names that CLI in the error.
- Log and debug snapshot commands that need developer mode now say where to
  turn it on.
- When `tracked_send` creates a task, the receipt now includes only that task
  and omits the Group snapshot, even if the linked message fails. In large
  Groups, the snapshot could make the receipt too large for a client to read
  even after the task and message were saved. Scripts that searched
  `context_result.context.tasks` should read `context_result.task` directly
  and use `task_list` for other tasks.

### Fixed

- **View conversation** on a task now finds replies to task messages
  throughout the Group's visible history. After reopening the Web UI,
  you could previously miss a later file revision if its reply did not
  repeat the task ID and had scrolled out of the loaded chat.
- Web Model now recognizes ChatGPT's newer message box (#302). With that
  layout, a new connection stayed in **Waiting to connect** and messages
  to a connected Web Model could stay queued. CCCC types only when
  exactly one usable box qualifies, never into a disabled or read-only
  box, and still waits for a running response or for unsent drafts and
  attachments in recognized message boxes.
- When attached projects overlap, messages now use the innermost matching
  project. A running agent's own launch directory still takes precedence. This
  keeps a file link meant for a nested project from opening the same name in
  its parent. Existing messages are unchanged.
- `cccc send --path` now accepts files and subdirectories inside an attached
  project even outside Git. A cross-group message on this machine that names a
  path attached to the destination Group no longer fails with an unknown-actor
  error after the source Group has recorded it.
- If you reuse the key of your earlier non-Connect message in the same
  Group to reply to a different message, CCCC now reports
  `idempotency_conflict`. Previously it could return the earlier message
  as if the new reply had been sent. The check also covers keys used for
  plain sends and runs before CCCC keeps any uploaded attachments. Keep
  the key for retries of the same reply and use a new key for each new
  reply.

## [0.4.81]

### Fixed

- When an IM bridge catches up on missed events, it now retains the latest 8,192
  distinct event IDs, including filtered events. Reaching that limit no longer
  clears the recent IDs needed to suppress duplicate sends.
- When reading an OSC sequence such as a window title, CCCC no longer mistakes a
  UTF-8 continuation byte for the end of the sequence. This could happen with
  characters such as 东.
- When CCCC tracks terminal modes for a session, a control string now also ends
  at the 8-bit ST byte (outside a multi-byte character), CAN or SUB, and an ESC
  that does not form ST starts a new sequence. For example, a screen switch
  starting with ESC [ after an unterminated title is no longer taken as part of
  that title.
- At a Group terminal's own shell prompt, CCCC now detects unfinished input when
  text and editing keys, or a history arrow and a cursor key, arrive in one
  frame. It also recognizes the Readline history shortcuts `Alt+.`, `Alt+_` and
  `Alt+<`, and the completion shortcuts `Alt+/`, `Alt+*` and `Alt+{`. On
  systems where CCCC can detect the shell prompt, this keeps an invited agent
  from typing into those drafts. A completion shortcut that inserts nothing can
  still block the agent until you clear the line with Ctrl+C. Windows still
  lacks this detection.
- CCCC now preserves the domain scope of newly saved NotebookLM sign-in cookies.
  For example, a new cookie with `Domain=.google.com` used to be stored for
  `google.com` alone, so requests to `notebook.google.com` missed it. Updates and
  deletions now distinguish host-only and domain cookies even when their names,
  domains and paths otherwise match. Upgrading does not convert existing records.
- When a command for `cccc_shell` or `cccc_exec_command` is given as a list, an
  item that is not a string now makes the call fail. Previously, CCCC silently
  dropped those items and could run a different command. A blank program name
  is now reported as missing in both the list and the string form.
- Twelve Group Space examples in the CLI reference and the operations guide now
  specify `--lane work`. The CLI requires a lane.

## [0.4.80]

### Changed

- DeepSeek members run on the official Harness developer preview `0.3.0-rc.4`.
  Harness no longer rejects a Bash call solely because the model omitted the
  `description` field. Run `cccc setup --runtime deepseek` again before starting
  or restarting a DeepSeek member. The agent editor no longer describes setup as a
  first-start step.
- When checking progress, the collaboration instructions now also ask agents what
  the user was promised but cannot use yet. When choosing a direction, agents are
  asked to also consider a new capability or a way to remove recurring work, to
  count costs from one cause together and to say what would give way. When a plan
  fails, they are asked to tell a bad method or assumption from a need that no
  longer holds and, if the goal is still worth pursuing, to name who will test what
  next and within what limit. When a Group has more than one enabled agent, the
  foreman is also asked to redirect lower-value effort to the next authorized test
  when upkeep crowds out the main goal, without dropping commitments.
- When the private Web server can confirm that the current Web Model connector
  list is empty, it skips the Grok and Dots delivery checks for that round.
  This avoids queuing other Groups behind idle checks.
- Reporting ordinary messages from one Group as viewed no longer takes an
  exclusive permit across all Groups. Other Groups can keep sending while
  that report reads history. Notification updates still share a file lock.

### Fixed

- A failed retry-key lookup could write the same message twice. Ordinary
  sends, Mail, replies, file sends, upload checks, tracked sends and cross-group
  sends now stop at that step with `idempotency_unavailable`. An existing task or
  source message is kept. Use the same key and identical parameters if you
  retry. When a cross-group cancellation cannot verify the destination copy,
  it now reports propagation as `failed`. Cancelling again retries propagation.
  A cross-group reply reports `io_error` if its delivery link cannot be read.
- When a retry matches a cross-group `request_reply` cancelled at its source,
  the missing copy stays unsent. The retry and its upload check fail with
  `reply_request_closed`. Avoid leading or trailing spaces in retry keys.
  They can still prevent a match.
- A WeCom attachment download now stops once it passes 50 MiB. When the server
  did not state a length, it used to read the whole response before checking.
  When an attachment has no name of its own, the name taken from the download no
  longer keeps surrounding quotes, and a non-empty `filename*` takes precedence
  over `filename`.
- Bearer tokens are now accepted whatever the case of the scheme name, and a
  token is found in any of several `Cookie` headers.

### Security

- A request that carries a proxy forwarding header (`Forwarded`, any
  `X-Forwarded-*` header, `X-Real-IP` or `CF-Connecting-IP`) no longer gets
  passwordless local access, whatever the header says. Before, a reverse proxy
  on the same computer that passed on a loopback `Host` and did not report the
  browser's address could let a remote visitor in as the local administrator,
  even when an Admin Access Token existed. Opening CCCC directly on this
  computer is unchanged. If you open CCCC through a reverse proxy on this
  computer, sign in with an Access Token. A proxy or tunnel on this computer
  that sends none of these headers may still look like a local browser; the
  reverse proxy example in the Web UI guide now also sends `X-Real-IP` and
  `X-Forwarded-For`.
- Saving a file in the Files panel could create or overwrite files in Git
  metadata (`.git`), including through a symbolic link. Creating, moving,
  deleting and uploading entries there were already refused. Saving there is now
  refused too.
- A presentation HTML file opened in its own tab now has the same sandbox as the
  preview inside the Web UI. An HTML page runs in a separate origin instead of
  the Web UI's, and other inline files such as SVG images cannot run scripts.
  PDFs get the policy already used for other PDF previews. An audio or video
  file opened this way may not play in the browser's own player; download it
  instead.

## [0.4.79]

### Changed

- Before choosing or expanding a plan, the collaboration instructions now ask
  agents to compare it with the simplest way to deliver the full outcome and
  with keeping things as they are. They also ask agents to weigh frequency,
  impact, side effects, upkeep and the cost of delaying this or more important work.
- The collaboration instructions now ask agents to close a task once its result is
  ready to use or act on, stating the result and any material limits, and to keep
  verified facts apart from inferences in reports. When a Group has more than one
  enabled agent, they also ask each agent reviewing a teammate's work to name the
  strongest risk or alternative it sees, or to say it found none, and ask the foreman
  to seek another view before sharing its own when that view could change a
  consequential decision.
- The `refs` parameter of the message tools now shows how to link a task. The
  `cccc_capability_use` tool now says that a `tool_name` without `tool_arguments`
  still calls that tool, and that you omit `tool_name` to only enable a capability.
- CI's live Kilo checks run against Kilo 7.10.0.
- CI's live Claude Code checks run against Claude Code 2.1.353.
- On a phone, the Voice Secretary's capture mode menu now shows a one-line
  description of each mode, as the desktop menu does.
- DeepSeek agents now receive Group messages the same way as agents in ACP mode, such as
  Kimi Code or Copilot. A message counts as delivered once the agent shows it has taken
  the message, for example by writing a reply or calling a tool, rather than when the
  whole turn succeeds. A turn that fails after that is not run again. Before, CCCC ran
  the whole message up to three more times, which could repeat what the agent had
  already done, such as sending a message, editing a file or running a command. The
  agent's output shows the failure; check what it did and send the message again if
  needed. Permission requests from DeepSeek Harness are still rejected.
- DeepSeek Harness reports a model step only when the step is complete. CCCC now cancels
  a DeepSeek turn after 60 minutes without reported progress, instead of 5 minutes,
  records the result and does not run it again. Before, if one step went 5 minutes
  without reporting progress, CCCC could cancel the turn and run it again from the
  start, even while the model was still generating.
- After a missing or rejected API key or a context-window overflow, a DeepSeek agent
  stays stopped until it is started or restarted individually, and messages sent to it
  meanwhile wait. Starting the whole Group and scheduled starts or restarts now skip it
  too, so a key that is still wrong does not use up waiting messages unattended. When
  you start the agent, it receives the waiting messages in order; the message that
  failed is not sent again. Before, starting the agent or the whole Group sent the
  failed message again.
- For ordinary messages and reply requests between agents in the same Group, an agent
  that sends a message to a DeepSeek agent no longer gets “Delivery to … failed” when
  the DeepSeek agent took the message and its turn failed later. It gets “Delivery to …
  was uncertain” when CCCC cannot confirm whether the DeepSeek agent took the message.
  If reply reminders are on and no reply has arrived, the reminder can now come earlier:
  it counts from when the DeepSeek agent takes the message, not from when its turn
  succeeds.
- A DeepSeek agent's own status and turn tools now behave as they do for Pi and other
  managed agents: setting its status, or waiting for or completing a turn, is refused
  with `provider_managed_headless`, and reading its status returns what CCCC observes.
- After updating, CCCC does not automatically resend messages whose records show a
  failed DeepSeek turn. To try again, choose **Retry** in the recipient list when
  available, or send a new message. Messages held back only because CCCC stopped or
  could not start the agent stay queued. If you keep DeepSeek agents running through the
  update (**Keep agents running**), restart them: until then they keep the earlier
  delivery, including the problem with one message sent to several DeepSeek agents
  described under Fixed. If such an agent reports a failed turn, CCCC closes the
  delivery without running the turn again, and the sending agent may receive a delivery
  failure notice.

### Fixed

- CCCC could type messages into a managed Codex agent's sign-in menu and mark them as
  written to the terminal. When opening a terminal, CCCC now waits up to half a second
  for Codex to confirm a recognized account or that no sign-in is required. Without
  that confirmation, CCCC holds automatic input. You can still type in the terminal.
  An otherwise idle agent shows as waiting. CCCC retries queued messages when Codex
  signals that the conversation is ready. If that signal never arrives, choose
  **Done, send now** once the conversation is open.
- When an agent in ACP mode, such as Antigravity, or a Pi or Hermes agent was busy
  with a CCCC turn, repeated delivery attempts could add failure records every few
  seconds. Once the whole batch is confirmed as not submitted, CCCC now waits while
  the same turn remains busy. A new message joining the batch can trigger another
  attempt for each waiting message.
- Starting or restarting an agent, or starting a whole Group, could fail with "owner
  operation outcome is unknown" after the agent had started. This happened when
  CCCC's periodic maintenance handled the start while CCCC was still waiting for its
  result. CCCC now lets the caller read the result before maintenance can reclaim it.
- After a message resumed a paused Group, the Web kept showing it as paused, with only
  **Resume running** and **Stop Group** in its menu, until the page was reloaded. When
  all agents in an active Group finished their work, the Web could show
  **Idle · N online** and offer **Resume running** first. Choosing it recorded a resume,
  which restarts the timing of reminders about unanswered requests and unread Mail.
  Starting a new session for an agent in a stopped Group could leave the Web showing
  **Idle** as well. The Web now shows the state the Group records, so **Idle** appears
  only for a Group set to idle. It reads the Group again when a message or delivery
  arrives for a Group it shows as paused, idle, stopped or offline, after an agent
  starts a new session, and when it falls behind the event stream.
- In an open, active Group, a direct message from you or sent on your behalf by Chet
  could enable an agent again while the Web still showed it as disabled, for example
  offering **Enable CCCC access** for a Web Model agent, until the page was reloaded.
  The Web now reads the Group's agents again when such a message names an agent it shows
  as disabled.
- A message sent to several ChatGPT browser agents in one Group showed a single agent's
  browser result without naming that agent. When one agent's delivery could not be
  verified and another agent's result arrived later, the first agent's status and its
  **Check and resume** button disappeared from the row. The row now names the agent
  whose result it shows and lists unverified deliveries together. The plain
  **Delivered to Web Model** label stays unnamed when all the ChatGPT recipients have
  accepted the message. A private Web administrator gets **Check and resume** for each
  unverified agent whose current browser batch CCCC can match to this message. Messages
  to one ChatGPT agent, Mail, and messages exchanged with other Groups or connected
  instances look as before.
- When one message went to two DeepSeek agents in a Group and one agent finished it
  before the other began, CCCC could mark the message as delivered to the second agent
  without ever sending it there. When both answered at once, each agent's terminal view
  in the Web showed both answers, and the agent that finished second kept showing as
  working. CCCC now keeps each agent's turn, answer and status apart. It does not
  automatically resend messages it previously marked as delivered in error. If an agent
  missed one, send it a new message.
- DeepSeek agents did not receive CCCC's collaboration instructions or the Group's own
  instructions. The first message after each start now carries them, as for agents in
  ACP mode, and later messages no longer repeat the line about send modes.
- When DeepSeek continued on its own after a command it had moved to the background
  finished, its reply appeared only when the next message arrived, as part of that
  message's turn. When no message is in progress, the reply now appears in the agent's
  output on its own.
- A managed OpenCode agent stopped when a subagent it had started returned its result
  after the agent had already finished its answer. CCCC now follows the agent while
  OpenCode works on the returned result, without counting that result as a new user
  message, and the agent returns to idle and takes the next message.
- A managed OpenCode agent started with `--auto`, which its default launch command
  includes, stopped at OpenCode's permission prompts, such as reading a `.env` file or
  an operation set to `ask`, until someone answered in its terminal. CCCC now gives each
  such request a one-time approval for that session and the subagents CCCC can trace
  back to it, also while the terminal is closed. Chet on OpenCode gets the same when its
  command includes `--auto`, which its default command does not. Operations set to
  `deny` stay blocked, other chats opened in the terminal and the global Voice Secretary
  get no answer from CCCC, and no lasting approval rule is written. To keep OpenCode's
  own prompts, remove `--auto` and restart the agent or Chet; changing only this switch
  keeps the same conversation.
- A NotebookLM file import could be recorded as successful when NotebookLM answered the
  final upload step with HTTP success but rejected the file or did not confirm that the
  upload had finished. Such an import now stays open for you to check in NotebookLM, as
  other uncertain imports do. When NotebookLM rejects a Data Table creation request with
  an invalid argument error, CCCC now suggests requesting CSV text in a space query,
  because NotebookLM Studio no longer creates new Data Tables.
- When WeChat returned HTTP 200 with a nonzero `ret` code, the bridge treated an
  outgoing Group message as sent. CCCC now records the rejection code in the Group's IM
  bridge log. For message and attachment failures, the bridge omits the server's
  response text from its error reports. With weixin-agent 0.3.0, an unrecognized
  message item no longer prevents the bridge from reading the other messages received
  with it. Unsupported content is skipped.
- When DingTalk's one-to-one send API listed the recipient as invalid, rate-limited or
  filtered, CCCC could still count the text or attachment as sent. CCCC now treats the
  send as failed and uses the failed reaction for a matching message in progress. CCCC
  uses this API for attachments and for text it cannot send through the chat's reply
  link.
- With Pi as Chet, when Pi expanded a prompt template or skill command, CCCC
  disconnected Chet's Pi session and the answer stayed unconfirmed. CCCC now
  keeps waiting for the answer when Pi confirms that the prompt started and the
  first user message begins and ends with the same expanded text. This applies
  to input that reaches Pi with a leading slash, such as a follow-up with no
  Group selected.
- When an agent asked the user a question with the wrong fields, the error told it to
  set `message_mode`, which MCP tools reject. The error now gives `mode` for MCP and
  `message_mode` for daemon IPC.
- The notice that a member had not replied suggested `cccc_terminal`, which may be
  missing from the member's tool list. The notice now gives the `cccc_capability_use`
  call with that member's ID filled in.
- Capability search did not look at the tools inside a capability, although its
  description says you can search by tool name. A search for `cccc_terminal` now
  finds the diagnostics pack by its tool name.
- The Voice Secretary's instructions for refining a prompt showed the draft call
  without the task ID that every call needs, and a call copied from that example was
  rejected as an expired task. The example now includes the task ID.
- ChatGPT browser agents were told to default to `cccc_code_exec` for non-trivial work
  even when it could not run, such as on a CCCC host without Node.js. They are now
  told to use the direct tools when `cccc_code_exec` is unavailable.
- When the daemon was not running, CLI commands suggested `cccc daemon start`, which
  does not start the Web UI. They now suggest `cccc` to start the daemon and Web UI,
  or `cccc daemon start` for the daemon only.
- Short two-column Markdown tables in messages can now fit on a phone without
  scrolling sideways, even with larger text. Wider tables still scroll.
- On a phone, the recipient status window took up most of the screen even for one
  recipient. It now opens centered and only as tall as its content, and a long list
  scrolls inside it.
- An empty Voice Secretary document now leaves less space above the recording button,
  so the button is visible without scrolling on common phone sizes.
- On a phone, the Japanese hint in message search was cut off before the words saying
  that search ignores case. The hint is now shorter.
- On a 390 px phone at the default text size, Group names such as `Storefront` were cut
  off when the Group header also showed the realtime voice key. In that case the
  **Presentation** key now moves into the ⋮ menu on screens narrower than 440 px instead
  of 360 px, which gives the name about 44 px more. A dot on the menu button still shows
  when Presentation has new content.
- In the @ menu, the entries for all agents, the foreman and peers showed a second @
  beside the menu's own @ mark. They now read like agent names, for example `@ all`.
  The text inserted into the message is unchanged.
- The agent list in the Transcript settings showed agents by ID. It now shows them by
  name, as the rest of the Web UI does, adds the ID when two agents share a title, and
  wraps long names in the open list so the ID stays visible.
- A Group's Skills tab in Project Context showed a box with the internal source name
  `agent_self_proposed`. The summary now shows only the Group's skill count.

### Security

- The recommended Excel MCP Server now installs version 2.5.5 instead of 2.3.0. It includes
  fixes for five moderate-severity issues affecting 2.3.0. In a check on a simple workbook,
  2.5.5 also saved the formula results in the file, where 2.3.0 saved none; the notes agents
  read for this entry now describe both versions. An existing installation keeps its version
  until you choose **Update everywhere** in the Capability Center, or **Check and update**
  when its version is not recorded.

## [0.4.78]

### Added

- When CCCC has stopped a DeepSeek member after a missing credential, an authentication
  failure or a context-window error, the Web's Runtime Dock and member page say that it
  will not start automatically and ask you to check its settings before starting it
  manually. With `include_manual_start: true`, `actor_list` can return
  `runtime_manual_start_required: true` for an eligible stopped member. The exhibit view
  and MCP do not request it.
- When such a member keeps a local restart from keeping agents running, the refusal says
  to check its settings and start it manually (`member_manual_start_required`) instead of
  asking to wait for its state to settle.

### Changed

- Appending to a Group's ledger no longer waits for its history index rebuild to finish (#280).
- Linux CI checks empty-session recovery with Codex 0.179.0 and Claude Code 2.1.352.
- The runtime guide describes Antigravity CLI 1.6.0's Shared Server setting and when to
  add `--no-server`.

### Fixed

- A managed member whose terminal closed before its provider exited could get two stop
  records for one exit. CCCC now records only the provider's exit.
- Background maintenance no longer looks up an already recorded member exit in the
  Group's history on every pass.
- With Codex 0.179.0, CCCC's own live search default no longer causes a deprecation
  warning in the Codex terminals it starts: CCCC passes it only to the Codex app server.
- Message and task receipts for native sessions and Web Model members could carry the
  member's unread Mail count after the caller's session binding had changed, such as
  after the member was replaced, a ChatGPT Web Model conversation was paired again, or a
  ChatGPT Dots or Grok Bot turn ended. CCCC now omits the unread Mail hint if it cannot
  confirm the original session binding when preparing a message or task receipt, and
  does not retry the completed action.

## [0.4.77]

### Changed

- With automatic resume enabled and a usable saved conversation, starting or restarting
  a managed member now reopens that conversation on the same runtime, even after its
  launch settings change. Choose **New session** to start over.
  A model change (and Codex reasoning effort or Pi thinking level) is applied to the
  same conversation and checked before any message is delivered, for Codex, Claude
  Code, OpenCode, Pi, Hermes and the ACP modes of Kimi, Copilot and Grok. If the
  workspace, account or session storage, a recognised provider or endpoint, or a
  setting CCCC cannot check has changed, CCCC refuses the start, says which change it
  was, and keeps the conversation and the waiting messages. Each runtime keeps its own
  conversation for a member, so switching back returns to it.
- A saved Pi or ACP conversation that fails to load now shows **Resume failed** and
  keeps its messages; Start or Restart retries it.

### Fixed

- Changing only `baseURL` in an OpenCode or Kilo member's `OPENCODE_CONFIG_CONTENT` or
  `KILO_CONFIG_CONTENT` resumed its conversation and sent it to the new service. CCCC
  now records these addresses at the member's first start after upgrading and refuses
  a later change to them.
- With the message list focused, pressing Shift or Control alone while CCCC is still
  making the first scroll to a notification's target no longer cancels that scroll.
- A managed Kilo member could answer Group messages with another model or mode than
  its launch command named, because Kilo's terminal makes its own choice. CCCC now
  refuses `--model`, `-m` and `--agent` in that command, before stopping the member:
  choose the model with `/models` and the mode with Tab in the Kilo terminal. If a
  Group start finds such a command, it names the member to fix before starting anyone.
- A managed Claude member launched with `-m` ran on Claude's default model. CCCC now
  refuses `-m` for Claude members and asks for `--model`; a restart or an immediate
  switch to Claude is refused before the member stops. When this blocks an automatic
  wake, the message waits until the command is fixed and the member starts.
- When a managed Claude member's background job record is missing but its transcript
  remains, CCCC restores the same conversation with the member's launch settings and
  CCCC tools. If CCCC cannot verify the job's settings path, tool binding or explicitly
  selected model, it pauses the member and keeps its messages.
- `CCCC_RUNTIME_RESUME=0` also applies to members launched through the session owner,
  and a paused Claude resume there now reports why it stopped.
- A Group start no longer fails, or stops the members it has just started, because
  one member's automatic resume is paused. That member stays paused and the others
  start.
- When Auggie 1.3.0 refuses a new ACP session because it needs a sign-in, CCCC pauses
  that member and continues starting the rest of the Group. Messages wait, and the
  member's status shows `auggie auth login`. Chet and Voice Secretary give the same step.
- Running `cccc setup --runtime deepseek` before CCCC has ever started no longer stops
  CCCC from starting with "refusing non-empty directory that is not a CCCC home". Setup
  now prepares the CCCC home before installing, as starting CCCC does. A directory that
  such a setup left behind in an earlier version is still not taken over automatically.

### Changed

- DeepSeek members run on the official Harness developer preview `0.3.0-rc.3`. It needs
  Node 24.22.3 or a later 24.x release, or Node 26.13.1 or later; Node 25 is not
  supported. Run `cccc setup --runtime deepseek` again before starting or restarting a
  DeepSeek member; the first installation downloads about 370 MB.
- Default-mode Hermes members and Chet on Hermes are checked with Hermes Agent 1.0.6.
- CI's live checks run against Codex 0.178.0, Claude Code 2.1.351 and
  Kilo 7.9.0.

## [0.4.76]

### Fixed

- A plain click in the message list before CCCC first scrolls to a
  notification's target no longer cancels the jump.
- The Web app avoids a full style recalculation when temporary elements
  change which element comes last on the page.
- Settings reopens at the scope and tab last used in this browser. A
  selected group no longer forces its own settings, and global settings no
  longer show the locked notice before access is known.
- Antigravity terminal members hold the first automatic message through a
  folder trust prompt on every start, not only before initial setup (#258).
- Terminal output that arrives in many tiny pieces is stored in chunks of
  up to 4 KiB instead of one allocation per piece (#275).
- Before submitting a delivery to a terminal member, CCCC checks that the
  member's session is still the one the delivery was prepared for (#273).

### Changed

- Member guidance states how to send a reviewed draft file, names the
  group in a local native session's unread Mail hint and says what a
  `cccc_capability_import` dry run can still do.
- CI's live checks run against Codex 0.178.0, Claude Code 2.1.348 and
  Kilo 7.9.0.
- The daemon diagnostics log records requests and maintenance tasks that
  take 1 second or more, with the time spent waiting for the dispatch
  permit, waiting for a worker thread and handling (#274).

## [0.4.75]

### Fixed

- A member looking up a request by ID no longer sees a reply requirement
  after answering it. A cancelled request also loses that marker when
  delivered. Other recipients who still owe a reply keep their reminder.
- Recovery checks the saved task against open tasks. Updating background
  notes, a memo or a commitment no longer makes an old work plan look
  current. Writing work details leaves the background timestamp alone.
- Web chat task labels reflect cleared handoffs, remaining dependencies
  and waits for another member when current task data is available.
- Reading Chet history during its first write no longer reports false
  corruption that could pause voice notifications for the rest of a call.

### Changed

- Completing a task through MCP can show its open parent and a sample
  of the member's other active tasks. The receipt grants no new authority.
- Shared guidance asks members to reconsider the user's goal as facts
  change. After a regular message or reply to the user alone in the same
  group, the MCP receipt reminds the sender to check for outstanding work.

## [0.4.74]

### Fixed

- The MCP task tool rejects a status move that includes task edits. Previously
  it could report success and lose those edits. Use `update` with `status` to
  save both together.
- A newly accepted `tracked_send` returns the recipient warnings from the
  underlying send. Replaying an accepted message does not repeat the warnings.
- A cross-Group reply rejected after a recipient ID was registered again
  explains how to contact the current member in a new message.

### Changed

- Direct local `send_cross_group` requests lock the participating Groups in
  a consistent order so unrelated Group writes can proceed.
- Message status lookups retain outcomes for the requested messages.
  Cancellation checks reuse the ledger index without copying all events.
- New MCP servers do less work on the first unread Mail count. Recovery,
  coordination and default task lists transfer less data on long boards.
  Member listings reuse the roster already read for the request.

## [0.4.73]

### Added

- On a task read by ID, `include_parent` returns the direct parent in the
  same snapshot through MCP and the daemon.

### Changed

- A `send_cross_group` request can use the sending Group's own record of a
  previous send to the same destination as `reply_to`. If the delivered copy
  is missing, the request fails with `reply_target_unavailable` before writing.
  Reusing a `client_id` for a different parent or after a Connect send
  returns `idempotency_conflict`.
- In Web, a reply between Groups on this instance keeps the original
  destination and recipients. Canceling the reply keeps the text and files.
  A new reply to a named member is rejected if the member was removed and
  the ID was registered again.
- Sending from earlier in a conversation leaves the unread count in place
  until the view reaches the latest messages.

### Fixed

- Cross-Group replies link to the original in each Group, including when
  replying from a sent copy. Manual forwards no longer displace the
  delivered copy for retries or withdrawals. A request kept in the sending
  Group no longer appears as a question for the sender.
- Delivery failures, recipient status and Mail read marks can appear without
  a refresh when the sending page receives the response before the live
  message. Hiding agent Runtimes keeps the recipient information available.
- A notification can use the Group list already loading and offers a retry
  if the lookup fails. A late lookup no longer supersedes a newer click.
- When message search fails to load during an answer, the conversation
  stays open. Unsubmitted answers block automatic reloads during update
  recovery while the tab stays open.

## [0.4.72]

### Changed

- Long conversations open near the newest messages when there is no saved position,
  unread marker, filter or specific message to show. Following a message link starts
  the live list near the target to avoid flashing old messages or an empty view.
- Recovery gives priority to the returning member's active work and unfinished steps.
  Within each category, work without a recorded wait or an open prerequisite comes
  first. Handoffs waiting on the recipient can move up once their prerequisites are
  complete. Task ownership, permissions and board order stay the same.
- Members receive a reminder to continue other authorized, independent work while a
  step waits.
- Recovery reads a compact summary of all tasks, reducing the data transferred
  between the daemon and the MCP server.

### Fixed

- Full messages delivered to agents show task IDs alongside titles and mark
  IDs from the source Group on incoming copies. They list the first four
  visible references, plus the last visible task reference with an ID if it
  falls outside those four.
- Notification clicks no longer switch Groups underneath an open Group or
  agent editor or Settings, which could lose a draft or save it to another
  Group. Close the dialogs within about a minute to follow the last click,
  or choose **Cancel jump**. Connect asks before leaving a remote editor.
  A forced Group change closes the previous Group and agent editors.
- CCCC sends a notification's destination to an open page before asking the browser
  to bring it forward. When there is no existing link or message window to preserve,
  the page can keep the target through a reload while it loads the message or waits
  in the background. Finding the message in a background list no longer ends the
  jump. Cancelling the jump or failing to find the message on the original page
  removes the temporary link. A jump can still be lost if the browser replaces
  the page before it receives the click. A reload already in progress can also
  take you back to the previous Group.
  An intermittent failure to switch Groups in Windows Edge remains under investigation.
- Chet preserves message order within each Group during startup, catch-up and recovery
  from interrupted delivery. Other Groups can continue independently.
- Interactive ACP permission requests with multiple one-time options of the same
  kind include `choices` in provider order. Clients send `action="interaction"`
  with the request ID and a zero-based `response.choice_index`. A yes/no reply,
  an out-of-range index or an ambiguous option ID leaves the question open.
- When a live ACP tool call completes or fails and its ID uniquely identifies a
  pending permission in the current turn, the host returns `cancelled` for that
  request and removes its card. Other requests remain available.
- Reading progress and reading or editing member instructions use exact member
  IDs. A missing entry stays absent even if another ID differs only in case.
  Routine progress reads skip task files, so a damaged task file no longer blocks
  them. Task reads, recovery and shared context writes still report that error.
- Structured guidance edits that would start a new section keep the draft and
  show where to fix the heading. `actor_notes_set` returns `invalid_args` without
  writing when a line starts with `##` followed by whitespace, including in code
  fences. Raw Markdown remains editable.
- Task and progress requests keep the calling session's identity through daemon
  execution. A request from a replaced native membership or a stopped Web Model
  member can be rejected even if the caller was active when it sent the request.

## [0.4.71]

### Added

- A shell terminal for each Group, for the instance's administrators. **Open terminal** in the
  Runtime Dock's terminal tile starts the account's login shell, or PowerShell on Windows, in the
  Group's workspace; exhibit pages, Group access tokens and Connect frames are refused. The shell
  keeps running when the view or page closes and ends when it exits, when you close it after a
  confirmation, when the Group is deleted or reset, or when CCCC stops; there is no idle timeout.
  A second window watches read-only until it takes control. On a touch screen the terminal adds a
  key row, **Select text** (up to 1,000 recent rows as plain text, with **Copy all**) and a paste
  box where the browser does not let the page read the clipboard. **Bring to terminal** on a
  supported single-line command in a reply places it in a bar under the terminal; pasting it sends
  no Enter.
- On a Linux host the session owner also holds Group shells. The restart
  choice that keeps agents running is named **Keep agents and Group terminals running** and keeps
  Group terminals too: reopening one reconnects to the same shell within the retained output
  limit, while invitations, approved locks and earlier attachments end. The stop receipt version 2
  lists stopped, kept and unconfirmed Group terminals beside the agents; a receipt without Group
  terminals is still written as version 1. Group terminals on macOS and Windows end when CCCC
  stops. Before an update or restart, the Web confirmation and the terminal interface's update
  menu say whether open Group terminal shells will close.
- **Invite** in the Group terminal's title bar lets one running local member, or Chet, use the new
  MCP tool `cccc_group_terminal`, which reads the screen and writes to the Group terminal for the
  current invitee only. Each write needs a version from the agent's latest read, and input arriving
  after that read invalidates it. CCCC also refuses a write while the agent is paused, when it
  detects a partly typed command at the shell's own prompt or a shell waiting for hidden input,
  after an interrupted paste, and, on Linux, while another foreground program has unread raw input
  with echo off. The prompt check does not work on Windows. The agent can ask to be the only one
  typing for a step of up to 10 minutes. Inviting someone else, ending the collaboration, stopping
  or restarting the member, Chet's instance ending, the terminal ending or a local session losing
  its access to CCCC ends that agent's access; a read still waiting then returns nothing. Web Model
  agents and sessions from other devices cannot be invited.
- Daemon operations `group_terminal_status`, `group_terminal_start`, `group_terminal_stop`,
  `group_terminal_attach`, `group_terminal_resize`, `group_terminal_attachment_status`,
  `group_terminal_invite`, `group_terminal_end_collab`, `group_terminal_pause`,
  `group_terminal_lock_decide`, `group_terminal_unlock`, `group_terminal_paste_clear` and
  `group_terminal_agent`, and the internal streaming operation `group_terminal_chet_lease` for the
  Chet host. `group_terminal_status` reports `chet_available` from the daemon's live Chet lease.
  Generic terminal operations and the member terminal tool cannot reach a Group terminal. The
  daemon IPC standard describes the operations and their error codes.
- Realtime voice calls can talk to Chet or to a running local member. **Voice**, beside Chet at the
  bottom of the sidebar, opens the **Realtime voice** call panel, which lists Chet and then the
  running local members of started Groups. During a call, choosing another name switches the
  target without hanging up; only the user chooses. A switch waits up to 8 seconds for both sides
  to finish speaking and otherwise keeps the current agent, and a switch sent but not confirmed
  within 5 seconds ends the call.
  Each handoff sends that user turn's final transcript to the chosen agent. A nearby turn
  neither blocks the handoff nor gets added to it. A member receives it as the user's Group
  message marked **Via voice relay**. A sentence spoken across a switch, or one whose full
  transcript CCCC cannot confirm, is not sent, and the call log asks for it again. The panel lists
  what went to whom, replies and switches, and keeps them under **Last call** until the page's
  next call or reload.
- `GET /api/v1/codex_voice/targets` (daemon operation `voice_relay_targets`) lists the running local
  members by Group. `POST /api/v1/codex_voice/calls` takes `target` (`{kind:"chet"}` or
  `{kind:"member",group_id,actor_id}`), and call projections carry `target` and `target_revision`.
  The call socket adds `switch_target`, `target_switching`, `target_changed`, `target_rejected` and
  `switch_notice`, and may close with code 1000 and reason `call_stopped` after a host-side stop or
  `server_shutdown` on an orderly Web shutdown. A voice-relayed request to a member is stored with
  the transcript as `text` and `origin: "voice_relay"` in `chat.message.data`; the text delivered to
  the agent starts with a fixed English note that it is the user's speech relayed by realtime
  voice. When CCCC confirms how call work handed to Chet ended, its `reply_received` may carry
  `chet_status` `failed`, `cancelled`, `not_started` or `completed_empty`. A call start blocked by
  dictation reports `codex_voice_dictation_busy`.
- **Stop Chet** and **Launch**. A stopped Chet stays stopped, also after CCCC restarts: its send key
  is disabled while the draft is kept, `@chet` Group messages wait, and a realtime handoff to it is
  not sent. Queued requests CCCC confirms were unsent are marked not started and not sent again.
  `GET /api/v1/chet/status` gains a required `manually_stopped` flag, and `POST /api/v1/chet/start`
  and `POST /api/v1/chet/stop` return the same shape. While Chet is stopped, new private text is
  refused with `chet_stopped`, an identical retry returns the original registration, a realtime
  handoff reports `chet_stopped` as `relay_outcome.reason`, and an assistant-mode call is refused.
  The pause is saved in the global settings.
- `POST /api/v1/chet/restart {generation, discard_current_work?}` relaunches the running Chet with
  its saved settings; a stale `generation` is refused with `chet_generation_changed`. After a
  failed resume of an ACP or Pi conversation, **Launch** retries it, and Chet status may include an
  opaque `fresh_start_token`; with the user's confirmation, its value sent as `new_session_for` to
  `POST /api/v1/chet/start` starts Chet without the previous conversation (**Start in a new
  session**). A stale offer returns `chet_generation_changed`.
- On desktop, Chet's session keys sit in a bar along the bottom of its panel, as on an enlarged
  member pane: **Stop Chet**, **⌃C**, **Relaunch**, **New session** and **Edit** while it runs, and
  **Launch** and **Edit** while it is stopped. Below 1,024 pixels and on phones, the title bar
  keeps one compact layout with **Launch** or **Actions**. When CCCC could not confirm a stop,
  **Retry stop** replaces the stop key.
- Grok Build Actors and Runtime Profiles accept `runtime_mode` `default` (native TUI, `pty` runner)
  or `acp` (CCCC-managed ACP session, `headless` runner), and the runtime list reports availability
  for both. In ACP mode `term_attach` returns `not_pty_actor`, and a Group delivery reports
  `channel_accepted` once ACP admits it.
- Hermes Agent 1.0.2 support. A default-mode Hermes member, and Chet on Hermes, create or load one
  session over ACP and then attach to the selected profile's local Hermes Gateway, where CCCC
  submits, cancels and reports its own turns while Hermes's own terminal opens on the same
  session. A Group delivery to a default-mode member reports `channel_accepted` once the Gateway
  reports the admission `queued` or `started`. Once Chet's Hermes session and terminal are ready,
  its analyst projection reports `structured=true` and `tui_ready=true`, and Chet's terminal
  WebSocket attaches Hermes's native terminal. Members in ACP mode and the Voice Secretary stay on
  `hermes acp`. The daemon IPC standard describes Gateway discovery, admission receipts,
  reattachment without replay, approvals and stop evidence.
- `POST /api/v1/local_sessions/recovery/{group_id}/{actor_id}/refresh` (daemon operation
  `local_session_refresh`) adds top-level `receive_state: "thread_not_loaded"` for a local Codex
  member when the shared app-server's whole loaded-thread list lacks the session while the member
  is live and disconnected; the panel then says how to resume the same session, and a disconnected
  local Codex member's panel explains why Codex can still chat while CCCC cannot deliver.

### Changed

- New session owners use contract 3, which adds Chet. The daemon accepts contracts 1, 2 and 3.
  An attended update can refuse preservation with `chet_unconfirmed` while Chet is starting or
  when multiple owners report a Chet session.
- On phones, the task board puts the assignee beside search and frees up the status filter row.
  Long names wrap in the picker. Empty columns on single-column phone boards keep their heading
  and count as a drop target. In Terminals, a native session's **Refresh status** and the Grok
  Bot actions share one button size. A connected local session keeps its reload hint inside the
  recovery section.
- Chet is managed by the daemon like a member agent. Restarting only the Web no longer stops it,
  and on Linux and on Apple Silicon Macs running the native arm64 build, keeping agents through a
  restart keeps Chet's current turn and open approvals; requests already in its queue stay under
  the same rules and are not submitted again. Chet locates its Runtime through the daemon's
  environment, not the Web's. The first restart from 0.4.70 cannot keep Chet. A realtime call
  still ends on restart; a Chet the user stopped stays stopped.
- Grok Build members default to the native TUI, where Group messages are typed into Grok's own
  terminal and CCCC confirms only that they were written; ACP mode keeps the session on CCCC's
  background connection with acceptance, progress and busy-time holding, and has no terminal. A
  member saved before this version starts in TUI mode. A member with a saved conversation whose
  Grok settings and working directory still match can continue it in either mode. For fresh
  standard TUI launches, CCCC assigns an ID and checks `grok usage <id> 1` at the next start
  before resuming that conversation in either mode. An inconclusive check retains the ID and
  fails the start. Chet and the Voice Secretary use Grok Build in ACP mode only, and accept a
  Grok Build Runtime Profile saved in either mode.
- When CCCC starts Grok Build, it adds any missing `${NAME:-}` references for seven CCCC variables,
  such as `CCCC_ACTOR_ID`, to the user-level `cccc` entry it manages in Grok's
  `config.toml`, without saving values or changing other settings and comments. A project `cccc`
  entry without these references, or a user-level one with a different command, arguments or
  setting for those variables, is left unchanged and stops the launch.
- When CCCC starts a Hermes member, Chet or the Voice Secretary, it removes the `mcp_servers.cccc`
  key from the profile's `config.yaml` when that entry runs CCCC's own `cccc mcp`, including from an
  older installation or a Python version of CCCC, a disabled entry or one with extra settings.
  Previously only an entry running the current CCCC program with nothing added was removed, and
  any other stopped a member or Chet with `hermes_mcp_entry_conflict`; the Voice Secretary did not
  check the profile. A `cccc` server that runs another program, connects to a URL or is supplied
  only by an administrator still stops the start. A Hermes session started outside CCCC with that
  profile can no longer use the removed entry.
- A turn typed in a Hermes terminal counts as work in progress: the member shows as working and
  CCCC does not take over or cancel it, only early Mail notices are held back, Chet's **Relaunch**
  and a restarting settings change ask before discarding it, and **New session** waits until it
  ends. Chet's **Stop Chet**, **New session**, **Relaunch** and a restarting settings change, like a
  member's **Quit**, send Ctrl+C to ask Hermes to interrupt such a turn; CCCC cannot confirm that
  Hermes stopped it. The first request CCCC sends in a Hermes session starts with CCCC's role and
  collaboration instructions. A default-mode Hermes member offers **New session**.
- Chet and the realtime voice are separate. Chet's console has no call controls, and messages a
  call reads out, and their delivery, moved to the call panel. **Settings → Voice** splits into
  **Realtime calls** and **Voice Secretary**. **Call announcements** follow one list, with a row for
  Chet's reports, on by default, including for settings saved by v0.4.70; voice notification
  preferences gain `chet_enabled`. A call reads out only what arrives after it starts, and each
  announcement carries its Group and sender, or Chet, for the voice to say first. Calls from the
  voice entry request the `gpt-live-1.1-codex` voice model.
- Voice state saved by this version, after Chet runs, a call is held or voice settings are saved,
  cannot be read by v0.4.70: going back to v0.4.70, Chet fails to start and the voice announcement
  settings do not load until this version runs again.
- Chet's Runtime is edited in a dialog over Chet's panel, as a member's settings are, and names the
  Runtime running now; closing it without saving drops the draft. Analyst projections carry
  `runtime`, and `GET /api/v1/chet/status` adds `runtime` and, when a shared Runtime Profile
  changed under the running Chet, `restart_required: true`; new private text is then refused with
  `chet_restart_required` before registration. A Chet settings save or restart can fail with
  `hermes_mcp_entry_conflict`, `hermes_profile_unavailable`, `hermes_cli_missing`,
  `hermes_setup_required`, `hermes_gateway_unavailable` or `hermes_start_failed`, with
  `details.previous_runtime_status` `unchanged`, `restored`, `stopped` or `none`; Chet's
  `start_problem.code` uses the same names. Switching Chet to Hermes checks the selected
  configuration before stopping the running Chet. Runtime Profile usage lists `consumer: "chet"`,
  and deleting a Profile Chet uses, with or without `force_detach`, is refused with
  `profile_in_use_by_chet`.
- Selecting a member in the member bar switches to the Terminals view, turns to that member's page
  and frames its pane, replacing the member popup. With the member bar shown, the Terminals view
  starts with the composer hidden; **Message** opens it and **Hide** puts it away. A pane's maximize
  key chooses **1 per page**; its restore key returns to the previous layout. On phones the member
  bar puts members that do not fit behind **+N**, the Group terminal's title bar has two rows, and
  a sideways swipe on a title bar turns the page.
- After a dropped connection, a terminal keeps its screen and shows **Connecting…**, retries at once
  when the browser reports the network back or the page becomes visible, resumes from the output it
  already received when it can, and after repeated failures shows **Connection Lost** with
  **Reconnect**. A refusal worth retrying is retried at most ten times with growing waits; refusals
  that cannot succeed stop at once. The Voice Secretary pane stays read-only until the daemon
  confirms that the connection can write.
- On phones, the message sender filter shows an icon until a sender is chosen, so the filters fit
  on one row at 390 px in English, Chinese and Japanese.
- The scoped access token hint says that a token limited to selected Groups can still start and
  operate agents in those Groups, and that agents run local commands as the account that runs
  CCCC. The Web UI guide's security section repeats it.
- Terminals in Chet's **Activity**, the Group terminal and the Voice Secretary no longer sit in a
  darker frame, and in light themes a terminal's background reaches under its last row.
- The Web UI guide gains a Group terminal section and describes the Terminals view's composer,
  member bar and layout keys. The runtime and Web UI guides describe Hermes Agent 1.0.2's shared
  Gateway session. The runtime guide no longer says that CCCC's tools for an Antigravity session
  take precedence over a global or project `cccc` MCP entry (Antigravity CLI 1.5.26 renames a
  colliding client server), and explains passing `--remote-control-name <name>` with
  `--remote-control` to an Antigravity TUI agent (accepted by Antigravity CLI 1.5.28; ACP mode
  rejects both flags).
- Linux CI checks native empty sessions with Codex 0.177.3 and Claude Code 2.1.341.
- DOMPurify, pulled in by Mermaid, is updated from 3.4.17 to 3.5.1.

### Removed

- **Settings → Chet**; Chet's Runtime is edited from Chet's panel.
- `relay_group_id` and the relay call mode of realtime voice calls.
- Grok Voice as a voice service: Grok Build 2.0 signs in with a session CCCC cannot use for it. The
  voice provider catalog reports `unavailable_reason`, a saved Grok choice shows the reason, and a
  valid Grok Voice Web start returns HTTP 503 `grok_voice_build_login_unsupported` before reserving
  a call lease or reading Grok Voice credentials. Grok Build remains available as a Runtime.

### Fixed

- A reply addressed to a departed member's ID could go to another member
  using that ID as a display name. CCCC now refuses that reply. The Web app
  offers quick replies only for current members and distinguishes matching
  names in chat, the member list and Group terminal invitations.
- On small screens the member list stays within reach above a draft and
  long names wrap. The send key options and terminal log visibility setting
  stay readable at larger text sizes. The update confirmation names the
  same restart choices as the buttons.
- Fixed a Web build failure introduced during v0.4.71 development. Case-insensitive file systems
  could resolve a Group terminal component import to its data model instead. Thanks to
  [@nn9-muse](https://github.com/nn9-muse) for
  [#262](https://github.com/ChesterRa/cccc/pull/262).
- The desktop terminal grid now fills the frame. On touch screens an
  agent action no longer overlaps its neighbour. Narrow phones have more room for the message
  tools, and Group details show long paths in full with **Copy** beside each label.
- The Web app clears only the notification target it handled. A second click received while
  the page is still handling the first now keeps its own message target.
- Failed and unconfirmed Voice handoffs quote the request when available. An unknown outcome
  without a recipient no longer appears as a definite refusal.
- Group messages to Grok Build 2.0.15 members reach Grok again. CCCC opened each member's session in
  the background and attached Grok's terminal to it as well; the terminal stayed on Grok's notice
  that another window had the session open, and messages written into it did not reach Grok. Chet
  on Grok Build takes requests, including those that arrive while it is busy, as on other
  runtimes. Chet's terminal WebSocket for a Grok session is refused with HTTP 409
  `codex_voice_terminal_unavailable`, and the Secretary's answers with a
  `voice_secretary_terminal_unavailable` error after connecting.
- Grok Build members that CCCC starts use their CCCC tools under their own identity. Before, with
  CCCC in its default home, a member's message could be recorded as from the user or from an
  author named in the request, and one naming no Group could go to the active Group.
- With Grok Build as the Voice Secretary, tasks finish and save their answers; Grok did not receive
  the CCCC task grant required to save a result.
- CCCC delivers pending messages when Mistral Vibe 3.2.3 shows its shorter empty input box in TUI
  mode, instead of waiting for **Done, send now**. When Vibe 3.2.3 asks to sign in to Mistral, a
  member in ACP mode pauses and shows how to set up Vibe on the CCCC host.
- A terminal whose connection drop outlasted the retries was left with disabled keys until the page
  was reloaded, and a retryable refusal was retried every second without end.
- A message list shown again after the Terminals view follows the messages that arrived meanwhile
  when the reader was at the latest one, instead of leaving a gap at the bottom.
- In an agent's settings, a Group with no directory attached says **This Group has no directory
  attached yet.** instead of asking to select another directory.
- A failed answer to one of Chet's approval requests outside a call shows in Chet's activity, and
  opening a new session after a confirmed Runtime change no longer marks Chet as needing a look.

### Security

- A Group access token can write only to the terminals of members in the Groups it allows. Before
  the daemon writes terminal input or reports member terminal status, it checks that the member and
  its terminal belong to that Group.

## [0.4.70]

### Added

- On Windows, the private Web saves the position and size after a member's normal browser window is
  moved or resized, under `CCCC_HOME/state/web_model_browser/window_placements/`, and opens the
  member's next window at the saved position and size, fitted to the screen's available area.
  Other platforms keep the browser's own placement.
- The private Web keeps the text, recipients, send mode and mentions of an unsent draft in the tab's
  `sessionStorage` and restores them after a reload. Each entry belongs to the browser's credential:
  `local` for the computer's own browser, or the access token's public ID, which
  `GET /api/v1/web_access/session` now returns as `token_id` for token sessions. Entries of another
  credential are deleted, and when another credential signs in on the page, the previous person's
  unsent drafts, kept recipients and failed sends are cleared. Drafts with attachments, a reply, a
  quote, a failed-send retry, another Group as destination or a remote Group mention are not kept.
  Pages embedded through Connect do not restore drafts after a reload.

### Changed

- The hover text of a ChatGPT Web Model delivery status shows a sentence, in English, Chinese or
  Japanese, when the status detail is a recognized submission evidence code such as
  `composer_occupied`. Other details are shown as recorded.
- The Web UI guide's Automation section and the feature reference state that an enabled reminder is
  sent when it is due, whether or not its recipients have anything waiting, and point to the
  built-in delivery notices for waiting Mail and reply requests. The feature reference lists
  `delivery.mail_notice_repeat_seconds`.
- On narrow screens, **Edit Group** shows its Cancel/Save and Reset/Delete buttons in two rows of
  two instead of four full-width rows. The desktop layout is unchanged.
- The ChatGPT Web Model guide, runtimes guide, feature reference and docs index describe ChatGPT's
  Instant mode as the supported mode, with text-only browser delivery.
- The pairing, change and restore hints in a ChatGPT Web Model agent's **ChatGPT conversation**
  settings, and the guide's pairing and change steps, tell the user to select Instant in that
  conversation.
- The ChatGPT Web Model guide's connector setup step states that the connector can run local
  commands with the CCCC host process's OS permissions, and that `Always allow` should be chosen
  only for a conversation trusted with that access.
- ChatGPT browser submission treats an attachment in the composer as part of an existing draft: it
  reports `composer_occupied` before inserting text, defers with `staged_draft_changed` when an
  attachment appears before Send, and checks again in the same page task as the submit-control click
  or form submission. Ordinary deliveries already stopped at the delivery route's readiness check,
  but the automatic retry of a deferred draft could bypass it.

### Removed

- The experimental GPT Pro delivery mode for ChatGPT Web Model actors, which attached one blank PNG
  before each submission, and the per-actor **ChatGPT delivery mode** setting.
  `web_model_delivery_preferences_get` and `web_model_delivery_preferences_update` return
  `unknown_op`, `POST /api/v1/web-model/browser-session/delivery-preference` is removed,
  `GET /api/v1/web-model/browser-session` no longer returns `delivery.mode`, `delivery_mode` or
  `delivery_preference`, and `runtime_wait_next_turn` and `web_model_runtime_recover_turn` no longer
  return `turn.delivery.web_model_mode`. A stored `web_model_delivery_preferences` Group key is
  ignored and removed at the next save; imported Groups drop it.

### Fixed

- Fixed a Linux TUI input stall when a resize and text or key input became ready together.
  crossterm 0.29.0 is vendored under `crates/third-party/crossterm` and used through
  `[patch.crates-io]`; its Unix event source is the only source difference from the published
  crate, handling every ready token of a poll as proposed upstream in crossterm-rs/crossterm#1181.
- NotebookLM local-file ingest jobs record a digest of the attached project directory the file was
  read from. A retry reads the file only from the attached directory with that digest and otherwise
  fails with `scope_changed`, and default file keys include the directory identity, so the same
  relative path in another directory starts a new job. A file job saved by an earlier version may
  still be reused while its result is unconfirmed.
- **Delete group** in **Edit Group** closed the dialog before asking for confirmation, so cancelling
  lost unsaved edits. The dialog now closes only once the deletion is confirmed.
- Clicking a Web Push notification while the workbench page was still loading could open an older
  message: the worker's message reached the page before the React listener that handles it was
  mounted, so the page dropped it and later opened the event in its address. An inline script in
  `index.html` now keeps the worker's clicks until the entry module's receiver takes over, which
  keeps the latest click until the workbench subscribes and gives it priority over a message link
  already in the address.
- On Windows, a native terminal member whose environment set `Path` or another spelling of `PATH`
  got CCCC's directory under a separate `PATH` key, which the member's value then replaced in the
  PTY, so `cccc` in the member could resolve to another copy. The launch now folds every spelling
  into one `PATH` holding the value Windows would apply, with CCCC's directory first.
- On Windows, browser surfaces passed the canonical `\\?\` form of their profile directory to
  Chromium as `--user-data-dir`. In the v0.4.69 comparison, Edge created no cookie database at the
  usual locations under that path, and a test cookie was lost on every restart. Both Chromium launch
  builders now pass `cccc_runtime::compatible_path(profile)`, which drops the prefix when the drive
  path names the same directory; UNC, reserved-name and over-length paths keep it. Profile leases,
  shared owners and records keep the canonical path.
- On Windows, pass `cccc_runtime::compatible_path(workspace)` as `session/new.cwd` for
  the managed DeepSeek Harness. This avoids a first-turn `.git` lookup failure observed
  with 0.2.2-rc.5 outside a Git repository. The workspace identity, sandbox environment,
  and existing Harness data retain their original paths.
- In a compact ChatGPT Web Model tile, the administrator note shown to read-only viewers and to
  users without connection access sat against the tile's edge. It now uses the same padding as the
  Grok note. Both notes limit their wording to who manages the connection, so the text is accurate
  in a read-only exhibit. For users without connection access, a Grok tile's header shows the short
  administrator-managed status that Dots tiles use instead of repeating the full note, and the
  status shape of Grok and Dots tiles follows the member's running and working state instead of
  always showing stopped.

### Security

- Group visitors and read-only exhibits could read the browser target and conversation addresses,
  error text and free-form evidence that ChatGPT Web Model deliveries record, through Group history,
  search, statuses, pins, live and replayed ledger streams, Group responses and the whole-Group copy
  export. They now see each delivery's state and, when available, its recognized submission evidence
  code. Private Web administrators, and the target administrator of a valid Connect frame, keep the
  full diagnostics. The ledger is unchanged.
- `ledger_search`, `ledger_tail`, `ledger_window`, `ledger_statuses`, `user_reply_requests`,
  `message_pins_list` and `message_pins_set` accept `restrict_browser_delivery_details`. The Web
  sets it from the current reader and listener, ignores any client value, and applies the same
  projection to what an older daemon returns to restricted readers; for those readers it keeps a
  non-browser delivery reason only when the daemon marks it with
  `browser_delivery_details_restricted`. Group responses no longer include the internal browser
  target records.
- An exhibit refuses the browser session, shared browser, Web Model connector and Grok Bot status
  reads, and answers the batch status read with the restricted view. In read-only mode the member
  panels no longer poll private ChatGPT browser or Grok Bot state, and a Grok tile's header shows
  the administrator-managed status instead of the Bot's connection state, with a status shape
  taken from the member's running and working state.
- Copy Groups export is administrator-only. The Web checks the token before queueing, after the copy
  slot is granted and before sending the package, and Settings shows **Copy Groups** only to
  administrators.
- An open ledger stream rechecks the reader before sending an event that carries delivery
  diagnostics; a token reduced to Group visitor stops receiving them, and the page resumes from its
  cursor with the restricted view. The ChatGPT browser view, the shared login browser and the
  NotebookLM sign-in browser close at the next access check after their token loses administrator
  access; the checks run every 15 seconds.

## [0.4.69]

### Added

- **More appearance settings** has **Light theme colors** (**Default**, **Light gray**,
  **Blue gray**) and **Dark theme colors** (**Default**, **Dark gray**, **Blue gray**) for the LCD
  interface. Each theme keeps its own choice in the browser, the page applies the stored set before
  its first paint, and the browser theme color follows the set in use.
- Host readings at the bottom of the Web sidebar, below Chet, for private Web administrators:
  available memory, CPU use and available disk space, one per row. The details add what the platform
  provides, such as totals, load, logical CPUs, swap and the read time, and, on Linux, a visible
  cgroup v2 memory limit with its estimated headroom. Disk space is for the file system that holds
  `CCCC_HOME`. **More appearance settings** → **Status bar** turns each row on or off for the
  browser. The Web reads about every 10 seconds while the rows are in view, and not while the
  desktop sidebar is collapsed, the phone sidebar is closed or the page is hidden.
- The read-only daemon operation `host_status` returns the host readings. `GET /api/v1/host-status`
  serves them to private Web administrators, with `Cache-Control: no-store` on successful responses;
  exhibit mode and Group visitors are refused. The new cccc-host-stats crate samples Linux, macOS
  and Windows, and a reading that cannot be taken is null. CPU use comes from two counter samples, a
  baseline at most 30 seconds old or a pair about 250 ms apart, and the daemon shares one snapshot
  for two seconds without background sampling. CI includes native sampler tests on macOS and
  Windows.
- `cccc host-status` prints these readings as the calling process sees them, without a daemon and
  without creating `CCCC_HOME`: a few terminal lines, or JSON through a pipe or with `--json`. Disk
  space is for the current directory's file system, named in `disk_directory`, and the cgroup
  reading's `scope` is `process` or `ancestor` relative to the calling process.
- In the composer, **Discard** while dictating or recording a prompt or instruction ends the
  capture, releases its lease and skips final transcription and any draft update or Voice
  Secretary task from that recording. If speech has already been recognized, **Recover text** is
  available for eight seconds and appends that text to the current draft. **Undo polish** is
  available for 20 seconds after a polished prompt appears. If the draft still matches the
  polished version, it restores the original wording and preserves the draft that preceded
  dictated speech. After further edits, it copies the original text. Both notices sit above the
  composer at every width.
- `copilot_login_required`, `kimi_login_required`, `kiro_login_required`, `droid_login_required` and
  `grok_login_required`, sign-in pause reasons and error codes for a Copilot, Kimi Code, Kiro or
  Droid member whose CLI refuses to create or load an ACP session with a sign-in refusal, and for a
  Grok Build member whose CLI refuses a new session that way. A refusal counts only for its own
  runtime, only on session setup and only with code -32000, matched against the wording each CLI
  returned when signed out (Copilot 1.0.121, Kimi Code 2.9.0, Kiro 3.8.2, Droid 1.28.0, Grok Build
  2.0.13); for Grok Build a failed load of a matching saved session keeps the resume-failure path.
  See Changed for the behaviour.
- `web_model_delivery_attention` (`ambiguous`, `blocked`, `failed` or null) on `actor_list` rows and
  running members' `actor.activity` snapshots. It counts only a browser target written for the
  member's current conversation binding, and a change of this value alone publishes an ordinary
  activity event. The binding check and the delivery-state mapping move to cccc-core and are shared
  with the Web Model panel.
- `web_model_delivery_status` in `ledger_statuses` for a `chat.message` with a ChatGPT Web Model
  browser delivery record, and `_web_model_delivery_status` on such messages from ledger tail,
  window and search with `with_obligation_status`: the state, member, batch, time, detail and
  browser evidence of the latest matching `web_model.browser_delivery.*` record in ledger order. It
  leaves out the provider, target and conversation addresses and omits reason or evidence text
  containing `://`. An `ambiguous` status carries `recovery_closed` when the member's saved browser
  target has resolved the batch after review, recorded a draft block or failure under it since, or
  moved on to a later batch. See Fixed for the Web.

### Changed

- A Copilot, Kimi Code, Kiro, Droid or Grok Build member whose session startup meets that refusal
  pauses on its own, as Antigravity, Qoder and Vibe members already did: Group start continues with
  the other members, the delivery that triggered the launch stays retryable, later messages wait
  without a launch, and an explicit start clears the pause. The Web uses the codes in member status,
  delivery reasons, Chet startup errors and the session timeline; the error toast and member
  settings dialog show the sign-in command with a Copy button for Antigravity, Copilot, Kimi Code,
  Kiro and Grok Build, and Droid's fix, an environment variable, as text. A Voice Secretary task
  that meets the refusal fails before any prompt, with the sign-in step in its diagnostic. Grok
  Build's managed session is not an ACP mode, so member status and automatic delivery checks accept
  a pause for any managed session of the matching runtime.
- A directly launched terminal, a member in optional native ACP mode, a Hermes member, and managed
  Claude Code, Codex, OpenCode, Kilo, Grok Build and Pi members look up a bare program on the
  member's own effective PATH, from its working directory, before CCCC adds its own directory to
  that PATH. Before, a same-named CLI beside CCCC took precedence over the one the member's PATH
  lists first. When that search misses, the copy beside CCCC is used. Relative PATH entries resolve
  against the member's working directory without changing the executable's name; for a terminal, an
  explicit relative command such as `./tool` does too, so a missing one fails instead of starting a
  same-named program found on PATH. Setup commands that inspect or register CCCC's MCP entry, Grok
  Build's helper processes, Pi's version check and a Codex member's attached terminal use the
  selected executable, and Qoder's alternate `qodercli` name is found by the same lookup. Chet and
  Voice Secretary launches prefer an absolute program found before CCCC's directory is added. Claude
  keeps its host environment allowlist; when both a captured controller environment and the member
  lack PATH, the child's PATH holds only CCCC's PATH entry (on macOS and Windows, CCCC's directory).
- On Linux, member launches no longer prepend CCCC's installation directory to the member's PATH. A
  private directory under CCCC_HOME, keyed by the selected launcher path and holding only a `cccc`
  symlink to it, goes first; CCCC_CLI and the per-session MCP command keep the selected launcher,
  and a persistent bare `cccc` registration (Antigravity's terminal mode) resolves to that entry.
  When a program CCCC starts by name is missing from the member's PATH, CCCC looks beside the
  selected `cccc` and uses that path for that call only (terminal, ACP, Antigravity ACP, Hermes and
  managed launches, standalone Chet and Voice Secretary launches through the adapters that use this
  lookup, and MCP registration commands for wrapped CLIs). A failure to create the directory or link
  or to compose the child's PATH, or an existing entry that is not a link to the selected launcher,
  fails that launch with an error that names `CCCC_HOME/daemon/path-entry`; running processes,
  attached sessions, browser Web Model members and the daemon are not affected. A standalone Codex
  Chet or Voice Secretary still looks up a bare `codex` command only on its launch PATH. macOS and
  Windows are unchanged.
- A managed Codex receipt matches the actual app-server command, so a Codex member whose selected
  executable changes starts a new thread, keeps the earlier ID and shows the existing notice that
  its saved conversation was not resumed. The ACP receipt identity keeps the configured command.
- A ChatGPT Web Model member's tile in the Agent bar is highlighted when its browser delivery needs
  the user: a batch may still be unsent in the conversation (**Delivery unverified**), an unsent
  draft holds the queue (**Delivery paused**), or the last delivery failed (**Delivery failed**).
  The tooltip and the Agent tab name the reason, and the highlight clears without a reload once
  delivery moves on. A member list read that started before an activity change keeps the newer value
  for the same member generation.
- The getting-started guides (CLI in English, Chinese and Japanese, and Web), the runtimes guide and
  the FAQ no longer tell users to run `cccc setup` before starting an agent: each start of a
  built-in CLI agent sets up its CCCC MCP connection. DeepSeek Harness still needs `cccc setup
  --runtime deepseek` once. Troubleshooting points to the Runtime inspector, `cccc doctor` and
  restarting the agent.
- The daemon IPC standard lists every sign-in code and the refusal it stands for, describes the
  program lookup order for terminal, ACP, Hermes and managed launches and the Codex receipt rule,
  and adds `web_model_delivery_attention`. The runtimes guide describes the sign-in pause, the
  versions checked, that Devin 3000.16.16, Auggie 1.2.3 and Kilo 7.8.40 still opened sessions
  without credentials in the same check, and the lookup order.

- ChatGPT Web Model, Grok Bot Web Model and ChatGPT Dots members report their CCCC turn state in
  `actor_list` and `actor.activity`. A running member without a claimed turn reports `idle`, where
  ChatGPT and Grok Web Model members reported `unknown` and Dots `waiting`. An active turn reports
  `working` with its CCCC turn ID, and an interrupted Grok Bot or Dots turn reports `waiting`. The
  daemon IPC standard documents the reason codes and the read-time scope of working-state
  observations, which do not reserve the Actor.
- **Check and resume** and the ChatGPT app access notice show only to the private Web administrator
  in a writable Web UI, and not for a batch with `recovery_closed`. Group guests see the delivery
  status.

### Removed

- The undocumented `event_append` daemon operation. Calls now return `unknown_op`; only tests used
  it, and they append to the ledger directly.

### Fixed

- Opening a page with a request waiting for the user showed "The request's status is unavailable."
  for a moment before the request card: a missing status read as unavailable before the first
  summary or status read had finished. When the first event-stream connection overlapped the
  startup ping, a second ping also discarded the startup ping's answer, delaying the confirmed Web
  mode.
- For the private Web administrator, **Edit Group** showed "—" for **Group Data Directory**, **Group
  Config File** and **Group Ledger File**. The old `include_home=1` request returned HTTP 400. The
  Web UI now sends `include_home=true`, the boolean form the endpoint expects.
- The recipient list opened from a message's status (**Reply Status**, **Delivery Status** or
  **Recipients**) listed members by ID. It now shows the member titles used elsewhere, with
  `dst_actor_titles` for a connected instance's members. The **Source** row in **Forward message**
  showed the source Group ID, event ID and sender ID; it now shows the Group name and sender title
  from the source Group, falling back to IDs, and never borrows a same-ID member of the destination.
- The **Transcript** settings member list and the **Guidance** page showed the raw role
  (`foreman`, `peer`) in Chinese and Japanese. They now use the translated role words.
- In the **Terminals** view, the mark for other pages needing attention counted every running
  terminal in the daemon's `waiting` fallback (`pty_running_state_unknown`, used when it cannot
  observe a terminal), so it could stay on and open a member that was not waiting. It now counts
  such a terminal only when its own OSC 7501 report is `blocked` or `error`.
- The sign-in command in an error broke at hyphens (`--login` could wrap as `-` and `-login`), and
  the Antigravity sign-in command shown for ACP mode and the update command in Settings could split
  any word. They now keep each word whole and wrap only between words, or inside a word wider than
  the line; copying gives the original text.
- A sign-in error with a command stayed on screen after the user signed in and started the member
  again. The member's next successful Start or Restart now closes the sign-in error its own Start or
  Restart left, unless another error has replaced it; Stop, New session and resuming an attached
  session leave it alone.
- A Kilo error about a missing npm entry point no longer shows the installation directory.
- A running ChatGPT Dots member with an interrupted turn reported `working`. It now reports
  `waiting` with `dots_execution_interrupted` until the turn is resolved.
- A running DeepSeek member reported `unknown` in `actor_list` and `actor.activity`, so a page
  reopened mid-turn could show it idle. The process that holds the member's turn now reports
  `working` with the turn ID after a recorded start, `idle` after a recorded completion or
  cancellation, and `error` with the bounded failure message after a recorded failure; without an
  observation, including from an older retained session owner, the state stays `unknown`. A
  retained session owner keeps reporting an active turn across a daemon restart. A turn that
  DeepSeek ends as cancelled is recorded as `headless.turn.cancelled` instead of a failure, and
  DeepSeek activity updates and terminal turn events carry the turn's `stream_id`, so a late
  terminal settles only its own Web reply. Based on [#252](https://github.com/ChesterRa/cccc/pull/252) by
  [@chriscoveries](https://github.com/chriscoveries).
- On Linux and native Apple Silicon macOS, an ordinary stop that met a session owner which had
  already stopped its members and retired on its own termination signal treated that owner's cleanup
  as unconfirmed: `cccc daemon stop` exited 0 without a stop receipt and warned that agents might
  still be running. After a lost control connection or an `already_stopping` refusal, the stop now
  confirms the retirement while holding the owner's original instance lock, with the owner's address
  gone and its process-recovery ledger free of records and diagnostics, and counts that owner's
  cleanup as confirmed. Process and browser members are listed only from a successful pre-stop
  observation; if that observation failed, the owner is confirmed without member identities. These
  checks run after every known owner has been asked to stop. Any waiting draws from one ten-second
  window that starts when the daemon begins stopping session owners; without that evidence the
  result stays as before. The session owner standard describes the check. Based on
  [#253](https://github.com/ChesterRa/cccc/pull/253) by
  [@chriscoveries](https://github.com/chriscoveries).
- The Web Model guide said a batch whose pre-submit retries ran out would be retried. CCCC records
  it as **Delivery unverified** and does not send it again. Later deliveries wait until CCCC finds
  the batch in the conversation or the user chooses **Continue after checking**.
- The chat's ChatGPT app-access notice appeared when a Web Model batch was held back because a
  different unsent draft occupied the composer, including when the member's previous batch had been
  submitted within the notice's 30 minutes. The notice now skips a member whose latest delivery is
  that held-back batch; other members, submitted batches and other unverified batches keep it.
  `web_model_browser_delivery_record` accepts an optional `submission_evidence` for `ambiguous` and
  `failed` records and stores it beside the readable `error`.
- A message with an unverified ChatGPT Web Model browser delivery showed **Delivery unverified** and
  **Check and resume** only while the page stayed open. After a reload both were gone: the daemon no
  longer projected browser delivery records onto messages, and the first page load reads only chat
  messages. The Web now reads `web_model_delivery_status` and merges statuses from live events,
  reconnects and status responses by the later recorded timestamp, keeping the daemon's
  sub-millisecond precision; an absent observation keeps the one already shown. Message rows found
  through a sender filter or a task conversation show their status, the ChatGPT app access notice
  still reads only the live conversation, and a batch held back by an unsent draft does not bring
  that notice after a reload. A batch with `recovery_closed` keeps **Delivery unverified** without
  **Check and resume**.
- App notices and errors appeared at the top centre of the screen, over the header's **Messages**
  and **Terminals** switch, so a click on that switch while a notice showed could land on the
  notice. They now start below the controls at the top of the screen: on a phone below the top bar
  and the message filter row, or in the terminal view below the pane title bar, whose page controls
  take a second row there; on wider screens below the page header and the tallest view toolbar, at
  the right. A version or update notice above the shell moves them down by its measured height.
- A notice that stays on screen, such as an error naming a command, could hide menu items like
  **All settings**. Menus opened from the shared popover now sit above dialogs and app notices, and
  the group connections selector no longer needs its own layer.

- Leave a NotebookLM import job running for verification when CCCC cannot confirm the provider
  result, including failures after file registration. A source found by matching a later listing
  is a candidate to verify. The error names the original notebook and job. The CLI and MCP show
  how to end local tracking after checking. A repeated request reuses the job while it is running.
- Distinguish NotebookLM chat quota exhaustion from other refusals. Pass an explicit output
  language for quizzes and flashcards, keep the provider default when omitted, and list the
  language under `options.language` in the `cccc_space` MCP tool schema. Refresh the frontend
  build label from `notebooklm-py` v0.8.7.
- Show that the result of a CLI request is unknown when the daemon response cannot be confirmed,
  with the Group's job-list command for imports and retries. Omit provider URLs, which can carry
  session or upload IDs, from NotebookLM transport errors.
- Prefer a nearby pause before each 30-second limit when local final transcription splits a long
  WebSocket recording, reducing words dropped or repeated at the boundary.

## [0.4.68]

### Added

- Dots connector diagnostics give each callback check its own code, never the address:
  `callback_ip_literal_non_public` (the callback URL host is a non-public IP literal),
  `callback_lookup_empty` (the direct lookup returned no addresses), `callback_lookup_benchmark`
  (every refused address is in 198.18.0.0/15, a range some proxy fake-IP modes use) and
  `callback_lookup_non_public`. ChatGPT MCP errors and wake receipts keep `non_public_callback`.
  The runtimes guide lists the four codes.
- `antigravity_login_required`, a pause reason and error code for an Antigravity ACP member whose
  `agy acp` refuses `session/new` or `session/load` for a missing login, alongside
  `qoder_login_required` and `vibe_credentials_required`. See Fixed for the behaviour.

### Changed

- Antigravity ACP members, Chet and the voice secretary run the Antigravity CLI's own `agy acp`,
  like the other ACP runtimes, instead of the official standalone ACP server 1.3.0 that CCCC
  downloaded into `CCCC_HOME/runtimes/antigravity-acp/`. CCCC starts the Profile's `agy` as
  `agy acp --process-per-session`, adding `--dangerously-skip-permissions` when the command has
  it, in agy's default data directory, so they share the sign-in, conversation store, settings and
  personal MCP servers and rules with the user's own agy and with Antigravity TUI members under
  the same effective home. The launch keeps the environment's HOME, USERPROFILE, XDG and
  GEMINI_HOME values, so the agent's commands see the user's Git identity and tools.
  `--process-per-session` serves each session from its own agy worker, one more agy process per
  active session (about 80 MiB in one Linux sample); with agy 1.5.25 a session then uses the
  `cccc` MCP server CCCC supplies even when the user's or the workspace's agy configuration has an
  entry of that name, such as the one Antigravity TUI setup registers. The model and mode CCCC
  sets for a session do not change the user's agy defaults. The program is resolved on the
  Profile's PATH before CCCC puts its own directory first. After each new or loaded session CCCC
  sets the ACP mode to `default`, since agy rejects `yolo`. Each `session/new` and `session/load`
  carries `_meta.antigravity.eagerMcpServers: ["cccc"]`, and agy offers CCCC's tools directly;
  1.3.0 offered them only through its bridge tool. CCCC no longer downloads, verifies or extracts
  a server and no longer uses `CCCC_HOME/state/antigravity-acp/` or
  `CCCC_HOME/runtimes/antigravity-acp/`, which it leaves for the user to delete.
- An Antigravity ACP member receipt resumes only when it was written by `agy acp` (`agy-acp`) and
  its format, workspace, command fingerprint and agy data directory still match. Receipts from
  v0.4.67's standalone server, and from any build that kept the conversations in `CCCC_HOME`,
  start a new conversation; a failed load, or a failure to reapply options after it, keeps the
  receipt and reports agy's error. Chet's resolved Antigravity environment no longer adds
  `GEMINI_HOME`, which agy ignores, so a Chet conversation saved by an earlier version starts a
  new session with the existing `analyst_configuration_started_new_session` notice.
- `cccc setup --runtime antigravity --runtime-mode acp` checks that `agy` is on PATH without
  starting it. With `--login` it runs agy's own terminal sign-in, `agy acp --login`, which caches
  the credentials interactive `agy` also uses, with agy's output on stderr so the command's stdout
  stays one JSON document.
- Voice readiness and the runtime catalog treat Antigravity ACP like the other ACP runtimes:
  `analyst_runtime_available` and both `mode_availability` values follow whether `agy` is found,
  and `calls/active` no longer returns `analyst_runtime_setup_required`. The Web no longer lets an
  undetected Antigravity be added with the default command and shows one detection state for both
  modes. Without agy, the Voice console shows the same missing-program text as for the other
  runtimes. The member settings hint and the sign-in refusal texts in English, Chinese and Japanese
  give the sign-in command instead of an install command, and neither they, the daemon's
  `antigravity_login_required` guidance nor the CLI help describe it as a separate sign-in for
  CCCC. The runtimes and Web guides, the CLI and feature references and the daemon IPC standard
  describe the new entry.
- The runtimes guide notes that in either mode an Antigravity member's conversation is in the
  user's Antigravity CLI conversation store, so `agy -c` or `/resume` in the same workspace may
  open it, and that with Antigravity CLI 1.5.25, when two terminals add turns to the same
  conversation, reopening it may omit turns from one of them.
- When an administrator's **Deliver now** for a paired-device member returns
  `delivery_in_progress`, the Web reads that member's recovery state once. If the Group, member,
  device source and generation still match and the device grant has ended, it shows "This
  member's pairing is no longer valid" with **View member** instead of the "already being
  delivered" error. Other recovery states, a failed read, a non-administrator or an explicit
  uncertain retry keep the original error. Opening a member from the Web also closes the
  recipient status dialog.
- `cccc update` on a pip installation gives the same stop-first guidance as `cccc update
  --check`, the Web and the terminal interface, and `cccc update --check --channel <channel>`
  prints the exact pip command when an update or channel switch is available. It used to print
  one fixed stable pip command, also for an rc request.
- `cccc status` labels the Group cell as the saved running flag (`saved: running` /
  `saved: stopped`) and member cells as `enabled` / `disabled`. While the daemon is running it
  points to `cccc actor list --group <group_id>` for the members running now.
- The context and daemon IPC standards no longer describe a `space_sync` field on `context_sync`
  results, which current results do not include. `group_space_sync` is unchanged.
- Web tests fail when a test makes a fetch request it did not mock, even when the application
  catches the error; the setup records only the method and path. The context-jump test gained its
  missing mock.

### Fixed

- Antigravity ACP put its separate-login instruction in front of every failed `session/new` or
  `session/load`, so a saved session that no longer loads, or a timeout, read as a login problem.
  Only agy's refusal for a missing login (code -32000 with the message "Authentication
  required") now becomes `antigravity_login_required`: the member is paused like a
  Qoder member without a login (queued messages wait, a message retry does not relaunch it and an
  explicit start retries), and Group start leaves it paused and continues with the others instead
  of failing and stopping the members it had already started. Chet reports the refusal as its
  start problem. Other failures keep their own errors, and a failed resume keeps its receipt.
- The member settings dialog showed the raw English error when **Save & Restart** met that
  refusal. It now shows the same command view with a Copy button as the error toast; the button
  depends on the error code, so another error that quotes the guidance (a failed rollback, for
  one) no longer offers it.
- Copilot 1.0.120 can draw its empty chat input as a shaded block with a lone `┃` bar instead of an
  empty `❯` between rules. CCCC recognized only the second, so such a member stayed at "waiting
  for the terminal" after the folder-trust prompt and its queued messages waited for a manual
  release. The readiness rule now accepts both and still holds input while the trust prompt is on
  screen.
- `cccc status` showed a member that exited right after starting as `[on]`; see the labels above.

## [0.4.67]

### Added

- Question cards take pasted pictures and files in the note box of a chosen option, the Other box,
  or the answer box of a request without options, shown in the composer's tray with thumbnail,
  name, remove and the full-size picture viewer. An answer with files uses the multipart route
  `.../reply-request/answer_upload`: the daemon runs `message_upload_preflight` with
  `operation: "answer"`, including the `client_id` replay comparison, before the staged files are
  kept, and the reply stores them as `data.attachments`. `reply_request_answer` takes optional
  `attachments` that must resolve in the Group's blob store (`invalid_attachments`); a replay
  matches only the same files, by `path` and `title` in order. Chet's unattended answer cannot
  carry files. An answer without files is unchanged. `CCCC_DAEMON_IPC_V1.md` gives the answer
  preflight its own argument block.
- An answer with files to a requester bound to a session on a paired device fails with
  `attachments_unsupported` before the answer is recorded; the card keeps the draft and the same
  answer without files is accepted. If the requester switches to a device after preflight but
  before the answer is written, a file already kept by the upload can be left without a reply
  referencing it.
- `actor_runtime_switch` accepts `target: {kind: "device", source_id, expected_source_revision}`,
  and `session_node_source_list` rows carry `source_revision`. Web **Switch runtime** and
  `cccc actor switch --session` select a connected session on a paired device for an existing
  member, which keeps its ID, generation, role, tasks, history, access state and default scope;
  the device directory is display metadata. The daemon checks alias, grant, revision, native
  conversation and runtime again under the device state lock through the Group write and requires
  a live receive path. Work confirmed unsubmitted stays eligible for the new session; accepted
  and uncertain deliveries are not replayed. A member whose title came from its previous device
  session takes the new session's title, also while that device is offline, as long as the hub
  keeps the previous session's last record.
- `cccc sessions node sources` lists connected paired sessions and their source IDs on the hub;
  `--include-offline` adds known sources on currently paired devices that cannot receive.
- Recovery state `device_access_ended` in `local_session_recovery`, only when readable persisted
  grant state shows the member's pairing was revoked, replaced or removed; a disconnect, an
  unavailable source or unreadable state stays `disconnected`. A new named Send or
  `request_reply` from an agent in the Group to such a member lists it in
  `send_recipient_advisories` with reason `device_access_ended`.
- A test holds the compact input schema of every built-in MCP tool to 4,500 bytes in the catalog
  and in both `tools/list` paths, ordinary and native session.

### Changed

- The recovery panel of a member on a paired device shows the steps on the device and how to
  select the session again, with no local command, and refreshes with a read only. A recovery
  POST for a paired source returns `refresh_status: "not_checked"`.
- The hub classifies failures before a device call: a member paused, switched or re-created after
  the offer is reported unavailable and offered again only when it still passes the daemon's
  delivery checks; memberships that cannot be read and an incomplete handoff fail with a reason
  the sender sees. These were recorded as uncertain before, blocking a later offer. Errors from
  the device call still leave the outcome unknown.
- The `cccc_task` description says that sending `notes` or `checklist` on update replaces that
  whole field and that a caller should pass the matching `if_task_rev`; the `cccc_message_send`
  description, ordinary and native, carries when to ask the user a question and the recipient
  advisories a result may carry. Thirteen parameter descriptions are shorter; shared descriptions
  are unchanged.
- The local sessions guide explains how direct-only devices recover after the hub's LAN address
  changes.
- The Dots setup instructions cover ChatGPT refusing to update an existing event task because
  another connection created it: the Dot is asked to stop, name the task (with its link when
  available) and tell the user that, if its old CCCC connection is no longer in use, they can delete
  it in ChatGPT, get setup instructions again and paste them into the same Dot. The approval
  sentence, the saved handler and claim behaviour are unchanged; the runtimes guide adds the same
  recovery.
- Keep refusals about one member name it as `Group title / member title`, with the ID where a
  title is missing, in the Web, the terminal interface and update errors. The Web restart
  confirmation adds **View member**, which closes Settings, selects that Group and opens the
  member once the Group's member list has loaded. The `remote_resource_unconfirmed` text names
  Dots and Grok members.

### Fixed

- In a Codex 0.174.0 native session, `cccc_task` and `cccc_message_send` showed no parameter
  descriptions: hub_id and the required group_id put their normalized input schemas at 5,224 and
  5,006 bytes, over the 5,000 bytes at which Codex removes every description. They now normalize
  to 4,292 and 4,265 bytes and keep all 20 and 17.
- The Web no longer closes its global event subscription after three consecutive stream errors;
  the realtime transport keeps retrying with its own backoff while the Group list is polled, so
  the global stream is ready when its connection reopens.
- A device publishes a session's identity, title and revision from the same lifecycle record and
  does not mark a session connected from a directory read that saw another conversation; a
  confirmed title could otherwise bind the other conversation.
- A question card and the composer each have their own picture viewer, so they no longer close
  each other's picture; the waiting list has its own, and a card closed elsewhere closes its
  picture.
- The restart preservation check refused every member whenever a Grok member still had a route
  saved before webhook delivery, which has no `transport`, even when the member had no
  unfinished work; a restart rebinds no route. Such a route is now an empty resource set when it
  is the member's only route, stored under its key with its current generation and a `revision`,
  the member has no unfinished canonical turn, and no non-revoked Grok connector has a Routine
  state for the member or a Routine map that is not an object. Webhook delivery and claims
  require the webhook transport, and retry requires a configured Routine. Other conflicting or
  mismatched routes are still refused with `remote_resource_unconfirmed` even when the member is
  idle, because work could reach the member after the final check. `CCCC_DAEMON_IPC_V1.md`
  states the rule.

## [0.4.66]

### Added

- The Group list starts with a **Waiting for you** entry showing the total of open requests to the
  user. It opens, in place of the workspace, the requests from every local Group the page can
  access, grouped by Group in the sidebar's order with archived Groups last. Each request uses its
  Group's message card and is answered with the same draft and write; **Show in chat** opens it in
  its Group's conversation, and the Group heading opens the Group. The Group behind the list stays
  loaded and its new messages count as unread. A Group's page is read only once the reply-request
  summary confirms open requests, and read again while the list is open when that Group's summary
  revision changes; a Group whose count is unknown, or zero after a failed refresh, gets one line
  with Retry. A refused page or status read drops the rows on screen, and rows kept after a failed
  read stay read-only until a first-page read succeeds. Links and created or imported Groups leave
  the list for their Group. The entry follows the option that hides **Waiting for you**
  indicators; with the sidebar collapsed, the total moves from the expand button to the entry.
- Web **Sound alerts** in Settings → Notifications, off by default and kept per browser in
  `localStorage`: an open private Web page plays a short sound for a new message addressed to the
  user, for all such messages or only reply requests, four short beeps for a request and two
  otherwise. One page per browser profile and origin holds the Web Lock `cccc-page-sound` and
  plays. Only that page keeps the global event stream open while hidden, without polling, and it
  refreshes the sidebar once when shown. The page checks playback before taking the lock. A click,
  key press, or **Test sound** can retry a blocked attempt. An `auth_required` stream error stops
  the sounds until the stream opens again. The page remembers up to 50 confirmed playback starts
  to reduce duplicate sounds on hand-over. Sound alerts are unavailable in exhibit mode and in
  Connect frames.
- Global event stream data marks chat messages explicitly addressed to the user with
  `user: "request" | "message"`, by the reply-request rules; messages from the user and source
  copies of cross-Group sends carry no mark. When a newly discovered Group's replayed ledger tail
  holds import markers (`group.create` with `data.imported=true`), replay starts at the last
  marker, so imported and copied Groups do not replay earlier messages. `CCCC_DAEMON_IPC_V1.md`
  describes the field.
- `cccc_message_send` accepts `reviewed_body` (`path` and the reviewer's `sha256`) in place of
  `text` for a new local Send to the user alone. The MCP port reads the file through the existing
  `cccc_file` scope, sends it only when its SHA256 matches, and checks the recorded event before it
  returns: a digest mismatch, a retry key already used for another body, recipient or Send shape,
  or a receipt that does not confirm the message is reported to the member. An empty author,
  `user`, `system` and names with surrounding spaces are refused before the file is read. Remote
  members cannot use it. `text` is optional in the schema; a Send without a question or
  attachments still needs `text` or `reviewed_body`.
- When a committed context write changes the coordination brief's `constraints`, the next
  delivery with room for it to each local native session member carries one line saying the team
  rules changed and naming the `cccc_coordination` call, with the Group ID, that reads them. The
  line never quotes the rules, follows any instruction-file line without displacing it, and never
  turns a Claude Monitor message that arrives whole into a preview. The change stays pending until
  a delivery carrying it is accepted; saving the same list again, or an empty list where none was
  set, is no change; after a daemon restart, only later changes are announced.
  `CCCC_DAEMON_IPC_V1.md` and `CCCC_CONTEXT_OPS_V1.md` describe it.
- A committed `context_sync` returns `task_revisions` when at least one directly targeted task
  survives, using the revisions in the resulting snapshot. Dry runs and writes with no surviving
  task targets omit the field. The `cccc_task` descriptions of `if_task_rev`, `notes` and
  `checklist` say the next guarded update can use it.

### Changed

- Repeated option prefixes like "A. A. Do it now" display as "A. Do it now", and a letter followed
  by a spaced dash ("A — Ship now", "B – Later") as "A. Ship now" or "B. Later", in the Web card,
  the answer receipt, the terminal status panel and IM. A dash counts only with a space on each
  side, so "A—B testing" stays whole. Stored text and receipt matching are unchanged.
- A request to show a message that arrives while its conversation is still taking its opening
  place now opens it with the jump that lands on it, instead of marking it where it first showed.
- `CCCC_CONTEXT_OPS_V1.md` says a replayed task create returns the existing task's current
  revision, so a client reads the current fields before a guarded update with it.
- At the top of a conversation, **No more messages** and "Earlier messages are not loaded in this
  view." are plain text instead of capsules.
- Fatal and closed realtime transport frames that carry a code reach a stream's error handler as a
  message event with `{ok: false, error: {code}}` data; frames without a code still raise a plain
  error event.
- Tests: the session-owner fixture now waits for the retired owner to release its lock, and CI
  gives the TUI lifecycle test a 60-second limit and logs its stages.

### Removed

- The Web's per-Group **Waiting for you** message filter, with its own page reads and the sidebar
  badge's shortcut into it. The **Waiting for you** list at the top of the Group list shows the
  same requests, and they stay in the Group's **All** view. A Group stored with that filter opens
  on **All** and keeps its sender selection. Each Group's badge is now part of its sidebar button
  and opens the Group. Requests in the open Group can still prompt you to turn on notifications.

### Fixed

- With a Connect remote Group shown, a notification click or a voice message source now leaves
  the remote Group the way choosing a local Group in the sidebar does, keeping the leave
  confirmation for unsaved files, and opens the message once its local Group is shown. Before,
  the remote Group stayed on screen; only the local selection and message window behind it
  changed.
  The notice offering to try an unavailable message again now closes when a remote Group is
  opened, as it does when switching local Groups.
- With a Connect remote Group shown, the page-wide drop handler no longer adds dropped files to the
  composer of the local Group behind it. With no Group shown, dragging files shows no drop prompt,
  and a drop asks you to select a Group.
- Saving the coordination brief in the Web no longer splits a constraint at an ASCII comma;
  constraints are split only at line breaks.
- A Claude member that CCCC runs now settles its turn as failed when Claude Code writes the
  synthetic API error message that ends a turn (`isApiErrorMessage` on the `<synthetic>` model).
  Claude Code 2.1.330 writes no `turn_duration` after it, so the member kept showing as working
  with a stale cancel target, and the next message was merged into the stuck turn and reported
  failed with the old error. Other error fields still wait for the usual turn-ending event. A
  member kept running through an update with **Keep agents running** gets the fix after a
  relaunch.
- **Enable notifications** no longer waits forever, as seen in an installed Edge app. When the
  browser leaves the permission request unanswered, the UI shows a hint after 4 seconds and lets
  the button be used again after 30 seconds; it rechecks permission after a change or when the
  window regains focus. Service worker registration, subscription and status reads each give up
  after 15 seconds with their own message.
- A local native session that moved between workspaces under the same instruction file was told
  about one change to that file again in each workspace, because each working directory kept its
  own record and a notice accepted in one did not update the others. The session is now the local
  registration in every directory. When a delivery
  carrying the notice is accepted, the daemon also advances that registration's records in its
  other workspaces, for the reported paths each of them reads, without rereading them.
  `CCCC_DAEMON_IPC_V1.md` describes it.
- A retried `tracked_send` (same retry key) whose caller-supplied `refs` already held a `task_ref`
  returned that earlier task instead of the task the call created. The replay now returns the
  tracked task's reference, which the daemon appends after any caller-supplied references, as
  `CCCC_DAEMON_IPC_V1.md` now states.
- On a question card, moving between options with the keyboard showed no focus mark: the radio's
  ring is drawn with a mask, which also hid its outline. The focused option's row now carries the
  outline; choosing with the mouse looks the same as before.

## [0.4.65]

### Changed

- A message opened from a notification, a link, the resource panel or a forwarded message's source
  lands in the live conversation when it is loaded and the current view can show it: **All**, or
  **User-related** for a message to the user. **Pinned**, **Waiting for you**, **Attachments**, a
  sender filter and a task's conversation give way to **All**, and the **Back to filtered
  conversation** banner no longer follows such a jump. A message whose whole row is already
  readable is highlighted in place without laying the list out again. A search result, **Show in
  chat** and **View message** still open under **Viewing a message** and offer a return to the view
  they came from.
- In the resource panel on desktop, showing one tab at a time (not **Side by side**), while an
  attachment tab is shown, the arrow keys and a sideways drag on a fitted image move to the
  neighbouring tab; full-screen previews step between the attachments of the same message the same
  way. The image follows the pointer, slides to the neighbour or springs back at either end, and
  steps without the slide when **Motion** is off or the system asks for reduced motion.
- In IM chats, a question card eligible for **Waiting for you** keeps its context, prompt and
  options and ends with "Answer in CCCC Web under Waiting for you." on all eight platforms. Other
  messages, requests without a question and questions whose text no longer matches keep their
  stored text. `Question::text` produces the same complete text as before;
  `Question::text_without_reply_instruction` returns it without the closing instruction.
- The setup help in **Settings → IM Bridge** and the **Request Key** steps match the form: fill in
  the credentials and connection details shown above and, on platforms that use a subscription
  command, send `/subscribe` (`@Bot /subscribe` on Mattermost) and approve the chat under **Pending
  Requests**. WeChat keeps its QR code steps.
- The Mattermost connector puts the bot mention before `/relay` in its replies too, as it already
  did for the other chat commands.
- Group settings show the Group's title in the dialog title, wrapped in full; the phone scope switch
  shows only **This group** or **This instance**.
- On narrow screens, the avatar and run type choices in **Add Agent** and **Edit Agent** take the
  width their labels need and wrap, and opening the initials editor or upload controls leaves the
  choices in place. Desktop layouts are unchanged.
- Setup hints, the `native_membership_missing` MCP error, the guides and `CCCC_DAEMON_IPC_V1.md`
  point to **Add Agent** with **Run type** set to **Native session** instead of the **Add existing
  sessions** tab removed in 0.4.63. Two unused translation keys are removed.
- The Reach administrator sign-in link warning says the link signs in as an administrator, works
  once and expires after two minutes. The message for changing slash-command visibility outside a
  Group says to open the tab from a Group.
- Some Japanese labels that were still in English are translated, the skill management panel uses
  the same word for blocking as the capability settings in Chinese and Japanese, the Voice Secretary
  **Ask** task type is translated, and the **Mixed** recognition language is labelled as
  multilingual in Chinese and Japanese.
- The English, Chinese and Japanese READMEs are short front pages with links to the website, docs
  and Discord, the website's screenshots, install, two ways to start and where to read more; a link
  to the latest release notes replaces the per-release section. The documentation home routes by
  task, and the Web UI guide explains how to create a task and send a message linked to it.
  CONTRIBUTING lists the Discord server.
- `/setup` in the terminal status panel and `cccc sessions enable` report "Version check failed:
  run `<app> --version` in a terminal" when the app's version cannot be read (the command fails,
  its output is cut off or holds no version) instead of "Native CLI version is unavailable". Setup
  stops before changing the app's CCCC integration or provider configuration.
- A new local Send or `request_reply` from an agent that names a native Codex member whose last
  receive registration on this computer ended with its session lists the member in
  `send_recipient_advisories` with the reason `native_session_ended`; `send_advisory` says the
  message was recorded and how to have the session receive again. A reopened conversation can be in
  this state until its first submitted message. It is not reported while the Codex integration is
  disabled or the source's access is removed, and `disabled`, `group_paused` and `group_stopped`
  take precedence. Delivery is unchanged; no delivery is attempted until the conversation registers
  again.
- Linux CI checks native sessions with Codex 0.173.0, Claude Code 2.1.334 and Kilo 7.8.40.

### Fixed

- Opening a message no longer shows an empty placeholder window while its neighbours load.
  Message-window requests have a 10-second timeout. If the message cannot be opened, the
  destination conversation keeps its reading position and a notice appears; for notifications, the
  notice offers a retry.
- Late window results, send receipts, leaving search and closing a diff no longer move you away
  from a newer message opening.
- Command names in the IM Bridge chat management hint no longer break inside a word on phones.
- Resource panel tabs reached from the keyboard show their whole focus ring.
- The two README screenshots stay side by side on phone-width GitHub pages.
- In the terminal status panel, a question under **Waiting for you**, its saved draft, task fields,
  checklist items, notes and a native session's title wrap between words instead of breaking
  inside them; a word longer than a line is still split without losing characters. Paths, IDs,
  URLs, commands and the reply editor keep their exact wrapping.
- On empty **Native sessions**, **Groups**, task list and **Waiting for you** pages of the terminal
  status panel, the key line lists only the keys that work there instead of keys that do nothing.

## [0.4.64]

### Added

- **Settings → IM Bridge** has a switch, on by default, that allows `/verbose`, `/relay`, `/pause`,
  `/resume` and `/unsubscribe` in chats; when it is off, every chat of that bridge refuses them
  without changing anything and points to CCCC. Each authorized chat shows its forwarding choice as
  a dropdown (**All messages** or **User only**) and a **Pause** or **Resume** button, backed by
  `POST /api/im/pause` and `POST /api/im/chat-management`; the IM status carries
  `allow_chat_management`.
- An **Attachments** tab beside **Pinned** lists every message with attachments in the Group's
  history, newest first, with previews and **Show in chat**. `ledger_search` accepts
  `has_attachments: true`.
- Member views show the state a terminal program reports for itself when no matching managed or
  hook state is available, naming the terminal as the source (`terminal_program_status` on
  `actor_list` rows and `actor.activity`; based on GitHub #244). The sign-in wait was checked end to
  end with Antigravity CLI 1.5.20 on Linux.
- The terminal view has a layout button that caps a page at the automatic layout, two side by side
  or one agent.
- When starting an Antigravity ACP session shows its sign-in error, the error stays until dismissed
  and offers the sign-in command with a copy key (GitHub #243).

### Changed

- IM configuration reads (`GET /api/im/config`, `im_config`) no longer return saved literal
  credentials and list the saved slots in `saved_secrets`. The Group projection (`group_show`,
  `GET /api/v1/groups/{id}`, the MCP `cccc_group` tool and Group write responses) omits `im` and
  `im_bridge`. Credentials remain in the Group's configuration under `CCCC_HOME`.
- Saving an IM configuration keeps a credential left empty only for the same platform and
  destination (the Mattermost site including its path, or the Feishu region); a destination change
  needs that platform's required credentials again. From the Web, only an instance administrator
  can set a new environment variable reference. **Settings → IM Bridge** no longer fills in saved
  credentials.
- The `mentions` and `to_user_only` relays no longer forward the record of a message the Group sent
  to another Group (a `chat.message` with `dst_group_id`), and that record no longer ends a
  bridge's processing feedback; `all` still forwards it.
- The terminal view again fits up to four agents per page, as a 2×2 grid from a 1121 × 721 pixel
  work area.
- Creating a task again from the same caller with the same `client_request_id` but a different
  title fails as `invalid_args` naming the existing task; tasks store
  `client_request_title_sha256`.
- `group_set_foreman` returns `runtime_retired` when assigning a new Foreman on a retired runtime;
  keeping the current Foreman stays allowed. **Make Foreman** is disabled for such a member.
- WebP images CCCC sends to DingTalk are converted to PNG first, recognized by their RIFF/WEBP
  signature, with bounded conversion (GitHub #241).
- The `cccc_message_send` description says that `dst_group_id` alone selects a Group on the same
  instance, and the Discord guide matches the current Developer Portal.

### Fixed

- The **Back to latest** button no longer lands on the message scrollbar.
- The **Allow bridge settings commands in chats** and **Check for updates automatically** switches
  and each IM chat's **Pause** or **Resume** button keep keyboard focus while saving.
- Save and start failures in **Settings → IM Bridge** show for every platform.
- On phones, the controls of an IM chat row wrap instead of running past the screen edge.

## [0.4.63]

### Added

- Supported official installations check for a new release about once a day while the Web service
  runs and show a notice in the Web (**View update**) and the terminal interface (`/update`);
  nothing is downloaded until you choose to update. Turn the check off in **Settings → This instance
  → Update** or with `CCCC_DISABLE_UPDATE_CHECK=1`.
- Qoder CLI (`qoder`, 1.1.101 or newer) and Mistral Vibe (`vibe`, 3.1.5 or newer) runtimes, each in
  its own terminal or as a managed ACP session, with the runtime's auto-approval requested by
  default. Actor responses can carry the read-only `runtime_confirmation_pause_reason`
  (`qoder_login_required` or `vibe_credentials_required`).
- Search is a mode of the message area with **Today**, **Last 7 days**, **Last 30 days**, **Custom
  dates**, **To** and **Task** filters, result navigation in the conversation and highlighted terms.
  `ledger_search` and `ledger_window` accept `kind=messages`, also available as `cccc ledger search
  --kind messages`.
- **Make Foreman** in a member's settings while the Group is stopped, backed by the daemon operation
  `group_set_foreman` and `POST /api/v1/groups/{group_id}/foreman`.
- Failed or ambiguous `runtime.delivery` receipts may carry a stable `reason_code`, and recipients
  in `obligation_status` may carry `delivery_reason_code`; the Web explains common failures and next
  steps in English, Chinese and Japanese.
- On a phone, swipe sideways over an attachment to move between the attachments of a message; on a
  desktop, drag an image shown at fit size sideways to do the same.
- The daemon's ping advertises `actor_avatar_update`.

### Changed

- Keyword search matches every whitespace-separated term as a case-insensitive substring of message
  or notification content; field names, envelope IDs, sender and recipient metadata and quoted text
  no longer match. Agents' `cccc_message_history` with `query` matches the same way.
- The interface moves to a warm paper-and-ink palette with proportional type. Selections, tabs,
  statuses and notices each use one look; desktop controls use two default sizes; Settings pages
  read as grouped blocks. At widths of 768 px and up, the sidebar's dot texture frames the window
  and the messages and right panel sit in it as flat sheets.
- Adding and editing an agent share one **Run type** picker and an **Advanced** section grouped into
  **Launch**, **Capabilities** and **Runtime Profile**; the runtime picker sorts by name. The
  **Delivery**, **Messaging**, **Transcript** and **Developer** settings save only after a change.
- In desktop chat, typing after a click in the message area goes to the composer. The send-key
  choice also applies to the answer box of a reply request and to Chet's composer.
- Skills and MCP share the capability center's **Library**; **Needs setup** appears at the top of
  **Recommended** when an item needs attention.
- Automation rules and snippets open inside Settings, unsaved edits are protected, and switching a
  rule's action keeps its schedule. A repeating rule with an operational action now opens with its
  saved schedule and a notice instead of being switched to a one-time run.
- Local stdio MCP servers inherit a limited set of daemon variables plus the recipe's
  `required_env`; new installations keep `{NAME}` in package arguments literally.
- Kimi Code members using the default command start the terminal with `kimi --auto`; ACP sessions
  follow the command's own setting.
- A task's assignee and handoff must be a Group member or `user`. An `indexed` capability can be
  enabled explicitly by ID; importing it does not enable it, and a dry-run import reports
  `would_enable`.
- After a change of Foreman, for Sends addressed only to the Foreman, a settled attempt for a
  previous member prevents the first automatic delivery to the successor. A former Foreman's
  catch-up skips messages that matched it only through Peers and were sent during its recorded time
  as Foreman; a receipt of its own keeps the usual rules.
- Chet's gear opens its **Runtime** tab, and **Message notifications** is now **Call
  announcements**.

### Removed

- Cursor CLI (`cursor`) is retired: CCCC no longer discovers, sets up or launches it. Saved members,
  Runtime Profiles and Chet or Voice Secretary settings keep their values; choosing it anew,
  enabling such a member, starting it or delivering to it explicitly returns `runtime_retired`, and
  `group_start` reports skipped members in `skipped_retired_actor_ids`. A Cursor process kept
  through the update can still answer a pending request and be stopped.

### Fixed

- Managed Remote Access tries to reconnect after a computer restart; an old helper record that
  points at a process number another program has taken no longer blocks it.
- An offline Group whose members are all sessions opened in your own terminals says where those
  sessions resume.
- On Windows, new Grok sessions for managed members, Chet and the Voice Secretary use the ordinary
  drive path, so Grok's own terminal can find them (GitHub #239); verified with Grok Build 1.0.96.
- Restoring a failed send in a task view works when the composer holds only the automatic task
  prefix.
- The terminal interface shows **waiting for terminal** for a member stuck at its startup input
  after the same 8-second grace period as the Web, and at once when the runtime needs a manual
  release.
- A headless member's raw trace names each session state in your language.

## [0.4.62]

### Added

- Task IDs written in message text, such as `T98`, link to the Group's task: hover for its title
  and status, activate to open its details; finished and archived tasks are dimmed. IDs in code,
  links, paths and messages copied in from another Group stay plain.
- Type `#` in the composer to pick a task; the task ID is inserted as plain text. Known task IDs
  are tinted while you type.
- **View conversation** in a task's details filters chat to that task's messages and their reply
  context, searching the Group's full history through the new optional `task_id` filter of
  `ledger_search`.
- Member avatars: the runtime icon, an initials badge on one of eight palette colours, or an
  uploaded image (PNG, JPEG, GIF, WebP, BMP, AVIF or ICO, at most 2 MiB; SVG refused). Agents on
  this instance can change their own avatar with `cccc_actor_avatar` or `cccc actor avatar`; the daemon operation
  is `actor_avatar_update`. In the Edit dialog, **Save** applies new initials when nothing else
  changed and otherwise asks you to apply them first.
- Message audio clips with a known duration get a seek bar and an elapsed/total readout.

### Changed

- Removing a member closes the unanswered parts of the local reply requests it sent in that
  Group (`requester_removed`), and the removal confirmation says so; waiting questions left from
  earlier removals offer **Close**.
- With unattended mode on, an administrator's sidebar badges separate requests that need you from
  requests Chet is handling (`include_chet_breakdown` on `user_reply_requests_summary`).
- Chet start failures report Hermes setup, start timeouts and other failures in plain language;
  late results from a runtime you switched away from are ignored.
- **Add Agent** puts **CCCC managed**, **Web Model** and **Add existing sessions** in top-level
  tabs; Agent settings are reorganized with one collapsible **Advanced** section.
- The terminal view shows up to two terminals at full height per page and hides the composer
  while keeping its draft.
- The sidebar shows running, idle, paused and unknown status in a small line under the Group name,
  with larger names and even spacing; the collapsed rail fades stopped, offline and paused Groups.

### Fixed

- The in-panel close control for Resources, Workspace Files and Presentation returns keyboard
  focus to its desktop toolbar button; Escape in Resources does the same.
- Dragging to resize the composer works again, including after reloading on the terminal view.
- Chet no longer opens a second scroll area that could hide the composer.
- Fixed a navigation error when Chrome had already reached the requested URL.
- Long Japanese settings choices and the Copy Groups file label wrap on narrow phones.

## [0.4.61]

### Added

- **Sessions on another computer** (experimental): pair a computer from **Add Agent → Add
  existing sessions → Pair a computer** and run the copied `cccc sessions node connect` command
  on it, with the one-time ticket. Its Codex, Claude Code, Pi and OpenCode sessions registered
  with CCCC on that computer appear in the same list under that computer, keep their own application, account, files and approvals, and
  exchange text with the Group they were added to. Direct pairing uses UDP; relay fallback is off by default and needs
  Remote Access with an HTTPS public address. **Settings → This instance → Session access** lists paired
  computers, with revoke and stop receiving. Both computers need v0.4.61. The hub's hello reports
  the runtimes it supports, and remote Pi and OpenCode Group calls pass `hub_id`.
- When a member accepts a **Send + Reply** handoff from another member and does not answer in
  time, the sender also gets one reminder listing the handoffs that became overdue in that check.
- Chet's entry asks for attention when Chet waits for a permission or its Claude Code runtime
  waits for workspace trust.
- Direct Group connections can create permanent, reusable invitations; each requesting Group
  still needs approval.
- Read-only terminal windows follow the controlling window's size when the session reports size
  updates, and smaller windows can scroll to see the rest.

### Changed

- Adding running sessions moves from the sidebar's **Connect sessions** entry into a Group's
  **Add Agent → Add existing sessions** and **New → Create from existing sessions**. Removing
  and restoring sessions and managing paired computers move into **Settings → This instance → Session access**,
  where sessions can also be checked again.
- Each row of the existing-session list shows the application, title and path. A session that
  cannot receive is marked **Unavailable to receive**, with the reason when CCCC can confirm it.
  Sessions never checked no longer carry a diagnostic note.
- A native foreman reading a member's terminal reads the member it asked for.
- Common delivery and shutdown errors show guidance in English, Chinese and Japanese with the
  original error code. **Unattended on** has its own row in Chet's entry. The Group list shows
  the status symbol at the end of each row.
- `cccc setup` without `--runtime` only reports how each runtime connects and what explicit setup
  would change; it writes nothing.
- Members that run `copilot` directly get CCCC's MCP server as a launch option, so CCCC no longer
  checks or repairs the `cccc` entry in the user's Copilot configuration. A wrapper command still
  needs a working MCP entry of its own.
- Native terminal members that run `agy` directly turn off Antigravity's feedback survey for that
  session only, unless their command already passes `--settings`. CCCC no longer writes this
  preference into the user's Antigravity settings.
- The FAQ explains how to remove the MCP entries CCCC wrote.
- The Web server compresses responses with gzip instead of Brotli. In Linux tests, loading the
  same Web UI files left much less extra memory in the daemon, with about the same amount of
  response data.
- In the expanded sidebar, Group list rows keep the status symbol, pending-reply count and ⋮ menu in fixed columns; running
  Groups show a monochrome triangle, the connection count moves into the ⋮ menu, and the sidebar
  can be dragged down to 200 px. **This computer** and **Other computers** in the existing-session
  list switch between the two lists.
- Settings hints say **This instance** where they meant this instance's settings.
- Linux CI checks native sessions with Codex 0.172.0, Claude Code 2.1.332 and Kilo 7.8.32.
- Building from source needs Rust 1.91 or newer.

### Fixed

- On a fresh home where Antigravity's first-run setup is not complete, a new member's first
  messages wait until setup is finished and the chat input box is visible, instead of being typed
  into the setup screens (#237).
- Choosing the wrong file type for a branding image, or a file that is not a ZIP or has no Group
  copy manifest, names the accepted formats or the **Export Group** button in English, Chinese and Japanese.
- Presentation files, avatars, branding images, Group copy packages and chat attachments over their
  size limit say they are too large instead of showing a parse error.
- A session bound to a member that passes another member's ID to `cccc_headless` gets an error
  for reads and writes instead of silently using its own state.
- On Linux and on Apple Silicon Macs running the native arm64 build, CCCC retries reopening an
  agent window within a ten-second window if the shared browser refuses the connection or a new
  window after its last window closes. Verified on Linux.
- Only reminders CCCC itself sent count as reminders.
- An expired Pi interaction no longer shows in the control panel or blocks new ones.
- A preview shortened for a native notification ends with "…".
- Developer diagnostics and log loading follow the saved developer setting.
- On Windows, each daemon readiness check during startup is bounded by the startup deadline.

## [0.4.60]

### Added

- **Unattended** mode (experimental, off by default): an instance-wide switch in Chet's title
  bar. While it is on, each new message a member of a Group on this instance sends to the user
  with Send or Send + Reply also goes to Chet,
  which can reply, answer the user's question cards (recorded as Chet's answer on the user's
  behalf and closing the card everywhere), or point out a risk. Chet's history shows each copy;
  Chet's entry asks for attention when its Runtime is not ready. New daemon operations
  `unattended_get` and `unattended_update`; `cccc_message_reply` takes a structured `answer`
  for Chet in this mode.
- Each browser can choose **All messages to me** or **Only when a reply is requested** in
  **Settings > Notifications**. Both options include messages requesting a reply or
  decision, including choice cards.
- When CCCC has the evidence, the recipient list says whether a message was **Written to
  terminal (execution unconfirmed)** or **Accepted by the runtime**, and can show why an
  undelivered message is waiting. **Show recipient status** in a plain message's action menu
  opens it; the list refreshes each time it opens and offers **Send now** for eligible deliveries.
  `cccc ledger search --with-obligation-status`, and an agent reading one visible
  message with `with_obligation_status`, see the same delivery facts, projected by direction.
- In developer mode, `debug_snapshot` reports ledger-index cache counters and, on Linux, the
  daemon's process memory.

### Changed

- Switches have a smaller knob with a margin and keep the track's color, so on and off are told
  apart by the knob's side and fill.
- A delivery that can still be retried, including one hitting a full delivery queue, shows
  its waiting reason instead of failing; **Delivery failed** is kept for final failures. Mail
  the member has already read is not shown as waiting.
- For a member kept running by its session process, Start, Stop, Restart, New session,
  Remove and enabling or disabling it first check that CCCC can reach that process; if the
  check fails, the request is refused before any state changes.
- OpenCode members keep an `OPENCODE_CONFIG_CONTENT` configuration inherited from CCCC's
  environment; a member's own setting still wins.

### Fixed

- While CCCC is running, if one of two session owners stops responding, new messages can
  still reach running members whose healthy owner CCCC can verify, and those members can be
  stopped individually. Managed and DeepSeek members kept running from v0.4.59 need a
  restart of that member. Resending an older message and views that read the whole Group
  can still wait for the unresponsive owner. An owner already unresponsive at startup can
  still fail startup.
- Messages not yet handed to the runtime, or known not to have been submitted, during a short
  disconnection are delivered when the member is back. A partial terminal write stays
  unconfirmed and is not replayed automatically.
- Stopping one member no longer marks the whole Group stopped when another member's process
  is briefly unreachable; input for a just-replaced terminal is not typed into the new one.
- Uploaded SVG attachments up to 4 MiB preview; on a phone, closing the last resource tab
  closes the panel; DeepSeek setup reports the managed-session mode.

## [0.4.59]

### Added

- On Linux and native Apple Silicon Macs, CCCC can restart or install a compatible update
  while managed agents keep running. Choose **Keep agents running** in **Settings > This
  instance > Update** (**Update now** or **Restart CCCC**), **Keep agents; update** or **Keep
  agents and restart CCCC** in the terminal interface, or run
  `cccc daemon stop --keep-agents` and `cccc daemon start`. CCCC reconnects to the same
  processes with their terminal and output, and reports which members it found, restarted
  or could not confirm. The first upgrade from v0.4.58 still stops managed agents.
- Web and the terminal interface check for a release only when asked, and can update a
  website installation in place, or restart CCCC into a locally rebuilt executable.
- A full-screen viewer steps through the attachments of one message; task details open
  beside the board on larger screens.
- DeepSeek members run on the official Harness developer preview `0.2.2-rc.5`; generic ACP
  members show tool activity.

### Changed

- `cccc daemon stop` says which agents it stopped and names any it could not confirm, with
  a next step that works: run it again after a plain stop, or the review command after a
  stop that kept agents.
- OpenCode decides from its own settings whether a message joins a running turn; a Group
  request to Chet that waits more than ten minutes is reported as not sent.
- A start that begins a new conversation instead of resuming says so.

### Fixed

- A message sent while CCCC briefly could not reach a member's session owner is delivered
  once the owner answers, in order, without another message.
- A confirmed local command such as `/model` in a managed Claude Code terminal no longer
  shows the member as working.
- Environment values that are not valid Unicode no longer crash CCCC; a `CCCC_HOME` too
  long for the daemon socket is reported with a workaround.
- Managed-member failure reasons are no longer masked when they only resemble an inherited
  environment value; delayed activity snapshots no longer replace a newer turn; a member
  reading another member's agent state gets that member's state.
- Fewer idle writes and lookups: browser members skip unchanged Group writes, member status
  shares one owner snapshot per round, and two mid-sized ledger indexes stay cached when
  switching Groups.
- The Windows CLI reserves enough stack to start in debug builds.

### Known limitation

- With two session owners after a keep restart, one owner that stops responding blocks new
  messages and individual stops for members of the other until it responds again.

## [0.4.58]

### Added

- Markdown attachments, and Markdown links opened in the page, switch between the rendered
  view and the unchanged source without downloading again, with the **View source** /
  **Preview** control that workspace files already have. The control sits in the title bar
  of the resource panel, of each side of a split view and of the preview dialog, so a
  document gets no extra toolbar row.
- HTML attachments, Group HTML files and HTML from `raw.githubusercontent.com` or
  `gist.githubusercontent.com` open as a static document preview. Scripts do not run, form
  controls are disabled and external resources are not loaded; inline styles and embedded
  images are supported, and the page follows only web, mail and in-page links. An
  attachment has no directory, so its relative images, stylesheets and sibling files are
  not resolved. HTML up to 20 MiB previews in full, embedded images included, and
  **Files** previews HTML over its 1 MiB editing limit the same way, read-only.
  **View source** shows the first 1 MiB. Larger HTML shows only that source, with a
  notice, instead of a broken page. Wide slides stacked in a centered column start at the
  left and scroll sideways; pages keep their own size and are not scaled to fit. Panel tabs restored
  after a reload keep the HTML kind.

### Fixed

- The keys in an attachment's title bar share one size with the **Files** toolbar, and the
  download key no longer sticks out of the bar.
- On a phone, the empty composer at rest keeps attach, the template button, the input and
  voice on one row; the template button no longer drops to a second line. **Send** returns
  with the full layout when the input is focused. A send in flight keeps the full layout,
  so its progress and **Stop waiting for upload** stay visible if focus leaves the
  composer during an upload.

## [0.4.57]

### Added

- Quick replies of your own, in one list. Settings › Quick Replies keeps up to 24 replies in
  your order, the four default ones included, each with a name and a text sent exactly as
  written; add, reword, reorder or delete any of them. A default reply's unchanged name or
  text follows the interface language, a changed one stays as written, **Restore default**
  puts it back, and a deleted default can be brought back at the end of the list. A
  message's quick reply menu sends one at once; the composer's template button opens the
  list above the input, near where you are typing, and inserts one at the cursor to edit
  before sending. The daemon keeps one list per signed-in user, so other browsers and phones
  signed in as that user see the same replies; a browser on this computer that is not
  signed in has its own.
- The operations guide lists what a daemon restart keeps and what it does not, with a
  FAQ entry pointing to it.
- `cccc_bootstrap` recovery includes the Group brief's last update time
  (`coordination_brief.updated_at`), so an agent resuming work can see that a brief is
  old. It is omitted when the brief has no recorded update time.

### Changed

- Reading a parent task through MCP keeps the parent's full details and returns its
  subtasks as summary rows. Read a subtask by its own ID for its notes and checklist.

### Fixed

- Enabling a capability or calling an external tool no longer holds up other operations
  while it waits for the external service. Superseded preparation cannot reverse a later
  disable, and an old call cannot restore a changed binding or installation. Already
  admitted external calls are never automatically replayed.
- A cron automation rule that already owes a run, for example one enabled again after
  missing its time, reports that run as its next fire time instead of the following
  occurrence, as interval and one-time rules already did. The Web labels that time as
  pending. The missed run still fires once.
- The capability page's Enabled count covers all matches of the current search, like the
  Skills, MCP and Packs counts, instead of only the page on screen. `capability_overview`
  returns `enabled_count`; the standard now also documents `kind_counts`.
- MCP recipes that declare `command` as a string or argv array, or a fallback command
  without a package identifier, install as the published contract describes. A string
  names one executable and is never split by a shell; arguments need an argv array.
  Malformed command fields are rejected before the catalog changes.
- ChatGPT Web members treat `local-chatgpt:` conversation URLs as provisional, like
  `WEB:` ones, and a conversation moved into a Project keeps its binding and delivery
  receipts (#226, #227).
- On Windows, background process constructors now share a no-console-window
  default, covering the Codex app-server and delivery helper reported in #228,
  managed Claude launchers, Reach helpers and process checks, Git scope detection,
  and runtime preparation. Standard streams, timeouts and ownership are unchanged;
  interactive terminals, foreground maintenance and detached daemon startup retain
  their policies. Production Clippy and entry-point checks catch bypasses, with
  explicit reasons for exceptions. The runtime library and its Windows tests
  were checked for a Windows target on Linux; Windows-only daemon and CLI
  branches will first be compiled in Windows CI. This release has not been run
  locally on Windows; the reporter's Codex/Windows Terminal check remains needed.
- Chet on OpenCode: a message or member result sent while Chet is busy waits for the
  current turn and goes to Chet's own session as its own turn, instead of being typed
  into Chet's terminal, where after `/new` it reached another session and held up later
  Group messages to Chet (#229). Voice delegations during a call are unchanged.
- The documentation home page's getting-started button links to the page's own address,
  so opening the link directly no longer returns 404.
- Web slash commands for capability tools pass their arguments to the tool. They were sent
  under a field the daemon does not read, so the tool ran without them.
- The chat composer keeps the highlight of a later @mention when Undo restores a
  replaced or deleted selection. Who receives the message was not affected.

## [0.4.56]

### Added

- CCCC ships a short recommendation list: 10 skills and MCP servers in four work
  groups, each listed only where we produced a representative result with it. Each
  has its reason (what that result showed and its limits), notes on when not to use
  it, verification records (level, outcome, date, build and path, failed checks
  included) and, for MCP servers, where it runs, how it signs in and what it needs.
  Release-owned entries are read-only, change with CCCC versions and are never
  installed or enabled automatically. An entry is a primary only where a trial
  showed a gain; this release has one, Exa.
- The capability page has a Recommended view by work group. Each entry shows a status
  for the Group's members, and its details show the reason, each member's status and
  why, verification, where it runs, sign-in and requirements. Enable for Group is
  offered when some member can use the entry, or might; the MCP and Skills lists show
  the same status and action for recommended entries.
- `capability_overview` and `capability_state` project each member's availability
  (`compatible`, `needs_setup`, `unsupported`, `unknown`), enabled scopes, blocks and
  pending preparation, with localized names and reasons; `capability_search` adds a
  `for_you` summary for the calling member.
- Managed members can use remote MCP servers that need a Bearer token from their own
  private settings or linked Profile. Recipes reference the environment key, never
  the value; enabling for a Group records intent only and uses no member's token.
  Native sessions and Web model members have no member-token route.
- An administrator can update an installed MCP server's recipe for all Groups from
  CCCC Web, after previewing it and confirming the scope. A failed update keeps the
  previous installation; agents cannot update recipes.
- Recommended entries carry CCCC's notes (`avoid_when`, `gotchas`,
  `requirements_summary`) alongside skill text, MCP preparation results and
  structured external tool results, including results with `isError: true`; a
  transport error carries none.
- `cccc_bootstrap` lists the recommended entries an agent might use, one line each
  with its role, exact ID and first use case, marked when applicable `enabled`,
  `discovery pending`, `check requirements` or `setup required` (with the
  requirements summary); blocked and `unsupported` entries are left out. The section
  stays within 24 entries and 3,072 bytes of compact JSON and counts the entries it
  leaves out.
- When a client connects, CCCC's MCP server returns a short fixed note: CCCC offers optional skills
  and MCP servers for named kinds of work, and an agent can browse the recommended ones or search
  with `cccc_capability_search` and should read an entry's limits before enabling it. The MCP
  `initialize` result and the Web model connector's `server/discover` result carry it; Voice
  secretary task sessions, which cannot see those tools, do not. Clients decide whether to show it
  to the model.
- `cccc_capability_search(recommended=true)` lists the recommended entries for the calling agent, at
  most ten, without guessing a word: blocked entries and entries it cannot use are left out, entries
  that need setup stay with their requirements, and a query narrows them. Without the argument,
  search is unchanged.

### Changed

- `capability_search` returns summaries without skill text or full tool schemas;
  `cccc_capability_use` returns a skill's full text. `capability_overview` returns
  skill text only for the self-proposed skill editor.
- Help points agents to browsing the recommended entries with
  `cccc_capability_search(recommended=true)`, or to `recommended` in bootstrap, when a capability
  could fill a gap or improve quality or efficiency, and to keep their own tools when the added
  option does not help. Help and the `cccc_capability_search` description say to search by a name or
  one short word, since every space-separated term must appear in an entry; the description also
  names the kinds of work the recommended entries serve. The `cccc_capability_use` description says
  what a capability is and that it takes an exact ID or an unambiguous tool name.
- Remote and local MCP servers use the official Rust MCP SDK 3.9.0. HTTP servers may
  answer with JSON or SSE; an expired session is not reinitialized and a call is not
  replayed. A local server's handshake and call share one deadline, and errors keep
  up to the last 8 KiB of its stderr with known credentials and declared
  environment values redacted.
- A tool result with `isError: true` no longer marks a binding verified.
- HTTP(S) source links are projected without user information, query or fragment.
- Claude Code sessions that CCCC starts turn off CCCC's own Claude Code plugin in
  their session settings; user and project plugin settings are unchanged.
- **Open Capability Center**, in Settings → **Capability Governance** and on a Group's
  **Skills** tab in **Project Context**, opens the Capability Center over the current page
  instead of in a new browser tab. Closing it, with its close button or Esc, returns to that
  page, which then reloads its list. The `/ui/capabilities` address opens the main page.

### Fixed

- CCCC closed a local MCP server's input right after sending its requests, so a call
  could end before the server answered; input now stays open until the answer or the
  time limit. Errors also left out the server's error output.
- Remote MCP servers that answer with SSE, or require clients to accept it, could not
  be used.
- Importing a skill kept only the first 2,400 characters of its text; imported skills
  now keep their full text up to 2 MiB.
- The capability page filtered the daemon's search results again with a narrower
  rule, treating the whole query as one string over fewer fields, so some matched
  entries disappeared, such as those matching several words in different fields; it
  now keeps the daemon's matches for the same query.

## [0.4.55]

### Added

- A workspace can use a Markdown file in its project as its Backlog. Tasks now has
  a Tasks | Backlog switch for reading, adding, editing, moving and closing entries,
  and for starting work from an entry. The file remains the source of truth;
  existing-entry writes check its file hash and reject stale edits. Linked tasks
  retain their source without writing CCCC task numbers into the Markdown file.
  A task's result can be written back to its entry, and finishing a task asks for
  a source update without automatically closing the topic. Creating BACKLOG.md
  in a Git project excludes it locally by default, without changing .gitignore.
  Tasks still works without a Backlog file. The read-only exhibit does not expose
  the Backlog.
- The `cccc_backlog` MCP tool and daemon Backlog operations expose the same
  workspace-file workflow. Task create and update accept an optional Backlog
  `source`; the daemon owns permissions, file-hash checks and partial-write
  reporting.
- `cccc ledger search` exposes the daemon's existing sender, recipient, time,
  kind, text and cursor filters. `cccc actor new-session` exposes the existing
  action that restarts a member with a new session instead of resuming its saved
  conversation. Both commands return the daemon's result and report its errors.

### Changed

- A native member's own exact message-history read no longer repeats the full
  Group rules immediately after they have been given. They are included on first
  use in a conversation, after a reported context compaction, when the rules
  change or after a UTC hour boundary, unless an accepted delivery already
  carried them. Further self exact reads use the receiving-context header.
  Reading on a member's behalf still returns the full rules without marking
  them as given. The record is kept in daemon memory, so restarting the daemon
  can repeat the rules. Claude's pointer notices now mention instructions only
  when due.
  This changes neither message delivery nor read acknowledgments.
- The member protocol, task tool descriptions and help now explain when to track
  requests and commitments as tasks, and when to keep deferred issues or ideas
  in the configured Backlog. A task's completion follow-up distinguishes its
  outcome from whether its source topic is finished. Tool descriptions also
  clarify caller identity and the retry keys accepted for local sends.
- In the Web Tasks section, the former Working summary block is now Coordination
  brief, and its text field is Project background. The English, Chinese and
  Japanese labels, refresh hints and save controls follow those names. Editing
  hides the repeated saved goal, focus and refresh note above the form while
  preserving the draft. On narrow screens, the time and save controls wrap as
  groups instead of breaking within a word.
- Markdown pinned to Presentation renders Mermaid diagrams, as the Files preview
  of the same file already does. The existing enlargement and Escape behavior
  applies; the Voice Secretary's live draft is unchanged.

### Fixed

- A change to launch PATH alone no longer necessarily discards a saved managed
  conversation. Claude, Pi and the Copilot, Devin, Cursor, Kimi Code, Auggie,
  Kiro, Hermes and Droid ACP adapters can recognize that case when both receipts
  contain the complete launch-fingerprint split introduced in 0.4.54. Other
  identity changes and older receipts retain the existing rules. Pi and ACP
  start with the new PATH. Claude resumes the saved session only when its lookup
  finds no live job; a live job keeps its old PATH, so CCCC leaves it alone and
  starts a new conversation. A failed resume still reports failure rather than
  silently starting fresh. This restores conversation selection, not a running
  turn across a daemon restart.
- Task dependencies stop blocking once all their referenced tasks are done, or
  archived after completion. Missing or unfinished dependencies still block,
  and reopening one blocks again. The read-only `open_blocked_by` projection is
  used consistently by the board, task summaries, attention filters, bootstrap
  and TUI; stored `blocked_by` relationships remain intact. A task that has
  already entered execution cannot be deleted by first moving it back to planned.
  The assignee picker now includes Group members even if they have not reported
  a working state or been assigned another task.
- A running headless process without an authoritative turn observation reports
  unknown rather than an invented idle state and duration. Managed-session and
  Dots observations still take precedence, and a paused Group remains paused.
- Failed managed deliveries that exhaust their retry budget retain an explicit
  `retryable: false` result. Automatic recovery no longer resets those deliveries
  and claims them again; an explicit delivery request can still retry them.
  Older failed receipts without the flag keep their existing behavior.
- The MCP message-send retry key now selects the daemon's existing replay for
  local and same-instance cross-Group sends too. Reuse a key with the same
  arguments; it does not turn a changed message body into a new send. Connect
  message and file sends reject unknown top-level arguments before acceptance
  or file handling, matching the validation on other message writes.
- Configuring an already active ChatGPT or Grok Web connector no longer replaces
  its credential. Creation returns the existing connector without its secret;
  replacing the credential requires explicit rotation. Rotation preserves the
  conversation pairings and Dots state and returns the new secret once.
- Retrying ChatGPT pairing can clear CCCC's own unsent setup message after an
  interrupted attempt. It does so only when the focused composer still contains
  exactly that setup message, one valid pairing code and no attachment. Other
  drafts and attachments remain untouched, and a failed read-back stops the
  attempt. Browser command replies also preserve non-string command IDs.
- A repeated Dots wake that already completed is reported as idle instead of
  incorrectly claiming a turn is still in progress. Checks for unfinished work
  and the completion cleanup window still take precedence.
- Interrupting a managed Claude turn sends the required nullable `terminal` and
  `mux` attach capabilities before Escape. Claude Code 2.1.317 rejected the
  earlier incomplete capability object, so the turn continued instead of being
  interrupted. A refused attach does not send Escape.
- The project-context view, including Tasks, refreshes after changes from another
  tab or member.
  A timer callback previously invoked `clearTimeout` without its Window receiver
  and could leave later updates unseen until the panel was reopened. Backlog
  entries use task-style rows, with linked tasks opening independently. Group
  creation quick picks are translated and stack on phones. A Group without a
  project folder explains why AGENTS.md is unavailable instead of offering a
  Create action that cannot work. Segmented controls size their options to the
  labels so touch-screen minimum widths do not clip an option. English labels
  are consistent: Edit agent, Documents in the Voice Secretary, and New session
  in the agent menu, page and failed-resume hint.
- Build fingerprints are generated at the CLI, Web and MCP entry packages
  instead of invalidating core and all its dependents whenever a workspace Rust
  source changes. Each executable registers its compiled identity; a library
  without a registered identity reports none rather than reading the current
  checkout as if it were the running build. Web and MCP libraries can still
  rebuild when their package fingerprint changes.

### Removed

- Coordination notes: the Web Coordination log tab, `cccc_coordination`'s
  `add_decision` and `add_handoff` actions, the `coordination.note.add` context
  operation and the two note lists in context/bootstrap recovery. Removed
  actions fail as unsupported and the operation fails as unknown. Existing
  stored notes stay in the context file, including through task/brief writes
  and migration, but are no longer projected to clients. The coordination brief
  remains available. SDK callers must remove the retired note helpers and
  result-field dependencies when upgrading the SDK with this release.
- The unreachable capability-source-instance view and its unused result/request
  fields, along with two unused message fields. A browser tab opened before the
  upgrade can still send the removed cross-Group reply field and receive
  `unknown_arguments`; reload the tab before retrying.

## [0.4.54]

### Added

- A managed agent that starts a new conversation although one was saved now leaves a record. Until
  now the saved conversation was replaced without a trace when the agent's runtime, command, model,
  workspace, launch settings or launch environment no longer matched it. The agent's page shows a
  small information mark after its status; hovering over it or selecting it gives the time of the
  record and the compared settings that had changed. For managed Claude and Pi agents and for ACP
  agents other than Antigravity, a changed launch `PATH` and a changed CCCC program location are
  named separately from the other launch settings when both the saved record and the new one contain
  that detail; a record saved by an earlier version does not. CCCC also attempts to write one
  system notice addressed to the user, which an enabled IM bridge can forward, and the Actor
  listing reports `runtime_session_replaced_at` and `runtime_session_replaced_reasons`. Which
  conversation a start selects is unchanged.

### Changed

- CCCC Web ignores file-open notifications when it watches Group ledgers. On Linux, read-only
  opens of a ledger could queue redundant ledger checks. Writes, rotations, Group removal and the
  periodic recovery scan are handled as before.

### Fixed

- History and the Inbox read a Group's rotated ledger segments in the order they were rotated,
  even when the system clock went backwards between two rotations. Segments were read in
  file-name order, and a name starts with the time of its rotation, so a later segment stamped
  with an earlier time was read first: history showed its messages out of order and an Inbox
  read could skip Mail. Nothing was removed from the ledger. A ledger is rotated only by an
  explicit compaction such as `cccc ledger compact`. In a Group that was already read in the
  wrong order, new Mail arrives normally after the update, but Mail that an Inbox read had
  already passed over may not return to the Inbox; it remains in the Group's history.
- On a phone-sized screen, the Edit button under a stopped agent's page no longer breaks its label
  over two lines and grows taller than the buttons beside it. It shows its icon alone there, as it
  already does while the agent is running.
- The Group menu, opened from the run button in the header or from a Group in the sidebar, no
  longer reserves extra width as if neighbouring items stood side by side. The labels filled only
  part of it.
- **Agent State** no longer shows an agent that was removed from the Group. Removal cleared the
  agent's state but left an empty entry in the stored context, so Project Context kept a card
  for it and context reads returned it. Context reads now return states only for agents still in
  the Group, including for entries left by earlier removals. States of agents still in the Group
  are kept even if they are disabled or stopped. This filtering does not rewrite the stored
  context.
- Three smaller layout defects in CCCC Web. In the add-agent dialog, Cancel no longer grows
  taller than the create button beside it when that button has a hint line under it. A settings
  choice whose options wrap onto a second row, such as the default recipient in Japanese and
  English, now forms one block of aligned rows. The card that opens from a recipient in the
  composer gives the recipient's kind more room on wider screens; it was cut off in Japanese and
  English.

## [0.4.53]

### Added

- The guide has a starter path for a two-agent team. The Builder + Reviewer Pair use case now goes
  from registering two agents to handoff, review and integration, and a new page holds a short
  `AGENTS.md` template to copy and adapt. Supported Runtimes explains where a Claude Code agent
  that CCCC starts edits files: Claude Code has such a background session enter a worktree before
  it edits files in the main checkout by default. The page shows how to pass Claude Code's
  `worktree.bgIsolation` setting in that agent's command; CCCC's own default is unchanged.

### Changed

- Message calls now reject arguments they do not recognize. A misspelt or misplaced argument,
  such as `mdoe` for the mode or a question's `options` given at the top level, used to be stored
  or ignored while the call reported success. The call now fails with `unknown_arguments`, names
  the arguments without their values, and makes no new changes. This covers sending, replying,
  sending files, cross-Group sends on the same instance, tracked sends, system notifications,
  slash-skill dispatch, native session sends and upload preflights; new messages and files sent
  through CCCC Connect are not covered yet. A caller-supplied `scope_key` is now rejected instead
  of dropped, and sender snapshot fields are rejected at these entries too. A retry that carries
  such an argument also fails, even when the message was accepted before.

### Fixed

- A message a native session sends directly, and the record a cross-Group send keeps in its own
  Group, no longer store the session's internal binding with the message. Messages already in a
  ledger keep what they stored.
- The collaboration guidance no longer suggests Mail for useful context that has no higher-order
  perspective. Under the MCP profile, an agent's Mail to another agent still needs an insight, so
  following that line led to a rejected call.
- For a native session, the calls `cccc_bootstrap` suggests now include the explicit `group_id`
  that session's tools require. The agent-state examples omit an unnecessary `actor_id`
  placeholder and use the caller's session identity. A native session's tool parameter
  descriptions also state that `group_id` must be given explicitly.

### Security

- Web and MCP message calls now reject caller-supplied IM origin fields, such as
  `source_platform` or `transport`. A caller, including a non-administrator Web token limited to
  one Group, could use them to put a false platform and sender in the envelope a recipient sees.
  When forwarding a message in the Web, the sender must be able to access the referenced source
  Group. Source references given through an MCP tool are not verified, and programs that call the
  daemon directly on the same machine are trusted as before. An MCP server started before the
  upgrade keeps the earlier behavior until it is started again.

## [0.4.52]

### Changed

- Refreshing the browser tab brings back the resource panel's tabs: their order, the selected tab,
  the side-by-side layout, and whether the panel was collapsed or maximized. A Group's side-by-side
  layout also stays when you switch to another Group and back. Only which files, attachments and
  Presentation slots were open is kept, in that browser tab's session storage, and their contents
  are read again with your current permissions. A message's reference to a Presentation slot is
  fetched again when its tab is shown; if the message no longer holds it, the tab says so rather
  than showing the slot's current card, and a request that fails offers **Retry**. Unsaved edits,
  reading positions, recently closed tabs and attachments the ledger has not confirmed yet are not
  restored. Browser tabs do not share this state, and whether a tab the browser duplicates or
  reopens keeps it depends on the browser.
- The daemon's `message_history`, which Agents read through MCP, walks back from the newest message,
  or from the given anchor, and stops once it has enough matches to fill the page and tell whether
  more exist, instead of first collecting every message the reader can see. Results are unchanged.
  On a synthetic Group of 37,500 events with its ledger already loaded, the median time of one call
  for the default page fell from 2.0 ms to 0.3 ms, and for the page before an anchor near the end
  from 2.7 ms to 0.8 ms.
- The daemon builds most results by converting them to a JSON object, and copied that object once
  more before replying. It now replies with the object itself. Responses are unchanged. On a
  synthetic Group with its ledger already loaded, reading the latest 120 messages, their delivery
  statuses or 50 messages of history requested 12–21% fewer bytes from the Rust allocator.
- A Claude, Pi or OpenCode session connected to CCCC asks the daemon for its next message less
  often while nothing is waiting for it: after an empty answer it now waits 500 ms instead of
  200 ms before it asks again. Other timing, including Claude's existing notification limit, is
  unchanged. Each request opens a new connection, so even an idle session cost its receiver and the
  daemon CPU time. In an isolated test, one 60-second run for each version with five idle Claude
  sessions, the daemon used 0.62% of one CPU core instead of 1.27%, and each session's receiver
  0.10–0.12% instead of 0.27–0.30%. A message sent to an idle session can take longer to be picked
  up: in a separate check, ten first notifications after idle periods appeared in the Claude
  receiver's output 12–404 ms after they were sent, instead of 31–139 ms.
- The actions each message in the chat receives (reply, copy link, relay, open the source message,
  show recipients, open the message it replies to) were rebuilt on every render of the chat, so each
  change to the chat's data, such as an incoming message, re-rendered every visible message and its
  action bar. They now keep one identity across renders. In headless Chrome on a test Group of 150
  messages, one incoming message re-rendered about 330 components instead of about 4,200, and the
  script time of a Group switch fell from about 150 ms to about 110 ms. What these actions do is
  unchanged; each uses the Group and settings current when it is clicked.

### Fixed

- A Ctrl-C after the daemon was ready and while the Web was starting, including just as its
  **Local:** address appeared, ended `cccc web`, `cccc --headless` and `cccc` without the terminal
  interface at once, instead of stopping them the usual way. Such a Ctrl-C now starts the usual
  stop, and a second one still forces the exit. How these commands handle a Ctrl-C before their
  daemon is ready is unchanged. The terminal interface on Linux and macOS had a similar gap right
  after it began watching for signals, and now listens for Ctrl-C from that moment.
- On Linux with glibc, the daemon could keep much of the memory it freed after busy periods, so its
  resident memory could stay near the size of its busiest moment. It now asks the allocator every
  five minutes to return unused pages to the system. This is not a memory limit: use still grows
  while the daemon is busy, and returned pages take a little time to reuse. When the daemon runs
  inside `cccc`, `cccc web` or `cccc --headless`, the whole process is trimmed, Web included; a
  daemon started with `cccc daemon start` trims only itself. The daemon diagnostics log records the
  first trim after the daemon starts and any trim that takes longer than 200 ms, with its duration
  and resident memory before and after.
- Every 30 seconds the Web read the whole history of every Group to find messages addressed to
  Chet. When the Groups' ledger indexes exceeded the in-memory cache budget, these sweeps could
  rebuild them again and again, which cost a burst of CPU on each sweep and raised resident
  memory. The Web now keeps its place in each Group's ledger and reads only what was written
  since. It reads a Group in full when the Web starts or first sees the Group, when the Group's
  ledger files change in a way it cannot continue from (for example after rotation), and after a
  failed read. Pending registration and dispatch are still retried. The sweep still checks every
  Group at 30-second intervals to recover messages the live event feed missed. To diagnose the
  previous behavior, an isolated test with nine synthetic Groups holding 56.8 MB of ledgers ran
  the previous Web for 180 seconds with its Chet input worker active and again with the worker
  held inactive. With the worker active, the process used 0.19–0.38 s of CPU in the two seconds
  around each 30-second mark, against 0.03–0.05 s, and its resident memory ranged from 346 to 597
  MiB after the first 10 seconds, against 217 MiB.
- Switching Groups briefly showed the header's connection symbol as reconnecting, and made a
  member's unread mail mark disappear and come back. A switch replaces the Group's event stream; the
  Web now keeps the connection shown as connected while the new stream opens, shows reconnecting
  only if it has not opened within a second, and still shows a failed stream at once. A switch
  whose stream opens within that second also no longer makes the Web check whether its server
  restarted. The first member read after a switch has no unread counts; the counts already shown
  now stay until fresh ones arrive. In a frame-by-frame check in headless Chrome, the reconnect
  symbol had stayed on screen for 50–100 ms on each of 6 switches, and a mail mark had been gone
  for 50–100 ms on each of 5 returns to a Group; with the change neither flicker occurred.
- A package built from source gave its archive the release name, so building again before the
  version number changed silently replaced a release archive of the same version in `dist/`. The
  package scripts now name a local archive after its commit, for example
  `cccc-v0.4.52+<commit>-x86_64-unknown-linux-gnu.tar.gz`, adding `-dirty` when the tree has
  uncommitted changes and using `local` outside a Git checkout; rebuilding replaces only the archive
  of the same name. Without a label the archive helper keeps the release name, which release builds
  use, and no longer overwrites an existing archive of that name.

## [0.4.51]

### Added

- DeepSeek Agents have a **DeepSeek connection** form for the API address, the model and the API
  key, both when an Agent is created and in its Runtime settings; a Runtime Profile saved from the
  form carries the same values. They go into the Agent's write-only private environment. Without a
  saved value, an Agent uses `DEEPSEEK_BASE_URL` and `DEEPSEEK_MODEL` from the environment it starts
  with (its own environment settings first, then the daemon's), and otherwise
  `https://api.deepseek.com` and `deepseek-flash`, the name DeepSeek's API documentation gives for
  its current Flash model. CCCC used to send `deepseek-v4-flash`, an older name DeepSeek says it
  still routes to that model for now. **Use default** removes the Agent's saved address or model. An
  address ending in `/chat/completions` is turned into its base URL, and a key pasted with spaces or
  a newline around it is trimmed. A missing API key, or an authentication failure CCCC recognizes
  (such as DeepSeek rejecting the key), stops the DeepSeek process and pauses automatic delivery
  until you launch or restart the Agent; its pending messages are tried again after a successful
  start. Custom gateways must support DeepSeek's streaming Chat Completions and tool calls.
- A question's card lets you add a note to the option you choose: **+ Add a note (optional)** beside
  **Send answer** opens a box, and the requester receives the choice and your words in one reply,
  the choice line, a blank line and `Note:` with your text as written. A blank note sends the choice
  alone, and **Other** keeps its own box. The daemon records this as a version 2 answer; a daemon
  from before this release refuses it and the card keeps your note. The terminal interface still
  answers with an option or **Other**.
- PDFs from messages, links to this CCCC, the workspace and Presentation slots open in a reader
  inside the page on devices whose main pointer is touch, such as phones and tablets, and in
  browsers that report no built-in PDF viewer: the pages scroll, fit the width and zoom. Other
  desktop browsers keep their own viewer, and so does a Presentation PDF from another site. The
  reader, PDF.js bundled with CCCC, cannot select or search text, use a PDF's links and forms or
  open a file that requires a password. A message attachment or workspace file keeps **Download**,
  and outside a Connect frame it can still open in its own browser tab; a Presentation slot's viewer
  offers **Copy URL/path**.

### Changed

- Workspace files, message attachments and Presentation slots now open as tabs in one resource
  panel. It replaces the file editor over the messages, the full-window image, video and document
  preview, and the docked Presentation viewer. Opening something already open selects its tab.
  The panel sits in the right column or over the message list, a choice this browser remembers; it
  can be maximized, and collapsing it keeps its tabs, with their number on the header's resource
  button. Many tabs scroll sideways; **All** lists them with a filter and the recently closed ones,
  and closing several at once can be undone. A file with unsaved edits asks before it closes, and
  renaming or moving a file or folder in **Files** takes its open tabs and unsaved edits along.
  Switching between workspace text, Markdown or table tabs, each shown alone, returns to where you
  were reading, and **Side by side** shows two open tabs next to each other, stacked on a phone:
  each side's header picks any open tab, the other side's included, a tab picked elsewhere opens on
  the side last used, and the divider drags; workspace files show there as they read, with any
  unsaved edits, and are edited one at a time. The eight images and four other attachments looked at
  most recently stay loaded; an older one loads again, so a PDF's page or a video's position may
  start over. Switching Groups, or between the phone and desktop layouts, loads the panel again:
  tabs stay, reading positions do not. While the panel covers the messages they stay unread, and the
  panel's collapse key shows how many arrived. Presentation slots open in the panel even if you
  chose the window view before; **Open in window** in the viewer still shows one in a larger window.
  The panel and the window share a slot's interactive page; when the slot is published again with
  another address while that page is open, CCCC asks before replacing it, since someone may be
  working in it. On a phone the panel is one full-screen surface, and **Back** returns to the
  messages, the Files tree or the Presentation slots; the phone header keeps its room for the Group
  title, and the menu lists **Resources** or offers to reopen what was closed last. Tabs stay until
  you close them or reload the page. Git diffs from **Changes** still open over the messages, and
  enlarged message diagrams and previews opened from a link, such as an image on another site, still
  open over the page.
- Message text now uses a proportional font by default: IBM Plex Sans, bundled with CCCC (about 130
  KB), with Chinese and Japanese in the system's own fonts. Message headers, controls and code stay
  in the monospace font. **Body font** in the appearance settings now offers **Sans**, **Mono** and
  **Pixel**; a font you chose before stays as it was. Markdown no longer adds backticks around
  inline code or quotation marks around a quote that the text does not contain.
- The built-in stand-up and the team review texts now ask the foreman to pass questions between
  them. For a question that needs a deeper look, the stand-up text asks the foreman to mark it
  `Review:` in a related `optimization` task, or in a new planned one that authorizes no change, and
  to suggest a team review rather than run one; in a Group with few tasks it may ask you whether to
  run a review now. The review text asks the foreman to handle those questions and to keep a task
  open while one is unresolved, to record changes made within the foreman's authority that are worth
  checking later, to propose revising or removing a rule only when it did not work in real cases,
  and to answer briefly when you asked for a review and nothing needs your decision. These are
  instructions to the model, not checks CCCC enforces. A stand-up rule that uses the built-in text
  gets the new wording; a custom stand-up text stays as it is.
- From a message addressed only to the foreman, the built-in stand-up and team review texts now let
  it share what the user authorized and the team's work needs, in its own words and within any
  confidentiality limits the user set, and leave out the message's ID unless the user agreed. The
  stand-up text used to keep everything from such a message out of shared tasks, so a request the
  user meant the team to act on could not be recorded in one. A peer asked to run the team review
  may also pass the foreman what the user authorized from a message addressed only to that peer, on
  the same terms; the review text used to leave such content to the user.
- Capability search no longer recommends unimported results saved from the retired SkillsMP remote
  search, whose name and content may not match. They stay in the catalog: the Capability Center and
  the member and profile pickers mark them **Unverified old search result** with an explanation,
  existing bindings keep working, and they can still be used by ID. To rely on one, find a trusted
  original source and import it with a supported method; when the source is gone, it may not be
  recoverable. `capability_overview` rows gain `legacy_search_unverified` and `sync_state`.
- The Capability Center and the member and profile pickers describe CCCC's built-in capabilities in
  English, Chinese or Japanese. Their names stay as they are, so search still finds them.

### Removed

- The **Terminal history** button and panel on each Agent's terminal are removed. To look back, use
  the Runtime terminal's own scrolling; a runtime that redraws its screen in place may keep no
  earlier output there. Agents can still read retained terminal output through `cccc_terminal`,
  within what the Group's terminal visibility allows.

### Fixed

- After CCCC is updated, an open page that fails to load one of its parts no longer reloads itself
  while it holds unsaved workspace edits, an unsent message or an operation still in progress, such
  as a message being sent or a voice recording; text typed into a question's card, and an answer
  still being sent from it, are not counted. If that part is the PDF reader or voice input, it shows
  its own error and the rest of the page keeps working, so you can save first.
- An agent that sends the user a file or a new message without naming a mode no longer fails because
  the omitted mode became Mail: for the user, who has no Inbox, the omitted mode is now Send. In a
  connected native session, `cccc_file_send` now defaults to Send like `cccc_message_send`, as the
  session's instructions say, instead of leaving files for agents as Mail; managed agents keep Mail
  as their default for other agents. `cccc_file_send` now refuses a mode that is not text, as
  `cccc_message_send` does, instead of treating it as Mail, and refuses `paths`, pointing to `path`,
  which already takes a list of up to 10 files. Both tools refuse a recipient list with an entry
  that is not text instead of dropping that entry.
- Idle Grok webhook polling now reuses a cached summary of delivery claims instead of rereading the
  entire Group ledger every two seconds. The summary catches up with new events and is rebuilt after
  history is replaced or rotated, or after cache eviction. Previously, polling could consume CPU
  even when no delivery was waiting.
- The page buttons in the terminal view's header were larger than the other header buttons. They
  now match them when you use a mouse; on a touch screen they keep the larger size.
- Help and the Automation editor said an idle Group stops all automation. Only the built-in
  stand-up's scheduled runs pause; other rules run as configured, and **Run now** still works.
- A message whose only Markdown is simple bold text now shows the bold instead of the asterisks.
- Messages from other participants now count as unread when they arrive while a full-screen diagram
  or another window covers the chat, such as Settings, Search or Context, as they already did while
  a workspace file was open. On phones this includes dialogs that fill the screen.

### Security

- Requests to a configured literal loopback endpoint (`127.0.0.0/8`, `[::1]` or `localhost`) now
  start without a system proxy: the daemon's and CLI's calls to the local Web, and calls to an
  external MCP server, Mattermost, Codex Voice, a Connect peer or a skill URL. Previously, a proxy
  without a loopback `NO_PROXY` exclusion could receive those requests and their credentials, such
  as the Web admin token. Hostnames that need DNS resolution still follow the proxy settings. Codex
  Voice and skill URL downloads follow redirects, keeping the proxy choice made for the initial
  endpoint.
- Skills installed from a URL no longer keep or show the username, password, query string or
  fragment of that URL. For direct HTTP(S) skill URLs, CCCC still downloads from the URL as given;
  the saved source fields, returned target and direct URL download errors leave those parts out;
  catalog views also omit them from previously saved skill sources. Downloaded skill text stays as
  it is. A username and password or a token in a skill URL used to be stored in
  `state/capabilities/catalog.json` and were visible through the capability overview and to agents
  in other Groups through capability search. If you installed a skill that way, replace those
  credentials; entries saved before stay on disk as they are.
- A DeepSeek Agent whose API address is a literal loopback address now reaches it without a system
  proxy. CCCC turns on Node's built-in proxy support for the DeepSeek process unless
  `NODE_USE_ENV_PROXY` is set, so on a Node version that has it, with `HTTP_PROXY` or `HTTPS_PROXY`
  set (in either case) and no loopback exclusion in `NO_PROXY`, a request to a gateway on this
  machine, API key included, could go through the proxy. CCCC now adds that host to the `NO_PROXY`
  list the process actually uses, keeping the list's other entries; a list of `*` already bypasses
  every proxy, and other addresses keep your proxy settings.
- When a DeepSeek turn fails, each private value the Agent was started with, and a
  `DEEPSEEK_API_KEY` taken from the daemon's environment, is replaced by `[redacted]` wherever it
  appears in full before the error is saved. Before, a gateway that repeated the key in its error
  message could have it saved in the Agent's run records and in the Group's history. The rest of
  the error is kept, so the reason can usually still be read.

## [0.4.50]

### Added

- **Run now** in **Automation** sends a reminder rule's notification once without waiting for its
  schedule. It runs the saved rule, also when the rule is off, does not count toward the rule's
  maximum runs and does not change its schedule. A paused or stopped Group has to be resumed
  first, and the notification may wake its recipients and use model credits. Agents can do the
  same with `cccc_automation(action=run_now)`.
- A Group's menu in the sidebar opens that Group's **Automation** settings.
- `/cccc-self-evolution` is now a short team review. It reads what you said and how many messages,
  scheduled reminders and open tasks each member has, then brings you at most three proposals, each on its
  own card with its evidence. Standing rules and changes to members wait for your pick. Before, it
  read the whole history
  and kept a checkpoint in Group memory. When 10 more top-level tasks are finished, the foreman's next
  task update carries a one-line reminder to run it; nobody is woken, and turning the skill off silences
  it. `cccc_message_history` gains `sender`, and `cccc_group` gains `activity`.
- Audio files in a message can now be played in the browser. Each keeps its download and gains a
  play button. A message has one player, so you can switch between several clips to compare them.
  Playback stops if the message scrolls far out of view.
- Markdown, PDF and common text files in a message now open in the page when you click their name,
  with their download next to it. PDF uses the browser's own viewer.
- An address that starts with `http://`, `https://` or `www.` is now a link in a plain message too.
  A link to an image, audio or video file opens in the same preview, as does a link to one of the
  Group's files, and Markdown and text from `raw.githubusercontent.com` or
  `gist.githubusercontent.com`. A preview loads when you click its link, and other links open in a
  new tab.
- A path with a directory, such as `docs/guide/web-ui.md` or `out/全片.mp4`, opens a supported file in
  Files, as it is now rather than when the message was sent. So does a Markdown link to a file in the
  workspace. Names may use letters in any language. Put a path in inline code when a name has spaces
  or symbols other than `.`, `-` and `_`, or when a relative path starts with a folder named in
  letters other than A to Z; otherwise it may be missed or only partly marked.

### Changed

- The built-in stand-up example now asks the foreman whether work serves the user's current goals
  and outstanding requests; where waiting, rework, duplication, unclear handoffs or
  misunderstandings cause friction and whether the team fits the work; whether repeated user
  concerns have been addressed and adopted improvements have helped; and whether there is a better
  way to collaborate. It asks for a brief report when the user requests one and otherwise for
  silence when nothing needs attention.
  It remains off by default; its default interval is now two hours instead of 15 minutes. Existing
  rules keep their schedule, recipients and enabled state; those using the built-in stand-up snippet
  without an override receive its new text, while custom text stays in place. When enabled, the
  notification may wake an agent and use model credits.
- On a phone, a message's sender, time and actions sit above its route, its text uses the full width,
  and the sender's insight is set apart below it. **Back to latest** sits beside the members at the
  bottom of the log, so it no longer covers a message.
- A message to an agent that cannot stay up now says so. CCCC tries to start the agent a few times
  over several seconds, then shows **Delivery failed for** that agent on the message, with the reason
  and **Retry** in its recipients. After you fix the cause, **Retry** or starting the agent offers it
  again. If the message may already have reached the agent, its recipients say **Delivery uncertain**
  and leave the decision to you. Before, CCCC kept restarting the agent for as long as the message
  waited, and the page showed only that it was stopped.
- When an agent ends on its own with an error, the page now says so and points to its terminal, so
  **Start Group** no longer looks ignored when an agent exits at once.
- `cccc doctor` prints a short summary in a terminal. A pipe, a redirect or `--json` still gets the
  full JSON report.
- The details of a Codex native agent now say that closing its window may not stop it: it can still
  receive CCCC work and use model credits. **Pause CCCC access** stops new deliveries from the Group.
- `cccc_capability_search` no longer lists filters that have no effect in this version, and the
  capability guides no longer promise remote search, which this version does not do. Installing
  skills from a URL or GitHub remains available.
- The first screen of a new Group explains Send, Mail, the foreman and tasks in plainer words.
- The **Auto** theme now follows the light or dark setting of your system. It used to switch by the
  local time of day.
- In a Group with several members, agents are now asked to tell you privately when a teammate or
  the team setup is helping or hurting the work. The foreman is asked to check who owns what and
  whether each member's setup fits when it assigns work, hits a block or takes a handoff.
- `cccc_message_history` now shows an agent only its own traffic. A foreman could name another
  member, or `user`, and read what that member had sent only to you.
- An exact `cccc_message_history` read no longer repeats a system notice's text that its delivery
  text already shows, and `mcp_omitted_fields` names any field it left out.
- An agent can now learn that its message may not have got through. When CCCC stops trying to
  deliver it, the agent that sent it gets a notice that delivery failed or is uncertain. The notice
  may be late or lost, it can start that agent for one more turn, and deliveries to Web Model
  members are not covered yet. If a named recipient is disabled, or the Group is paused or stopped,
  the send result says so at once.

### Removed

- The Group memory tools and their automatic recall prompt have been removed. Existing files remain
  in `CCCC_HOME/groups/<group_id>/state/memory/` and are included when copying a Group; CCCC no
  longer provides a dedicated tool to search or update them. Shared team rules can be kept in the
  Context panel's **Working Summary** constraints.
- Settings no longer offer options that could be saved but did nothing in this version:
  **Collaboration Follow-ups** under Automation (keepalive, help refresh, agent idle alert and group
  silence check), **Include tail in idle notifications** under Transcript, and **Log level** under
  Developer. Values already saved in a Group stay there and are ignored. For a recurring reminder,
  use an automation rule.
- The capability center's Sources page no longer has an on/off switch for a source or a search box.
  The switch could be saved but did not change search results in this version, and the search box
  did not filter the sources.

### Fixed

- A file name such as `AGENTS.md` or `build.rs` in a formatted message is no longer a link to a
  website, and formatted messages no longer rewrite `..` as an ellipsis or `(c)` as a symbol.
- An agent that starts or resumes now gets the Group's constraints first. Before, the rest of its
  recovery context could crowd them out, leaving a few of them or only a note that they were omitted.
- Skills reach the agent again in this version. A skill chosen from the `/` menu sent the agent to
  look for its rules in a place that no longer held them, and a skill assigned to an agent was never
  mentioned to that agent. `cccc_capability_use` now returns a skill's rules, and `cccc_bootstrap`
  lists the skills an agent may use. The settings text no longer says an assigned agent uses a skill
  automatically: the agent can find the skill and read its rules.
- `/install` now tells the agent which tool to use instead of naming a skill that no longer exists,
  a Voice Secretary request no longer sends the agent to an inbox that does not hold it, and a
  reminder about due replies names the messages.
- An agent shown a message with more than eight files used to see only the first eight, with no sign
  of the rest. It now sees up to sixteen, and how many more there are.
- While the daemon is starting, `cccc` and `cccc web` now keep checking for its answer for a few
  seconds before reporting that it is not answering. Before, one failed check was enough, and the
  report could offer to stop a healthy daemon.
- Codex native members now show recovery steps when their background server exits or Codex reports
  the session ended. Sending a message in an open session to try reconnecting starts a model turn.
- On a phone, the first tap on the members' row no longer gets lost while the message box is open.
- A conversation that fits on the screen no longer shows "No more messages" above it.
- The theme choice in English settings no longer cuts off; its third option is now **Auto**.
- **Automation** shows the last and next run in your browser's local time with the time zone,
  instead of a UTC timestamp. The last run now shows when the rule last ran and created its
  notification, marked when the run came from **Run now**; before, it could show when the rule's
  clock started, even for a rule that never ran, and runs from before this version are not shown.
  A rule that will not run now says why instead of showing a next time: the Group is paused or
  stopped, or it is idle and the rule is the built-in stand-up. A recurring rule saved in another
  time zone shows that zone and keeps it when edited, and a schedule the daily, weekly and monthly
  patterns cannot express shows as written instead of as daily at 09:00.

## [0.4.49]

### Added

- An agent can now switch to or from a Web Model, including directly between a Web Model and a
  native session, or through a Profile. Entering a Web Model starts nothing: connect it to a
  conversation in its settings, and its messages wait until then. Leaving one retires its
  connection, so coming back means connecting again. While CCCC is handing a message to the browser,
  a switch asks you to try again in a moment.
- An agent can now take up a planned or active task that nobody holds.
- While a message with attachments is uploading, a stop button next to **Send** ends the wait and
  keeps your draft for recovery. The message may already have arrived, so check the conversation
  before sending it again.
- Repeating reminders can stop after a chosen number of runs. The rule editor accepts an optional
  limit, and the list shows its progress and completion. Thanks to
  [@chriscoveries](https://github.com/chriscoveries) for [#193](https://github.com/ChesterRa/cccc/pull/193).

### Changed

- The interface moves toward an e-ink look: a soft paper light theme and a graphite dark theme, with
  text colors retuned for each. Layout, fonts and components are unchanged.
- Opening a message from a notification now says so when the message cannot be opened, and offers
  **Try again**, instead of failing silently.
- An eligible plain message between agents can now arrive in a Claude session's notification, with
  no separate read. A message from you, Mail, a long message, one with attachments or its own
  project path, or one containing `<`, `>` or `&` still asks for a read, and so does the next
  delivery when the Group's instructions are due. An open Claude session gets this once it restarts
  (for example `claude --resume`): on Claude Code 2.1.317,
  `/reload-plugins` leaves a running Monitor in place, and its notifications can arrive cut off
  with a note to read the message.
- CCCC offers native agents their Group instructions more often: the next delivery after a
  compaction that Claude or Codex reports, after the instructions change, or in a new hour carries
  them or asks for a read. Between those deliveries, an agent works from its own summary.
- Automation update events in the Group ledger now record the version change and which sections
  changed, without including rule IDs, rule contents or snippet text. Thanks to
  [@chriscoveries](https://github.com/chriscoveries) for [#187](https://github.com/ChesterRa/cccc/pull/187).

### Fixed

- Messages reach what is actually running. After you save another runtime or Profile for a running
  agent, its terminal keeps receiving them, with the submit key it launched with, until a launch
  replaces it. A Profile change takes effect at that launch, and a connector no longer takes work
  from a terminal that still runs.
- A message cut off part way into a terminal is kept for review, and CCCC does not automatically
  write it again. Work claimed for a terminal that has since stopped, and never written to it,
  moves to the agent's current runtime.
- When a browser delivery has to wait, CCCC retries the same batch. If its retries run out, or a
  daemon restart or upgrade leaves it unconfirmed, CCCC keeps the batch for review once the page is
  ready, because the conversation may still hold its draft. Later messages wait until you review it.
- A native foreman now gets the default foreman capabilities, as a managed one does: when it joins
  a running Group, on Start or a daemon restart, and when a switch makes it native. A capability
  you blocked stays blocked.
- A message sent with `cccc send --path` now belongs to that project, and a relative path means the
  directory you ran the command in.
- A finished early Group Bridge delivery that names no source message no longer prevents the
  retirement of old Group Bridge state, which left its files behind with a warning at every start.

## [0.4.48]

### Added

- An administrator can switch the runtime that runs an agent without losing the agent: between
  connected native sessions, between a native session and a CCCC-managed runtime, or between
  managed runtimes and Profiles. In the agent editor, **Runtime** first offers CCCC managed, Native
  session or Web Model, then the item within it. The agent keeps its ID, role, tasks, Mail, reply
  requests, message history, agent state and notes. CCCC stops the managed process that ran it; a
  native application's process stays open until you stop it. A message the old runtime may have
  received without a confirmed result is listed in a handoff notice to the new runtime and is not
  delivered again automatically. When the new runtime can receive during the switch, the notice
  comes before the messages still waiting; an agent that is stopped, paused or has its access
  paused receives them all later, in the order they were written. Switching to a native
  session removes the agent's managed configuration, including its own private environment
  variables, which cannot be recovered; **Save as Profile first** keeps a custom configuration.
  The old native session is told it was replaced and does not take the agent back when it
  reconnects. If the final step of a switch fails, the agent stops receiving until **Retry
  completion** succeeds or the daemon restarts. Web Model agents keep **Save** and **Save and
  restart** in this release. The CLI offers `cccc actor switch`; the daemon operations are
  `actor_runtime_switch` and `actor_runtime_switch_complete`.
- Agents are told when their instruction files change. After `AGENTS.md`, `AGENTS.override.md`,
  `CLAUDE.md`, `CLAUDE.local.md` or `.claude/CLAUDE.md` in an agent's workspace or a directory
  above it changes, appears or is removed, the next CCCC message that has room for it carries one
  line asking the agent to check the current project instructions, naming the files where the
  message carries its full text. This covers agents CCCC starts, connected native sessions and Web
  Model agents. The line names paths only, and CCCC reloads nothing itself. Changes made before
  CCCC began watching a session, or while the daemon was stopped, are not reported.
- The `cccc` MCP server reports a version difference from the daemon address file, naming both
  versions and whether to reconnect the MCP server or restart CCCC. When the versions match, it can
  also report different source fingerprints so you can check which build should run. The same
  difference is reported at most once every six hours. A native agent reading a message by exact ID
  can also see a notice when its client did not report an identity; that alone does not prove its
  MCP server is old. Reconnect existing MCP servers after upgrading even if no warning appeared.
- A managed Claude agent whose startup confirmation closed before CCCC connected now says why it
  is stopped. The Web shows **Confirmation closed**, with a note that CCCC will not retry on its own
  while it keeps running, messages to the agent wait, and **Launch** tries again; the terminal
  interface shows `confirm retry`. Actor rows and lifecycle results report this as
  `runtime_confirmation_paused`. The pause itself is unchanged: an explicit retry or a CCCC
  restart clears it.
- Mail results can now report the state of named recipients. The result of a new
  local Mail may list, as `mail_recipient_advisories`, explicitly addressed agents that are
  disabled, in a paused or stopped Group, or reported by the daemon as not running, with a note that
  writing Mail starts no agent and resumes no Group, and that Send, or delivering this Mail, can
  request delivery to an enabled agent in an active Group. The check only reads state; Mail itself
  is unchanged. A result without the list does not mean every recipient will read the Mail:
  broadcasts, whether a native session or Web Model is running, cross-Group and Connect Mail, and
  retries are not checked.

### Changed

- **Save and restart** after changing a managed agent's runtime, mode or Profile, or after the
  linked Profile changed, now switches the agent as described above, with its handoff notice, so a
  message cut off by the restart is not sent twice. A restart without such a change is unchanged.
  The add-agent dialog lists the same runtime categories; its **Native session** category opens
  **Connect existing sessions** for the current Group.
- The default name of a native session is shorter and has no spaces: `Codex_cccc_0632d7` instead of
  `Codex · cccc · 0632d7`. Spaces in the directory name become hyphens, and a title the session
  supplies itself is still used. Agents already in a Group are not renamed at once; one that still
  has its default name can take the new form when its session is restored.
- An agent on a native session now opens the same agent editor as other agents, with its avatar,
  display name, group role, behavior preset and notes. Its working directory is read-only, because
  the original application sets it, and settings that apply only to a process CCCC starts are
  hidden.
- Copying a Group now stops and asks you to copy it again when its agents changed while the copy
  was being made, instead of producing a copy whose agents do not match its history.
- Chinese and Japanese interface text now uses the names from the published READMEs. Chinese says
  语音秘书 instead of 小秘书, and 领班 where the English foreman remained. Japanese calls the
  foreman and peers フォアマン and ピア instead of the English names or リーダー, and says 音声秘書
  instead of Voice Secretary and グループを起動 instead of グループを開始. A runtime confirmation
  message says "agent" instead of "Actor".
- Dictation added to the message box continues the text instead of starting a new paragraph.
  Chinese and Japanese text joins without a space, nothing is inserted next to full-width
  punctuation or before a comma or full stop, and Latin words get one space. Whatever the draft
  already ends with, such as a line break or trailing spaces, stays as typed. A polished draft
  of several lines, such as a numbered list, starts on a new line.
- When a dictation is polished after recording, the voice secretary is told the text is the
  user's own words to tidy, not a request to answer or carry out. It is asked to keep numbers as
  dictated, write spoken enumerations as a numbered list, and return text that already reads well
  unchanged.
- Voice secretary recording with the local or external speech recognizer now needs the browser's
  AudioWorklet support; a page without it says so instead of starting those recognizers. Browser
  speech recognition does not use it and is unaffected.
- After you stop a recording, the panel shows that it is being finalized. With the local or
  external recognizer, stopping releases the microphone at once. If the browser then does not
  confirm the last captured audio, the page says the result may be incomplete, and for a
  recording outside a document it leaves any recognized text in the message box for review
  instead of sending it on. Browser speech recognition is asked to stop. When a manually stopped
  browser recognition cycle returns no result, or a local or external non-document recording
  returns an empty result, the page can say that no text was recognized.
- While a recording outside a document waits for its final transcript, **Stop waiting** appears
  after 20 seconds. It ends the wait and keeps any recognized text in the message box of the Group
  where the recording started; audio not yet recognized may be lost. Document recordings do not
  offer it.
- When a recording with the local or external recognizer cannot start because the microphone you
  selected is no longer available, the error offers **Use system default microphone**. Choosing it
  changes the microphone choice for voice features in that browser; recording starts again only
  when you start it.
- While the local or external recognizer is recording, if audio frames stop arriving or all samples
  are zero for about six seconds, a hint suggests checking the selected microphone and its mute
  setting. This is a hint rather than a diagnosis; background noise can keep it from appearing.
- The page asks the browser to warn before a reload or close while a message or slash command is
  being sent, or a Voice Secretary recording is starting, recording or being finalized. Switching
  away from a Connect remote workspace asks for confirmation after that workspace reports the work.
  Browsers may suppress the warning; the warning itself does not save any content.
- A voice model download that stops partway now continues instead of starting over. A dropped or
  stalled connection is asked for the rest of the file, and what arrived is kept for the next
  install. Continuing needs a server that supports range requests, as GitHub release downloads do;
  every file is still checked against its SHA-256, and against its size when the model definition
  lists one. A kept file is deleted when it fails that check or when the model is removed, and
  cleanup deletes kept files that the model definition no longer lists or that nothing has added to
  for seven days. A server file whose stated size differs from the model definition now fails the
  install before anything is downloaded.
- When CCCC pauses the automatic starts of a managed Claude agent because its confirmation closed,
  an agent or automation that tries to start it is now told that starts are paused and that the
  user can launch the agent again.
- Chet's errors for Claude's workspace trust and bypass-mode disclaimer now both say whether a
  manual retry should set `CLAUDE_CONFIG_DIR` to the settings directory they name or leave it unset.
- `@` and `#` suggestions now open at the cursor, including after common punctuation or Chinese,
  Japanese or Korean text, and choosing one keeps the text after the cursor. Chosen references are
  highlighted in the composer, and messages highlight references to the Group's agents, in the
  colour of each agent's name, and to the Groups they refer to; unrecognized names, common email
  addresses, links and code are not highlighted.
- Agents can read or reply to a message by the short ID that delivery headers print, such as
  `56712672` from `(reply:56712672)`. A short ID resolves to the one message the agent can read
  whose ID starts with it; when several match, the error lists them, and messages the agent cannot
  read never match. CCCC records and compares the full ID, so a retry with the full ID, or with a
  short ID that still names that one message, is the same reply. Full IDs work as before.
- `cccc_file_send` takes a list of up to 10 paths and sends them as one message with one caption,
  so a set of screenshots arrives as one message instead of one per file. Every path is checked
  first; if any is outside the workspace or missing, nothing is sent. A single path works as
  before.
- The terminal interface now shows a managed agent waiting for its startup confirmation as
  `confirm Web`, and the Members heading counts the agents marked `confirm Web` or `confirm retry`,
  apart from messages waiting for your reply. Web Model agents show `access on` or `access paused`,
  since CCCC access being on does not show whether a browser is connected.
- **Waiting for you** no longer reopens empty. When it would open with nothing to show and its
  count is known to be zero, for example when you come back to the Group after answering, the chat
  shows **All** and keeps it, so a request that arrives later shows its count on the tab without
  switching the view. Requests answered or withdrawn while you are in the view stay listed until
  you leave, with any unsent answer, and a count or page that cannot be confirmed keeps the filter.
  After you send from **Waiting for you**, its count is checked again at once, and a notice that
  your message is hidden by the filters closes once the view shows it.

### Fixed

- A system notice without a message mode, such as a Voice Secretary request, was never delivered
  to a connected Claude session: building its notification failed and ended that session's
  delivery worker. Such notices are now delivered, with their text as the preview.
- The Runtime Dock no longer calls a native session **Stopped** when CCCC only cannot deliver
  to it; it shows the same receive status as the agent's tab. A Codex member that
  cannot receive now says that CCCC reaches Codex only through the shared app-server and asks you
  to check that the session is open in a Codex connected to it. When the `cccc` MCP server
  identifies that Codex session on a tool call, the tool result can include a notice telling the
  agent that messages may not reach it unless it looks, so it can ask the user to check. While that
  state stays the same, each MCP server repeats this at most once every six hours.
- A custom agent avatar now appears in the agent editor and the agent list after you upload it, and
  stays after a reload, with **Reset** to remove it. Before, the upload was saved but those views
  kept showing the default image. The avatar picker no longer offers SVG, because CCCC's file route
  serves SVG as binary data rather than as an image, and says which formats work if you choose one
  anyway.
- Codex sessions started in a terminal are no longer labelled **VS Code** in **Connect existing
  sessions** when Codex records the client that created the thread, as Codex 0.166 does. That
  version records terminal threads with the source `vscode`, so CCCC now reads the recorded client
  and uses the source only when no client is recorded. Threads created by other clients get no
  origin badge. A session listed before this change can keep its old badge.
- Switching away from a Connect remote workspace now asks before discarding an unsent message
  draft or attachment, once that workspace has reported it. Drafts in other Groups on the same
  remote page count too; an empty or whitespace-only draft does not.
- Sending again after a send whose result was unknown, for example when the connection dropped
  before the response arrived, no longer creates a duplicate message, including a message to another
  Group. If the restored message is sent again without any change, the Web reuses the first
  attempt's client ID, so the daemon returns the message it already accepted. Editing it, even back
  to the same text, or replacing an attachment makes it a new message. The retry is remembered only
  in the open page; reloading the page starts over.
- A send that fails no longer overwrites a draft you started while it was in flight. If the composer
  is still empty, the failed message comes back as before. Otherwise it waits under **N sends to
  restore** with its destination, recipients, reply target, references and attachments, until you
  restore it into the empty composer or discard it. Slash commands follow the same rule, and a
  command that finishes after you switched Groups no longer clears the draft you started there. A
  failed send may still have arrived, or a command may already have run, so the list says to check
  the conversation before sending again.
- The **N sends to restore** list appears in every Group, and in place of the composer when no Group
  is open, so a send that fails after you switched Groups is not left behind. Its content shows only
  in its own Group; elsewhere the list names that Group, and **Open** goes there. The error for such
  a send names its Group as well. A send whose Group is no longer available cannot be viewed or
  restored unless that Group becomes available again; it stays listed until you discard it. Waiting
  sends live only in the open page: while any wait, the page asks the browser to warn before a
  reload or close, and switching away from a Connect remote workspace asks first once that
  workspace has reported them.
- While a message is being sent, the Send button now shows that it is still sending and becomes
  available again when the attempt finishes; you can keep editing the next draft meanwhile. Before,
  a second send during that time looked possible but did nothing. Slash commands are unchanged.
- A draft addressed to another Group now keeps that destination and its recipients when you switch
  Groups and come back. A send naming a recipient who is no longer available stays in the composer
  with a request to check the recipients; it used to go without that recipient, or to the Group's
  default recipients when none was left. The recipients row shows such a recipient as unavailable
  until you remove it, and choosing other recipients does not drop it. A reply to a message from an
  agent that is no longer in the Group is addressed to that agent, shown as unavailable, so you
  choose who receives it.
- Images read with `cccc_file`, directly or through `cccc_code_exec`, now reach the model in Codex.
  Codex gives the model only `structuredContent` when a tool result has it, so the image was dropped.
  For Codex's MCP client (`codex-mcp-client`, checked with Codex CLI 0.166.0), a tool result that
  contains an image now leaves out `structuredContent` and keeps the same metadata as text; structured
  error results are left as they are. Other clients receive results as before; Codex hosts that
  identify themselves differently are not covered.
- A Connect remote workspace no longer closes when one of its periodic access checks, including the
  administrator sign-in check, fails with a network error or a server error (HTTP 5xx), for example
  from a reverse proxy or tunnel. It keeps the page that is already shown, with any unsent work, and
  checks again at the usual interval. Until the workspace is ready, the frame says it is connecting
  instead of staying blank.
- A Connect remote workspace also stays open when its access proof expires, for example after the
  computer slept, when the account directory is briefly unavailable, or when the target's Web
  service restarts. The page is kept as it was, hidden behind a notice with the time of the last
  connection attempt. Meanwhile it pauses new requests and live updates and disconnects its agent
  terminals and browser views. The entry keeps trying and shows the page again once both instances
  confirm the same account, administrator access on each side and a fresh access proof. **Close
  this page** asks first when the page has reported unsent work. A change of account, or of the
  target's device or address, or revoked administrator access on the entry still closes the page,
  as does the target refusing access during recovery. A change that was being saved when the
  connection dropped may already have been made; recovery does not automatically resend it. Both
  instances need this version; with an older one the page closes as before.
- A Connect remote page that needs to reload, from its update notice, its error screen or after
  part of its code failed to load, now asks the entry to open it again, and the entry asks first
  when the page has unsent work. Reloading inside the frame ended the connection. An entry older
  than this version ignores the request, so reload the entry's page instead.
- A dialog that fails to open, for example because its code could not be loaded, now shows an
  error screen over the page with **Try again** and **Refresh**. The whole page used to go blank.
- A Connect delivery whose window ended, or whose connection was disconnected, before the target
  received it no longer tells the sender that the target did not accept it. The notice now says the
  message did not arrive and can be sent again, after reconnecting when the connection was
  disconnected. A delivery the target may have received keeps its warning to check first. Thanks to
  [@chriscoveries](https://github.com/chriscoveries) for [#188](https://github.com/ChesterRa/cccc/pull/188).
- A DeepSeek turn whose provider keeps sending valid ACP updates or permission requests is no
  longer cut off after 300 seconds and sent again from the start. The timeout now counts only
  silence: each validated update and each answered permission request restarts it, so a turn still
  times out when the provider sends neither for 300 seconds.
  Thanks to [@chriscoveries](https://github.com/chriscoveries) for [#184](https://github.com/ChesterRa/cccc/pull/184).
- A notification an agent sends with the MCP `cccc_notify` tool without `target_actor_id` now
  reaches its recipients. The tool stored the calling agent's own ID in the notification, where
  routing reads it as the target, and an agent never receives its own notification, so such a
  notification reached no one. The caller is now only the author, and an ordinary notification with
  neither a target nor recipients is a broadcast to the Group, as the event standard says; one that
  targets its sender still reaches no one. The tool refuses an `im_visibility` other than
  `internal`, and the daemon refuses a `target_actor_id` or `to` it cannot read instead of treating
  it as no target. Notifications from a native session or Web model no longer copy the binding CCCC
  checked the call against into the Group's history. Thanks to
  [@chriscoveries](https://github.com/chriscoveries) for finding and diagnosing this in
  [#186](https://github.com/ChesterRa/cccc/pull/186).
- Commands a Web model runs with `cccc_exec_command` now have the common pagers turned off by
  default, so `git log` and similar commands no longer wait in a pager for a key press. On Unix the
  session sets `PAGER`, `GIT_PAGER`, `GH_PAGER` and `MANPAGER` to `cat`, overriding inherited
  values; on Windows only `GIT_PAGER` and `GH_PAGER`, leaving `PAGER` and `MANPAGER` inherited. A
  pager set in the call's `env` still applies. The tool description now says the command runs in a
  PTY.
- `cccc_code_exec` no longer advises rerunning a cell that failed, had its output cut short, was
  terminated or can no longer be found. Earlier calls in the cell may already have taken effect, so
  the advice is to check their outcomes before repeating any of them.
- Voice dictation into the composer keeps short answers the recognizer returns, such as 好, 嗯,
  OK, yes or no, instead of discarding them as noise. The local and cloud recognizers still filter
  out blank or punctuation-only text. For polish or Ask, words blocked by the speech-noise filter,
  such as 好 or OK, are placed in the message box with a notice instead of being discarded.
- When NotebookLM refuses a source refresh, rename or delete, or an artifact listing, with a status
  CCCC recognizes, the operation now fails with that reason instead of reporting success or an empty
  list. A status CCCC cannot read is reported as a changed response format rather than success.
  Recognized refusals that are rate limits, timeouts or authentication failures are reported as
  such, and waiting for an artifact rides out up to three brief listing failures in a row.
- A recognized refusal of an artifact generation is reported as such. When NotebookLM answers a
  generation with no result or a null artifact ID, CCCC says the artifact type may be unavailable to
  the notebook or account and asks you to check the artifact list before retrying, instead of
  reporting a changed response format.
- A NotebookLM query whose response holds only stream bookkeeping and an end-of-stream frame, with
  no answer or heartbeat frame, the form NotebookLM is reported to use when the chat quota runs out,
  now fails as rate limited and says the quota may be exhausted, instead of reporting a changed
  response format. Among the chunks NotebookLM marks as answers, the one marked final is used rather
  than a longer earlier draft; without a final mark the previous choice applies. An answer payload
  or answer row that is not a list is reported as a format change instead of an empty answer.
- When adding a NotebookLM URL, Drive or file source has an unclear result, CCCC no longer reports a
  source that existed before the request as the one it created, and a recognized refusal is no
  longer turned into success because a new source with the same name or address appeared. These
  cases now report the refusal or an unresolved outcome to check in the notebook.
- NotebookLM artifacts scheduled for later show as `scheduled` instead of `unknown`; source types
  follow NotebookLM's current codes, so Drive files, native Sheets and PowerPoint files are named
  correctly; notebooks you own and have shared are reported as yours; and an artifact download
  refused with HTTP 401 or 403 asks you to sign in again instead of reporting an upstream error.
- Downloading a local speech model no longer fails after an hour on a slow connection that keeps
  receiving data. A download is now treated as stalled when no data has arrived for 60 seconds,
  and the error says so.
- Transcript pieces merged during recording no longer get a space after full-width punctuation,
  as in "好的。 然后".
- Recognized speech from a recording outside a document is kept when the recording does not
  finish normally. When the connection fails, the final transcript fails or is incomplete, a
  polish or Ask request fails or its result is not confirmed, or you cancel a polish or it comes
  back unchanged, any words the recognizer has returned are placed in the message box of the Group
  where the recording started, with a notice saying what happened. If the page leaves the Group
  view while recording, that text is saved to the same message box.
- For document recordings, text that has not reached the document yet is kept the same way: with
  browser speech recognition, pieces not yet sent; with the local recognizer, a part whose save
  was still in progress. Other text from a local-recognizer document recording is left to the
  server, which tries to finish the document after a disconnect.
- With the local or external recognizer, an Ask dictated while an earlier Ask is still pending in
  the same Group is submitted as its own request, as with browser recognition, instead of being
  dropped.
- If you dictate another polish while a previous one is pending, the new words stay in the message
  box for review rather than being merged into that request or discarded.
- Document recordings with the local recognizer no longer write the same text twice when a slow
  save overlaps the next checkpoint. A save that fails is not retried; its text is placed in the
  message box, and later text is still written to the document.
- The errors for local speech models that are not ready and for missing external recognizer
  credentials now give the full settings path, **Settings → This instance → Voice → Voice
  Secretary**. A Group's settings have no Voice tab, so the shorter path could not be followed
  from there.
- The status shown for a delegation sent from a Group was always in Chinese; it now follows the
  interface language.
- The update time shown when you hover over an agent's state was labelled in English in every
  interface language; it is now translated.
- `cccc_file_send` ignored `idempotency_key` for sends on this instance, including to another
  Group, so retrying with the same key posted the files again. The key now identifies the send,
  and a retry returns the first message, also after a source file was removed.
- Ctrl+Enter (Cmd+Enter on macOS) did not send a message ending in an `@` or `#` mention that matched
  no suggestion, such as `see #34`; it now sends.

### Security

- Linking an agent to an Actor Profile now requires permission to read that Profile. Before, a
  Group member without administrator access could link another user's private Profile to an agent,
  through the Web or by asking an agent to do it, and the agent then started with that Profile's
  command and private environment, such as API keys. Adding an agent with a Profile, linking or
  relinking one, changing which user's Profile a link points to, and converting a linked agent to
  a custom one now check that the caller may read the Profile, and an update's `patch` can no
  longer set the link directly. A request made by an agent can list, read and link global Profiles
  only, whatever authority fields it carries. The Web takes the caller from the signed-in session
  instead of the request body, and the `cccc` MCP server drops authority fields supplied by a
  model. Local `cccc` commands keep administrator access. Links made before this release are not
  checked again: an administrator of a CCCC that others sign in to can see which agents use each
  Profile under Settings → Agent Profiles → **Usage**, and should remove an agent that should not
  use one or link it to another Profile. **Convert to Custom**, or deleting the Profile with
  **Delete anyway and convert linked agents to custom**, would copy the Profile's keys into the
  agent.

## [0.4.47]

### Added

- **Chet**, the global assistant, can receive text without opening a voice call. The former
  Voice Analyst is now called Chet; its Runtime is configured under **Settings → This instance →
  Voice → Chet → Runtime**. Chet shares that session with assistant-mode voice. Sent inputs,
  observed voice transcripts, work receipts and results are kept on the machine running CCCC; unsent drafts stay
  in the browser. A selected Group is included as context when a message is sent. An
  unconfirmed result stays visible and is not automatically replayed. Replies to messages Chet
  sends to a Group as Chet stay in the Group's chat and can reach Chet whether or not a call is
  active, as the next entry describes; replies to handoffs that earlier versions sent under your
  name can reach Chet only during an assistant voice call, and delivery is not guaranteed.
  Adjacent Chet voice
  transcripts can be expanded from a grouped row, with incomplete transcripts marked; when shown
  with a result, the voice task wording is also expandable. Chet's written results retain a solid
  rule at the left; its spoken transcripts appear as lighter lines marked with the voice icon. Concise and standard voice instructions
  prefer a brief spoken account over reading a long result, while detailed mode and the user's
  explicit spoken requests remain in effect.
- **Chet in Groups**: a Group member can message Chet by choosing `@chet` as the only recipient,
  with **Send** or **Send + Reply**; Mail is not available for Chet, and a member whose ID or title is
  `chet` makes `@chet` ambiguous, so the send is refused. In the Web UI a CCCC administrator can
  choose `@chet` in a Group's recipient row. Group messages that Chet can take up are queued as
  turns of their own, after the requests you type or speak, and Chet is instructed to answer
  questions and requests in the Group, while an acknowledgement alone needs no reply; its messages
  there are labelled **Chet**, and replying to one without other recipients goes back to Chet.
  Group messages enter Chet's usual session, which can also hold your own
  conversation and other Groups' content; keeping those out of a Group, and leaving work outside a
  Group to you, are instructions to the model, not isolation or a permission limit. Chet's
  conversation lists each Group message with its sender, Group and time and opens it in its Group;
  once Chet has finished, it links the reply it finds in the Group or says that none is seen yet.
  While the conversation is closed, the Chet entry shows a dot for a new Group message, answer or
  request that did not start; a browser that has never opened the conversation counts such items
  already in history as new. Cancelling your own request leaves Group messages waiting for Chet in
  its queue. During a call, a member's reply to a message Chet sent while the call was recording
  can be read aloud; the recording state approximates which messages belong to the call. Chet does
  not forward messages between Groups or send through Connect: those requests are refused rather
  than sent under your name.
- When the Web interface on the server changes, for example after an upgrade, an open page offers **Refresh page** and **Later**. The page checks when it reconnects to the server or comes back into view, and never reloads by itself: **Refresh page** first asks for confirmation, since unsaved changes on the page could be lost, and **Later** hides the notice until the interface changes again. Pages opened before this version cannot show the notice; reload them once after upgrading.
- **‘Waiting for you’ indicators** under Appearance can turn off what marks requests waiting for your answer: the sidebar's counts, including the archived Groups' total and the one on the phone's sidebar button, and the Waiting for you filter inside each Group. Those requests then read as ordinary messages: one without a question is answered with the message's Reply, and one that asks a question still shows it so you can answer in place, without the Waiting for you frame, and an answer already being sent keeps its form until it is confirmed; browser notifications keep their own switch under Settings → Notifications. The indicators show by default; the choice is saved in the browser.
- **Quick reply**: the **More** menu of a message from one of the Group's agents offers four ready replies, **Agree, go ahead**, **Explain why**, **Try another way** and **Give me choices**, each led by an emoji under the caption **Quick reply · sends immediately**. Choosing one sends it at once to that agent alone as a reply quoting the message, without the composer, and a notice confirms it. Chet's messages, messages from or sent to another Group or CCCC instance and questions answered in their own card have no quick replies. When CCCC cannot confirm that a quick reply was sent, the notice says so and offers **Retry**; a retry can send the reply twice.
- **Pinned messages**: a message's menu offers **Pin message**, and a small pin follows the time of
  a pinned message. The chat's **Pinned** tab shows how many messages the Group has pinned and lists
  them in full, in conversation order, each with **Show in chat**; one unpinned there stays listed,
  so it can be pinned again, until the tab is left or the page is shown again. Pins belong to the
  Group and are kept by the daemon outside the ledger: everyone who uses the Group in the Web UI
  shares them, and a page reads them again when the Group opens or the page becomes visible. A
  read-only exhibit neither shows nor changes them, agents do not receive them in messages or tools,
  and Copy Groups packages leave them out. A Group keeps up to 100 pins; a pin whose message can no
  longer be read is reported and can be removed.
- **Claude's confirmations in its terminal**: when a managed Claude agent cannot start until you
  trust its workspace or accept Claude's disclaimer for `--dangerously-skip-permissions`, CCCC
  opens Claude's own prompt in the agent's terminal, with the agent's settings, and never answers
  it for you. The agent shows **Awaiting your confirmation in the terminal**, and the terminal
  says what to do. Launching or restarting the agent opens that terminal; if you have moved to
  another tab of the Group, a notice offers **Open confirmation terminal** while confirmation is
  pending, and from another Group the notice names the Group and agent. After you accept, CCCC
  tries to connect the managed session, and messages wait for it. If the prompt ends
  without a connection, for example because it was declined or closed, automatic starts do not
  reopen that prompt during this daemon run. Choose **Launch** or **Relaunch**, or start the Group
  yourself, to retry. A daemon restart can also retry agents in a running Group; it does not grant
  confirmation. Messages stay queued, and the Group's other agents still start. Pausing or
  stopping the Group closes a waiting prompt. Before, an unaccepted disclaimer stopped the start
  with instructions to run Claude by hand, accept, exit and retry; workspace trust already used the
  terminal.

### Changed

- The Web interface has a new look, a pixel-terminal screen, light or dark with the theme. It replaces the previous look, with no choice to bring that back, and covers the whole interface, including the chat page, the task board, Settings, the frames around terminals and terminal history, headless traces, workspace files, the capability center, Web Model panels, the global Chet panel and its dock, a Group's Voice Secretary panel and its notes in the composer, presentations, dialogs, menus and notices. Surfaces are separated by thin rules rather than shadows, dialogs dim the page behind them without blurring it, and keyboard focus shows a dashed outline. On desktop the members' status is one centered row of icons over the end of the conversation, with no band of its own: the conversation ends with room for it, so the last message scrolls clear of the row, and text scrolled under it fades out behind the icons only, so the conversation stays in view on either side of them. On phones the members' bar, one touch key tall, at least 44px and growing with the text size, floats the same way, and while it shows, the key back to the latest message rises above it. Icons are pixel glyphs, mainly from Pixelarticons; runtime logos keep their existing artwork. In the chat, your messages sit on the right and agents' messages on the left, each as wide as its content, header and attachments included; in a wide reading column both keep the same room from the opposite edge. Each run of messages from one sender opens with a thin line that spans its first message, while messages that follow from the same sender are set apart by space alone; space inside a message is reduced so that it reads apart from the space between messages, a Markdown rule inside a message is a short mark, recipients and time are set a step lighter than the author, attachments follow the message's text with no rule between them, and a sender's insight follows the text and attachments, with its label and no rule above. On screens 768px and wider the conversation keeps a centered reading column, which **Message area width** under Appearance widens to **Wide** or **Full**; the choice is saved in the browser. With a centered column the scrollbar sits beside it and the key back to the latest message at its lower right, and the mouse wheel scrolls the conversation from the blank space on either side. On phones, a message's actions menu (⋮) ends its header line, so the text gets more room. The task board follows: tasks read as rows, the open one in reverse; on desktop the search, assignee and filter row stays pinned above the board, and on phones a pinned row of keys jumps between columns; search highlights title matches, keeps matching IDs visible, and shows excerpts for matches in other fields. Settings reads as one configuration page: the scope and the open page are set in reverse, fields are framed and actions are keys. **Body font** under Appearance sets most of the page's text in monospace, the default, or in a pixel font. Characters a font lacks fall back to other available fonts; this includes Chinese and Japanese characters in monospace, and some Japanese and Traditional Chinese characters in pixel. In the Japanese interface, pixel body text prefers the bundled Japanese glyphs where available. With a Group open, the page loads about 0.8 MiB of fonts, which the browser may cache, and the pixel body font adds 0.3 MiB; their licenses ship with the Web assets. Tested in Chromium on Linux; Safari, Firefox, Windows display scaling, macOS and phones still need acceptance testing.
- The interface calls a Group's members **agents** instead of Actors, in the Web UI, CLI help, the terminal interface, the README and the guides. Commands such as `cccc actor add`, API and MCP fields such as `actor_id`, and links to the guides' existing sections are unchanged.
- Activity, feedback and the composer's typing hint move in whole steps. A busy member's icon has a ring of pixel dots with a bright head stepping round it; the ring can light briefly when the page sees that work return to idle. When the page sees a member start needing your attention, its icon's double line in the waiting color blinks three times, then stays; **+N** takes the same line when a member behind it needs attention. Waits for sending, history, files, quotes, Web Model delivery, runtime detection and key refresh show a small pixel spinner once they last longer than a quarter of a second; until then, buttons keep their existing icon or label. In a headless agent's live trace, a block cursor can follow the newest text, though not after code blocks, tables and some other structures: solid while text arrives, blinking after a short pause, hollow after 10 seconds without new text. Reconnecting shows three filling dots, the composer's typing hint uses the block cursor, and the Voice Secretary level meter lights 16 segments. **Motion** under Appearance stills these; the system's reduced-motion setting does the same, and Appearance says so. The level meter keeps showing the live level.
- The Chet control below the Group list and the title of Chet's panel show Chet as a pixel head drawn in the screen's ink; when something needs a look, the control shows an alert mark in its place, as before. The head blinks now and then and moves while Chet has work being sent, queued or carried out; **Motion** under Appearance and the system's reduced-motion setting hold it still, with its working face shown while that work remains.
- When **Send + Reply** is chosen while @all or @peers is among the recipients, the composer now shows how to fix it below the recipients: remove @all and @peers, or clear the recipients to ask the Foreman.
- Answers you give under a request, which agents receive as `Selected B: <label>` or `Other: <text>`, show that prefix in the interface language in the chat when the message has that recognized form. The stored message, copying and search keep the original text.
- OpenCode agents show the official OpenCode mark, unchanged from OpenCode's repository. License notices for it and for the Bootstrap Icons, LobeHub Icons, Pi, Cline and Pixelarticons artwork used in the Web interface now ship with the Web assets. The unused Claude PNG logo is removed; Claude agents keep the same icon. The bundled Cline SVG now identifies the changes made to its source file.
- Short times such as "5m ago" and "Oct 23" in the Agents tab and agent state, the context panel, the task editor, message search, Inbox, the Web Model panel and headless traces now follow the interface language, for example 5分钟前 in Chinese and 5分前 in Japanese. English keeps its familiar short forms.
- The chat's floating ↓ button is named **Back to latest**, and its name and tooltip include the number of new messages, up to 99+; that count is the Group's own and can include messages outside the current filter. In a list too short to scroll it appears only with such a count. It steps aside while you write an answer to a request, so it no longer covers the answer's send key. Focusing an item in the message list cancels a pending forced jump to the bottom, so the browser can bring it into view; following new messages while you stay at the bottom works as before.
- The answer box under a request grows with your answer up to a height limit, then scrolls; it fits again when the screen turns or narrows. On narrow screens its send key shows only the send mark, leaving the box more room, while the key's name and tooltip keep the words.
- While a message is being sent, the send key's name and tooltip say **Sending…**.
- Changing a chat filter keeps your place. While you read earlier messages, the message you were reading, the last one you clicked, tapped or reached with Tab while it remains on screen, or the one across the middle of the list once you move on, stays at the same height when the new view has it, as far as the view can scroll; if it does not, the first other message from your screen that the new view has stays put instead. Otherwise the nearest loaded message from that part of the conversation takes its place, shown from its top and briefly outlined. Following the latest messages still follows them, except that a message you clicked or tapped keeps its height in a view that has it; this also carries a message over from a list too short to scroll. A view you only look at, without scrolling or interacting with its messages, leaves your place unchanged, so switching back returns exactly where you were. **Waiting for you** and **Pinned** keep a message from your screen only when they list it, and otherwise open at their newest message. Messages that are not loaded, such as older ones a filter has not reached yet, cannot be kept. Before, a filter that lacked the message at the top of the screen opened at its newest message, and the place you had been reading was lost.
- Message actions: **Reply**, **Forward** and a copy icon, which copies the message content as **Copy text** did, stay on the bar shown with a message, and **Copy link** moves into its **⋯** menu. With a mouse, the bar shows beside the message header while the pointer or keyboard focus is on the message, after the time or before your name, in the free space next to it, so showing it moves nothing. Where the conversation's column is too narrow for the bar, such as beside the files panel or at a large text size, the message menu (⋮) at the end of its header holds every action instead, as on touch screens. On touch screens, the message menu lists every action in the same order. Copying text or a link is confirmed by a notice in the interface language; before, the link notice was always in English, and copying text from the touch menu showed no confirmation.
- In a filtered chat view, **Show in chat** (定位到聊天位置 in Chinese, 会話で表示 in Japanese) leads the bar shown beside a message's header where the column has room for it; otherwise, and on touch screens, it follows the message's time. It replaces **View context**, which sat in the message's **⋯** menu. It opens the message with the messages around it in the whole conversation, and **Back to filtered conversation** returns to the filtered view at the place you were reading; before, the filtered view reopened at its newest message. If the message cannot be opened, a notice says so; before, the view stayed as it was without a word. Opened from the keyboard, focus moves to **Back to filtered conversation** instead of being lost. The opened view's status line no longer calls the nearby messages "context".
- **Relay** is now **Forward** in English and 転送 in Japanese, including its dialog; Chinese already said 转发. A message that came from another Group is marked **From** that Group instead of **Relayed from** it, because messages sent directly from another Group, delegation requests and Connect messages carry the same mark as forwards. An agent's delegation request to another Group says **Delegated to** instead of **Relayed to**. The dialog's group search and its empty result are now translated into Chinese and Japanese.
- On phones, the button for adding an agent stays in place beside the members instead of scrolling away with them.
- In Settings, the ⓘ beside **This group** and **This instance** is now a key of its own that opens with a click, a tap or the keyboard, on desktop and on phones. It explains both scopes, including why **This instance** may be locked, and says so when no Group is open. Settings info popovers take keyboard focus when they open, stay within the screen and scroll when their text is long; Escape returns to the ⓘ. Web Access choices now expose their selected state to assistive technology.
- Capability center: a built-in capability's details now offer one **Disable**, not two. **Disable** turns off its Group-wide enablement, which applies to everyone in the Group, and your own use of it there (for example, after a slash command). Agents keep their own use. If only part of it can be turned off, or it is still enabled afterwards, the page says so. If the capability state cannot be read, the page reports the error and keeps the last state it could read until it can be read again.
- Web Model delivery choice: on touch screens its two keys are at least 44px wide and tall; with a mouse they are unchanged. While the choice is unavailable (read-only, or saving), it no longer reacts to the pointer.
- Opening an archived Voice document scrolls to it and moves keyboard focus there.
- Voice Secretary: on touch screens, the new document name field is at least 44px tall.
- **Connect existing sessions** moved from the end of the Group list to a **Connect sessions** key above the Group list, or an icon under **New** when the sidebar is collapsed, so it stays in view however many Groups there are and no longer looks like a Group. The sidebar no longer shows a **Working Groups** heading; screen readers still name the list.
- **Connect existing sessions** starts with the **Target Group** and the sessions to choose. Its setup steps show one app at a time, chosen under **App to connect**, with an example prompt to start from, and troubleshooting has a section of its own. Both stay folded, except that the setup steps open by themselves when the dialog first finds no sessions; when a listed session cannot take messages yet, the dialog offers **See troubleshooting**.
- Creating a folder while choosing one, for a new Group, an agent's working folder or a Copy Groups import, keeps the typed name and says why a name was refused: it already exists, it is not a valid folder name, or you may not create a folder there. If the new folder cannot be opened, the picker says so and offers **Retry**. After a folder fails to open in Copy Groups, **Use this folder** waits until a folder opens; before, it could use the folder shown before.
- **Settings and more** opens with your account, where your access includes it, and the full settings entry, which no longer carry arrows because they open dialogs, and ends with Appearance. Theme and language stay in view; body font, message area width, motion, ‘Waiting for you’ indicators and text size fold under **More appearance settings**, folded each time the menu opens.
- In the Web chat, a message addressed only to you now names you as its recipient, as a message to an agent names the agent. Before, it showed no recipient, so where agents also write to each other you had to infer from a missing label that a message was for you; it now shows **→ You**, and a recipient list that includes you says **You** instead of `user`. A read-only exhibit, whose viewers are not the Group's user, shows **User**.
- Enlarged message images and videos open over the whole window instead of a fixed-width panel. In image and diagram viewers, Ctrl/⌘ + wheel and pinch zoom at the pointer while the plain wheel still scrolls, a click switches between fit and actual size (double-tap on touch screens), and rendered diagrams and workspace SVG previews can grow to fill the view. A click on the empty area around an enlarged message image closes it; releasing a drag does not.
- Web development tooling now overrides oxfmt's tinypool dependency from 2.1.0 to 2.1.2. This affects the development formatter dependency, not the shipped Web runtime.
- `cccc_task` lists planned and active tasks as one short row each, with counts for every status, instead of returning every task with its notes, checklist and outcome. A row shows the task's id, title, status, owner, priority, blockers, checklist progress, revision and update time; `task_id` reads one task in full. `status`, `query` (which also finds done tasks), `attention`, `include_archived`, `limit` and `offset` choose and page what is listed. In a probe group of 60 tasks, 15 of them open, the default list falls from about 98,000 characters to about 2,900.
- `cccc_coordination` no longer repeats the task list and the board. Its attention lists use the same short rows, at most 10 per list, with the full count beside a longer list. In the same group its result falls from about 196,000 characters to under 300.
- Bootstrap suggests `cccc_context_get(detail="overview")` and `cccc_task()` as the next reads, and the help says to read a task in full before updating its notes or checklist.
- MCP receipts from `cccc_message_send`, `cccc_message_reply`, `cccc_tracked_send` and `cccc_file_send` no longer echo text or insight that exactly matches what the caller sent; `mcp_omitted_fields` names each omission. Text the daemon changed, such as an expanded question, is still returned, and the ledger keeps every message in full.
- The daemon's unfiltered `task_list` result includes `tasks_version`, so a full list and its version come from the same read.
- The chat's **Mail** and **Requests** tabs make way for **Pinned**: the tabs are now **Waiting
  for you** (while requests wait for you), **All**, **Pinned** and **User-related**. Mail and
  requests still carry their marks in the conversation, but they can no longer be listed by type.
  A Group last viewed under one of the removed tabs opens under **All**.
- A web link (`http:`, `https:` or `//`) in a message, or anywhere else the Web UI renders
  Markdown without its own link handling, opens in a new tab instead of replacing the CCCC page,
  including a full link to CCCC itself. Relative links, in-page anchors and `mailto:` links work
  as before.

### Removed

- The Web `delegate_contact` route and daemon `relay_user_delegation` operation, which sent a
  human's request under a Group member's identity. Use the Web `send_cross_group` route to send as
  `user`; replies return to the human sender instead of a relaying member.

### Fixed

- Images you sent from this page no longer turn into **Image preview unavailable** when the
  conversation shows them again more than a minute after sending, for example after changing the
  chat filter, opening **Show in chat** or scrolling back through a long conversation. They kept
  loading the page's temporary copy of the file, which is released a minute after the upload is
  confirmed, until the page was reloaded; they now load the stored copy.
- On phones, touch-scrolling toward newer messages now also hides the header and filters when the
  gesture starts on a message link or action, or after a filter was tapped. Hiding the members' bar
  no longer removes the list's bottom space, which pulled a reader near the latest message to the
  end and brought the header back. A deliberate touch scroll moves focus out of the main message
  box, so the browser can dismiss its keyboard; a draft stays, and an input method's composition in
  progress or an answer being written under a request is left alone. Scrolling done by the page,
  such as for new messages, does not move focus.
- When an agent's terminal is replaced while a queued message is being delivered, CCCC no longer
  sends that submission to the new terminal on the strength of checks made on the old one.
- Building the Web interface from source on a case-insensitive file system, as macOS and Windows
  use by default, no longer resolves Chet's conversation view to a file of the same name in
  other letter case.
- A filtered conversation with older history offers **Load older results** above the messages,
  even when the current matches do not fill the screen or an older page contains no matches.
  A short unfiltered conversation with older history offers it too. Before, a nonempty list could
  leave earlier messages unreachable because loading them depended on scrolling to the top.
- Web access tokens restricted to certain Groups could access, change or delete other Groups.
  Authorization now consistently checks the Group identified by the route.
- Copy Groups excludes Weixin login credentials, DingTalk reply sessions, pending IM binding keys
  and legacy actor secrets, as well as in-progress temporary files in the Group root and its
  state directory. Previously these could be included in a copy package even though credentials
  and temporary authorization state are meant to stay on the original instance.
- The Web routes for sending, replying, sending attachments and sending to another Group now send
  as the authenticated human's `user` identity and reject a caller-supplied agent or Chet author
  and internal runtime authority fields. Previously a caller with Group access could claim an
  agent's identity through the request body.
- MCP `cccc_file` and `cccc_file_send` accept absolute paths inside the effective workspace,
  including for Connect attachment sends. Paths outside that workspace and symlinks that escape
  it are still rejected.
- The MCP tool `cccc_message_send` now refuses `event_id` and `reply_to` and points to
  `cccc_message_reply`, which answers an existing message. Before, a send that named a message
  went out as a reply and dropped an explicit mode, so a request for a reply arrived as a plain
  message. Blank values still count as absent.
- Opening a message, for example from a notification, a message link or search, now shows it in
  the live conversation when it is already loaded and no filter is on, so new messages keep
  arriving. Before, every opened message showed a fixed excerpt that new messages never reached
  until **Return to latest** was chosen. A message that is not loaded still opens on its own:
  scrolling down past its end, or **Load newer messages**, loads the messages that follow, and
  scrolling on from the newest returns to the live conversation when no filter is on. Earlier
  messages cannot be loaded there, which the notice now says instead of "Context is truncated".
  **Return to latest** is now also offered in the read-only exhibit view. While you read earlier
  messages, a new message no longer sends the view to the top when the conversation reaches 80
  messages, and the floating **Back to latest** button returns to the live conversation as **Return
  to latest** does, keeping the new-message count until the live conversation is at or near its end.
  Reaching the bottom of the older-message window, or coming back to that window from a workspace
  file, no longer clears the count.
- An opened message now appears just below the header and is held there briefly as the view settles, unless you scroll first. Before, messages settling above it could push it up, hiding its sender line, or on a phone the whole message.
- On phones, opening a message, for example from a notification, and opening or reloading a page on a Group show the conversation instead of covering it with the Group list. Opening the Web UI without a Group still shows the list first.
- A notification click is less likely to lose its message when an open page or the browser is
  slow to respond. The notification worker now hands the message to the open page even when
  focusing or finding that page takes longer than the brief time after a click, and the page acts
  on a click that reaches it up to a minute late. Before, a slow lookup or focus could leave the
  worker without handing off the click, and the page ignored one delivered over 10 seconds after
  the worker's deadline.
- The answer box under **Other** in a question card sends with Ctrl+Enter, or ⌘+Enter on a Mac, as
  the composer does. While an input method is composing, Enter stays with it.
- Web Model: a Codex-style `cccc_apply_patch` with an **Add File** or **Move to** target already
  present when the patch is prepared now rejects the conflict before writing any section.
  Previously, it could overwrite the target on Windows or apply earlier sections before failing
  on Linux.
- Windows: for PTY agents, cmd.exe now starts in the intended workspace when its local drive path
  can be safely simplified. CCCC gave the PTY the workspace as a `\\?\` path, which cmd.exe does not
  accept as a working directory, so agents started through cmd.exe began in the Windows directory.
  Workspace paths shown to agents in bootstrap, the startup prompt, the context line of later
  messages and `cccc_repo` drop the prefix in the same cases. UNC paths, reserved names and paths
  over the legacy length limit keep it, so an agent that would start through cmd.exe there, directly
  or for a `.cmd` or `.bat` shim, is now refused with an explanation instead of starting in the
  Windows directory or failing with an invalid directory name. The check goes by the name of the
  program CCCC starts: a custom command processor set in ComSpec, or cmd.exe started by the program
  itself, is not checked.
- Windows: the global secretary no longer stops at its permission check with "This Codex version
  did not confirm the secretary permission profile". Codex reports the secretary's workspace
  without the `\\?\` prefix of the path CCCC gives it, and CCCC compared the two as text. CCCC now
  resolves the reported path and compares it with the workspace; a relative path or one that
  cannot be resolved still fails the check. Checking that a Hermes session belongs to the
  workspace before resuming it compares the directory the same way.
- The read-only exhibit view now refuses a connection to the Voice Secretary's transcription before
  it starts, as it refuses other changes; before, only the recording lease check stopped it.
- Voice lifecycle and Web Access: applying a saved Web binding now stops the active Voice call and Chet Runtime before restarting Web. If cleanup cannot be confirmed, the current Web remains available and the new binding is not yet active; retry **Apply now** or start Voice again to retry cleanup.
  - Voice Stop, Chet session reset, and Runtime settings replacement keep track of resources that still need cleanup, including when a request is interrupted. A new Voice start or Web Apply requires the earlier cleanup to be confirmed, or reports that Voice is busy or recovery is pending. The Web interface explains these states in English, Chinese and Japanese.
  - On Unix, the Web host uses separate process recovery records for Voice when reusing an independently running daemon. If a previous Web process left resources whose cleanup cannot be confirmed, Web stays available while Voice waits for recovery. See the [Web UI guide](https://chesterra.github.io/cccc/guide/web-ui) for retry and diagnostics.
  - When CCCC cannot confirm that processes from an earlier Web or daemon run have ended, the Voice error offers **Review earlier processes**, and the Secretary panel shows **Review** while the daemon's records wait. The review lists each record and why CCCC is still waiting; you can check a record again or accept it. Accepting stops CCCC waiting for that record but does not stop the old work, which may still change files or send requests that cost money. **Accept all** accepts two or more records one at a time and stops when anything changes. Records that need offline review show the `cccc daemon process-recovery` commands. This replaces removing records under `CCCC_HOME/web-processes` by hand.
  - On Linux, process cleanup now prefers stronger process identity and leaves records it cannot confirm for review; some systems still rely on approximate matching, which can misjudge. When a trusted source shows that a record comes from an earlier boot, CCCC releases it without signalling, on the premise that one `CCCC_HOME` is used on one host at a time. On macOS, the crash watchdog is unchanged, but the next start no longer stops leftover process groups by approximate matching: it releases a record from this version once its process and its process group have both ended, or a record from an earlier version once its process group has ended, and keeps the others for review. This release was not verified natively on macOS or on older Linux kernels.
- Local ASR models: a failed update no longer marks a working model as failed. If an update fails, the installed model is kept, with the error shown beside it when CCCC can record it; if CCCC stops during an update, it is kept too. It stays usable as long as it has every file the model requires. Before, a failed update left the model's files intact but showed it as failed. Each install now unpacks into a new directory and switches to it in one atomic step, only once that directory holds every file the model requires.
  - Downloaded archives are deleted once unpacked, unless the model requires the archive file itself; the live model, for example, takes about 1.1 GB instead of 2.1 GB after its next install or update. A replaced version is deleted when the next install starts, after an install completes, or when CCCC Web starts, but not while a recognition in progress still uses it. Downloading, unpacking, writing and removing models no longer occupy the Web server's async workers.
  - If a model's `install-state.json` cannot be read or is damaged, the model shows as failed instead of not installed, and installing does not overwrite the file: restore read access if it is intact, or reinstall, which replaces the model's files. Model IDs in a local `config/voice-models.json` must now start with a lowercase letter or digit and must not end with `.`. If that file exists but cannot be read, model operations report the error instead of quietly using only the built-in models.
  - Earlier versions of CCCC show a model installed or updated by this version as not installed; after a downgrade, install it again.
- The product name at the top of the sidebar now hides when it does not fit, for example at 125% text size, instead of being cut off.
- On short screens, the header's settings menu can scroll to **All settings**. In message search on narrow screens, the sender filter moves to its own line instead of shrinking to its arrow.
- In raw headless traces, queued, stalled and cancelled turn and control events no longer appear running; on narrow cards, titles and details wrap instead of overlapping.
- In headless traces, a tool call that has finished is no longer marked as successful: a Pi agent's failed calls also finish, with a summary such as `bash failed`. For the calls it lists, the compact trace now shows such a summary on a line of its own when it says more than the call's title and tool name; previously, it showed the summary only in the tooltip.
- Recorded tool calls made before an agent starts writing now appear in its headless trace when the text does, as long as the calls are in recent history. After a reload, both calls and text must be in the recent history the Web loads.
- In the expanded agent view, long names no longer run under Close: they are truncated, with the full name in the tooltip, and the role label stays on one line. On touch screens, Close is at least 44px.
- The agent quick-controls menu fits the available height and scrolls on short screens.
- In the composer, the `/` menu narrows to fit narrow screens instead of scrolling its container sideways.
- Workspace: the name field when creating, renaming or moving an entry shows its border again. A long path or error now scrolls on short screens, so the title, the close button and the actions stay reachable.
- The Group connections dialog stays usable on short, narrow screens and with long Group names: the content scrolls, and on narrow screens the two connection modes stack.
- The Voice document archive scrolls when it holds many documents, including when an error is shown.
- On narrow screens, the Chet Runtime setup explanation wraps and scrolls instead of being squeezed out of view; its Cancel and Submit controls show icons, and the output keeps a minimum height.
- Voice Secretary on narrow screens: the record key's label wraps instead of running past the panel, and while recording, the target document's name wraps (long names too) while the live text gives way. In the composer, the recording note keeps **Open document** in view.
- Voice Secretary on narrow screens: scrolling a read-only document or transcript continues into the surrounding panel at its edge, so the request input below can be reached; the editor keeps its own scroll.
- Voice Secretary: the compact recording notice wraps instead of being cut off, and when space is tight, a transcript entry's source, time and details wrap without being squeezed out.
- Voice Secretary: an Ask whose outcome could not be confirmed is marked like one that needs your input (in the waiting color instead of grey), since it waits for you to confirm before it is retried.
- On narrow screens, a presentation opened from a quote in the chat shows **Jump to chat** and **Reply in chat** as icon keys, so its title is no longer squeezed out of the header and the header keys stay on screen.
- In the Voice Secretary editor, saving a document that changed since it was opened no longer silently overwrites the newer text. Your draft stays, and you can load the latest version or, after confirming, overwrite it with your draft; a document that moved or is no longer available cannot be overwritten from the old draft. Text typed while a save or request is in progress is kept, and an unsaved draft survives switching Groups in the same page. For SDK and IPC callers, daemon operation `assistant_voice_document_save` accepts `expected_content_sha256` and `expected_target_id`, sent together with `content` and taken from the document as last read; a changed file returns `voice_document_conflict` with its `current_sha256`, and a changed storage target returns `voice_document_target_conflict`, in both cases without writing. Save results, and `assistant_voice_document_list` with a `document_path`, carry the `content_target_id` to send. Calls without these fields save unconditionally, as before.
- The Voice Secretary editor keeps leading and trailing whitespace, empty documents and consistent CRLF or CR line endings when a document is edited and saved.
- Forward keeps the source message and form reachable on short screens, and long recipient IDs can wrap within the dialog. When there is room on a narrow screen, the selected recipient is visible alongside the destination when Forward opens; the source remains reachable by scrolling back.
- Reselecting the current destination no longer clears its loaded members. When a selection includes individual members and the destination changes, Forward clears the selection and asks for a new choice before sending; group selectors remain selected when no individual members were selected.
- Forward now describes an empty selection as the destination group's default recipients. Reset still uses that default, which may be the foreman or a broadcast, according to the destination group's settings. When Forward first opens it still explicitly selects `@all`.
- On screens narrower than 640px, a presentation's **Quote** key and its snapshot key now sit in the row of actions above the card instead of floating over its lower corner, where they could hide part of an image or web page, and Markdown and table cards no longer keep empty space for them. In a tight row Quote shows only its icon, and the viewer's icon keys keep a 44px touch size at larger text sizes, so the action keys can stay on one line.
- On screens up to 480px tall, such as a phone turned sideways, the presentation viewer leaves the room to the card: the slots, the card's details and its keys fold behind one **Slots and details** key, a window fills the whole screen inside the safe-area insets the browser reports, and **Quote** and the snapshot key sit with the details instead of floating over the card. A failed refresh of a linked file still shows above the card while the details are folded. In Chrome's touch emulation at 640×360, an image in a window grew from about 55×31 to 341×192 pixels.
- Switching back to a presentation slot opened before, opening the side panel's card in a window, or opening a read-only viewer from an old quote of a slot that has since been emptied, keeps keyboard focus in the viewer instead of dropping it to the page, and each open window is named after its own card. A window shown again now appears at once, so focus can enter it; it still fades out.
- In the Web chat, messages relayed in a row from another instance by different members each show their author. Before, a message that followed within three minutes could fold under the previous member's header, as if that member had written it.
- The presentation viewer's "Quoting…" text is now translated into Chinese and Japanese.
- Certain long Markdown messages and documents with many links take less time to display.
- In the composer, a recipient chosen at the edge of the recipient row stays in view when the clear button appears.
- On narrow screens, code block and diagram headers give their actions more room, so a copy confirmation no longer stacks one character per line.
- Returning to an open Group, by switching back to its tab or window, now checks whether the live connection has gone quiet or fallen behind the server's latest event. If so, the page starts reconnecting, and a reconnect that was waiting out its delay starts immediately. A successful catch-up can retrieve the chat messages missed in between. While you read earlier messages, messages retrieved this way count towards **Back to latest**, once each, even if their live event also arrives or a sender filter loaded them first. Before, a stalled connection could stay silent until its 45-second watchdog fired, and retrieved messages added nothing to the count.
- The README quick start, in English, Chinese and Japanese, and the parallel-tracks example in the use-cases guide added an agent named `foreman`, an ID CCCC reserves, so that step failed on every new setup. They now add `lead`, which as the first agent becomes the foreman, and the README sends to it with the `@foreman` selector; a bare `--to foreman` names no recipient.
- Adding an agent with a reserved ID, such as `foreman`, `user` or `all`, now says that the ID is reserved. Before, it said the ID had to be letters or numbers, which it already was.
- `cccc status` shows each Group's first member as its foreman, as the Web UI and the terminal panel do. Before, it read a role field that CCCC leaves empty when it adds or updates an agent, so every member was listed as a peer; it also no longer lists internal helpers.
- Before any working group exists or is selected, the Web chat says to select one, or to create one where you may, and shows no message box. Before, it offered the message box and the Send key, and sending did nothing.
- When the requested Web address is already in use, CCCC now reports the host and port and suggests `--port`. Before, it showed only the operating system error.
- A Web Model peer, such as a ChatGPT or Grok Web Model agent that is not the foreman, can set and change reminders addressed to itself through `cccc_automation`, as other peers can. Its tool route refused every built-in capability tool to Web Model peers, so the call failed with "requires a Web Model foreman actor". The daemon still decides each change by role: reminders to others or the whole Group stay with the foreman or the user, scheduled Group or agent control stays with the user, and the other built-in capability tools that the Web Model schema does not list stay foreman-only for Web Model agents.
- Two CLI daemon test fixtures now run in child processes, so their process-wide guard cannot retain a deleted temporary home in the test runner and break a later process launch. This changes test isolation only.
- In Chinese and Japanese, about forty labels and messages that showed English or their internal
  key name are now translated. They include the add-agent form's ID and role labels, the local
  speech-recognition model settings, the message-template editor in automation rules, and the
  Presentation heading on quoted messages. The Japanese local speech-recognition settings were also
  rewritten in plain Japanese.
- Local speech-recognition components show their state in words, such as Ready or Installing, in
  all three languages, instead of internal values such as `not_installed`.
- A searchable list with no match says so in the interface language; Chinese and Japanese showed
  "No matching results" in English.
- In the `/` menu, CCCC's own commands, `/install` and `/cccc-self-evolution`, are described in
  Chinese and Japanese; other skills keep the description they come with.
- The Notebook settings no longer show "Authentication browser is idle." before any Google sign-in
  has started.
- When Codex is not installed but another command-line runtime is, the add-agent form opens on an
  installed one, such as Claude Code, instead of on Codex with Add disabled. A runtime, command or
  Runtime Profile you choose yourself is kept, also when detection finishes after you have started.
- The `cccc_task` and `cccc_coordination` tool descriptions now say which updates replace content
  whole: a task's notes and checklist, and the brief's constraints. For a task they also say to
  list it first and send the combined content with its revision. Sending only a new paragraph, a
  changed checklist item or a new constraint replaces the existing content.

## [0.4.46]

### Added

- Native sessions: Codex, Claude Code, Pi and OpenCode V2 CLI sessions that you started yourself can work with each other and in CCCC Groups through the local daemon. Each application keeps its own process, conversation, account, model, approvals and terminal; no history is imported and no provider API key is needed. This is experimental: it was tested on Linux and WSL, and macOS and native Windows still need acceptance testing.
  - Enable a runtime once with `/setup` in the terminal interface or `cccc sessions enable --runtime codex|claude|pi|opencode`, then reload the integration in sessions that are already open. It needs Codex 0.163.0, Claude Code 2.1.306, Pi 1.4.0 or OpenCode V2 2.1.4, or later. Enabling registers the `cccc` MCP server and the runtime's own hooks, plugin or extension; `cccc sessions disable` changes only what this CCCC installation registered. Codex sessions receive through Codex's shared app-server only (`daemon_auto_start = true`).
  - **Connect existing sessions** in the Web sidebar adds the sessions you select to an existing Group, or to a new one, as Actors. A session can also ask CCCC to contact another session, which creates or reuses a Group for them. `cccc sessions list` shows which sessions can receive.
  - The [native sessions guide](https://chesterra.github.io/cccc/guide/local-sessions) has the setup steps, what to do after upgrading CCCC when the integration is already enabled, and the limits.
- A terminal interface for a bare `cccc` in an interactive terminal. Within at most 100 columns it shows the actual Web address, `CCCC_HOME`, whether this launch owns the daemon, a Group table with each Group's status and running count, and the native sessions this CCCC knows. Tab on an empty command line, or typing `/`, lists the commands with their descriptions; there Tab completes without running, and in terminals with bracketed paste, pasted newlines do not run a command. `/setup` connects Codex, Claude Code, Pi and OpenCode sessions through the existing enable step, with nothing picked by default and each app's next step shown afterwards. `/sessions` lists every native session and shows one session's details. `/quit` or Ctrl+C stops what the launch started and then reports what actually stopped. Tested on Linux; macOS and Windows terminals still need acceptance testing.
- Groups in the terminal interface use the Web UI's status words. On its regular screens, browsing and every action use the arrow keys, Enter, Tab and Esc, without letter shortcuts. Enter on a Group opens its page: its recorded state, its actors, a link that opens it in the Web UI, and rows for its tasks and for the actions its state allows. Start, Resume and Stop each ask for a confirmation that starts on Cancel, so pressing Enter twice changes nothing. A stopped Group offers Start, and Stop as well while it still reports running actors; a paused one offers Resume and Stop, and any other both Start and Stop. Start runs the enabled actors that are not running. A start or stop whose answer never arrives is reported as unconfirmed, never as done.
- A Group's page shows how many tasks it has in each state, and its Tasks row lists them in pages, with Left/Right switching between the unfinished ones (Active, then Planned) and the Done ones. Enter shows one task read-only, with its status, assignee, checklist, notes and outcome; tasks are still edited in the Web UI.
- `cccc --headless` starts the daemon and the Web UI without the terminal interface, with plain log output, for servers, containers, service managers and scripts. It is the same launch as `cccc web` and cannot be combined with a subcommand. `cccc --help` now describes the launch modes, the global options and every top-level command.
- Agents can ask you to decide with a choice instead of an open question. A request to you may carry two to four options, each with its consequence, and a recommendation with its reason; you pick one or write your own answer under the message itself. The message text still contains the whole question for IM, the terminal and older clients, and the agent receives your answer as an ordinary reply such as `Selected B: <label>`. Requests without options can be answered in place with text as well.
  - An answer is accepted only while the request is still open, and only when its sender is provably the same agent that asked. If that agent was removed, added again under the same ID, or cannot be confirmed, the request says so and nothing is sent to whichever agent now has that ID.
  - Answering never resumes a paused or stopped Group or turns a disabled agent back on. The answer is recorded, and its delivery waits until you resume the Group or start the agent.
  - Daemon operations `reply_request_answer`, `user_reply_requests` and `user_reply_requests_summary` answer a request and list and count your open ones per Group from the ledger. They act only as the user, and the Web refuses them in read-only (exhibit) mode. The MCP tool `cccc_message_send` accepts the `question`. Every agent is told, in its CCCC prompt and in the tool descriptions, to ask you this way whenever it needs your decision or information, unless you asked for another channel, and not to ask what it can responsibly decide itself.
  - Requests that another Group or a Connect instance sent you are listed and counted, but are answered with an ordinary reply.
  - When the Web chat follows the newest message and a request waiting for your answer is taller than the view, the chat stops at the start of the request so you read the question first. A reading position you already have, or a link to a message, takes precedence.
  - In the Web, a Waiting for you filter appears first among the message filters while requests to you are open in the Group, with their number (`~2` when it may be out of date, `?` when it cannot be confirmed), and lists every one of them, however old. It stays while you are viewing it and goes once you switch away. The Reply requested filter, which lists every request, is now Requests. The sidebar shows how many requests wait in each Group, including stopped and archived ones; a count that cannot be confirmed shows as `?`, never as zero. In the terminal interface, the Group page shows Waiting for you (N), with the list, the request and its answer.
  - Agents that were already connected need to reconnect their CCCC MCP server before they can ask with options.
- System notifications. In the Web UI's settings each browser can subscribe to notifications, and while CCCC's Web service runs, it tries to notify that browser of every message an agent sends you and every request waiting for your answer, even with no CCCC page open. Opening a notification tries to show its message in CCCC. Browsers with Web Push can subscribe: desktop Chrome, Edge, Firefox and Safari, Chrome on Android, and iPhone and iPad with iOS 16.4 or later once CCCC is added to the Home Screen, on a page served over HTTPS or from `localhost`. A desktop browser generally receives them only while it, or its background process, runs; the Web UI guide has the steps and what each platform needs.
  - Only what is written after a browser subscribes is announced; requests already waiting are under Waiting for you. Nothing is announced while the Web service is stopped, nor afterwards for that time, and imported Groups do not announce their history.
  - A request that a push service does not take is offered again while the Web service runs and the request is still open, up to 10 per browser. A push service is asked to keep a notification for up to a day while the device cannot be reached; whether it is shown is up to the push service and the device.
  - A notification shows the Group, the sender and up to 140 characters of the message, which a locked screen may show. It is encrypted for that browser and signed with a key kept in `CCCC_HOME/web_push.json`. Only the Google, Mozilla, Apple and Microsoft push services are used, through the system proxy settings.
  - Notifications use the W3C declarative push format, as Apple recommends. Safari 18.5 or later for Mac and Home Screen apps on iOS and iPadOS 18.4 or later show them themselves, and opening one tries to load CCCC at its message; in a Home Screen app that can reload the open page, and unsent text there is then lost. Other browsers try to bring an open CCCC page to the message without reloading it; when that page does not answer in time, the message is in its Group's chat (a request also under Waiting for you).
  - A subscription belongs to the access token the page was signed in with, or to the local administrator, and covers the Groups that token may see; a deleted token's subscriptions are removed. Read-only (exhibit) mode neither offers nor sends notifications.
  - Disabling works even when the server cannot be reached, and signing out of a browser in Web Access asks the server to stop notifying it for that account.
  - While requests wait for you in a Group, and this browser could show notifications for your account but they are not on yet, the Group's messages page offers them above the message box. **Turn on…** opens the notification settings, where enabling works as before; **Not now** hides the offer in that browser.
  - Web API: `GET /api/v1/push/config`, `POST /api/v1/push/key`, and `PUT` and `DELETE /api/v1/push/subscription`.
- While a ChatGPT Dots or Grok Bot actor has an unfinished turn, its panel also shows how long ago CCCC recorded the actor's claim of that turn, for example *Claimed 2 hours ago*, so a turn that has gone on for hours stands out. It does not show that the actor received the turn or is still working on it, and it is refreshed whenever the panel reads the actor's status. When no matching claim time is recorded, for example for a Grok Bot turn claimed before this version, the panel says *Claim time unavailable*. Daemon operations `dots_events_status` and `grok_webhook_status` return it as `active_turn_elapsed_seconds`.
- A parent task's card on the Web task board shows how many of its direct subtasks are done, also when filters or paging hide some of them. The open task lists its subtasks, and each opens in the editor. Subtask progress never completes the parent. Requested in [#181](https://github.com/ChesterRa/cccc/issues/181).
- Daemon operation `actor_list` reports each Actor's `effective_scope`, the workspace its CCCC tools use: for a running managed Actor, the directory it was launched in; otherwise the one its next start would use. For a native session it describes CCCC's tools only, not the application's own working directory. It is shown for information and grants no access. Requested in [#180](https://github.com/ChesterRa/cccc/issues/180).
- An Actor can carry an optional `model_label` of up to 128 characters: a model its operator declares for people and external tools, such as `gpt-5-codex`. CCCC does not check it or use it to launch the runtime, and changing it does not restart the Actor. `cccc actor add` and `cccc actor update` take `--model-label`, where an empty value clears it; daemon operations `actor_add` and `actor_update` take `model_label`, and the MCP `cccc_actor` tool takes it when adding an Actor. It needs a daemon of this version: an older daemon that is still running reports success without keeping the label, and an older version that saves the Group afterwards, as after a downgrade, drops it. Thanks to [@chriscoveries](https://github.com/chriscoveries) for [#170](https://github.com/ChesterRa/cccc/pull/170).
- `cccc inbox-summary --cutoff <RFC3339>` and daemon operation `inbox_summary` show, for every Actor in a Group, how much Mail the Inbox rules still count as waiting, how much of it was sent at or before the cutoff, and, when every waiting Mail has a valid time, when the oldest was sent and how long ago. It reads without consuming Mail, moving read positions, starting Actors or sending notices, and returns no message text. The user, the system and the Group's Foreman may use it; peers may not. Mail to `@all`, `@peers` or `@foreman` counts once for each recipient, as in their Inboxes. Thanks to [@chriscoveries](https://github.com/chriscoveries) for [#183](https://github.com/ChesterRa/cccc/pull/183).

### Changed

- When the Web server and the daemon report different versions, the Web shows a dismissible notice with both versions and guidance. Different versions do not by themselves prove a feature is unsupported, and missing version information does not trigger the notice. A `cccc daemon start`, `cccc web` or `cccc --headless` that reuses a daemon of another reported version also prints a diagnostic; it does not replace the daemon.
- The offer to turn on system notifications above the message box is easier to notice. It still opens notification settings rather than enabling them directly.
- **Migration:** a bare `cccc` in an interactive terminal now opens the terminal interface instead of printing launch logs. Scripts and tmux automation that start `cccc` in a terminal should use `cccc --headless` (or `cccc web`), which keeps the plain output. Launches without a terminal or in read-only Exhibit mode stay plain. Options such as `--port` no longer select the plain output: `cccc --port 9000` in a terminal opens the interface on port 9000.
- **Migration:** OpenCode Actors that CCCC manages, including OpenCode as Voice Analyst or Secretary, now run on OpenCode V2 2.1.4 or later through its HTTP/SSE server instead of ACP. An Actor that last ran on V1 is not resumed as V2: choose **New session** to start it on V2; its earlier history stays with OpenCode. The runtime command no longer accepts V1's `--pure`. CCCC refuses to interrupt a single OpenCode turn, because V2 can only interrupt the whole session; interrupt it in OpenCode's own terminal, or use **Quit**. Kilo keeps its own ACP adapter.
- The Web task board tells more about each task without opening it.
  - Each card shows how long ago the task last changed, by the device's clock; a time it cannot place shows nothing. A Planned or Active task without a summary shows its first open checklist item.
  - Done and archived cards no longer show old blocking, waiting or handoff marks as if they still needed attention. The fields are kept and show again when the task is reopened.
  - A Done card whose checklist still has open items says how many remain. Moving a task to Done is not stopped or questioned.
  - While a search or filter is active, the board says how many tasks match, counted by the server for that search; nothing is shown while results are loading or out of date. The filter buttons count every task, so they no longer show those counts while a search or assignee filter narrows the board.
  - While searching, a card whose match is not near the start of its title or summary quotes the matched words from the task's title, notes, outcome or hidden handoff, with the match highlighted. The quote can repeat words the card already shows.
  - On phone-width screens, where the columns stack, Active comes first instead of below every planned task.
  - In the task editor, the outcome, notes and checklist items grow with their text instead of scrolling inside small boxes or cutting long items off.
  - The Chinese label of a task's outcome reads 结果 (result) rather than 预期结果 (expected result).
- The Web UI and the terminal interface call a Group that was not stopped or paused, but has no running actor, Offline instead of Stopped; Stopped now means only that the Group was stopped. An Offline Group still offers Stop in the Web UI.
- When the daemon a launch started cannot be confirmed stopped, `cccc` and `cccc web` now exit with an error instead of only printing a warning. Normal starts and stops are unchanged.
- The Web native-session setup section leads with `/setup` and the four enable commands; registration checks and runtime troubleshooting moved into a collapsed section. With no session connected yet it opens by itself, and when a listed session cannot receive, a link opens its troubleshooting steps.
- After an explicit Codex **Refresh status** in a native member's panel, the Web reads the Actor list again, so the status line above it no longer lags behind the check.
- Messages to a native Codex session that is in the middle of a turn are now added to that turn, as pressing Enter does in the Codex CLI. Before, they were queued until the turn ended and then each opened a turn of its own, so one long turn could be followed by dozens of short turns re-reading messages Codex had already handled. While Codex is idle, compacting, or waiting for an approval or an answer, messages are queued as before. Your own input mode in Codex clients is unchanged.
- Messages and system notices delivered to an actor show their original timestamp, as `sent=2026-10-28T01:45:03Z` (UTC) in the header. A runtime can show queued input long after CCCC handed it over, so an agent can tell an old instruction from a new one without looking up the history. Scripts that match the exact header text need updating.
- Reading one message by `event_id` with the MCP `cccc_message_history` tool returns it once: `delivery_text` as before, plus a single `message` holding the event, instead of a `messages` list that repeated its text and insight. Quotes, attachments, references and source fields stay in `message`, and a text the delivery does not show in full, such as a typed `/install` command, is kept. History lists and the daemon `message_history` result are unchanged.
- Grok Bot Web Model actors show the Grok Bot icon instead of the mark used for the Grok Build CLI (`grok`), so the two runtimes can be told apart in lists and chats.
- The Web chat is more compact and consistent. Thanks to [@waterbang](https://github.com/waterbang).
  - The Group list scrolls on its own, apart from the **CCCC Connect** section, which starts collapsed, and the Voice dock.
  - Sender, recipients, Mail mode and time share one line above each message. A quoted reply shows two lines that expand, with a separate link to the original. Your messages sit on the right with their actions, agents' messages on the left. On desktop, a message's actions appear on hover or keyboard focus; on touch screens they are under **More**.
  - The message box has one send button, with an arrow beside it for the send mode. Attached images show as thumbnails before sending, with a larger preview on hover or focus. On wider screens, an empty message box cycles through typing hints.
  - The runtime dock does less work while nothing changes: its notices expire on a timer instead of a check every 250 ms, and the ring of a working agent pauses in background tabs and does not animate when the system asks for reduced motion.
- On phones and other screens narrower than 768 px, the chat gives more room to messages. With the header and filters shown, the visible message area on a 390×640 screen grows from 226 to 429 px, and on 320×568 at 125%, from about 35 to 352 px.
  - The header is 48 px high instead of 56. The filter row stays on one line: the filters scroll sideways with the selected one kept in view, and the sender filter stays at the right.
  - An empty composer that is not in use is a single row: attachment, message box, voice and Send, with a short label for a chosen recipient. Tapping the message box or a control expands it, and that first tap still reaches the control. It stays expanded while it holds text, an attachment, a reply or a quote, while a menu or voice input is open, and while another sending mode or destination Group is chosen. Otherwise it returns to one row when you tap elsewhere. The message box has a short placeholder; the rotating typing hints remain on wider screens.
  - Scrolling the messages by touch toward newer ones slides the header, the filter row and the runtime dock out of view, the way a phone browser hides its toolbars. They return when you scroll back, tap the messages, reach the newest message or touch the composer. They do not return merely because scrolling stops, where they would cover the text you stopped to read. The header and the filter row lie over the messages, so the text does not move when they appear or disappear.
  - The runtime dock sits in its own row below the messages instead of floating over them and shows only the latest activity. It is hidden while the message box or an answer field has focus and less than 500 px of the page is visible.
  - Each message's More button sits beside the message instead of on a line below it.
  - Icon-only buttons keep a 44 px touch size instead of growing with the app's font size, so the composer's buttons stay on one row at 125%.
  - Phones in landscape also get the single-row composer and the More buttons beside messages, and opening a chat there no longer brings up the keyboard.
- Moving a standard task to Done in the Web UI no longer requires Closeout Verdict and Verification Summary sections in its notes; no other client asked for them. A done task without an outcome gets a suggestion to add one, and task type requirements describe how complete a record is without blocking any change.
- The Web task editor puts the title, status, assignee, priority and waiting on first, then the outcome, a checklist edited as items with checkboxes, notes and subtasks, with **Add subtask**. Parent, handoff, blocking tasks and task type are under **Advanced details**. Save stays on screen and is offered once something changed; Delete appears only for a task that can be deleted, and for others the editor says why.

### Fixed

- Resuming the same Claude Code or Pi conversation after its former host exits reconnects its original Group memberships, retaining roles, paused access and pending-work receipts. Matching requires the original conversation and provider configuration; live duplicate hosts and conflicting memberships are not taken over. Claude's in-app resume also reattaches its long-lived Monitor.
- A native session's send that included an empty `to` or `source_ids` list, as some clients add for unused optional fields, was rejected as combining addressing modes. An empty or null list now counts as absent: a direct send still goes only to the selected sessions, and a Group send without recipients still goes to `@all`.
- After the first Claude Code setup, the next step now says to restart Claude Code (`claude --resume` picks the conversation to continue). It said to run `/reload-plugins`, which loads the CCCC plugin, but Claude Code documents MCP configuration changes as taking effect at startup, and the `cccc` MCP server is configured separately from the plugin.
- The terminal interface calls Codex sessions and actors `Codex CLI`, as the Web UI does.
- Native `cccc_session` rejects message parameters on create-only, list or leave actions, instead of accepting them while discarding the message. Missing and paused memberships now identify the source and Group and explain the recovery action.
- `cccc group set-state stopped` and the MCP `cccc_group` `set_state` action with `stopped` now stop the Group the way `group stop` does. Before, they recorded the stopped state while its actors kept running. The daemon's `group_set_state` now rejects `stopped`, as its IPC contract specifies; use `group_stop`. The Web API rejects `POST /api/v1/groups/<group_id>/state?state=stopped` the same way; use `POST /api/v1/groups/<group_id>/stop`.
- Reading or writing a Group's history after the Group is deleted no longer recreates its directory. `cccc ledger snapshot` and `cccc ledger compact` now fail with `group_not_found` for a Group that does not exist, including a deleted one; before, they reported success and recreated files under the deleted Group's directory. Other late access, such as the next poll of an open event stream, now gets not found instead of leaving an empty Group directory behind. Before, such access during a deletion that then failed could also stop the Group from being restored.
- Warnings and errors inside the daemon were discarded, so a failure such as an automation pass that kept failing left no trace. A daemon started by `cccc` now keeps them in `ccccd-diagnostics.log` in its daemon directory, at most 1 MiB plus one previous file, readable as **Daemon diagnostics** in the Web UI's developer log settings. Each line records when and where in the source code it happened and, when supplied and safe to keep, the Group or Actor ID and a short error category. It never records message or error text, paths on your machine or provider output. Repeats from the same place are written at most once a minute, with a count of the ones held back. An entry that arrives while the log is being written, read or cleared is skipped. The existing `ccccd.log` is unchanged.
- Ctrl-C in `cccc --headless` or `cccc web` now stops the Web server and the daemon it started even when pressed while the Web server is still starting. Before, such a press printed "Stopping CCCC..." and nothing stopped until the forced exit 60 seconds later. This affected every early press on Windows, where the daemon runs as a separate process, and any launch that uses an already running daemon.
- On devices that report a top safe area, such as the Web UI opened from the home screen, the page extended below the screen by that height and cut off the composer's buttons. The composer also keeps clear of the whole bottom safe area (the home indicator) instead of 60% of it.
- On phones at 125% font size, the header was taller than the space reserved for it and covered the top of the filter row.
- When the composer is narrow on a wide screen, for example on a phone in landscape with the sidebar open, the voice controls no longer overlap the Send button. The composer's toolbar now picks its compact or full layout from its own width instead of the screen's.
- On touch screens, a recipient's details in the composer stayed open after a tap elsewhere and could cover the attachment controls. They now close on a tap outside them or on Escape, which also returns focus to the recipient.
- In the terminal interface, tables span the same width as the separator and the command line. Their right edges now line up on every screen and at any terminal width. Before, Group names, directories and session names were cut at fixed widths, so each table ended at a different column, well short of the command line on wide terminals. Other changes:
  - The Groups, native-session and member tables share one STATUS column.
  - The native-session tables have column headings, with the session id moved to the end.
  - A selected row is highlighted across the whole width.
- Agent permissions for automation now match the documented rules. A peer can set, change, pause and delete its own reminders, which reach only itself; before, every change by a peer was refused. A rule a peer creates without `scope`, `owner_actor_id` or `to` is such a reminder. The foreman manages every notify reminder and can again replace the whole list, which had been refused to it. Scheduled group_state and actor_control rules stay with the user. Before, the foreman could disable, delete or rewrite them, or wipe them with a bulk update or reset. Now any request that would change, remove or reorder them is refused as a whole and saves nothing. The disabled built-in stand-up reminder no longer drops off the list after a Group's first change. The `cccc_automation` MCP tool describes its actions, rule format and these permissions, and no longer lists an `op` field it never supported.
- An automation change could silently delete or disable rules it did not name:
  - Enabling or disabling a rule without `enabled: true` or `false` disabled it; such a request is now refused.
  - Adding, changing or removing one rule dropped saved rules that had no id or shared one with another rule, and one of two rules whose ids differed only in surrounding spaces. That second case also let a change aimed at one of them hit the other.
  - Rule ids are now compared exactly as saved, as the scheduler already did. A list with a rule that cannot be kept as it is reports `group_automation_state_invalid` until the user saves or resets it.
- Saving a task in the Web UI sent every field, so it could overwrite what an agent or another browser had changed since the task was opened. It now sends only the fields you changed, and only onto the version you opened: if the task has changed since, the save is refused and your edits stay in the editor until you reload the latest version. Moving a card and restoring one are refused the same way when the task changed after the board showed it.
- A task write in the Web UI counted as done whenever its HTTP request succeeded, even with an empty or unrelated answer, and as failed when only reloading the context afterwards failed. Saving could then replace your edits with the version from before the save, without a word. A write now counts as done only when the daemon's answer confirms it. When it cannot be confirmed, the editor keeps your edits and reads the task to tell whether they were saved, and the board is read again after a move, restore or deletion.
- Saving a task in the Web UI also rewrote its checklist: items with a status the Web did not know became pending, and spaces around item text were removed. Items you did not change are now saved as they were.
- If the connection dropped while a task was being created in the Web UI, creating it again made a second task. The Web now sends a request id the daemon recognizes, so creating it again unchanged from the same form finishes the first; changing it first asks before possibly making another.
- Deleting a task in the Web UI could also delete subtasks added after you confirmed. A deletion is now refused, deleting nothing, when the task or anything below it changed after you confirmed, and the confirmation counts the subtasks without the task itself.
- **Restore** on an archived task card in the Web UI moved the task to Planned. It now returns it to the status it had before it was archived.
- In the Web task editor, a task that is deleted while open no longer closes the editor and discards your edits; they stay until you close it. Escape closes only the editor, no longer all of Project Context, and returns focus to the task's card, also after creating a subtask from it. Escape while moving a card with the keyboard cancels only the move.
- Opening a notification or a link to another Group while Project Context had unsaved task, summary or AGENTS.md edits discarded them without asking. It now asks first, as for unsaved file edits, and closing or reloading the browser tab asks too.
- Moving a card on the Web task board sent the whole task as the board had loaded it, so notes or other fields changed elsewhere in the meantime could be overwritten. A move now changes only the status, and opening a task to edit it loads its current details first.
- On the Web task board, an error from moving or restoring a card appeared in the editor of a task opened meanwhile; it now stays on the board. **Reload latest version** after a conflicting save could fail until the board caught up, and deleting a task whose open draft had gone stale reported a change on every try; both now read the task as it is. A delete whose checks could not reach the daemon says that nothing was deleted, instead of that its result is unknown.
- On Windows, saving a Group's settings, its tasks or other CCCC state could fail with "Access is denied" when another part of CCCC was reading the same file at that moment. A save can now replace a file while another CCCC reader has it open; a file marked read-only is still left as it is.
- Fixed keyboard selection in non-searchable dropdowns, including lists with an empty-valued option.
- A Copy Groups import that gave the Group a new id, or a new active scope, left the source Group's id and scope on history that had been compacted into ledger segments, so Waiting for you could not list requests from that history. Compacted and current history now follow the same rule: the source Group's events take the copied Group's id, and its active scope where they had the old one; event ids stay the same. Other bytes in each decoded history line are kept; compressed segments are recompressed when rewritten. Other Groups' events stay as they were and damaged records stay unreadable. History whose identity does not change is copied byte for byte. An import now fails before the new Group is published when the first gzip member of a compressed segment cannot be decompressed or would take the import past its 2 GiB limit, or when history it must rewrite has a line over 64 MiB or data after the first gzip member of a compressed segment. Groups imported earlier keep their history as it was.
- Copy Groups now rejects archive file entries whose expanded size differs from the declared size, unsafe path aliases and staged file collisions before publishing the copy. This closes gaps that allowed a specially constructed package to bypass the size limit, replace the copied ledger, or bring in private files that copies leave out. On Windows, names that the system would reinterpret or cannot represent are also rejected.
- The Web Changes list showed a new folder as a single untracked item, so its count fell short of what code editors such as VS Code show. It now lists each new file in the folder. A folder stays a single item when it holds a separate repository. It also stays one item when listing its files would exceed the list's time or size limit, and the list then says that it is incomplete. In Files, the contents of a new folder are marked untracked as well. A workspace that is itself a new folder of its repository, which Changes used to show as having no changes, is listed the same way.
- When the Web was served together with a running daemon that has no Waiting for you, such as one still running from an earlier version, every Group showed `?` and the filter said its requests could not be refreshed. The Web now says that the running daemon does not support Waiting for you; the counts stay unknown rather than zero. The recovery instructions identify the running daemon: restarting only the Web can leave that daemon in place.
- Moving a card with the keyboard is announced to screen readers with the task's title and the column's name in the page's language, instead of internal ids in English. The English delete confirmation says "its 1 unexecuted task" for a single subtask.
- A Copy Groups import made its new Group usable before the copied history was in place, so a message sent to it, or a change made to it, in that moment could be overwritten by the import. An import is now assembled out of sight and appears complete, history included. A Group id that is still registered, as while that Group is being deleted, now counts as taken, so the import makes a new copy instead.
- In the Web message box, keys pressed while an input method is composing text, for example Chinese or Japanese, now stay with the input method. Before, an open @ or / menu took Enter, Tab, the arrow keys and Escape, so confirming a word could pick a menu item instead, and during composition Ctrl/⌘+Enter could send the message and Escape could drop the message being replied to. Composition is recognized by the browser's composing flag or by key code 229, which some browsers report for the Enter that confirms the text. Tested with simulated keyboard events, not with each platform's input methods.
- In Chinese and Japanese messages and Markdown previews, bold, italic and strikethrough text (`**…**`, `*…*`, `~~…~~`) that ends in full-width punctuation and is followed directly by text, such as `**加粗：**紧跟文字`, now shows as formatted. Before, the markers stayed visible, as CommonMark's rules left them unmatched next to that punctuation. Underscores (`__bold__`) still follow CommonMark and can stay literal in such text.
- The Web page now declares the language it is shown in (`<html lang>`), following the interface language, so browsers can choose the Chinese or Japanese forms of shared characters where the fonts support it. Before, it always declared English. Text in another language inside a message or task is not detected on its own; it takes the page's language.
- The Web task board now keeps touch gestures on a task card's handle for dragging, and on wide screens shows the handle whenever the browser reports a touch pointer. Before, the browser could take over the gesture: in Chromium's touch emulation the drag was cancelled, and a sideways drag could navigate the page away. On wide screens the handle appeared only on mouse hover or keyboard focus, so a touch screen did not show it. Tested with Chromium's touch emulation, not on real phones or tablets.
- In the Web, the reply progress under a message that asked agents for replies now tells a cancelled request apart from a replied one. Cancelling a reply request ends the wait for the replies still outstanding, but before, the progress counted those replies as received: a cancelled request to one agent showed a green "Reply 1/1", as if that agent had replied, and the recipient status dialog showed "Cancelled" in green too. The progress now reads, for example, "Reply 0/1 · 1 cancelled" in a neutral color, and its accessible name carries the same counts instead of only "Show obligation status". In the same dialog, a local delivery reported as uncertain no longer shows a green check mark. The progress and the dialog's cancelled state were tested in Chromium, not with screen readers.
- The Web message list's "No more messages" and "Loading…" notices, and the accessible labels of the status symbols in the recipient status dialog, were English in every language; they now follow the interface language. Those symbols are now exposed as images with those labels; whether screen readers announce them was not tested. The Japanese dialog now says 取り消し済み, matching its 取り消す button.
- On narrow screens, the Web message box now shows the name of the send mode when it is not the plain send, instead of an icon alone. When Send + reply cannot be used, as with @all selected, the menu now says under that option how to make it available: remove @all and @peers, or clear the recipients to ask the Foreman. Before, the only hint was in a tooltip, which is not reliably available by touch, and its advice to choose specific agents did not help while @all stayed selected. Tested in Chromium at 320 to 390 pixels wide, in three languages and three text sizes, not on real phones or with screen readers.
- The reply button in search results now has an accessible name in the interface language that names the message's sender when known; before, it was English in every language.

## [0.4.45]

### Added

- Native Webhook Routine delivery for Grok Bot Actors through the Grok subscription and CCCC remote MCP connector, with ordered admission, task-scoped credentials, exact completion and explicit interrupted-task recovery. Existing Grok Actors require Routine setup; browser delivery is removed.
- Retry-safe task creation with caller-owned `client_request_id`, `parent_ref` and `blocked_by_refs`; optional per-task `rev`/`if_task_rev` checks for existing-task operations.
- Optional Context task pagination and rendered-response byte limits, exact stored-recipient and timestamp filters for history search, and passive terminal output timestamps/quiet durations in Actor queries.
- Opt-in repeat Mail reminders through `delivery.mail_notice_repeat_seconds`, defaulting to zero. Repeats preserve pending-delivery ownership and never replay the underlying work.

### Changed

- Align Web Model access controls and connection setup while retaining browser login, Dots event pairing and Grok Routine differences. Actor details focus on operation, editors on setup; Dots retains vertical progress. Enabled-Actor edits preserve drafts and apply only when the runtime lifecycle permits.
- Show claimed Dots/Grok turns as awaiting completion and allow users to end an exact unfinished turn without first pausing. Retire its execution authority while preserving access and connection state, without stopping cloud work or replaying inputs.
- Stream Inbox and startup-recovery ledger facts into compact projections, bound archive file handles, and batch selected gzip records by segment. Bound recoverable Web Group caches and retire unused terminal streams while protecting active output and drafts.
- Clarify Direct/account invitation flows, local/remote Group identity, retrying connection errors and approval state.

### Fixed

- Protect ChatGPT drafts, generation and exact user/assistant receipt boundaries in the current page layout; distinguish current readiness from stale login/delivery status and provide a shared-login entry point.
- Clear old Grok Routine drafts and credentials when switching Bots; acknowledge canonical Bot URLs after saving; prevent stale completion credentials from completing a newer task.
- Distinguish paused Dots access from host-identity and Actor lifecycle failures, preserve paused access during setup, and add bounded salted identity diagnostics. Clarify current-turn credential handoff through host tool arguments without putting credentials in saved handlers or CCCC business code.
- Persist new task reference targets before dependents across task-number digit widths and partial-write retries. Clear removed Actors' open-task assignment/handoff references and hot/warm working state while preserving progress and historical ownership; prevent foreman self-removal and record user-triggered succession.
- Preserve Claude sessions across queued-input interruption and late replies, pause repeated automatic restoration failures, and retain resources until authoritative stop. Honor Codex command model selection, avoid replaying failed DeepSeek turns, expose safe Pi tool activity, and settle Pi length stops without final text as failed.
- Avoid claim-table pruning for unrelated ledger events, blocking optional terminal observations, and command-substitution secrets in Pi activity summaries. Correct cloudflared multicall fixtures, Chrome CI selection and lazy Guidance test readiness.

## [0.4.44]

### Added

- Multi-sender conversation filters with per-Group browser preferences, independent older-history pagination, and context navigation. Filters combine with message types and remain selected after sending; hidden outgoing messages offer a link back to their originating Group.
- Experimental subscription-backed Grok Voice alongside Codex Voice, using the host's Grok Build login without a separate API key. Select the next call's service and voice directly in the console header; provider-specific choices share Settings preferences and the independent Analyst.
- Expanded Codex subscription voice catalog with searchable primary-language hints for newly documented profiles.
- Video attachment previews and focused playback with authenticated byte ranges, pause-on-other-video behavior and download fallback for unsupported formats.

### Changed

- Project Context edits the active workspace's `AGENTS.md`, leaving instruction loading to each runtime. Remove special `PROJECT.md` startup handling, the dedicated `cccc_project_info` MCP tool, bootstrap metadata and `/project_md` endpoint. Existing files remain untouched; custom integrations and reusable instructions need deliberate migration.
- Terminal pages adapt to available width and height with up to four panes in a 2×2 grid. Shared dividers, compact controls and Actor avatars recover space in tiled native, Web Model, Dots and managed-output views.
- Project Context uses one navigation row with separate task, repository-instruction, Agent State, coordination-log and skill views, retaining drafts and task filters across sections. Voice sidebar entries and compact headers keep the service and voice visible, using current preferences when idle and actual call metadata during calls. Task-board summaries preserve status, actions and full-content expansion without adding global density settings.
- Confirmed closed Direct connections are cleaned up automatically; active, offline and uncertain records remain visible. Queued messages retain their route; removal releases the Direct preference for future independently authorized routing.
- Website installers resolve the latest stable release at execution time while retaining explicit version selection. Reduce repeated ledger/status scans, blocking SSE polling and unrelated Web rendering; consolidate IM and settings helpers.

### Fixed

- Keep sender-filtered history complete and in ledger order across delayed hydration, clock changes, replay and reconnect catch-up. Project live read, reply, cancellation and cross-Group receipts into older filtered pages.
- Preserve Group selection on refresh by synchronizing real switches with the URL. Restore valid last selection before falling back to the first unarchived Group in sidebar order; explicit Group/message links retain priority.
- Keep Voice Analyst requests actionable with bounded recent conversation and the user's request language. Sequence complete Grok reports, including manual investigations, and keep unrelated acknowledgements from blocking later ready work. Settle missing native input echoes, lost admission owners and ACP disconnects without indefinitely blocking the queue.
- Close Codex turns with no final transcript, retain new Grok speech demand during response startup, handle pending VAD replies and completion-only updates, and buffer Grok playback while rejecting stale response audio. Reported Grok pitch/timbre drift remains unresolved.
- Capture the original Group's composer draft before asynchronous recording startup; metadata-only document refreshes no longer create false remote-edit conflicts. Blank voice-flush session IDs receive a fresh ID.
- Preserve settings drafts and valid Profile credential-metadata reads across failed saves and navigation. Reconcile independent completed writes, retain pending exports after closing Settings, preserve skill assignment drafts during content saves and prevent assignment saves from undoing skill blocks.
- Prevent automatic Context retry loops and stale in-flight reads from overwriting accepted Actor, Context, capability, Prompt or Web Access changes. Retain task summary fields during editing and current managed Actor status after recovery.

## [0.4.43]

### Added

- Local cross-Group file and image attachments through Web uploads and MCP `cccc_file_send`, with a 100 MiB combined limit. Validate source bytes, scope and destination placement before ledger writes, preserve the accepted content on interrupted relay retries, and retain both Groups' reply references and obligations.
- ChatGPT Dots through native MCP Events and the shared ChatGPT connector: explicit conversation pairing, persistent event subscriptions, credential-free saved handlers, per-turn execution authority and exact completion receipts. Actor and settings views provide setup, instruction regeneration, delivery stages and bounded safe diagnostics; callbacks support configured proxies. Dots does not use browser message delivery.
- Runtime Profile summaries distinguish native TUI, ACP and Pi RPC. OpenCode and Kilo expose their existing New session action in the Actor pane.
- Pi official RPC support across Actors, Runtime Profiles, Voice Analyst and Voice Secretary, with session-local MCP, verified resume, precise cancellation and explicit extension interactions. Pi requires 1.1.0 or newer and has a structured workspace rather than a native terminal attachment.
- Optional official ACP modes for Kimi Code, Auggie, Kiro V3, Hermes and Droid, sharing the existing managed lifecycle and Voice adapters while retaining native TUI defaults. Model and permission settings apply on new and resumed sessions; saved settings do not change a running surface before restart. Hermes cancellation retires its process while retaining the conversation, preventing interrupted input from being replayed into a subsequent task.
- Chinese and Japanese CLI quick-start guides, with language links and navigation alongside English.
- Per-chat IM relay modes for all traffic, user-facing messages, or explicitly user-addressed messages; Web and IM verbose controls use the same delivery setting.
- Voice Secretary now uses one global runtime and a resident conversation, started by the first task and retained while idle. Tasks from all Groups run sequentially in that shared conversation, with their original destinations enforced by CCCC. Secretary supports the same structured adapters as Voice Analyst: Codex, Claude Code, Grok Build, OpenCode, Kilo, and Pi RPC, and official ACP modes for Antigravity, Auggie, Copilot, Devin, Cursor, Kimi Code, Kiro, Hermes and Droid. Native permissions follow each Runtime; the shared conversation does not isolate confidential Group context.
- Instance administrators can open the Secretary's native terminal or ACP output from its existing workspace, including while idle. Supported native terminals accept keyboard and mouse input; queued tasks wait for manual turns to finish. Viewing never starts a model task, and hiding the terminal does not stop the session. Results return to the original document, question or composer; ordinary terminal conversation has no automatic Group destination.
- Secretary tasks retain explicit results, cancellation and unconfirmed outcomes. Document edits use a working copy and a version-checked atomic commit; conflicts retain the candidate for review. Peer messages are proposals until the user confirms forwarding.
- Shared Voice settings bring Secretary configuration, Realtime preferences and Analyst settings, ASR credentials and local models together. Recognition and processing defaults are global; document/request workspaces stay local; Secretary and Analyst keep independent configuration, context and results.

### Changed

- Improve mobile Presentation navigation, slot selection and Standard/Enhanced previews; follow the visual viewport for overlays, coalesce terminal resize requests, and normalize composer slash commands and attachment chips.
- Share labelled controls, compact page layouts and save actions across settings pages. The settings menu groups appearance and presentation controls and provides an explicit All settings entry.
- Notify idle managed Actors immediately when concrete Mail is written, preserving the configured disable switches and ordinary delay for busy or unknown states. Broadcast Mail does not accelerate other pending Mail, and Mail consumption remains explicit.
- Simplify the Group header and sidebar, and give terminal panels full-height columns with fewer simultaneous panels on narrow screens.
- Share browser microphone/speaker preferences across Voice Secretary and Codex Voice through one device editor. Capture mode, recognition language and automatic polishing are remembered separately for each Group in that browser; active recordings and calls retain their starting settings.
- Merge Dictation into Prompt, the default and first capture mode. Prompt defaults to dictation only; the compact **Polish after recording** checkbox enables optional model refinement. Manual polishing remains available for typed or dictated text. Selecting Prompt, Doc or Ask closes the menu; the checkbox changes only the Prompt preference.
- Voice settings have two feature tabs, Voice Secretary and Codex Voice. Both services support Custom runtime configuration or linked Profiles through the same form, with independent credentials. Recognition and call preferences autosave separately from runtime, secret and work-rule drafts. Group Voice settings and enable toggles are removed.
- Secretary's workspace focuses on documents and questions; capture mode and workspace view no longer control each other. Results use their original destination, with recent task history ordered newest first. Codex Voice keeps its Analyst collapsed by default and reports call and Analyst readiness separately. Shared dialogs preserve keyboard focus and return paths.
- Daemon startup retires obsolete Group secretary Actors through the ordinary lifecycle while retaining documents and transcripts. Their execution path and three old MCP tools are removed; old Actor inputs are not automatically replayed.

### Fixed

- Ignore the obsolete per-Group Secretary enable flag for recording, preserving lease ownership and Group permissions. Reject invalid destination scopes and unreadable or content-mismatched existing blobs before recording a cross-Group send; existing files are not overwritten.
- Keep Dots pairing codes valid across pause/resume until their ten-minute expiry, retain instruction regeneration while setup is incomplete, and revalidate captured authority before pending local-tool side effects. Older saved cloud tasks require the current handler; upgrading CCCC does not silently rewrite them.
- Preserve restored Actor-start facts and process-exit diagnostics; settle managed failures and cancellations exactly once. Replayed historical failures cannot replace newer daemon state, while matching late stop events still clear terminated streaming output.
- Read and edit Profiles with missing stored scope/owner fields using the established defaults, and validate private-environment copy sources independently of their targets, including the Web selectors.
- Correct Hermes native MCP setup argument order and confirmations, and verify the saved entry is enabled before reporting success. ACP startup and prompt errors identify the failed request and retain bounded, redacted Hermes diagnostic details.
- Keep Kiro V3 ACP authentication with its native CLI login. Surface unconfirmed ACP prompt submission errors in the Actor execution record with safe diagnostics and RPC codes, preserving ambiguous delivery and preventing automatic replay.
- Keep Guidance reads and mutations tied to their original Group, and constrain expanded-editor keyboard focus to its own dialog. Connector setup checks the configured Web address before creation, warns for known local HTTPS addresses and does not claim verified connectivity.
- Codex, Grok, OpenCode and Kilo retain a saved Actor conversation after failed resume, show a safe diagnostic and stop automatic startup retries. Explicit Start/Restart retries the same conversation; New session starts fresh without deleting provider history.
- Keep Start idempotent for healthy ACP and native Actors even when an old native conversation has a failed resume receipt. Explicit recovery only retries the selected Runtime; Pi session identities include inherited provider-home settings and respect explicit overrides, preserving provider history.
- Preserve valid large OpenCode and Kilo lifecycle events, including inline image tool results, with a 16 MiB encoded-line limit. Count each line separately across fragmented or coalesced HTTP reads while retaining the existing explicit failure for malformed or oversized streams.
- Distinguish saved Voice Secretary configuration from admission readiness, with localized guidance for missing configuration, invalid settings and an unavailable owner. Preserve saved input and keep provider process state separate from configuration.
- Open Voice Analyst settings directly from its startup failure, and mark ACP snapshots as stale after repeated read failures while retaining existing results and controls.
- Keep slow Codex Voice status reads useful during focus and visibility refreshes. Separate read failures from execution errors, clear recovered read warnings, and preserve confirmed investigation controls against older snapshots.
- Keep Runtime Profile private-environment metadata tied to the current editor visit, so delayed reads cannot populate a different Profile or a new draft.
- Preserve browser delivery ownership across idle heartbeats; obsolete Mail notices with uncertain submission remain ambiguous, and verified late receipts cannot replace a newer active turn.
- Preserve message scroll position during virtualized history loading, and keep Group menus and mentions usable in constrained viewport heights.
- Keep Voice Secretary documents current during slow reads and rapid selection changes, and prevent older reads from replacing accepted edits or loading another document into the editor.
- Preserve Context task IDs after deletion and failed writes, so old message references and delayed updates cannot target newly created work. Keep valid canonical relationships during legacy ID collisions; recover verified missing references and report ambiguous recovery without changing existing files.
- Check the complete Context task subtree before deletion; a peer cannot remove another owner's descendants, and a denied batch leaves state and history unchanged.
- Apply existing Group administration permissions to scope attachment, selection and removal before changing configuration or history.
- Keep Voice Secretary startup and queued-configuration failures visible in status reads, identifying unreadable records without exposing their contents or private environment values.
- Detect Claude autonomous replies that race an accepted controlled prompt before its transcript receipt; report ambiguous ownership instead of leaving that delivery pending behind unrelated work.
- Align the English, Chinese and Japanese CLI quick starts with current daemon startup, Group selection and message-viewing behavior; clarify that inbox reads consume Mail and remove obsolete environment settings from the CLI reference.
- Resolve relative project paths in `cccc attach` and `cccc group use` from the invoking terminal, so the daemon cannot bind them to its own working directory.
- Keep managed Claude sessions connected when hidden scheduled or peer input starts an autonomous turn, while preserving session and resume checks.
- Accept Codex resume previews within the existing 64 MiB message limit, including replies sent as one frame.
- End automatic delivery retries for missing or invalid project scopes, preserving explicit recovery after configuration repair.
- Route replies to locally forwarded Group messages back to their source, with correct thread references and reply status in both Groups. Reject unsupported attachments before recording a reply, and prevent retries from changing its destination or parent.
- Show realtime reconnect feedback from the actual transport and subscription retry state.
- Bound Telegram sends, preserve native reply threading, and separate API reachability diagnostics from delivery errors. Skipped or throttled sends no longer clear delivery failures or report recovery.
- Preserve complete coordination constraints within the bootstrap budget, with an explicit full-context lookup when whole entries are omitted.
- Extend headless browser discovery without overriding the configured browser.
- Missing Group files in the registry no longer prevent the global Voice Secretary from starting. Deferred Prompt input shows its saved state and blocking reason instead of claiming active refinement; startup diagnostics remain visible even when no task was created.
- Normalize Browser ASR system-language preferences to recognition locales, preserving explicit regions. New recordings read current recognition settings, and composer errors remain visible without claiming reconnection after recording stops.
- Settle blocking ACP permission requests and Cursor interactions as Secretary tasks needing user input, cleaning up the blocked session before allowing subsequent work. Prompt refinement requests the supported `draft` action, and task completion requires the matching result receipt.
- Late Prompt results cannot overwrite newer composer text; conflicting drafts remain available for explicit review. Pending Ask and Prompt requests no longer appear complete or stop being observed merely because time has elapsed. Accepted Ask requests survive bounded history cleanup.
- Secretary progress redacts secrets even when they span streaming chunks. Task and runtime polling no longer starve on slow responses, and leaving a view during an action cannot leave its controls permanently disabled.
- Keep Ask progress tied to its current task when the workspace is hidden. Its composer hint can open existing details or be hidden without cancelling work, clearing history or losing new replies; older replies cannot settle a retried task.

## [0.4.42]

### Added

- Add optional official Antigravity ACP for Actors and Voice Analyst: separate managed login, per-session MCP routing, validated resume, structured output, one-time approvals and visible serialized input. Native TUI remains the default.

- Add optional official headless ACP for GitHub Copilot, Devin CLI and Cursor across Actors, Runtime Profiles and Voice Analyst, retaining native TUI defaults. Share the existing FIFO, cancellation and unconfirmed-delivery handling; isolate CCCC MCP identity without rewriting native login/configuration. Track first prompt attempts durably so empty sessions can restart while uncertain work cannot silently replay. Cursor questions and plans require explicit user responses even with YOLO.

- Voice Analyst's structured ACP console pairs manual investigations with their status and results. Tasks submitted during an attached assistant call send completed results to that call's Realtime context; standalone tasks remain local, and earlier calls' results are not replayed into later calls. Context submission does not itself confirm spoken playback.

- Embedded Codex Voice supports per-call `application_context.mode: "persona"` for host-defined roleplay, without a Voice Analyst, local delegation execution or Actor notifications. Assistant mode remains the default; call responses expose the mode and readiness advertises supported modes. Experimental quicksilver delegation suppression and opening behavior require real-provider acceptance.

- Runtime Dock uses fixed-size, thin activity rings and shows authoritative unread Mail counts, independent of loaded chat history. Nonzero unread and browser-queue badges remain separate, without persistent time labels. Thanks to [@chriscoveries](https://github.com/chriscoveries) for [#116](https://github.com/ChesterRa/cccc/pull/116).

### Fixed

- Saving ACP mode without restarting a native Actor preserves delivery through its current terminal until restart applies the new configuration. Delivery records and readiness follow the running session; Claude workspace-trust terminals remain isolated from task input.

- Claude resume failures preserve the saved conversation and pending messages, record safe diagnostics, and pause automatic recovery when session identity or history cannot be verified. Explicit Start/Restart retries the same session; New session remains deliberate. Workspace-trust recovery no longer retries unrelated launch errors or accepts tasks through the temporary trust terminal.

- Antigravity ACP quarantines unconfirmed Actor deliveries instead of replaying them, permits cancellation before the first admission receipt, and preserves separate queued-result associations. Provider failures retain visible error details. Repeating the same Runtime preserves ACP mode, and New session follows the current linked Profile when selecting its receipt.

- Antigravity Voice Analyst's default command now enables ACP YOLO mode like Actors, including after session resume. Remaining permission requests receive automatic one-time approval; explicit custom and Profile commands keep their configured policy.

- Voice Analyst's ACP panel refreshes without requiring a native terminal, so pending tool permissions and progress remain visible during calls.

- Official ACP Actor shutdown can interrupt a stalled admission wait while preserving unconfirmed delivery records. Analyst setting changes distinguish empty sessions from resumable ones, and native ACP startup resolves Windows CLI shims through the shared executable lookup.

- ACP interaction replies use unique, turn-bound CCCC request tokens, preventing delayed answers or approvals from affecting replacement requests. Voice Analyst keeps cancellation available while investigations are queued or awaiting admission, even after the previous turn completes.

- Codex Voice updates its connected-call state after startup, so subsequent manual investigations bind to the current call. Failed, cancelled or unconfirmed investigations retain their distinct outcomes and do not forward partial output as a completed answer.

- Voice Analyst settings and investigation controls use clearer desktop and narrow layouts. Each task prompt appears once, with a one-line collapsed summary and complete text when expanded; failed submissions retain their drafts and original task identity for retry.

- Embedded assistant calls follow the host's language, response length and source-label instructions without imposing global Voice expression preferences. Immediate provider acknowledgement remains enabled, while persona isolation and shared delegation/authority rules are preserved.

- Runtime selectors show host detection states and offer an explicit recheck without refreshing the page. Antigravity distinguishes its native CLI from the official ACP component; failed detection is not reported as a missing installation.

- Pending Mail counts no longer build and retain a full ledger index in each MCP process. Cursor and Actor-generation boundaries remain unchanged, including rotated and compressed history.
- On Unix, daemon crashes now trigger cleanup of its owned process groups, with restart reconciliation if the watchdog also exits. Cleanup checks recorded process identities, removes externally reaped children from its lists, and leaves unverified groups untouched. Restart recovery also preserves old-format ownership records and unfinished termination attempts; unreadable cleanup state is reported before any replacement.
- Group connection rows use clearer status labels and keep approval guidance visible; narrow layouts place actions below long Group names.
- Embedded Codex Voice accepts host instructions up to 24 KiB of UTF-8 text in both assistant and persona modes, up from 8 KiB. Oversized instructions are rejected without truncation; this local byte limit does not guarantee acceptance under the provider's token limits.
- Managed Codex Actors and Voice Analyst resume the same conversation without transferring its full history to CCCC, preventing oversized history responses from disconnecting long-running sessions. Saved conversation history is retained.
- Managed Actor terminal exits no longer stop a healthy provider. Starting the Actor, opening a writable terminal or delivering a message reconnects the native TUI to the same session; passive views remain read-only. Claude provider exits preserve durable conversation recovery, and failed provider stops remain retryable. Thanks to [@chriscoveries](https://github.com/chriscoveries) for [#119](https://github.com/ChesterRa/cccc/pull/119).
- Switching an Actor from ChatGPT to Grok now replaces its old window through the Grok login profile when saving the Bot URL, while preserving draft and active-response checks.
- Converting a linked Actor Profile to custom configuration preserves pending secret edits if saving fails. Successfully saved secrets are cleared from the draft independently of later save steps.

## [0.4.41]

### Added

- Claude Actors can present Claude's interactive workspace-trust prompt and retry managed startup after approval, including Windows homes resolved through `USERPROFILE`.
- Grok Bot Web Model Actors with shared login, a provider-specific MCP connector, dedicated Bot windows and per-Actor tool credentials; no pairing handshake is required.
- Voice Secretary displays folders as an expandable tree, supports dragging documents between folders and the unfiled area, and persists a mixed root order of folders and documents. Touch dragging uses a long press.
- Voice Secretary gains persistent document folders, a separate archive directory with previews and restore, and context-menu actions for moving, archiving and deleting documents.
- **Voice Secretary documents can be renamed.** The document row menu gains Rename, which changes the display title only; the Markdown file keeps its path.
- Multiple ChatGPT Web Model Actors share one dedicated browser login and one authenticated CCCC connector. Each Actor keeps its own window and verified conversation. Shared login/connector setup lives in instance settings; conversation setup lives in Actor settings. Upgrading from Actor-specific connectors requires reconfiguration; old credentials are not promoted to instance-wide access.
- Starting a ChatGPT Web Model Actor automatically sends one setup message and verifies a unique `cccc_pair` receipt in its owned window before delivering queued tasks. No preparatory pairing click is required. Failed, cancelled or interrupted attempts require explicit retry; existing bindings survive normal restarts. `cccc_connector_status` reports the current conversation route. Tool calls require host conversation metadata and a current enabled Actor binding; missing metadata never falls back to another Actor.
- Embedded Voice calls accept optional bounded application context, keeping the host's language and current subject attached to Realtime and each Analyst delegation. Context does not grant tool access or isolate the persistent Analyst.
- Local PDF and PPTX reads hand off original files as native MCP resources for ChatGPT's own file reader, including attachments and code mode. CCCC performs no document extraction or rendering.
- Local file reads deliver original PNG, JPEG and WebP bytes as native MCP images, including through code mode, with a 20 MiB image/result budget. Text previews honor their byte budget. The bridge performs no local media conversion; image understanding depends on the selected client/model.

### Fixed

- Group copies exclude persisted Weixin reply credentials on both export and import.
- Settings tabs load on demand and preserve drafts. Hidden Connect and Voice notification views pause display reads; browsing IM settings does not start Weixin, and a successful QR login is retained when bridge startup needs a retry.
- Linked Grok Profiles retain per-Actor Bot URL editing. Saving a changed URL aligns the existing idle Bot window, and partial save failures keep the editor's saved baseline current so users can retry or restore their previous configuration.
- **Composer recipients stay selected across messages and are remembered per Group.** Reply and temporary cross-group targets no longer replace the normal selection, and delayed send completion cannot change a newly selected Group or erase a newer draft.
- Web Model settings allow local edits while Actors run. Grok Bot URLs save together with Actor settings; applying to a running Actor confirms a stop/save/restart, while failures retain the draft. A clean editor shows **Done**. ChatGPT conversation actions handle the pause in place and show **Start Actor** after successful verification.
- Selecting Grok Bot Web Model in the Actor editor immediately shows its required Bot URL. Runtime and URL save in one flow, with restart only after successful setup and failed drafts retained for retry.
- Trust recovery follows the normal startup lock order and cancels pending launches when an Actor or Group stops, preventing deadlocks and late session reattachment. Approval recorded before the watcher starts is also detected.
- Weixin reply context tokens survive restarts in owner-only storage. Outbound delivery failures are recorded in the rotating per-Group IM bridge log.
- Shared ChatGPT and Grok login windows remain visible and closable while a page is still loading, instead of disappearing when the site's document readiness times out. Actor delivery still waits for page readiness.
- Browser shutdown gives VNC time to release its shared-memory segments before forcing termination, preventing resource accumulation across restarts.
- Global ChatGPT and Grok settings now close only the login window, preserving Actor windows and saved login without requiring Actors to stop. Actor windows remain viewable and closable while the provider site loads; task delivery still waits for a ready composer.
- Runtime process-cleanup tests wait for a complete PID file instead of racing its creation; a failed test no longer poisons the shared serialization lock for later tests.
- Shared connector setup waits for a successful initial read before enabling changes. Failed reads can be retried without rotating credentials; stale reads and duplicate clicks no longer erase a newly created connector URL or bypass rotation confirmation.
- Voice document library operations stop updating the UI after their owning Group view closes or changes, while ordinary list refreshes preserve pending edits.
- Voice Secretary displays live original transcription in the activity feed on wide screens or the Transcript view on narrow screens, and reconciles restores made by other clients. Document menus support native Enter/Space activation without selecting the row.
- Deleted voice documents reject stale saves, transcript writes and archive requests. Cross-filesystem deletion retains a complete transaction backup until both index and ledger writes succeed; failures restore the file and index and permit retry.
- **Voice Secretary documents no longer stay on "Loading document content...".** When two workspace refreshes overlapped (the periodic poll and a stop- or error-triggered refresh), the superseded one skipped clearing the loading indicator it had raised, and the newer one had no content to load, so the document view stayed blank until reload. The indicator is now cleared by whichever content load finished last.
- **Codex Actors survive delegating to sub-agents.** A managed Codex Actor stopped itself within a second of the model calling `spawn_agent`: the sub-agent's own `turn/started` (on its own thread) was read as an overlapping terminal turn, and the same event could trip the competing-turn guard while a `turn/start` was pending. Both checks now ignore turns announced on other threads.
- Actor settings opened from the ChatGPT conversation shortcut load the saved runtime, name, command and capabilities, preventing default Codex or another Actor's draft from being displayed and accidentally saved.
- Clarify MCP tool permissions and paired ChatGPT identity. Separate read-only `cccc_file` from `cccc_file_send`, and honor string recipients for local attachments; refresh connector metadata after upgrading. Keep tool receipts and validation errors factual while preserving configured Actor guidance.
- ChatGPT browser delivery no longer mistakes reappearing history or assistant quotes for a successful send. Immediate confirmation and manual-send recovery require the current batch's exact user-message receipt, preserving unverified drafts and queued work.
- ChatGPT browser delivery activates the verified Send button through its normal page handler, avoiding native pointer delivery and visibility callbacks in background windows. The conversation, exact draft, existing receipt and enabled, unobstructed control are rechecked together before activation; no blind repeat click is added.
- Automatic ChatGPT pairing now keeps pre-generation Actors' browser windows and routing identity stable; opening the Actor viewer or background cleanup no longer interrupts their first connection. Connection failures show their specific cause in the runtime panel.
- ChatGPT delivery keeps its active worker locked when duplicate wake-ups arrive. Later manual sends can be confirmed in the bound conversation so queued messages resume without replay; a **Check and resume** action is available beside unverified messages.
- ChatGPT pairing instructions distinguish connector calls from CCCC's code executor and explain the pending link, receipt verification and resulting Actor permissions. The setup message preserves normal ChatGPT approvals and asks for the original error when a call is blocked or fails.
- Pairing retries distinguish the complete setup message, including its new code, so a shared explanatory prefix no longer suppresses a new request.
- First-time ChatGPT Actor connection waits through ChatGPT's temporary new-conversation address instead of prematurely invalidating the pairing code. Existing-conversation isolation remains enforced, and browser inspection failures are no longer reported as a conversation switch.
- Web Model Actor and Runtime Profile editors hide unused launch commands and environment inputs while retaining notes, presets and capabilities. The workbench now allows adding multiple ChatGPT Actors in one Group.
- Shared ChatGPT setup keeps its browser viewport visible inline and in full screen, and restores a blank login window on explicit open. Checking login no longer reloads the page.
- Grok managed sessions subscribe to live input echoes, preventing long Voice Analyst turns from exhausting the admission buffer while waiting for a receipt.
- Web Model delivery preserves unsent ChatGPT drafts and pauses after unverified submissions, with an explicit checked-chat resume action that never replays the uncertain message. Verified legacy drafts remain recoverable; unrelated or changed drafts stay protected.
- Code-mode result deadlines now return while nested tools continue; subsequent waits collect their results, and termination cancels outstanding work.
- Clarified that workspace paths and actor binding do not sandbox shell or Git subprocess permissions.
- Repository inspection honors scope, filters, case, context, pagination and output budgets, with explicit incomplete-result and continuation details. Traversal does not follow symlinks; the read-only tool rejects editing actions, and documented path aliases work across reads and edits.
- Web Model command sessions honor wait times, hard timeouts and output budgets, return incremental output, and keep final pages readable after exit. Timeout/termination and host cleanup preserve ownership without relying on Actor history caches.
- Local editing returns whole-file hashes for stale-write checks, validates batch replacements before writing, and preserves executable file permissions. Codex-style patches support exact anchors, ordered hunks, EOF markers, moves and new directories while rejecting ambiguous edits and destination conflicts.
- Web Model code cells accept import-like text in strings, comments and templates while keeping Node module loading unavailable.
- Repository `mkdir` honors `exist_ok` (true by default) without accepting file conflicts or paths outside the active workspace.
- Browser page enumeration skips stale handles only after a browser-level check confirms the target disappeared; connection failures remain errors and saved profiles are preserved.
- Local command tool descriptions make direct execution explicit. `cccc_shell` honors workspace-relative `cwd`, child `env`, output limits and the documented default timeout; session commands share the same directory and environment handling.

### Changed

- Direct-connection setup uses one Back action, a clearer address editor, and a compact invitation-sharing card.
- Retire the checked-in browser fixture/Playwright harness and its CI/nightly jobs. Frontend unit/component checks, native Rust checks, and manual real-browser acceptance remain available.
- Voice Secretary uses an audio-reactive workspace outline without re-rendering the composer on every audio frame. Desktop live transcription stays in the activity feed; narrow layouts show it inside the transcript workspace.
- **External ASR failures name the provider error code.** When Bailian or Volcengine rejects a recognition task, the stop banner and the server log now include the provider's bounded error code (for example `Model.NotFound` or `45000000`) instead of only a generic hint; provider free-text messages are still never shown. Bailian arrearage and free-tier codes are reported as quota problems.
- **Deleting a Voice Secretary document removes its file.** Delete no longer parks the Markdown file in a local recovery folder; the confirmation says the file cannot be recovered, and the index entry stays marked `deleted` so workspace discovery does not bring the document back. A temporary copy remains until the index and deletion event commit, for rollback.
- Header connection feedback shares the Group status dot: red when disconnected, pulsing amber while reconnecting, and the normal lifecycle color after recovery; connection details remain available on hover and to assistive technology.
- ChatGPT conversation settings distinguish viewing from replacing a working conversation, keep the previous binding until verification succeeds, and show the same connection state as the runtime panel. Connected Actors use a compact view; shared settings preserve Actor drafts, and connector credential creation is labelled separately from actual requests.
- Voice Analyst notifications use shorter per-message reminders while retaining the full source message, attribution, speech preferences and instruction boundaries.
- **Voice Secretary document rows are lighter.** The boxed per-row "default document" button is gone; the default document now carries a small badge, "Use by default" joins the row menu (right-click, keyboard, or the row's `⋮` trigger, which stays visible on touch screens), and titles get the reclaimed width.
- **Actors can be removed while running.** The Remove button in the Actor view and the quick-controls menu no longer requires stopping the Actor first; removal stops it and then deletes it, and the confirmation says so.
- Web conversations, filters and the composer use the available workspace width. Long messages leave an opposite-side gutter that adapts to the message area, making sent and received messages easier to distinguish without fixed bubble-width caps. Short messages retain their natural sizing, and reading position is preserved when the message area resizes.
- Voice diagnostics distinguish Realtime request/TLS failures and managed Codex WebSocket protocol failures, including an abrupt close without a closing handshake. Reports retain bounded categories and OS error codes without private error text; retry and session-lifecycle behavior is unchanged.

## [0.4.40]

### Added
- **Native Mattermost IM connector.** Connect a Group through a dedicated Bot using REST and WebSocket, with channel/thread authorization, attachments, streaming replies, and processing reactions. Configure it in the Group's IM Bridge settings; no public callback or extra service is required.
- **Browse and edit Group workspace files from the Web UI.** A shared Files/Presentation column shows the file tree and Git status; desktop text editing preserves drafts during file navigation and checks for on-disk changes before saving. Phones provide read-only browsing.
- **Connect selected Groups across member accounts.** Invite another member from the Group’s sidebar menu and confirm both Groups on the account website. Exact Group scopes, duplicate-safe acceptance and bounded revocation reuse the durable message/reply/file pipeline without sharing administrator Tokens or terminals.
- **CCCC Connect joins instances linked to the same account.** Background Group/Actor discovery and messaging need no manual Network or Group pairing; each instance retains its own data and needs a reachable HTTPS route.
- **Remote workspaces open from the sidebar.** Each target requires its own administrator Access Token and serves its native messages, terminals, files, and Presentation. Restricted browser access remains single-instance.
- **Cross-instance messages survive restarts with bounded delivery.** Persistent identities, target receipts, explicit failure outcomes, small attachments, replies, and cancellation preserve delivery semantics without letting offline peers block healthy ones.
- **Direct Group connections work without an account.** Connect two selected Groups through an invitation and explicit approval over an existing reachable network. Only the receiving instance needs an inbound listener; messages, replies, small files and receipts retain the shared Connect semantics without granting workspace or terminal access.
- **Mention connected Groups from the composer.** Select a remote `#Group` with its instance name and discover its Actor names through `@`. The reference gives local Agents the exact Connect destination; it does not send remotely or grant access by itself.

### Changed
- **Group controls stay with their workspace.** Files and Presentation open directly from the Group header; Group connections is available from each Group’s sidebar menu, including remote Groups in Connect. Instance settings contains shared instance preferences.
- **Membership settings distinguish Connect from Remote Access.** Directory confirmation, a configured route, and a connected tunnel are separate states. Connect requires version 0.4.40; the shared account minimum remains an explicit deployment choice.
- **Local account linking prepares administrator access automatically.** Existing credentials are preserved; remote first setup still requires host proof. Account settings edit the same instance name as the website device list.
- **Remote navigation stays expanded when switching Groups.** Previously opened Group lists have independent collapse controls; inactive frames close and reopening rechecks access.
- **Workbench tools align with the main content.** View controls follow the Files/Presentation column when it is resized. Resource toggles use compact icons with accessible labels, and Presentation returns to its bookmark icon.
- **Project Context puts shared work and Agent reports first.** Empty summaries take less space, task filters have visible selected states, and Agent working context opens on demand while blockers remain visible. Saved reports and record completeness are labelled separately from live Runtime or task state.
- **Voice workspaces follow the selected task.** Doc keeps document tools, while Ask and Prompt prioritize requests and results without losing document drafts. Activity links reveal their documents without changing recording targets, and expanded Prompt controls remain reachable on short screens. Codex Voice preferences use a bounded reading width and explicit empty-search feedback; Voice document controls are localized in English, Chinese and Japanese.
- **Group and Actor configuration dialogs use the shared theme.** Creating a Group retains initial path focus and restores keyboard focus to its entry when closed. The Web quick-start and Context guide now describe the current controls.
- **Reading controls and workbench details follow the shared theme and text size.** Files, Presentation, images, diagrams and quoted snapshots use clearer surfaces and consistent controls. Message identities, recipients, references and actions scale with the text-size preference; document content and terminal colors keep their own rendering.
- **Web surfaces and controls are easier to read in both themes.** Dark mode uses lighter charcoal surfaces, clearer panel boundaries and stronger input outlines. Settings share flatter form sections, readable text that follows the text-size preference, and consistent controls with visible keyboard focus. Independent resources and authorization states retain their boundaries; save and permission behavior is unchanged.
- **Search separates entering a query from its results.** Group and Actor names replace raw IDs, filters rerun the submitted query, and loading, no matches and failed requests have distinct states.
- **Settings uses simpler forms.** Scope remains explicit, redundant card nesting is reduced, and Branding brings the name and icon controls together without changing how they are saved.
- **Presentation keeps four compact slots until you open content.** New Groups default to the compact rail and side-by-side reading; slot navigation stays available in the viewer. Existing saved layout preferences are preserved.

### Fixed
- **Antigravity feedback surveys no longer compete with automatic input.** Startup preparation disables the native user preference while preserving other settings; standalone AGY sessions under the same user also inherit this change.
- **Connect names identify instances and message senders clearly.** New bindings initialize names from the host, the sidebar distinguishes instances from Groups, and remote Actors without custom titles display their actual IDs.
- **Shared build caches embed the current checkout's Web UI.** Build inputs and asset paths are package-relative, so switching checkouts or rebuilding only the frontend cannot pair a new backend with another checkout's old UI. Source and packaged-crate builds retain incremental compilation.
- **Antigravity uses automatic native-terminal delivery.** Bootstrap context accompanies the first task in one submission, without footer-text matching or per-process Web confirmation. Antigravity configures and verifies MCP with its native CLI before launch. First-payload pacing addresses its observed initialization race; later deliveries retain a conditional bootstrap reminder. Packaged Actor launches supply the owning CLI on PATH and inherit instance and Actor context. Native first-use setup must still be completed before sending tasks.
- **Same-origin browser writes work behind host-rewriting proxies.** Cookie CSRF validation accepts browser-generated `Sec-Fetch-Site: same-origin` without requiring an external-origin allowlist, while other requests retain Origin/Referer checks.
- **Terminal and stream WebSockets connect through HTTPS reverse proxies again.** Browsers send no Fetch Metadata on a WebSocket handshake, and a TLS-terminating proxy makes the origin server read an `https://` page back as `http://`, so cookie-authenticated sockets were rejected with `csrf_origin_invalid`. When the proxy hides the external scheme, matching uses the host and effective port; explicit ports remain distinct and a trusted forwarded scheme is respected. Different hosts, ports, and subdomains stay rejected.
- **Grok uses and verifies its native CCCC MCP registration.** Startup no longer relies on an inherited Claude entry; effective command arguments, Actor environment, project/version overrides and native policy are checked before readiness is accepted.
- **Source files use text previews.** Text content is no longer sent to media players based on an ambiguous MIME hint, so TypeScript `.ts` files no longer open as videos.
- **Build diagnostics describe the running and served components.** Source fingerprints include compiled resources, and debug Web builds identify the assets served from disk rather than stale compile-time metadata. CLI, daemon and Web identities help distinguish stale binaries and tabs.
- **Restored side panels align the header immediately.** Files and Presentation now publish their width on the first page render, including after refresh; resizing and Group switching retain the same alignment.
- **Delayed Actor actions preserve the current view.** Finishing a removal no longer switches a newly selected Actor back to Messages or disrupts another Group's loading. Inbox responses and read refreshes stay attached to the exact opening, so closing and reopening an inbox cannot display an older response.
- **Actor and Profile recovery handles partial failures consistently.** A retained terminal no longer hides failed managed-session cleanup. Retrying Voice Analyst Profile creation refreshes copied secrets after saving the source settings, and legacy Profiles without a runtime no longer block Web Model creation or Group import.
- **Actor configuration keeps runtime ownership and drafts intact.** Linked Actors can be renamed, switch Profiles and convert to Custom without capability-field rejection. Command arguments survive title-only edits, linked Profiles control their complete environment, and saving a draft as a Profile includes staged secret changes. Partial saves retry against the same Profile revision without duplicate creation. Runtime stop/restart follows the registered backend even after configuration changes, preventing abandoned managed sessions and preserving failed cleanup for retry.
- **Managed Actors stop concurrently during daemon shutdown.** Slow provider confirmations no longer accumulate one Actor at a time. Before a forced exit, the launcher gives in-process Claude Actor sessions a bounded opportunity to receive a provider stop request. Confirmation failures remain errors, and an unavailable control endpoint never authorizes killing a process found by PID.
- **Appearance menus preserve readability.** Labels follow text-size preferences with full theme contrast, and selected values retain the menu's standard text size. Wide conversations retain their aligned reading-width limit.
- **Codex Voice failures expose the affected connection.** Startup and disconnect reports include safe stage, timing, close-code and owned-process diagnostics without conversation or credential data. A lost control connection no longer claims that the Analyst is still available.
- **Group run controls moved into the sidebar group menu.** Launch/resume/pause and stop now live in each Group's `⋮` menu (and its context menu), work for any Group rather than only the selected one, while the header status badge remains a shortcut for the selected Group. The same menu gains a Delete entry that reuses the Group settings confirmation.
- **Claude Actors reattach to their Agent View sessions reliably.** Starting or resuming an Actor no longer fails with `Claude Agent View session has active or unsettled work` because of Agent View bookkeeping that never clears: a `queued` counter left behind by input answered mid-turn, background monitors or shells counted as tasks, or an earlier turn's `outcome` kept across `--resume`. CCCC now attaches whenever the worker is at its prompt and only reports a session that is genuinely running a turn, naming the short id and the `claude stop` command.
- **ChatGPT Web Model pages open for actors with non-ASCII ids.** The browser profile path check accepted only ASCII identifiers although actor ids may be any Unicode alphanumerics, so an actor such as `自迭代研究` always failed with `invalid browser profile identifier`. It now rejects only path separators, traversal, and control characters.
- **Stale Group registry entries no longer block ChatGPT Web Model creation.** The singleton scan skips missing Group documents (with a warning log) while retaining duplicate-actor and unreadable-document checks, and unreadable-document errors now name the offending Group.
- **Profile runtime switches and Group resets respect the ChatGPT Web Model singleton.** Switching a linked profile to Web Model is rejected when more than one actor is linked or the slot is already owned, and an old Group that survives a failed reset delete gives up its Web Model actor to the replacement. Editing an actor that already holds the slot no longer rescans every Group.
- **Group package import respects the ChatGPT Web Model singleton.** Importing a package that contains a Web Model actor is rejected before anything is registered when the instance already owns one, closing a bypass of the actor_add check on both the daemon and Web import paths.
- **Settings refresh preserves unsaved choices.** Refreshing Group settings or Web Access no longer overwrites edited fields; saving one Guidance document preserves the other draft. Delivery, Automation, Messaging, Transcript and Guidance report save results locally, and Notebook refresh preserves a pending selection while still updating an unchanged binding. Late Group-setting save results stay scoped to their Group and settings view.
- **ChatGPT sign-in uses the system browser's interactive mode consistently.** Linux and Windows now use an explicit local debugging port, as macOS already does. Opening an existing sign-in surface no longer refreshes it; delivery waits through sign-in and security verification, and guest or unrelated input fields are not treated as a ready ChatGPT conversation.
- **Presentation documents stay steady while reading.** Workspace-linked PDF and HTML previews reload on Refresh or a new publication, preserving reader state between updates.
- **Live Presentation refreshes preserve the reading surface.** Images and Markdown keep their last loaded content during slow or temporarily failed updates, with an explicit stale-content notice. Permission or missing-resource errors clear stale content. Images decode before replacement; background refresh no longer reapplies a quoted Markdown reading position.
- **Terminal paging is easier to use.** Larger page arrows keep the desktop header on one row. Touch users can also swipe the Actor title area without changing terminal-body gestures.
- **Terminal reconnects keep the current screen visible.** Resuming contiguous output no longer briefly hides an intact terminal.
- **Terminal navigation preserves recent views.** Paging or switching Groups retains up to 32 hidden terminals for five minutes, including their scrollback, selection and connections. Hidden views cannot send input or resize the runtime; a retained writer synchronizes its dimensions on return, including control regained while hidden. Idle ownership polling is reduced while explicit writer takeover remains available.
- **Voice updates preserve selected Group and Actor references in saved drafts.** Finishing dictation after switching Groups keeps valid mention identities, including remote Connect destinations, when the draft is restored.
- **Downloads keep their Chinese names.** Group packages, blob attachments, and Presentation assets now send a percent-encoded RFC 5987 filename, so browsers stop rendering non-ASCII names as mojibake.
- **Multiple workbench windows no longer consume the HTTP/1.1 pool with SSE.** The UI multiplexes global, ledger, and headless events over one WebSocket per page, preserving cursor replay, headless snapshots, and live permission checks.

### Removed
- **Manual Group Bridge is retired.** Pairing, remote tool sessions, and dedicated MCP tools are removed. Historical messages remain; old pending work receives retirement outcomes before dedicated state is cleaned up. Downgrading the binary does not restore retired connections. Local cross-Group messaging remains available.

## [0.4.39] — 2026-09-10

### Added
- **Voice Secretary supports Bailian and Volcengine realtime ASR.** Administrator-managed server-side credentials, Group-specific provider selection, live/final transcription, and existing recording leases and durable document revisions share the established voice workflow. Cloud capture does not require local ASR models.

### Fixed
- **Voice Secretary starts correctly with managed runtimes.** Startup and health checks use the runtime owner's live state, avoiding false failures that immediately stop a successfully launched secretary. Explicit re-enabling also restores the Actor's enabled state; settings autosave still leaves stopped Actors stopped.
- **Cookie-authenticated WebSockets retain source protection.** Browser connections require an allowed origin; explicitly authenticated Bearer clients can connect through host-rewriting proxies without an unrelated origin rejection.
- **Recording history preserves separate sessions.** Final ASR rows use session-scoped identities, so a later recording no longer replaces an earlier one in Transcript.
- **Group import keeps the latest directory selection.** Late directory responses cannot overwrite a newer choice or revive a closed picker.
- **External ASR preserves input after checkpoint failures and honors document-update settings.** Unconfirmed segments retain their original IDs for recovery before a final revision can supersede them, including incomplete recordings. A failed browser retry returns the remaining text to the originating composer for review. Cloud document checkpoints respect the configured interval or stop-only mode while subtitles remain live.
- **Update checks report the latest release and the correct installation channel.** Standalone, pip-owned, and unmanaged commands can inspect updates without changing files or running services. Failed discovery is explicitly unknown, offline checks are available, and migration guidance explains older Python installs stuck on 0.4.35.
- **Reach setup distinguishes account linking, tunnel connection, and device sign-in.** Web Access offers explicit enablement, bounded connection checks with fresh timestamps, and consistent recovery after manual refresh. The CLI only presents the remote address once the tunnel is confirmed connected.
- **Remote sign-in links work from passwordless localhost administration.** One-time links reuse an existing administrator Access Token without creating another long-lived credential; revoked tokens invalidate their outstanding links.
- **Managed Codex sessions skip startup update prompts by default.** Actors and Voice Analyst honor an explicit `check_for_update_on_startup` override without changing the user's global Codex configuration.
- **Codex terminal attachment keeps permissions on the managed server.** Actor and Voice Analyst remote TUIs no longer receive approval or sandbox overrides that can prevent session resume; the app-server retains the existing execution policy.
- **Grok Actors stay running after CCCC restarts.** Automatic restoration no longer shuts them down when startup finishes. Manual startup also keeps the restored session connected after its request worker exits.
- **Enabled Reach restores after CCCC restarts.** The daemon waits for the live Web listener and restores a stopped tunnel helper with bounded account requests and retry backoff. Late responses cannot override turning Reach off, unlinking, relinking, or shutdown; running helpers are left in place.
- **Claude Actors survive worktree transcript moves.** Running observers follow a unique same-session transcript after verifying the consumed history, preserving unread records and partial lines. Missing or incomplete destinations receive a bounded grace period; corrupt or ambiguous history still fails closed.
- **Concurrent ledger queries preserve exact committed history.** Cold rebuilds capture source versions and records together; delayed append callbacks cannot duplicate an old event or hide a later same-sized message.
- **Auxiliary commands cannot wait forever.** DeepSeek's Node version probe and Tailscale start/stop use bounded output and deadlines, with owned child-process cleanup and explicit failure reporting.
- **Context storage errors preserve the original state for recovery.** Malformed files fail explicitly instead of being treated as empty, and failed partial writes invalidate stale version tokens.
- **Task permissions follow the actual batch state.** Padded task IDs and newly created or relinquished tasks cannot bypass ownership checks; rejected batches leave no partial changes.
- **Live notifications survive ledger compaction and refill.** Daemon and Web followers recover unseen events by their ledger IDs when archive sources change, while ordinary appends retain incremental reads.
- **Published MCP context and Space actions are callable.** Decision/handoff notes and Space sync now reach their existing handlers; context snapshots honor the archived-task option and tool descriptions match actual results.
- **Short MCP commands stop when timed out or cancelled.** Shell/Git calls and runtime MCP setup helpers share bounded, concurrent input/output capture, so blocked pipes cannot outlive the command deadline. Shell results explicitly report truncated output; setup checks reject incomplete output.
- **Hermes setup respects the Actor profile environment.** An explicit `HERMES_HOME` is no longer overwritten by the host default.
- **Voice Secretary completion events now use the daemon's session update boundary.** The Web host no longer writes them directly to the ledger; transient failures and lost IPC replies can be retried without duplicate completion events.
- **MCP host shutdown releases its local command sessions.** Cleanup is scoped to the owning Home and leaves other hosts and Actor/Analyst runtimes running. Observed command completion also releases its runtime resources.
- **Stopping Voice during setup prevents late startup work and playback.** A call returned after cancellation is released by its exact generation, preserving newer calls and the retained Analyst session.
- **Linux terminals remain stoppable when an Actor stops consuming input.** Pending message submission responds to cancellation, revoked terminal writers release the input lane, and an old submission cannot continue in a restarted Actor session.
- **Actor startup and internal session callbacks remain available while global changes are queued.** MCP discovery and Bridge session coordination use their resource-owned synchronization, avoiding a lifecycle lock cycle. Catalog visibility uses one Group snapshot, and Hermes/Group Space status reads no longer take unnecessary write locks.
- **Actor status notifications recover after temporary ledger write failures.** The next normal status tick retries the uncommitted transition without repeating successfully published state.

### Changed
- **Recognition settings save without restarting the Voice Secretary.** Backend and document-update selections save automatically; enabling the secretary remains a separate action, and provider credentials retain explicit Save and Clear controls.
- **Desktop composer height and mobile Voice Secretary controls are easier to adjust.** Dragging changes the input's actual height even for an empty draft; double-click or Enter restores compact automatic sizing. Keyboard control and saved manual sizing remain available. Phone layouts retain accessible recording controls and independent content scrolling. Appearance choices stay inside the existing settings menu.
- **Manual LAN access accepts authenticated HTTP connections.** An Admin Access Token is still required; public access should use HTTPS through a tunnel or reverse proxy.
- **Evicting large history indexes no longer holds the global cache lock during deallocation.** Other Groups can continue querying while the removed index is freed.
- **Ledger snapshots validate and hash history in one streaming pass.** Maintenance no longer builds a full-history query index, preserves canonical snapshot hashes, and rejects unreadable event objects before publishing metadata or rotating files.
- **Delivery and reminder checks avoid copying the entire message history.** Runtime turn claims, recovery, completion checks, and queue counts borrow the existing index and retain only needed results. Reminder checks skip history when no Actor is eligible.
- **Daemon operations declare their concurrency policy beside their handler.** This removes a separate operation whitelist and verifies documented operations through the executable resolver. Both Profile secret-key listing aliases now use read access.
- **Terminal stream ingestion avoids re-serializing unrelated history.** Raw event replay checks compare identity before payload, preserving changed content and Group/Actor isolation.
- **Architecture documentation describes actual process and state ownership.** It distinguishes the shared control plane from Web/MCP integration hosts and configuration, coordination, and event authorities.

## [0.4.38] — 2026-09-07

### Added
- **Interactive tiled terminals show up to four Actors per page.** Each Group remembers its view and page; its header, composer, and Presentation controls remain available. Each tile supports direct input and expansion with independent focus and write ownership.
- **Codex Voice can receive cross-Group Actor notifications.** Optional per-Group subscriptions, exact reply tracking, viewed-message suppression, and visible source/delivery states connect Actor results to the global voice conversation. Group and sender attribution accompanies each notification.
- **Codex, Claude Code, Grok Build, OpenCode, and Kilo share managed session adapters across Actors and Voice Analyst.** Native writable TUIs and structured observation follow the same provider conversation within each role. Runtime Profiles support provider/model configuration and private environment settings.
- **Cross-origin HTTP clients have explicit CORS configuration.** Named origins and optional wildcard mode preserve authentication, Cookie write-origin checks, and WebSocket origin checks; wildcard mode requires explicit Bearer authentication for cross-origin access.

### Changed
- **Codex Voice has a resizable Conversation/Analyst split and consolidated settings.** The Analyst uses a stable neutral workspace and may use any of the five admitted managed runtimes; Realtime audio continues to use the host's Codex login.
- **Group and Actor toolbars prioritize frequent local actions.** Global preferences move into Settings, while Group controls remain directly accessible. Terminal History moves into the Actor's More menu.
- **Runtime surfaces are selected automatically.** Supported CLI runtimes retain their native terminal; CCCC owns session topology, MCP identity, cancellation, and resume. Unsupported managed launch overrides fail explicitly.
- **The native updater uses a published release index to avoid GitHub API rate limits.** Checksum verification and website-versus-pip installation ownership remain enforced.
- **Voice Secretary preserves final transcript revisions without duplicate document input.** Complete final SenseVoice results supersede live Paraformer text while retaining revision history; mobile recording options and status are easier to reach.

### Fixed
- **Kilo snapshot progress no longer leaks into Actor and Voice Analyst answers.** The shared stream adapter excludes text explicitly marked as transient UI progress while preserving ordinary answer text, including synthetic content. Native snapshot behavior and strict runtime result checks remain unchanged.
- **Voice submission no longer waits indefinitely on stalled speech.** Context updates fit provider limits, queues and waits are bounded, and known-unsent results survive teardown, including overflow. Voice polling avoids an Actor-startup dispatcher lock cycle, and recipient aliases are resolved for tracked replies. Submission still does not guarantee complete spoken narration.
- **Global Voice transcripts combine fragments from the same provider turn.** Opening words no longer appear as separate repeated or truncated entries in the affected event sequences.
- **Voice Secretary completes final transcript processing before normal WebSocket closure.** Browser speech recovery is bounded and releases capture when retries are exhausted.
- **Managed runtime startup and follow-up answers retain their session and turn identity.** Empty Codex/Claude sessions recover without synthetic prompts, initial terminal input waits for readiness, and Grok/OpenCode/Kilo result correlation handles early events and follow-up turns.
- **Claude resumes through supported upgrades and workspace moves.** Supported launcher/Agent View worker version differences are accepted; relocated transcripts and empty sessions recover, proxy and custom CA settings are retained, and effective bypass-permissions configuration is clearer.
- **Kimi Code setup follows its effective home and official MCP configuration.** Native trust/login prompts remain with the provider.
- **Windows Actors launch and receive messages through native executable and npm batch paths.** Lookup respects PATHEXT order and exclusions, preserves command paths, and supports UTF-8 input. Claude settings use a private file to avoid inline JSON quoting failures; Web startup recovers from reserved-port errors and reports its effective address.
- **Shutdown retains ownership of processes until exit is confirmed.** Forced exit terminates owned process trees, failed stops remain retryable, Windows children join their Job before execution, and daemon takeover validates the actual CLI command before targeting a PID.
- **Runtime status bubbles no longer repeatedly display replayed output.** Buffered projections survive Group switches so snapshot deduplication cannot discard unapplied text. Broadcasts leave disabled Actors disabled.
- **Long terminal history preserves newer lines, ANSI state, and keyboard navigation.** Truncation, loading failures, and expired snapshots are explicit. Read-only normal-buffer terminals retain local touch scrolling across mouse modes and write-permission handoffs.
- **Group menus, sidebar ordering, and mobile controls remain in scope.** Menus do not initiate sorting, order changes render immediately, stale menus close on Group or layout changes, and nested surfaces restore keyboard focus. Composer sizing remains bounded across input methods.

### Removed
- **Intel Mac release artifacts are retired.** v0.4.37 is the final supported Intel Mac release; native packages now target Linux x86-64, Apple Silicon macOS, and Windows x86-64.
- **The separate Claude Hook and `claude -p` session paths and Actor PTY/Headless selector are retired.** Managed runtimes use one observed provider session with a native TUI where supported.

## [0.4.37] — 2026-09-01

### Added
- **Experimental Codex Voice brings one global spoken control surface to CCCC Web.** Realtime Voice handles low-latency conversation while one persistent, resumable Voice Analyst Codex thread can inspect repositories, query CCCC state, use tools, delegate work to Actors, and return results through the same conversation. The console includes audio controls, device and speaking-voice selection, and the genuine Analyst TUI without creating another Actor.

### Changed
- **Agent messages are concise without losing their reply target.** Runtime delivery keeps the full actionable event ID, removes repeated default mode and parent metadata, and gives one correct reply-tool reminder per batch. Successful MCP message operations again return the perspective-reset context, while policy failures retain structured recovery details.
- **Direct localhost Web use is passwordless without creating a hidden administrator token.** Exact loopback browser origins receive an in-memory local administrator principal; LAN, Reach, public URL, and reverse-proxy exposure cannot be enabled until an explicit Admin Access Token exists. Authenticated browser sessions use a rolling 30-day HttpOnly cookie and discard the temporary bearer after verification.

### Fixed
- **Group Bridge v2 now proves the complete live handshake and pins both peers.** A fresh client nonce and server-signed ready transcript prevent challenge/ready replay, while the native client persists `min_session_protocol=2` and refuses later v1 fallback. Each approved, unclaimed record from before the claim-window upgrade receives one persisted ten-minute compatibility window when that record is first accessed instead of becoming permanently unclaimable.
- **Large Web messages no longer fail with Rust HTTP 413 responses.** Same-group and remote Group Bridge bodies above 64 KiB become UTF-8 text attachments; local cross-group text stays inline under the bounded daemon IPC contract.
- **Codex Voice turn ownership and recovery fail closed instead of misrouting work.** Voice delegations are matched to their exact Codex turn, Actor results are accepted only from the assigned recipient, stale Analyst repository bindings are replaced before reuse, and unreplayable lifecycle gaps invalidate the session rather than leaving it busy or speaking the wrong result.

## [0.4.36] — 2026-08-30

### Added
- **The native daemon now owns the public `events_stream` control path.** SDK clients retain capability discovery, bounded resume, routing, heartbeat, and slow-reader behavior without a Python daemon owner.
- **The native NotebookLM adapter supports explicit URL, YouTube, Drive, text, and project-scoped file ingestion against the upstream v0.8.1 protocol baseline.**

### Changed
- **CCCC now ships one native Rust product implementation.** The public `cccc` command owns the CLI, daemon, MCP server, and Web UI; 0.4.35 homes remain readable through explicit migration compatibility.
- **The website installer and pip platform wheels distribute the same native executable.** Generic source builds are rejected, and unsupported pip platforms fail resolution instead of falling back to an older Python-only release.
- **The default Docker image now builds and runs the same native product.** The separate Rust Dockerfile/Compose variant is retired while the existing data-volume contract remains intact.
- **Browser projection, runtime recovery, background Group Bridge retry, shared agent resources, and Voice Secretary ASR readiness now have one native owner.** Retired Python attach, sidecar, and lifecycle paths no longer compete with the shipped product.
- **NotebookLM source changes are explicit.** Automatic work/memory mirroring is retired, while legacy 0.4.35 sync metadata remains readable for upgrade status.

### Fixed
- **Pip and website installations cannot silently inherit or overwrite each other's update authority.** Their ownership markers are mutually exclusive, and switching channels requires uninstalling the current owner first.
- **NotebookLM uncertain creates and stale retries no longer become duplicate or misdirected writes.** Unconfirmed provider outcomes remain unresolved, and retry verifies the Group's current notebook binding before mutating remote state.
- **Supported 0.4.35 durable state remains available without a Python runtime.** Frozen upgrade coverage includes core state, identities and integrations, product state, and retired shadows that must not be resurrected.

### Removed
- **The Python product implementation and engine-selection layer are retired.** The Python daemon, Web server, launcher, importable `cccc` package, `cccc python` / `cccc rust` selectors, public `ccccd` alias, source distribution, and universal wheel are no longer shipped.
- **Python-only NotebookLM mirroring and legacy IM lifecycle controls are retired.** Explicit NotebookLM ingestion replaces hidden sync writes, while Web and the native CLI replace the old IM `/context`, `/launch`, and `/quit` commands.

## [0.4.35] — 2026-08-28

### Added
- **Messaging now has three explicit delivery modes: Send, Send + Reply, and Mail.** Immediate runtime handoff, reply obligations, and non-interrupting Inbox delivery are separate durable facts; Mail has its own consuming cursor and bounded, content-free reminder.
- **DeepSeek Harness is a first-class managed headless runtime.** CCCC owns the tested ACP package composition under `CCCC_HOME`, isolates sessions by actor, and projects structured turns through the same durable runtime contract as other headless providers.
- **CCCC Account and Reach add optional managed remote access.** The Web UI can link an installation through device authorization, while Linux and macOS users can explicitly publish Web through a supervised, checksum-pinned Cloudflare tunnel without uploading local ledgers or repositories.
- **CCCC Self-Evolution is now a built-in, default-enabled Skill.** New and existing Groups receive the packaged capability once, while explicit disablement remains durable across restarts and upgrades.
- **The Web workspace adds paged task/context views, directory creation in the project picker, and a full-screen mobile Presentation surface.**

### Changed
- **Python remains the stable default and Rust remains an experimental implementation of the same product.** Both engines use the same version, Web UI, daemon contract, and `CCCC_HOME`, with stronger parity around delivery, Reach, capabilities, runtime restoration, and shared state.
- **Context and Task Board reads are paged and version-consistent.** Large Groups no longer require one oversized snapshot, and stale responses cannot overwrite the active Group view.
- **Account and Reach setup now use a first-class Account surface and a shorter guided Web flow.** Local CCCC remains fully usable without an account.
- **Per-push CI now focuses on source correctness instead of repeating release verification.** Python tests use two balanced shards, Linux Rust checks share one workspace, and slow native installers plus intermediate Python compatibility run nightly or on demand while release workflows retain exact artifact gates.
- **Web Model automated tests and their visible browser prompt fixtures were removed.** Product implementation remains available, while the default Rust/frontend test run no longer opens local `Send` fixture pages in Chrome.

### Fixed
- **Delivery and recovery no longer conflate runtime handoff, Inbox read state, or replies.** Claims are settled durably, Mail never wakes an actor, reply requests can be cancelled, remote Group Bridge sends preserve their source identity, and interrupted work remains recoverable without silently duplicating committed turns.
- **DeepSeek failures now have bounded, durable recovery behavior.** Missing credentials and context overflow require an explicit restart, large histories use indexed recovery, and daemon restarts cannot turn permanent provider failures into retry loops.
- **Standalone Rust self-updates now adopt their exact markerless executable safely.** The CLI passes its canonical current path into the transactional installer, while every other markerless command—including legacy launchers and version-shaped foreign programs—requires explicit replacement and remains protected by default.
- **Remote-control boundaries now fail closed across Python and Rust.** Unauthenticated daemon IPC rejects every non-loopback TCP bind; Reach admin links use short-lived, one-time, origin-bound exchanges instead of long-lived tokens; Reach verifies the exact local CCCC Web instance before opening a tunnel; and cookie-authenticated writes require an exact allowed Origin or same-origin Referer.
- **The Vite development proxy now preserves the browser-facing Host for terminal WebSockets.** Rust Web Origin validation no longer rejects legitimate `127.0.0.1:5555` runtime-inspector connections and leaves the xterm surface blank.
- **Stale Vite dependency chunks no longer collapse the Web composer during development.** Dynamic-import failures trigger one bounded page reload and then degrade only the Voice Secretary launcher, while base-relative manifest and icon paths avoid duplicate `/ui/ui/` requests.
- **Provider exits and user-directed delivery now share one lifecycle contract across Python and Rust.** A natural provider exit records durable stop evidence without disabling the actor or Group; Send and Request Reply reactivate targeted recipients, manual delivery resumes a paused or stopped Group only after reserving new work, and Mail remains non-waking.
- **Cross-Group Voice Secretary work and mobile Presentation controls stay in their visible scope.** A pending prompt refinement remains bound to its originating Group while navigation continues, and the full-screen mobile Presentation dialog keeps keyboard focus inside the active surface.
- **Chat history, runtime activity, branding, and voice capture survive more browser edge cases.** Filtered views retain their scroll anchors, empty histories can page older events, installed PWA icons follow custom branding, and microphone resampling preserves buffered audio across input-rate changes.
- **Windows combined-launcher cleanup now owns the exact process object instead of trusting a reusable PID.** Graceful shutdown is fenced to that daemon identity and receives the full lifecycle deadline before bounded fallback cleanup, so normal dispatch contention cannot trigger an early kill and descriptor handoff cannot stop a replacement daemon.
- **Python release retries now verify immutable artifact hashes from one package-index snapshot.** Matching files remain idempotent, while a same-name rebuild fails instead of mixing distributions from different builds under one version.

## [0.4.35-rc1] — 2026-08-20

### Added
- **DeepSeek Harness is now a first-class managed headless runtime.** CCCC installs the pinned ACP composition under `CCCC_HOME`, isolates provider sessions per actor, projects structured turn events, and keeps failed or interrupted delivery retryable without duplicating committed work.
- **Optional membership and Reach are available as an explicit preview on Linux and macOS.** `cccc login`, `cccc logout`, and `cccc reach` bind a machine account, supervise a checksum-pinned `cloudflared`, and expose separately labeled Web and ChatGPT connector URLs without uploading the local ledger or repository.
- **Windows project browsing now includes available drive roots**, allowing attached scopes to be selected outside the current drive from the Web UI.

### Changed
- **Runtime restoration and message delivery use stronger lifecycle boundaries.** Group restore is serialized with lifecycle mutations, large legacy headless histories migrate through bounded indexes, and delivery completion advances only across a contiguous committed prefix.
- **Web task coordination and chat following were split into focused components.** Task Board controls, cards, columns, virtual-message anchoring, and send-follow behavior now avoid stale scroll requests and oversized container components.
- **The combined Rust Web/daemon launcher owns only the Windows daemon process it created.** Startup waits through legacy-daemon handoff, shutdown leaves a replacement owner untouched, and failed Web startup cleans up the detached daemon before returning.

### Fixed
- **Windows standalone updates and daemon recovery no longer fail on expected stopped-state diagnostics.** PowerShell 5.1 now checks daemon commands by process exit code without promoting native stderr into a terminating installer error, empty restart diagnostics are null-safe, and a verified replacement is retained when only runtime restart fails. The Rust daemon publishes IPC before restoring actors in a detached worker, serializes each Group restore with lifecycle mutations, and keeps slow or failed recovery diagnosable without blocking daemon readiness; stale unlocked daemon files continue to be reclaimed through the operating-system lock.
- **DeepSeek delivery, recovery, timeout, and write-failure paths now preserve one durable outcome.** Turn and operation identities are bounded, pending work survives restarts, and a provider failure cannot silently advance the inbox cursor.
- **Daemon process and ledger locks now fail safely across restart races.** Stale unlocked files are reclaimed, owned process trees are bounded, and competing daemon owners are not terminated during cleanup.

### Tests
- Added deterministic DeepSeek ACP, durability, recovery, timeout, projection, and setup coverage across Python and Rust.
- Added membership, Reach, cloudflared supervision, cross-engine state, Windows updater, daemon handoff, process-tree, and combined Web startup-failure coverage.

## [0.4.34] — 2026-08-16

### Added
- **Supported native wheels now bundle an experimental Rust implementation behind the normal `cccc` launcher.** Python remains the stable default, `cccc rust` and `cccc python` switch the persisted implementation explicitly, and an optional Rust-only standalone preview is available for native deployment evaluation.
- **ChatGPT Web Model actors now offer an experimental GPT Pro delivery mode.** The per-actor setting attaches one deterministic blank PNG to each batch for accounts where that ChatGPT behavior exposes the CCCC connector; Standard text-only delivery remains the default, and CCCC never selects the model.
- **Cline is now a first-class PTY runtime** with discovery, actor defaults, MCP setup and repair, diagnostics, Web metadata, documentation, and Python/Rust coverage.

### Changed
- **Python and Rust now share one product version, public command, Web frontend, daemon contract, and durable `CCCC_HOME` authority.** Engine switching validates the bundled payload, replaces the active process pair, and never silently falls back.
- **ChatGPT and NotebookLM use a unified projected-browser foundation.** Saved ChatGPT targets, new-chat binding, Page/Browser viewing, persistent profiles, pointer scrolling, Xvfb isolation, and the vendored NotebookLM 0.8.0 auth/provider boundary were aligned across implementations.
- **The Web composer defaults a new preference to Need Reply and remembers later user choices.** Delivery receipts, capability availability, implementation banners, mobile controls, chat anchors, and terminal readiness are projected more consistently.

### Fixed
- **Cross-engine state no longer splits across browser connectors, Group Bridge trust, IM identifiers, Voice Secretary sessions, active Group selection, automation, capabilities, and runtime recovery.** Canonical shared stores and generation boundaries prevent stale state from being restored after an engine switch or actor recreation.
- **Messaging and unread state follow ledger order and durable source identity.** Sends, replies, files, tracked work, cross-Group receipts, acknowledgements, cursor advances, and deferred retries avoid duplicate, skipped, or permanently stranded work.
- **ChatGPT browser delivery is now single-flight, target-aware, and at-most-once after an ambiguous submit.** A failed batch cannot poison later delivery, bootstrap state survives reconciliation, and Python/Rust expose the same visible delivery evidence.
- **Voice Secretary recording scope, document mutation, partial ASR failure, transcript cleanup, lease renewal, and speaker-analysis admission are bounded and consistent.** Switching Groups during recording no longer redirects background output, while manual controls continue to use the current Group.
- **Runtime startup, hooks, resume, terminal replay, daemon handoff, shutdown, installers, and remote Web access received a broad reliability and security pass.** Hook-unavailable Codex launches retain CCCC MCP, native terminal reconnects preserve output order, scoped tokens cannot observe other Groups, and installers refuse unowned command replacement.

## [0.4.34-rc4] — 2026-08-15

### Changed
- **CI now isolates process-lifecycle coverage and post-merge native verification.** The load-sensitive daemon/Web shutdown suite runs serially outside the parallel Rust workspace tests, while native distribution and Windows installer checks run after merge behind stable aggregate gates.
- **GitHub Actions updates no longer rewrite the pinned Rust compiler version.** Dependabot continues maintaining normal Actions dependencies but ignores `dtolnay/rust-toolchain`, whose action ref intentionally encodes the workspace's Rust 1.88 toolchain.

### Fixed
- **Web startup banners now reflect the actual listener scope.** Loopback-only Python and Rust launches no longer advertise an unreachable LAN address; a detected `Network` URL is shown only for wildcard listeners that accept remote connections.
- **Native capability installs now refresh slash-command catalogs reliably across clients.** Rust commits enablement and visibility together, emits one durable change event per semantic install, preserves the last known-good Web catalog across request races, and catches up during SSE reconnects and polling fallback.
- **Claude headless resume failures can no longer restore stale session metadata.** Provider exits after the startup grace period are serialized with session recording, invalidated before retry, and reported through the existing resume-failure event path.
- **Voice Secretary recordings keep their original Group scope while navigating.** Switching Groups during an active recording no longer redirects document checkpoints, final transcripts, Ask/Prompt work, or direct-composer text into the newly visible Group; the immutable recording scope continues targeting the original Group and document, with composer text routed to that Group's preserved draft.
- **Silent Voice Secretary streams no longer grow the native ASR heap without bound.** Rust now resets sherpa-onnx at every detected endpoint even when the hypothesis is empty or unchanged, releasing accumulated streaming features while preserving final transcript events.
- **Long Voice Secretary recordings no longer block later stops or permanently lose speaker labels.** Short WebSocket recordings still receive immediate final ASR; when speaker analysis is available, persistent recordings over 30 seconds, or recordings stopped while native inference is occupied, complete stop promptly and retain their durable live transcript while speaker analysis waits behind the active job instead of returning `worker_busy`. Final ASR paths that cannot defer reuse one SenseVoice recognizer across bounded 30-second ranges.
- **Message delivery preferences and lifecycle state stay aligned across runtime paths.** Delivery recovery no longer drifts from the actor's persisted mode or leaves stale lifecycle projections behind.
- **The embedded CLI reacts to daemon loss without polling.** Combined process shutdown follows the daemon exit signal directly, reducing delayed or inconsistent teardown behavior.
- **Capability discovery exposes autoload candidates consistently.** The daemon includes the candidate state expected by clients, and the Web capability picker now has complete English, Chinese, and Japanese labels.

## [0.4.34-rc3] — 2026-08-14

### Changed
- **Distribution guidance now keeps PyPI as the stable, recommended product path.** The standalone Rust binary is presented consistently as an experimental Rust-only preview without Python fallback or implementation switching, including its GitHub Release metadata.
- **Release publication now gates complete Python and standalone artifact sets without duplicating normal CI.** PyPI receives one source distribution, one portable wheel, and four version-matched native Rust wheels after parallel payload checks; standalone binaries execute on their build hosts and final Linux and Windows installer candidates are verified in parallel. Full source and cross-language interoperability suites remain in normal CI only.
- **Group Bridge pairing invitations are copied as soon as they are generated.** The complete JSON remains visible for manual copying when clipboard access is unavailable.
- **Web startup banners now name the active implementation.** A bare `cccc` follows the persisted Python/Rust selection, and the terminal makes that choice visible instead of looking like it silently ignored the initial Python default.
- **ChatGPT Web Model actors now have one shared per-actor delivery preference across Python and Rust.** Stable `Standard` delivery remains text-only and default; the explicitly experimental `GPT Pro` mode attaches one deterministic blank PNG before submission for accounts where that ChatGPT-side behavior exposes third-party MCP. The preference applies from the next accepted turn, survives daemon restarts and engine switches, and never selects a ChatGPT model.

### Fixed
- **Actor restart recovery no longer replays every unread message body into a fresh PTY.** Python and Rust inject one transient bounded unread summary, preserve the canonical cursor, and direct the actor to the inbox tools while normal live backlog delivery remains ordered.
- **Windows standalone updates no longer hang while restarting a running daemon.** The installer waits on the short-lived `daemon start` launcher itself instead of PowerShell's native process pipeline, while retaining a bounded failure timeout and rollback restart.
- **SPA fallback routes now retain the HTML response type.** Browser deep links served through `index.html` no longer inherit an `application/octet-stream` MIME type from the extensionless request path.
- **Windows Rust Web builds no longer compile Unix-only browser helpers.** Platform-specific imports and CDP port reservation are gated to the targets that use them.
- **Codex hook injection now follows the documented provider contract in both backends.** Unsupported `PostToolUseFailure` and `StopFailure` registrations were removed; non-zero tool commands continue to complete through Codex's supported `PostToolUse` event instead of relying on hooks that never fire.
- **Remote Web exposure now has one administrator-token boundary across the product.** The Web UI blocks LAN/public Save, Apply, and endpoint copying without an Admin Access Token; Python and Rust also reject remote start, apply, and listener startup, so scoped tokens or direct API calls cannot bypass the rule. The obsolete UI choice to disable remote token protection was removed, while localhost-only recovery and the explicit host-level unsafe override remain available.
- **Settings dialog footers retain their normal mobile spacing when adding the device safe area.** Bottom actions no longer lose their base padding on notched devices.
- **Standalone Windows replacement tolerates short-lived executable locks.** Installer transactions retry bounded file moves after probing or stopping the old CCCC process, avoiding transient sharing violations while preserving rollback and active-lock failures.
- **Rust ReMe writes no longer overwrite an existing memory file when it cannot be read as UTF-8.** Only a genuinely missing file is treated as empty; permission, I/O, and decoding failures now leave the original bytes untouched and return an error.
- **Standalone installer ownership markers now participate in the binary transaction.** Unix and Windows stage the exact marker before restarting a previously running daemon, restore a foreign marker when activation fails, and can safely replace a read-only marker during an explicitly authorized takeover.
- **Rust diagnostics now use the same system-browser discovery as the Web runtime.** On Windows, `cccc doctor` recognizes Chrome, Edge, and Chromium in both `Program Files` roots even when the browser is not on `PATH`; an unlocked `cccc-web.lock` containing a crashed process PID remains safely reclaimable on the next launch.
- **Standalone Windows self-updates now enable TLS 1.2 before downloading the installer.** Windows PowerShell 5.1 can update through the same hardened bootstrap path used by the documented fresh-install command.
- **Rust resume recovery now respects explicit actor and Group stops.** Resume verification is generation-guarded and serialized with lifecycle changes, while failure detection reads only the current PTY session so retained errors from an earlier session cannot reject a later valid resume.
- **Duplicate CCCC installations no longer fail silently through PATH shadowing.** Standalone installers preserve other installations but put the managed command first where they own PATH setup, report every remaining duplicate, and both Python and Rust `doctor` identify the invoked executable, active PATH command, and conflicts.
- **Rust ChatGPT Web Model delivery now matches the Python browser contract.** It selects the visible editable composer instead of ChatGPT's hidden compatibility textarea, uses only a stable composer-local Send control, never mistakes Stop for Send, and requires a user-message echo before reporting `submitted`. The actor bootstrap is injected once per bound conversation, post-click uncertainty is surfaced as an at-most-once ambiguous delivery, pre-click deferrals remain retryable, new chats bind their final conversation URL before later delivery, and Web health exposes the same readiness, evidence, cursor, and recovery states across implementations. Legacy pending new-chat deliveries are replayed only when the current page, empty transcript, and staged composer text prove an exact match; edited or otherwise uncertain drafts pause for operator review instead of risking a duplicate send.
- **Linux projected-browser surfaces now avoid WSLg display collisions.** Python and Rust allocate explicit isolated Xvfb displays from a high range, keep the local Unix transport available, skip occupied sockets even when their legacy lock file is absent, and preserve bounded Xvfb diagnostics instead of reducing every failure to a generic timeout.
- **Experimental standalone installers no longer overwrite a public command owned by another installation.** Unix and Windows require the exact standalone ownership marker unless replacement is explicitly requested, and the Rust self-updater validates the same marker contents.
- **Rust terminal history now keeps privacy and lifecycle boundaries intact.** Cross-actor reads obey each Group's transcript visibility, durable capture remains opt-in like Python, archive failures fall back to bounded memory without blocking actor startup, and a late reader from an old PTY session cannot overlap or hide the replacement session.
- **Cross-Group source messages again use the canonical origin-side audience and destination metadata.** Source ledger events target the local user and carry resolved remote recipients in `dst_to`, while destination events retain their normal `to` audience and legacy Web projections remain readable.
- **Installer and runtime setup path discovery is safer across shells and platforms.** Bash installation reuses the login profile Bash would already read instead of creating a shadowing `.bash_profile`; Rust MCP preflight honors inherited runtime config directories, resolves relative `PATH` entries from the actor working directory, supports Windows command shims, and terminates timed-out Windows command trees.

## [0.4.34-rc2] — 2026-08-06

### Added
- **Native installers are available from the documentation site.** macOS/Linux users can pipe `install.sh` to `sh`, Windows users can pipe `install.ps1` to PowerShell, and neither path requires a Rust or Python toolchain. Matching tags publish checksum-verified standalone archives to GitHub Releases; the hosted installer currently pins `v0.4.34-rc2` for release-candidate validation.
- **One `cccc-pair` installation now contains both CCCC implementations on supported platforms.** Python remains the default, while platform wheels carry a private, version-matched Rust payload behind the stable public `cccc` launcher.
- **Cline is now a first-class PTY runtime.** Runtime discovery, actor configuration, MCP installation and repair, Web metadata, defaults, diagnostics, documentation, and both Python and Rust tests cover the Cline CLI.

### Changed
- **Release publication keeps targeted final-artifact smoke coverage without a duplicate floor job.** Native wheels are installed and switched on their build platforms, standalone binaries execute on each native host, and final installer candidates run on Linux and Windows alongside the existing structure, checksum, test-suite, interoperability, and complete-release-set gates.
- **Standalone Rust installations now own their update path.** `cccc update` reuses the stable website installer, including daemon shutdown, checksum validation, rollback, and PATH-safe replacement; wheel-private Rust payloads remain owned by the Python product installer.
- **Implementation selection and updates now have one owner.** `cccc rust` and `cccc python` switch persistently without creating competing commands on `PATH`; `cccc update` replaces the complete pip product, and Rust crates are no longer independently publishable.
- **The global Web event stream is now a routing signal rather than a content channel.** It carries only event identity, type, time, and Group identity; clients continue to read complete events from the authorized per-Group ledger stream.

### Fixed
- **Browser navigation ignores stale DOMContentLoaded events from the reusable blank page.** Seeded profile startup now waits until the destination document is actually interactive while still returning before stalled subresources finish.
- **Windows Rust binaries no longer require a separately installed Visual C++ runtime.** The MSVC CRT is linked statically so both the standalone archive and the Rust payload inside the Python wheel start on a clean Windows system; release interop also invokes the Python interpreter provisioned by Actions explicitly.
- **Rust-delivered reply instructions now consistently use `cccc_message_reply`.** Required and cross-Group reply envelopes no longer contradict the generic MCP reminder by directing actors through `cccc_message_send`.
- **CI now uses the interpreter provisioned for Python/Rust interop and can prepare Rust Web assets on Windows.** The interop job no longer assumes a repository-local virtual environment, and the release helper launches `npm.cmd` through the Windows shell instead of failing with `spawnSync EINVAL`.
- **Rust actor startup now repairs stale CCCC MCP wiring before the provider session is created.** The Rust daemon matches Python's automatic-runtime catalog and `ready`/`missing`/`stale` verification flow across Claude, Cline, Copilot, Devin, Kiro, Droid, Amp, Auggie, Grok, Hermes, Kimi, and OpenCode; Codex keeps its stronger actor-scoped launch override. A removed Python launcher or dangling legacy symlink can no longer leave a newly started session without CCCC tools.
- **Scoped Web Access Tokens can no longer observe events from Groups outside their scope.** This applies equally when the supported `?token=` URL is used to bootstrap the browser session, and administrative capability blocking now requires an Admin token.
- **Python tests no longer inherit the operator's real `CCCC_HOME`.** Each test receives an isolated runtime home, preventing test daemons and ledger events from leaking into live local state.
- **Python inbox cursors and status projections now follow append-only ledger order instead of wall-clock ordering.** Events remain unread, read receipts and attention obligations remain accurate, Web Model turns commit through their delivered ledger boundary, and schema-1 timestamp-derived unread indexes rebuild safely when timestamps collide or the system clock moves backwards. Cursor advances use the existing ledger index instead of repeatedly rescanning full histories.
- **Group Bridge active state now reflects a route that can actually deliver.** Rust WebSocket sessions register generation-guarded runtime leases in the daemon, status resolution and MCP delivery share that readiness source, disconnected routes downgrade immediately, and endpoint-free routes can deliver through a connected reverse session with distinct unavailable, timeout, and failed errors.
- **Recovered actors no longer remain falsely marked as stopped in an open Web inspector.** An enabled visible actor with a stale stopped projection now reconciles against the daemon until its authoritative running state arrives, closing the refresh deadlock that previously prevented the terminal from reconnecting after daemon recovery.
- **Web PTY tabs now replay retained ANSI output in bounded chunks and resume from an exact raw byte cursor.** The first attach preserves full terminal semantics while 64 KB pages avoid a single multi-megabyte frame; reconnects deliver only the missing suffix without gaps or split UTF-8 characters. The UI also waits for the attach acknowledgement before reporting readiness, eliminating the misleading read-only state while Rust history is loading.
- **Chat tabs now preserve the exact visible message anchor across view switches.** Scroll snapshots use a versioned signed offset so the first row's virtualized top inset is restored without jumping, and bounded anchor correction absorbs delayed row measurements without fighting later user input.
- **Rust distributions now match the Python 0.4.33 group-preamble IPC contract.** `group_preamble_get`, `group_preamble_set`, and `group_preamble_reset` preserve permissions, idempotency, confirmation, and the 512 KiB UTF-8 limit when SDK clients migrate between daemon implementations.
- **Rust-native messaging now preserves the full domain contract across every high-level operation.** Tracked sends create durable linked tasks, `send_files` validates and stores active-scope files through the daemon-owned blob boundary, headless actors receive complete message envelopes, `/install` routes through the CCCC capability lifecycle, replies acknowledge handled obligations, human messages wake idle groups, and stream/delegation/attachment/scope/cross-group compatibility behavior matches the legacy daemon.
- **Cross-group and runtime recovery metadata now survives compatibility edge cases.** The Web UI resolves canonical cross-group sender ids to group labels, revoked bridge trust immediately disables credentials and live sessions, Python group saves round-trip YAML datetime values, voice delivery ignores legacy events without segment identity, and verified Chromium profiles recover safely after a local hostname change.
- **Stopping the combined Web and daemon process is now bounded and responsive with active actors**. Runtime starts close behind a shutdown gate, automation observes cooperative cancellation, actor delivery delays are interruptible, and IM/connection cleanup uses short shared deadlines.
- **Actors no longer replay already-read Python-era inbox history after upgrading to the Rust runtime**. Legacy read cursors are merged monotonically, actor-targeted notifications stay scoped to their intended actor, and obsolete `New message` control notices are folded into their source chat message.
- **Revoking the final migrated IM chat authorization now persists across refreshes** instead of immediately restoring the chat from legacy authorization files; unmatched revoke requests also surface as failures in Web settings.

## [0.4.33] — 2026-07-28

### Added
- **Mermaid diagrams render directly in completed Chat and Inbox messages.** Users can switch back to the original source, copy it, or open the rendered SVG in a large preview without leaving the conversation.
- **Group startup preambles now have a first-class daemon IPC contract.** Integrators can read, set, and reset a per-group startup preamble without writing directly into `CCCC_HOME`; the fixed CCCC identity and protocol frame remains intact.

### Changed
- **CCCC now supports Python 3.11 through 3.14.** Python 3.11 is the new minimum, Python 3.14 is the primary CI and Docker runtime, and compatibility smoke coverage protects Python 3.11, 3.12, and 3.13.
- **Mermaid rendering is scoped to message surfaces and loaded on demand.** Other Markdown views continue to show Mermaid fences as source, while theme changes refresh active diagrams without adding Mermaid to the initial Web bundle.

### Fixed
- **Invalid, oversized, and unsupported Mermaid diagrams fall back to their source cleanly**, while canceled queued jobs are skipped before expensive rendering begins so obsolete views do not delay later diagrams.
- **Repeated preamble provisioning is truly idempotent.** Setting the same content no longer rewrites the stored override, and content beyond the documented 512 KiB UTF-8 limit is rejected before it can be stored and silently truncated.

### Tests
- Expanded backend, frontend, packaging, Python compatibility, and CI-contract coverage for Mermaid messages, group preamble management, and Python 3.11–3.14 support.

## [0.4.32] — 2026-07-18

### Added
- **Peer Insight adds a structured second channel to agent-to-agent messaging.** Built-in MCP peer sends now carry operational `text` plus a provisional higher-order `insight`, with end-to-end projection through the ledger, Web UI, Group Bridge, IM, search, replies, files, and tracked delegation.
- **The Insight Loop places reflective checkpoints at collaboration boundaries.** Missing peer Insight is rejected before task, blob, wake, or ledger side effects; successful message operations return a short perspective reset; and bootstrap adds a conditional takeover cue when real unfinished work is recoverable.
- **The Web composer can recall loaded message history with Up and Down.** Recall restores text only while preserving the composer's current recipients, reply target, attachments, priority, and delivery mode.
- **Linux projected-browser readiness is visible in `cccc doctor`.** The report distinguishes the required system browser and Xvfb isolation from the optional x11vnc viewer.

### Changed
- **The default collaboration surface is leaner.** Ordinary actors receive a compact 13-tool protocol core, optional tools stay available through capability use, and general reasoning or writing doctrine has been removed from the base system prompt and help reference.
- **Heuristic nudges are off by default for newly created groups.** Generic nudge, unread, keepalive, and periodic help reminders no longer add background pressure unless configured; explicit reply-required and attention acknowledgement reminders remain available for reliability. Existing group settings are not migrated.
- **ChatGPT Web delivery can safely queue prompts while ChatGPT is already responding.** CCCC uses only a verified composer-local Send prompt control, defers without advancing the cursor when no safe control exists, and uses bounded single-flight retries instead of reporting a premature delivery failure.
- **Linux projected browsers now require CCCC-owned Xvfb isolation.** CCCC no longer falls back to the host desktop display; x11vnc remains optional because the embedded viewer can use CDP screencasting.
- **Grok Build PTY actors preserve provider sessions across restarts.** CCCC assigns an actor-specific session ID, resumes it with Grok's native flags, preserves user-owned session arguments, and exposes deliberate new-session restart behavior.
- **Release validation now uses durable quality boundaries.** Web checks run through Vite+ with Oxfmt/Oxlint, Python tests use deterministic PR shards plus a serial nightly reference run, Windows retains focused PTY smoke coverage, and package-only Web artifact contracts run after the bundle is built.

### Fixed
- **Ambiguous ChatGPT submit clicks no longer create automatic duplicate deliveries.** Confirmed pre-submit deferrals remain retryable, while dispatch-unknown clicks follow an explicit at-most-once policy.
- **Projected browser sessions no longer leak physical Chrome windows onto Linux desktops** when isolation dependencies are missing or persisted browser metadata is not trustworthy.
- **Recipient detail popovers remain usable when the pointer moves from the recipient chip into the popover**, and message history Escape handling no longer cancels an unrelated reply draft.
- **Terminal option changes no longer recreate the live xterm session**, preserving its WebSocket-bound input and resize behavior.
- **Deleted groups no longer leave stale Group Space memory bindings that interfere with synchronization.**

### Tests
- Expanded backend and frontend coverage for Peer Insight validation and projection, bootstrap takeover gating, ChatGPT browser delivery ambiguity and retry boundaries, Linux projected-browser isolation, Grok session reuse and rotation, composer history navigation, recipient popovers, quality workflow contracts, packaging, and Windows PTY smoke behavior.

## [0.4.31] — 2026-07-12

### Added
- **Actor environment variables now have a dedicated management surface** with masked configured keys, staged add/update/remove operations, batch paste, undo, and explicit clear-all handling.
- **Exited PTY sessions retain bounded terminal snapshots**, allowing terminal tail and history diagnostics to remain available after an actor stops or exits.

### Changed
- **PTY lifecycle operations are coordinated across actor, group, and global start/stop paths**, reducing duplicate sessions and start/stop races while preserving concurrency between unrelated groups.
- **Codex PTY state follows the terminal command when profiles, provider overrides, OSS mode, or local-provider flags make app-server state incomplete**. Grok Build and OpenCode default launches now include their autonomous execution flags.
- **Runtime and Group Bridge documentation is easier to navigate**, with dedicated guides, a generated release hub, a standards index, and refreshed CCCC branding assets.

### Fixed
- **Derived ledger indexes recover from corruption at every indexed read boundary**, rebuilding from the append-only ledger after explicit `SQLITE_CORRUPT` or `SQLITE_NOTADB` failures without masking lock, permission, or unrelated database errors.
- **Long Web chat histories preserve the user's visual anchor more reliably** while older messages are prepended and virtualized rows are remeasured.
- **Actor configuration keeps unfinished environment-variable drafts when switching advanced tabs**, refreshes configured keys across actor/edit sessions, and disables destructive clearing when key metadata cannot be loaded.
- **Terminal output is drained and preserved more reliably during fast exits and shutdown**, including Windows ConPTY sessions, with clearer exited-session diagnostics.
- **Agent mention suggestions prioritize concrete actors before broad recipient tokens**, making direct recipients easier to select.

### Tests
- Expanded backend and frontend coverage for PTY lifecycle concurrency, exited-session snapshots, Windows output draining, runtime-state inference, ledger-index corruption recovery, actor environment-variable drafts, Web history prepend compensation, and mention ordering.

## [0.4.30] — 2026-07-03

### Added
- **Slash skill commands can now dispatch as hidden agent turns**, letting users invoke active CCCC skills from the Web composer while keeping the agent-facing execution prompt out of the visible chat transcript.
- **Cross-group messages now carry receipt anchors for better reply continuity**, so replies from the source group can thread back to the remote message when CCCC has a recorded destination event.

### Changed
- **NotebookLM-backed workspaces and MCP setup are more robust**, with a refreshed vendored NotebookLM provider, stronger auth/session handling, better artifact/source/research support, and clearer MCP setup behavior.
- **Group Copy packaging is easier to use from Web and daemon clients**, including file-backed upload/preview flows and stricter package-size and input validation.
- **The Feishu IM bridge has been split into focused adapter modules**, making message, attachment, webhook, reaction, identity, and websocket behavior easier to test and maintain.
- **`@` in the Web composer is now treated as name completion only**. Message routing follows the explicit recipient/group controls instead of silently changing delivery just because a name was mentioned in the text.

### Fixed
- **Web chat scrolling and group switching are more stable**, including virtualized history anchoring, scroll restore, stale request handling, and actor/context refresh behavior.
- **Agent state updates return clearer confirmation after writes**, while preserving runtime-home isolation and guarding malformed hygiene metadata.
- **Cross-group send, slash skill dispatch, and remote receipt projection are idempotent across retries**, preventing duplicate hidden turns, duplicate target-group messages, and duplicate cross-group receipt anchors.

### Tests
- Added and updated coverage for NotebookLM provider scaffolding, MCP setup, Feishu adapter modules, Group Copy flows, Web chat scrolling, request routing, agent state confirmation, slash skill dispatch, cross-group reply routing, receipt hydration, and retry idempotency.

## [0.4.29] — 2026-06-24

### Added
- **Group Bridge became a first-class collaboration surface**, allowing trusted CCCC groups to exchange explicit cross-group messages, send attachments, and grant remote Messages, Read, or Full access.
- **Remote MCP tools are available for trusted groups**, including repository/context inspection for Read access and repository mutation or command execution for Full access.
- **The runtime catalog expanded** with first-class entries for Devin CLI, Kiro CLI, GitHub Copilot CLI, Antigravity CLI, Kilo Code CLI, and Cursor CLI.

### Changed
- **The Web UI treats remote groups as explicit recipients**, with clearer remote-group identifiers, improved composer recipient behavior, and a reorganized Group Bridge settings surface.
- **MCP guidance and repository search were tightened** so agents receive clearer send/reply guidance and more precise local or remote repository inspection tools.
- **Group Bridge and runtime documentation were promoted in the public docs**, including clearer Messages / Read / Full access-level explanations.

### Fixed
- **IM bridge and Web runtime behavior received a broad reliability pass**, including DingTalk media/reaction handling, bridge subprocess environment cleanup, stream-close handling, and cache invalidation after writes.
- **Cross-group send failures are surfaced as failures instead of successful sends**, making remote delivery state easier to trust.

### Tests
- Added and updated coverage for Group Bridge pairing, routing, remote delivery, remote MCP access, attachment transfer, reply relay behavior, runtime setup, repository search, IM bridge lifecycle, Web cache invalidation, and composer recipient behavior.

## [0.4.28] — 2026-06-18

### Changed
- **Local ASR maintenance is easier to understand**. Voice Secretary local ASR status now reports installed/latest sherpa-onnx versions, update availability, update errors, and artifact source details so users can tell when local speech components should be refreshed.
- **Neovate is no longer listed as a formal CCCC runtime**. The dedicated runtime, MCP setup path, Web metadata, docs, and logo asset have been removed; unsupported CLIs can still be wired through `custom`.

### Fixed
- **Local ASR model updates preserve the last verified install on failure**, so a failed download or replacement does not disable an already-ready model.
- **Web terminals suppress terminal-generated color/device query responses** that could otherwise appear as stray text in the input path with newer CLI/runtime combinations.
- **Fresh context reads now have deterministic cache-test coverage**, reducing CI flakes around stale in-flight context requests.

## [0.4.27] — 2026-06-15

### Added
- **Agents can now suggest the user's next message** by attaching `suggested_user_message` when sending or replying to the user. CCCC Web shows the suggestion as editable gray prefill text in the composer; the user can accept it with Tab or the inline suggestion button, edit it, or ignore it.
- **The suggested-message field is available through daemon messaging, Web messaging, and MCP messaging APIs**, with focused safeguards so suggestions are only surfaced for the active user-facing composer context.
- **ChatGPT Web Model delivery now includes a lightweight app-permission hint** when a browser-delivered message appears to be waiting on ChatGPT-side app approval.

### Changed
- **ChatGPT Web Model setup has been reorganized around the real setup order**: configure Web Access, create a ChatGPT Web Model actor in the target group, sign in to ChatGPT, connect the MCP app, then save an explicit delivery target.
- **ChatGPT delivery targets are now explicit and easier to reason about**. CCCC can bind to a saved conversation URL, use the current inspected ChatGPT chat when the user saves it, or start a new chat on the next delivery and bind it once ChatGPT creates the final `/c/...` URL.
- **Automatic ChatGPT page refresh recovery is disabled by default**. The legacy refresh mechanism remains available through `CCCC_WEB_MODEL_BROWSER_AUTO_RELOAD=1` for fragile browser sessions.
- **CCCC no longer tries to automate ChatGPT app permission approval clicks**. Users should approve the CCCC app in ChatGPT, preferably with ChatGPT's "Always allow" option when they trust the local connector.
- **Legacy `## @pet` help blocks are treated as preserved legacy content**, not as an active assistant prompt surface.
- **Unsupported internal actors are skipped during group start/autostart**, preventing stale internal runtime records from being launched.

### Removed
- **PET and WebPet have been removed** from the daemon, MCP tool surface, Web UI, settings, release workflow, and generated Web assets. Voice Secretary remains the supported built-in assistant.
- **PET-specific local review, task proposal, reminder, context refresh, WebPet animation, and PET settings surfaces are no longer active product paths**.

### Fixed
- **Starting a new ChatGPT chat on next delivery now reports and persists the final bound conversation more reliably** after the first browser-delivered prompt.
- **ChatGPT target setup no longer treats diagnostic browser history as a saved delivery target**. A `last_tab_url` is informational only until the user saves a target.
- **Suggested next-message prompts no longer reappear after a newer user reply**, even when the chat view is filtered or showing a jump-to window.
- **Suggested next-message prompts are hidden when the composer is routed to another group**, preventing an agent-proposed reply for one group from being sent to another.

### Tests
- Added and updated coverage for PET removal boundaries, legacy help parsing, ChatGPT target drafting, browser recovery behavior, app-permission hints, new-chat binding, suggested-message contracts, and composer suggestion freshness/routing.

## [0.4.26] — 2026-06-10

### Added
- **First-class local memory daemon operations** expose search, read, write, profile, and health checks on top of CCCC's local ReMe-backed memory store.
- **Read-only terminal viewing** supports viewer-mode attaches without granting or stealing terminal write control.

### Changed
- **Web terminal sessions now preserve raw PTY output across attach and reconnect**, including byte-cursor replay, better viewer/control separation, and safer control takeover behavior.
- **Group sends no longer get blocked just because the Web UI currently sees no running actor**, allowing stopped groups to wake through the server-side send path instead of failing early in the browser.
- **Terminal transcript rendering is more accurate for wide CJK/fullwidth characters and alternate-screen TUIs**, making terminal tails and diagnostics easier to read.

### Fixed
- **Read-only exhibit terminal access can no longer take over a live PTY writer**, so public viewers cannot deny control to an active operator.
- **Changing Web theme or terminal scrollback no longer recreates the live xterm instance**, preventing terminal input/resize from silently detaching until reconnect.
- **Windows ConPTY installs now avoid the newly regressed pywinpty 3.0.4 release** while keeping the previously verified 3.0.3 path available.
- **Ledger index catch-up is serialized to avoid SQLite writer-lock failures** during concurrent ledger tail/search and append-index activity.
- **Headless Codex and Claude session shutdown now waits briefly for worker threads**, reducing stale runtime threads after stop/restart flows.
- **Reply uploads now reject invalid default recipients with a clear validation error** instead of creating a misleading send result.
- **Task reference chips have stronger dark-mode contrast**, and Web chat follow mode avoids forcing the bottom while the user is browsing detached history.
- **Foreman actors can remove peer actors through the expected management path**, matching the documented permission model.

### Tests
- Added and updated coverage for terminal attach modes, reconnect cursors, raw PTY replay helpers, read-only Web terminal access, runtime thread cleanup, local memory operations, ledger index locking, group send lifecycle projection, reply upload validation, terminal transcript rendering, and related Web typecheck paths.

## [0.4.25] — 2026-06-04

### Changed
- **The Web UI background no longer runs continuous decorative blob animations while idle**, reducing baseline GPU work and improving responsiveness on older desktops and integrated GPUs.

### Tests
- Validated the Web typecheck and production build after the background rendering change.

## [0.4.24] — 2026-06-04

### Added
- **Grok Build runtime support** is available across runtime detection, actor creation/editing, CLI setup, daemon runtime metadata, MCP setup checks, Web runtime selectors, runtime logos, and tests.
- **Reset group** is available from Web and CLI for creating a clean replacement group without manually deleting and recreating the group.

### Changed
- **MCP stdio framing now follows the client's inbound framing**, improving compatibility with plain newline-JSON MCP clients while keeping Content-Length framing for clients that use it.
- **Reset group preserves high-effort group configuration** such as actors, project scopes, stored secrets, and automation rules/settings, while intentionally leaving message history, memory, context, runtime sessions, and provider state behind.
- **The Web reset/delete group controls use a consistent tooltip style**, with reset guidance moved out of the modal footer into contextual hover help.

### Fixed
- **`cccc attach .` and `cccc group use` now resolve CLI paths before crossing the daemon boundary**, so running them from a project console no longer depends on the daemon's current working directory.
- **Web attach requests reject relative paths with a clear error**, avoiding accidental interpretation relative to `CCCC_HOME` or the daemon process directory.

### Tests
- Added and updated coverage for Grok runtime defaults and MCP setup, MCP stdio framing, reset group behavior and permissions, CLI active-group handling after reset, and attach path resolution through CLI and Web routes.

## [0.4.23] — 2026-06-01

### Changed
- **Web chat history now uses a single chronological search contract** for initial tails and older-history pagination, so the latest message window and follow-up history loads connect in normal conversation order.
- **NotebookLM work notebook sync is explicit by default**: plain `context_sync` no longer uploads repeated internal context snapshots into the work notebook.
- **Group Space source and artifact lists can use cached remote snapshots**, reducing routine NotebookLM provider calls while keeping explicit fresh reads available.
- **Automation nudge scans are throttled per group**, lowering repeated obligation-scan load without changing configured nudge windows.
- **Daemon logging is quieter for HTTP and NotebookLM provider internals**, making debug logs easier to read.

### Fixed
- **Ledger history recovery is more robust** when the sqlite ledger index becomes stale or incomplete while the append-only ledger still contains the messages.
- **Full event-id lookups can fall back to the ledger** after an index miss instead of treating the event as absent.
- **Windows ConPTY sessions now drain final output from fast-exiting commands**, fixing cases where quick commands appeared to emit only terminal control sequences.
- **Copy Groups zip downloads now use Unicode-safe download headers** with an ASCII fallback and `filename*` value.
- **Stale Group Space jobs left running by an earlier daemon** are reconciled into a failed state with a clear stale-job reason.

### Tests
- Added coverage for ledger index repair, chat history ordering and pagination, Copy Groups Unicode download headers, NotebookLM/Group Space cached lists and stale job reconciliation, automation nudge throttling, and Windows ConPTY fast-exit output draining.

## [0.4.22] — 2026-05-29

### Added
- **Accessible actor profile listing** lets non-admin users see global profiles and their own user-scoped profiles through one server-enforced view, making profile selection simpler without exposing other users' private profiles.
- **Image attachment hover previews** in the chat composer show a bounded preview before sending supported image files.
- **Persistent DingTalk conversation routing** keeps recent reply webhook and 1:1/group routing metadata across bridge restarts.

### Changed
- **Delivered runtime messages are now marked read by default** after successful PTY delivery, keeping actor unread state aligned with what has already been handed to the runtime. Existing explicit `auto_mark_on_delivery=false` settings are still respected.
- **Codex command normalization now sees the daemon environment**, so daemon/Docker-level `OPENAI_BASE_URL` and related environment values can affect Codex launch config without being repeated per actor. Actor-specific environment still takes precedence.
- **Hermes PTY actors now receive safer terminal defaults** for the TUI launch path while preserving explicit user overrides.

### Fixed
- **Codex app-server authentication failures** are detected from 401 stderr output and recorded as non-resumable runtime session state instead of leaving stale resume metadata looking usable.
- **DingTalk 1:1 reply fallback** now uses DingTalk's one-to-one API even when the conversation id looks like a group-style `cid`, reducing failed replies after webhook expiry.

### Tests
- Added coverage for Codex auth-failure session state, DingTalk conversation persistence and routing, Codex daemon environment command normalization, Hermes PTY environment defaults, delivery auto-read defaults and explicit opt-out behavior, actor profile accessible views, and composer image preview positioning.

## [0.4.21] — 2026-05-25

### Added
- **OpenCode runtime support** is now available across actor creation/editing, runtime profiles, CLI runtime choices, setup diagnostics, runtime detection, Web runtime metadata, and Web runtime avatars.
- **OpenCode MCP runtime injection** configures CCCC's MCP server through OpenCode runtime environment at actor launch time, avoiding global OpenCode config edits.
- **New Session control for Claude and Codex actors** in the Web actor detail panel starts a fresh runtime session with the same actor settings after confirmation.

### Changed
- **Codex Docker endpoint configuration** now maps `OPENAI_BASE_URL` to Codex CLI's `openai_base_url` runtime config when Codex actors start, covering both PTY and app-server backed launch paths.
- **Runtime selection in actor configuration** is searchable, making the full supported runtime list easier to discover.
- **Docker docs and `.env` examples** now document `OPENAI_BASE_URL` as CCCC's compatibility entry for Codex custom endpoints.

### Fixed
- Fixed Docker/Compose Codex deployments only honoring `OPENAI_API_KEY` while ignoring custom `OPENAI_BASE_URL` endpoints.
- Fixed the operator path for stale or unwanted Claude/Codex resume metadata by adding an explicit Web action that clears CCCC's saved session metadata and starts fresh without deleting provider-side history.

### Tests
- Added coverage for OpenCode runtime/MCP setup, Codex base URL config injection, Web/daemon New Session behavior, unsupported runtime rejection, and related Windows diagnostics.

## [0.4.20] — 2026-05-22

### Added
- **Voice Secretary recording diagnostics** now report clearer stop reasons for browser and local ASR paths, including microphone track endings, muted tracks, local ASR websocket failures, backend errors, and audio-context interruptions.
- **Voice Secretary document refresh fallback** now detects external document changes while the Doc panel is open by polling document metadata and loading full content only when the active document revision changes.
- **Message request lanes and chat diagnostics** add better isolation and evidence for chat send/reply flows, improving durability around concurrent message requests and short-circuit failures.
- **Actor configuration modal unification** replaces the separate Add Actor modal with a shared add/edit surface, reducing UI drift between actor creation and editing.

### Changed
- **Local ASR and Browser ASR document-mode stop behavior** is now more consistent: stopping Local ASR can trigger the same final document-refinement path as Browser ASR without requiring a separate manual instruction.
- **Voice Secretary activity and transcript surfaces** are quieter and denser, focusing Activity on live/request/reply feedback while keeping document transcripts in the document workspace.
- **Voice Secretary document polling** now uses low-noise metadata-change detection instead of frequent full-content refreshes.
- **Web UI surfaces** were polished across modals, search, message bubbles, runtime details, sidebar items, typography, and markdown/code-block rendering.
- **Slash command filtering** now prioritizes command names over noisy short description matches.
- **Vite development proxying** now honors `CCCC_WEB_HOST` and `CCCC_WEB_PORT`, making local Web development less dependent on the default `127.0.0.1:8848`.

### Fixed
- Fixed Local ASR normal websocket closes being reported as unexpected recording failures after a successful document-mode stop/save.
- Fixed Voice Secretary final transcript spacing around ASCII punctuation and improved streaming/offline Sherpa worker shutdown and JSONL handling.
- Fixed no-op draft handling so empty or meaningless voice input is less likely to pollute composer output.
- Fixed composer send gating while group actors are still hydrating.
- Fixed several daemon messaging and ledger reliability issues, including lane isolation, reply idempotency, reverse lookup, compact-threshold behavior, and diagnostics for short-circuit message requests.
- Fixed MCP blob/file MIME guessing so Markdown attachments are reported as `text/markdown`.
- Fixed test isolation around remote access environment variables, IM startup process spawning, and pre-commit timeout handling.

### Tests
- Expanded coverage for Voice Secretary ASR, document finalization, service runtime behavior, chat diagnostics, message lanes, ledger indexing/segmentation, MCP attachment MIME handling, Web UI modal/composer behavior, slash command filtering, and Voice Secretary document polling support.

## [0.4.19] — 2026-05-19

### Fixed
- **PTY runtime resume recovery** now falls back to a fresh actor when a saved provider resume fails, while preserving durable fresh-session metadata for Claude and Gemini where explicit provider session IDs are supported.
- **Codex app-server backed PTY relaunches** now record fresh remote TUI thread ids after stale resume metadata falls back to a new thread, preventing repeated relaunch failures on the same invalid thread.
- **Windows actor restart behavior** now handles Codex command shims, app-server process-tree termination, and PTY terminal capability queries more reliably.
- **MCP runtime context recovery on Windows** can recover CCCC runtime identity from parent and ancestor process environments when the immediate MCP process environment is incomplete.

### Changed
- **Codex remote TUI startup and shutdown** now distinguish provider thread failures from observer disconnects, use bounded websocket shutdown, and avoid marking resume metadata failed when only the remote TUI surface exits.

### Tests
- Expanded coverage for Windows PTY query replies, Windows MCP context recovery, Codex app-server thread resume/fallback, remote TUI shutdown semantics, and PTY resume failure recovery across Claude, Gemini, and Codex.

## [0.4.18] — 2026-05-18

### Added
- **Hermes runtime support** across CLI, daemon IPC, actor startup, MCP setup, runtime selectors, Web runtime display, and tests. Hermes uses the selected user Hermes home/profile, with explicit `HERMES_HOME` respected as a normal user override.
- **Hermes runtime diagnostics and setup commands**, including status, prepare, and MCP test operations that validate the Hermes CLI, auth/config state, launch readiness, and actor-scoped CCCC MCP environment placeholders.
- **Daemon-owned Voice Secretary recording leases** so browser recording is guarded across tabs, browsers, and devices with TTL-based recovery.
- **View-aware Voice Secretary state and document content APIs** so the Web workspace can load compact status snapshots or document content explicitly instead of over-fetching full assistant state.
- **Codex app thread resume/start support** for app-server backed sessions, giving Codex runtime sessions a clearer provider thread lifecycle.

### Changed
- **Voice Secretary ASR and document flow** now emits final ASR text, merges CJK transcript chunks more naturally, and uses tighter notification cursors so fresh input is delivered without stale or duplicate nudges.
- **Codex and runtime session restart behavior** is more conservative around observer disconnects, bootstrap-control failures, explicit fresh-session requests, and stale provider session metadata.
- **Web chat synchronization** now uses a shared SSE connection registry, better request freshness guards, and composer-state recovery after failed sends.
- **Runtime avatars** now treat provider logos as branded assets on a stable light logo plate; ChatGPT Web Model reuses the Codex logo and Hermes has a dedicated logo asset.
- **Voice Secretary Web surfaces** have a quieter activity stream, clearer document loading, and less transient process noise.

### Fixed
- Fixed projected browser launch compatibility on macOS.
- Fixed Codex PTY actors being stopped accidentally when an observer-side connection closes.
- Fixed Codex restart/session edge cases that could leave app-server state, PTY state, or saved session metadata out of sync.
- Fixed unnecessary slash-command refresh work after formal event updates.
- Fixed IM sender identity and mention propagation paths, with additional WeCom adapter hardening.

## [0.4.17] — 2026-05-14

### Added
- **Codex PTY app-server state source** for interactive Codex actors. Codex can now keep a PTY surface for the user while CCCC derives runtime activity from Codex app-server events instead of relying only on terminal text heuristics.
- **Runtime state source controls** across daemon, CLI, Web API, and actor contracts, currently scoped to Codex PTY actors that opt into app-server-backed state.
- **WeCom media bridging improvements**, including outbound file/media upload through the WeCom AI Bot WebSocket chunk protocol and active outbound sends when no callback reply handle is available.

### Changed
- **Codex PTY lifecycle handling** was tightened so remote TUI exit stops the backing app-server session, disabled actors project as stopped even if stale runtime state remains, and app-server-backed PTY actors avoid duplicate bootstrap queuing.
- **PTY activity detection** was split into reusable terminal-state helpers with better Claude prompt/working detection and safer Codex prompt-versus-working ordering.
- **Runtime dock and actor list state** now treat app-server-backed Codex PTY actors like structured runtime sessions for activity rings while preserving their PTY runner identity for terminal access.
- **Chat scrolling behavior** now clears stale scroll affordances more reliably when the user is already at the bottom or jumps to a specific message.

### Fixed
- Fixed Codex PTY state false-idle cases where an older prompt line could override a newer visible `Working (...)` banner.
- Fixed app-server-backed Codex PTY tests so CI does not depend on the runner having the Codex CLI installed.
- Fixed disabled actor projections that could still appear active when stale headless/app-server state existed.
- Fixed runtime avatar rendering for Claude by using an inline Claude logo where the packaged runtime logo path is not appropriate.

## [0.4.16] — 2026-05-13

### Added
- **Durable runtime session resume state** for supported provider runtimes. CCCC now stores provider session metadata under each group so actors can relaunch into the same Claude, Codex, or Gemini session when the runtime supports explicit resume.
- **PTY runtime resume support** for Claude, Codex, and Gemini with provider-specific session capture: generated explicit session IDs for Claude/Gemini, Codex `/status` session detection, stale-resume fallback, and safeguards against PTY/headless session mix-ups.
- **Headless runtime session metadata** for Claude and Codex app sessions, including provider session/thread recording and guarded native-resume handling where supported.

### Changed
- **Actor terminal connection handling** was extracted into a reusable hook, reducing AgentTab complexity and making PTY attach, reconnect, terminal signals, and runtime transitions easier to maintain.
- **Runtime state synchronization in Web** now uses one unified actor snapshot path for ordinary actors and built-in runtime actors, while `actor.activity` updates merge into both stores. Runtime dock state is less likely to appear stale until a manual page refresh.
- **Composer and Voice Secretary UI behavior** were tightened around cross-group recipients, mobile/voice layout, live transcript preview behavior, and attachment/action plumbing.
- **MCP install and runtime startup checks** were hardened so already-installed runtime MCP configurations are handled more predictably during actor startup.

### Fixed
- Fixed runtime dock desynchronization where an actor could be running in the daemon but still appear stopped in the Web UI until refresh.
- Fixed noisy terminal attach loops when switching between PTY and headless actors, including repeated `terminal attach is only available for PTY actors` messages.
- Fixed stale or rejected runtime resume metadata so failed provider resume attempts fall back to fresh starts and do not poison subsequent launches.
- Fixed Copy Groups export so runtime session metadata remains excluded from copied group packages.
- Fixed built-in assistant startup/profile synchronization so PET and Voice Secretary use their own configuration instead of inheriting foreman runtime details.

## [0.4.15] — 2026-05-10

### Added
- **Copy Groups** export/import for durable group duplication, migration, and backup. Copy packages include group ledger, actors, memory, attachments, automation, and durable settings while excluding workspace files, live credentials, browser sessions, caches, and runtime state.
- **Capability Center lifecycle management** for discovering, importing, enabling, hiding, removing, and inspecting skills, MCP toolpacks, and capability packs from one Web surface.
- **Slash command support for capability workflows**, including `/install` routing through the CCCC capability registry and capability-backed slash command discovery in chat.
- **VNC-backed projected browser viewing** for CCCC-owned Xvfb browser sessions, with noVNC integration and CDP screencast fallback when VNC is unavailable.

### Changed
- **Group blueprints/templates were replaced by Copy Groups** as the supported group copy/migration path.
- **ChatGPT Web Model delivery** now distinguishes submitted, ambiguous, pending, and failed delivery states more explicitly, avoids automatically resending previously failed batches, and exposes clearer user-message delivery status.
- **Projected browser surfaces** now separate visual viewing from CDP automation more cleanly. VNC is used only for CCCC-owned displays, while inherited host desktops stay on the safer CDP fallback path.
- **Capability overview and source management** were optimized with lighter overview requests, kind counts, source-instance deletion, SkillsMP deduplication, and fewer expensive aggregation calls from list-only UI surfaces.
- **Web composer and settings behavior** were tightened around slash commands, group selection, recipient persistence, markdown code block rendering, and settings initialization.

### Fixed
- Fixed capability mutation APIs so a failed `capability.changed` notification no longer makes an already persisted enable/visibility change appear to fail.
- Fixed install/reinstall flows where a capability could remain hidden from slash surfaces after being installed again.
- Fixed GitHub capability source instance grouping so root-level skills from different refs remain distinct.
- Fixed Web readiness timeouts on slower machines by making the Web child readiness window less brittle.
- Fixed projected browser VNC safety so CCCC does not expose an inherited local desktop display through noVNC.
- Fixed Markdown code block rendering that could wrap CCCC's code block UI inside redundant nested `<pre><code>` containers.

## [0.4.14] — 2026-05-07

### Added
- **Session-scoped No-MCP advisory groundwork** for future web agents that cannot attach a CCCC MCP connector, with read-only project context, bounded resource access, and idempotent advisory-message return.
- **Localized ChatGPT Web Model settings** in English, Simplified Chinese, and Japanese, under a provider-scoped Web Models i18n structure that leaves room for future web-model providers.

### Changed
- **ChatGPT Web Model setup documentation** now follows the current ChatGPT Apps/Connectors flow, including public HTTPS tunnel guidance, the fields to fill, the `No Auth` MCP configuration, and a note that exact ChatGPT menu names may vary by plan and workspace.
- **GPT-5.x / GPT-5.x Pro messaging** now clearly positions MCP-capable GPT-5.x ChatGPT sessions as the supported local-development path, while documenting GPT-5.x Pro as advisory-only because it cannot reliably access CCCC MCP or local resources.
- **ChatGPT Web Model browser status handling** now uses cheaper cached status for routine reads and reserves live browser inspection for explicit actions such as opening the surface or binding the current ChatGPT tab.
- **Composer recipients** are preserved per group for normal sends and restored after reply flows, reducing repeated recipient selection without leaking recipients across groups.

### Fixed
- Fixed ChatGPT Web Model setup/open/bind flows that could show stale or inactive browser state after opening the global setup surface or binding the current tab.
- Fixed Web Model settings copy and i18n structure that treated all future Web Model providers as if they were ChatGPT-specific.
- Fixed release and setup documentation that still implied a No-MCP fallback could make GPT-5.x Pro a reliable local runtime.

## [0.4.13] — 2026-05-04

### Added
- **ChatGPT Web Model runtime** for GPT-5.x ChatGPT web sessions, including connector setup, browser delivery, target-chat binding, and runtime panel visibility.
- **Remote CCCC MCP local-development tools** for ChatGPT Web Model actors: repo reads/edits, Codex-style patching, shell/exec, git, and file attachment send/read paths.
- **`cccc_code_exec` code mode** for higher-throughput Web Model work loops, with nested MCP tool orchestration, tool discovery helpers, common work loops, and actor-scoped cells.
- **Voice Secretary local ASR stack** with Sherpa ONNX streaming/final recognition, speaker diarization, model manifest handling, and local cache controls.
- **ChatGPT Web Model health snapshot** exposing derived browser, target, delivery, and recommended next-action state to Web UI and API callers.

### Changed
- **ChatGPT browser delivery** now uses the daemon-managed projected browser session by default, records stronger submission evidence, avoids duplicate pending new-chat delivery, and keeps setup/runtime surfaces on one shared ChatGPT browser profile.
- **Web Model setup** was simplified around one ChatGPT Web Model actor per CCCC instance, a single MCP URL, and clearer ChatGPT account/target-chat controls.
- **MCP help and toolspecs** now better explain common Web Model loops, attachments, turn completion, and when to use `cccc_code_exec` versus direct tools.
- **Voice Secretary Ask/Document/Prompt flows** were tightened after the ASR work so live transcript previews, document transcripts, Ask replies, and composer draft submissions stay separated.
- **README and docs** now describe GPT-5.x ChatGPT Web Model as the full local-development path, while GPT-5.x Pro is documented as review/advice-only because current ChatGPT Pro sessions cannot use third-party MCP with full local access.

### Fixed
- Fixed ChatGPT prompt submission cases where inserted text could be mistaken for successful delivery without proof that ChatGPT actually accepted the prompt.
- Fixed pending new-chat binding so already-submitted events are not resent while waiting for ChatGPT to expose the `/c/...` conversation URL.
- Fixed stale Web Model auto-confirm watchers and tightened connector/runtime gating for local-power MCP tools.
- Fixed internal actors, including Voice Secretary, from accidentally being counted as or converted into ChatGPT Web Model actors.
- Fixed Docker Node.js installation so image builds include `npm`, and suppressed noisy managed-node deprecation warnings.
- Fixed Voice Secretary ASR model/status cache edge cases and transcript display regressions.

## [0.4.12] — 2026-04-23

### Added
- **Voice Secretary workspace** with repository-backed markdown documents, Document/Ask/Prompt modes, request history, transcript feedback, document archive/download actions, and dedicated assistant reporting paths.
- **Built-in assistant controls** in the chat composer for PET and Voice Secretary, plus a dedicated assistant settings surface with larger prompt editors.
- **Daemon-owned tracked delegation** with task/message linkage, idempotency hardening, and task chip projection in chat messages.
- **`cccc update` command** with install-source detection.

### Changed
- **Voice Secretary input handling** now routes stable transcript/request data through dedicated assistant surfaces instead of noisy chat-style JSON notifications.
- **Headless delivery and inbound rendering** were tightened for Codex and Claude, including clearer sender/recipient context and safer reply routing.
- **Runtime Dock state projection** was polished so PTY/headless actors and built-in assistants expose clearer idle, active, and stopped states.
- **Web workspace and settings UI** received broad composer, modal, assistant, capability, automation, copy, and markdown rendering polish.
- **Collaboration follow-up settings** were renamed and regrouped around operator-facing behavior instead of internal automation terminology.

### Fixed
- Fixed partial-failure retry handling for tracked delegation so retries do not duplicate tasks after message-send failures.
- Fixed Voice Secretary prompt-refine, Ask reply, idle-review, and document routing edge cases.
- Fixed headless reply recipient routing for ambiguous sender/source contexts.
- Fixed user message bubble background regression after text-color unification.
- Fixed actor secret placeholder examples for Codex and Claude Code so the UI no longer suggests ineffective OpenAI environment variables for Codex.
- Fixed WeCom response URL fallback behavior for streaming and media replies.

## [0.4.11] — 2026-04-11

### Added
- **Weixin bridge now uses the Python `wechatbot-sdk` integration** instead of the previous packaged Node.js sidecar, reducing bundled bridge assets and keeping Weixin login, inbound, media, and outbound behavior inside the Python adapter stack.
- **Weixin subscription guidance in Web settings**: after Weixin login, the IM Bridge panel now explicitly explains the `/subscribe` and Pending Requests flow, including separate guidance for unconfigured, stopped, already-bound, and ready-to-subscribe states.
- **Runtime Dock ring tone coverage** extracted into a dedicated helper so PTY and headless actors share clearer `stopped`, `ready`, `queued`, `active`, and `attention` state mapping.
- **Mention suggestion labels in chat composer** now show actor display labels with secondary IDs where useful, and the mention preview can be closed with Escape.

### Changed
- **Weixin packaging was simplified** by removing the Node sidecar packages and packaged `.mjs` resources; `wechatbot-sdk>=0.2.0` is now the Python dependency for the Weixin path.
- **Headless streaming reconciliation** was tightened so pending placeholders, canonical reply sessions, stream-id promotion, and terminal reply phases are less likely to reset or regress after final replies.
- **Runtime state projection** now writes stopped actor entries to the ledger when actors disappear from runtime snapshots, helping the Web clear stale working halos and live indicators.
- **Actor edit modal synchronization** was cleaned up so profile-backed actors and custom actors open with settings that better match their current stored configuration.
- **Web group runtime updates** now use SSE/runtime projections more consistently, reducing sidebar state drift after refreshes or lifecycle changes.

### Fixed
- Fixed CLI daemon fallback behavior so daemon rejections are not incorrectly treated as permission to fall back to local mutations.
- Fixed Weixin outbound/context-token handling so cached SDK context can be rehydrated into the running bot and outbound readiness survives bridge restarts more reliably.
- Fixed Weixin IM configuration canonicalization for empty and legacy account fields, with additional route and adapter coverage.
- Fixed missing visibility for `actor.activity` ledger append failures by logging append errors instead of silently swallowing them.
- Fixed EventKind documentation parity gaps by adding internal contract coverage.
- Fixed a bare Chinese placeholder in the Weixin settings panel by moving it into the English, Chinese, and Japanese locale files.

## [0.4.10] — 2026-04-10

### Added
- **Claude headless runtime support** alongside the generalized headless streaming pipeline, enabling structured headless sessions beyond Codex.
- **Runtime Dock and live trace surfaces in Web**: richer headless previews, compact activity timelines, grouped runtime inspectors, and better runtime state projection across chat and actor views.
- **Headless runtime plumbing and test coverage**: cache/projection helpers, broader coverage for headless events, runtime startup, Web actor routes, and Windows PTY behavior.
- **Weixin sidecar support refreshed** with expanded IM bridge adapter-level validation.

### Changed
- **Headless delivery architecture** generalized from Codex-specific to a shared headless model used consistently across daemon, Web, and MCP surfaces.
- **Web chat and runtime UX** significantly refined: message reconciliation, activity persistence, runtime previews, composer behavior, per-message identity rendering, and group runtime controls.
- **Workspace and presentation flows** streamlined through enhanced browser/presentation handling and more resilient scope attachment behavior.
- **CI and release verification** strengthened with longer timeout coverage, `pytest-timeout` in smoke paths, and tighter release workflow checks.

### Fixed
- Fixed multiple **headless reply and streaming lifecycle regressions**, including fallback flow errors, message identity drift, canonical-reply reconciliation, and startup-state mismatches.
- Fixed **missed headless injection for automation-generated `system.notify` events** — automation-triggered notifications now reach running headless agents instead of only landing in the inbox.
- Fixed **PTY teardown hardening**, unread/index parity edge cases, and additional delivery flow stabilization.
- Fixed **Web chat rendering regressions**: lost avatars, unstable activity bubbles, stale runtime preview state, and composer alignment under text scaling.
- Fixed **group start/pause button UI not updating** — `setGroupDoc` now syncs `runtime_status.lifecycle_state` immediately, and `refreshGroups` patches `runtime_status` and `running` from server meta so stale local state no longer overrides the authoritative status.
- Fixed **Windows PTY wake-path locking** problems and related test instability.
- Fixed **IM integration reliability**: DingTalk mention handling, Weixin sidecar SDK pinning, and adapter behavior.

## [0.4.9] — 2026-04-05

### Added
- **WeChat (Weixin) IM bridge**: Node.js sidecar, CLI login/logout, QR-code auth in Web UI, and daemon routes for bridge lifecycle, following the same bind-key authorization model as other adapters.
- **Text-size accessibility control**: three-tier scale selector (90% / 100% / 125%) persisted per-browser. System-theme icon changed to a display icon; mobile menu now cycles light → dark → system.
- **Async result contract**: formal `async_result` IPC signaling (accepted/completed/queued) across daemon actor operations.
- **Assistive-jobs layer**: explicit pet review and profile job kinds requiring verified completion before marking done.

### Changed
- **Actor launch pipeline unified**: add/update/lifecycle/runtime operations now share one resolution path with consistent async-result semantics; group start/stop reliably awaits per-actor results.
- **Pet runtime tracks group settings**: desktop-pet enablement syncs with group-settings changes.
- **Web Pet task advisor is local-first**: local evidence evaluation before surfacing proposals, reducing speculative noise.
- **Presentation viewer** gained inline web-preview support, topic-aware slide navigation, and split-layout mode for simultaneous conversation and viewing.
- **Group sidebar** extracted into a standalone component with optimized chunk splitting.
- **MCP dynamic capability tools** reflect real-time actor state.

### Fixed
- Fixed idle-standup suppression and silence-activity filters to stay quiet when there is genuinely nothing to act on.
- Fixed runtime visibility controls so peer and pet tabs show/hide based on actor composition.
- Fixed context sync and group-space writeback to distinguish accepted vs. completed status.
- Fixed automation snippet catalog separation so built-in overrides are distinct from user-authored rules.

## [0.4.8] — 2026-03-30

### Added
- **Windows-friendly env snippet support** in the Web secret editor: `set KEY=VALUE` and `$env:KEY="VALUE"` forms accepted alongside Unix-style entries.
- **Terminal-derived working state** exposed in the actor list for richer runtime visibility.
- **Modularized Web API services** for a cleaner frontend integration layer.

### Changed
- **Web Pet** substantially reworked: review scheduling, reminder generation, decision handling, and task proposals are more reliable and less noisy.
- **Actor startup** gained stronger runtime preflight checks and clearer daemon transport diagnostics.
- **Peer-created MCP tasks** now default to self-assignment instead of unassigned.
- **Ledger and unread-index paths** made faster with reduced overhead.

### Fixed
- Fixed projected browser session reliability for embedded views and NotebookLM/Google auth flows.
- Fixed task status and update flows being fragile under rapid MCP task operations.
- Fixed Web-to-daemon messaging semantics and context/chat UI behavior after the Web API modularization.

## [0.4.7] — 2026-03-23

### Added
- **Presentation workspace**: slot-based presentation content managed through daemon, Web, and MCP, with a dedicated Chat Presentation rail and viewer flow.
- **Browser-backed presentation views**: interactive viewer lifecycle with refresh, fullscreen, replacement, and URL entry.
- **Presentation references in chat**: messages can point to a specific Presentation view with snapshot and compare support.
- **Web branding controls**: product name and logo asset configuration from the Web settings surface.

### Changed
- **Task state handling** in Web UI is more structured; task/context workflow logic is tighter.
- **MCP task update compatibility** improved so status changes are less fragile.
- **Default `cccc` entry path** now respects top-level `--host` / `--port` overrides throughout supervised Web startup and restart.
- **Kimi runtime defaults** updated to match the current preferred path.

### Fixed
- Fixed group/context/unread refresh behavior for better state coherence post-mutation.
- Fixed general message, panel, and console usability issues across the Web surface.

## [0.4.6] — 2026-03-19

### Added
- **WeCom IM bridge**: dedicated adapter, Web-side bridge settings, authentication/readiness behavior, and operator docs including a dedicated WeCom setup guide.
- **Built-in role presets**: first-wave roster (planner, implementer, reviewer, debugger, explorer) with a faster preset-application UI for common actor role starting points.

### Changed
- **Web context and actor route caching** made more deliberate with proper invalidation after writes, reducing stale readback after actor/context updates.
- **Prompt and help surface** tightened so startup guidance stays lean; richer guidance lives in the help/preset layers.
- **Web readiness checks** now tolerate `OSError` and `HTTPException` instead of surfacing brittle failure behavior.

### Fixed
- Fixed Windows shutdown cleanup for lingering process/lifecycle edge cases.
- Fixed cache invalidation after actor/context writes to prevent stale Web UI state.
- Fixed WeCom adapter startup and config flows.

## [0.4.5] — 2026-03-18

### Added
- **Web Pet panel**: task progress, smarter hints, direct jump to chat/task, and post-stop terminal output snippet after an agent ends a session.
- **Web health endpoint** made publicly reachable for external health checks and probing.
- **Supervised Web restart/apply flow** surfaced more clearly from the main `cccc` session.

### Changed
- **Desktop pet surface removed**: Web Pet is now the primary pet surface (previous Tauri-based implementation retired).
- **Web Access panel** better aligned with real operator goals: local-only, LAN/private, and externally exposed access postures are clearer.
- **POSIX background Python startup** now preserves the active virtualenv interpreter path instead of resolving to system Python.

### Fixed
- Fixed Windows Codex MCP setup to prefer a stable absolute `cccc` entrypoint and avoid false "already installed" detection.
- Fixed supervised Web child shutdown so Ctrl+C and restart flows behave predictably.
- Fixed fail-fast MCP startup checks to avoid over-blocking unrelated lifecycle flows.
- Fixed IM bridge child-process startup to follow the same safer background-process rules as the daemon/Web stack.

## [0.4.4] — 2026-03-16

### Changed
- **Group settings**: Guidance is now the default first-open tab, matching the visible tab order.
- **Settings terminology** now more clearly separates built-in automation from user-authored rules and snippets.
- **Delivery panel** simplified to the only user-facing behavior that remains: PTY delivery auto-advance of the read cursor.
- **Actor idle alerts** default to `0` (off) for new/default/reset paths without silently changing existing stored values.

### Removed
- **`min_interval_seconds`** removed from the Web settings UI (daemon/API compatibility preserved).

## [0.4.3] — 2026-03-15

### Added
- **User-scoped actor profiles** working end-to-end across daemon, Web, and MCP paths.
- **NotebookLM runtime guidance** injected into the help layer only when the relevant capability is actually active.

### Changed
- **Guidance stack re-layered**: startup prompt is slimmer; live capability guidance is in `cccc_help`; actor role notes are canonically stored in group help `@actor` blocks instead of leaking into working-state fields.
- **Task authority model tightened**: `task.restore` follows an archived-only precondition; peers can no longer mutate unassigned tasks outside their own scope.
- **`agent_state` semantics aligned** across docs, daemon behavior, MCP tooling, and Web expectations.
- **Group Space bind/unbind status** now tracks the current binding accurately without leaking stale sync residue after rebind cycles.
- **Runtime support surface narrowed** to runtimes CCCC can set up and operate reliably; standalone Web startup follows the same local-first binding model as the main CLI.

### Fixed
- Fixed blueprint export/import round-trips so portable fields survive a full cycle without divergence.
- Fixed Windows MCP reliability: runtime-context resolution and stdio/encoding robustness.
- Fixed DingTalk sender identity, revoke behavior, `@` targeting, and streaming fallback edge cases.
- Fixed Web settings, modal overflow, context presentation, and translation coverage gaps.
- Fixed global browser surfaces to default-scope users to relevant data, reducing machine-global noise for scoped users.

## [0.4.2] — 2026-02-22

### Added
- **IM key-based chat authorization**: dynamic bind-key authentication for IM bridges, replacing static trust with per-chat cryptographic binding. Includes `/bind` command, auto-subscribe on successful bind, pending approval management, and revoke semantics.
- **`cccc_im_bind` MCP tool**: programmatic chat authorization via the MCP surface.
- **Authorized chats Web UI**: view/manage bound IM chats and pending bind approvals from Settings → IM Bridge tab.
- **Bind key UI**: generate and display bind keys for chat authorization directly from Web settings.
- **Actor profiles system**: profile linking across daemon, Web, and MCP — including profile runtime, persistent store, and a dedicated Actor Profiles settings tab.
- **Remote access control plane**: remote daemon access with hardened IM revoke semantics for secure multi-node operation.
- **Telegram typing indicators**: typing action support with configurable throttling for more natural conversational UX.
- **IM authentication IPC documentation**: new standards doc covering IM auth IPC methods.

### Changed
- **IM display names**: prefer actor titles over raw actor IDs in IM-rendered messages for better readability.
- **Modal UX refinements**: extracted modal close handlers and adjusted inbox modal height for cleaner interaction.

### Fixed
- Fixed MCP message send incorrectly collapsing `None` recipients to empty list, breaking broadcast semantics.
- Fixed `authorized_at` timestamp handling in IM Web UI.
- Fixed IM KeyManager state not reloading from disk on each inbound poll, causing stale authorization data.
- Fixed docs incorrectly requiring post-bind `/subscribe` step (now handled automatically).

## [0.4.1] — 2026-02-20

### Added
- **Actor lifecycle event coverage**: daemon streaming now emits fuller actor/group lifecycle transitions for better observability and downstream automation hooks.
- **Secret safety UX upgrade**: actor secret keys now support masked previews in Web edit flows, improving operator confidence without exposing plaintext.
- **Branding assets refresh**: project logos were added and integrated into Web/README surfaces for consistent distribution identity.

### Changed
- **Automation idle semantics** were aligned with explicit group-state behavior, reducing ambiguity in scheduled reminder execution during `idle` mode.
- **Terminal safety hardening**: resize and related terminal maintenance paths were tightened to avoid unstable behavior in mixed runtime conditions.
- **Docs and onboarding** were updated to match current `v0.4` behavior, including SDK entry points, release hub linking, and refreshed top-level README content.

### Fixed
- Fixed lifecycle edge cases where actor/group state transitions and event emission could diverge.
- Fixed multiple test-surface instability points (especially MCP/environment isolation), improving release reproducibility.

## [0.4.0] — 2026-02-16

### Added
- **Chat-native orchestration model**: operators can assign and coordinate work in a persistent Web conversation, with full delivery/read/ack/reply state tracking.
- **External IM extension of the same workflow**: Telegram, Slack, Discord, Feishu/Lark, and DingTalk bridges allow the same group control model outside the browser.
- **Prompt-configurable multi-agent workflow design**: guidance prompts and automation rules become first-class workflow controls instead of ad-hoc conventions.
- **Bi-directional orchestration capability**: CCCC schedules agents, and agents can schedule/manage CCCC workflows via MCP tools under explicit boundaries.
- **Append-only ledger truth model**: every group event is persisted in `groups/<group_id>/ledger.jsonl` for replayable, auditable operations.
- **Structured automation engine**: interval/recurring/one-time triggers with typed actions (`notify`, `group_state`, `actor_control`) for operational delegation.
- **Accountable messaging semantics**: read cursors, acknowledgement paths, and reply-required obligations for high-signal collaboration.

### Changed
- **Generation shift from v0.3**: replaced the tmux-first operating model with a daemon-first collaboration kernel and versioned contracts.
- **Control-plane unification**: Web/CLI/MCP/IM now operate on one shared state model (thin ports, daemon-owned truth).
- **Runtime state standardization**: operational state is managed under `CCCC_HOME` (default `~/.cccc/`) instead of repository-local state.
- **Operating workflow modernization**: day-to-day usage aligns around `attach / actor / group / send / mcp` over tmux-era command patterns.

### Fixed
- Reliability hardening across RC cycles for delivery flow, automation execution, reconnect/resume handling, and registry normalization.
- Stability and UX fixes in Web interactions (including mobile operation and composer/tasking flows).
- MCP/docs/CLI parity drift reduced through dedicated guardrail tests.

### Removed
- Deprecated tmux-first orchestration line from active mainline development (archived at `cccc-tmux`).

## [0.4.0rc21] — 2025-07-24

### Added
- **Web i18n framework**: integrated `react-i18next` with namespace-based locale loading (`common`, `layout`, `chat`, `modals`, `actors`, `settings`) and automatic browser language detection.
- **Chinese (zh) locale**: complete Simplified Chinese translation across all 6 namespaces (735 keys), with native-level phrasing review and unified typography (full-width `：`, Unicode `…`).
- **Japanese (ja) locale**: complete Japanese translation across all 6 namespaces (735 keys), with native-level phrasing review and unified typography (full-width `：`, Unicode `…`, full-width `？`).
- **Language switcher UI**: minimal trigger button showing only short label (`EN`/`中`/`日`), positioned at the rightmost of the header; dropdown panel with scale-in animation and left accent bar for active item; React Portal for proper positioning.
- **i18n key parity test**: automated test to verify all locale files have identical key sets across languages.

### Changed
- `LanguageSwitcher` refactored from cycle-button to professional popover dropdown.
- Language switcher moved to header rightmost position (after Settings button) with separator.
- Shared language configuration extracted to `languages.ts`.
- README overhaul with comprehensive project details, architecture, features, and quick start guide.
- Installation instructions updated to use TestPyPI for release candidates.
- Docker Claude config updated with bypass permissions flag.

### Fixed
- Chinese locale encoding unified from `\uXXXX` escape sequences to direct Unicode characters.
- Chinese translation quality: `忙碌中`→`处理中`, `义务状态`→`回复状态`, `编辑器`→`输入框`, `代码片段`→`模板`.
- Japanese colon typography: 39 instances of half-width `:` after CJK characters corrected to full-width `：`.
- `to` label in chat kept as English "To" in ZH/JA (international convention).
- Misleading "Clipboard" label corrected to "Context" in EN/ZH/JA layout.

## [0.4.0rc20] — 2026-02-13

### Added
- **Daemon modularization**: extracted monolithic `server.py` into 22+ focused ops modules with full dispatch orchestration (`request_dispatch_ops.py`), preserving identical logic with callback injection for all external dependencies.
- **MCP parity guardrails**: toolspec dispatch parity test, schema guard test, CLI reference parity test, and web automation docs parity test.
- **MCP toolspec normalization**: consistent indentation and formatting across all 1400+ lines of tool definitions.
- **Web UI component extraction**: `ModalFrame`, `SettingsNavigation`, `ContextSectionJumpBar`, `ProjectSavedNotifyModal`, `ScopeTooltip` extracted from monolithic modal files.
- **Docker deployment guide** with custom API endpoint configuration and proxy handling.
- **Access-token authentication gate** and non-root Docker user support.
- **Auto-wake disabled recipients**: agents are automatically started when they receive a message.
- **Message mode selector** in the Web UI composer; reply-required workflow with digest nudges.
- **DingTalk enhancements**: message deduplication, file sending via new API, stream mode documentation.
- **IM bridge improvements**: proxy environment variable passthrough, implicit send behavior clarification.
- **`cccc_group_set_state`** MCP tool now accepts `stopped` (mapped to `group_stop`).

### Changed
- Daemon ops modules use dependency injection (callbacks) instead of global imports for testability.
- Serve loop extracted to `serve_ops.py`; socket protocol to `socket_protocol_ops.py`.
- MCP dispatcher split by namespace; tool schemas extracted from handler code.
- Web Settings: `AutomationTab` split into focused subcomponents.
- Runtime behavior tests made runner-independent for cross-platform CI.
- Registry auto-cleans orphaned entries on group load failures.
- Release and standards docs aligned to version-agnostic examples.

### Fixed
- Orphaned PTY actor processes cleaned up on daemon restart.
- Mobile modal UX regressions (composer, runtime selectors).
- Template import now correctly handles `auto_mark_on_delivery`.
- Tooltip ref callback stability in Web UI.
- `reply_required` correctly coerced to boolean in MCP message send.

## [0.4.0rc18]

### Notes
- Release candidate baseline before the rc19/rc20 quality-convergence cycle.
- Established append-only ledger, N-actor model, MCP tool surface, Web UI console, and IM bridge architecture.
