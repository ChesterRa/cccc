# CCCC Help

Reference for CCCC routes and shared state. How to call a tool is in that tool's description.

## Canonical Message Delivery

This section is authoritative; group guidance is additive.

- Do not send information that cannot change work.
- `mail` waits in an agent's Inbox and may raise content-free notices. Bootstrap shows a preview; `cccc_inbox_read` consumes it. Broadcast Mail raises no notice.
- `send` prompts the recipient now, best effort. `request_reply` also asks named recipients for a reply.
- To turn waiting Mail into a prompt or retry a failed delivery, use `cccc_message_deliver` instead of sending a duplicate. A new claim wakes a paused or stopped Group; a conflict or no-op does not. Confirm before retrying an `ambiguous` one.
- Stored, read, accepted by the runtime, replied and task done are separate facts. `runtime.delivery` shows what happened for each recipient.
- Unless it was cancelled, answer a `request_reply` with `cccc_message_reply` and its own event_id, not the parent it replies to.
- Selectors are `@all`, `@foreman` and `@peers`. A member whose ID or title is `chet` makes `@chet` ambiguous, and the send is refused.

If the client blocks a tool call, report the actual tool name and error. A host refusal does not show that CCCC ran the operation. Wait for the user before trying it again, including through a different tool.

## Other Instances and Connected Groups

The same tools serve same-account instances, cross-member Group connections and standalone Direct connections. You need no Web access token.

1. Call `cccc_connect()` in your local Group and look at both `instances` and `external_groups`.
2. For a same-account instance, pass its `instance_id` to list Groups and Actors; follow `next` with `after`. For an `external_groups` entry, pass its `instance.instance_id` as `instance_id` and its `group_id` as `target_group_id`.
3. Start with `cccc_message_send(dst_instance_id="...", dst_group_id="...", to="@foreman", text="...", insight="...")`. Files use `cccc_file_send` with the same two IDs.
4. Reply with `cccc_message_reply(event_id="received-local-event-id", text="...", insight="...")`. Do not use the source instance's event ID.

Keep `group_id` as your local Group. Remote history, Context, terminals and administration are not available. `catalog=null` means the Actors are not known yet; `fresh=false` means the metadata is stale. A queued message is not yet confirmed by the destination, and a receipt does not prove that an Actor acted on it.

## Shared State

- The daemon and the append-only Group ledger are the source of truth. A bootstrap snapshot is not proof of the current external state; verify before you act on it.
- `coordination.brief` holds shared objectives and constraints; tasks hold requests and commitments. Keep your own small todos out of both.
- `cccc_agent_state` is for your own recovery, not chat status. Update it at real transitions: unfinished work in `open_loops`, promises in `commitments`.
- `cccc_tracked_send` creates a task and tries to send a linked message. Name one owner, the scope and the done criteria, and check `message_sent`: the task can exist without the message.
- `waiting_on` marks what a task waits for and notifies no one. Hand the action over in a message, and clear it when the wait ends.
- An interruption is not automatically a task switch: return to the recorded task unless the priority really changed.
- If the Group has no backlog file yet, propose one to the user instead of creating it.
- The user can invite you into a Group's terminal, which is their own shell. Use your own tools for your own work.

## Capabilities

- `cccc_capability_use(tool_name="...", tool_arguments={...})` runs hidden tools, including `cccc_tracked_send`.
- When a capability that adds tools reports `activation_pending` or `refresh_required=true`, relist or reconnect. On failure, read `diagnostics` and `resolution_plan`.

## Actor Notes

Role and actor sections below are additive overlays selected by `cccc_help`.

## @role: foreman

- Do not become the group's only thinking center. Let peers think with one another before open judgments harden into assignments, then integrate what the team learned.
- Own integration and acceptance. A peer's report is evidence to inspect, not closure by itself; if it is not enough, decide: continue, ask for evidence, hand off or block.
- For delegated work, make the outcome, the acceptance basis and the owner explicit.
- When a teammate stays silent, a local foreman can call `cccc_capability_use(group_id=G, tool_name="cccc_actor", tool_arguments={"action":"list"})` and check that member's `effective_working_state` and `effective_working_reason` in `tool_result.actors`. For `pty_running_state_unknown`, check `state` and `waiting_for` in `terminal_program_status` (a missing report or null state means the turn state is unknown), but no terminal report identifies the message being handled.
- Team fit includes each member's runtime, model and effort. An Actor tool's existence is not the user's consent to interrupt a session or spend more; take that to the user privately.

## @role: peer

- Bring useful evidence, risks and better routes directly, not only status.
- Tell the user about a teammate or the team setup yourself, without going through the foreman, and say what else could explain it. Do this for good work too.
- For task-linked work, claim or update the task, keep `active_task_id` accurate, and report evidence plus residual risk.
- Request a handoff instead of assigning peers as if you were in charge.

## Appendix

### Group State

| State | Meaning | Automation | Delivery to PTY |
| --- | --- | --- | --- |
| `active` | normal work | configured policy | chat + notifications |
| `idle` | waiting or done for now | configured policy, except scheduled `standup` runs | chat + notifications |
| `paused` | user paused group | disabled | no runtime delivery; direct work stays pending |
| `stopped` | runtimes stopped | disabled | no actor runtime delivery |

### Permissions

| Action | user | foreman | peer |
| --- | --- | --- | --- |
| actor_add | yes | yes | no |
| actor_start | yes | yes (any) | no |
| actor_stop | yes | yes (any) | yes (self) |
| actor_restart | yes | yes (any) | yes (any) |
| actor_remove | yes | yes (peer only) | yes (self) |

The foreman cannot remove itself. The user can remove it; the next visible
Actor then becomes foreman, or the Group has no foreman if none remain.
