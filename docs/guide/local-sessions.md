# Connect existing native sessions

Native sessions are Codex, Claude Code, Pi, OMP and OpenCode V2 CLI sessions started independently of CCCC. They can collaborate through one CCCC daemon without pairwise invitations: enabling the integration admits this OS user's sessions to the same local CCCC instance. Unlike CCCC-managed agents, their process and conversation stay owned by the original application. Ordinary Groups, agents, messages and delivery receipts remain the collaboration record.

This is an experimental integration for Linux (including WSL), macOS and native Windows. It does not import or fork native session history, launch a replacement session, or require provider API keys. Your original runtime retains its account, model, approvals, context and terminal.

macOS and native Windows are less tested than Linux. [Automated checks](quality-gates.md) with a stand-in model send a first message and get its reply through Claude Code on both, and through Codex on macOS. On native Windows, the Codex check covers registration only: it runs in an administrator terminal, where Codex turns off its shared server. The same exchange with Codex passed on one Windows PC without administrator rights. These checks do not cover Pi, OMP or OpenCode V2 sessions that you open yourself on macOS or Windows.

Other runtimes, such as the Antigravity App or CLI, cannot be attached yet.

Sessions on another computer can use the [LAN session connector](#connect-sessions-from-another-computer-lan-or-public-relay) below. The ordinary local integration keeps its same-user/same-Home boundary; each computer owns its own native session metadata.

## Enable once

**From the terminal interface.** If you start CCCC with `cccc` in a terminal, type `/setup` there. It checks which of Codex, Claude Code, Pi, OMP and OpenCode are on `PATH`, their versions and whether this CCCC has already set them up. Nothing is picked by default: tick the apps whose sessions may work with each other with Enter, choose Continue, then choose Connect in the confirmation, which starts on Cancel. It runs the same enable step for each app in turn and shows what that app needs next. Reconfiguring Pi, OMP or OpenCode disconnects their open sessions until they reload (OMP: restart), and the screen says so before you confirm. `configuration written` means only that; open sessions still load it as described below, and setup sends no test messages. Press Esc to cancel a running setup; an interrupted app may be partly configured, so retry with `/setup` or its enable command and resolve any conflict it reports. Once sessions work together, `/sessions` in the same interface lists every session this CCCC knows, with its details, and the main screen lists the Groups they joined: Enter opens one, with each member's state, and can start or stop it.

**From the command line.** On the machine running CCCC, use the same OS user and `CCCC_HOME` as the daemon, then enable the runtimes you use. This also works where no terminal interface is running, such as a service or a remote host:

```sh
cccc sessions enable --runtime codex
cccc sessions enable --runtime claude
cccc sessions enable --runtime pi
cccc sessions enable --runtime omp
cccc sessions enable --runtime opencode
```

Codex **0.163.0+**, Claude Code **2.1.306+**, Pi **1.4.0+**, OMP **19.8.14+** and OpenCode V2 **2.1.4+** are required. Enabling registers the `cccc` MCP server and official native lifecycle hooks; Claude also installs a local plugin using the experimental [Plugin Monitor](https://code.claude.com/docs/en/plugins/manifest-reference#monitors). It preserves unrelated hooks and does not alter provider login state. Do not enable the integration unless local sessions may receive work from each other and from this instance's administrator.

Use native executables on the CCCC host. WSL and native Windows are separate environments, not interchangeable PID or socket namespaces. Windows hook commands use a generated PowerShell bridge; Claude Monitor still requires a supported native shell/Monitor configuration. A shell-prefixed Claude MCP launcher cannot automatically prove its direct parent and is rejected rather than assigned a guessed host. Unsupported configurations remain disconnected.

In existing sessions, reload native MCP/plugin configuration or start a fresh native session. If Codex asks you to review hooks when it opens, check that they are from CCCC and trust them there. You can also review them later in `/hooks`. After the first Claude Code setup, restart Claude Code; `claude --resume` lets you pick the conversation to continue, while `claude --continue` takes the most recent one in the current directory. `/reload-plugins` loads the CCCC plugin, but Claude Code documents MCP configuration changes as taking effect at startup, and the `cccc` MCP server is configured separately from the plugin. Claude must expose Plugin Monitor; unavailable/disabled Monitor configurations remain disconnected. CCCC-owned agents and assistants keep their existing integration and do not register as external sources.

Pi installs a local extension and a direct `cccc` MCP server through its official package/MCP commands. Run `/reload` in an existing Pi session, or start Pi normally; its session is registered immediately. Pi receives through the official `sendUserMessage(..., { deliverAs: "followUp" })` queue, which preserves active work and displays collaboration in the original TUI. Pi confirms receipt when the exact user-message event enters that native conversation; the API call returning alone is not a receipt. If Pi rejects input asynchronously, or a busy queue does not consume it within the 30-second handoff window, CCCC reports an uncertain delivery rather than a false acceptance. It does not resend that input automatically; check the original Pi session and agent Inbox before deciding whether to send again.

OMP needs CCCC 0.4.89 or newer. It links an extension through its official `omp plugin link` command, for the profile in effect (`OMP_PROFILE`); a session under another profile does not load it. OMP loads extensions only when it starts, so restart open sessions; `omp --resume` picks the conversation. Receiving works as in Pi. The extension runs the `cccc` MCP server itself and offers its tools in the main conversation: OMP may serve configured MCP servers to several sessions from one shared process, where CCCC could not tell which conversation is calling. Subagents do not get these tools. OMP asks for approval as it does for other MCP tools. If OMP already has an MCP server named `cccc`, setup stops and changes nothing. A project can define one too, in its `.omp/mcp.json` or `.mcp.json` for example: CCCC then stays off in sessions opened there, and OMP shows a notice.

OpenCode V2 installs an owned plugin in its global configuration directory without rewriting user JSON/JSONC. The server plugin establishes source-aware CCCC tools; the CLI plugin follows open sessions/tabs and queues messages through the existing local backend. OpenCode watches its configuration directory: reload or reopen the original session if the plugin has not loaded. Resume the same session to retain its history. A blank new-session screen has no session identity yet; open/resume a session or send its first native prompt. Remote-server CLI connections are outside this same-host integration. A conflicting or disabled `cccc` MCP registration stays unchanged and prevents receiving until resolved.

**For Codex and Claude, submit one message in the native session before checking CCCC.** With the current integration, Codex runs its startup hook when it first processes input, not merely when the terminal opens; you do not need to wait for the model's reply. An already registered session can remain visible while its shared app-server keeps it active, so another message is not required on every terminal reopen.

Repeated enable and disable keep their ownership checks, but are not free of effects: re-enabling Pi, OMP or OpenCode disconnects their open sessions until they reload (OMP: restart), and a retry after an interrupted run may stop at a reported conflict instead of finishing. Disable changes only registrations owned by this CCCC installation. Claude setup checks its local marketplace and installed plugin before changing MCP settings; if they point to another installation, setup reports the conflict without switching MCP to a different instance. Keep using the original installation, or explicitly remove its `cccc-local` marketplace before configuring another. Marketplace removal also uninstalls its plugins, so it is never performed automatically.

An enable command configures the integration; it does not confirm that an existing session has loaded it. Run `cccc sessions list` after the native reload and prompt to check which sources can receive; add `--include-offline` to also list registered sources that cannot receive right now. If a source is absent, check the CLI version, native MCP/hooks/plugin loading, Codex hook trust and Claude Monitor availability. Use the same OS user and `CCCC_HOME` for both runtimes and the daemon.

`cccc setup --runtime codex` preserves a recognized Codex native MCP registration, including its enabled state, additional arguments and original `CCCC_HOME`. It can still repair a known ordinary/obsolete entry; a failed or unreadable registry query leaves configuration unchanged. Use `cccc sessions disable --runtime codex` to explicitly return to ordinary MCP mode; rerunning setup is not a disable operation.

Availability means **able to receive**, not proof that a terminal window is open. Codex can keep its native app-server running after its TUI closes. It may still receive CCCC work and use model credits even with all Codex windows closed. To pause deliveries to that agent from this Group, select **Pause CCCC access**; work already started may continue. Plain MCP registration alone does not establish a receive channel.

Claude receives a Monitor notification with the Group, receiving agent, role,
scope key and a `cccc_message_history({"group_id":"…","event_id":"…"})`
instruction. A plain message from another agent in the Group arrives in the
notification when it fits. Anything else asks for that exact read before acting:
a message from you, Mail, a message with attachments, references or its own
project path, a long message, one containing `<`, `>` or `&`, and a message
that needs to refresh the Group's instructions when this session joins a Group,
starts a new conversation, reports compaction, sees changed rules or enters a new hour. A
notification that ends in `...(truncated)` needs the read too. The read's
`delivery_text` contains the complete message and reply/attachment guidance.
When a refresh is due, a native agent's own exact read includes the full Group
instructions; subsequent reads use a short receiving context. An accepted native
delivery containing the full instructions also satisfies that refresh. A short
Claude notification alone does not. Long messages stay intact in the ledger; notification
previews are not the full task. The read does not mark Mail as read, acknowledge
execution or replay delivery.

The native runtime still owns tool permissions. In its default mode, a CCCC tool call can wait for approval in the original terminal even after transport acceptance. Approve the requested tool there, using its per-tool remember option if you want fewer future prompts; bypass mode is not required.

### Upgrade an existing integration

Updating CCCC and loading new tool definitions into an existing native session
are separate steps. A compatible retained MCP can continue its current work
with its original tool definitions. A different version or source fingerprint
alone does not require interrupting it. When the user needs updated tools,
follow these steps after active work finishes:

1. Run `/setup` in the terminal interface and pick the runtimes you use, or run `cccc sessions enable --runtime codex`, `cccc sessions enable --runtime claude`, `cccc sessions enable --runtime pi`, `cccc sessions enable --runtime omp` or `cccc sessions enable --runtime opencode`, with the new binary to regenerate the integration commands. Keep the same OS user, `CCCC_HOME` and provider configuration. Resolve any reported installation ownership conflict before retrying.
2. Restart this CCCC instance through its normal service controls when adopting the new daemon. This does not reload MCP servers already running inside Codex, Claude, Pi, OMP or OpenCode.
3. Restart the `cccc` MCP server inside each native application so it loads the new executable and tool declarations:
   - **Codex:** let active and queued work finish, then choose `/daemon` > **Restart background server** > **Restart**. This restarts the MCP processes of every chat on that background server; the TUI reconnects to the same thread. Check `cccc` with `/mcp`, and review changed hooks in `/hooks`. If the Codex member then shows that it cannot receive, submit one message in that session to let it report to CCCC from the new server; this also applies when Codex replaces its background server while updating itself. If it still cannot receive, check that CCCC's hooks are trusted in `/hooks` and that the session is open in a Codex connected to the shared app-server. Then send a message there to let the trusted hook report (this starts a model turn), and use **Refresh status** on that member.
   - **Claude Code:** let active work finish, quit, and run `claude --resume` to pick the conversation. This loads the new MCP server, hooks and Monitor together. Without restarting, `/mcp` > `cccc` > **Reconnect** and `/reload-plugins` load the MCP server and hooks, but on Claude Code 2.1.317 a running Monitor keeps its old executable until the session restarts. Its notifications can arrive cut off: when one asks for the exact read or ends in `...(truncated)`, read the message from the ledger.
   - **Pi:** run `/reload` to replace the extension and its MCP server together.
   - **OMP:** quit and run `omp --resume` to pick the conversation. `/reload` does not replace extensions.
   - **OpenCode:** it watches the owned plugin directory; reload or reopen the same native session if its plugin or MCP declaration remains old.
4. Check the newly loaded tools: `cccc_message_history` must offer `event_id`, and `cccc_session send` must offer `mode`. `cccc sessions list` confirms receive readiness, not which tool declarations a native application has cached. If the tool fields are missing, finish reconnecting MCP before processing notifications that use them.

After each tool call, the `cccc` MCP server checks its version against the daemon address file. If the versions differ, a tool result names both and explains that tool definitions still come from the MCP build. It can also notice different source fingerprints when the version numbers match and both sides report a fingerprint. These notices do not establish incompatibility or require interrupting current work; the user can reload the integration when updated tools are needed. The same difference is reported at most once every six hours; a new difference is reported sooner. A native `cccc_bootstrap` result identifies the MCP process that supplied it.

Earlier MCP servers cannot perform the source check. A native agent reading a message by exact ID may instead see a notice that its client did not report an identity, with a link to the upgrade steps. This alone does not prove its MCP server is old. When updated tool declarations are needed, verify them after reloading: a matching version or fingerprint does not prove that the host reloaded them.

If the native application cannot reload those processes, resume its original
conversation after restarting it. Native history is retained. When Claude, Pi or OMP
resumes the last recorded conversation with the same provider configuration,
CCCC reconnects its previous Group memberships when the receive integration
attaches, provided the previous host has exited. Agent identity, role and paused
access are retained; Group pause/stop and delivery receipts are unchanged. You
do not need to join every Group again. Claude's in-app `/resume` also reattaches
the existing Monitor when its conversation revision changes.

If the original host is still open, CCCC does not transfer its memberships.
Close that instance if you intend to continue elsewhere, then reload the CCCC
receive integration. A different conversation, unknown configuration directory,
explicitly disabled integration, or conflicting old/new members requires an
explicit choice in **Add Agent → Native session**. Only the host's last recorded
conversation can be matched; CCCC does not scan native history. Restarting only
the daemon or relisting tools from an old MCP process does not update that
process's tool declarations.

### Codex shared app-server

Receiving requires the **shared app-server**. Enable automatic startup in Codex's `$CODEX_HOME/config.toml` (normally `~/.codex/config.toml`):

```toml
[features]
daemon_auto_start = true
```

Update the existing `[features]` table, then use a session connected to the shared server. For version-specific launch options, follow Codex's own documentation.

## Add sessions to a Group

As a Web administrator, open a Group, choose **Add Agent**, then set **Run type** to **Native session**. A switch above the list chooses whose sessions it shows: **This computer** (the default) or **Other computers**, where each paired computer has its own section. Sessions you select stay selected when you switch. The CCCC host is the session source, including when the browser is remote. To start a new Group from running sessions instead, choose **New** → **Create from existing sessions**. Discovery alone creates no Groups or agents and does not change the active Group.

The footer names the destination as **Target Group · *name*** and counts the selected sessions per computer. The primary button states what happens: **Add 2 sessions**, or a disabled **Add selected sessions** while nothing is selected. When creating a Group, the button reads **Create Group** and the footer says how many selected sessions it uses. A new Group created this way is always new, even for one session; it does not reopen an older conversation. Native session-to-session direct messaging still creates or reuses its Group automatically. All Groups remain in the sidebar until removed.

Under **This computer**, **How to connect · 3 steps** shows the enable command and next steps for each app, and **Troubleshooting** covers sessions that stay unavailable. When this computer has no sessions yet, the setup steps open by themselves. Unavailable sessions are marked **Unavailable to receive** and cannot be selected. When CCCC can explain why, the row shows the reason and **Check again**. Ready rows remain compact. Removing and restoring this computer's sessions moved to **Settings → This instance → Session access**, which also lists paired computers.

The session rows show working directories and, when available, a **CLI** or **VS Code** creation-origin badge for Codex. Origin comes from optional official thread metadata captured during registration, not from process/window guessing or conversation-history scanning. CCCC reads the client recorded when the thread was created, and the thread's source only when no client is recorded: Codex 0.166 records threads from its terminal interface with the source `vscode`. The badge describes where the thread originated, not which application window is currently open. Missing, unknown or unavailable origin metadata leaves a newly registered session with the ordinary runtime label, and an already registered session with the badge it had; it never changes identity, receive readiness or membership. Directory polling only reads the captured metadata.

Select at least one available session to submit. The count refers to sessions, not Groups. When creating a Group, a single selected session becomes Foreman automatically. With several selected sessions, use the **Foreman** selector under **New Group defaults** to choose one; it defaults to the first selection. The new Group's project directory comes from the first selected session on this computer, and the preview updates immediately; sessions only on other computers leave the Group without a local directory. Changing Foreman preserves the other selected sessions. The selector is absent when adding to an existing Group, whose roles stay unchanged. If a selection becomes unavailable during refresh, it stays selected and submission is blocked until it reconnects or is explicitly deselected.

Adding to an existing Group creates an agent only for each new source. Existing agents, roles, access settings, Group state and default directory remain unchanged. Sources already in the Group are marked and cannot be selected again. Paused members have a separate **Resume access to this Group** action; resuming access does not start the original application or resume the Group.

A different native conversation does not take over an old agent by itself. To
move an agent to another connected session, or between a native session and a
CCCC-managed runtime, use **Switch runtime** (below). Otherwise pause the old
membership if it should no longer receive work, and send any handoff context to
the new agent yourself. Restoring the same conversation after its host exits
follows the recovery rules above; this retains the original agent instead of
creating another member.

### Switch an agent's runtime

In the agent editor, **Runtime** first offers **CCCC managed**, **Native
session** or **Web Model**, then the item within it. Only the instance
administrator can switch; the control is unavailable in Exhibit. The agent keeps
its ID, role, tasks, Mail, reply requests, message history, agent state and
notes; only the runtime that runs it changes. To add a new member that is a native session, use
**Add Agent → Native session** in that Group.

What a switch does:

- CCCC stops the managed process that runs the agent. It cannot close a native
  application's process: stop the old session yourself if it is still running.
- A message the old runtime may have received without a confirmed result is
  listed in a handoff notice to the new runtime and is not delivered again
  automatically. Messages not yet handed over go to the new runtime. When it
  can receive during the switch, the notice comes first; an agent that is
  stopped, paused or has its access paused receives them all later, in the
  order they were written.
- CCCC does not move the old runtime's own conversation. Whether it remains
  visible or can be resumed depends on the provider and its configuration. While
  it can still be opened, you can keep a copy of its context first with
  `codex fork` or `claude --resume <id> --fork-session`.
- Switching to a native session removes the agent's managed configuration:
  command, environment, its own private environment variables and any Profile
  link. Deleted private values cannot be recovered; choose **Save as Profile
  first** to keep a custom configuration. A linked Profile itself is not
  changed. A local session's directory becomes the agent's CCCC workspace. A
  paired session shows its directory on the device and keeps the agent's CCCC
  workspace on the hub.
- Switching to a CCCC-managed runtime uses the configuration chosen there.
  **Do not start after switching** leaves the agent stopped, for example to add
  private environment variables before **Start**. Leaving a native session, the
  new runtime starts with a running Group; switching between managed runtimes
  starts it at once, as **Save & Restart** does. An agent whose CCCC access
  was paused stays paused.
- The old native session loses access to that member. Switch back explicitly
  if you want it to run the member again.
- If finishing a switch fails, for example while the disk cannot be written,
  the agent stops receiving and shows **Retry completion**. CCCC also retries
  when the daemon starts. Its messages wait until then; editing, starting,
  switching or removing the agent, and resetting its Group, wait for the retry,
  while **Stop** stays available. The rest of the Group keeps working and can
  start without it.
- Web Model agents switch the same way. Entering a Web Model starts nothing:
  connect it to a conversation in its settings, and its messages wait until
  then. Leaving one retires its connection, so coming back means connecting
  again.
- While CCCC is handing a message to the browser, a switch asks you to try again
  in a moment. A reply the old conversation is still writing may not come back
  to CCCC, and an unsent draft stays in that conversation for you to handle.

The CLI offers the same switch: `cccc actor switch <agent> --session <source_id>`,
`--runtime <runtime> [--command ...] [--no-start]` or `--profile <id>` for a
global Profile, and `--finish` to retry an unfinished switch.
On the hub, `cccc sessions node sources` lists connected paired sessions and
their `source_id` values.

### Contact another native session

Once both sessions appear in the directory, type a prompt like this into the sending session, for example Claude Code contacting Codex:

> Use CCCC to contact the Codex session working in `/path/to/repo-b`. List available sessions first; if several match, ask me which one to use. Ask it to review the parser change and reply through CCCC using Send. Use Send + Reply, not Mail, for this request.

Replace the runtime, repository directory and task as needed. You do not need to create a Group first. Runtime and directory help identify the intended session; when they are not unique, confirm the `source_id` rather than guessing.

The session uses `cccc_session` underneath:

```json
{"action":"list"}
{"action":"send","source_ids":["<another source_id>"],"mode":"request_reply","text":"Please review the parser change and reply through CCCC using Send.","insight":"The happy path is polished; the error path is still a rumor."}
{"action":"conversation","source_ids":["<source A>","<source B>"],"title":"Parser review"}
```

`cccc_session send`, `cccc_message_send` and `cccc_message_reply` all use `mode` in MCP calls. `message_mode` is the daemon IPC/event field, not an MCP argument. These MCP tools reject it, including when both names are supplied, and reject invalid mode types or values rather than silently selecting a default.

`action="conversation"` only creates a Group; it does not send a message. Use
`action="send"` with `source_ids` and `text` to create/reuse a Group and deliver
your request in one call. Nonempty message fields or non-default delivery modes on `conversation`, `list`
or `leave` return an error with that guidance, rather than silently discarding
your request.

The MCP port supplies the sender's identity; the model cannot choose another source as itself. The first direct send creates or reuses an ordinary Group containing the sender and selected recipients. The response supplies `group_id`. Subsequent ordinary CCCC tools require that explicit Group ID: a native session can belong to multiple Groups, so it never falls back to the globally active Group. Existing message/reply and peer-insight rules apply.

`cccc_session` with `action="list"` also returns `self_memberships`: each existing Group's ID/title, the session's agent ID/role, enabled access and Group state. After `/clear` or a context reset, use that list to recover the explicit Group ID, then call `cccc_bootstrap` for that Group. This does not create another Group. A temporary loss of the receive channel does not revoke an enabled member's ability to read or reply while its native lifecycle identity remains valid.

The `insight` above is one sharp, visible line from the sender, required by the existing agent-message rules. It is not private reasoning. After receiving a message, use the normal CCCC reply tool with its Group and event IDs; ordinary native terminal output is not automatically sent to another participant.

`cccc_bootstrap.session.members` lists the current Group's agent IDs, runtimes, roles and enabled access. Native members also include `source_id`, so a discovered session can be matched to its agent. Use these agent IDs directly with `cccc_message_send` or reply using the received `event_id`; basic member discovery does not require enabling a management capability. This is a membership snapshot, not proof that a recipient is currently receiving or executing work.

The equivalent human CLI entry points are:

```sh
cccc sessions list
cccc sessions send --to '<source_id>' --text 'Please review the parser change.'
cccc sessions create --sources '<source A>' '<source B>' --title 'Parser review'
cccc sessions send --group '<group_id>' --text 'Please summarize your conclusions.'
```

`--from <source_id>` explicitly attributes a CLI send to that Group member. As with other local IPC operations, OS access to this CCCC instance is the trust boundary; source IDs are not authentication credentials.

Sending by `source_ids` or CLI `--to` addresses the selected sources, even if their reused Group has gained other members. Do not combine `source_ids` with `group_id` or `to`: choose source-directed sending or explicit Group addressing. Sending with an explicit `group_id` / `--group` retains normal Group broadcasting unless recipients are explicitly specified.

### Timely conversation or asynchronous Mail?

- **Send** (`send`): request prompt delivery through the native receive channel. The runtime owns when it processes the input; delivery is not proof of reading or completion.
- **Send + Reply** (`request_reply`): the same delivery path, plus an explicit reply obligation. Use it for a review or decision whose response you need.
- **Mail** (`mail`): leave a durable Inbox item without immediately waking or writing to the native runtime. Use it when awareness and a reply can wait.

For a back-and-forth conversation, use Send / Send + Reply and reply through CCCC using Send. `cccc_session send`, `cccc_message_send` and `cccc_file_send` in the native MCP integration default to Send; choose Mail explicitly for asynchronous work. For an ordinary managed agent, `cccc_message_send` and `cccc_file_send` still default to Mail, except that a message or file for the user, who has no Inbox, defaults to Send. `cccc_message_reply` defaults to Send. The native `cccc_session` example above explicitly selects `mode="request_reply"`.

Receive-ready does not mean idle. Native Mail uses the Group's ordinary reminder delay (**30 minutes by default**), not the managed-idle shortcut. To shorten it, open **Settings → This group → Delivery** and lower **Mail Notice After (sec)**, for example to `60`. CCCC checks once a minute, so this normally produces a notice after about **1–2 minutes**, not immediately. `0` disables Mail notices. Changing **Mail Notice When Idle (sec)** alone does not shorten the wait for native sessions.

Lowering the first-notice delay does not repeat a notice already issued for the same pending Mail batch. Either runtime can read Mail sooner through `cccc_inbox_read`. A later Mail notice requests an Inbox check rather than delivering the Mail body or consuming it automatically. The notice itself enters the native receive channel and can trigger model work; it is not a UI-only notification.

## Group and repository boundaries

A Group is a collaboration namespace, not a single repository. Sources in different repositories may join the same conversation: their detected roots are attached as the Group's scopes, and each agent retains its own default scope. This does not move either native process to another working directory or synchronize their conversation histories. Scope metadata is not a new filesystem sandbox or an additional grant from the native runtime.

One limitation is explicit: separate checkouts/worktrees with the same Git origin share the existing project scope identity. CCCC currently cannot represent both physical roots in one Group and rejects creating or joining that combination with `local_session_scope_conflict`, without partially adding members or directories. Use separate Groups for those checkouts. Sessions in the same physical checkout, or in different projects, can still be combined.

When creating or editing a managed agent in the Web UI, **Working directory** offers **Follow Group** or a fixed attached directory. Follow Group uses the Group's active scope at startup; a fixed directory is independent of later Group scope changes. This also applies to Profile-linked agents. With one scope, Follow Group needs no extra selection step; **Fixed directory** can still pin that scope.

Choose **Add another directory** to browse or enter another repository on the machine running CCCC. **Add and select** immediately attaches it to this Group and selects it in the agent draft, without changing the Group's active/default directory, any project's default Group, or the globally active Group. It does not save the agent or Profile. Canceling the agent form discards the agent draft but does not detach an already-added directory. Reusing an attached directory selects it without duplicating it; a conflicting physical checkout with the same scope identity is rejected instead of silently rebinding existing agents.

Saving changes only the next-start configuration: it does not restart or move a running process. A running managed agent keeps its original launch directory for CCCC repository/file/edit/shell tools, attachments, bootstrap and prompts, even if the saved selection, Group active scope or backend changes. Use an explicit restart when ready to apply the new configuration. Switching physical repositories does not promise to inherit the old repository's native session or context.

For a CCCC-managed Claude agent, first-time workspace trust or bypass confirmation is completed by you in the agent's existing terminal. A persistent waiting notice identifies the pending confirmation. Changes to Claude's confirmation files trigger a managed launch retry; connection and message delivery resume only after that retry succeeds. If you decline or exit, the agent stays stopped for the current daemon run until you explicitly choose **Launch** or **Relaunch**, or stop and restart the Group. Restarting the daemon can attempt to restore agents in a running Group again; it does not grant confirmation. See [Claude startup confirmation](./web-ui#claude-workspace-trust).

Bootstrap reports the caller's tool workspace separately from the Group active scope. A running managed agent reports `source: runtime_launch`; a stopped agent resolves its saved selection. Detaching a fixed directory leaves that selection unavailable instead of silently choosing another repository. The live managed owner can continue using its original launch root until exit; the next start requires a valid selection.

External local sessions retain their native working directory, managed by the original runtime, and do not offer this managed launch selector. Their CCCC tools use the Group/agent scope configuration, not an observed native process cwd. An explicit ordinary Group scope change or same-key attachment rebind can therefore change Native CCCC tool roots without moving the original application. This is different from **Add another directory**, which never changes those selections or rebinds an existing root.

An ad hoc conversation is an ordinary Group. There is no separate temporary/formal Group type, expiration or automatic ledger deletion. The same normal Group controls apply when the collaboration ends.

Resetting a native direct Group retains its direct-conversation identity and transfers only project defaults actually owned by that Group; it does not claim other attached projects. Copy/import instead preserves native source references and history with **CCCC access paused** in the imported Group, even within the same instance. The preview identifies those memberships; explicitly resume access only when that new Group should share the source. Import does not change the source Group, copy live lifecycle/receiver authority, or make the imported Group replace the original direct conversation.

Existing CCCC roles still apply: the first visible agent in membership order is foreman, and the others are peers. A new native-initiated conversation puts its initiating session first; a human-created conversation places the explicitly selected Foreman first, preserving the relative order of the remaining selections. Duplicate selections add one member. Reusing an existing direct conversation preserves its agent order and roles, even when the other participant initiates the next message. These roles affect Group coordination permissions, not ownership of the native processes. Neither direct sends nor replies require a foreman relay: participants address each other through the Group. The first direct send establishes the Group automatically, so callers do not have to create or join it manually first.

The private Web sidebar discovers these Groups through its existing global event subscription, including Groups created from native MCP without an open local-session dialog. Select the Group to follow messages, replies and delivery receipts in Messages. This view contains CCCC collaboration traffic, not every exchange from the original native sessions. The Terminals view identifies each external source and its availability; it does not display or control the original terminal screen.

## Ownership and delivery

An external agent's Web pane identifies its native ownership instead of presenting a fake PTY or mirrored transcript. It opens the same agent editor as other agents: its avatar, name, behavior preset and notes stay editable, its working directory is read-only, and settings that apply only to a process CCCC starts are hidden. Configure model, credentials and runtime behavior in the original application. **Pause CCCC access** disables that Group membership; it does not stop the native process. **Resume CCCC access** enables that same source's membership without resuming a stopped or paused Group. The same separation applies to CLI agent Start/Stop for native members. Managed restart/new-session operations are rejected for external agents.

Paused CCCC access, a paused/stopped Group, and an unavailable native receive channel are different states. Resume the access or Group you paused; reload the native integration only when its receive channel is unavailable. Removing the agent removes its membership in that Group, not its original application or native history.

Codex receives on its existing local app-server. While Codex is in the middle of a turn that can take direct input, CCCC adds the message to that turn, as pressing Enter does in the Codex CLI, allowing Codex to use it during that turn instead of in a separate turn after this one ends. When Codex is idle, compacting its context, or waiting for an approval or for your answer, CCCC uses Codex's official `queue` command as before. This applies only to messages CCCC hands over: your own input keeps each Codex client's Enter/Tab or follow-up setting, and a Codex hook can still decline a message after it is handed over. Pi and OMP receive through their native extensions and follow-up queues. OpenCode receives through its CLI plugin and existing backend queue. Claude receives through one persistent native Monitor, without model-driven polling or rearming. A transport acceptance confirms native handoff, not that the model executed or replied to the message. Pi and OMP require the exact native user-message event to confirm admission, because their public queue APIs have no admission receipt; the other integrations acknowledge their native queue/Monitor.

Enabling the integration is a one-time configuration step, not a per-conversation setup or Group handshake. New conversations and receive-channel reconnects do not require reinstalling the hooks or MCP server. Native identity, Group membership and model context have separate lifetimes:

- **Resume the exact same Codex thread:** it reconnects the same source and retains its Group memberships, once the original application has loaded it and the integration is available.
- **Create a different Codex thread:** it is a new source, even in the same terminal or directory. The old agent stays bound to the old thread; it is not deleted, disabled or reassigned automatically. The old thread may still receive CCCC messages while the shared app-server keeps it loaded.
- **OpenCode V2:** each open native session is a separate source. Switching or closing a session withdraws that TUI's receive lease when the session is no longer open in a tab. Reload and exit retire the captured revision; reopening the same session can reuse its agent memberships after the original owner exits. A second live TUI does not take over the first receiver. New/forked sessions have their own sources and require explicit Group admission. The shared backend and native history remain owned by OpenCode.
- **Start a new Pi or OMP conversation, or reload Pi, within the same native host:** the source and Group memberships remain, while the captured lifecycle revision changes. An old extension cannot act for the replacement context. Exiting retires the source. A replacement process is a new source: when it restores the old host's last recorded conversation, for example with `pi --session <id>` or `omp --resume <id>`, with the same provider configuration, its receive integration reconnects the previous Group memberships under the recovery rules above. Any other replacement requires explicit admission as a new agent.
- **Clear Claude's conversation within the same native host:** the source and Group memberships remain; a lifecycle callback with a new native conversation ID updates the revision. Clearing context does not leave those Groups. A replacement Claude host is a new source: when it resumes the old host's last recorded conversation with the same provider configuration after that host exited, its receive integration reconnects the previous Group memberships under the recovery rules above. Any other replacement requires explicit admission as a new agent.

The **Native session** list also shows registered live sessions whose receive channel is not ready; they cannot be selected for admission until ready. Each source shows whether it is already a member of the Group or has paused access. Choose **Resume access to this Group** explicitly to restore a paused member; the primary button only adds selected new members. Group pause/stop remains independent.

To collaborate from a new source, create a conversation or explicitly add it to an existing Group through **Add Agent → Native session**. Discovery and restoring native history do not join a new identity to old Groups. If you are switching to an unrelated task, explicitly pause CCCC access or leave the old memberships instead of assuming a new or cleared native conversation ends them.

### Resume a native session locally

In the private Web, the administrator can open a native agent's details to see **Native session recovery**. It separates native receive/lifecycle status from **Pause CCCC access** and Group pause/stop. An unavailable receiver does not prove the native process exited. If the original application is still open, check it and reload its CCCC integration instead of launching a duplicate instance.

Online recovery details default to collapsed. The pane reads on visibility and relevant state changes, not a repeating timer; expanding details does not make another request. Use its single **Refresh status** action for later changes. A recorded End or integration disable remains the reason even after its host exits.

For a live Codex source, **Refresh status** explicitly rechecks the existing receive channel. Claude, Pi, OMP and OpenCode refresh read the current recovery record. Neither starts/resumes a session or replays failed/ambiguous deliveries. An inconclusive Codex check keeps a concise failure message alongside the freshly validated recovery record, without another GET or automatic retry. Lost access, a changed binding or an unreadable recovery record clears private details. Ended, exited and disabled identity is not revived by this button.

When a local Codex session is disconnected, expand the question in the
agent panel to see why the CLI can still chat while CCCC cannot deliver
messages.

If **Refresh status** says that Codex's shared server has not loaded this thread,
the CLI may still be usable but unable to receive CCCC messages. On Linux with
Codex CLI 0.177.3, passing `-c model_context_window=…` on the command line
can cause this even with `daemon_auto_start` enabled. To keep that setting,
put `model_context_window` in the top level of the appropriate Codex config
file and omit the override from the launch command.

Let any work finish and exit the original CLI before resuming the same thread
with **Copy command** below. Submit one message in the resumed session to
register it (this runs a model turn), then refresh its status. With an existing
shared server you can explicitly connect using
`codex --remote unix:// resume '<native-thread-id>'` in the same directory and
environment. You do not need to restart the shared server for this recovery.

Restoring readiness can let previously authorized pending work continue through the normal delivery worker, including in other Groups sharing that source. The refresh operation itself does not enqueue or replay messages; pause membership access or the Group first if pending work should remain paused.

The pane offers **Copy directory** and **Copy command**, using the last working directory and native ID registered by CCCC. The snippet includes this CCCC instance and any captured provider configuration directory. Its shell label comes from the CCCC host: Bash/zsh on Linux/macOS, PowerShell on native Windows. Run the command on the original machine and configuration, not necessarily the device displaying the Web page. The Web only displays/copies it; it does not execute it. Recovery details are not available to Group-scoped Web users or Exhibit viewers.

Run the original runtime in its original working directory, using the same provider configuration directory (`CODEX_HOME`, `CLAUDE_CONFIG_DIR` or `PI_CODING_AGENT_DIR`) and CCCC instance (`CCCC_HOME`). To restore a known native conversation:

```sh
codex resume '<native-thread-id>'
claude --resume '<native-conversation-id>'
pi --session '<native-conversation-id>'
omp --resume '<native-conversation-id>'
opencode --session '<native-session-id>'
```

If you do not know the native ID, use `codex resume`, `claude --resume`, `pi --resume`, `omp --resume` or OpenCode's session picker to choose from the original application's session picker. A Claude, Pi or OMP CCCC `source_id` is a host fingerprint, **not** a conversation ID; never pass it to `--resume`.

CCCC retains its last lifecycle metadata after an End or host exit, without retaining live tool/receiver authority or copying provider history. Existing records from before this feature may lack recovery information: the pane reports unknown state/directory, keeps a known Codex thread ID, and otherwise uses the native session picker rather than guessing. A fresh native lifecycle callback captures the current information; unreadable metadata is a read error, not evidence of exit. This guidance cannot guarantee the provider still has the conversation or configuration directory.

These are manual recovery commands, not availability checks: restoring a session can resume queued work and use the model. Resuming the same Codex thread can reconnect its existing memberships. Claude, Pi and OMP in a replacement host reconnect their previous memberships when they resume the old host's last recorded conversation with the same provider configuration after that host exited. A different conversation, a still-open original host or another provider configuration needs explicit admission as a new agent. You do not need to reinstall hooks for any of these cases.

When a replacement Claude, Pi or OMP host does not reconnect this way, open the original Group, choose **Add Agent → Native session**, select the reconnected source and add it. This adds a new agent without taking over the old agent, role or pending work. To continue as the original agent instead, switch that agent to the reconnected session with **Switch runtime**. Resume paused membership access and paused/stopped Groups separately when you intend to continue delivery. If integration setup itself was disabled, re-enable it and reload native configuration first; merely resuming provider history does not reinstall the integration.

### Delivery across reconnects

Each Group message is handed off separately in order, with its own receiving Group/agent/role/scope context even after bootstrap. Old handoff confirmations cannot confirm newer work. Across different Groups, the native runtime owns execution order.

Known rejection is recorded as failed; an uncertain submission is recorded as ambiguous and is not automatically repeated. One such outcome releases its slot so later messages can proceed. A missing Monitor acknowledgement is bounded to 30 seconds. Ordinary delivery to an unavailable source stays pending without a durable claim until its channel is ready for handoff, including across a daemon restart; other sources remain independent. If access or the Group is paused **before native submission**, a claimed attempt carries `retryable=true` and resumes as pending work. Already accepted or uncertain handoffs never replay automatically. Older failed receipts without explicit unsubmitted evidence also require a deliberate retry. After an abrupt daemon exit, unsettled claims at the handoff boundary still become ambiguous and require review rather than automatic replay. Normal Group delivery controls provide an explicit retry where appropriate.

Failure to start the native queue process is known not to have submitted input and remains retryable; failure after it started can still be ambiguous. Codex's command-line limits apply to the complete rendered delivery, including Group context and bootstrap. An oversized or otherwise unrepresentable payload fails explicitly before claiming it: shorten the message or use an attachment. CCCC does not truncate or silently split it. The official queue takes message text in process arguments, which can be visible to other processes with the host OS's command-line inspection permissions.

Pending backlogs larger than an in-memory queue or startup query page continue in bounded batches as delivery capacity becomes available. They do not require another message, repeated status refreshes or a manual agent Start to reach the remaining items. Paused/disabled memberships and paused/stopped Groups remain fenced; enabling an imported native agent restores only that membership, never starts the original application, and does not resume a paused/stopped Group.

After an instruction file such as `AGENTS.md` or `CLAUDE.md` in a connected session's working directory, or a directory above it, changes, the next CCCC message to that session that has room for it carries a one-time line asking it to check the current project instructions; Claude receives a short form in its Monitor notification. CCCC starts comparing when the session joins a Group, when a Claude, Pi, OMP or OpenCode receiver attaches for a session that is already a member, or when the daemon starts with it registered; otherwise at its first message. See [When instruction files change](best-practices.md#when-instruction-files-change) for what is not covered.

Receiver presence is ephemeral and reconnects after a daemon restart. Current native identity comes from CCCC-owned lifecycle metadata, including callbacks while the daemon is down. No native conversation database or transcript is scanned. The global directory is restricted to the private Web administrator and is unavailable in Exhibit or through remote model connectors.

## Connect sessions from another computer (experimental, LAN or public relay) {#connect-sessions-from-another-computer-lan-or-public-relay}

**Experimental:** Cross-machine device sessions and the optional public cross-network relay are experimental. They have been verified on Linux with isolated Homes and network namespaces on one host (along with Windows system-proxy and terminal-pairing checks in CI). End-to-end acceptance across two physical computers, real public HTTPS relay tunnels, macOS and native Windows is still pending, and macOS system-proxy code is not yet covered by CI.

A paired **computer** contributes its sessions to this hub through the device connector. Pairing does not register it with the account. The devices listed on the account website are CCCC instances linked through [CCCC Connect](connect.md), not the computers paired here.

The device connector supports existing **Codex, Claude Code, Pi and OpenCode** sessions, not OMP. Both computers need a CCCC build with session-node protocol 1 (Rust 1.91). Pi and OpenCode also need a CCCC version that offers them on both computers. An older hub shares only Codex and Claude Code sessions; when you pair with `--runtime pi` or `--runtime opencode`, the connector says so. Sessions from paired computers appear under **Add Agent → Native session** when you switch to **Other computers**, one section per computer. Selecting sources does not admit them: adding still waits for verified Group membership and rejects unavailable sources. Pairing alone creates no Group membership.

### Pair a computer from its terminal

1. On the hub, open a Group's **Add Agent → Native session**, switch to **Other computers** and choose **Pair a computer**; the sessions you already selected stay selected. Select the application: **Codex**, **Claude Code**, **Pi** or **OpenCode**. Copy the command and run it on the other computer in the OS account and `CCCC_HOME` that own its native sessions. For Codex, run:

   ```sh
   cccc sessions node connect --runtime codex --ticket-stdin
   ```

   Use `--runtime claude`, `--runtime pi` or `--runtime opencode` for the other applications. The device name defaults to its hostname. Add `--name` to choose a different display name.

2. When the other terminal asks for a ticket, choose **Generate and copy pairing ticket** on the hub. Paste the copied ticket at the terminal prompt and press Enter. The prompt does not show what you paste. Each ticket can enroll one new computer and expires after ten minutes. **New ticket for another computer** also generates and copies in one click. If the browser refuses the clipboard write, **Copy pairing ticket** retries with the same unexpired ticket, and **Show pairing ticket** displays it for manual copying. Give the ticket only to the person pairing that device. Keep it out of shell arguments and chat logs.

3. Keep the connector running; closing its terminal disconnects the computer. Wait until it prints **Session node connected**. A line such as `Native claude integration enabled`, naming the selected application, confirms its local configuration. **Waiting for hub confirmation** means that the encrypted connection is up and device registration is still in progress. Finish its hook or plugin setup as described above and submit a prompt in the original session so it registers. On the hub, choose **← Back to sessions**. The computer's section lists its sessions once they can receive. If the computer is connected but none are ready, the section says so: open or resume the original session on that computer, load its CCCC integration and send it a message. The list refreshes automatically. Select the sessions and add them; the footer names the target Group. To pair from settings instead, use **Settings → This instance → Session access → Pair a computer**, then add the sessions from the Group. A paired computer can reconnect before any of its sessions have joined a Group.

For a first connection, the connector checks the ticket format and the running daemon before enabling the selected runtime's integration. A missing or malformed ticket leaves the application configuration intact. When you supply `--runtime`, local integration can already be enabled by the time pairing fails because a well-formed ticket has expired or been used. If native setup itself fails, inspect its error for partial configuration. If the connection fails after setup, the integration stays enabled. The connector starts a daemon only in a vacant Home. An incompatible running daemon requires an explicit upgrade. Hook trust and native application restarts remain under the user's control.

Omit `--runtime` when the applications you use are already configured. A CLI that does not recognize `--runtime` can run `cccc sessions enable --runtime codex` or `cccc sessions enable --runtime claude` first, followed by `cccc sessions node connect --ticket-stdin`. Current clients pair entirely in the terminal. Previously paired computers reconnect with `cccc sessions node connect` in the same Home.

A new pairing replaces the saved local reconnect route, grant and membership hints only after the hub accepts it and local saving succeeds. Failure or cancellation preserves the current saved reconnect configuration; concurrent changes are not overwritten. A local save failure does not undo a pairing already accepted by the hub.

If reopening a conversation on a paired device gives it a new source, edit
the existing agent on the hub, select that device session, then choose **Switch
runtime**. This keeps the same agent, its role and its tasks. If the device's
access was revoked, pair it again before choosing its current session.

If the terminal reports **Hub confirmation was interrupted**, the hub may already list the device as authorized. The connector retries with the same device identity. When a Group is still listed in the registry but its configuration file is missing, the hub omits that Group from the device’s memberships during pairing and synchronization.

The original application keeps its account, model, context, cwd, terminal and approvals. The hub owns the Group, agent role, collaboration ledger and message delivery receipts. The connector exports only this Home's registered sessions of the applications both computers support, not other remote sources. It does not copy native provider history or credentials. A session on another computer receives text only: a message with attachments is recorded in the Group but not delivered to it, and an answer with attachments to its question is refused. Each message to a remote session names its `hub_id`. A remote Pi or OpenCode session passes that `hub_id` with the `group_id` in CCCC tool calls; without it, a call acts on this computer's own CCCC.

CCCC supports [remote Web access](web-ui.md#remote-access), including Cloudflare/Reach tunnels. Device pairing can use that public entry as a relay. The relay is off by default. Turn it on under **Public cross-network relay**, in the pairing view or in **Settings → This instance → Session access**; it shows the public address it will use; it can be turned on only while remote access is enabled with an HTTPS `web_public_url`. While it is on, new pairing tickets also carry a private relay entry, and the existing tunnel forwards `/relay` WebSocket traffic and the `/ping` and `/generate_204` discovery probes to this Web runtime. A path-only proxy must forward all three. Loopback HTTP origins are accepted for isolated checks; other cleartext relay URLs, embedded URL credentials, query tokens and arbitrary path prefixes are rejected.

Turning the relay off stops relay forwarding and removes the relay entry from unused tickets; turning remote access off also stops relay forwarding. Neither affects direct connections or device grants. Web access settings that cannot provide a secure relay origin, such as a LAN HTTP URL or a custom path prefix, cannot turn the relay on and leave device pairing in direct-only mode. They do not block existing LAN connections or new direct pairing. A relay URL supplied in a device ticket is still validated strictly before connection.

The connector keeps iroh QUIC direct paths. When direct IP/UDP addresses are unreachable, it can use iroh's native WebSocket relay through the public entry. The relay forwards encrypted QUIC packets; provider history, account credentials and the application pairing secret do not pass as relay HTTP credentials. A separate ten-minute bootstrap capability authorizes only the relay connection. The application pairing secret still travels inside the end-to-end encrypted channel. After enrollment, reconnect uses the saved device key; the bootstrap token is not retained in the saved public route or status output.

A device with both direct and relay addresses first tries its normal route. If the encrypted connection cannot be established, the connector tries the authorized relay from a fresh local endpoint using the same device key. This lets pairing proceed when UDP can reach the hub in only one direction. If the relay attempt also fails, the connector backs off and tries the full route again. Its saved route retains all addresses for future connections.

The native connector selects an outbound **HTTP(S) CONNECT proxy** for the relay destination. Process settings take priority: an HTTPS public relay uses `HTTPS_PROXY` / `https_proxy`, then `ALL_PROXY` / `all_proxy`; setting only `HTTP_PROXY` does not configure an HTTPS destination. For an explicit override, set `HTTPS_PROXY=http://127.0.0.1:7890` in the terminal that starts the connector, then use the normal connect command and paste the ticket at its prompt. An explicit `https://proxy` URL uses TLS to the proxy itself.

With no applicable process proxy variable, macOS uses the system's per-destination static HTTP/HTTPS proxy and its Exceptions List / simple-host exclusions. Windows reads the current user's Internet Options for the active connection, including static per-scheme proxy lists and bypass patterns such as `<local>`. A system setting labelled HTTPS or Secure Web Proxy describes the destination scheme; its bare host and port use ordinary HTTP CONNECT, not TLS to the proxy. Other platforms retain environment-only selection. The connector reads the policy when it opens a local endpoint, including a saved-pairing resume or a fresh relay attempt. A working endpoint keeps its selected policy. CCCC does not change system settings, scan local ports or install a proxy watcher.

`NO_PROXY` / `no_proxy` bypasses matching hosts, domain suffixes, IP addresses and CIDR ranges before any system lookup; `*` bypasses all relay destinations, including IP literals. On platforms with case-sensitive environment names, when both cases of a variable exist the uppercase value takes precedence, including an empty value; Windows treats the names as the same variable. Applicable process proxy variables that are present but all empty select direct access instead of system fallback. The hub's loopback relay is always direct. UDP direct paths are unaffected by HTTP proxy settings and follow the operating system's routing, including an existing VPN; CCCC does not create or force a VPN.

SOCKS proxies, visible proxy credentials and unparseable selected proxy settings are not supported by the native relay. System PAC/WPAD policies are also unsupported: CCCC does not execute or fetch their scripts, read Keychain / credential-vault secrets, or treat an automatic policy as permission for bare public-relay access. These settings disable that relay path with a fixed message that does not echo the setting; available direct IP/UDP candidates remain usable, and a relay-only route fails clearly if no usable route remains. An explicit environment proxy or `NO_PROXY` override still takes priority. A successful `/generate_204` HTTP probe alone does not establish a relay WebSocket, device authentication or end-to-end session delivery.

Existing IP-only version-1 tickets and saved direct routes remain readable. New relay tickets use ticket version 2; the application ALPN and hello protocol stay at `cccc/session-node/1`. Both the new hub runtime and relay connector require a daemon that advertises `relay_ticket_version: 2`; an older running daemon or gateway reports an explicit upgrade requirement and is never replaced automatically. To add public fallback to an already paired device whose saved route is IP-only, stop only its connector, issue a fresh ticket, and run `cccc sessions node connect --ticket-stdin` again. The original application stays running, and an already-enabled device retains its grant and memberships. Revoked devices still need a new grant and explicit Group admission.

The gateway binds its native relay only on loopback and publishes that listener through the authenticated device route. The public route does not use Web administrator tokens or browser cookies: iroh proves the device key, then CCCC checks the device grant or scoped bootstrap capability. Exhibits cannot serve the relay. Revocation disconnects existing relay connections and denies re-entry. Turning the relay or public access off closes relay access without revoking valid LAN device grants. Unknown application writes are never replayed when a path or connector reconnects.

The CCCC daemon owns the hub gateway. Issuing a ticket, from the Web or with `cccc sessions node host`, opens it; the command prints the ticket and returns, and restarting the Web does not disconnect direct devices. After a daemon restart the gateway reopens while an enabled device is paired. `cccc sessions node stop`, or **Stop receiving other computers** in **Settings → This instance → Session access**, closes it until the next ticket is issued; paired computers stay enrolled.

Direct-only use still needs a reachable hub UDP address. Its first start saves the chosen UDP port, and ordinary gateway restoration reuses that route. For a fixed firewall rule, run `cccc sessions node host --port 42771` on the hub. If the hub runs in WSL2 with its default NAT networking, other computers normally cannot reach the advertised UDP address directly from the LAN, and `netsh interface portproxy` forwards only TCP. On supported Windows versions, use WSL mirrored networking and allow inbound UDP, or enable the public relay. Public fallback also requires the relay switch to be on and the Web runtime and tunnel to be reachable; enabling a configured address is not proof of external network health. Changing the public address requires a fresh routing ticket on each affected connector. The same applies when the hub's LAN address changes: the running gateway keeps advertising its old address, and direct-only devices keep dialing their saved route. Stop receiving other computers, then issue a ticket for each direct-only device; the first ticket reopens the gateway on the current address. Stop the connector on each affected device, leaving its sessions running, then start it with the new ticket using `cccc sessions node connect --ticket-stdin`. The already paired device keeps its grant, sessions and members, and later reconnects use the new route. A saved relay route that stays reachable can reconnect using the existing pairing.

**Current scope:** text messages and replies within the admitted Group, exact message reads, Inbox, bootstrap/help, tasks, agent state and context tools. Cross-group or Connect sends and replies, attachments, hub file paths, backlog, files, command execution, capability installation and code-mode are not proxied to the hub. Use the native application's own tools on the original computer. Inbound attachments also fail explicitly before native handoff; this connector does not transfer them. Claude may first receive an exact-read notification, then use `cccc_message_history` to fetch the full text and instructions as usual.

Native `cccc_session list` includes remote memberships with `hub_id`. Pass the explicit Group ID to Group tools. Remote Pi and OpenCode Group calls always pass that `hub_id` as well; Codex and Claude Code pass it when local and remote Group IDs collide. No ambiguous call silently switches machines. A disconnected broker reports failure rather than falling back to the local Group.

Ctrl-C closes the bridge without stopping native sessions. Resume a paired computer with:

```sh
cccc sessions node connect
cccc sessions node status
```

A network drop reconnects with the stored node identity and backs off to fifteen seconds. Submitted tools and uncertain native handoffs are not replayed. The node persists delivery fingerprints/outcomes, not message bodies; an unfinished attempt remains ambiguous after restart. Only the active table of pending/ambiguous attempts is capped at 8,192 records and fails closed when full; uncertain work is never evicted to admit more messages. Determinate outcomes are durably archived before releasing active slots, and completed receipts are retained indefinitely to prevent duplicate execution. Total receipt storage grows with delivery history and is not subject to that 8,192-record limit. Do not delete the active table or completed receipts to retry unknown work; reconcile delivery receipts first.

**Settings → This instance → Session access → Other computers** lists paired computers with their connection status and lets administrators search them by name. **Revoke access** asks for confirmation and closes that computer's CCCC access to all admitted Groups. The CLI equivalent is `cccc sessions node revoke --node-id <endpoint-id>`. Native processes keep running, and work already offered at the handoff boundary may continue. Pausing one member instead affects only that Group's access.

The hub allows up to **32 active device grants**. Disconnected devices still count. Revoking a device immediately frees its slot. The hub retains at most 32 revoked devices, ordered by their original grant time, and removes older records and their cached sources during pairing or revocation.

Revoking a device also clears pending relay tickets bound to it. An unused, unexpired administrator ticket without that binding can still establish a new grant for the device. Pairing again leaves its previous Group memberships revoked.

Only hub administrators can view the device directory, issue tickets and revoke devices. First-time connections and reauthorization require a ticket from the administrator.

## Disconnect the integration

```sh
cccc sessions disable --runtime codex
cccc sessions disable --runtime claude
cccc sessions disable --runtime pi
cccc sessions disable --runtime omp
cccc sessions disable --runtime opencode
```

Disabling first fences native access for that runtime in this `CCCC_HOME`, including callbacks still loaded in existing applications and previously unseen sources. Provider cleanup failure does not reopen that access. Re-enable explicitly and reload native configuration when you want to reconnect; a fresh lifecycle callback is required, and configuration enablement alone does not revive retained identities.

- **Codex:** removes CCCC's own hooks and restores ordinary CCCC MCP configuration.
- **Pi:** unregisters this installation's local package and removes its unmodified `cccc` MCP entry. Run `/reload` to unload them in an existing Pi process. Modified MCP entries are preserved.
- **OMP:** runs `omp plugin uninstall cccc-native-omp` when the extension belongs to this installation. Restart open OMP sessions to unload it.
- **Claude:** disables the local plugin and removes the unmodified native user MCP entry only when its executable, arguments and `CCCC_HOME` match this installation. It does not install an ordinary global MCP. Entries edited by the user or belonging to another installation remain unchanged, with a notice. An unreadable configuration or ambiguous configuration path is an explicit cleanup error, not proof that the entry is absent.

Claude cleanup reads the effective user configuration without starting MCP servers, then uses the official remove command and checks the resulting file. That CLI has no atomic compare-and-remove operation; avoid concurrent edits to the same user MCP entry during cleanup. Native processes and history are retained. Disabling does not erase Group ledgers or unsent messages.

OpenCode disable closes native authority before removing its unchanged generated plugin files. User modifications are preserved and reported for manual resolution. The plugin's temporary MCP transform is removed on native reload; any pre-existing user MCP configuration remains intact.


## Remove CCCC access for one local source

In the Web, manage this computer's sources under **Settings → This instance → Session access → This computer**. **Remove access** is a persistent choice for one source in the current `CCCC_HOME`. It does not delete native conversations, provider history or project files, close/restart the native application, disable the whole runtime, or synthesize `SessionEnd`. The source disappears from the ordinary directory; retained metadata remains available in the administrator's removed-source list. Other sources, including other sessions of the same runtime, are unaffected.

Removal first persists an access barrier and then pauses that source's existing Group members. Directory discovery, hook registration, receiver leases, native tool authority and new native submissions honor the barrier. A normal lifecycle hook cannot erase the user choice. If a Group cannot be read or saved, the operation returns `status: "partial"`, `access_blocked: true`, `pause_complete: false` and a safe error code: do not report this as fully completed. The barrier is not rolled back. Already offered native work may still complete; accepted and unknown deliveries keep their existing no-replay rules.

**Restore access** first confirms that all old Group members are paused, then lifts the source barrier. Old Actors, conversation history, original host identity and lifecycle revision remain intact; restore does not enable Group access or revive an ended lifecycle. Explicitly enable the old member or select the restored source for a new Group when ready. A partial restore stays blocked and can be retried after repairing the reported Group/storage failure. Repeated same-target actions are idempotent; a stale management revision targeting a different state returns `409 source_control_conflict` with the current control state.

The administrator-only API is additive:

- `GET /api/v1/local_sessions` keeps `sources`, adds `capabilities.source_control` / `source_diagnostics`, `removed_sources`, and `source_states[source_id]` with `control` and `diagnostic` projections. A control contains `supported`, `management_revision` (initial `"0"`, then an opaque management UUID), `access_blocked`, `pause_complete`, and an optional `reason_code`. Hook updates and heartbeats do not change that management revision.
- `POST /api/v1/local_sessions/control` accepts only `{source_id, action: "remove"|"restore", expected_revision}`. The result includes the current control state, `source_id`, `status: "active"|"removed"|"partial"`, optional `error_code`, and `failed_group_ids`. Read back the directory after a partial or interrupted operation; never infer restoration from an HTTP success alone.
- `POST /api/v1/local_sessions/recheck` accepts `{source_id}` and returns a safe `diagnostic`, `check_status: "checked"|"cached"|"busy"`, and `retry_after_ms`. Checks are read-only toward the native application, bounded to two seconds, limited to one concurrent probe and cached for fifteen seconds in a bounded 128-source cache. Ordinary directory polling never probes a provider.

Codex diagnostics distinguish `ready`, `shared_backend_missing`, `thread_not_loaded`, `receive_check_failed` and `unknown`. A successful queue lookup does not qualify a thread absent from the shared background server's loaded-thread list. Only an exact positive native error identifies a missing background server; generic failures remain unknown/check-failed. Queue elements are discarded during deserialization and raw provider errors are not returned or logged. Origin labels are shown only from already captured reliable origin evidence; unknown readiness never means that ChatGPT/embedded sessions are unsupported. A successful explicit check safely refreshes readiness only for the existing, still-matching source/host/revision; it never creates a source, starts a thread or grants Group permission. Positive not-loaded/backend-missing evidence clears stale readiness; inconclusive failures do not fabricate a lifecycle end.

Exhibit, Group-scoped tokens and model/native bindings cannot manage or recheck sources. IDs are existing opaque native source IDs in JSON bodies, not filesystem paths. Unknown sources fail explicitly. Individual remote-source management is currently unsupported (`source_control_unsupported`); it never substitutes whole-device revocation. Old data without a control marker remains active. An old runtime/API without these capabilities must show an upgrade requirement rather than infer support from the package version. The barrier requires a supporting running backend; do not downgrade to a backend that ignores source controls while relying on removal for access fencing.


### Source controls during an upgrade

If the directory response lacks `capabilities.source_control` or `capabilities.source_diagnostics`, the running API/daemon has not provided that capability. Update and run the matching backend build first; reloading the original application's MCP alone cannot add these API capabilities. Once the API supports them, the separate native MCP reload prerequisite below still applies.

Full source fencing requires a matching supporting daemon, Web runtime and native MCP process. Replacing the binary on disk, restarting only CCCC, or seeing the same package version does not update an MCP process already loaded in an original application. Reload/reconnect that application's CCCC MCP integration using its normal native controls after finishing any in-flight work; do not automatically restart the application or trust hooks. `capabilities.source_control_requires_mcp_reload: true` and the control result's `client_requirement: "matching_build_and_reloaded_mcp"` state this prerequisite; they do not attest that every old process has reloaded.

Current local tools obtain their scope from the daemon and revalidate native bindings in their own process; normal native requests also read the persisted Actor enabled state. Successful Group pausing therefore uses the existing permission boundary, while new builds additionally read the independent source barrier. An old MCP may still carry a core implementation that ignores that barrier, particularly for in-flight/local checks. A `partial` response with unsuccessful Group saves must **not** be presented as proof that every legacy client has lost access. Keep the source blocked, repair/retry the pending pauses, and complete the native MCP reload before relying on complete fencing. A capability flag is evidence about the running API implementation, never a version-number-based proof of a fully upgraded mixed process set. No source removal changes the original application's own tools or filesystem permissions.
