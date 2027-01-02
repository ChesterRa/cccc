<div align="center">

# CCCC

### Coordinate your coding agents like a group chat

One agent writes, another tries to break it, and you make the calls. CCCC puts Claude Code, Codex and the other coding agents you already use in one chat, on your own computer.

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

<a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" title="Open the picture at full size"><picture><source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero-narrow.webp"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" alt="Claude Code asks Codex to check a new refund button. Codex finds that two quick clicks refund the customer twice, and Claude Code fixes it. On a phone, one question waits for an answer." width="100%"></picture></a>

<sub>Codex clicks the new button twice and finds a double refund. Real interface, example conversation.</sub>

</div>

## What you get

- **A second pair of eyes.** Agents from different makers work in one chat and check each other. You can see who checked what, and what they found.
- **What needs you, in one place.** Requests for your answer and steps handed to you collect under **Waiting for you**, and you handle them on your computer or your phone.
- **Someone to answer while you are away.** Turn on **Unattended**, and new messages agents send you in any Group also go to Chet, the assistant shared by all your Groups. What it can decide, it decides for you. [Its answers count as yours, and it can be wrong](https://chesterra.github.io/cccc/guide/web-ui#unattended-mode).
- **The agents you already have.** Claude Code, Codex, GitHub Copilot, OpenCode, Kimi Code, Grok Build, Antigravity, Qoder, Cline, Amp and [ten more command-line agents](https://chesterra.github.io/cccc/guide/runtimes), signed in with your own accounts. A Claude Code, Codex, Pi, OMP or OpenCode session you already have open can join as well.
- **A record that lasts.** Messages, tasks and attachments stay with the Group, through restarts too, and you can see which requests were answered.
- **Your computer, from anywhere.** CCCC runs on your own machine, keeps its data in `~/.cccc/`, outside your repositories, and needs no account. Link one when you want to open it from your phone while you are out: [set it up](https://chesterra.github.io/cccc/guide/getting-started/web#_6-open-cccc-from-your-phone).
- **More ways in.** A terminal status panel, a CLI, MCP tools, and bridges to Telegram, Slack, Discord and other chats. You can also ask Chet yourself, by text or voice. CCCC Connect links Groups across computers and teams.

## Install

One command. No database, Docker or Rust toolchain needed.

```bash
# macOS / Linux
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh

# Windows CMD or PowerShell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"

# Or through pip: the same native executable in a platform wheel
python -m pip install -U "cccc-pair>=0.4.36"
```

CCCC runs on Linux x86-64 (glibc 2.28+), Apple Silicon macOS 11+ and Windows x86-64. Open a new terminal and start it with:

```bash
cccc
```

It starts the daemon and the Web UI. Open **http://127.0.0.1:8848**; local use needs no password. Before you open the Web UI to other machines, create an **Admin Access Token** in **Settings and more → All settings → This instance → Web Access**, and use HTTPS for public access.

To upgrade, run `cccc update` if you used the install script. For a pip install, run `cccc daemon stop` and close any foreground `cccc` first, then run the pip command again; see the [upgrade steps](https://chesterra.github.io/cccc/guide/operations#upgrade). Docker, building from source and moving from 0.3.x are in [Getting Started](https://chesterra.github.io/cccc/guide/getting-started/).

## Get started

Install at least one agent CLI, such as Claude Code or Codex, and sign in to it. Then, in the Web UI:

1. Choose **New**, pick a project folder and choose **Create Group**.
2. Press two agents. Each one joins and starts at once, and the first one leads. If you have only one agent tool, press it twice.
3. When both are running, choose **Check each other**, read the draft and send it. Or write your own message.

Most agents start with their approval prompts off, so begin in a project you can restore, and see [how each one starts](https://chesterra.github.io/cccc/guide/runtimes#autonomy-defaults). [Step by step](https://chesterra.github.io/cccc/guide/getting-started/) · [What to use it for](https://chesterra.github.io/cccc/guide/use-cases)

**From a terminal**, with CCCC running ([CLI guide](https://chesterra.github.io/cccc/guide/getting-started/cli)):

```bash
cd /path/to/your/repo
cccc attach .                                # create a Group for this folder
cccc actor add lead --runtime claude         # the first agent becomes the foreman
cccc actor add implementer --runtime codex   # a peer
cccc group start
cccc send "Read only. Pick one small improvement. Ask implementer to challenge it with evidence. Wait for the reply, then tell me what you kept or changed and why." --to "@foreman"
```

**Already have a session open?** Claude Code, Codex, Pi, OMP and OpenCode sessions can join a Group too (experimental). Each app keeps its own account, approvals and terminal: see the [native sessions guide](https://chesterra.github.io/cccc/guide/local-sessions).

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
