---
next:
  text: 'Web UI Quick Start'
  link: '/guide/getting-started/web'
---

# Getting started

English | [简体中文](./index-zh)

From nothing to two agents checking each other's work, in about ten minutes.

## 1. What you need {#what-you-need}

- **A computer:** Windows x86-64, a Mac with Apple silicon (macOS 11 or later), or Linux x86-64
  (glibc 2.28 or later).
- **One or two agent command-line tools, installed and signed in.** [Claude Code](https://docs.anthropic.com/en/docs/claude-code) and
  [Codex](https://github.com/openai/codex) are a good pair.
  [Many others](../runtimes) work too.

CCCC itself needs no database, Docker, Python or account.

If CCCC is already open, choose **Check again** after you have installed and signed in. If it still
does not find the tool, wait until your other Groups have finished their work, quit CCCC, and start it
from a new terminal in which the tool's command works.

## 2. Install CCCC {#installation}

If you still have CCCC 0.3.x, [read this first](../faq#how-do-i-upgrade-from-an-older-version-0-3-x).

On macOS or Linux:

```bash
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh
```

On Windows, in CMD or PowerShell:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"
```

For pip, Docker, a chosen version or a build from source, see
[Other ways to install](#other-ways-to-install).

## 3. Start it

Open a **new** terminal and run:

```bash
cccc
```

Leave it running and open [http://127.0.0.1:8848](http://127.0.0.1:8848). On the same computer you
need no password.

If the command is not found, open another new terminal. Ubuntu or Debian may offer to install a package
that is also called `cccc`. That is a different program, so do not take it.

## 4. Put agents on a project

1. Choose **New** in the sidebar, pick your project folder and choose **Create Group**. A Group is
   one chat about one project.
2. The page lists the agents it found on this computer. Press one, and it joins and starts at once.
   Press another to have the work checked. If you have only one agent tool, press it twice. The first
   one leads.
3. If a notice says that an agent's terminal needs you, open it there. The agent usually asks you to
   sign in or to trust the folder. Claude Code may also warn you about its Bypass Permissions mode,
   with **No, exit** selected. Choose **Yes, I accept** if you agree that it works without asking you
   each time.
4. When both have started, choose **Check each other** in the empty chat, read the draft it writes for
   you, and send it. One agent suggests an improvement and the other looks for what is wrong with it.
   The first one answers you in the same chat, with what it kept and why. The draft asks them not to
   change any file.

::: warning Before you send real work
Most agents that CCCC starts can change files and run commands without asking you each time. Begin
with a project that you can restore, for example one in Git. See
[how each agent starts and how to change it](../runtimes#autonomy-defaults).
:::

<figure class="home-screens">
  <a href="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" title="Open the picture at full size"><picture><source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero-narrow.webp" width="1140" height="2331"><img src="https://raw.githubusercontent.com/ChesterRa/cccc/main/screenshots/hero.webp" alt="Claude Code asks Codex to check a new refund button. Codex finds that two quick clicks refund the customer twice, and Claude Code fixes it." width="1676" height="1168" loading="lazy"></picture></a>
  <figcaption>Codex clicks the new button twice and finds a double refund. Real interface, example conversation.</figcaption>
</figure>

When an agent asks for your reply or hands you a step, it waits under **Waiting for you** at the top
of the sidebar.

**Something is not working?** `cccc doctor` shows which agents CCCC can find and what is wrong with
the installation, and the [FAQ](../faq) covers the common cases. If you are still stuck, tell us on
[GitHub](https://github.com/ChesterRa/cccc/issues) or [Discord](https://discord.gg/yeXCRxBjKj).

**The work looks done, but the chat has no answer?**
[Ask for the result](../faq#agent-isnt-responding-to-my-messages) instead of sending the job again.

**Behind a proxy, or out of credit?** Set [`HTTPS_PROXY`](../faq#agent-proxy) in the terminal before
you start CCCC there. For managed Claude Code and Codex agents, see
[how to switch accounts or services](../faq#switch-account-or-service). The new service may receive
earlier messages.

## Where to go next

- [Open CCCC on your phone](./web#_6-open-cccc-from-your-phone), also when you are away from home
- [Look around the Web UI](./web)
- [Bring in a session you already have open](../local-sessions) in Claude Code, Codex, Pi, OMP or
  OpenCode
- [Do all of this from a terminal](./cli) ([简体中文](./cli-zh), [日本語](./cli-ja))
- [What to use it for](../use-cases), and
  [when one agent is enough](../faq#how-does-cccc-compare-to-native-agent-teams-and-other-tools)

## A CLI is too old {#update-your-cli}

If CCCC says that an agent's CLI is too old, update it on the computer that runs CCCC and start the
agent again. The other agents can work meanwhile.

| CLI | CCCC needs | How to update |
| --- | --- | --- |
| Claude Code | 2.1.259 or later | Run `claude update`. If you installed it with npm, Homebrew, WinGet or another package manager, [update it there](https://code.claude.com/docs/en/setup#update-claude-code). |
| OpenCode | 2.1.4 or later | Version 2: run `opencode upgrade`. Version 1: [install version 2](https://opencode.ai/docs/) with the official script, which replaces it. If a package manager installed version 1, remove it there first. OpenCode explains [what changes](https://opencode.ai/docs/migrate-v1/). |
| Pi | 1.1.0 or later | Its package has a new name: remove `@mariozechner/pi-coding-agent`, then install `@earendil-works/pi-coding-agent`. |

If CCCC then says that the command was not found, try the command in a new terminal on the computer
running CCCC. If it works there, wait until your other Groups have finished their work, quit CCCC, and
start it from that terminal.

## Other ways to install

### pip

```bash
python -m pip install -U "cccc-pair>=0.4.36"
```

This installs the same native program. The lower bound keeps pip from choosing an old Python-only
release where there is no package for your platform.

If a new terminal can't find `cccc`, activate the environment where you installed it, or check that
its scripts directory is on your PATH. In that same environment, `python -m pip show -f cccc-pair`
lists the path to `cccc` (on Windows, `cccc.exe`) relative to `Location`. Add the folder containing
the program to PATH.

The install script never overwrites a `cccc` that pip installed. To change from pip to the script,
first run `python -m pip uninstall cccc-pair` in that same Python environment.

### Docker

See [Docker Deployment](./docker).

### A chosen version, or another directory

The install script takes these settings from the environment:

| Setting | What it does |
| --- | --- |
| `CCCC_VERSION=0.4.92` | Installs that version instead of the latest stable one |
| `CCCC_INSTALL_DIR=/some/directory` | Installs there instead of `~/.local/bin` (`%LOCALAPPDATA%\CCCC\bin` on Windows) |
| `CCCC_NO_MODIFY_PATH=1` | Leaves your PATH alone |

```bash
curl -fsSL https://chesterra.github.io/cccc/install.sh | CCCC_VERSION=0.4.92 sh
```

On Windows, set `$env:CCCC_VERSION` in PowerShell before you run the installer. The script checks
the download against its published checksum and does not overwrite a `cccc` that it did not install.

Intel Macs: the last version is 0.4.37. Install it with pip:
`python -m pip install "cccc-pair==0.4.37"`.

### From source

You need Rust 1.91 or later, Node.js 24.11 or later with npm, and Python 3.11 or later to pack the
archive.

```bash
git clone https://github.com/ChesterRa/cccc
cd cccc
./scripts/build_package.sh
./target/release/cccc
```

On Windows, use the `x86_64-pc-windows-msvc` toolchain and run
`powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\build_package.ps1`, then
`.\target\release\cccc.exe`.
