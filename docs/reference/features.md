# Features

Detailed feature documentation for CCCC.

## IM-Style Messaging

### Core Contracts

- Messages are first-class citizens: once sent, they're committed to the ledger
- Delivery intent is explicit: `mail`, `send`, or `request_reply`
- Inbox reads are consuming: `cccc_inbox_read` returns the next ordered batch
  and commits its read boundary
- Reply/quote are structured: `reply_to` + `quote_text`
- `to` takes agent IDs and selectors such as `@foreman`; without it the Group's default applies

### Sending Messages

```bash
# CLI
cccc send "Hello"                 # No --to: default recipient policy applies (default foreman)
cccc send "Hello" --to "@foreman"
cccc send "Background context" --to peer-a --mode mail
cccc send "Please answer" --to peer-a --mode request-reply
cccc send "Announcement" --to "@all" # Explicit broadcast
cccc tracked-send "Delegated work" --to assistant --title "Task title" --outcome "Done criterion"
cccc reply <event_id> "Reply text"

# MCP
cccc_message_send(text="Hello", to=["@foreman"], mode="send", insight="This direction may still be framed too narrowly.")
cccc_tracked_send(title="Task title", text="Delegated work", to=["assistant"], outcome="Done criterion", insight="The assignee should be free to reject the proposed approach.")
cccc_message_reply(event_id="evt_xxx", text="Reply", insight="The original framing may be hiding a better route.")
```

Agents may add `suggested_user_message` when sending to `user`; CCCC Web shows it as an editable next-message suggestion in the composer and never sends it automatically.

Each message has one audience domain: `user` alone, or one/more agents. Mixed
human/agent recipient lists are rejected. Mail is agent-only; use Send or Send +
Reply for the human user.

### Mail Inbox Reads

- Agents call `cccc_inbox_read()` to fetch and consume the next Mail batch
- Bootstrap and Web polling use Mail-only internal peek semantics and do not consume it
- Read is cumulative in Mail append order; direct Send traffic is not replayed
- The schema-versioned Mail cursor is stored in `state/read_cursors.json`
- Past direct traffic is available explicitly through `cccc_message_history`

### Delivery Mechanism

```
Message written to ledger
    ↓
message_mode=mail → Inbox only
message_mode=send → claim and hand off to the runtime now
message_mode=request_reply → Send plus a concrete reply obligation
    ↓
Daemon records runtime.delivery for each attempted handoff
    ↓
Agent consumes deferred Mail with cccc_inbox_read
```

Delivery format:
```
[cccc] user → peer-a [event_id=<full event id> sent=2026-10-28T01:45:03Z]: Please implement the login feature
[cccc] user → peer-a (reply:evt_abc) [event_id=<full event id> sent=2026-10-28T01:46:10Z]: OK, please continue
```

The full current `event_id` is the value passed to
`cccc_message_reply(event_id=...)`. The short `reply:` marker only correlates the
message with its parent; ordinary delivery omits non-actionable storage mode and
full parent metadata. `sent` is the message's original timestamp as recorded in
the ledger (UTC). A runtime may show queued input long after it was accepted, so
an old `sent` time marks an instruction that later messages may already have
superseded.

### Questions to the User

When an agent needs the user's decision, it sends a `request_reply` message to
`user` with a `question`: a prompt, two to four options with their
consequences, and optionally a recommendation with its reason. The user picks
an option or writes their own answer in place, under the message.

- A local agent can attach up to 10 files to a question with `question_files`
  in `cccc_message_send`. Open them in chat or **Waiting for you** in the Web.
- The daemon generates the message text from the question, so IM, the terminal
  and older clients still show the whole question, and an agent receives the
  answer as an ordinary reply such as `Selected B: <label>`.
- A question without options asks for a value only the user knows; the answer
  is delivered in the user's own words.
- Requests without a question can also be answered in place, with text.
- The CCCC Protocol lines of every Actor prompt and delivery, and the MCP
  tool descriptions, tell agents to ask this way whenever they need the
  user's decision or information, unless the user asked for another channel,
  and not to ask what they can responsibly decide themselves.
- The daemon accepts an answer only while the request is still open and only
  when its sender is provably the same Actor that asked. A requester that was
  removed, added again under the same ID, or cannot be confirmed is reported,
  and the answer is not sent to whichever Actor now has that ID.
- The open requests to the user are listed per Group and counted across Groups
  from the daemon's ledger, not from what a client happens to have loaded.
  Requests relayed from another Group or a Connect instance are listed and
  counted, and answered with an ordinary reply.
- A member can hand a step to the user: on a task with `waiting_on=user`,
  `user_instructions` lists, in order, the IDs of ordinary messages sent to the
  user in that Group that say what to do. Questions do not qualify, and a short
  ID is resolved among the messages the writer can read. Once the step is
  ready, with the task open and its dependencies done, it is listed under
  **Waiting for you** and counted with the Group's requests as needing the
  user. Without listed messages the task stays only on the task board, and
  the agent is told so when it sets the wait.
- **Mark this step done** ends that wait for the task revision shown and
  clears the IDs; the task itself stays open. CCCC records a notice for the
  assignee, or for the foreman when no member owns the task, and says when
  there is no one to notify. A paused or stopped Group records the notice
  without waking anyone. The IDs are also cleared when the wait ends in any
  other way or the task is finished or archived; reassigning the task keeps
  them. A copied Group starts without them.
- Recording an answer closes the request; whether the agent has received it is
  reported like any delivery. A paused or stopped Group records answers
  without delivering them, and answering neither resumes the Group nor
  re-enables a disabled Actor.
- In the Web UI, **Waiting for you** at the top of the Group list shows open
  requests by Group. Answer there or open the request in its conversation.
  The sidebar shows each Group's count, including stopped and archived Groups.
  A browser can hide the list entry and counts under Appearance →
  ‘Waiting for you’ indicators. The requests then read as ordinary messages,
  and only a request that asks a question, or an answer still being sent,
  keeps its answer form.
  In the terminal interface, a Group's page has a Waiting for you row. It lists
  requests only; steps handed to the user are in the Web. A count that
  may be out of date is marked as such, one that cannot be confirmed is shown
  as unknown rather than zero, and neither appears in read-only (exhibit)
  mode. When the running daemon does not support Waiting for you, as one
  still running from an earlier version may not, the Web says so and asks
  for CCCC to be restarted; the counts stay unknown.

### Pinned Messages

In the Web UI a message can be pinned from its menu, and the Group's **Pinned**
tab lists its pinned messages in full, in ledger order, with a way to each one
in the whole conversation.

- Pins belong to the Group, not to one browser or person: the daemon keeps them
  under `groups/<group_id>/state/message_pins/`, outside the ledger, and every Web
  user with access to the Group shares them. A page reads them again when the
  Group opens and when the page becomes visible.
- A read-only exhibit neither reads nor changes them, and agents do not receive
  them in messages or tools. They are not part of Copy Groups packages.
- A Group keeps up to 100 pins. A pin whose message can no longer be read is
  listed as such and can still be removed.

### System Notifications

A browser can subscribe to Web Push notifications in the Web UI's settings.
While CCCC's Web service runs, it then tries to notify that browser of each
message an agent sends to the user and of each request waiting for the user's
answer. A notification can appear with no CCCC page open, and opening one
tries to show its message. Whether and when a notification appears is up to
the push service, the browser and the device. Setup steps and what each
platform needs are in the [Web UI guide](../guide/web-ui.md#system-notifications).
While requests wait for the user in a Group, and the browser could show
notifications for the account but they are not on yet, the Group's messages
page offers them until the user turns them on or declines the offer. No offer
appears when the browser cannot use notifications, when they are blocked, when
the server cannot send them, or when their state cannot be confirmed. Declining
is remembered in that browser's site storage; without storage it lasts until
the page reloads.

- What is announced follows the Inbox rules: a `chat.message` that names
  `user` (or `@user`) explicitly, from someone other than the user, and not
  the source copy of a send to another Group. `@all` does not count.
- Each subscribed browser can receive all messages addressed to the user
  (the default) or only requests that need a reply, including question cards.
  Changing the level leaves the subscription in place and does not revisit
  messages the notifier already processed. A new subscription starts at the
  default level.
- Only what is written after a browser subscribed is announced to it, in the
  best-effort way described here. Subscribing records the newest event of each
  Group the signed-in token can see, and only later events are announced;
  requests already waiting are under Waiting for you.
- Notifications follow the Web service: nothing is announced while it is
  stopped, and what was written meanwhile is not announced when it starts.
- A message is sent once, best effort. A request is sent once too, unless a
  push service does not take it (busy, unreachable or too slow to answer):
  then it is offered again with backoff, while the Web service runs and the
  request is open, up to 10 per browser (older ones are dropped and logged).
  One that a push service took without confirming in time can arrive twice. A
  request already answered or withdrawn when it is read is not announced, and
  one closed, or whose Group was deleted, before its next try is not offered
  again; one closed just as it is sent can still be announced.
- Browsers are sent to in parallel, each one's notifications in order, and
  the next notifications wait until every browser's are sent. A push service
  that does not answer within 20 seconds, says it is busy, or fails is left
  out of that browser's notifications until its next try, a minute later and
  twice as long after each failure in a row, up to 30 minutes: messages
  meanwhile are not sent to it, and requests wait for that try. Each browser
  waits on its own push service only. One that answers slowly delays the next
  notifications for every browser.
- A push service can replace or expire a browser's subscription. That
  browser then gets no more notifications, and its settings no longer show
  them as enabled; enabling notifications again in that browser restores
  them.
- Disabling removes the browser's subscription even when the server cannot be
  told; the server forgets it once the push service refuses the next
  notification to it. Signing out of a browser in Web Access first asks the
  server, for up to 3 seconds, to stop notifying that browser for the account
  signing out. Only that account's subscription is removed: the browser keeps
  its own, and another account in the same browser profile keeps its
  notifications. If the server cannot be told, the account's notifications to
  that browser continue until its subscription is removed there.
- History is not announced. A Group first seen while the Web service runs is
  announced from after its import when that is among its newest 128 events;
  otherwise from its start if it has at most 64 events by then, and from its
  next event if it has more.
- A push service is asked to keep a chat notification for up to a day while the
  device cannot be reached. It can deliver it late or drop it, and the
  device's notification settings decide whether it is shown; it is not sent
  again. Messages stay in the chat, and open requests under Waiting for you.
- A subscription belongs to the access token the page was signed in with, or
  to the local administrator on this computer. Before every send, the token is
  checked again, along with the Groups it may see; a deleted token's
  subscriptions get nothing more and are removed when the next notification
  would go to them. Subscribing the same browser again keeps its place; under
  another token, it moves to that token and starts again.
- Each chat notification is a declarative push message (`"web_push": 8030`, W3C
  Push API) linking to its message. Safari 18.5 or later on macOS, and Home
  Screen web apps on iOS and iPadOS 18.4 or later, show it themselves and
  try to open that link when it is opened, loading CCCC at the message. A
  suspended Home Screen app can come forward without following it; the
  message is then in its Group's chat (a request also under Waiting for
  you). Where the link replaces an open CCCC page, as in a Home Screen web
  app, an unsent draft there can be lost.
- Other browsers hand the same message to CCCC's service worker. It sends the
  target to one open workbench and immediately asks the browser to bring it
  forward. It skips static assets and embedded frames. If the browser promptly
  reports no open workbench, CCCC asks it to open the message link. A browser
  that omits an open page, as older iOS versions can, may reuse or reload it.
  CCCC does not replace a reported workbench or try a second tab if the first
  one is slow. A waking page can accept the click for about a minute and
  ignores a click older than one it has already received. If Settings, the
  Group editor or an Add or Edit Agent dialog is open, it waits for the
  dialogs to close before following the latest click. The same one-minute
  limit applies. You can cancel the jump and continue editing. A connected
  workbench asks before a Group change from the host sidebar and reports
  open editors to the host so it can ask before leaving the instance.
  While loading a message or waiting in the background, the page can keep
  its link in the address for a reload if there is no previous message
  window or link to preserve. Finding the message in a background list
  does not finish the jump. A reload before the page takes the target can
  still lose the jump. The message remains in its Group's chat and an open
  request in **Waiting for you**.
- A chat notification carries the Group's title, the sender and up to 140
  characters of the question's prompt or the message text, which a locked
  screen may show. Payloads are encrypted for the browser (RFC 8291) and signed
  with a VAPID key (RFC 8292) that the Web service makes the first time a
  browser subscribes.
- The key and the subscriptions are kept in `CCCC_HOME/web_push.json`, created
  with owner-only permissions on Unix; on Windows it is as private as the
  permissions of `CCCC_HOME`. An endpoint is the capability to notify one
  browser, so the API reports it only as a SHA-256 hash and logs never show
  it. An owner keeps at most 16 subscriptions; binding a 17th removes the one
  bound longest ago.
- Only Google, Mozilla, Apple and Microsoft push service hosts are accepted
  (for Google, also the endpoint that Chrome Beta, Dev and Canary use),
  over HTTPS on port 443 with the certificate checked and redirects refused.
  Requests follow the system proxy settings; the address a host name resolves
  to is not checked.
- If two Web processes run for one `CCCC_HOME`, only one sends; the other
  takes over within a minute after it stops, and as after a restart, what was
  written in between is not announced. Exhibit (read-only) mode neither shows
  these settings nor sends.
- While `web_push.json` cannot be read nothing is sent, and the log says so;
  what is written meanwhile, or just after it can be read again, may not be
  announced. A Group whose ledger cannot be read when notifications first find
  it may miss notifications for what is written to it before it can be
  followed. A subscription whose stored page origin is invalid or not in
  canonical form is neither sent to nor shown as enabled, and the log says
  so; enabling notifications again in that browser repairs it.
- Web Push API
  - `GET /api/v1/push/config` returns the public key (`null` before one is
    made), `subscriptions` (the caller's endpoint hashes), and
    `subscription_levels` keyed by those hashes. Its `sender` field is
    `here`, `elsewhere` for another Web process, `starting`, or `unavailable`
    when nothing can send from this process.
  - `POST /api/v1/push/key` makes the public key on first use.
  - `PUT /api/v1/push/subscription` binds the browser's `PushSubscription`
    JSON plus `application_server_key` and an optional `level`. Repeating
    the same binding with no level keeps its saved level. A request when
    nothing can send returns `push_sender_unavailable`. `PUT` needs an
    `Origin` or `Referer` that matches the request's `Host` (or trusted proxy
    headers) or an origin in `CCCC_WEB_CORS_ORIGINS`. Notification links lead
    back to that origin.
  - `PATCH /api/v1/push/subscription` takes `{"endpoint": …, "level": …}` and
    returns `{"updated": true, "level": …}`. Levels are `all` and
    `requests_only`. A request without a matching active subscription for
    the caller returns 404 `push_subscription_not_found`.
  - `DELETE /api/v1/push/subscription` takes `{"endpoint": …}` and removes
    the caller's subscription.
  - `POST /api/v1/push/test` takes `{"endpoint": …, "locale": "en"}` (`en`,
    `zh` or `ja`). The origin rules for `PUT` apply. The endpoint must match
    an active subscription for this caller and page origin (404 otherwise).
    Only the sending Web process accepts tests. A 202 response confirms
    acceptance. CCCC waits five seconds to let you lock the device, then
    tries once if the same binding and credentials are still valid.
    Restarting the sender discards pending tests. A second test of the same
    endpoint within 30 seconds returns 429 with `Retry-After`.
    The test uses fixed text and opens `/ui/`. It sends no chat message
    and leaves notification preferences unchanged. CCCC asks the push
    service to keep it for up to 60 seconds. Delivery to the device is
    unconfirmed.

### Sound Alerts

An open Web UI page can play a short sound when a new message is addressed to
the user. It is set per browser in the notification settings, separately from
notifications, and is off by default. Which messages are addressed to the user
follows the same rule as notifications; the user chooses all of them or only
requests waiting for a reply. A request has its own sound. One page per browser
profile and address plays the sounds, so a message normally sounds once; when
that page closes, another open page that can already play sound takes over.
Sounds need HTTPS or a local address, and an open page the browser lets play
sound. Messages that arrive while no page is connected and able to play are not
sounded later, and earlier messages of an imported or copied Group do not
sound. Setup and limits are in the
[Web UI guide](../guide/web-ui.md#sound-alerts).

## IM Bridge

### Streaming Events

The `chat.stream` event type represents real-time streaming content from agents. The native IM worker progressively updates Telegram, Slack, Discord, and Feishu messages, DingTalk AI Cards, and WeCom native stream replies. Every stream frame carries an immutable sender-title snapshot when available, and all adapters render the same actor prefix used by the completed `chat.message`, so successful stream deduplication never removes the reply's author identity. Weixin currently uses completed-message delivery because its SDK has no stable editable-message contract. Stream events are **not** delivered to actor inboxes.

Progressive rendering is never the durability boundary. Every platform falls back to the completed `chat.message`; replies beyond a provider's single-message limit are split on Unicode-safe boundaries and delivered losslessly. A failed or truncated preview cannot suppress the final fallback.

| Event | Direction | Description |
|-------|-----------|-------------|
| `chat.stream` | Outbound (to IM) | Streaming content chunk for progressive display |

### Design Principles

- **1 Group = 1 Bot**: Simple, isolated, easy to understand
- **Explicit authorization**: Standard bot chats use `/subscribe`; the account confirming a Weixin QR login is authorized automatically
- **Ports are thin**: Only do message forwarding; daemon is the only state source

### Supported Platforms

| Platform | Status | Token Config |
|----------|--------|--------------|
| Telegram | ✅ Complete | `token_env` |
| Slack | ✅ Complete | `bot_token_env` + `app_token_env` |
| Discord | ✅ Complete | `token_env` |
| Mattermost | ✅ Complete | `mattermost_url` + `bot_token_env` |
| Feishu/Lark | ✅ Complete | `feishu_app_id_env` + `feishu_app_secret_env` |
| DingTalk | ✅ Complete | `dingtalk_app_key_env` + `dingtalk_app_secret_env` (+ optional `dingtalk_robot_code_env`) |
| WeCom | ✅ Complete | Web-configured Bot ID / Secret flow |
| Weixin / WeChat | ✅ Complete | Web-configured account/login flow (direct chats only) |

### Configuration

```yaml
# group.yaml
im:
  platform: telegram
  token_env: TELEGRAM_BOT_TOKEN

# Slack requires dual tokens
im:
  platform: slack
  bot_token_env: SLACK_BOT_TOKEN    # xoxb-... Web API
  app_token_env: SLACK_APP_TOKEN    # xapp-... Socket Mode
```

### IM Commands

| Command | Description |
|---------|-------------|
| `/send <message>` | Send using group default (default: foreman) |
| `/send @<agent> <message>` | Send to a specific agent |
| `/send @all <message>` | Broadcast to all agents |
| `/send @peers <message>` | Send to non-foreman agents |
| `/subscribe` | Request chat authorization (not required for the Weixin QR-login account) |
| `/unsubscribe` | Unsubscribe |
| `/verbose [on\|off]` | Enable verbose delivery, or disable it with `off` |
| `/status` | Show group status |
| `/pause` / `/resume` | Pause/resume delivery for the current chat or thread |
| `/help` | Show help |

Notes:
- Confirming a Weixin QR login immediately authorizes the scanning account. The bridge repairs that authorization when restoring stored credentials, so no binding key, manual approval, or `/subscribe` step is required.
- In direct chats, and on group-capable platforms where the bot is @mentioned, plain text is treated as implicit send to the default recipient policy (default: foreman). Weixin currently supports direct bot chats only.
- A recognized CCCC slash command counts as an explicit bot address and may be used without @mention in group chats; ordinary group text and files still require @mention. The native worker applies the same rule across providers, including Feishu.
- Reserve `/send @all <message>` for true broadcasts, announcements, or urgent shared constraints.
- In channels (Slack/Discord), @mention the bot for plain text; a recognized CCCC slash command can address it directly.
- You can configure the default recipient behavior in Web UI: Settings → Messaging → Default Recipient.

### CLI Commands

```bash
cccc im set telegram --token-env TELEGRAM_BOT_TOKEN
cccc im start
cccc im stop
cccc im status
cccc im logs -f
```

## Agent Guidance

### Information Hierarchy

```
System Prompt (thin layer)
├── Who you are: Actor ID, role, your instructions for this agent
├── Where you are: Working Group, Scope
└── What you can do: MCP tool list + key reminders (see cccc_help)

MCP Tools (protocol + execution interface)
├── cccc_help: On-demand CCCC protocol reference
├── cccc_capability_use: Invoke hidden tools without mounting every pack
├── cccc_inbox_read: Consume the next Mail batch
├── cccc_message_history: Inspect actor-visible chat history without consuming Mail
└── cccc_message_send / cccc_message_reply: Send/reply

Ledger (complete memory)
└── All historical messages and events
```

### Core Principles

- **Do**: One compact protocol reference (`cccc_help`)
- **Do**: Kernel enforcement (RBAC by daemon)
- **Do**: Minimal startup handshake (Bootstrap)
- **Do**: Keep heuristic automation opt-in for new groups
- **Don't**: Write three versions of the same copy

### Minimal Protocol Loop (example)

```
1. Cold start or resume → Call cccc_bootstrap
2. Need deferred messages → Call cccc_inbox_read
3. Do the work with the agent runtime's normal tools and judgment
4. Reply visibly with cccc_message_reply
5. The returned Inbox batch is already marked read
```

## Previous Group memory files

Existing Group memory files remain under
`CCCC_HOME/groups/<group_id>/state/memory/` and are included when copying a Group.
CCCC no longer provides a dedicated tool to search or update those files.

## Automation

Automation uses scheduled reminders and operational actions, with snippets as reusable message
templates. In a Group without a saved rules list, the built-in stand-up example is disabled and
configured to remind the foreman at two-hour intervals to check collaboration and follow up on
adopted improvements. Enabling it may wake an agent and use model credits.

An enabled reminder is sent when it is due, whether or not its recipients have anything waiting.
To reach an agent only while Mail or a reply request is waiting, rely on the built-in delivery
notices below; they reach running agents only.

A rule that references the built-in stand-up snippet uses its current text unless a custom
override is present; the override takes precedence.

### Rule Triggers

| Trigger type | Web label | Protocol | Typical use |
|--------------|-----------|----------|-------------|
| Interval | Every N minutes | `every_seconds` | Standup/checkpoint reminders |
| Recurring schedule | Daily / Weekly / Monthly | `cron` | Fixed-time recurring reminders |
| One-time schedule | Countdown / Exact time | `at` | One-off reminders and operations |

Notes:
- Web UI intentionally hides raw cron expression editing by default. A saved expression the
  daily, weekly and monthly patterns cannot express is shown as written and kept until another
  pattern is chosen.
- A recurring rule runs in its saved `timezone`, or UTC without one. Web shows that zone when it
  differs from the browser's, and editing the rule keeps it.
- Operational actions are intentionally constrained to one-time trigger.

### Rule Actions

| Action | Who configures | Trigger support | Description |
|--------|----------------|-----------------|-------------|
| `notify` | Web + MCP | interval / recurring / one-time | Send system notification to selected recipients |
| `group_state` | Web (foreman/admin) | one-time only | Set group state (`active` / `idle` / `paused` / `stopped`) |
| `actor_control` | Web (foreman/admin) | one-time only | Start/stop/restart selected actor runtimes |

### One-Time Completion Semantics

- A one-time rule is marked completed and disabled after it fires, so it does
  not fire again.
- A one-time rule whose time passed while the Group was paused or stopped is not
  run late. It may also show as completed although no notification was sent.
- UI supports clearing completed items for cleanup.

### Scheduling and Lifecycle Semantics

- A new interval rule starts its clock on the first scheduler tick; it does not
  fire immediately.
- Paused and stopped groups run no automation. Idle groups continue user rules
  but suppress the built-in standup reminder.
- Resume does not replay missed interval, cron, or one-time work. Future
  one-time rules remain scheduled.
- Notifications are durable ledger events for enabled matching recipients, so
  the recipient runtime does not need to be running when the rule fires.
- A rule's status reports its last run only once a notification of the rule has
  reached the ledger, and whether it was scheduled or started with Run now.
  State saved before this version has no such record. When a rule will not fire
  now, its status gives the reason (a paused or stopped Group, or the built-in
  stand-up in an idle Group) instead of a next time.

### Run Now

Run now sends a saved `notify` rule's notification once, outside its schedule,
through the same delivery as a scheduled run. It works on a rule that is off or
completed, does not count toward `max_runs`, and changes neither the schedule nor
the rule. An idle Group allows it, even for the built-in stand-up; a paused or
stopped Group refuses it. Operational actions cannot be run this way. A request
whose outcome is unknown is not retried: the notification may already have gone
out, possibly to only some recipients.

### Built-in Delivery Notices

| Behavior | Config | Default | Description |
|----------|--------|---------|-------------|
| Mail notice | `delivery.mail_notice_after_seconds` | 1800s | One content-free Inbox reminder for a concrete pending Mail batch; no escalation, and no repeat unless the repeat interval below is set |
| Early Mail notice for idle agents | `delivery.mail_notice_idle_after_seconds` | 60s | New Mail to an idle managed agent that reports its working state is announced on arrival; Mail that arrived while it was busy is announced once it is idle and has waited this long, at the latest by the Mail notice delay. `0` turns early notices off |
| Repeated Mail notice | `delivery.mail_notice_repeat_seconds` | 0 (off) | While Mail is still waiting and the previous notice was accepted or its delivery is uncertain, a new notice covering all waiting Mail can follow this many seconds after that notice was issued |
| Reply notice | `delivery.reply_notice_after_seconds` | 900s | One content-free reminder after an accepted `request_reply` remains unanswered |

Mail and reply notices are bounded delivery semantics, not periodic automation:
paused/stopped actors are not woken, notices never include message bodies, and
no universal runtime-idle detector is assumed.

Runtime handoff and Inbox read are separate facts. A successful
`runtime.delivery` never advances the Inbox cursor.

## Runtime-Only Actor Secrets

CCCC supports per-actor private environment variables for runtime customization (different model/API stacks per actor).

- Stored in runtime state under `CCCC_HOME/state/secrets/actors/`
- Not written into the group ledger
- Not included in Copy Groups packages
- Visible as key metadata only (values are never returned by read APIs)

CLI surface:

```bash
cccc actor secrets <actor_id> --set KEY=VALUE
cccc actor secrets <actor_id> --unset KEY
cccc actor secrets <actor_id> --keys
```

## Copy Groups

Administrators can use Copy Groups export/import in the private Web app for durable group copy, migration, and backup.

- Export creates a zip package with durable CCCC group state: ledger history, actors, context, blobs, memory, assistants, automation, and settings.
- Workspace repository/project files are not included. Users provide or remap the workspace root during import.
- System credentials, browser profiles, provider auth, live runtime state, locks, rebuildable caches and pins are excluded. Copy packages still contain user content such as ledger history, memory, and attachments, so they should be handled as sensitive data.
- Imported groups start idle with actors stopped. If the packaged group id already exists, import creates a new copy and does not steal the existing workspace default mapping. An id still registered, as while a Group is being deleted, counts as existing.
- When the copy gets a new Group id or active scope, the source Group's events in its history take the copied Group's id, and its active scope where they carried the source's active scope; event ids stay the same. The current ledger and history compacted into ledger segments follow the same rule. In each decoded history line, only those two values change; the other bytes are kept. Compressed segments are recompressed when their history needs rewriting. Events of other Groups and records whose Group id cannot be read stay as they were, and damaged records stay unreadable, so Waiting for you can fail on them in the copy just as in the source. History whose identity does not change is copied byte for byte. The decompressed size of each compressed segment's first gzip member, the part the ledger reads, counts toward the import's 2 GiB limit. An import fails before the new Group is published when the first gzip member of a compressed segment cannot be decompressed or exceeds that limit, or when history it must rewrite has a line over 64 MiB or data after the first gzip member of a compressed segment. Ledger snapshot metadata keeps describing the source history, and Groups imported earlier are not changed.
- Before publishing a new Group, import rejects file entries whose expanded size differs from their declared size, paths with `.` components or repeated separators, and files that would overwrite another staged file. On Windows, names ending in a period or space, or containing characters that Windows does not allow in file names, are also rejected. A package can therefore contain a filename that is valid on its source system but cannot be imported on Windows.
- An import is assembled out of sight and appears complete, with its history and import marker, before anything can be written to it; nothing sent to the new Group is lost to the import. An interrupted import may leave a hidden `.importing-*` directory in `CCCC_HOME/groups`, which can be removed once no import is running. An import that fails after claiming its Group id but before publishing it keeps that id's directory, and its error names it. The import did not publish it, but a process still writing to an earlier Group with that id may have written into it, so check it before deleting it. That id then counts as taken, and importing again makes a new copy. If a complete import cannot be registered, the error names where its data is kept; that Group is whole and may already hold new messages, so do not delete it blindly.
- Copy Groups replaces the former group-template Web path; durable group features should be carried by Copy Groups unless explicitly blacklisted as unsafe or runtime-only.

### MCP Management Surface

```text
cccc_automation(action=state)
cccc_automation(action=manage, actions=[create_rule|update_rule|set_rule_enabled|delete_rule|replace_all_rules, ...])
cccc_automation(action=run_now, rule_id=..., expected_version=...)
```

`cccc_automation` is how agents manage reminders. A `manage` request saves all of its actions or none of them:
- A peer can manage its own reminders, which reach only itself. A rule it creates without `scope`, `owner_actor_id` or `to` is such a reminder.
- The foreman can manage every notify reminder, including peers' reminders, and can replace the whole list.
- Scheduled operations (`group_state`, `actor_control`) stay with the user in the Web UI. An agent's request that would change, disable, remove or reorder one is refused.
- `run_now` follows the same ownership: a peer can run its own reminders and the foreman any notify reminder.

## Web UI

### Views and Layout

- **Messages** and **Terminals** views in the Group header (Terminals shows up to four agents per page with direct keyboard input and explicit single-writer control)
- **All**, **Pinned**, **Attachments**, and **User-related** message tabs
- **Chet** global assistant dock below the Group list (with optional Voice and experimental Unattended mode)
- **CCCC host** readings at the bottom of the sidebar for private Web administrators: available memory, CPU use and available space on the CCCC data directory's file system, with details one click away and rows chosen under **More appearance settings**
- Mobile responsive layout with touch-friendly menus

### Main Features

- Group management (create/edit/delete, Copy Groups export/import, CCCC Connect)
- Agent management (add/start/stop/restart/edit/delete, plus **Native session** members from local or paired computers)
- Message sending (`@` agent mentions, `#` Group mentions, configurable send key, reply/quote, forward, pin, audio chip playback)
- Embedded terminals (xterm.js with single-writer control and owner-reported PTY sizing for read-only views)
- **Project Context** (**Tasks** + repository **Backlog**, **AGENTS.md**, **Agent State**, **Skills**)
- **Files** browser/editor and **Presentation** (four pinned slots)
- **Settings** (This group: Guidance, Automation, Delivery, Messaging, IM Bridge; This instance: Account, Web Access, Session access, Notifications, Voice)

### Theme System

- Light / Dark / Auto (follows the system setting)
- Colors per theme: Default, Light gray or Blue gray in light; Default, Dark gray or Blue gray in dark
- Body font (Sans, Mono, Pixel), message area width, motion, and text size controls
- Terminal colors adapt automatically

### Remote Access

Before either option, [set up administrator access](../guide/web-ui.md#remote-access).

Recommended options:

- **Cloudflare Tunnel + Cloudflare Access (Recommended)**
  - Best experience: access directly from mobile browser
  - Strongly recommend Access for login protection
  - Quick (temporary URL): `cloudflared tunnel --url http://127.0.0.1:8848`
  - Stable (custom domain): Use `cloudflared tunnel create/route/run`

- **Tailscale (VPN)**
  - Clear security boundary (Tailnet ACL)
  - Recommend binding to tailnet IP only: `cccc --host "$(tailscale ip -4)"`

## Multi-Runtime Support

### Supported Runtimes

| Runtime | Entrypoint / Surface | Description |
|---------|----------------------|-------------|
| amp | `amp` | Amp |
| auggie | `auggie` | Auggie (Augment CLI) |
| claude | `claude` | Claude Code |
| cline | `cline` | Cline CLI native TUI |
| codex | `codex` | Codex CLI |
| copilot | `copilot` | GitHub Copilot CLI |
| deepseek | `dsh` | DeepSeek Harness (developer preview) |
| devin | `devin` | Devin CLI |
| kiro | `kiro-cli` | Kiro CLI |
| kilo | `kilo` | Kilo Code CLI |
| antigravity | `agy` | Antigravity CLI |
| droid | `droid` | Droid |
| grok | `grok` | Grok Build |
| hermes | `hermes` | Hermes Agent |
| kimi | `kimi` | Kimi Code |
| opencode | `opencode` | OpenCode |
| pi | `pi` | Pi (structured RPC session, no terminal) |
| grok_web_model | Grok Bot conversation | Shared Grok login and connector, per-Actor Bot URL and per-call routing credential; no pairing handshake |
| web_model | ChatGPT Web conversation | ChatGPT Web conversation in Instant mode with CCCC MCP access; text-only delivery that does not select the model or guarantee connector availability |
| chatgpt_dots | ChatGPT Dots | One Dot bound to one Actor/Group; asynchronous MCP Events delivery and task-scoped remote MCP, using the shared ChatGPT connector |
| custom | Any command | Any command |

These entries show stable runtime entrypoints or surfaces, not every runtime-specific launch flag. CCCC applies launch defaults automatically and actor/profile commands can be reviewed or customized in settings.

CCCC first-class runtime support is the named runtimes above. `custom` remains the manual fallback for any other command.

### Setup Commands

```bash
cccc setup                    # List how each runtime gets CCCC's MCP; writes nothing
cccc setup --runtime claude   # Report CCCC-owned per-session MCP
cccc setup --runtime cline
cccc setup --runtime codex    # Register `cccc` for Codex sessions you start yourself
cccc setup --runtime copilot  # Register `cccc` for Copilot sessions you start yourself
cccc setup --runtime deepseek     # Install or repair the pinned DeepSeek Harness
cccc setup --runtime devin
cccc setup --runtime droid
cccc setup --runtime amp
cccc setup --runtime auggie
cccc setup --runtime grok
cccc setup --runtime hermes       # Report session-owned MCP
cccc setup --runtime kimi
cccc setup --runtime kiro
cccc setup --runtime opencode
cccc setup --runtime pi           # Report CCCC-owned RPC session MCP
cccc setup --runtime kilo         # Report CCCC-owned per-session MCP
cccc setup --runtime antigravity
cccc setup --runtime antigravity --runtime-mode acp
cccc setup --runtime custom
```

Antigravity ACP setup checks for the installed `agy` program on the CCCC host. If agy requires
sign-in, run `cccc setup --runtime antigravity --runtime-mode acp --login` on that host.

Without `--runtime`, `cccc setup` writes nothing and prints how CCCC-managed members get the `cccc` MCP server (`per_launch`, `user_config_entry`, or `manual`) alongside what `--runtime <name>` would write. Claude Code, Codex, Copilot, OpenCode, Kilo, Pi, Hermes, and DeepSeek members receive CCCC's MCP server per launch; `--runtime codex` and `--runtime copilot` only register a user entry for sessions you start yourself.

`web_model` does not use `cccc setup`; create a `ChatGPT Web Model` Actor from the CCCC Web group, then use Web Settings to sign in to ChatGPT, copy its remote MCP URL, and bind one specific ChatGPT conversation for that Actor. For Grok, select `Grok Bot Web Model`, configure the shared Grok connector and save each Actor’s Bot URL; see [Grok Bot setup](/guide/grok-web-model-runtime).

### Environment and Runtime Checks

```bash
cccc doctor        # Environment check + runtime detection
cccc runtime list  # List available runtimes (JSON)
cccc host-status   # Memory, CPU and disk as this process sees them, no daemon needed
```
