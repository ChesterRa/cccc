# Guide

**New here?** [Install CCCC and put agents on a project](./getting-started/). It takes about ten
minutes.

| You want to | Read |
| --- | --- |
| See what it is good for | [What to use CCCC for](./use-cases) |
| Find your way around the page | [Web UI](./web-ui) |
| Open it on your phone | [Open CCCC from your phone](./getting-started/web#_6-open-cccc-from-your-phone) |
| Talk to your agents from Telegram, Slack, Discord or another chat | [IM bridges](./im-bridge/) |
| Set up an agent tool, or see which ones work | [Supported runtimes](./runtimes) |
| Use ChatGPT or Grok in the browser as an agent | [ChatGPT](./web-model-runtime), [Grok](./grok-web-model-runtime) |
| Bring in a session you already have open | [Native sessions](./local-sessions) |
| Work from a terminal | [CLI quick start](./getting-started/cli) |
| Link several computers or teams | [CCCC Connect](./connect) |
| Get more out of a team of agents | [Best practices](./best-practices), [AGENTS.md template](./agents-template) |
| Update, back up or repair CCCC | [Operations](./operations) |
| Fix a problem | [FAQ](./faq) |
| Contribute to CCCC | [Quality gates](./quality-gates) |

## Words you will meet

- **Group**: one chat about one project. It keeps the messages, tasks and files. In the Web UI you
  read the whole chat; an agent gets only the messages addressed to it.
- **Agent**: a member of a Group, running on a tool such as Claude Code or Codex. Commands and the API
  call it an `actor`.
- **Foreman**: the agent that leads a Group, at first the one you added first. The others are peers.
- **Waiting for you**: requests for your reply, from the Groups you can access on this computer.
- **Daemon**: the CCCC program in the background that delivers messages and keeps the record.
