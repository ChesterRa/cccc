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

> I am out until six. Finish the import page. Ask the other agent to prepare test cases now and to
> check the page once it is ready. Decide small things yourselves. Do not push, publish or delete
> anything. If you need me, ask, and go on with what does not depend on my answer. When I get back,
> give me a page I can open. Tell me who checked which version, what changed since then and what
> still needs my decision.

[Open CCCC on your phone](./getting-started/web#_6-open-cccc-from-your-phone), or bring the chat to
[Telegram, Slack, Discord and others](./im-bridge/). The computer must stay on and awake.

A message like this is an instruction, not a lock. What an agent is able to do depends on
[how it was started](./runtimes#autonomy-defaults).

For a whole night, or when you have more Groups than you can watch, do these things before you go:

- **Let Chet answer for you.** Before the first time, see that
  [Chet can start](./web-ui#starting-and-stopping-chet). If you stopped it, select **Launch**. Turn
  on **Unattended** in Chet's title bar and leave the CCCC Web service running; you can close the
  browser. The switch covers every Group on this CCCC. An answer from Chet counts as yours, and it
  can be wrong: see [what it answers and what it is told to leave to you](./web-ui#unattended-mode).
  Before turning it on, check **Waiting for you** and answer any requests that are blocking work.
  Unattended only copies new messages to Chet.
- **Let Claude Code wait for your plan's limit to reset.** The limit can end the turn of a Claude
  Code agent, or of a Chet that runs on Claude Code. With these two lines in
  `~/.claude/settings.json` on the computer that runs CCCC, the turn stays open and goes on with the
  same work after the reset:

  ```json
  {
    "env": {
      "CLAUDE_CODE_RETRY_WATCHDOG": "1",
      "CLAUDE_CODE_RETRY_WATCHDOG_MAX_USAGE_LIMIT_WAIT_MS": "21600000"
    }
  }
  ```

  If the file already has settings, keep them and add these lines under `env`. Running sessions pick
  them up without a relaunch. They apply to every Claude Code session that uses this file, your own
  windows included, and do nothing for agents on another CLI. By default, the first line also keeps
  retrying, without a time limit, when Claude's servers are overloaded. The second allows six hours
  for your plan: if the reset is further away, as it can be with a weekly limit, the turn ends as
  before.

  An agent that waits shows as working, and its terminal says until when. It may read a new message
  only after it has gone on. To stop it sooner, stop the agent. To turn this off again, set the
  first value to `"0"`; if you only delete the lines, sessions that are already running can keep
  waiting. Both lines are [Claude Code's own
  settings](https://code.claude.com/docs/en/errors#tune-retry-behavior).
- **Have the lead agent woken now and then.** When a usage limit or an outage ends an agent's turn,
  that agent can stay stopped after the service is back. In each Group that has to keep going, open
  the Group's menu, choose **Automation**, tick **On** beside **standup** and press **Save**. By
  default, it reminds the lead agent every two hours and may use model credits. A paused, stopped or
  idle Group does not get it. If you have many Groups, ask Chet to do this for you:

  > I am leaving for the night. Turn on the stand-up in every Group that still has unfinished work.
  > Leave the finished ones alone, and list the ones you turned on.

  In the morning, ask it to turn off the ones it turned on.
- **Keep the computer awake.** CCCC does not change its sleep settings. If you started CCCC in a
  terminal, leave it open. Closing it or losing the SSH session can stop CCCC. On a server,
  [run CCCC as a service that stays up after sign-out](./operations#start-at-sign-in).

When you get back, open Chet. If you have many Groups, ask it:

> How did the night go? Which Groups stopped before their work was done, and which ones are waiting
> for me?

Checking many Groups can take a few minutes, and Chet goes by what their members reported. Ask which
Groups it checked and what it could not verify. Where you see **View reply**, follow it to the
Group. To correct a choice Chet made for you, reply to its answer. By default your correction goes
to the member who asked.

## A text where every claim has to hold

> Write the release notes for everything since version 1.4. Ask the other agent to check each claim
> against the code and to mark what it cannot confirm.

## When one agent is enough

For a quick change, use one agent on its own. [Is CCCC for you?](./faq#is-cccc-for-you) compares the
choices.
