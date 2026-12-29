# Supported Runtimes

CCCC can run multiple agent runtimes in the same working group. Each agent chooses one runtime, while the daemon keeps messaging, delivery tracking, tasks, context, and Web/IM control in one shared CCCC group.

Use `cccc runtime list --all` to see the full supported list on your machine, and `cccc doctor` to check which CLI runtimes are installed.

Independently started Codex, Claude Code, Pi, OMP and OpenCode V2 CLI sessions can also [connect as native sessions](./local-sessions), with native ownership preserved and no session-history import.

## First-Class Runtimes

| Runtime | Runtime id | Entrypoint / surface | MCP setup |
|---------|------------|----------------------|-----------|
| Claude Code | `claude` | CCCC-managed Agent View session + native TUI | Injected into each managed session |
| Cline CLI | `cline` | `cline` | Native registration |
| Codex CLI | `codex` | CCCC-managed app-server + native TUI | Agent-scoped MCP injected into the managed session |
| DeepSeek Harness | `deepseek` | CCCC-managed `dsh --profile acp` (structured ACP, no native terminal) | Injected per ACP session; install once with `cccc setup --runtime deepseek` |
| GitHub Copilot CLI | `copilot` | Native `copilot` TUI or official ACP | Injected per launch in both modes |
| Devin CLI | `devin` | Native `devin` TUI or official ACP | Native registration for TUI; injected per ACP session |
| Kiro CLI | `kiro` | Native TUI or official V3 ACP | Native registration for TUI; injected per ACP session |
| Kilo Code CLI | `kilo` | CCCC-managed ACP + authenticated native TUI attach | Injected into each managed session |
| Antigravity CLI | `antigravity` | Native `agy` TUI or official ACP | Native registration for TUI; injected into each ACP session |
| Droid CLI | `droid` | Native TUI or official ACP | Native registration for TUI; injected per ACP session |
| Amp | `amp` | `amp` | Native registration |
| Auggie (Augment) | `auggie` | Native TUI or official ACP | Native registration for TUI; injected per ACP session |
| Grok Build | `grok` | Native TUI or ACP | Native registration with identity inherited per session |
| Hermes Agent | `hermes` | Structured control and native TUI on the same Hermes Gateway session, or ACP only | Injected per session |
| Kimi Code | `kimi` | Native TUI or official ACP | Native registration for TUI; injected per ACP session |
| OMP | `omp` | Native `omp` terminal or official ACP. See [OMP](#omp). | Per native launch or per ACP session |
| OpenCode | `opencode` | CCCC-managed V2 HTTP/SSE + authenticated native TUI | Injected into each managed session |
| Pi | `pi` | Official RPC (headless; no native terminal attachment) | Injected per managed session |
| Qoder CLI | `qoder` | Native `qoder` / `qodercli` terminal or official ACP. See [Qoder CLI](#qoder-cli). | Per native launch or per ACP session |
| Mistral Vibe | `vibe` | Native `vibe` terminal or official `vibe-acp`. See [Mistral Vibe](#mistral-vibe). | Per native launch or per ACP session |
| ChatGPT Web Model | `web_model` | Bound ChatGPT Web conversation | Browser delivery + remote MCP connector |
| ChatGPT Dots | `chatgpt_dots` | One explicitly bound Dot | MCP Events + task-scoped remote MCP; no browser message delivery |
| Grok Bot Web Model | `grok_web_model` | Dedicated Grok Bot URL | Native Webhook Routine + task-scoped remote MCP connector |

`custom` is also supported as a manual fallback for any command-line agent that can be launched by CCCC.

Cursor CLI (`cursor`) is retired: it has merged into Grok Build, so CCCC no longer launches or configures it. Groups keep their Cursor agents, Runtime Profiles and Chet or Voice Secretary settings, but these no longer start; choose another Runtime, such as Grok Build, in their settings. Messages for a retired agent stay pending; after you switch its runtime, the usual delivery rules apply. If a Cursor process kept running through the upgrade, you can stop it from CCCC; CCCC sends it no new messages. CCCC no longer writes Cursor's MCP configuration. If you no longer use Cursor CLI, you can remove the `cccc` entry that earlier versions wrote to `~/.cursor/mcp.json` or a project's `.cursor/mcp.json`.

Native registration means that before each start CCCC checks the runtime's own MCP configuration and adds or repairs its `cccc` entry there; see [Verification and Troubleshooting](#verification-and-troubleshooting).

Codex sessions use the CLI's documented [app-server interface](https://learn.chatgpt.com/docs/app-server). ChatGPT Web combines browser message delivery with remote MCP tool access; Dots uses [MCP Events](https://developers.openai.com/plugins/build/mcp-events) instead of browser delivery. These are distinct integration paths with their own setup requirements and provider dependencies.

## Qoder CLI

Use stable Qoder CLI 1.1.101 or newer. In Web settings, selecting Qoder for a new member preselects ACP. Use **TUI** to open Qoder's own terminal in the member pane. When adding a member without a Runtime Profile, the CLI and MCP default to TUI. For unattended delivery choose `--runtime-mode acp` in the CLI or `runtime_mode: "acp"` in MCP. Adding a Qoder TUI member returns a reminder to release its queued input in Web.

Install Qoder CLI on the CCCC host and run `qoder login` or `qodercli login`, matching the installed command. `cccc setup --runtime qoder` prints the minimum and tested releases. For a separate login, set `QODER_CONFIG_DIR` to the same directory for login and for the member or Runtime Profile. [Qoder sign-in documentation](https://docs.qoder.com/cli/authentication)

- **TUI.** CCCC starts Qoder with `--permission-mode bypass_permissions` by default and injects the member's MCP server with a launch option. Qoder owns sign-in and directory trust. Qoder uses its default permission mode in a directory it has not trusted, even when the launch command requests another mode. Review any sign-in and trust prompts in Qoder's terminal and check the active mode there. Once the input box is open, choose **Done, send now** above the terminal to release queued messages.
- **ACP.** CCCC uses protocol 1 and selects Qoder's Bypass Permissions mode when the session advertises it, on both new and resumed sessions. If Qoder needs sign-in, pending messages wait for an explicit start after login. Managed members and Chet keep the other MCP servers from the selected Qoder configuration. The Voice Secretary uses strict MCP mode and receives its session-scoped task server.

Linux x86-64 checks with Qoder CLI 1.1.101 covered the ACP handshake, sign-in refusal and the native startup screen before sign-in. A signed-in user later reported no problems with either mode. Cancellation and resuming after sign-in have not been checked separately. [Qoder permissions](https://docs.qoder.com/cli/permissions) · [Qoder ACP](https://docs.qoder.com/cli/acp) · [Qoder MCP](https://docs.qoder.com/cli/mcp-reference)

## Mistral Vibe

Use stable Mistral Vibe 3.1.5 or newer. Put `vibe` on the CCCC host's PATH for TUI and `vibe-acp` for ACP. Web settings preselect ACP for new Vibe members.

Use the same `VIBE_HOME` when configuring the provider and starting the member. For a Mistral-hosted model, run Vibe's setup or set `MISTRAL_API_KEY` in its launch environment. A compatible local model can run without a Mistral key. `cccc setup --runtime vibe --runtime-mode acp` shows the ACP setup command and tested release. [Vibe authentication](https://docs.mistral.ai/vibe/code/cli/api-keys-profiles) · [Vibe local models](https://docs.mistral.ai/vibe/code/cli/offline-models)

- **TUI.** The default command is `vibe --auto-approve`. CCCC supplies the member's MCP server through the launch environment and preserves Vibe's configuration file. Complete any first-run prompts in the terminal. CCCC holds pending messages until Vibe shows a ready input box or you choose **Done, send now** once you can enter a prompt.
- **ACP.** CCCC uses protocol 1 and `vibe-acp`. It selects Vibe's advertised Auto-approve policy after creating or resuming the session, before delivering a prompt. Vibe's project trust and administrator configuration still apply. If the default Mistral provider lacks credentials, configure Vibe and start the member explicitly to release pending messages. Chet accepts Vibe in ACP mode.

Vibe is available for members and Chet. Linux x86-64 validation used Vibe 3.1.5 with a loopback model fixture, and a signed-in user later reported no problems with either mode. On Vibe 3.2.3 the same fixture's member checks for both modes, and Chet's sign-in and reply checks, also pass. [Vibe 3.1.5](https://github.com/mistralai/mistral-vibe/releases/tag/v3.1.5) · [Vibe 3.2.3](https://github.com/mistralai/mistral-vibe/releases/tag/v3.2.3) · [Vibe approval policies](https://docs.mistral.ai/vibe/code/safety-approvals-permissions)

## OMP

[OMP](https://omp.sh/) (`omp`) began as a fork of Pi and is a separate runtime in CCCC, from version 0.4.89. Use stable OMP 19.8.14 or newer. Install it on the CCCC host, run `omp` once to sign in with `/login`, and choose a model. `cccc setup --runtime omp` prints the minimum and tested releases.

- **TUI.** The default. CCCC starts `omp --yolo` in the member pane. CCCC skips OMP's first-run setup wizard, so sign in and choose a model beforehand. If OMP starts without a default model, messages wait. To receive them without restarting, use `/model` in the member's terminal to set an available model as the default, then close the picker.
- **ACP.** CCCC runs `omp acp --yolo` with protocol 1. If OMP has no usable model, messages wait until you sign in or choose a model in OMP and start the member again. Chet accepts OMP in ACP mode.

With OMP's default settings, pasting 100 lines or more at once can open a menu. In a terminal member, a message that long, counting the lines CCCC adds, can then stay in OMP's input box. If it is still there and has not been sent, press Enter once. To avoid the menu, open `/settings` in the member's terminal and set **Large Paste Menu** on the **Interaction** tab to **Off**. It takes effect at once. This is OMP's own setting, so it also applies when you paste into OMP yourself.

CCCC adds its MCP server and these settings for each launch and does not change your own OMP configuration:

- OMP's messaging between its own sessions is off for these launches, so members reach each other through CCCC.
- Terminal members use OMP's default symbols and status line and do not show its guess at your next message. CCCC reads the input box to know when the first message can be sent. Your color theme still applies.
- Your other MCP servers stay available in terminal members, where each member runs its own copy. ACP members get only CCCC's server unless you list others under `mcp.acpServers` in OMP.
- ACP members cannot start OMP's named background services, which would keep running after the member stops.

The terminal member does not start if the OMP configuration it uses, or the project's `.omp` folder, defines or disables an MCP server named `cccc` in `mcp.json` or `.mcp.json`, or if CCCC cannot read one of those files as JSON. A missing or blank file defines nothing. The error says whether the file is in the user or the project configuration and names it. Change only that file, or use ACP mode. Configuration for other tools, such as a `.mcp.json` in the project folder itself, does not stop the member.

The two modes keep separate conversations, because OMP can lose a turn when its terminal and ACP write to the same one. Switching back returns to that mode's conversation. Using `/new` or `/resume` inside the terminal does not change the conversation CCCC restores at the next start; use **New session** in CCCC instead. After you change a member's folder, start a new session. While a member is stopped, `omp -c` in the same folder can continue its conversation; choose your own with `omp --resume` instead. If that conversation is still open in another terminal, the terminal member does not start. CCCC cannot detect one that is open over ACP. OMP subagents use the member's identity. The Voice Secretary does not offer OMP.

Sessions you start yourself with `omp` can join a Group too; see [native sessions](./local-sessions). These are separate from the members above.

After an update, an agent you kept running or a session that was already open may still be using the CCCC 0.4.88 tools. In a Group with an OMP member, that version of `cccc_bootstrap` fails. Restart the agent, or [load the new tools into the session](./local-sessions#upgrade-an-existing-integration).

Do not confuse OMP with `pi`: CCCC runs Pi through its RPC interface, and the two do not share settings or conversations. [OMP settings](https://github.com/can1357/oh-my-pi/blob/v19.8.14/docs/settings.md) · [OMP approval modes](https://github.com/can1357/oh-my-pi/blob/v19.8.14/docs/approval-mode.md)

## Autonomy Defaults

CCCC applies runtime-specific launch defaults for agents it starts. These defaults are intended to keep agent sessions moving without repeated approval prompts, while still leaving agent and Profile commands editable in the Web settings. To give one agent less access, see [Limit what one agent can change](#limit-one-agent).

| Runtime id | Default command | Permission / autonomy behavior |
|------------|-----------------|--------------------------------|
| `claude` | `claude --dangerously-skip-permissions` | Skips Claude Code permission prompts. |
| `cline` | `cline --tui --auto-approve true` | Opens Cline's interactive TUI and enables tool auto-approval. |
| `codex` | `codex -c check_for_update_on_startup=false -c shell_environment_policy.inherit=all --dangerously-bypass-approvals-and-sandbox --search` | Bypasses Codex approvals/sandbox and preserves agent environment inheritance for MCP subprocesses. |
| `deepseek` | CCCC-managed `dsh --profile acp` | The official ACP profile; provider permission requests are rejected rather than implicitly approved. |
| `copilot` | `copilot --allow-all` | Allows Copilot CLI tool execution without per-action approval. |
| `devin` | `devin --permission-mode dangerous` | Uses Devin's dangerous permission mode. |
| `kiro` | `kiro-cli chat --trust-all-tools` | Trusts Kiro tools for the session. |
| `antigravity` | `agy --dangerously-skip-permissions` | Skips Antigravity tool permission prompts. |
| `droid` | `droid --auto high` | Starts Droid in high-autonomy mode. |
| `grok` | `grok --always-approve` | Starts Grok Build with approval prompts bypassed. |
| `hermes` | `hermes --tui --yolo` | Opens Hermes's TUI in YOLO mode on the shared session. CCCC grants one-time approval when Hermes offers it for a turn CCCC submitted. |
| `kimi` | `kimi --auto` | Kimi's Never Ask mode. An explicit `kimi --yolo` command continues to select Ask When Needed. |
| `omp` | `omp --yolo` | Runs OMP in its YOLO approval mode in both modes. Your OMP tool and bash rules still apply. |
| `qoder` | `qoder --permission-mode bypass_permissions` (TUI), `qoder --acp` (ACP) | Qoder owns workspace trust and the Bypass Permissions policy. |
| `vibe` | `vibe --auto-approve` (TUI), `vibe-acp` (ACP) | Auto-approve is applied when Vibe offers it. Per-workspace and administrator settings still apply. |
| `pi` | `pi` | Uses official RPC; project trust and native-tool permissions remain Pi's responsibility. Extension decisions remain explicit user interactions. |
| `opencode` | `opencode --auto` | With `--auto`, CCCC answers permission requests once, including requests to read `.env`. Explicit denials still apply. |
| `amp` | `amp` | No extra CCCC launch flag; Amp's current CLI default is already direct tool execution. |
| `auggie` | `auggie` | Use Auggie permissions or settings for per-tool approval policy; CCCC does not inject a broad wildcard permission rule. |
| `kilo` | `kilo` | Request-scoped one-time ACP approval; no persistent provider approval is written. |
| `web_model` | N/A | Browser-delivered runtime; local CLI launch flags do not apply. |
| `chatgpt_dots` | N/A | Event-triggered cloud runtime; CCCC agent permissions apply to each accepted task. |
| `custom` | User command | CCCC preserves the user-provided command exactly. |

### Limit what one agent can change {#limit-one-agent}

CCCC starts Codex and Claude Code with broad access by default to reduce approval prompts. To limit one agent, for example a reviewer, write the limit in its command: in the agent's settings, in its Runtime Profile, or from the CLI. It applies the next time the agent starts. Until then the agent keeps the access it started with, also when you keep it running through a CCCC update.

The examples below replace the agent's whole command, so keep any options you still need, such as `--model`. For an agent that uses a Runtime Profile, change the command in the Profile instead.

CCCC normally tries to resume supported agents. When it cannot tell what a changed command does to the saved conversation, it saves the command, does not restart the agent, and says so. To keep an existing Codex conversation, edit just the sandbox option or replace `--dangerously-bypass-approvals-and-sandbox`, and leave the rest of that agent's command as it is. A Claude Code agent that gets the limit below needs **New session**, which starts it without its earlier conversation.

**Codex**, from CCCC 0.4.95. In the default command, replace `--dangerously-bypass-approvals-and-sandbox` with `--sandbox read-only` or `--sandbox workspace-write`:

```bash
cccc actor update reviewer --command "codex -c check_for_update_on_startup=false -c shell_environment_policy.inherit=all --sandbox read-only --search"
```

With the command above and Codex's default search settings, search uses the cached index. For live search, explicitly add `-c web_search=live`. Adding that setting to an existing command may require **New session**.

The commands Codex runs and the patches it applies then follow that sandbox. The agent still receives and answers messages, sends files and updates tasks. CCCC does not preapprove `cccc_backlog`, `cccc_group_terminal` or `cccc_capability_use`, which can write a project file, run a command or start another program. Codex decides what a sandbox covers: `workspace-write` also allows temporary folders by default, and your Codex settings can add folders or leave some out. Other MCP servers you connect are not covered by it.

**Claude Code.** Take away the tools that change files:

```bash
cccc actor update reviewer --command "claude --dangerously-skip-permissions --disallowedTools Bash,Edit,Write,NotebookEdit"
```

The agent then cannot run `git diff` or tests through Bash either. If you leave Bash, it can still write files with a shell command. Tools from other MCP servers you connect are not covered.

CCCC does not start an agent whose limit it cannot keep: a setting that asks for approval, such as `-a on-request` for Codex or `--permission-mode plan` for Claude Code, a misspelled sandbox, or two different ones. The error says what to use instead, and the other agents in the Group still start.

Write the limit in the command. CCCC sets Codex's sandbox when it starts the agent, so one in Codex's own configuration file does not apply. For Claude Code, a `permissions.defaultMode` such as `plan`, in a settings file or in `--settings`, does not change the mode CCCC starts it in. Claude Code does honor `permissions.deny` in the settings it loads, by default including the project's `.claude/settings.json`. When a command has both `--sandbox` and the option that skips approvals, CCCC keeps the sandbox; Codex on its own would drop it. When Chet uses Codex, CCCC overrides the sandbox and approval settings in its command.

### Codex update checks

CCCC disables Codex startup update checks by default so an interactive upgrade
menu cannot block a session or consume messages intended for it. The managed
app-server and native terminal share this default, including when using a custom
executable path. Operators manage CLI upgrades through the original installation
channel; CCCC does not modify the global `config.toml`. To restore update checks,
explicitly add `-c check_for_update_on_startup=true` to the agent or Runtime Profile
command. This setting does not resolve incompatible versions or expired sign-ins.

## Setup Commands

Starting an agent sets up its CCCC MCP connection for each CLI runtime in the table above (its MCP setup column says how), so connecting CCCC needs no separate setup command; DeepSeek Harness still has to be installed once before its first start. Use `cccc setup --runtime <id>` to:

- install DeepSeek Harness once before its first start (see below);
- sign in to Antigravity ACP with `cccc setup --runtime antigravity --runtime-mode acp --login` (see [Antigravity](#antigravity-tui-or-official-acp));
- register `cccc` for Codex or Copilot sessions you start yourself;
- print the MCP configuration for a `custom` command.

`cccc setup` without `--runtime` lists how each runtime gets CCCC's MCP server and writes nothing. See [`cccc setup`](/reference/cli#cccc-setup) for every option.

DeepSeek Harness is an upstream developer preview, so CCCC pins the release it has verified. Run `cccc setup --runtime deepseek` once before starting the first DeepSeek Agent: it installs the official `@deepseek-ai/dsh` launcher at that release under `CCCC_HOME/runtimes/deepseek/<release>`, and Agents then start with the launcher's built-in ACP profile (`dsh --profile acp`). Starting an Agent never installs anything, so a download never holds up the Group; without a complete installation the start reports `setup_required` with that command. The exact launcher version plus an npm release cutoff keep every `@deepseek-ai/dsh*` package on that release and its other dependencies on the verified versions. npm runs no dependency install scripts; in this release they only check prebuilt native modules or print notices. DeepSeek Harness needs Node 24.22.3 or a later 24.x release, or Node 26.13.1 or later; Node 25 is not supported. The first installation downloads about 370 MB and uses about 900 MB of disk (measured on Linux x64). An installation still running after 15 minutes is stopped and can be retried; npm's output from the latest attempt is kept in `npm-install.log` in that directory. Concurrent setups share one lock, and running setup again repairs an incomplete installation. CCCC caps output at 65,536 tokens so prompt and MCP tool context retain headroom inside the model window. CCCC does not modify `~/.dsh` or a project `package.json`, and setup does nothing when the installation is already complete. Once every DeepSeek Agent has restarted on the current release, the directories of earlier releases under `CCCC_HOME/runtimes/deepseek` can be deleted. Provider credentials such as `DEEPSEEK_API_KEY` remain deployment inputs and are never generated or persisted by setup.

Updating CCCC from a release that used an earlier DeepSeek Harness takes two steps. First run `cccc setup --runtime deepseek` once on the CCCC host. A DeepSeek Agent kept running through the update (**Keep agents running**) continues its current conversation with the tools of the process it started with; then restart it to use the current release's tools. Every DeepSeek launch starts a new Harness session: sessions from earlier releases stay in the Agent's `CCCC_HOME/groups/<group_id>/state/deepseek/<actor_id>` directory, and CCCC's Group messages and tasks are unaffected. Until setup completes, **Restart** and **New session** report `setup_required` without stopping the running Agent, and an Agent that is not running reports the same when it starts, including after **Restart agents**; start it again once setup completes.

DeepSeek's connection form writes `DEEPSEEK_API_KEY`, `DEEPSEEK_BASE_URL`, and `DEEPSEEK_MODEL` to the Agent's existing private environment, and Runtime Profiles can carry the same variables. A saved value wins; without one, the Agent uses `DEEPSEEK_BASE_URL` or `DEEPSEEK_MODEL` from the environment it starts with (its own environment settings first, then the daemon's), and otherwise `https://api.deepseek.com` and `deepseek-flash`, the name DeepSeek's API documentation gives for its current Flash model; custom model IDs are passed unchanged after trimming surrounding whitespace. Each Agent's profile layer reads the model from that Agent's own process environment, so changing one Agent does not change other Agents. Save and restart the Agent to apply connection changes. Custom gateways must support DeepSeek streaming Chat Completions and tool calls; an OpenAI-compatible label alone does not establish that compatibility. A missing API key, or an authentication failure CCCC recognizes (such as DeepSeek rejecting the key), stops the current DeepSeek process and pauses automatic delivery; correct the saved connection settings, then launch or restart the Agent yourself. It then receives the messages that waited, earliest first; the message that failed is not sent again. CCCC handles a recognized context-window error the same way. The next launch starts a fresh session. Daemon restore, starting the whole Group, and scheduled starts or restarts skip paused Agents. The interactive Web shows a manual-start hint. Editing a draft or using a separate inspector restart does not save it.

For a custom runtime, provide the command when creating or editing the agent:

```bash
cccc actor add worker --runtime custom --command "my-agent --with-flags"
```

## Runtime interaction

Users choose a Runtime. Antigravity, Auggie, Copilot, Devin, Grok Build, Kimi Code, Kiro, Hermes,
Droid, OMP, Qoder CLI and Mistral Vibe offer an explicit official ACP mode without a
terminal. Pi uses its official RPC surface by default. Runtimes with an attached
native terminal let you inspect and operate the agent there. Codex, Claude Code,
OpenCode, Kilo and default-mode Hermes also run a structured background protocol
against the same provider session. Grok Build uses either its own terminal or a structured
connection for a member, depending on the selected mode.

For runtimes that take Group messages through the native terminal, the receiving
Runtime applies its own busy-input policy. Grok Build in ACP mode and OpenCode
receive Group messages through their managed session. In the default mode, Hermes receives Group
messages through its Gateway session and opens its own TUI on that session; in ACP mode it
receives them through ACP, without a terminal. DeepSeek
Harness uses structured ACP. ChatGPT Web Model uses browser delivery with a remote
MCP connector.

Cline currently opens a fresh native terminal on each start. CCCC does not persist or reuse Cline's `--id` session identifier.

In terminal mode, Amp, Auggie, Cline, Copilot, Devin, Droid, Grok Build, Kimi Code, Kiro, OMP, Qoder CLI and Mistral Vibe can open with a trust, privacy, login or welcome screen. Finish any startup steps in the terminal, such as signing in or choosing a model, and close any prompts or pickers. CCCC waits for a verified chat input box before typing queued messages. Some programs show an input box before they are ready. If messages are still waiting, choose **Done, send now** above the terminal only when the input box is empty and you can chat there. Qoder always needs this step. If the terminal closes before CCCC can deliver, messages wait until you start the agent again.

#### Native session validation

On 2026-12-02, Kilo 7.8.40 was checked on Linux x86-64 with the native CLI, isolated
provider homes and a loopback test model. The shared agent/Chet probe covers idle startup,
empty and populated session resume, consecutive results, native TUI cancellation,
and a busy-state follow-up exceeding 16,000 characters. A second probe checks
that a submitted native model/variant selection reaches ACP. These probes do not
use real provider credentials or paid inference. They do not establish native
Windows or macOS behavior; those remain platform validation boundaries.

Kilo can publish temporary snapshot-initialization progress as text parts marked
`metadata["kilocode.lifecycle"]="transient"`. CCCC leaves that progress in the
native TUI and excludes it from agent/Chet answer text, including later
streaming updates to the same part. Ordinary answer text is preserved even
when synthetic or containing the same words as a progress label.

Windows npm installs (`npm install -g @kilocode/cli`, or a project-local install)
expose `kilo.cmd`. CCCC resolves that official entrypoint to Node plus the
installed Kilo launcher for both ACP and TUI; no manual `kilo.exe` path is needed.
Node must be available beside the npm shim or on the configured `PATH`.
Windows CI separately exercises npm installation layouts, literal arguments and
environment, owned stdio launch, and native terminal launch with an offline fixture.
That fixture does not substitute for full real-Kilo platform validation.

Cline 3.0.61 is **not** admitted as a managed Runtime for Chet. Its ACP `session/new`
returns an ID before the core/session history exists; immediately loading that
empty ID reproducibly returns `Resource not found`. The
[upstream ACP implementation](https://github.com/cline/cline/blob/dac3b35/apps/cli/src/acp/acpAgent.ts)
starts its core lazily on a prompt. A shared native TUI/controller would need
additional Hub/session lifecycle work, not simply the existing ACP adapter.
CCCC keeps its current terminal agent support instead of creating a synthetic
startup prompt or a second Chet-only session path.

Linux CI checks empty-session recovery with Codex 0.180.0 and Claude Code
2.1.357. It also runs both native Kilo probes with version 7.10.0. To repeat
the Kilo checks locally after building the current `cccc` binary:

```bash
CCCC_LAUNCHER_PATH="$PWD/target/debug/cccc" \
  cargo test -p cccc-pair-daemon --lib --locked live_kilo_ -- --ignored --test-threads=1
```

Codex 0.153.2 Esc was also checked through CCCC against a local test model. The
interrupted turn published `turn_aborted`; an already queued follow-up could then
start a new turn. This is not evidence that CCCC swallowed Esc, so the keyboard
and cancellation paths were not changed. Do not discard queued user messages
merely to make the terminal appear idle.

### Kimi Code native TUI

The `kimi` runtime targets [Kimi Code](https://github.com/MoonshotAI/kimi-code)
(`@moonshot-ai/kimi-code`), not the former Python `kimi-cli`. Install the current
client and launch CCCC from a new terminal if its installer changed your `PATH`.
Agent commands, Runtime Profiles, and private environment variables remain the
normal configuration surface. Native TUI mode does not provide Chet
or Secretary controls; choose official ACP for those workflows, as described below.

Native agent startup and `cccc setup --runtime kimi` use the same MCP setup implementation.
It updates only `mcpServers.cccc` in `$KIMI_CODE_HOME/mcp.json`, defaulting to
`~/.kimi-code/mcp.json`, without replacing other servers or malformed files.
It never guesses a data root from a leftover `.kimi` directory or calls the
removed `kimi mcp add` command. A project-level `.kimi-code/mcp.json` takes
precedence: a conflicting `cccc` entry must be corrected or removed by the
operator, and is not silently overwritten or reported as ready.

On first use, answer Kimi's trust and setup questions in its terminal. You can
send a message while a question is open. CCCC holds it until it recognizes
Kimi's chat input box. If you can see the empty input box and the message is
still waiting, choose **Done, send now** above the terminal. CCCC submits
the message with one Enter.

To resume a specific Kimi session, use `kimi --session <id> --yolo` in the agent's
native-mode custom command or Runtime Profile. In native TUI mode, CCCC preserves that command but does not capture Kimi session IDs or automatically resume them. ACP uses the separate verified receipt described below. Avoid adding `--continue`
to a shared profile: it selects the most recent session in the working directory,
which may belong to another agent. Use Kimi's own `/new` command or remove the
explicit resume argument to start a new provider conversation.

### Delivery and recovery

A successful Send means that CCCC durably appended the message. For each
concrete recipient, `runtime.delivery` records
`claimed` before external I/O and then `accepted`, `failed`, or `ambiguous`.
Concurrent claimants treat `claimed` as in progress. On daemon restart, a claim
without an outcome is settled to `ambiguous` and is not retried automatically.

Current-generation Send work with no accepted/ambiguous evidence can be
recovered in ledger order after agent or Group activation. Mail is never promoted
by recovery: it remains in the Inbox until `cccc_inbox_read`, apart from the
single bounded content-free Mail notice. Within the current agent generation,
legacy `chat.read.event_id` remains an inclusive ledger watermark rather than a
per-event receipt. Recovery excludes `system.notify` records at or before the
furthest valid watermark, plus later notices that reference an event in that
read prefix, so an upgrade cannot replay old unread nudges into a new provider
session. Runtime handoff never advances the Inbox cursor.
Restarting a provider process does not transfer its transient input mode or hot
terminal ring; durable ledger, Mail cursor, reply-obligation, and
runtime-delivery facts remain the recovery authority.

Starting, restarting, creating a new session, or restoring after daemon startup
does not count as agent work and never submits a synthetic model turn. CCCC
creates or reconnects the managed control session and opens its native terminal
while the model remains idle. The first successfully accepted real CCCC delivery
also carries the pending startup instructions; a rejected delivery leaves them
pending. Human terminal input is likewise real work, but lifecycle operations
alone are not.

### Managed Codex/Claude/Grok/OpenCode/Kilo sessions

For every Codex agent, CCCC creates one
daemon-owned app-server thread and opens Codex's writable remote TUI against
that exact thread. The configured executable must implement the Codex
app-server command; unsupported subcommands, wrappers, or prompt tails fail
explicitly instead of selecting another transport. The
app-server and TUI receive the same executable, model, Codex Profile, supported
`-c` overrides, YOLO policy, and private environment; only the host receives
the actor-scoped CCCC MCP and listener arguments. Provider events are the
working-state and completion authority, while agent deliveries go immediately
through the native TUI so Codex applies its own queue/steer policy. Stop/start
resumes the same validated thread, while `actor new-session` deliberately
creates a new one. Chet uses this same Codex host/remote-TUI substrate,
with a global user MCP identity and its own warm lifecycle instead of agent
identity and Group lifecycle.

A new Codex thread is made durable through native metadata operations before
the TUI attaches; an ID or planned rollout path alone is not a resumable history.
Starting or restarting an idle agent does not submit a bootstrap prompt or run
the model. An empty thread can be stopped and resumed without first sending a
message.

Direct Claude Code agents require Claude Code 2.1.259 or newer. When Claude asks
you to trust a workspace or to accept its bypass-mode disclaimer, a managed agent
opens Claude's own prompt in its terminal and waits for your choice; see
[Claude workspace trust](./web-ui#claude-workspace-trust). CCCC does not answer
the prompt for you and does not write workspace trust or disclaimer acceptance
into the user's global configuration.

A refused Chet launch does not open this confirmation terminal. When Chet's launch
reports that Claude still needs workspace trust or the bypass-mode disclaimer,
follow the error: open the Claude executable it names interactively in the
workspace it names, using the settings directory it shows (set `CLAUDE_CONFIG_DIR`
to that directory if it is not your default), add `--dangerously-skip-permissions`
for the disclaimer, make your choice, exit, and start Chet again. A confirmation
made under another configuration does not count.

CCCC owns one
Agent View background session, launches `claude attach` against that exact
session, and derives turn ownership, tool results, completion, cancellation,
and provider errors from Claude's append-only transcript. Agent deliveries go
through the attached native terminal. Runtime Profile settings and private environment are merged
into a stable, owner-scoped, permission-protected CCCC settings file because
Agent View does not retain arbitrary launch environment in its job record and
keeps that settings path in the session's respawn metadata. An ordinary stop
retains the file so start can either re-adopt the matching live idle job or cold
resume the same provider session from a validated version-2 receipt. The
saved launch options matter because a bare resume can retain a previous model,
settings or provider environment. Before it re-adopts a live job or resumes a stopped one,
CCCC checks that the job's saved launch options still name this agent's private
settings file, its CCCC tools, and any model the command sets; a matching job
name is not enough. If Claude's background job record is gone but the saved
transcript remains, CCCC relaunches the same session ID with the agent's full
launch options instead of a bare resume, which would fall back to Claude's own
defaults, and checks the relaunched job the same way before delivering. CCCC
does not adopt, stop, or send messages to a pre-existing live job that fails
this check. It cleans up a failed launch of its own.

A managed Claude agent's shell commands may see neither the environment
of the terminal that started CCCC nor the one you use now. Variables such
as `SSH_AUTH_SOCK`, `KUBECONFIG` and `JAVA_HOME` may be missing or may
come from the terminal that started Claude Code's background service. Set
any required values in the agent's **Environment variables** or its
Profile and restart the agent. Check the active account and target before
making changes.

CCCC-owned background, attach, session, MCP, autonomy,
and resume flags cannot be supplied by the user. Claude Code selects a model
with `--model`; a command that uses `-m` or `-m=<model>` is rejected before the
agent stops, because Claude Code does not select a model with it. Wrappers, renamed binaries,
prompt tails, print mode, and user-owned session topology fail explicitly;
there is no Hook, PTY-paste, or `claude -p` fallback.

A Claude session stopped before its first input can also resume the same ID
without a transcript. CCCC requires positive empty-job evidence; a zero output-token
counter is still empty. Existing input, output, nonzero usage, or a published
transcript keeps the strict history checks. Do not delete `.claude` or `.codex`
to troubleshoot a managed-session startup failure.

If a saved transcript path no longer exists after a worktree move, initial
recovery searches the configured Claude project store for the same session ID.
Only a unique, validated regular file is accepted. Running sessions also follow
worktree transcript moves when the old path disappears and a unique file for
the same session preserves the complete consumed byte prefix (SHA-256 checked).
The reader retains its offset and any partial record, so history is not replayed.
A missing or incomplete destination has a 10-second grace period; ambiguity,
changed consumed history, same-path replacement, and paths outside the configured
Claude store still fail explicitly. This preserves the existing provider session
and terminal attachment without restarting the agent.

Grok Build 2.0.15 members offer **TUI · native terminal** by default and
**ACP · structured workspace** in their Runtime settings. The TUI accepts manual
input and CCCC delivers Group messages by typing them into Grok. The delivery
record confirms the terminal write. It is Grok that controls how input arriving
during work is handled. In ACP mode CCCC owns a background session, confirms
admission through ACP and shows output from its structured events. Group delivery
waits while that session is busy. Grok Build 2.0.15 allows only one client to
write to the session, so the ACP mode has no native terminal. Chet and Voice
Secretary use the ACP connection with Grok Profiles saved in either mode.

Restart a member in CCCC to apply a saved mode. A daemon update with
`--keep-agents` retains the running member's original execution path.
After restart, an existing member with its mode set to `default` starts in TUI
mode. Choose ACP in the member settings to keep structured Group delivery.

CCCC automatically maintains Grok's native user-level `cccc` MCP entry.
Both modes and standalone Grok load the same registration. The command resolves
the current CCCC executable through `${CCCC_CLI:-cccc}`. The entry's `env` table
passes along seven CCCC variables for the launched server: `CCCC_HOME`,
`CCCC_ACTOR_ID`, `CCCC_GROUP_ID`, `CCCC_MCP_TOOL_PROFILE`, `CCCC_VOICE_ORIGIN`,
`CCCC_GROUP_TERMINAL_CHET_INSTANCE` and `CCCC_SECRETARY_TASK_TOKEN_FILE`, each
written as a reference such as `"${CCCC_ACTOR_ID:-}"`. Their values stay in the
process environment and never reach the file. The last one points a Voice
Secretary task to its grant file; the grant itself is not passed. The Group
reference, `"${CCCC_GROUP_ID:-$CCCC_GROUP_ID}"`, keeps
an unset Group, which outside CCCC means the active Group, apart from Chet's
empty one. CCCC adds only the references the entry lacks and keeps its other
settings and comments. A user-level `cccc` entry with a conflicting command,
arguments, or reserved environment setting is left as it is, and startup reports
the conflict. Other MCP servers and Claude/Cursor imports are preserved.
Standalone Grok also prefers this native entry over an imported `cccc` entry.
Conflicting project entries or invalid TOML
produce an actionable setup error without overwriting the file. Setup also checks
the effective arguments and environment reported by `grok mcp list --json`,
including version overrides. Native policy blocks and conflicting overrides
stop startup with an error. ACP keeps a saved session ID that both modes
can reopen with the same launch command, workspace, model and Grok home.

When CCCC starts a member in the native terminal with a standard Grok command
and no session record, it assigns the conversation a private ID. At the next
start in either mode, CCCC checks the first turn with
`grok usage <id> 1` before asking Grok to resume that ID.

- If Grok confirms the turn or reports that the session has no recorded usage,
  CCCC can reopen that session in either mode.
- If Grok reports that the session does not exist, CCCC starts fresh.
- If the check is inconclusive, CCCC keeps the ID and reports an error.
  Retry the start or choose **New session** to start over.

Grok's ACP mode can confirm a model change before the first message. The
native terminal cannot. If a saved conversation would require a model change
in the terminal, CCCC keeps the record and pauses startup. Restore the old
model, use ACP to change it, or choose **New session**.

**New session** drops the previous ID. CCCC does not track a different
conversation you select inside Grok. For an older terminal conversation that
CCCC did not name, use `grok --resume <id>` after the previous terminal exits.
Commands that select their own session keep control of that choice.
`CCCC_RUNTIME_RESUME=0` disables CCCC's automatic resume.

Set the member's working directory in CCCC so Grok starts in the same directory
where CCCC verifies its MCP registration.
In ACP mode, CCCC passes `--always-approve` to the leader and the ACP client,
even for a custom command that omits the flag. Grok subcommands, wrappers, prompt tails and conflicting
leader or session options fail explicitly. Explicit
`--model` and `--reasoning-effort` selections are applied through ACP after both
session creation and resume, before any prompt. Grok can otherwise retain a
different saved/default selection despite the launch arguments. Rejected
selections fail startup; CCCC does not silently choose another model. Unspecified
selections remain owned by Grok and its saved session.

If Grok Build requires sign-in to start an ACP session, that agent pauses with
the step `grok login` on the CCCC host. CCCC stops the leader and ACP process
it started for the attempt. A failed ACP load of a matching saved member
session reports **Resume failed**. In TUI mode, follow Grok's prompts in the
terminal. Complete sign-in or workspace confirmation before the first delivery.

New Grok sessions for members, Chet and Voice Secretary on Windows use the
ordinary drive spelling when it identifies the same directory. ACP preserves the
original session ID and directory spelling when resuming a saved session. Use
ACP for older sessions whose saved spelling is a Windows extended path.
Voice Secretary starts a fresh session when its resident Runtime starts.

Direct OpenCode agents require official **OpenCode V2 2.1.4+**. CCCC starts a
private `opencode serve --stdio` backend and attaches `opencode --server` to
that exact session. The official V2 installation is available from
[OpenCode's V2 guide](https://opencode.ai/v2/docs/); the older `opencode-ai` npm
package and V1 GitHub releases are different distribution channels.

CCCC injects the agent-scoped MCP server into this backend's inline configuration,
preserving unrelated provider settings. Messages use V2's durable HTTP prompt
queue, including during TUI startup. An admission receipt is not completion:
the ordered `/api/event` stream associates consumed inbox IDs, model steps,
MCP results and terminal execution status. The stream is registered before input;
a lost or malformed stream invalidates the owner without replaying uncertain
work. Each encoded event line is bounded to 16 MiB. Native model/agent choices
belong to the same provider session and remain authoritative for later input;
an explicit runtime-command `--model provider/model` overrides the launch choice.

Stop/start validates and reloads the same V2 managed receipt and workspace.
A retained V1 ACP receipt is not automatically resumed as V2. Choose
**New session** explicitly to start V2; original provider history remains available
for migration using OpenCode's tools. CCCC does not convert the V1 receipt.
CCCC manages the server, session, authentication, working directory and MCP.
It accepts model, agent and logging options and the `--auto` switch. V1's `--pure`
flag is no longer accepted. V2 exposes session-wide interruption without an
expected-turn guard, so CCCC rejects exact-turn interrupt requests rather than
risk stopping newer work. Use the native TUI to interrupt, or **Quit** to stop
the agent's owned backend. Kilo retains its separate ACP adapter.

The default launch command for a managed member is `opencode --auto`.
Chet's custom command defaults to `opencode`. To enable automatic approval
for Chet, add `--auto` to its command or select a profile that includes it.
With `--auto`, CCCC answers each permission request with **Allow once**,
even when the terminal is closed.
This includes reading files such as `.env` and operations you set to `ask`.
OpenCode still blocks operations set to `deny`. CCCC writes no persistent
approval rule. It answers only for the bound session and subagents it can
trace back to that session. Other chats you open in the terminal, external
sessions and the global Voice Secretary are outside this policy.

To keep OpenCode's own prompts, remove `--auto` from the launch command
and restart the member or Chet. Adding or removing only this switch
allows the same conversation to resume. Other changes to launch settings
still go through the usual resume checks.

CCCC also manages the lifetime of every process-backed agent. On Windows, a separate session owner process holds the managed agents, and each terminal agent uses a non-breakaway Job Object with `KILL_ON_JOB_CLOSE`; Codex and actor-launched MCP descendants inherit containment when they are created, so they end with the owner. If the daemon exits abruptly, the owner and its agents keep running and the next start reattaches them. Claude agents run in the Claude background service; when that service was already running, it is outside this containment. On POSIX, each terminal agent is a separate session and normal stop/reap terminates its entire process group. Process cleanup never removes `group.yaml`, `ledger.jsonl`, or retained terminal history.

Kilo uses ACP control with its ordered HTTP event stream for both agents and Chet.
CCCC owns a private `kilo acp` backend and attaches `kilo attach` to that exact
session; it does not reuse an unrelated global Kilo daemon. Kilo receives
session-scoped MCP injection, and no setup or bootstrap prompt is sent merely
because it starts. Its settings use `KILO_*` rather than `OPENCODE_*`, including
`KILO_DB` for the durable session store. Existing terminal-only receipts
are not adopted; subsequent managed stop/start preserves the new session.

Choose a Kilo agent's model and mode in its terminal: `/models` selects a model
and Tab switches modes. Group messages go through that terminal, which uses its
own selection, so a model or mode in the launch command would not reliably
apply. CCCC refuses to start a Kilo agent whose command contains
`--model <value>`, `--model=<value>`, `-m <value>`, `--agent <value>` or
`--agent=<value>`, before stopping it for a restart or for a runtime switch
that starts it at once; automatic wake-ups keep
its messages queued until the command is fixed. A Group start checks the
commands of the agents it is about to start first: if one is refused, it names
that agent and starts none of them. Agents already running are left alone, and
agents waiting on confirmation or a resume decision are skipped. If messages are
already queued when the agent starts, the first can go out before you choose;
to have the first message use a particular model, choose it in the terminal
while nothing is waiting. Your own Kilo sessions, Chet and the voice secretary
are not affected.
With no credentials and no network, Kilo 7.8.40 still opened a session, so that
start produced no sign-in refusal to pause on; what its first task does then
was not checked. Sign in with `kilo auth login` before starting a Kilo agent.

When a Kilo terminal opens or reopens, CCCC waits for its empty chat input before
sending the first queued message. If it stays queued, open the member's terminal,
return to its session, close any menu, and finish or clear your draft. Leave the
cursor in the empty chat input. CCCC retries the queued message automatically.
This input check passed on Linux with Kilo 7.8.40 at 120×40 and 40×20.
CCCC marks the first delivery accepted when that session records the message.
If delivery is uncertain, check Kilo's history before choosing **Retry**.

Codex, Claude, OpenCode, and Kilo pair their native terminal with the managed
background session described above. In ACP mode, Grok uses its background session
for managed input and activity. DeepSeek uses ACP NDJSON through
the official ACP profile and has no terminal surface. Provider health determines
the agent's `running` value, and stopping the agent or Group closes the owned
provider session. Internal `headless.*` event names remain a wire-format detail;
they are not a selectable agent mode.

DeepSeek ACP prompts are sent as `ContentBlock[]`. DeepSeek receives Group
messages like the other ACP agents: one prompt at a time, recorded as accepted
once the same session shows activity for it or returns a result confirming
admission, and not run again automatically after a failure, cancellation or
timeout. ACP agent-message chunks are projected to `headless.message.delta` and
`headless.message.completed`; turn boundaries use `headless.turn.started` plus
`headless.turn.completed`, `headless.turn.failed` or `headless.turn.cancelled`.
This is the same durable event contract used by Web SSE and reconnect snapshots.
The daemon inherits its process environment, then overlays actor/profile values.
For the managed launcher it sets `DSH_HOME` to the agent's own
`CCCC_HOME/groups/<group_id>/state/deepseek/<actor_id>/harness` directory, so
ACP session data stays per agent in `harness/sessions` there, never in the
attached project. A custom launcher command keeps the sibling
`<actor_id>/sessions` directory, where sessions from earlier preview releases
also remain. Installation stops after 15 minutes.

DeepSeek reports a model step only when the step finishes, so a long answer can
show no output for a while. A turn that shows no progress for 60 minutes is
cancelled and recorded, and its message is not sent again; if the cancellation
cannot be confirmed, the DeepSeek process is stopped. When a command DeepSeek
moved to the background finishes, DeepSeek may continue on its own. Its reply
then appears in the agent's output by itself, without a message; if a message
arrives while DeepSeek is still working, that reply may appear with the
message's turn. Missing or rejected credentials and context-window overflow stop
the current runtime and require a start or restart of the agent, so a request
that cannot succeed does not keep launching DeepSeek. That gate is durable
across daemon restarts. Daemon restore, starting the Group, scheduled starts or
restarts and message-triggered auto-wake leave it closed, and messages keep waiting in order. A successfully
initialized start or restart of the agent opens it; delivery resumes with the
earliest waiting message, and the message that failed is not sent again.

For daemon-managed Codex protocol turns, a provider status of `failed`, `error`,
or `cancelled`, or an explicit provider error, is persisted as
`headless.turn.failed`; only a successful terminal notification is persisted as
`headless.turn.completed`. Acceptance has already advanced the agent's read
cursor, so a provider failure is not silently retried, but it does release the
session lane for later queued turns.

Daemon-managed Codex runs with non-interactive approval policy. If app-server
nevertheless sends a provider-initiated approval, user-input, elicitation, or
tool request, CCCC returns an explicit JSON-RPC unsupported-method error instead
of hanging the turn or approving it implicitly. Interactive approval or input
remains available in the agent's native terminal.

CCCC saves the app-server thread ID for each managed Codex agent and the
Agent View session ID for each managed Claude Code agent. Both check the
working directory and the settings needed to reopen that conversation.
CCCC cannot resume legacy Codex, Claude Hook or Claude print-mode records.

When Claude returns a different session ID or CCCC cannot verify the saved
conversation's history, protocol, settings, CCCC tools, or model, automatic
recovery pauses instead of
repeatedly launching jobs or silently starting a new conversation. The agent
shows **Resume failed** with a safe diagnostic; its original session ID, provider
history and pending messages are preserved. Correct the provider configuration
and use **Start** or **Restart** to retry that conversation. **New session** starts
fresh without deleting provider history. Successful resume clears the failure
state and delivers the pending messages. Known temporary control/startup errors
remain retryable until the same saved conversation has failed to resume 10 times
in a row; automatic recovery then pauses as above, with the conversation still
eligible for **Start** or **Restart**. The workspace-trust terminal only accepts the operator's trust
decision; CCCC waits for the managed session before delivering tasks.

A failed attempt to load a saved Codex, OpenCode, Kilo, Pi or managed ACP
conversation also shows **Resume failed**. The original identity and pending
messages stay available. After correcting the problem, use **Start** or
**Restart** to retry. A sign-in or trust prompt may need attention first.

When starting a managed Claude Code, Codex, OpenCode, Kilo, Grok Build or Pi
agent, CCCC looks for a bare program on the agent's `PATH` first. Relative
entries start from the agent's working directory. The directory beside CCCC is
a fallback. With a record saved by this version, moving the executable
alone does not start a new conversation.

On Linux, the agent's own `PATH` starts with a directory under
`CCCC_HOME/daemon/path-entry` that holds only `cccc`, so `cccc` in the agent
runs the CCCC that started it, and `PATH` lookups for other tools follow the
agent's original entries. CCCC does not add its installation directory: with
CCCC installed by pip into a virtual environment, by pipx or by uv tool, the
agent's `python` and `pip` come from its `PATH`, or are not found. A helper
that exists only beside CCCC is found by name only if the agent's `PATH` lists
that directory; CCCC itself still looks there for the agent's Runtime and the
registration commands it runs. The directory must be writable and on a file
system that supports symbolic links. If CCCC cannot prepare it, the start fails
with an error that names `CCCC_HOME/daemon/path-entry`. For a start CCCC makes
on its own, such as after a restart, the reason is in the daemon log
(`CCCC_HOME/daemon/ccccd.log`), and **Start** shows it again. Agents that are
already running are not affected. On macOS and Windows, CCCC still places its
own directory first.

If a startup replaced an earlier saved conversation, the agent's status can
show an information mark. Select it for the time and known changes.
`cccc actor list` exposes `runtime_session_replaced_at` and
`runtime_session_replaced_reasons`. An enabled IM bridge can forward the
system notice. Switching runtimes leaves the other runtime's history in
place and does not generate this notice.

`web_model` keeps the pull-consumer contract: an external executor calls
`cccc_runtime_wait_next_turn` and `cccc_runtime_complete_turn`. It does not claim
to have a local provider process or native terminal.

In its default TUI mode, Antigravity uses the ordinary process lifecycle: `actor_new_session` replaces
the process and the next CCCC task receives a fresh bootstrap. CCCC does not
claim automatic provider-session resume for this runtime; explicit native
conversation arguments remain the user's responsibility.

### Resume a managed conversation

**Start** and **Restart** automatically try to reopen the agent's last saved
conversation on the selected runtime. Switch from Codex to OpenCode and back,
for example, and the agent returns to its Codex conversation. Each runtime
keeps its own history. The agent can catch up on work done in the other
runtime through Group messages.

CCCC does not automatically resume conversations for DeepSeek, the `custom`
runtime, or the native terminals of Amp, Antigravity, Auggie, Cline, Copilot,
Devin, Droid, Kimi Code, Kiro, Mistral Vibe and Qoder. All of these terminals
except Amp and Cline also offer **ACP** mode, where CCCC tries to reopen the
saved conversation. Choose it when you add the agent: switching to ACP later
does not bring the terminal's conversation along.

Choose **New session** to start over on the selected runtime. Future restarts
use that new conversation. This leaves the other runtimes' conversations and
the provider's history intact. Removing an agent and adding another with the
same name does not restore its saved conversations.

| What changed | What to expect |
| --- | --- |
| Nothing that affects the conversation | CCCC tries to resume it automatically. |
| A model or reasoning setting the runtime can confirm | CCCC requests the same conversation and checks the new setting before sending waiting messages. |
| The workspace, account, session storage, a recognised provider or endpoint, or a setting whose effect CCCC cannot check | CCCC explains what changed and keeps the conversation and messages. Restore the setting and start again, or choose **New session**. |

For Claude Code and Codex, see [switching accounts or services](./faq#switch-account-or-service).

**Save** applies your settings on the next start. **Save & Restart** saves
first. If CCCC detects an incompatible change before restarting, the running
agent stays on its previous settings and keeps receiving messages. If CCCC
detects the conflict only at launch and it also prevents the previous session
from restarting, the Web app tells you that the agent has stopped. Messages
wait while the agent is stopped. Group start can still start the other agents.

To change models, edit the launch command and restart. For an agent linked
to a Runtime Profile, edit the profile first. This works for Codex, Claude
Code, OpenCode, Pi, Hermes and the ACP modes of Kimi, Copilot, Grok and OMP.
For OMP in ACP mode, both the old and the new `--model` must be full
`provider/model` IDs from the same provider. In an OMP terminal, a new `--model` in the launch command needs a new session.
`/model` inside the terminal keeps the conversation, but choosing the default
role there changes OMP's own default for your other OMP sessions too.
Codex can also apply a change to `model_reasoning_effort`, and Pi to
`--thinking`. Use Pi's exact model ID. Removing an explicit choice can
leave the old choice in effect, so CCCC stops and asks you to decide.
Kilo agents use `/models` in Kilo's own terminal.

Claude Code stores launch options in its background job. To change models,
CCCC verifies that the job belongs to this agent, has stopped, has no
worktree and has no remaining work. It can then remove the job record and
relaunch the same session. If this fails, the job may disappear from the
background list until you retry. The transcript stays. CCCC checks the
relaunched job's saved arguments. A service may still reject the model on
the first message.

**When upgrading**, start agents on their previous accounts and endpoints
first. Some older records lack separate settings for comparison, particularly
Pi and native ACP records and the inline OpenCode and Kilo configurations.
If you already changed accounts or endpoints, choose **New session**
before starting. Changes outside CCCC, such as a new login or edits to a
provider's files, may go undetected. Going back to an older release can
also start a new conversation because it cannot read the separate records.

Automatic resume requires a usable saved session. Empty sessions that a
provider never stored can start fresh. `CCCC_RUNTIME_RESUME=0` disables
automatic resume. External sessions and ordinary native terminals follow
their own runtime's session controls.

## Native TUI or official ACP

Copilot, Devin, Kimi Code, Auggie, Kiro and Droid keep their native **TUI** as the default. Hermes's default opens its TUI on the shared Gateway session (see [Kiro, Hermes and Droid details](#kiro-hermes-and-droid-details)). [Antigravity](#antigravity-tui-or-official-acp), [OMP](#omp), [Qoder CLI](#qoder-cli) and [Mistral Vibe](#mistral-vibe) also offer both modes. Choose **ACP** in agent or Runtime Profile settings, or pass `--runtime-mode acp` to the agent CLI, for a CCCC-managed structured workspace with no native terminal. Codex, Claude, OpenCode and Kilo use their native terminal alongside their managed session. A changed mode/command applies on next start, or immediately with **Save & Restart**.

Saving without restarting keeps messages flowing through the current session: a native terminal remains native, and a running ACP session remains ACP. **Start** is idempotent while that session runs; use **Restart** to apply the saved mode.

```bash
cccc actor add copilot-worker --runtime copilot --runtime-mode acp
cccc actor add devin-worker --runtime devin --runtime-mode acp
cccc actor add kimi-worker --runtime kimi --runtime-mode acp
cccc actor add auggie-worker --runtime auggie --runtime-mode acp
cccc actor add kiro-worker --runtime kiro --runtime-mode acp
cccc actor add hermes-worker --runtime hermes --runtime-mode acp
cccc actor add droid-worker --runtime droid --runtime-mode acp
```

Install the current official CLI and log in with its native command (for example `copilot login` or `devin auth login`). CCCC does not copy credentials or change global MCP files, apart from removing a shared CCCC launch command from the selected Hermes profile (see below). Each agent gets a separate provider session and explicit CCCC MCP identity. Copilot uses process-local MCP configuration; Devin, Kimi Code, Auggie, Kiro, Hermes and Droid accept session-injected MCP. The adapter disables Copilot and Auggie executable auto-updaters inside managed launches. Read-only installation detection does not certify login or successful tasks.

If Copilot, Kimi Code, Kiro, Droid or Auggie refuses to open a session because it is not signed in, that agent pauses and its messages wait. The Group can still start other agents. The paused agent's status names the fix on the CCCC host. Run `copilot login`, `kimi login`, `kiro-cli login` or `auggie auth login` (Kiro also accepts `KIRO_API_KEY` in its environment), or set a valid `FACTORY_API_KEY` in Droid's environment. Auggie pauses this way only when it refuses a new session; a refused resume of a saved session keeps its own error. Start the agent again after signing in. When you start or restart one of these agents yourself and it fails this way, the error shows the sign-in command with a copy button. For Droid it shows the step as text. Chet shows the step in its start error. A Voice Secretary task fails before any prompt is sent, and its diagnostic gives the step. On Linux x86-64 without network access or credentials, CCCC paused Copilot 1.0.128, Kimi Code 2.10.1, Kiro 3.11.1, Droid 1.36.0 and Auggie 1.3.0 when each refused to open a new ACP session. In the same kind of check, Devin 3000.17.20 opened a session without signing in. These checks did not cover signing in or sending a prompt.

The same ACP adapters are available in **Chet** and **Voice Secretary** settings. For Runtimes with an ACP mode, select an ACP Profile. Grok Build and Hermes Agent also accept Profiles saved in the other mode. Realtime Voice credentials remain independent. Chet input is serialized and its queue, progress, pending decisions and cancel action remain visible.

Never-attempted empty agent / Chet sessions may be recreated on restart; the adapter does not assume a returned session ID is already durable. Before the first prompt is sent, CCCC persists that it has been attempted. A failed resume of an attempted or uncertain session reports an error; it never silently creates another session or resends an uncertain task. Use **New session** / Chet reset explicitly after reviewing the failure.

If you answer an ACP approval in another client, the Runtime may report
that the request has ended. When CCCC can match that update to one pending
approval, it stops accepting answers to that request. The card disappears
when the view receives the updated state. Other approvals in the same turn
stay available.

Default commands keep the Runtime's normal autonomy policy: `copilot --allow-all` and `devin --permission-mode dangerous`. An explicit command without those flags retains interactive tool approval. Common model/permission options are accepted; transport, working directory, prompt, resume and CCCC MCP are host-owned, so shell wrappers and those conflicting flags are rejected. Explicit model choices are applied when sessions start/resume; do not assume the model last picked in a TUI is inherited. Devin accepts an exact model ID or advertised name from `devin models`; its terminal fuzzy aliases (such as `opus`) are not ACP configuration values. CCCC maps names using the server catalog and does not guess or silently select a default. With no explicit model, provider configuration/session defaults apply. No duplicated model-selection panel is introduced.

The adapter targets current official ACP interfaces: [Copilot](https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server) and [Devin](https://docs.devin.ai/cli/acp/zed). Offline fixtures validate host lifecycle, identity, uncertain delivery and user interactions. Earlier isolated CCCC adapter tasks passed agent MCP identity, the assistant Runtime lifecycle/MCP, independent sessions, empty restart and populated resume on Devin 3000.11.3; those tests did not cover Chet's new text and history interface. Copilot 1.0.91 completed two turns, but probe setup errors prevented successful MCP routing acceptance; this remains a validation gap, not evidence of a provider defect. Model-setting protocol checks do not submit tasks. Additional live permission/cancellation cases, native Windows/macOS and real Realtime calls are not fully validated.

### Kimi Code and Auggie details

The adapter uses the current TypeScript [Kimi Code](https://github.com/MoonshotAI/kimi-code). Its default command is `kimi --auto`, which uses ACP mode `auto` (Never Ask). An explicit `kimi --yolo` command uses ACP mode `yolo` (Ask When Needed). `--plan` keeps planning mode. Kimi applies the requested policy and owns any remaining interaction. The mappings were checked on Kimi Code 2.8.1 with a loopback model. Explicit models are selected through the advertised model configuration after both new and loaded sessions. [Kimi command options](https://github.com/MoonshotAI/kimi-code/blob/62402f1/docs/en/reference/kimi-command.md)

When an interactive ACP session asks a question with several one-time choices,
select the answer on the **Answer required** card. For example, Kimi Code can
offer several answers and **Skip**. CCCC sends just the option you choose.
If an older page only offers **Allow once** and **Deny**, reopen the controls.
A session process that predates this change needs a restart to supply the choices.

If you use several CCCC data directories, Kimi Code 2.6.3 also loads its
user-level MCP configuration when starting an ACP session. A `cccc` entry
that points to a stopped daemon in another directory can delay the first
reply or leave the agent without CCCC tools. To share the entry between
instances, remove only `mcpServers.cccc.env.CCCC_HOME` from
`$KIMI_CODE_HOME/mcp.json` (normally `~/.kimi-code/mcp.json`), then restart
the affected agent. The entry inherits the launching process's directory.
When starting Kimi outside CCCC, set `CCCC_HOME` in its environment if you
want it to use a custom data directory.

Auggie uses [official ACP](https://docs.augmentcode.com/cli/acp/agent). Workspace indexing consent can arrive during startup: CCCC does not grant upload permission automatically; a request without an active task is cancelled, and Auggie continues with indexing denied. If it arrives during a task, it remains an explicit user permission request; the Secretary reports that decision as needing user input rather than blocking its queue. Existing provider settings remain provider-owned. Runtime-specific model and mode choices are reapplied from the server catalog. Both adapters retain interactive approvals unless the configured command explicitly chooses unrestricted policy. Native tools retain the provider's filesystem/network permissions; session-injected CCCC tools are not a sandbox or a guarantee that user-configured MCP services are excluded.

### Kiro, Hermes and Droid details

Kiro uses only the official **V3** ACP engine (`kiro-cli acp --agent-engine=v3 --auth-method cli`). The explicit authentication method keeps login with Kiro rather than delegating token requests to CCCC. Native `--model`, `--agent` and `--effort` intent is applied through the advertised session configuration after new/load. `--trust-all-tools` permits one-time host approval; it does not write permanent consent. Upgrade to a CLI that supports V3 and finish its normal login before selecting ACP. See [Kiro's ACP migration guide](https://kiro.dev/docs/cli/v3/acp-migration/).

With Hermes Agent 1.0.6, default-mode members and Chet each use one Hermes
Gateway session for structured control and a writable native terminal. CCCC
can submit and cancel its own turns on that session. CCCC's turns also appear
in the terminal, where you can type your own turns and respond to Hermes approvals. Hermes applies its
`busy_input_mode` setting to what you type. For example, `/busy queue` makes
new input wait during a turn. Chet's work results follow the exact turn CCCC
submitted.

An explicitly configured ACP agent and Voice Secretary use `hermes acp`
without a native terminal. A `-p`/`--profile` choice applies to both structured
control and the terminal. Otherwise the launch uses the profile Hermes selects
and keeps it until the CCCC session restarts, including when you reopen the
terminal after `hermes profile use`. If the selected Hermes profile has changed, restore the previous
profile to resume, or choose **New session**. Chet and Voice Secretary accept Hermes
Runtime Profiles saved in either mode. CCCC uses the selected profile's
Gateway. These sessions may appear in that profile's Hermes Desktop or
dashboard. Agents use Hermes's ACP tool set (`platform_toolsets.acp`).

Chet and multiple Group members can use the same Hermes profile at the
same time. Hermes shares the profile's MCP servers across sessions. CCCC
gives each session its own tools and identity so that replies come from
the right agent.

When a member, Chet or the Voice Secretary starts, CCCC automatically
removes a profile-wide `mcp_servers.cccc` entry that runs `cccc mcp` or
its older Python equivalent.
This works even if the old program moved, the entry is disabled, or it
specifies a fixed agent identity. The removal also affects standalone
Hermes sessions that relied on that entry. CCCC leaves the other servers
and other profiles alone.

A different program or URL called `cccc`, or a definition supplied only by
an administrator, can still prevent startup. CCCC leaves those entries in
place. Run `cccc runtime hermes status` to check the profile your shell
selects without changing it.

When you switch Chet to Hermes, CCCC checks for this conflict before
stopping the running session. To keep the existing entry, choose a Hermes
profile without it. For example, if you don't have one, run
`hermes profile create cccc-chet --no-alias` on the host. This can reuse
login information and model settings. Avoid cloning the conflicting
profile. In Chet's editor, select **Custom**, choose **Hermes Agent** as
the runtime and set the custom command to `hermes --profile cccc-chet --tui`.
This leaves the usual Hermes profile selected for your shell. Without
`--yolo`, Hermes can ask for confirmation in the terminal.

Before restoring attempted work, CCCC verifies the session ID and workspace
through `session/list`. It reports a startup error if Hermes cannot verify or
load that session, or if the Gateway cannot attach for a session with a native
terminal. After a Gateway disconnect CCCC tries to reattach to the same session.
If Hermes cannot confirm a submitted turn's outcome, CCCC leaves it unconfirmed
and does not replay its input. Stopping an agent requests cancellation of any
turn CCCC submitted and records whether Hermes confirms settlement. If the
agent has a terminal, Stop also sends Ctrl+C to it. Chet's **Stop Chet**,
**New session**, **Relaunch** and a settings change that restarts Chet do the same for
Chet's terminal. When the Gateway reports work you started in that terminal,
Chet asks before discarding it on restart and blocks **New session** until
the work ends. CCCC leaves the Gateway running for other clients of the same
profile. For a Hermes member, **New session** starts a new conversation in
either mode.

ACP errors identify the failed request, such as `session/new`, and include safe,
bounded Hermes details when available. A profile with no provider yet cannot
start a session, and Hermes then offers its own provider and model setup. An
agent with a terminal runs that setup there. Messages wait until setup exits
and CCCC connects. Launching the agent again or starting the Group leaves
an open setup as it is, with what you have typed, and so does a daemon restart
that keeps agents. If the setup ends without a provider, the agent waits until
you launch it again, which opens the setup again. In ACP mode the agent does not
start, and the error names the command to run in a terminal. See [Hermes ACP](https://hermes-agent.nousresearch.com/docs/user-guide/features/acp/).

Droid uses its official `droid exec --output-format acp` entry. Native `--auto low/medium/high` selects the corresponding advertised ACP autonomy mode; high autonomy is not an extra host bypass. Explicit model and reasoning effort are reapplied after new/load. CCCC does not add a parallel raw JSON-RPC adapter. See [Droid IDE integrations](https://docs.factory.com/ide-integrations).


## Pi: official RPC

Install the current package (`npm install -g @earendil-works/pi-coding-agent`) and configure a provider using Pi's normal setup. CCCC requires Pi **1.1.0 or newer**; the deprecated `@mariozechner/pi-coding-agent` package is not admitted. Node requirements remain those of the official package. See [Pi RPC](https://pi.dev/docs/latest/rpc) and [MCP](https://github.com/earendil-works/pi/blob/v1.1.0/packages/coding-agent/docs/mcp.md).

```bash
cccc actor add pi-worker --runtime pi
```

If Pi refuses a chat message before starting, for example because it cannot find a model or an API key, the chat marks it as not delivered, with the reason. Run `pi` on the CCCC host and set it up, choose **Relaunch** for the agent, then retry the message.

The same adapter is available to Chet and the resident global Secretary. There is no separate RPC mode switch or native-terminal attachment: use the existing structured workspace for output, cancellation and extension questions. A native Pi terminal can be launched as an ordinary `custom` Runtime, but that does not provide CCCC's Pi managed controls.

CCCC owns `--mode rpc`, the working directory, session ID, instructions and its session-local MCP registration. Model/provider/thinking options remain configurable. Startup and read-only inspection send no model prompt. A prompt response is admission only; completion comes from `agent_settled`, including aborted or failed outcomes. Provider retries/compaction must not turn `agent_end` into premature completion. Cancellation clears queued input before aborting the exact owned turn. Pi can acknowledge an abort while an unresolved preflight is still pending; cancellation before confirmed provider execution therefore invalidates and stops that process rather than reusing it. The attempted receipt remains and uncertain work is not replayed. Pi's uncorrelated steering command is not exposed as safe exact-turn steering.

In Chet, Pi can expand a prompt template or skill when the text it receives
starts with `/`. For example, after the first turn with no group selected,
`/skill:demo hello` can invoke a skill named `demo`. On the first turn and
with group context, a prefix keeps the command literal. CCCC waits for the
answer when Pi confirms the prompt started and the first user message
opens and closes with the same expanded text. This also allows other
rewrites of slash inputs under the same conditions.

Stop/start verifies the idle session, its session file and the Pi home (`PI_CODING_AGENT_DIR`). Missing or conflicting resume data fails explicitly; it is not silently replaced. New session deliberately selects a new identity. Confirm/select/input/editor extension interactions use generation- and turn-scoped CCCC request tokens; old replies cannot answer a replacement request.

CCCC registers its MCP tools with a session-only extension and rejects a conflicting user/project `cccc` entry rather than overwriting it. Other MCP server names that alias CCCC's tool prefix are also rejected. The Secretary exposes only its task MCP tools and required native working tools. Pi can still connect other user-configured MCP servers; CCCC does not claim strict MCP or filesystem isolation, and does not copy or rewrite provider credentials. The current batch does not add a second SDK host, third-party ACP bridge or terminal-session clone.

## Antigravity: TUI or official ACP

The existing native TUI remains the default. Choose **ACP** in agent or Runtime Profile settings for a structured workspace without a terminal. See [runtime modes](#native-tui-or-official-acp) for how the execution surface is chosen. Saving a mode/model change applies on the next start. Use **Save & Restart** to apply it immediately. A running session keeps its actual mode until restarted. Updating a command or repeating the same Runtime without specifying a mode preserves its ACP selection.

In a TUI agent command, you can pass `--remote-control-name <name>` alongside `--remote-control`. Antigravity CLI 1.6.0 accepts this flag, although `agy --help` doesn't list it, and CCCC passes it through unchanged. ACP mode rejects both flags. Check the flag again after upgrading agy. Version 1.6.0 refuses to start on a flag it doesn't define.

ACP mode runs the Antigravity CLI you installed. Install `agy` on the computer that runs CCCC and put it on the `PATH` the agent uses. Setup checks that your terminal's `PATH` finds it, without starting it:

```sh
cccc setup --runtime antigravity --runtime-mode acp
cccc actor add helper --runtime antigravity --runtime-mode acp
```

Terminal and ACP sessions use the same Antigravity sign-in and conversation store for the same effective home on the CCCC host. CCCC starts `agy acp --process-per-session`, so each active ACP session adds an agy worker process. In agy 1.5.26, the CCCC tools supplied for a session no longer hide a global or project MCP entry named `cccc`, such as the one Antigravity TUI setup adds ([1.5.26 release notes](https://github.com/google-antigravity/antigravity-cli/releases/tag/1.5.26)). In a signed-out check with 1.5.26, agy started the global entry with the agent's environment. agy can also load your personal rules and other configured MCP servers. CCCC gives each agent its own session ID and the appropriate CCCC tool scope. Commands run by the agent use your normal HOME and XDG settings. CCCC looks for `agy` on the effective `PATH` first. It can also start `agy` when it is installed beside CCCC. CCCC adds its executable directory to the session's `PATH` and sets `CCCC_CLI` for its MCP tools.

An ordinary agent start uses your existing agy sign-in. When agy asks you to sign in, the agent pauses and shows this command. Run it in a terminal on the CCCC host with the same effective home as the agent. It runs `agy acp --login` using the terminal's `PATH`, prints a Google sign-in link and asks for the code:

```sh
cccc setup --runtime antigravity --runtime-mode acp --login
```

In the same workspace, `agy -c` or `/resume` may open a CCCC agent's conversation from either mode. Let the agent stop before writing to that conversation in another terminal. In Antigravity CLI 1.5.25, when two terminals have the same conversation open and both add turns, reopening it may omit turns from one of them.

The earlier separate ACP store holds its conversations in `CCCC_HOME/state/antigravity-acp/home/`. That directory may also contain an older build's sign-in files. An ACP agent switching from that store needs **New session** to use agy's default store. Chet starts a fresh conversation there. Once you have retired the older builds and their running agents, you can remove the downloaded server in `CCCC_HOME/runtimes/antigravity-acp/` and delete the old store if you no longer need its history.

Supported command intent is `agy [--model MODEL] [--dangerously-skip-permissions]`. Wrappers, TUI subcommands, prompt tails and other flags fail explicitly. An explicit model is applied after both session creation and resume. The default agent and Chet command is `agy --dangerously-skip-permissions`: CCCC starts `agy acp` with that flag and automatically selects **Allow once** if agy still requests permission. An empty saved Chet command selects this default. Explicit custom commands and linked Profiles keep their configured policy; `agy` without the override selects interactive approval. No native terminal fallback is created.

In interactive mode, an operation waiting for permission pauses the current task and later queued inputs. Open the agent or Chet pane and choose **Allow once** or **Deny**; its structured view updates independently of native terminal readiness, including during a voice call.

Official ACP cannot accept simultaneous prompts in one session. Agent messages use the existing durable delivery queue; Chet shows a bounded FIFO of at most 32 inputs. Host queue acceptance is distinct from provider admission. Cancelling Chet clears current and queued inputs even while waiting for its first provider receipt, except that Group messages waiting behind your own request stay queued; confirmed cancellation keeps the warm session available. Each cancelled or failed queued input retains its own notification association. An unconfirmed agent prompt is recorded as ambiguous and is not automatically replayed after restart; inspect the agent before using explicit message retry. Prompt submission errors before confirmed admission are shown in the agent execution record with a bounded, redacted diagnostic and numeric RPC code when provided; delivery stays ambiguous and is not retried automatically. User cancellation does not appear as a provider rejection. Admitted provider errors are shown as failures with their error details. Cancelling an agent turn leaves later Group messages in the normal ledger queue. A completed provider turn does not prove task success: check the actual result/error text.

Stop/start resumes the validated ACP session; **New session** retires its receipt and starts fresh without erasing provider history. ACP and TUI receipts are separate, so switching modes does not destroy the other mode's history. For a linked Profile, New session selects the receipt using the Profile's current Runtime and mode. A failed resume is explicit; use New session rather than silently replacing the conversation.

Chet accepts Antigravity only in ACP mode, using agy's existing sign-in and the same permission flow and visible queue. The Voice secretary uses agy's sign-in too. CCCC supplies only the secretary's task tools to each of its sessions. agy may also load personal MCP servers. Realtime Voice uses its own provider credentials. The integration was exercised with Antigravity CLI 1.5.25 on Linux x86-64 (WSL). With 1.5.26, the signed-out handshake, the sign-in refusal that pauses an agent and the start of a global `cccc` entry were rechecked.


## Grok Bot Web Model

`grok_web_model` connects an existing Bot URL per agent through a native Webhook Routine and one shared remote MCP connector. Save the URL in agent settings, copy the credential-free Routine setup instructions, then enter its desktop-provided POST to URL and Key. CCCC does not create Bots, manage Grok browser login or deliver through a browser. Each event grants only a task claim; the claim returns a separate execution credential. CCCC owns sequencing, completion and explicit unfinished-task recovery. See [Grok Bot Web Model](/guide/grok-web-model-runtime) for setup, authority boundaries and validation status.

## ChatGPT Web Model

`web_model` does not use `cccc setup`. Configure shared sign-in and the MCP connector in **Settings → This instance → Web Models → ChatGPT**, then choose each agent's conversation in that agent's settings. Normal agent startup verifies an unpaired conversation before delivering queued tasks.

This runtime works with ChatGPT Web sessions in Instant mode that can use the
CCCC MCP connector. Delivery is text-only, and CCCC does not select the ChatGPT
model.

For details, see [ChatGPT Web Model Runtime](/guide/web-model-runtime).

## ChatGPT Dots

`chatgpt_dots` receives work through
[MCP Events](https://developers.openai.com/plugins/build/mcp-events) and the CCCC
MCP plugin connected to the ChatGPT account that owns the Dot. It does not type
messages into a browser or require CCCC's hosted browser login window to remain
open. The public HTTPS MCP endpoint must remain reachable.

CCCC also calls ChatGPT back: it verifies each event subscription and wakes
the Dot by sending signed HTTPS callbacks. Where direct HTTPS to ChatGPT is
blocked or slow, start CCCC with `HTTPS_PROXY` (or `ALL_PROXY`) set; callbacks
then go through that proxy unless `NO_PROXY` covers the host. Through a proxy,
callbacks may reach only `openai.com` and `chatgpt.com` hosts. Without a proxy
they connect directly and must resolve to public addresses. The proxy path
trusts the configured proxy to resolve those hosts; CCCC still verifies the
original hostname with TLS and rejects redirects. A `non_public_callback` result
means the callback used a non-public IP address, or its direct DNS lookup returned
no addresses or at least one non-public address. Connector diagnostics name
which, without the address: `callback_ip_literal_non_public` (the callback URL
host is a non-public IP literal), `callback_lookup_empty` (the lookup returned
no addresses), `callback_lookup_benchmark` (every refused address is in
198.18.0.0/15, a range some proxy fake-IP modes use) or
`callback_lookup_non_public` (another non-public address).

Open **Settings → This instance → Web Models → ChatGPT → Connector diagnostics**
to see recent subscription attempts and their failure reasons, such as
`callback_dns_timeout` or `callback_proxy_failed`.

In the Web UI, Dots connection setup and connection status require instance
administrator access. Existing Group permissions still govern messaging and
agent controls.

1. Save an agent with runtime **ChatGPT Dots** and open its main pane. Adding or
   enabling the agent does not create the task in ChatGPT.
2. If needed, open **ChatGPT shared setup**, configure a publicly reachable HTTPS
   Web address and create the shared connector (the Dots pane can create it in
   one click). Add its private MCP URL as the CCCC plugin in the account you use
   for Dots: in ChatGPT open Plugins, choose Add → Add custom MCP server, name it
   `CCCC`, paste the URL and choose No authentication. A Dot cannot add a plugin
   itself, so this is done once per ChatGPT account. Ensure that plugin is installed,
   connected and enabled. Approve the plugin permissions ChatGPT requests for task
   claims, replies and completion. Reuse an existing CCCC plugin; after upgrading
   CCCC, select **Refresh tools** in its ChatGPT settings to refresh the tool and
   event catalogs. Do not create another connector or replace its credential just
   to refresh the tools. Dots does not require signing in through CCCC's hosted
   browser.

   ![ChatGPT Plugins: Add → Add custom MCP server](../assets/screenshots/chatgpt-add-custom-mcp-server.png)

3. Click **Connect Dots**, then **Copy setup instructions**. For an existing
   binding, use **Get setup instructions**. Neither requires pausing the agent,
   but an accepted unfinished turn must be completed or explicitly resolved
   first. These instructions contain private subscription configuration and,
   when unpaired, a setup code valid for 10 minutes. Use them only in your Dot.
   If the code expires, use **Get setup instructions** again in the same pane
   and copy the updated instructions.
   Pausing or resuming CCCC access does not expire that code; pairing while paused
   does not grant task access until you resume it.
4. Click **Open Dots** and paste the instructions into your Dot. It first calls
   `cccc_pair` with the setup code to pair this conversation with the selected
   Agent, then saves a native event-triggered task. If a task already exists for
   this agent, update it instead of creating another. The saved handler claims
   work with `{}`; it contains no literal claim credential and does not need to
   read subscription configuration, event payloads or earlier chat history.
   Confirm that the handler was actually saved. A chat reply or a timed schedule
   is not a completed setup. Grant any plugin permissions ChatGPT requests.

   If ChatGPT says the task must use the connection that created it, check
   which task and connection it refers to. If that task's old CCCC connection
   is no longer in use, remove the task in ChatGPT. Once it is gone, use **Get
   setup instructions** for the same CCCC agent and paste them into the same
   Dot to save one replacement task.
5. Return to CCCC. CCCC checks pairing and subscription separately; either can
   still be incomplete. An enabled agent in a running Group can receive queued
   work only after both are complete. If access is paused, use **Resume CCCC
   access**. The setup also asks the Dot to run its saved handler once for
   already queued, unclaimed work. Send work through the Group; replies return
   to that same Group.

One Dot is bound to one explicitly selected agent and Group per connector.
Dots has shared memory; separate CCCC agents do not create independent Dot
conversations. Its fixed home page is a viewer, not an identity proof. Runtime
Profiles may select Dots, but cannot copy its binding or task credentials.

Delivery is asynchronous. Events only wake the Dot. The existing MCP connection
authenticates calls, and CCCC matches ChatGPT's host-provided conversation
metadata to the explicitly paired agent. No permanent claim credential is
attached to each message or saved in the native handler. The subscription
credential remains in native subscription configuration; it cannot claim work
or use business tools. Claiming returns task materials and a separate, temporary
execution credential. Only that credential permits business tools and completion
of the exact task. A successful webhook response acknowledges receipt, not task
completion. Waiting never triggers browser delivery.

Keep each successful claim's execution credential, turn ID and event IDs together
in temporary host state for that run. Direct tool calls and host-side JavaScript
may pass the credential in the CCCC tool's `actor_token` argument, including a
literal argument value when necessary. It must not enter `cccc_code_exec` `source`/`code`, business code, files, commands, logs, saved instructions or
user-facing messages. No particular host storage API is required.

Losing a JavaScript variable does not expire the credential. The same execution
may use its original claim tool result to fill tool arguments without claiming
again. This does not permit using prior runs, chat history, subscription
configuration or saved memory to recover credentials. If that original result
is unavailable, report the block and explicitly resolve the unfinished turn
before starting new work. Discard temporary context after confirmed completion.

A repeated claim returns no task payload or execution credential. While an
earlier turn is unfinished, it returns `turn_in_progress` with reason
`dots_turn_unfinished` and recovery guidance. Let the original run finish; do
not take it over by looking up old credentials. If it cannot finish, review
its work in ChatGPT and use **End this turn** in the agent's CCCC pane. This
does not stop cloud work or resend the original messages. A repeated wake
after completion returns `idle` with reason `dots_wake_already_completed`,
not an unfinished-turn warning. Later queued messages still need their own
native event and claim.

If an older task asks to read subscription configuration or refuses to save a
credential in its handler, get the current setup instructions and update that
same task with the credential-free handler. Updating CCCC cannot rewrite a task
already saved in ChatGPT. The instructions permit one claim of unclaimed queued
work after setup; they do not replay accepted unfinished work.

If host metadata is missing, CCCC cannot identify the caller. If the Dot reports
`conversation_not_paired`, complete the explicit pairing. When CCCC already
shows a paired Dot but this conversation is not recognized, pause CCCC access,
resolve any unfinished turn, disconnect this agent, and connect it again for a
fresh pairing. This resets only the Dot connection; the shared plugin and other
ChatGPT agents remain connected. CCCC never treats an arbitrary unpaired chat
as the account's Dot.

Pairing can finish while CCCC access is paused. The setup instructions check
`cccc_connector_status` before the optional first claim. A paired, paused Dot
reports that setup is complete and waits for you to resume access in agent
details. `paired_actor_stopped` means access is paused, not that pairing was
lost. `paired_actor_identity_changed` means the agent was replaced;
`paired_actor_runtime_changed` means its runtime changed. Review the intended
agent before reconnecting in either of those cases.

For failed setup or tool calls, open **Settings → This instance → Web Models → ChatGPT**
and check **Connector diagnostics** (shown once the connector exists). It keeps ten recent subscription and
task-tool outcomes with safe reason codes and setup hints. Pairing and claim
records may include expandable **Host identity fingerprints**: connector-scoped
salted hashes for conversation, user and organization, with absent optional
fields marked as not supplied. Compare a successful pairing and a rejected
claim to see which component differs; fingerprints do not grant access and
cannot prove why the provider changed a value. Raw identifiers, credentials and
call arguments are not recorded. Successful status
reads do not erase these records. The plugin also serves ordinary ChatGPT
agents, so check the failed tool and time against the conversation you tested.
An old diagnostic is not the agent's current phase, and a successful claim or
completion call alone does not replace the daemon's task completion receipt.

Stopping the agent blocks claims and retires existing execution credentials;
it cannot recall actions already performed in the cloud. Starting it again
restores permission to claim new queued work, including from a late cloud
invocation. It does not return an unfinished task's materials again. Unconfirmed
work remains visible for explicit recovery rather than being replayed
automatically. Disconnecting or rebinding revokes the old pairing and subscription credential.

- **Not connected, waiting for pairing, or no valid subscription:** finish the setup above. Waiting
  does not create a cloud task automatically. Check that the CCCC plugin is
  connected and enabled in the Dot's account, refresh its tools after an upgrade,
  and save or restore the native event task. A connector address or recent request
  alone is not proof that this agent has a working subscription.
- **Subscription expired or removed:** retrieve the setup instructions and
  restore the original native task's subscription. Expiry prevents new claims;
  it does not cancel work already accepted. Replacing the native task or its
  callback retires the old execution authority, so finish or resolve accepted
  work before replacing it.
- **Event accepted, waiting for ChatGPT:** delivery is asynchronous; this is not
  a completed task. Check the Dot's native task if it needs attention. CCCC does
  not send the work again through a browser.
- **Notification failed before acceptance:** check the shared connector and
  native task, then pause and resume the agent to notify unclaimed work again.
  This does not replay an accepted task.
- **Unfinished turn:** a claimed turn means CCCC is waiting for a completion
  receipt; it does not prove the Dot is still processing it. If it cannot finish,
  review the messages and the Dot's work, then choose **End this turn** in
  **Task delivery** and confirm. Pausing CCCC access first is not required.
  This revokes the old execution's authority and preserves an existing completion
  or records cancellation without rerunning the task. It does not stop ChatGPT's
  cloud work. Other queued messages may proceed while access is enabled. To run
  the original task again, check for earlier side effects and send a new,
  explicit message. Repeated claims, restarting or re-pairing do not resume an
  abandoned execution.
- **Disconnect or move the binding:** pause the connected agent and finish or
  resolve its accepted turn before disconnecting it. Then connect the intended
  Agent. Disconnecting revokes the CCCC setup credential, but the native task
  and ChatGPT history remain; disable the old native task in ChatGPT as well.

CCCC does not provide a local terminal or independent conversation reset for
Dots.

## Choosing a Runtime

Use a mixed group when different agents are good at different roles:

- Use a Claude Code or Codex agent as the foreman when you want strong local coding orchestration.
- Add a second runtime as reviewer to diversify feedback.
- Use ChatGPT Web Model when you want a browser-backed ChatGPT agent in Instant mode with CCCC MCP access.
- Use `custom` only when the runtime is not first-class yet or needs a special command.

Each agent can have its own Runtime, command override, and private environment. CCCC derives the interaction surface from the selected Runtime. Runtime state stays in `CCCC_HOME`, not in your repository.

Native terminal output always uses bounded memory and can optionally persist a bounded per-agent transcript. See [Terminal output retention](terminal-history.md) for opt-in persistence, retention, cursor, restart, and security behavior.

## Git worktrees and long-lived agents {#git-worktrees-and-long-lived-actors}

CCCC does not create worktrees automatically or manage their cleanup. Agents can create them with Git or runtime tools; a native terminal's custom launch command can also request one. Managed runtimes accept only their supported command arguments, so a flag available in a standalone CLI is not necessarily supported by CCCC.

### Where a managed Claude Code agent edits files {#managed-claude-edit-location}

A managed Claude Code agent runs as an Agent View background session. By default, Claude Code has a background session enter a worktree under `.claude/worktrees/` before it edits files in the main checkout, so its changes can sit in a different directory and branch from the checkout the rest of the Group works in. This is Claude Code's default, not a CCCC setting; see [how file edits are isolated](https://code.claude.com/docs/en/agent-view#how-file-edits-are-isolated) for the rule and its exceptions.

Claude Code's [`worktree.bgIsolation`](https://code.claude.com/docs/en/settings-reference#worktreebgisolation) setting controls this. `"none"` lets a background session edit the working copy directly; it does not stop an agent from entering a worktree on its own. CCCC leaves the default unchanged. When a Group should share one checkout, pass the setting in that agent's command, which you can edit in the agent's settings, in its Runtime Profile, or from the CLI. For an agent named `my-claude` (use your agent's ID) whose command is the default `claude`:

```bash
cccc actor update my-claude --command "claude --settings '{\"worktree\":{\"bgIsolation\":\"none\"}}'"
```

`--command` replaces the whole command. If the agent's command already has arguments such as `--model`, keep them in the new command; if it already has `--settings`, add the key to that JSON or file, because a command may contain only one `--settings` source.

CCCC writes the setting into the agent's private settings file and passes that file to Claude Code. A setting passed this way takes precedence over the same key in user and project settings files; a managed policy takes precedence over it. See [Resume a managed conversation](#resume-a-managed-conversation) for changes that can prevent a restart.

A shared checkout has no per-agent worktree isolation, so divide the work by file. Whichever setting applies, a handoff should say where the result is (directory and branch) and who integrates it.

Stopping or restarting a local CLI agent terminates its process; it does not guarantee the runtime's interactive worktree cleanup flow. Cleanup depends on the runtime, who created the worktree, and any remaining work. Claude Code, for example, has exit handling and a subagent/background-session sweep, but that sweep excludes worktrees created with `git worktree add` and main worktree sessions that were never backgrounded. See [Claude Code's cleanup rules](https://code.claude.com/docs/en/worktrees#clean-up-worktrees).

Before removing a candidate, confirm no agent or other process is using it, preserve any unique commits (including a detached HEAD), and save all needed untracked and ignored files. Inspect one worktree at a time:

```bash
git worktree list --porcelain
git -C "<path>" status --short --untracked-files=all --ignored
git worktree remove "<path>"
```

`remove` deletes the checkout directory. Its dirty check does not cover ignored files or prove that commits are preserved; avoid `--force`. If Git reports a lock, inspect its reason and use `git worktree unlock "<path>"` only after confirming the worktree is unused and the lock is obsolete. A lock can protect an active agent or an intentionally unmounted location.

`prune` removes management records for missing directories, not existing checkout directories. Confirm the missing paths were not merely moved or unmounted, and preview before applying:

```bash
git worktree prune --dry-run --verbose
git worktree prune
```

See the [Git worktree reference](https://git-scm.com/docs/git-worktree) for lock, remove, prune and repair behavior.

## Verification and Troubleshooting

```bash
cccc runtime list --all
cccc doctor
```

Common checks:

| Symptom | Check |
|---------|-------|
| Runtime is listed but unavailable | Install the CLI and make sure the command is on `PATH`. |
| MCP tools are missing in the runtime | Restart the agent; each start sets up CCCC's MCP connection again. For `custom`, add the configuration that `cccc setup --runtime custom` prints. |
| Custom agent will not start | Ensure `--command` is set; CCCC cannot infer a command for `custom`. |
| Existing agent does not pick up setup changes | Restart the agent after setup or profile changes. |
| ChatGPT Web Model cannot call CCCC | Confirm the public HTTPS MCP URL, ChatGPT connector setup, and bound conversation. |

Before the Rust daemon creates a Runtime session, it establishes the Runtime's CCCC MCP path. Codex, Claude Code, OpenCode, Kilo, and Pi receive an agent-scoped server inside their managed session. Copilot receives its CCCC server for each native launch. Managed ACP sessions and standalone Grok use the same user-level MCP entry. Grok receives the CCCC identity from the launching process. Other automatically configured runtimes are checked against the active public CCCC executable: missing entries are installed, safely replaceable stale user/global entries are replaced, and the result is verified before the agent process starts. A failed check, repair, or verification prevents launch, including daemon restart recovery. A stale entry from a more specific project or non-user scope fails with an actionable error instead of being silently overwritten. Auggie 1.2.1 passes an MCP server only `HOME`, `LOGNAME`, `PATH`, `SHELL`, `TERM`, `USER` and the variables its entry names. CCCC's user entry in `~/.augment/settings.json` therefore maps `CCCC_HOME`, `CCCC_GROUP_ID` and `CCCC_ACTOR_ID` each to `${NAME:-$NAME}`, and sets `useShellInterpolation: false` so that Auggie starts the CCCC executable directly rather than through a shell; an entry without these values, or with other fixed CCCC variables, is replaced. A `cccc` entry in `.augment/settings.local.json` or `.augment/settings.json` at the top of the enclosing Git work tree, or in the working directory outside one, takes precedence over the user entry, so a different one there stops the agent from starting with an error. Outside CCCC, Auggie expands an unset variable to the exact text `$NAME`, which CCCC treats as unset, so such a session uses the default CCCC home with no agent identity. Indirect custom provider commands remain responsible for their own MCP configuration. `cccc setup` for Claude, OpenCode, Kilo and Pi reports session ownership. Optional ACP setup reports session injection without modifying global MCP files; it does not certify provider login. For Grok it prepares and verifies the same native registration used during member, Chet and Secretary startup.

This preflight runs before the provider discovers its tools. It therefore repairs Python-to-Rust executable path changes without requiring a second restart. Sessions that were already running when an external MCP configuration changed still need to be restarted because provider tool catalogs are session-scoped.

### Copilot CLI MCP configuration

When CCCC launches the native `copilot` PTY, it adds the member's `cccc`
server with `--additional-mcp-config`. Copilot CLI 1.0.115 was verified to
merge this launch's configuration with the user's other servers and earlier
CLI options. The last option supplies the `cccc` server when several sources
use that name. CCCC keeps the saved command and user MCP file as they are.

Wrapper commands are responsible for their own MCP setup. Running
`cccc setup --runtime copilot` explicitly registers `cccc` for Copilot
sessions you start yourself.

### Cline installation

Cline's npm package loads a platform-specific optional package. If `cline --version` reports that the platform package is missing, verify that npm is using the official registry, then reinstall with optional dependencies enabled:

```bash
npm config set registry https://registry.npmjs.org/
npm install -g cline --include=optional
cline --version
cccc setup --runtime cline
```

CCCC uses Cline's own noninteractive `mcp add` command and verifies the resulting `cline_mcp_settings.json`; it does not hand-edit Cline's configuration.

The Web UI also exposes runtime detection and agent configuration from the add/edit agent dialogs.

### Antigravity MCP and first terminal delivery

When launching an Antigravity native PTY Actor whose executable basename is
`agy`, CCCC appends `--settings '{"showFeedbackSurvey":false}'` for that
session only (covering both the default command and previously saved `agy`
commands) so AGY's periodic rating prompt does not consume automated terminal
input. CCCC does not create or modify `~/.gemini/antigravity-cli/settings.json`,
so standalone AGY sessions keep their own preferences. Because AGY treats
repeated `--settings` flags as last-wins rather than merging them, CCCC leaves
commands that already pass `--settings` or `--settings=` unchanged; include
`"showFeedbackSurvey": false` in your own `--settings` payload if you want
surveys suppressed. Commands whose executable basename is not `agy` (such as
custom wrapper scripts) are also left unchanged, so native surveys may still
appear unless suppressed by the wrapper or user settings. CCCC does not
recognize or dismiss surveys by matching UI text.

Antigravity CLI 1.6.0 adds **Shared Server** in `/config`. CCCC leaves this
preference to Antigravity. To run a TUI agent independently when your saved
setting is `attach` or `auto-start`, add `--no-server` to that agent's
`agy` command. To use independent sessions by default, keep **Shared Server**
set to `off`.

CCCC runs `agy mcp add cccc cccc mcp` before starting a TUI agent and during
`cccc setup --runtime antigravity`. It requires an AGY CLI version supporting
`mcp add` and `--settings` (verified with 1.5.17). CCCC verifies the enabled
entry after setup, serializes updates between instances, and preserves unrelated
MCP servers.
A conflicting project `.agents/mcp_config.json` entry or malformed configuration
fails explicitly; CCCC does not overwrite it or ask the model to repair it.
The global entry uses `cccc mcp` on the agent's PATH and inherits instance and
agent identity, so different installations do not pin each other to one launcher.

New Antigravity native PTY launches do not install lifecycle hooks into the
user's global Antigravity hooks configuration and use the ordinary Mail notice
delay. A retained PTY that already carries a matching hook binding continues
reporting its hook state until its process restarts.

The member status can show what the terminal program reports, such as a wait
for sign-in, on supported PTYs. The member's status tooltip names the terminal
as the source. This display keeps the ordinary Mail notice delay.

The complete CCCC bootstrap accompanies the first native task in one submission,
including after a process restart. Antigravity allows a brief, cancellable
settling interval before writing that first payload: its paste-mode signal can
precede conversation input initialization. Subsequent Antigravity deliveries
include only a conditional reminder to call `cccc_bootstrap` if this conversation
has not initialized. The reminder does not replay an earlier task or prove its
receipt. Merely starting an idle agent does not submit a model prompt.

Antigravity can ask whether you trust a new folder even after you finish
initial setup. Each time CCCC starts an Antigravity terminal member, it holds
the first automatic message until setup is complete and it recognizes the
empty chat input (`>` between two horizontal lines). The lower line can show
context usage, such as `ctx 42%`. When the input is ready, delivery resumes
automatically.

If a message is waiting, open the member's terminal and handle any sign-in,
setup or folder trust prompt yourself. CCCC checks `onboardingComplete` in
`~/.gemini/antigravity-cli/cache/onboarding.json` under the member's effective
`HOME` and never writes that file. If CCCC still does not recognize the
input, you can release pending input for this session in the Web UI. Only
do this after confirming that the terminal is ready to receive chat messages.

If the terminal exits before CCCC releases the first automatic input,
start the member again to resume delivery. This can happen even if the
input box appeared while the member was idle.

Previously accepted or uncertain deliveries are not automatically replayed.
For a failed or uncertain delivery, check the terminal before using the existing
retry action; an uncertain handoff requires explicit retry confirmation.

The agent environment exposes the owning CCCC launcher as `CCCC_CLI` and places
its directory on PATH, including extracted installations.
Native PTY submission proves bytes were written, not that a provider completed
bootstrap or accepted a task; this change does not add a provider acknowledgement
protocol to PTY runtimes.
