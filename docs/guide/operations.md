# Operations Runbook

This page is for operators who need reliable day-to-day CCCC execution.

## 1) Runtime Topology

Default runtime home:
- `CCCC_HOME=~/.cccc`

Key paths:
- `~/.cccc/registry.json`
- `~/.cccc/daemon/ccccd.sock`
- `~/.cccc/daemon/ccccd.log`
- `~/.cccc/groups/<group_id>/group.yaml`
- `~/.cccc/groups/<group_id>/ledger.jsonl`

## 2) Startup and Health Checks

### Start

```bash
cccc              # interactive terminal: daemon + Web UI with the terminal interface
cccc --headless   # servers, containers, service managers, scripts: plain log output
```

Both run in the foreground and own what they started: quitting the interface,
Ctrl+C or a termination signal stops the Web server, and the daemon when that
launch started it. To keep CCCC running unattended, run `cccc --headless` under
a service manager such as systemd or a container runtime instead of detaching
it. Without a terminal, `cccc` runs headless on its own.

### Start CCCC when you sign in {#start-at-sign-in}

Your system can run `cccc --headless` each time you sign in. Use one method,
under the account you normally run CCCC with. CCCC then tries to start the
enabled managed agents of the Groups that were running. A native session you
opened in your own terminal is not reopened; resume it there.

On Linux, use a systemd user service. Run `mkdir -p ~/.config/systemd/user`,
then save this as `~/.config/systemd/user/cccc.service`:

```ini
[Unit]
Description=CCCC

[Service]
ExecStart=%h/.local/bin/cccc --headless
Environment="PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin"
KillMode=mixed
Restart=on-failure

[Install]
WantedBy=default.target
```

`%h` is your home directory. In a terminal where your agents work, run
`command -v cccc` and put that path in `ExecStart`. Then run `command -v codex`,
`command -v claude` or the same for each CLI you use, and for `node` if a CLI
needs it, and put their directories in `PATH`. A service does not read your
shell's startup files, so without them the Web can open while an agent fails to
start. If you set `CCCC_HOME`, or your agents need `HTTPS_PROXY`, add it here as another
`Environment=` line.

Quit any CCCC that is already running, then turn the service on:

```bash
systemctl --user daemon-reload
systemctl --user enable --now cccc
```

Open the Web and send an agent a message to check that it answers. If the
service failed, `systemctl --user status cccc` shows why. To turn it off:

```bash
systemctl --user disable --now cccc
```

`Restart=on-failure` starts CCCC again when it ends with an error. After an
update that did not start, that lets CCCC
[restore the previous version](#starting-after-an-interrupted-release-update)
without someone having to restart it by hand. Stopping the service does not
trigger it.

A user service normally stops when you sign out, and its agents stop with it.
On a server that should run without anyone signed in, turn on
[lingering](https://www.freedesktop.org/software/systemd/man/latest/loginctl.html#enable-linger%20USER%E2%80%A6)
for the account.

On Windows, put a shortcut to `cccc.exe` with `--headless` after its path in
your [Startup folder](https://support.microsoft.com/en-us/windows/configure-startup-applications-in-windows-115a420a-0bff-4a6f-90e0-1934c844e473).
On macOS, use a [launch agent](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/CreatingLaunchdJobs.html)
that runs the full path to `cccc` with `--headless` and sets the same `PATH`.

### Running under systemd

For a service that runs `cccc --headless` directly, set
[`KillMode=mixed`](https://manpages.ubuntu.com/manpages/noble/man5/systemd.kill.5.html)
under `[Service]` so CCCC receives the stop signal first and can shut down its agents.
By default, systemd signals all processes in the service at once.
In 0.4.59 through 0.4.84, this can
[block the next startup](#unconfirmed-old-work) if a managed Claude agent is running,
so apply the setting and run `systemctl daemon-reload` before stopping or restarting
the service (use `systemctl --user daemon-reload` for a user unit).

A service does not read your shell's startup files, and its default
[`PATH`](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html#Environment%20Variables%20in%20Spawned%20Processes)
can leave out directories such as `~/.local/bin`. CCCC may then fail to find
an agent's CLI, or start a different copy. In a terminal where your agents
work, run `command -v codex` or `command -v claude` to find each CLI. Under
`[Service]`, set `PATH` to the directories that hold them, and Node.js if a CLI
needs it, before the system directories. For a user service run by `you`:

```ini
Environment="PATH=/home/you/.local/bin:/usr/local/bin:/usr/bin:/bin"
```

For a system service, list only directories that its account can trust. Reload
systemd and restart the service. Then start any agent that is still stopped
from the Web.

#### Waiting for the daemon in a script {#wait-for-daemon}

`cccc daemon status` succeeds when a compatible daemon answers for this
`CCCC_HOME`, and exits with an error otherwise. A script that starts CCCC can
wait on that, with a limit of its own:

```bash
ready=0
for _ in $(seq 1 60); do
  if cccc daemon status >/dev/null 2>&1; then ready=1; break; fi
  sleep 0.5
done
[ "$ready" = 1 ] || { echo "No compatible CCCC daemon answered" >&2; exit 1; }
```

Run it as the account, and with the `CCCC_HOME`, of the CCCC you are waiting
for. The loop gives up after 60 tries: at least 30 seconds, and longer when a
try is slow. An answer means a daemon is up. It does not say that the Web is
serving or that agents have started, and during a restart the old daemon can
still answer.

#### Keeping agents when the service stops {#systemd-keep-agents}

To update CCCC in a service, choose **Update, keep agents running** [in the Web](#upgrade), or run `cccc update` as the account and with the
`CCCC_HOME` of the service. Use the command only when both it and the running service are newer
than 0.4.87 and use the same installation. An earlier one stops the agents. A successful update keeps the service running. With
`Restart=on-failure`, if the new version does not start, CCCC can try to
[restore a previous version](#starting-after-an-interrupted-release-update) that
it was tested with. Check that your agents are back afterwards.

To update on a schedule, a systemd timer can run the same `cccc update`. Give
the timer's service the absolute path of the `cccc` that the main service runs,
the same account and the same `CCCC_HOME`. This suits an installation made with
the website installer that runs as a single `cccc --headless` service. On a
stable installation, the command checks for the latest stable release and
installs it if one is available, so it does not fit a server where someone
approves a specific version first. If the first check finds that agents or Group
terminals cannot be kept, the update does not start and the command exits with
an error. By default, systemd marks the update service as failed.

`cccc daemon stop --keep-agents` exits the daemon. If it is the main process
of a Linux systemd service, the CLI checks the unit before stopping it. With
`KillMode=control-group` (the default) or `KillMode=mixed`, systemd may end the
agents and Group terminals too. The command refuses to stop in these cases
unless the unit reports `ExitType=cgroup`, `RemainAfterExit=yes`, or, for
`mixed` only, `SendSIGKILL=no`.

This check requires CCCC CLI 0.4.94 or later. An older CLI can stop even
an updated daemon. If the CLI cannot identify the service or read its
settings, it proceeds. For example, `systemctl --user` may be unable to reach
the user manager. Even if CCCC reports that it kept the agents, systemd can
still stop them. If you are unsure, wait for active work to finish first.

With `KillMode=process` they can keep running after CCCC exits. systemd
[advises against this setting](https://manpages.ubuntu.com/manpages/noble/man5/systemd.kill.5.html)
because processes can outlive the service. For example, the agents can keep
running if CCCC does not respond to a normal stop. With `Restart=always`, systemd can
also start the old version again before an installer runs.

### Health Baseline

```bash
cccc doctor
cccc daemon status
cccc groups
```

Expected:
- daemon reachable
- runtimes detected
- active group list loadable

## 3) Incident Triage Order

When a group appears stuck:

1. Check daemon health.
2. Check group state (`active/idle/paused/stopped`).
3. Check agent runtime status.
4. Check runtime delivery, Inbox read state, pending replies, and tracked tasks.
5. Check automation and delivery policy.

In a POSIX shell, check the current Group without consuming Mail:

```bash
cccc daemon status
cccc actor list
cccc inbox-summary --cutoff "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
cccc tail -n 100 -f
```

Find the agent's `actor_id` in the summary and check `awaiting_count` for
Mail still waiting. Avoid `cccc inbox` during triage. It advances the agent's
read cursor, so the agent's next Inbox read skips the returned messages.

### Many large Groups busy at once {#many-large-groups}

CCCC keeps an index of recently used ledgers in memory. For each one it counts a
weight: the larger of the ledger's size and the estimated memory of its events,
which can be several times the ledger. With three or more large Groups busy at once,
or two whose indexes both weigh more than 128 MiB, they can push each other out.
Each switch then reads a whole ledger again and rebuilds its index. This takes time
even when the operating system still has the ledger in memory, so watching disk reads
may show nothing.

To check, open a Group in the Web. In **Settings > This instance > Developer**, turn
on **Enable developer mode**, choose **Save Developer Settings**, then choose
**Refresh** under **Debug snapshot (this group)**. Note
`memory.ledger_index.index_rebuilds` and `memory.ledger_index.evictions`, switch
between those Groups a few times and refresh again. The first build of each index is
normal, and the counters cover every Group on this instance. If both keep rising with
each switch, set `CCCC_LEDGER_INDEX_MIB` in the environment of the daemon and restart
CCCC.

The value is a base budget in MiB. Set it to at least the total weight of those
indexes: three ledgers of 80 MiB that weigh about 250 MiB each need 750 or more, and
the machine should have that much memory to spare. If you don't know the weight, try
five times the total size of the ledgers and check the counters again.
`memory.ledger_index.budget_limit_bytes` shows the threshold in use, in bytes:
134217728 is the default 128 MiB. It is never below the value you set and can be higher,
because it grows with the largest index.

The default is 128; a smaller or invalid value is ignored. To undo the change, remove
the variable and restart CCCC. CCCC normally keeps up to 32 indexes, and indexes in
use can briefly exceed that number or the threshold.

## 4) Fast Recovery Playbook

### Agent-level recovery (preferred) {#actor-level-recovery-preferred}

```bash
cccc actor restart <actor_id>
```

Use this before group-level restart.

### Group-level recovery

```bash
cccc group stop
cccc group start
```

### Daemon-level recovery (last resort)

```bash
cccc daemon stop
cccc daemon start
```

### What a daemon restart keeps {#what-a-daemon-restart-keeps}

A normal `cccc daemon stop` stops the agent processes that CCCC started and says which
ones it stopped, naming any agent it could not confirm as stopped. Sessions you started
yourself keep running. `cccc daemon stop --keep-agents` keeps managed agents running too. See
[Keeping agents across a restart](#keeping-agents-across-a-restart).

**Upgrading from 0.4.70?** Let Chet finish first. In that release, stopping
the Web service interrupts Chet even with `--keep-agents`. The next time
you give Chet work, it tries to resume the saved conversation.

| Part | After the daemon starts again |
| --- | --- |
| Groups, messages, tasks, context, automation rules | Kept; they are files in `CCCC_HOME`. Each Group keeps its state, and the agents of a stopped Group are not started. |
| Message delivery | Delivery, read and reply records are kept. Send messages not yet handed over are delivered. A handoff without a recorded result becomes uncertain and is not resent; see [Delivery and recovery](runtimes.md#delivery-and-recovery). |
| Agents CCCC manages | After a normal stop, CCCC tries to start the enabled agents of a running Group again. In a paused Group, headless agents are not started. The live terminal, its input mode and its output buffer are not carried over, and a turn that was running does not continue. Whether an agent picks up its previous conversation depends on its [runtime](runtimes.md). With durable persistence on, earlier terminal output stays readable ([Terminal history](terminal-history.md#cursor-and-restart-boundaries)). |
| Chet | When you keep agents, Chet keeps running with its current turn and any approval it is waiting for. Requests already in Chet's queue stay there under the same rules, and the Web does not submit them again. Otherwise CCCC stops Chet: a turn that was running does not continue, and waiting requests are not run or sent again. Chet starts again when it is next given work and tries to resume the saved conversation, as its other starts do. A Chet you stopped stays stopped. |
| [Sessions you started](local-sessions.md) | They keep running, but CCCC tool calls fail while the daemon is down. Their receive channel reconnects after start, and messages waiting for them are delivered. Paired remote device sessions are hosted by the daemon: restarting only Web keeps direct device connections up, while restarting the daemon closes the gateway on shutdown and restores a configured gateway with enabled devices once the daemon listener is ready. |
| Automation | Rules and their schedule clocks are kept. An enabled rule whose clock fell due while the daemon was down fires once, on the first scheduler tick that can carry it out: nothing runs while its Group is paused or stopped, and a notification with no enabled recipient waits. Resuming a paused Group resets the clocks, so runs missed while it was paused are skipped. |
| [Voice secretary](voice-secretary.md) | Its shared conversation is not restored. |
| [CCCC Connect](connect.md) | Pairing, queued messages and bounded retries continue. |

### Keeping agents across a restart {#keeping-agents-across-a-restart}

If you are upgrading from 0.4.58, let active turns finish first. Its updater
stops the agents it manages before replacing CCCC. When you start CCCC with
the same home, your Groups, member settings, tasks, Group message history and
unread Mail are still there. Later updates can keep eligible agents running.

`cccc daemon stop --keep-agents` stops only the daemon. The agents CCCC
started keep running with their terminal and output, and a turn that was running
continues. `cccc daemon start` lists the members it found. A message whose
delivery was in progress is checked after the start. If CCCC cannot confirm that
it arrived, it stays unconfirmed and is not sent again automatically.
If systemd runs CCCC, [check the service first](#systemd-keep-agents): it can
end the agents this command keeps.

Browser pages of ChatGPT Web Model agents stay open too, and Web reconnects to
them when it starts.

Keeping agents on Windows, and Group terminals on macOS and Windows, starts with
0.4.85: both the version you stop and the version you start must support it.
On Windows, closing the window that runs CCCC with its own daemon requests a
normal stop. If you are unsure whether the agents stopped, run
`cccc daemon stop`.

Chet is kept the same way. Its current turn continues. Requests already in
Chet's queue stay there under the same rules, and the Web does not submit them
again. An approval Chet is waiting for stays open until you answer it; CCCC
never answers one for you. A realtime call ends when CCCC restarts, and
anything the call had not yet handed to Chet does not carry over.

The same choice also keeps Group terminals running. In the Web it is
**Update, keep agents running** for an update and **Keep agents and Group
terminals running** for a restart. After restarting
CCCC with the same home, open the Group terminal to continue in the same shell.
Anything that ran during the restart can appear when the terminal reconnects,
subject to the retained output limit. Invite members or Chet again if you want
them to help. Their previous approvals and locks end with the old connection.
A Group terminal left open across an update keeps using the program it
started with. To move it to the current build, finish or save the work in it,
choose **Close the terminal** and confirm, then select the terminal tile in the
Runtime Dock and choose **Open terminal**. After an update to another version
that kept Group terminals, the update result shows these steps.

Before upgrading from a build that keeps its Group terminals in the daemon,
finish work in those shells. They end when that earlier daemon stops, even
when its agents are kept. Before returning to a build that cannot take over
the current holder, run a plain `cccc daemon stop` with the current executable
and confirm that the retained resources have stopped. On macOS and Windows this
applies to every return to 0.4.84 or earlier.

- If the daemon crashes, its agents keep running in the same way and the next start
  reattaches them. On Windows, if another application ends the whole process tree it
  started CCCC in, the agents can end with it.
- If you kept agents or Chet and the next start fails before the Web opens, for example
  because another program uses its port, they keep running. Fix the problem and start
  CCCC again. If CCCC printed a recovery command after an update, run that first.
- For a planned stop, use `--keep-agents` to keep agents. A plain `cccc daemon stop`
  stops them, and on Linux and macOS so does closing the terminal that runs
  `cccc daemon run`.
- To update without stopping agents, run `cccc update` while CCCC runs with its Web, as
  `cccc` starts it, or update from the Web. Both also work [in a systemd
  service](#systemd-keep-agents). If CCCC finds beforehand that it cannot keep them, the
  update does not start. `cccc update --stop-agents` stops them for the update.
- If only the daemon runs, run `cccc daemon stop --keep-agents`, then `cccc update`, then
  `cccc daemon start`. Do not do this in a systemd service.
- On Windows without a running Web, `cccc update` can return before the files are replaced. If it says
  `Started CCCC updater`, wait for `Installed CCCC` before you start CCCC with your
  usual command. If this is already the latest version, start CCCC right away.
  The first update from 0.4.84 or earlier stops the agents, so let active work
  finish first.
- After such an update, the kept agents stay with the process that has been holding
  them. New agents start under the new build. A plain `cccc daemon stop` stops
  agents held by either build.
- ChatGPT Dots and Grok Bot Web Model agents run in the provider's cloud. CCCC
  preserves their saved connection and its record of unfinished work. The update
  result lists an agent with unfinished work as unconfirmed because CCCC cannot
  see whether the provider continued the turn.
  While CCCC restarts, its address does not answer, so a CCCC tool call from that run can
  fail or end it. Check the turn's result before sending its input again.
  If CCCC cannot read the saved cloud connection or determine whether a turn is
  unfinished, choosing to keep agents in the Web or terminal interface stops the
  update before shutdown. The command `cccc daemon stop --keep-agents` checks
  those records after releasing control of the local agents. If this check fails,
  the command reports that it could not confirm which agents kept running.
  Start CCCC again to see which local agents it finds.
- On Windows with 0.4.84 or earlier, the daemon rejects `--keep-agents` before
  stopping any agents.

After such a restart, CCCC can use two session owners for a while: the earlier
one holds the kept agents and the new one holds agents started afterwards. If
one of them stops responding while CCCC runs, running agents whose healthy owner
CCCC can verify keep receiving new messages and can be stopped individually.
Messages to the unresponsive owner's agents that were not yet handed off can
remain pending and be sent after it responds, and stopping the whole Group waits
for both owners. Managed and DeepSeek agents kept running from v0.4.59 get this
only after they are restarted. If you need the healthy owner's agents to keep
working, keep the daemon running: a plain `cccc daemon stop` also stops them,
and startup can then fail and name the unresponsive owner. The
[v0.4.60 release notes](../release/v0.4.60_release_notes.md#known-limitation)
give the steps for that case.

If you are returning to a version that cannot reattach running agents, let
active work finish. If you stopped CCCC with `--keep-agents`, first use the
newer executable and the same `CCCC_HOME` to run `cccc daemon start` and
reattach the agents.

- With the current website installer, leave the newer daemon running. The
  installer stops it and checks that the managed agents exited before
  replacing CCCC. If the installer says the older release cannot check for
  agents left running without a daemon, start the newer daemon and retry.
- For a manual replacement, run `cccc daemon stop` with the newer executable
  and confirm the managed agents exited before replacing it. An older version
  can start a second copy of an agent that is still running.

Versions before 0.4.63 do not recognize the Qoder CLI (`qoder`) and Mistral
Vibe (`vibe`) runtimes. Before returning to such a version, use the newer
executable to switch these to a runtime the older version knows:
- every agent set to Qoder or Vibe;
- Chet, if set to Qoder or Vibe;
- the Voice Secretary, if set to Qoder.

Versions before 0.4.89 do not recognize the OMP (`omp`) runtime. In the same way,
switch every agent and Chet away from OMP before returning to one.

This includes a runtime chosen through a Runtime Profile. Otherwise the older
version cannot read the Group of an agent set to Qoder or Vibe, cannot read the
instance settings that hold Chet and the Voice Secretary, and cannot resolve a
Profile that names one of these runtimes. Groups and history are kept.

CCCC 0.4.88 can still read a Group with an OMP agent. It shows that agent as
Cursor, a retired runtime, and does not start it. Do not rely on this when going
back to a version before 0.4.63, which still supported Cursor.

### Restarting CCCC without checking for a release

When the CCCC host started its own daemon, open
**Settings > This instance > Update** and select **Restart CCCC**, or type
`/restart` in the terminal interface. The confirmation shows whether CCCC
will use the current program or a new build at its launch path. Choose
**Keep agents and Group terminals running** to keep them, or **Restart agents**
to restart them along with CCCC. In the terminal, the choices are **Keep agents and restart
CCCC** (where offered) and **Restart agents with CCCC**. The Web reconnects
at the same address and shows the result. On Windows, each restart or update
made this way leaves one small waiting process in the window. They all end when
CCCC stops.

Starting with 0.4.71, the daemon manages Chet. Closing or restarting only
the Web service leaves Chet and its work running, and the Web reconnects to it
when it starts. Group messages to `@chet` sent while the Web service is down
are handled once it is back. When the daemon and the Web service are started
separately, Chet finds its Runtime and that Runtime's configuration through the
daemon's environment; a Web service started with a different environment does
not change it.

To run multiple instances on one machine, use a distinct `CCCC_HOME` and Web
port for each. A restart only reconnects to sessions in its own home. Instances
launched from the same executable path share the installation on disk. When
one updates that installation, the others can still serve from their running
builds and will use the shared file on their next launch.

### Starting after an interrupted local restart

If a local restart leaves CCCC down, start a working CCCC executable
with the same `CCCC_HOME`. Once CCCC verifies that the previous update host has
exited and takes the daemon lock, it reports the interrupted restart as abandoned
and starts the executable you chose. On platforms that support keeping agents, the
daemon can reconnect to agents that stayed running during the interrupted restart.

If another CCCC process holds the daemon lock, wait and retry. Run
`cccc daemon status` if the lock stays busy.

### Starting after an interrupted release update

Starting with CCCC 0.4.86, if CCCC is down after an update to that version or
later from the Web or `/update`, start it again with the same `CCCC_HOME`, as
you usually do. Earlier versions print a `cccc update --recover` command
instead.

- If the new version ended before its Web opened, CCCC restores the previous
  version, says so and starts it. It does this only for previous versions that
  the new one was checked with.
- If the new version's Web had opened, CCCC finishes the update and stays on the
  new version.

Agents and Group terminals that are still running are taken over. If the
service manager ended them, agents start again according to their settings, and
running commands and Group terminals are lost.

CCCC does this once for an update, and only when it can tell what happened. If
it says that another process or the installer is still running, wait for that to
end and start CCCC again. If that start prints a `cccc update --recover` command,
copy and run that command, then start CCCC again. If the Web port is in use, the
previous version cannot open its Web either; free the port first.

If the new program does not run at all, use the previous one, which the
installer keeps until the update is finished. The directory that contains `cccc`
then has a `.cccc-backup.<id>`, and `CCCC_HOME/update` a directory with the same
`<id>`. With the full paths of both, run on Linux or macOS:

```bash
'<install directory>/.cccc-backup.<id>/cccc' update --recover '<CCCC_HOME>/update/<id>'
```

On Windows, in PowerShell:

```powershell
& '<install directory>\.cccc-backup.<id>\cccc.exe' update --recover '<CCCC_HOME>\update\<id>'
```

If the page says that the new version is running but the update was not
finished, restart CCCC, and it tries to finish it. If you use the recovery
command from its log instead, stop CCCC first. That restores the previous
version unless the installer had already confirmed the update. The log is
`CCCC_HOME/daemon/cccc-web.log` with the terminal interface, and standard error
with `cccc --headless` or `cccc web`.

### Startup stops with `has unconfirmed old work` {#unconfirmed-old-work}

After an abrupt shutdown, CCCC can refuse to start because it cannot tell
whether a previous session owner's agents are still working. For Docker,
[open a recovery shell first](/guide/getting-started/docker#recover-startup).
Otherwise leave CCCC stopped and use the same OS account and `CCCC_HOME`.

1. Run the `list` command printed in the startup error. Use the owner ID
   from that error. One agent can have several records. If `diagnostics`
   is nonempty or you see `opaque_evidence`, stop and investigate first.

   ```bash
   cccc daemon process-recovery --owner session --owner-id <owner-id> list
   ```

2. Check that the old work has ended, including background jobs outside
   CCCC. A missing daemon or `other_namespace` alone cannot establish this.
   If unsure, stop here. Accepting a record does not stop any process.
   Starting another copy could duplicate work.
3. If the work has ended and `acceptance_supported` is `true`, accept one
   record at a time. Use its `id` and `version` from the latest output.

   ```bash
   cccc daemon process-recovery --owner session --owner-id <owner-id> accept --id <id> --version <version> --accept-risk
   ```

   Each success shows the remaining records. If a command fails or its
   result is unclear, run `list` again before deciding what to do.
4. When `retired` is `true`, start CCCC as usual. If the error names another
   owner, review that owner separately. Check each agent after startup.
   Claude Code can return a different session ID after a crash. CCCC then
   preserves the saved conversation and leaves the agent stopped. You can
   retry with **Launch** or **Relaunch**, or choose **New session** to start over.

### When CCCC cannot confirm an agent {#when-cccc-cannot-confirm-an-agent}

On platforms that support keeping agents, an agent's launch can end before CCCC
can confirm whether its work is still running, for example when Claude Code fails
in a way CCCC does not recognise. The agent then
shows as Unknown, its tooltip gives the review command, and `cccc daemon stop` names it with
that command, `cccc daemon process-recovery --owner session --owner-id <owner-id> list`. The
other agents and the lists keep working.

1. The `list` command needs the daemon to be stopped. Run `cccc daemon stop --keep-agents`
   first. If systemd runs CCCC, [check the service](#systemd-keep-agents) before
   stopping it. If the command refuses, let the other agents and Group terminals
   finish their work, then run `cccc daemon stop`. Once the daemon has stopped,
   run `list`.
2. Check that the agent's work has ended, then run
   `cccc daemon process-recovery --owner session --owner-id <owner-id> accept --id <id> --version <version> --accept-risk`,
   with the `id` and `version` that `list` shows. This releases only that agent. It does not
   stop anything.
3. Fix what made the launch fail, then start CCCC the way you normally do.
   If systemd runs it, start the same service again (`systemctl --user start cccc`
   for the user service above). If you run only the daemon, use `cccc daemon start`.
   CCCC reattaches the agents that kept running and tries to start that agent
   again in a running Group. If the cause is still there, the agent is Unknown again.

A plain `cccc daemon stop` can also fail to confirm a running agent, for example when its
terminal does not answer in time. It then says to run `cccc daemon stop` again: with CCCC
stopped, that run reaches the agent's session owner directly and stops the agent once it
answers. The review command comes second: `list` shows the owner's retained recovery
records, and an agent the owner still runs may not appear there. After
`cccc daemon stop --keep-agents`, use only the review command, because a plain stop would
also stop the agents it kept.

## 5) Secure Remote Access

Required baseline:
- Create an **Admin Access Token** in **Settings > This instance > Web Access** before any non-local exposure.
- Use Cloudflare Access or Tailscale for network boundary.

Do not:
- Expose Web UI directly without an access gateway.
- Store secrets in repo files.

## 6) Upgrade Playbook (RC-safe)

### Before upgrade

1. Stop active high-risk sessions.
2. Backup `CCCC_HOME`.
3. Record current version and smoke state.

### Upgrade

```bash
# Website-installer ownership
cccc update

# Pip ownership
python -m pip install -U "cccc-pair>=0.4.36"
```

To update from CCCC itself, open **Settings > This instance > Update** in the Web, or
type `/update` in the terminal interface that `cccc` starts. Official builds
serving the normal Web interface check for releases shortly after they start,
unless they had an answer within the last hour, then about once a day. A check
that gets no answer is repeated after about an hour. You can turn off scheduled
checks in the Web's Update settings. A manual check shows the installed and
latest versions with a link to the release notes, or reports that the check
failed.

While a newer release is out, administrators see a notice at the top. After you
close it, the release stays at the bottom of the sidebar until CCCC is updated.
On phones the sidebar shows it from the start, with a small square on the menu
key. The terminal interface shows it beside the version. Turning off scheduled checks
also hides it.

When the website installer installed CCCC and the `cccc` or `cccc web` that
serves this Web also started its daemon, select **Update now** in the Web and
choose how to handle your agents.

- **Update, keep agents running** downloads the release and checks whether CCCC
  can keep the agents and Group terminals. If the check fails, the current instance
  continues running and the page says why.
  See [Keeping agents across a restart](#keeping-agents-across-a-restart).
- **Update and restart agents** stops the managed agents for the update. When CCCC starts
  again, it starts eligible agents according to their Group and member settings.
  See [What a daemon restart keeps](#what-a-daemon-restart-keeps).

In the terminal interface, select **Keep agents; update** or **Update and
restart agents** from the `/update` menu. The keep choices in the terminal
interface also keep Group terminals.

During the switch, the Web disconnects. It shows the result when CCCC returns
at the same address, with **Refresh page** to load the new version of the page.
Agents that were kept go on with the CCCC tools they started with until you
restart them. A Claude Code agent that then resumes its earlier session may still
work from the old tool descriptions. To use a new option at once, choose **New
session** for it; the new session starts without the earlier conversation. A host that cannot keep agents offers only **Update and restart
agents**. Where an in-place update is unavailable, the page shows the
command for this installation or asks you to update CCCC the way it was installed.

When an update run as a command stops the daemon, the Web closes too. The website
installer starts a daemon that was running again, but not the Web. If the page
does not reconnect, run the command you started the Web with again (usually
`cccc`).

Do not remove the v0.4.36 lower bound. Before a pip upgrade, run
`cccc daemon stop` and close any
foreground CCCC process so the executable is replaceable on every platform.
Do not layer the website installer over a pip-owned command. To switch
installation channels in the same directory, uninstall `cccc-pair` with pip
first; the installer refuses `pip-v1` ownership even when
`CCCC_ALLOW_REPLACE_EXISTING=1` is set.

#### Moving from a source build to a release

CCCC does not replace a program you built yourself. When a check on the Update
page or with `/update` finds a stable release that is not older than such a
build, it gives the command that installs the current release in the
installer's own directory. The installer refuses to overwrite a program it does
not own.

- If a release is already installed there, the installer updates it. This stops
  the CCCC running with the same `CCCC_HOME`, including its agents.
- Otherwise, stop your build after the installation and start the release. Both
  programs are named `cccc`, so start the one you want by its full path.
- With the same `CCCC_HOME`, the release continues with your current data. It
  may be unable to read that data if your build is newer than the release.

A release build you compiled yourself checks on a schedule only after you turn
on **Check for updates automatically** on the Update page. Debug builds cannot.

### After upgrade

```bash
cccc doctor
cccc daemon status
cccc runtime list
```

Run a small end-to-end smoke:
- create/attach group
- add/start agent
- send/reply
- verify ledger and inbox behavior

## 7) Backup and Restore

### Backup (minimal)

Backup `CCCC_HOME`:
- registry
- daemon logs (optional)
- all groups (`group.yaml`, ledger, state)

### Restore

1. Stop daemon.
2. Restore `CCCC_HOME` directory.
3. Start daemon and verify with `cccc doctor`.

## 8) Operational Guardrails

- Keep one source of truth: decisions should be in CCCC messages.
- Use `message_mode=request_reply` only for a concrete recipient whose reply is
  required; use Mail for useful but non-urgent context.
- Mail is agent-only. Address either `user` alone or one/more agents in each
  message; split messages instead of mixing those audiences.
- Prefer explicit recipients over broad broadcast when scope is narrow.
- Keep automation focused on objective reminders, not chat noise.

A new Mail sent within the same Group to explicitly named agents can return
`mail_recipient_advisories` with a `mail_advisory` explanation. These report
the daemon's snapshot when the Mail was written: an agent may be disabled, its
Group paused or stopped, or its managed runtime reported as not running. Mail
does not start an agent or resume a Group. Send, or delivery of the existing
Mail, can request delivery to an enabled agent in an active Group; delivery can
still fail or remain unconfirmed.

The optional result does not assess the running state of native sessions or Web
Models, and it is not returned for recipient selectors, retries, cross-Group or
Connect sends. A result without the field does not mean the Mail was read.

## 9) Escalation Checklist

If an issue repeats:

1. Collect evidence:
   - group id
   - agent ID
   - event ids
   - recent `cccc tail -n 100`
2. Capture reproducible sequence.
3. Classify severity (`P0/P1/P2`).
4. Register fix or risk in release findings.

## 10) Group Space (NotebookLM) Runbook

### Activate the provider

Connect Google from the Notebook settings in CCCC Web. That flow stores the
credential and provider state used by the daemon. No feature toggle or
environment variable is required.

### Validate control plane

```bash
cccc space credential status
cccc space health
```

### Validate explicit local-file ingestion

Create a supported file under the attached scope and ingest it explicitly.
The native daemon rejects paths outside that scope before any provider write.

```bash
cccc space ingest --lane work --kind resource_ingest \
  --payload '{"source_type":"file","file_path":"space/spec.md","title":"Spec"}'
```

Expected: the result contains the created NotebookLM `source_id`.

### Disconnect safely (core workflows keep running)

Use **Disconnect** in the Notebook settings' **Google Account** card to remove this machine's
stored credential and disable provider access from this installation.

Expected after disconnect:

- Group Space operations may return degraded/disabled provider results.
- Core CCCC chat, task and agent workflows continue normally.
