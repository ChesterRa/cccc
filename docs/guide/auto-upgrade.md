# Native Auto-Upgrade (`cccc upgrade`)

CCCC provides a built-in `cccc upgrade` command and an optional, off-by-default background upgrade loop for replacing the `cccc` binary safely while keeping managed agents running.

## CLI Usage

Running `cccc upgrade` without a mode flag defaults to `--check` (safe, read-only).

```bash
cccc upgrade                                # Same as --check (read-only)
cccc upgrade --check                        # Check whether a newer release is available
cccc upgrade --check --json                 # Machine-readable JSON output
cccc upgrade --dry-run                      # Inspect daemon, verify SHA256SUMS, print planned steps
cccc upgrade --apply                        # Verify, swap binary keeping agents alive, verify health
cccc upgrade --apply --version v0.4.79      # Target a specific release tag
cccc upgrade --check --repo owner/cccc      # Override the configured GitHub repository
```

### Flags

| Flag | Description |
| --- | --- |
| `--check` | Check whether a newer release (or `--version`) is available without modifying files or restarting the daemon. Default when no mode flag is given. |
| `--dry-run` | Inspect the live daemon, resolve and verify release metadata and `SHA256SUMS`, and print planned apply steps without touching binaries or restarting. Conflicts with `--apply`. |
| `--apply` | Download and verify the release, back up the current binary, swap in place while keeping agents alive, verify post-swap health, and automatically roll back on failure. Conflicts with `--check` and `--dry-run`. |
| `--json` | Emit structured JSON output instead of human-readable text. |
| `--version <TAG>` | Target a specific release tag (for example, `v0.4.79`) instead of the newest matching release. |
| `--repo <OWNER/REPO>` | Override the configured GitHub repository (defaults to `settings.yaml` `auto_upgrade.repo` or `ChesterRa/cccc`). |

### Exit Codes

| Code | Meaning |
| --- | --- |
| `0` | Success (`up_to_date`, `available`, `dry_run`, or `applied`). |
| `10` | Deferred or held (`upgrade.lock` busy, operator `hold` file, `recovery-hold.json`, or `rollback-latch.json` active). |
| `20` | Upgrade failed post-swap verification and automatically rolled back to the previous binary (sets `rollback-latch.json`). |
| `1` | Failed (network/verification error, unverified rollback, or daemon error). |

## Release Verification (`SHA256SUMS`)

Every `--dry-run` and `--apply` run verifies release integrity **fail-closed** before extracting the archive or modifying any file on disk:

1. Fetches release metadata for the configured repository and selects the requested `--version` (or newest non-draft release for the configured `channel`: `stable` or `rc`).
2. Resolves the platform release archive and requires a sibling `SHA256SUMS` asset in the same release.
3. Computes the SHA-256 digest of the downloaded archive and checks it against `SHA256SUMS`. Missing checksums, malformed lines, or digest mismatches abort immediately without touching the installed binary.
4. Extracts only the `cccc` binary from the archive, rejecting symlinks, path traversal entries, and empty binaries.

## Keep-Agents Swap & Systemd Awareness

During `--apply`, `cccc upgrade` replaces the daemon executable without terminating running agents:

1. Acquires an exclusive lock at `$CCCC_HOME/upgrade/upgrade.lock`.
2. Checks hold and latch files before making changes.
3. Snapshots the live daemon (`pid`, executable path, SHA-256, version, and running agents) and backs up the current binary to `$CCCC_HOME/upgrade/backup/` with `fsync` and SHA-256 readback verification.
4. Stops **only** the daemon via the `preserve_agents` (`--keep-agents`) shutdown path and validates the confirmed shutdown receipt so running agents stay alive.
5. Atomically swaps the verified binary into place (temporary file in the same directory, `fsync`, preserved executable permissions, atomic `rename`, and parent-directory `fsync`) and confirms the on-disk SHA-256 digest.
6. Restarts only the daemon and verifies post-swap health.

### Systemd (`Restart=always` and `KillMode=control-group`)

When the daemon runs under a systemd service unit, `cccc upgrade` inspects the unit's cgroup and properties (`ActiveState`, `MainPID`, `NRestarts`, `Restart`, `KillMode`):

- **Never calls `systemctl stop`**: Under `Restart=always` and `KillMode=control-group`, invoking `systemctl stop` would kill preserved agent processes in the service cgroup (and potentially the upgrade caller itself).
- If the upgrade caller itself runs inside the daemon unit's cgroup and the unit's `KillMode` would kill cgroup siblings (`control-group` or `mixed`), the apply is handed to a detached transient `systemd-run` unit outside that cgroup; the parent returns the child's recorded outcome. On a non-root `User=` unit, `systemd-run --system` requires polkit authorization; without it the hand-off fails closed before anything is touched.
- Only units whose `MainPID` is the daemon itself are supported: a supervising `ExecStart` that spawns the daemon is held before any change rather than discovered and rolled back after the swap.
- Right after the `preserve_agents` shutdown is confirmed, queued `stop`/`restart` jobs for the unit are cancelled. This shrinks the `Restart=always` race window but cannot eliminate it — an auto-restart that already fired, or one scheduled after `RestartSec` with no queued job, can still start the daemon onto the pre-swap binary. A lost race is caught by the post-swap live-executable SHA-256 and version checks and rolled back.
- After the `preserve_agents` daemon exit and binary swap, `cccc upgrade` re-inspects the unit and only calls `systemctl start` if the unit is inactive or failed; a failed reinspection is treated as "needs start" rather than reusing stale state.
- If an upgrade aborts or rolls back, `cccc upgrade` cancels any queued `stop` or `restart` jobs for the unit so systemd does not tear down the restored daemon or preserved agents afterward, and always attempts to restore the backup binary and restart the daemon — writing a recovery hold if either step fails so a down host is never left silent.

## Automatic Rollback & State Files

After restarting the daemon, `cccc upgrade --apply` verifies:

- A new daemon PID answered within the readiness timeout.
- The running daemon reports the expected target version.
- Every previously running agent is still present after reattachment.
- Under systemd, the unit's `NRestarts` counter stayed within one auto-restart of its pre-swap value — the daemon's own exit may legitimately trigger a single `Restart=always` restart, but a larger climb means the unit is flapping.

If any health check fails, `cccc upgrade` automatically restores the backed-up binary atomically, verifies the restored binary's SHA-256 digest, restarts the daemon, and broadcasts a loud warning notice to active groups.

All upgrade state lives under `$CCCC_HOME/upgrade/`:

| File | Purpose |
| --- | --- |
| `last.json` | Record of the most recent upgrade attempt (attempt ID, timestamp, mode, status, versions, PIDs, preserved agents, systemd unit, cancelled jobs, reason). |
| `rollback-latch.json` | Written after a verified automatic rollback (`exit 20`). Blocks further automatic or manual `--apply` attempts until an operator inspects `last.json` and removes the latch. |
| `recovery-hold.json` | Written if rollback restoration itself fails verification (`exit 1`). Blocks further `--apply` attempts until manual recovery is completed and the file is removed. |
| `hold` | Optional operator hold file. When present, blocks all `--apply` attempts (manual and automatic) with exit code `10`. |
| `upgrade.lock` | Exclusive lock preventing concurrent upgrade attempts. |
| `backup/` | Timestamped/attempt-scoped backups of previous binaries. |

## Opt-In Automatic Mode

Automatic background upgrades are **off by default** (`enabled: false`). To opt in, add an `auto_upgrade` block to `$CCCC_HOME/settings.yaml`:

```yaml
auto_upgrade:
  enabled: true
  mode: notify_only          # notify_only (default) | apply
  channel: stable            # stable (default) | rc
  pin_tag: null              # optional exact tag, e.g. "v0.4.79"
  repo: ChesterRa/cccc       # GitHub repository (owner/repo)
  check_interval_hours: 24   # check cadence in hours (default: 24, minimum: 1)
```

### Modes

- **`notify_only`** (default when enabled): Checks at `check_interval_hours` cadence for a newer release matching `channel` (or `pin_tag`) and broadcasts a loud notice to active groups in the ledger and UI without modifying binaries.
- **`apply`**: Checks `$CCCC_HOME/upgrade/hold`, `recovery-hold.json`, and `rollback-latch.json` first. If any hold or latch file is present, apply is blocked and a warning notice is broadcast without downloading or touching binaries. Otherwise, runs the same verified keep-agents apply and automatic rollback flow as `cccc upgrade --apply`, broadcasting a loud ledger/UI notice on apply or rollback.

### Pausing Automatic Upgrades with the Hold File

To pause automatic (and manual) `--apply` runs during maintenance without editing `settings.yaml`, create the hold file:

```bash
printf "maintenance window\n" > "${CCCC_HOME:-$HOME/.cccc}/upgrade/hold"
```

Remove the file to resume:

```bash
rm -f "${CCCC_HOME:-$HOME/.cccc}/upgrade/hold"
```
