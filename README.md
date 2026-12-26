<div align="center">

# CCCC

### Coordinate your coding agents like a group chat

Claude Code, Codex and other agents share one Group: they split the work, review each other, and every message stays on the record. Agents can collect the questions that need your answer under **Waiting for you**.

[![PyPI](https://img.shields.io/pypi/v/cccc-pair?label=PyPI&color=232425)](https://pypi.org/project/cccc-pair/)
[![Rust 1.91+](https://img.shields.io/badge/Rust-1.91%2B-232425?logo=rust&logoColor=white)](https://github.com/ChesterRa/cccc/blob/main/Cargo.toml)
[![License](https://img.shields.io/badge/license-Apache--2.0-232425)](https://github.com/ChesterRa/cccc/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-online-232425)](https://chesterra.github.io/cccc/)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white)](https://discord.gg/yeXCRxBjKj)

**English** | [中文](https://github.com/ChesterRa/cccc/blob/main/README.zh-CN.md) | [日本語](https://github.com/ChesterRa/cccc/blob/main/README.ja.md)

[Website](https://cccc.sh/en) · [Documentation](https://chesterra.github.io/cccc/) · [Why CCCC?](https://chesterra.github.io/cccc/guide/faq#how-does-cccc-compare-to-native-agent-teams-and-other-tools) · [Discord](https://discord.gg/yeXCRxBjKj)

</div>

---

<div align="center">

<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/overview.webp" title="Open the full CCCC desktop interface screenshot"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/overview.webp" alt="A CCCC desktop Group showing a delegated task, an agent review and the attached review notes" width="74%" align="top"></a>
&nbsp;
<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/iphone.webp" title="Open the full CCCC mobile interface screenshot"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/iphone.webp" alt="A question with answer choices under Waiting in the CCCC mobile view" width="20%" align="top"></a>

<sub>English UI · Example data</sub>

</div>

## What CCCC does

- **One Group, one record.** Messages and events go into the Group's append-only ledger, with its tasks and shared context, so the work survives restarts.
- **Explicit delivery.** Send tries to reach the recipient right away, Send + Reply also tracks the answer, and Mail waits in an agent's Inbox without interrupting; delivery, reading and replies are recorded as separate facts.
- **Your sessions or CCCC's.** Connect the Claude Code, Codex, Pi, OMP and OpenCode sessions you already run, or let CCCC run agents on many CLI and Web runtimes, in the same Group.
- **Decisions wait for you.** Questions that need you collect under **Waiting for you**, and you answer them in the Web UI, on a computer or a phone.
- **Your phone reaches your computer.** Link an optional CCCC account and turn on remote access, and the computer that runs CCCC gets its own HTTPS address. Away from home, you can read your Groups, answer questions and hand out work. [Set it up](https://chesterra.github.io/cccc/guide/getting-started/web#_6-open-cccc-from-your-phone).
- **One daemon, many entry points.** The Web UI, a terminal status panel, the CLI, MCP tools and IM bridges share its state; IM bridges carry a Group's messages to and from chats such as Telegram, Slack and Discord. Chet, a global assistant, takes text or voice, and CCCC Connect links Groups across machines and teams.
- **Local-first.** Runtime state stays in `CCCC_HOME` (default `~/.cccc/`), outside your repository. One install command; no Rust toolchain, database server, message broker or Docker.

## Install

```bash
# macOS / Linux
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh

# Windows CMD or PowerShell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"

# Or through pip: the same native executable in a platform wheel
python -m pip install -U "cccc-pair>=0.4.36"
```

CCCC runs on Linux x86-64 (glibc 2.28+), Apple Silicon macOS 11+ and Windows x86-64. Start it with:

```bash
cccc
```

It starts the daemon and the Web UI. Open **http://127.0.0.1:8848**; local use needs no password. Before you open the Web UI to other machines, create an **Admin Access Token** in **Settings and more → All settings → This instance → Web Access**, and use HTTPS for public access.

To upgrade, run `cccc update` if you used the install script. For a pip install, run `cccc daemon stop` and close any foreground `cccc` first, then run the pip command again; see the [upgrade steps](https://chesterra.github.io/cccc/guide/operations#upgrade). Docker, building from source and moving from 0.3.x are in [Getting Started](https://chesterra.github.io/cccc/guide/getting-started/).

## Get started

**Connect the sessions you already run** (experimental). Enable each app once: type `/setup` in the `cccc` status panel, or run `cccc sessions enable --runtime codex` (or `claude`, `pi`, `opencode`). Load the integration in the app as the [native sessions guide](https://chesterra.github.io/cccc/guide/local-sessions) shows for each one, then in the Web UI choose **Add Agent** and set **Run type** to **Native session**. The app keeps its own account, approvals and terminal. The guide also lists the minimum versions and the setting Codex needs.

**Let CCCC run agents.** Install and sign in to the agent CLIs first. In the Web UI, choose **New** in the sidebar, pick a project directory and choose **Create Group**; then press each agent you want, which adds and starts it, and write in **Messages**. **More options…** opens the full form. Or from a terminal, with CCCC running:

```bash
cd /path/to/your/repo
cccc attach .                                # create a Group for this folder
cccc actor add lead --runtime claude         # the first agent becomes the foreman
cccc actor add implementer --runtime codex   # a peer
cccc group start
cccc send "Read only. Pick one small improvement. Ask implementer to challenge it with evidence. Wait for the reply, then tell me what you kept or changed and why." --to "@foreman"
```

Many runtimes start with their approval prompts bypassed, so review each agent's command before you give it sensitive work. Walkthroughs: [Web UI](https://chesterra.github.io/cccc/guide/getting-started/web) · [CLI](https://chesterra.github.io/cccc/guide/getting-started/cli) · [Supported runtimes](https://chesterra.github.io/cccc/guide/runtimes)

## Learn more

- [Web UI guide](https://chesterra.github.io/cccc/guide/web-ui): messages, Waiting for you, Chet, notifications, remote access and security
- [Use cases](https://chesterra.github.io/cccc/guide/use-cases) and [best practices](https://chesterra.github.io/cccc/guide/best-practices)
- [IM bridges](https://chesterra.github.io/cccc/guide/im-bridge/) and [CCCC Connect](https://chesterra.github.io/cccc/guide/connect)
- [CLI reference](https://chesterra.github.io/cccc/reference/cli) and [Architecture](https://chesterra.github.io/cccc/reference/architecture), including the MCP tools
- [SDK](https://github.com/ChesterRa/cccc-sdk): Python, TypeScript and Rust clients for a running `cccc`
- [FAQ](https://chesterra.github.io/cccc/guide/faq) and [Operations runbook](https://chesterra.github.io/cccc/guide/operations)
- [Latest release notes](https://github.com/ChesterRa/cccc/releases/latest) and [all releases](https://chesterra.github.io/cccc/release/)

## Community and contributing

Join the [Discord server](https://discord.gg/yeXCRxBjKj) or [Telegram](https://t.me/ccccpair), and report bugs or ideas in [GitHub Issues](https://github.com/ChesterRa/cccc/issues). Report vulnerabilities as described in [SECURITY.md](https://github.com/ChesterRa/cccc/blob/main/SECURITY.md). To contribute, see [CONTRIBUTING.md](https://github.com/ChesterRa/cccc/blob/main/CONTRIBUTING.md).

## License

[Apache-2.0](https://github.com/ChesterRa/cccc/blob/main/LICENSE)
