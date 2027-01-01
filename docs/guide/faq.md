# FAQ

Frequently asked questions about CCCC.

## Is CCCC for you?

### How does CCCC compare to native agent teams and other tools?

**CCCC is for work where a mistake is expensive and one agent's word is not enough.** Agents from
different makers share one chat about the same work. One writes, another tries to break it, and you
make the calls. You do not have to carry messages between windows.

| What you want | What fits |
| --- | --- |
| A quick change by one agent | That agent on its own. CCCC would only add a step. |
| A team inside one maker's tool | The subagents and agent teams built into Claude Code and similar tools. Nothing is smoother there. |
| Many separate tasks side by side | An app or task board that gives each agent its own session and worktree. |
| Several agents on the same work, for days or weeks | CCCC. |

What you get here:

- **Different makers in one chat.** Claude Code, Codex, Kimi Code, Grok Build and
  [others](/guide/runtimes) work with your own accounts, each in its own original tool. An agent
  keeps that tool's features, such as Claude Code's subagents.
- **A team that lasts.** Members, messages and tasks stay with the Group when you restart an agent,
  give it another runtime or restart the computer.
- **You can see who checked what.** The Group keeps the messages, files and tasks, and shows which
  requests were answered.
- **You decide from anywhere.** Requests for your reply collect under **Waiting for you**, on your
  computer and your phone. While you are away, you can let
  [Chet answer for you](/guide/web-ui#unattended-mode). CCCC can also bring the conversation to
  Telegram, Slack, Discord and [other chats](/guide/im-bridge/).

What it costs: two agents on one task use more of your subscriptions or API budget than one, and
checking takes time. For small work, use one agent.

CCCC is not a visual workflow builder, a scheduler for batch jobs or a CI system. Keep the ones you
have.

## Installation & Setup

### How do I install CCCC?

```bash
# Recommended native installer (macOS / Linux)
curl -fsSL https://chesterra.github.io/cccc/install.sh | sh

# Package-manager-compatible native wheel
python -m pip install -U "cccc-pair>=0.4.36"

# From source
git clone https://github.com/ChesterRa/cccc
cd cccc
./scripts/build_package.sh
./target/release/cccc --version
```

The source package helper requires Rust 1.91+, Node.js 24 with npm, and Python
3.11+ for archive assembly only; the resulting CCCC executable has no Python
runtime dependency.

Keep the v0.4.36 lower bound so an unsupported platform fails clearly instead
of selecting the historical Python product.

Windows CMD or PowerShell uses the native installer:

```bash
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression"
```

Both installation channels provide the same Rust executable. The pip wheel has
no importable CCCC Python package or fallback implementation.

### Why does an older `cccc update` stay on 0.4.35?

CCCC 0.4.35 was the last release with a portable Python wheel and source
distribution. Starting with 0.4.36, pip distributes only native platform wheels.
An older Python updater runs an unconstrained `pip install -U cccc-pair`; pip
can successfully select 0.4.35 again when newer wheels do not match the current
platform. A successful pip exit alone does not mean the latest CCCC was installed.

Current native packages support Linux x86-64 with glibc 2.28+, Apple Silicon
macOS 11+, and Windows x86-64. Intel Mac support ended with 0.4.37. Linux ARM64,
Alpine/musl, older glibc systems, and native Windows ARM64 Python environments
do not match the current wheels. Updating pip cannot add a missing CCCC platform
package.

For a pip-owned installation, stop CCCC and use the **same Python environment
that owns its command**:

```bash
python -m pip install -U "cccc-pair>=0.4.36"
```

The lower bound requires a native release and makes unsupported environments
fail explicitly. To require a particular newer release, use that version as the
lower bound or an exact pin. The native updater's online `--check` prints an
exact pip target when a newer release is available. It does not run pip itself.

If the platform is supported but the version still does not advance, check the
pip index or mirror and its available versions, then verify which `cccc` command
your shell runs. A different Python environment or an earlier PATH entry can
leave the old command active. Do not share pip configuration containing private
index credentials. See the installation diagnostics below.

Newer `cccc update --check` queries the release index and reports current and
latest versions. Older clients only display local installation information;
upgrading server-side metadata cannot change that already installed code.

Starting in CCCC 0.4.63, official builds check the public release index about
once a day while serving the normal Web interface. The Web and terminal
interface share one check and one dismissible notice per CCCC instance. Newer
versions also check shortly after they start, unless they had an answer within
the last hour. They keep a small marker in the Web's sidebar and beside the
version in the terminal interface after you dismiss the notice, until you
update.
Choose **Update** in the Web or run `/update` in the terminal interface
to check again and review the available action. In-place updates from these
screens download the selected release after you confirm. For a pip
installation, the update page gives the command to run in the owning Python
environment.

Scheduled checks follow the installed release channel. Pre-release
installations receive notices for newer release candidates. To check for a
stable release explicitly, use `cccc update --check --channel stable`.

Turn off **Check for updates automatically** in **Settings → This instance → Update**, or
start CCCC with `CCCC_DISABLE_UPDATE_CHECK=1`. Manual checks remain available.
Debug builds, CI and read-only exhibit mode skip scheduled checks. A release
build you compiled yourself checks only after you turn the setting on.

### Why does `cccc` still start an older installation after an upgrade?

CCCC does not delete commands owned by another Python environment or installer.
Run `cccc doctor --json` and inspect the `installation` section. It shows the current
launcher, the first command selected by PATH, and every duplicate. The standalone
installer never infers ownership from version output. Rust self-update identifies
its exact current executable only when the containing directory has the complete
`.cccc-standalone` ownership marker. Markerless commands and foreign ownership
markers remain untouched unless `CCCC_ALLOW_REPLACE_EXISTING=1` explicitly
authorizes migration through the installer. It puts its default directory first for new terminals; an
existing terminal must be reopened (or its PATH refreshed). Custom install directories and
`CCCC_NO_MODIFY_PATH=1` require you to move that directory to the front manually.
When PATH still selects the old command, run the newly installed executable by
the absolute path printed by the installer to get the current diagnostic report.
The native pip wheel uses the same marker path with value `pip-v1`, so a pip
install cannot inherit stale standalone self-update authority. To move that
command directory to the website installer, uninstall `cccc-pair` with pip
first; the explicit replacement flag does not override pip ownership.

### How do I uninstall CCCC without losing my groups?

Run `cccc home` first and stop the running product. Pip installations should be
removed with `python -m pip uninstall cccc-pair`. For a website-script install,
verify the complete `.cccc-standalone` ownership marker and remove only the
owned executable and marker; do not delete a shared command directory. CCCC
intentionally retains `CCCC_HOME`, so groups, ledgers, settings, credentials,
and browser profiles remain available after reinstall. Exact macOS/Linux and
Windows standalone steps are in the
[distribution and migration guide](../rust-migration.md#uninstall-without-removing-user-data).

CCCC does not remove the `cccc` MCP entry it wrote into another runtime's user
configuration. Claude Code, Codex, Copilot, OpenCode, Kilo, Pi, Hermes and
DeepSeek members get CCCC's server per launch and leave no such entry; an
entry an earlier version wrote for Copilot can still be removed below. To clean up
before removing the executable:

1. If you connected your own Claude Code, Codex, OpenCode, Pi or OMP sessions, run
   `cccc sessions disable --runtime <name>` for each first; see
   [local sessions](local-sessions.md). For Codex this switches back to an
   ordinary `cccc` entry, so remove that entry afterwards.
2. Remove only a `cccc` entry that starts this installation's `cccc mcp`,
   with the runtime's own command or from its file:
   - `codex mcp remove cccc`, `copilot mcp remove cccc`,
     `devin mcp remove -s user cccc`,
     `kiro-cli mcp remove --name cccc --scope global`,
     `droid mcp remove cccc`, `amp mcp remove cccc`, `auggie mcp remove cccc`,
     `agy mcp remove cccc`.
   - Cursor (earlier versions): the `cccc` server in `~/.cursor/mcp.json`. Kimi Code: the `cccc`
     server in `~/.kimi-code/mcp.json` (or under `KIMI_CODE_HOME`).
     Grok: the `[mcp_servers.cccc]` table, with its `env` table, in
     `~/.grok/config.toml` (or under `GROK_HOME`). Cline: the `cccc` server in its
     `cline_mcp_settings.json`, by default under `~/.cline/data/settings/`
     (`CLINE_MCP_SETTINGS_PATH`, `CLINE_DATA_DIR` or `CLINE_DIR` move it).

### How do I upgrade from an older version (0.3.x)?

CCCC 0.3.x ran in tmux and is a different program, now archived at
[cccc-tmux](https://github.com/ChesterRa/cccc-tmux). Its sessions do not become Groups and its
commands are different, so keep its data if you may need it.

Uninstall it the way you installed it. Use only the one that applies:

- With pipx: `pipx uninstall cccc-pair`
- With pip, in the same Python environment: `python -m pip uninstall cccc-pair`

If a `cccc` command is still there, find out which installation it belongs to before you remove
anything: `command -v cccc` shows the one your shell runs. Then
[install the new version](/guide/getting-started/).

### What are the system requirements?

- Linux x86-64 with glibc 2.28+, Apple Silicon macOS 11+, or Windows x86-64
- At least one supported agent runtime CLI

Normal installation requires neither Python nor a Rust toolchain. The MCP
JavaScript code mode additionally requires Node.js on the CCCC host.

### How do I check if CCCC is working?

```bash
cccc status
cccc doctor
```

These show native product and daemon status, agent runtimes, installation
ownership, and environment diagnostics.

### Does a leftover `cccc-web.lock` mean CCCC is still running?

No. The operating-system file lock is authoritative; the file may retain the
last owner's PID after a crash. `cccc` automatically reclaims an unlocked file,
replaces the PID, and starts its embedded daemon when the Web process starts.
Manual lock deletion or a separate `cccc daemon start` is not required. If CCCC
reports that another instance is running, that process still holds the real file
lock and should be stopped normally.

### Why does an embedded browser open a physical Chrome window on Linux?

Projected browsers require `Xvfb` to stay off the host desktop. Install `xvfb` (and optionally
`x11vnc` for the VNC viewer), run `cccc doctor`, then try again. Current CCCC
fails browser startup when Xvfb is missing instead of silently falling back to the host `DISPLAY`.

## Agents

### Which AI agents are supported?

- Claude Code (`claude`)
- Cline CLI (`cline`)
- Codex CLI (`codex`)
- GitHub Copilot CLI (`copilot`)
- DeepSeek Harness (`deepseek` / `dsh`, developer preview)
- Devin CLI (`devin`)
- Kiro CLI (`kiro-cli`)
- Kilo Code CLI (`kilo`)
- Antigravity CLI (`agy`)
- Droid (`droid`)
- Grok Build (`grok`)
- Hermes Agent (`hermes`)
- Kimi Code (`kimi`)
- OMP (`omp`)
- OpenCode (`opencode`)
- Pi (`pi`)
- Amp (`amp`)
- Auggie (`auggie`)
- ChatGPT Web Model (`web_model`)
- ChatGPT Dots (`chatgpt_dots`)
- Grok Bot Web Model (`grok_web_model`)
- Custom (manual fallback; provide your own command and MCP wiring)

See [Supported Runtimes](runtimes.md) for setup details and runtime modes.

### What's the difference between Foreman and Peer?

- **Foreman**: The first agent in the Group's member order, whether or not it is running. Coordinates work, receives system notifications, can manage other agents. To make another member the Foreman, stop the whole Group, open that member's settings and choose **Make Foreman**; the member moves to the front of the order. A message sent only to the Foreman is not automatically delivered to the new Foreman when the previous one already received it, and messages sent only to Peers while the previous Foreman held the role are not automatically delivered to it afterwards.
- **Peer**: Independent expert. Has their own judgment, can only manage themselves.

### How do I add a custom agent?

```bash
cccc actor add my-agent --runtime custom --command "my-custom-cli"
```

### My plan or credit ran out. Can I switch and keep the conversation? {#switch-account-or-service}

Usually yes, for managed Claude Code and Codex agents. Change the account or service in the CLI itself:
sign in again, edit its settings file, or use a tool such as cc-switch. Then open the agent under
**Terminals**, select **Relaunch**, or **Launch** if it is stopped, and tell it to go on. It resumes the
same conversation. If the new service rejects it, select **New session**.

- The new service may receive earlier messages and summaries. Do this only if you trust it with them.
- The change affects every agent on this computer that uses the same CLI settings.
- If the old service must receive nothing more, stop the agents before you switch.

To use a different account or service for one agent, edit the agent and choose one of these
options under **Advanced** → **Environment variables**:

- **Claude Code with another claude.ai subscription:** On the machine that runs the agent,
  [sign in with a separate configuration directory](https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts).
  Set `CLAUDE_CONFIG_DIR` for this agent to that directory's absolute path. An API key or token in
  the environment can take precedence over this login.
- **Claude Code with another service:** `ANTHROPIC_BASE_URL` and `ANTHROPIC_AUTH_TOKEN`. They win
  over the ones in `~/.claude/settings.json`.
- **Codex:** it does not read `OPENAI_BASE_URL`. Prepare a second folder with its own `config.toml` and
  sign-in, and set `CODEX_HOME` to its full path.

CCCC won't move a saved conversation to a different configuration directory or service set here. It
asks you to change the setting back or to select **New session**, which starts over with the new
settings. The Group's messages and tasks stay. Until then, a running agent keeps its old settings.

### How do I give my agents a proxy? {#agent-proxy}

Claude Code and Codex use `HTTPS_PROXY`, for example `http://127.0.0.1:7890`. `HTTP_PROXY` alone is
not enough for Codex.

- **Every agent:** set it in the environment that starts CCCC, then restart CCCC and its agents. They
  keep their conversations. A CCCC that [starts when you sign in](operations.md#start-at-sign-in) does
  not read your shell's startup files, so add it to the service there.
- **One agent:** edit it, open **Advanced** and add it under **Environment variables**, not in front of
  the command. Set it before the agent first starts. After a change here, CCCC does not
  [resume the conversation](runtimes.md#resume-a-managed-conversation).

### Where do I put skills so that every agent can use them? {#shared-skills}

Each CLI looks in its own folder: Claude Code in `.claude/skills`, Codex in `.agents/skills`. Keep the
skill in one of them and link it into the other. From the project folder:

```bash
mkdir -p .claude/skills
ln -s ../../.agents/skills/release-notes .claude/skills/release-notes
```

Here `release-notes` is a folder with a `SKILL.md`. For skills you want in every project, do the same in
your home folder. On Windows, copying the folder is simpler than linking it.

Then ask for the skill by name in your message. Running agents usually find a new skill with your next
message. If one does not, relaunch it.

### Agent won't start? {#agent-wont-start}

1. Read the error shown when you try to start the agent. If it started and then stopped, check its terminal for saved output.
2. Check that the agent CLI is installed on the computer running CCCC and that you're signed in. The agent CLI list in `cccc doctor` (including `runtimes` in JSON) reflects the terminal where you ran it. If the command works there but CCCC can't find it:
   - If the agent or its profile sets `PATH`, make sure it includes the command's folder.
   - Otherwise, check how the CCCC daemon starts. Wait until it's safe to [interrupt running work](operations.md#what-a-daemon-restart-keeps). For a service, include that folder in the service's `PATH` and restart the service. See [Running under systemd](operations.md#running-under-systemd). For a manual launch, stop CCCC first, then start it from the terminal where the command works. Starting a new Web interface alone won't change a running daemon's `PATH`.
3. If Claude Code reports `cannot be used with root/sudo privileges`, run CCCC as a normal user.
   CCCC starts Claude Code with its permission prompts skipped, which
   [Claude Code normally refuses to do as root](https://code.claude.com/docs/en/permission-modes#skip-all-checks-with-bypasspermissions-mode).
4. Try: `cccc actor restart <actor_id>`

## Messaging

### How do I send a message to a specific agent?

In the Web UI, click or tap the message box. In the row above it, make sure **only that agent**
is selected. Mentioning someone with `@` in the message does not change who receives it.

In the CLI, replace `agent-id` with the agent's ID in the current Group.

```bash
cccc send "Please do X" --to agent-id
```

### Do my agents see each other's messages?

An agent gets the messages addressed to it. When Codex replies only to you, CCCC does not send that
reply to Claude Code. Forward it, or ask the foreman to collect both answers. In the Web UI you can
read the whole chat.

### A message shows "Delivery failed"?

Open the message's recipients to see why. If the agent kept exiting, CCCC stopped trying after a
few starts. Check the agent's terminal for the error. After fixing it, choose **Retry** on the
original message, or start the agent from **Terminals** with **Launch** or **Launch Agent**. Either
action makes CCCC try to deliver the original message again. You don't need to send a new one.

If the reason says **Pi did not accept this message**, run `pi` on the computer running CCCC
and check your sign-in and model settings. In **Terminals**, choose **Relaunch** for that
agent. Return to **Messages**, select **Delivery failed** on the original message and choose
**Retry**. Relaunching alone does not resend it.

### Agent isn't responding to my messages?

**The work looks done, but the chat has no answer?** Some agents write the result in their own
terminal and stop there. Don't send the job again. Write to the same agent, name the job and ask
only for the outcome: "Is the login fix done? Reply here with the result. Don't redo the work."

For a new message that needs an answer, name the agent and choose **Send + Reply** from the arrow
beside the send button. The message counts the replies to it, and even "Got it" counts. By default,
if the agent is still online and hasn't replied, CCCC reminds it once, about 15 minutes after the
agent accepted the message.

If the message shows [Delivery failed](#a-message-shows-delivery-failed), start there. If nothing
happened at all:

1. Check whether the agent is running. In **Messages**, select its square button above the
   message box to see its status in **Terminals**. If the row is full, look under **+N**.
2. If you sent Mail, [check the Inbox summary](best-practices.md#messages-not-delivered).
   Running `cccc inbox` marks the returned Mail as read for the agent.
3. If a message is waiting for you to confirm a Claude Code prompt or finish Hermes setup,
   select the notice below it to open the terminal. Answer the prompt there. Look under your
   own message first. If another member sent the request, check that message too.
4. Open **! Member error** or the **!** next to the reply count for details. This mark can
   also appear when one member sends work to another in the same Group. It shows the
   recipient's current error. The error may concern a different request.
5. Check the terminal even if there is no mark. Some programs don't report errors to CCCC.
   If you need to restart the agent, check how far the work got first.

### How do read receipts work?

Agents call `cccc_inbox_read` to receive and consume the next ordered batch.
The returned batch boundary is committed cumulatively; bootstrap previews and
Web polling do not consume messages.

## Remote Access

### How do I access CCCC from my phone?

On the computer, open **Settings and more → Open on your phone** and follow the steps. It needs a
CCCC account and gives this computer a fixed HTTPS address.
[Step by step](/guide/getting-started/web#_6-open-cccc-from-your-phone).

Without an account, first make sure you have an **Admin Access Token** in
**Settings > This instance > Web Access**; you sign in with it on the phone. Then use one of these:

- **Tailscale**, when starting CCCC: `cccc --host "$(tailscale ip -4)"`
- **Your own Cloudflare Tunnel**: `cloudflared tunnel --url http://127.0.0.1:8848`

To talk to your agents from a chat app instead, set up an [IM bridge](/guide/im-bridge/).

### Is it safe to expose the Web UI?

Before exposing the Web UI, create an **Admin Access Token** in **Settings > This instance > Web Access** and then sign in with that token.

Use Cloudflare Access or Tailscale for additional security.

## Performance

### How much resources does CCCC use?

- Daemon: Minimal native background service
- Web UI: Standard React app
- Agents: Depends on the runtime

### The ledger file is getting large

Ledger compaction starts a new file and keeps the old one as part of the Group's history.
It does not free up disk space. CCCC stores attachments separately in the Group's
`state/blobs/` directory.

### How do I reduce message latency?

1. Ensure agents are already running
2. Choose the agent it is for instead of sending to everyone
3. Keep the daemon running (don't restart frequently)

## Troubleshooting

### What does a daemon restart keep?

Groups, messages and tasks are kept. With a normal `cccc daemon stop`, agents that CCCC started stop
with the daemon, and CCCC tries to start a running Group's agents again, though a turn that was running
does not continue. `cccc daemon stop --keep-agents`, `cccc update` while CCCC runs with its Web, or
**Update, keep agents running** in the Web (**Keep agents and Group terminals running** for a restart), keeps local managed agents and active turns running across the restart. ChatGPT Dots and Grok Bot Web Model agents run in the provider's cloud: CCCC keeps their saved
connection, but marks unfinished work as unconfirmed during a restart because tool calls back to CCCC can
fail while the daemon is down. Sessions you started yourself always keep running. See
[What a daemon restart keeps](operations.md#what-a-daemon-restart-keeps).

### Why do git worktrees remain after an agent stops? {#why-do-git-worktrees-remain-after-an-actor-stops}

CCCC does not manage worktree cleanup. Agents or custom native launch commands can create worktrees, and stopping an agent does not guarantee the runtime's cleanup flow. See [Git worktrees and long-lived agents](runtimes.md#git-worktrees-and-long-lived-actors) for ownership and manual cleanup steps.

### Daemon won't start

```bash
cccc daemon status  # Check if already running
cccc daemon stop    # Stop existing instance
cccc daemon start   # Start fresh
```

### Port 8848 is unavailable

```bash
cccc --port 9000
```

On Windows, Hyper-V / WSL / WinNAT / HNS can reserve a TCP port even when no
process is listening on it. If `8848` still fails to start and you do not see an
owning PID, check the excluded port ranges:

```powershell
netsh interface ipv4 show excludedportrange protocol=tcp
```

If `8848` falls inside one of those ranges, start CCCC on a different port:

```powershell
cccc web --port 9000
```

### MCP not working

```bash
cccc actor restart <actor_id>  # Each start sets up CCCC's MCP connection again
cccc doctor                    # Check the installation and agent CLIs found in this terminal
```

Restarting sets up MCP again for the built-in CLI runtimes. A `custom` command
needs the configuration that `cccc setup --runtime custom` prints.

### Web UI not loading

1. Check daemon is running: `cccc daemon status`
2. Check the port: http://127.0.0.1:8848/
3. Check browser console for errors
4. Try a different browser

## Concepts

### What is a Working Group?

A working group is like an IM group chat with execution capabilities. It includes:
- An append-only ledger (message history)
- One or more agents
- Optional scopes (project directories)

### What is the Ledger?

The ledger is an append-only event stream that stores all messages, state changes, and decisions. It's the single source of truth for a working group.

### What is MCP?

MCP (Model Context Protocol) is how agents interact with CCCC. It exposes a rich tool surface for messaging, context management, automation, and system control.

### What is a Scope?

A scope is a project directory attached to a working group. Agents work within scopes, and events are attributed to scopes.
