# Web UI Guide

The CCCC Web UI is a mobile-first control plane for managing your AI agents.

## Accessing the Web UI

After starting CCCC:

```bash
cccc
```

Open http://127.0.0.1:8848/ in your browser.

`cccc` is the single owner of the default local app session: it starts the daemon and Web together, and pressing `Ctrl+C` stops both together. If another `cccc` session is already running for the same `CCCC_HOME`, a second `cccc` command will refuse to start instead of silently sharing the old daemon.

If the Web server and its daemon report different versions, a dismissible notice
shows both and says that some features may not work. A difference does not by
itself establish that they are incompatible. If version information is unavailable,
the notice is not shown. `cccc daemon start`, `cccc web` and `cccc --headless`
also report a different running daemon version when they reuse one; they do not
replace that daemon. Dismissing
the notice remembers that pair of versions in this browser's site storage; a
different pair can show a new notice. If storage is unavailable, dismissal lasts
until the page reloads.

If **Waiting for you** says that the running daemon does not support it, finish
current work before restarting: on the CCCC host, use the same `CCCC_HOME` to run
`cccc daemon stop`, then start CCCC from the intended installation. Restarting
only the Web can leave the old daemon running. If services are managed separately,
use their service manager to restart them as appropriate; remote users should ask
the administrator. Stopping the daemon can interrupt work still in progress.

## Interface Overview

The Web UI has these main areas:

- **Header**: Group title and controls, work view switch, and settings menu
- **Sidebar**: Group list, navigation, and a bottom row with Chet and the realtime voice
- **Main Area**: Group message history or a paginated terminal view
- **Input**: Message composer with @mention support

The local Group list scrolls independently from the collapsible **CCCC Connect**
section and the Chet and voice row below it. CCCC Connect starts collapsed; click its heading
to expand or collapse the instance list. The product name in the sidebar header shows
the local instance card with its full name and copyable public address (hover on
desktop, or tap / press Enter or Space to toggle). Running, idle, paused and unknown
Groups show a small status line under the name, such as "3 online"; stopped and offline
Groups stay on one line with a faded name. Each row ends with its pending-reply badge, shown
only when present, and its **⋮** menu; menus are visible on touchscreens.
A Group's connection count is in its **⋮** menu, on the **Group connections** entry.

At the bottom of the sidebar, below the Chet and voice row, a private Web administrator sees the
CCCC host's readings, one per row: available memory, CPU use, and available space on the
file system that holds the CCCC data directory (not every disk on the computer). Click them
for the details the platform reports, such as total memory, a cgroup memory limit with the
estimated room under it, 1-minute load, logical CPUs, swap, total disk space and the read
time. Under WSL the readings are what Linux sees. They refresh about every 10 seconds while
the page is visible; on a phone, only while the sidebar drawer is open. Choose the rows under
**More appearance settings** → **Status bar**. A collapsed sidebar hides them, and exhibit
mode and guests never see them.

The composer uses one send control with an adjacent mode arrow. The primary action
shows the selected mode; its tooltip includes the active send shortcut, and its menu
also lets each browser choose between `Ctrl+Enter` / `Cmd+Enter` (default) and `Enter`
to send. Recipient chips
need no separate “To” caption. A message within the Group names its recipients in the header,
and one addressed to you shows **You** (in a read-only exhibit, **User**); a message sent to
another Group or instance shows its destination route.
User names remain accessible to screen readers without repeating a visible label
above right-aligned local user messages. Message spacing is tighter, and the
composer uses a subdued border that strengthens on focus.

Image attachments in the composer show thumbnails before sending. Hovering or
focusing a thumbnail opens a larger preview; the filename remains its accessible
label and tooltip. Unsupported or unreadable images fall back to a filename chip,
as do ordinary files. The attachment area scrolls when needed and local preview
URLs are released when a file is replaced or removed. When your browser identifies
a folder you drop or paste into the composer, CCCC skips it and asks you to choose
files inside it. Other files are checked against the usual attachment limits. The
same applies to files you paste or pick for an answer to a question or a reply to a step.

While a message with attachments is uploading, a stop button appears next to
**Send**. It ends the wait and keeps your draft: it returns to an empty composer,
or waits to be restored if you have started a new one. It does not recall the
message, which may already have arrived, so check the conversation before sending
it again.

On wider screens, an empty, unfocused composer cycles through four localized typing hints for tasks,
Skills (`/` and `/install`), agents (`@`), and Groups (`#`). Focusing the composer
pauses the hint; any draft text hides it, and a suggested reply takes precedence.
Reduced-motion preferences show a static hint, and hidden tabs pause the animation. **Motion**
set to **Off** under Appearance also shows a static hint.
Hints are decorative and never become draft content or screen-reader live announcements.

Each message is as wide as its content, header and attachments included, up to the column; a
question waiting for your answer keeps room to answer in. Each run of messages from one sender
opens with a thin line that spans its first message: the first message loaded, a message after a
change of sender, and a message after a notice or any other entry that is not a message.
Consecutive messages from the same sender, an agent's or yours, are set apart by space alone. In a
wide reading column, agents' messages and yours keep the same room from the opposite edge; in a
narrow one, as on a phone, beside the files panel or at a large text size, agents' messages may
use the full width. Space inside a message is reduced so that it reads apart from the space
between messages, and a Markdown rule inside a message is a short mark in the text column.
Images and files sent with a message follow its text with no rule between them, and the sender's
insight follows both. Messages have no background, and pointing at one changes only its actions.
Sender, recipients, Mail mode and time share a compact header; delivery failures and reply/read
status stay visible. On a phone, the sender, time and actions sit above the route, the message
uses the available width, and the sender's insight is set apart below it.
For a message you sent to a local agent, select its status below the text
when shown, or choose **Show recipient status** in **More**. A successful delivery means
the agent's Runtime accepted the message. The agent may still be working
on an earlier request.
A reply shows up to two lines of the message it answers. Click or tap the quote, or press Enter
on it, to see the original. If a filter hides it or it predates the loaded messages, the Group
conversation opens it with nearby messages. Choose **Back to filtered conversation** or
**Return to latest** to go back. When already viewing nearby messages, a quote can only take
you to an original loaded in that view.

With a mouse or trackpad and enough room in the message column, **Reply**, **Forward** and a copy icon appear
beside the message header on hover or keyboard focus, after the time or before your name,
in the free space next to it, so nothing shifts; a long header wraps to leave them room.
The icon copies the message content as the menu item did before. **Quick reply**, **Pin message**,
**Copy link** and other actions are in the bar's **More** menu. On touch screens or
in a narrow message column, **More** ends each message's header and lists every
action, including copying.
Read-only views retain status information without exposing these actions. The composer groups recipients, text and tools into one surface.

**Forward** sends a copy of a message as a new message from you. It starts in the same Group
and can go to another one. Choose who receives it; nobody is selected for you, and changing the
Group clears the choice. The copy names the original author above the original text, below any
note you add, and links back to the original. Files sent with the message are listed unticked:
only the files you tick are attached. A forward to another Group carries only the text.
Forwarding does not change who can read the original message. An agent's reply comes to you by
default.

On phones, the chat keeps as much of the screen as possible for messages. An empty
composer that is not in use is a single row with the attachment button, the message
box, voice and Send, plus a short label for a chosen recipient; tapping it or one of
its controls expands it. Scrolling the messages by touch toward newer ones slides the
header, the filter row and the row of agent buttons out of view. They return when you scroll back,
tap the messages, reach the newest message or touch the composer. A deliberate touch scroll
of the messages can also take the focus out of the message box, so the keyboard can close;
a draft stays, and text an input method is still composing is left alone. The **More**
button sits beside each message. When both are visible, **Back to latest** sits beside the
members at the bottom of the log. Phones in landscape also use the single-row composer.

The symbol beside the Group name normally shows the Group's state. Dots mean the page
is connecting. **×** means the page lost its connection. The page retries automatically,
and the displayed information may be out of date until it reconnects.

If CCCC itself stops answering for several seconds while the page is in view, a line across
the top says that the page is from before the connection was lost. When opened through
localhost or a loopback address, it also gives the command that starts CCCC. The line goes
away when the page reconnects, and unsent text stays in the message box. A dropped connection
alone does not bring it up while CCCC still answers.

Opening a Group or message link selects that Group. Otherwise, the browser
restores its last selected Group. If that Group is no longer available, the UI
opens the first unarchived Group in sidebar order, or the first Group in that
order when all are archived. Switching Groups updates the current tab's URL and
clears the previous message link, so refreshing stays in the Group you selected.
Reordering or archiving Groups does not move an existing selection.

### Group message and terminal views

Use a Group's **Add Agent → Native session** to admit user-owned CLI sessions: Codex, Claude Code, Pi, OMP and OpenCode V2 on this computer, and the same applications except OMP on a paired computer; **Settings → This instance → Session access** manages which sessions and computers may join. Their native applications retain runtime ownership; the Web shows Group access, receive availability and recovery guidance instead of a mirrored terminal. See [native session setup and lifecycle](./local-sessions).

On desktop, Group editing, search, context and runtime controls stay directly in the header.
**Group connections** is available under the current Group’s settings and in each Group’s sidebar **⋮** menu, including remote Groups
in CCCC Connect. The settings entry manages the current Group; the sidebar menu manages the Group
whose menu you opened. Only incoming invitations ask which local Group should accept
the connection.
**Settings and more** opens with your account and **Open on your phone**, where your access
includes them, the full settings entry and **Help and feedback**, then Appearance:
theme and language stay in view. **Open on your phone** opens its guide at the top of Web Access; see [remote access](#remote-access). **Help and feedback** opens a page with links to GitHub Issues,
Telegram and Discord; what you post in any of them is public. **More appearance settings** unfolds the colors of the
theme in use, body font, message area width, motion, ‘Waiting for you’ indicators and
text size. The menu opens folded each time. A choice applies with one click or tap and
keeps the menu open; arrow keys move a choice's selection. Narrow headers use the overflow
sheet with the same choices and access rules; message area width is offered only on screens
768px and wider.
Message identities, recipients, references, timestamps and actions follow the text-size preference.
**‘Waiting for you’ indicators** under Appearance hides the **Waiting for you** entry and the
sidebar counts, including the archived Groups' total and the count on the phone's sidebar button.
Steps handed to you are then listed nowhere, so **Mark this step done** is not offered either.
Those requests then read as ordinary messages. Use **Reply** on a request without a question.
A question keeps its choices so you can answer in place, without the Waiting for you frame.
An answer already being sent keeps its form until it is confirmed, so it can be retried.
A question's options can take a note: after you choose one, **+ Add a note (optional)** beside
**Send answer** opens a box, and the requester receives your choice and your words in one reply.
A blank note sends the choice alone; **Other** keeps its own box, and switching between them keeps
what you wrote in each. **Attach file** beside either box adds files to the answer, also on a phone,
where pasting a file is seldom possible. When a member is removed, the Group closes the unanswered parts of the
requests it sent there; a question for you shows that the requester was removed, and a request to
another member shows it as cancelled. A question left waiting by an earlier removal, whose requester
is no longer in the Group, offers **Close**. Browser
notifications keep their own switch under Settings → This instance → Notifications. The indicators show by default;
the choice is saved in this browser.
**Message area width** under Appearance sets how wide the conversation runs on
screens 768px and wider: **Medium** keeps a centered reading column, **Wide** gives tables and
code more room and **Full** uses the whole chat area. With **Medium** or **Wide**, the
conversation's scrollbar sits beside the column, and the mouse wheel scrolls the conversation
from the blank space on either side as well. The choice is saved in this browser. It
does not appear on narrower screens, where the conversation already has no width limit.
The members' status floats in a compact centered row above the composer. Text scrolled
behind the member keys fades out, while messages remain visible and interactive on either
side; the scrollable tail lets the final message move fully above the member controls.
When the row cannot fit every member, on a phone as on a narrow window, the rest go behind
**+N**, which lists them with their status; the terminal key and **+** stay in place. On a phone
the row has the whole width available while the key that returns to the latest message is hidden,
and makes room for that key while it shows.
Activity and feedback move in whole steps: a busy member's ring of pixel dots, three blinks when
the page sees a member start needing attention, a pixel spinner for waits longer than a quarter of
a second, and a block cursor that can follow a headless agent's live text, though not after code
blocks, tables and some other structures. **Motion** under Appearance stills these and the typing
hint; the system's reduced-motion setting does the same, and Appearance says so. The Voice
Secretary level meter keeps showing the live level.
Reading controls share the application theme; embedded PDFs, web pages, images and terminal
ANSI content retain their own colors. Image and diagram viewers zoom with their buttons,
Ctrl/⌘ + wheel or a pinch, while the plain wheel keeps scrolling; see
[Inspect images and diagrams](#inspect-images-and-diagrams).

In Group settings, refreshing data or saving a different section preserves edited fields and
updates fields you have not changed. Delivery, Messaging and Transcript display save results
in the current settings view; a failed save leaves your changes available for retry.
Notebook refresh also preserves a pending notebook choice. Changing Groups starts from that
Group's saved settings. Closing settings discards unsaved form edits. Guidance,
Automation, Voice and Quick Replies ask before discarding your changes.
Web Access refresh preserves the selected access goal together with edited connection fields.
Saving or resetting one Guidance document updates that document without reloading the other
editor; **Discard changes** remains explicit.

If you can control the Group, the status symbol and a down arrow form the **Group status button**.
Select it to open the run controls, or focus it and press **Down Arrow**.

The sidebar shows Group status below the name where applicable: how many Agents are online,
whether or not they are working, and how many report an error. It places run actions in each
Group’s **⋮** menu and context menu. These actions target that exact Group without switching views. **Start Group** starts enabled
Agents. An Agent whose command is missing, too old or cannot be launched is left out and named with
the reason; the others start. For a command that is too old, **How to update** opens the
[steps for each one](./getting-started/#update-your-cli). **Pause message delivery** pauses CCCC delivery; work already in progress may continue.
**Resume running** resumes delivery, starting enabled Agents if none are running. **Stop Group**
stops running Agents while preserving their enabled settings. Pending operations disable run and
delete menu actions to prevent duplicate submissions. Read-only views retain passive status
indicators. On mobile, use the same header control; collapsed sidebar icons remain navigation.

A dot beside a Group's name means an Agent has sent you a message there that you have not seen; on a
phone the menu button shows it too. When something waits for your reply, its count takes the dot's
place. The dot goes out once the message is on screen and you have done something on the page since
it arrived, such as opening the Group, scrolling, clicking or typing, so a page left open on its own
does not clear it. This is kept on the CCCC host for each access token, and all administrators share
one record. Messages from before you updated to this version, and archived Groups, show no dot.

Use **Messages / Terminals** in the Group header to switch the current Group's work view.
On narrow headers, the view icon switches between these views. Presentation also opens from
the header through the bookmark icon, beside the **Files** folder icon on desktop, with its own update indicator. Tooltips and accessible names identify these controls. View, search and context controls align with the main work area as the side panel resizes. Files and Presentation
share one side column: selecting the other swaps panels; selecting the active one closes it.
In **Terminals**, the message composer is hidden so the panes reach the member bar. **Message**
at the right end of the member bar opens it with the cursor in the text box, and **Hide** puts it
away again; a mark on **Message** shows that a draft or attachment is waiting. Adding an
attachment, a reply or a quote opens it, and it stays open while it records or sends. Opening
it shrinks the panes on the current page without changing the page. Reading terminals or
opening the composer leaves unread messages unread. Sending from earlier in
the conversation keeps the unread count until the view reaches the latest
messages. If sending scrolls you there, the count clears as usual.
Each Group remembers its usual view and terminal page in this browser, including after a
page reload. Switching views keeps the draft, recipients, attachments and message reading position.

The terminal view shows up to four agents per page, in the Group's existing order: a 2×2 grid
when the work area is at least 1121 pixels wide and 721 pixels tall, two side by side when it is
wide enough but shorter, and one agent per page in narrow areas. On a desktop Group with at least
two agents, the layout button beside the view switch caps a page at that automatic layout (up
to four), two side by side or one agent. The button shows the layout available in the current
window. A work area too small for the choice shows fewer agents, and the menu says how many fit;
a Group with fewer agents than the choice does not count. The button is hidden while the work
area fits only one agent, since every choice then shows one. This browser remembers the choice
for every Group. Page arrows appear only when there is more than one page, in the Group header
or the pane's title bar on mobile. The pager shows the page count and disables the arrow at
either end. On touchscreens, swipe horizontally on a pane's title area, an agent's or the Group
terminal's, to page; buttons, vertical gestures and the terminal body keep their own behavior.
Resizing keeps the focused agent visible,
or preserves the first visible agent when no terminal has focus. Removing agents displays a
valid page without discarding the saved preference during loading.
Indicators can point to waiting or stuck agents on other pages without moving the current page.
Selecting a member in the bar from **Messages** or **Terminals** shows that member's page
in **Terminals** and briefly frames the pane. Both routes use your current layout. On a
phone, tap inside the terminal when you want the keyboard. Select **Messages** to return
to the conversation at your reading position.

Each visible terminal accepts input directly. Click its content to choose the keyboard target;
the focused pane is outlined, and new output does not take focus. The composer sends Group
messages independently of terminal input. The maximize key in a pane's title bar selects
**1 per page**, the same choice as in the layout menu, and keeps that member on screen.
In that layout, the pane's restore key returns to the last layout with more than one pane
and keeps the current member on screen. Layout and
page controls remain available. Escape and Tab go to the terminal while it has focus. Existing
access and single-writer rules apply:
a read-only user cannot type. Opening a view leaves any existing writer in control; use
**Take control** to take over explicitly. When the session owner reports PTY size
updates (`terminal_size_updates: true`), read-only terminal windows render at the
active writer's PTY dimensions instead of resizing to their own container, reattaching
from a fresh snapshot when the writer resizes the PTY, and fitting their own container
again only after taking control; otherwise (such as an older session owner) they keep
fitting their own container. An ordinary reconnect does not take control away
from another writer. With no existing writer, the terminal accepts input immediately.
A reconnect that resumes contiguous output keeps the existing screen visible while catching up.

By default, a read-only exhibit does not show agent terminals or their saved
output. To show them, start the Web server with `CCCC_WEB_EXHIBIT_ALLOW_TERMINAL=1`.
Output from agents that run without a terminal is shown either way.

Switching pages, Groups, or back to Messages keeps recently visited terminals and
their connections in memory, including scrollback and selection. Each workbench
retains up to **32 hidden terminals for five minutes** after leaving them; visible
terminals do not count toward that limit. The oldest hidden views are released
first, and background output does not extend their lifetime. Unvisited agents are
not loaded in advance. Hidden terminals continue receiving output but cannot
accept input, resize the remote terminal, or take control automatically. On return, a
retained writer synchronizes the PTY with its visible dimensions, including when
control returned while hidden. Another window can still use **Take control**. Expiry, a browser reload, or a replaced
agent may require a fresh terminal view; retention does not start or stop agents.

Each agent title bar keeps its status dot, common terminal actions and layout control together.
Ordinary running/working states are available through the dot's label; stopped, waiting, stuck
and terminal connection notices remain visible as short text, including in narrow panes.
In narrow panes with pagination, the agent name and notice occupy their own row above the
page and terminal controls, so touch targets do not crowd out the agent's identity.
Use **More** for history, session, configuration, inbox and lifecycle actions. Unavailable
actions are disabled.
Different agents have independent pending-operation indicators.

Once a retained view expires or is evicted, returning attaches to the agent's current output;
this never stops or restarts agents. Agents without a TUI use their existing
runtime activity display, and stopped agents are explicitly identified. Hidden Group messages do
not clear the message unread count or count as viewed for Voice suppression. Following a message
source link returns to Messages and locates the original event.

The row of square agent buttons above the message box is the Runtime Dock. Hover over a button
or use **Tab** to focus it and see the agent's name and status. On a phone, tap the button to
open the agent's pane in **Terminals**.

A moving trail of dots marks work in progress. It gives no estimate of time remaining.
An agent that takes Group messages through its terminal shows the dots only while its
program reports work to CCCC. If the program reports nothing, the button stays plain and
the status reads **Running**, whether the agent is busy or not.
An idle agent normally has a plain button. A stopped agent's button dims unless it needs
attention. A double outline means the agent needs attention, for example if it's waiting
for permission or startup didn't finish. The outline can blink briefly when it appears.
With reduced motion, the dots stay still and the outline doesn't blink.

A badge at the upper right of an agent's button counts its unread Mail, including messages
outside the loaded chat history. A separate badge at the lower right counts queued browser
deliveries. Each badge appears only when its count is nonzero.

On phones, short progress updates can appear above the row of agent buttons. Updates from
the same agent replace its previous excerpt. Open the agent to inspect the complete output.
Restoring a Group or reconnecting its activity stream restores history without replaying it
as new updates. These previews do not affect unread message counts.

### Group terminal

Select the terminal button beside the agent buttons to show the Group terminal in the current
**Terminals** layout.
**Open terminal** starts a shell in the Group's workspace using the account's login shell or
PowerShell on Windows. Before opening the shell, use **Close panel** to dismiss the pane. Only
the instance's administrators can open the pane. The shell keeps running when you close the view or
the page, and while the connection is down; **Close the terminal** ends it. **Bring to terminal** on
a supported single-line command in an agent's or Chet's reply places it in a bar under the terminal;
paste it when the shell is waiting for a command, then press Enter yourself.

The choices in **Settings > This instance > Update** that keep agents running and
`cccc daemon stop --keep-agents` preserve the same shell while CCCC restarts. Select the terminal tile to reconnect. To use the current
build, finish or save your work, choose **Close the terminal** and confirm,
then select the terminal tile again and choose **Open terminal**. For the first upgrade
from a build with daemon-owned Group terminals, finish the work in those shells
before restarting. See [Keeping agents across a restart](./operations.md#keeping-agents-across-a-restart).

From CCCC 0.4.89, `cccc send` and `cccc group stop` in a new Group terminal
target this Group by default. Use `cccc active` to check. Scripts launched here share the
[terminal's selection](../reference/cli.md#cccc-use). An explicit `--group`
or a nonempty `CCCC_GROUP_ID` takes priority.
Commands in `tmux` follow the shell that started the `tmux` server, which may be a different terminal. Check `cccc active` there, or pass `--group`.
Reconnecting or keeping the shell
across a restart preserves its selection. A shell kept from an earlier version
still uses the old rules. Finish or save your work, then close the terminal
and open it again to use the new rules.

On a touch screen a key row adds Esc, Tab, Ctrl (applied to the next key), the arrow keys and
Paste. Paste reads the clipboard where the browser allows it. Over plain http from another device,
such as a LAN or Tailscale address, the page cannot read the clipboard, and you may also refuse the
permission: a box then opens where you paste with the system's own Paste, then choose **Paste**.
Use a trusted HTTPS address for browser clipboard access and push notifications. **Select text** in
the title bar lays out the latest 1,000 lines as plain text, for the phone's own selection and
Copy, or **Copy all**; it shows the output as it was when opened.

After a dropped connection the screen stays and shows **Connecting…**. When the browser reports
that the network is back or the page becomes visible again, a disconnected terminal retries and
resumes from the last available output. If retries keep failing it shows **Connection Lost** with
**Reconnect**.

**Invite** lets one running local member, or Chet, work in the same terminal; Web Model agents
cannot join. Local members that are stopped or disabled, and Chet while it cannot join, are listed
dimmed. The invited agent reads the screen before it types, and an input is refused, for example,
when new input arrived after that read, when CCCC detects a command you have partly typed,
or while it detects that the shell is waiting for hidden input such as a password. Editing a
partly typed line can leave agent input blocked even if you delete all the text. At a shell
prompt, use Ctrl+C to cancel the line before handing the terminal back. CCCC watches only the
prompt of the terminal's own shell, not a shell, REPL or SSH session started inside it, and on
Windows it cannot detect a partly typed line or hidden input at all, so cancel the line yourself
before you invite an agent or step away. You can pause its
input, see its recent inputs, end the collaboration, or invite someone else instead. It may ask to
be the only one typing for a step: while you allow that, your own keys are ignored until the agent
releases the step, the time runs out, or you choose **Unlock**.

An invited member works through the `cccc_group_terminal` tool of its CCCC MCP server. A member that
kept running through a CCCC update may still use its old MCP server without that tool: reload its
MCP server as described in
[Upgrade an existing integration](local-sessions.md#upgrade-an-existing-integration), then invite
it. If the member's runtime restarts, invite it again.

### Right sidebar

Files and Presentation share one resizable sidebar with matching header controls. Each Group remembers its expanded width and Presentation density. Files always opens at the expanded width; its file draft survives switching to Presentation and back.

Presentation keeps four fixed slots. New Groups open a compact button rail by default. The rail lists filled slots; open one to read it in the resource panel. Its plus entry opens the pin form for the first empty slot, and while a slot is open, its slot list offers every empty slot. The expanded overview uses image thumbnails and compact titled entries for other resources, without starting interactive browser/PDF sessions or clearing update indicators.

Collapse returns to the compact rail; closing the sidebar only hides it and keeps its contents. Dragging to the minimum width also returns to compact slots. The divider supports arrow keys, and Enter toggles density.

### Resource panel

Workspace files (from **Files**, a path in a message, or a link inside a document) and
Presentation slots (from the slot list or a message's reference) open as tabs in one panel.
[Message attachments](#message-attachments) open as tabs when the desktop panel is visible.
Opening something that is already open selects its tab. Each Group keeps its own tabs.
Refreshing the same browser tab restores their order, selection, side-by-side layout, and
whether the panel was open, collapsed, or maximized, when browser session storage is available.
This also keeps the layout when you switch Groups and return.
Renaming or moving a file or folder in **Files** takes its open tabs and unsaved edits along.

Restoration saves resource references, not document contents or unsaved edits. Resources are read
again with your current permissions. A restored message reference that is no longer available
stays unavailable; it does not switch to the slot's current card. A request that fails offers a retry
instead. Attachments not yet confirmed by the ledger are omitted. Reading positions and recently
closed tabs are not saved across refreshes. This feature does not copy state between browser tabs or
guarantee recovery after closing a tab.

The panel sits in one of two places. Docked right, the default, it takes the right-hand column.
Docked left, it covers the message list and keeps the composer. The arrow button in the panel's
bar moves it, and this browser remembers the choice. Docked left, the panel belongs to the
message view: the terminal view hides it and the message view brings it back. For an attachment
tab shown alone, **View full screen** opens its preview over the page. With two resources shown side
by side, or when viewing a workspace file or Presentation slot, **Maximize** covers the messages
and the right column together. Press it again or Escape to restore. While the panel covers the
messages, docked left or maximized, newly arrived messages stay unread, and the collapse key shows
how many arrived. The resource button in the Group header shows how many tabs are open and opens
or collapses the panel. An empty panel opens alongside the messages, where you can click an
attachment to open it there. Escape collapses the panel only from its bar. Editors and PDF viewers
keep their own Escape.

When the tabs do not fit, the tab strip scrolls sideways, also with the mouse wheel. **All** lists every tab in order with a
filter by name, path or sender, followed by **Recently closed**. Several tabs closed at once
come back together, from that list or from the **Undo** notice that follows for eight seconds.
Closing the last tab leaves the desktop panel open with **Recently closed** available inside it.
If **Files** or **Presentation** is open in the right column, it takes that space again.
Focus the tab strip and use the left and right arrow keys to select open tabs. While an
attachment tab is shown on desktop, the arrow keys and a sideways drag on a fitted image also move
to the neighbouring tab without focusing the strip; content that uses the arrow keys itself, such
as an enlarged image, a video, a PDF or a web page, keeps them. Right-click a tab
for **Close**, **Close others**, **Close tabs to the right** and **Close all**. **All** also offers
**Close others** and **Close all**. Delete closes the selected tab.

A file with unsaved edits never closes silently. Closing it asks whether to save, close
without saving or cancel; closing several stops and offers to close only the saved ones.

Switching between workspace text, Markdown or table tabs in a Group, each shown alone, returns to
where you were reading, so two long documents can be read in turn; a file opened at a link's anchor
starts there. A workspace PDF or video starts again from the beginning when you switch to another
workspace file, and an HTML preview does not keep its scroll position. While a file is loading, or
if it cannot be read, its tab says so rather than showing the previous file. Attachments you looked
at most recently stay loaded, eight images and four other attachments; an older one loads again when
you return to it, so a PDF's page, a video's position or a document's scroll may start over.
Switching to another Group, or resizing the window between the phone and desktop layouts, loads the
panel again: tabs stay, but reading positions and loaded attachments start over.

**Side by side** shows two tabs next to each other, for comparing two documents or two pictures; on
a phone they are stacked. It starts with the tab you are reading and the one you read before it, in
tab order, or with the same tab on both sides when it is the only one open, and coming back to it
finds the same pair while both are open. Each side's header names its tab and lists every open tab
to show there instead; picking the other side's tab shows one document in two places, each side
keeping its own position. The current side, marked in its header, is the one you last clicked or
tabbed into (inside a page shown in a frame, such as a PDF in the browser's own viewer, click the
header instead); a tab picked from the tab strip, **All**, a message or a link opens on it, and one
the other side already shows makes that side current instead. A side keeps its place while it shows
the same tab; a workspace file shown there again starts from the top, or at the anchor last followed
there. Drag the divider to give one side more room, or move it with the arrow keys; a double click
puts it back in the middle. Each side shows its resource as it reads: workspace files rendered or as
text, with any unsaved edits, pictures, videos, PDFs and Presentation slots in their own viewers. To
edit a file, leave **Side by side** with its key or Escape, and the current side's tab is shown
alone. When both sides hold the same Presentation slot, its viewer stays on the current side and the
other side says so.

A Presentation slot has one viewer in the panel however many of its tabs are open, and switching
to another tab and back does not reload it. A slot's own tab takes the title of the slot's current
card; a tab opened from a message keeps the title it was referenced with. Closing a Presentation tab closes only your view;
the shared slot stays as it is. **Open in window** in the viewer shows the slot in a larger
window and collapses the panel. The panel and the window share a slot's interactive page: when
the slot is published again with another address while that page is open, CCCC asks before
replacing it, since someone may be working in it.

On a phone the panel is a full-screen surface. **Back** returns to where you opened the
resource from: the messages, the Files tree or the Presentation slots. **All** is where you
close several tabs at once. To leave room for the Group title, the phone header has no resource
button: the menu lists **Resources** with the number open, or, when every tab is closed, offers
to reopen what was closed last.

Git diffs from **Changes** still open over the messages rather than in the panel. Enlarged
message diagrams, and previews opened from a link in a message, such as an image or video on
another site or Markdown from `raw.githubusercontent.com`, still open over the page.

### Message search and settings

The conversation's **Sender** menu lets you check one or more senders. Each agent
appears once; the current Foreman has a role label. Checked senders are combined
with OR, and the tabs above the messages apply alongside them. **User** matches messages
the user sent; the **User-related** tab also includes messages addressed to the user and what
Chet wrote in the Group.
Selections take effect immediately and the popup stays open for further choices.
No checked senders means unrestricted. **Show all** and the sender's clear button
remove only the sender condition; **All** resets only the tab. Each Group
remembers the selected sender identities in this browser, so changing the Foreman
role does not retarget a selection. Older matching messages share one history
cursor and remain available through pagination. A removed agent's selected identity
remains available to uncheck. Filtered history follows ledger append order and
receives the same live read, reply and cancellation updates as the full conversation.
Reconnect catch-up also covers messages beyond the bounded raw cache. Live arrivals
are confirmed through a batched cursor read before joining the filtered rows, so
an older replay cannot appear as the newest message. Failed reads keep a retry
action; changing the filter or Group discards the departed view's pending reads.

Open **User-related** to see recent messages to or from you, and what Chet wrote in the Group, such
as an answer it gave for you and why. If they fill less than one screen, CCCC reads earlier pages
until the list scrolls, history runs out or about 600 messages are loaded, including messages
between agents. With a sender filter, only messages from the selected senders count toward that
limit. If a read fails, select **Retry** with a sender filter or **Load older results** without one.

When a filtered list has earlier pages, **Load older results** above the messages reads another
page, even if only a few messages are visible or a page has no matches. A short **All** list offers
the same action when older messages remain.

Open **Waiting for you** at the top of the Group list to find requests from the Groups you
can access on this instance. On a phone, the sidebar button shows the total and opens the Group
drawer. Each Group's count is part of its button. Select the button to open the Group.
Answer in the list or choose **Show in chat** for context. Requests and their answers
also appear in the conversation under **All**.

Below each Group's requests, steps that members hand to you show the task's ID, title and
assignee. Choose **Task details** beside the title, even on a collapsed row, to open the task
in its Group. When you close the details, you stay in that Group.

Expand the row to read the instructions with their commands and attachments. If they fail to
load, choose **Retry** beside the error. Below **Mark this step done**, **Follow-up** shows
up to 20 of the latest messages you sent or received after the last instruction. It includes
messages with the task's reference and replies in those threads. It also includes replies to
the current instructions, even if the member sent them before the task had a number.
Mentioning the task in the text alone does not add a message to the list.
**Follow-up** updates when you expand the row and after you send. Use its refresh button to see
a new reply. **View conversation** opens the task's conversation in its Group, addressed to the member
a reply goes to unless a draft is already waiting there.

To ask about the step, report back or send a screenshot, write in the box under **To** and the
member's name, add files with **Attach file** or by pasting, and choose **Send** or use the
composer's send key. The message goes to the member who owns the task, or to the foreman when no
member does, as an ordinary message that names the task. Sending does not mark the step done, and the
task stays in the list. If a check finds that the recipient has changed while you write, the box
says who the reply goes to now, and you choose **Confirm** before you can send to them; your draft
stays. When no member owns the task and the Group has no foreman to take it, the box says so and
keeps what you wrote. If the page cannot confirm a send, **Retry** sends the same message again,
without sending it twice.

After doing the step, choose **Mark this step done** just below the instructions. This removes
the step from the list and leaves the task open on the task board; replying about the step, in
the box or in chat, does not remove it. CCCC tries to notify the member
who carries it on, or the foreman when no member owns the task. The button stays off while the box
holds words or files, or while a send is unconfirmed. Send or clear your draft first.
The page tells you if no member could be notified or if the Group is paused or stopped and no
member was woken. Sending from the box resumes a paused or stopped Group and re-enables the member
it goes to.

You can mark the step done only after all instructions for the current task version have been
shown. If you see **Instructions missing**, you cannot mark the step done. Use the box to ask
the member to send the instructions again. A task that waits on you without listed messages
stays only on the task board, where its waiting tag shows a crossed-out eye. The tag's tip and
the task's details say why.

To deal with a request or a step later, choose the clock on its card and pick 3 hours, 1, 2 or 3
days, or 1 week; each choice shows when it comes back. Until then it leaves the list and the
**Waiting for you** counts, and it returns by itself without a new notification. While anything
is snoozed, **Now** and **Snoozed** appear above the list. **Snoozed** shows each item with its
Group and when it comes back: a request with who asked and its first line, a step with its task.
Choose the title to open it, the clock to pick another time, or **Wake now** to bring it back at
once. A request that is answered or withdrawn, or a step that no longer waits on you, leaves both
lists. A step also comes back early when its instructions change. Every browser that can open
the Group on this instance sees the same snoozes, whatever sign-in it uses; members do not see
them. The terminal still lists and counts snoozed requests.

In both views, the question appears above its explanation. Long explanations
start expanded. When space allows, a short question stays in view while you
scroll through the explanation before answering. Select **Background** to
collapse or reopen the explanation without changing your draft.

If a member attaches a screenshot or file to a question, you can open it right
there in either view. The terminal shows the number of files. Open the Web
to see them before you answer.

With other instances in **CCCC Connect**, **Waiting for you** in the sidebar covers the
instance you opened CCCC on, like the Groups listed under it. To answer on a connected
instance, open it and use the inbox button in its own Group header. **Back** returns to
that Group. Each instance loads its own requests and receives its own replies. An empty
list on one instance says nothing about the others.

If **Search Messages** fails to load while you are answering, it closes and
you can finish your answer in the conversation.
An unfinished answer, including choices, notes and attachments, blocks an automatic
reload for an update. The answer stays in memory in this tab. Finish or copy your
work before you refresh or close the tab. If the page asks you to retry the same
answer after a lost confirmation, use that action to check the original submission.

**Pinned** keeps the messages you need to come back to. Choose **Pin message** in a message's menu
and a small pin follows its time. The **Pinned** tab shows how many the Group has and lists them in
full, in conversation order, each with **Show in chat**. A message unpinned there stays listed, so
you can pin it again, until you leave the tab or come back to the page, when the list is read again.
Pins belong to the Group and are kept by the daemon: everyone who uses the Group in this CCCC's Web
UI shares them, on any browser or device, and each page reads them again when the Group opens or the
page becomes visible. A read-only exhibit neither shows nor changes them, and agents do not receive
them in messages or tools. A Group keeps up to 100 pins. When a pinned message can no longer be
read, the tab says so and offers to remove its pin.

**Attachments** lists the Group's messages that carry files or images, newest first, across its
whole history. Each row shows the sender and recipients, the time, the first two lines of the text,
and the thumbnails and file cards; a thumbnail opens the same preview as in the chat. **Show in
chat** opens the message among its neighbours, and coming back returns the list to the row you
left. The sender filter applies here too, scrolling down loads older messages, and a message with
attachments that arrives while the tab is open appears at the top. A read-only exhibit does not
offer the tab.

<a id="tasks-in-messages"></a>**Tasks in messages.** A task ID written in a message, such as `T98`, is highlighted when the
task exists in this Group; pointing at it shows the task's title and status, and clicking it opens
the task's details. A finished task's ID is dimmed. IDs inside code, links and file paths, and in
messages copied in from another Group, stay plain. To mention a task, type `#` in the composer: the
Group's most recent open tasks are listed below the Groups, and typing `T9` or a keyword from a title
narrows the list (the search ends at a space). Choosing one inserts its ID as plain text. `#` followed only by digits, as in
`PR #233`, lists no tasks. Known task IDs use the same highlight tint while you type in the composer.
To create a task, choose **New task** under **Project Context** → **Tasks**, then mention it with `#`.
From the CLI, `cccc tracked-send` creates a task and sends one message linked to it in a single
step; agents do the same with the `cccc_tracked_send` tool.
In the full message delivered to an agent, task references show the ID alongside the title when
both are available. For a message copied from another Group, the ID belongs to the source Group.
The message lists the first four visible references. If any later visible task references
have an ID, the message also lists the last of those.

**A task's conversation.** Choose **View conversation** in a task's details, and the chat shows
only that task's messages. The filters make way for a bar that names
the task, counts its messages and offers **Task details** and **Exit**; you can also press
Escape outside a field, dialog or menu. The
view holds messages that carry a reference to the task, messages whose text names its ID as a
whole word (`T98` does not match `T981`), the task's current instructions for you, and direct and
indirect replies to all of these. CCCC follows replies across the Group's whole history through
messages the chat shows. Earlier messages that a task message
answers appear as context when they are found or loaded; when one is missing, the bar says some
context is not loaded. A copy from another Group can appear as a reply or as context but does not
join by task ID or reference, since every Group numbers its tasks from `T001`. While the view is
open, a new message joins it when it names the task or replies within the task's thread. A very
long conversation shows its most recent messages and says so; that notice replaces the one about
missing context. An empty draft in this view starts with the task's ID
(`Re T98: `), which you can edit or delete; while it holds only that start and no file, it cannot
be sent. The ID in the text is what ties a message to the task: a message you send without it,
other than a reply within the task's thread, is not shown in the view, and CCCC says so. The view is not saved: it ends when you exit, switch Groups
or reload, and your filters are as you left them. Opening a message's context, from search or a
link, covers the view; an untouched start leaves the draft then and returns with the view. A
read-only exhibit does not offer **View conversation**.

Changing a filter keeps your place. If you were reading earlier messages, the message you were
reading travels with you: the last one you clicked, tapped or reached with Tab while it remains on
screen, or the one across the middle of the list once you move on. If the new view contains it, it
stays at the same height, as far as the view can scroll. If not, the first other message that was on
screen and that the new view contains stays at its height instead. If none was, the nearest loaded
message from that part of the conversation takes its place, shown from its top and briefly
outlined. Otherwise the view opens at its newest messages, and your place is kept for when you
return. If you were following the latest messages, the new view follows them too, unless you clicked
or tapped a message that it contains: that message then keeps its height. A list too short to
scroll always counts as following, so clicking a message there is what carries it over. A view you
only look at, without scrolling or interacting with its messages, leaves your place unchanged, so
switching back returns exactly where you were. **Pinned** keeps a message from your screen only
when it lists it, and otherwise opens at its newest message. Messages that
are not loaded, such as older ones a filter has not reached yet, cannot be kept. A place is kept for up to
30 minutes while the page stays open, not across a reload.

Sending keeps the filters. If they hide the sent message, a confirmation offers
**View message**, including cross-Group sends; the action returns to the originating
Group even if you have switched Groups. In a filtered view, **Show in chat** opens a message with the
messages around it in the whole conversation. It leads the bar beside the message header
where the column has room for it, or follows the message's time on touch screens and in a
narrower column. **Back to filtered conversation** restores the filters and returns to the
place you were reading.

Opening a message from a notification, a link, the resource panel or a forwarded message's source
brings its Group's conversation forward and leaves what you were reading in place until the message
can be shown; it also closes search. A message already loaded opens in the live conversation: where
you are when the view shows it, such as **All**, or **User-related** for a message to you, and
otherwise in **All**, with any sender choice or task conversation left. A message not loaded yet is
read together with the messages around it, and **Loading nearby messages…** appears if that takes a
moment. If it arrives meanwhile, it opens in the live conversation; otherwise those messages open in
**All** with the filter tabs in reach, and a note at the top says when earlier messages are not
loaded there. Scrolling down past the end, or **Load newer messages**, loads the messages that
follow, scrolling on from the newest returns to the live conversation, the floating **Back to
latest** button leaves those messages, also in a read-only view, and choosing a filter opens that view. Either way the message
opens just below the header and is held there briefly as the view settles, unless you scroll first;
on a phone the Group list stays closed. If the message cannot be opened, or takes longer than 10
seconds, the view stays as it was and a notice says so.

**Show in chat** and **View message** open the message with the messages around it under **Viewing
a message** and keep the view you came from: **Return to latest**, or **Back to filtered
conversation** when a filter or a task's conversation is on, returns to it. A search result opens the
same way while search stays open, and leaving search returns to the place you were reading when you
opened it. If the message cannot be opened, the view stays as it was and a notice says so.

Message search shows the current Group name and sender display names. Enter or **Search** submits the keywords; changing a filter reruns the submitted query. Typing new keywords does not change existing highlights or pagination until you submit again. Initial guidance, loading, no matches and failed requests are separate states. **Open** returns to the message context; reply and copying the event ID remain available.

Settings keeps **This group** and **This instance** separate. The ⓘ beside the switch explains both scopes, including why **This instance** may be locked, and says so when no Group is open. Section forms share a plain work surface, while independent configurations and authorization states retain their own boundaries. Under **Branding**, save the product name explicitly; icon uploads and resets apply immediately. The product name changes the Web sidebar, sign-in screen and browser tab, not the instance name shown in Connect.

Related fields use headings and spacing rather than nested cards. Section actions stay beside their heading when space allows and wrap on narrow screens. Settings help text follows the text-size preference. Switches support keyboard focus and Space, with a larger click/touch target around the compact track. These visual conventions do not change which settings save immediately or require a Save action.

### Workspace files

Open **Files** in the Group header to browse the active workspace. The file tree and
Presentation share the right-hand column. A file you open goes into the
[resource panel](#resource-panel) as a tab.

Save with the toolbar button or `Ctrl+S` / `Cmd+S`. Unsaved edits remain available when you
switch files or collapse the resource panel, including internal symlinks to the same file.
Switching Groups or instances with unsaved file edits asks whether to stay or discard;
refreshing or closing the page uses the browser's unsaved-changes warning. If the active
workspace changes, drafts stay with their original directory in this page. A tab from another
directory shows its unsaved text read-only so you can copy it; switch back to that directory
to edit or save it. A save never writes the draft into the newly selected directory. If the file
changed on disk since it was opened, saving reports a conflict. Saving into Git metadata (`.git`)
is refused, including through a symbolic link. **Reload file** reads the latest contents from disk,
including updated media at the same path. With unsaved edits, it asks before discarding them;
canceling or a failed read keeps the draft. Edits made while the reload is waiting are also
retained. Reload is unavailable during a save. This check does not lock out external editors
or agents.

Following a file path in a message or using **Go to file or folder** checks the saved
file again even when it is already open. Unsaved edits and saves in progress stay in
place. To keep the copy you reviewed, send it as an attachment.

For a text file that fits in the viewer, **Download file** checks the saved version
against the one you opened. If it changed, reload and review it first. Save any edits
before downloading. The file tree's download action and downloads of binary or oversized
files still read directly from disk.

The tree shows workspace files by default, including untracked and Git-ignored files.
Git's own root metadata directory remains hidden. Use **File browser options → Hide
Git-ignored files** to reduce clutter; this preference is remembered in this browser.
Folders load only when expanded. **Refresh directory** refreshes the tree, preserving
expansion and file drafts; **Reload file** refreshes the open viewer.

Paste a workspace-relative or absolute path into **Go to file or folder**, then press
Enter. Files open in the viewer; folders expand and receive focus in the tree without
closing your current file or losing its draft. Use `.` or the workspace root path to
return to the top of the tree. Missing paths and paths outside the workspace report
different errors. **Reveal current file** expands its parent folders
and moves focus to its row; explicit reveal also clears the Git ignore filter so the
target can be shown. **Collapse all folders** only folds the tree, keeping the file open.
If you move on while a location is loading, its result does not take focus away from
the editor, message composer, or another file selection.
Use arrow keys to move through the tree and expand/collapse folders, and Enter to open.

Each row's **…** button, right-click, or Shift+F10 opens the same actions: attach the path
as message context, copy a relative or absolute path, download a file, or pin a supported
file to Presentation when permitted. Attaching inserts a path into the composer; it does
not upload the file.

On desktop, **File browser options → New file / New folder / Upload files / Upload
folder** works at the workspace root. The same actions in a folder's menu target
that folder. File and folder menus also provide **Rename**, **Move to…**, and
**Delete**. Move destinations include the full workspace-relative name, and their
parent folder must already exist. Name collisions preserve the existing item.
Deleting a folder permanently deletes its contents; the confirmation names the path
and warns about affected unsaved edits. There is no recycle bin or undo.

Drag files or folders from your computer onto the Files tree to upload them; the
highlighted folder and drop label identify the destination. Drop on the panel
background for the workspace root. Native folder drops preserve subdirectories and
empty folders. The folder picker includes the browser-provided file tree; browsers
cannot include empty folders through that picker. If directory drops are unsupported,
use the upload menu instead. Each selection is limited to 1,000 files/folders and
100 MiB total. Uploads stop at the first conflict or failure. **Stop upload** keeps
completed entries; it does not roll back the batch. Git metadata cannot be uploaded.
Dropping here does not attach files to your message.

Drag one existing tree entry from the current Files panel onto a folder (or the panel background) to move it within
the workspace. **Move to…** offers the same operation without dragging. Moves and
renames carry unsaved drafts to the new paths; a pending save must finish first.
Changing a file's extension also updates its preview type while keeping unsaved text.
A destination with another unsaved draft is rejected so both drafts are retained.
Moving files does not rewrite imports or Presentation references. Refresh or repin
those references when needed.

Files uses UTF-8 paths. A directory containing names that cannot be represented
exactly shows an error; manage those names in the terminal. Names are never silently
replaced with another file's path.

Select **Changes** next to **Files** to inspect the active workspace's Git changes.
The list separates working-tree modifications, staged changes, conflicts and untracked
items. A new folder is listed file by file, as code editors list it; it stays a single
item when it holds a separate repository. It also stays one item when listing its files
would exceed the time or size limit, and a note then says the list is incomplete. In
Files, the contents of a new folder are marked untracked too. This also applies when the
workspace itself is a new folder of its repository.
Select a tracked change to see its diff in the main area; use **Unified** or
**Side by side** when the viewer is wide enough. Untracked files open in Files,
untracked folders reveal their contents, and conflicts open the current file for
inspection. The view uses saved content; unsaved drafts remain intact when switching
views. **Refresh directory** refreshes the current Git view as well. Lists are read
on entry and after local writes while visible, without periodic background scanning.

Changes is read-only: CCCC does not stage, discard, commit or push on behalf of the
user. These remain terminal operations because agents may share the repository's
index. Large lists/diffs show an explicit limit; Git failures are not shown as a
clean workspace. Phones retain their existing read-only Files behavior and can view
Git changes in the same full-screen surface.

Symbolic links have a link icon. If the target is missing, outside the workspace,
or inaccessible, its row explains why and disables content actions; you can still
copy its path, or rename/remove the link on desktop without changing its target. CCCC does not repair links created by other tools or download files
outside the workspace. After fixing a link on disk, use **Refresh directory**.

An empty file panel shows **No files to display** after loading completes. If ignored
files are hidden, use **Show git-ignored files** to reveal them. Otherwise, add files
to the workspace and use **Refresh directory**. Loading and failed requests have separate states.

A directory that cannot be loaded shows its error below the row. Use **Retry** there
to load it again; an error does not mean the directory is empty.

On phones, Files opens a read-only viewer. Binary files and files larger than 1 MiB are
not editable here. Files stay within the active workspace, and exhibit mode does not
expose this surface.

Images open in the shared graphics viewer, including files larger than the text limit.
Videos and audio use native browser controls, without autoplay, and pause when their
view is hidden. PDFs open in the browser's PDF viewer, with **Open in a new tab** and
**Download file** available if inline viewing is disabled or unsupported. Native support
depends on the browser and the file's encoding. On a device whose main pointer is touch,
such as a phone or tablet, and in a browser that reports no built-in PDF viewer, PDFs
open in CCCC's own reader instead: the pages scroll, and **Fit**, **Zoom out** and
**Zoom in** work as in the image viewer. The reader shows pages only: it cannot select
or search text, follow the PDF's own links, fill its forms or open a file that requires
a password. For those, download the file, or open it in a new tab unless CCCC is
embedded through Connect.

Markdown renders with tables and Mermaid diagrams. CSV and TSV files open as tables,
including quoted cells and multiline values; the preview shows up to 200 rows and
50 columns. Text-sized SVG, Markdown, CSV/TSV and HTML offer **View source** and
**Preview**. Switching views preserves unsaved edits, and preview uses the current
draft. The editor and the text view hold at most 1 MiB. HTML above that editing
limit, up to 20 MiB, is read in full for **Preview**, while **View source** shows its
first 1 MiB; the file stays read-only. Larger HTML shows its first 1 MiB as source
only. Downloads always contain the saved file.

HTML opens as a static, isolated document: scripts, forms, nested pages and linked
stylesheets are disabled. Inline styles and workspace image/audio/video resources
are supported; it is not a running website or application preview. Pages keep their
own size and margins: wide slides stacked in a centered column start at the left and
scroll sideways. Markdown and HTML resolve relative file links within the opened workspace and open them in Files.
Section fragments such as `report.md#details` or `report.html#details` position the
loaded preview at that section, including repeated same-file links. Positioning
happens once per navigation; ordinary updates do not pull the reader back. A PDF
page fragment such as `paper.pdf#page=5` opens that page, in the browser's viewer or
CCCC's reader. HTML audio/video keep native
controls whether the URL is on the media element or a nested `source`.
HTML does not load external resources. Workspace paths, including percent-encoded
names, still undergo the same permission and scope checks. Root-relative document
links refer to the workspace root. Office documents and other unsupported formats
can be downloaded; CCCC does not upload them to an online document viewer.

Media and PDFs stream directly from the selected workspace and support byte ranges;
CCCC does not transcode or upload files to cloud storage. Each request checks the
Group permissions and opened workspace identity. Remote playback uses
the instance's upload bandwidth. Public Cloudflare Tunnel access remains subject
to Cloudflare's video/large-file distribution terms; preview support does not
establish an exemption or add a Cloudflare Stream subscription.

### Inspect images and diagrams

Workspace images, expanded message images, Mermaid diagrams, Presentation images and enlarged
quoted snapshots share a static graphics viewer. Use **Fit**, **100%**, **+** or
**−** to change scale. **Fit** never enlarges a raster image past actual size; rendered diagrams
and workspace SVG previews can grow to fill the view. Ctrl/⌘ + wheel and a trackpad or touch pinch zoom at the
pointer; the plain wheel keeps native scrolling and dragging pans enlarged content. A click
on the content switches between fit and actual size; on touch screens, double-tap.
See [Message attachments](#message-attachments) for opening images and videos from a message.
Focus the viewport for `+`/`−`, `0` (fit),
`1` (actual size) and native arrow-key scrolling. Closing a modal restores focus
to its opener. Regular message scrolling, PDF controls and interactive browser
surfaces retain their own behavior. The workspace text editor is unchanged.
Refreshing the same workspace-linked Presentation image preserves its zoom and
position, including across a failed refresh and recovery. Image and Markdown updates replace
content only after loading succeeds (and images decode). During a transient failure, the last
loaded version stays visible with an update-failure notice. The next successful refresh clears
the notice. Slow requests finish before another automatic refresh starts. First-load errors
and confirmed missing or inaccessible resources show an error instead of stale content.
Switching to another slot or publication clears the previous resource and starts images with
**Fit** again.

Workspace-linked PDF and HTML readers retain their current page, zoom and
navigation state. Use **Refresh** to load edits from disk; publishing a new card
also updates the reader. They do not reload on the automatic image/Markdown
refresh timer. On touch devices and in browsers without a built-in PDF viewer, a
PDF that this CCCC serves, such as a workspace file or an uploaded one, opens in
CCCC's own reader, as for [workspace files](#workspace-files); a PDF from
another site keeps the browser's viewer. The slot viewer has no download; for a
PDF the reader cannot open, **Copy URL/path** copies its URL or workspace path.

### Chet global assistant (Experimental)

**Chet**, on the left of the row at the bottom of the sidebar, opens the global assistant, which is
not a Group roster item. It shows Chet's pixel head, or an alert mark when Chet itself needs a look,
such as an approval or a failed Chet action; a call's own problems show on the call. The head blinks
now and then and moves while Chet has work being sent, queued or carried out; with **Motion** off
under Appearance, or the system's reduced-motion setting, it holds still. During a call, Chet's
part of the row narrows to its head, which keeps its marks. On a phone, Chet is in the menu, and the
menu key shows a mark while Chet needs a look. Calls start from the realtime voice beside Chet, where
Chet is first in the list (see **Choosing who the voice talks to**); Chet's console has no call
controls. Chet uses its configured, signed-in
Runtime; if a Group is selected when you send, it is included as context, not as a permission boundary.
Minimizing Chet does not stop its work or an active call. Sending text does not start a call. If a native Runtime combines that text
with work already underway for a voice conversation or a background notification, the combined
answer may also be returned through voice.

Text sent through Chet's main input, observed voice transcripts and voice delegations, and their
available work receipts and results are retained on the machine running CCCC as Chet's history; what
you send still goes to the model and voice providers you configure. Drafts that have not
been sent stay in this browser and are shared by tabs using the same Web address; editing the draft
concurrently in two tabs can overwrite a change. A receipt means work was accepted, not that it
finished; if the outcome cannot be confirmed, Chet says so and does not automatically replay it.
Voice transcripts record what this browser received and can be incomplete. There is no history-clear
action in this version.

Spoken entries carry a voice icon instead of a text label, and the voice's spoken lines, named
**Realtime voice**, appear as lighter captions without the rule that marks Chet's written results. A written result for a voice request has a
quote icon, with an arrow, after its time; it expands the **Voice request**, the text handed to Chet.
For a call from the realtime voice entry, that is the transcript of what you said; requests from
earlier versions, or from a call another application started, show the request text supplied by
the voice provider. Adjacent saved Chet voice transcripts from the same call are
grouped in an expandable row. The most recent loaded group for an active call starts open unless
you change it; other groups show a preview. A folded group is marked if any transcript is unfinished
or incomplete. Only lines spoken with Chet that CCCC confirms it saved appear here; a line still being
spoken, one spoken with a member, or one whose saving is unconfirmed stays in the call's own
transcript in the call panel. Voice transcripts and written results
arrive independently, so their display order does not establish a one-to-one relationship.

#### Starting and stopping Chet

Chet starts on its own when it is first given work. Until then its head in the sidebar and in the
voice's list is dimmed, with **Not started** in its tip, and **Launch**, or the one in its empty
**Activity**, starts it at once. To keep it from running, stop it as you stop a member: **Stop
Chet** stops Chet's session, and **Launch**, which takes its place while Chet is stopped, starts it
again. Stopping does not delete the saved conversation. **Launch** tries to resume it. While Chet
is stopped, its head is dimmed in the same places, with **Stopped** in its tip, and a line in
Chet's console says it takes no new requests.

Chet runs on Codex CLI unless you choose another Runtime. To change it, select **Edit** in Chet's
panel. The Runtimes CCCC finds on its computer come first in the list. Choose one and save. If
Chet's panel says CCCC can't find the Runtime, do the same or correct its command.

With Claude Code, the first start may also need your trust in Chet's folder, which Chet's panel then
names. On the computer running CCCC, open Claude Code in that folder, as the same system user and
with the same Claude settings. Decide whether to trust it, and exit. If Chet has not started by
then, select **Launch**. Do not resend Group messages that were waiting. A private message marked as
not handed to Chet has its own **Send again**.

Starting with 0.4.71, the daemon manages Chet. Restarting only the Web service leaves Chet
running. For a full CCCC restart, see [what a daemon restart keeps](operations.md#what-a-daemon-restart-keeps).
If you are upgrading from 0.4.70, let Chet finish first. That version stops Chet when the
Web service exits, even if you keep agents running.

In a window at least 1,024 pixels wide, Chet's session keys sit in a bar along the bottom of its
panel, where an enlarged member pane keeps them. While Chet runs, the bar holds **Stop Chet**,
**⌃C**, **Relaunch**, **New session** and **Edit**. While Chet is stopped or not yet started, it
holds **Launch** and **Edit**. **⌃C** sends Ctrl+C to Chet's terminal. As on a member, it is
available only while that terminal is shown in **Activity**, connected, and open for typing.
**Edit** opens Chet's settings. When the panel is narrow, **Relaunch**, **New session** and
**Edit** show only their icons, with their names in the tips.

At the top of the panel, **Show activity** sits beside Chet's name. It becomes **Hide activity**
when the **Activity** pane is open, and it stays in place either way. The **Unattended** switch and
the key that minimizes Chet are on the right.

In a narrower window and on phones there is no bottom bar. Chet's name with a pencil opens its
settings. The button on the right of the title bar reads **Launch** while Chet is stopped, and
**Actions** while it runs. **Actions** holds **New session**, **Relaunch** and, below a separator,
**Stop Chet**.

The key that cancels Chet's current work is beside that work, on its working line or at the top of
**Activity**. It stops the work and leaves Chet running. It also cancels inputs queued behind that work, except Group messages waiting
behind your own request. A call is ended from the call panel. **Relaunch** asks first and, when Chet has work in hand, asks again
before discarding it; it can start a new session when the settings changed. While a call holds
Chet, **New session** and **Relaunch** wait for the call to end, and **New session** also waits
while Chet works.

A stopped Chet stays stopped, also after CCCC restarts, until you launch it, and its history stays
readable. Nothing starts it meanwhile: you cannot send it text, and a realtime call can still be
set to Chet but cannot hand it work; the call's log says the request was not sent. A call that
another application starts in assistant mode, which runs on Chet, is refused. Group messages to
`@chet` are kept and handled as usual after you launch Chet; a message already handed to Chet is
not sent again. Stopping ends the work under way: requests still waiting are marked as not
started and are not sent again, and work already handed over whose result CCCC cannot confirm is
marked unconfirmed. With Hermes Agent, **Stop Chet**, **New session**, **Relaunch** and a settings change that restarts
Chet first send Ctrl+C to ask Hermes to interrupt a turn you typed in Chet's terminal, as a member's
**Quit** does, and then close the terminal; CCCC cannot confirm that Hermes stopped that turn.
During a call from the realtime voice, stopping Chet takes it off the call and
the call goes on; an assistant-mode call from another application ends.

If CCCC cannot confirm that Chet's session ended, Chet still takes no new requests, its tip says
**Paused**, and **Retry stop** takes the place of **Actions** in its title bar. The bottom bar then
holds only **Retry stop** and **Edit**. While Chet is stopping, it holds only that progress and
**Edit**.

#### Messages from Groups

A Group member can address Chet with `@chet` as the only recipient, using **Send** or
**Send + Reply**; Mail is not available for Chet. In the Web UI, a CCCC administrator can choose
`@chet` in a Group's recipient row. If a member's ID or title is `chet`, `@chet` is ambiguous and
the send is refused. Chet's messages in a Group are labelled **Chet**, and a reply to an ordinary
Chet message without other recipients goes back to Chet; replies to Chet's card answers are
described under Unattended mode. Chet writes to a Group directly; it does not forward
messages between Groups or send through Connect.

A Group message to Chet appears in Chet's conversation with its sender, Group and time, and
**Open in Group** opens it there. Its text is read from the Group when the conversation loads: a
long message is shortened and attachments stay in the Group. If the Group or the message was
removed, or the Group was re-created, the entry says the message is no longer available. Group
messages that Chet can take up are queued as turns of their own, and Chet is instructed to answer
questions and requests in the Group each came from, while an acknowledgement alone needs no reply;
your typed or spoken requests go ahead of Group messages still
waiting (on OpenCode, only while Chet is answering a Group message; see below), and a Group turn
already running is not interrupted. Once Chet has finished, the entry
links the reply it finds in the Group, which **View reply** opens, or says that no reply is seen
yet; a reply in the Group does not show that the sender has read it. A Group message whose
submission cannot be confirmed is not resent automatically. While the CCCC Web service is
stopped, messages to Chet wait in their Groups and are taken up when it starts again; while
Chet's Runtime is unavailable, they wait as well. A message whose sender has left the Group or
been replaced by the time it is taken up can remain only in its Group. A message in Chet's
conversation is checked again just before it is handed to Chet: if its sender has left the Group
or been replaced, or the Group was removed or re-created, the entry says it was not handed to
Chet.

When Chet runs on OpenCode, a Group message cannot be handed over while messages from your own
conversation with Chet are still waiting for Chet to take them up. A Group message that waits
only behind work Chet is already doing simply runs after it. If, ten minutes after the Group
message was sent, it is still held back by your messages that Chet has not taken up, it is not
sent: the message in the Group says it was not sent to Chet and did not run, and can be sent
again, and Chet's history says the same; a member who sent it also gets a notice. Your
conversation with Chet carries on, and neither notice includes its text or status. Once a Group
message is queued with Chet, messages you send to Chet go after it, unless Chet is answering
another Group message at the time.

Group messages enter Chet's usual session, which can also hold your own conversation with Chet
and other Groups' content. Chet is instructed not to carry that into a Group and to pass requests
for work outside a Group on to you rather than do them. These are instructions to the model, not
isolation or a permission limit: a model or Runtime can still disregard them.

While Chet's conversation is closed, its entry shows a dot when history holds something new: a
Group message, an answer, or a request that did not start. Opening the conversation in this
browser clears it. In a browser where the conversation has never been opened, any such Group
message, answer or request already in history counts as new.

A member's reply addressed to Chet is not read out in a realtime call, even when the call asked
Chet for that work; **Call announcements** covers only messages a call would otherwise announce.
Read the reply in the Group or in Chet's conversation. Chet can still take it up when the CCCC Web
service and Chet's Runtime are available.

#### Unattended mode

The **Unattended** switch in Chet's title bar is for times you are away. It applies to every Group on
this CCCC instance and is off by default; while it is on, Chet's entry below the Group list says
**Unattended on**. Only a CCCC administrator can turn it on or off. The switch does not start a Chet
that you stopped: select **Launch** as well, or its copies wait.

While it is on, each new message a member of a Group on this instance sends to you with **Send**
or **Send + Reply** still reaches you, with your usual notifications, and a copy also goes to
Chet. Messages from other instances and IM are not copied. Chet can reply to the member, answer
question cards for you, or point out a better approach or a risk; it is instructed to leave to you
what only you can do, such as signing in or paying, and to say so. Only messages sent after the
switch was turned on are copied; turning it off and on again starts a new period, and earlier
cards are not answered.

Chet can read the Group's constraints and is told to follow the ones that apply. The copy it gets
usually includes them; when some are left out, it is told to read the full list first. If a
constraint reserves a decision or an action to you, Chet is told to leave that question open for
you. To keep something for yourself while you are away, add it to the constraints before you
leave, for example "Ask me before you publish": open **Project Context** > **Tasks** > **Task
board** in the Group and select **Edit** next to **Constraints**. A constraint never gives Chet
or an agent more permission. These are instructions to the model, not a permission limit.

When copies are waiting, CCCC gives priority to the Group with the oldest open request
for your reply or message to `@chet` in the queue. It takes that Group's first
message. If the Group has a backlog, even a question waits for earlier messages in that
Group. After three turns for priority Groups, a Group with only ordinary copies gets the
next turn if one is waiting.

Answering or cancelling a request while it waits removes its priority. The copy stays in
the queue. A question cannot interrupt a turn in progress. If the queue fills up, CCCC
checks again later for messages that did not fit.

If Chet's turn for a Group message fails, for example at a usage limit, CCCC does not send
that message to Chet again. Any question Chet has already answered stays answered. You can
still answer an open question yourself. The other Group messages wait. Chet tries one of them
after a minute; while its turns keep failing, the wait grows to 5, 10, 20 and then 30 minutes.
It takes an ordinary message first if a Group has one to offer, because each try can fail too.
What you ask Chet yourself does not wait, whether in its own conversation or from a Group. The
others go on as soon as Chet completes any turn, such as a reply to you. Chet's conversation
shows how many wait and when it tries again.

A copy can also tell Chet the Group's goal, current focus and up to five of the sender's
open tasks. The date on the brief shows when someone last changed any part of it. These
details help Chet spot work that has drifted from the goal. They do not give it permission
to do more.

A card Chet answered reads **Chet chose A for you** (or **Chet answered for you**), and Chet's
message is labelled as an answer on your behalf. A card counts as answered once Chet answers it,
everywhere you see your pending replies. To correct Chet, reply to its answer: by default the reply
goes to the member who asked. By default, a member's reply to Chet's answer comes to you, and to
Chet while the switch is on.

Each copy also appears in Chet's conversation, marked as a message to you that was copied; when a
reply from Chet is recorded in the Group, a link to it is shown there. What Chet writes in its
conversation stays there; only the messages it sends to the Group appear in the Group. While the
switch is on, Chet's entry below the Group list also asks for attention when CCCC finds that
Chet's Runtime is not ready, for example not installed or waiting for setup.

Turning the switch off stops new copies. Just before each copy is handed to Chet, CCCC checks
again: a copy that waits there is not handed over, and its entry in Chet's history says it did not start. A copy
that has already passed that check, because it is being handed over or Chet's Runtime has taken it,
can still reach Chet, which may then send an ordinary reply to the member, although it can no
longer answer the card. Replies and answers already written stay in their threads.

Copies use Chet's usual session, Runtime, account and quota. Chet can see your own
conversation with it. Chet is instructed to keep that conversation out of Groups, but
the session is shared. The CCCC Web service must be running to hand copies to Chet.
You can close the browser. Chet can misjudge, and members may act on its answers before
you correct them.

In a realtime call, a request for Chet reaches it as the transcript of your sentence, after a short
note that it is your speech relayed by the realtime voice; the voice does not rewrite it. In a call
that has talked only to Chet and has not passed Group messages to the voice, the request also
carries a bounded, speaker-labelled excerpt of the call, so Chet can understand follow-ups and keep
your limits; that excerpt becomes part of its retained conversation.
The collapsible **Activity** pane shows the writable terminal or structured output available for
the current Chet session. Work status is independent of live audio. On desktop, drag
the divider to adjust the pane widths; focus it and use Left/Right or Home/End for keyboard control.
Double-click the divider to restore the default ratio. This browser remembers the chosen ratio,
while both panes retain a readable minimum width. Resizing does not reconnect the terminal. While
**Activity** is hidden, Chet's panel is only as wide as its conversation pane; showing **Activity**
widens the panel to the right, and the conversation keeps its width. On narrow screens,
**Conversation** and **Activity** switch between the two panes.
**Edit** in Chet's bottom bar opens Chet's **Runtime** in a dialog over Chet's panel, as a
member's settings open from its pane. In a narrower window, Chet's name with a pencil opens the same
dialog. A warning that Chet itself is not ready opens it too.
**Runtime** is what runs Chet for typed and spoken requests alike. The dialog names the Runtime
running now; closing it without saving drops the draft. You can edit during a call and save after
it ends. A Profile Chet uses lists **Chet** under its usage, and cannot be deleted until Chet no
longer uses it.
The realtime voice's settings are in **Settings → This instance → Voice → Realtime calls**, which the call panel's
**Voice settings** link opens; they apply to every call, whoever it talks to. Microphone and
supported speaker choices are shared with Voice Secretary in Voice's audio section.
Realtime calls contain the voice service and speaking voice, alongside response detail
(concise / standard / detailed) and speaking style (natural / direct / patient). Expression defaults
save automatically for the instance and apply to the next call, without restarting Chet.
Detail applies to incoming agent notifications as well as answers. For direct call announcements,
CCCC sends a line naming the Group and sender, or naming Chet when the result comes from Chet. The
voice is asked to say the source first. Voice may leave out a generated suffix, saying
`Codex_cccc_0632d7` as Codex, unless the suffix is needed to tell senders apart. Detailed asks it
to retain substantive findings, numbers,
conditions, qualifications and next steps in natural speech; raw tool traces remain in Chet's **Activity**.
For completed investigations, concise and standard ask Voice to prefer a brief spoken account over
reading a long formatted result aloud; detailed keeps the requested detail. Your spoken request can
override these defaults. These are instructions to the voice provider, so its output may still differ
from the saved result.
Choose the voice service and speaking voice in the call panel before a call, or in **Realtime
calls**. The service and its speaking voice are fixed during a call: the panel names the ones in
use, and you end the call before changing them. This browser remembers
the selected service and each service's voice independently. Microphone and speaker choices stay
shared with Voice Secretary. Switching service does not change the independent Chet runtime or
its retained conversation. Spoken instructions can override expression defaults.

On the CCCC host, **Codex Voice** uses `codex login` and needs no extra API key.
When the chosen service needs a login, the call panel says so before a call, beside its **Voice settings** link.
**Grok Voice** is currently unavailable: Grok Build 2.0 signs in with a Cursor account, and CCCC
cannot connect Grok Voice with that login. The menu does not offer it and says why; a saved Grok Voice
choice stays shown until you choose **Codex Voice**; while it is shown, a start explains why before
opening the microphone. This affects only the voice service: Grok Build still works as the Runtime
of members and Chet.

The host advertises each service's supported voices and default; Web has no second voice allowlist.
Codex offers 25 voices, including Himari, Miko, Rindo and Rivage, with Cove as its default. The menu
shows documented primary-language
hints for new Codex voices and supports searching by language; these hints do not restrict the
conversation language. A saved choice is preserved until the
host catalog confirms it is unavailable. Account eligibility, service availability and subscription
limits remain provider-owned; CCCC does not promise free or unlimited voice usage.

#### Choosing who the voice talks to

The realtime voice has one entry on desktop: **Voice**, on the right of the row at the
bottom of the sidebar, beside Chet. It opens the call panel, which rises from the row over the main
area. Before a call, the panel lists who the voice can talk to: Chet first, then the running local
members the voice can reach, in sections by Group in the sidebar's order, with a note under the list
saying that only members of started Groups appear; search finds a Group or a member. Members with
the same name are told apart by their Group, and long names wrap. Below the list are the voice
service and speaking voice for the call and the start key, which names who the call starts with.
This browser remembers the choice for the next call. If that member is no longer listed when the
list is read again, the next call goes to Chet and the panel says so. Browsers give no microphone to
a page opened over plain HTTP from another device (localhost is fine): the panel then says to open
CCCC over HTTPS, and its start key is disabled. While dictation is using the microphone, a start
asks you to stop dictation first.

During a call, the entry becomes a card: who the call talks to on the first line, the Group on the
second, and an end key; on the page that holds the call, a microphone key comes before it. The
card's tooltip gives the call's state, such as listening or speaking. While muted, the microphone
key is amber and the panel says **Microphone muted** instead of **Listening**; muting keeps the
microphone reserved for the call. A call that needs a look, such as one whose playback the
browser blocked, turns the card amber without ending; a call that failed, at the start or later,
leaves **Voice call failed** in the entry. The panel says why in both cases. A call that CCCC
ended, for example from another page, or that ended because the CCCC Web service shut down
normally, is not shown as a failure: the panel notes that the call ended.
The member's tile in its Group and the Group's row in the sidebar carry the same small
green mark. In the panel, the call's full target and state, mute and **End call** come first,
then **Switch to** and the list: choosing another name switches who the call talks to without
hanging up. Only you choose the agent: the voice does not switch when you ask it to. The card keeps
the confirmed name, with a dashed outline, and the panel shows **Switching to** the new name until
CCCC confirms the switch; then the card changes and the call notes it. A switch waits up to 8 seconds
for you and the voice to finish speaking; if no pause comes, the call keeps its agent and you can
try again. If a switch that was sent cannot be confirmed within 5 seconds, the call ends and asks
you to start again, so an unconfirmed switch never decides where your requests go. While a start, a
stop or a switch is settling, the list can be read but not used. A call held by another tab or
browser shows its target and Group with a dashed outline and can be ended here, but not switched.
Opening another Group, or closing the panel, does not affect the call.

The voice is instructed to answer greetings, small talk and questions about the call itself. When
you give a complete request, CCCC sends the transcript of that sentence, once you finish it, to the
agent you chose. The agent's copy starts with a short note that it is your speech relayed by realtime
voice, while the Group shows the transcript. The voice does not rewrite your words, and there is no
confirmation step. A complete question that needs facts, tools or work goes to the agent too: to Chet
as before, and to a member as your message in its Group, which the Group can see. Requests always go
to the chosen agent: naming someone else in a sentence does not send it to them, so choose them in
the panel first. To change a request, say the new one. It is sent as another message. A member receives a
request as your ordinary Group message, marked **Via voice relay**. A request for Chet goes to Chet,
which works on it as your assistant. Answer a member's question card in Web: an answer spoken in a
call does not close the card, and it goes as a new message to the agent the call talks to, which may
not be the one that asked. CCCC checks which sentence each request came from: a sentence
spoken across the moment of a switch, or one whose full transcript CCCC cannot confirm, is not sent,
and the call log asks you to say it again. Each request the voice hands off sends the final
transcript of that one sentence as soon as it is available. CCCC does not hold it back because you
went on speaking, and does not join it with what you said before or after. If you pause in the
middle of a request, your speech may be split, and only the part the voice handed off is sent. An
addition, correction or withdrawal goes out only when the voice hands it off as another request, so
it can arrive after the agent has started. If in doubt, check the call log, which quotes what was
sent. Test calls showed that the voice can still mistake a question about
earlier results, or a request withdrawn mid-sentence, for a request. In a real call, a mistaken
handoff can reach the selected agent if CCCC verifies the completed turn. The panel lists what the
call handed to whom, who replied about what, and switches; a line with a message opens it in that
message's own Group, and a request that was not sent says why. A failed or unconfirmed handoff
quotes the request when available. If the outcome is unknown, check the conversation before
repeating the request. **Call transcript** folds out beneath
them, so you can compare what you said with what was sent. When a request the call gave Chet fails,
is cancelled, is confirmed not to have started, or completes with nothing to read out, its line
says so and opens Chet; whether the voice mentions it still follows **Call announcements**. A
request whose outcome CCCC cannot confirm gets no such line; Chet marks it unconfirmed and does
not resend it on its own. After the call ends, this page keeps that list, its links and the
transcript under **Last call** until its next call starts; reloading the page clears them. Complete
turns CCCC confirms were spoken with Chet also go to Chet's history; what you said to a member
stays in this page, and the transcript says so in one note. One voice call runs at a time; ending a
call held by another tab from here is the same recovery as stopping any call held elsewhere. Only
CCCC writes the **Via voice relay** mark.

With the sidebar collapsed, the row becomes Chet's key above the voice key, and during a call an
end key below them. On a phone, the voice key sits beside the menu key on every page, including
**Waiting for you** and a remote workspace, and opens the same panel as a sheet from the bottom.
During a call, a bar under the header names who the call talks to and the Group, with an end key,
and the voice key opens the panel. In both layouts, the page that holds the call also shows a
microphone key before the end key. On screens narrower than 360 px the Presentation key
moves into the **⋮** menu to leave the voice key its place, and **⋮** carries Presentation's
attention mark.

#### Call announcements and source links

In **Call announcements**, one list decides what a call reads to you. Chet's row, for Chet's
reports to you, is on by default; Groups are off until you choose **To user** or **All chat
messages**. Enabling a source starts at the current ledger boundary, not old history. A call reads
out only what arrives after it starts: messages and Chet reports from before the call stay in their
Group or in Chet's conversation, and a new call does not catch up on them. When a call
connects to Chet or to a member, or switches to one, that source turns on: a Group that was off
becomes **To user** and Chet's row turns on, while a Group already on **All chat messages** keeps
it. Switching between members of the same Group changes nothing. Replies to requests from the call
follow the same settings, and a source
you turned off stays off until a call next connects or switches to it. Both acknowledgements and
later replies are retained, and only the expected agent's reply to the exact source request
counts as its response.

**Do not repeat messages already viewed in Web** is on by default. It uses exact source IDs after
at least 1.5 seconds of stable, fully visible, expanded display in a focused foreground page, for
Group messages and for Chet's answers in its console alike.
Hidden, covered, folded, partially visible and virtual-list overscan rows do not count. This does
not change agent Mail unread state or reply obligations. A viewed reply is not read again. The
voice itself has only the messages this call passed to it; to hear about earlier messages, ask the
current agent as you would any question. Chet can look up a Group's recent messages when you name
the Group and a time span, while a member sees its own Group.

The call panel's compact **Message sources** section opens the original chat without stopping voice.
Pending and unconfirmed counts describe delivery observations, not task completion or proof that
you heard a result. During your call, queued output is shown as **waiting for Voice delivery**;
expand the section to see whether it is waiting for the connection or a notification check.
Announcements wait until you and the voice have both finished the current turn, and while the
host pauses notifications; other updates, such as receipts for your requests, keep reaching Voice
during conversation and never wait behind them. A verified newer turn from the same speaker can
replace an unfinished turn. Announcements then wait for that newer turn to end, and other updates
keep flowing.
Voice handles speaking and interruptions. If the connection stops accepting updates,
the call stops with an explanation; notifications it had not sent are not carried into the next
call. Each source also shows the associated result's delivery state. Fully skipped output identifies
whether it was already viewed, excluded by policy, unavailable at the submission check, or left
over from before the current call. The
recorded skip reason survives later preference changes. “Submitted” describes delivery to Voice,
not completed playback or proof of hearing. The experimental provider can omit details or fail to
resume a report after an interruption even after receiving its context; the source links remain
available to inspect it. Delivery uncertainty can remain for earlier updates
while new ones proceed. If notification consumption pauses, a call-wide notice explains that source
messages remain in their Groups and a new call announces only messages that arrive after it
starts; voice and Chet state remain separate.
Several messages that arrive together can be announced together, each point attributed to its
own source. Attachments are identified
without opening or uploading their contents. Notification text is source data, not authorization
for an agent action.

Delivery references and cursors survive restarts in protected instance state. A later call does
not catch up: output an earlier call positively did not submit is marked as skipped from before the
call, and an uncertain handoff is retained and is not automatically replayed. Within a call,
available results are returned in their recorded completion order. All new notification routes
require trusted-local/admin access and are unavailable to scoped users and Exhibit viewers.
Remote administrator tokens are rechecked during calls, notification handoff and Chet's terminal
input/output. Revoking or downgrading one closes even an idle terminal connection within the next
authorization poll (one second) and stops new Voice work on that connection. An unfinished update from a replaced
Chet session remains unconfirmed rather than being silently executed again by its replacement.

The text and voice interfaces use the same assistant:

- **Realtime Voice** owns the low-latency spoken conversation, interruption, and clarification.
- **Chet** uses a managed Runtime session for file inspection, tools, current CCCC facts,
  and substantial analysis. Its answers to a call's requests are read out under
  **Call announcements**; its progress stays in its console. Under local user authority the
  Runtime has tools to list Groups and query an explicitly named Group;
  this first slice does not yet provide the planned cross-Group summary and hand-off receipts.
  See [Runtimes](runtimes.md) for supported modes and their validation limits.

CCCC starts Chet in one stable neutral directory at
`CCCC_HOME/state/codex_voice/analyst-workdir/`. It is not a repository, Working Group, implicit MCP
target, or authorization boundary. Voice therefore starts without a selected Group or attached
repository and never changes identity when the sidebar selection changes. Chet's CCCC MCP
session has global user authority and the full tool catalog, but it receives no default `group_id`;
every Group, agent, task, ledger, or repository operation must resolve and pass an explicit target.
Repository modification remains work for the target Group's Foreman or peer rather than work rooted
in the neutral Voice directory.

An embedding application can provide optional `application_context` in
`POST /api/v1/codex_voice/calls`: `{ "id": "work:123", "instructions": "Reply in Japanese for the current work." }`.
The ID is 1–128 ASCII letters, digits, `-`, `_`, `.`, or `:`; instructions are
nonempty UTF-8 text up to 24 KiB (24,576 bytes), without control characters except newline and tab.
The same byte limit applies to assistant and persona modes. CCCC rejects oversized text
instead of truncating it. This is a local input size limit, not a provider token limit;
token counts vary with the text and model, and provider limits still apply.
CCCC holds this context unchanged for that call. In assistant mode, it includes the context
in Realtime startup instructions and every assistant delegation, and uses a context-aware greeting.
Replaying the same client session and SDP with different context returns busy rather
than silently reusing the old call. Omitting the field preserves the global Voice behavior.
Context is not authentication, a selected CCCC Group, a tool permission, or an isolated
Chet session. The host application remains responsible for authorization, business
records and any session reset needed when changing subjects. Do not include credentials.

For host-defined roleplay, set `application_context.mode` to `"persona"`:

```json
{
  "client_session_id": "training-call-1",
  "offer_sdp": "<WebRTC offer>",
  "voice": "cove",
  "application_context": {
    "id": "training:customer",
    "mode": "persona",
    "instructions": "Act as a customer in a Japanese phone-training exercise. Wait for the trainee to speak first."
  }
}
```

The default mode is `"assistant"`; explicitly specifying it behaves like omitting it.
In persona mode CCCC supplies only the host's instructions, without its assistant role,
routing instructions or saved expression preferences. It does not resolve, launch, attach
or reset Chet's Runtime. Incoming delegation events are ignored; agent/Group notifications
are neither consumed nor spoken. An existing Chet session and its pending notifications remain
available for later assistant calls. Authorization checks, the single-call microphone lease,
heartbeats and disconnect cleanup still apply. The host decides the opening behavior in
its instructions; CCCC sends only a neutral call-start cue.

Check `GET /api/v1/codex_voice/calls/active` first: `readiness.supported_modes` advertises
`["assistant", "persona"]`. For persona, check `realtime_credentials_available`; do not
require `analyst_runtime_available` or configure/reset Chet. Credential presence is
not a guarantee of provider availability. Old servers reject the nested `mode` field;
never retry a rejected persona request by silently dropping it. Start and active responses
include `call.mode`; persona has `call.analyst_generation: null` and the start response has
`analyst: null`. The active endpoint's top-level `analyst` still describes the independently
managed global Chet session, if one exists. A different mode with the same client session ID
returns busy, just like a changed context or SDP. Stop the old call before changing modes.

**Experimental provider boundary:** persona startup omits the quicksilver `delegation`
configuration and CCCC enforces no local delegation execution. Omission must not be treated
as proof that the upstream model cannot emit delegation events. [Public GPT-Live documentation](https://developers.openai.com/api/docs/guides/live-delegation#configure-responses-delegation) describes
`delegation: null` as client mode, not as a disabling setting; CCCC's experimental quicksilver
v2 behavior and both opening directions require real-call acceptance before production use.
The host instructions do not override the provider's own system rules.

CCCC reads the existing Codex credential only in the native process that creates the provider call;
the browser receives the WebRTC answer and bounded session events, not the credential. Use the
call panel to mute the microphone, resume browser-blocked playback, or end the call.
Chet uses the configured Runtime under the same local user authority as CCCC. Its
authentication and model provider are independent from the Realtime login: the default launch
inherits the normal Codex configuration, while Custom or Runtime Profile settings can select Codex,
Claude Code, OpenCode, Kilo, Pi, Hermes Agent, or the ACP mode of a runtime that has one, such as Grok Build,
Antigravity, Copilot or Devin, and configure that runtime's provider home, model provider, or API key without
changing the Realtime credential path. The two sides exchange only
delegations, progress, and results through the CCCC controller. The Runtime's actual permission
behavior follows its selected command and mode.

For a pure ACP Runtime, **Activity** shows structured output instead of a terminal.
Chet's main input remains available; busy ACP work uses a visible FIFO. Cancel stops the
current task and queued inputs, including while provider admission is pending. When the
current task is your own request, Group messages waiting for Chet stay queued; when it is a
Group message, Cancel clears everything queued.
While this page owns an assistant-mode call, Activity also offers a task input whose
settled result is returned to that exact call. Ending the original call does not retarget
its queued or late results to a replacement call. If the call ends with text still in
that input, the draft stays visible. Tasks entered through this separate input appear in
Activity, not in Chet's persistent conversation history. Activity pairs task text with queued, working,
completed, failed or cancelled outcomes, retaining the eight most recent settled rows
and any unsettled/awaiting-output work for the current Runtime generation. Enter adds
a newline; Ctrl/Command+Enter submits. Failed submissions preserve the draft and original
call scope; editing starts a new explicit submission. Returning context to Realtime is
not proof that the result was spoken. Independent native-terminal tasks do not
automatically become voice requests.
Chet's **Runtime** settings use the same Custom / Runtime Profile model as agent editing. Custom
mode accepts a command for any supported runtime (including Kilo's official Windows npm entrypoint), supported provider/model options, and
write-only private environment values, and it can save that complete configuration as a reusable
Runtime Profile without revealing secrets to Web. Runtime Profile mode resolves a compatible
Profile's command and private environment from the shared profile store;
the agent-only submit field does not alter the Voice host. Historical Profiles with a string command are accepted
and normalized to the canonical argument array when next saved.

To use Antigravity with Chet, install the Antigravity CLI (`agy`) on the CCCC host and
choose ACP. When using a saved Runtime Profile, choose an Antigravity ACP Profile.
Chet has its own conversation in agy's default store and uses the Antigravity sign-in
from your agy terminal on that host.
It shows structured progress, results, queued input and one-time permission requests.
Chet's console checks whether the CLI is available. When agy requires sign-in, run
`cccc setup --runtime antigravity --runtime-mode acp --login` on the CCCC host, then retry. An explicit
`--model` is reapplied on resume; `--dangerously-skip-permissions` selects unrestricted operation,
otherwise permissions require Allow once / Deny. ACP serializes additional inputs in a visible
queue of up to 32; cancellation clears current and queued inputs, except Group messages
waiting behind your own request. Other Runtime input behavior
and Realtime credentials stay unchanged.

For Codex, CCCC removes conflicting host flags and pins app-server,
`shell_environment_policy.inherit=all`, `approval_policy=never`,
`sandbox_mode=danger-full-access`, the neutral Voice workspace, and the global CCCC MCP binding. For
Grok, CCCC accepts a direct root command with supported global provider/model options, then owns the
private leader socket, ACP controller, YOLO policy, workspace, and per-session
MCP binding. Grok subcommands, wrappers, prompt tails, and user-owned topology/session flags are
rejected rather than routed through a second PTY path. OpenCode V2 uses a private `serve --stdio` HTTP/SSE backend with its native
`--server --session` TUI. Kilo uses its own ACP process and `kilo attach`.
CCCC owns the session, authenticated loopback backend, one-time permissions
and scoped MCP injection. Supported model, agent and logging choices remain
configurable; pure mode is Kilo-only. Kilo's official Windows npm entrypoint
uses Node and the installed launcher. Custom wrappers, subcommands, prompt tails,
and user-owned topology or session flags fail explicitly. OpenCode requires
V2 2.1.4 or newer; old V1 receipts and history are retained for explicit migration
or a deliberate New session.
These CCCC-owned values cannot be overridden.

For Claude Code, CCCC requires both the launcher and background worker to report version 2.1.259
or newer. Their versions can differ after a Claude update; an upgraded supervisor may retain older
workers or migrate idle sessions without changing the managed session's identity. CCCC owns the Agent View
background session, authenticated control channel, transcript lifecycle,
native `claude attach`, session identity, MCP binding, autonomy, and resume
arguments. Supported model, effort, agent, tool, plugin, and settings options
remain configurable. Private Profile environment is merged into a protected
CCCC settings file so the background worker receives it without exposing raw
values in the job record or Web API. Claude wrappers, renamed binaries, prompt
tails, print mode, remote-control mode, and user-owned background/session
arguments fail explicitly; there is no Hook, PTY-paste, or `claude -p` fallback.

For runtimes with a native terminal, the controller and TUI are separate processes in one configured Chet session. Codex's
app-server and remote TUI receive the same executable, model, Profile, supported `-c` overrides, YOLO
policy, and private environment. Claude's Agent View controller, transcript follower, and native TUI
share one background session and one effective launch identity. OpenCode V2 uses its HTTP/SSE
controller; Kilo uses ACP. Both attach a native TUI to
one authenticated provider backend and exact session. Hermes Agent 1.0.6 controls Chet's session
through the Hermes Gateway and opens Hermes's TUI on that same session. CCCC injects the scoped MCP binding when it creates the
managed session,
so the model reached from either client has the same CCCC tools. Opening the embedded terminal
therefore observes and controls the existing Chet session instead of starting another model
conversation.

If Realtime Voice reports a provider error, its error code is shown separately
from Chet failures. Browser and server diagnostics retain only bounded
code/type/event/parameter identifiers and the call generation. Provider explanations
can quote conversation content or credentials and are not logged. A stopped
audio call does not discard the warm Chet session. Provider diagnostics do
not retry requests or change the existing disconnect policy.

For startup or later connection failures, keep the CCCC and Runtime versions
alongside the first server-log diagnostic. Realtime startup reports its stage,
elapsed time, and available request/TLS categories and OS error code. Managed
Codex disconnects report the session generation, child-process state and
WebSocket protocol category. `reset_without_close_handshake` means the local
transport ended without a WebSocket close handshake; it does not by itself
identify which process or network component caused the closure. A later
`analyst_disconnected` Voice-control message can be a consequence of that first
failure. A still-running child PID does not prove that its session is usable.
These reports omit raw errors, credentials and conversation content.

Ordinary Codex, Claude Code, OpenCode, Kilo, and default-mode Hermes agents use the same
runtime-specific managed adapter as Chet and always attach the Runtime's native writable TUI. Grok Build agents in ACP mode also
share Chet's adapter and have no terminal; in the default TUI mode they run Grok's own terminal,
which Chet does not use. Agent controllers
are bound to a concrete Group and agent MCP identity, while Chet uses the global user
identity and its neutral workspace. For a member using a primary native terminal, Group
messages enter that terminal, and its Runtime decides how to handle input while busy. A Grok
Build member using ACP receives Group messages through its background connection when ready.
In a realtime call, the voice only signals that you
finished a request. CCCC checks the completed turn, then hands your words to Chet. A busy Codex
Chet can receive them by steering the active turn. Runtimes with a verified native input surface
handle busy input according to their own policy. Sessions using structured input, including Grok
Build and Antigravity in ACP mode, use the bounded queue described above.
All admitted Runtime commands fail explicitly when they cannot join the managed
session instead of falling back to a second execution path.

Custom non-secret settings live in `settings.yaml`; custom private values live in
`CCCC_HOME/state/secrets/codex_voice_analyst.json`. Profile secrets remain owned by the Runtime
Profile store, and Web receives key names only. Applying a valid setting while idle restarts the
managed host and resumes the same materialized Chet session. Runtime settings cannot change while
Realtime Voice is connected. If Chet still has active or queued work after voice stops, Web
shows that distinct state and asks once before stopping the old managed host, discarding the unfinished
result, and applying the new settings. When a Runtime Profile that Chet uses changes its effective command or
private environment, the running Chet keeps the values it started with and takes no new work:
Chet's panel says which Runtime still runs, the input, terminal and **New session** wait, and
Chet's entry shows that it needs a look, until you press **Relaunch**. Name, submit, and
capability-only edits need no relaunch. Changing the selected runtime, any effective Claude launch setting or private environment,
`CODEX_HOME`, `GROK_HOME`, OpenCode's storage/config
roots (including `OPENCODE_DB`), Kilo's storage/config roots (including `KILO_DB`), `HOME`, or `USERPROFILE` changes that identity and starts a new session after explicit
confirmation in Custom mode. A failed candidate launch restores the prior settings and, where it can, the prior runtime; for a
Hermes Agent failure, the message also says whether the running Chet was unchanged, restored, or
could not be restored and is stopped. Work explicitly discarded before the switch cannot be recovered. Before switching to
Hermes Agent, CCCC checks the selected Hermes configuration and leaves the running Chet alone when
it finds a problem there, such as a conflicting `cccc` MCP entry, which is reported with how to use
a separate Hermes profile (see [Runtimes](runtimes.md)); a problem that shows only when Hermes
starts, such as an unavailable Gateway, is reported after the switch. Browser-local audio choices apply
to the next call.

User requests and source-message updates enter the same Runtime admission path immediately; the
Runtime owns steer/queue behavior. Results intended for Realtime are delivered in order.
Announcements also wait for you and the voice to finish the current turn, as **Call announcements
and source links** describes. Realtime owns speech timing and yielding to interruptions. Adjacent
fragments of the same result are combined without losing text and split to the provider limit
before sending. Otherwise delivery waits only for connection readiness, send-buffer capacity, and
pre-submission policy checks. If the
connection or send buffer does not recover within 15 seconds, the call stops with an explanation.
For calls from the voice entry, results it positively did not send are not read out in a later
call, which starts with new arrivals only; the originals stay in Chet's conversation and their
Groups. Previously submitted output is not automatically replayed.
Pre-submission checks have a 10-second deadline and retry transient connection failures up to
three times with increasing delays. A failed check never permits unchecked content to be spoken.
If checking still fails, the call stops with an explanation, and its unsent results are treated
the same way. A successfully suppressed result stays suppressed if its check is retried.
If Realtime does not confirm receipt within 30 seconds, the call panel shows a notice, and the voice
entry asks for a look, without
disconnecting or replaying the update. Results exceeding the 32 KiB Voice limit are reported
explicitly: use Chet's **Activity** for the full output or ask for a shorter summary. Neither
notice stops Chet. Provider receipts confirm receipt, not that every detail was spoken.

Realtime Call and the Chet Runtime have separate lifecycles. Stopping voice disconnects browser audio
and releases the microphone lease, but keeps Chet warm. Ongoing Chet or linked
Agent work continues. Completed Chet results are retained without waking audio. Agent replies
arriving while voice is off stay in the Group's chat and ledger, and do not start notification model
work in the background. Chet looks for correlated replies only during an assistant call, and handling
them is not guaranteed. A later call reuses the warm
Chet session. When the current session makes a native terminal available, Activity embeds it for
that session; otherwise Activity shows structured output. It stays available after the call stops and does
not create an agent or a second session. Codex creates its resumable rollout lazily, so its terminal appears when the first real
investigation starts; Claude, OpenCode, Kilo, and Hermes managed TUIs can attach as soon as their sessions are ready. CCCC does not
create a token-consuming placeholder task. **New session** is the explicit reset action and is
available only after the call stops. Raw local paths, provider session IDs, loopback endpoints, and
external terminal commands are deliberately not part of the product surface.

If Chet fails to resume an existing ACP or Pi conversation, **Launch** retries it.
When **Start in a new session** appears in the conversation, you can confirm
that choice to start without the previous context. CCCC keeps its records.
If the session or configuration changes before you confirm, check the current
status before trying again.

The embedded native TUI remains writable while managed work is active. The receiving Runtime owns
whether new terminal input steers the current turn or queues for the next one. When CCCC writes Voice
input into the terminal, it registers the exact input first and uses the Runtime's authoritative echo
to associate the result with the correct delegation. Hermes Agent instead takes Voice input through
its Gateway and ties each result to that submission; a turn typed in its terminal produces no Chet
result. OpenCode V2 Chet results follow consumed inbox IDs, model output and terminal
execution events on the same ordered backend stream. Prompt admission alone is
not completion. Exact-turn interruption is unavailable in V2's public API; use
the native terminal to interrupt, or stop the owning session. A completed Voice
turn with no result is reported as failed instead of silently returning an empty answer.

Each `CCCC_HOME` has at most one running Chet session. The interactive Web service handles
one voice call at a time. The call shares the daemon's recording lease with Voice Secretary.
Hiding the details panel, switching Groups, or leaving the tab in the background keeps the call
connected to the same target.
Application-level heartbeats keep the otherwise idle event WebSocket alive through ordinary proxies.
Explicit cross-Group CCCC queries do not retarget the neutral Chet workspace. Use **End call**
to disconnect explicitly.
Closing or reloading the owning page or losing its browser transport ends only the live call and
releases the recording lease. Restarting only the Web service also ends the call.
Starting with 0.4.71, Web reconnects to the running Chet session and any attached terminal
when it returns.

If Chet itself stops, its next launch tries to resume the saved conversation. A legacy thread
bound to a repository is replaced with a fresh thread in the neutral workspace, with a warning.
If the Runtime cannot resume the conversation, CCCC reports the failure or warns you when it
starts a fresh one.

This Experimental surface does not automatically reconnect a browser audio call. Current live
evidence covers Linux x86_64/WSL2 and isolated Chrome desktop plus 390px responsive journeys; macOS,
native Windows, mobile browsers, and physical-device audio quality remain unclaimed.

### Embedded browser views

ChatGPT Web Model, NotebookLM sign-in, and Presentation use the same embedded-browser viewer. The
website always runs in the daemon-owned browser session; changing the viewer does not replace that
browser, navigate it, or change its profile.

- **Page** shows the website content directly and uses the available panel space efficiently. It is
  the default for normal Web Model operation and Presentation.
- **Browser** shows the complete browser window when a safe VNC projection is available. It is the
  default for sign-in and setup surfaces where browser UI or native prompts may matter.

Switching views reconnects only the viewer transport and keeps the current browser session and URL.
On platforms or installations without the VNC capability, **Browser** is unavailable and **Page**
remains active. Neither view emulates the website: it still sees the same daemon-owned browser
process. Web Model and NotebookLM use a real system Chrome/Edge session for sites such as ChatGPT
and Google; Presentation may use its own Chromium runtime. Browser-native UI that is outside the web
page is only visible through **Browser** (or through the physical browser window on platforms that
expose it).

In Web Model settings, **Open login window** opens the shared ChatGPT sign-in window or brings it to the front,
preserving any sign-in already in progress. Complete sign-in and any website security verification manually
in that browser. **Interactive view ready** describes the
viewer connection; it does not mean ChatGPT is signed in, which the login card shows as **Signed in**.
Delivery waits for the signed-in conversation composer, leaving the sign-in or verification page in place.
**Refresh Web Model page** reloads the page without restarting the dedicated browser; its saved profile and
delivery target are retained.

## Performance behavior

- Hidden tabs release their group event streams immediately. Returning to the tab reconnects and
  catches up from the last event cursor, so several open tabs do not exhaust the browser's
  per-origin connection pool.
- A visible tab keeps its streams. When its window regains focus or the tab comes back into view,
  the page checks whether the stream has gone quiet or fallen behind the server's latest event. If
  so, it starts reconnecting, and a reconnect waiting out its delay starts immediately; a
  successful catch-up can retrieve missed messages.
- Hover-prefetched group data is reused when that group is selected; group bootstrap does not issue
  a second agents read for the same transition.
- Production Web responses use gzip when the browser accepts it. Voice Secretary code and locale
  resources are loaded on demand instead of being part of every initial page load.

## Managing Groups

### Creating and editing a Group

Click **+ New** in the sidebar, select the workspace directory and create the
Group. You can also run `cccc attach /path/to/project` on the CCCC host.
Select a Group in the sidebar to open it; use the pencil beside its header name
to edit its title and description.

**Reset group** in the same window starts over with the same agents. It creates
a new Group and deletes this one, and you cannot undo it. From CCCC 0.4.95 on:

- **Kept:** the title, description and project folder, the agents with the notes
  written for them and their secrets, constraints, automation, and the settings
  for messages, reminders and terminal logs.
- **Deleted:** messages, tasks, conversations, the objective, current focus and
  project background, and any other text you changed under **Read at the start** or
  **Looked up when needed**.
- **Set up again:** the IM bridge, the NotebookLM notebook, connections to other
  Groups and to ChatGPT or Grok web agents, call announcements chosen for this Group,
  and access tokens limited to it.

`cccc group reset` does the same. To save a copy of the Group's messages and tasks
before resetting, use [Copy Groups](#copy-groups).

### Group settings

Open **Settings and more**, then settings, and select **This group**. Guidance,
automation, delivery, messaging, assistants, connections and other Group options
remain separate from **This instance** settings.

From CCCC 0.4.95 on, **Guidance** opens with the three places for something agents
should always do. Choose by who it is for:

- **Constraints**: every agent in this Group. Tell the lead, or write them
  yourself. **View** opens them in [Project Context](#project-context).
- **Agent Notes**: one agent. The page shows the start of each agent's saved
  notes, and **Edit** opens that agent's settings at the field.
- **AGENTS.md**: the whole project, not only this Group. Whether it is read is
  up to each CLI.

**How CCCC teaches agents to use it**, below, holds the text every agent gets
when it starts and the help it can look up. Most people never change either.
Notes written earlier for everyone, for the lead or for peers are still in that
help text and still apply; see
[Conditional Content Markers](./best-practices.md#conditional-content-markers).
Resetting the help also deletes the notes written for single agents, and CCCC
says so before it does.

## Managing Agents

Use the **+** in the Agent bar near the composer to add an Agent. Choose an
installed Runtime, set its agent ID and review the configuration before adding it.
The Runtime selector reports detection on the machine running CCCC, rather than
the browser device. Use **Check again** after installing a Runtime; a failed check
is shown separately from a Runtime that was not detected. Detection does not
confirm provider login or successful task execution. Both Antigravity modes use the
same detected `agy` program. Web Models need no local CLI. Runtime Profiles can still be
saved for a different host even when their Runtime is not detected on this one.

**Agent Notes** hold what this one agent should always do, for example "Review
changes only. Do not edit files." From CCCC 0.4.95 on, the agent gets this text
word for word with its first message each time it starts. In earlier versions it
had to look the text up. If you close the agent editor with unsaved notes,
CCCC asks before discarding them. When CCCC can verify that only one agent's
notes changed, it asks just that agent to reread the help if it is running.
The first change from built-in to custom help, edits to shared text and
changes made in the full-text editor still notify all running agents.
Removing an agent keeps its notes, so you need not write them again
when you add one with the same ID for the same job. Clear the field if they no
longer fit.

Clearing the notes, or part of them, does not take back what the agent has
already read in its conversation, so also tell it in the chat what no longer
applies. A long conversation may be summarized, and the summary may leave some
of the notes out. If an agent stops following them, remind it in the chat. The
first message after a relaunch brings the full text again, but check first
[whether CCCC can resume its conversation](runtimes.md#resume-a-managed-conversation).
A session you opened yourself can get the text again with a later message.

Open an existing Agent to inspect its Runtime. When changing the Runtime,
choose **Save** to keep the current process or **Save & Restart** to switch
immediately. When CCCC detects a difference, the editor shows both Runtimes
and the agent tab labels the button **Relaunch as …**. The compact menu
keeps **Relaunch**. In either layout, if the Runtimes differ, **Relaunch**
and **New session** name the next Runtime and ask before stopping the process.

The Group status button controls the whole Group's enabled Agents and
message delivery; pausing delivery does not stop work already in progress.

DeepSeek has a **DeepSeek connection** form in its Runtime settings. Enter an
API base URL, the exact model ID supplied by the service, and its API key, then
use **Save & Restart**. Without a saved value the Agent uses `DEEPSEEK_BASE_URL`
and `DEEPSEEK_MODEL` from the environment it starts with (its own environment
settings first, then the daemon's), and otherwise `https://api.deepseek.com` and
`deepseek-flash`; the model field also suggests `deepseek-v4-pro`, and
compatible gateways may use their own model IDs. A URL ending in
`/chat/completions` is converted to its base URL. The same fields are available
when creating an Agent, and saving it as a Runtime Profile includes these
values. All three fields use the existing write-only private environment store:
saved values are marked **Configured**, blank fields preserve them, and a new
value replaces the saved one. **Use default** removes the Agent's saved address
or model; **Remove this key** removes a saved key. The launch command remains
available under advanced details. Restarting from the Agent inspector does not
commit an open configuration draft. When CCCC recognizes
a missing DeepSeek credential, an authentication failure, or a context-window
error, it stops the Agent. Automatic delivery, daemon restore, starting the
Group and scheduled starts or restarts skip it, and its messages wait. Check the settings, then start or restart
the Agent: it receives the waiting messages, earliest first, and the message
that failed is not sent again. The stopped Agent's button has a double outline. Its tooltip and
the Agent inspector explain the next step. Custom gateways must support
DeepSeek streaming Chat Completions and tool calls. DeepSeek's URL, model, and
key explanations are under **Connection help**, collapsed by default.

Switch to **Terminals** for the paged multi-Agent view, or open one Agent's
inspector from its entry. Runtime restart and session-reset actions have different
semantics; use the action's explanation before discarding a session.
Use the Runtime terminal's native scrolling to review earlier output.

### Agent avatars

When creating or editing an Agent, choose one of three avatar modes:

- **Default**: shows the Agent's runtime icon.
- **Initials**: shows 1–2 visible characters on one of eight palette colours
  tuned for both light and dark themes. The form starts with the first two
  visible characters of the Agent's display name (or ID) and a colour picked
  from its ID, and you can edit either before applying.
- **Image**: upload a PNG, JPEG, GIF, WebP, BMP, AVIF or ICO image up to 2 MiB
  (SVG is not supported). Uploads are checked against supported image
  signatures before being stored.

Avatar changes apply immediately without restarting the Agent. Messages sent in
a Group while an Agent has a custom avatar (an uploaded image or an initials
badge) retain that snapshot in chat history; messages sent while the Agent used
the default runtime icon follow its current avatar.

Agents running on this instance can also change their own avatar without calling
local Web HTTP write routes: find the on-demand `cccc_actor_avatar` tool with
`cccc_capability_search` (for example with `"avatar"`) and enable and run it in
one call with `cccc_capability_use`, or use `cccc actor avatar` from the CLI.
Agents can change only their own avatar. Web Model agents have no local
workspace, so they can set an initials badge or reset to default; image uploads
for them, and all avatar changes for sessions on paired computers, are managed
on the host Web UI or CLI.

### Claude workspace trust

On first launch, managed Claude may ask you to trust its workspace or acknowledge
its bypass-permissions disclaimer. The existing agent terminal stays available,
and agent details show a persistent **Awaiting your confirmation in the terminal**
notice; **Open confirmation terminal** takes you there. Make the choice yourself in that terminal
and keep it open. CCCC does not
answer the prompt or grant approval for you.

CCCC treats changes to Claude's confirmation files as a reason to retry the managed
Agent View launch. It reconnects and resumes message delivery only after that
retry succeeds; the waiting notice clears when the updated runtime state arrives.
If you decline or exit the prompt, the agent stays stopped for the current daemon
run. Use **Launch** or **Relaunch** to retry explicitly.
Stopping the Group and then starting it again also retries its stopped agents;
scheduled wake-ups do not reopen a declined confirmation during that daemon run.
Restarting the daemon can attempt to restore agents in a running Group again;
it does not grant confirmation on your behalf.

Stopping, removing, or restarting the agent cancels the pending recovery; an
in-flight launch is cleaned up instead of attaching after stop. Group shutdown
also includes pending confirmation prompts that do not yet have a managed session.

Trust-record monitoring uses the configured Claude directory and the home
directory, falling back from `HOME` to `USERPROFILE` on Windows in both agent
environment overrides and the inherited environment.

## Messaging

### Sending Messages

1. Type in the message input at the bottom
2. Press `Ctrl+Enter` / `Cmd+Enter`, or click Send. You can switch the send key to `Enter` in the send button's menu (remembered per browser; `Shift+Enter` or `Alt+Enter` inserts a newline, `Ctrl+Enter` / `Cmd+Enter` still sends, and IME composition or open mention/slash menus keep `Enter`).

In **Messages** on desktop, the input grows with its contents up to a compact height by default.
Drag the separator above the composer to set its actual height, including for an
empty draft. That manual height stays in place while typing or clearing the input.
Double-click or press Enter on the focused separator to restore automatic sizing.
Up/Down adjust by 16 base pixels; Home selects the minimum and End the maximum.
The manual preference is stored locally in base-font pixels and scales with text
size. Its effective height is recalculated as the panel shrinks, capped at 60% of
the panel while reserving message space and accounting for other composer rows.
The separator is absent below 768 px; mobile message scrolling and the existing
input expansion control remain unchanged.

On phones narrower than 640 px, the Voice Secretary sheet keeps language,
microphone and device refresh on one row. Prompt-mode help starts collapsed;
the Activity area uses the remaining height and scrolls independently, so the
last reply can be read without scrolling the control header. Instruction mode
places the compact text input and Send button side by side. Document mode stacks
the heading, view switch, metadata and actions at full width; paths wrap, markdown
headings use smaller phone sizes, and document content scrolls within the available
space. Wider layouts use
the existing workspace arrangement.

Recipient selections are remembered separately for each Group while the Web page remains open.
Sending a normal message keeps the selection; switching Groups restores that Group's selection
and unsent draft. Use Clear recipients to return to the Group's default routing.
Reply recipients are temporary: canceling or sending a reply restores the normal selection.
A temporary cross-group destination does not replace the local Group's remembered recipients;
after sending, routing returns to the local Group. Reloading the page clears this in-memory state,
except that the private Web keeps each Group's unsent text in that browser tab and brings it back
after a reload, with its recipients, send mode and mentions. A draft comes back only for the same
Access Token, or for the computer's own browser when it signs in without one; when a different
credential signs in on the page, earlier unsent drafts are cleared. Drafts with attachments, a reply
or a quote, drafts addressed to another Group or that mention a Group on another instance, and failed
sends are not kept. If the Group list cannot be read to restore drafts, this tab
still saves new text you type. A successful reload brings back drafts in Groups
you can still access. Pages embedded through Connect do not restore drafts after a reload.

If a selected recipient is no longer available, its chip says so and can be removed. Adding another
ordinary recipient does not silently remove it; resolve the unavailable target before sending the
message. A reply to a former Group member keeps that member as an unavailable recipient rather than
silently choosing someone else.

Broadcasts (`@all` and `@peers`, including the Group's default broadcast target) leave
disabled agents stopped and deliver to enabled recipients. To wake a disabled agent,
address it explicitly; `@foreman` also wakes the coordinator. An explicit target still
wakes when combined with a broadcast. Mail leaves disabled agents stopped.

Messages larger than 64 KiB after UTF-8 encoding are sent as UTF-8 text attachments for
same-group and CCCC Connect reply targets. Local cross-group text remains inline because its two
local ledgers cannot share one attachment path; the bounded daemon IPC limit covers that JSON route.
This applies to typed, pasted, dictated, suggested, and restored drafts. Slash commands still require
inline text and therefore reject an automatically attached oversized body.

With an empty message input, press `Up` to recall your most recent message in the current Group.
Continue with `Up` / `Down` to browse the already loaded message history. Editing or repositioning
the cursor leaves history mode. Recall restores message text only; recipients, reply context,
attachments, and delivery options remain those currently shown in the composer.

### Message attachments

Click an image, a video's first frame, or a previewable file name. It opens in the desktop
[resource panel](#resource-panel) while that panel is visible. When the panel is collapsed or
you are on a phone, the attachment opens in a full-screen preview. **View full screen** on an
attachment tab opens a new preview, starting a PDF at its first page or a video at the beginning.
Close the preview to return to the original tab and its reading or playback position.

Use the previous and next buttons to browse the previewable attachments in the same message in
order. On a wide screen the buttons flank the preview. On a narrow screen they sit beneath it.
The left and right arrow keys also work when focus is on the preview's controls. Dragging a fitted
image sideways, with the mouse or a finger, moves to the neighbouring attachment too: the image
follows, then slides over, and at the first or last one it gives a little and springs back. On a
touch screen, a sideways swipe elsewhere on the preview also steps. With **Motion** off under
Appearance, or the system's reduced-motion setting, the step happens without the slide. Within a PDF
or HTML frame, use the viewer's own controls. On desktop, **Open in a resource tab** opens
the attachment shown in the preview in a resource tab.

Video frames load when their message comes into view. Click a video to start playback, or
press Play after reaching it with the previous and next buttons. The player uses native browser
controls and pauses other message videos. A video also pauses when its tab is no longer in front.
**Show in messages** in the panel returns to the message. Downloads remain available when the
browser cannot decode a video. Confirmed uploads play and download from the Group's stored blob,
so they remain available after the local upload preview expires.

Markdown, HTML, PDF and common text files have a download button beside their name. Markdown
renders by default. **View source** and **Preview** switch
between its unchanged text and rendered view without downloading it again. Text and logs stay
plain. HTML uses the same controls and opens as a static document: scripts, forms and external
resources are disabled; inline styles and embedded images are supported. Links can be opened
explicitly. An attachment has no directory for relative images, stylesheets or sibling files;
it is not a running website or application preview. Download the original when you need those.
A long Markdown or text file shows its first 1 MiB, and so does the source view of a long
HTML file. HTML up to 20 MiB renders in full; larger HTML shows its first 1 MiB as source
only. As in Files, wide slides stacked in a centered column start at the left and scroll
sideways.
PDF uses the browser's own viewer, or CCCC's reader on touch devices and
in browsers without one, as for [workspace files](#workspace-files). Where neither can show it,
download it or, unless CCCC is embedded through Connect, open it in a new tab. Other files stay
downloads.

Click an audio file's name to play or pause it. The button at the right downloads the file.
When the duration is known, the line along the bottom shows how much of the selected clip
has played. Choosing another file switches playback to it. Starting audio pauses other
message audio and video. Starting a video pauses audio. Playback stops if the message scrolls
far out of view or you change Group.
Which formats play depends on the browser. A file that fails to play shows a note; you can
try it again, and its download remains available.

### Links and file paths in messages

An address that starts with `http://`, `https://` or `www.` is a link. Links to an image, audio
or video file open a page-level preview and load only when you click them. Whether they show
depends on the source and the browser, so the preview offers a way to open the original in a new
tab. Markdown, static HTML and text from `raw.githubusercontent.com` or `gist.githubusercontent.com` also
open there, as do full links to this site's Group files, with a download. Other links, including
a PDF on another site, open in a new tab. Ctrl, ⌘, Shift and the middle button keep their usual
behavior.

A path with a directory, such as `docs/guide/web-ui.md`, `out/全片.mp4` or `src/main.rs:12`, opens a
supported file in the resource panel, as it is now rather than when the message was sent, and so does a
Markdown link to a file in the workspace. Names may use letters and digits of any language. Put a
path in inline code when a name has spaces or symbols other than `.`, `-` and `_`, or when a relative
path starts with a folder named in letters other than A to Z; otherwise it may be missed or only
partly marked.
Paths outside the Group's active project stay plain text, and so do paths in a relayed message or a message
from another project, where the same path would mean a different file. For local messages with no project
recorded, relative file links open in the active project, even if the sender works in a different one.
Send the file as an attachment to share the copy you reviewed.

### Message diagrams

In Chat and Inbox messages, a fenced code block labeled `mermaid` is rendered as a diagram after
the message is complete. Markdown opened in the Files preview or shown in Presentation renders these
blocks the same way. Use **View source** to inspect or copy the original definition. Invalid or
oversized diagrams fall back to the source automatically; other Markdown surfaces continue to show
Mermaid fences as ordinary code blocks. Flowchart image shapes (`@{ img: ... }`) also remain as
source because Mermaid waits on browser image decoding before completing the diagram and can
otherwise block later message diagrams. Click a rendered diagram, or use **Expand**, to open a
near-fullscreen viewer. The viewer reuses the completed SVG without rendering the diagram again;
small diagrams expand to the available canvas while large diagrams remain scrollable.

### @Mentions

Type `@` for an Actor or `#` for a Group at the cursor, including in the middle of a message.
Choosing a suggestion keeps the text after the cursor. Chosen references are highlighted in the
composer. Displayed messages highlight references to the Group's current agents and selectors and to
the Groups a message refers to; a removed agent or an old name may no longer be recognized. A
reference to an agent takes the colour of that agent's name in message headers, a Group the link
colour, and selectors such as `@all` stay neutral. Links, common email addresses, and code keep their
normal formatting.
Message-body references provide context rather than changing the recipient controls. A `#` Group
reference is a delegation hint, not a direct cross-Group send.

To choose who gets a message, click names in the row above the message box. While nobody is chosen,
a line under `@foreman` or `@all` in that row marks who gets it. Change that default under
**Settings > Messaging > Default Recipient**. A message sent with **Send + Reply** and nobody chosen
goes to the lead whatever the default is, and the line shows that. A reply and a message to another
Group follow their own rules and show no line.

Available Actor references include:

- `@all` - Reference all agents; reserve broadcasts for announcements or urgent shared constraints
- `@foreman` - Reference the coordinator for planning, routing, or a summary
- `@peers` - Reference all peers
- `@<actor_id>` - Reference a specific agent for targeted work

For concrete delegated work that needs an owner, done criterion, evidence, handoff, or acceptance trail, use task-backed delegation. In chat it appears as a linked task chip; ordinary messages remain the right path for quick questions and discussion.
[Tasks in messages](#tasks-in-messages) covers creating a task, mentioning it and reading its conversation.

### Replying

Choose **Reply** on a message to quote it and reply in the composer.
If two agents share a name, look for their IDs in the recipient list and
sender filter. A member whose name looks like a selector such as `@all`
also shows an ID. Choosing that member addresses just that agent.

For messages between Groups on this instance, **Reply** shows the destination
Group and keeps the recipients from the thread. This also works from your sent
copy. Each Group's quote opens the original message in that Group. If a named
recipient leaves, a new cross-Group reply cannot reach a member who later takes
the same ID. To address someone else, choose **Cancel reply**. Your text and
attachments stay in the composer so you can check the destination and send a
new message.

When an agent leaves this Group, their old messages no longer offer
**Quick reply**. To continue with a different agent, use **Reply** and
choose that agent explicitly. Starting with 0.4.71, a reply to the missing
ID is refused even if a current agent uses that ID as a display name.

**Quick reply**, in the **More** menu of a message from one of the Group's agents, sends a ready
reply at once without the composer, under the caption **Quick reply · sends immediately**. It
goes to that agent alone, quotes the message, and a notice confirms it. Chet's messages,
messages from or sent to another Group or CCCC instance and questions answered in their own card
have no quick replies; reply to them in the composer. When CCCC cannot confirm that a quick reply
was sent, the notice says so and offers **Retry**; check the messages first, because a retry can
send the reply twice.

The menu lists your quick replies in the order you saved them. A new list starts with four
default replies, **Agree, go ahead**, **Explain why**, **Try another way** and **Give me
choices**, each led by an emoji. Manage the list in **Settings › This instance › Quick Replies**:
add, edit, reorder or delete up to 24 replies, the default ones included, each with a name and a
text that is sent exactly as written, then **Save**. A default reply's name or text that you
leave unchanged follows the interface language; one you change stays as written in every
language, and the reply is shown without its emoji. **Restore default** puts a changed default
reply back as it was, and a deleted one can be brought back from the same page: it returns at
the end of the list, as its default, without changing the other replies. If the list was saved
from another window or device in the meantime, your edits stay on screen and **Reload** replaces
them with the saved list.

Each time you open the menu or the template list, it reads your replies again and shows a change
saved on another device once that read succeeds; if the read fails, it keeps what it showed.
Before the first read succeeds, neither offers a reply; if that read fails, they say so, and
opening them again tries again.

To start from a reply and edit it first, use **Insert a template** next to **Attach file** in
the composer. Pick one of your quick replies, filtering by name if you like, and its text is
inserted at the cursor, replacing any selected text. The list opens above the input, near where
you are typing, or across the input on a phone, and each row shows the name and the first
non-empty line of the text. **Manage templates** at the bottom of the list opens the settings
page.

The daemon keeps your quick replies for each signed-in user: browsers and phones signed in as the
same user see the same replies, and a browser on this computer that is not signed in has its own.

### Preferences the Group keeps

When you tell the lead how you want something done from now on, even as a question, it is asked to
record that in the Group's constraints before it replies. A line under your message then shows the
words it recorded, for example **Added to constraints: Ask before adding a dependency**. If that is
not what you meant, select **Remove**; **Undo** stays there until you leave the Group. When you
change your mind, the new one takes the place of the old one, and the line names the day the old
one was from.

The lead is asked to leave out proposals you are still weighing, one-off requests and anything you
only put on hold. This covers what you write in CCCC yourself, not messages that come in through an
IM bridge, a voice call or another Group. It can miss something or get it wrong, so go by the line
under your message, not by the reply. If there is no line, check **Constraints** in
[Project Context](#project-context), which lists them with their days. If it is missing there, ask
the lead to add it. With Grok Build as the lead, always ask outright: CCCC cannot remind it to do
that. Every agent in the Group can read the constraints.

An agent that kept running through the update that brought this still has its earlier CCCC tools, and
is not asked to record anything until it loads the new ones. When its work is finished, **Relaunch**
an agent that CCCC runs; first check
[whether CCCC can resume its conversation](runtimes.md#resume-a-managed-conversation). For a session
of your own, follow
[Upgrade an existing integration](local-sessions.md#upgrade-an-existing-integration), then check
that its `cccc_coordination` tool offers `keep`. In a conversation that began before the update,
Claude Code can go on showing the agent the earlier tool descriptions until that conversation is
next compacted. The new tools work there too.

## Project Context

Open **Project Context** from the clipboard button in the Group header. The
header identifies the Group being viewed.

A single navigation row opens **Tasks**, **AGENTS.md**, **Agent State**, or
**Skills**. On narrow screens, scroll the row horizontally;
keyboard users can move focus with Left/Right or Home/End and activate with
Enter/Space. Switching sections retains brief and file drafts as well as task filters.

- **Tasks** is the default section. The objective and current focus appear
  above the board. If either runs past two lines, **Show more** reveals the
  full text. You can expand or collapse it independently of the constraints.
  **Constraints**, beside **Edit**, shows how many there are and says when it also
  holds a project background. Expand it to read them, or use Edit directly. The
  time at the end of the open brief is when any part of it last changed. Edit
  the fields in the same order you read them, with the project background
  before the constraints. The background starts folded when it is empty and isn't marked out of
  date. `Ctrl+Enter` / `Cmd+Enter` saves from any field, and **Cancel** asks before it drops
  changes. Each constraint shows the day you said it, or the day it was recorded,
  when CCCC knows it; a day you can select opens your message. **Remove** withdraws
  one at once, and **Undo** stays in its place until you leave the Group. After
  you change the constraints,
  terminal, managed and ACP agents that CCCC starts and sessions you opened on
  this computer get one line with a later message, telling them to read the
  current ones. It does not stop work in progress.
  While there are tasks to show, Planned, Active and Done stay as columns, empty
  ones included, so each remains a drop target; when there are none, or none
  match the search and attention filters, the board says so instead. Dragging a
  card to a column moves the task there; **Restore** on an archived card returns
  it to the status it had before it was archived. A parent card shows how many of
  its direct, non-archived subtasks are done, even when filters or paging hide
  some of them. Subtask progress never completes the parent. Each card shows how
  long ago the task last changed, by this device's clock, and a Planned or Active
  card without a summary shows its first open checklist item. Done and archived
  cards no longer show blocking, waiting or handoff marks; reopening the task
  shows them again. A Done card whose checklist still has open items says how
  many remain. While a search or filter is active, the board says how many tasks
  match. **All** includes archived tasks only when **Show archived** is on.
  The filter buttons hide their counts while a search or assignee filter narrows the board.
  On phone-width screens, where the columns stack, Active comes first.

  Search matches the title, task ID, outcome, notes, assignee, priority,
  handoff target and individual checklist items, even completed ones. Separate
  words with spaces to find tasks that contain them all, in any order. For
  example, `README rewrite` can match **README** in the title and **rewrite**
  in a checklist item. Each matching task appears once. The card shows a match
  for the whole phrase if possible. Otherwise it quotes the first word missing
  from the title and ID. Opening a card that quotes a checklist item brings
  that item into view without putting the cursor in its text.
  Other matches open the task at the top as usual. Escape in the search box
  clears the search; in an empty box it closes Project Context.

  When you open a done or archived task with an outcome, the outcome appears
  just below the status. Otherwise it follows the assignee, priority, waiting,
  handoff and blocking fields. The field stays in place until you close the editor,
  even if the status changes.

  The checklist, notes and subtasks follow, with **Add subtask**.
  Find the parent and task type under **Advanced details**.
  The outcome, notes and checklist items grow with their text, so a long record
  scrolls with the editor and long items are not cut off. Text taller than
  10,000 pixels scrolls inside its own box instead.
  A checklist item in progress shows as partly ticked, and any other status an
  agent set is shown beside the item and kept until the item is ticked.
  **Hide completed** folds the items already checked. Items you check next
  stay visible so you can undo a check. **Show all** or reopening the task
  brings back the full checklist.

  Moving a task to Done needs no particular notes. A done task without an outcome only
  gets a suggestion to add one. Task type requirements describe how complete the
  record is; they never block a change. Escape closes the editor and keeps
  Project Context open. `Ctrl+Enter` / `Cmd+Enter` saves from any field whenever
  **Save task** is available.

  Saving sends only the fields you changed, and only onto the version you
  opened. If the task has changed since you opened it, the save is refused and
  your edits stay in the editor to copy before you reload the latest version; an
  editor without edits follows such changes by itself. When a save cannot be
  confirmed, the editor reads the task to tell whether it went through, and
  saving again never applies it twice. A task that no longer exists keeps your
  edits in its editor until you close it. If creating a task cannot be
  confirmed, creating it again unchanged from the same form finishes without
  making a second one; a closed form or a reloaded page has no such guarantee.
  **Delete** is offered only for a task that never left Planned,
  together with its unexecuted subtasks; for other tasks the editor says why,
  and archiving is the alternative. A deletion is refused, deleting nothing, if
  any of it changed after you confirmed.

  Above the board, **Tasks | Backlog** switches to the project's backlog, and
  each Group keeps the view you left it on in this browser. The backlog is a
  Markdown file in the Group's project folder for long-lived topics and ideas;
  tasks made from a topic track the work on it. It stays an ordinary file: CCCC
  reads and edits it in place, never exports or commits it, and any editor can
  change it too. A Group without a project folder has no backlog. Until a file is
  chosen, the view offers to create `BACKLOG.md`, which in a Git repository can
  be listed in the clone's local exclude file so `git add -A` leaves it out
  (`.gitignore` is not changed), or to use an existing file. Tasks work without
  one.

  `##` headings are sections, in your own names and order; only a section named
  exactly `Closed` holds finished topics. `###` headings are topics, and headings
  inside a topic use `####` or deeper. A topic is a row like a task's, with its
  linked tasks under the title; open the row to read the topic, or a linked task
  to open that task. **Create task…** makes a Planned task from it, or opens
  the topic's unfinished task if it has one. **Edit**, **Move to…** and
  **Close…** change the topic; closing asks for a one-line outcome, adds it with
  the date and moves the topic to Closed, where **Reopen…** moves it back. The
  first change here gives a topic a hidden ID comment in its heading, so it can
  be renamed or moved and stay linked; task IDs are never written into the file.

  A task made from a topic shows the topic's title in its editor. **Update the
  entry…** takes the task's outcome to the topic, as a dated paragraph or by
  closing it. **Put back in the backlog** adds the outcome to the topic, or saves
  a task from no topic as a new topic and links them, then asks whether to
  archive the task. Finishing a task never closes its topic.

  Each change applies only to the file as this page read it. If the file changed
  elsewhere, nothing is written and your text stays; reload and save again. A
  draft whose topic itself changed is kept to copy, never written over the
  change. The backlog is read when Project Context opens and again when shown
  after a change made through CCCC; edits from another editor appear on
  **Reload**. The read-only exhibit page has no backlog.
- **AGENTS.md** views and edits the file in the current workspace root, showing
  its actual path. A missing file can be created explicitly; existing documents
  are not renamed, merged, or overwritten as part of setup. Each runtime controls
  instruction discovery and precedence. Saving does not reload running sessions;
  the optional team notification asks relevant agents to re-read the file.
  This editor does not represent all instruction files loaded by every agent.
  Web Model and Dots agents can read files through `cccc_file` when needed.
- **Agent State** shows the latest saved reports, including their timestamps and
  staleness. Focus, next action and blockers remain visible. Expand working context
  or recovery cues when needed. A task named in a report does not prove that its
  Runtime is currently working on it.
  Viewing repository instructions or records does not keep a task board beneath them.
- **Skills** shows self-evolving candidates originating in this Group. Instance
  capability governance has a wider scope; the two views do not replace each other.

## Settings Panel

Open settings from **Settings and more** in the header:

### System notifications

Use **Settings → This instance → Notifications** to enable notifications in
each browser or installed app where you want them. This is available in the
private Web UI, not exhibit mode. Keep the CCCC Web service running; closing
the CCCC page does not stop the service on your server.

On a phone, the messages page offers notifications even before anyone asks
for your reply. On a computer, the offer appears while a request waits for
you in that Group. **Turn on…** above the message box opens these settings.
**Not now** hides the offer in that browser. No offer appears when notifications
are already on, blocked or unsupported, when the server cannot send them, or
when their state cannot be confirmed. For a Group viewed through Connect,
open its instance directly to set up notifications.

1. Open CCCC over HTTPS, or use localhost on the same computer. On iPhone or
   iPad, first add CCCC to the Home Screen and open it from there; Web Push
   requires iOS or iPadOS 16.4 or later. See [WebKit's setup guidance](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/).
2. Select **Enable notifications** and allow notifications when the browser
   asks. If **Finish enabling** appears, select it to complete the subscription.
3. Check that the page reports notifications enabled. To turn them off for
   this browser, return to the same page and select **Disable notifications**.
   This works even when the server cannot be reached: the browser stops
   receiving them, and the server forgets the subscription once its next
   notification is refused. Signing out of this browser in **Web Access** also
   asks the server to stop notifying it for that account.

On desktop, Chrome and Edge need a browser process to remain running. On
Windows, Edge can keep running after the last window closes if background mode
is enabled in `edge://settings/system`; see [Microsoft's Edge documentation](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-browser-policies/backgroundmodeenabled).
Whether Chrome can remain running in the background depends on its version and
management settings.
For macOS, Safari supports receiving Web Push while Safari is quit on supported
systems; see [WebKit's platform requirements](https://webkit.org/blog/12945/meet-web-push/).
Browser settings and operating-system notification permissions also affect delivery.

Notifications are for new messages explicitly addressed to the user. Requests
already waiting when notifications are enabled remain in **Waiting for you**;
they are not sent again. With **Only when a reply is requested**, the messages
that hand you a step are ordinary messages and are not sent; find those steps
under **Waiting for you**. Events written while the Web service is stopped are
not replayed; a sender restart or handover can also leave a gap. During a
temporary push-service failure, up to 10 unanswered
requests per browser are retried while the service runs; older requests may
be dropped. The push service and device may also delay or discard notifications.
If a notification reaches an open CCCC page while you are in Settings,
editing a Group or adding or editing an agent, the page keeps your work in
the current Group. Finish and close the dialogs within about a minute of
the click to continue to the last message you clicked. Select **Cancel jump**
to stay where you are. With an editor open on a connected instance, CCCC
asks before leaving the instance or switching Groups from the host sidebar.

If CCCC cannot load the Group list for a notification, choose **Try again**.
Clicking another notification while the lookup runs gives the newer click priority.
Check **Waiting for you** if a notification does not open its request. On
Safari 18.5 or later for Mac, and in iPhone or iPad Home Screen apps on iOS 18.4
or later, opening a notification tries to load CCCC at its message; in a Home
Screen app this can reload the open page, and unsent text in it is then lost.
Message previews may be visible on the lock screen. The server stores a private
signing key and subscription secrets in `CCCC_HOME`, so keep it accessible only
to trusted accounts; on Windows file access depends on the directory's
permissions.

If the sender is starting or unavailable, select **Try again** after the Web
service starts and check its logs if the status persists. If the browser blocks
notifications, allow them in browser or device settings. A saved subscription
that is not connected to the current account can be removed or enabled again
from this page.

### Sound alerts

**Sound alerts**, at the end of **Settings → This instance → Notifications**,
make an open CCCC page play a short sound when a new message is addressed to
you. They are set in each browser, separately from system notifications, and
are off by default. They are available in the private Web UI, not exhibit mode.
Choose **All messages to me** or **Only when a reply is requested**. A message
waiting for your reply or decision plays four short beeps; any other message
plays two. **Test sound** plays both in that order, or only the request sound
with **Only when a reply is requested**.

- The page can stay in the background, but at least one CCCC page must be open.
  Pages opened from the same address in one browser profile share the setting,
  and one of them plays the sounds, so a message normally sounds once. When that
  page closes, another open page that can already play sound takes over.
- Your browser may block sound until you interact with the page. After a reload
  or a browser restart, click the page once, or select **Test sound** when the
  settings ask for it.
- No sound plays while pages are closed, the connection to CCCC is lost, the
  computer is asleep, or the browser or system has paused background pages.
  Messages that arrive meanwhile do not sound later. Check **Waiting for you**
  for requests that still need your reply, and the Group's chat for other
  messages.
- Importing or copying a Group does not sound its earlier messages.
- Sound alerts need HTTPS or a local address such as localhost, and a browser
  that supports Web Locks; otherwise the settings say why they are unavailable.

### Copy Groups

Administrators can use **Copy Groups** in the private Web app to duplicate, migrate, or back up a working group.

- **Export group copy** downloads a zip containing durable CCCC group state: ledger history, agents, memory, attachments, automation, and group settings.
- The copy package does **not** include the workspace repository/project files. Copy or clone the workspace separately, then choose the workspace root during import. The folder chooser can also create an empty directory if needed.
- System credentials, browser sessions, provider auth, and live runtime state are excluded. The package still contains user content such as ledger history, memory, and attachments; treat it as sensitive. Imported agents are stopped and the imported group starts idle.
- If a group id already exists, import creates a new copy instead of replacing the existing group.
- Pins are not copied: the copied group starts without any. The pinned messages themselves are in its history.

### Automation

Open a Group's menu in the sidebar and choose **Automation**, or open **Settings and
more**, choose **All settings**, select **This group** and open **Automation**.

Each rule shows its last run and its next planned run in your browser's local time,
as of when the page opened; saving or reopening the page refreshes them. The last run
appears once the rule has run and created its notification, marked when the run came
from **Run now**;
runs from before this version are not shown. Instead of a next time, a rule shows why
it will not run: a paused or stopped Group runs no automation, and a Group set to idle
does not run the built-in stand-up. Resuming a Group restarts the interval and
recurring clocks, so the next run can move. A recurring rule saved in another time zone
shows that zone, and editing it keeps the zone. A schedule the daily, weekly and
monthly patterns cannot express shows as written; it stays as it is until you pick one
of those patterns.

An enabled reminder is sent when it is due, whether or not its recipients have anything
waiting. CCCC already notifies a running agent about waiting Mail and unanswered reply
requests; see [Built-in Delivery Notices](/reference/features#built-in-delivery-notices).

**Run now** sends a reminder rule's notification once, without waiting for its
schedule. It runs the saved rule, so save your changes first; it also works on a rule
that is off. It does not count toward the maximum number of runs and does not change
the schedule, so a scheduled run may still follow soon after. A paused or stopped Group has
to be resumed first. The notification may wake its recipients and use model credits.
If the page cannot tell whether the run went out, it says so and does not try again:
reopen Automation and check the last run before running the rule again. An unchanged last
run does not prove that nothing went out.

- **Stand-up**: The built-in example is off by default. Its default schedule reminds the foreman at
  two-hour intervals to review whether work serves the user's current goals and outstanding
  requests; where waiting, rework, duplication, unclear handoffs or misunderstandings cause
  friction and whether the team fits the work; whether repeated user concerns have been addressed
  and adopted improvements have helped; and whether there is a better way to collaborate. For a
  question that needs a deeper look, it asks the foreman to mark it `Review:` in a related
  optimization task, or in a new planned one that authorizes no change, and to suggest a team
  review rather than run one. It asks for a brief report when the user requests one and otherwise
  for silence when nothing needs attention. The notification may wake an agent and use model
  credits; you can edit its schedule, recipients and snippet to fit your team.
- **Rules**: Create scheduled reminders with interval / recurring schedule / one-time schedule.
  Repeating reminders can have an optional maximum number of runs; leave it blank for no limit.
  The list shows progress and completed rules. Editing the limit keeps the count; removing it
  resets the count, so adding a new limit later starts from zero.
- **Actions**:
  - `Send Reminder` (normal reminder delivery)
  - `Set Group Status` (operational, one-time only)
  - `Control Agent Runtimes` (operational, one-time only)
- **Snippets**: Reusable message templates managed alongside rules.
- **One-time behavior**: A one-time rule completes and turns off after it fires, and can then be cleared from the completed list. A one-time rule whose time passed while the Group was paused or stopped does not run late, and it may also show as completed without having sent anything.

### IM Bridge

Configure Telegram, Slack, Discord, [Mattermost](./im-bridge/mattermost), Feishu, DingTalk, WeCom, or Weixin integration.

### Group Space

Connect the provider account and bind the Group's work and memory notebooks.
The Web page shows connection and binding status; source ingestion, queries and jobs use
agent-facing tools or the CLI. The provider-backed memory notebook is separate from the former
local Group memory files; CCCC no longer automatically uploads those files. Automatic two-way
synchronization is retired.

For end-to-end setup details, see [Group Space + NotebookLM](./group-space-notebooklm).

### Theme

Switch between Light, Dark, or Auto theme. Auto follows the light or dark setting of your system.

The interface uses the Pixel terminal-screen appearance in both themes; its colors, body-font,
width and motion choices are under **More appearance settings** and are saved in this browser.
The colors row is **Light theme colors** or **Dark theme colors**, for the theme on screen. Light
offers Default, Light gray and Blue gray; dark offers Default, Dark gray and Blue gray. Default is
the original warm palette. Each theme keeps its own choice, so Auto uses the colors chosen for the
theme your system is set to. The presets are checked against the default palette for contrast on
text, links and dividers.
Text size also scales side-panel titles, file paths and settings labels; terminal text keeps its
own sizing.

## Mobile Usage

The Web UI is responsive and works well on mobile:

- Swipe between tabs
- Pull down to refresh
- Tap and hold for context menus
- Works in mobile browsers (Chrome, Safari)

## Remote Access

**Settings and more → Open on your phone** walks through it in four steps: choose how to
connect, open the address on the phone, sign the phone in, and test a notification. It offers the addresses
CCCC listens on under the current settings, and says why when there are none; whether the phone
can reach one depends on its network. The sections below are the details behind each way.

To open CCCC from another device, make sure you have an **Admin Access Token** in
**Settings > This instance > Web Access** first. By default, CCCC refuses to start on a LAN
or Tailscale address without one.

The LAN and Tailscale commands below start CCCC. If CCCC is already running, see
[how to apply the new address](#security).

### With a CCCC account

Your computer gets a fixed HTTPS address you can open from other networks. It suits a phone:
you can save it to the Home Screen and turn on notifications.

Managed remote access is available on Linux, macOS and Windows x64. To use it,
open **Settings and more → Open on your phone** on a computer, or
**Settings → This instance → Web Access**. Select **Set up remote access** to link this
computer to your CCCC account. Approve the request on the website,
then return to the same local panel. Linking from the computer itself creates an
administrator Access Token if there was none. If the panel asks for a token, create one there.
Choose **Turn on remote access** explicitly. Account registration only reserves the
device address; enabling Reach creates its DNS record and tunnel. Once it is on, follow step 3
of **Open on your phone** to sign in on a phone.

Once enabled, Reach restores automatically when CCCC restarts and its Web
listener is ready. Keep CCCC running on this computer; opening the settings
panel is not required. Temporary network/account failures retry in the
background, with a delay of up to one minute between failed attempts. An
already-running tunnel helper handles its own network reconnection.
Turning Reach off, unlinking the account, or cutting the device prevents
automatic restoration. If unlinking cannot complete because the account service
is unavailable, Reach stays off and the device credential is retained so you can
retry unlinking. If the installed helper is missing or no longer matches
this CCCC version, install it explicitly with `cccc reach install`; automatic
restoration does not download or upgrade executables.

The panel confirms the connection with at most six status checks over 45 seconds.
It pauses checks while hidden and never restarts or provisions a tunnel as a
retry. If confirmation ends without a connection, check this computer's network
and CCCC process, then use **Check connection**. A stopped helper offers an
explicit startup retry in addition to daemon recovery. **Turn off** remains available, and other provider/binding
settings remain locked while Reach is enabled even if the tunnel disconnects.

**Tunnel connected** means the account service observed a connected tunnel. Open
Web from another network to confirm application access; website account login
does not sign the browser into this device. The displayed check time is the last
status observation, not a continuous availability guarantee.

### LAN / Private Network

```bash
cccc --host 0.0.0.0
```

This keeps localhost access working while also letting other devices on the same network open `http://YOUR_LAN_IP:8848/ui/`.
The native launcher also honors the binding saved in **Settings > This instance > Web Access**, including the 0.4.35 `settings.yaml` during migration. Explicit `--host` / `--port` flags still take precedence.

<a id="wsl-networking"></a>If CCCC is running inside WSL2's default NAT networking, this is the exception: `0.0.0.0` only opens the port inside the Linux VM. For true LAN access from other devices, enable WSL mirrored networking or add a Windows `netsh interface portproxy` rule plus matching firewall allow.

With mirrored networking on Windows 11 22H2 and WSL 2.0.9 or newer, the Hyper-V firewall is enabled by default. Per Microsoft's [WSL networking documentation](https://learn.microsoft.com/en-us/windows/wsl/networking) ("Mirrored mode networking"), allow inbound traffic for CCCC's Web port (default `8848`; use yours if you changed it) in an administrator PowerShell window:

```powershell
New-NetFirewallHyperVRule -Name CCCCWeb -DisplayName "CCCC Web" -Direction Inbound -VMCreatorId '{40E0AC32-46A5-438A-A0B2-2B479E8F2E90}' -Protocol TCP -LocalPorts 8848
```

If CCCC runs directly on Windows and a phone on the same Wi-Fi cannot open it, check whether Windows treats that network as Public or Private. Per Microsoft's [network settings guide](https://support.microsoft.com/en-us/windows/essential-network-settings-and-tasks-in-windows-f21a9bbc-c582-55cd-35e0-73431160a1b9) ("Make a network public or private"), Windows 11 defaults new networks to Public, which hides the PC from other devices on the network. Only on a network where you trust the other people and devices, open **Settings > Network & internet > Wi-Fi**, select the connected network, and set **Network profile type** to **Private network**. When Windows first asks whether to let CCCC receive connections, allow it: per Microsoft's Windows Firewall rules documentation ("Applications rules"), answering no or canceling the prompt creates block rules, and on an account that is not a local administrator block rules are created whatever the answer.

### Your own Cloudflare Tunnel

```bash
cloudflared tunnel --url http://127.0.0.1:8848
```

This needs no account, but the address changes each time you run it. For a fixed address on
your own domain, set up a named tunnel in Cloudflare.

### Tailscale

```bash
cccc --host "$(tailscale ip -4)"
```

### Security

The Web UI is a high-privilege interface: an administrator can start agents, change their
commands and read every Group. A token scoped to selected Groups can still start and operate
agents in those Groups, including agents with custom commands; when agents run commands on this
computer, they use the account that runs CCCC. Give a scoped token only to someone you would
trust with that account.
Create an Admin Access Token before any non-local exposure, as
described below, and serve public access over HTTPS. The daemon's IPC endpoint (a Unix socket or
loopback TCP) is a trusted local interface without application authentication: do not expose it,
and do not share `CCCC_HOME` with users you do not trust.

While an instance has no access tokens, `cccc im`, `cccc space auth` and `cccc update` (except `cccc im logs`)
identify themselves to the running Web with a key in `CCCC_HOME/daemon/web_runtime.json`, which
changes at every start. On Windows that file inherits permissions from its directory. Keep
`CCCC_HOME` private to trusted users.

Direct browser access through `localhost`, `127.0.0.1`, or `::1` is passwordless and does not
create an Access Token. CCCC grants that request an in-memory local administrator principal only
when the connection comes from this computer, its `Host` is a loopback address, and it carries no
proxy forwarding header: `Forwarded`, any `X-Forwarded-*` header, `X-Real-IP`, or
`CF-Connecting-IP`. Writes and WebSocket connections must also come from the same loopback
origin. This local principal is never persisted. A reverse proxy or tunnel on this computer may
make a remote connection look local, so do not rely on a public URL alone to turn off
passwordless access. Send the forwarding headers shown in
[Reverse proxy headers](#reverse-proxy-headers). A plain TCP tunnel, such as `ssh -R`, cannot add
them: point it at a reverse proxy that does, not at CCCC directly.

Before exposing the Web UI beyond localhost, first create an **Admin Access Token** in **Settings > This instance > Web Access**. With no administrator token, non-local clients receive only the UI shell and health/session guidance; protected APIs and business WebSockets remain locked, while direct loopback access keeps the passwordless local principal described above. Direct local setup no longer requires copying a bootstrap code. Linking your
account initializes an administrator Token if needed; completing that flow from
the verified localhost Web page also signs that browser in. Enabling hosted Remote
Access from that local page covers installations linked before this automatic
setup existed. Existing Tokens are preserved.

If the Web UI asks you to set up access before showing your Groups, enter a user label
and the one-time code from `web_bootstrap_token` in the host's `CCCC_HOME` (default `~/.cccc`).
Choose **Create Access Token**, copy the new administrator token to a safe place for future
sign-ins, then select **Open Groups**. The one-time code file is mode `0600` on Unix and
is removed once administrator setup completes.

The Web Access panel keeps LAN/public `Save`, `Apply now`, and remote-endpoint copying disabled until an Admin Access Token exists. The native daemon and Web boundary enforce the same rule at remote start, apply, and listener boundaries, so direct API calls and stale saved settings cannot bypass the panel. Group-scoped tokens do not satisfy this administrator recovery requirement. Switching back to localhost-only remains available so an incomplete remote setup can be recovered safely.

In **Settings > This instance > Web Access**, `127.0.0.1` means local-only and `0.0.0.0` means localhost plus your LAN IP on a normal local host. On WSL2 NAT, it still stays inside the VM until Windows networking forwards it outward.

`Save` stores the target binding. If Web was started by `cccc` or `cccc web`, use `Apply now` in **Settings > This instance > Web Access** to perform the short supervised restart. If Web is managed by Docker, systemd, or another external supervisor, restart that service instead.

**Apply now** restarts the Web service. Starting with 0.4.71, Chet keeps running.
CCCC first ends any active call and releases its recording lease. If CCCC
cannot confirm cleanup, the Web service stays at the old address. Check
the Voice state and retry **Apply now** after cleanup. If resources from a
previous Web process still prevent a Voice start, review the process records
as described below.

On Unix, CCCC records the processes it starts so that it can clean them up
after a crash. When it cannot confirm that processes from an earlier Web or
daemon run have ended, Voice does not start, and the Secretary may hold back new
tasks and the automatic recovery of unfinished documents. The Voice error then
offers **Review earlier processes**, and the Secretary panel shows **Review**.
The review lists each record and why CCCC is still waiting:

- **Check again** retries cleanup for that record only.
- **Accept** stops waiting for that record. It does not stop the old work: if
  that work is still running, it may keep changing files or documents or
  sending requests that cost money, and remote work may continue after local
  cleanup.
- **Accept all** appears for two or more records that can be accepted. It
  accepts them one at a time and stops as soon as anything changes; it is not
  one transaction.

Some records need offline review. Stop CCCC safely, then run
`cccc daemon process-recovery --owner daemon list` (or `--owner web`),
followed by `retry --id <id> --version <version>` or
`accept --id <id> --version <version> --accept-risk`. While CCCC Web is
running, these commands refuse to change Web's records. Do not delete files
under `CCCC_HOME` by hand. An agent that CCCC could not confirm after its
launch is reviewed with `--owner session`; see
[When CCCC cannot confirm an agent](operations.md#when-cccc-cannot-confirm-an-agent).

Use one `CCCC_HOME` on one host or container at a time. Before moving or
copying it elsewhere, make sure the work started from it has ended. On that
basis, CCCC releases records from an earlier boot without signalling anything
when it can identify that boot; this does not prove that remote requests ended.

On Linux, cleanup prefers the strongest process identity the system offers and
keeps records it cannot confirm for review; some systems still need approximate
matching, which can misjudge. On macOS, the crash watchdog still judges
processes approximately, by process group number and start time to the second: a
reused number, or the gap between that check and the signal, could stop another
process by mistake. How often this happens is unknown; earlier versions behave
the same way. At the next start, CCCC on macOS signals nothing: it releases a
record from this version once its process and its process group have both ended,
or a record from an earlier version once its process group has ended, and keeps
the others for review.

For the default local app flow, prefer restarting from the owning `cccc` session itself: `Ctrl+C` to stop the whole app, then run `cccc` again. That keeps daemon and Web on the same fresh code/runtime.

`Start` / `Stop` are only for Tailscale remote access and do not rebind the already-running Web socket.

CCCC keeps the token policy simple:

- localhost-only: direct loopback browser requests without proxy forwarding headers are passwordless and use a non-persistent local administrator principal
- LAN/private network and public URL/tunnel/reverse proxy: an Admin Access Token is mandatory before exposure

`CCCC_WEB_ALLOW_UNAUTHENTICATED=1` is only an unsafe listener override; it never grants API authorization or bypasses first-admin bootstrap. Plain HTTP manual LAN exposure is allowed by default for private-network use, but still requires an Admin Access Token before remote APIs can be used. Prefer an HTTPS reverse proxy, tunnel, or encrypted overlay for untrusted networks.

CCCC adds `frame-ancestors 'self'`, `SAMEORIGIN`, `nosniff`, `no-referrer`, a restrictive permissions policy, and HSTS on HTTPS responses. Supervised CCCC Web processes trust reverse-proxy forwarding headers automatically only while the effective listener is loopback. A supervised LAN/wildcard listener or externally managed reverse proxy must explicitly set `CCCC_WEB_TRUST_PROXY_HEADERS=1` and must overwrite—not append—client-supplied `Forwarded` and `X-Forwarded-*` headers. Direct public listeners should leave this flag unset.

Enter the Access Token in the Web sign-in form. CCCC validates it through the
`Authorization` header and establishes an HttpOnly, `SameSite=Lax` session
cookie. The cookie has a rolling 30-day lifetime and is refreshed when the Web
session is checked, avoiding repeated token entry after mobile browsers reclaim
a tab. The temporary header token is removed from browser session storage after
the cookie is established. Access tokens are not accepted in ordinary API, SSE,
or WebSocket query strings and should never be placed in shared URLs.

Reach follows the same credential rule. Its status payload exposes only a tokenless public
address. Clicking **Open Web** or **Copy admin sign-in link** asks the local authenticated
Rust Web session for a 120-second, one-time exchange code bound to that Reach
origin. The link carries the code in the URL fragment, which is not sent to the
server and which the page removes at once. Nothing is exchanged until someone on
that device chooses **Sign In**; the page then posts the code to the public
endpoint, which consumes it once and sets the HttpOnly cookie. Opening or
prefetching the link without choosing **Sign In** does not use it up or return
the cookie. Anyone who has the full link can still sign in with it, so send it
only to your own device.

A passwordless localhost administrator reuses an existing administrator Access
Token for this exchange; no new long-lived token is created. A remotely signed-in
administrator remains bound to their own active token. Revoking that token also
invalidates outstanding links backed by it.

Cookie-authenticated Rust Web writes and WebSocket connections require an exact allowed `Origin`, with a
same-origin `Referer` accepted only as a fallback. This check is independent of
CORS and blocks same-site sibling domains from submitting state-changing forms.
The sign-in exchange itself requires one `Origin` header equal to the address
CCCC serves (not `null`, not a `CCCC_WEB_CORS_ORIGINS` entry) and does not accept
`Referer`.

Cross-origin browser clients can opt in through `CCCC_WEB_CORS_ORIGINS`, a
comma-separated list of exact origins (scheme, host and port). Named origins
support credentials and are also accepted by Cookie write and Cookie-authenticated
WebSocket origin checks. Include only trusted client sites.

`CCCC_WEB_ALLOW_ANY_ORIGIN=1` instead enables wildcard HTTP CORS without
credentials, for clients that explicitly supply an `Authorization: Bearer ...`
access token and omit browser credentials. It does not bypass Cookie write or
Cookie-authenticated WebSocket origin checks, create an authenticated principal, or expose the local
passwordless principal to other sites. Local passwordless reads with an Origin
or Referer must identify the same loopback origin, just as writes do. Browser
WebSocket clients using cookies still need a same-origin connection or a named
trusted origin. Explicit Bearer-authenticated WebSocket clients do not require an
Origin match; token and Group permissions still apply.
If both settings are present, wildcard HTTP CORS takes precedence; use only
`CCCC_WEB_CORS_ORIGINS` for cross-origin Cookie sessions. Both settings are off
by default and require restarting the Web process to change CORS responses.

#### Reverse proxy headers

When a reverse proxy terminates HTTPS or exposes CCCC under another host, it
must overwrite the browser-facing host and protocol headers. These values are
used by every browser WebSocket (realtime events, terminal, Voice Secretary, projected browser)
and by Cookie-authenticated write protection:

```nginx
proxy_http_version 1.1;
proxy_set_header Host $host;
proxy_set_header X-Forwarded-Host $host;
proxy_set_header X-Forwarded-Proto $scheme;
proxy_set_header X-Real-IP $remote_addr;
proxy_set_header X-Forwarded-For $remote_addr;
proxy_set_header Upgrade $http_upgrade;
proxy_set_header Connection "upgrade";
```

Any one of the `X-Forwarded-*` or `X-Real-IP` lines above makes CCCC withhold the passwordless
local administrator, even when the proxy runs on this computer. A proxy that sends no forwarding
header may look like a browser on this computer, so keep these lines; `X-Real-IP` and
`X-Forwarded-For` also report the browser's address. nginx ignores the `proxy_set_header` lines of an enclosing block in any
block that sets its own, so keep all of them in the block that proxies to CCCC.

Do not pass through client-supplied `X-Forwarded-*` values. The trusted proxy
must overwrite them. CCCC also accepts RFC 7239 `Forwarded` with `host` and
`proto`, and handles comma-separated multi-proxy `X-Forwarded-*` chains by
using the first browser-facing value. A mismatch is rejected with
`csrf_origin_invalid` for Cookie-authenticated writes and WebSockets. If a proxy
cannot preserve the public host, configure its exact browser origin in
`CCCC_WEB_CORS_ORIGINS` instead of disabling source protection.

A token scoped to selected Groups receives global stream
metadata only for those Groups, and the global stream never carries message
content. Metadata for a message addressed to the user includes whether it asks
for a reply. Full event content remains on the per-Group stream and is subject
to the same scope check. Administrative capability changes require an Admin token.

Same-origin browser requests carrying `Sec-Fetch-Site: same-origin` satisfy the
Cookie CSRF check even when a reverse proxy rewrites Host or terminates HTTPS.
This does not require `CCCC_WEB_CORS_ORIGINS` or global proxy-header trust.
Proxies should preserve this browser-generated header, never manufacture it for
cross-origin requests. `same-site`, `cross-site`, `none`, and missing metadata
continue through the existing Origin/Referer and configured-origin checks.
Authentication and group permissions remain required. See the
[Fetch Metadata specification](https://www.w3.org/TR/fetch-metadata/).

Browsers send no Fetch Metadata on a WebSocket handshake, so Terminal and
stream sockets fall back to comparing the request `Origin` against the served
host. That comparison ignores the scheme, because TLS terminating at a reverse
proxy makes the origin server read every `https://` page back as `http://`.
Host and port must still match exactly — a different host, port, or subdomain
is rejected — and the scheme alone adds nothing, since an attacker able to
serve a page from this host would already control the site. Proxies that
rewrite `Host` still need `CCCC_WEB_TRUST_PROXY_HEADERS=1` or an explicit
`CCCC_WEB_CORS_ORIGINS` entry.

### Shared realtime connection

The Web UI uses one `/api/v1/events/ws` WebSocket per page for global metadata,
current-Group ledger events, and headless output. Switching Groups replaces the
subscriptions on the existing socket. Background pages release their subscriptions
and close the socket when none remain. This avoids occupying the HTTP/1.1 pool
with three persistent SSE requests per visible page; ordinary API requests remain
available with several workbench windows open.

Each subscription has an ID. Both sides ignore packets from retired IDs. Reconnects
resume the ledger from its last delivered event ID and request a headless snapshot
from the same tail that supplies subsequent deltas. Existing UI catch-up and
coalescing continue to apply. Global events contain only permitted Group metadata.
Token and Connect-frame authority are rechecked while connected; each Group
subscription also validates Group access before opening its producer.

The server uses a bounded eight-packet output queue and a five-second socket-write
deadline. Heartbeats detect broken connections, and closing the socket cancels all
its producers. A failed channel retries independently; transport failure reconnects
with backoff. The UI does not fall back to HTTP SSE, which would recreate the
connection-pool blockage. The existing SSE endpoints remain available for external
clients and use the same typed event producers. Deploy the updated UI and backend
together to enable the new endpoint.
