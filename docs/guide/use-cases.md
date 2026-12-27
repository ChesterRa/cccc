# What to use CCCC for

Five things to do with it. Each has a message you can copy and change. If you are new, first
[install CCCC and add two agents](./getting-started/).

## A change that must not go wrong {#use-case-1-builder-reviewer-pair}

Payments, permissions, data: one agent writes the change, and another tries to break it before you
see it.

> Add a refund button to the order page. When it works, ask the other agent to try to break it. Fix
> what it finds, then tell me what it tried and what you changed.

You need two agents: set them up [in the Web UI](./getting-started/web) or
[from a terminal](./getting-started/cli). The first one leads. It takes your message, asks for the
check and answers you. Agents from different makers tend to miss different things.

If both agents edit the same files, they get in each other's way, so say who writes and who only
checks. A [short AGENTS.md](./agents-template) can hold rules like that for every task, if both agents
load it. Some agents work in a separate copy of the project: see
[where Claude Code edits files](./runtimes#managed-claude-edit-location).

## A decision you do not want to rest on one opinion

> We have to choose between SQLite and Postgres for this app. Each of you: decide on your own first.
> Foreman: send me your recommendation, then ask the other agent for theirs. Show me both, and why
> you disagree.

Tap the message box and press both names above it before you send, so that each agent gets the message.
An answer sent only to you does not reach the other agent, so ask one of them to collect both.

## Work that takes days

> Move the site from Vue 2 to Vue 3, page by page, and keep the old site working at every step. Make
> a task for each page, share them out and start. Ask me only about what our users would notice.

The task board shows who has what. Requests for your reply collect under **Waiting for you**.
Messages, tasks and files stay with the Group when you restart an agent or the computer.

## While you are away

> I am out until six. Finish the import page and have it checked. Decide small things yourselves. Do
> not push, publish or delete anything. If you need me, ask, and go on with what does not depend on
> my answer.

[Open CCCC on your phone](./getting-started/web#_6-open-cccc-from-your-phone), or bring the chat to
[Telegram, Slack, Discord and others](./im-bridge/). The computer must stay on and awake.

A message like this is an instruction, not a lock. What an agent is able to do depends on
[how it was started](./runtimes#autonomy-defaults).

## A text where every claim has to hold

> Write the release notes for everything since version 1.4. Ask the other agent to check each claim
> against the code and to mark what it cannot confirm.

## When one agent is enough

For a quick change, use one agent on its own. [Is CCCC for you?](./faq#is-cccc-for-you) compares the
choices.
