# IM Bridge Overview

Bridge your CCCC working group to popular IM platforms for mobile access.

## What is IM Bridge?

The IM Bridge allows you to:

- Send messages to agents from your phone
- Receive updates and notifications
- Control the group with slash commands
- Share files and attachments

## Supported Platforms

| Platform | Status | Progressive output | Long final replies |
|----------|--------|--------------------|--------------------|
| [Telegram](./telegram) | ✅ | Edited message | Lossless 4,096-character chunks |
| [Slack](./slack) | ✅ | `chat.update` | Lossless 4,000-character chunks |
| [Discord](./discord) | ✅ | Edited message | Lossless 2,000-character chunks |
| [Mattermost](./mattermost) | ✅ | Edited message | Lossless 16,383-character chunks (default) |
| [Feishu/Lark](./feishu) | ✅ | Edited message (with `im:message:update`) | Lossless 30,720-character chunks |
| [DingTalk](./dingtalk) | ✅ | AI Card Streaming | Lossless 4,096-character / 64-line chunks |
| [WeCom](./wecom) | ✅ | Native stream reply | Lossless chunks of up to 5,120 characters |
| Weixin / WeChat | ✅ | Final messages only | Lossless 4,000-character chunks |

## Design Principles

- **1 Group = 1 Bot**: Each working group connects to one bot instance for simplicity and isolation
- **Explicit authorization**: Standard bot chats use `/subscribe`; the account that confirms a Weixin QR login is authorized immediately
- **Thin ports**: IM bridges forward messages and commands; the daemon remains the single source of truth

## Common Commands

Once authorized, these commands work across platforms:

| Command | Description |
|---------|-------------|
| `/send <message>` | Send to the foreman, even if the group defaults to broadcast |
| `/send @<actor> <message>` | Send to specific agent |
| `/send @all <message>` | Send to all agents |
| `/send @peers <message>` | Send to non-foreman agents |
| `/subscribe` | Request authorization and receive a one-time binding key (not required for the Weixin QR-login account) |
| `/unsubscribe` | Stop receiving messages |
| `/status` | Show group status |
| `/pause` | Pause delivery for this chat or thread |
| `/resume` | Resume delivery for this chat or thread |
| `/verbose [on\|off]` | Enable verbose delivery, or disable it with `off` |
| `/relay all\|mentions\|to_user_only` | Choose which messages the bridge forwards to this chat |
| `/help` | Show help |

`to_user_only` forwards messages addressed to you or to `@all`.
`mentions` also forwards messages with no listed recipient.
`all` includes conversations between agents.

`/verbose on` selects `all`. `/verbose off` returns `all` to `mentions` and
preserves the quieter `to_user_only` selection. Each chat's forwarding choice in
**Settings → IM Bridge**, **All messages** or **User only**, controls the same
setting. Each chat or thread keeps its own delivery preference.
The sending group's own copy of a message its agents send to another group is
not addressed to you: `all` relays it, while `mentions` and `to_user_only` keep
it in the Web.

**Settings commands in chats.** **Settings → IM Bridge → Allow bridge settings
commands in chats** is on by default, so anyone in an authorized chat can use
`/verbose`, `/relay`, `/pause`, `/resume` and `/unsubscribe`. Turn it off for a
bridge that serves a public channel: every chat of that bridge, including chats
authorized later, then refuses those commands and points to CCCC. There, each
authorized chat has its forwarding choice, **Pause** or **Resume**, and, where
available, **Revoke**; resuming keeps the forwarding choice. Pairing still needs
your approval, messages and `/status` work as before, and `/help` lists only the
commands the chat can use.

::: tip Implicit Send
On platforms that support group chats, @mentioning the bot, or sending a direct message with plain text, is automatically treated as `/send` to the **foreman**. You only need the explicit `/send` command when targeting specific agents.

A recognized CCCC slash command is itself an explicit bot address and may be sent without an @mention on group providers that deliver it. Ordinary group text and attachments still require an explicit @mention. The native worker applies this rule consistently, including for Feishu, to avoid a provider-specific command policy.
:::

When CCCC forwards your reply from Telegram, Discord or WeCom, it can store up to 100 characters of
the quoted text with your message. This can include someone else's words even if they never sent them
to CCCC. The agents receiving your reply see a short preview and can read the stored quote in the
message history. On Weixin, the quote may already be part of the message body. On Feishu/Lark, Slack,
Mattermost and DingTalk, paste the passage you mean.

The legacy `/context`, `/launch`, and `/quit` commands are retired; use Web or
the CCCC CLI for lifecycle control. The low-level
`skip_pending_on_start=false` backlog-replay policy is also outside the product
contract. A legacy value is normalized away and the native worker starts at the
current ledger boundary, so an old setting cannot prevent IM startup after
upgrading.

Weixin currently supports direct bot chats only. Confirming the QR login immediately authorizes the scanning account; it can send plain text as soon as the bridge is running, with no `/subscribe`, binding key, or manual approval step. Worker startup and login-status recovery repair this authorization automatically. The Rust SDK callback does not expose a stable group-chat ID, so Weixin group messages are intentionally outside the supported bridge contract.

Opening settings or reading a saved Weixin login does not start the bridge. Starting or regenerating a QR login in the current settings session starts the bridge once after login succeeds. Stopping, logging out, removing the configuration, switching Group or platform, or closing settings cancels that pending startup. If startup fails, the login is retained and **Start Bridge** retries the connection.

If Weixin asks for a pairing code after the QR scan, enter the code shown on the phone in **Settings → IM Bridge**. The page keeps polling through the scanned and verification states, including regional endpoint redirects, until login succeeds or the QR session ends.

On platforms using explicit chat authorization, plain text is not forwarded before approval. Direct chats reply with the readable target group name and ask you to subscribe. Use `/subscribe`, or mention the bot by username before the command in Mattermost. Approve the request in **Settings → IM Bridge → Pending Requests**. Telegram groups with Group Privacy disabled stay silent for unrelated, unauthorized messages and only return this feedback for commands or an explicit @mention, preventing ambient group traffic from triggering bot replies. After approval, direct chats accept plain text without `/send`; use `/send` only when selecting an explicit recipient. The target name is included deliberately so a stale bot process or reused credential cannot look like a successful subscription to the intended group. Internal group IDs remain limited to the CLI binding command where they are operationally required.

Telegram topics, Slack threads, Feishu reply threads, and Discord thread channels retain their native target when a subscription is approved. `system.notify` is fail-closed: it never leaves the group unless its producer explicitly sets `im_visibility: "public"`, and actor-targeted notifications remain internal regardless of that flag.

For a structured question, the bridge shows the question right after the sender,
then the background, any choices and any recommendation. The message ends with
"Answer in CCCC Web under Waiting for you." Use **Waiting for you** in the Web UI
to answer it. Replies the bridge accepts from the chat reach the Group as ordinary messages.

Progressive output is an optimization, not the durability boundary. If a
provider cannot start or finalize an editable message, CCCC sends the completed
response normally. If the completed response exceeds the provider's
single-message limit, the final fallback is split on Unicode-safe boundaries
and every chunk is delivered; a truncated progressive preview never suppresses
that fallback. Intermediate snapshots are batched to stay within provider edit
limits while the final frame is always sent.

::: warning One active worker per bot credential
Do not leave a 0.4.35 worker running during an upgrade, or assign the same bot
credential to multiple CCCC groups. Providers may distribute callbacks between
those workers, so a command can be answered by one group while the next
plain-text message reaches another. If the reply names the wrong group, stop the
stale worker or correct the credential assignment before approving access.
:::

Reserve `/send @all <message>` for true broadcasts, announcements, or urgent shared constraints. Use plain text, `/send @foreman <message>`, or a specific agent target for routine coordination.

## When an attachment is missing

On Telegram, Discord, Slack, Feishu, DingTalk, WeCom and Weixin, CCCC forwards
your text and the files it receives. Agents see a line such as
`[attachment 2 of 3 not received]` for each missing file. If only failed files
remain, the agents receive nothing. The bot tries to send one notice in the
original chat or thread per incoming message. An album may span several messages.

In a direct chat, resend the missing file on its own to reach the foreman.
In a group, mention the bot again when you resend. If you used `/send @name`,
repeat it with the same recipient and a short note.

The limit is 10 MiB per file except on WeCom, where the download limit is 50 MiB. Check the
bot's file permissions in the platform guide, such as [Slack's `files:read`](./slack.md).

CCCC does not download files hosted outside Slack. If your text already includes
the same URL, CCCC passes it on as a link without a missing-file notice or marker.
Otherwise, upload the file directly to Slack to send its contents.

[Mattermost](./mattermost.md) holds back the entire post if a file fails.
Resend the text and files together. Its limit is 10 MiB per file or the
Group's `files.max_mb` setting, whichever is lower.

## When a message is not sent

The bot tries to reply in the same chat when CCCC rejects a message because the
`/send` name does not match exactly one agent, or because the Group has no agent
for it.
When CCCC cannot tell whether a message arrived, only the Mattermost bot says so.
Check the Group before you send it again, or the agent may do the work twice.

## CLI Commands

```bash
# Configure (platform-specific, see each guide)
cccc im set <platform> --token-env <ENV_VAR>

# Control
cccc im start        # Start IM bridge
cccc im stop         # Stop IM bridge
cccc im status       # Check bridge status and its latest error
cccc im logs         # View logs (Telegram, Weixin and Mattermost)
cccc im logs -f      # Follow logs
```

The guides set variables with `export NAME="value"`. In PowerShell, use `$env:NAME = "value"`.

If a configured bridge fails to start, check `last_error` in `cccc im status` for the latest
error. `cccc im logs` only has errors that the Telegram, Weixin and Mattermost bridges
record, and needs developer mode: in Web **Settings > This instance > Developer**, turn on **Enable developer
mode** and choose **Save Developer Settings**.

When CCCC starts, it tries to restore enabled bridges. If a bridge reports a
startup failure, for example because the computer's network is not up yet, CCCC
retries up to seven times, with about half an hour of waiting in total. Stopping
the bridge ends the retries. If it still shows an error, start it yourself.

::: tip WeCom Note
WeCom currently uses the same start/stop/status CLI controls, but credentials are configured through the Web UI rather than `cccc im set`.
:::

## Saved Credentials

A token or secret saved for the bridge stays on the server. **Settings → IM Bridge** leaves its field empty and marks it as configured, and saving with the field still empty keeps the saved value. `cccc im config` and Group details never show it either. Changing the platform, the Mattermost site or the Feishu region requires entering the credential again. Environment variable names stay visible; from the Web, only an instance administrator can set a new one, while a Group access token can keep the existing name. Prefer an environment variable reference, such as `cccc im set telegram --token-env TELEGRAM_BOT_TOKEN`, over a literal value.

## Quick Start

1. Choose a platform from the list above
2. Follow the setup guide to create a bot
3. Configure CCCC with the bot credentials
4. Start the bridge and authorize the chat: confirm the QR login for Weixin, or run `/subscribe` and approve the binding request on other platforms

## Next Steps

- [Telegram Setup](./telegram) - Quick personal setup
- [Slack Setup](./slack) - Team collaboration
- [Discord Setup](./discord) - Community access
- [Mattermost Setup](./mattermost) - Self-hosted team collaboration
- [Feishu/Lark Setup](./feishu) - Enterprise (China/Global)
- [DingTalk Setup](./dingtalk) - Enterprise (China)
- [WeCom Setup](./wecom) - Enterprise (China)
- Weixin / WeChat setup is configured from the Web IM Bridge settings surface.
