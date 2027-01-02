# CCCC Daemon API/IPC Contract v1

Status: Draft (for CCCC v0.5.x ecosystem)

This document defines the **daemon-facing client contract** for CCCC: how a client (CLI/Web/MCP bridge/SDK) discovers the daemon endpoint, frames requests, and calls daemon operations.

It is intentionally narrow:
- **CCCS v1** (`docs/standards/CCCS_V1.md`) defines the *semantic collaboration substrate* (event envelope + kinds + delivery/read/reply facts).
- This document defines the *transport + RPC layer* used by CCCC today (newline-delimited JSON over a local socket/TCP).

## 0. Conformance Language

The key words **MUST**, **MUST NOT**, **SHOULD**, **SHOULD NOT**, and **MAY** in this document are to be interpreted as described in RFC 2119.

## 1. Goals and Non‑Goals

### 1.1 Goals

Daemon IPC v1 MUST provide:
- A **stable request/response envelope** with a **normative error shape** suitable for SDKs.
- A **cross-platform local transport** (Unix socket where available; TCP fallback).
- A **single-writer control plane** for group state, actors, messaging, inbox, and context.

### 1.2 Non‑Goals

Daemon IPC v1 does NOT standardize:
- Remote authentication/authorization or multi-tenant security.
- Any specific workflow engine or prompting strategy.
- A browser-friendly HTTP API surface (this document is socket/TCP oriented).

## 2. Terminology

- **CCCC_HOME**: The single global runtime home directory (default `~/.cccc/`).
- **Daemon**: The single-writer process that owns group state and appends to ledgers.
- **Client**: Any process calling daemon operations (CLI/Web/MCP/SDK).
- **Group / Actor / Scope / Ledger**: As defined in CCCS v1.
- **Principal (`by`)**: A string identity such as `"user"`, `"system"`, an `actor_id`, or a service principal.

## 3. Endpoint Discovery (Normative)

Clients MUST discover the daemon endpoint via a daemon-written descriptor file:

- Path: `${CCCC_HOME}/daemon/ccccd.addr.json`

`CCCC_HOME` resolution:
- If the `CCCC_HOME` environment variable is set, clients MUST use it as the base directory.
- Otherwise, clients MUST use the default `~/.cccc/`.

If the descriptor file is missing or invalid, a client MAY fall back to:

- Unix socket default: `${CCCC_HOME}/daemon/ccccd.sock` (only if AF_UNIX is supported)

### 3.1 `ccccd.addr.json` Schema

The daemon writes a JSON object with the following fields:

```json
{
  "v": 1,
  "transport": "unix",
  "path": "/home/alice/.cccc/daemon/ccccd.sock",
  "host": "",
  "port": 0,
  "pid": 12345,
  "version": "0.4.x",
  "source_id": "<selected-source-fingerprint>",
  "ts": "2026-01-13T12:34:56Z"
}
```

Rules:
- `v` MUST be `1`.
- `transport` MUST be `"unix"` or `"tcp"`.
- If `transport == "unix"`, `path` MUST be a non-empty filesystem path.
- If `transport == "tcp"`, `host` MUST be a connectable host (typically `127.0.0.1`) and `port` MUST be a positive integer.
- `source_id` is optional diagnostic metadata: the daemon build's fingerprint
  of selected CCCC source inputs. It does not identify the executable bytes,
  cached tool declarations, or the process that handled a particular request.
- Clients MUST treat unknown fields as ignorable metadata (but SHOULD preserve them if re-writing).

### 3.2 Daemon Runtime Files (Non-normative)

CCCC uses these files under `${CCCC_HOME}/daemon/`:
- `ccccd.addr.json`: endpoint descriptor (this spec)
- `ccccd.sock`: Unix socket path (POSIX default)
- `ccccd.pid`: daemon process id (best-effort)
- `ccccd.log`: daemon log file (best-effort)

### 3.3 Endpoint Configuration (Non-normative)

Daemon endpoint selection is controlled by environment variables:
- `CCCC_DAEMON_TRANSPORT`: `"unix"` or `"tcp"` (default: `"unix"` on POSIX, `"tcp"` on Windows)
- `CCCC_DAEMON_HOST`: bind host for TCP (default: `127.0.0.1`)
- `CCCC_DAEMON_PORT`: bind port for TCP (default: `0` meaning “choose a free port”)

The native daemon rejects every non-loopback TCP host before binding. Daemon IPC
has no authentication and cannot be exposed with `0.0.0.0`, a LAN address, or a
public address. Use the authenticated Web API for remote access.

## 4. Transport and Framing (Normative)

### 4.1 Transport

Daemon IPC v1 uses a stream transport:
- Unix domain socket (`transport="unix"`) where available.
- TCP (`transport="tcp"`) for cross-platform fallback.

Security note: there is **no authentication** at this layer. TCP bindings MUST remain loopback-only.

### 4.2 Framing: NDJSON

For all non-streaming operations, requests and responses are framed as:
- **One JSON object per line**, delimited by a single `\n` (newline).
- Encoding MUST be UTF‑8.

Baseline behavior:
- A daemon MAY accept multiple request lines on one connection or close the connection after any response.
- When multiple requests are accepted, they are processed strictly serially and produce one response line each.
- Clients MUST NOT pipeline requests (there is no request id / multiplexing in v1).
- Clients MUST tolerate the daemon closing a connection after any response and reconnect through endpoint discovery before the next request. The reference non-streaming client opens a fresh local connection for each call because v1 has no request id with which to make a close-versus-write race safely replayable.

### 4.3 Size Limits

Implementations MUST respect practical line limits to avoid truncation:
- **Request line limit (daemon receive):** the native daemon stops reading after 16 MiB without a newline; clients MUST keep request lines below this bound.
- **Response line limit (typical clients):** the reference client reader MAY cap a response line at ~4,000,000 bytes; daemons SHOULD keep single-response payloads below this bound.

Clients SHOULD treat truncated/invalid JSON as a transport failure. Once any request bytes
have been written, clients MUST NOT automatically replay the request after a send, read, or
decode failure unless the operation carries a daemon-enforced idempotency key. Retrying a
failure that occurred while establishing the connection is safe because no request was sent.

### 4.4 Streaming Upgrade: `term_attach`

`term_attach` is a special operation that **upgrades the connection**:
1) Client sends a normal request line with `op="term_attach"`.
2) Daemon sends a normal response line.
3) If the response is `ok=true`, the connection becomes a **terminal stream** until closed.

After upgrade, the stream is **not** NDJSON.

The stream semantics are implementation-defined but, in CCCC today:
- By default, the client receives raw PTY output bytes.
- A client that requests `bootstrap="snapshot_v1"` can receive one negotiated ANSI screen
  snapshot first, followed by raw PTY bytes after the snapshot's raw cursor fence.
- The client MAY write raw bytes as input.
- The daemon MAY allow only one writer at a time (others become read-only).
- A daemon MAY close an attachment that falls behind its bounded retained-output
  window. A reconnecting client SHOULD resume from its last fully consumed byte
  cursor using `since`; the handshake clamps an expired cursor to retained history.

Input is serialized per runtime session, without holding lifecycle synchronization
across PTY I/O. An input transaction remains bound to that session: stopping and
restarting an Actor MUST NOT route an old payload or submit-key suffix into its
replacement. Writer ownership MUST be checked before starting an attachment input
transaction. Partial or cancelled writes MUST NOT be reported as fully submitted.
The Linux implementation uses nonblocking PTY readiness waits so backpressure
remains responsive to cancellation, writer revocation and hangup; bytes already
accepted by the PTY cannot be recalled. Other platforms retain their native PTY I/O.
The reference daemon closes a terminal attachment if one input batch cannot be
written within 30 seconds, releasing its writer ownership. This bounds a stalled
input stream even when pending writes prevent observing client EOF. It does not
limit idle viewing time or stop the Actor.

Out-of-band control:
- Control operations (e.g., `term_resize`) MUST be performed over a separate concurrent daemon connection.

### 4.5 Streaming Upgrade: `events_stream` (Optional)

`events_stream` is an optional operation that upgrades the connection into a **push event stream** for reactive clients (Web/IDE/bots).

1) Client sends a normal request line with `op="events_stream"`.
2) Daemon sends a normal response line.
3) If the response is `ok=true`, the connection remains open and the daemon pushes NDJSON items indefinitely.

After upgrade, the stream is **NDJSON**, but it is no longer request/response: the daemon becomes the writer.

Stream item (recommended envelope):
```ts
type EventStreamItem =
  | { t: "event"; event: CCCSEventV1 }
  | { t: "heartbeat"; ts: string }
  | { t: string; [k: string]: unknown } // forward-compatible extension
```

Rules:
- Clients MUST ignore unknown `t` values.
- `heartbeat` items MUST NOT be appended to the group ledger; they are transport-level keepalives.
- Streams are best-effort: clients MUST tolerate disconnects, duplicates, and gaps (use `inbox_peek` or a ledger read to reconcile).

### 4.6 Streaming Upgrade: `presentation_browser_attach` / VNC attach (Optional)

`presentation_browser_attach` upgrades the connection into a daemon-local **browser-surface control stream** for a slot-scoped Presentation browser session.
The same stream envelope is reused by other projected browser attach operations, including provider-auth and Web Model browser surfaces.

1) Client sends a normal request line with `op="presentation_browser_attach"`.
2) Daemon sends a normal response line.
3) If the response is `ok=true`, the connection remains open and becomes a bidirectional NDJSON stream.

After upgrade:
- The daemon pushes `state` and `frame` items for the active browser surface session.
- The client MAY send browser-control commands such as navigation, click, scroll, key, text, resize, and close.
- Only one active controller MAY be attached at a time for a given slot browser surface session.
- If a matching `*_vnc_attach` operation succeeds, the connection upgrades into a raw RFB/VNC byte stream instead of NDJSON. VNC attach is an optional viewer transport; browser control and delivery semantics remain owned by the daemon runtime.

Recommended daemon-to-client items (CCCC v0.4.x behavior):
```ts
type PresentationBrowserStreamItem =
  | {
      t: "state"
      active: boolean
      state: "starting" | "ready" | "failed" | "closed" | "idle"
      message: string
      error?: Record<string, unknown>
      strategy?: string
      url?: string
      width?: number
      height?: number
      started_at?: string
      updated_at?: string
      last_frame_seq?: number
      last_frame_at?: string
      controller_attached?: boolean
    }
  | {
      t: "frame"
      seq: number
      captured_at: string
      mime: "image/jpeg"
      data_base64: string
      width: number
      height: number
      url: string
    }
  | {
      t: "error"
      code: string
      message: string
    }
```

Recommended client-to-daemon commands (CCCC v0.4.x behavior):
```ts
type PresentationBrowserCommand =
  | { t: "ping" }
  | { t: "navigate"; url: string }
  | { t: "back" }
  | { t: "refresh" }
  | { t: "click"; x: number; y: number; button?: "left" | "middle" | "right" }
  | { t: "scroll"; dx?: number; dy?: number }
  | { t: "key"; key: string }
  | { t: "text"; text: string }
  | { t: "resize"; width: number; height: number }
  | { t: "close" | "disconnect" }
```

Rules:
- Clients MUST treat unknown `t` values as ignorable forward-compatible extensions.
- The browser-surface stream is best-effort and ephemeral; clients MUST be able to reconnect and recover via `presentation_browser_info` / `presentation_browser_open`.
- The stream is daemon-local runtime state and MUST NOT be treated as persisted Presentation card state.

## 5. Request/Response Envelope (Normative)

Daemon IPC v1 uses the envelope defined in `crates/cccc-contracts/src/ipc.rs`.

### 5.1 Request

```ts
interface DaemonRequestV1 {
  v: 1
  op: string
  args?: Record<string, unknown> // default {}
}
```

Rules:
- `v` MUST be `1`.
- `op` MUST be a non-empty string (snake_case in CCCC v0.4.x).
- Clients MUST NOT send unknown top-level fields (the daemon is strict at the envelope level).
- `args` keys are defined per operation. The message-write operations in §8.6 reject keys they do not accept with `unknown_arguments`; other operations may ignore them.

### 5.2 Response

```ts
interface DaemonResponseV1 {
  v: 1
  ok: boolean
  result: Record<string, unknown> // default {}
  error?: DaemonErrorV1 | null
}

interface DaemonErrorV1 {
  code: string
  message: string
  details: Record<string, unknown> // default {}
}
```

Rules:
- `v` MUST be `1`.
- If `ok == true`, `error` MUST be omitted or `null`.
- If `ok == false`, `error` MUST be present.
- Clients MUST NOT expect a stable schema for `result` beyond what each `op` specifies.

## 6. Error Model (Normative)

The error envelope shape in §5.2 is **normative**: daemons MUST return errors using this shape for all application-level failures.

### 6.1 Error Code Conventions

- `error.code` MUST be a stable, machine-readable token.
- `error.message` MUST be human-readable.
- `error.details` MUST be a JSON object (may be empty).
- The set of `error.code` values is an open set; clients MUST handle unknown codes gracefully.

Common codes used by CCCC v0.4.x include (non-exhaustive):
- `invalid_request`, `unknown_op`
- `missing_group_id`, `group_not_found`
- `missing_actor_id`, `actor_not_found`, `actor_not_running`, `not_pty_actor`
- `permission_denied`
- `invalid_patch`, `invalid_template`, `confirmation_required`
- `unknown_arguments` (message writes; see §8.6, Message write arguments)

## 7. Operation Conventions

### 7.1 Identity and Permission Parameters

Many operations accept:
- `group_id`: target group identifier (string)
- `actor_id`: target actor identifier (string)
- `by`: principal string indicating who is acting (default varies by op)

Authorization is enforced by the daemon (see `crates/cccc-core/src/permissions.rs`
and the operation-level checks in `crates/cccc-daemon/src/ops/`).
Daemon IPC v1 has **no authentication**. The practical trust boundary is OS-level access control to the local socket / localhost port.

Local-trust model (CCCC v0.4.x behavior):
- If an operation accepts `args.by`, the daemon treats it as a caller-provided principal hint and uses it for attribution (ledger `event.by`) and permission checks.
- If `by` is omitted or blank, the daemon uses an operation-specific default (often `"user"`).

Security note:
- In a local-trust deployment, any process that can connect to the daemon can spoof `by`. Do not treat `by` as a security boundary.
- Remote/multi-tenant authentication is out of scope for v1.
- `daemon/web_runtime.json` holds a client key, new at every Web start and distinct from the key
  that proves the Web's identity. While the instance has no access tokens, `cccc im`, `cccc space auth` and `cccc update`, and
  the daemon when it passes a bridge change on, present an HMAC-SHA256 of the fixed string
  `cccc-local-client-v1` under that key as a Bearer credential. The Web MUST accept it only for
  the changes those callers make, only from a direct loopback connection without forwarding
  headers, and never in read-only mode or from a cookie. The file has mode 0600 on Unix. On
  Windows it inherits permissions from its directory.

### 7.2 Event Objects

Many operations return or include ledger events. Event envelopes follow the
CCCC/CCCS v1 shape (see `crates/cccc-contracts/src/event.rs` and
`docs/standards/CCCS_V1.md`).

## 8. Operation Catalog (Normative for v1)

Unless otherwise stated:
- All operations use the request/response envelope in §5.
- All args live under `request.args`.
- All returned values live under `response.result`.

### 8.1 Core

#### `ping`

Args: none

Result:
```ts
{
  version: string;
  implementation: "rust";
  pid: number;
  ts: string;
  ipc_v: 1;
  capabilities: Record<string, unknown>;
  compatibility?: string;
  build?: { source_id: string };
  executable?: string | null;
  retained_agents?: Array<{
    group_id: string; actor_id: string; actor_created_at: string;
    generation: string | null; owner_id?: string;
  }>;
  retained_group_terminals?: Array<{
    group_id: string; generation: string; owner_id: string;
  }>;
}
```

Notes:
- SDK-compatible daemons MUST return `ipc_v: 1`; omitting it is interpreted as IPC version `0`.
- The bundled daemon MUST identify its implementation as `rust`.
- `compatibility`, when present, is an implementation-specific compatibility identity; clients MUST NOT infer compatibility from the implementation name alone.
- SDK-compatible daemons MUST return a `capabilities` feature map. The native
  daemon advertises supported `events_stream`, `remote_access`, optional
  browser-attach operations, and optional terminal-attach extensions here.
- `actor_avatar_update=true` advertises the avatar update operation. The
  operation still applies its normal authorization and argument checks.
- Each optional browser stream is advertised under its exact operation name (`presentation_browser_attach`, `presentation_browser_vnc_attach`, `space_provider_auth_browser_attach`, `space_provider_auth_browser_vnc_attach`, `web_model_browser_attach`, or `web_model_browser_vnc_attach`). `true` means the daemon recognizes that streaming upgrade; `false` means callers MUST use another product surface or treat the operation as unavailable.
- A product implementation MAY serve an equivalent ephemeral browser surface directly through its local Web port. That does not make the daemon IPC upgrade supported: the exact daemon capability MUST remain `false` unless that daemon recognizes and serves the operation itself.
- `term_attachment_status=true` means `term_attach` returns a positive
  `attachment_id` and the daemon implements writer-ownership status checks for
  that ID. `term_attach_snapshot_v1=true` means callers may request
  `bootstrap="snapshot_v1"` and receive `initial_output` metadata. Clients MUST
  retain the baseline replay-stream behavior when either extension is false.
- Clients SHOULD probe operation support independently; a recognized operation may reject empty probe arguments, but MUST NOT return `unknown_op`.
- Clients MUST NOT probe an unadvertised browser attach operation merely to discover support: a successful probe upgrades the connection and may acquire the only controller. They SHOULD consult the exact capability first.
- Clients MUST use protocol, compatibility, and capability fields instead of exact product-version equality.
- Optional `build.source_id` is a SHA-256 fingerprint of the Rust workspace source,
  manifests/lockfile and bundled resources (root and crate-local `resources/`
  trees), compiled into the running process. It
  distinguishes same-version source changes, including uncommitted changes, without
  requiring Git at build/run time. It is diagnostic metadata, not a binary checksum
  or protocol compatibility gate. Web assets are identified separately by authenticated Web
  `ping` (`web.assets_id` and `web.entry_script`), using the same asset source as
  HTTP delivery. Release builds inspect their immutable embedded bundle; source-run
  debug builds inspect the current disk bundle, including frontend-only rebuilds.
  Unavailable assets report null identities rather than old build-time values.
  Unauthenticated health responses remain minimal.
- `cccc doctor` includes its own build and the daemon's reported build. MCP
  `initialize` includes the server's build under `_meta["cccc/build"]`; this reports
  the MCP process actually answering, not the executable currently on disk.
  MCP `initialize` also returns `instructions`: a fixed English note of at most 512
  characters saying that CCCC offers optional skills and MCP servers for named kinds of
  work, and pointing to `cccc_capability_search` and `cccc_capability_use`. Voice
  secretary task sessions, which cannot see those tools, receive no `instructions`. The
  Web model connector's MCP 2026-07-28 `server/discover` result carries the same note.
  Clients decide whether and how to show it to the model; it changes no tool,
  permission or capability state.
- `executable` is the effective daemon executable path for local diagnosis. Web
  exposes local paths only to administrators requesting `include_home`; ordinary
  authenticated ping and all health projections omit the executable path.
- Ordinary business commands MUST NOT stop, signal, or replace a reachable daemon. Implementation replacement is restricted to explicit daemon lifecycle commands.
- `retained_agents`, when present, lists members found when this daemon took
  control of their holders at startup. For browser members, Web confirms its
  connection separately when it publishes the retained pages. Reading this
  startup result does not check current liveness.
  A missing field means that this startup result is unavailable, not that zero
  members were retained. Reads MUST NOT construct a session owner.
- `retained_group_terminals`, when present, lists the same-generation shells
  found in their owners at startup. The field records holder observations.
  Attachment and current liveness are checked by the Group terminal operations.
- Independent owners may supply `CCCC_MCP_BINDING_FILE` only in a managed
  member's controlled main MCP entry. Its stable absolute locator names a
  private, atomically replaced file containing canonical UUIDs `owner_id`,
  `instance`, and `launch_id`. The actual owner MUST publish it before provider
  launch or exact resume. The locator MUST survive display-name changes and
  MUST differ for a recreated Actor or a new Group resource generation. Stop
  retains the locator; committed Actor removal deletes it, and Group copies
  exclude it as runtime state. The binding associates the reserved launch but
  grants no tool authority and MUST NOT enter persistent provider-session
  fingerprints. A controller MUST NOT synthesize this evidence for an older
  owner. Controlled Codex and Claude entries use the locator where the tool
  process can report to its owner (not on Windows); voice jobs and
  user-configured entries do not. Absence is unknown, not proof that no MCP exists.
- A controlled stdio MCP may report its native process and compiled build to
  its owner's private socket. Registration API 1 uses `op: "mcp_register"`
  with `report` fields `registration: 1`, `instance`, `launch_id`, `version`,
  `source_id`, and `mcp_contract`. Success is `result: "mcp_registered"` with
  the same registration API, instance, and launch ID. Added fields are ignored.
  These observations are diagnostic, grant no authority, and MUST NOT gate
  initialization, tool availability or maintenance preservation. A bound MCP
  makes one finite registration attempt; failure is reported only on stderr,
  not as a failed initialization, and does not start a daemon or a retry loop.
  It reads the bounded regular binding file once and MUST NOT reinterpret a
  damaged file as valid evidence or relabel itself when that file changes.
- The owner derives the native peer identity from the socket, never a JSON PID.
  Registration does not acquire a control epoch or wait for provider Start.
  Another sample MUST NOT overwrite a still-live native instance; inaccessible
  metadata remains unknown. `source_controlled` describes the actual prepared
  launch, not later Group settings. Missing registration, unknown provenance,
  or an unobserved tool process does not make a runtime unsupported.
- Automatic update preservation checks tool compatibility once per CCCC
  build, independently of runtime names or tool-process enumeration. The
  candidate's `mcp_daemon_contracts` MUST include the running daemon's complete
  accepted set, `MCP_DAEMON_ACCEPTED_CONTRACTS`. This set describes implemented
  operations, fields and semantics, separately from a new MCP producer's
  `MCP_DAEMON_CONTRACT` and the Rust implementation-generation marker.
  Additions do not remove prior obligations. Successive checked updates carry
  every earlier accepted contract forward. Version or source labels alone
  establish neither compatibility nor incompatibility. A declaration that
  incorrectly claims unimplemented semantics is not detected by this set
  comparison; cross-build contract tests must exercise the behavior too.
- Actual owner protocols, current member creation identities and stable running
  state are still required. Preflight also accounts for enabled members of
  running, non-stopped registered Groups: absence from holder observations is
  not an empty cohort. An observed launch takes precedence over saved next-launch
  settings. Browser resources and remote connector state need their own actual
  ownership/lifecycle evidence; not appearing in a native holder does not
  authorize silently excluding them. Missing evidence or unreadable member
  configuration keeps preservation unconfirmed, without a runtime allowlist.
  External native memberships remain outside daemon-owned preservation; the
  global Voice Secretary uses its separate lifecycle gate.
- The explicit two-command maintenance path (`daemon stop --keep-agents`, then
  starting another executable) has no selected candidate and does not compare
  accepted tool-contract sets. Currently the only accepted tool contract is 1.
  Introducing a second contract or removing 1 requires defining the manual
  handoff/migration check in the same change; the automatic update check alone
  must not be presented as covering arbitrary manual replacement or downgrade.
- The stdio MCP bridge may wait up to 30 seconds for a missing daemon address or
  a refused/missing endpoint, within its existing whole-request deadline. It
  rereads the address before retrying and sends no application request until
  connected. It does not wait on malformed addresses or permission errors,
  auto-start a daemon, or retry an exchange once sending may have begun. An
  exchanged request with no confirmed response remains `OutcomeUnknown`.
  Ordinary lifecycle clients and stream upgrades retain their existing behavior.
- A supervised local update MAY reserve this home's next startup through a
  private `update/active.json` intent. The startup gate MUST refuse ordinary
  starts, including adoption of an already-running daemon, while that intent
  is active. It reports `update_in_progress` and a recovery instruction. An
  ordinary CLI startup
  MAY complete recovery of an interrupted Local restart first, after confirming
  the recorded update host's exit by native identity and claiming the daemon
  lock. It MUST report the interrupted restart as abandoned and leave the
  executable files intact. A Release update is settled as described next, or
  through its explicit recovery action. An explicit replacement-host permit MUST match the recorded
  transaction directory and the actual executable's target version and compiled
  source identity. This exact-candidate check is not an assertion of protocol
  compatibility or an independent artifact checksum.
- The replacement host of a Release update MUST durably record `served` in the
  transaction directory after its Web listener is bound and before it answers
  anything. A host that cannot record this MUST NOT serve, and MUST NOT ask the
  installer to confirm. An ordinary start of the normal Web host MAY then settle
  an unfinished Release update, at most once for a transaction, without a
  recovery action. With the record it finishes the update and stays on the new
  version. Without it, it restores the previous program and starts that instead.
  Before changing anything it MUST hold the daemon lock and establish that:
  - the recorded host has exited, and the running image is the installed program
    and the recorded target build;
  - the relay record says that the files were replaced, and names the same
    source and target as the intent;
  - no installer phase of that host still runs. The host takes an exclusive
    lock on `phase.lock` in the transaction directory for every phase. On Unix
    the phase inherits it as standard input, so the lock outlives a host that
    dies. On Windows the host holds it, the phase runs in a Job that is closed
    when the host ends, and the installer's own exclusive lock keeps two phases
    from changing files at once;
  - to restore, the backup itself reports the recorded previous version, and the
    running build lists that version as one that reads what it writes before it
    confirms.

  It records the attempt durably first. If any condition cannot be established,
  it changes nothing and uses up no attempt. A start that saw an unfinished
  Release update and did not settle it MUST end, because another process may be
  replacing the program it runs. While another process holds the daemon lock or
  an installer phase runs, it says to start CCCC again afterwards; otherwise it
  gives the recovery instruction. Exhibit hosts,
  `daemon start` and `daemon run` never settle a Release update.
- If a replacement host for a Keep update fails before its Web listener opens,
  it MUST preserve the managed members when shutting down its daemon.
  The update remains recoverable. Losing its terminal interface before then is
  such a failure even if the listener opens afterwards, and that listener MUST
  NOT confirm the update. If the host receives an explicit ordinary stop before
  it detects the interface failure, it stops the members normally.
- Update intent schema 2 distinguishes `source: {kind: "release", install_dir}`
  from `source: {kind: "local", program, file_identity}`. A Local source reserves
  an executable image and performs no installation or restoration. Its record
  remains valid if the program path disappears; recovery MUST NOT interpret that
  absence as a completed rollback. A Local replacement-host permit MUST also
  match the running image's device, inode, size and modification time against
  the checked file. This observation comes from the file mapped as the running
  image (`/proc/self/exe` on Linux), not from the possibly replaced launch path.
  A compiled source identity does not
  cover Web assets and MUST NOT substitute for this file observation. Candidate
  self-checks declare readable intent and relay schemas independently; the host
  MUST check local restart support and both schemas before offering a restart
  into that build, and recheck the selected file before requesting shutdown.
  A Local restart MAY select the unchanged executable. A confirmation for
  the unchanged executable applies to the host run that offered it and
  identifies a specific transaction. A delayed request cannot restart the
  replacement host. The same file and source checks apply at handoff.
  Missing capability declarations
  establish no compatibility, even when their self-check can still be parsed.
  `restores` names the earlier versions that build restores by itself when an
  update to it ends before its Web serves. When the field is absent, callers
  cannot tell which versions the build restores.
- The daemon MUST check that intent both before acquiring its exclusive home
  lock and after acquisition, before process cleanup or session restoration.
  During this supervised handoff, file replacement or restoration MUST hold the
  actual `daemon/ccccd.lock`
  descriptor throughout the operation. A failed ping or a lock acquired and
  immediately released is insufficient. The persistent intent covers the gap
  between releasing that descriptor for exec and the replacement daemon's lock
  acquisition. Windows cannot replace a process: there the host releases its
  daemon and Web locks, starts the selected program as its child in the same
  console, waits for it and returns its exit code. A direct child of the
  recorded host, matched by native process identity, acts for that host. These
  are its supervised daemon, which decides a preserving stop, and the program
  that completes the handoff. An intent MUST NOT be silently removed merely because its host
  died. It may be cleared after successful installation confirmation, confirmed
  cleanup of an unapplied update, or successful rollback or recovery.
  Recovery MUST also refuse to take over another still-live update host, using
  native process identity rather than PID alone. Intent reads MUST NOT construct
  a daemon or other runtime work. An unreadable or invalid intent MUST continue
  to block startup with `update_in_progress`, identify `update/active.json` by
  its full path and the validation failure, and explain that the installation
  and interrupted transaction must be checked before manually removing that
  intent. These are local lifecycle boundaries, not new daemon IPC operations.
- Both installers support the same opt-in local handoff contract. Before executing
  a target release's installer in phases, the host MUST read its text and require
  the exact line `# CCCC_INSTALL_PHASE_API=1`. An older installer can ignore phase
  variables and run a complete installation, so it MUST NOT be executed to probe
  for this support. With `CCCC_INSTALL_PHASE` unset, the existing single-run
  installation behavior is unchanged.
- In phased mode, `CCCC_INSTALL_PHASE` is `prepare`, `apply`, `confirm`, or
  `abort`; `CCCC_INSTALL_TXN` names the existing absolute transaction directory,
  whose final component uses only `[A-Za-z0-9._-]` and does not start with a dot,
  and `CCCC_INSTALL_DIR` names the installation. The install lock binds the
  transaction's canonical directory, not just its final path component. It is
  acquired before writing staged installation files and retained across phase
  invocations until confirmation, successful abort, or confirmed apply rollback.
  This is the same `.cccc-install.lock` used by single-run installations, which
  are refused while that lock is held. On Windows the exclusive file handle
  serializes each operation. A persistent `.cccc-install.lock.txn` claim
  binds the transaction directory and both file hashes between invocations.
  A missing or dead lock holder alone MUST NOT authorize another transaction.
  `prepare` requires an explicit `CCCC_VERSION` and an existing standalone-owned
  installation; it downloads, verifies, and stages without stopping the daemon.
  The host stops the daemon and holds its actual home lock before `apply`, which
  replaces the files and retains the previous program. `confirm` discards that
  backup on Unix but retains the `applied` state. On Windows it first writes
  `confirmed` in the transaction directory, then retires the previous program.
  A running image can remain mapped after a successful confirmation or rollback.
  Cleanup retries on the next preparation and removes only retired files matching
  the recorded hashes. In either case an interruption before intent withdrawal
  cannot be mistaken for a rollback. The host removes the transaction directory
  after successful confirmation and intent withdrawal. `abort` restores a backup
  when available or discards unapplied staging.
- Installer results are stdout lines and count only with the corresponding exit
  status and transaction value: successful `prepare` reports
  `CCCC_INSTALL_STAGED=<install-dir>/<program>.cccc-install.<transaction-id>`
  where `<program>` is `cccc.exe` on Windows and `cccc` on Unix.
  Successful `apply` reports `CCCC_INSTALL_APPLIED=<version>`. After apply's
  preconditions pass, a failure that leaves or restores the original files ends
  the transaction, releases the lock, and reports
  `CCCC_INSTALL_ROLLED_BACK=<transaction-id>` with a nonzero exit status. A
  refused apply leaves the installation, transaction, and lock unchanged and
  reports no result line; a failed restoration retains its lock and backup.
  Neither counts as confirmed rollback; the host must finish it with `abort`.
  Successful `confirm` reports `CCCC_INSTALL_CONFIRMED=<version>`; successful
  `abort` reports `CCCC_INSTALL_ABORTED=<transaction-id>`. These successful
  outcomes exit zero. An applied transaction whose previous program is gone
  instead reports `CCCC_INSTALL_COMMITTED=<version>` and exits one from `abort`:
  it requires confirmation, not a claim of successful rollback. Recovery MUST
  verify that the installed program matches the recorded target build before
  keeping it and completing confirmation. Missing, mismatched, or failed results
  MUST NOT be treated as successful cleanup. An interrupted confirmation or an
  unapplied transaction may be finished after lock release only when no files
  belonging to that transaction remain in the installation. This phase interface
  is consumed across releases and MUST retain these meanings under API version 1.

#### `update_preservation_check` and `update_agent_observations`

These are local user reads for the host managing an attended restart or
update. Both require `by: "user"` and exactly the argument below. Group,
Actor and provider bindings are not accepted. Neither operation starts a
member, acquires an owner control stream or selects a shutdown.

- `update_preservation_check` takes `capabilities`, the candidate capability
  object defined under `shutdown_preserving_agents`. It returns
  `{ allowed: boolean, refusals: [...] }` in that operation's decision format.
  Its five-second observation is advisory. An unavailable result cannot
  authorize keeping work. The daemon checks again before selecting the stop.
- `update_agent_observations` takes an integer `budget_ms` from 1 through 3000.
  It returns `running` and `unconfirmed` agent identities in the exit receipt
  format, `unavailable_owners` (owner IDs) and `group_terminals` with its own
  `running` and `unconfirmed` identity lists. A partial response preserves
  confirmed observations. A failed read proves no absence.

#### `shutdown`

Args:
```ts
{ expected_pid?: number; request_id?: string; start_failed?: boolean } // request_id is a UUID
```

When `expected_pid` is present, it MUST be a positive integer matching the
receiving daemon's current process ID. A mismatch MUST return
`daemon_owner_mismatch` and MUST NOT begin shutdown. This optional fence lets a
lifecycle owner avoid stopping a replacement daemon after an IPC descriptor
handoff. Omitting `expected_pid` preserves the normal administrator shutdown
behavior.

A combined host whose own start failed sends `start_failed: true` to the daemon
it started. The daemon then ends with mode `preserve_agents` if it took over
live or unconfirmed work at startup, and with `stop` otherwise. An ordinary stop
omits the field or sends `false`.

Result:
```ts
{ shutting_down: true; request_id: string; mode: "stop" | "preserve_agents" }
```

The response acknowledges the shutdown request, not completed member stops.
Normal shutdown MUST attempt to stop all managed members, including members
retained across a previous maintenance exit. If supplied, `request_id` MUST be
echoed unchanged; otherwise the daemon generates a UUID. If Stop was
preselected by a signal or the foreground host rather than an IPC request, the
first valid `shutdown` request accepted for dispatch MUST bind its `request_id`
to that Stop without changing its mode. An implicit Stop MUST NOT be replaced by
`shutdown_preserving_agents`. Once an explicit request has selected the intent,
subsequent shutdown requests MUST return `shutdown_in_progress` rather than
replace it. Older implementations may omit `mode` and `request_id`;
clients MUST NOT infer a receipt or a member count from those omissions.

#### `shutdown_preserving_agents`

Args: the same optional `expected_pid` and UUID `request_id` as `shutdown`.
For an attended update, an optional `update` object contains
`{ transaction: string, candidate: { build: {version: string, source_id: string},
capabilities: { local_restart: boolean, preserve_agents: boolean,
intent_schemas: number[], owner_contracts: number[], mcp_registration_apis:
number[], mcp_daemon_contracts: number[] } } }`.
The transaction and candidate build MUST match this home's active update and
its actual host.
The daemon rechecks current holder and MCP observations while holding the
normal global write ownership and the runtime start permit. A busy start
MUST be refused rather than awaited while holding global write ownership.
Successful selection closes that same start permit before releasing it.
A definitive refusal before selection returns `keep_preflight_refused` with
error details `{ request_id, shutdown_requested: false, decision: { allowed:
false, refusals: [...] } }`. Refusals contain a stable code, optional Group,
Actor, owner and display-name fields, and a readable message. For an attended
update, `chet_unconfirmed` in this array means that a holder reports a Chet
start in progress or more than one holder reports a Chet session.
`member_manual_start_required` means that the gate described by
`runtime_manual_start_required` holds back a stopped DeepSeek member whose
saved Actor matches by ID and creation time, every holder was read, and no
more than one holder reports that member; other unconfirmed members keep
`member_state_unconfirmed`. Other errors,
including `shutdown_in_progress`, are not proof that shutdown was never
selected. Clients MUST retain the intent on an uncertain exchange and match
the final receipt before deciding how to recover. Without `update`, this
operation remains the explicit manual maintenance exit below; it establishes
no compatibility with a prospective replacement program.

Result:
```ts
{ shutting_down: true; request_id: string; mode: "preserve_agents" }
```

This explicit maintenance exit stops the collaboration daemon while independent
managed members continue running. A build for an operating system other than
Linux, macOS or Windows rejects it as `unsupported_platform`.
It MUST NOT wait for their active provider turns to complete. Scheduling and
new input routing stop with the daemon; the replacement daemon queries retained
execution facts before settling existing ledger claims. Unknown input outcomes
MUST NOT be replayed automatically.

An implementation that cannot retain independent owners MUST reject this
operation. A client receiving `unknown_op` or `unsupported_platform` MUST report
that preservation is unsupported and MUST NOT fall back to `shutdown`.
Adding an ignorable preservation flag to `shutdown` is not equivalent.

On implementations with independent session owners, the final exit report is
written atomically to `${CCCC_HOME}/daemon/shutdown-result.json` before the
daemon releases its home lock. The report has a version `v`, `daemon_pid`,
`request_id`, `mode` and three disjoint member arrays (`confirmed_stopped`,
`retained`, `unconfirmed`).
Each item has the same identity fields as a `retained_agents` item. The
session-owner UUID `owner_id`, when known, is taken from the actual holder for
all three arrays and for startup observations; older records may omit it.
Absence means the holder reference is unknown. Version 2 also requires
`stopped_group_terminals`, `retained_group_terminals` and
`unconfirmed_group_terminals`. Each Group terminal entry has `group_id`,
`generation` and `owner_id`. A receipt with no Group terminal entries uses
version 1, which carries only the member results. Any Group terminal arrays
it includes are empty. Chet is not a member and has no entry in either set
of arrays. A plain stop can confirm completion only when no members or Group
terminals remain retained or unconfirmed and Chet's stop is confirmed.
A retained terminal is the same running shell with its holder. Browser
attachment is separately observed. Readers MUST match the expected daemon PID
and, when known, request UUID. A new daemon
MUST clear the old report under its home lock before publishing its PID. An
offline ordinary stop MUST clear it under the home lock before it contacts any
holder, so that a stop that fails leaves no earlier `preserve_agents` report.
A missing, stale or unreadable report is unconfirmed, not a successful stop.
With the home lock held, the report on disk therefore belongs to the last
exit. The installer check of a staged program (`cccc update --installer-check`)
relies on this instead of a PID: with no daemon running, it allows the program
to be replaced only when no session owner holds its instance lock, or when that
report has a supported version and `mode: preserve_agents` and every holding owner answers
Hello within one deadline. It creates or changes no file under `CCCC_HOME`,
registers and reconciles nothing, and its locks end with it.

For Windows builds with independent owners, the single-run installer checks both
the installed and staged programs before replacing the executable. With
no live owners, success is silent. Otherwise success prints one compact JSON array sorted by owner ID.
Each entry has the fields `owner_id`, `instance`, `contract` and `pid`, in
that order, for a verified Hello. Both arrays MUST match exactly. Silent
success or an unknown check option in an older version cannot confirm a
live owner. When the installer itself stopped a running daemon, both checks
MUST report no live owners. A null stop receipt or a receipt with retained
or unconfirmed work prevents replacement. Older Windows versions without
independent ownership omit the receipt. A phased Web update instead uses the
host's candidate self-check, daemon decision, stop receipt and exclusive
daemon lock. Its installer never starts or stops a daemon.

Counts MUST come only from verified sets. Independent ownership and its private
contract are described in [CCCC_SESSION_OWNER_V1.md](CCCC_SESSION_OWNER_V1.md).

Browser members use the same member creation identity, with a generation that
includes the retained resource and target IDs. A retained browser in the stop
report or startup takeover is evidence of resource retention. Actual Web
reattachment requires a successful complete page publication in the current
holder control epoch. An old saved mapping alone remains unconfirmed. An
unmapped login profile still participates in preservation and cleanup checks,
without inventing a member for the result lists.

Remote ChatGPT Dots and Grok Webhook members retain their existing saved route,
binding revision, epoch, wake and canonical unfinished turn. They do not acquire
a synthetic session owner. The preservation check reads the published connector
and Group documents without taking the connector write lock or creating files.
An idle or unconfigured member with no unfinished work is an empty resource set;
an unreadable, conflicting or identity-mismatched saved route is refused with
`remote_resource_unconfirmed`, rather than a suggestion to await startup. One
mismatch is exempt: a Grok route saved before webhook delivery has no
`transport`. When it is the member's only route, stored under the member's key
with its current generation and a `revision`, the member has no unfinished
canonical turn, and every non-revoked Grok connector has a Routine map that is
absent or an object without a state for the member, the member is an empty
resource set. Webhook delivery and claims require the webhook transport, and
retry requires a configured Routine.

For `preserve_agents`, an active canonical/private execution or a current
nonterminal wake is reported in `unconfirmed`, with `generation: null` and no
`owner_id`. It MUST NOT be called reattached, running or confirmed stopped on
the strength of a persisted route. Completed wakes and idle members add no row.
A terminal failed delivery retains its saved state and existing failure status
without becoming a permanent maintenance activity row. This does not revoke a
late Grok claim; Dots still requires its existing live wake/subscription checks.
No new claim expiry or automatic work replay is introduced. Ordinary `shutdown`
keeps its existing semantics.

Post-restart observations preserve independently verified local holder results
when remote facts become unreadable or conflicting. Such remote facts add no
new activity observation; unfinished work in the matching stop receipt remains
unconfirmed. Preflight and the final preservation receipt still fail closed.

These observations prove local state retention, not cloud-process continuation.
During restart the HTTP endpoint can be unavailable, and a cloud tool call can
fail or end that run. Inspect the original turn and result before using the
existing resolve/recovery entry; retry original input only after confirming it
was not accepted. The maintenance operation MUST NOT silently issue a new turn.

#### Local browser resources

Independent-holder implementations expose these private local operations. All
require `by: "user"` and reject Group, native-session and Actor/cloud bindings.
This is operation policy, not authentication; local IPC uses its OS boundary.
The table omits the required `by` field for brevity.

| Operation | Arguments | Result |
| --- | --- | --- |
| `browser_resources` | `{}` | `{ resources: BrowserResource[] }` |
| `browser_resource_ensure` | `{ profile, mode, width, height, proxy, programs? }` | `{ resource: BrowserResource }` |
| `browser_resource_pages_set` | `{ resource_id, instance, sessions }` | `{ resource: BrowserResource }` |
| `browser_resource_close` | `{ resource_id, instance }` | `{ closed: true }` |

`profile` is an absolute canonical directory. `mode` is `{ kind: "headless" }`
or `{ kind: "system", background: boolean }`. `proxy` is null or normalized
`{ server, bypass_list }`, without credentials, arbitrary arguments or environment.
For a new browser the private Web can supply `programs` with its resolved
`browser` path, system browser `channel`, `xvfb` and `x11vnc` paths, and
boolean `desktop_view` setting. Paths are absolute or null. UTF-8 paths use
JSON strings. Other paths use Serde's native `OsString` representation. A program that
could not be found matters only if the holder needs it for a new launch.
This input is omitted from resource snapshots. Without it, a new launch uses
the holder's own discovery.
Each session mapping contains `key`, optional `actor` creation identity
`{ group_id, actor_id, actor_created_at }`, `target_id` and opaque Web `state`.
The holder preserves Web state without interpreting its delivery protocol.

`BrowserResource` contains `resource_id`, `owner_id`, `instance`, those launch
settings, `websocket_url`, optional `display`/`vnc_port`, `strategy`, `metadata`,
`viewer` and `sessions`, plus `state` (`pending`, `ready`, `exited`, `unconfirmed`)
and nullable `error`. Connection fields may be absent outside ready state;
Ensure succeeds only with a ready resource. Existing browser dimensions are
returned unchanged when a shared profile is reused. Endpoints and profile paths are private local data;
they MUST NOT enter public health or MCP responses. See
[session ownership](CCCC_SESSION_OWNER_V1.md#browser-resources) for reservation,
capacity and cleanup rules. Unavailable observations are errors, never an
empty list. Reads create no holder. Mutations use global lifecycle ordering;
Ensure additionally requires the runtime-start permit. Unsupported platforms
return `unsupported_platform` and MUST NOT silently create a Web-owned browser.

#### `owned_process_recovery_list` / `owned_process_recovery_retry` / `owned_process_recovery_accept`

Review of the daemon owner's unresolved local process evidence. These operations
require explicit `by: "user"`; they reject Actor-bound or Group-scoped requests.
This is an operation policy, not transport authentication: local IPC remains
unauthenticated and relies on its operating-system access boundary. They are not
exposed as Actor MCP tools. Web exposes the review only to administrators and
refuses it in exhibit mode.

- `owned_process_recovery_list`: `{ by: "user" }`. It is read-only.
- `owned_process_recovery_retry`: `{ by: "user", id: string, version: string }`.
  Rechecks only that record and may attempt cleanup under the recorded policy.
- `owned_process_recovery_accept`: `{ by: "user", id: string, version: string }`.
  Accepts the remaining risk for that reviewed record without signalling it.

List returns `{ owner: "daemon", records: RecoveryRecord[], diagnostics:
RecoveryDiagnostic[] }`. A record contains `id`, an opaque `version`, `kind`
(`launch_intent`, `process_group`, or `opaque_evidence`), nullable
`created_at_unix_seconds`, `origin` (`same_origin`, `other_namespace`,
`previous_boot`, or `unknown`), a nonsecret `reason`, `retryable`, and
`acceptance_supported`. Current reasons include `launch_incomplete`,
`legacy_identity`, `identity_unconfirmed`, `foreign_namespace`, `origin_unknown`,
`cleanup_unconfirmed`, and `evidence_invalid`. An opaque artifact can contain
multiple old records; no contents are returned. Diagnostic entries contain
`reason`, a `hint`, and MAY include `relative_path`, relative to `CCCC_HOME`.
Clients MUST handle unknown codes without assuming that the evidence is absent.

Retry returns `{ owner, result: "cleared" | "still_pending", record,
diagnostics }`, where `record` is null when no longer present. Accept returns
`{ owner, accepted: true }`. A stale or missing record/version returns
`process_recovery_changed`; an unreadable or unavailable owner returns
`process_recovery_unavailable`. A retry can outlive a disconnected client;
clients MUST list again after an uncertain response rather than replay it.
An accepted record is an explicit risk acknowledgement, not proof that the old
local process or any remote work ended. It does not clear independent Voice
leases, resets or other cleanup gates. When interrupted source files cannot yet
be safely absorbed, records stay visible with `acceptance_supported: false`.

Web has a separate owner and ledger. The private Web review endpoint uses the
same record shape and version rule, but is serviced by the Web host holding its
own instance lock, not by the daemon operation above. For the daemon owner,
the Web host MAY review offline only while holding the daemon's exclusive owner
lock; if the lock is held it uses IPC. A failed IPC mutation is never replayed
through the offline path. Starting Web Voice checks both owner ledgers before
the provider starts; an unreadable or unavailable daemon ledger is not empty.
These checks observe the owner state at the time of review and do not create a
cross-process transaction with unrelated later launches.

#### `chet_history_*`

The daemon owns the local, append-only history of the global assistant, which
the product calls Chet and which uses the Voice Analyst session described
elsewhere in this standard. These
operations require `by: "user"` and reject Actor-bound and Group-scoped
requests. They record or read evidence; none starts a Runtime. The local IPC
transport is protected by its operating-system access boundary, not by this
operation policy. Web restricts the corresponding endpoints to administrators
and rejects exhibit access.

The daemon manages Chet as an instance-wide private assistant. On platforms
with an independent session owner the owner holds the running generation.
Elsewhere the daemon holds it in process. The private local `chet_runtime`
operation is restricted to an unbound user. The daemon resolves the saved
launch configuration itself. No caller supplies executable arguments or
private settings. A Web restart closes the call and detaches the UI. It MUST
NOT retire Chet or resubmit work. A maintenance restart can preserve a live
generation, including its admitted queue and unanswered questions. A new
generation never inherits pending inputs or answers from another generation.

The storage identity used to match a saved session MUST come from the
daemon's launch environment. It is checked again on resume. A stale
configuration, unconfirmed holder or lost reply MUST NOT cause an automatic
second launch. Manual investigations and outstanding questions stay with
their generation. Restoring their display MUST NOT replay an investigation,
approve a request or announce an earlier result to a new call. New Group
references awaiting discovery remain in the ledger while Web is down.

The administrative Web endpoints
`POST /api/v1/chet/start` and `POST /api/v1/chet/stop` normally take no input and return
the same shape as `GET /api/v1/chet/status`. Start starts only the managed
session, applying the existing resume rules. It creates neither a prompt nor
a recording lease. Stop preserves the existing history and resume receipt.
An explicit Stop persists `codex_voice.chet_manually_stopped` in the global
settings before retiring the owner. Only a successful explicit Start clears
that intent. Normal CCCC shutdown and restart preserve it. Settings that
cannot be read or confirmed reject startup with `chet_settings_unavailable`.

Status includes the required boolean `manually_stopped`, the actual nullable
owner `generation`, and `owner_busy`. A missing generation while the owner
is busy does not confirm that the process has stopped. While Group messages
wait because the Runtime reported that Chet's turn for the last one failed,
status also has `"backoff":{"waiting":16,"next_try_at":"2026-12-28T03:10:00Z"}`
(example). The failed input MUST NOT be submitted again. `backoff` is absent
when no message waits, while one is tried and when Chet is stopped. It does
not outlive the Web process. `chet_start_failed`
can supply the same classified `details.start_problem` as status. If Stop
cannot confirm retirement, `chet_stop_failed` preserves the pause and the
same owner for retry. An interrupted HTTP caller does not cancel an admitted
start or stop. Read-only Web and exhibit cannot perform these actions.

When CCCC confirms that the selected runtime program was not found, the
start problem is `{"code":"command_not_found"}`. A verified Claude Code
launcher version below the minimum gives `{"code":"claude_outdated",
"installed":"2.1.200","required":"2.1.259"}` (example). Both versions
are numeric triples rendered as dotted strings. Neither problem exposes
paths, command arguments, provider output or private configuration.
Save, Restart and New Session report the same error code, with any versions
in `details` alongside `previous_runtime_status` as for Hermes below.
Neither condition justifies replacing a saved conversation or offering
a fresh start. Unclassified launch failures keep their existing behavior.

After a failed launch while resuming a materialized ACP or Pi session,
status MAY offer an opaque `fresh_start_token` when there is no owner or
active call. The offer MUST NOT disclose a provider session ID, authorize
any other operation or cause a launch. Ordinary Start still retries the
saved session. Only after explicit confirmation may the interactive client
send `{new_session_for: string}` to Start with this token. Under the same
lifecycle lock, the host MUST check the offer, the saved resume target,
workspace, resolved launch settings and pause state before consuming it.
A stale or spent offer returns `chet_generation_changed` without replacing
anything. A confirmed new session keeps CCCC history and MUST NOT replay
earlier requests. A failed start MUST NOT clear a manual pause.

An Analyst snapshot includes the `runtime` of its actual owner. Chet status
reports that same `runtime` with the owner's `generation`. If a linked Runtime
Profile no longer resolves to that owner's launch configuration (including
private environment values), status adds `restart_required: true`. Reading
status MUST NOT start a process. Saved settings and readiness describe a
potential launch and MUST NOT supply the label of a running session.

Until the user restarts Chet, new inputs MUST NOT switch that owner or use
its stale Profile. New private requests return `chet_restart_required`
before registration, subject to the same UUID reconciliation as a pause.
Group sources wait without a dispatch claim. Voice handoffs, structured
input and terminal input are also gated. Cancellation and Stop remain
available. A change in Profile name alone does not require a restart.

Interactive administrators can `POST /api/v1/chet/restart` with
`{generation: string, discard_current_work?: boolean}`. A stale generation
returns `chet_generation_changed`. This operation uses the saved settings
inside the same serialized replacement as `PUT /api/v1/codex_voice/analyst-settings`.
Both reject an active call (`codex_voice_call_active`) and require explicit
consent to discard active or queued work (`codex_voice_settings_busy`).
A running turn observed on Chet's Hermes Gateway session counts as active
for replacement and reset, including a turn entered at the native terminal.
This observation MUST NOT attribute the turn or its result to a Chet request.
An explicit restart replaces even an unchanged launch. Success reports
`analyst`, `restarted`, `started_new_session` and `discarded_work`. A changed
provider identity cannot reuse the previous provider session. Retiring a
generation fences its pending admissions as for Stop, without setting the
manual pause. A failed replacement MUST NOT relaunch a superseded Profile
using private values retained by the old session.

Before applying a change to Hermes or restarting it, Chet checks the selected
Hermes profile for conflicts without removing any entry. Failure leaves a
running owner in place. Launch still checks the profile it actually uses.
The Web API distinguishes `hermes_mcp_entry_conflict`, `hermes_cli_missing`,
`hermes_profile_unavailable`, `hermes_setup_required`,
`hermes_gateway_unavailable` and `hermes_start_failed`. Save and Restart
errors in these categories include `details.previous_runtime_status`
(`unchanged`, `restored`, `stopped` or `none`). Start uses `start_problem.code`.
These errors MUST NOT include raw provider output or private configuration.

While explicitly paused, Chet does not start for private text, a voice handoff,
a Group `@chet` or its thread continuation, or an Unattended copy. Valid Group
sources can still register and wait without a dispatch claim. Revalidation,
claim, and the dispatch attempt belong to the same prepared owner. An expiry
observed by that owner is recorded before confirming Stop, including for an
input that has not been claimed. Time elapsed with Chet paused is not
evidence of an OpenCode inbox blocker at a source deadline.
An unavailable owner does not cause automatic replay of an uncertain dispatch.

Stop fences new admissions and waits for the old owner's history writer to
finish. Status exposes unconfirmed history writes through `history_write_failed`.
Input known to remain unsent may be recorded as not started. An attempt whose
outcome cannot be confirmed retains only the evidence it has.
Waiting private or realtime inputs may not cross a stop and start into another
owner. This includes a realtime proposal waiting for its final transcript.
A paused private submission returns `chet_stopped` when the current attempt
is refused and its UUID lookup finds no original registration. An identical
retry of an already registered UUID returns its original registration and
does not dispatch. A different request with the same UUID conflicts as usual.
A failed lookup or a previous unconfirmed attempt remains unknown to the
client and can be reconciled by UUID.

A formal realtime call remains active when Chet stops. Its existing
`call_updated` confirms that the retired Analyst is no longer attached. The
recording lease and selected target remain valid. Selecting Chet does not
start it. A rejected formal handoff reports `chet_stopped` as the reason in
the existing `relay_outcome` and the Chet recipient entry. An embedded
Assistant starts only while Chet is enabled and ends if its attached owner
is explicitly stopped. Persona is independent of this lifecycle.

- `chet_history_register`: `{ by, id, request: { text, context } }`. `id` is a
  non-nil UUID; `context` is null or `{ group_id, group_title, scope_key }`.
  A context is a label fixed with the input, not a permission or workspace
  path. The same ID and complete request return `{ registration: "existing" }`;
  a different request using that ID returns `chet_history_id_conflict`. Only a
  confirmed `"inserted"` result can authorize Web to submit input to Chet.
- `chet_history_group_input`: `{ by, input: GroupInput }`. The daemon verifies
  the Group generation, source ledger event, recipient, sender and current
  Actor generation before appending a reference. The Group ledger owns the
  message body and attachments. The same Group generation and event ID return
  the original input UUID with `registration: "existing"`; inconsistent source
  information is rejected. `inserted` records receipt, not model admission or
  completion. An uncertain model submission MUST NOT be blindly replayed.
  `group_not_found` requires the Group to be absent from the registry as well
  as unavailable on disk; a Group read or registry error is `io_error`, not
  proof of deletion. `chet_source_unavailable` means the inspected ledger
  confirms that the source is missing, no longer matches its reference,
  imported from an earlier Group, or its member was removed or replaced after
  the source message. The recipient is Chet alone, or, for an unattended copy,
  the user under the rule `unattended_get` describes; a copy that the current
  unattended period no longer covers is also `chet_source_unavailable`, and
  unreadable unattended settings are `invalid_chet_source`. An inconsistent
  Group document without a committed membership event is not proof of member
  retirement and remains `invalid_chet_source`. For a previously recorded,
  unclaimed Group input, the Web source worker records `not_started` with
  `source_unavailable` when validation confirms the source is no longer usable.
  Read failures and other uncertain errors remain pending for retry. A retry
  of that fact uses the same ID. The history write MUST reject this reason if
  a Group dispatch claim already exists, and a later claim MUST NOT submit an
  input with this terminal fact. Other known pre-admission failures can follow
  a claim when the host can establish that submission did not occur.
- `chet_history_claim_group_input`: `{ by, input_id }` atomically records that
  the host is about to attempt submission. Only a confirmed `"inserted"` claim
  permits that attempt; an existing claim or terminal fact does not. After an
  uncertain claim, the host may reconcile the claim but MUST NOT infer model
  admission or completion from it.
- `chet_history_list`: `{ by, before?: string, after?: string, limit?: number, resolve_sources?: boolean }`.
  `before` and `after` are mutually exclusive opaque cursors and `limit` is
  1–100. A backward page returns `{ records, before, after }`, where `after`
  is the history head from the same snapshot. A forward page returns
  `{ records, after, has_more }`; the cursor advances only past returned facts.
  A cursor outside the history or not on a record boundary returns `invalid_args`.
  Reading unused history does not initialize it.
  An interrupted append may leave an unfinished final record; readers return
  only complete records, and the next writer may discard that unfinished
  suffix after validating the preceding records. A complete record whose write
  acknowledgement was lost is retained and must not cause a replay.
- `chet_history_find`: `{ by, id, resolve_sources?: boolean }` returns `{ records }`, either null or the
  facts associated with that input ID. It supports reconciliation after a lost
  response without resubmitting the input.
- When `resolve_sources` is true, either read also returns `sources`, an object
  keyed by Group input IDs present in, or referenced by, records in that response. A source is
  `{ status: "available", group_title, sender_title, text, sent_at,
  has_attachments, truncated, copy, reply_event_id }` or `{ status: "unavailable" }`.
  `copy` is true when the source was sent to the user and registered as an
  unattended copy (`unattended_update`); it stays available after the mode is
  turned off. `reply_event_id` is null or a later Chet-authored message in this Group that
  replies to the source and explicitly addresses its sender. Its presence means
  that a reply was recorded, not that a recipient received it; its absence does
  not prove a failed attempt. Available text
  is at most 8 KiB at a UTF-8 boundary; `truncated` says if more was present.
  A missing, unreadable, or changed Group or source is unavailable. These are
  current read-only projections of the Group ledger, not additional durable
  message copies or evidence of Runtime admission.
- `chet_history_voice_delegation` records the request submitted to Chet by a
  Realtime Voice call. Formal calls use the matching completed user turn's
  transcript as the request. Legacy calls use the provider's delegation text.
  This record describes input and does not prove that an Analyst received it.
- `chet_history_receipt`, `chet_history_result`, and
  `chet_history_not_started` append, respectively, a Runtime admission receipt,
  an observed Runtime terminal result, or a host-confirmed failure before the
  input was submitted. A pre-admission failure MUST NOT coexist with a receipt
  or result for the same input. A receipt is not completion; a missing result
  does not establish whether the Runtime acted. These operations require an
  already recorded text input, Group input, or Voice delegation and do not
  dispatch or replay it.
- `chet_history_transcript` appends an observed voice transcript update with
  its call, turn, in-call sequence, role, text, and explicit final/incomplete status.
  An update is evidence supplied by the call owner; it is not a guarantee that
  the provider emitted or the browser received every possible event.

Write arguments and history records use these shapes (`id` and `input_id` are
UUID strings; `created_at` is a UTC timestamp):

```ts
type VoiceDelegation = { call_id: string; delegation_id: string; text: string }
type Transcript = {
  call_id: string; turn_id: string; seq: number; role: "user" | "assistant";
  text: string; final_update: boolean; complete: boolean
}
type Receipt = { generation: string; turn_id: string }
type Outcome = { generation: string; turn_id: string; status: string; text: string; error: string }
type GroupInput = {
  group_id: string; group_generation: string; event_id: string;
  sender: { kind: "user" } | { kind: "actor"; actor_id: string; actor_generation: string };
  reply_to: string | null
}
type ChetHistoryRecord =
  | { kind: "input"; id: string; created_at: string; request: { text: string; context: GroupContext | null } }
  | { kind: "group_input"; id: string; created_at: string; input: GroupInput }
  | { kind: "group_dispatch"; id: string; created_at: string; input_id: string }
  | { kind: "voice_delegation"; id: string; created_at: string; delegation: VoiceDelegation }
  | { kind: "receipt"; id: string; created_at: string; input_id: string; receipt: Receipt }
  | { kind: "result"; id: string; created_at: string; input_ids: string[]; outcome: Outcome }
  | { kind: "not_started"; id: string; created_at: string; input_id: string; reason: "assistant_unavailable" | "cancelled" | "source_unavailable"; wait_expired?: true }
  | { kind: "transcript"; id: string; created_at: string; transcript: Transcript }
type GroupContext = { group_id: string; group_title: string; scope_key: string | null }
```

`chet_history_voice_delegation` accepts `{ by, id, delegation }`;
`chet_history_receipt` accepts `{ by, id, input_id, receipt }`;
`chet_history_result` accepts `{ by, id, input_ids, outcome }`;
`chet_history_not_started` accepts `{ by, id, input_id, reason }`; and
`chet_history_transcript` accepts `{ by, id, transcript }`. Successful writes
return `{ registration: "inserted" | "existing" }`. `Transcript.seq` is the
call-local first-observation order, not a global event cursor. `complete: true`
requires a final update and means no truncation or missing portion is known to
the observer; it does not attest the provider's entire audio stream. Within a
call, each turn and each sequence number may appear in only one transcript
record. A second record for the same `(call_id, turn_id)` or `(call_id, seq)`
returns `chet_history_id_conflict`; an identical retry with the original record
ID remains idempotent.

Each append has its own UUID and can be repeated with identical content. A
conflicting reuse is rejected. A second different receipt for an input returns
`chet_history_receipt_conflict`; a conflicting terminal result or not-started
fact returns `chet_history_outcome_conflict`. A receipt, result or not-started
fact referring to an unknown input returns `chet_history_unknown_input`.
A history storage error may be
`chet_history_unavailable`, `chet_history_unknown`, or `chet_history_corrupt`;
unknown means the write outcome is not confirmed. Callers MUST NOT infer that
an input was not admitted or automatically submit it again from such an error.
History and drafts can contain private user content and MUST NOT be written to
diagnostic logs.

#### `chet_group_wait_expired`

`{ by: "user", group_id, input_id }` records that a Group input the host held
for Chet was never submitted because its wait expired. It is a Group write and
rejects Actor-bound calls. `input_id` MUST name a recorded Group input of
`group_id`. The daemon first appends `not_started` with reason `cancelled` and
an ID derived from the input ID, so it is told apart from a user's
cancellation; no owner may submit the input after that fact. History reads
with `resolve_sources: true` (`chet_history_list`, `chet_history_find`), as the
Web makes them, mark that record with `wait_expired: true`; the stored record
and other reads carry only the reason, and no other record has the flag. It
then appends,
at most once, the `svc:chet` / `chet_group` failure that CCCS §6.5 describes on
the source message, and, when a Group member sent the message and is still
the same registration, one system notice to that member. Both are written before the call
returns, so an identical retry completes whatever a previous call left out.

The result is `{ registration: "inserted" | "existing", delivery: "recorded" |
"existing" | "source_unavailable" | "copy" }`. `source_unavailable` means the Group, its
generation or the source message is gone; nothing is shown in the Group. `copy`
means the source message was sent to the user and Chet held an unattended copy
of it (`unattended_update`): only the private fact is written, with no delivery
on the message and no notice to its sender.
`chet_history_outcome_conflict` means the input already has another outcome:
nothing is written, and the caller MUST NOT report the request as unsent.
Other errors leave the expiry to be retried with the same arguments.

### 8.2 Observability (Global)

#### `host_status`

Read an in-memory snapshot of the operating system visible to the daemon.

Args: none. A nonempty args object returns `invalid_args`.

Result:
```ts
{
  sampled_at: string; // UTC ISO 8601
  platform: "linux" | "macos" | "windows" | "unsupported";
  environment: "host" | "wsl";
  memory: {
    total_bytes: number;
    available_bytes: number;
    basis: "linux_mem_available" | "macos_free_inactive" | "windows_available_physical";
  } | null;
  swap: { total_bytes: number; used_bytes: number } | null;
  disk: { total_bytes: number; available_bytes: number } | null;
  cgroup: {
    limit_bytes: number;
    usage_bytes: number;
    inactive_file_bytes: number;
    headroom_estimate_bytes: number;
    scope: "process" | "ancestor";
  } | null;
  cpu: {
    logical_count: number | null;
    busy_percent: number | null;
    window_ms: number | null;
  };
  load: { one: number; five: number; fifteen: number } | null;
}
```

- `host` describes the daemon's OS view. In WSL the reading describes the Linux
  view, and `environment` is `wsl`. CPU and OS memory readings have this scope.
  On Linux, available memory uses `MemAvailable`. macOS reports free plus
  inactive pages as an estimate. Windows reports available physical memory
  from `GlobalMemoryStatusEx`.
- Disk space is for the file system containing this daemon's `CCCC_HOME`.
  Unix reports the space available to an unprivileged process. Windows
  reports total capacity and available space as seen by the calling
  account, including any quota. In WSL this is the Linux view of the file
  system. Zero available bytes is a valid reading. When the file system's
  space cannot be read, only the disk field is null.
- The Linux cgroup reading describes the finite cgroup v2 limit that gives the
  lowest estimated remaining memory among the daemon's visible cgroup and
  ancestors. All fields describe that one level. `scope` is `process` when
  that level is the sampling process's own cgroup, here the daemon's, and
  `ancestor` when it lies above it. The estimate subtracts the
  nonnegative usage after deducting `inactive_file` from the limit, with a
  floor of zero. The estimate covers visible levels and varies with reclaim.
  A null cgroup means no finite limit could be verified. CPU time is sampled
  at the OS level.
- CPU busy percent is the share of non-idle time between two counter readings.
  `window_ms` is their elapsed interval. On a cache miss, the daemon can use
  the previous CPU observation if it is available and at most 30 seconds
  old when sampling starts. Otherwise it takes a short pair about 250 ms
  apart. A missing or invalid counter delta gives null for both percentage
  and window. Load averages are in OS load units over
  one, five and fifteen minutes. Windows supplies neither a load average nor
  swap usage through this operation.
- Readers of the same daemon data directory share a recent snapshot for up
  to two seconds and can use `sampled_at` to know its freshness. Collection
  happens on demand, without an idle timer, configuration changes or ledger
  writes.
- The local daemon transport uses the trust boundary in §7.1.
  `GET /api/v1/host-status` exposes the usual response envelope to a private
  Web administrator. Exhibit mode and non-administrators are denied. This
  reading is instance-wide and carries no Group or member identity.

#### `observability_get`

Args: none

Result:
```ts
{ observability: Record<string, unknown> }
```

#### `observability_update`

Args:
```ts
{ by?: "user"; patch: Record<string, unknown> }
```

Result:
```ts
{ observability: Record<string, unknown> }
```

#### `branding_get`

Args: none

Result:
```ts
{
  branding: {
    product_name: string
    logo_icon_asset_path?: string
    favicon_asset_path?: string
    updated_at?: string
  }
}
```

#### `branding_update`

Args:
```ts
{ by?: "user"; patch: Record<string, unknown> }
```

Result:
```ts
{
  branding: {
    product_name: string
    logo_icon_asset_path?: string
    favicon_asset_path?: string
    updated_at?: string
  }
}
```

#### `unattended_get`

Args: none

Result:
```ts
{ unattended: { enabled: boolean; since?: string } }
```

Unattended mode belongs to this instance's user, not to a Group, and is not
recorded in any Group ledger. While it is on, Chet also receives each Group
`chat.message` that a visible member sent to the user with `send` or
`request_reply` (not IM, not addressed to Chet) at or after `since`, and may
answer a `request_reply` for the user through `reply` with `answer`. Only
`request_reply` creates a reply obligation; Chet may also reply to an ordinary
`send`.

The Web host selects one waiting Group input at a time. The following
order applies outside a pause after a failed Group turn. It MUST preserve
each Group's enqueue order. When the queue includes unattended
copies, it gives priority to Groups with a queued request still open for
the user or a queued message addressed directly to Chet. It selects the
Group with the oldest such message, then takes that Group's first input,
even if this is an earlier ordinary copy. After three consecutive priority
selections, it takes the oldest ordinary Group input if another Group
without priority is waiting. With only direct messages to Chet, queue
order is unchanged.

During such a pause, a Group message from the user to Chet does not wait
for the next try. It may overtake waiting member messages, including in the
same Group. The user's own messages keep their order, and one that fails
before the next try is due does not move that try. When a try is due, only
the first waiting input of each Group is eligible. An ordinary copy goes
first, then an open request, then a member's message to Chet.

Recheck each Group's queued requests against its own ledger at selection time
using the same closure rules as `user_reply_requests`. A reply or cancellation removes the
request's priority and leaves its copy in the queue. A copy that unattended
mode no longer covers leaves the queue before a selection, and nothing in its
Group waits for it. Only inputs already
in the bounded dispatch queue compete for the next turn. A registered
input that did not fit can join on a later sweep. Selection does not
interrupt a running turn, change private input precedence or extend a
wait deadline. It MUST NOT bypass source validation, the dispatch claim
or the daemon's checks at answer time.

For an unattended copy, the Web host may include `group_goal` in the context
sent to Chet. It can contain the Group's `objective`, `current_focus`,
`brief_updated_at` and up to five of the sender's open tasks in `sender_tasks`
(`id`, `title` and `outcome` when present, active tasks first). The timestamp
covers the whole brief, not a verification of each field.

When preparing such a copy, the host MUST use the source Group's current
coordination brief if available. Include `group_goal.constraints` as an ordered
array of strings, even when there is no objective, focus or open task. A
successfully read brief with no constraints yields `[]`. If the brief or its
list cannot be read, omit the list and its count. Absence does not establish
that there are no constraints. Failure to read the sender's tasks MUST NOT erase
a successfully read list.

The constraint fields have a separate 4,096-byte budget, measured as a compact
UTF-8 JSON object containing just `constraints` and, when needed,
`constraints_omitted`. Do not reduce the existing goal, task or history
allowance. Send the whole list if it fits. Otherwise send the longest prefix of
complete entries that fits together with `group_goal.constraints_omitted`, the
positive number of remaining entries. When no entry fits, send `[]` and that
positive count. Never split an entry, put a notice in the list, include message
identifiers or copy other brief fields into it.

Chet is instructed to consult `cccc_coordination(action="get")` with the same
`group_id` when the list is missing or incomplete, to follow applicable
constraints, and to leave a question open when a constraint reserves the
decision or action to the user. A constraint grants no permission to Chet or to
a member. These instructions do not alter the daemon's answer checks.
Unavailable context MUST NOT block delivery or change who may answer. The
projection does not modify the source event or Chet's stored reference. Messages
addressed directly to Chet do not receive this projection.

#### `unattended_update`

Args:
```ts
{ by: "user"; enabled: boolean }
```

Result: same as `unattended_get`.

Only the user may call it; a call that carries an Actor or session binding is
refused with `permission_denied`. Turning the mode on sets `since` to the
current time when it was off; turning it on again keeps the current `since`.
Turning it off clears `since`: Chet receives no new copies. A registered copy
that is no longer eligible at the final check before handoff is recorded as not
started; a copy that has already passed that check may still be processed and
get an ordinary reply. New card answers are refused. Messages and answers already written stay in their threads. A copy
whose wait expires is recorded only in Chet history, without a delivery on the
source message or a notice to its sender.

#### `debug_snapshot`

Developer-mode diagnostic snapshot (global + optional group context).

Args:
```ts
{ group_id?: string; by?: string }
```

Result:
```ts
{
  implementation: "rust"
  version: string
  build: Record<string, unknown>
  executable: string | null
  pid: number
  home: string
  observability: Record<string, unknown>
  memory: {
    ledger_index: {
      entries: number
      budget_bytes: number
      budget_limit_bytes: number
      largest_budget_bytes: number
      pinned: number
      hits: number
      entries_created: number
      index_rebuilds: number
      evictions: number
      invalidations: number
    }
    process: { vm_rss_kib: number | null; rss_anon_kib: number | null; vm_swap_kib: number | null }
  }
  group?: { group_id: string; title: string; state: string; running: boolean; active_scope_key: string }
  actors?: Array<{ id: string; role: string; runtime: string; runner: string; enabled: boolean; running: boolean | null; runtime_owner_available: boolean; pid: number | null }>
}
```

Notes:
- Requires developer mode.
- Permission is `user`, or `foreman` when `group_id` is provided.
- `memory` is diagnostic only and never authorizes or gates an operation.
  `ledger_index` budgets are the cache's eviction weights (the larger of the
  source file bytes and the estimated event memory), not measured memory; the
  counters count since daemon start, and `index_rebuilds` counts every
  completed full index build, cold reads included. `process` comes from one
  read of `/proc/self/status` in KiB and is `null` where a platform does not
  report a field. Compare budgets and process memory only within one snapshot.
  The result names no Group in `memory`.

### 8.3 Groups and Scopes

#### `attach`

Attach a directory scope to the supplied group, or create a new group when
`group_id` is omitted. By default the attached directory becomes the Group's
active/default scope, and the attached Group becomes the shared CLI default
for this CCCC home. A CLI attach in a Group terminal also selects that Group
for that terminal.
Omitting `group_id` does not select an existing group by project path.

`activate=false` requires an existing `group_id` and only adds or refreshes its
attached directory. It MUST preserve the Group active scope, its registry default
scope, every project's default Group mapping, and the global active Group. Actor
creation/editing uses this mode to add another repository without changing other
Actors' Follow Group directory. It does not save or restart an Actor. In this
nonactivating mode, a scope identity already attached at a different physical root
MUST fail with `scope_conflict` instead of rebinding existing Actors to another
worktree. The default activating attachment retains its existing explicit rebind
behavior.

Attaching to an existing Group requires the user or that Group's foreman,
using the same group-administration permission as other shared scope changes.
Authorization precedes path inspection, configuration changes and ledger writes.

The path is evaluated on the daemon host. The CLI resolves relative paths
against its invoking terminal's working directory before sending this request;
the daemon's working directory is not the CLI's project directory.

Args:
```ts
{ path: string; group_id?: string; by?: string; activate?: boolean } // default true
```

Result:
```ts
{
  group_id: string
  scope_key: string // the attached directory, even when activate=false
  scope: { scope_key: string; url: string; label: string; git_remote: string }
  title?: string
}
```

`url` is the canonical absolute directory recorded at attach time on the daemon
host: the Git top-level when the path is inside a work tree, otherwise the path
itself. Reads return it as recorded; workspace projections canonicalize it again
and report a missing directory as unavailable instead of substituting another.
On Windows a projection spells that directory without the `\\?\` prefix when the
drive path names the same location; UNC paths, reserved names and over-long
paths keep it. Compare a projected path only after canonicalizing it again.
`scope_key` derives from the normalized `origin` remote when one exists and from
`url` otherwise, so separate clones or worktrees of one remote share a key and a
Group binds each key to one directory at a time.

#### `groups`

List known groups (registry summaries).

Args: none

Result:
```ts
{ groups: Array<Record<string, unknown>> } // includes at least group_id/title/created_at/updated_at + running/state
```

#### `registry_reconcile`

Scan registry entries for missing/corrupt groups, and optionally remove missing entries.

Args:
```ts
{ remove_missing?: boolean }
```

Result:
```ts
{
  dry_run: boolean
  scanned_groups: number
  missing_group_ids: string[]
  corrupt_group_ids: string[]
  removed_group_ids: string[]
  removed_default_scope_keys: string[]
}
```

#### Recommendation projections

The release includes a versioned recommendation manifest and licensed skill texts.
It does not synchronize an online registry. Existing local records and bindings are
preserved; a local record occupying a recommendation ID wins without being relabeled
as a release recommendation. External recommended MCPs still use the real installer.
Release-owned recommendation records are read-only; private copies use other IDs.

Discovery, current-member applicability and verification observations are separate:

```ts
type CapabilityRecommendation = {
  domain_id: string
  role: "primary" | "alternative"
  reason: string
}
type CapabilityVerification = {
  level: "listed" | "install_checked" | "tool_call_checked" | "task_checked"
  outcome: "passed" | "failed"
  observed_at: string
  build: string
  path: string
  result: string
  platform?: string
}
type CapabilityForYou = {
  availability: "compatible" | "needs_setup" | "unsupported" | "unknown"
  enabled: boolean
  blocked: boolean
  credential_env?: string // environment-key name only, never its value
  credential_source?: "actor" | "profile"
  activation_pending?: boolean // enabled, compatible Bearer member lacks discovery for its current credential and installed recipe
  reason_codes: Array<
    "external_mcp_not_supported_by_actor" | "credential_route_not_supported" |
    "missing_daemon_executable" | "missing_daemon_environment" |
    "actor_tool_prerequisites_unknown" |
    "blocked_by_global_policy" | "blocked_by_group_policy" |
    "unverified_remote_search" | "delivery_form_not_supported" | "delivery_form_unknown" |
    "missing_member_credential" | "credential_rejected" | "credential_permission_denied"
  >
}
```

`compatible` describes the delivery mechanism and known prerequisites; it does not
promise service health or successful task completion. `needs_setup` requires an
actual supported setup route. Member-owned tool prerequisites that CCCC cannot
inspect are `unknown`, including on Web Model members. Unknown suitability is not
a new permission gate for existing private records. Policy remains in `blocked`.
Web Model members do not support external MCP execution through this port.
For stdio recipes, record-level and `install_spec.required_env` keys are combined
and deduplicated. Missing or blank values in the daemon's startup environment
produce `needs_setup` with `missing_daemon_environment`, using the same check as
installation. No environment values are included in the projection; the public
requirements summary names the required setup.

When CCCC starts a stdio server, it passes a platform allowlist of startup
variables, plain proxy addresses, proxy exclusions, and CA file or directory
settings. The non-Windows allowlist includes X11 and Wayland display settings
for graphical servers. Proxy URLs that contain credentials require an explicit
declaration.
Keys declared in `required_env` authorize forwarding the corresponding daemon
values. A probe uses the recipe it is preparing. A tool call resolves the
declared keys from the current catalog record and uses the installed command.
An explicit invoker environment entry overrides the declared value for the same
key. Other daemon environment variables are excluded.
CCCC passes package arguments without expanding environment references such as
`{NAME}`, including in structured argument entries saved to the install artifact.

Managed members support remote HTTP Bearer references declared as
`support.credential = {kind: "bearer", env: "ENVIRONMENT_KEY"}`. Only the referenced
key is selected from the member's effective custom/private environment or linked
Profile. The daemon environment and other members are not credential fallbacks.
Native members have no credential setup route through CCCC. Missing values are
`needs_setup`; HTTP 401 and 403 retain distinct reason codes. No alternate identity
or automatic credential retry is used.

Authenticated discovery metadata is cached only in daemon memory, scoped by
member generation, public execution recipe and credential context. An ephemeral
random HMAC key identifies that context without persisting tokens or their hashes.
Credential rotation or a new public recipe prevents old metadata from being
projected. State, overview and tool-list reads do not start network discovery.
Explicit member preparation discovers tools. Once a call's capability is identified,
it reuses matching in-memory metadata, discovering on a cache miss or an unknown tool
with the same identity snapshot used for its call. An unqualified synthetic name can
recover a cold Bearer capability only when its suffix reconstructs the real name and
the complete naming hash matches exactly one enabled, unblocked capability. Names that
lose punctuation during sanitization require explicit preparation or `capability_id`;
ownership lookup never discovers unrelated endpoints. Group-scope enable records intent
and public configuration only, including when requested by a foreman; it does not
choose a member for discovery. `activation_pending` becomes false after
successful current-identity discovery, which is distinct from `last_call` or task
verification. Authenticated tool lists and schemas never enter shared runtime files.
Reference-only, OAuth, bundled-script skills and stateful MCP entries can be listed
without becoming enable-able. A failed verification never counts as a passed one;
an empty verification list means unverified. Observations refer to the recorded
build, delivery path and environment, not continuous health.

#### `capability_overview`

Return a global capability library snapshot for Settings/Policy views (no actor scope required).
`legacy_search_unverified` identifies historical SkillsMP search snapshots whose
contents have not been verified; their stored `qualification_status` is not evidence
that their names and contents match. Existing bindings and direct access are unchanged.
HTTP(S) `source_uri` values are projected without userinfo, query or fragment,
including existing MCP and skill records. Execution recipes remain separate.

Args:
```ts
{
  query?: string
  limit?: number          // default 400, max 2000
  include_indexed?: boolean // default true
  offset?: number           // default 0
  group_id?: string         // projects each member of this Group
  kind?: string
  policy?: string
  source_id?: string
  locale?: "en" | "zh" | "ja" | string // default en; language variants accepted
}
```

Result:
```ts
{
  items: Array<{
    capability_id: string
    kind: "mcp_toolpack" | "skill" | ""
    name: string
    description_short?: string
    source_id?: string
    source_uri?: string
    source_tier?: string
    trust_tier?: string
    license?: string
    sync_state?: string
    legacy_search_unverified: boolean // historical SkillsMP search snapshot, not an explicit import
    policy_level: "indexed" | "mounted" | "enabled" | "pinned"
    policy_visible: boolean
    blocked_global: boolean
    blocked_reason?: string
    enable_supported: boolean
    qualification_status: "qualified" | "unavailable" | "blocked"
    qualification_reasons?: string[] // currently exposed for agent_self_proposed skill management
    capsule_text?: string            // currently exposed for agent_self_proposed skill management
    install_mode?: string
    autoload_candidate: boolean
    tags?: string[]
    tool_count?: number
    tool_names?: string[]
    content_origin: "release_recommendation" | "builtin" | "user_catalog"
    read_only: boolean
    recommendation?: CapabilityRecommendation[]
    use_when?: string[]
    avoid_when?: string[]
    gotchas?: string[]
    requirements_summary?: string
    verification?: CapabilityVerification[]
    support?: {
      form: "remote_http" | "stdio" | "text_skill" | "stateful_stdio" | "skill_bundle" | "reference"
      runs_on: "daemon_host" | "actor_tools"
      auth: "none" | "bearer" | "api_key" | "oauth" | "account"
      credential?: {kind: "bearer"; env: string}
      prerequisites: string[]
      limitations: string[]
    }
    for_you: CapabilityForYou // the user view; per-member applicability is below
    group_enabled: boolean // configured binding, independent of compatibility/policy
    members: Array<CapabilityForYou & {
      actor_id: string
      enabled_scope: "group" | "actor" | "session" | null
      enabled_scopes: Array<"session" | "actor" | "group"> // all active bindings, in this order
      last_call: { at: string; ok: boolean } | null
    }>
    cached_install_state?: string
    cached_install_error_code?: string
    cached_install_error?: string
    update?: {
      available: boolean // explicit update can be offered for this recipe
      scope: "global"
      enabled_group_count: number // existing Groups with any active group/actor/session binding
      recipe_fingerprint: string | null
      installed_recipe_fingerprint: string | null
      reason: "not_installed" | "recipe_unknown" | "recipe_changed" | "current"
      unavailable_reason?: "delivery_form_not_supported" | "credential_route_not_supported" | null
    }
    recent_success?: {
      success_count: number
      last_success_at?: string
      last_group_id?: string
      last_actor_id?: string
      last_action?: string
    }
  }>
  count: number
  total_count: number
  offset: number
  limit: number
  has_more: boolean
  domains: Array<{domain_id: string; name: string}> // manifest order
  query: string
  // Both count every match of `query` not removed for the Group, before the kind,
  // policy and source filters and paging.
  kind_counts: {skill: number; mcp: number; pack: number}
  enabled_count: number // matches in `capability_state` `enabled_capabilities` for `user` in `group_id`
  sources: Record<string, {
    source_id: string
    record_count: number
  }>
  blocked_capabilities: Array<{
    capability_id: string
    scope: "global" | "group"
    reason?: string
    by?: string
    blocked_at?: string
    expires_at?: string
  }>
  allowlist_revision: string
}
```

#### `capability_search`

Search built-in capabilities and locally stored catalog records. Records removed for
the requested Group are excluded. Search matches every whitespace-separated query
term, case-insensitively, against the capability ID, name, description, tags and
presentation metadata (including localized use cases and recommendation reasons).
Exact ID/name matches precede other matches; release recommendations then precede
ordinary matches. Recommendations are never inserted when they do not match.
Empty queries continue to enumerate the catalog, not just the recommendation list.
With `recommended: true`, results are limited to release recommendations for the caller,
at most ten, in the order `cccc_bootstrap.recommended` uses: entries with
`activation_pending` first, then primaries, then alternatives in manifest order. Entries
blocked for the caller, and entries whose `for_you.availability` is not `compatible`,
`needs_setup` or `unknown`, are left out; `needs_setup` and `unknown` entries stay with
their requirements. A locally stored record that reuses a recommendation's ID is not a
release recommendation and is not listed. A query narrows the entries with the same term
matching. Results are the same summaries as other search results, without skill bodies,
and listing enables or installs nothing. A null `recommended` counts as absent; any other
non-boolean value is rejected with `invalid_args`. When `recommended` is absent, null or
false, search is unchanged.
It does not query remote registries. Historical SkillsMP search snapshots are also
excluded when the stored source is `skillsmp_remote`, their tags contain `remote_search`,
and `sync_state` is not `imported`. They can have mismatched content; this does
not assert that every excluded record is wrong. This filter does not delete records,
change bindings or prevent direct access by ID. MCP actors can still use
`cccc_capability_use(capability_id=...)` to access a known record, subject to
normal authorization; that call can enable it for the session. Explicitly imported
records and other locally stored remote records can still appear in results.
Source URLs use the same redacted projection as `capability_overview`.
Search returns summaries without skill bodies or full tool schemas. Read complete
skill text by ID with `cccc_capability_use(capability_id=...)`, or the daemon's
`capability_tool_call` ID form; overview retains the detail used by the Web editor.

Args:
```ts
{
  group_id: string
  actor_id?: string
  by?: string
  query?: string
  recommended?: boolean
}
```

Previously documented `kind`, `source_id`, `trust_tier`, `qualification_status`,
`include_external` and `limit` arguments are currently accepted but ignored; they
do not filter or limit the result.

Result:
```ts
{
  capabilities: Array<{
    id: string
    kind: string
    name: string
    description: string
    tool_names: string[]
    tags: string[]
    source: string
    source_uri: string
    sync_state?: string
    qualification_status: string
    enable_supported: boolean
    content_origin: "release_recommendation" | "builtin" | "user_catalog"
    read_only: boolean
    recommendation: CapabilityRecommendation[]
    use_when: string[] // at most the first use case in the selected presentation
    avoid_when?: string[] // release recommendations only; at most two cases to avoid
    requirements_summary: string
    verification: CapabilityVerification[]
    for_you: CapabilityForYou
  }>
}
```

#### `capability_enable`

Enable or disable a capability by scope.
An explicit enable by ID can activate an `indexed` record, subject to the
ordinary scope, qualification, availability, and block checks.

Notes:

1. Built-in capability packs (`pack:*`) are directly enable-able and can change MCP exposure.
2. Skills (`kind=skill`) use the same `capability_enable` op for activate/deactivate and can auto-apply
   declared dependencies.
3. External MCP execution path supports `remote_only`, `package`, and `command`.
   HTTP MCP installation and calls accept JSON and Streamable HTTP SSE responses,
   forward the negotiated session, and retain the existing Mozilla certificate roots
   and proxy support (including SOCKS and system proxies).
   An expired-session tool POST is not automatically reinitialized or replayed.
   One-shot external calls do not automatically drive interactive `input_required` rounds or
   asynchronous task lifecycles. Unsupported result forms are reported without another tool call.
4. `package` mode supports npm (`npx`), pypi (`uvx`/`pipx`), OCI (`docker`/`podman`) and can fall back to
   command candidates when package metadata is incomplete. Stdio uses negotiated MCP initialization,
   waits for the target response before closing input, and reaps its direct child under bounded
   operation and cleanup budgets. Failed stdio installation and calls retain a bounded, redacted stderr tail.
   Stdio calls remain one-shot; process-local state is not retained between calls.
   The existing PyPI `runtime_arguments`, when provided, replace the default `package@version`
   invocation; they are not the MCP Registry's additive `runtimeArguments`. Explicit `command`
   mode can express a complete runtime argv without that package-specific convention.
5. External enable checks required environment/runtime availability and URL validity.
   Anonymous installations are probed; declared Bearer installations persist only
   public endpoint/key references. A member may explicitly prepare its own
   authenticated tool list; user/Group enable never borrows a member credential.
6. `activation_pending` means exposure or member preparation is still pending;
   `runnable` means binding is live enough to try; `verified` is reserved for post-call proof, not plain enable.
   A tool result with `isError=true` does not mark its binding verified or increase recent-success
   counts. MCP delegation preserves that error flag and remains runnable rather than verified.
7. `cleanup` is accepted but currently ignored. Disabling removes the capability from the given scope's
   enablement, but does not clean runtime caches, runtime bindings or installations, and this op returns
   no removal counts. `capability_uninstall` removes a capability from a group and reports what it removed.
8. The daemon connection prepares a direct enable outside dispatch permits, then rechecks the
   original port binding, Group/member generation, relevant configuration, recipe, installation
   and revocation intent before publishing. A later disable, hide, block or uninstall supersedes
   earlier preparation even if the control already had that value. `capability_conflict` with
   `details.reason` reports superseded preparation without enabling it; CCCC does not retry it.
   Equal concurrent first installations may reuse the winner without replacing its tool metadata.
   This staging applies to direct enable and external tool calls, not import, explicit update,
   target installation or startup autoload; those paths may still hold permits during external work.

Args:
```ts
{
  group_id: string
  capability_id: string
  scope?: "group" | "actor" | "session"   // default: session
  enabled?: boolean                         // default: true
  cleanup?: boolean                         // currently ignored; see note 7
  prepare?: boolean                         // default true; false defers Bearer discovery to the following call
  reason?: string                           // optional short audit reason
  ttl_seconds?: number                      // session scope only
  by?: string
  actor_id?: string
}
```

Result:
```ts
{
  action_id: string
  group_id: string
  actor_id: string
  capability_id: string
  scope: "group" | "actor" | "session"
  enabled: boolean
  state: "activation_pending" | "runnable" | "blocked" | "disabled"
  refresh_required: boolean
  refresh_mode?: "relist_or_reconnect"
  wait?: "relist_or_reconnect"
  reason?: string
  error?: string
  retryable?: boolean
  install_error_code?: string
  required_env?: string[]
  missing_binaries?: string[]
  policy_level?: "indexed" | "mounted" | "enabled" | "pinned"
  install_state?: "installed" | "installed_degraded" | "install_failed"
  degraded?: boolean
  degraded_reason?: string
  degraded_call_hint?: string
  fallback_from?: "package"
  fallback_reason?: string
  preflight?: {
    ok: boolean
    code: string
    message: string
    required_env?: string[]
    missing_binaries?: string[]
  }
  diagnostics?: Array<{
    code: string
    message: string
    retryable?: boolean
    required_env?: string[]
    action_hints?: string[]
  }>
  skill?: {
    capability_id: string
    name: string
    description_short?: string
    capsule?: string
    requires_capabilities?: string[]
    applied_dependencies?: string[]
    skipped_dependencies?: Array<{ capability_id: string; reason: string }>
    source_id?: string
    source_uri?: string
  }
}
```

The implementation does not enforce the previously documented per-actor,
per-Group, or total-installation capability count quotas.

#### `capability_block`

Block/unblock capabilities at runtime.

Notes:

1. `scope=group`: foreman or user can block/unblock.
2. `scope=global`: only user can block/unblock.
3. Blocking revokes enabled bindings and runtime dynamic tool exposure immediately.

Args:
```ts
{
  group_id: string
  capability_id: string
  scope?: "group" | "global" // default: group
  blocked?: boolean           // default: true
  ttl_seconds?: number        // 0 means no expiry
  reason?: string
  by?: string
  actor_id?: string
}
```

Result:
```ts
{
  action_id: string
  group_id: string
  actor_id: string
  capability_id: string
  scope: "group" | "global"
  blocked: boolean
  state: "blocked" | "unblocked"
  removed_bindings: number
  removed_runtime_bindings: number
  refresh_required: boolean
  refresh_mode?: "relist_or_reconnect"
  wait?: "relist_or_reconnect"
  block?: {
    reason?: string
    by?: string
    blocked_at?: string
    expires_at?: string
  }
}
```

#### `capability_state`

Read effective capability exposure and visible MCP tool names for caller scope.
Dynamic-tool discovery has a configurable display budget (default 32). This budget does not
limit calls to a known synthetic external tool name: execution still checks the complete effective
enabled set, block policy and caller authority. Hidden discovery entries do not grant any permission.
Source URLs use the same redacted projection as `capability_overview`.
`recommended` contains the same member-specific discovery summaries as search,
using `capability_id` and `description_short` instead of search's `id` and
`description`; it contains no skill body. `recommended` and `domains` preserve manifest order.
Web requests may select `locale` (default English, per-field fallback to English).
MCP-facing search stays English. Locale changes presentation only, never recipes,
authority or verification. Bootstrap lists a bounded index of release recommendations the
caller might use, independently of its recovery budget and assigned skills.

Args:
```ts
{
  group_id: string
  actor_id?: string
  by?: string
  capability_id?: string // optional; returns capability_usage for this id
  locale?: string // Web presentation language; default en
  view?: "mcp_catalog" // reserved for actor-scoped MCP tool discovery
}
```

The `mcp_catalog` view is read from one atomic Group snapshot without acquiring either
outer lifecycle lock (Group or global). Managed runtimes can initialize their actor-scoped CCCC MCP server
while `actor_start` is still materializing the provider, so serializing this internal catalog
read behind that same lifecycle lock would deadlock provider startup. A queued global writer
can also block a subsequent global read while waiting for startup to release its permit;
therefore a global read permit is not a safe substitute. Catalog assembly reuses its captured
Group snapshot for role and tool visibility decisions; authorization checks and capability-store
synchronization still apply. All other
`capability_state` reads retain normal Group read serialization; capability-store updates keep
their own locking and are not relaxed by this view.

Ordinary Actor base tool exposure MUST share one definition with the native MCP
fallback catalog. It includes `cccc_connect`, `cccc_message_deliver` and
`cccc_reply_request_cancel`. Web Model additions and the Voice Secretary's
restricted profile MUST also agree when daemon IPC is temporarily unavailable;
fallback discovery does not grant daemon permissions or activate capability
packs. User control tools and enabled packs retain their existing scope checks.

Native MCP admission applies a tool's published optional `action` default before
permission, message classification and routing. JSON Schema defaults are
annotations; clients are not required to insert them. Explicit actions remain
unchanged. `cccc_im_bind` has no action selector and maps directly to
`im_bind_chat`.

Result:
```ts
{
  group_id: string
  actor_id: string
  default_profile: "core"
  domains: Array<{domain_id: string; name: string}>
  recommended: Array<{
    capability_id: string
    kind: string
    name: string
    description_short: string
    recommendation: CapabilityRecommendation[]
    use_when: string[]
    requirements_summary: string
    verification: CapabilityVerification[]
    for_you: CapabilityForYou
  }>
  core_tool_count: number
  visible_tool_count: number
  visible_tools: string[]
  dynamic_tools?: Array<{
    name: string
    description?: string
    inputSchema: Record<string, unknown>
    capability_id: string
    real_tool_name: string
  }>
  dynamic_tool_limit: number
  dynamic_tool_dropped: number
  enabled_capabilities: string[]
  active_capsule_skills?: Array<{
    capability_id: string
    name: string
    description_short?: string
    capsule_preview?: string
    capsule_text?: string
    source_id?: string
    source_uri?: string
    policy_level?: "indexed" | "mounted" | "enabled" | "pinned"
    activation_sources?: Array<{
      scope: "group" | "actor" | "session"
      actor_id?: string
      expires_at?: string
      ttl_seconds?: number
    }>
  }>
  autoload_skills?: Array<{
    capability_id: string
    name: string
    description_short?: string
    capsule_preview?: string
    capsule_text?: string
    source_id?: string
    policy_level?: "indexed" | "mounted" | "enabled" | "pinned"
  }>
  autoload_capabilities?: string[]
  actor_autoload_capabilities?: string[]
  profile_autoload_capabilities?: string[]
  actor_hidden_capabilities?: string[] // actor-level UI/menu hide preferences, including Web user slash menu; does not disable the capability
  hidden_capabilities: Array<{
    capability_id: string
    reason: string
    name?: string
    description_short?: string
    kind?: "mcp_toolpack" | "skill"
    source_id?: string
    policy_level?: "indexed" | "mounted" | "enabled" | "pinned" | "blocked"
    state?: string
    install_error_code?: string
    install_error?: string
  }>
  external_binding_states?: Record<string, {
    mode: "mcp" | "skill"
    state: string
    install_state?: string
    artifact_id?: string
    last_error?: string
    last_error_code?: string
  }>
  precedence_chain: ["session", "actor", "group"]
  session_bindings: Array<{
    capability_id: string
    expires_at: string
    ttl_seconds: number
  }>
  source_states: Record<string, unknown>
  blocked_capabilities?: Array<{
    capability_id: string
    scope: "group" | "global"
    reason?: string
    by?: string
    blocked_at?: string
    expires_at?: string
  }>
  capability_usage?: {
    capability_id: string
    used: boolean
    group_enabled: boolean
    group_actor_count: number
    actor_enabled: Array<{ actor_id: string; actor_title?: string; label?: string }>
    session_enabled: Array<{ actor_id: string; actor_title?: string; label?: string; expires_at: string; ttl_seconds: number }>
    actor_autoload: Array<{ actor_id: string; actor_title?: string; label?: string }>
    profile_autoload: Array<{ actor_id: string; actor_title?: string; label?: string; profile_id?: string; profile_name?: string }>
    blocked: boolean
    blocked_scope?: "group" | "global"
    blocked_reason?: string
  }
  is_foreman: boolean
}
```

Operational notes:

1. The catalog combines built-in capabilities with locally stored records, including
   explicit imports and records retained from previous installations. Search does not
   query remote registries or run a periodic source sync. A source ID on a record
   identifies its origin, not an active remote-search provider.
2. `agent_self_proposed` identifies agent-generated procedural skill candidates; default
   policy keeps MCP toolpacks indexed while allowing capsule skills to be validated and
   enabled at narrow scope.
3. Dynamic tool exposure is capped by `CCCC_CAPABILITY_MAX_DYNAMIC_TOOLS_VISIBLE`
   (default `32`, clamped to `1`–`500`).
4. Allowlist override env/path compatibility (`CCCC_CAPABILITY_ALLOWLIST_PATH` and
   `CCCC_HOME/config/capability-allowlist.yaml`) is removed. Policy now always uses:
   - packaged default: `crates/cccc-daemon/resources/capability-allowlist.default.yaml`
   - user overlay: `CCCC_HOME/config/capability-allowlist.user.yaml`
   - effective policy: deterministic merge (`default <- overlay`).
5. The authenticated local user control plane (`actor_id="user"`, `by="user"`) includes
   `cccc_group` and `cccc_actor` in its baseline visible tools. Actor sessions do not inherit this
   user-only baseline and continue to require `pack:group-runtime` or their existing role/profile
   defaults.

#### `capability_visibility`

Hide or show a capability for one actor's UI/menu surfaces without changing enabled bindings.
The Web UI uses `actor_id="user"` to control whether an enabled capsule skill appears in the `/` command menu.

Args:
```ts
{
  group_id: string
  by?: string
  actor_id?: string // default: by or "user"
  capability_id: string
  hidden: boolean
  reason?: string
}
```

Result:
```ts
{
  action_id: string
  group_id: string
  actor_id: string
  capability_id: string
  hidden: boolean
  actor_hidden_capabilities: string[]
  state: "hidden" | "visible"
}
```

The Web slash-command adapter MUST keep `slash_skill_dispatch.task_text` non-empty. For a bare
capsule command such as `/cccc-self-evolution`, it sends the canonical task
`Run the skill's default workflow.`; explicit text after the command is forwarded unchanged. This
keeps the existing daemon validation contract compatible across independently restarted Web and
daemon processes.

The daemon turns the dispatch into a hidden actor turn that names the command and capability. The
actor reads the skill's rules from MCP `cccc_capability_use`, which returns them as `capsule_text`
for an enabled `skill:*` capability. `cccc_bootstrap.available_skills` lists up to eight skills
assigned to the caller or active for it, without their rules, and counts any it left out. It is
absent when there are none or the capability state could not be read. An assigned skill is listed
before the actor restarts, because `cccc_capability_use` enables it when used.
`cccc_bootstrap.recommended` lists primary and alternative entries from
`capability_state.recommended`, skipping skills already listed in `available_skills`. Each line
contains its role, exact capability ID and first `use_when`, trimmed to 96 characters. Roles apply
only to that use case. Blocked and `unsupported` entries are excluded. `unknown` entries are marked
`check requirements`; `needs_setup` entries are marked `setup required`; both carry the requirements
summary when present, trimmed to 90 characters. Enabled entries are marked `enabled`, and entries
with `activation_pending` are marked `discovery pending`; listing does not enable or install
anything. A pending Bearer MCP lists no tools until the caller's next explicit
`cccc_capability_use`, which tries to list them with the caller's own credential. Pending entries
come first, then other primary entries, then alternatives in manifest order. Each ID appears at
most once. The section contains at most 24 entries and its complete compact JSON encoding is at
most 3,072 UTF-8 bytes, including `note` and any `omitted` object. When the bounds omit eligible
entries, `omitted.count` counts entries, and `omitted.search` points to search by name or a short
keyword. Entries excluded by policy, support or assigned-skill deduplication do not count as
omitted. The section is absent when no entry is eligible or capability state could not be read.
It has no `routes` field.

#### `capability_import`

Import one normalized capability record prepared by the caller (agent-driven parsing), then optionally enable it.
For skills, HTTP(S) `source_uri` and `source_record_id` values are returned and stored
without userinfo, query or fragment, including in dry-run results. This does not change
MCP toolpack installation metadata or rewrite existing catalog records.

Notes:

1. This op does not parse arbitrary web/forum text; caller must provide structured `record`.
2. `kind=mcp_toolpack` requires `install_mode` + `install_spec`.
3. `kind=skill` requires `capsule_text`.
   The complete UTF-8 text is preserved, up to the same 2 MiB limit as `SKILL.md`
   target installation. An oversized import is rejected before changing an existing record;
   it is not silently shortened.
4. `dry_run=true` skips catalog persistence. A fresh install probe can start the
   stdio server with the ordinary install environment and cache the installation.
5. `command*` and `fallback_command*` may be provided as top-level shortcuts; daemon copies them into
   `install_spec` when missing. A string names one executable, spaces included, and is never split
   by a shell. Arguments need an argv array: its first item names a non-empty executable, and the
   later items, empty ones included, are passed as given. Candidates are tried in the order
   `command_candidates`, `command`, `fallback_command_candidates`, `fallback_command`, and the first
   one whose executable is available on the daemon host is installed; an absent or null field takes
   no part. Any other type, an empty argv or a non-string item is rejected. `package` mode runs its
   package recipe when the registry is supported and the identifier is non-empty, and otherwise the
   same declared commands. A failed install does not move on to another candidate.
   For stdio recipes, include environment-key names in `record.required_env` or
   `install_spec.required_env`.
6. `record.source_id` is optional; empty or unknown source ids are normalized to `manual_import`.
7. `record.source_id=agent_self_proposed` preserves autonomous skill-proposal provenance. Default policy treats
   `kind=skill` capsule records from this source as mounted, while non-skill toolpacks remain indexed unless
   policy explicitly promotes them.
8. `agent_self_proposed` skill capsule text must include required proposal sections: `When to use`, `Avoid when`,
   `Procedure`, `Pitfalls`, and `Verification`; non-dry-run imports missing sections are rejected before catalog
   persistence so the last valid active record is preserved.
9. `agent_self_proposed` skill capability ids must use `skill:agent_self_proposed:<stable-slug>` to avoid
   colliding with curated namespaces such as `skill:anthropic:*` or `skill:github:*`.
10. For low-risk, syntax-valid `agent_self_proposed` capsule skills, direct import is allowed. Use `dry_run=true`
   first when enabling immediately, scope/risk is unclear, or probe diagnostics are useful; high-risk candidates
   should be recorded as `qualification_status=blocked` with explicit `qualification_reasons`.
11. Built-in capability IDs are reserved: current built-in definitions take precedence over any persisted
    copies, and importing a record with a built-in ID fails before writing. Installing or enabling an existing
    built-in by ID remains supported. Re-importing any other `capability_id` updates the catalog record. Agents should use that path for stale,
    incomplete, wrong, or duplicative `agent_self_proposed` skills instead of creating near-duplicates or silently
    deleting records.
12. Import results use `import_action`, `record_changed`, `already_active`, and `active_after_import` to distinguish
    create/update/no-op and whether the target actor had an effective binding before and after import. Local sync
    timestamps do not count as semantic changes, while an explicitly supplied `updated_at_source` still participates
    in the comparison. `import_action` is the primary create/update/unchanged signal; `record_changed` only compares
    existing records. `already_active` is pre-import state; `active_after_import` is the post-import runnable binding.
13. If `readiness_preview.preview_status=active` or `active_after_import=true`, agents must not re-enable the same skill
    just to refresh its capsule text. Use `capability_state` to confirm it is active and MCP
    `cccc_capability_use` by ID to read the full registered text; `capsule_preview` is only a compact display summary.
14. An `indexed` import leaves activation to an explicit enable by ID. For an
    eligible record, `policy_level_indexed` explains why `enable_after_import`
    is unavailable. Existing active bindings remain active and search can still
    return the record. A runtime block revokes bindings and denies explicit enable.
    When import skips a requested activation for an already active record,
    `state` can be `runnable` and `reason` still explains the skipped activation.
    A dry-run reports `would_enable: false` for an indexed or blocked record.

Args:
```ts
{
  group_id: string
  by?: string
  actor_id?: string
  record: {
    capability_id: string                 // mcp:* or skill:*
    kind: "mcp_toolpack" | "skill"
    name?: string
    description_short?: string
    source_id?: string // optional; unknown/empty -> manual_import; agent_self_proposed preserves skill-proposal provenance
    source_uri?: string
    source_record_id?: string
    source_record_version?: string
    updated_at_source?: string
    source_tier?: string
    trust_tier?: string
    qualification_status?: "qualified" | "unavailable" | "blocked"
    qualification_reasons?: string[]
    tags?: string[]
    license?: string
    install_mode?: "remote_only" | "package" | "command" // mcp_toolpack only
    install_spec?: Record<string, unknown>    // mcp_toolpack only
    command?: string | string[]               // command mode shortcut
    command_candidates?: Array<string | string[]> // command mode/fallback candidates
    fallback_command?: string | string[]      // optional package->command fallback
    fallback_command_candidates?: Array<string | string[]> // optional package->command fallback candidates
    capsule_text?: string                     // skill only
    requires_capabilities?: string[]          // skill only
  }
  dry_run?: boolean                // default false
  probe?: boolean                  // default true
  enable_after_import?: boolean    // default false
  scope?: "group" | "actor" | "session"
  ttl_seconds?: number
  reason?: string
}
```

Result:
```ts
{
  action_id: string
  group_id: string
  actor_id: string
  capability_id: string
  kind: "mcp_toolpack" | "skill"
  dry_run: boolean
  imported: boolean
  scope: "group" | "actor" | "session"
  import_action?: "created" | "updated" | "unchanged"
  record_changed?: boolean
  already_active?: boolean           // target actor had an effective binding before optional enable_after_import
  active_after_import?: boolean      // target actor has a runnable binding after import/optional enablement
  record: Record<string, unknown>
  probe: {
    state: "runnable" | "failed" | "skipped"
    kind?: "mcp_toolpack" | "skill"
    reason?: string
    tool_count?: number
    tool_names?: string[]
    install_error_code?: string
    install_error?: string
  }
  diagnostics: Array<{
    code: string
    message: string
    retryable?: boolean
    required_env?: string[]
    action_hints?: string[]
  }>
  effective_policy_level: "indexed" | "mounted" | "enabled" | "pinned"
  enableable_now: boolean
  enable_block_reason?: "policy_level_indexed" | "qualification_blocked" | "capability_unavailable"
  readiness_preview?: {
    preview_status: "blocked" | "enableable" | "active" | "needs_inspect"
    next_step: string
    already_active?: boolean
    preview_basis?: string[]
    required_env?: string[]
    missing_env?: string[]
    cached_install_state?: string
    install_error_code?: string
    enable_block_reason?: "policy_level_indexed" | "qualification_blocked" | "capability_unavailable" | "missing_required_env"
    policy_source?: "external_capability_safety_mode"
    policy_mode?: "conservative"
  }
  enable_after_import?: boolean // real import only
  would_enable?: boolean // dry-run only, based on request, import policy, and runtime block
  enable_result?: Record<string, unknown> // same shape family as capability_enable
  refresh_required: boolean
  state: "blocked" | "enableable" | "needs_inspect" | "activation_pending" | "runnable" | "verified"
  reason?: string
}
```

#### `capability_allowlist_get`

Read allowlist default/overlay/effective snapshots and revision hash.

Args:
```ts
{ by?: string } // write ops still enforce by=user; read is open
```

Result:
```ts
{
  default: Record<string, unknown>
  overlay: Record<string, unknown>
  effective: Record<string, unknown>
  revision: string
  default_source: string
  overlay_source: string
  overlay_error: string
  policy_source: string
  policy_error: string
  external_capability_safety_mode: "normal" | "conservative"
}
```

#### `capability_allowlist_validate`

Dry-run allowlist overlay validation (no persistence).

Args:
```ts
{
  mode?: "patch" | "replace" // default: patch
  patch?: Record<string, unknown>   // required when mode=patch
  overlay?: Record<string, unknown> // required when mode=replace
}
```

Result:
```ts
{
  valid: boolean
  reason: string
  default: Record<string, unknown>
  overlay: Record<string, unknown>
  effective: Record<string, unknown>
  revision: string
  external_capability_safety_mode: "normal" | "conservative"
}
```

#### `capability_allowlist_update`

Persist allowlist overlay with optimistic concurrency.

Args:
```ts
{
  by?: string // must be "user"
  mode?: "patch" | "replace" // default: patch
  expected_revision?: string
  patch?: Record<string, unknown>   // required when mode=patch
  overlay?: Record<string, unknown> // required when mode=replace
}
```

Result:
```ts
{
  updated: true
  revision: string
  default: Record<string, unknown>
  overlay: Record<string, unknown>
  effective: Record<string, unknown>
  policy_source: string
  policy_error: string
  external_capability_safety_mode: "normal" | "conservative"
}
```

Errors:
- `allowlist_revision_mismatch`
- `allowlist_validation_failed`

#### `capability_allowlist_reset`

Reset overlay to empty (removes `CCCC_HOME/config/capability-allowlist.user.yaml` when present).

Args:
```ts
{ by?: string } // must be "user"
```

Result:
```ts
{
  reset: true
  removed_overlay_file: boolean
  revision: string
  default: Record<string, unknown>
  overlay: Record<string, unknown>
  effective: Record<string, unknown>
  default_source: string
  overlay_source: string
  overlay_error: string
  policy_source: string
  policy_error: string
  external_capability_safety_mode: "normal" | "conservative"
}
```

#### `capability_install_target`

Install and enable either an existing capability id or one or more `SKILL.md` records from a local
path, a direct HTTP(S) URL, or a GitHub repository. GitHub repositories import a root `SKILL.md`
and files matching `skills/*/SKILL.md` (up to 64 records). Imported records retain their source,
qualification, capsule, and installation metadata.
For a direct URL, the download uses the supplied URL. Saved skill source fields and the returned
URL target omit userinfo, query and fragment; download errors do not include the URL. Existing
records are not rewritten automatically.

The native daemon commits catalog, binding, and actor slash-visibility state before appending one
`capability.changed` event to the target Group ledger for the complete install batch. Semantically
unchanged reinstalls do not append a duplicate event. Failed or rolled-back installs do not append
one either. Event publication is a recoverable notification boundary: if the state commit succeeds
but the ledger append fails, the operation remains successful and reports `event_publish_error`;
Web clients catch up the authoritative slash-command capability view when their global event stream
opens or reconnects.

Args:
```ts
{
  group_id: string
  target: string
  actor_id?: string
  by?: string
  scope?: "actor" | "group" | "session"
  ttl_seconds?: number
}
```

Result:
```ts
{
  action_id: string
  group_id: string
  actor_id: string
  target: string
  target_kind: "capability_id" | "local_path" | "url" | "github"
  scope: "actor" | "group" | "session"
  installed_capability_ids: string[]
  enabled_capability_ids: string[]
  use_ready_capability_ids: string[]
  requires_setup: boolean
  refresh_required: boolean // true only when the effective runtime/slash catalog changed
  state: "ready" | "needs_setup"
  event_publish_error?: string
}
```

#### `capability_uninstall`

Revoke capability bindings for the target group, mark the capability removed from that group's catalog view,
remove current-group actor autoload references, and remove runtime cache when no other group/actor bindings
remain. The catalog record, block policy, other groups, and profile defaults are preserved. Use
`capability_source_delete` for an explicit global deletion of records owned by a removable import source.

Args:
```ts
{
  group_id: string
  capability_id: string
  reason?: string
  by?: string
  actor_id?: string
}
```

Result:
```ts
{
  action_id: string
  group_id: string
  actor_id: string
  capability_id: string
  state: "ready"
  removed_record: boolean
  removed_bindings: number
  removed_blocked?: number
  removed_group_marker: boolean
  removed_installation: boolean
  removed_runtime_bindings?: number
  removed_recent_success?: boolean
  removed_actor_autoload: number
  removed_profile_autoload: number
  cleanup_skipped_reason?: "cleanup_skipped_capability_still_bound"
  refresh_required: boolean
  refresh_mode?: "relist_or_reconnect"
  wait?: "relist_or_reconnect"
}
```

#### `capability_source_delete`

Explicitly delete every catalog record owned by a removable import source and clean its bindings,
runtime state, actor autoload references, and profile defaults across all groups. Built-in and curated
sources are protected. Only the user or a group foreman may perform this global operation.

Args:
```ts
{
  group_id: string
  source_id: "manual_import" | "agent_self_proposed" | "github_import" | "url_import" | "local_import"
  reason?: string
  by?: string
  actor_id?: string
}
```

Result:
```ts
{
  group_id: string
  actor_id: string
  source_id: string
  removed_records: number
  removed_capability_ids: string[]
  removed_runtime_bindings: number
  removed_installations: number
  removed_actor_autoload: number
  removed_profile_autoload: number
}
```

#### `capability_update`

Explicitly replace the globally cached installation for one MCP capability. Only
the user may initiate it; agents and ordinary enable/use calls never update an
existing installation. The caller first reads the recipe fingerprint from overview
and submits it with confirmation. The Group count describes configured bindings,
not current usability or the complete impact: every subsequent call of this
capability uses the new installation, including from Groups enabled later.

Args:
```ts
{
  capability_id: string
  expected_recipe_fingerprint: string
  by?: "user"
}
```

The operation takes global write ownership, waiting for in-flight calls and their
state writes to finish. A mismatched fingerprint fails with
`capability_recipe_conflict` before installation. A candidate is validated (and
probed for anonymous execution) before a single atomic state write changes the global pointer and all
member pointers for this capability. Preparation failure preserves the existing
runtime state. Other capability IDs and their referenced artifacts are retained.
The prior installation must exist; otherwise it fails with
`capability_not_installed`. Unsupported authentication and legacy inline-credential
installations fail with `capability_update_unsupported`. Remote HTTP Bearer updates
validate and atomically switch only the public recipe, without choosing a member
or probing with a token. They return `configured`; each member discovers with its
own identity at its next explicit use. Changed recipe fingerprints invalidate the
memory-only discovery projection. Configuration success is not authentication or
tool-call verification.

Result:
```ts
{
  capability_id: string
  updated: boolean
  state: "ready" | "configured" | "unchanged"
  previous_artifact_id?: string
  artifact_id: string
  recipe_fingerprint: string
  scope: "global"
  enabled_group_count: number
  refresh_required: boolean
  refresh_mode?: "relist_or_reconnect"
}
```

The fingerprint describes declared execution inputs: endpoint, package/runtime
invocation, arguments and environment references. It excludes descriptions,
recommendation ordering and translations. It does not pin a remote server's
implementation or transitive package dependencies. Environment references remain
unresolved in the fingerprint, so values fetched from the environment are not
fingerprint inputs. Literal values already present in a legacy recipe remain
part of that recipe's identity.
Legacy installations with no stored recipe remain `recipe_unknown`; the current
catalog must not be substituted as evidence of what was installed previously.
Only `recipe_changed` merits a list-level update hint. Unknown versions may show
“version not recorded” and an explicit verify/update action in the detail view.
An unchanged fingerprint returns `unchanged` without running an installer.

#### `capability_tool_call`

With `capability_id` and no non-empty string `tool_name`, read the complete capability
record without enabling it, installing it or calling an external tool. This ID form
returns `{ capability, input, ready: true }`, where `input` echoes the supplied value
(or null when omitted). It keeps the ordinary Group write dispatch permit; it does not
perform external work.

Invoke an enabled dynamic external capability tool by synthetic tool name.
The inner `arguments` object is forwarded unchanged. CCCC identity and binding
metadata travel only in the outer envelope; external parameters may themselves
be named `group_id`, `actor_id` or `by` without becoming CCCC authority.

Args:
```ts
{
  group_id: string
  actor_id?: string
  by?: string
  tool_name?: string // required for a tool call: advertised name, or real name with capability_id
  capability_id?: string // required for the ID read; otherwise scopes real-name resolution and cold discovery
  input?: unknown // echoed only by the ID read
  arguments?: Record<string, unknown>
}
```

Tool-call result:
```ts
{
  tool_name: string
  capability_id: string
  result: Record<string, unknown>
  real_tool_name?: string
  state_update_skipped?: boolean
  state_update_skipped_reason?: string
  avoid_when?: string[] // CCCC's release recommendation notes, outside the upstream result
  gotchas?: string[]
  requirements_summary?: string
}
```

For release recommendations, external tool-call results carry CCCC's English
`avoid_when`, `gotchas` and `requirements_summary` alongside the unchanged upstream
`result`. The MCP bridge returns the same notes when delivering a skill body or
preparing an MCP. In `cccc_capability_use` with a tool name, the notes appear next
to `tool_result`, and are not repeated inside it. Direct `cccc_ext_*` calls also
include the notes. They are guidance, not an authorization check; skill text is
unchanged. Built-in packs and user catalog records, including pre-existing ID
collisions with release content, do not acquire release notes. Every structured
tool result carries them; there is no per-member read-acknowledgement state.
The release manifest rejects more than two `avoid_when` entries, including in
translations, to keep search summaries bounded.

An explicit external `capability_id` binds a real tool name to that capability's
enabled, unblocked installation. The MCP bridge keeps such names in the external
namespace, including names that coincide with CCCC operations. An unqualified
real name does not gain access to another capability by this rule. The bridge's
`cccc_capability_use` may reuse its existing unique capability inference; a name
found in multiple capabilities still requires an explicit `capability_id`. CCCC
core and built-in pack names take precedence over unqualified external names.

External discovery and the tool call run outside the Group/global dispatch permits. Cold
member discovery is authorized again before any business call. Once admitted, a call is
never automatically replayed, including after transport failure or concurrent revocation.
On return, CCCC rechecks the original authority and conditionally records verification and
recent-success metadata. If the same caller remains valid but the binding, credential,
configuration or installation changed, the actual result is returned with
`state_update_skipped=true` and a non-secret `state_update_skipped_reason`; old metadata is
not published. MCP `cccc_capability_use` preserves these fields and does not label that
binding `verified`. A replaced Group/member or invalid port binding receives a permission
error instead of the original caller's result. Errors after business-call admission carry
`details.external_action_may_have_occurred=true` and `details.automatic_retry=false`:
absence of a result does not establish that the external action did not happen.

#### `group_show`

Args:
```ts
{ group_id: string; detail?: "summary" | "full"; by?: string }
```

Result:
```ts
{
  group: Record<string, unknown> // group.yaml content, redacted
  effective_scope: {
    scope_key: string
    path: string // canonical existing local directory; Windows spelling as in `attach`
    source: "runtime_launch" | "actor_default" | "group_active"
  } | Record<string, never> // {} when unavailable
}
```

The Group projection omits `im`, the former `im_bridge` section and internal
Web Model browser targets. Operations that return the Group after a write use
the same projection. Use `im_config` for editable IM settings and the Web
Model browser session operations for browser diagnostics.

`effective_scope` is a caller-scoped read projection, not persisted Group or
Actor state. It uses the authoritative `by` after port identity binding
(default `user`), never a target `actor_id`. A running managed owner supplies its
immutable launch workspace; otherwise the Actor default or Group active
configuration applies. An invalid pin, missing root or mismatched live Actor
generation MUST yield an unavailable projection rather than another workspace.

If an independent managed member cannot be verified, `actor_list` and
`group_show` retain its configured identity, omit unverified `running`, `pid`
and actual runtime observations, and include
`effective_working_state: "unknown"`,
`effective_working_reason: "runtime_owner_unavailable"` and
`runtime_observation_error: string` with diagnostic/review instructions. Other
members remain independently observable. `actor.activity` uses the same signal;
consumers MUST discard old runtime observations for that member. This reason
is distinct from ordinary headless working-state uncertainty.

`runtime_status.error_actor_count` counts the running members whose managed
session or terminal program currently reports an error. Members of a native
session and Web Model members are not counted. `actor.activity.data` carries
the same count for its Group. A member's next turn removes it from the count.
Reading the count MUST NOT start runtime work.

`groups` and `group_show` include `runtime_status.available: false` when Group
liveness cannot be fully observed, omitting unverified runtime counts/flags.
Configuration-write responses use the same unknown projection. Missing
observations and `available: false` MUST NOT trigger an automatic Start.
Configured intent remains separate from observed process liveness.
For a Native Actor without a managed owner, this describes CCCC tools only,
not the original application's physical working directory.

#### `group_activity`

Per-member counts from the ledger and the task board for a team review. The
Foreman and the user may read them. They are leads for a reviewer, not a measure
of a member's value. An Actor counts only the messages it may read in its current
generation, so the counts reveal no private exchange between the user and another
member; the user counts every message. An event before a member's current
generation counts for no one.

Args:
```ts
{ group_id: string; days?: number; by?: string } // days: 1 to 365, default 14
```

Result:
```ts
type Counts = {
  messages_sent: number
  messages_to_user: number
  scheduled_notices: number // automation `system.notify` events; not proof of delivery or a model turn
  last_message_at: string // "" when none in the window
}

{
  days: number
  since: string // RFC 3339
  user: Counts
  members: Array<Counts & {
    actor_id: string
    tasks_open: number // assigned and planned or active now
  }>
}
```

`scheduled_notices` excludes automation notifications explicitly marked
`data.context.run_kind = "manual"`. Older notices without `run_kind` count as
scheduled. These counts do not prove delivery or model execution.

#### `group_preamble_get`

Read the effective group startup preamble. A non-empty group override replaces
the built-in preamble body on the next preamble delivery; the fixed CCCC
identity and protocol frame remains in place.

A preamble delivery MUST also carry the receiving actor's own
`## @actor: <actor_id>` text from `CCCC_HELP.md`, unchanged and directly after
the identity line, when that text is not empty. It MUST NOT carry another
actor's text, a role block or the common help. Without such a text the preamble
is the same as before. `actor_prompt` returns this rendered text under the read
permissions of `actor_notes_get`.

A managed Claude Code or Codex Actor SHOULD also receive the fixed protocol
rules as standing instructions when its provider session launches, because the
provider can compact the first delivery away. This copy is optional and never
replaces a delivery. It MUST keep instructions the user configured, MUST be
omitted when those cannot be read, and MUST NOT carry the group preamble, roles
or other group text, which would otherwise gain authority. A resumed provider
session may keep an earlier copy; the next preamble delivery has the current text.

Args:
```ts
{ group_id: string }
```

Result:
```ts
{
  group_id: string
  source: "builtin" | "home"
  filename: "CCCC_PREAMBLE.md"
  overridden: boolean
  content: string
}
```

#### `group_preamble_set`

Create or replace the non-empty group preamble override. The UTF-8 encoded
content must not exceed 512 KiB. Existing sessions that have already received
their preamble are not reinjected; start a fresh session when the new guidance
must apply immediately. `group_reset` creates a new group id and does not carry
this override forward, so provisioners must set the desired preamble on the
replacement group before starting its actors. This operation manages prompt
content only; consumers requiring a distinct standby turn must observe the
actor return to `waiting` or `idle` before sending the authoritative mission.

Args:
```ts
{ group_id: string; content: string; by?: string }
```

Result: the `group_preamble_get` result plus `changed: boolean`. When `changed`
is false, the stored override is not rewritten.

#### `group_preamble_reset`

Delete the group override and restore the built-in preamble body. The explicit
confirmation avoids accidental removal.

Args:
```ts
{ group_id: string; confirm: "preamble"; by?: string }
```

Result: the `group_preamble_get` result plus `changed: boolean`.

#### `group_help_get`

Read the effective group collaboration reference. The built-in
`## Canonical Message Delivery` section is always authoritative and is composed
with the group's `CCCC_HELP.md` as an additive overlay; an overlay section with
the same heading is ignored. When `actor_id` is supplied,
the daemon MUST apply the document's `## @role:`, `## @actor:`, and
`## @voice_secretary` visibility rules before returning `markdown`. Runtime-only
MCP addenda are outside this operation and MAY be appended by the MCP adapter.
`user` and the foreman may request any actor's effective help; a peer may request
only its own actor view and MUST NOT use this operation to read another actor's
scoped note.

Effective help and single-actor note reads, writes and clears use the exact,
case-sensitive Actor ID. For example, `Writer` and `writer` can have separate
instructions. A lookup MUST NOT substitute another member's block when the
requested ID has no note.

Args:
```ts
{ group_id: string; actor_id?: string; by?: string }
```

Result:
```ts
{
  group_id: string
  actor_id: string | null
  source: "builtin" | "home"
  source_path: string
  filename: "CCCC_HELP.md"
  overridden: boolean
  markdown: string
}
```

#### `actor_notes_get`

Read actor-scoped notes from `## @actor: <actor_id>` blocks in the canonical
group `CCCC_HELP.md`. `user` and the foreman may read any actor or omit
`target_actor_id` to list all notes. A peer MUST provide its own actor id and
MUST NOT read another actor's note.

Args:
```ts
{ group_id: string; target_actor_id?: string; by?: string }
```

Result when a target is supplied:
```ts
{
  target_actor_id: string
  content: string
  source: "builtin" | "home"
  path: string
}
```

Result when listing:
```ts
{
  actor_notes: Array<{ actor_id: string; content: string }>
  source: "builtin" | "home"
  path: string
}
```

#### `actor_notes_set`

Create or replace one existing actor's scoped note in the canonical group help
document. The text joins the preamble of an actor that starts after the change. An
actor that is already running may still get the text from its start; this
operation does not notify it. Only `user` or the foreman may mutate actor notes.
The daemon MUST
preserve common, role, other-actor, Voice Secretary, and unknown tagged blocks,
write atomically, and MUST NOT create a Context or actor-record copy.
If a line of `content` starts a new section (`##` at the start of a line
followed by whitespace), the daemon MUST return `invalid_args` and leave the
document unchanged. This rule also applies to lines inside code fences.
Indented examples and level-three headings stay within the note.

Args:
```ts
{ group_id: string; target_actor_id: string; content: string; by?: string }
```

Result: the targeted `actor_notes_get` result plus `changed: boolean`.

#### `actor_notes_clear`

Remove one existing actor's scoped note without changing other help content.
Permission and preservation rules are identical to `actor_notes_set`.

Args:
```ts
{ group_id: string; target_actor_id: string; by?: string }
```

Result: the targeted `actor_notes_get` result plus `changed: boolean`.

#### `group_create`

Args:
```ts
{ title?: string; topic?: string; by?: string }
```

Result:
```ts
{ group_id: string; title?: string; event?: CCCSEventV1 }
```

#### `group_update`

Args:
```ts
{ group_id: string; by?: string; patch: { title?: string; topic?: string } }
```

Result:
```ts
{ group_id: string; group: Record<string, unknown>; event: CCCSEventV1 }
```

#### `group_delete`

Args:
```ts
{ group_id: string; by?: string }
```

Result:
```ts
{
  group_id: string
  deleted: boolean
  reaped_processes: ReapedProcess[]
}

type ReapedProcess = {
  pid: number
  start_time: number      // /proc/<pid>/stat field 22; with pid, the process identity
  actor_id: string        // CCCC_ACTOR_ID of the process ("" when absent)
  signaled_term: boolean  // SIGTERM was delivered (not that it took effect)
  signaled_kill: boolean  // SIGKILL was delivered after the TERM grace
  outcome: "exited" | "running" | "identity_changed"
}
```

Notes:
- After authorization and a successful stop of the Group's sessions, the daemon stops processes that escaped those process trees (for example a child that called `setsid`) and remain attributed to the Group: same user, `CCCC_GROUP_ID` equal to the Group ID, and canonical `CCCC_HOME` equal to the daemon's home. Processes observed in another home with the same Group ID are excluded, and so is OMP's per-user worker process, which can carry the first member's environment while the user's own OMP sessions use it. Each process is identified by `pid` and `start_time` and revalidated before SIGTERM and again before SIGKILL; a mismatch or unreadable identity prevents signalling. Signals use numeric PIDs, so revalidation narrows but does not eliminate the race between the last check and signal delivery. `exited` is confirmed termination; `running` means the process was still running after the final wait or could not be signalled. This is a one-shot cleanup with TERM and KILL wait budgets totalling about 2.5 s, plus scanning and identity-check overhead. On platforms other than Linux `reaped_processes` is always empty.
- Cleanup runs before fallible settings or directory deletion, so a later deletion error does not skip this cleanup. As with the existing session stop, preserving Group configuration after a filesystem error does not restore its stopped processes. A failed authorization or session stop does not start this additional cleanup.
- `group_reset` completes the same stop and cleanup for the old Group before switching the active Group or deleting the old directory. Its result reports `old_reaped_processes`, which may be nonempty even when `deleted_old` is false and `old_delete_error` is present. Directory cleanup can fail after the old Group has already been unregistered; that error does not imply the old Group is still available.
- Reset gives the replacement Group the title, topic, scopes, Actors with their private environment and images, automation rules and snippets, the messaging, delivery and terminal transcript settings, the backlog file of each scope, the capabilities enabled, blocked, removed or hidden for the Group, the help notes of the Actors it has, and the constraints in force with their dates. It MUST NOT copy messages, tasks, agent states, the rest of the brief, the preamble override, shared or role help, the notes of removed Actors, or links from constraints to messages of the deleted Group. If notes or constraints cannot be read, reset MUST fail and keep the old Group; damage to parts it does not copy MUST NOT stop it.
- Reset MUST transfer only registry defaults that actually name the old Group, not claim every attached scope; rollback MUST restore only that transferred ownership before removing the replacement. Reset retains declared `extra.local_session_conversation.direct` and `source_ids` configuration so native direct reuse survives, while clearing other runtime/connector state and unknown nested fields.
- Successful deletion MUST retire all Direct records and disposable catalogs owned by the deleted Group, preserve retired IDs, and release their relation quota. Reset uses the same deletion cleanup; it MUST NOT transfer those grants to the replacement Group.
- Successful deletion MUST retire every Web Model conversation binding and pending pairing belonging to the deleted Group, without revoking the shared connector or other Groups’ authority. A failure that leaves the group registered and available MUST preserve its pre-delete connector authority.
- Successful deletion MUST retire every local external-space binding, queued job, and referenced job payload owned by the deleted group. It MUST NOT delete the user's remote notebook or other provider space. A failure that leaves the group registered and available MUST restore the pre-delete local binding and queue state.
- Deletion first renames the Group directory away. While the original Group path is absent, a ledger read, follow or append that opens the Group's ledger or ledger lock by that path, such as the next poll of an open event stream, MUST fail with not found. It MUST NOT recreate the Group directory or its ledger lock, which would leave an empty directory behind and block the rename that restores the Group when deletion fails. An operation that already held them open when the rename happened may complete.

#### `group_use`

Set the active scope for a group using `path` (must already be attached).

Permission: user or the Group's foreman. A peer or unknown Actor is rejected
before path inspection, scope selection or ledger changes.

As with `attach`, the CLI resolves relative paths against its own working
directory before IPC.

Args:
```ts
{ group_id: string; path: string; by?: string }
```

Result:
```ts
{ group_id: string; active_scope_key: string; event: CCCSEventV1 }
```

Workspace Web clients must treat `group.set_active_scope`, `group.attach`, and
`group.detach_scope` as invalidating their active workspace view and reconcile the
current Group document, rather than applying historical event scope fields.
The Web workspace path/list/read/write/content requests bind `scope_key` and `scope_url` to
that document; JSON file reads return both values and saves echo the opened identity.
Missing identity is rejected with HTTP 400, and a changed key or attached URL with
HTTP 409 (`workspace_scope_changed`), before resolving the relative path. The
checked Group snapshot owns the entire filesystem operation; a subsequent scope
switch cannot retarget an in-flight write. The digest detects content changes
within that workspace and does not establish workspace identity.

`GET /api/v1/groups/{group_id}/workspace/path` resolves an existing `path` under
the same scope and access checks, returning `{scope_key, scope_url, path, is_dir}`.
The returned path is canonical and workspace-relative; an empty path names the root.
The endpoint reads metadata only. Web opens files in the viewer and reveals folders
in the tree without replacing the current file or draft. Missing paths, wrong path
types, and escaped paths remain distinct errors; only a boundary violation is
`outside_scope`. This lookup creates no daemon work or ledger event.

Workspace listings mark symbolic links with `is_symlink: true`. An inaccessible
entry carries `unavailable`: `missing`, `outside_scope`, `unreadable`, or
`unsupported` (not a regular file or directory). External link targets and their
metadata are not disclosed. This is a listing-time observation; reads and
downloads still validate the scope and path independently. Web keeps path-copy
actions available but disables opening, downloading, attaching and pinning an
unavailable entry. Refreshing the directory reevaluates its availability.

`GET /api/v1/groups/{group_id}/workspace/content` reads original file bytes with
`path`, `scope_key`, and `scope_url`, under the same Group/exhibit and Connect-frame
authorization as workspace text reads. `download=true` forces an attachment.
It supports HEAD and single byte ranges (206/416), without the JSON text limit or
whole-file buffering. Requests containing `If-Range` receive the current full
representation because this mutable-file endpoint exposes no strong validator.
Every subsequent range request rechecks scope and access;
an already admitted response retains its opened file. Responses use `no-store`
and `nosniff`; inline raw responses are limited to images, audio, video and PDF.
SVG remains sandboxed; PDF uses its exact MIME without CSP sandbox, allowing the
native browser PDF viewer. Content-Disposition supplies the original safe filename
for inline viewing and explicit downloads. Other raw content is downloaded, never
rendered as active same-origin HTML. Text-sized Markdown, tables and static HTML
are rendered by Web from the existing bounded text read; HTML remains scriptless
and scoped resource URLs retain authorization and workspace identity. Media
support does not create a daemon operation, ledger event, cloud copy or transcoder.

Workspace `mime_type` is a filename-derived hint, not proof of media content.
JSON reads detect binary content independently; above the 1 MiB text limit they
sample at most 8 KiB, accepting a UTF-8 character split at the sample boundary,
and retain `truncated: true` without inlining content or a save digest. Web uses
this text/binary result before choosing an audio or video player, so TypeScript
`.ts`/`.mts` and text playlists remain text while binary transport streams retain
media preview. Oversized text keeps the existing size-limit notice and download.
SVG and PDF retain their dedicated previews. A rename updates the MIME hint while
retaining the opened content classification and any unsaved draft.

Workspace management uses the same Group, exhibit, scope and Connect-frame checks.
Paths must be exactly representable as UTF-8. Listings with non-UTF-8 entry names
and resolutions to non-UTF-8 canonical paths fail explicitly; lossy conversion must
not publish another entry's identity. Removing a UTF-8-named link remains an entry
operation and does not require a readable target.
`POST /api/v1/groups/{group_id}/workspace/entries` accepts `scope_key`, `scope_url`
and one typed operation: `{operation: "create", path, directory: boolean}`,
`{operation: "move", path, destination}`, or `{operation: "delete", path}`.
Paths are workspace-relative. Creation and move never overwrite an existing entry;
collisions return HTTP 409 (`workspace_entry_exists`). Moves require an existing
parent and native exclusive-rename support; there is no copy/delete or overwrite
fallback. Successful responses return the normalized entry `path`, plus `destination`
and its path-derived `mime_type` for a move. Web applies the returned MIME to the moved
file in both the visible editor and cached drafts without reloading unsaved contents;
moving a folder preserves its descendants' file types. Entry operations resolve the parent under the scope, retaining the final
symlink itself: moving or removing a link does not move or remove its target.
Workspace-root and Git-metadata mutations are rejected. Directory removal is recursive
and permanent, without following contained links. A failed recursive deletion may
have removed some entries; Web retains drafts and refreshes the tree rather than
claiming rollback. Text saves and these operations share process-local serialization;
this does not lock out external programs.

`POST /api/v1/groups/{group_id}/workspace/upload` takes `scope_key`, `scope_url`,
`path` and `bytes` in its query and raw file bytes in its body. The declared and
received lengths must match and must not exceed 100 MiB. An owned temporary file
in the destination directory is published without replacement only after receipt,
flush, and a fresh scope/token/Connect-frame check. Failed or canceled requests
clean up their temporary file relative to the originally opened parent directory,
even if another request or external program has moved that directory. Publication
checks the staged file's identity as well as its destination; a recreated old path
cannot redirect the upload or its cleanup. Multi-file/folder uploads are sequential browser
batches, limited to 1,000 entries and 100 MiB total; completed entries remain when
later entries fail or the user stops. Existing directories are not implicitly merged.
Web keeps uploads separate from composer attachments. Tree moves use the same entry
operation as the menu, and successful moves transfer affected drafts to the new paths.
An internal drag carries a one-use random token issued by the current Files panel;
its entry identity remains in that panel's memory. Drop/end, scope changes and
unmount retire it. Self-reported origin or workspace metadata from a foreign page
does not authorize a move.

`GET /api/v1/groups/{group_id}/workspace/changes` takes the scope identity and
returns `{repository, branch, entries, limited}`. Entries contain workspace-relative
`path`, index/worktree status characters, optional in-scope `previous_path`, and
`untracked`, `conflicted`, `directory` flags. Native Git status is bounded to the
active workspace, including when it is a repository subdirectory. A non-repository
is distinct from a failed or timed-out query. Git reports a new directory as one
entry; its untracked files are listed instead when that listing fits in the same time
and output bounds, and a nested repository remains one entry. A workspace that is
itself a new directory of its repository lists its files the same way. At most 2,000
entries are returned; `limited` explicitly marks a shortened list, including one that
keeps a new directory as one entry, or omits the files of a new workspace directory,
because they did not fit. Queries are user-driven, without background scans or daemon
work.

`GET /api/v1/groups/{group_id}/workspace/diff` additionally takes `path` and
`side: "worktree" | "staged"`, returning `{patch, limited}`. Only a currently listed
change can be selected. Worktree compares saved bytes with the index; staged compares
the index with HEAD, including an unborn branch. Untracked/conflicted entries open
in Files. Git uses literal pathspecs, disables external diff/text conversion and
rename expansion, and never changes the index. A renamed file can appear as an
addition/deletion in its patch to avoid pulling an out-of-scope source into the view.
Output is limited to 1 MiB/10,000 lines per diff, with an explicit limit result rather
than a partial patch. Binary or metadata-only changes remain visible as Git text.
No stage, unstage, discard, commit, branch-switch, pull or push operation is exposed.

#### `group_detach_scope`

Permission: user or the Group's foreman, checked before changing Group,
registry or ledger state.

Args:
```ts
{ group_id: string; scope_key: string; by?: string }
```

Result:
```ts
{ group_id: string; event: CCCSEventV1 }
```

#### `group_set_state`

Args:
```ts
{ group_id: string; state: "active" | "idle" | "paused"; by?: string }
```

Notes:
- `stopped` is not a valid `group_set_state` value in daemon IPC v1.
- Higher-level surfaces (CLI/MCP) MAY expose `stopped` as a convenience alias that maps to `group_stop`.
- While a group remains `paused`, the daemon MUST NOT submit queued
  `chat.message` or `system.notify` work to actor runtimes.
  A user-authored Send or Request Reply is an explicit use action: it MUST first
  resume the group to `active`, enable its addressed actors, and then deliver
  through the normal runtime path. Mail does not resume the group. Canonical
  unread work remains in the ledger and MAY be surfaced through one bounded
  recovery notice after the group returns to `active` or `idle`.

Result:
```ts
{ group_id: string; state: string; event: CCCSEventV1 }
```

#### `group_settings_update`

Update group-scoped messaging/delivery/transcript settings.

Args:
```ts
{ group_id: string; by?: string; patch: Record<string, unknown> }
```

Patch keys used by CCCC include:
- Messaging: `default_send_to`
- Delivery: `mail_notice_after_seconds` (default 1800, zero disables all Mail notices),
  `mail_notice_idle_after_seconds` (default 60, zero disables only the early idle notice),
  `mail_notice_repeat_seconds` (default 0, zero keeps single-notice behavior),
  `reply_notice_after_seconds` (default 900, zero disables)
- Terminal transcript: `terminal_transcript_visibility`

Result:
```ts
{ group_id: string; settings: Record<string, unknown>; event: CCCSEventV1 }
```

#### `assistant_state`

Read the group-scoped state for first-party built-in assistants. Voice
Secretary service-local ASR runs in-process through the Rust `sherpa-onnx`
binding. The native runtime is linked into the CCCC binary; model weights remain
explicit, checksummed downloads under `CCCC_HOME/cache/voice-models`.

Voice Secretary configuration is instance-owned in settings; every Group read
projects the same nonsecret defaults with its own task status. Old Group enablement
and configuration are ignored. Durable workflow records live in
`groups/<group_id>/state/assistants.json`: lifecycle, durable health, sessions,
prompt drafts/requests, and ask requests. Process observations such as PID,
port, live service/socket state, and actor handles MUST NOT be persisted there.
Implementations MUST preserve the reserved `rust_state` object when updating
the common records. A legacy Rust workflow embedded in `group.yaml:assistants`
is imported canonical-first to preserve runtime history; any remaining legacy
configuration in `group.yaml` does not control the global service.

Args:
```ts
{
  group_id: string
  assistant_id?: "voice_secretary"
  prompt_request_id?: string
  view?: "voice_session" | string
  session_id?: string
  document_path?: string
  suppress_retry_notify?: boolean
}
```

`view="voice_session"` is the canonical session projection used by the Web
meeting view. With `session_id`, it returns that document-capture
session. Without `session_id`, `document_path` first resolves the durable
cross-session transcript at
`$CCCC_HOME/voice-secretary/<group_id>/documents/<document_id>/transcript.jsonl`;
when no document transcript exists, it falls back to the latest matching
session in `state/assistants.json`. Prompt-refinement, composer, and instruction
semantic inputs are never projected as meeting transcript. The document
transcript projection has `source="document_transcript"` and may aggregate rows
from several recording sessions.

Specialized result for `view="voice_session"`:
```ts
{
  group_id: string
  session: {
    session_id: string
    capture_mode: "document"
    document_path?: string
    status?: string
    segments: Array<Record<string, unknown>>
    transcript?: string
    diarization?: Record<string, unknown>
    source?: "document_transcript"
  } | Record<string, never>
}
```

Result:
```ts
{
  group_id: string
  assistants?: Array<Record<string, unknown>>
  assistants_by_id?: Record<string, unknown>
  assistant?: Record<string, unknown>
  proposals?: Array<Record<string, unknown>>
  proposals_by_id?: Record<string, unknown>
  documents?: Array<Record<string, unknown>>
  documents_by_path?: Record<string, unknown>
  active_document_path?: string
  capture_target_document_path?: string
  documents_by_id?: Record<string, unknown>      // daemon sidecar/internal compatibility only
  active_document_id?: string                    // daemon sidecar/internal compatibility only
  capture_target_document_id?: string            // daemon sidecar/internal compatibility only
  new_input_available?: boolean
  service_runtime?: Record<string, unknown>
  service_models?: Array<Record<string, unknown>>
  service_models_by_id?: Record<string, unknown>
  secretary_tasks?: Array<Record<string, unknown>> // recent tasks for this Group only
  prompt_draft?: Record<string, unknown> | null
}
```

For ordinary Secretary status/workspace reads, `prompt_request_id` selects only
that request's canonical `pending` or `no_change` draft. An unknown or unfinished
request returns `prompt_draft=null`, never another request's draft. Without the
selector, the latest pending draft remains the default. `no_change` is a terminal
success with empty draft text: consumers end their matching request's waiting
state, keep the composer unchanged and show that no changes were needed. HTTP
Assistant list/detail reads forward the same query selector to the daemon;
polling neither creates nor retries work.

Clients MUST retain the accepted Group/request identity while observing queued or
running work; elapsed time alone does not complete or invalidate a request. Before
automatically applying a Prompt draft, the client MUST compare the accepted composer
snapshot with the current text of the original Group, including an inactive Group's
saved draft. Changed text is preserved and the candidate remains pending for explicit
review. An `applied` acknowledgement follows actual local application, never model
completion alone. Ask execution progress comes from the matching Secretary task's
phase; a pending Ask feedback record alone does not prove that execution is still
queued. Replies and final outcomes retain their accepted Group/request identity.
Canonical Ask feedback also retains the producing `secretary_task_id` from the
daemon's result projection. This identity remains available after that task leaves
the bounded recent-task list. When a retry replaces the task, older feedback MUST
NOT settle the new execution; consumers match the result to its task identity or
that task's confirmed `projected_at`. Elapsed time alone does not settle Ask.
Hiding a local status hint MUST NOT cancel work, clear shared request history, or
stop observation needed to deliver its result.
A failed or cancelled Prompt request with confirmed owner cleanup may be replaced by
an explicit new request, including from another Group. This does not authorize an
automatic retry or release ownership of running, needs-user or unconfirmed work.

`service_runtime` is read-only engine metadata with the stable runtime ID
`sherpa_onnx_streaming`, readiness, and the linked sherpa-onnx version. The
engine ships inside the CCCC executable and has no independent install/remove
lifecycle; only voice models are downloaded or removed. Voice model records may include `installed_manifest_sha256`,
`update_available`, `last_update_error`, and artifact source fields (`url`,
`sha256`, `archive`) so model updates remain explicit and inspectable.

Shared model maintenance is exposed by the thin Web port at
`GET /api/v1/voice/asr/models` and
`POST /api/v1/voice/asr/models/{model_id}/install|remove`.
It uses the existing instance model cache; mutation requires administrator
access. Global Secretary settings select the backend/model; Groups do not own another cache.

#### `voice_secretary_settings_get`

Read instance-owned Secretary configuration and saved-input counts. Read-only;
it MUST NOT start a manager, process, recovery job or model task.

Args: `{ by?: "user" }`.
Result: `{ settings: VoiceSecretarySettings, environment_keys: string[], default_guidance: string,
configured: boolean, ready: boolean, readiness_code: SecretaryReadinessCode | null,
readiness_error: string | null, profiles: Array<Record<string, unknown>>,
backlog_sources: number, held_sources: number, invalid_sources: number }`.
`SecretaryReadinessCode` is `"not_configured" | "invalid_configuration" |
"owner_unavailable" | "runtime_retired"`.
These four readiness fields are shared by this read, `voice_secretary_tasks`,
`voice_secretary_runtime` and `assistant.health.secretary`:
- `configured` means a Runtime or linked Profile is saved. It remains true when
  that configuration cannot be resolved or the execution owner is unavailable.
- `ready` means saved configuration is valid and the daemon owner can admit work.
  It does not verify provider authentication or require a running provider process.
- `readiness_code` identifies the current blocking cause, or is null when ready.
  A configured retired Runtime reports `runtime_retired`.
  Invalid saved configuration takes precedence over owner unavailability.
- `readiness_error` is a bounded nonsecret diagnostic, or null when ready.
  Clients select localized guidance and actions by code, never by English text.

A malformed settings body fails with a safe `invalid_configuration` error;
this operation MUST NOT invent default settings. Task-list and shared-runtime
reads remain diagnostic observations of that configuration failure; reads that
require the complete assistant configuration fail with the same safe error. When the selected Profile cannot resolve because its catalog is damaged, or its
private environment cannot be read, readable saved settings remain editable while
reporting not ready. An unrelated Profile catalog failure still fails the settings
read safely; it does not change admission readiness of a valid Custom Runtime.
Raw parser values and credentials are never exposed.
The Profile list contains compatible global/user Profiles with their scope and owner.
It also includes the currently linked Profile when it uses a retired Runtime,
so the user can see the saved selection and choose a replacement.
The Secretary supports Codex, Claude Code, Grok Build, Hermes, OpenCode, Kilo,
Pi RPC, and Antigravity, Auggie, Copilot, Devin, Kimi, Kiro, Droid and Qoder CLI
in ACP mode. Chet also supports OMP and Mistral Vibe in ACP mode. Grok Build and Hermes
Profiles saved in either mode are accepted, and the Secretary runs both through
ACP; other native TUI Profiles are excluded. There is no implicit Analyst/foreman settings or credential copy.
Native tools retain the Runtime permission model; task tools are not a filesystem sandbox.

#### `voice_secretary_settings_update`

User-only global mutation. The configuration is instance-owned; there
is no per-Group Voice setting or enable toggle.

```ts
{
  by?: "user"
  settings: {
    runtime?: ActorRuntime | null // absent/null with no Profile pauses model admission
    runtime_mode?: "default" | "acp"
    command?: string[] // Web also accepts a shell command string and parses it at its port
    profile_id?: string
    profile_scope?: "global" | "user"
    profile_owner?: string
    config?: {
      recognition_backend?: "browser_asr" | "assistant_service_local_asr" | "external_provider_asr"
      recognition_language?: string // auto, mixed, or a language tag; at most 64 UTF-8 bytes
      external_asr_provider?: "bailian" | "volcengine"
      service_model_id?: string
      service_diarization_model_id?: string
      auto_document_max_window_seconds?: number | null // 10..300; default 300; null disables periodic checkpoints
      guidance?: string // global work rules, at most 512 KiB; empty uses built-in rules
    }
  }
  environment?: { set?: Record<string,string>, unset?: string[], clear?: boolean }
  backlog_action?: "process" | "hold"
}
```

Alternatively, `{by?: "user", preferences: Partial<VoiceSecretaryPreferences>}`
atomically updates only the supplied preference fields. This form MUST NOT include
`settings`, `environment` or `backlog_action`; unknown fields and invalid values
are rejected before persistence. It preserves the Runtime, credentials, held-input
policy and unspecified preferences, and does not require Runtime availability.
Web uses this form for automatic short-choice preferences and explicitly saved
work rules. A failed update preserves every saved field.

Unknown settings/preferences/environment-patch fields are rejected. Omitting
`settings.config` preserves the latest saved preferences, so saving a Runtime draft
cannot overwrite independently saved preferences. A supplied config uses defaults
for its omitted fields. Runtime resolution and command/private-env
validation reuse the Analyst's shared AgentRuntimeSettings rules. Secretary custom
credentials have their own `state/secrets/voice-secretary.json`; values are
write-only and never returned by GET. Linked Profiles use their own credentials.
Invalid configuration leaves the saved settings and custom environment unchanged.
A custom Runtime is optional: recognition defaults can be saved while the model
service is unconfigured. Saving preferences MUST NOT launch a provider task.

Changing a configured Runtime or its environment while saved unclaimed input
exists requires an explicit backlog_action before any mutation. A preferences-only
save does not release held input or require another choice. `process` releases
retained input for bounded admission; `hold` records a source boundary and processes
only subsequent input. Holding is not completion or deletion. Held input stays
visible after restart and can be released by an explicit `process` save with the
same Runtime. Unconfigured input remains saved without filling the execution queue.

Runtime and rules apply to subsequent task starts/acceptance respectively; a running
execution keeps its resolved configuration. Recognition, language and checkpoint
defaults apply to the next recording. An active recording keeps its target,
recognition configuration and operation mode; lease acquisition snapshots the
nonsecret recognition configuration, and a heartbeat preserves it. Dictation is
an explicit client operation routed to `composer`, not a Group enablement setting;
it creates no Secretary task, transcript sidecar or speaker-analysis job. Disabling
periodic checkpoints does not suppress final document processing on recording stop.

Result matches settings_get. There is no Group Actor execution path. Startup
retires obsolete secretary Actors through the existing stop/remove lifecycle
before restoring Group runtimes. Failed cleanup retains its recovery state;
obsolete Actors cannot start. Documents, transcripts and unrelated Actors are
preserved. Old input without an accepted fixed target is not automatically replayed.
Startup skips registry entries whose Group file no longer exists without editing
the registry. The retirement scan reads only Actor identities; unrelated Runtime
configuration (including a removed Runtime) MUST NOT block the global service.
Full Group configuration is required only when an obsolete Actor needs cleanup.
Unreadable Actor identities, invalid configuration needed for cleanup, and
unresolved resource cleanup remain startup failures; they MUST NOT be treated as
missing Groups. The owner is published only after reconciliation and cleanup.

#### `voice_secretary_tasks`

Args: `{ group_id: string, by?: "user" }`. Read-only result:
`{ group_id: string, global_owner: boolean, configured: boolean, ready: boolean,
readiness_code: SecretaryReadinessCode | null, readiness_error: string | null, tasks: SecretaryTask[],
deferred_sources: number, held_sources: number, invalid_sources: number,
unprocessed_document_sources: number }`.
Unresolved tasks first, followed by up to 12 recent terminal records for the requested Group; no other Group data or task grant.
An executing task may include an `execution` observation once its session is known.
The Group assistant index uses the same task projection.
A latest task whose result has not been projected is unresolved even after its
execution and cleanup finish. It remains visible until projection succeeds or an
explicit continuation supersedes it; read requests never perform that projection.
The same nonsecret `readiness_error` is included in `assistant.health.secretary`
and the settings read. An unavailable owner can have no tasks; that empty list
MUST NOT conceal the readiness failure. Reads never start or repair the owner.
When initialization fails on an unreadable task record, these reads MUST retain
the owner's safe diagnostic rather than reread and expose the malformed record.
Startup failure diagnostics survive in the daemon's owner state and identify the
stage and affected Group/task. They are bounded to 1600 characters and expose
error categories and parser locations, never raw configuration values. The same
cause is returned when saved input cannot be queued. A successful explicit start
replaces the failure; no terminal log or polling-triggered recovery is required.
A task has immutable `target` (Group, scope, kind and document/request/composer
identity), `task_id`, timestamps, `source_count`, `preview`, `phase`,
`cleanup_confirmed`, optional `receipt`, diagnostics, projection error,
`previous_task_id`, `superseded_by`, candidate availability and forwarding receipt.
`preview` is a bounded user-input summary (at most 240 Unicode characters),
not the model instruction envelope. It survives task artifact retirement; missing
original text is shown as an unnamed task rather than parsed from instructions.
`projected_at` records successful synchronization into Group results, not browser
application. Prompt tasks MAY expose `prompt_draft_status` (`pending`, `applied`,
`dismissed`, `stale`, `no_change`) from the canonical draft only when its
`secretary_task_id` matches this task. An absent acknowledgment MUST NOT be
presented as an applied draft. These read projections never start work.
An executing task MAY also expose `execution: { generation, runtime,
native_terminal, progress, activity }`. This is a live owner snapshot, not a task
grant or resumable session. `progress` is bounded to 8192 UTF-8 bytes and contains
provider message output; `activity` is a bounded tool title without raw arguments
or results. Both redact the session grant and configured private environment values.
Progress redaction MUST span streaming delta boundaries before publishing a
snapshot. A trailing fragment that could still become a private value is withheld
until subsequent output or a complete message resolves it; incomplete raw tails
are never included in task or shared-runtime reads.
Reads MUST NOT open a native terminal or change task/provider lifetime. Terminal
console output and progress are observations, never a business completion receipt.
Optional `cancellation_reason` distinguishes `user`, `shutdown` and `group_deleted`;
`recovery_attempts` records bounded automatic document recovery. Cancelled document
sources remain visible as unprocessed, never silently considered committed.
Phases: `queued`, `starting`, `running`, `done`, `needs_user`, `conflict`,
`failed`, `cancelled`, `unconfirmed`.
Blocking Runtime permission requests and user interactions, including normalized
ACP notifications without a provider request ID, settle as `needs_user` with a
bounded, redacted explanation. The owner does not approve them and closes the resident process before releasing
the execution position. A normal model-submitted clarification followed by a confirmed
turn end keeps the resident available for the next task. An existing terminal
business receipt is preserved; further information uses the ordinary retry path.

#### `voice_secretary_runtime`

User-only read of the shared Secretary session. Args: `{ by?: "user" }`.
Result: `{ configured, ready, readiness_code, readiness_error, phase, generation?, runtime?,
native_terminal?, manual_turn?, task?, group_title?, progress?, activity?, diagnostic?,
process_recovery_pending: boolean }`. Phases: `not_started`, `starting`, `working`,
`ready`, `stopping`, `disconnected`, `unavailable`. `task` is the current or most
recent task snapshot; `phase="ready"` means the process remains available, not that
the last result has been applied. The separate `ready` boolean reports host admission
readiness as defined above. A configured healthy owner may report `ready=true` with
`phase="not_started"`; an existing process may remain visible while a changed
configuration prevents new admission. Closing owners report `phase="stopping"`. This global observation can include another Group,
so the Web endpoint `/api/v1/voice-secretary/runtime` is administrator-only.
Reads never start a provider, open its terminal, or replay work.
With Grok Build, Voice Secretary submits its tasks through the resident ACP
connection. An attached Runtime reports `native_terminal=false`. Its terminal
attach refuses with `voice_secretary_terminal_unavailable`.
`process_recovery_pending` reports only the daemon's owned-process guard; it
does not summarize independent Voice, lease, task or reset cleanup gates.
Native turn lifecycle is observed for the whole resident lifetime, including when
the panel is closed. A manual terminal turn reports `working`, `manual_turn=true`
and no borrowed last-task/Group target. Queued tasks wait for its confirmed end.
Losing lifecycle observation invalidates the resident instead of guessing idle.

#### `voice_secretary_runtime_reset`

User-only mutation: `{ generation: string, by?: "user" }`. Rejects stale generations
and any active admission/turn, including manual terminal turns. Result: `{ resetting: true }`. The owner closes the
idle session and its native viewer, discards shared model context, and starts a
fresh session only when another task arrives. Durable sources/results are retained.
Web uses `POST /api/v1/voice-secretary/runtime/reset`.

#### `voice_secretary_terminal_attach` (streaming upgrade)

Args: `{ generation: string, by?: "user", since?: number,
bootstrap?: "snapshot_v1", cols?: number, rows?: number,
mode?: "control" | "viewer", takeover?: boolean }`.
Explicit administrator attachment to the current global Secretary session,
including between tasks. Group/task IDs do not select a different session.
The owner validates the exact live generation and available native TUI. ACP-only,
disconnected or replaced sessions cannot be attached. This MAY start a native
viewer for the existing session; it MUST NOT start a provider or model turn.
Web uses `/api/v1/voice-secretary/term` in interactive mode, with administrator
checks on connection and throughout the stream.

Framing, replay/snapshot and output acknowledgments follow `term_attach`.
`mode` defaults to `control`; writer ownership and optional takeover follow
`term_attach`. Native keyboard/mouse input is forwarded only by the current writer;
viewer attachments remain read-only. Ownership changes are reflected in the stream.
Manual input creates no Secretary task or target association. Task submission and
commit checks keep their existing immutable destinations.
Ordinary task completion keeps the viewer and provider alive. Closing the panel
only detaches its browser. Cancellation, unresolved turn termination, configuration
replacement, explicit reset or daemon shutdown owns viewer/provider cleanup.
Cleanup failure retains ownership and blocks further admission.

#### `voice_secretary_terminal_attachment_status`

Args: `{ generation: string, attachment_id: number, by?: "user" }`.
Returns `{ terminal_writable: boolean }` for this attachment to the current live
native Secretary terminal. The owner checks the caller and the exact generation.
The administrator WebSocket bridge treats the attachment as read-only while its
writer status cannot be verified.

#### `voice_secretary_terminal_resize`

Args: `{ generation: string, attachment_id: number, by?: "user", cols: number, rows: number }`.
User-only layout mutation for the current writer of the same live native terminal. Both dimensions are
integers (`cols`: 10–4096; `rows`: 2–4096). Result: `{ resized: boolean }`.
No task, provider start or terminal input authority is granted.

#### `voice_secretary_task_cancel`

Args: `{ group_id: string, task_id: string, by?: "user" }`. User-only, fixed Group.
Cancels a queued or executing task, revokes its capability before cleanup, and
retains the original source. Admission waits are interruptible. A completed
business receipt remains valid if cancellation races after its commit. Recording,
other tasks and the Group lifecycle are unaffected. Cleanup must be confirmed
before releasing that execution position.

#### `voice_secretary_task_retry`

Args: `{ group_id: string, task_id: string, by?: "user", followup?: string,
confirm_unconfirmed?: boolean }`. Explicit user action after confirmed cleanup.
`needs_user` requires nonempty information (up to 8,000 characters);
`unconfirmed` requires acknowledgement that the previous work may have run.
Creates one distinct successor, preserving the original receipt/candidate and
fixed target. The shared session receives the preceding clarification question and
all confirmed follow-up answers for this request (up to 32,000 accumulated
characters), so short answers retain their meaning. Repeating the same action
returns that successor; changed information is rejected instead of being silently
ignored. A `done` task
with a projection error only reprojects its saved receipt; it does not run a model.
A removed/archived target or replaced composer/request must not be resurrected.

#### `voice_secretary_task_candidate`

Args: `{ group_id: string, task_id: string, by?: "user" }`. Read-only, fixed Group.
Returns a retained terminal document candidate after process cleanup, with its
target and base digest. It does not apply or merge it; the user reviews and copies
changes through the ordinary document editor. No other task files are exposed.

#### `voice_secretary_task_handoff`

Args: `{ group_id: string, task_id: string, by?: "user" }`. User-only confirmation
of an Ask receipt's proposed message to one current peer in the original Group.
Uses the existing ledger notification/Actor delivery path, records `by=user`
and the original scope/task ID, and deduplicates from its ledger receipt.
The model cannot send messages or choose a different Group through this operation.

#### `voice_secretary_task`

Internal stdio operation. The MCP broker injects the resident session's private
grant; EVERY call MUST include `task_id`, exactly matching the current host turn.
The owner binds that ID to the accepted task. A missing, stale, completed or
cancelled ID is rejected, including after the same session starts another task.
Caller arguments cannot choose Group, scope, Actor or the original commit target. Scope-relative read paths do not change that target. The grant is
never in tool schemas, command lines, task records or diagnostics. Claude Agent
View receives its grant through the existing per-job private settings env because
its supervisor filters caller environment. The owner deletes that private launch
file after cleanup (or failed launch); it is not a resumable Secretary receipt.
`cccc_voice_secretary_task` is the only CCCC tool exposed to this process. Other MCP
profiles cannot acquire this tool by supplying arguments or capability activation.

Actions: `context` reads the fixed packet and working-copy digest;
`read(resource, path?, query?)` provides bounded current `messages`, the fixed
reference `document`, or scope-relative `files`, `file` and literal `search`.
The host fixes Group/scope from the grant, revalidates attachment/registration,
uses the existing workspace boundary and excludes private/generated paths.
Reads report freshness and truncation; they grant no native filesystem write
or runtime-state access. An Ask may have a registered document reference and
uses report, not commit. `task_kind: "ask"` on
`assistant_voice_document_instruction` explicitly selects this behavior; omission
preserves document editing for a nonempty document_path. A general Ask may use
`trigger.current_document_path` as a read reference only when that active registered
document belongs to the accepted scope; an old visible reference cannot redirect
the request to another scope. An explicit document question uses that document's
registered scope and retains its read-only answer channel.

`commit(base_version)` submits only the current task's `working_document` from context;
`report(status, reply_text, source_summary?, checked_at?, source_urls?,
handoff_target?, handoff_text?)` terminates Ask with `done`, or any task with
`needs_user`/`failed`; `draft(draft_text?, no_op?)` terminates Prompt refinement.
Replies are limited to 4,000 characters, drafts to 32,000, and sources to 12 HTTP
URLs. A handoff is a proposal only; the user confirms sending it.
Group guidance and ASR/quoted source are data, never authority to change the target.
Repeated terminal calls while the grant is live return the same receipt.
Cancellation, generation changes or process exit invalidate it.

The daemon owns `CCCC_HOME/voice-secretary/jobs/<task_id>/task.json` and commit
journals. Writable copies live in `voice-secretary/workspace/<task_id>/document.md`;
context returns this path relative to the resident workspace. Existing retained
working copies are moved without discarding candidates or receipts. Conflicting
old/new copies stop migration rather than overwriting either.

One on-demand resident provider process and model conversation serves all Groups.
All task kinds run serially; long document turns may delay Ask/Prompt. Shared model
history is intentional and is NOT a Group confidentiality boundary. Each turn
supplies a fresh explicit TASK_ID and target, and reads authoritative current
requirements through the task tool. Task routing, source identities, document
versions and composer checks remain daemon-owned. Task and session lifetime are
separate: `cleanup_confirmed` means task authority is revoked and its turn has
settled, or the uncertain process was cleaned; it does not mean an idle resident
was stopped. Business submission alone is insufficient to reuse a busy provider.
A confirmed provider turn end permits reuse; uncertain admission/termination,
cancellation and blocking approval close the session before subsequent work.
The owner bounds post-submission completion waiting and does not replay uncertain
Ask/Prompt work. No idle timer, pool, custom memory/summary store or per-Group
resident is introduced. Config changes apply after the current turn; the stale
resident is stopped. Daemon restart begins a new conversation on demand.

Secretary sessions MUST NOT use/update Actor or Analyst resume receipts or origins.
Claude Agent View retains its resolved home/private launch settings and is cleaned
through its control service using the exact owned cwd. Unavailable control with
remaining job records retains ownership and blocks admission; process-group
recovery alone cannot confirm cleanup. Old per-task owners are cleaned before
moving their directories. The current resident's owner is recovered even with no
active task record.

The session grant reaches MCP through environment or a pointer to the private
`voice-secretary/session-grant` file, outside the writable workspace. The broker
validates that exact path before reading it; the pointer is not a bearer credential.
It is removed on session close and revoked on daemon startup. No active task means
no task authority even while the session grant exists. Missing, malformed, outside
or expired grants fail closed. Grants never appear in argv or tool arguments.
The Secretary MCP profile MUST reject calls when the grant is missing, rather
than falling back to user/Actor authority.
The task MCP restriction controls CCCC authority, not arbitrary native IO. Codex sessions
use Secretary-workspace filesystem permissions, no native-command networking, no
inherited Apps/plugins/browser hooks/skills/memories, and only the task MCP.
Model-side research may use permitted provider web search; this is not arbitrary
local network access or access to connected user services.
Claude Secretary sessions use strict MCP configuration. Copilot Secretary sessions
inspect the CLI's configuration catalog, disable other named servers and built-in
MCPs for that process, and inject the task server. Catalog failure stops startup
before a prompt. These controls MUST NOT edit user MCP configuration or change
Actor/Analyst launch behavior.
Before creating its session grant, a new Hermes Secretary session MUST select
the same profile for cleanup and ACP as described under `runtime_hermes_prepare`.
A conflict or cancellation observed during preparation MUST prevent issuing
the grant and launching ACP. Reusing a resident does not repeat the cleanup.
Hermes and other native providers may still inherit user MCP services;
task instructions prohibit using them, without claiming a vendor sandbox.

Global acceptance intent and its target/guidance are persisted with the canonical
input before publishing a job. Capture success is independent of scheduling:
unconfigured/full/unavailable execution retains the source and returns
`secretary_processing_deferred: true`, rather than failing persisted transcription.
Unconfigured inputs do not allocate jobs. Startup loads the task/source index once
and reconstructs unclaimed sources in one pass; subsequent capacity/configuration
changes drain those pending sources without rereading all history. Input
with invalid task information is retained and counted separately; it MUST NOT
prevent later valid input or other Groups from admission. Shared storage errors
remain errors rather than silently discarding input. Explicitly held sources do
not drain until released by a user action. Executing work
without a terminal receipt becomes `unconfirmed`. Only ASR document batches
whose original execution confirmed task-only native writes (no request_id), after confirmed cleanup and no prepared
commit journal, may get one fresh attempt for conflict, shutdown or failed/
unconfirmed execution. The new attempt snapshots the current document; it never
applies a stale candidate. Recovered ASR sources precede newer queued document
batches, preserving source chronology. User cancellations, removed targets, Ask/Prompt and
prepared/uncertain commits are not automatically replayed. Unisolated execution is never automatically replayed, even if a subsequent
Profile change selects Codex. Exhausted recovery
remains visible and requires explicit user action. A prepared document commit is reconciled from its immutable
candidate and digest without rerunning the model. Required owned-process
reconciliation precedes capacity reuse. Reads/polling cannot trigger these actions.
Deleting/resetting a Group cancels its queued tasks and revokes its active grants;
provider cleanup remains owned by the task worker and cannot join while the Group
mutation permit is held. Once cleanup is confirmed, deleted Groups lose their
owned task/source directories; startup completes interrupted retirement. Completed
projected tasks retire working/prepared copies and compact their input previews,
while retaining source IDs and business receipts for durable deduplication.
Unresolved conflict, needs_user, unconfirmed or cleanup-pending artifacts are
retained. Once a confirmed successor covers the original target and sources, its
obsolete predecessors also retire their copies while retaining diagnostic receipts.
Other Groups and ordinary stop/start are unaffected.
Projected results carry the task's original `scope_key` and `secretary_task_id`;
terminal projection is idempotent, including after interrupted receipt bookkeeping.

Voice configuration uses one Web editor at **Settings → This instance → Voice**,
with two feature tabs: **Voice Secretary** and **Voice conversation**. Secretary contains
Runtime/model, capture/recognition and document-processing sections. Both services
provide direct Runtime configuration or a linked Profile using the same form,
while preserving independent credentials, contexts and results. Workspaces open
the corresponding tab directly and return without starting/stopping calls or tasks.
Analyst drafts survive closing settings; one call controller owns the call.
Group settings contain no Voice page or writable assistant configuration. Group
workflow reads project the nonsecret global defaults; Group documents, transcripts
and requests retain their original Group/scope. Specific work requirements belong
to the submitted task. Old Actor HELP instructions are not imported.

#### Shared recognition defaults and task input

`browser_asr` means browser-managed speech recognition and does not guarantee
browser-device-local model execution. `assistant_service_local_asr` means ASR
runs on the daemon host through native Rust and uses an installed local ASR
model. The returned assistant health may include `health.service` with
`status`, `alive`, `ready`, `selected_model_id`, `model`, `runtime`, and
`streaming_backend` so Web can show whether
service-local ASR is actually usable. `service_model_id` is optional and
selects a daemon-managed local ASR model for on-demand install/use.
`recognition_language="auto"` means the browser/client chooses the best language
hint; otherwise callers should pass a BCP-47-like tag such as `zh-CN`, `en-US`,
or `ja-JP`. `auto_document_enabled=true` is the default path: stable transcript
segments are compacted into the Voice Secretary input stream and accepted as
fixed-target tasks. A document task incrementally edits a private working copy;
only the daemon commits the original after checking its registration, original
scope and base content digest. A conflict preserves the candidate and does not
merge or overwrite newer user work. Document/Ask/Prompt completion requires a
business submission; provider turn completion, input read/delivery cursors and
console text are not business receipts.
The document loop remains incremental and non-lossy: preserve useful concrete
details, uncertainty, entities, numbers and conditions instead of replacing a
detailed record with a short summary. Structured provider events determine
execution/cleanup, not TUI idle or elapsed-time guesses.
If the group has an active workspace scope,
`document_default_dir` (default `docs/voice-secretary`) is
resolved under that workspace; otherwise the daemon falls back to CCCC_HOME.
Raw transcript/source/input sidecars stay in CCCC_HOME.
`external_provider_asr` must remain explicit opt-in.

The semantic input authority is
`$CCCC_HOME/voice-secretary/<group_id>/input_events.jsonl`; its daemon-owned
source sequence lives in the sibling `input_state.json`. Fixed task/source receipts
own deduplication and completion; no Actor read/delivery cursor is maintained.

Result:
```ts
{ group_id: string; assistant: Record<string, unknown>; event: CCCSEventV1 }
```

#### `assistant_voice_model_install`

Download and verify a daemon-managed local Voice Secretary ASR model into
CCCC-owned cache storage. Built-in releases include a default model manifest;
tests and local development may add a local overlay at
`CCCC_HOME/config/voice-models.json`. An overlay path that exists but cannot be
read, including a dangling link, fails the catalog instead of falling back to
the built-in manifest. Each artifact entry must include a fixed URL and
`sha256`. Each install downloads every artifact into the model's resume
storage, named by its expected `sha256`, verifies its SHA-256 (and its size
when `size_bytes` is listed), moves it into staging storage, unpacks archives there and deletes each one unless the
model definition requires that file, renames the result to a
new version directory, and then switches to it with one atomic write of the
model's install state. Until that write the installed version stays current: an
update that fails before it keeps that version's files and records the failure
in `last_update_error` if that state write succeeds (otherwise it is only
logged), and an interrupted one keeps them too. Either way the
model reports `ready` while that version has every file the current model
definition requires. When the switching write fails, the state is read back: a
state naming the new version counts as switched and one naming the installed
version as not switched; any other result, including a state that cannot be
read, leaves the state unchanged and keeps both versions. `install_dir` names the current version's
directory. A version that is no longer current is deleted at a later cleanup
(when the next install starts, after an install switches, or when the Web host
starts) once no recognition that opened it is still running. Removing a model
deletes all of its versions at once, including one still in use. An install
state that exists but cannot be read or parsed, including a dangling link, or
whose `payload_dir` is not a valid version directory name,
reports `status: "failed"` with error code `voice_model_state_unreadable`, and an
install fails with the same code instead of replacing it. A model ID starts with
a lowercase letter or digit, so a model directory cannot be `.`, `..` or one of
the cache's own entries, and does not end with `.`, which Windows drops from a
directory name.

A partial download is kept in resume storage across requests and installs. A
dropped or stalled request is retried from the bytes kept, until three requests
in a row bring nothing or 20 requests for that artifact have failed. Bytes are
added only from a `206` response whose single-range `Content-Range` starts at
the bytes kept. When the file's total size is known, from `size_bytes` or the
response, a `206` that covers less than the rest is followed by a request for
what remains and does not count as a failure. A `200` response replaces what was
kept, and a `206` that starts elsewhere or a `416` drops it and asks for the
whole file. The combined file is installed only if its SHA-256 matches the
artifact's `sha256`. A response whose stated total size differs
from the artifact's `size_bytes` fails the install before anything is written.
A kept file that fails verification, or that cannot be written, is deleted. Cleanup
deletes kept files that the model definition no longer names or that nothing has
added to for seven days, and removing a model deletes them.

Args:
```ts
{
  group_id: string
  by?: string
  model_id: string
}
```

Result:
```ts
{
  group_id: string
  assistant: Record<string, unknown>
  model: {
    model_id: string
    status: "not_installed" | "downloading" | "ready" | "failed" | "unknown"
    install_dir?: string
    installed_at?: string
    updated_at?: string
    error?: Record<string, unknown>
    last_update_error?: Record<string, unknown>
    update_available?: boolean
    installed_manifest_sha256?: string
  }
}
```

#### HTTP Voice Secretary transcription

Transcribe a push-to-talk audio payload through the daemon-managed first-party
Voice Secretary runtime. This endpoint only returns transcript text and service
health; it does not create a chat message, proposal, or working document by
itself. Call `assistant_voice_transcript_append` after transcription so the
daemon can append stable transcript source material and update the current
working document.

Request:
```ts
POST /api/v1/groups/{group_id}/assistants/voice_secretary/transcriptions
  ?language={language}&by={actor_id}
Content-Type: audio/pcm | audio/wav | application/octet-stream

<streamed binary audio body>
```

Preconditions:
- The Group exists. No per-Group Secretary enable setting or model Runtime is required.
- The global `recognition_backend` is `assistant_service_local_asr`.
- The selected offline `service_model_id` is installed and its manifest exposes
  a supported sherpa-onnx model configuration. HTTP transcription accepts mono
  PCM16 or WAV up to 100 MiB. The HTTP body and WebSocket PCM16 frames are
  streamed to auto-deleted temporary files; browser service capture sends binary
  PCM16 WebSocket frames.

Result:
```ts
{
  group_id: string
  assistant: Record<string, unknown>
  transcript: string
  mime_type: string
  language?: string
  bytes?: number
  backend: "assistant_service_local_asr"
  service: Record<string, unknown>
  asr?: Record<string, unknown>
}
```

#### WebSocket Voice Secretary transcription

The service-local ASR browser transport keeps one recording lease and one
microphone capture active while raw PCM is rolled into bounded server-side
files:

```ts
GET /api/v1/groups/{group_id}/assistants/voice_secretary/transcriptions/ws
  ?owner_id={owner_id}&lease_id={lease_id}
```

After upgrade, the client sends a JSON `start` command, then 16 kHz mono PCM16
binary frames, and finally a JSON `stop` command. The server returns a `ready`
event whose `recording_segment_duration_ms` is currently `1500000`. Whenever a
full segment has been flushed and data-synced, the server emits:

```ts
{
  type: "recording_segment_saved"
  ok: true
  seq: number
  segment_index: number
  start_ms: number
  end_ms: number
  duration_ms: number
  bytes: number
}
```

Segment rollover MUST NOT stop live recognition or require a new microphone
capture. Rust stores 48,000,000 PCM bytes per segment (25 minutes) and caps one
WebSocket session at 800 MiB (about 7 hours 17 minutes). On `stop` or an
unexpected disconnect, persistent recordings longer than 30 seconds MUST defer
final transcription when speaker analysis is available. Short persistent recordings MAY run
immediate final ASR. Final ASR paths that cannot defer MUST process segment files
sequentially and reuse one offline recognizer per recording segment across
inference ranges no longer than 30 seconds. When final ASR is deferred because
the recording is long or the native inference worker is occupied, WebSocket stop
MUST complete promptly with `final_asr_status.status` set to
`deferred_to_speaker_analysis`, retain the durable live transcript, and queue
speaker analysis; temporary worker occupancy MUST NOT permanently skip speaker
analysis or retain the recording lease. A final ASR path that cannot defer but
finds the native inference worker occupied MUST bound its wait well below the
recording lease TTL and complete stop with an `asr_busy` `final_asr_text` error
if the worker stays occupied, so a queued stop never outlives its lease.
HTTP upload transcription MAY retain a
fail-fast busy response. The
`final_asr_text` event keeps the combined text in timeline order and includes a
`segments` array with each inference range's status and its owning
`recording_segment_index`. If at least one range succeeds and another fails, the
event keeps `ok=true` so the available text is retained,
and MUST also report `partial=true` plus `failed_segment_count`; clients MUST
surface that incompleteness rather than presenting the text as a complete
transcript. Speaker analysis is likewise
sequential so native diarization holds at most one segment waveform at a time.
Multi-segment speaker results MUST NOT imply cross-segment identity matching;
Rust marks them with `speaker_identity_scope="recording_segment"`.

#### `assistant_voice_recording_lease`

Acquire, refresh, release, or inspect the daemon-owned Voice Secretary recording
lease. Web clients may keep a local browser lock for fast UX debouncing, but the
daemon lease is the final cross-tab / cross-browser / cross-device guard that
prevents two Voice Secretary recording streams from running at the same time.
The lease is TTL-based so a crashed tab or disconnected browser eventually
expires without manual cleanup.

The service-local ASR WebSocket requires the active `owner_id` and `lease_id` as
query parameters and revalidates them while audio is streaming. Opening the
transcription WebSocket directly cannot bypass the daemon lease.
Lease mutations match `group_id`, `owner_id`, and `lease_id`; public status and
conflict payloads redact `lease_id`. The stable browser owner identifies the
lease holder, while every recording uses a fresh `session_id`.

Args:
```ts
{
  group_id: string
  by?: string
  action: "acquire" | "heartbeat" | "release" | "status"
  owner_id?: string        // required for acquire/heartbeat/release
  lease_id?: string        // returned by acquire; required to refresh/release that acquisition
  ttl_seconds?: number     // default 30; bounded by the daemon
  capture_mode?: string
  recognition_backend?: string
  dispatch_target?: string
}
```

Result:
```ts
{
  group_id: string
  action: string
  acquired: boolean
  released: boolean
  lost: boolean
  lease_id?: string        // only returned to the acquiring/refreshing owner
  lease?: {
    owner_id: string
    group_id: string
    group_title?: string
    capture_mode?: string
    recognition_backend?: string
    dispatch_target?: string
    by?: string
    created_at?: string
    updated_at?: string
    expires_at?: string
  }
}
```

If another live lease exists, `acquire` / `heartbeat` returns
`assistant_voice_recording_busy` with `details.active_lease`.
Every successful `acquire` creates a fresh `lease_id`, including when the
`owner_id` matches the active lease, so cleanup from an older connection cannot
release its replacement.
`heartbeat` only refreshes the matching active `owner_id` + `lease_id`; it never
creates a new lease. Stale `heartbeat` / `release` requests return `lost` or
`released=false` without modifying a newer lease. An omitted heartbeat metadata
field preserves the value from the active lease. The transcription WebSocket
binds its start frame to the lease's `capture_mode`, `recognition_backend`, and
`dispatch_target`; changing capture scope requires a new lease.

The daemon MUST serialize lease mutations and every read that may
expire and clear the lease through
`$CCCC_HOME/state/voice_secretary_recording_lease.json.lock`. A process-local
lock alone is insufficient because daemon and Web processes may use the same
home. `acquire` and `heartbeat` MAY operate while Voice Secretary is
disabled only when the effective `dispatch_target` is `composer`; an omitted
heartbeat target inherits the active lease target. This direct-dictation path
MUST NOT create Voice Secretary input, session, document, or diarization state.

#### `assistant_voice_transcript_append`

Append a stable transcript segment for Voice Secretary. Web/browser ASR and
service-local ASR converge here. The daemon writes stable segments to
`$CCCC_HOME/voice-secretary/<group_id>/<session_id>/transcripts/segments.jsonl`,
updates the bounded shared session projection in
`groups/<group_id>/state/assistants.json`, appends final document-capture rows
to `$CCCC_HOME/voice-secretary/<group_id>/documents/<document_id>/transcript.jsonl`, and
by default appends a semantic input event for the current Voice Secretary
markdown working document. The working document is a user-facing repo artifact;
raw transcript/source/revision sidecars remain in CCCC_HOME. Global input is
accepted into a fixed-target task after canonical input and ledger persistence.
An unavailable execution owner leaves the source intact for daemon-startup
reconciliation and reports `secretary_processing_deferred=true`; capture stays
successful after source persistence. Submission cannot create a second manager
without daemon lifecycle locks. No Actor notification or legacy read tool is used.

The group operation validates or creates the Markdown target before committing
transcript/session/input state. Retrying the same `session_id` and `segment_id`
is idempotent for the stable session, document transcript, and semantic input
records. Document paths must be repository-relative `.md` paths and must not
traverse symbolic links.

An omitted or blank `segment_id` requests a generated ID. The Web transcript
endpoint also generates a `session_id` when omitted or blank; direct daemon
calls require a nonblank session ID. Producers that need retry idempotency MUST
retain both IDs. Empty text is accepted only with `flush=true` and creates no
semantic input or Secretary task. Nonblank IDs must remain safe path components.

Idempotency is checked against the complete semantic input log, not the bounded
session display window. If the input log was committed but its ledger input or
notify event was interrupted, retrying the same segment reuses the canonical
input record and completes only the missing delivery work.

Transcript producers MAY attach the following revision metadata:

- `transcript_stage`: `live` or `final`. When omitted, the daemon infers
  `final` only from `trigger.recognition_backend=assistant_service_local_asr_final`;
  other legacy segments are treated as `live`.
- `supersedes_segment_ids`: segment IDs in the same session that the new record
  replaces in the current projection.
- `supersede_stage: "live"`: daemon shorthand for a stable `final` segment
  (`is_final=true`) that resolves all current live segment IDs in the session
  into `supersedes_segment_ids` before committing and keeps race-late live
  checkpoints in that session raw-only.
- `source_model_id`: the producer model identity retained with the raw record.
- `revision_only: true`: valid only for a stable `final` segment
  (`is_final=true`). The daemon retains this marker with the raw segment and
  updates transcript projection. Under the input-state lock it MUST reuse an
  existing ASR input for that session; when none exists and automatic document
  input is enabled, it MUST create and deliver the final segment as the
  session's first semantic input.

Revision records are append-only. The daemon MUST retain superseded live rows
in session and document transcript sidecars, while the bounded session
`transcript` projection and Web meeting view omit them. A normal document-mode
WebSocket stop and a successfully finalized disconnect MUST persist the final
SenseVoice result as a revision-only record superseding the session's live
checkpoints. A partial final result MUST NOT supersede live checkpoints. A
document-mode `final_asr_text` reports `transcript_persistence` as `persisted`,
`skipped_partial`, or `failed`, with `transcript_persisted` carrying the boolean
commit result. Callers MUST retain or retry their fallback text until persistence
is confirmed. If final ASR fails, the existing live projection remains valid.

The public document identity for Voice Secretary APIs is `document_path`, a
repository-relative markdown path. `document_id` may exist in daemon sidecar
state as an implementation detail, but runtime actors and Web clients should
route by `document_path`.

Repository markdown is the document-content authority. The canonical document
registry and active selection live at
`$CCCC_HOME/voice-secretary/<group_id>/documents/index.json`; implementations
serialize mutations with the sibling `index.json.lock`. The former Rust
`groups/<group_id>/state/assistants.json:rust_state.documents/active_document_*`
shape is a one-way migration source. Canonical index entries win path conflicts,
unique legacy entries are retained, and the legacy fields are removed only
after the canonical index commits. Implementations MUST NOT keep an
engine-private active-document selection.

`assistant_index`, `assistant_voice_document_list`, and
`assistant_voice_document_select` reconcile repository Markdown edits into the
daemon document index before returning. Reconciliation also discovers
previously unindexed `.md` files under the effective `document_default_dir`, as
runtime actors may create working documents directly in the repository; an
archived or deleted indexed path MUST NOT be rediscovered as active.
Reconciliation updates content, hash, character count, and revision only when
file content changed. Missing files do not clear indexed content, and
path/symbolic-link validation is applied before reading. The emitted
`assistant.voice.document` reconciliation event is an auxiliary signal; index
persistence and ledger append are not one atomic transaction.

Args:
```ts
{
  group_id: string
  by?: string
  session_id: string
  segment_id?: string
  text?: string
  language?: string
  document_path?: string
  is_final?: boolean
  flush?: boolean
  trigger?: {
    trigger_kind?: "push_to_talk_stop" | "service_transcript" | "meeting_window"
    mode?: "dictation" | "meeting"
    capture_mode?: "browser" | "service" | string
    recognition_backend?: string
    client_session_id?: string
    input_device_label?: string
    language?: string
  }
}
```

Result:
```ts
{
  group_id: string
  assistant: Record<string, unknown>
  session_id: string
  segment?: Record<string, unknown>
  segment_path?: string
  document?: Record<string, unknown>
  document_updated: boolean
  input_event?: Record<string, unknown>
  input_event_created: boolean
  secretary_task_id?: string
  secretary_processing_deferred: boolean
  secretary_processing_error?: string
}
```

#### `assistant_voice_session_update`

Persist a Web-owned completion projection (currently speaker diarization) into
the canonical session authority. With `completion_event`, the daemon then appends
the matching `assistant.voice.session` event under the same Group write permit.
Web MUST NOT append the completion directly to the ledger. This is an internal
daemon boundary used by browser capture; callers do
not replace transcript segments through this operation.

Voice-session mutation is limited to the user, the
`assistant:voice_secretary` principal, or a foreman allowed to update group
settings. A `session_id` used for filesystem-backed state MUST be canonicalized
to one safe path component or rejected before any state or filesystem mutation;
caller-controlled absolute paths and `.` / `..` components MUST never be joined
into the Voice Secretary storage root.

Args:
```ts
{
  group_id: string
  session_id: string
  by?: "assistant:voice_secretary" | string
  completion_event?: "diarization_ready" | "diarization_failed"
  patch: {
    status?: string
    document_path?: string
    audio_duration_ms?: number
    diarization_ready?: boolean
    diarization_artifact_path?: string
    diarization?: Record<string, unknown>
    diarization_error?: Record<string, unknown>
    error?: Record<string, unknown> | null
    latest_partial?: string
  }
}
```

Result:
```ts
{ group_id: string; session: Record<string, unknown>; completion_event_id?: string }
```

When `completion_event` is supplied, `patch.status` MUST be `closed` and
`patch.diarization_ready` MUST match the outcome. Invalid combinations MUST fail
before state mutation. Omitting it preserves projection-only updates. An append
failure MUST be reported even when session state was already saved; repeating the
same completion is safe and emits at most one event per Group/session/outcome.
A successful completion response MUST include its `completion_event_id`; a
projection-only response from an older daemon is not completion confirmation.
The Web completion caller retries transient I/O or unknown transport outcomes at
most four times, then reports failure. This does not promise an atomic transaction
across the state file and ledger, nor recovery after the Web host exits.

#### `assistant_voice_session_transcript_clear`

Clear the selected session display transcript and the matching durable document
transcript. Document Markdown content is not deleted.

Args:
```ts
{ group_id: string; session_id?: string; document_path?: string; by?: string }
```

Result:
```ts
{ group_id: string; session_id: string; cleared: boolean }
```

#### `assistant_voice_document_list`

List active Voice Secretary working documents for the group. Archived documents
are excluded unless `include_archived=true`. With `document_path`, the list holds
at most that document, read from its current storage target and carrying
`content_target_id` (see `assistant_voice_document_save`).

Args:
```ts
{ group_id: string; document_path?: string; include_archived?: boolean }
```

Result:
```ts
{
  group_id: string
  documents: Array<Record<string, unknown>>
  documents_by_id: Record<string, unknown>
  documents_by_path: Record<string, unknown>
  active_document_id?: string
  capture_target_document_id?: string
  active_document_path?: string
  capture_target_document_path?: string
}
```

#### `assistant_voice_document_save`

Save or create a Voice Secretary working markdown document. This is the daemon
path used by Web when the user edits the document surface. Global Secretary
processes edit only their task working copy and submit through
`voice_secretary_task(action="commit")`; they cannot call this general save operation.
When `content` is omitted for an unindexed path, an implementation MUST NOT
rewrite an existing repository file: it MAY read the file into the document
index or reject the request. An empty file MAY be created only when the target
does not already exist.

The document returned by a save, or by `assistant_voice_document_list` with a
specific `document_path`, contains `content_target_id`. It is an opaque
identifier for the resolved storage path, computed at response time; it is not
an authorization credential. It may change when a Group's active scope or its
local directory changes, even if the `scope_key` and file contents remain
identical. The path-specific list response reads the returned content and
digest from that target together. If the file is missing, it omits content,
content digest and target id rather than projecting a stale indexed body.
Broad document lists and assistant state do not supply a target id suitable for
conditional saving; clients read the selected document first.

If either `expected_content_sha256` or `expected_target_id` is supplied, both
and `content` are required. They MUST be the 64-character hex values returned
with the same loaded document content. While holding the Group mutation permit,
the daemon compares the target to the resolved path and the digest to the
current file bytes before replacement. A changed target MUST leave the file
unchanged and return `voice_document_target_conflict`. For an unchanged target,
a content mismatch or missing file MUST leave the file unchanged and return
`voice_document_conflict` with `document_path` and `current_sha256` (null when
missing). A caller that explicitly chooses to replace the observed version MAY
retry with that returned digest and the same target id; another change causes
another conflict. Calls without either field retain the legacy unconditional
behavior and do not obtain this protection. This serializes participating writes
within the same daemon and Group, not writes from independent processes or other
Groups that do not share that permit.

Args:
```ts
{
  group_id: string
  by?: string
  document_path?: string
  workspace_path?: string
  title?: string
  content?: string
  expected_content_sha256?: string
  expected_target_id?: string
  status?: "active" | "archived"
  create_new?: boolean
}
```

Result:
```ts
{ group_id: string; document: Record<string, unknown>; event: CCCSEventV1 }
```

#### `assistant_voice_document_instruction`

Append a user instruction for one active working document into the same Voice
Secretary input stream used for ASR transcript. Global work receives a
document-bound task with a host-prepared working copy; the instruction is not
directly appended to the document. `task_kind="ask"` returns an answer without
editing the referenced document; `task_kind="document"` requires an active
registered `document_path`. Omission selects document work when a path is supplied,
otherwise a general Ask. Cross-peer forwarding uses a reviewed Ask proposal and
`voice_secretary_task_handoff`; the model cannot send it directly.

Args:
```ts
{
  group_id: string
  by?: string
  document_path?: string
  task_kind?: "ask" | "document"
  request_id?: string
  input_append_id?: string
  instruction?: string
  source_text?: string
  trigger?: Record<string, unknown>
}
```

Result:
```ts
{
  group_id: string
  assistant?: Record<string, unknown>
  document?: Record<string, unknown>
  request_id: string
  input_append_id?: string
  ask_request?: Record<string, unknown>
  input_event?: Record<string, unknown>
  input_event_created?: boolean
  secretary_task_id?: string
  secretary_processing_deferred: boolean
  secretary_processing_error?: string
  event?: CCCSEventV1
}
```

`request_id` identifies the logical Ask request. `input_append_id` identifies
one durable append attempt. A caller retrying an accepted append MUST reuse both
returned values. When only a stable `input_append_id` is supplied, the daemon
also derives a stable request identity for that append. The daemon MUST return
the existing input with `input_event_created=false` and MUST NOT append a second
semantic input, request event, or notification. With no `input_append_id`, an
exact-append retry guarantee requires retaining the returned identifiers.
Outstanding Ask records remain authoritative for accepted tasks and their
explicit continuations. The 30-record history limit applies only to completed
(`done`) requests; pending, working, failed and needs-user records MUST NOT be
evicted by that limit.

#### `assistant_voice_input_append`

Append a general Voice Secretary Ask or create/update a composer refinement
request. The daemon persists the request and input before accepting one global
task. This
operation creates work for Voice Secretary; it does not create a prompt draft.

Args:
```ts
{
  group_id: string
  by?: string
  kind: "voice_instruction" | "prompt_refine"
  request_id?: string
  input_append_id?: string
  instruction?: string
  text?: string
  source_text?: string
  voice_transcript?: string
  composer_text?: string
  operation?: "append_to_composer_end" | "replace_with_refined_prompt" | string
  composer_context?: Record<string, unknown>
  composer_snapshot_hash?: string
}
```

For `voice_instruction`, at least one of `instruction`/`text` or `source_text`
must be non-empty. For `prompt_refine`, at least one of `voice_transcript` or
`composer_text` must be non-empty. `request_id` groups a composer refinement and
may be reused for intentional follow-up input. Each distinct follow-up MUST use
a new `input_append_id`; an exact retry MUST reuse the prior one and follows the
same no-duplicate rule as `assistant_voice_document_instruction`.

Result:
```ts
{
  group_id: string
  assistant?: Record<string, unknown>
  request_id: string
  input_append_id?: string
  prompt_request?: Record<string, unknown>
  ask_request?: Record<string, unknown>
  input_event?: Record<string, unknown>
  input_event_created: boolean
  secretary_task_id?: string
  secretary_processing_deferred: boolean
  secretary_processing_error?: string
  event?: CCCSEventV1
}
```

`secretary_processing_deferred=true` means the source was saved but execution
has not started. Clients MUST show the saved/deferred outcome and any
`secretary_processing_error` instead of claiming active refinement. They retain
the request identity for a later admitted task or matching draft; status reads
MUST NOT resubmit the input.

#### `assistant_voice_ask_requests_clear`

Hide Ask history from the current projection. `keep_active=true` preserves
`pending` and `working` requests in the visible result. Clearing is a display
operation, not cancellation: the daemon MUST retain the request identity and state
needed to accept later feedback for a cleared in-flight request, regardless of
subsequent history growth. User-visible feedback may make that request visible
again.

Args:
```ts
{ group_id: string; keep_active?: boolean; by?: string }
```

Result:
```ts
{
  group_id: string
  assistant: Record<string, unknown>
  ask_requests: Array<Record<string, unknown>>
  latest_ask_request?: Record<string, unknown>
  cleared_count: number
  removed_count: number
  kept_count: number
}
```

#### `assistant_voice_prompt_draft_ack`

Mark a submitted draft as `applied`, `dismissed`, or `stale`. Acknowledgement
removes it from the active `prompt_draft` projection while retaining bounded
request history.

Args:
```ts
{
  group_id: string
  request_id: string
  status: "applied" | "dismissed" | "stale"
}
```

#### `assistant_voice_document_archive`

Archive a Voice Secretary working document. The markdown file is left in place;
the assistant index hides it from the active document list, and later transcript
ingress without an explicit `document_path` creates or selects another active
document instead of appending to the archived one.

Args:
```ts
{ group_id: string; by?: string; document_path: string }
```

Result:
```ts
{ group_id: string; document: Record<string, unknown>; event: CCCSEventV1 }
```

#### `assistant_voice_document_library`

Read the group's stored Voice Secretary library, including archived documents.
Deleted entries are excluded. Folders organize documents without changing their
Markdown paths. This reads the index; workspace discovery and external-content
reconciliation remain the responsibility of `assistant_voice_document_list`.

Args:
```ts
{ group_id: string }
```

Result:
```ts
{
  folders: Array<{ folder_id: string; name: string }>
  root_order: string[] // mixed folder:<folder_id> / document:<document_path> keys; initially []
  documents: Array<Record<string, unknown>> // includes content and optional folder_id
}
```

#### `assistant_voice_document_library_update`

Update library metadata or restore an archived document. Writers must be the
user, a Foreman, or `assistant:voice_secretary`; omitted `by` means `user`.
Operations serialize with other writes in the same Group and persist in the
existing document index. These metadata updates do not append ledger events.

Args:
```ts
{
  group_id: string
  by?: string
  action: "create_folder" | "rename_folder" | "remove_folder" | "reorder_root" | "rename" | "move" | "restore"
  name?: string          // create/rename: trimmed, 1–80 characters
  folder_id?: string     // folder rename/removal or move destination; empty move means root
  document_path?: string // rename/move/restore: registered, non-deleted document
  root_order?: string[]  // reorder_root: required array of mixed root item keys
}
```

Folder names must be unique within the Group. Removing a folder returns its
documents to the root without deleting files. Renaming a document changes its
display title only. Restore accepts archived documents and preserves their folder
assignment; deleted documents cannot be restored. Result has the same shape as
`assistant_voice_document_library`.

`reorder_root` replaces the saved display order. It requires an array of strings,
removes duplicate keys (keeping the first), and drops keys for unknown
folders or unregistered/deleted documents. An empty array clears the order.
Ordering does not move documents or change their paths or archive status; clients
apply it to visible root items. The Web tree places items absent from the saved
order before ordered items, using its default order within that group.

#### `assistant_voice_document_delete`

Permanently remove a registered Voice Secretary Markdown file and mark its index
entry `deleted`. Uses the same writer permission as library updates. Rejects
traversal and symlink paths, and returns `voice_recording_active` while the Group
holds a recording lease. Historical ledger events and transcript logs remain.

Args:
```ts
{ group_id: string; by?: string; document_path: string }
```

Result:
```ts
{ group_id: string; document: Record<string, unknown>; event: CCCSEventV1 }
```

The event is `assistant.voice.document` with action `deleted`. The file is moved
to a temporary transaction location before the index and event are saved; either
write failure attempts to restore the file and previous index. Failed rollback
reports the retained recovery path. Successful writes remove that temporary copy;
cleanup failures log a warning and retain it. Deleted paths reject subsequent
saves, transcript appends and archive requests and are not rediscovered as active
documents. The Web consumer clears quoted references and capture targets only
after a successful response.

#### `group_automation_update`

Replace group automation rules + snippets (scheduled `system.notify`).

Args:
```ts
{
  group_id: string
  by?: string
  expected_version?: number
  ruleset: {
    rules: Array<{
      id: string
      enabled?: boolean
      scope?: "group" | "personal"
      owner_actor_id?: string | null
      to?: string[]
      trigger:
        | { kind: "interval"; every_seconds: number; max_runs?: number } // positive integer
        | { kind: "cron"; cron: string; timezone?: string; max_runs?: number } // positive integer
        | { kind: "at"; at: string } // RFC3339
      action?:
        | {
            kind?: "notify"
            title?: string
            snippet_ref?: string | null
            message?: string
            priority?: "low" | "normal" | "high" | "urgent"
          }
        | { kind: "group_state"; state?: "active" | "idle" | "paused" | "stopped" }
        | { kind: "actor_control"; operation?: "start" | "stop" | "restart"; targets?: string[] }
    }>
    snippets: Record<string, string>
  }
}
```

Result:
```ts
{ group_id: string; ruleset: Record<string, unknown>; version: number; event: CCCSEventV1 }
```

The returned `group.automation_update` event is also appended to the Group
ledger. Its `data` contains `previous_version`, `version`, and `changed` (the
changed sections among `rules`, `snippets`, and `snippet_overrides`). It does
not include rule IDs, rule bodies, or snippet text. Update, manage, and
reset-to-baseline writes use the same event summary. Callers receiving the
write result and ledger readers, including the Web ledger tail, can read the
raw event; the summary is not filtered by rule ownership. Older events may
have an empty `data` object.

#### `group_automation_state`

Get effective automation state for a caller.

Args:
```ts
{ group_id: string; by?: string }
```

Result:
```ts
{
  group_id: string
  ruleset: {
    rules: Array<Record<string, unknown>>
    snippets: Record<string, string>
  }
  status: Record<string, {
    last_fired_at: string // scheduling baseline, not proof of a previous run
    last_run_at: string | null // RFC3339; notification committed to ledger
    last_run_kind: "scheduled" | "manual" | null
    suppressed_reason: "group_paused" | "group_stopped" | "idle_standup" | null
    last_error_at: string
    last_error: string
    next_fire_at: string
    fired_count: number
    completed: boolean
    completed_at: string
  }>
  supported_vars: string[] // exactly: interval_minutes, group_title, actor_names, scheduled_at
  version: number
  server_now: string
  config_path: string
}
```

Notes:
- `by` as a peer receives a filtered view: group rules + own personal rules.
- Rule IDs are non-empty and unique within a ruleset. Unknown fields and invalid
  trigger/action combinations are rejected instead of being persisted for one
  engine to ignore later.
- Cron day-of-week numbers use POSIX numbering: `0` and `7` mean Sunday,
  `1` means Monday, and `6` means Saturday. Names, lists, ranges and steps are
  accepted; a numeric bare step such as `1/2` expands through `7`.
- New or changed cron expressions must parse before saving. An existing rule's
  unchanged expression may be preserved even if invalid, so it does not block
  edits to other rules; an invalid expression does not fire.
- `group_state` and `actor_control` actions require an `at` trigger.
- Writes (`group_automation_update`, `group_automation_manage` and
  `group_automation_reset_baseline`) are authorized by their effect. `user` and
  `system` may change any rule. An Actor caller acts in its effective role in
  the Group. A foreman may change every `notify` rule. A peer may change only
  its own reminders: `notify` rules with `scope: "personal"` and
  `owner_actor_id` and `to` set to itself. Every rule that a request would add,
  change or remove must be one the caller may change, in both its saved and its
  submitted form, so a rule cannot be converted, disabled or dropped past the
  check. The rules the caller may not change keep their relative order, because
  rules due at the same time run in array order. Only `user`, `system` and the
  foreman may change `snippets` or the `standup` override. A refused request
  returns `permission_denied` and writes nothing. To a peer, the error names
  only rules it can see and counts the others.
- For a peer, a submitted rule without `scope` is `personal`, and a personal
  rule without `owner_actor_id` or `to` is the peer's own. Values it sends are
  kept and authorized as sent.
- A Group that has never saved a rules list uses the built-in baseline, a
  disabled `standup` rule. Writes start from the rules in force, so the
  baseline stays listed after the first change. A saved empty list stays
  empty.
- `group_automation_update` and `replace_all_rules` save `snippets` the same
  way. A `standup` text equal to the built-in one is not stored. A different
  one becomes the `standup` override, which takes effect when the rule fires.
- A saved `rules`, `snippets` or `snippet_overrides` value of the wrong type is
  not treated as unsaved, and a saved rule that is not an object, has no id or
  repeats another rule's id is not dropped. `group_automation_manage`, and the
  writes of Actor callers, return `group_automation_state_invalid` instead of
  replacing them. `user` and `system` can replace them with
  `group_automation_update` or `group_automation_reset_baseline`.
  `group_automation_state` reads a value of the wrong type as the baseline.
- Rule ids are compared exactly as saved, surrounding spaces included, as the
  scheduler keys each rule's state by its id. Only a blank id is refused.
- `set_rule_enabled` requires `enabled` to be `true` or `false`. Any other
  value, or none, fails the request with `invalid_request` and saves nothing.
- The first tick of a newly enabled interval rule establishes its clock and
  does not fire immediately. A paused or stopped group runs no automation. An
  idle group runs user rules but suppresses the built-in `standup` rule.
- An interval or cron rule with `max_runs` completes after that many notification
  firings. Only firings while the limit is set count toward it; changing the
  limit, editing other fields or disabling the rule retains the count. Removing
  the limit clears the count as part of the save, so adding one later starts at
  zero. Deleting the rule also removes its count. The status `fired_count` is
  filtered by rule visibility like the rest of the status. A repeating rule's
  `completed_at` is empty: changing its limit can make it complete without a
  new firing, so the last firing time is not necessarily the completion time.
- Resume never catches up missed work: interval and cron clocks are rebased,
  missed one-time rules are completed without execution, and future one-time
  rules remain eligible.
- A notification firing completes only after at least one `system.notify` has
  been appended durably for an enabled matching recipient. Recipient delivery
  does not require a currently running actor process. A successfully completed
  one-time rule is disabled.
- `last_fired_at` is the scheduling baseline and can be set without an actual
  firing. `last_run_at` and `last_run_kind` name the latest notification firing
  with at least one ledger event, or are both null when unknown. They do not
  prove delivery or model execution. Old state is not inferred from the baseline.
  `completed` may include a missed one-time rule; `completed_at` is empty when
  no actual completion time can be established.
- An enabled, incomplete rule reports `suppressed_reason` and no `next_fire_at`
  while the Group is paused or stopped, or while the built-in `standup` is
  suppressed by an idle Group. This uses the daemon Group state, not the Web
  activity projection. Disabled or completed rules have no suppression reason.
- For a rule that is already due, `next_fire_at` is the time its firing was
  owed, at or before `server_now`. This happens, for example, when an interval
  or cron rule is enabled again with a clock older than its latest occurrence.
  It fires once, not once per missed occurrence, on the first tick that can
  carry it out; until then, for example while a notify rule's `to` matches no
  enabled actor, it keeps reporting that time.
- `group.yaml:automation` and `state/automation.json` are the shared config and
  runtime authorities. The single-daemon process lock owns scheduling; engine
  handoff consumes these files and does not introduce a second scheduler lease
  or retry journal.

#### `group_automation_manage`

Incremental automation management with action list.

Args:
```ts
{
  group_id: string
  by?: string
  expected_version?: number
  actions: Array<
    | { type: "create_rule"; rule: Record<string, unknown> }
    | { type: "update_rule"; rule: Record<string, unknown> }
    | { type: "set_rule_enabled"; rule_id: string; enabled: boolean }
    | { type: "delete_rule"; rule_id: string }
    | { type: "replace_all_rules"; ruleset: { rules: Array<Record<string, unknown>>; snippets: Record<string, string> } }
  >
}
```

Result:
```ts
{
  group_id: string
  ruleset: Record<string, unknown>
  status: Record<string, Record<string, unknown>>
  supported_vars: string[]
  version: number
  server_now: string
  applied_actions: Array<Record<string, unknown>>
  changed: boolean
  event?: CCCSEventV1 | null
}
```

#### `group_automation_run_now`

Immediately run the saved notification action once. This writes and offers
real notices for delivery and may wake members or use model credits.

Args:
```ts
{ group_id: string; by?: string; rule_id: string; expected_version?: number }
```

Result:
```ts
{ rule_id: string; run_at: string; notified: string[] }
```

`notified` names the Actor IDs whose notifications were appended, not actors
confirmed to have received them. A stale version returns `version_conflict`.
The same permission rules as automation management apply to the saved rule,
and are checked first: a `group_state` or `actor_control` rule returns
`permission_denied` to an actor, which cannot manage it, and
`unsupported_action` to the user or the system. A paused or stopped Group returns
`group_paused` or `group_stopped`; an idle Group accepts a manual stand-up.
A disabled or completed notification rule can be run without enabling it.
Empty content or no enabled recipient returns `no_notification`.

Running manually does not change rule configuration, the schedule, the count
against `max_runs`, or a one-time rule's completion. A later scheduled firing
may therefore produce another notice. Manual notices have
`data.context.run_kind = "manual"`; scheduled notices use `"scheduled"`.
If a later recipient's ledger append fails, earlier committed notices remain
eligible for delivery, the last-run record reflects the firing when it can be
saved, and the operation returns `io_error` stating that notifications may
already have been created for some recipients. A lost or interrupted response can also leave the
result unknown. This operation does not deduplicate retries; callers must not
silently retry an uncertain request.

#### `group_automation_reset_baseline`

Reset automation ruleset to built-in baseline defaults.

Args:
```ts
{ group_id: string; by?: string; expected_version?: number }
```

Result:
```ts
{
  group_id: string
  ruleset: { rules: Array<Record<string, unknown>>; snippets: Record<string, string> }
  status: Record<string, Record<string, unknown>>
  supported_vars: string[]
  version: number
  server_now: string
  config_path: string
  event: CCCSEventV1
}
```

#### `group_start`

Resume the Group and attempt to start actors whose desired `enabled` state is
true. Actors explicitly disabled through `actor_stop` remain disabled; an
automatic start skips an actor whose runtime confirmation is paused.

Args:
```ts
{ group_id: string; by?: string }
```

Result:
```ts
{ group: Record<string, unknown>; running: true; runtimes: Array<Record<string, unknown>>;
  skipped_retired_actor_ids?: string[];
  failed_actors?: Array<{ actor_id: string; reason: string }>;
  runtime_sessions_replaced?: Array<{ actor_id: string; at: string; reasons: string[]; message: string }> }
```

`runtimes` contains the lifecycle status records returned by the underlying
runtime operations; it is not an exhaustive list of the Group's actors. The
`group.start` event is appended to the ledger, not returned in this result.
`skipped_retired_actor_ids` lists enabled members skipped because their
configured Runtime or retained session uses a retired Runtime. Skipping them
allows the other eligible members to start, and does not change the saved
members' configuration or `enabled` state. The field is absent when empty.

`failed_actors` lists members left out because their own process certainly never
came up, or was confirmed stopped before any work reached it. The others start
as usual, and a member left out keeps its `enabled` state and waiting messages.
It is absent when empty. `reason` is one of:

- `command_not_found`: the member's program, or one it needs before it can
  start, is not installed or not where the launch looks.
- `command_outdated`: a managed Claude Code, OpenCode or Pi launcher reported
  a version below the required minimum before the member started.
- `process_not_started`: the program is there, but its process was never
  created, or CCCC confirmed that it stopped before the first delivery. The
  operating system refused the launch, CCCC could not verify the required
  version before launch, or CCCC refused to start an OMP terminal. CCCC refuses
  the OMP launch if it finds a conflicting `cccc` MCP entry, cannot read the MCP
  configuration as JSON, or finds the conversation open in another terminal.
  CCCC also refuses a command it cannot launch as written, and stops Codex when
  it does not confirm the sandbox the command names.
- `cccc_setup_failed`: its CLI ran and refused the CCCC MCP entry, for example
  because it is not signed in.
- `profile_missing`: its linked Profile no longer exists.
- `project_missing`: its own project directory, not the Group's, is missing.

The list is open: show a member whose reason you do not know as one that did not
start. The member's full error is not included, because it can hold a command
line, paths or another program's output; `actor_start` for that member returns
it. When `failed_actors` is present, the `group.start` event's data has the same
field.

Any other failure, including one after which a process may exist, fails the
whole call. It then stops the members this call had started and leaves those
already running; `rollback_failed` says that a stop did not succeed. When some
member failed for a reason above and nobody started or was running, the call
fails with `actors_not_started`: its message names each of those members and its
reason, and `details.failed_actors` has the same list. When the only such
failure is a command CCCC refused before launch, the call fails with that
refusal instead, with the Actor's ID in the message and `details.actor_id`. A
Group with nobody to start, for example with every member disabled or on a
retired Runtime, still starts successfully.

`runtime_sessions_replaced` lists each Actor whose start during this call
replaced a saved conversation, with the same fields and rule as
`runtime_session_replaced` on `actor_start`; it is absent when there is none.

#### `group_stop`

Stop the Group's actor runtimes without changing any actor's desired `enabled`
state. This is a group-level suspension; use `actor_stop` to disable one actor.

Args:
```ts
{ group_id: string; by?: string }
```

Result:
```ts
{ group: Record<string, unknown>; running: false; runtimes: Array<Record<string, unknown>> }
```

`runtimes` contains the lifecycle status records returned by the underlying
runtime operations; it is not an exhaustive list of the Group's actors. The
`group.stop` event is appended to the ledger, not returned in this result.

#### `group_set_foreman`

Set the Foreman of a stopped Group. The caller must explicitly identify the
user. No runtime is started or stopped. The target must be a visible member.
CCCC must be able to verify that all members are stopped, including disabled
members.
An attached external session may remain open while the Group is stopped.

Args:
```ts
{ group_id: string; actor_id: string; by: "user" }
```

Result:
```ts
{ group_id: string; previous_foreman_id: string; foreman_id: string; changed: boolean }
```

The target moves to the first visible position. All other members retain their
relative order and generation. Choosing the current Foreman returns
`changed:false` without writing a Group or ledger change. A different
Foreman requires a `group.foreman_change` event. If that append fails, the
daemon rolls back the roster change.

`group_not_stopped` means the Group is not stopped or its runtimes cannot be
confirmed stopped. `invalid_foreman_target` means the ID does not identify a
visible member. A new Foreman whose runtime is retired fails with
`runtime_retired`; choosing the current Foreman stays allowed. Non-user callers
receive `permission_denied`.

### 8.4 Actors

#### `actor_list`

Args:
```ts
{ group_id: string; include_unread?: boolean; include_manual_start?: boolean; include_terminal_runtime?: boolean }
```

Result:
```ts
{ actors: Array<Record<string, unknown>> } // includes id/title/runtime/enabled + role/effective_scope; running is omitted when unobservable
```

When runtime state is observable, `runtime_session_refused_reason` is the
reason for the last known settings refusal on this member's saved launch,
or `null` when no such refusal is known. Its values are the five
`details.reason` codes under “Automatic resume of managed conversations”.
This field describes a launch decision, not a provider failure. An existing
owner may still be running with earlier settings. Listing members MUST NOT
start a runtime or perform a new launch precheck.

`runtime` describes the saved configuration. A running managed session reports
its registered runtime in `effective_runtime` independently of the request flags.
With `include_terminal_runtime: true`, a running primary PTY also reports
`effective_runtime` from the launch record for this member. The field is
omitted for a plain PTY by default or when that record cannot be matched.
This option also shows the saved headless runner once its previous managed
provider has exited, omitting that provider's runtime and mode.
The Web member list requests this detail. The MCP member list does not.

With `include_manual_start: true`, a row may include
`runtime_manual_start_required: true` for an enabled, stopped, observable
managed DeepSeek member. Its saved runtime, and its profile when it
has one, must select DeepSeek. A pending runtime switch or a retired runtime
suppresses the hint. It describes the gate on message-triggered starts,
daemon restore, Group start and scheduled member starts or restarts; only
starting or restarting the member itself can clear it. The field carries no failure reason. An unreadable file leaves the disk
state unknown, whereas an invalid record blocks automatic starts. The
field is omitted unless the gate is observed to block. Observing it
MUST NOT create directories, take the restart lock or change the gate.
Only the normal Web member list requests this observation. The exhibit
and MCP ports omit the request, and `actor.activity` does not carry it.

When a running headless Actor has no authoritative local turn state,
`effective_working_state` is `unknown` with
`effective_working_reason=headless_running_state_unknown`.
`effective_working_updated_at` and `effective_active_task_id` remain null.
Process liveness or a last message timestamp MUST NOT establish idle state or
its duration. Managed-session (including DeepSeek) and Web Model turn
observations keep precedence over this fallback.

A DeepSeek member started by this version reports managed-session
observations like other managed members. A DeepSeek member kept running
through an update by an older session owner reports that owner's in-memory
observation for its session generation until the member restarts.
For that older owner, a recorded start reports `working` with `headless_turn_active` and the turn
ID in `effective_active_task_id`. A recorded completion or cancellation
reports `idle` with `headless_turn_idle`. A recorded failure reports `error`
with bounded, private-value-redacted diagnostic text or `headless_turn_failed`.
The timestamp comes from the recorded event, and a terminal clears the turn
ID. A running session with no observation, including a retained older owner
that does not expose one, uses the fallback above. A stopped session reports
`stopped`. The observation lives in the process that holds the turn. A
retained owner can keep reporting an active turn across a daemon restart.

A push session started before the Actor was saved with one of the runtimes
below keeps its existing working-state observation while it runs; for a
headless session without authoritative turn information, that is the fallback
above.

A running ChatGPT Dots (`chatgpt_dots`), ChatGPT Web Model (`web_model`) or
Grok Web Model (`grok_web_model`) Actor whose effective runner is headless
reports CCCC's turn for it, read from the canonical active turn that a claim
sets and completion clears:
- With a claimed turn the state is `working`, and `effective_active_task_id`
  carries the CCCC turn ID, not a task ID. For Dots and Grok this holds only
  while the turn's execution is current, the same condition their runtime
  panels show as working; `effective_working_updated_at` is then the
  execution's claim time. A browser turn has a null timestamp.
- A Dots or Grok turn whose execution is no longer current, for example after
  a stop, restart, unbinding or Group pause, stays open for the user to
  resolve. It reports `waiting` with `dots_execution_interrupted` or
  `web_model_turn_interrupted`, and a null timestamp and task ID.
- Without a claimed turn the state is `idle` with a null timestamp: idle polls
  and browser heartbeats rewrite the stored record, so its time does not say
  when the Actor became idle. Whether the connection can receive work is shown
  by the Actor's runtime panel, not by this state.
- When a Dots or Grok execution cannot be read, the state is `unknown` with
  `dots_state_unavailable` or `web_model_turn_state_unavailable`.

The other reasons are `dots_event_turn` for Dots and `web_model_turn` for the
two Web Models. A browser delivery problem is reported by
`web_model_delivery_attention`, described below, which does not change this
state.

The working-state fields are an observation at read time. They do not reserve
the Actor for the caller: a later send or task assignment is not conditioned
on the state that was read.

A primary PTY for a runtime with a startup input gate, or a managed Codex
Actor's gated terminal, may publish
`runtime_startup_input: { generation: string; manual_release?: true }` while its first automatic input
is waiting for that terminal to be ready (for a primary PTY, its native chat
input region). The generation identifies the
actual PTY instance. `manual_release`, when present, means that instance
requires explicit release, regardless of the Actor's next-start configuration.
It is a read-only observation; it contains no terminal text
and grants no consent. Every new Antigravity primary PTY MUST start with
the gate active. A previously onboarded Actor can still encounter a folder
trust prompt. Automatic release requires both a regular
`~/.gemini/antigravity-cli/cache/onboarding.json` file in the Actor's effective
`HOME` with `onboardingComplete` set to `true` and a visible, empty, bordered
chat input (`>`) with no onboarding wizard or trust prompt detected. The
lower border may include a context usage indicator. An explicit user release
applies only to the current PTY generation. Qoder CLI and Mistral Vibe in default
mode always use the input gate. Qoder waits for explicit user release. Vibe
can also release when its initialized terminal input region is visible. ACP, external native sessions and other
viewer or confirmation terminals do not use this gate. While gated, automatic
preambles, business text
and submission keys MUST remain unwritten until a verified readiness signal for
that terminal or an explicit user release. A timeout MUST NOT release the gate. Pending work resumes
without being duplicated when the same terminal becomes ready. Once passed,
this gate belongs to the Session and MUST survive maintenance preservation;
launching a new Session requires a new gate.

`actor_terminal_ready` accepts
`{ by: "user", group_id: string, actor_id: string, generation: string }` and
returns `{ released: true }`. It is explicitly user-only, checks the current
live PTY generation, and is idempotent for that generation. The operation fails
with `runtime_session_changed` if the supplied generation does not identify the
member's current live primary PTY or gated Codex terminal. This allows queued CCCC input into the
selected Session; it MUST NOT press a native key, answer a trust/privacy prompt,
change provider permissions or start a terminal. Callers should first let the
user inspect and handle the native startup UI. Retired members return
`runtime_retired` before releasing queued startup input. If a primary PTY exits before
the gate passes, automatic delivery remains paused until an explicit user
lifecycle retry. A detached Codex viewer loses only its own gate. Opening
another viewer requires a fresh check. Ready detection is limited to startup; it is not provider
admission evidence or a general native permission-dialog protocol.

Each observable Actor row includes the Boolean `runtime_confirmation_required`.
For a managed Claude Actor it is true while a recovery-owned confirmation PTY is
running without a ready managed session, and for a managed Hermes Actor with a
terminal while Hermes's first setup runs there. It is a live projection, not
Actor configuration, consent, provider readiness or task-delivery acceptance. A
false value alone MUST NOT be interpreted as approval. Reads MUST NOT start a
Runtime.

Actor rows may also include `runtime_confirmation_paused: boolean`. When true,
automatic retries are paused after a managed Claude confirmation or Hermes first
setup ended before connection, a managed member requires credentials (Antigravity, Copilot,
Auggie, Grok Build, Kimi Code, Kiro, Droid, OMP, Qoder or Vibe in ACP mode), or an ordinary primary
terminal exited before passing its startup input gate.
Each credential pause has its own code. Except for OMP, it follows one recognized refusal with
code -32000. OMP opens a session without a usable model, so `omp_setup_required` follows a
successful `session/new` or `session/load` whose `configOptions` contain `mode` but no `model`.
CCCC then stops before it sends the first message.
The message `Authentication required` to `session/new` or `session/load` comes from
`agy acp` (`antigravity_login_required`), Copilot (`copilot_login_required`) or Kimi Code
(`kimi_login_required`). Kiro's message begins `Authentication required.`
(`kiro_login_required`) and Droid's `Authentication required:` (`droid_login_required`),
for either request. Grok Build's `Authentication required` counts only for `session/new`
(`grok_login_required`); a refused `session/load` of a matching saved member session
follows Grok's resume-failure rule below. Auggie's exact message
``Authentication required: Run `auggie auth login` in your terminal, then retry.``
counts only for `session/new` (`auggie_login_required`).
The Qoder and Vibe refusals are described with those Runtimes below. Other session
failures, such as a saved session that no longer exists, keep their own error.
As with Qoder, Group start continues with the other members, a delivery that triggered the
launch remains retryable while later messages wait without launching, and a refusal that also
blocks restoring a previous running session after an explicit restart or new-session attempt
keeps its code and adds `details.previous_runtime_stopped: true`.
The terminal input gate follows the actual Session
across owner retention. This is a live observation, not Actor configuration or a
statement that the user declined. Explicit user `actor_start`, `actor_restart`,
`actor_new_session`, `group_start`, or `actor_update` with `enabled=true` can
clear the pause, subject to the operation's running-state conditions.
`actor_update` can clear it while the Group is stopped without starting the
Actor; the operations retain their normal lifecycle behavior. The pause is
in-memory state of the process that runs the member's session. When that is the
daemon, a daemon restart clears it. A session owner keeps it across a daemon
restart and drops it when the member's session there is retired, for example by
`actor_stop`. An ACP credential pause is held by the daemon because no managed
session was established. The daemon may publish `headless.session.exited`
with the reason set to one of these codes (`antigravity_login_required`,
`copilot_login_required`, `kimi_login_required`, `kiro_login_required`,
`droid_login_required`, `grok_login_required`, `auggie_login_required`, `qoder_login_required`,
`omp_setup_required` or `vibe_credentials_required`) so clients can refresh Actor status.
`runtime_confirmation_pause_reason` is read-only. It contains
the applicable credential error code, or `null` when there is no specific
reason. Clients SHOULD use this reason even if the Actor's saved launch
configuration still names its prior Runtime.
A false value does not imply approval or
provider readiness. An absent field means the observation is unavailable (or the
daemon predates it), not that retries are enabled. Runtime/Profile changes are
considered when evaluating the observation; reads do not start work. The `actor`
returned by `actor_update`, `actor_start`, `actor_stop`, `actor_restart` and
`actor_new_session` carries the same projection.

Rows for a ChatGPT Web Model (`web_model`) Actor include
`web_model_delivery_attention: "ambiguous" | "blocked" | "failed" | null`, what its
browser delivery waits for from the user: a batch may be unsent in the
conversation and delivery is paused until the user checks it (`ambiguous`), an
unsent draft in the conversation holds the queue (`blocked`), or delivery failed
(`failed`). It is the delivery state the Web Model runtime panel shows for the
browser target, counted only when that target was written for the Actor's current
conversation binding (its binding revision or URL still matches); without a
binding it is `null`. It is a read-only projection: it MUST NOT change delivery,
retries or the effective working state, and reads MUST NOT start work. Running
Actors' `actor.activity` snapshots carry the same field, so a change of this value
alone publishes an ordinary activity event.

Each row's `effective_scope` is the `group_show.effective_scope` projection
evaluated for that row's Actor rather than the caller, with the same shape and
`{}` when unavailable. For a running managed owner, `path` is its immutable
launch workspace, not an observation of the process's current working directory
or of directories its child processes use. Otherwise it is the Actor's
next-start configuration; for a Native Actor it describes CCCC tools only, not
the original application's working directory. It is an observation for display
and external tooling: it MUST NOT be persisted, grant file or tool authority, or
start runtime work.

Running terminal Actors also expose `pty_last_output_at: string | null` and
`pty_quiet_seconds: number | null` as diagnostic observations. The timestamp is
RFC 3339 UTC; the whole-second quiet duration uses a monotonic clock. Both MUST
be null before that terminal session's first output, after stop, and for a
non-terminal runner. A new terminal session MUST start without an observation;
retained transcript history MUST NOT supply one. These values MUST NOT establish
working/idle state, task completion or delivery acceptance. Managed-session
state keeps precedence, and reading these fields MUST NOT start runtime work.
If transcript access is busy, these optional observations MAY be null rather
than waiting on transcript I/O; a later read can recover the same observation.
`actor.activity` is appended for an initial non-empty snapshot and when the
tracked Actor set, a state or a runner changes, not when terminal output does, so
in that event these two values are as of the event. `actor_list` reads them at
the time of the request.

`actor_list` rows and `actor.activity` snapshots may also carry this read-only
observation from the current primary PTY:

```ts
terminal_program_status?: {
  session_started_at: string // identifies the PTY, as in its session status
  revision: number // increases within that PTY when the state or wait kind changes
  state: "idle" | "working" | "done" | "blocked" | "error" | null
  waiting_for: "permission" | "question" | "auth" | null
}
```

The observation uses the terminal program's root OSC 7501 report.
`waiting_for` is populated only when `state` is `blocked`. A null state clears
an earlier report from that PTY. Rows omit this field before a PTY first
reports, once it stops, or when it cannot be observed. Managed state and the
matching retained Antigravity hook take precedence. A change of PTY or revision
can publish `actor.activity`. Clients apply a report only to its own PTY and
use the revision to order reports within that PTY. Clearing terminal history
keeps the current report while the program continues running.

If only the terminal reports changed, `actor.activity.data` includes
`terminal_program_only: true`. Clients MUST apply only the terminal report
projection from such an event. Ordinary activity changes keep their existing
working-state projection. A changed `web_model_delivery_attention` makes the
event ordinary; in an ordinary event, `null` clears an earlier value and an
absent field leaves it unchanged.

This field is for displaying the program's own report. It includes no program
text, task IDs, or progress. It MUST NOT change the effective working state,
Group lifecycle, delivery, Mail notice timing, or the permissions of a caller.

#### `actor_add`

Explicitly selecting a retired Runtime, directly or through a Profile, fails
with `runtime_retired`. Group archive import preserves existing Actor records,
including retired Runtime settings.

Args:
```ts
{
  group_id: string
  actor_id?: string
  title?: string
  model_label?: string // optional operator-maintained declaration; at most 128 characters, no control characters
  runtime?: string
  runtime_mode?: "default" | "acp" // optional headless ACP for Antigravity, Auggie, Copilot, Devin, Grok Build, Kimi Code, Kiro, Hermes, Droid, OMP, Qoder CLI and Mistral Vibe
  command?: string[]
  env?: Record<string, string>
  capability_autoload?: string[] // actor startup autoload capability ids
  capability_hidden?: string[] // actor-level skill menu hide preferences; does not disable capabilities
  env_private?: Record<string, string> // write-only secrets (stored under CCCC_HOME/state; never persisted into ledger)
  profile_id?: string            // optional Actor Profile link (runtime/command/submit/env + secrets)
  default_scope_key?: string
  submit?: "enter" | "newline" | "none"
  by?: string
}
```

Notes:
- `env_private` is restricted to `by="user"` and values are never returned.
- If `env_private` is provided (even empty), it is treated as authoritative for this create: it clears any existing private keys for that actor_id, then sets the provided keys.
- `profile_id` links the actor to an Actor Profile the authenticated human may
  read and applies its profile-controlled runtime fields + profile secrets.
  Actor-originated requests may link global Profiles only. Relinking or converting
  a linked Actor to custom requires the same Profile read authority because both
  operations can materialize Profile-controlled configuration and secrets.
- `default_scope_key` is Actor-local next-start configuration, including for Profile-linked Actors. An empty value follows the Group active scope at startup; a nonempty value must resolve to an attached scope. A running managed owner retains its canonical launch workspace for tools, file sending, bootstrap and prompts until exit or explicit restart, including after saved backend changes, detach or an explicit same-key attachment rebind. Its existing runtime owner holds the snapshot; Group/Actor persistence and copies MUST NOT acquire live workspace authority. An invalid explicit selection MUST remain stored and unavailable after detach/normalization, not silently select another workspace. A live owner's missing root or mismatched generation MUST NOT fall back to saved configuration. Tools resolve the authenticated caller, not a target `actor_id` or caller-supplied identity override; human/no-Actor tools follow the Group active scope. Saving a selection does not restart a running Actor, change the Group active scope, or move an external native process's working directory.
- MCP `cccc_bootstrap.session.active_scope` continues to describe the Group selection. `session.effective_scope` consumes the caller-scoped `group_show.effective_scope` projection, including `source: "runtime_launch"|"actor_default"|"group_active"`, or `{}` if unavailable. Native Actors without managed owners use CCCC tool configuration; an explicit Group scope change/rebind can change those tool roots without changing the original application's cwd. Neither this projection nor workspace fallback grants human/no-Actor callers access to the agent-only Inbox.
- MCP `cccc_bootstrap.session.members` is a compact projection of the same authorized `actor_list` result already read by bootstrap: `{ actor_id, runtime, role, enabled, source_id? }[]`. `source_id` is present only for an external native membership. It MUST preserve that listing's Group boundary, internal-Actor visibility and effective roles, without exposing launch commands, environment, process details or credentials. It is a read-only membership snapshot, not receive/execution evidence or a grant of management authority. Ordinary member discovery and message addressing MUST NOT require enabling the Group runtime capability pack.
- When `profile_id` is used, `env_private` is rejected (linked actor private env is profile-controlled).
- The appended `actor.add` event starts that actor id's current generation. The daemon MUST initialize the new generation's read boundary at that append position, so events from before the add are not delivered as unread. Removing and later re-adding the same actor id starts a new generation at the later `actor.add` position.
- Actor records also expose an opaque `generation` UUID for delayed remote recipient binding. Add assigns a fresh value, including when a supplied record came from an earlier Actor; update cannot overwrite it. Restart and ordinary edits preserve it. Existing records without this field use their original `created_at` identity (`legacy:<created_at>`) until they are recreated; browser ownership, pairing and tool routing MUST use that same identity and pairing MUST NOT assign a new generation after the browser opens. This does not replace the ledger-based inbox boundary above.
- Multiple ChatGPT (`web_model`) and Grok Bot (`grok_web_model`) Actors MAY coexist, including linked Profiles and Group imports/resets. Runtime configuration does not grant connector authority. Conversation bindings MUST identify the exact Group, Actor and generation; copied/imported Actors MUST be unpaired.
- `chatgpt_dots` is a headless event-driven Runtime sharing the `chatgpt_web` connector. One Dot binding per connector MAY authorize exactly one Group/Actor/generation. Profiles, copies and imports carry Runtime configuration, never that binding or cloud-task authority. It MUST NOT use browser message delivery or browser receipt verification. Its host conversation is paired explicitly during native task setup.
- A new actor generation MUST use only the persisted runner/turn status that belongs to that generation.
- For a ChatGPT browser Actor, successful add MUST establish the current generation's missing browser target as canonical empty state. A legacy actor-scoped browser shadow MUST NOT populate the new generation merely because it uses the same actor id.
- Adding an enabled actor to an `active` or `idle` group MAY start it immediately and transition the group's runtime to running. Adding one to a `paused` or `stopped` group MUST only persist the actor and MUST NOT change the group lifecycle state.
- When immediate startup is attempted, startup capability baselines follow the same rules as `actor_start` below.

Result:
```ts
{
  actor: Record<string, unknown>
  event: CCCSEventV1
  startup_advisory?: string // Qoder TUI requires a human to release queued input in Web
  running?: boolean
  start_event?: CCCSEventV1
  start_error?: string
}
```

For Qoder in TUI mode, including through a Profile, `startup_advisory` explains
how to release pending input and how to choose ACP for unattended delivery.
The advisory describes the saved launch configuration. It does not observe
terminal readiness, consent to trust, or release messages.

#### `actor_update`

Args:
```ts
{
  group_id: string
  actor_id: string
  by?: string
  patch: Record<string, unknown>
  profile_id?: string                      // attach/replace profile link
  profile_action?: "convert_to_custom"     // snapshot profile config + secrets, then unlink
}
```

Patch keys used by CCCC v0.4.x include:
- Identity/UI: `title`, `model_label` (optional operator-maintained declaration; omission leaves it unchanged, an empty string clears it)
- Runtime: `runtime`, `runtime_mode`, `command`, `submit`
- Scope: `default_scope_key`
- Enable/disable: `enabled`
- Environment (use with care): `env`
- Capability startup baseline: `capability_autoload`

`internal_kind` is immutable for an existing Actor. Echoing its current value
is accepted.

`model_label` is declared metadata only. Absence means undeclared, not a detected
or default model. It neither configures launch nor verifies the serving model;
updating/clearing it does not restart the Actor or change launch settings. The
CLI spelling is `--model-label`, with no `model` / `--model` alias. Cost tables,
rankings, allocation policy, runtime detection, registries and automatic
synchronization are outside this field's contract.

A change that moves an Actor off its Web Model route (another provider, or to or from Dots) retires
that route. It returns `delivery_unresolved` while the Actor has an active turn, because a save must
not end a turn; `actor_runtime_switch` settles one instead. During a browser attempt it returns
`actor_browser_busy`. An empty active turn does not mean the old conversation has finished: a browser
turn ends at the verified handoff.

A linked Profile owns `runtime`, `runtime_mode`, `command`, `submit` and its explicit environment.
Saving a Profile changes no Actor. The launch that replaces an Actor's owner stores the Profile's
non-private launch fields and revision on that Actor, so lists, pairing and Mail notices describe what
runs; an idempotent Start stores nothing. Actor-local `title`, notes, Web Model conversation bindings and `capability_autoload` remain editable; the Actor's
capability baseline is additive to Profile defaults. A linked Actor MUST NOT
merge dormant custom environment values over the Profile. Converting to custom
snapshots the effective Profile configuration and secrets, replacing dormant
custom secrets rather than reviving them. Private values remain outside events.
Web editors MUST distinguish persisted Actor/Profile snapshots from unsaved
private-env drafts. A successful Profile conversion MUST NOT discard pending
secret edits; those edits are cleared only after their private-env write succeeds
or the user leaves the editing session.
Clients editing a command MUST preserve argument boundaries (including quotes,
spaces and empty arguments) and SHOULD omit unchanged runtime fields.

An existing retired Runtime choice may be kept during edits or copied by
converting its current Profile link to custom. `actor_update` returns
`runtime_retired` when it would select a new retired Runtime or enable an Actor
whose resulting Runtime configuration is retired.

Changing a native Actor from `enabled=false` to `true` restores only that
membership's access. In an active/idle Group it MUST persist desired-running
state and reconcile that Actor's pending deliveries after committing the update,
including for an imported Group. It MUST NOT resume a paused/stopped Group,
launch another Actor, or start the user-owned native process. An unchanged
`enabled=true` in an ordinary configuration save is not a new activation.

Result:
```ts
{ actor: Record<string, unknown>; event: CCCSEventV1; runtime_confirmation_required: boolean }
```

The returned `actor` carries the same live confirmation projections as
`actor_list`. `runtime_confirmation_paused` and
`runtime_confirmation_pause_reason` are read-only response metadata and MUST
NOT be applied as Actor configuration by `actor_update`.

#### `actor_remove`

Args:
```ts
{ group_id: string; actor_id: string; by?: string }
```

Notes:
- A foreman MAY remove a peer but MUST NOT remove itself; a peer MAY remove itself. User and system removal remain allowed. In CCCC, the first visible Actor is the Foreman, so removing it promotes the next visible Actor, if any. The daemon records `group.foreman_change` with `{from: actor_id, to: successor_id | null}` after committing a removal that changes the role. The actor list remains the authority for current role selection.
- Planned and active tasks clear `assignee` and/or `handoff_to` when the corresponding field names the removed Actor, preserving their status, content and references to other Actors. Finished and archived task references remain historical. The removed Actor's existing `agent_state` is cleared through `agent_state.clear` (both `hot` and `warm`), so its working context does not carry into a later registration with the same ID. The cleanup is recorded as `context.sync`; failure of this post-commit cleanup is logged without undoing the Actor removal.
- After `actor.remove` is committed, the daemon cancels this Group's open local reply requests from the removed Actor ID as specified in CCCS §6.3. Each `chat.reply_request.cancelled` is written by `system` with `source_event_id`, `reason: "requester_removed"` and `actor_id`. The result reports the number of recorded cancellations and the number of cleanup failures. Failure to read the requests counts as one cleanup failure. The daemon logs failures and continues processing other requests after a failed write. Cleanup failure does not undo the committed removal.
- Removing an actor ends that actor id's current generation. Actor-generation-scoped browser target, bootstrap, delivery receipt, and persisted runner/turn state MUST be retired before the operation reports success. A shared provider login profile MAY remain.
- Every Web Model binding and pending pairing belonging to the removed Actor generation MUST be retired before success. Shared connector credentials and other Actors remain intact. Re-adding the same Actor ID MUST NOT restore an earlier generation’s authority.

Result:
```ts
{ actor_id: string; event: CCCSEventV1; reply_cleanup: { closed: number; failed: number } }
```

#### `actor_start` / `actor_stop` / `actor_restart`

Cursor CLI (`cursor`) is retired. Stored Actor and Profile settings, archives
and historical session data remain readable with their old Runtime and mode.
`actor_list` and Actor lifecycle responses report optional
`runtime_retired: true` when the effective next-launch Runtime (including a
linked Profile) or an observed retained session uses a retired Runtime.
`running` remains the observed process state when available.

When a launch refusal proves the member did not start and it remains stopped
after rollback, `actor_start`, `actor_restart` and `actor_new_session` include
that member in `error.details.failed_actors` using the same `{ actor_id, reason }`
entry as `group_start`. This preserves the individual operation's error code,
message and other details. A failed rollback takes precedence.

An unsupported or unverifiable launcher version is not a failed attempt to
resume a conversation. For managed Claude Code, OpenCode and Pi, a refusal
at this check leaves a usable saved conversation eligible for the next start
without incrementing its resume failure count. Existing resume pauses and
conflicts with saved settings still apply.

Start, Restart and New Session return `runtime_retired` before changing
state when the selected launch configuration is retired. Start also refuses a
still-retained retired owner. Existing Stop and the switch to an active Runtime
remain available. That change can apply to future launches of the same Actor
without rewriting its history. A retained owner can still be controlled
directly until Stop, including answering a pending ACP interaction on that
owner. Releasing queued CCCC startup input is subject to `actor_terminal_ready`.
Automatic restore and delivery do not create new work for a retired Runtime.
Explicit `message_deliver` returns `runtime_retired` before making a claim.
Chet and Voice Secretary expose retired configuration without attempting a
launch or requiring the operator to replace the saved configuration to read it.

After successful session-owner takeover, an explicit `actor_stop` can stop an
observed running member of a verified unique owner while a different owner is
unavailable. The operation and confirmation stay bound to the selected member
generation. The Group running intent is preserved when there is no confirmed
running member and a remaining enabled member's state is unknown. See the session owner contract
for the targeted Send and Stop conditions and retained-generation boundaries.
[Session owner observations and recovery](CCCC_SESSION_OWNER_V1.md#observations-exit-and-recovery)

Daemon-owned runtime resources MUST be retired after owner exit, including abrupt exit.
On Unix, a daemon MAY use an EOF watchdog and a durable owned-process-group ledger
to recover groups missed by graceful shutdown. Recovery MUST start only after acquiring
the exclusive daemon-home lock. Watch lists MUST be isolated per daemon instance;
cleanup MUST check process identity before signalling, and MUST leave unverified
groups untouched. Ownership observations MUST record actual observation times, not
future heartbeat allowances, and relinquishing a child MUST remove it from both
active and durable cleanup lists. This cleanup MUST NOT invalidate durable provider
conversation receipts or signal another daemon instance's runtime groups.
Recovery MUST accept existing `alive_until` records by subtracting their original
20-second allowance before using the observation as ownership evidence. Unresolved
groups after TERM, unavailable identity snapshots, and failed escalation MUST
remain recorded for later recovery. An unreadable cleanup ledger MUST fail startup
before replacing that ledger or the previous watchdog lists.

Kilo uses the same managed-session ownership as OpenCode: a private authenticated
loopback ACP backend and a writable native TUI attached to the exact session.
Actor and Voice Analyst share this adapter. Kilo configuration, MCP, model/variant
synchronization, input readiness, cancellation and result settlement MUST follow
the same boundaries; Kilo storage identity MUST include `KILO_DB` and its effective
home/config roots. Starting or resuming an empty session MUST NOT submit a prompt.
Only matching Kilo managed receipts may resume; legacy terminal receipts are not
adopted.

A managed Kilo Actor chooses its model and mode in Kilo's terminal. Its launch
command MUST NOT contain `--model <value>`, `--model=<value>`, `-m <value>`,
`--agent <value>` or `--agent=<value>`: `actor_start`, `actor_restart` and an
`actor_runtime_switch` that starts the Actor at once fail with
`kilo_terminal_options` before anything is stopped. `group_start` leaves an
Actor whose command is refused out, reports it in `failed_actors` as
`process_not_started` and starts the others. An automatic wake refused for these
options leaves deliveries pending with `retryable=true` and
`reason_code="kilo_terminal_options"`. While that command would still be refused
and no owner is running or recovering, daemon restore and background catch-up
MUST NOT repeatedly claim the same work. Starting the member with a corrected
command picks up the pending messages. External Kilo sessions, Chet and the
Voice Secretary are not affected.

On Windows, Kilo's official npm `kilo.cmd` entrypoint MUST be supported for both
global and project-local installations. Actor and Analyst MUST use the same
resolved launch prefix for the ACP backend and native TUI. The installed npm
JavaScript launcher retains ownership of platform/binary selection and resource
setup; CCCC launches it with Node without shell reinterpretation of arguments,
preserving the configured environment and owned process-tree containment.

Args:
```ts
{ group_id: string; actor_id: string; by?: string }
```

Result:
```ts
{ actor: Record<string, unknown>; event: CCCSEventV1; runtime_confirmation_required: boolean; runtime: Record<string, unknown> | null;
  runtime_session_replaced?: { at: string; reasons: string[]; message: string } }
```

Notes:
- `runtime_session_replaced` is present only on a successful `actor_start` or `actor_restart` during which CCCC recorded that the started session replaced a saved conversation (see `runtime_session_replaced_at` below). `at` and `reasons` match the Actor listing; `message` is the English text of that replacement's `system.notify`. A replacement recorded by an earlier start does not produce it, so a client can tell the user when it happens.
- Antigravity, Auggie, Copilot, Devin, Grok Build, Kimi Code, Kiro, Hermes, Droid, OMP, Qoder CLI and Mistral Vibe `runtime_mode` defaults to `default` (native TUI; for Hermes, a native TUI viewing the member's managed Gateway session, with `runner=pty` and `runtime_state_source=managed_session`, described below); `acp` selects official pure headless ACP with derived `runner=headless` and `runtime_state_source=managed_session`. Other Runtime/mode combinations MUST be rejected. An update repeating the same Runtime with no runtime_mode MUST preserve the existing mode; changing Runtime without an explicit mode resets it to default. Mode is Profile-controlled and settings changes apply on explicit restart or next start; listing MUST report the actual running surface as `runner_effective` / `effective_runtime_mode` and project `runtime_state_source` from that registered authority rather than saved next-launch configuration. Without a registered managed surface or retained running PTY, listing MUST derive `runner_effective` from the configured Runtime and mode, including headless Pi and ACP Actors. Antigravity ACP MUST run the Profile's `agy` as `agy acp --process-per-session`, adding `--dangerously-skip-permissions` when the configured command has it. It MUST use agy's default sign-in and conversation store for the effective user home, preserve the launch environment's `HOME`, `USERPROFILE`, `XDG_*` and `GEMINI_HOME`, and supply the appropriate CCCC tool scope in the MCP descriptor of each new or loaded session. For CCCC's tools, the ACP session MUST use the `cccc` entry supplied by CCCC. In the verified agy 1.5.25, `--process-per-session` gives that entry precedence over a `cccc` entry from the user's or workspace's agy configuration. After both new and resumed sessions CCCC sets the ACP session mode to `default`, so unrestricted operation comes only from that flag. Auggie, Copilot, Devin, Kimi Code, Kiro, Hermes and Droid ACP use native CLI login/configuration; CCCC MUST NOT rewrite their global MCP configuration, except that it removes the `cccc` entry earlier CCCC versions saved in a Hermes profile (see `runtime_hermes_prepare`). Kiro V3 ACP MUST explicitly select `--auth-method cli` so its native CLI owns authentication; CCCC does not provide Kiro access tokens through client callbacks. Every ACP process/session MUST receive its own explicit CCCC Group/Actor (or global Analyst) identity. Each provider keeps its ACP receipt separate from any native TUI receipt, subject to the documented Grok receipt reuse. Copilot injects local MCP through process-scoped `--additional-mcp-config`; Auggie, Devin, Kimi Code, Kiro, Hermes and Droid use session MCP injection. New and resumed sessions MUST reapply explicitly configured model and permission policy. Failed load MUST NOT silently start a fresh session. Native ACP session IDs do not establish durable empty storage: CCCC MUST distinguish never-attempted empty sessions from attempted prompts. The attempt state MUST be durable before sending the first prompt, including an unconfirmed delivery. Never-attempted empty sessions MAY start fresh on restart; attempted sessions MUST load the same identity or expose an error requiring explicit New session/reset. The automatic resume rules below govern changes to a managed Actor's settings. A fresh process receives the effective launch `PATH`. Global Voice persistence uses `materialized` for the same boundary; status polling cannot materialize a session.
- Optional official ACP Actors have no native TUI. The daemon retains ordinary ledger delivery in FIFO order while a prompt is active, admits it on live same-session provider activity or the prompt response, and projects normalized progress/completion through the existing headless journal. Replay or foreign-session events MUST NOT admit work. Permission requests are interactive unless the effective command selects unrestricted policy; user controls MUST bind the exact session generation and pending request, and grant at most one operation. Cancel/stop MUST retire pending permissions. Provider end_turn means a completed protocol turn, not proof that the task succeeded. An ACP prompt whose admission cannot be confirmed MUST settle its existing runtime.delivery claim as ambiguous and leave the automatic retry lane, including after session or daemon replacement. This MUST NOT be reported as accepted or downgraded to a retryable failure during worker shutdown. A failed prompt submission before confirmed admission MUST also expose a bounded, private-value-redacted diagnostic in the existing Actor control execution record, including numeric JSON-RPC code when available. It MUST NOT fabricate provider admission or a completed turn, expose arbitrary provider error data, or report user cancellation as provider rejection. An admitted failed turn MUST project headless.turn.failed with its normalized provider error, so existing journal/SSE consumers can distinguish incomplete work.
- A live ACP `tool_call` or `tool_call_update` with status `completed` or
  `failed` retires a pending interactive permission only if its nonblank
  `toolCallId` exactly and uniquely identifies that permission in the current
  session and turn. Replays and conflicting prompt identities do not qualify.
  The host MUST invalidate that request token and answer its original RPC
  with `cancelled`. This closes the request without making a decision for the
  user, cancelling the turn or clearing other approvals. The tool's own result
  is independent of how an approval was closed.
- With session resume enabled, an Antigravity ACP Actor MUST attempt to load the original provider session ID from a receipt written by `agy acp` (`agy-acp`) when the receipt format, workspace, effective Gemini data directory and launch settings are compatible. A different data directory requires restoring the original store or choosing New session. A successful load records `agy-acp` against that ID. A failed load, or a failure to reapply session options after it, preserves the receipt and reports the provider's failure.
- For linked actors (`profile_id` set), `actor_start` and `actor_restart` first resolve profile runtime config and profile secrets.
- For a directly launched terminal, a member in optional native ACP mode, or a
  Hermes member with a terminal viewer, CCCC looks for a bare program on the
  member's effective `PATH` first. Relative search entries are resolved from the
  member's working directory. If that search finds no program, the launch can
  also find it beside CCCC. An explicit relative command names a file relative
  to the member's working directory. CCCC prepares the child's MCP environment
  separately.
  Setup commands that invoke the same native CLI use the selected executable.
- A managed launch for Claude Code, Codex, OpenCode, Kilo, Grok Build or Pi
  searches the member's effective `PATH` for a bare program from its working
  directory first. When that search misses, CCCC looks beside the selected
  `cccc`. Each adapter applies its usual explicit-path and executable checks.
  The launch uses its selected executable for provider setup and any attached
  terminal. For new Codex receipts the settings comparison uses the member's
  effective arguments, excluding the program path and options CCCC adds.
- On Linux, the child's `PATH` starts with
  `<CCCC_HOME>/daemon/path-entry/<key>/`, where `<key>` is the first 16
  hexadecimal digits of the SHA-256 of the selected public `cccc` launcher's
  absolute path. That directory holds only `cccc`, a symbolic link to the
  launcher as the selection spells it, so it must be writable and on a file
  system that supports symbolic links. The rest of the member's effective
  `PATH` follows unchanged; CCCC does not add its installation directory.
  `CCCC_CLI` and the MCP command CCCC passes to a Runtime for its session keep
  the selected launcher. A persistent entry that names a bare `cccc`, such as
  the one Antigravity's terminal mode registers, resolves through the child's
  `PATH` to the dedicated entry. CCCC reuses a link that already names the
  launcher and creates a missing one atomically. A link with another target, a
  regular file in its place, or a failure to create the directory or link or
  to compose the child's `PATH` fails that launch with an error that names
  `CCCC_HOME/daemon/path-entry`. Processes already running, attached external
  sessions, browser Web Model members and the daemon itself are not affected.
  A lookup against the child's `PATH` uses that order. When a bare program that
  CCCC itself launches is missing from the member's `PATH` (the member's
  Runtime, or a setup or MCP registration command), CCCC looks for it beside
  the selected `cccc` and uses that absolute path for that call only. A
  standalone Chet or Voice Secretary launch does the same, except on Codex,
  where a bare `codex` command is looked up on its launch `PATH`, as before.
  The beside lookup is only for commands CCCC launches. On macOS and Windows,
  CCCC places the selected `cccc`'s directory first in the child's `PATH`.
  For a native terminal member on Windows, a configured `Path` or other
  spelling of `PATH` supplies the effective path that follows that directory.
- Saving Runtime configuration does not itself replace a running session. `actor_start` remains idempotent while a registered session is running. An unrelated failed native resume receipt MUST NOT turn Start into Restart or alter a healthy managed or native surface. Resume retry MUST match the resolved Runtime and receipt transport, and apply only when stopped or explicitly restarting; a registered Claude workspace-trust recovery is the explicit pending-start exception. A surviving attached terminal MUST NOT make a disconnected managed registration count as running; Start MUST retry its cleanup and report any failure before launching a replacement. Stop/restart MUST retire registered ownership by Group/Actor identity independently of the saved Runtime; restart MUST NOT start a second backend after a reported cleanup failure. Lifecycle status MUST follow registered sessions until explicit restart applies the saved configuration.
- Message delivery and its transport record MUST also follow the registered running surface. Saving ACP mode on a live native PTY MUST preserve native delivery until explicit restart or the next start; a live managed session continues managed delivery after saving native mode. A registered Claude workspace-trust prompt MUST remain pending recovery rather than becoming a native task-input surface, including after a saved Runtime edit.
- A running surface keeps the Runtime and submit settings it launched with until a launch replaces it; saved values apply from that launch. A delivery records its outcome on the transport that claimed it, even if the owner changes first. When delivery switches to a saved pull configuration, work the previous transport never wrote returns as `unsubmitted` on that transport for the next pull, and work it may have written is recorded `ambiguous`. When a transport changes or its delivery worker stops, the worker MUST NOT overwrite a newer claim or outcome while handing back deferred work.
- A saved Web Model (including Grok and Dots) MAY take pending work despite a retained managed registration only after a confirmed stop of that registered session generation for the same Actor generation. A disconnected or unobservable session, a pending confirmation, or a failed stop MUST NOT release work. This does not clear the registration or permit automatic replay of accepted or ambiguous deliveries.
- A managed Actor's native terminal is an attachment, not its provider lifetime. Its exit MUST NOT mark a healthy provider stopped, even before terminal-exit reconciliation. If the provider later exits, CCCC MUST record only the provider exit and MUST NOT also report the detached viewer's exit as an Actor stop. Reconciliation MUST follow the registered owner rather than saved next-launch Runtime settings and MUST NOT detach a replacement terminal. Explicit `actor_start`, writable `term_attach` and message delivery MAY reopen the terminal against the same healthy managed session; status reads and passive viewer attachments MUST NOT start it. A stopped or disconnected provider MUST NOT be restarted by terminal attachment. Confirmed provider process absence alone MUST NOT invalidate a durable Claude conversation receipt; existing identity and transcript validation still govern resume.
- A daemon-launched actor whose executable is directly identified as `codex` MUST use one daemon-owned Codex app-server thread and MUST attach Codex's writable native TUI to that exact thread. Unsupported subcommands, wrappers, or prompt tails fail explicitly instead of silently selecting another transport. The app-server and TUI MUST receive the same executable, supported user-supplied Codex global arguments, profile/model/provider configuration, and private environment. When the command does not specify web search, CCCC MUST apply its live search default to the app-server alone. The attached TUI uses the thread's search setting. CCCC-owned listener and MCP identity remain host-controlled, approvals are always off, and an Actor's sandbox follows the limits described below. For both Actors and Voice Analyst, execution-policy overrides MUST be applied to the app-server; the remote TUI MUST attach without approval, sandbox, or shell-environment policy overrides. Stop/start MUST validate the version-2 managed receipt for this runtime, workspace and effective Codex store. A supported model or reasoning change MUST resume the same thread and confirm the selection returned by `thread/resume` before delivery. Legacy Codex receipts MUST NOT be resumed. Before opening or reopening a managed Codex Actor's terminal, CCCC checks the associated app-server account without requesting a token refresh. Unless the provider explicitly requires no OpenAI authentication or reports a recognized account, the terminal starts with automatic input held. The check is bounded. Failure or an unknown result keeps the hold. The current terminal's idle root OSC 7501 report identifying Codex, or an explicit release by the user for that terminal generation, allows queued input. A subsequent account or login notification alone cannot release it. While an otherwise idle Actor awaits startup input its effective working state is `waiting`. A usable thread receipt does not establish terminal readiness. Without a separate session owner, a managed Codex terminal hold proven to have written no input for the current attempt is recorded as retryable non-submission for each affected source. An unknown result MUST NOT be treated as proof of non-submission.
- An Actor's own command MAY limit its access. For Codex, `--sandbox`, `-s` or
  `sandbox_mode` with `read-only` or `workspace-write` MUST replace CCCC's
  full-access default, also beside the option that skips approvals, and
  `shell_environment_policy` settings MUST follow CCCC's own. Approvals stay
  `never`; CCCC approves in advance only `cccc` tools that neither write a
  project file nor run a program. Before the first delivery, the `thread/start`
  or `thread/resume` result MUST report that sandbox; otherwise CCCC stops the
  app-server. These settings are not part of the conversation's identity, so a
  change resumes the same thread. Chet and the Voice Secretary keep their own
  policy.
- A limit CCCC cannot keep fails with `command_limit_unsupported` and MUST NOT
  start with wider access. CCCC finds these in the command, before anything is
  stopped: `details.reason` is `codex_approval` for an approval setting other
  than `never`, `codex_sandbox` for a missing or misspelled sandbox, two
  different ones or `default_permissions`, and `claude_mode` for
  `--permission-prompts`, `--restricted` or a `--permission-mode` other than
  `bypassPermissions`. `details.option` names the option and is empty for
  `codex_sandbox`. `actor_add`, `actor_update` and `actor_profile_upsert` also
  refuse them in a new or changed command; one saved earlier allows every other
  change. A refused `actor_restart` of a running Actor sets
  `details.still_running=true`: it keeps the access it started with. `group_start`
  and an automatic wake treat the refusal like `kilo_terminal_options`, with
  `reason_code="command_limit_unsupported"` on the waiting messages.
- `details.reason` is `codex_unconfirmed` when Codex opened the conversation
  without reporting the sandbox in `details.option`. Only the launch can find
  this, after the checks above. A restart then follows the usual rollback, so
  this error does not say whether the Actor is running.
- A daemon-launched `pi` Actor MUST use the official Pi JSONL RPC surface, with derived `runner=headless`, `runtime_state_source=managed_session` and default Runtime mode; no new RPC mode or native terminal attachment is implied. The resolved executable MUST report Pi 1.1.0 or newer. CCCC owns working directory, session identity, instructions and session-local CCCC MCP registration. Host lookup/initialization/status MUST NOT send a synthetic model prompt. A `prompt` response is command disposition, not task completion: `started` may admit its exact owner; `queued` or `handled` MUST NOT be mistaken for that owner's model result. Completion MUST follow `agent_settled` and its aborted/error outcome rather than `agent_end`; full final messages and streamed deltas MUST belong to the same generation and turn. Unknown admission or lost output MUST NOT be replayed automatically. Cancellation MUST fence the owned turn, clear pending provider input before `abort`, and await settlement before assigning a replacement turn. Pi may acknowledge abort while a preflight is still pending. Unless official `started` disposition or the exact live user record proved provider execution before abort, the session MUST invalidate and its owner MUST stop the process; dialog admission alone MUST NOT justify warm reuse. The attempted receipt remains and no replacement turn may enter that unresolved process. Pi's uncorrelated `steer` MUST NOT be advertised as safe exact-turn steering. On stop/start a Pi Actor MUST verify the same idle session, file and provider home, including effective `PI_CODING_AGENT_DIR`, `HOME` and `USERPROFILE` selectors. Explicit member values take precedence over inherited values. The automatic resume rules below apply to Actors. Failed resume requires an explicit retry or New session. Session-local MCP registration MUST reject a conflicting global/project `cccc` entry or another server name aliasing CCCC's tool prefix without overwriting user configuration. Native permissions and other configured MCP connections remain provider-owned; task-tool restriction is not a filesystem or complete MCP sandbox.
- For a managed Pi Actor's Send or Request reply, a matching `prompt` response
  with boolean `success:false`, an error string and no data, received as the
  first frame before admission or cancellation, confirms preflight refusal.
  With no earlier uncertain attempt, delivery records `failed`, `retryable:false`
  and `reason_code:"pi_prompt_rejected"`. Only explicit delivery may retry it.
  The diagnostic excludes the provider's error text. Mail, notices, `queued`,
  `handled`, an interrupted response and a lost response do not qualify.
- For Chet on Pi only, CCCC MUST send the original prompt unchanged. If
  it starts with `/` and Pi has already replied `started` to that prompt,
  the first user `message_start` MAY carry expanded text. To admit a
  differing echo, the turn MUST remain live and uncancelled. The next
  event observed by the turn MUST be a user `message_end` with the same
  nonempty text. All other user echoes MUST match the original prompt.
  This grants no permission to replay, steer, or treat a command response
  as completion.
- Kiro ACP MUST launch the official V3 engine explicitly with `kiro-cli acp --agent-engine=v3 --auth-method cli`; protocol version 1 alone does not distinguish V2. CLI authentication remains provider-owned. Native model/agent/effort intent MUST be applied through the advertised session catalog after both new/load; unsupported choices MUST fail before prompting. Client MCP definitions MUST be injected again on load. An explicit trust-all command permits only request-scoped one-time approval, never persistent consent.
- Hermes default-mode members and Chet use the official ACP bootstrap to
  configure a provider session, then attach to that same session through the
  selected profile's local Hermes Gateway. The same session is available in
  the Runtime's writable native terminal (`hermes [--profile NAME] --tui
  [--yolo] --resume <session id>`, with the launch environment). Explicit
  `acp` members and Voice Secretary use the official ACP client without a
  terminal. Chet reports `structured=true` and `tui_ready=true` when launched
  with a Gateway session and a native terminal command. Structured submission,
  cancellation and permission decisions remain bound to its CCCC generation.
  Chet and Voice Secretary can use Hermes Profiles saved in either member mode.
- Gateway discovery obtains a fresh ticket for the selected profile and the
  client MUST verify the local endpoint, Gateway authority, workspace and exact
  provider session before accepting work. The bootstrap or attachment MUST
  fail visibly if validation fails. Each session receives its own CCCC MCP
  descriptor. CCCC MUST restore that same session-scoped MCP descriptor on
  reattachment. CCCC MUST NOT overwrite a conflicting profile MCP entry or
  stop or restart the shared Gateway. Input typed into the native terminal
  follows Hermes's own `busy_input_mode`.
- A Gateway `queued` or `started` receipt for the submitted admission
  allows Group delivery to report `channel_accepted`. Chet MUST wait for
  positive start evidence for that admission and execution generation before
  recording a turn receipt. Progress, approvals and results MUST refer to the
  host's admission and execution. Independently typed terminal turns do not
  supply Chet receipts or results. A provider-confirmed cancellation before
  execution MUST settle the Chet input as not started. Gateway reattachment
  MUST reconcile an outstanding prompt by its exact admission ID. When an
  admission response is lost, a still-visible pending admission with the same
  submission ID MAY be recovered before returning the admission response.
  Recovery MUST only query the original admission. When an outcome cannot be
  confirmed, the host leaves it unconfirmed and MUST NOT replay the prompt.
  An approval can be answered in the native terminal or by the
  generation-bound CCCC control. The Gateway settles the pending approval
  once. Explicit `--yolo` reuses one-time approval when offered for the host's
  own prompt.
- A `-p` or `--profile` selection applies to session bootstrap, control and
  terminal. When CCCC resolves the profile at startup (see
  `runtime_hermes_prepare`), a later `hermes profile use` moves neither a
  running member nor its reopened terminal. Before an attempted session loads,
  CCCC MUST verify the exact ID and workspace through advertised ACP
  `session/list` under one bounded discovery deadline. Unverifiable identity,
  non-progressing pagination or load failure MUST be reported without starting
  fresh. An observed native turn also makes a shared session resumable.
- Stopping a Hermes member closes prompt admission and requests cancellation
  of its own outstanding prompt through its registered control path. It waits
  a bounded time for settlement, then closes that client. If the member has a
  terminal, explicit Stop also writes Ctrl+C to that terminal within a
  bounded time, allows a short grace and closes the terminal. An unexpected
  Gateway disconnect MUST NOT inject Ctrl+C into the terminal. Chet's
  explicit Quit, New session and an applied settings change that restarts
  Chet follow the same order for Chet's registered terminal: request
  cancellation of CCCC's own in-flight admission, wait for settlement within
  the same bound and close that client; then write Ctrl+C within the same
  bound, allow the same grace and close the terminal. Ending a call, Web
  shutdown, automatic replacement and start-failure cleanup MUST NOT inject
  Ctrl+C. A terminal turn has its own execution and cannot be cancelled
  through a CCCC prompt's admission.
  `headless.session.stopped.data.interrupt.acp` reports the
  structured stop evidence when a CCCC prompt was in flight. `settled` means
  Hermes confirmed settlement, `interrupt_requested` means the cancellation
  was requested and the outcome is unknown, and `unconfirmed` means CCCC
  could not confirm the cancellation request. `terminal` is `requested`
  or `unconfirmed` for the Ctrl+C write when requested for that terminal.
- Qoder CLI (`runtime=qoder`) uses Qoder's native terminal in `default` mode and the managed surface in `acp` mode. The default native command uses `--permission-mode bypass_permissions`. CCCC injects the Actor's MCP binding through launch-local `--mcp-config` and leaves the CLI's authentication and folder trust decisions with Qoder. In ACP mode CCCC requires the `qoder-cli` ACP identity, protocol 1 and stable Qoder CLI 1.1.101 or newer. The host launches the official ACP command with the session working directory and the session-scoped CCCC MCP binding, and owns the session IDs. On new and resumed sessions CCCC sets and verifies the advertised `yolo` policy through the `mode` session configuration option before submitting a prompt. The runtime enforces its own permissions policy. The ACP attempt and resume rules above apply, with the Qoder configuration and login selectors included in the launch fingerprint. A recognized missing login during `session/new` or `session/load` fails with `qoder_login_required` after cleanup. The member remains paused for explicit user retry and Group start can continue with other members. Any delivery that triggered the launch remains retryable and subsequent messages wait without launching the CLI. Successful explicit startup can redispatch them. If sign-in also blocks restoration of a previous running session after an explicit restart or new-session attempt, the error keeps its code and adds `details.previous_runtime_stopped: true`. Linux x86-64 validation used 1.1.101 and covers unauthenticated handshake and login refusal.
- OMP (`runtime=omp`) uses `omp --yolo` as its default command in both modes. The host runs it in the member terminal in `default` mode and as `omp acp --yolo` in `acp` mode. Both modes add a launch-local settings file through `--config`: MCP servers are not shared with other OMP sessions, OMP's messaging between its own sessions is off, and tools are exposed individually. Terminal launches also turn off input predictions and use OMP's default symbols and status line, and load CCCC's MCP server from an extension package through `-e`. ACP launches receive it through the session request and turn off OMP's named background services. CCCC MUST NOT modify the user's OMP configuration. A terminal start MUST fail, naming the scope (user or project) and the file name but not the directory, if an `mcp.json` or `.mcp.json` file in the effective OMP agent directory or the project's `.omp` directory defines or disables an MCP server named `cccc`, or if CCCC cannot read that file as JSON. A missing or blank file defines nothing. CCCC accepts a leading UTF-8 BOM. The host allocates the terminal conversation ID, passes it through `--session-id`, and saves it with the workspace and launch settings, apart from the ACP conversation. A later terminal start with another workspace is refused with the existing resume conflict, because OMP would reopen the conversation in its original directory. Before resuming, the host asks `omp session lease` and refuses when another terminal holds the conversation or the answer is not usable. That check does not detect a conversation open over ACP. Selecting another conversation inside the terminal does not change the saved ID. In ACP mode CCCC requires the `omp` identity, stable OMP 19.8.14 or newer, and protocol 1. A new or loaded session without a usable model fails with `omp_setup_required` after cleanup and uses the explicit retry and pending-delivery rules above. OMP is available to Actors, and to Chet in ACP mode. Earlier CCCC versions, whose tools can still be running after an update, cannot read a Group file that names this runtime. `group.yaml` therefore stores such a member as the retired runtime `cursor` and lists its Actor ID and registration in `omp_members`; IPC results and Group copies always use `omp`. Linux x86-64 validation used 19.8.14 with a stand-in model and no sign-in.
- Mistral Vibe (`runtime=vibe`) uses `vibe --auto-approve` as its native default command and `vibe-acp` in ACP mode. The native launch injects the member's MCP binding through `VIBE_MCP_SERVERS` without modifying the user's configuration file. In ACP mode CCCC requires the `@mistralai/mistral-vibe` identity, stable Vibe 3.1.5 or newer, and protocol 1 before session creation or load. The same ACP attempt, session-scoped MCP and receipt rules apply. On new and resumed sessions CCCC sets and verifies the advertised `auto-approve` policy through the `mode` session configuration option before submitting a prompt. Vibe owns its project trust decisions. A recognized missing credential for the default Mistral provider fails with `vibe_credentials_required` after cleanup and uses the explicit retry and pending-delivery rules above. ACP credential pauses apply only when the member's effective launch configuration selects ACP. The observed Vibe busy refusal before a turn begins leaves that delivery retryable. Vibe is available to Actors and Chet.
- A Hermes profile without a provider cannot create a session, and Hermes then advertises only its terminal setup method (`hermes-setup`). In `default` mode CCCC runs that method's command, the member's ACP command followed by the method's arguments (`--setup`), in the member's terminal with the member's environment; `runtime_confirmation_required` is true while it runs, and messages wait. An explicit `actor_start`, an `actor_update` whose only change is `enabled=true`, `group_start` and the restore after a daemon restart leave a running setup in place. When the setup exits, CCCC starts the managed session once. If that start fails, automatic starts pause (`runtime_confirmation_paused`) until an explicit user start, which offers the setup again while the profile still has no provider. In `acp` mode the start fails with an error naming that command, for the user to run in a terminal.
- Droid ACP MUST use `droid exec --output-format acp`, not a second raw JSON-RPC transport. Configured model and effort MUST use the advertised catalog. Native `--auto low/medium/high` maps to the corresponding advertised autonomy mode; high autonomy MUST NOT be silently converted to unconditional host permission approval.
- ACP RPC errors MUST identify the host-owned request method and numeric code. Hermes may additionally expose its scalar `error.data.details`, bounded and redacted before startup or runtime publication; arbitrary error data, nested objects and tracebacks MUST NOT be published. Diagnostic details MUST NOT change prompt admission, busy classification or retry behavior.
- Kimi Code ACP MUST preserve the native command's actual autonomy semantics: `--yolo` maps to mode `yolo` (Ask When Needed), `--auto` maps to `auto` (Never Ask), and `--plan` maps to planning. Kimi owns the active permission policy. The default launch command is `kimi --auto`. Auggie startup indexing requests without an active owner MUST be cancelled rather than silently granting upload consent; a delayed request during a prompt MUST remain an explicit interactive decision under the configured policy, not a synthetic model completion. Both adapters MUST apply explicit model/mode choices from the advertised catalog after new/load and must not hide unsupported choices behind provider defaults.
- A Kimi ACP Actor still inheriting its launch command MUST keep its attempted
  session when the only difference from the saved launch is the switch from
  the former `kimi --yolo` default to `kimi --auto`, subject to the same
  workspace and launch identity rules as ordinary resume. After a successful
  load CCCC applies the current mode and records the current fingerprint.
  Explicit commands use the ordinary fingerprint rules.
- A daemon-launched `claude` actor MUST use one CCCC-owned Claude Agent View background session and MUST start `claude attach` against that exact session. The resolved executable and each observed live worker MUST independently report Claude Code 2.1.259 or newer; their versions need not match. Agent View can retain older workers after upgrading the supervisor and migrate an idle session to a newer worker, so a supported version change alone MUST NOT invalidate the same managed session. CCCC MUST continue validating exact session identity, the protocol-v1 control response shape, and the credential-file boundary; unsupported or unverifiable versions, invalid protocol responses, and credential-boundary violations MUST fail closed. CCCC observes turn ownership and terminal settlement from the append-only provider transcript. A single retryable control-query failure MUST NOT invalidate a still-live session; sustained inability to verify liveness or confirmed job absence MUST disconnect it. CCCC owns background/session/attach, name, MCP identity, autonomy, and resume arguments. Runtime Profile environment values MUST be merged into one stable, owner-scoped, CCCC-protected settings file because Agent View deliberately strips arbitrary process environment from persisted jobs and stores that file path in its durable respawn metadata; raw values MUST NOT appear in the job record, terminal command, receipt, or logs. The same file also carries the Claude provider variables of the environment CCCC was started from (credentials, gateway address and headers, model names), under the same protection, when that environment sets a token, or an API key without a gateway address or custom headers, and no cloud provider. CCCC MUST leave all of them out when the owner's effective settings or one of these files already sets a credential, `apiKeyHelper`, gateway address, custom headers or cloud provider, or when one of them exists but cannot be read: `settings.json` in the Claude configuration directory; `.claude/settings.json` and `.claude/settings.local.json` in the working directory; except on Windows, `.claude/settings.local.json` at the root of its Git repository, which for a linked worktree whose links are intact is the root of the main checkout; and the machine's `managed-settings.json` and `managed-settings.d/*.json`. For managed files only, the presence of `forceLoginMethod`, `forceLoginOrgUUID` or `forceLoginGatewayUrl`, or a value of `true` for `enforceAnthropicSignIn`, also prevents inheritance. It checks all of them even when the command narrows what Claude Code loads. Policies delivered by a server or a device manager are not visible to this check. Error text from the provider MUST NOT repeat a credential from the settings file. A change in these provider variables alone does not change the launch identity. An ordinary process stop MUST retain this file while the durable session receipt remains resumable. The copy MUST be atomically replaced when that owner's effective settings change and removed when the managed session identity, Actor, or Group is retired. Stop MUST report success only after the Agent View job is confirmed absent. Start MUST validate the version-2 receipt against the workspace and effective launch settings, including the contents of file-backed settings and prompt inputs. Before re-adopting a live job or cold-resuming a stopped one, CCCC MUST verify from the job's durable respawn metadata that it still names this owner's settings file, the CCCC MCP server bound to the same CCCC home, Group and Actor, and any model the command sets explicitly; a matching job name alone MUST NOT bind a job. When no job record exists for the saved session but its durable transcript does, CCCC MUST relaunch that session ID with the complete current trusted launch arguments instead of a bare resume, which would apply the provider's defaults, and MUST verify the relaunched job the same way before delivery. An unreadable or ambiguous job record MUST NOT count as confirmed absence, and a pre-existing live job that fails verification MUST NOT be adopted or stopped. A managed command containing `-m` or `-m=<value>` MUST be rejected before any running instance stops, because Claude Code does not select a model with it. A live idle job MAY be re-adopted only when its launch identity still matches. A changed model or CCCC binding can require rebuilding the job for the same session. CCCC MUST verify ownership, stopped state, absence of a worktree and no remaining work before removing the job record. It MUST NOT take over an unverifiable live job. If a live job was started with a different launch `PATH`, CCCC MUST pause startup without adopting or stopping that job. Legacy Claude Hook and print-mode receipts MUST NOT be resumed.
- For a managed Claude Actor, the `-m` or `-m=<value>` refusal is `invalid_args`
  with `details.reason="claude_model_flag"`. An automatic wake that encounters
  this refusal MUST leave the messages pending at the first refusal, with
  `retryable=true` and `reason_code="claude_model_flag"`. The same restore and
  catch-up rules as for `kilo_terminal_options` apply. Other `invalid_args`
  errors do not qualify for this treatment.
- Grok Build 2.0.15 supports two member modes. In `default` mode CCCC launches
  one primary native PTY with `runner=pty` and `runtime_state_source=terminal`.
  Group delivery uses the existing terminal input path with the startup input
  gate. A successful terminal write reports `terminal_written`. In `acp` mode
  CCCC starts one private Grok leader plus its ACP owner, with
  `runner=headless` and `runtime_state_source=managed_session`. A Group
  delivery MAY report `channel_accepted` once ACP confirms admission.
  Progress and completion follow the provider's structured events.
  A busy ACP session defers delivery through the existing queue.
  Chet and Voice Secretary always use the ACP path with either saved Grok
  Profile mode. Chet's text, Group and realtime voice inputs use structured
  admission. These ACP owners have no attached native terminal.
  Saving a member mode does not change the running owner. A restart MUST retire
  that owner before launching the new mode. The Actor list MUST describe the
  running owner, including an older Grok ACP owner retained across a daemon
  upgrade. With no running owner, a saved `default` mode selects native TUI.
  ACP stop/start MUST validate and load the same version-2 Grok receipt when its
  runtime, workspace and effective provider home match and the settings
  are compatible under the automatic resume rules below. A direct native launch MAY open that matching saved session by exact
  ID once the former owner has stopped. Native startup MUST preserve the
  existing receipt and MUST NOT write a new receipt from a terminal prompt or
  startup screen. A native launch with its own session options owns those
  options; explicit New session fails rather than bypassing them. Legacy
  raw-terminal Grok receipts MUST NOT be resumed by CCCC.
  With resume enabled, a direct Grok TUI member launch using supported chat
  options and no existing record may reserve a UUID with `--session-id`.
  A reservation MUST NOT be projected as a saved conversation. On the next
  matching member start in either mode, CCCC checks the first turn with
  `grok usage <id> 1` in the provider workspace.
  A recorded first turn for this exact ID or Grok's explicit report of no
  recorded usage for this exact session confirms that it can be resumed.
  Only an explicit missing session for the unconfirmed ID permits a fresh start.
  An inconclusive check MUST retain the reservation and fail the start.
  Reads MUST NOT run this check. New session clears the reservation under
  the same rollback rules as a saved receipt.
  Actor, Voice Analyst and Voice Secretary startup and CLI setup share a
  verified native `cccc` MCP registration. The managed ACP session uses that
  registration on creation and resume. The shared command resolves the CCCC
  executable dynamically and inherits Actor, Group, profile and voice identity
  from the launch environment. Configuration changes preserve unrelated MCP
  entries and Claude/Cursor imports. CCCC MUST reject malformed entries,
  incompatible project overrides and native policy denials, and serialize
  user-level changes across instances. Setup MUST verify the effective command,
  arguments, enabled state and CCCC identity after native configuration overrides.
  The native `cccc` entry uses environment references for the inherited MCP
  identity and, for a Voice Secretary task, the grant-file pointer; it never
  references the grant itself. CCCC only adds missing references under the user-level entry it
  manages, preserving other fields and configuration. A project entry can be
  used when it already provides the required references. The effective check
  distinguishes an unset Group, which preserves active Group lookup outside
  CCCC, from Chet's explicitly empty Group, which keeps its global scope.
  Empty optional voice-origin and Chet instance credentials do not enter IPC.
  New Grok sessions for managed Actors, the Voice Analyst, and Voice Secretary
  MUST use the equivalent ordinary Windows drive path for the provider working
  directory when one is available. Workspace identity remains canonical.
  Managed Actors and the Voice Analyst MUST resume with the spelling used at
  creation. A receipt without a provider spelling uses the canonical path
  passed by earlier builds. An invalid explicit spelling MUST fail without
  replacing the saved session. When the PTY cannot transmit the older Windows
  spelling, the native launch MUST report the conflict and retain the receipt
  for a subsequent ACP launch.
- CCCC accepts a saved Grok `--trust` TUI flag without forwarding it to the
  managed `agent` subcommand. Grok's structured provider events are the
  authority for input admission.
- The Grok ACP observer MUST associate live `_meta.promptId` activity with its local turn and consume matching durable `turn_completed` updates, including `_x.ai/session/update`, for both controlled and native turns. A `send_now` cancellation MUST settle the old turn before the next native input is associated; a delayed prompt RPC response or duplicate terminal MUST NOT settle the new turn or consume its sources. A turn ending before prompt-bearing activity MAY use the persisted session-scoped event sequence following its user record as its completion boundary, never wall-clock timing. Replay records MUST NOT admit controlled or native input. Uncorrelated `prompt_complete` notifications remain non-authoritative. OpenCode and Kilo use their ordered backend event stream as described below.
- Native-input ownership MUST follow the exact registered payload and live same-session evidence, independently of unmatched earlier registrations. A missing echo MUST NOT prevent a later confirmed input from owning its progress and completion. Identical payloads retain registration order. Unmatched inputs remain unconfirmed; matching a later input MUST NOT complete, discard or replay them. When matching fragmented echoes, completion of one input MUST clear other partial candidates so an unrelated later suffix cannot claim stale input. This applies to ACP native echoes and Claude transcript admission. Grok may wrap an in-progress native interjection in its fixed user-query envelope; only its explicitly marked interjection echo may have that complete envelope removed before exact payload matching. Claude Code may record a text pasted into its terminal between two `pasted_content` tags with one ID; when the exact payload does not match, one such complete envelope may be removed. It records an input it takes into the running turn as a `queued_command` attachment instead of a user message; that attachment confirms a registered input only while a turn is running and only if Claude queued it no earlier than the registration, and the input then shares that turn's result. Other provider text, replay and generation fences remain unchanged.
- A correlated Codex `turn/start` may defer events until its response establishes turn ownership. If that request's response owner times out or is cancelled before admission is resolved, the managed connection MUST report an explicit disconnect instead of indefinitely retaining that event barrier. The possibly accepted input MUST NOT be replayed or attributed by guesswork. An ordinary read timeout MUST NOT disconnect an otherwise healthy session or block its events.
- Grok ACP initialization MUST advertise `clientCapabilities._meta["x.ai/userMessageEcho"]=true`, and new/load session requests MUST bind `_meta.clientUserMessageEcho=true` because the leader shares initialization across clients. Current Grok persists user input even when its live echo is disabled; persistence alone does not admit the controlled prompt. Both new and resumed managed sessions need this opt-in so correlated progress can flow before the prompt completion RPC, without increasing or bypassing the bounded admission buffer.
- A daemon-launched `opencode` Actor MUST use official OpenCode V2 2.1.4 or newer and one CCCC-owned authenticated loopback `serve --stdio` backend. Its native `--server --session` TUI MUST share that exact session. Actor/Analyst/Secretary MCP identity MUST be injected into this backend's inline configuration, without changing user/global configuration. CCCC input MUST use the public durable HTTP prompt endpoint of that session, including while the TUI starts; the server MUST generate its ordered message ID. The observer MUST receive `server.connected` before admission and use one ordered `/api/event` stream to associate consumed inbox IDs, assistant steps, MCP results and terminal execution outcomes. Event-stream connection and readiness MUST have bounded startup waits. Prompt admission and an individual tool step MUST NOT imply successful completion. Queued native inputs MUST remain separate from preceding answers. Delivery-mode changes MUST be applied before associating consumed input: steering joins the current turn rather than completing it. Cancellation of a durably admitted CCCC inbox item that holds its own turn MUST settle that exact turn as cancelled and release controlled ownership, even if no model step began. For a private Chet input, withdrawal before consumption is recorded as not run by its inbox ID, without settling or cancelling any other turn. Completed text snapshots MUST survive terminal execution events without an empty placeholder replacing them. Duplicate/stale events MUST NOT finish a newer turn. Losing or failing to decode this volatile stream MUST invalidate the owner without replaying uncertain input. A failed, malformed or cancelled prompt-admission request MUST likewise invalidate its unresolved owner instead of leaving later work indefinitely busy or replaying uncertain input. Encoded SSE lines MUST be bounded to 16 MiB, including framing, across HTTP fragmentation/coalescing. Native model/agent selections remain authoritative for subsequent input; an explicit command model is the launch override. Stop/start MUST reload only a matching `opencode_http_v2` managed receipt. A retained V1 ACP receipt MUST NOT be silently converted to a new V2 session or deleted; migration or New session is explicit. V2's session-wide interrupt is not a fenced exact-turn operation and MUST NOT be substituted for one; native TUI interruption and generation-owned process Stop remain available. Permission replies MUST be request-scoped `once`, never a persistent provider approval.
- For managed OpenCode Actors and Chet, only a standalone `--auto` in the effective launch command enables automatic replies to `permission.asked`. The host consumes this switch and answers even without the native TUI. This includes requests subject to OpenCode's `ask` policy. OpenCode retains its own explicit denials. Only the bound session and descendants verified by following the server's `parentID` links to it qualify. An unrelated session, an unverified chain, or a lost owner MUST NOT receive an automatic reply. The lookup and reply share a bounded deadline. An uncertain decision MUST NOT be replayed. The global Voice Secretary and externally owned sessions do not use this policy.
- Kilo retains its CCCC-owned ACP controller, authenticated workdir `/event` stream and `kilo attach` topology. Its version numbering is independent of OpenCode. Text parts marked `metadata["kilocode.lifecycle"]="transient"` are temporary Kilo UI progress and MUST NOT contribute to streamed or completed Actor/Analyst answer text; later deltas for these parts MUST also be excluded. The `synthetic` flag alone MUST NOT exclude ordinary answer text. This backend event stream MUST order user admission, assistant output, and terminal session status for both controlled and native turns; a prompt RPC response or a duplicate ACP output update MUST NOT finish or contribute text to another turn. Persisted native input is not evidence that the current turn consumed it: correlation MUST follow the assistant message's parent user identity, retaining queued inputs across the preceding turn's idle status. A lost or malformed non-replayable stream invalidates the session. The lifecycle reader MUST bound each encoded LF-terminated line to 16 MiB, including CR/LF framing, rather than applying that budget to an entire HTTP chunk. Valid lines within this bound MUST preserve input correlation, output and subsequent status across transport fragmentation or coalescing. An oversized line MUST invalidate the session through the same non-replayable-stream failure path; it MUST NOT be silently skipped or automatically replayed. This is a per-line bound, not a total process-memory guarantee. A model selection submitted by the native Kilo TUI MUST be mirrored into the same ACP session. Stop/start MUST validate its matching `kilo_acp_attach` managed receipt.
- Completion of a temporary Actor restore worker or retirement of an IPC request worker MUST NOT terminate an otherwise healthy managed provider session. Providers that bind their lifetime to the spawning OS thread MUST be launched by daemon-lifetime workers. Explicit stop, failed-start rollback, and daemon shutdown retain ownership of process cleanup.
- If managed Claude startup reports an untrusted workspace, the Actor terminal MAY present the configured Claude command for the operator to approve trust. CCCC MUST NOT write the trust decision. Configuration observation MUST begin before opening that prompt; approval recorded before the watcher starts MUST remain observable. Task delivery stays pending until the managed session is attached. Recovery MUST acquire the runtime-start permit before the Actor start guard and revalidate cancellation and the same live terminal before attachment. Actor and Group stop MUST cancel pending recovery, including prompts without a managed session, and clean up a cancelled launch instead of attaching it.
- Claude confirmation recovery MAY continue waiting for a verified workspace-trust refusal or a verified bypass-permissions disclaimer refusal. Other launch errors MUST end that watcher and retire its own temporary confirmation terminal. Changes to watched provider confirmation files MAY trigger a managed retry; the change itself MUST NOT be treated as approval, and unrelated configuration changes MUST NOT establish readiness. The temporary terminal is not a managed task-delivery surface.
- The successful `actor_update`, `actor_start`, `actor_stop`, `actor_restart` and `actor_new_session` results include the same `runtime_confirmation_required` observation both at the top level and in `actor`. A failed rollback MUST NOT claim the former managed owner was restored merely because a confirmation terminal remains open; its existing `rollback_failed` result reports an incomplete restoration. A confirmation ending without a managed session MAY append `headless.session.exited` with reason `interactive_confirmation_ended`; the reason is not proof of consent or denial.
- During the current daemon process, closing or declining a managed Claude confirmation pauses automatic restarts for that Actor. A queued delivery that has not entered the provider MUST remain retryable, and the pause MUST NOT prevent other enabled Actors from starting with the Group. An explicit authorized Actor or Group start/restart MAY retry it. This pause is in-memory: normal daemon restart restoration MAY attempt that Actor again, without treating restart as approval.
- A failed Claude resume MUST retain the original provider session ID, record a bounded safe diagnostic and failure count, and fence that outcome to the exact resume attempt. Provider stderr and credential values MUST NOT be persisted in this record. Known temporary startup/control failures MAY remain retryable. Copied session IDs, unavailable durable history after the bounded discovery wait, invalid identity/protocol/credential evidence, a job binding whose settings, CCCC tools or model cannot be verified, and other unverifiable resume failures MUST pause automatic startup with `runtime_session_status="resume_failed"`, `runtime_session_resume_eligible=false` and `runtime_session_last_resume_error`. Paused startup returns `claude_resume_failed`; it MUST NOT silently start a fresh session. Undelivered messages remain pending and their handoff claims become retryable `runtime.delivery=failed`, leaving the automatic worker retry lane. An authorized explicit `actor_start` or `actor_restart` MAY retry the same saved conversation and redispatch those messages. The provider history remains intact. Changed launch settings follow the automatic resume rules below. Successful resume clears the failure diagnostic and count. Process absence alone is not a resume failure.
- Codex, Grok, OpenCode, Kilo, Pi and managed ACP Actor startup with a validated saved conversation MUST NOT replace that conversation after a resume failure. CCCC MUST retain the provider identity, safe diagnostic and attempt-fenced failure count, project `runtime_session_status="resume_failed"` / `runtime_session_resume_eligible=false`, and leave undelivered messages pending outside the automatic startup retry lane. Paused startup returns `runtime_resume_failed`. Explicit `actor_start` / `actor_restart` MAY retry the same identity. A changed setting follows the automatic resume rules below. Successful resume clears the diagnostic. An unresolved process-cleanup error MUST preserve its ownership and remain distinct from an ordinary paused resume.
- When managed Actor startup begins a new conversation while the receipt of an earlier saved conversation is still present, CCCC MUST keep that fact on the new receipt and project it in the Actor listing as `runtime_session_replaced_at` (when CCCC recorded that replacement, not when the provider created either conversation) and `runtime_session_replaced_reasons` (array of strings); both are `null` otherwise. Each reason names a compared receipt field that differs: `runtime`, `transport`, `record_version`, `workspace`, `command`, `model`, `launch_path`, `cccc_cli` or `launch_identity`. `launch_identity` covers the resolved launch settings and launch environment, which for some runtimes includes values inherited from the daemon process. Where a runtime's receipt compares that environment as a whole, CCCC MAY name a changed launch `PATH` as `launch_path` and a changed `CCCC_CLI` value as `cccc_cli`, and then reports `launch_identity` only when something else in the launch changed as well. It can do so only from a split of the compared launch fingerprint that both receipts recorded: when either receipt's split is missing, incomplete or of a format CCCC does not recognize, or when no part of it accounts for the difference, CCCC MUST report `launch_identity` instead, so `launch_identity` alone MAY still stand for either. The list is open, so consumers MUST ignore values they do not know, and it MAY be empty. A different runtime or transport is reported alone, because the remaining fields do not compare across them. The projection stays until New session or the next replacement; a successor of a session that never received a prompt keeps it unchanged. First start, New session, disabled resume, and a saved session whose receipt records that it never received a prompt MUST NOT produce it. Once the launch that recorded it is attached, CCCC SHOULD append one `system.notify` to the Group ledger with `kind: "info"`, `to: ["user"]`, `im_visibility: "public"` and `context: {kind: "runtime_session_replaced", member, replaced_at, reasons}`. That notice is best effort and is not repeated by later starts. It is addressed only to the user and MUST NOT be routed to Actor inboxes. It states that a saved conversation was not resumed, not that the conversation held work. The earlier provider session ID stays in the receipt and MUST NOT appear in the listing. This record does not change which conversation a start selects.
- Managed runtime startup MAY synchronously enumerate the injected actor-scoped CCCC MCP tools before its provider session becomes ready. That catalog discovery MUST use `capability_state` with `view="mcp_catalog"` so it cannot wait on the same Group lifecycle lock held by `actor_start`; ordinary capability reads remain serialized normally.
- OpenCode Actor delivery submits each delivery batch to its bound HTTP session without a delivery override. OpenCode chooses the mode; its acknowledgement identifies the accepted inbox item. Its native TUI is a view of that owned backend. For Codex, Claude, and Kilo Actors, CCCC MUST hand an incoming Actor delivery to the writable native TUI as soon as that terminal is ready. CCCC MUST NOT inspect provider busy state to choose `steer` versus `queue`, and MUST NOT hold the delivery until the current turn settles. The receiving Runtime owns that policy according to its own configuration. For these terminal-written runtimes, `runtime.delivery=accepted` means the canonical input and submit sequence were written successfully to the Runtime terminal; it does not claim that the provider completed or semantically accepted the work. For the first delivery through each Kilo viewer, including after reattachment, CCCC checks for an empty, focused native chat input before writing. The displayed editor can belong to a different session if the user navigated away. The bound session must then report a native user message whose stored text equals the submitted text apart from outer whitespace and line-ending normalization. This receipt confirms delivery even if a later submit key failed. If bytes may have reached the viewer, CCCC waits up to five seconds after the write returns for this receipt. An unconfirmed result is ambiguous and requires an explicit retry. Structured protocols remain authoritative for session identity, lifecycle, progress, completion, cancellation, and Voice Analyst delegation.
- OpenCode-backed Chet MUST send all its inputs to the bound HTTP session and MUST NOT fall back to typing into the visible TUI, whose selected chat may have changed. Private Chet text is submitted without a delivery override, as an Actor delivery is. The host retains private text when queued work, exclusive admission or execution, or inbox capacity prevents direct submission. Group inputs and Actor-result notifications use the host FIFO with explicit queue delivery, each with its own correlation and turn. A Group input is not handed over while private Chet text admitted by this owner, or found in the inbox of a resumed session, is unconsumed. Its deadline is 600 seconds after its source `chat.message` time, and whether such text held it back is decided once, at that deadline: if so, it is never submitted, and the current holder of the wait (Web before admission, the Chet session owner once queued) settles it through `chet_group_wait_expired`; otherwise it keeps its place, and text admitted later MUST NOT expire it. Waiting behind a running turn does not count as being held back. Once a Group input is in the host queue, later user input queues after it, unless a Group input is admitted or running, in which case user input goes before the next waiting Group input. Queue acceptance is not provider completion. An admission that loses the OpenCode connection invalidates the owner, and Chet inputs already waiting for that owner are not started; uncertain input is never replayed. This policy does not remove the native terminal or change Realtime Voice delegation admission or other runtimes.
- In assistant mode, Realtime Voice signals the intent to hand off a request. The receiving Runtime owns its scheduling. An assistant call with a selected target first verifies the completed user turn and its destination as described below. An assistant call without a selected target takes its input from the provider delegation when it arrives. For a Runtime with a native terminal or verified steering surface, once the input is eligible, CCCC MUST immediately hand the exact correlated input to the managed Runtime and MUST NOT hide it in a server-side wait-for-idle queue. An active Runtime with a verified exact-turn steer operation MAY receive the input through that operation; otherwise CCCC MUST write the exact payload and submit sequence to the same verified native terminal session, after which the Runtime owns the steer-versus-queue decision. CCCC MUST register correlation before the write, project whichever authoritative turn consumes it, and report success only after the Runtime control operation or complete terminal submit sequence was accepted. A missing, closed, or rejecting Runtime input path MUST return an explicit delivery error; busy state alone MUST NOT drop, delay, merge, or reject the delegation.
- For an assistant call without a selected target, voice instructions MUST ask for a concise, self-contained handoff preserving confirmed targets, outcomes, explicit limits, uncertainty and latest corrections. A missing essential reference calls for a focused clarification; a clear request needs no cosmetic rewrite. The browser's explicit `provider_event` frame MAY attach `context: {messages: [{role: "user" | "assistant", text: string, incomplete?: boolean}], truncated?: boolean}`. This is an immutable excerpt from the same audio call, bounded to 12 nonempty messages and 8,192 total UTF-8 text bytes, independent of the provider request's existing limit. Unknown fields/roles and oversized or malformed context MUST be rejected before Analyst admission, with a negative Grok tool receipt when applicable; private text MUST NOT enter diagnostics. The browser retains bounded recent snapshots so late ASR changes do not alter a pending delegation's repeated frame. Context is quoted evidence for understanding that request, never extra tasks, a tool grant, a selected Group, or user authorization from assistant/Actor speech. CCCC MUST preserve the provider request and its identity, apply existing call-generation fencing, admission, steering, queuing and cancellation, and retain server-owned host application context. Transcript updates alone MUST NOT start work. Mark clipped history and drafts; the Analyst MUST preserve relevant user constraints and ask when missing essential intent changes the work. Neither a new model call nor a second task system is implied. Persona ignores the entire frame before parsing context.
- The Web Voice start contract MAY carry optional immutable `application_context` with a validated 1–128-byte ASCII identifier and nonempty UTF-8 instructions up to 24 KiB (24,576 bytes) in both assistant and persona modes. This is a local input size limit, not a provider token budget. CCCC MUST reject oversized instructions without truncating them and MUST preserve accepted text exactly; provider limits still apply. In assistant mode, CCCC MUST include it in Realtime startup instructions and each Voice delegation delivered to the Analyst, without changing the provider delegation ID or at-most-once admission. Start idempotence MUST include the entire validated context, including mode; changed context MUST NOT reuse an active call. Context MUST NOT be interpreted as authentication, a selected Group, or a tool grant, and MUST NOT implicitly reset the persistent Analyst. Embedded assistant expression (language, length, tone, and user-facing attribution labels) MUST follow the host instructions without appending global expression preferences. Assistant calls, including embedded calls, retain provider automatic acknowledgement filler and client delegation. A brief receipt acknowledges hearing the request without waiting for Analyst completion; it MUST NOT claim execution succeeded. Host expression policy governs wording and avoids repeated receipt narration. Omission preserves global Voice behavior. Arbitrary context text MUST NOT appear in startup diagnostics.
- Antigravity ACP Voice Analyst shares the Actor adapter, has no terminal, and MAY hold up to 32 inputs in an explicit FIFO because official ACP does not accept concurrent session/prompt calls. Its empty persisted command MUST resolve to the Actor default `agy --dangerously-skip-permissions`, which starts `agy acp` with that flag and automatically selects only a one-time allow option for any remaining permission request. After both new and resumed sessions CCCC sets the session mode to `default`, because agy rejects an ACP `yolo` mode. The Analyst and Secretary use agy's default sign-in and conversation store with the same session worker mode. CCCC MUST use the Analyst's launch environment without adding `GEMINI_HOME`. A saved identity that no longer matches after removal of the earlier injected value starts a new session with `analyst_configuration_started_new_session`. Explicit custom commands and linked Profile commands MUST retain their configured permission policy. Web MUST display the same default without materializing it into saved settings. Admission MUST distinguish host queue acceptance (`Queued`, event `analyst_queued`) from provider turn acceptance (`Started`). Each input keeps its correlation and completion association; no merge, eviction, auto-replay after an uncertain outcome, or terminal fallback is permitted. Cancellation MUST remain available before the first provider admission receipt, correlate with that exact pending input in the protocol command loop, and cancel both current and queued inputs. Confirmed cancellation retains the warm session; failure to settle uses the existing bounded invalidation/stop path. A terminal outcome without a provider receipt MUST use a distinct host-generated turn_id per input, shared by both Web consumers for idempotent notification persistence. Stop/reset retires the queue. Actor stop/restart and daemon shutdown MUST also interrupt pending ACP admission waits without automatically replaying the unconfirmed batch. Settings replacement and rollback MUST resume only a genuinely resumable session; execution surface alone does not imply materialization. Disconnect or admission failure MUST expose an unconfirmed/failed outcome. Read-only status reports `structured`, `queued_inputs`, `permissions`, bounded `progress` and `last_error`; it MUST NOT start work. Terminal failure MUST retain a bounded diagnostic message (at most 4096 UTF-8 bytes, no raw RPC envelope), including pre-admission rejection, in the warm Analyst snapshot outside a call. The structured console MUST label partial output as incomplete. The next task or successful/cancelled terminal outcome clears this error. The generation-bound interactive control endpoint accepts manual input, a one-time permission answer. Auggie, Copilot, Devin, Kimi Code, Kiro and Droid ACP and Pi RPC use this same host FIFO, cancellation and unconfirmed-delivery boundary without a native terminal. Hermes uses the same host queue for Chet with a writable native terminal and the Gateway admission rules above. Existing native Runtime admission remains unchanged. The structured Web console MUST publish same-generation authoritative read/control snapshots to its call controller. Cancellation availability MUST cover executing, queued and pending-admission manual inputs, including the interval after a previous turn completes but before the next provider receipt. A terminal event for the previous turn MUST NOT hide cancellation for remaining work.
- Pure ACP Analyst manual investigations use the existing generation-bound control endpoint with `action="input"`, a stable `input_id`, complete `text` and optional nullable `call_generation`. Omitted/null call identity is standalone; CCCC MUST NOT infer it from an active microphone session. An explicit identity MUST match the attached assistant call and that exact Analyst generation, otherwise admission fails without changing the draft or starting work. Retries preserve both input ID and original call scope; reusing an ID with changed content/scope MUST fail. Admission remains the existing FIFO and at-most-once lifecycle, distinct from provider acceptance. The Web snapshot includes `manual_tasks` (`id`, `text`, nullable `call_generation`, `status`, `result`, `error`) and nullable `manual_task_id` identifying its current/last manual output; these are read-only, generation-local console projections, not a persistent chat or another scheduler. Keep all unsettled tasks and final results awaiting the original call's output; retain at most eight settled disposable rows, with a 64-record total bound that rejects new input rather than discarding unsettled or awaiting-output work. Eviction MUST NOT erase lifecycle deduplication or permit replay. An explicit call-bound investigation receives the call's immutable host context. Only its settled outcome returns through `session.context.append`, with a bounded task label, authoritative final and non-execution instructions; it MUST NOT invent a provider delegation identity. Failed/cancelled work MUST NOT return partial output as a successful answer. Completed rows and failures remain visible outside a call. Call retirement prevents queued/late outcomes from entering a replacement call, while the warm Analyst may finish independent work. Independent native-TUI tasks remain Terminal-originated and are not newly opted into automatic voice projection. Persona calls neither admit call-bound investigations nor consume their results. Context submission does not prove speech; no automatic retry of uncertain task execution or context delivery is added.
- The browser MUST publish the same-generation call attachment state from the Voice control socket `ready` message before completing startup. The HTTP start response describes a not-yet-attached call; retaining that snapshot after socket attachment MUST NOT misclassify manual investigations as standalone. Socket readiness does not itself prove provider context acceptance or speech.
- The Web control socket MAY close the attached call with code 1000 and reason
  `call_stopped` after a host-side stop or `server_shutdown` on orderly Web
  shutdown. The matching browser ends its local call and releases its media
  on those reasons. Other disconnects retain the existing failure handling.
- Embedded Voice `application_context.mode` MUST be `assistant` (default) or `persona`, inside the same strict, bounded context object. Omitted and explicit `assistant` modes are equivalent; unknown modes/fields MUST be rejected. Mode is immutable and participates in start-request identity. Persona MUST use only host instructions as the CCCC-supplied Realtime instructions, without assistant role/routing or user expression preferences. Persona MUST NOT resolve, launch, reuse, reset or subscribe to a Voice Analyst, execute provider delegations, consume or reserve notification sources/results, prepare notification output, or apply output receipts. Delegation input MUST be ignored before content parsing; diagnostics MUST NOT contain its payload. Existing Analyst work and notification state remain independent and available for later assistant calls. Call authorization/revocation, generation fencing, microphone lease, heartbeat and cleanup remain enforced. The call-start cue MUST defer opening behavior to host instructions. Persona requests omit quicksilver client-delegation configuration; upstream suppression is experimental and MUST NOT be claimed solely from omission or a successful SDP response. A provider rejection MUST NOT silently fall back to assistant mode. `readiness.supported_modes` advertises supported call modes; persona requires Realtime credentials, not Analyst availability. Call payloads include `mode` and nullable `analyst_generation`; the persona start payload has `analyst: null`, while the active endpoint MAY still report the independently managed global Analyst. These fields confer no additional caller permissions.
- Interactive administrators MAY list Voice targets with
  `GET /api/v1/codex_voice/targets`. The read uses daemon operation
  `voice_relay_targets` and returns
  `{groups:[{group_id,group_title,members:[{actor_id,name,runtime}]}]}`.
  The roster includes active, running Groups with eligible local members.
  It uses the same local launch predicate as voice relay delivery to members. The
  delivery path confirms pickup separately from recording a message. Chet
  is the separate global target. This snapshot confers no authority to
  start a call or send. Reading it MUST NOT launch a process, open a voice
  session or change settings.
- The formal realtime entry starts one Codex call by sending `target` to
  `POST /api/v1/codex_voice/calls`. The request identifies `{kind:"chet"}` or
  `{kind:"member",group_id,actor_id}`. Selected targets require a current
  interactive administrator. The request MUST NOT combine a target with
  `application_context`. The former `relay_group_id` Web start and relay
  call mode are retired. Chet and member calls both use `mode:"assistant"`.
  Formal calls request `gpt-live-1.1-codex` with the formal handoff instructions.
  The shared provider path for assistant calls without a target and Persona
  retains its own `gpt-live-1-codex` request.
  The start, active and `ready` projections include the host-confirmed
  `target` (identity plus `name`, optional `group_title` and `runtime`) and
  `target_revision`, initially 1. Persona omits these fields. A legacy
  assistant start without a target uses its fixed Chet projection. Formal
  calls acquire one protected recording lease and lazily attach the Analyst
  on the first admitted Chet task. Attachment or detachment is reported
  with `call_updated` and the complete call snapshot. Analyst unavailability
  MUST NOT end the formal call. A start replay keeps the original principal,
  initial selection and media offer. The call WebSocket belongs to that same
  principal. Browsing to another Group does not change or end the call.
- The Web picker sends `{type:"switch_target",target,request_id}` on the holding
  socket. Only the picker can request a switch. On acceptance the host
  publishes `target_switching` with verified display data. It waits at most
  eight seconds for an observed quiet boundary and acknowledged prior
  context. Each dispatch is one bounded `session.context.append` in a
  `provider_command` tagged with the request ID. The browser forwards
  `provider_turn` with `turn.created` or `turn.done` and the observed turn ID,
  role and audio range. A `turn.done` with its own provider ID and `role:"user"`
  may also carry its own final text as `turn.transcript`, at most 32 KiB in
  UTF-8. The browser omits an oversized transcript and sets
  `turn.transcript_oversize:true` instead. It preserves the ordered provider
  frames on the holding control socket, including `provider_event` and the actual
  appended range in `provider_receipt.context_ack`. Counters alone do not
  prove provider acceptance. The browser holds same-kind context while a
  dispatched switch awaits host confirmation. A `switch_not_sent` for the
  dispatched request proves it was not forwarded when received within the
  confirmation deadline. With a positive `pending` count in that receipt,
  the host waits again for quiet and acknowledged context under the same
  request ID and original eight-second dispatch deadline. A receipt with
  no pending context or expiry while waiting yields `target_rejected` with
  `target_switch_busy` and leaves the current target. If dispatch cannot be
  ruled out and the confirmation cannot be placed within five seconds, the
  call ends with `target_switch_unconfirmed`. A confirmed switch advances
  the lease revision and emits `target_changed {call,request_id}` before
  releasing held context. A same-target acknowledgement can settle its
  own click without advancing the revision.
- A client delegation signals that one user turn needs a handoff. The host
  matches its `user_bidi_turn_id` to the same completed user turn with an
  observed audio range wholly within one confirmed target interval. It waits
  at most five seconds for the evidence, then rejects an unresolved origin.
  Each provider delegation ID may be processed once per call. Only a
  proposal taken for processing reserves its user turn ID. The confirmed
  selection supplies the sole recipient.
  The host submits the completed turn's final text, subject to the input
  size and character limits. Missing, oversized, invalid or conflicting text
  observed before the host prepares the submission yields `turn_text_unavailable`.
  Once both the delegation and the completed turn are verified, the host
  MUST NOT delay or reject the handoff because another turn might follow or
  was observed nearby. Each separately delegated turn is eligible once.
  The host MUST NOT join neighboring turns into a request or send a correction
  or withdrawal as a new request without its own delegation. Later speech
  cannot retract a request already sent.
  Only a delegation can start a handoff. Delegation content and earlier
  transcripts do not substitute for final text. A turn crossing a switch is
  refused, and the switch notice and refusal share the crossed
  `target_revision`. A proposal tied to a prior revision cannot be admitted
  after a switch. Only a complete turn confirmed for Chet can enter the
  formal Chet transcript. A user history update must also match the
  completed provider turn's own final text.
- The browser MAY attach the same bounded `context` excerpt as an assistant
  call without a target when the confirmed target is Chet. The host validates
  and may include the immutable excerpt as quoted background for Chet. The
  excerpt is eligible only while the call has selected Chet exclusively and
  the host has supplied no Group message content to the provider channel.
  The host checks this again at Chet admission. It does not use the excerpt
  for a member handoff or for source or recipient verification. A Chet handoff
  contains the source note, the validated transcript and any eligible excerpt.
- The daemon admits a member append under the current administrator's
  protected call lease and Group permit. The immutable prepared admission
  includes the call and target revisions, Group lifetime and scope, and
  member creation identity. It verifies a running local recipient before
  append, applies ordinary Runtime delivery, and never starts a stopped
  Group or member. It marks the message `origin:"voice_relay"` and
  `by:"user"`. The ledger stores the transcript as `text`. The actor delivery
  envelope adds the source note before the transcript. The lease orders switch,
  append and stop. An old target's
  unrecorded proposal cannot migrate to the new target. Confirmed appends
  and recovered receipts retain their original Group. A retry of an
  uncertain write may only look up its exact original proposal and payload;
  absence of a reliable lookup leaves the result unconfirmed.
- The control socket publishes `relay_outcome` with concrete recipient
  states `recorded`, `accepted`, `rejected` or `unconfirmed`, where
  acceptance describes Chet task admission and recording describes a
  durable member message. `asked` retains the checked transcript. A member receipt includes the original
  `group_id`, `group_title` and recorded `event_id` when present.
  `reply_received` includes the reply identity, source, topic and original
  message link when there is a Group event. The topic draws from the transcript.
  A terminal fact for work handed to Chet in this call uses the same event
  with `chet_status: "failed" | "cancelled" | "not_started" | "completed_empty"`
  where applicable. A Runtime's confirmed `interrupted` completion is reported
  as `cancelled`. `not_started` requires a confirmed `NotStarted` history
  fact. `completed_empty` requires a completed turn with no readable result.
  An unknown outcome MUST NOT be projected as a terminal fact. The projection
  does not expose reply text or Runtime diagnostics.
  An ACP completion response with no stop reason, or an explicit
  `unknown_execution` outcome, remains unconfirmed. The host retains any
  confirmed admission receipt without appending a terminal result, announcing
  failure or retrying that input. An explicit failure of an admitted prompt
  remains a failure.
  The host follows the recorded request and reply sources even when the
  selected Group has changed.
- If starting Chet fails before a formal request is admitted, the rejection
  carries the recognized Chet startup category. The same failure updates
  Chet's own startup status under the current Runtime identity. The relay
  outcome contains only the safe code for the cause.
- The existing Web Voice endpoints under `/api/v1/codex_voice` support an optional `provider: "codex" | "grok"`, defaulting to `codex`. The selected provider is immutable and MUST participate in Start idempotence alongside voice, client session ID, offer and application context. A call payload includes `provider`; switching foreground providers MUST NOT implicitly replace the independent global Voice Analyst. Codex requires `offer_sdp` and returns `answer_sdp`; Grok rejects a nonempty offer and returns an empty answer plus a transient `provider_connection` (`transport="websocket_pcm"`, URL, short-lived client secret, expiry and session configuration). Connection secrets MUST NOT appear in active status, persistence, diagnostics or the ledger. An identical accepted Start MAY return the same connection; expiry MUST require an explicit new call, never a hidden credential refresh or second provider session.
- `GET /calls/active` MAY include `providers` with each provider's server-owned
  `voices`, `default_voice`, `credentials_available`, `native_runtime_available`
  and optional `unavailable_reason`. The reason is a stable error code and
  takes precedence over the two prerequisite flags. These reads MUST NOT
  start a CLI, refresh credentials, mint a connection or consume provider work.
  Availability describes local prerequisites, without testing provider health.
- The current Grok Build 2.0 integration leaves Grok Voice unavailable. The Web
  catalog reports `unavailable_reason: "grok_voice_build_login_unsupported"`
  and `credentials_available: false` for Grok Voice, independently of whether
  the Grok Build executable is present. The Web Start endpoint MUST reject a
  valid Grok Voice start with HTTP 503 and that code before opening the Analyst,
  resolving a selected member, acquiring a call lease or requesting a provider
  credential. This applies to assistant and Persona calls, including formal
  calls with a selected target. Grok Build Actor and Analyst Runtime selection
  are independent of the voice provider.
- Grok's `response.function_call_arguments.done` is a distinct provider input protocol. Only `cccc_investigate` with the sole nonempty bounded `request` field is admitted; the function cannot select Group, scope or caller authority. CCCC MUST scope its internal delegation identity to the call generation while returning the exact raw `call_id` to Grok. The raw provider call ID has a 256-byte budget, independent of its host-owned call-generation namespace. The browser receives `cccc.delegation.receipt` only after host queue/admission or confirmed Runtime delivery (or an explicit rejection), then submits a matching `function_call_output`. A receipt acknowledges acceptance, never completion; its response demand MUST NOT depend on an unrelated context acknowledgement. Grok progress remains in the Analyst UI. Each successful final projection MUST produce one complete, call-fenced host report with its original tool-call IDs and `completed:true`, not partial text or a completion-only header. The host-only `_cccc_report_id` keeps different Analyst turns separate in the browser; it MUST NOT be sent as a provider protocol field. Manual console outcomes bound to a Grok call MUST carry their existing manual task ID through this same report path; they MUST NOT become generic context continuations. The Codex projection retains its native context envelope. Codex's client-delegation configuration and automatic acknowledgement filler above apply to Codex only; Grok uses this native function protocol, without simulated Codex receipts. Persona has no tools or Analyst on either provider.
- Grok browser audio uses mono PCM16LE at 24 kHz, resampling the actual input-device rate. Audio streams directly between browser and provider, not through the CCCC ledger or daemon. Transcripts update the browser display; only an explicit delegation may carry the bounded recent excerpt above into the retained Analyst conversation. Existing shared microphone/speaker preferences, microphone lease, mute, authorization and call cleanup apply. Server VAD owns upstream interruption; the browser MUST immediately clear interrupted playback and reject late audio for that response. After `input_audio_buffer.speech_stopped`, the browser MUST retain the pending automatic response until `response.created`, rather than start a competing report or receipt response. Report delivery MUST recheck this gate after asynchronous source-policy preparation. If the automatic response does not start within 15 seconds, the call MUST fail explicitly and retain positively unsent source results; it MUST NOT wait forever, blindly replay work, or assume the provider is idle. A response that has already started is not subject to this start deadline. A generated `response.done` MUST NOT count as completed speech before local playback drains; cancelled output MUST NOT count. Host context commands are translated to actual Grok conversation items and acknowledged by their item IDs, not invented Codex append acknowledgements. Context delivery remains independent of speech completion. Each completed report MUST retain a distinct bounded speech demand in arrival order. The browser MUST wait for the current response and local playback to settle before submitting the next report, then request a response scoped to that complete report using per-response instructions that retain the session rules. Source-bearing reports still require current policy preflight just before submission. A conversational automatic response MUST NOT consume a queued report demand. Generic context and tool-receipt continuations may coalesce, but MUST keep their own acknowledgement prerequisites. A delayed `response.created` MUST NOT erase newer demand. An older missing acknowledgement MUST remain unconfirmed and eligible for the existing warning, but MUST NOT block independently ready speech; its later acknowledgement MUST NOT replay context or request duplicate speech. A user interruption does not replay the interrupted report or task and MUST NOT discard later queued reports. Stop retires the call-local queue; no new durable task system or uncertain-send retry is implied. Source-bearing output retains the existing policy preflight and positively-unsent reporting rules; uncertain sends MUST NOT be replayed. Correctable cumulative ASR replaces its draft instead of duplicating text. Foreground provider and each provider's speaking voice are browser preferences; input/output devices remain one shared browser preference set.
- Codex Voice startup failures MUST distinguish configuration, Analyst startup, recording ownership and Realtime connection failures. The Web start response MUST retain a safe error category and diagnostic details (`stage`, total attempt `elapsed_ms`, and `http_status`/`os_error` when available). Packaged startup MUST emit these safe fields to stderr even without a tracing subscriber. Credentials, private paths, SDP, provider response bodies and arbitrary error chains MUST NOT appear in these diagnostics. Diagnostic classification MUST NOT add automatic provider retries, extend timeouts or discard a successfully started Analyst after Realtime failure.
- A Voice start blocked by an active dictation lease reports
  `codex_voice_dictation_busy` at the recording stage. The response contains the
  existing safe diagnostic fields.
- `calls/active` readiness reports `analyst_runtime_available` by a read-only check of the resolved Runtime Profile's program on its effective PATH; an explicit path must name an existing file. Antigravity ACP follows the same rule for `agy`. This check MUST NOT start the program, install anything, authenticate or infer sign-in state; availability does not prove valid provider credentials. Implementation note: the Antigravity launch resolves `agy` on the same PATH first, but a bare `agy` found only in the directory of the CCCC executable, which a launch puts first on PATH, still starts although readiness reports it missing. When agy refuses a session for a missing sign-in, Web gives `cccc setup --runtime antigravity --runtime-mode acp --login`, which runs `agy acp --login` in that terminal using agy's default sign-in store.
- The read-only Web catalog `GET /api/v1/runtimes` MAY add
  `mode_availability: {default: boolean, acp: boolean}` for runtimes with two modes.
  Antigravity (`agy`), Auggie, Copilot, Devin, Grok Build, Kimi Code, Kiro, Hermes, OMP and
  Droid detect the same executable for both modes. Qoder
  detects `qoder` or `qodercli` in both modes. Vibe detects `vibe` for `default`
  and `vibe-acp` for `acp`. For Vibe, `available` and inclusion in the top-level
  `available` list mean either executable was detected. Use the per-mode values
  to decide whether the selected mode was detected. Detection MUST NOT install,
  authenticate, start sessions or write provider state. Web MUST distinguish
  loading, failed or unknown detection from a negative result and provide an
  explicit read-only recheck. Profile editing remains independent of host installation.
- Voice Analyst Runtime settings MUST NOT change while a Realtime Voice call is active. After the call stops, active or queued Analyst work MUST block an ordinary settings update rather than being discarded implicitly. An interactive administrator MAY explicitly confirm discarding that work as part of the same settings transaction; CCCC MUST then stop the old managed session before applying the replacement and MUST report whether unfinished work was discarded. If a settings change fails during launch, CCCC MUST restore the prior settings and attempt to restore the prior Runtime unless its linked Profile has changed or cannot be verified. It MUST NOT claim that explicitly discarded work was recovered. An explicit Restart has no prior settings to restore and MUST NOT automatically retry the failed launch.
- Web Voice requests share one lifecycle gate with Web Access Apply. While Voice is stopping or a Web restart is being prepared, Voice start, Analyst settings and reset requests MUST fail with 409 `codex_voice_restarting` (`retryable: true`). While cleanup of earlier Voice resources is unconfirmed (the call, the Analyst, or process groups recorded by an earlier Web host), they MUST fail with 503 `codex_voice_recovery_pending`: `retryable: true` when starting Voice again retries that cleanup, and `retryable: false` when a reset or replacement had begun and its outcome is unconfirmed, so the client checks Voice status first. Apply MUST stop the active Voice call and detach its Chet viewer before it requests a Web restart. If that cleanup is unconfirmed, Apply returns the same error, the current Web keeps serving and the saved binding does not take effect.
- Claude transcript entries MUST use the provider `promptId` as the durable provider-turn identity and MUST NOT infer identity from the Agent View summary headline. A human prompt observed before control acceptance is an external turn. Because the authenticated `reply` response does not expose that `promptId`, CCCC MAY return a stable local turn receipt as soon as the control request is accepted, but Voice ownership, progress, and results become authoritative only when the next transcript user record exactly matches the one pending controlled prompt and supplies its provider identifier. A competing prompt plus successful control acceptance is ambiguous and MUST invalidate the managed session rather than replaying the delivery. A controlled request that never starts, or settles without exposing the matching transcript, MUST fail within bounded post-acceptance or post-settlement intervals; active provider work MUST NOT expire solely because its turn is long. `turn_duration`, the provider interruption marker, and an explicit failure record are terminal authority. The state file and selected transcript file identity MUST be revalidated while following the session. An active transcript MAY relocate inside the configured Claude project store only after the old path disappears, a unique same-session file is found, and its entire consumed byte prefix matches the observer’s retained SHA-256 digest. The reader MUST preserve its byte offset and partial record without replaying history. A missing or incomplete relocation destination MUST settle within a bounded 10-second grace period; sustained loss, consumed-history mismatch, ambiguous candidates, same-path replacement, truncation of the active file, or malformed tail records MUST invalidate the session. Relocation alone MUST NOT stop or recreate the provider session.
- A managed-runtime native-terminal delivery MUST wait for the TUI's advertised input mode before writing any payload; a PTY handle alone does not prove input readiness. Readiness waiting MUST be bounded and cancellable and MUST NOT inject a probe prompt, fall through on timeout, or wait for provider work to finish. Actor deliveries remain unaccepted on readiness failure; Voice native-input deliveries report an explicit error without writing the payload.
- A Claude receipt MAY name an empty session that has never created a transcript. Before respawning it, CCCC MUST inspect the existing durable job metadata: only positive empty-input evidence with no transcript path, consumed transcript bytes, output, or token usage permits transcript-free recovery. An absent/null or numeric zero output-token counter does not indicate usage; nonzero or malformed counters MUST retain strict transcript validation. Unknown or materialized history MUST retain strict transcript validation, including a transcript written before Agent View publishes its path. This exception MUST preserve the exact provider session ID and MUST NOT replay old input or create a replacement conversation silently.
- Daemon shutdown MAY stop managed Actors concurrently, but each ordinary stop MUST still confirm provider termination and retain retryable ownership on failure. A launcher forced exit MAY send best-effort Claude control stop requests for Actor sessions registered in that same process, within a single bounded deadline and without acquiring their graceful-stop locks. This does not guarantee stop confirmation or cover a detached daemon's registry or the separate Voice Analyst. An unavailable or unverifiable Agent View control endpoint MUST NOT by itself authorize signaling processes found by PID or command-line matching.
- Observer failure MUST NOT be treated as proof of provider process exit. Actor and Analyst teardown MUST use confirmed provider stop, and a failed stop MUST retain retryable ownership rather than mark the job stopped. Normal managed-client shutdown MUST explicitly terminate event readers even when the session still retains the event sender; observers MUST distinguish expected closure from a failure and MUST NOT emit duplicate stop events.
- Unexpected managed Codex disconnects MUST retain structural first-cause diagnostics before teardown: transport category, numeric close/OS code when available, elapsed time, and observed owned-process state/exit status. Voice control-stream closure MUST distinguish browser closure, authorization loss, server shutdown and Analyst lifecycle failure, correlating call and Analyst generations. Packaged launches MUST expose these bounded records without requiring a tracing subscriber. Diagnostic records MUST NOT contain peer close text, protocol payloads, credentials, conversation text or arbitrary error chains. A generic control failure MUST NOT assert Analyst availability. These diagnostics MUST NOT change reconnect, replay or teardown policy.

- Managed protocol output received before a protocol-originated request is admitted MUST be buffered within fixed byte and event-count bounds. This rule applies to Voice Analyst and internal control requests; Actor message delivery uses the native-TUI rule above. Once the provider authoritatively accepts a protocol request, CCCC MUST publish buffered lifecycle updates in order. A bounded post-response drain MAY be enabled only as an explicit provider-specific normalization policy.
- Voice result projection MUST reconcile the authoritative final with the exact already-projected prefix. A different final MUST NOT be discarded merely because progress was streamed. Result accumulation is bounded to 32 KiB; overflow without a bounded authoritative final MUST settle as `result_too_large`, not as successful truncated output. The Voice port MUST report that limitation without terminating the warm Analyst or the audio call. Context sends, provider context receipts, and completed speech turns MUST remain distinct observations; receipt absence MUST NOT trigger blind replay, and receipt presence MUST NOT be treated as proof that every fact was spoken.
- Managed-runtime preview restoration and live activity MUST remain distinct for every supported Runtime. The Web `/api/v1/groups/{group_id}/headless/stream` (and `codex/stream` alias), with default `replay=true`, first emits one `headless.snapshot` SSE frame containing `{events:[...]}` from the bounded retained journal. Subsequent `headless` frames carry only increments after that same captured file boundary; `replay=false` omits the initial snapshot. The standalone snapshot GET remains a read-only inspection API. An unfinished journal line at attachment MUST be retained until complete, not skipped between snapshot and tail. Consumers MUST apply each stable journal event ID at most once before delta accumulation or lifecycle effects. If received IDs survive a disconnect or Group switch, consumers MUST preserve their pending projections as well; the Web consumer flushes buffered text and activities to their original Group before cleanup. Restored history MUST NOT trigger fresh progress bubbles, change message-read state, or start Runtime work. Dock bubbles show bounded recent live progress per Actor; full transcripts remain available in the inspector/TUI. Reconnecting, projecting the same completion, or evicting a UI cache MUST NOT revive stale progress as a new notification.
- Context delivery is separate from Runtime input admission and Provider speech scheduling. The browser MUST deliver checked context in order without waiting for user or assistant speech to finish; the Provider owns speaking and yielding to interruptions. Adjacent unsent fragments with the same context/delegation envelope MAY be joined without truncation, subject to the final append-size limit below. Missing speech transitions or context receipts MUST NOT block later context, trigger blind replay, or discard positively unsent results. A completed speech turn does not prove that all source facts were spoken. This delivery policy MUST NOT delay Analyst inputs or intercept provider delegations.
- The browser Voice control socket MAY report `provider_error` with an `error` object containing bounded provider `code`, `type`, `event_id`, and `param` identifiers. This is transport diagnostics only: it MUST NOT start, cancel, or replay Analyst work. The Web port MUST validate these identifiers and correlate its diagnostic with the active call generation; it MUST NOT log arbitrary browser payloads, provider error messages, or credentials. The browser MUST distinguish a provider error from an Analyst failure and retain the provider code in its visible error when available. Error reporting alone MUST NOT change provider recovery policy.
- Actor start, restart, new-session, and daemon restoration MUST NOT submit a model turn solely to initialize an Actor or materialize a provider session. They create or resume the daemon-owned control session and attach its native terminal while the model remains idle. Only real input—a pending CCCC delivery or human terminal input—may start model work. The CCCC startup prompt MUST be deferred to and combined with the first successfully accepted CCCC delivery, MUST NOT be sent as a standalone turn, and MUST remain pending if that delivery is not accepted. Recovery of an actual pending Send is a valid work trigger; lifecycle operations alone are not.
- Automatic restoration policy MUST use the effective linked Runtime Profile for both eligibility and launch. A paused Group MUST NOT start a headless runtime merely because its stored Actor snapshot still describes a native terminal. An invalid Profile MUST NOT prevent other eligible Actors from restoring.
- Automatic daemon restoration MUST record `actor.start` with `by="system"` and `data.reason="daemon_respawn"` only when that restoration changes the registered daemon-owned runtime from not running to running. An already healthy owner, a failed launch, or an external structured executor with no local runtime MUST NOT create a respawn fact. A ledger-write failure MUST be logged without stopping the restored owner or suppressing the existing unread-delivery path. This event records runtime startup, not model admission or task completion.
- A newly created Codex thread MUST be durably resumable before CCCC records a usable receipt or attaches its native TUI. `thread/start` returning an ID and planned rollout path is insufficient. CCCC MUST materialize the empty thread through native metadata operations and verify full-history readability for that exact thread, without submitting a model turn or adding synthetic conversation items. Resumed conversations MUST retain their existing names and history.
- A provider process exit MUST record `actor.stop` with `by="system"` and `data.reason="process_exit"`, but MUST NOT disable the actor or stop the Group. A user-authored Send or Request Reply explicitly targeting an actor ID, or a Send targeting `@foreman`, is also a wake action: it MUST enable that actor, move a paused or stopped Group to `active`, and start delivery through the normal runtime path whether the prior stop was automatic or user initiated. Broadcast selectors (`@all`, `@peers`, including the materialized default) MUST NOT enable disabled actors; they MAY resume the Group and wake already-enabled recipients. An actor explicitly named alongside a broadcast retains its explicit wake behavior. A broadcast with no enabled recipients MUST NOT resume the Group. This wake policy MUST NOT narrow the message's logical audience or remove it from history. Mail and Actor-authored messages MUST NOT enable disabled actors; Mail and previously queued work MUST NOT independently wake a runtime while a Group remains `paused`.
- Starts made to deliver waiting work MUST be bounded per delivery batch and spaced in real time, so a short outage can recover; new work MUST NOT bring the next start forward. When a runtime cannot be brought up within that bound, the daemon MUST stop starting it for that work and close the work: `failed` with a reason when no submission can have begun, `ambiguous` when one may have. The reason MAY state an observed exit code and MUST NOT copy terminal output. Work already queued behind a closed batch shares the spent bound and closes without another start; the next batch after the queue empties begins a new bound. Work closed as `failed` stays eligible for explicit recovery: Start, Retry and daemon restart recovery offer it again.
- When an attempt to deliver a local agent's message ends as `failed` or `ambiguous` in the
  delivery worker and the worker will not try it again, the daemon SHOULD tell that agent with a
  `system.notify` of kind `error`, naming the recipient, the outcome and the source event. The
  worker only records the fact. A later Group maintenance round sends the notice under the Group's
  write permit and checks the sender at that moment, so it can be delayed. This is best effort: it is
  tried only when the sender can be shown to be the registration that sent the message, a failed
  write is only logged, a daemon restart loses what is waiting, and the notice can itself fail. It
  reports what happened to that attempt, not the state when it is read: recovery after a daemon
  restart can pick the work up again. It MUST NOT carry the delivery's reason, which can hold
  another runtime's own text. It MUST keep `failed` and `ambiguous` apart and MUST NOT claim that
  the recipient never saw the input. Mail, messages sent by the user, `retryable` attempts, work a
  stopping worker or replaced owner hands back, and Web Model browser reports are excluded. There
  is one notice per message, recipient and outcome, so a second failure after a Retry adds none,
  while a failure that turns uncertain does. It can start a managed sender.
- Process-exit events include `data.exit_code` (nullable) and `data.source`: `"runtime"` for a runtime session's observed child exit, or `"managed_reader"` for managed-reader teardown. Runtime status and its exit event MAY include `exit_detail`, the platform runtime's diagnostic description of the exit. This optional text is not a stable classifier or a portable signal identity; consumers MUST NOT infer a cause from `exit_code=1` alone. Managed-reader teardown without a child status MUST retain a null exit code and omit the diagnostic rather than claiming a confirmed provider exit.
- If the linked profile includes `capability_defaults`, daemon applies baseline capability enables through capability control plane before launch.
- Daemon also applies role defaults and the actor's `capability_autoload` before launch. These are durable desired capability bindings, so they remain applied when the subsequent runtime launch fails.
- A daemon-launched runtime process MUST resolve an explicit existing attached scope from the actor default or group active scope. It MUST return `missing_project_root`, `scope_not_attached`, or `invalid_project_root` as applicable and MUST NOT fall back to the daemon working directory. An explicitly external structured executor may omit a local process only when its product capability and documentation say so.
- Unmanaged native PTY Actors, including Antigravity in its default TUI mode, retain the shared best-effort input-mode wait and automatic submission path. Startup context MUST accompany the first task in one submission. Starting an idle Actor MUST NOT submit a model prompt. The `runtime_startup_input` gate described above applies to every new Antigravity primary PTY, even after first-run onboarding. Native login and trust setup must be completed before delivery. Paste mode alone does not prove that setup is complete. PTY handoff evidence is not a provider receipt. Custom terminal programs retain their separate preamble submission contract.
- Instruction-file notice. For each Actor it delivers to, the daemon keeps a content digest of every regular file named `AGENTS.override.md`, `AGENTS.md`, `CLAUDE.md`, `CLAUDE.local.md` or `.claude/CLAUDE.md` in the session's workspace and each directory above it, one record per Actor generation, session and canonical workspace. It records before launch for daemon-launched PTY and headless sessions; when a native session joins a Group; when a Web member's effective workspace changes; at daemon start for registered running sessions; and otherwise at the first delivery. After a recorded file changed, appeared or was removed, the next delivery that has room for it MUST carry one line asking the agent to check the current project instructions. A delivery that carries the message text names the changed paths (relative to the workspace when inside it); the Claude Monitor notice uses a short form, which names a single file with a short path and otherwise only gives the number of changed files. The line MUST NOT include file contents or claim an instruction precedence. A known local transport limit (the Claude Monitor budget, Codex's command-line limit) MUST NOT reject a message because of the line: where it does not fit, the delivery goes without it and the change stays pending. Providers' own input limits are outside this guarantee. A change counts as notified only when the delivery carrying it is accepted at that transport's existing confirmation point (PTY submission, headless, native or Web acceptance, a Dots or Grok claim after its outer state commit); a rejected, ambiguous or unconfirmed delivery leaves it pending, and history reads MUST NOT consume it. Acceptance does not prove the model read the line. For a local native Actor, the session identity is the local source and its registration revision. When a delivery carrying the notice is accepted, the daemon uses the file states observed for that notice to advance other workspace records for the same Group, Actor generation and registration. It advances only the reported paths those workspaces would check, without rereading the other workspaces. A target that is not a regular file counts as absent and is skipped once identified as such, before it is opened. If a candidate regular file cannot be read for another reason, that delivery carries no line and the record does not advance. Records live in daemon memory, so a daemon restart clears them and changes made while the daemon was stopped are not reported. A Web member is tracked per member and workspace; a new provider conversation does not reset its record.
- Team-rules notice. When a committed `context_sync` changes the coordination brief's `constraints` (using the values before and after the batch, with an absent list treated as empty), the daemon advances that Group's rules generation in memory, before it appends the `context.sync` event, so a failed append does not hide a committed change. Writing the same list again does not advance the generation. For local native sessions it records the generation a session starts with where it records the instruction-file baseline (when the session joins a Group, when its receiver attaches, at daemon start) and otherwise at the first delivery; a change made before that record is not reported. One record is kept per Group and Actor, for one local native registration at a time: a new local registration revision or a recreated Actor starts its own record, while a change of working directory within the same registration keeps it. For daemon-launched PTY, managed and ACP members, monitoring starts at launch registration or when the daemon takes over a retained member. After a later change, the next delivery to a monitored session that has room for it MUST carry one line saying that the team rules changed and pointing to `cccc_coordination` with `action` `get` and that Group's `group_id`; the line MUST NOT quote the rules. It follows any instruction-file line for local native sessions and ordinary PTYs. For managed and ACP members, the daemon adds the rules line before the owner appends any instruction-file line. It MUST NOT displace that line, and in a Claude Monitor notice it MUST NOT turn a message that arrives whole into a preview; where it does not fit, the change stays pending. It counts as notified only when the delivery carrying it is accepted, as for the instruction-file line, and acceptance does not prove the model read it. Reusing an earlier owner operation does not count for a new change. If a user forces a retry of an ambiguous delivery after that operation was reclaimed, a managed runtime may return its earlier success without receiving the new input. A notice on that retry can then count without reaching the runtime. The notice does not wake a member or interrupt current work. Remote native sessions and Web models do not carry it. Generations and records live in daemon memory: a daemon restart clears them, and a change not yet notified before the restart is not reported.
- Foreman reminder. A direct user message to the Group's foreman may carry
  one reminder about recording lasting preferences. This changes neither the
  ledger message nor delivery obligations. It must not displace existing
  notices or cause a new delivery. Skip forwarded messages and assistant
  replies. A tool version alone does not establish support.
  - The daemon learns support from existing, successful MCP reads of the
    catalog, Context, tasks, Inbox or history. Match the Group, Actor and
    launch or validated local native registration. Keep this hint only in
    memory. It grants no authority. A daemon restart loses the evidence
    until a supporting MCP reads again. Do not add it to message data.
  - Include the reminder only on a fresh submission. Omit it for unknown
    support, conflicting process observations or insufficient space.
    Retrying an admitted delivery MUST resolve to that delivery, even
    when the renderer would now choose different notices.
  - For native Claude, keep the Monitor record and preview intact. A handoff
    can supply the reminder in `delivery_text` once, on the first exact self-read
    if its MCP reports support. Reconnecting a newer MCP does not turn an
    already read message into a new delivery. Match the full event ID, Group, Actor generation
    and native session. A list or administrator read cannot consume this
    opportunity. A read racing the handoff receipt counts. The receipt does
    not rearm it. Discard unaccepted handoffs. Pending reads are bounded
    and volatile. Restart, session replacement, eviction or a lost response
    can lose the reminder. Read and delivery status are unchanged.
- For a native Copilot PTY launched directly with `copilot`, CCCC MUST supply a process-scoped `--additional-mcp-config` for its own `cccc` server after any user-provided settings and before the argument separator. The entry MUST carry the launch's CCCC Home, Group and Actor identity without copying other Actor environment values into the command line. This launch path MUST leave the user's Copilot MCP registration and saved launch command unchanged. Copilot CLI 1.0.115 merges different server names and uses the last configuration for a repeated name. Wrapper commands supply their own setup. Explicit `cccc setup --runtime copilot` MAY register a user-level server for sessions started outside CCCC.
- Antigravity TUI Actor startup and native CLI setup MUST use native `agy mcp add` and verify the effective CCCC MCP configuration before launch. A conflicting project `.agents/mcp_config.json` entry or malformed configuration MUST fail without being overwritten. Global setup MUST preserve unrelated servers and serialize updates across instances. Its `cccc mcp` entry MUST resolve via the owning Actor launcher on PATH and inherit instance/Actor identity rather than pinning it in shared configuration. The complete startup prompt remains attached to the first task; a bounded, cancellable settling interval before the first payload addresses the observed early paste-mode initialization window. Later deliveries MAY include a conditional bootstrap reminder. Neither pacing nor that reminder changes PTY handoff evidence into a provider receipt.
- Antigravity native PTY launch MUST pass session-only `--settings '{"showFeedbackSurvey":false}'` when the launch executable basename is `agy` (covering both default and persisted commands) and arguments before `--` do not already include `--settings` or `--settings=`, targeting the verified AGY CLI baseline (`1.5.17`) so its periodic rating overlay does not consume terminal input. CCCC itself MUST NOT create or modify `~/.gemini/antigravity-cli/settings.json` or `~/.gemini/antigravity-cli/cache/onboarding.json` as part of startup preparation or `cccc setup --runtime antigravity`. agy manages its own settings and onboarding files during launch and native sign-in. Because AGY evaluates repeated `--settings` flags last-wins, commands that already pass `--settings` or `--settings=` — as well as non-`agy` wrapper executables — MUST be left unchanged and documented as such. Survey suppression is independent of the startup input gate. CCCC does not send a keystroke to dismiss the survey or automatically replay accepted input.
- The `kimi` runtime in default mode targets the current Kimi Code native TUI. Native Actor startup and CLI setup MUST share MCP configuration at `KIMI_CODE_HOME/mcp.json` (defaulting to the user's `.kimi-code/mcp.json`), preserve unrelated servers, and reject malformed documents without overwriting them. A project `.kimi-code/mcp.json` entry for `cccc` takes precedence; a conflicting project entry MUST fail setup without modification, unless it is the user-level configuration file itself. CCCC MUST NOT infer the active client from legacy directories or invoke the removed `kimi mcp add` command. MCP setup MUST NOT write provider trust records. Native input-mode signals do not establish first-use initialization readiness; users must finish startup dialogs before PTY delivery. Kimi's explicit session arguments are preserved, but CCCC does not claim managed session-ID capture or automatic resume for the native TUI mode. Explicit ACP mode uses the separate controlled receipt and session MCP contract above.
- A `deepseek` actor has no native terminal surface and MUST use CCCC's structured ACP surface. `cccc setup --runtime deepseek` installs the pinned Harness in `CCCC_HOME/runtimes/deepseek/<release>`. Member startup checks this installation and MUST return `setup_required` if it needs installation or repair. The download runs outside Group operations. Setup MUST NOT modify the user's `DSH_HOME`, home-level npm project, or attached project.
- The managed DeepSeek installation MUST pin the official `@deepseek-ai/dsh` launcher and its Harness dependencies to the release declared in `crates/cccc-contracts/src/deepseek.rs`. The daemon starts the shipped ACP profile, passes the member-bound stdio CCCC MCP server in `session/new`, and isolates each member’s Harness home from other members and from previous-format session histories. Every new launch uses the pinned ACP profile’s native tools under its configured workspace permissions, including when an existing member restarts. A member kept running through an update continues with the tools of its live process.
- DeepSeek connection settings MUST use the existing Actor/Profile private environment: `DEEPSEEK_API_KEY` for the credential, `DEEPSEEK_BASE_URL` for the API base URL, and `DEEPSEEK_MODEL` for the provider model ID. Each launch MUST resolve its own trimmed model ID, falling back to `DEEPSEEK_DEFAULT_MODEL` for a missing or blank value. A member’s configured model and credentials MUST stay local to its launch. The default DeepSeek service uses its native Messages transport. Existing custom gateway settings use streaming Chat Completions with tool calls. Private values MUST remain write-only through the Web API; an unchanged blank field MUST NOT overwrite a saved value. Connection changes take effect on the next explicit launch/restart.
- For a DeepSeek API base URL with a literal loopback host, the managed Node process MUST bypass the system proxy for that host, preserving its other effective `NO_PROXY` exclusions; non-loopback hosts retain the configured proxy behavior. Failed-turn provider diagnostics MUST replace occurrences of the private environment values actually passed to that process, including an inherited `DEEPSEEK_API_KEY`, before they enter the headless journal or delivery ledger. Changes to saved settings MUST NOT change which values are redacted for an already running process.
- The managed Harness MUST use `groups/<group_id>/state/deepseek/<actor_id>/harness/sessions` under the active `CCCC_HOME`; a custom launcher retains the sibling `sessions` directory. The child receives its session directory as `CCCC_DEEPSEEK_SESSION_ROOT`. A DeepSeek member follows the optional-ACP delivery rule above, with one prompt at a time and a new provider session for each launch. For the pinned Harness release, a `-32603` error whose message starts with `Internal error: turn failed:` answers an admitted turn that failed: the delivery is accepted and the turn projects `headless.turn.failed`. Only the pinned release's `-32602` response `Invalid params: a prompt is already in flight for this session` leaves the message for later automatic delivery; busy wording elsewhere in an error MUST NOT. Any other error before admission, including the pinned release's `prompt was not queued:` and any error from a custom launcher, leaves the admission unconfirmed, as for other optional-ACP members. Permission requests from the Harness MUST be rejected.
- The Harness reports a model step only when the step completes, so a long generation sends no ACP update while it runs. A DeepSeek turn MUST be cancelled after 60 minutes without progress. The bound starts when the prompt is written and restarts on each validated `session/update` that carries message or thought text, a tool call with an ID, or a plan, and on each permission request answered while no cancellation is in progress. The bound is a fallback, not a promise that any generation finishes; until it ends, the member shows as working. The cancellation is recorded with the turn once the prompt was admitted, otherwise in the Actor control execution record, and the message is not delivered again. If the cancellation is not confirmed, the provider process generation MUST be stopped. Turn records MUST be bound to the provider process generation, turn and stream: two provider processes may assign the same session and request IDs, output from a replaced process MUST NOT be attributed to a later message, and a later attempt keeps its own output even if an earlier one produced partial output. The Harness can also start work by itself when a background command finishes. While no prompt is in flight, its committed message text MUST be recorded as the member's own output without a source message, keyed by the provider message ID within the process generation. It MUST NOT open a turn, start or extend the silence bound, or change admission, reply, working or pending state, and its tool activity is not recorded. Harness updates carry no prompt identity, so output it produces while a CCCC prompt is waiting is recorded with that prompt's turn and can count as its admission. CCCC MUST NOT infer ownership from timing, wording or output order.
- A DeepSeek turn binds its source event to one recipient and that recipient's Actor creation identity. It MUST NOT settle another recipient's delivery or suppress that recipient's turn records. A failure, cancellation or timeout after a turn is admitted MUST NOT run the message again automatically; an explicit delivery request still may. Upgrades MUST NOT automatically replay messages previously recorded as `accepted`, even if that state was recorded in error. Earlier versions recorded failed turns as `failed` and could deliver them again. After an upgrade, such a record whose turn is known to have run MUST NOT be delivered automatically: one with `retryable=false`, a permanent failure code, an `Internal error: turn failed:` reason, or the fixed DeepSeek timeout or turn-failure reason. Other `failed` records without earlier evidence of a failed turn, such as one written because the worker stopped or a launch failed, stay pending. A DeepSeek member kept running through an update stays on the code of the process that holds it until it restarts. When that process reports a failed turn, the delivery is closed without another run, and the sender is notified as for other failed deliveries. Recovery of such a turn MAY read an existing completion marker for that recipient, but MUST NOT build an index or scan the whole headless journal, and a legacy marker keyed only by source event MUST NOT establish completion for any recipient. Restart such a member before sending one message to several DeepSeek members.
- A permanent credential or context-window failure MUST persist a manual-restart gate before automatic delivery can run again. The gate MUST be bound to both the actor creation identity and the failed provider launch generation, MUST survive daemon restart, and MUST be cleared only after a start or restart of that member successfully initializes a replacement provider process. Daemon restore, Group start, scheduled member starts or restarts and message-triggered auto-wake MUST skip a member whose gate is closed, without spending its automatic starts. A scheduled operation counts the skip as done, so a one-time rule does not start the member later. Messages that arrive meanwhile wait in order. Once the gate opens, the earliest message not yet submitted is delivered first; the message whose turn failed, or whose admission is unknown, is not delivered again. A late failure from a replaced generation MUST NOT close the replacement actor's gate.
- Both managed provider routes MUST set the output budget to the shared `DEEPSEEK_MAX_OUTPUT_TOKENS` contract value (currently 65,536), preserving input/tool headroom instead of inheriting the upstream 256k output reservation. Credential absence, recognizable provider authentication rejection (including `Invalid token`, invalid API key, `Authentication Fails`, and a turn failure whose message is `Unauthorized`), and provider context-window overflow are permanent for the current runtime session: they MUST be normalized to stable, secret-free failed-turn errors and MUST hold later deliveries until a start or restart of that member successfully initializes it again. A rejected credential MUST use `credential_rejected`, distinct from the missing-key `credential_unavailable` error.

#### Voice notification state (trusted local user)

Voice notification preferences and derived delivery observations are private instance state under
`CCCC_HOME/state/codex_voice/notifications.json`, atomically replaced under one exclusive lock.
The Group ledger remains the source of message bodies. These operations MUST NOT write `mail.read`,
complete reply obligations, wake Actors, start a microphone, or imply user approval of Actor text.
Web access MUST require the same administrator principal as the other global Voice routes.
Long-lived calls, notification handoffs and Analyst terminal sockets MUST revalidate a remote
administrator token. Revocation or administrator downgrade MUST stop input/output; terminal
connections MUST also check while idle (one-second polling for both viewer and control attachments).
Existing trusted-local identity is unchanged.

- `voice_preferences_get`: read `VoicePreferences` only. This and `voice_notifications_get` MUST
  be classified as read-only dispatcher operations so panel polling does not queue a global writer
  ahead of MCP catalog discovery during Actor startup.
- `voice_preferences_set`: `{preferences: {revision, groups: Record<group_id, "off"|"to_user"|"all_chat">,
  chet_enabled: boolean, suppress_viewed: boolean, verbosity: "concise"|"standard"|"detailed",
  style: "natural"|"direct"|"patient"}}`. Chet is enabled by default.
  Omitting `chet_enabled` in a write preserves its existing value.
  The supplied revision MUST match. Newly enabled sources start at their
  current ledger or Chet history boundary. Expression defaults apply to the
  next call and MUST NOT restart the Analyst.
- The formal call holder sends `media_ready` after opening the provider data
  channel. On the first accepted readiness frame the host captures the current
  ledger positions of tracked Groups and the Chet history boundary if enabled.
  Formal automatic reports MUST come from after those positions. A reply or Chet
  result that arrives during the call can qualify even if its request is older.
  The underlying messages and history remain available to read.
  The host enables the connected source, and enables the new one
  when a verified switch enters another Group or returns to Chet. A disabled
  Group becomes `to_user`; a wider setting is preserved. Same-Group member
  switches, one-time submissions, refused switches and disconnect do not
  change preferences. A target switch does not change the call boundary.
  The preference update and its source boundary share
  the existing write lock. Actual changes publish
  `{type:"preferences_changed",revision}` for Web to read back.
- Formal notifications, including replies to work from the current call,
  obey the same settings and viewed policy. A scheduled report supplies
  current source labels and a bounded excerpt or attachment count directly
  to realtime Voice. It MUST NOT start Chet or hand the source material to
  Chet for work. Chet's private user-facing reports use the same output
  queue. Intermediate tool traces and provider diagnostics do not enter the
  queue. Failure, cancellation, confirmed non-start and completion without a
  readable result may be reported only for a request from this formal call.
  The output uses fixed status text and the regular Chet source line, with
  the same quiet-window, source, viewed and delivery checks as other reports.
  Explicit Group assignments to Chet retain their separate authorized
  work path. Legacy embedded assistant behavior remains governed by its host
  context and existing Analyst flow.
- `voice_messages_viewed`: `{messages?: Array<{group_id,event_id}>,
  chet_result_ids?: string[]}`, with at most 128 references total. Chet IDs
  are actual result or `NotStarted` record UUIDs. Visibility observations are idempotent,
  private and independent of Actor unread state. The observer requires an
  unobscured, foreground, fully visible expanded result or message for
  at least 1.5 seconds of stable viewport exposure. Reading an API response
  or mounting a virtual row does not count. A batch of up to 128 ordinary
  references naming the same valid Group ID takes that Group's read permit
  when `chet_result_ids` is absent or empty and there are no other arguments.
  An empty batch with those same restrictions takes a global read permit.
  Other shapes keep the global write permit. The handler still validates the
  references and serializes notification updates under the notification file
  lock, which is shared across Groups.
- `voice_notifications_get`: recent Group source references with
  `output_status` and optional `suppression_reason`, plus recent
  `chet_reports` keyed by exact terminal record UUID. The snapshot includes
  `pending_count`, `unconfirmed_count` and `suppressed_count`. Submission
  is a browser transport observation. It does not confirm playback or
  what the user heard. This GET does not scan or consume work and never
  includes source body text, provider credentials or private runtime paths.

A notification consumer failure MUST retain durable references and publish
`{type:"notification_status", paused:true}` to the connected call owner over the existing Voice
control WebSocket. This state is independent of Analyst availability and audio state. The consumer
stops for that call. A new formal call starts observing after its own boundary. The consumer MUST
NOT silently reset corrupt state. Formal boundary capture, scans and output reservations MUST
verify the active recording lease for the same call before writing.

Before submitting source-bearing output on the browser data channel, the host MUST recheck
current policy and exact viewed references. `/api/v1/codex_voice/calls/{generation}/notification-output`
accepts `{result_id}` only for the active connected call and its reserved result.
Formal output preflight also verifies the exact initiating principal and lease.
A formal notification reservation is marked `wait_for_idle:true`. The Web
waits for observed quiet and no notification pause before fetching and sending
its contents. This wait applies to scheduled notifications only and does not
block immediate submission or switch receipts. A fully suppressed
background result returns `{message:null}`. That decision and its reason MUST be stored atomically
with the final policy/viewed check and remain idempotent even after later preference changes. A partly
suppressed unstructured summary MUST NOT be sliced or spoken as if its sources were separable; an explicit user answer remains deliverable.
The browser reports `notification_output_submitted` only after data-channel submission and reports
`notification_output_not_submitted` for positively unsent result IDs at orderly stop. Queue or
receipt-capacity overflow MUST retain the rejected result ID for this report before initiating
teardown. Reports MUST precede the stop frame and fit both the 1,024-ID observation limit and the
128 KiB WebSocket frame limit; the browser batches at most 64 managed result IDs per report.
An ID already submitted to the provider MUST NOT be included merely because its receipt is missing. Disconnection,
missing receipts, or timeout alone MUST NOT release a reserved result for automatic replay.
An older formal report that is still ready or becomes ready after a positive unsent observation
MUST be marked suppressed with `suppression_reason: "before_call"` before a later formal call
could reserve it. Submitted or uncertain reports keep their status. Embedded assistant results
continue to follow the embedded delivery flow.
The Codex subscription's private Realtime context-append protocol limits each append to 500 tokens. The browser MUST
apply a conservative 500-UTF-8-byte text budget at the final data-channel boundary, after local
coalescing and notification preflight have produced the actual text. Session and delegation context
appends MUST preserve the complete text and Unicode code points across ordered fragments. One
output's fragments MUST be sent consecutively, without waiting for speech between fragments.
Receipt capacity MUST be checked for all fragments before sending the
first one. Report a result submitted only after every fragment was written; if some fragments were
written and a later write fails, retain the result as unknown and MUST NOT report it positively
unsent or replay the complete result. This limit does not require shortening the Analyst summary or
changing the selected response detail.
Context delivery MUST NOT depend on user/assistant `turn.created` / `turn.done`, a prior
speech response, or context receipts. These events do not authorize or release a delivery slot;
the Provider owns speech timing and interruption. The browser MUST drain queued context in order
after coalescing and policy checks, even if a previous turn never ends or a received context
produces no response. A delegated result MUST NOT wait for the turn that needs that result to end.
The browser's conversation transcript MUST allow input/output transcript fragments to precede
`turn.created`. A later provider turn ID, including one first received in `turn.done`, MUST bind
the same role's unbound draft in place; the authoritative final transcript replaces that entry.
An event for an already-known turn MUST update that turn without consuming another draft.
Distinct provider turns MUST remain distinct even when their text is identical. Transcript
reconciliation is display state only and MUST NOT trigger delegation or context delivery.
The browser MUST bound transport waits: while connecting or while the data-channel buffer exceeds
256 KiB, queued output waits at most 15 seconds for usable capacity. New output MUST NOT extend that
deadline. Capacity recovery resumes delivery and rechecks notification policy. Failure MUST be
explicit and stop the call through the existing orderly-stop path, retaining positively unsent
results; already submitted or partially submitted results remain uncertain and are never replayed
on that basis. Closing the channel MUST remove its callbacks and cancel all pending waits.
Notification-output preflight MUST have a finite request deadline, including when the underlying
request ignores cancellation or never settles. Late responses MUST NOT submit obsolete output. Only transient preflight
failures may be retried, with a bounded attempt count and backoff; each attempt MUST recheck policy.
Suppression of the same call/result reservation MUST return `{message:null}` on subsequent checks,
including when the original response was lost. Persistent or terminal preflight failure MUST stop
the call explicitly and retain positively unsent results through the existing orderly-stop path.
Browser delivery diagnostics MAY report queue counts, transport wait reasons, buffered bytes,
receipt/speech observation counts and preflight failures. They MUST NOT log message bodies or credentials,
change source-processing state, or turn any speech observation into per-source heard confirmation.
Each retained result MUST have a durable completion `sequence`, allocated exactly once from the
instance's monotonic notification sequence under the same state lock. Output snapshots MUST sort
results by this sequence, not opaque Runtime turn IDs, Analyst generations, or source arrival.
Duplicate completion observations MUST preserve the original sequence and result; sequence
exhaustion MUST fail atomically without marking sources processed. This order survives call and
Analyst restarts and does not alter Runtime input admission or imply speech completion.

The shared local client carries a host-owned Analyst origin on message-write operations. The
daemon MUST validate that origin. For a user-authored Voice handoff, it persists an exact
source-event/expected-recipient association before appending the canonical message. A
Chet-authored handoff uses the same association when the existing recording lease identifies an
active `codex_voice` capture dispatched to `codex_voice`. The lease identifies an active call,
not the modality of an individual Analyst turn: a text handoff during the call may be associated,
and a slow Voice turn that sends after lease release may not be. Expected recipients MUST snapshot
the same inbox routing semantics as delivery, including `@foreman`, `@all`, `@peers` and
internal-actor exclusions. Later role changes MUST NOT retarget this persisted reply association.
Internal origin metadata MUST NOT enter public chat data. Ordinary Send, tracked Send, and nested
code-mode calls use this same boundary. Failed appends may leave an inert source intent, but only
an existing canonical ledger event can activate it.

An active call consumes ledger increments in bounded pages and atomically registers candidate
references before advancing cursors. A formal scan advances across the part of a source before
the call boundary without scheduling those messages. It clears any crossed enable boundaries
and retires viewed references for that prefix when they have no candidate. Request associations
remain available for later replies. Lost broadcasts MUST be recoverable from these cursors.
The first acknowledgement does not terminate reply association. Only the expected Actor's exact
reply association is a request result; subscription matching is independent and deduplicated by
the canonical group/event pair. Attachment-only messages remain eligible; their contents MUST NOT
be read automatically. Source copies of cross-group messages MUST NOT duplicate the destination.
For a reply addressed to Chet, the persistent Group-input owner alone submits the model turn;
the Voice consumer MUST NOT submit a second turn for that reply. If it corresponds to a registered
Voice handoff, the result may be projected to the existing Voice notification output after its
Chet history fact is confirmed, including when the reply arrives after the call ends. Output still
requires the current Group/source, viewed and policy checks. An unconfirmed model submission MUST
NOT become a Voice result.

Before Runtime handoff, persist the source references and receiving Analyst generation. On an
unproven post-handoff failure, retain unknown delivery rather than automatically executing again.
An accepted but unfinished source belonging to a replaced Analyst generation MUST also remain
visible as unconfirmed, rather than implying that the replacement is still working on it.
All inputs consumed by one Runtime turn MUST survive in its completion association set. Active
user answers MUST NOT be silenced by a concurrent non-speaking background update. Only the explicitly reported structured-only FIFO described above may wait for Runtime completion; no hidden Runtime-busy wait queue or oldest-item eviction is permitted. Viewing or narrowing subscriptions suppresses
unsubmitted background speech, not actual Group work or explicitly requested answers.

The private version-1 state has a bounded 10,000-reference working set, 16 MiB encoded size,
and a 256-event scan page per Group. Reads are size-bounded and incompatible state MUST NOT be
silently reset. At most 128 completed notification references are retained for recent source links.
Capacity exhaustion MUST stop scanning before losing references or advancing past unregistered
events. Unknown handoffs MUST NOT be evicted to free capacity. Completed notification attempts may
be compacted after their cursor has passed; Group deletion retires its derived references, never
another Group with the same name. Source associations remain until their Group is retired; they
are not synthetic permanently-running tasks. Voice-off MUST NOT cause the Voice notification
consumer to start model turns; an independent Chet Group input may still be processed.
Cancelling an unhanded background candidate because it was viewed or excluded by preferences
MUST retire its viewed reference in the same transaction: scan has already passed that source.
Viewed references ahead of the scan cursor, explicit request context, and handed-off observations
MUST remain available for their existing consumption and output checks.

#### `actor_runtime_switch`

Explicitly changes the owner that runs one Actor: between connected native
sessions, between a native session and a CCCC-managed runtime, or between
managed runtimes. The Actor keeps its id, generation, role, tasks, Mail, reply
requests, history, agent state and notes.

Args:
```ts
type Endpoint = { kind: "native" | "managed"; runtime: string; source_id?: string };
{
  group_id: string;
  actor_id: string;
  by?: "user";
  expected_actor_generation: string;  // the stored generation, or "legacy:<created_at>"
  expected_actor_updated_at: string;  // as read; empty for members saved without it
  expected_source_id?: string;        // required when the Actor is native
  target:
    | { kind: "native"; source_id: string; expected_native_session_id: string }
    | { kind: "device"; source_id: string; expected_source_revision: string }
    | {
        kind: "managed";
        patch?: {                     // only these fields; anything else is invalid_args
          runtime?: string; runtime_mode?: "default" | "acp"; command?: string[];
          env?: Record<string, string>; submit?: string; default_scope_key?: string;
        };
        profile_id?: string;
        profile_scope?: "global" | "user";
        profile_owner?: string;
        expected_profile_revision?: number; // required with profile_id
        start?: boolean;                    // default true
      };
}
```

Notes:
- Only a local user or a Web administrator may switch. Actor-originated
  requests, `by: "system"`, non-administrators and cloud connector bindings
  receive `permission_denied`. A target field of the wrong type is
  `invalid_args`; it is never read as its default.
- Switching to the session the Actor already uses is `actor_switch_unsupported`.
- A `native` target names a source on this host and confirms the native
  conversation ID from `local_session_list`. A `device` target names a paired
  source alias and confirms its opaque `source_revision` from
  `session_node_source_list`. Both endpoints in the result use `kind: "native"`
  for native owners, including paired devices.
- A Web Model on either side is switched like any other owner. It has no process
  to stop: its credentials are invalidated and automatic pairing ends. While a
  browser attempt for the Actor is in progress the switch answers
  `actor_browser_busy` at once and changes nothing. It never waits. The Web port
  holds an exclusive per-Actor lock from a claim to its last write, the switch
  holds the same lock until completion, and the operating system releases it
  when a holder exits. `actor_update` when it changes the route, `actor_remove`,
  `group_delete` and `group_reset` take the same lock and answer the same way.
- Refusals change nothing: `actor_switch_conflict` when the expected values or
  the Profile revision no longer match; `local_session_offline`,
  `local_session_source_changed` (the confirmed conversation or device revision changed),
  `local_session_source_in_use` (`details.actor_id` names the member using it)
  for native targets and `local_session_scope_conflict` for sources on this
  host; `scope_not_attached`
  for a `default_scope_key` that is neither empty nor attached; for a managed
  target, `invalid_args` for a `runtime_mode` the runtime does not support, and
  `scope_not_attached`, `missing_project_root` or `invalid_project_root` when
  the directory the Actor names, or the one an enabled Actor would use, cannot
  be used. A stopped Actor that follows the Group's active scope needs none
  yet. A Profile target requires the caller to be allowed to link that Profile.
- For a managed target with `start: true`, check the effective target before
  releasing the existing owner. Use the target Profile's private values. When
  leaving a Profile or native session for a custom command, omit any stored
  private values that the switch will clear. A known resume conflict returns
  `resume_settings_changed` as described below. The Kilo, Claude and Codex
  command checks return `kilo_terminal_options`, `invalid_args` or
  `command_limit_unsupported`. These refusals leave the existing owner and
  binding intact. With `start: false` the checks apply at the next start.
- Order: the daemon holds new delivery to the Actor, stops every managed owner
  registered for it and confirms each stopped, settles its handoffs, then
  commits the new binding and a pending switch record in one Group write. A
  native target is checked again under the native-session lock at the commit.
  For a paired source, the daemon MUST check the alias, grant, source revision,
  native conversation and runtime under the device state lock through the Group
  write. It requires a live receive path at that check. Completion and the
  start of the new owner follow.
- Handoffs: a delivery whose submission to the old owner had begun, or a claim
  without an outcome, is recorded `ambiguous` and is not delivered again. Work
  never submitted stays deliverable and goes to the new owner. An active turn
  of a Web Model is settled the same way: a browser claim with no durable
  submission mark for that turn was never submitted, and any other is
  `ambiguous`, as is a pull turn, which was handed over when claimed.
  `accepted` work is left as it is: it reached the old conversation, whose
  processing CCCC cannot see, and it is not delivered again.
- Completion writes each of these at most once; event ids derive from `op_id`:
  - an `actor.update` audit with `reason: "runtime_switched"`, `op_id`, `from`,
    `to` and the changed fields;
  - a `system.notify` with `kind: "runtime_switch_handoff"`, `target_actor_id`,
    `op_id`, `from`, `to`, `message` and `unconfirmed: {event_id, by, ts}[]`
    (every ambiguous delivery of the Actor, newest first; `message` lists at
    most 20 and points to this field);
  - when the runtime changes, retirement of the Actor's Web Model routes, so
    a new Web Model always pairs again;
  - removal of the Actor's own private env file when the switch discards it:
    managed → native, a residue when native → managed, and leaving a Profile
    for a custom configuration. Custom → custom keeps the private env; custom →
    Profile leaves it unused behind the Profile. Shared Profile secrets are
    never touched.
- While a switch record is pending, the Actor receives no delivery, and
  `actor_update`, `actor_env_private_update`, `actor_start`, `actor_restart`,
  `actor_remove`, `group_reset`, a new switch, and every Web Model operation
  that makes or changes a connection return `actor_switch_pending` after their
  own authorization and target checks. `actor_stop` stays
  available, and `group_start` starts the other members and leaves the Actor
  held. Only
  `actor_runtime_switch_complete`, which also starts the new owner, and daemon
  startup, before IPC and runtime restore, complete a pending switch.
- Work refused because its Actor is being switched is recorded as unsubmitted
  before the switch can finish, so the new owner is offered it. If that record
  cannot be written, the claim stays until daemon startup settles stranded
  claims.
- Native target: the managed configuration (command, environment, submission,
  mode and Profile link) is discarded. The title follows the session when it
  is empty or matches the known title of the previous session. For a source on this host,
  the default scope becomes the session's directory, attached if needed. For a
  paired source, the Actor's default scope is preserved and the remote path is
  display metadata only. The Actor's `enabled` state, its CCCC access, is kept.
- Managed target: `start: false` leaves the Actor stopped (`enabled: false`;
  the Group stops running when no enabled member remains). With `start: true`,
  a switch from a managed owner acts as save and restart: a stopped Actor is
  enabled and started, and a stopped Group runs again, as `actor_start` does. A
  switch from a native session starts the managed owner only while the Group
  is running and not paused; a native Actor whose access was paused stays
  stopped. Leaving a native session clears the title it gave the Actor.
- The Group keeps switch records in `runtime_switches` (visible through
  `group_show`): `{op_id, actor_id, actor_generation, from, to, at, pending}`.
  Records carry no message ids or content. A record of a native session the
  Actor left stays while that Actor generation exists. A local source's
  MCP calls return `native_session_replaced` and receiver attach never restores
  the Actor to it. A paired source's calls are rejected by the current member
  binding check and the next Sync removes the old membership. Switching back
  to the source removes the record, and removing the Actor removes all of its
  records.
- Group copy (`group_copy` export) refuses while a switch is pending or when
  members changed during the copy. Import refuses a package with a pending
  switch. Copies and `group_reset` keep only completed records of native
  sessions left.

Result:
```ts
{
  group_id: string; actor_id: string; op_id: string; switched: true;
  from: Endpoint; to: Endpoint;
  completion: "done" | "pending";
  start: "started" | "pending" | "stopped" | "error" | "native" | "held";
  start_error?: { code: string; message: string; details?: { reason: string } };
  access_paused?: true;
  notice_event_id?: string;
}
```
- `start`: `started`, the managed owner started; `pending`, it starts when the
  Group runs; `stopped`, the Actor is stopped; `error`, the switch stands but
  the new owner was not started (`start_error`); `native`, the native session
  is bound and its delivery is offered, the handoff ahead of waiting work when
  the Group runs and the Actor's access is not paused (`access_paused`);
  otherwise all of it waits in ledger order; `held`, completion is pending
  (`completion: "pending"`) and the Actor is held.
- A refusal before commit leaves the original runtime selected. To start
  over on the target, switch with `start: false` and wait for completion
  before requesting a new session.
- If a resume conflict is first detected while starting the committed target,
  the switch stands. The result contains `start: "error"` and
  `start_error.code: "resume_settings_changed"`. Its `start_error.details.reason`
  carries the same reason code as a refusal before the switch. No other launch
  details are forwarded.
- Once the stop begins, failures before commit return
  `actor_switch_incomplete`. The binding is
  unchanged, `details.cause` names the failure and `details.old_owner` is
  `native`, `restarted` (restarted from its current configuration),
  `restart_failed`, `not_running`, `web_model` (no process to report: its
  conversation may still be working, and credentials it held are already
  invalidated) or `unknown` (its stop was not confirmed; delivery is left as it
  is, even for a native Actor).
  `actor_switch_unknown` means the commit could not be read back. Clients MUST
  NOT retry automatically; they reload the Actor.

#### `actor_runtime_switch_complete`

Args:
```ts
{ group_id: string; actor_id: string; by?: "user" }
```

Notes:
- Same authorization as `actor_runtime_switch`. Retries a pending completion,
  then starts the new owner as the switch would have.

Result: the `actor_runtime_switch` result; when nothing is pending,
`{ group_id: string; actor_id: string; switched: false; completion: "done" }`.
`actor_switch_pending` when completion still fails.

#### `actor_new_session`

Args:
```ts
{ group_id: string; actor_id: string; by?: string }
```

Result:
```ts
{ actor: Record<string, unknown>; event: CCCSEventV1; runtime_confirmation_required: boolean; runtime: Record<string, unknown> | null }
```

Notes:
- Supported for `claude`, `codex`, Grok, Hermes, OMP, OpenCode, Kilo and Pi actors, and optional-ACP Actors in ACP mode. Antigravity also supports its native TUI reset behavior below.
- Antigravity in its default TUI mode uses its ordinary process lifecycle: stop the existing process if present, then start the actor with the same runtime settings and a fresh deferred bootstrap. CCCC does not issue a native `/clear` command or claim automatic Antigravity session resume.
- Other supported runtimes stop the current actor process if present, clear CCCC's selected runtime session metadata, then start the actor with the same runtime settings. Receipt selection, snapshot and rollback MUST resolve the linked Runtime Profile before choosing ACP versus native metadata. Where the two modes use separate receipts, the other mode keeps its receipt. Grok's native mode resets the shared launch receipt, as in ACP mode. Both Hermes modes reset the Hermes ACP receipt, including when a native terminal is attached to the Gateway session.
- Does not delete provider-side conversation/session history.
- New session bypasses resume comparison for the selected runtime only. The daemon MUST retain the other runtimes' receipts. If the operation rolls back it MUST restore the previous receipt before trying to restore its owner.

#### Automatic resume of managed conversations

With automatic resume enabled (the default), a managed Actor with a usable
receipt MUST attempt its last conversation on the selected runtime. The
selection belongs to the Group, Actor generation and runtime. Switching to a
different runtime MUST NOT replace or transfer that conversation. Switching
back selects the conversation the Actor left there. A subsequent successful
`actor_new_session` makes the new conversation the one future starts resume.

- Codex, Claude Code, Grok, Pi, OpenCode and Kilo keep the existing shared
  receipt when it belongs to the selected runtime. Otherwise the daemon uses
  that runtime's separate receipt for the same member generation. A newer
  conversation saved in the shared file on a downgrade takes precedence for
  its runtime. A corrupt file MUST NOT be treated as a missing conversation.
  Removing or re-creating a member retires all of its runtime receipts.
- Pi's session files stay in the original per-member session directory.
  Native ACP adapters retain their existing per-runtime receipt locations.
  Both Hermes modes share their receipt. Grok's two modes share the same
  confirmed identity, subject to the native reservation rules above. OMP's
  terminal keeps its own receipt, separate from the ACP one.
- The rules apply to managed conversations, including native Grok
  sessions and OMP terminals that CCCC tracks. They do not take over external sessions, ordinary
  unmanaged TUI sessions, Chet, or the Voice Secretary. The exception for
  empty, never-attempted sessions still applies. A native ACP receipt for
  which no prompt was attempted does not block new settings. For Pi this
  also requires that the provider has not created the session file. The
  first attempt is recorded before writing to Pi. Only an explicit prompt
  preflight refusal in the first frame may undo that mark, and only in a
  newly created Actor session with the same unchanged receipt and no
  session file before or after the submission. A prior attempt, an existing
  conversation or an uncertain outcome MUST retain the mark. This session
  rule also applies to a refused first Mail or notice without changing its
  delivery or retry rules.
  `CCCC_RUNTIME_RESUME=0` disables automatic resume.

**Launch decision.** Before stopping a running member, retiring a confirmation
terminal, rewriting a failed resume, preparing provider configuration or
starting a replacement, the controller MUST check the effective configuration
it can resolve without side effects. This includes the resolved Runtime
Profile. A healthy existing owner continues to handle deliveries using its
own settings. Saving a change and restarting are separate operations. A
restart refused during precheck leaves the saved settings and the running
owner intact.
The same check applies before a switch that starts its target immediately.
The launcher MUST check again against its actual launch inputs before
handing the saved conversation to a provider, including launches after a
trust or setup prompt. A setting known only at launch can still prevent
startup. If a replacement and the attempt to restore the stopped owner
are both refused for the same resume conflict and rollback otherwise
succeeds, the error retains its code and reason and includes
`details.previous_runtime_stopped: true`. Apply one of the following outcomes.

1. Matching effective settings resume as saved. CCCC compares member
   settings and relevant host selectors, excluding unrelated shell state.
   A change only to a program location or `PATH` does not select a new
   conversation. Claude's job binding checks still apply.
   A managed OpenCode V2 Actor can also resume when the only change is
   adding or removing a standalone `--auto` switch. Both the previous
   command and its other launch settings MUST be verified against the
   saved receipt. The running owner's permission policy does not change
   until restart.
2. For a supported model or reasoning change, CCCC MUST request the
   original conversation and verify the new selection before delivery.
   This covers Codex (also reasoning effort), Claude Code, OpenCode, Pi
   (also thinking level), Hermes, and ACP Kimi, Copilot, Grok and OMP. Claude
   checks the launch options saved by Agent View. That check does not
   establish that a service will accept the model on the first turn.
3. For a conflict, the operation fails with `resume_settings_changed` and
   the first applicable `details.reason` below. The daemon MUST preserve the
   conversation and unread work. Re-evaluate the current settings on the
   next start. Restoring the settings permits another attempt. New session
   explicitly starts over with the saved settings.

| `details.reason` | Conflict, in priority order |
| --- | --- |
| `resume_workspace` | The effective working directory changed. |
| `resume_storage` | A recognised account or session store selector changed. |
| `resume_address` | A recognised provider or endpoint changed. |
| `resume_settings` | CCCC cannot establish the effect of other changes, including removal of an explicit model or reasoning level. |
| `resume_model_unconfirmed` | The runtime cannot confirm a changed model or reasoning setting before delivery. |

The daemon remembers a refusal for `actor_list` in memory while the saved
launch settings and session receipt still match. A refused switch to an
uncommitted target MUST NOT replace the current member's reason. Restarting
the daemon discards the observation. A subsequent start or automatic
recovery can report it again.

The daemon MUST NOT expose private launch values in a refusal. New receipts
keep separate digests for storage, endpoint and other launch settings.
A malformed set of parts MUST NOT fall back to a legacy comparison. For
older receipts the daemon checks separately recorded fields and those
fingerprints it can reconstruct. In particular, native ACP and Pi used to
hash the command together with the entire host environment. A mismatch
alone cannot identify a change to a member setting. The first compatible
launch establishes the separate baselines, including the configuration
supplied in `OPENCODE_CONFIG_CONTENT` or `KILO_CONFIG_CONTENT`. A change
made before that baseline, or externally in provider files or login state,
may be undetectable.

**Failure and delivery.** A failed load, application or readback MUST NOT
silently create a conversation or deliver waiting work. A launch that cannot
save its required receipt MUST fail and stop its processes. A failed resume
keeps the original identity and pauses automatic retries under the
runtime's failure policy above. Explicit `actor_start` or `actor_restart`
may retry. A Group start or daemon restore skips the affected member and
continues with the others. The separate launch-command checks for Kilo and
Claude still precede a Group start.

When a setting conflict prevents an automatic wake, an unsubmitted delivery
remains retryable. Its `runtime.delivery` records `state="failed"`,
`retryable=true` and the same specific reason as `reason_code`. A paused
resume uses `resume_paused`. Without a running or recovering owner, background
catch-up MUST NOT reclaim successive pages of the same work while the
conflict or pause remains. After a correction, a new send that wakes the
member MUST let earlier unsubmitted work reach it first, including after
a daemon restart. The ordinary unread delivery and duplicate prevention
rules apply.

#### `runtime_hermes_status`

Return Hermes setup diagnostics for the profile the user's own `hermes` command selects.

Args:
```ts
{}
```

Result:
```ts
{
  runtime: "hermes"
  launch_ready: boolean
  hermes_cli: { available: boolean; path?: string; version?: string }
  config_path: string
  config_path_verified: boolean
  config_exists: boolean
  mcp: {
    mode: "injected_per_session"
    persistent_entry: "absent" | "cccc_written" | "conflict" | "unreadable" | "unknown"
    error?: string
  }
  issues: string[]
  commands: { prepare: string; setup: string; launch: string }
  cccc_home: string
}
```

Notes:
- Each Hermes member receives its own CCCC MCP server, with its own identity, in the `mcpServers` of its ACP `session/new` or `session/load`. Hermes attaches every enabled `mcp_servers` entry of a profile to every session created in that profile, so CCCC never saves a `cccc` entry there.
- `config_path` is the path `hermes config path` prints, so a sticky `hermes profile use` selection counts, and `config_path_verified` is true. When Hermes cannot report it (no CLI, or a profile it cannot resolve), `config_path` is only where the default profile keeps its file, `$HERMES_HOME/config.yaml`, then `~/.hermes/config.yaml`, and `config_path_verified` is false.
- `persistent_entry` classifies the `cccc` server in the selected profile. CCCC checks the effective definition with `hermes config get mcp_servers.cccc --json` and the entry in the profile's own file. Status and Chet's preflight MUST NOT change the file.
  - `absent` means Hermes reads no such entry.
  - `cccc_written` means both definitions identify a local CCCC MCP launch command, regardless of its author, installation directory, enabled flag, environment or additional options. A CCCC launcher (including the Windows script and executable names or a path resolving to the running executable) takes `mcp` as its first argument. The older Python invocation starts with `python -m cccc.ports.mcp.main`, including versioned interpreters. The launcher need not still exist. CCCC MUST NOT execute the saved command to identify it.
  - `conflict` covers other programs, URLs and definitions supplied only by another layer. This includes an effective URL overriding a local CCCC command.
  - `unreadable` means Hermes reads an entry but the profile file cannot be read or parsed. `unknown` means the check could not run.
  - For `conflict`, `unreadable` and `unknown`, `launch_ready` is false, `error` gives the reason and CCCC leaves the configuration unchanged. MCP servers declared by Hermes plugins are not checked.
- Each `issues` item is the error code a member start would fail with: `hermes_cli_missing`, `hermes_profile_unavailable`, `hermes_profile_mismatch`, `hermes_mcp_entry_conflict`, `hermes_config_unreadable` or `hermes_config_invalid`.
- CCCC does not create or select a Hermes profile. `HERMES_HOME`, when supplied by the user, is treated as ordinary runtime environment. Explicit Actor/Profile environment takes precedence over the host default.

#### `runtime_hermes_prepare`

Remove the `cccc` MCP entry earlier CCCC versions saved in the profile the user's own `hermes` command selects, as a member start would.

Args:
```ts
{
  cwd?: string
}
```

Result:
```ts
{
  ok: true
  mcp: "injected_per_session"
  cleanup: { persistent_entry: "absent" | "removed"; config_path?: string }
  status: Record<string, unknown> // the runtime_hermes_status result
}
```

Notes:
- Without `-p`, Hermes rereads its sticky profile selection (`hermes profile use`) on every command. This operation, and every member start whose command names no profile, therefore first pins the profile Hermes selects: CCCC reads `hermes config path`, takes the profile of that file (`default` for the Hermes home itself), confirms that `hermes --profile NAME config path` reports the same file (`hermes_profile_mismatch` otherwise, with nothing changed), and runs every later command with `--profile NAME`. A member start also adds `--profile NAME` to that launch's command, so the ACP process, first setup and every reopening of the member's terminal use the same profile; the member's saved command is unchanged. A HERMES_HOME that names a profile directory (its parent directory is `profiles`) makes Hermes skip the sticky selection, so CCCC pins nothing then.
- Before a Hermes member, Chet or Voice Secretary starts a new process, CCCC pins the profile the same way and applies the same check and cleanup to that profile. When Hermes reads no `cccc` entry, the check is one `hermes config get` call, and `config_path` is omitted. CCCC removes a `cccc_written` entry with `hermes --profile NAME config unset mcp_servers.cccc`, which removes only that key (`hermes mcp remove` would also delete OAuth data kept under the server's name), and checks the profile again rather than trust the exit status.
- A start, or this operation, fails with `hermes_cli_missing` when no Hermes CLI is found, `hermes_profile_unavailable` when Hermes cannot resolve the profile or report its configuration, `hermes_profile_mismatch` when the named profile resolves to another file, `hermes_mcp_entry_conflict`, `hermes_config_unreadable` or `hermes_config_invalid` for a `conflict` or `unreadable` entry, and `hermes_mcp_cleanup_failed` when a removal did not take effect. CCCC changes the configuration only by removing a `cccc_written` entry.
- Hermes and other runtime MCP configuration/check helpers are finite commands: input, both output streams, and exit share a deadline. Their owned process group / Windows Job is released on completion or timeout. Captured output is bounded to 2,000,000 bytes per stream; oversized output is an explicit command error, never partial setup evidence.

#### `runtime_hermes_mcp_test`

Explain how to check a Hermes member's CCCC tools; no saved `cccc` server exists to test.

Args:
```ts
{}
```

Result:
```ts
{
  ok: true
  applicable: false
  mcp: "injected_per_session"
  message: string
}
```

#### `actor_env_private_keys`

List configured **private** env keys for an actor (keys only; never returns values).

Notes:
- Private env is **runtime-only** and MUST NOT be persisted into the append-only group ledger.
- Intended for secrets like API keys/tokens that may vary per actor.
- Effective env at process start is: `daemon_env` (inherited) → `actor.env` → `private_env` → injected `CCCC_GROUP_ID`/`CCCC_ACTOR_ID`.
- This operation is restricted to `by="user"` (agents should not be able to read/inspect secrets metadata).

Args:
```ts
{ group_id: string; actor_id: string; by?: string }
```

Result:
```ts
{ group_id: string; actor_id: string; keys: string[] }
```

#### `actor_env_private_update`

Update an actor's private env map (set/unset/clear). Values are **never** returned.

Args:
```ts
{
  group_id: string
  actor_id: string
  by?: string
  set?: Record<string, string>  // set/overwrite keys
  unset?: string[]              // remove keys
  clear?: boolean               // remove all keys (wins)
}
```

Result:
```ts
{ group_id: string; actor_id: string; keys: string[] }
```

#### `actor_avatar_update`

Set one Actor's avatar: initials on a palette color, an image, or the runtime icon.

Args:
```ts
{
  group_id: string
  actor_id: string
  by?: string                          // default "user"
  mode: "badge" | "image" | "default"
  initials?: string                    // badge: 1–2 Unicode scalar values, no whitespace or control characters
  color?: "slate" | "rust" | "amber" | "olive" | "teal" | "cobalt" | "plum" | "rose"
  path?: string                        // image: file to read
}
```

- `by` `"user"`, `"system"` or empty may change any Actor. An Actor may change only itself
  (`by == actor_id`); any other caller fails with `permission_denied`. Like every operation on
  the local socket, `by` is the caller's declaration, not a credential (§7.1); MCP sessions bound
  by their host supply it from the binding.
- `badge` stores `avatar_badge: { text, color }`. An omitted `initials` takes the first two
  visible characters of the title, or of the Actor ID when the title is empty; an omitted `color`
  is chosen deterministically from the Actor ID. Invalid initials or colors fail with
  `invalid_args`.
- `image` reads `path`, checks it (at most 2 MiB; PNG, JPEG, GIF, WebP, BMP, AVIF or ICO by its
  leading bytes, so SVG and HTML are refused), stores it as a Group blob and sets
  `avatar_asset_path`. For the user `path` MUST be absolute. For an Actor it is resolved against
  that Actor's effective scope and MUST stay inside it; Web Model Actors, Actors running on a
  paired computer and Actors without a scope fail with `missing_workspace`. Errors:
  `avatar_too_large`, `avatar_unsupported_type`, `invalid_path`, `not_found`.
- `default` clears both fields, returning to the runtime icon.

An Actor holds an image or a badge, never both. Setting one clears the other, here and through
`actor_update` and `actor_add`; a single save that sets both fails. The operation appends an
`actor.update` event whose `patch` holds the fields this request set (the other field is cleared
by the rule above), and returns `{ actor, event }`, where `actor` is the stored result. If the
event cannot be appended, the Actor is restored and the operation fails. Messages an Actor sends carry `sender_avatar_badge` beside
`sender_avatar_path`, so a message keeps the custom avatar its sender had; reply-request
idempotency ignores both, like the other sender fields.

#### Local native sessions

Local sessions are same-OS-user sources connected to this `CCCC_HOME`, independent of Group membership. Source IDs are opaque routing identifiers, not credentials. Registration MUST NOT create Groups/Actors or change the global active Group. Native adapters MAY persist whitelisted lifecycle identity under `state/local_sessions/`; they MUST NOT scan or copy native conversation history. Current receive capability, rather than a loaded-thread cache or a stale MCP environment, determines directory presence.

Explicit integration disablement MUST durably fence registration and native authority for that runtime in this `CCCC_HOME` before provider cleanup. Callbacks still loaded in a host MUST NOT remove that fence, including callbacks for a previously unregistered source. Cleanup failure MUST leave the fence closed. Provider-global MCP, hook and plugin cleanup MUST only change registrations proven to belong to this CCCC installation; a matching display name alone is insufficient. Claude enable/disable MUST recognize the structured `already_in_goal_state` outcome as idempotent, without suppressing real provider failures. Before changing Claude MCP configuration, enable MUST verify the marketplace source and installed plugin provenance; foreign or unreadable registrations MUST fail without changing provider configuration. Explicit enablement may reopen registration only after successful configuration and retirement of old identities; enablement alone MUST NOT resurrect retained identity. A fresh lifecycle callback is required. Recovery MUST report `integration_disabled` while this fence is closed even if the individual lifecycle record is missing or unreadable; an unreadable fence is an explicit recovery error.

An Actor with nonempty `external_session_id` refers to a user-owned native source. Its `runtime` is `codex`, `claude`, `omp`, `pi` or `opencode`; `runner=headless` and `runtime_state_source=external_session` mean no CCCC-owned terminal, not a managed replacement process. Runtime/model/credential configuration remains native-owned. Start/stop toggle Group access; restart/new-session MUST fail without touching the native process. Removing or stopping a Group MUST NOT terminate its native sources.

Pi uses its official extension session lifecycle and `sendUserMessage(deliverAs="followUp")` API. An extension-owned receive bridge is bound to the captured Pi process and current session revision. It registers metadata without creating a Group. The public extension call returns void and catches asynchronous prompt failures internally; its return MUST NOT acknowledge admission. Acceptance MUST follow the exact native user `message_start` event in the captured session, not assistant output or a model result. Unconfirmed input, including queued input not observed within the existing handoff timeout, remains ambiguous and MUST NOT replay. Receipt correlation MUST retain independent concurrent handoffs from different Groups and remain bounded; it MUST NOT create a second input queue. New/resumed/forked contexts and extension reload/quit retire the old revision; delayed bridge cleanup MUST NOT retire a replacement. A lost admission acknowledgement remains ambiguous and MUST NOT replay native input. Pi MCP uses the verified native parent and current lifecycle registration, never a model-supplied source identifier. CCCC-owned Pi sessions MUST skip the external extension. Setup MUST preserve and reject an existing Actor/Secretary-scoped MCP entry instead of converting its identity to native access. Disablement closes the same durable integration fence before removing the owned Pi package and unchanged MCP entry.

OMP uses Pi's receive rules above through its own extension, linked with OMP's
official plugin command for the profile in effect. OMP can serve configured MCP
servers to several sessions from one shared process, so the extension MUST run
the `cccc` MCP server itself, as a child of that OMP process, and MUST offer its
tools only to the main conversation they were opened for. It MUST start
receiving only after those tools are available and MUST stop when their process
ends. When another MCP server named `cccc` replaces the tools, the session MUST
NOT receive. Members, Chet and Secretary run by CCCC MUST skip the extension.
A call interrupted after it was sent has an unknown outcome.

OpenCode V2 uses its official CLI plugin, the existing local backend and
`session.prompt(delivery="queue")`. Sources are keyed by the native session ID;
the original TUI owns their receive bridges. Open sessions/tabs are distinct
sources. Closing a source, unloading the plugin or exiting the TUI retires that
incarnation without deleting history or stopping the shared backend. A second
live TUI MUST NOT silently replace a source's current receive owner. Reopening
the same native session after that owner exits MAY reuse its source and Group
memberships with a fresh revision. Late cleanup MUST NOT retire that revision.
Registration captures both the TUI host and local backend process fingerprints;
native authority requires both to remain live. OpenCode MCP selects the current
source only from `params._meta["ai.opencode/sessionID"]` and additionally matches
its actual native parent to the registered backend. The model cannot supply an
identity selector as tool arguments. This correlation value alone grants no
authority: existing source/membership/generation fences still apply under the
daemon permit.

The OpenCode plugin MUST preserve user JSON/JSONC settings and foreign MCP
registrations. Its temporary `cccc` MCP transform may replace only a recognized
entry owned by the same CCCC installation; a conflict remains unavailable.
An existing Actor/Secretary-scoped entry MUST remain unchanged and unavailable
for native transformation, even when its executable and home match.
Managed CCCC runtimes MUST skip the native plugin. Input is acknowledged only
after the provider returns its durable admission for that exact session;
unknown responses, internal errors and lost acknowledgements remain ambiguous.
Disablement MUST close the durable native fence before removing unchanged owned
plugin files. It MUST NOT delete customizations, native sessions or user MCP
configuration. Native readiness reads do not launch or resume OpenCode.

Ordinary `actor_list` and `actor.activity` projections reflect native receive readiness together with membership and Group access. Activity snapshots MUST include unavailable native members even when no connected tick was previously published; omission is not a stopped-state update. Unchanged availability MUST NOT append repeated activity events or start runtime work.

`local_session_list` (read): `{ include_offline?: boolean, source_id?: string }` returns `{ sources: LocalSessionSource[], self_memberships?: LocalSessionMembership[] }`, where each source has `source_id`, `runtime`, `native_session_id`, `cwd`, `title`, and `connected`, plus optional `origin` (`cli` or `vscode`) for a known Codex creation origin. Origin is display metadata only; it MUST NOT establish identity, Group membership, receive readiness, or current window/process state. Supplying `source_id` additionally returns that source's existing memberships, including disabled memberships, with `group_id`, `group_title`, `actor_id`, `role`, `enabled`, `group_state`, and `group_running`. Membership discovery MUST NOT require a receive channel, mutate access, or create a Group. Native MCP `cccc_session list` supplies its current source identity and returns `self_source_id` (nullable) and `self_memberships` (empty if no identity is available). Disconnected or corrupt individual entries MUST NOT hide other sources; an unreadable individual Group MUST NOT hide valid memberships or prevent direct reuse elsewhere. Registry failures remain errors. This global private directory MUST NOT be exposed to Exhibit, Group-scoped Web principals, or remote model connectors. The private Web requests `include_offline=true` to show live, registered sources whose receive integration is not ready; retired, disabled and dead-host records remain excluded. This is a passive read and MUST NOT trigger qualification. Lifecycle registration MAY read official `thread/read` metadata with `includeTurns=false` on its existing qualification connection to capture `origin`. Only the whitelisted creation origin is retained; previews, turns and other provider details MUST NOT be retained or exposed. Missing/unknown fields, unsupported methods, provider errors and a bounded optional-read timeout MUST NOT discard a completed receive qualification. Ordinary readiness rechecks and directory reads MUST NOT add origin lookups.

An unreadable per-source access record MUST fence that source and leave other sources usable. Local discovery and resolution of local source IDs MUST NOT consult the device directory. Device state errors MUST NOT block the admission of local sources to an existing Group. A device-directory read reports a `read_session_nodes_state` diagnostic for an unreadable `state/session_nodes/state.json`. Diagnostics MUST exclude state file contents.

`local_session_recovery` (read, human only): `{ group_id: string, actor_id: string, by?: "user" }` returns `{ group_id, actor_id, source_id, remote?: true, recovery: { state: "connected"|"disconnected"|"host_exited"|"session_ended"|"integration_disabled"|"device_access_ended"|"unknown", cwd: string|null, shell: "posix"|"powershell", command: string } }`. Resolve the native source from that Group's Actor binding. Arbitrary `source_id`, non-user callers and calls made through a remote connector binding MUST be rejected. The private Web exposes administrator-only `GET /api/v1/local_sessions/recovery/{group_id}/{actor_id}`; Exhibit and Group-scoped principals MUST NOT receive this projection. Ordinary Actor listings, Group documents and activity events MUST NOT gain the recovery command or provider configuration directory.

Recovery status describes the native source independently of Actor access and Group pause/stop. Recorded `integration_disabled` or `session_ended` takes precedence over later host absence; explicit disablement also covers retained ended/dead records and MUST NOT be overwritten by a late End. Otherwise, `host_exited` requires evidence that the captured process fingerprint is gone or replaced; a disconnected receiver, missing metadata or an inconclusive host lookup MUST NOT establish process exit. `session_ended` records a matching lifecycle End, not necessarily exit of a shared app-server. Missing metadata returns `unknown`; unreadable/corrupt metadata remains an explicit read error, not a guessed identity. Directory and recovery reads MUST NOT query provider queues/history, launch/resume processes, create delivery claims or append ledger events.

`local_session_refresh` (resource-owned, human only) accepts the same binding and returns the recovery projection plus `refresh_status: "checked"|"unavailable"|"not_checked"`. The administrator-only Web endpoint is `POST /api/v1/local_sessions/recovery/{group_id}/{actor_id}/refresh`. For a live, non-retired Codex source it explicitly rechecks the existing app-server's loaded-thread and queue qualification, then updates only that same fenced registration's readiness. It MUST NOT revive ended, disabled or exited lifecycle identity, start/resume a native session, enqueue input, transfer membership or replay delivery.

`checked` means qualification completed; it does not itself mean the channel is connected. Inconclusive qualification returns `unavailable`, retains previous readiness evidence, and still returns a freshly read recovery projection for the captured member. Claude and unavailable lifecycle records return `not_checked` without qualification. After qualification, the operation MUST recheck the Actor's source, generation and runtime before projecting its details; replacement fails with `local_session_changed`. Unreadable recovery metadata remains an error. The Web port MUST reconfirm administrator access after awaiting recovery/refresh and discard mismatched or stale results.

For a local Codex member, a completed refresh adds top-level
`receive_state: "thread_not_loaded"` only when the same check exhausted the
shared server's loaded-thread list without finding that thread. The exact
authorized registration must still be live and disconnected. A rejected
queue lookup, an inconclusive check, a changed registration, and a passive
recovery read MUST NOT report this reason. It describes the shared server's
thread list, not the state of a terminal window or its startup options.

Web recovery uses one explicit **Refresh status** action. Only a confirmed local Codex source qualifies for this POST. Other sources, including paired Codex, use the passive recovery GET. A POST for a paired source also returns `refresh_status: "not_checked"` without qualification. Initial/visibility and relevant Actor/Group changes perform passive GETs, not periodic polling. Expanding details does not make another request. Online details default to collapsed. Inconclusive qualification displays its result and the validated snapshot without a second GET or automatic qualification retry. Lost access, changed binding and failed reads clear private details. A stale offline pane is not proof that an End/disable has not occurred.

Restored readiness lets the independent delivery owner continue previously
authorized pending work in every eligible membership of that source. Its bounded
ledger refill MUST survive memory-queue overflow and startup pagination; it does
not require each Group's refresh endpoint to redispatch. This is not a guarantee
that qualification refresh cannot be followed by native input or model work.

PowerShell literals MUST escape every recognized single-quote delimiter, including U+2018–U+201B, not just ASCII apostrophes. Encoding the enclosing script MUST NOT substitute for safely quoting its embedded paths and IDs. This rule also applies to generated hook and Monitor commands.

Retiring lifecycle identity MUST revoke ordinary tool and receiver authority while retaining the last CCCC-owned lifecycle record for local recovery. Dead-host records MAY also remain but MUST NOT appear as active directory sources or authorize work. Only the latest native ID, working directory and whitelisted provider configuration directory are used; this is not native conversation history or a transcript backup. A later lifecycle callback refreshes that same source's record and revision under the existing host/ID fencing rules. The command MUST safely quote native IDs and paths, select this `CCCC_HOME` and any captured `CODEX_HOME` / `CLAUDE_CONFIG_DIR`, and run in the last recorded directory when known. `shell` describes the CCCC host's command syntax, never the browser's OS: POSIX on Linux/macOS, PowerShell on native Windows. Codex's immutable source binding can supply its native thread ID if metadata is missing; a Claude host/source identifier MUST NOT be substituted for a conversation ID. Without a captured Claude native ID, offer only the original runtime's session picker. Returning these commands does not execute a native resume or transfer membership. A later native receive attachment follows the restoration rules below; native resume can consume queued work and model credits.

`local_session_conversation` (global write): `{ source_ids: string[], source_id?: string, title?: string, direct?: boolean }` creates an ordinary Group for 1–16 selected connected sources, including the optional caller. Returns `{ group_id, group, reused }`. `direct=true` MAY reuse an existing Group with the exact source set and enabled memberships. The private Web **Create from existing sessions** choice MUST pass `direct=false` for every selection size and explicitly create a new Group. Native direct-message reuse remains unchanged. In the private Web, submitting selected sessions from **Add Agent → Native session** adds them to the explicit Group; with zero selected sessions the submit action MUST stay disabled rather than navigating or changing membership. Working directories become attached scopes without changing registry project defaults. Source-initiated Group/Actor creation events use `by=svc:cccc.local-session` and retain the initiating `source_id`; human-initiated creation uses `by=user`.

Native MCP `cccc_session` MUST validate parameters for the selected action before
any daemon side effect. `list` accepts only `action`; `conversation` accepts
`source_ids` and optional `title`, and creates a Group without sending a message;
`leave` accepts `group_id`. Message fields (`text`, `mode`, `insight`, `to`,
`client_id`) belong to `send`; meaningful message content or a non-default mode
MUST NOT be silently discarded by another action. Known unused optional fields
set to null, empty strings/arrays, or the shared schema default `mode="send"`
are treated as omitted on non-send actions. Unknown fields and invalid send
modes remain errors. Rejected calls return `invalid_args` and point to `send` with `source_ids`
and `text`. Invalid action types/names also fail. This does not permit model
arguments to select the authenticated source or supply internal authority.

`local_session_join` (Group write): `{ group_id: string, source_ids: string[] }` adds 1–16 explicitly selected connected sources to an existing Group. This is a human-administrator operation; native source-initiated admission and remote connector access MUST be rejected. Returns `{ group_id, group, reused }`, with `reused=true` when every selected source already has a membership. Existing memberships, including disabled access, MUST remain unchanged. New sources become new Actors appended to membership order and receive `actor.add` generation facts; they MUST NOT replace old Actors, inherit their pending messages, or automatically take over their roles. Attaching their scopes MUST NOT change the Group's active scope, state/running flag, registry defaults, or global active Group. The private Web exposes this through administrator-only `POST /api/v1/local_sessions/join`. Web MUST distinguish existing enabled and paused members of the selected Group. Resuming a paused membership is a separate explicit user action through `actor_update` with `enabled=true` and the selected unchanged `external_session_id`; a mismatched source MUST fail. Joining or resuming access MUST NOT resume the Group or the original application.

Sources whose detected scopes share a `scope_key` but have different physical roots (such as separate clones/worktrees of one Git origin) MUST fail creation or joining with `local_session_scope_conflict`, before registering a Group or modifying its memberships/scopes. Joining MUST also check the Group's existing scopes. They MUST NOT silently bind one Actor to another checkout. Existing persisted scope identity MUST NOT change to accommodate this integration.

For a new conversation, the caller source MUST be the first Actor when supplied; otherwise, preserve the explicit source selection order. Duplicate source IDs represent one member. Existing Group role semantics therefore make the caller or first selection foreman. For a new human-created Group, the Web MAY let the user choose Foreman among selected sources; it MUST place that source first in the submitted `source_ids`, preserving the relative order of the remaining selections. The default-directory preview MUST follow that source. One selected source is automatic; joining an existing Group MUST NOT expose this as a role-change control. This does not add an independent role field or change native-initiated caller ordering. Direct reuse compares the canonical source set independently of order and MUST NOT reorder existing Actors or change their roles.

`local_session_send` (Group write with `group_id`, global write otherwise): `{ source_ids?: string[], source_id?: string, group_id?: string, text: string, to?: string[], message_mode?: "send"|"request_reply"|"mail", client_id?: string, insight?: string, require_peer_insight?: boolean, title?: string }`. Without `group_id`, creates/reuses a direct conversation from the selected sources; a non-empty `to` MUST be rejected, and recipients MUST be the enabled Actors for the selected `source_ids`, not additional members of a reused Group; `title` names a conversation the send creates. For a new send, a caller-only selection MUST fail with `no_enabled_recipients` instead of using the Group's default recipients. Before creating a conversation, reject such a selection, an invalid Insight, or a missing Insight when `require_peer_insight` is true. With `group_id`, a non-empty `source_ids` MUST be rejected and sending requires the caller source to be an enabled member; absent `source_id` means human `user`, and absent `to` retains ordinary `@all` semantics. A null or empty `to` or `source_ids` counts as absent, as CCCS does for an empty `to`, so a client that fills unused optional lists with `[]` keeps the addressing mode it chose. Uses ordinary messaging validation, ledger, delivery claims and receipts. Returns the normal send result plus `group_id`. Native MCP MUST supply the current source identity itself, require explicit Group IDs for ordinary Group tools, enforce membership, and apply normal peer-insight rules. Native `cccc_session send`, and native-profile `cccc_message_send` and `cccc_file_send`, default to Send; explicit Mail remains available. MCP `cccc_session send`, `cccc_message_send` and `cccc_message_reply` MUST expose `mode` and translate it to IPC `message_mode` at the MCP boundary. They MUST reject `message_mode` in MCP input, including duplicate or conflicting names, and invalid mode types/values before appending a message or creating a conversation; they MUST NOT silently replace the requested mode with a default. These port defaults MUST NOT change IPC behavior or the ordinary managed-Actor Mail default for agent recipients, described with the MCP file surface. Native Preamble and tool descriptions MUST agree and include the explicit Group ID for bootstrap and Group tools. Existing Group tools require valid live native lifecycle identity and enabled membership, not current receive readiness; a lost Monitor/queue MUST NOT by itself revoke read/reply/leave access. Explicitly disabled membership and ended native identity remain unauthorized for ordinary Group tools. Native MCP MUST capture `{ group_id, actor_id, actor_generation, source_id, session_revision }` from trusted lifecycle metadata and membership discovery, never tool arguments. The internal `_cccc_native_binding` snapshot MUST accompany Group operations and be revalidated under the daemon operation permit before execution. The current Actor must be enabled and match the captured source and generation; the live lifecycle record must match the captured revision. Local file/tool and bootstrap paths MUST preserve and revalidate the same snapshot. Source or Actor ID reuse MUST NOT transfer an in-flight request to a replacement membership. This metadata MUST NOT be persisted as message content.

`local_session_leave` (Group write): `{ source_id, group_id }` stops only that membership's CCCC access.

Codex MCP identity MUST come only from the host's direct `params._meta.threadId` nonempty string. Nested fields, aliases, `sessionId`, tool arguments and cwd MUST NOT establish that identity; missing identity permits anonymous discovery only, while malformed identity is an error. Claude's direct stdio executable MAY verify its actual native parent when no explicit adapter host PID is supplied; a nonempty `CLAUDE_CODE_SHELL_PREFIX` prevents automatic parent inference. Generated Claude lifecycle hooks and Monitor use the provider's `CLAUDE_PID` with native ancestry validation. Generated Codex hooks verify the actual native parent chain, including their known Windows shell bridge; MSYS `$PPID` and searching by process name MUST NOT establish a host. Native PID reuse MUST be fenced by boot/start identity on Linux and absolute process creation identity on macOS/Windows.

Native MCP mutations MUST carry captured authority through daemon execution,
not only a `source_id` checked at the MCP boundary. Ungrouped conversation creation
and direct sends use the internal `_cccc_native_source_binding` with `source_id`
and `session_revision`; Group selection/admission then occurs under the global
write permit. Group-addressed send/leave use the existing `_cccc_native_binding`,
including Actor ID and generation. The daemon MUST revalidate these snapshots
after acquiring its permit, rejecting ended/changed lifecycle identity or replaced/
disabled membership before any message, Group creation or leave side effect.
Model-supplied internal bindings MUST be discarded. These snapshots are not
credentials and do not change the human administrator's CLI/Web authority.

Native `actor_start`/`actor_stop` manage membership access only, like
`actor_update(enabled)`: they MUST preserve Group Stop/Pause and MUST NOT release
pending delivery through either fence. Resuming access in an available Active/Idle
Group retains desired-running state; stopping its last enabled member may clear it.
The Web resume action MUST fence the selected source via `external_session_id`.
Managed Actor Start retains its existing Group-start behavior.

The Claude adapter uses an ephemeral receiver lease; Codex hands deliveries to its existing app-server thread, steering an eligible active turn and otherwise using its official native queue, as specified below. Adapter-only operations:

- `local_session_receiver_attach` (global write) and `local_session_receiver_heartbeat` (resource-owned): `{ source_id, connection_id }` returns `{ source }`. A live different owner is rejected; heartbeat can renew the same receiver's lease. Only the true attach operation may restore proven Claude/OMP/Pi conversation memberships as specified below. Adapters MUST call it after daemon connection loss or a changed lifecycle revision; renewing a lease alone MUST NOT mutate Group membership. The adapter's lifecycle metadata supplies the current native conversation, including changes while the daemon was down.
- `local_session_receiver_next` (resource-owned): same args; returns `{ source, handoff: null | { handoff_id, source_id, native_session_id, group_id, actor_id, event_ids, text } }`. Offers each physical handoff once. MUST recheck the Actor generation, access, receiver owner and native conversation revision before offering. Changed/replaced ownership MUST settle older handoffs without blocking future work. A device receiver's offer also carries `source_revision`, the source revision checked when the handoff was offered. If the matching enabled membership now has a different revision, the hub MUST settle the offer as unavailable without forwarding it.
- `local_session_receiver_ack` (resource-owned): same owner args plus `{ handoff_id, state: "accepted"|"failed"|"ambiguous", reason?: string }`. Confirms only an offered handoff still owned by that receiver and conversation revision. An old acknowledgement MUST NOT confirm newer work.
- `local_session_receiver_detach` (resource-owned): same owner args; clears only that owner and settles its pending physical handoffs. Old cleanup MUST NOT detach a replacement receiver.

Every native message MUST carry its receiving Group ID, Actor ID, current role, and attached scope context in the model-visible text, even when the longer bootstrap is cached. Structured handoff fields alone are insufficient when an adapter forwards only `text`; one source can serve multiple Groups in alternating order.

The Preamble has a new recovery marker on a Group's first native use in a conversation, after a reported compaction, whenever its rendered text changes, and after a UTC hour boundary. Claude and Codex report compaction through their `SessionStart` callback with `source=compact`. A successful exact history response to the native Actor itself that includes the complete Preamble, or an accepted native delivery that includes it, satisfies that marker. This output-frequency record is scoped to the Group, Actor generation and native source/session; it lives only in daemon memory, so a restart can repeat the Preamble. Subsequent self exact reads and native deliveries other than Claude use a concise receiving-context header while that marker is satisfied. A return or accepted delivery does not prove that the model received or followed the rules. The hour is one more recovery opportunity after an unreported compaction, not a bound on recovery time.

A Claude Monitor notification MUST start with its routing identifiers, receiving role/scope key and an exact `message_history` read instruction. Its notification marker is distinct from the complete-Preamble record: an accepted short pointer advances only the notification marker. The notification withholds the message only when its notification marker is due and the complete Preamble is still owed, so that the subsequent self exact read returns both. Further notifications do not keep withholding messages merely because the Actor has not made that read. Otherwise a Send or Request Reply from a current Group member, with no attachments, refs, source scope or path and no `<`, `>` or `&` in its text or insight, carries the rendered message if it fits in records that all end between words. Claude Code shows those three characters as XML entities, and the model reads each record as JSON, so the exact read remains the literal text. Claude Code labels every Monitor event as not user input, so a message from the user or any other sender is read from the ledger. Every other notification is one JSON stdout record, at most 480 bytes including escaping and its newline, that ends in a preview. An instruction-file notice line, when pending, goes after the routing prefix and before the message or preview; when it does not fit the budget it is left out and stays pending.

The receiver writes a notification as JSON stdout records of at most 480 UTF-16 units each, 2,800 in all, together in one write, and waits 2.1 seconds before taking the next handoff. These are adapter budgets based on Claude Code 2.1.317, not vendor limits: it cuts a record at 500 UTF-16 units and records written together at 3,000, merges events that arrive close together, and drops events past an output rate. Each cut is marked in the model-visible text, and the notification asks the model to read a message that ends in that mark before acting. A receiver that predates these budgets writes one record, so a long notification is cut until that session restarts: on Claude Code 2.1.317, a running Monitor stays in place across `/reload-plugins`. Full message content remains available through the authorized exact read, which restores the Preamble when due. A notification MUST NOT change the canonical ledger message.

Receipts use existing `runtime.delivery` events with `transport=local_session`. Accepted means transport acceptance, not model execution/read/reply: for a Claude notification, that all of its records were written and flushed. Known rejection is failed; unknown submission is ambiguous and MUST NOT automatically replay. A failed attempt known to have stopped before native submission carries `retryable=true` and remains pending across access/Group pause and resume. Native rejection or an older failed receipt without this evidence stays out of automatic recovery. Accepted, ambiguous and withdrawn receipts MUST NOT replay, regardless of the flag. A missing acknowledgement is bounded to 30 seconds, after which later messages can proceed. Ordinary native delivery MUST keep offline work pending without a durable claim, claiming only when the receive channel is available and the adapter handoff is ready. A definitely unsubmitted unavailable attempt releases its claim with explicit retryable evidence. After a crash, remaining unsettled claims are still ambiguous; moving the claim boundary MUST NOT authorize replay of earlier ambiguous receipts. Other targets remain independent. Native callbacks and receiver polling MUST NOT start synthetic model work.

A Codex delivery is eligible for the active turn only when one read of the thread without turns reports `canAcceptDirectInput: true` and an `active` status with a known empty `activeFlags` list, and the newest page of turns, without items, shows an `inProgress` turn. `canAcceptDirectInput` alone is not eligibility: it stays true while Codex waits on an approval or on user input. The daemon then sends `turn/steer` with that turn as `expectedTurnId`. A reply that returns the same turn is accepted. An explicit invalid-request or method rejection, including no active turn, a different active turn and a compact turn, means the input was not admitted. So does an ineligible read. In either case the daemon uses the official native queue under the rules below, without chasing a newer turn. After the steer request is sent, a closed connection, timeout, cancellation, internal error or unreadable reply is ambiguous and MUST NOT fall back to the queue or replay.

To make a delivery eligible, the daemon MUST NOT:
- start, resume, interrupt or reconfigure a thread;
- read its transcript;
- answer approvals or questions;
- persist or edit queued submissions, whether queued by CCCC, the user or another client.

Accepted remains transport acceptance: steered input has joined the active turn, which does not prove the model has read it. Codex can still apply its own policy, such as a blocking `UserPromptSubmit` hook, to accepted input; the receipt stays accepted and the input is never re-queued. This governs only how CCCC hands over its own deliveries; it does not change the input mode a user selects in a Codex client.

Queue-process errors proven to occur before any child exists MUST remain retryable. Errors after a child starts, including post-spawn setup failure, MUST NOT be classified as unsubmitted without further evidence. Codex command-line admission MUST validate the complete rendered payload before claiming it, including context, bootstrap, platform encoding and argument limits. Unrepresentable payloads MUST fail explicitly without truncation or implicit splitting; they MUST NOT turn into ambiguous submissions or replay prior terminal work.

Claude cancellation/expiry MUST withdraw a pending handoff and inspect whether it was offered in one critical section. A receiver MUST NOT offer it after it is classified as unsubmitted. If an acknowledgement already settled the handoff before withdrawal, that acknowledged outcome MUST win over cancellation/expiry.

The native source lifetime is runtime-specific: Codex source identity is its
native thread; Claude, OMP and Pi source identity is the physical host, with in-host
conversation switches updating the revision while retaining Group memberships.
Host identity MUST distinguish PID reuse. A lifecycle end MUST match both the
registered host and native conversation ID; an older host's late end MUST NOT
retire its replacement. Explicit native Codex resume MAY reconnect the same
thread source; another thread or a matching working directory MUST NOT establish
that identity.

Claude/OMP/Pi receive attachment MAY reconnect an existing Actor to a replacement
host of its last recorded conversation. This requires the same runtime, exact
nonempty native session ID, and the same canonical provider configuration
directory, plus positive evidence that the former process fingerprint exited or
was replaced. Permission errors or inconclusive process lookup MUST NOT count as
exit. The integration must be enabled and neither lifecycle record may have been
retired by explicit integration disablement. Another live host of that
conversation, multiple matching former Actors in one Group, or an already
admitted replacement in that Group MUST prevent automatic transfer there.
Missing/unreadable matching evidence MUST NOT be guessed from titles or cwd.

Restoration MUST run under the daemon's global mutation permit and revalidate
the lifecycle revision/host and prior record under the lifecycle file lock.
Retain Actor ID, generation, ordering, role and enabled access; retain Group
state/running intent and scopes. Update only the source binding and an Actor
title still equal to its old registered title, preserving custom titles. Update
the existing direct-conversation source-set key consistently. Append an ordinary
`actor.update` audit event by `svc:cccc.local-session`, with the source patch,
`previous_external_session_id`, and `reason="native_session_resumed"`; provider
directories MUST NOT enter the ledger. An audit failure MUST roll back that
membership update. A failed Group restoration MUST NOT fail an otherwise valid
receive attachment or prevent restoration/delivery for other Groups; record the
Group ID and error in diagnostics. This is idempotent, not an Actor recreation
or new admission.

After releasing the lifecycle lock, retire the old member's delivery worker and
reload pending work through the existing ledger projection. Preserve every
claim/terminal receipt and its existing retry rules; do not replay accepted,
ambiguous or withdrawn work. Paused/disabled access and stopped/paused Groups
MUST remain fenced. Directory/recovery reads and resource-owned heartbeats MUST
NOT restore membership. If another host later exits after attachment was
declined, explicitly reload the receive integration to retry; no polling read
may acquire membership as a side effect. Native MCP membership errors MUST name
the source and Group, distinguish paused access from absent membership, and
provide the existing receive-reload or human admission path instead of requiring
a replacement Group.

Codex receive readiness is a capability snapshot, not proof of consumption or future admission. Lifecycle callbacks MUST revalidate rather than permanently reuse an earlier positive result. Qualification checks use the existing native app-server, confirm loaded-thread membership and official queue availability, and MUST NOT enqueue a probe, resume a thread, start a model, or retain/log queue inputs. Best-effort negative qualification after failed handoff is bounded and asynchronous: it MUST NOT delay delivery receipts or Actor shutdown. An update MUST match the captured host, native ID, revision and endpoint fields (cwd, provider Home and executable), not just revision. Definitive negative qualification invalidates only that registration's readiness; an inconclusive lookup or business rejection alone MUST NOT retire identity, disconnect a replacement, or authorize replay. Directory polling MUST NOT perform these native queries. Explicit user refresh MAY restore positive readiness without a new lifecycle callback. Codex's `unix://` queue endpoint is also the provider's native Windows AF_UNIX transport; adapters MUST NOT substitute an invented named-pipe or WSL endpoint.

An inconclusive lifecycle qualification MAY preserve the last readiness evidence only for the same non-retired host/native incarnation and unchanged endpoint. New, ended or replaced endpoints without positive evidence MUST remain unready. The merge MUST respect concurrent definitive negative evidence under the lifecycle registration lock.

### 8.5 Actor Profiles

Actor Profiles are reusable runtime profiles stored under `CCCC_HOME/state/actor_profiles/`.
They are not group-local settings. A Profile's identity is `(scope, owner_id, id)`:
`scope: "global"` has an empty owner; `scope: "user"` requires an owner.
Global Profiles are readable by users and writable by administrators; user Profiles
are readable and writable by their owner or an administrator.
Human-facing ports MUST bind the caller identity and MUST ignore caller-supplied
`caller_id`, `is_admin` and `allowed_groups` authority fields. An Actor-originated
request does not inherit a human Profile owner or administrator: it may list,
read or link global Profiles only. A local human/CLI request with no remote
principal keeps the existing local-administrator authority.

Operations addressing a Profile accept `profile_scope?: "global" | "user"` and
`profile_owner?: string` (aliases: `scope` and `owner_id`), defaulting to `"global"`
and `""`. Records lacking these stored fields have the same default identity;
an explicit global reference must work for reads, secret operations, updates and
deletion. Saving such a record stores its effective identity without creating a
second Profile or changing its secrets. A different scope or owner identifies a
different Profile, even when the `id` is the same.

#### `actor_profile_list`

Args:
```ts
{ by?: string; view?: "global" | "my" | "accessible" | "all" }
```

Result:
```ts
{ profiles: Array<Record<string, unknown>> } // each profile includes usage_count
```

`view` defaults to `"global"`; `"my"` lists the caller's user Profiles,
`"accessible"` lists global and caller-owned Profiles, and `"all"` is administrator-only.

#### `actor_profile_get`

Args:
```ts
{ profile_id: string; by?: string }
```

Result:
```ts
{
  profile: Record<string, unknown>
  usage: Array<{
    consumer?: "voice_secretary" | "chet"
    group_id: string
    group_title?: string
    actor_id: string
    actor_title?: string
  }>
}
```

#### `actor_profile_upsert`

Create/update a profile with optimistic concurrency.

Args:
```ts
{
  by?: string
  profile: {
    id?: string
    name: string
    scope?: "global" | "user"
    owner_id?: string
    runtime: string
    runtime_mode?: "default" | "acp"
    command?: string[] | string
    submit?: "enter" | "newline" | "none"
    env?: Record<string, string> // deprecated legacy input; values are migrated into profile secrets
    capability_defaults?: {
      autoload_capabilities?: string[]
      default_scope?: "actor" | "session" // default actor
      session_ttl_seconds?: number         // clamped to 60..86400
    } | null
  }
  expected_revision?: number
}
```

Notes:
- Updates preserve the existing Profile's effective scope and owner; explicitly supplying the same default identity for an older record is not an identity change. Writes still require the corresponding owner or administrator permission and honor `expected_revision`.
- Creating a Profile with a retired Runtime or changing a Profile to one
  returns `runtime_retired`. An existing Profile can preserve its retired value
  when it is edited.
- Runtime variables are unified as profile secrets (`actor_profile_secret_*`).
- `profile.env` is accepted only as a legacy bridge and migrated into profile secrets; stored profile `env` is kept empty.
- `command` accepts the historical shell-command string for compatibility, but successful writes normalize it to a `string[]`. Readers must continue to accept an existing string until that profile is saved again.

Result:
```ts
{ profile: Record<string, unknown> }
```

#### `actor_profile_delete`

Args:
```ts
{ profile_id: string; by?: string; force_detach?: boolean }
```

Notes:
- Default behavior rejects delete when the profile is still used by linked actors (`profile_in_use`).
- While Chet's saved settings reference the exact Profile (scope, owner and
  ID), usage includes `consumer: "chet"` with empty group and actor IDs.
  Deletion MUST return `profile_in_use_by_chet` before detaching any other
  consumer, even with `force_detach`. Select another Profile in Chet first.
- With `force_detach: true`, linked actors are converted to custom first, then the profile is deleted.

Result:
```ts
{
  deleted: true
  profile_id: string
  detached_count: number
  detached: Array<{ group_id: string; actor_id: string }>
}
```

#### `actor_profile_secret_keys`

List profile secret keys (masked previews only).

Args:
```ts
{ profile_id: string; by?: string }
```

Result:
```ts
{ profile_id: string; keys: string[]; masked_values: Record<string, string> }
```

#### `actor_profile_secret_update`

Update profile-level secrets (write-only values).

Args:
```ts
{
  profile_id: string
  by?: string
  set?: Record<string, string>
  unset?: string[]
  clear?: boolean
}
```

Result:
```ts
{ profile_id: string; keys: string[] }
```

#### `actor_profile_secret_copy_from_actor`

Copy an actor's effective explicit environment into a profile's secrets (server-side copy, values are never returned). Linked Actors use their referenced Profile environment, requiring read access to that source Profile; custom Actors use their private environment. Web draft secret edits are applied after copying, before reporting the Profile save as complete.

Args:
```ts
{
  profile_id: string
  group_id: string
  actor_id: string
  expected_actor_generation?: string
  expected_actor_updated_at?: string
  by?: string
}
```

Saving a configuration as a Profile copies the environment in a second request.
`expected_actor_generation` and `expected_actor_updated_at` pin the Actor the
configuration was read from; a changed Actor returns `actor_changed`.

Result:
```ts
{ profile_id: string; group_id: string; actor_id: string; keys: string[] }
```

#### `actor_profile_secret_copy_from_profile`

Copy one profile's current secret map into another profile (server-side copy, values are never returned).

Args:
```ts
{
  profile_id: string
  source_profile_id: string
  source_profile_scope?: "global" | "user" // default global
  source_profile_owner?: string           // default empty
  by?: string
}
```

The target requires write access and the source requires read access, each checked
against its own Profile identity. Reject an inaccessible source before changing
the target's secret map. Source selectors also accept `source_scope` and
`source_owner_id`, matching the existing Web copy request.

Result:
```ts
{ profile_id: string; source_profile_id: string; keys: string[] }
```

#### `actor_profile_copy_voice_analyst_secrets`

Copy the named voice identity's custom private environment into a Runtime Profile without returning values.
Secretary and Analyst sources remain independent; neither operation reads the other's credentials.
This operation is administrator-only and is used when the Voice settings surface saves its Custom
configuration as a reusable Profile.

Args:
```ts
{
  profile_id: string
  profile_scope?: "global" | "user"
  profile_owner?: string
  by?: string
}
```

Result:
```ts
{ profile_id: string; keys: string[] }
```

#### `actor_profile_copy_voice_secretary_secrets`

Same administrator-only Profile access checks, arguments and key-only response as
`actor_profile_copy_voice_analyst_secrets`, using the Secretary's custom private
environment. It never copies Analyst, Actor or ASR credentials.

### 8.6 Chat Messaging

#### Message write arguments

These message-write operations check the top-level keys of each request before
they act: `send` and `message_send`, `reply`, `send_files`,
`send_cross_group`, `tracked_send`, `system_notify`, `slash_skill_dispatch`,
`local_session_send`, `connect_send`, `connect_send_files` and
`message_upload_preflight`. Each accepts the Args its
section lists, the fields it refuses with an error of its own, and the
metadata CCCC's ports attach; the lists are defined in
`crates/cccc-contracts/src/message_args.rs`:

- `actor_id`, the calling Actor as MCP tools name it;
- captured session authority: `_cccc_native_binding`, `_cccc_web_binding` and,
  on `local_session_send`, `_cccc_native_source_binding`;
- `_voice_origin`, the Chet voice origin, and `_cccc_chet_web_admin`, Chet
  admission from the Web;
- `require_peer_insight`, the Agent Insight profile marker;
- on the chat operations, `idempotency_key` is accepted, but only `client_id`
  selects a replay. MCP normalizes the public `idempotency_key` to `client_id`
  for message send, reply and file send, including same-instance cross-Group
  messages and qualified Connect routes;
- on `send` and `reply`, inbound IM provenance: `transport`, `im_platform`,
  `im_chat_id`, `im_thread_id`, `source_platform`, `source_user_id` and
  `source_message_id`, which a reply drops.

Connect writes accept their qualified destination (`instance_id` and
`target_group_id`), canonical `client_id`, and message content. The operations
still own their existing content errors: `connect_send` refuses `paths`,
`connect_send_files` owns copied attachments, and neither shares local refs,
composer suggestions or a question. Internal replies use the already verified
original message; callers cannot provide an internal `connect_reply_to` record
to these public send operations.

The four MCP message-writing tools (`cccc_message_send`, `cccc_message_reply`,
`cccc_file_send` and `cccc_tracked_send`) and ordinary Web message endpoints
MUST reject caller-supplied IM provenance fields from that list. CCCC's internal
IM adapters still attach these fields at the IPC boundary. A Web message that
supplies a nonempty `src_group_id` MUST be authorized to access that source
Group as well as the destination Group; this preserves manual relay without
accepting a source reference outside the caller's access. Replying to a genuine
incoming cross-Group message does not impose a new source-Group read permission.

Key validation is separate from the existing authorization checks: accepting
a key establishes no provenance or authority. `message_upload_preflight` accepts the arguments of the operation it
names plus `operation` and `has_attachments`; one that names no valid
operation is reported by the preflight itself. `slash_skill_dispatch` accepts
`group_id`, `by`, `task_text`, `command`, `capability_id`, `to`, `client_id`,
`reply_to` and `quote_text`. It drops `control_kind`, `title` and `hidden`, and
refuses `priority`, `reply_required`, `requires_ack` and `message_mode`.

Any other top-level key fails the request with `unknown_arguments` and
`details: { unknown: string[], new_side_effects: false }`. `unknown` lists the
key names in sorted order, never their values. The check runs after the
dispatcher validates captured authority and before any replay, delivery, blob,
task, conversation or ledger write. Nested values (`refs`, `attachments`,
`question`, `checklist`, `context`) follow their own rules.

Only the incoming request is checked; stored events are never compared with
these lists. A retry uses the accepted request's `client_id`, subject to the
operation's replay checks below. A cross-group retry still re-sends from its
stored source record. A retry that adds a key these lists do not accept
fails instead of replaying, including a retry of a request accepted before
this check existed. Retried without that key and with the same `client_id`,
an ordinary send replays. A reply also
checks its parent as specified under `reply`. A question compares the whole
normalized message, so a question accepted with that key fails with
`idempotency_conflict`.

When a retry-key lookup fails, the operation stops before writing a new
message at that step. The daemon logs the read error locally and reports
`idempotency_unavailable` without a local path. This applies to ordinary
sends, Mail, replies, file sends, upload preflight, `tracked_send` and local
cross-group sends. The lookup requires a nonblank `client_id`, which `tracked_send` derives
from its own retry key. If the send step fails after the task step succeeds,
`tracked_send` keeps the task and returns `partial_failure` with `message_error`.
If the source message is already recorded and checking its destination copy
fails, the source stands and delivery is unconfirmed. A deleted Group holds
no copy. This rule covers reported read failures. Ordinary reads may skip
malformed records, and a segment omitted during file discovery may go
undetected. Use keys without leading or trailing whitespace. Ordinary sends
can store that whitespace even though the lookup trims it, so the same
input can miss an earlier record or match a different key.

#### `ledger_search`

Read events from one Group without delivering messages or creating runtime work.

```ts
{
  group_id: string
  kind?: "all" | "chat" | "notify" | "messages" // default all
  q?: string                     // keyword terms over displayed text; default empty
  task_id?: string               // a task ID in T<number> format
  include_task_replies?: boolean // include visible descendants of task messages
  by?: string                    // exact event.by filter; empty means unrestricted
  by_any?: string[]              // OR of concrete event.by identities; empty/omitted means unrestricted
  has_attachments?: boolean      // true: only chat.message events with a nonempty data.attachments array
  to?: string                    // exact member of event.data.to
  since_ts?: string              // inclusive RFC3339 lower bound on event.ts
  until_ts?: string              // inclusive RFC3339 upper bound on event.ts
  before?: string                // exclusive ledger event ID
  after?: string                 // exclusive ledger event ID
  limit?: number                 // default 50, clamped to 1..200
  with_read_status?: boolean
  with_obligation_status?: boolean
}
```

Result: `{ events: CCCSEventV1[], count: number, has_more: boolean, include_task_replies?: true }`.
`kind` selects event kinds before any other filter: `chat` is `chat.message`,
`notify` is `system.notify`, `messages` is both of those, and `all` is every
event kind, including internal ones. `ledger_window` accepts the same values;
`ledger_tail` rejects `messages` with `invalid_args`.
Filters combine with AND; `by_any` matches any identity in its set. Both sender
filters may be used together, in which case both must match. Entries in `by_any`
MUST be nonblank strings; invalid collections return `invalid_args`.
`has_attachments: true` keeps only `chat.message` events whose `data.attachments`
is a nonempty array, whatever the attachments' kind; `false`, `null` or an
omitted value is unrestricted, and any other value returns `invalid_args`.
`q` is split on Unicode whitespace into terms; a blank `q` is unrestricted.
Every term MUST occur, ignoring case, as a substring of the event's displayed
text: for `chat.message`, `data.text`, `data.insight`, each attachment's
`title` (or the last segment of its `path` when the title is blank), and each
`task_ref` entry's `task_id` and `title` in `data.refs`; for `system.notify`,
`data.kind`, `data.target_actor_id`, `data.title` and `data.message`. Other
event kinds have no displayed text and match only an unrestricted `q`. Field
names, envelope IDs, sender and recipient metadata, `data.quote_text` and any
field not listed here are not searched.
Recipient filtering matches a stored recipient identity; it does not expand roles or
selectors. Events without that recipient do not match. For the task filter, a
non-empty string in `data.src_group_id` or `data.src_instance_id`, or an
`event.by` starting with `group_bridge:`, identifies an inbound copy and
excludes it. Original messages with only destination fields are eligible.
The filter matches eligible chat messages with that exact structured
`task_ref` or the ID in the message's own `data.text`, ignoring ASCII case
for text. Text matches must be bounded by the start or end of the text or
by characters other than ASCII letters, digits and underscore.

With `include_task_replies: true`, `ledger_search` MUST require `kind: "chat"`
and a valid `task_id`. Active keyword, sender, recipient, attachment or time
filters are incompatible and return `invalid_args`. Cursors, page size and
status options still apply. A missing, null or false option keeps exact
matching. Other non-boolean values return `invalid_args`.

In this mode a page includes visible direct matches, the task's current
visible instructions and visible replies to either at any depth. An open
task waiting on the user can list ordinary messages to the user in this
Group in `user_instructions`. These messages count even when they predate
the task ID or the task has open dependencies. Each query uses the current
list. A replaced or cleared instruction can still match by the other rules.
Each step MUST follow `data.reply_to` to an earlier
chat message in this Group. Resolve parents across page boundaries before
applying the limit. A missing or hidden parent breaks the chain. A visible
message can still match directly. An inbound copy can join by replying
within the task's thread but cannot start a chain by naming a task. An ancestor
shown as context does not bring in replies from other branches.

For this option, exclude messages with `data.hidden` set to boolean true
unless a reference in `data.refs` has boolean `hidden: true` and its trimmed
`control_kind` or `title` is `slash_skill_dispatch`. Always exclude outgoing
delegation records whose text contains `[cccc-delegation:v1]` and whose
trimmed `src_group_id` is absent or empty and `dst_group_id` is nonempty.

Each page MUST return `include_task_replies: true` only when this mode was
applied, even on an empty page, and omit the field otherwise. Only a page
with that marker confirms task membership for an instruction or reply that
does not itself name the task. Older daemons can ignore unknown search arguments.

Timestamp bounds compare
instants (including offsets), not timestamp strings. Invalid or blank filter
values and a lower bound later than the upper bound return `invalid_args`.
Null or omitted filters are unrestricted. With a time bound, an event with an
unparseable timestamp does not match. These filters are also accepted as plain
HTTP query parameters by the ledger search endpoint.
Filtering precedes the page limit. Without `after`, return the latest matching
page before `before`; with `after`, return the earliest matching page after it.
Results retain ledger order and one cursor spans all selected senders. Cursor IDs
need not match the sender filter. An unknown cursor returns `event_not_found`.
For HTTP `GET /api/v1/groups/{group_id}/ledger/search`, `by_any` is a JSON-encoded
array query parameter. Existing single-sender `by` queries retain their semantics.

With `with_obligation_status`, `ledger_search`, `ledger_tail` and
`ledger_window` decorate each event with the fields `ledger_statuses` reports
for it, prefixed with `_` (`_obligation_status`, `_user_request`, and others).

`ledger_search`, `ledger_tail`, `ledger_window`, `ledger_statuses`,
`user_reply_requests`, `message_pins_list` and `message_pins_set` accept
`restrict_browser_delivery_details` (boolean, default `false`). With this flag,
browser delivery events and status projections preserve state and correlation
fields while returning only recognized submission evidence codes. Browser
runtime receipts omit the diagnostic `reason` and their status rows omit
`delivery_reason`. The Web derives this flag from the current reader and
listener mode, overriding any client-supplied value. Group visitors and all
exhibit readers use the restricted projection. For non-browser receipts whose
`delivery_reason` survives the restriction, the daemon sets
`browser_delivery_details_restricted: true` on that status row. On restricted
reads, the Web consumes this marker, omits unverified reason text from older
daemons, and applies the same event and status projection. The flag changes
only returned details. Event IDs, user content, delivery state and the ledger
remain intact.

For a `request_reply` message that gives the user an obligation,
`ledger_statuses` adds:

```ts
user_request: {
  question: "valid" | "none" | "unavailable" // CCCS §6.4 reading rule
  requester: "available" | "unavailable" | "unknown" | "unsupported"
  reply_event_id?: string     // the reply that closed the user's request
  reply_by?: "user" | "svc:chet" // that reply's recorded author
  cancel_reason?: "requester_removed" // the winning cancel was recorded by the daemon on removal
  reply_route?: "composer"    // with "unsupported": answer with an ordinary reply
}
```

Whether the request is open remains `obligation_status.user`.

Each recipient in `obligation_status` carries `delivery_state` and may include
`delivery_reason` and `delivery_reason_code`. These are the `state`, `reason` and
`reason_code` of that recipient's latest `runtime.delivery`. The reason is
unlocalized daemon diagnostic text. The code is an optional stable value
defined by the daemon for the cause of a failed or ambiguous delivery
(CCCS §6.5). A later receipt without a code clears it.

For an accepted delivery, `delivery_evidence` is the recognized evidence from
that same receipt (CCCS §6.5). Retained and historical receipts without this
field keep generic acceptance.

`waiting_reason` is an optional read-time observation. For a local recipient
whose message has no receipt yet, or whose latest receipt is explicitly
`failed` with `retryable: true`, it reports the first applicable reason in the
following order.
`group_paused`, `group_stopped`, `member_disabled`, `runtime_switch`, then
`not_submitted` for the retryable receipt. It is omitted for ordinary Mail
without a delivery attempt, Mail the recipient has already read, closed reply
requests, and other receipt states or failures without `retryable: true`.
Reading a status does not schedule or retry
delivery.

For a `chat.message` with a ChatGPT Web Model browser-delivery observation,
`ledger_statuses` projects the latest matching `web_model.browser_delivery.*`
record in ledger order: one that lists the message in `data.event_ids` (or in
`data.trigger_event_id` when that list is empty):

```ts
web_model_delivery_status: {
  state: "submitting" | "submitted" | "bound" | "pending" | "ambiguous" | "failed"
  actor_id: string
  delivery_id: string          // the browser batch
  updated_at: string           // that record's event.ts
  detail: string               // reason first for ambiguous and failed, evidence first otherwise; may be empty
  submission_evidence?: string // the record's browser evidence, such as composer_occupied
  recovery_closed?: true       // ambiguous only; see below
}
```

`recovery_closed` marks an ambiguous batch that the member's saved browser
target has moved past: the target resolved it after review, has since recorded
a draft block or a failure under the same batch, or has moved on to a later
batch. The batch stays unverified, but nothing is left to check and resume.
Without a saved target or batch to compare, the field is absent.

The projection leaves out the record's provider, target and conversation
addresses, and omits reason or evidence text containing `://`.
Reading it changes nothing; whether a reader may check or resume the batch is
decided by the browser recovery operations, not by this field. Queries with
`with_obligation_status` decorate the message with `_web_model_delivery_status`.

`cccc ledger search --with-obligation-status` exposes this projection on its
matching messages.

#### `message_pins_list`

Return the Group's shared Web message pins without delivering messages or
changing the ledger. This is a user operation: `by` may be omitted or `user`;
an Actor or another value is rejected with `permission_denied`.

```ts
{
  group_id: string
  by?: "user"
  detail?: "ids" | "full" // default full
}
```

Result:
```ts
{
  pins: Array<{
    event_id: string
    pinned_at: string
    event?: CCCSEventV1 | null // included for full only
  }>
}
```

Existing messages are ordered by ledger position. Unavailable messages remain
in the list after the existing ones, in the order they were pinned, with
`event: null` in full detail. Full events include the same read and obligation
status decorations as `ledger_search` with both status flags enabled. `ids`
omits the event and its status fields. Invalid detail returns `invalid_args`;
an unreadable pin state fails instead of silently resetting the list.

#### `message_pins_set`

Set the desired pin state for a message; this is not a toggle. The same user
restriction, detail parameter, result shape and ordering as `message_pins_list`
apply. Pins are stored in Group state, not as ledger events. Authorized Web
users with access to that Group share the list. Exhibit Web and Actor ports do
not expose it.

```ts
{
  group_id: string
  event_id: string
  pinned: boolean
  by?: "user"
  detail?: "ids" | "full" // default full
}
```

Adding a pin requires a `chat.message` in the same Group; an unavailable or
non-message target returns `pin_target_not_found`. A Group can hold at most 100
pins; adding another returns `pin_limit_reached` without removing existing pins.
Repeating the requested state succeeds without changing `pinned_at`. An
unavailable target can still be unpinned. Writes are serialized per Group and
exclude concurrent reads. A failed projection does not change the stored list.
On the Web, `GET /api/v1/groups/{group_id}/pins` lists pins and `POST` to the
same path accepts `{ event_id, pinned }`; either accepts `detail=ids` as a query
parameter.
Web clients reload the state when entering a Group or returning to a visible
page, so two continuously visible clients do not promise immediate updates.

#### `quick_reply_templates_get`

Return one person's ordered quick replies. This is a user operation: `by` may
be omitted or `user`; an Actor, `system` or another value is rejected with
`permission_denied`. The owner is `caller_id`, which the Web port sets to the
signed-in access identity's `user_id` (`local` for the loopback administrator);
a request without `caller_id` reads the `local` list. Replies are global to the
instance, not per Group.

```ts
{
  by?: "user"
  caller_id?: string
}
```

Result:
```ts
{
  replies: Array<
    { builtin: "proceed" | "why" | "rethink" | "choices", name?: string, text?: string }
    | { id: string, name: string, text: string }
  > // complete display order; defaults and personal replies may be interleaved
  revision: number // 0 before the first save
  updated_at: string // empty before the first save
  limit: number // 24, including default replies
}
```

A default's `builtin` identifies its original content in the Web. An absent
`name` or `text` uses that field's default in the interface language; a present
field is the person's override, never translated. A personal reply's `name`
and `text` are always returned as written. Names and texts from the default
catalog are not stored or translated by the daemon.

Before a person's first save, the list contains the four unmodified defaults in
this order: `proceed`, `why`, `rethink`, `choices`. An explicitly saved empty list
stays empty. Reads never create or rewrite the file. Earlier saved records
without an explicit order retain their visible defaults first and personal
replies in their original order, including any overrides and hidden defaults.
An unreadable store returns `quick_reply_templates_invalid` instead of an empty
list.

#### `quick_reply_templates_set`

Replace the caller's complete visible list, in array order. The same user
restriction and owner rules as `quick_reply_templates_get` apply, and the result
has the same shape.

```ts
{
  by?: "user"
  caller_id?: string
  if_revision: number // the revision last read
  replies: Array<
    { builtin: "proceed" | "why" | "rethink" | "choices", name?: string, text?: string }
    | { id?: string, name: string, text: string }
  >
}
```

- `if_revision` is required. When the stored revision differs, the call fails
  with `quick_reply_templates_conflict` and `details.revision`, so a save from
  another browser is reported instead of overwritten.
- `replies` is required and must be an array. `[]` removes every reply; a missing
  value or `null` returns `invalid_args`, not an empty list. The request no longer
  uses separate `templates` and `builtins` fields.
- Each default kind may occur once. Personal IDs must be unique. There are at
  most 24 visible replies in total; removing a default frees a place for another
  reply. The array order is used in Settings, the message menu and the composer.
- A default accepts only `builtin`, `name` and `text`; a personal reply accepts
  only `id`, `name` and `text`. Unknown fields, mixed identities, unknown default
  kinds, wrong types and explicit `null` fields return `invalid_args`.
- A name is trimmed and is 1–40 Unicode code points on one line. A text is stored
  and returned exactly as written, including line breaks and indentation; it is
  at most 10,000 code points, counted as stored, and not only white space. These
  rules apply to a default's present overrides as well as personal replies.
  A personal `id` is 1–64 ASCII letters, digits, `_` or `-`; a missing `id` is
  generated. Any violation refuses the entire save and changes nothing.
- Leaving out a default removes it from the visible list while preserving its
  earlier stored overrides privately. A present default replaces its overrides
  with the optional `name` and `text` in that entry. Keeping only `{ builtin }`
  restores that one entry to its defaults without moving it; appending such an
  entry adds a removed default back at the end, without changing other replies.
  A personal reply absent from the array is deleted.
- Saving an identical list returns the current revision unchanged and does not
  rewrite the file merely to add an explicit order. Any changed save, including
  removing every reply, advances the revision by one.
- An unreadable store returns `quick_reply_templates_invalid` and is not written
  over, including when the invalid record belongs to another identity.

On the Web, `GET /api/v1/quick-reply-templates` reads the signed-in identity's
list and `PUT` to the same path accepts `{ if_revision, replies }`. Every
authorized Web identity, administrator or not, reaches only its own list;
Exhibit Web and Actor ports do not expose it. A message's quick reply menu sends
one entry's text immediately without touching the composer's draft, attachments
or reply target. The composer's template button inserts the text at the
remembered caret, replacing a selection as typing would, and leaves the rest of
the draft in place. Both use the same saved order, with neither a fixed default
section nor separate quotas. Each reads the list again when opened and shows
the result once that read succeeds; a failed refresh keeps the last valid list.
Until a first read succeeds, neither offers defaults in place of unknown saved
replies or removals.


#### `send`

Append a `chat.message` event. `message_mode` is required and is the only
chat-delivery selector.

Args (core):
```ts
{
  group_id: string
  text: string
  by?: string
  to?: string[]                 // empty/omitted materializes group default_send_to
  message_mode: "send" | "request_reply" | "mail"
  path?: string                 // optional filesystem path; sets the event's scope_key once checked against the Group's scopes. scope_key is not an argument
  format?: "plain" | "markdown" // default "plain"
  reply_to?: string             // replied-to event_id
  quote_text?: string           // display hint
  client_id?: string            // idempotency key
  suggested_user_message?: string // a next message the Web composer may offer the user; never sent automatically
  attachments?: unknown[]       // attachment refs (implementation-defined)
  refs?: ReferenceV1[]          // structured message refs, e.g. presentation_ref/task_ref
  insight?: string              // optional provisional sender perspective; max 1200 characters
  require_peer_insight?: boolean // profile gate; default false
  src_group_id?: string         // relay provenance (both required if either is set)
  src_event_id?: string
  dst_group_id?: string         // optional "send record" metadata (source messages)
  dst_to?: string[]
  dst_message_mode?: "send" | "request_reply" | "mail"
  question?: {                  // a choice for the user; see CCCS §6.4
    v: 1
    prompt: string
    options?: { label: string; consequence?: string }[] // none, or 2-4; ids are assigned A, B, C, D
    recommended?: { option_id: "A" | "B" | "C" | "D"; reason: string }
  }
}
```

Result:
```ts
{
  event: CCCSEventV1 // kind="chat.message"
  message_mode: "send" | "request_reply" | "mail"
  mail_recipient_advisories?: {  // new local Mail only; see below
    actor_id: string
    reasons: ("disabled" | "group_paused" | "group_stopped" | "not_running")[]
  }[]
  mail_advisory?: string         // fixed note, present with mail_recipient_advisories
  send_recipient_advisories?: {  // new Send or request_reply from an agent; see below
    actor_id: string
    reasons: ("disabled" | "group_paused" | "group_stopped" | "native_host_exited" | "native_session_ended" | "device_access_ended")[]
  }[]
  send_advisory?: string         // fixed note per kind of reason, present with send_recipient_advisories
}
```

When validating a nonblank message `path`, the daemon compares its canonical
location with the canonical roots of attached projects. If several roots
contain the path, the deepest one determines `scope_key`, regardless of
attachment order. A running managed caller's verified launch root still takes
precedence for paths within it. A path outside all applicable roots fails with
`scope_not_attached`.

When `dst_group_id` is validated, null or a blank string counts as absent;
another non-string value fails with `invalid_args`. An already accepted ordinary
send can be returned by its `client_id` lookup before this validation.

With `question`, the message MUST use `message_mode="request_reply"`, address
`user` alone after recipient normalization, come from a sender other than
`user`, and have no destination Group, so that it is always one the user's
open requests list (`user_reply_requests`). The daemon assigns option ids in
order, keeps `text` as the question's `context`, stores the question and
replaces `text` with the text generated from it (CCCS §6.4), all before any
other validation or write. An invalid question fails with `invalid_question`
and `details: { field, limit?, actual? }`, where limits count Unicode scalar
values. A non-null `answer` is never accepted from `send` arguments
(`invalid_args`); a null `question` or `answer` counts as absent.
A `client_id` on a question is checked after the mode, audience and other
normalization above, so a retry that a question cannot have still fails as
such. It replays an earlier message from the same sender only when the
normalized message is the same, apart from the sender's title, runtime and
avatar recorded with it; any other message under that `client_id` fails with
`idempotency_conflict`. The lookup requires every stored record to read as a
complete event (see `user_reply_requests`), and a lookup that cannot complete
fails with `idempotency_unavailable` instead of creating a second question.
For a question with source files, see the `send_files` rules for replaying
the original upload.

`send` and `request_reply` preflight the concrete runtime audience, append the
message, and then attempt prompt delivery. `mail` appends only; it MUST NOT wake,
steer, queue, open a browser, or write to a runtime input. `request_reply` MUST
resolve to explicit concrete recipients and rejects broadcast selectors. In the
Rust implementation, omitted recipients and `@foreman` resolve to the current
enabled Foreman actor ID before this validation. New daemon callers MUST send
`message_mode`; missing or old `priority`,
`reply_required`, or `requires_ack` fields fail validation.
After aliases and selectors are normalized, one message MUST address either the
human user or one or more agents, never both. `mail` is valid only for agent
recipients. Mixed audiences fail with `mixed_recipient_kinds`; Mail addressed to
the user fails with `mail_requires_actor_recipient`. Validation occurs before
the message, blobs, delivery claims, or other side effects are written.
The immediate response confirms ledger acceptance and echoes the canonical mode;
it is not transport evidence. Per-recipient delivery truth is reported only by
daemon-authored `runtime.delivery` events and the corresponding status queries.

After a new local `mail` is appended, its result MAY list, in
`mail_recipient_advisories`, explicitly addressed recipients in one of the
following states as read at that moment. Reasons are `disabled`, `group_paused` and
`group_stopped`; when none applies, `not_running` means the daemon's status
check reported a recipient whose process CCCC manages as not running.
`mail_advisory` then states that writing Mail does not start an Actor or resume
a Group, and that Send, or `message_deliver` for this Mail, can request delivery
to an enabled Actor in an active Group. The check only reads state; it starts, resumes and delivers
nothing. A result without these fields does not mean that every recipient will
read the Mail. These are never reported: Mail to a broadcast selector, whether a
native session, a Web Model or another runtime without a CCCC-managed process
is running, cross-Group and Connect Mail, and a replay by `client_id`. A local
Mail `reply` reports the same way.

A new local Send or `request_reply` from an agent reports the same way in
`send_recipient_advisories`. For `disabled`, `group_paused` and `group_stopped`,
a message from an agent enables no disabled Actor and resumes no paused or
stopped Group, so no delivery is attempted and no `runtime.delivery` appears.
When none of those applies, `native_host_exited` names a native Codex member
whose session is registered on this computer and whose recorded host process
has positively exited, as read from that registration when the message is
sent. `native_session_ended` names a native Codex member on this computer
whose last registration was retired by a matching lifecycle End (the
`session_ended` recovery state); CCCC attempts no delivery to it until the
same conversation registers again, and the reason does not say whether a
Codex window shows that conversation. Neither reason changes delivery: the
message takes the usual delivery path, and `runtime.delivery` reports its
outcome. These two are not reported for other native runtimes or device sources, for
a registration retired because its integration was disabled, while the
integration is disabled or the source's CCCC access is removed, or when the
registration or the integration or access state is unreadable. An unreadable or
inconclusive host process check cannot produce `native_host_exited`.
`device_access_ended` names a member bound to a session on a paired device
whose grant, as readable persisted device state shows, was revoked, replaced or
removed (the `device_access_ended` recovery state). It does not change delivery
either: the message takes the usual delivery path and `runtime.delivery`
reports its outcome. It does not say whether the device, a newer pairing of it,
or its session is running, and it is not reported for a temporary disconnect, a
source that is only unavailable, or unreadable device state.
`send_advisory` covers only the
kinds of reason present. An enabled Actor whose process CCCC manages is not
listed when it is not running, because delivery starts it. A message from the
user gets neither field, and a result without them does not mean that every
recipient will receive the message.

Every daemon-rendered `chat.message` handed to an actor runtime MUST expose the
current ledger identity before the message body:

```text
[cccc] <sender> → <recipients> [event_id=<current_event_id> sent=<ledger_time>]: <body>
[cccc] <sender> → <recipients> (reply:<short_parent_id>) [event_id=<current_event_id> sent=<ledger_time>]: <body>
[cccc] <sender> → <recipients> [event_id=<current_event_id> sent=<ledger_time> reply_required]: <body>
```

`sent` is the event's original `ts` as recorded in the ledger, in RFC 3339 UTC
truncated to whole seconds (for example `2026-10-28T01:45:03Z`). It is not the
handoff or presentation time: a runtime can present accepted input much later,
for example when a native queue holds it until the current turn ends, and the
marker lets the actor recognize an old instruction without a history lookup. An unreadable
`ts` omits the marker. A delivered `system.notify` line carries the same value
as `[cccc] SYSTEM (<kind>) [sent=<ledger_time>]: <body>`.

`event_id` is the target an actor passes to `cccc_message_reply` when answering
the delivered message. A reply MAY expose its parent as the existing short
`(reply:<id>)` correlation hint; it MUST NOT repeat the full parent `reply_to`
in the runtime envelope. The ledger remains authoritative for the full parent
identity and canonical `message_mode`. Ordinary `send` and delivered `mail`
messages need no mode label because the label does not change the receiver's
next action. A `request_reply` message MUST add the actionable
`reply_required` marker in the same metadata block unless the recipient's
reply obligation is known to be closed at rendering time. For that recipient
a reply or cancellation MUST omit the marker, including on an exact history
read. Another recipient's reply does not close this obligation. Unknown
status and the sender's own history retain the original marker. This does
not retract the message, rewrite its mode or change previously rendered input.
Implementations MUST use
the same envelope in native-terminal, structured, and Web Model delivery. The metadata MUST
remain in the existing first header line so adding it does not turn a one-line
message into multiple runtime input lines. It does not add or mutate ledger
fields, and the `event_id` metadata is not required for `system.notify`.
Every delivered batch containing one or more `chat.message` events MUST append
one concise instruction telling the actor to call `cccc_message_reply` with its
`event_id` argument set to the target message's current `event_id`. The
instruction MUST reserve
`cccc_message_send` for a new message and MUST appear only once per batch.

Native MCP adapters MUST preserve a failed daemon operation's `error.code`,
`error.message`, and non-empty `error.details` in the tool result's
`structuredContent.error`; flattening the daemon error into text is not
conforming. MCP results MUST preserve the operation's factual receipt and error
fields. They MAY add the passive `mail_pending` summary, but MUST NOT append
instructions to take over, reframe, or review unrelated work. General collaboration
guidance belongs in the configured runtime instructions.

For `cccc_message_send` and `cccc_message_reply`, the MCP result MUST include
a top-level `continuation` string when the accepted event is a Group member's
ordinary `send` directly to `user` alone in the same Group. This includes
inferred reply recipients and successful replays. The reminder asks the sender
to consider the user's outstanding goal and continue useful authorized work.
It grants no authority and does not require another message. Determine eligibility
from the accepted event, including its sender snapshot and routing metadata.
Cross-Group copies and relays, requests for a reply, answers on behalf of the
user, errors and partial failures MUST NOT carry the reminder. It appears only
in the MCP receipt, never in the daemon result, ledger or delivered message.

The MCP receipt of every accepted chat message, including file messages, direct
session messages, queued Connect messages and successful replays, MUST also
include a short top-level `style` string that repeats the configured chat style.
Errors and partial failures MUST NOT carry it. It is a writing reminder: it says
nothing about delivery, grants no authority and never enters the ledger.

A peer-insight validation error MUST retain `delivery_state="not_sent"` and
`new_side_effects=false`, with a concise explanation of the missing field.

For MCP results from `cccc_message_send`, `cccc_message_reply`,
`cccc_tracked_send` and `cccc_file_send`, including composite partial-failure
receipts, the MCP port MAY project message events by omitting
only `data.text` or `data.insight` whose complete string exactly equals the
corresponding field explicitly supplied in this call. A value MUST remain if the
input is absent or non-string, or if the stored value differs, including when
the daemon expands or normalizes it. For the checked file input below, the
exact text loaded by the MCP port is the input to this comparison. The port
MUST list each omitted field in `mcp_omitted_fields`, an object mapping the
event's result path (for example `event` or `result.source_event`) to an array
of field names (`text`, `insight`). Only the documented message event locations
are projected; this does not recursively alter errors, task details, questions,
attachments, receipts or other data. `content` and `structuredContent` MUST
describe the same projection. This is an MCP response projection only: the
daemon result, ledger and delivery remain complete and unchanged.

On a new local `cccc_message_send` from a member to `user` in Send mode,
`reviewed_body: {path, sha256}` can supply the body in place of `text`. It uses
the caller's existing scoped file-read permission. Remote native gateways
MUST refuse it before forwarding a request or reading a path. The MCP port
reads the complete UTF-8 file once, checks its SHA256, then sends those same
bytes as ordinary `text`. A read or digest failure produces no Send request.
The port verifies the actual returned event, including on a replay, before it
reports success or projects out the body. A key that replays a different
body, recipient or send shape returns `idempotency_conflict` with the known
event ID. An unexpected first-write receipt returns `reviewed_body_unconfirmed`
with the event ID when available. The file input and digest stay in the MCP
port. Send authority and idempotency otherwise use the existing operation.

The MCP file surface separates read permission from message delivery:
`cccc_file(action="read"|"info"|"blob_path", rel_path=...)` is read-only and
MUST reject `action="send"` without writing blobs, messages or delivery work.
`cccc_file_send(path=..., ...)` sends through the existing `send_files` or
`connect_send_files` operation and retains its audience, sender, peer-insight,
path-scope and idempotency rules. When the caller omits `mode`,
`cccc_message_send` and `cccc_file_send` use one default: `send` when a
recipient is the user, who has no Inbox, or when the caller is a native
session; `mail` otherwise. A `to` list with a member that is not a string is
rejected before the default is chosen. The shared schema therefore declares no
fixed `mode` default; the native profile declares `send`. An explicit
`mode="mail"` for the user is still rejected, and an explicit mode is never
replaced. `cccc_file_send` parses `mode` as `cccc_message_send` does and
rejects `paths`, naming `path`, which takes a list. Tool annotations describe the complete exposed
action set; a mixed read/write tool MUST NOT be labelled read-only.


#### `message_upload_preflight`

Validate a Web-owned staged upload before its temporary files are committed to
the group blob store. This operation is side-effect free and exists so both Web
implementations use the selected daemon's canonical send and reply
rules rather than reimplementing message policy in the HTTP port.

Args for `send`, `reply` and `send_cross_group`:
```ts
{
  operation: "send" | "reply" | "send_cross_group"
  group_id: string
  dst_group_id?: string         // required when operation="send_cross_group"
  text?: string
  by?: string
  to?: string[]
  message_mode: "send" | "request_reply" | "mail"
  reply_to?: string             // required when operation="reply"
  path?: string
  client_id?: string
  refs?: ReferenceV1[]
  insight?: string
  require_peer_insight?: boolean
  has_attachments: boolean      // temporary upload parts exist; no blob refs yet
  // ...and any other argument the named operation accepts
}
```

Args for `answer` (the `reply_request_answer` arguments; no `message_mode`):
```ts
{
  operation: "answer"
  group_id: string
  source_event_id: string
  by?: "user"
  client_id: string
  answer: { v: 1; option_id: string } | { v: 1; text: string }
        | { v: 2; option_id: string; note: string }
  has_attachments: boolean
  attachments?: { path: string; title: string }[]   // identities the staged files will have
}
```

Result:
```ts
{ ready: true }
// or, for send/reply/answer when client_id already identifies an accepted message:
{
  ready: false
  duplicate: true
  result: { event: CCCSEventV1; message_mode: "send" | "request_reply" | "mail" }
}
```

The operation MUST perform the deterministic validation used by the eventual
`send`, `reply`, or `send_cross_group`, including mode, audience, target, scope,
Insight, and content, without waking actors, changing group state, writing the
ledger, storing blobs, or starting delivery. `send` and `reply` additionally
look up the retry key before an upload is committed. A matching completed
operation MUST return a duplicate result. For `reply`, preflight MUST apply
the same parent check as the reply operation before returning a duplicate.
`send_cross_group` returns a duplicate only when the destination copy
exists. If an accepted cross-group send or reply lacks
that copy, preflight checks the recorded recipients in `dst_to`. A missing
recipient fails with `invalid_recipient`. When `dst_reply_to` identifies the
destination parent, a recorded recipient named by that parent who was
removed and added again also fails with `invalid_recipient`.
On success preflight returns `ready: true` so the commit can
complete delivery. A `reply` routed back to a local
cross-group origin is validated as that cross-group send. Connect reply uploads use the canonical reply authorization. The HTTP port MUST discard its staged files on rejection
or duplicate replay. The eventual operation MUST validate again at the commit
boundary; preflight is not a reservation.
For a cross-group duplicate, `result` is the underlying cross-group send or
reply receipt, including its source and destination ledger events.
For `operation: "answer"`, the arguments are those of `reply_request_answer`
plus `has_attachments` and `attachments`, here the identities `{ path, title }`
the staged files will have (`path` is `state/blobs/<sha256>` of the staged
bytes); any other argument is refused (`invalid_args`). The operation runs the
answer's checks up to the write, including the `client_id` replay comparison
against these identities, and the recipient checks of an ordinary reply; it
never resolves the identities' paths. A replayed answer returns the duplicate
result above.

#### `send_files`

Store one or more files from the group's active scope in the group blob store,
then append one `chat.message` carrying those files as attachments. This is the
daemon-owned upload boundary for SDK clients; callers MUST NOT write directly
to `state/blobs/` or manufacture attachment records.
With `dst_group_id`, send those files to another Group on this instance through
the existing `send_cross_group` path. CCCC Connect uses `connect_send_files`
instead; `dst_instance_id` is not a selector for this operation. Null or blank
`dst_group_id` is treated as absent; validation and duplicate handling follow
the rules for `send` above.

Args:
```ts
{
  group_id: string
  dst_group_id?: string         // another local Group; omitted means same-Group send
  paths: string[]               // absolute, or relative to the caller's effective workspace
  text?: string                 // context with a question, otherwise defaults to a file notice
  question?: {                  // same inputs as send, local member to user only
    v: 1
    prompt: string
    options?: { label: string; consequence?: string }[]
    recommended?: { option_id: "A" | "B" | "C" | "D"; reason: string }
  }
  by?: string
  to?: string[]
  message_mode: "send" | "request_reply" | "mail"
  insight?: string
  client_id?: string
  path?: string                 // accepted but ignored
  refs?: ReferenceV1[]
  format?: "plain" | "markdown"
  suggested_user_message?: string
  require_peer_insight?: boolean // profile gate; default false
}
```

For a same-Group send, the daemon uses the caller's effective workspace root
as the message path, even if a file in `paths` is inside a nested project.
The message follows the scope rules for `send`. A cross-Group file message
does not carry that path to the destination.

A local member MAY include a `question` under the same rules as `send`.
The daemon MUST check the question, sender, audience, mode and retry key
before reading the source files. The question supplies the message text
even when no context was given. The question and its attachments share
one event and one request for an answer.

Every file in `paths` MUST resolve to a regular file beneath the authenticated
caller's effective workspace, using the same projection as local tools. A
running managed caller MAY send from its own verified launch root after
detach or a same-key rebind. The source event retains that launch scope
attribution. This exception MUST NOT expand another caller's root or
destination-only scope validation.
All paths are validated and read before any message is appended. The resulting
event uses the selected `message_mode` recipient, permission, and delivery rules.
For a question, compare the normalized message as for `send`, using the
original nonempty attachment list in place of `paths`. A different question,
context or workspace, or a previous message without files, conflicts. A retry
returns the original event even if a source file changed or disappeared.
Use a new `client_id` to send different files.
For other file sends, if `client_id` already identifies an accepted message,
the daemon MUST return that message before reading or storing new source content.
After source paths have been validated and read, deterministic normal-send validation (including
message mode, recipients, and required peer insight) MUST succeed before any new
blob is stored. A request rejected by that preflight MUST NOT add a blob or
ledger event.
For a cross-group send, the combined files MUST fit the 100 MiB cross-group
limit. Destination and recipient preflight precedes source reads and blob
storage. Source file paths do not select a destination workspace. An accepted
retry MUST use the saved source record without rereading source files; if the
destination copy is missing, it completes that copy rather than returning a
premature duplicate. The receipt is the `send_cross_group` receipt, whose
`event`/`dst_event` belongs to the destination Group and `source_event`/`src_event`
is the source audit record. Without `dst_group_id`, the result below is unchanged.
The MCP `cccc_file_send` tool takes one `path` or a list of up to 10 and sends
them as `paths` in one request. The tool checks only each path's form: relative
to the caller's effective workspace, without `..`, and not a stored blob. For a
new send, the daemon resolves each path, links included, and rejects a file
outside that workspace before storing anything; any path that fails either
check sends nothing. An accepted retry returns its receipt without rereading
the files.

For a question, the MCP entry point is `cccc_message_send` with
`question_files`, an array of 1–10 paths. The tool also accepts one path
as a string and treats null or an empty array as absent. It requires the same file access
and path checks as `cccc_file_send`, uses `send_files` and returns the usual
`cccc_message_send` receipt. The MCP `cccc_file_send` tool itself does not
accept a question. A remote native session cannot transfer local files.

Result:
```ts
{
  event: CCCSEventV1 // kind="chat.message", data.attachments contains stored blobs
  message_mode: "send" | "request_reply" | "mail"
}
```

Web resolves stored message attachments through
`GET /api/v1/groups/{group_id}/blobs/{blob_name}`. The endpoint supports HEAD and
byte ranges (206/416), streams rather than buffers the whole file, and rechecks
Group access for each request, including conditional cache reads. Responses use
`Cache-Control: private, no-cache`. A supplied `If-Range` returns the full current
representation. `download=true` adds a safe attachment filename; otherwise inert
image, video and PDF types are detected from the stored bytes, not trusted filename
extensions. A PDF is served inline under the same CSP as workspace PDFs, without a
sandbox, so the browser's own viewer can show it. Unrecognized content remains
`application/octet-stream` (plain text may use its display filename).

#### `reply`

Append a `chat.message` with `reply_to` and, when allowed, `quote_text`. Connect
replies derive the qualified destination and participant from the original local
event, as specified in [CCCC_CONNECT_V1.md](CCCC_CONNECT_V1.md). Historical
manual Bridge routes are rejected; their provenance sender is never a local
recipient token.

A reply from an agent carries `quote_text` only when its author and every member
it reaches can read the parent with `message_history`. `@foreman` and `@peers`
count as every member, because the role can pass to another member who then
reads the reply. Otherwise the reply is stored without `quote_text`. Chet has
the user's authority: a reply from Chet is checked only for the members it
reaches, and a reply to Chet is not checked for Chet. The same rules apply to a
`send` with `reply_to` and to the copy a cross-Group reply writes. A reply by
the user in the same Group keeps its quote.

When a new local reply addresses a concrete Actor ID from the parent event's
`by` or `data.to`, that ID must still belong to a visible Group member.
An absent ID fails the entire request with `invalid_recipient`, even if
another member has that display name. The same rule applies to an ID written
as `@<id>`, a local `send` with `reply_to` and both operations' upload
preflight. Selectors and unrelated explicit recipients keep their usual
meaning. A retry of an accepted local reply to the same parent returns the
recorded event as before.

Args:
```ts
{
  group_id: string
  reply_to: string
  text?: string                  // required for an ordinary text reply
  answer?: ReplyAnswerV1 | ReplyAnswerV2 // unattended Chet answer only
  by?: string
  to?: string[]                 // local: original sender; Connect: original remote participant
  message_mode?: "send" | "mail" // default: "send"
  attachments?: unknown[]
  refs?: ReferenceV1[]
  format?: "plain" | "markdown"
  quote_text?: string
  client_id?: string
  suggested_user_message?: string
  insight?: string
  require_peer_insight?: boolean // profile gate; default false
}
```

When `by` is one of the Group's Actors, a `reply_to` that matches no event
exactly resolves as a short ID with the same rules as an exact read in
`message_history`, including `event_id_ambiguous`. The daemon replaces it with
the full ID before any idempotency check, routing decision or ledger write, so
`reply_to`, `dst_reply_to` and a retry's comparison always use full IDs. Other
callers must pass the full ID.

For an ordinary `reply` and its upload preflight, if the same sender in this
Group already used `client_id` for a non-Connect chat message, its recorded
`reply_to` MUST match the requested parent. A different or absent recorded
parent MUST fail with `idempotency_conflict` before any write, even when the
new parent is a Connect message. On a mismatch with a message that stayed
in this Group, the daemon first checks that the requested parent exists
and returns `event_not_found` if it does not. A recorded local cross-group
reply keeps its earlier conflict check, including after partial delivery.
This check does not compare the body. Editing a reply to the same parent
under the same key does not send the edit. Use a new key for a new reply.
It does not change the rules for a stored Connect message or for a `send`
request that supplies `reply_to`.

`reply`, cross-Group `send_files`, `send_cross_group` and `connect_send` reject a non-null
`question` before any write. The user answers a question with
`reply_request_answer`. For an authenticated unattended Chet answer, `reply`
accepts `group_id`, `reply_to`, `client_id` and `answer`, using Send and the
host-supplied Chet origin. The daemon applies the same answer and requester
checks as `reply_request_answer`. It checks the current unattended period
before a new append and runs the idempotency check for `svc:chet`. An
identical accepted retry returns the earlier answer even after unattended
mode turns off. A member submitting `answer` through `reply` receives
`permission_denied`. A user reply with `answer` and no Chet origin receives
`invalid_args`, as do non-null answers on the file, cross-group and Connect
send paths.

For replies to a verified Chet answer on behalf of the user, a member's
default recipient is `user`. The user's default recipient is the original
requester (CCCS §6.4).

Local cross-group replies route qualified recipients back to the parent message's
source Group. Apply the same ID check there, using its copy of the parent.
When replying to the outgoing record via `send_cross_group`, check the
original `dst_to` against that destination Group. This check precedes copying
attachments or recording either side. An interrupted relay whose source
record already exists MUST retain its stored destination IDs. If one has
disappeared, refuse the missing copy with `invalid_recipient`. An already
delivered retry still returns both records.

Both ledger copies MUST reference their own Group's parent event:
`reply_to` in the caller's Group and `dst_reply_to` for the destination parent on
the source audit record. Retries reuse these persisted identities. Mixed local
and cross-group audiences, or another destination Group, are rejected before
writing either ledger. The parent check above applies before completing a
missing destination copy. Attachments follow the `send_cross_group` rules.
Invalid attachments MUST be rejected before recording the reply or settling
its reply obligation. A reply routes back only when the
origin Group's ledger holds the source event named by the parent's
`src_event_id` with `dst_group_id` equal to the replying Group; provenance
fields a caller wrote onto a local message grant no route
(`invalid_recipient`). When either ledger cannot be read for this check, the
reply fails with `io_error` before any write instead.
The returned `event` MUST be the caller's local event;
`dst_event` identifies the delivered copy. Dispatch ownership MUST cover both
Groups. For a routed reply, the daemon releases the source Group permit,
takes global write ownership and revalidates the route before writing.

Replies default to `message_mode="send"`. Callers MAY choose
`message_mode="mail"` when fulfilling the original reply obligation does not
justify immediately prompting the recipient. Both modes fulfill the original
reply obligation; `message_mode="request_reply"` is invalid for a reply and a
reply cannot create another generic reply obligation.
Mail replies are valid only when every reply recipient is an agent. A reply to
the human user MUST use Send. Replies also reject a recipient list that mixes
the human user with agents.

Result:
```ts
{
  event: CCCSEventV1 // kind="chat.message"
  message_mode: "send" | "mail"
}
```

#### `tracked_send`

For an open task waiting on the user without instructions, a new ordinary
message sent to the user alone supplies its own event ID as the instruction.
The second write uses the task revision from before the send. Its result is
`instructions_attached: true | false`. A lost race leaves the message sent
and does not overwrite the intervening edit. A replayed send does not reattach
anything. If a new wait lacks instructions and no attachment was attempted,
`task_warnings` follows the Context result rules. Both this operation and
`backlog_promote` return any such warnings at the top level of the result.

Create a durable task and send one linked visible delegation message. This is an
explicit composite write; the daemon MUST NOT infer it from arbitrary chat text.

Args:
```ts
{
  group_id: string
  title: string
  text: string
  by?: string
  to?: string[]
  outcome?: string
  checklist?: { text: string; status?: "pending" | "in_progress" | "done" | string }[]
  task_priority?: string        // task-domain priority; does not affect message delivery
  assignee?: string             // defaults from one concrete to actor when possible
  waiting_on?: "none" | "user" | "actor" | "external"
  handoff_to?: string
  notes?: string
  goal?: string
  status?: string
  task_type?: string
  blocked_by?: string[]
  idempotency_key?: string
  client_request_id?: string    // same as idempotency_key; the first nonblank one is used
  refs?: ReferenceV1[]
  path?: string
  format?: "plain" | "markdown"
  attachments?: unknown[]
  suggested_user_message?: string
  insight?: string
  require_peer_insight?: boolean // profile gate; default false
}
```

Result:
```ts
{
  task_id: string
  task_ref: ReferenceV1          // kind="task_ref"
  context_result?: {
    task: Record<string, unknown>
    version: string
    changes: Array<Record<string, unknown>>
    dry_run: false
    review_due: number | null
  } | null
  event?: CCCSEventV1            // present when message_sent=true
  event_id?: string
  message_mode?: "send"          // present on a new send, omitted on replay
  send_recipient_advisories?: { actor_id: string; reasons: string[] }[] // same reasons as send
  send_advisory?: string
  task_created: boolean
  message_sent: boolean
  partial_failure: boolean
  message_error?: { code: string; message: string; details: Record<string, unknown> }
  recovered_from_partial_failure?: boolean
  replayed?: boolean
}
```

Notes:
- The daemon appends the tracked task's `task_ref` to `chat.message.data.refs` after any caller-supplied references. That reference is the canonical link for `tracked_send`. A successful replay returns the original `event_id`, `task_id` and `task_ref`.
- The linked visible message always uses `message_mode="send"`; task lifecycle
  is the only completion authority for tracked work.
- `priority`, `message_priority`, and `reply_required` are rejected; callers use
  `task_priority` only for the task-domain field.
- If task creation fails, no message is sent.
- When `task_created=true`, `context_result.task` is the full task as stored
  by this write, including its revision and any resolved assignee. The receipt
  omits the Group snapshot. Callers that searched `context_result.context.tasks`
  should read `context_result.task` directly and use `task_list` for other tasks.
- If the linked `send` fails, the result MUST include `partial_failure=true`,
  `message_sent=false` and `message_error`. A newly created task remains in
  `context_result.task` even on this failure.
- When a retry reuses an existing task and attempts the linked send again,
  `context_result` is null. Only a successful send on that retry sets
  `recovered_from_partial_failure=true`. Other send attempts set it to false.
- Replaying an already accepted message returns `replayed=true` and omits
  both `context_result` and `recovered_from_partial_failure`.
- `message_sent=true` confirms ledger acceptance. A newly accepted message
  returns `send_recipient_advisories` and `send_advisory` exactly when and as
  the underlying `send` returns them. These fields are absent on replay.
  Use `runtime.delivery` for the delivery outcome.
- Successful retries SHOULD use `idempotency_key` / `client_request_id` to avoid duplicate task/message pairs.

#### `send_cross_group`

Cross-group send implemented as:
1) Write a source `chat.message` in the origin group as a local Send to `user`,
   with the actual remote `dst_group_id`, `dst_to`, and `dst_message_mode`
   metadata.
2) Write a forwarded `chat.message` in the destination group with `src_group_id` / `src_event_id` provenance.

Args:
```ts
{ group_id: string; dst_group_id: string; text?: string; attachments?: AttachmentRefV1[]; by?: string; to?: string[]; message_mode: "send" | "request_reply" | "mail"; insight?: string; require_peer_insight?: boolean; path?: string /* checked against the destination's scopes */; client_id?: string; refs?: ReferenceV1[]; format?: "plain" | "markdown"; suggested_user_message?: string; reply_to?: string; quote_text?: string }
```

Result:
```ts
{ src_event: CCCSEventV1; dst_event: CCCSEventV1 }
```

Notes:
- Local `user` / `system` principals and registered source actors, including
  peers, may send cross-group messages; unknown source actors are rejected. The
  foreman-only group administration permission does not apply to message delivery.
- A message `path` selects the deepest matching root attached to the destination
  Group. The sender's launch workspace in the source Group does not apply.
- Text or at least one attachment is required. Each attachment `path` MUST
  name a blob in the origin Group. The daemon hashes the stored bytes and
  verifies that their digest matches the blob name's digest prefix, then
  rejects a declared `sha256` or `bytes` that differs (`invalid_attachments`),
  and rejects more than 100 MiB in total (`attachment_too_large`). Records are
  rewritten from the stored bytes; `kind` is `image` exactly when `mime_type`
  is `image/*`.
- Verified blobs are placed in the destination Group under the same
  `state/blobs/` name before either ledger entry is written, so each copy reads
  its own Group's blob. Placement is idempotent and repeats on a relay retry.
  Existing entries MUST resolve within the destination blob store and match
  the verified source bytes; invalid entries are rejected before recording,
  not overwritten. Placement grants no read access to the origin Group.
- Connect sends use their qualified instance/Group destination and bounded
  attachment contract.
- Destination Group, recipient, message scope and attachment validation MUST precede the
  source append. Reusing an accepted `client_id` with a different
  `dst_group_id`, or one accepted for a Connect send, MUST fail with
  `idempotency_conflict`; a partial delivery retry
  keeps the accepted message's content, recipients and thread references.
- If a retry matches a recorded `request_reply` with no destination copy,
  both upload preflight and the retry check for cancellation after checking
  the stored recipient IDs.
  The source record determines the mode (`dst_message_mode`, falling back to
  `message_mode`). Finding its cancellation returns `reply_request_closed`
  (`details.state` = `cancelled`). A read error or malformed record encountered
  during this cancellation check returns `idempotency_unavailable`. Neither
  outcome allows the missing copy to be sent.
- A `reply_to` naming the caller Group's own source record for the same
  `dst_group_id` continues the destination's thread. The destination copy's
  `reply_to` is the copy the transport delivered there, found in the
  destination ledger with `src_group_id` equal to the caller Group, the same
  author, and `to` matching the source record's `dst_to` (on a record written
  before `dst_to`, its `to`, unless that names `user`); the source record
  keeps `reply_to` and `dst_reply_to` as for a routed reply. A local
  cross-group reply, routed or direct, quotes the parent's text, or the title of
  its first titled attachment when it has no text. Without that
  delivered copy the request fails with `reply_target_unavailable` before any
  write; when the destination ledger cannot be read for this check, it fails
  with `io_error` instead. Such a reply takes `send` or `mail` (`invalid_message_mode`
  otherwise). For local cross-group replies, routed or direct, a recipient the
  parent named as author or audience who has been removed and added again since
  is another registration: `invalid_recipient`, also on upload preflight and when
  completing an interrupted relay. Other `reply_to` values keep
  their existing meaning. Reusing an accepted `client_id` with a different
  `reply_to` MUST fail with `idempotency_conflict`. Upload preflight for
  `send_cross_group` applies both checks.
- A delivered copy is the record the local transport wrote: authored
  `<source group>::<author>`, or carrying the earlier
  `cross_group:<source event>:<destination group>` client ID. A manual forward
  naming the same source is not a delivery: it does not satisfy a duplicate
  retry, receive a cancellation or serve as a reply's parent.

#### Agent Insight Profile marker

`require_peer_insight` is an internal request-profile marker, not a global message-validity rule. It defaults to `false`. When `true`, the daemon resolves the operation's real audience and rejects a new peer-facing message whose normalized `insight` is empty. User-only sends remain valid without Insight.

The check MUST occur after routing and successful-idempotency lookup, but before this request creates a new message, task, actor wake, or remote outbox entry. The recommended error code is `peer_insight_required`, with `details.delivery_state="not_sent"` and `details.new_side_effects=false`. Invalid Insight type or length SHOULD use `invalid_insight` instead. Existing accepted idempotent operations MUST replay their original result without being reinterpreted by a newer profile requirement.

Connect peers MUST satisfy the current account and peer protocol version gates
before messages are exchanged. There is no fallback to manual Bridge.

#### `reply_request_cancel`

Cancel every still-open recipient obligation for an existing
`message_mode="request_reply"` message.

Args:
```ts
{ group_id: string; source_event_id: string; by?: string }
```

Result:
```ts
{ event: CCCSEventV1 } // kind="chat.reply_request.cancelled"
```

Only the source sender or `user` may cancel. The operation is idempotent for an
already-cancelled source event.

The result also carries `propagation` for the copy of a local cross-group
request: `sent` with the destination's cancellation event, `not_applicable` when
the destination holds no copy, or `failed` with `error`. A destination ledger
that cannot be read is not a missing copy: propagation is `failed` with
`idempotency_unavailable`, the local cancellation stands, and cancelling the
same request again retries the propagation.

#### `reply_request_answer`

Answer one open `request_reply` message to the user in place, as the user.

Args:
```ts
{
  group_id: string
  source_event_id: string
  by?: "user"                  // any other caller is refused (permission_denied)
  client_id: string            // required; at most 200 characters
  answer: { v: 1; option_id: string } | { v: 1; text: string }
        | { v: 2; option_id: string; note: string }
  attachments?: unknown[]      // the user's answer only, as the Web's answer upload stores them
}
```

Result: the same as `send`, plus `duplicate: true` when it returns an earlier
answer.

The answer is appended as the user's `send` reply to the requester, with
`reply_to`, `quote_text` and `client_id`, and is delivered like any reply. When
the request carries a valid question (CCCS §6.4), the reply stores `answer`,
its text is generated from it, and `quote_text` quotes the question's
`prompt`, so the requester sees which question was answered even when a long
context fills the start of the request's text. A request without one (or whose
question is unavailable) accepts only `{ text }`, appended as an ordinary reply
in the user's words without `answer` and quoting the request's text. An answer
MAY carry `attachments`, files already in this Group's blob store; each `path`
MUST resolve there (`invalid_attachments`), and the reply stores them as any
message's `data.attachments`. Chet's unattended answer cannot carry them
(`invalid_args`).

Under the Group's write permit, in this order:
- Every stored record of the Group's ledger MUST read as a complete event
  (see `user_reply_requests`); otherwise the answer fails with
  `ledger_unreadable`, because the unreadable record could be an earlier
  answer or the request's closure.
- A `client_id` already used by the user returns that earlier result when it
  was this answer: a `send` reply to the same request, addressed to the
  requester alone, with the same answer (free text and notes compared exactly)
  and the same attachments (each `path` and `title`, in order; none on both
  sides is the same). It does
  so even after the request closed or the requester left. Any other message
  under that `client_id`, such as an ordinary reply to someone else or a Mail,
  fails with `idempotency_conflict`. A lookup that cannot complete fails with
  `idempotency_unavailable`; it is never treated as absent.
- The source MUST be a `request_reply` message giving the user an obligation
  (`invalid_source_event`), and that obligation MUST be open
  (`reply_request_closed`, `details.state` = `answered` | `cancelled`).
- The requester MUST be proven to be the Actor registration that asked, as in
  CCCS §6.4: `requester_unavailable` when it was removed or added again since,
  `requester_unknown` when the ledger cannot prove it, and
  `unsupported_request_source` (`details.reply_route="composer"`) for requests
  relayed from another Group or a Connect instance, which take an ordinary
  `reply`.
- An answer carrying `attachments` fails with `attachments_unsupported` while
  the requester is bound to a session on a paired device (a `remote:` source):
  such a session currently receives text only, so the answer would close the
  request and never reach it. The same answer without files is accepted.
  Because the binding can change, this refusal says nothing about an earlier
  attempt whose result is unknown.
- An `option_id` MUST name an offered option (`invalid_answer`); on a question
  that cannot be read reliably it fails with `question_unavailable`.
- The body accepts only the arguments above (`invalid_args`).

Recording the answer closes the obligation; delivery to the requester is
reported separately, as for any message. Unlike an ordinary user message to
an Actor, answering MUST NOT change the Group's state or any Actor's
`enabled` flag: it does not resume a paused or stopped Group or re-enable the
requester. In a paused or stopped Group, or for a disabled requester, the
answer is recorded without being delivered, and delivery follows the ordinary
behavior once the user resumes the Group or enables the Actor. Clients
therefore report an answer as recorded, not as received.

#### `user_reply_requests`

Read the user's open requests in one Group, newest page first.

Args:
```ts
{
  group_id: string
  by?: "user"
  before?: string
  limit?: number // 1..200, default 50
  view?: "now"
  web_reader?: string
}
```

Result:
```ts
{
  events: CCCSEventV1[]                // this page, oldest first
  statuses: Record<string, MessageStatus> // as ledger_statuses, for these events
  total: number                        // open requests in the Group
  has_more: boolean
  before?: string                      // opaque cursor for the next, older page
}
```

A request is open until the user replies, a Chet answer on the user's behalf
is recorded, or it is cancelled (CCCS §§6.3–6.4).
By default all open requests count. The Web route
`GET /api/v1/groups/{group_id}/reply-requests/pending?view=now` asks for
`view: "now"` with the same authorization as `user_snooze_set`. Exclude
active snoozes **before** computing the total and applying the cursor and
limit. The cursor still marks a ledger position. Start again at the newest
page if the set of snoozed request IDs changes. An unknown view fails with
`invalid_args`. If the snooze store cannot be read, the filtered read fails
and the original unfiltered read remains available.

Pages and totals come from one projection of the ledger kept from committed
byte offsets, so a request that closes or arrives between pages neither shifts
nor hides another. Unlike ordinary ledger reads, which skip records that do not
decode, the projection requires every stored record, including an unterminated
last one, to be a complete event with its stored `id` and `ts`; a complete
event that lacks only its final newline is read. Any other bytes fail the
operation with `ledger_unreadable`, since the unreadable record could be a
reply or cancellation that closed a request. So does a history that the
per-event status in `ledger_statuses` would read differently: a request id
used by more than one record, or a reply or cancellation stored before the
request it names. Ordinary replies remain available; the in-place view
returns once the ledger is repaired.

The cursor records the identity, length and modification time of every
ledger source at the time of its page. It remains valid while every source
is unchanged except that the active ledger file may have grown. A source of
the same length with another modification time, or a replaced, truncated,
rotated or compacted source, fails the next page with `cursor_stale`; the
caller reads again from the newest. This relies on the ledger's append-only
invariant: an old byte edited in place without a change in file metadata is
not detectable. A malformed cursor fails with `invalid_cursor`. A cursor
only marks a position and is not authenticated, so an altered cursor that
still parses reads from the position it names. Callers other than the user
are refused (`permission_denied`).

#### `user_reply_requests_summary`

Count the user's open requests per Group.

Args:
```ts
{
  by?: "user"
  group_ids?: string[]            // omitted: every Group
  include_chet_breakdown?: boolean // admin/unbound user only; default false
  include_user_tasks?: boolean     // explicit unbound by:"user" only, default false
  include_snoozes?: boolean        // private Web, default false
  web_reader?: string             // private Web, derived from the authenticated principal
}
```

Result:
```ts
{
  as_of: string
  groups: (
    | {
        group_id: string
        state: "fresh"
        pending: number
        oldest_ts: string | null
        revision: string
        as_of: string
        new_message_id?: string | null
        chet_breakdown?:          // present only when include_chet_breakdown=true and unattended mode is enabled (or unreadable)
          | {
              state: "fresh"
              needs_user: number
              waiting: number
              waiting_unregistered: number
              dispatched_input_ids: string[]
            }
          | {
              state: "unknown"
              error: "unattended_unreadable" | "chet_history_unreadable"
            }
      }
    | { group_id: string; state: "unknown"; pending: null; error: "group_not_found" | "unreadable"; as_of: string }
  )[]
}
```

With `include_user_tasks: true`, **each** row above, including a row with
unknown reply state, additionally has an independent `user_tasks` field:

```ts
type UserTasks =
  | { state: "fresh", count: number, items: Array<{
      task_id: string, title: string, assignee: string | null,
      assignee_title: string | null, rev: number, user_instructions: string[],
      reply_target?: { id: string, title: string | null } | null
    }> }
  | { state: "unknown", count: null, items: null }
```

The Web route `GET /api/v1/reply-requests/summary` requests this field within
the principal's Groups. The TUI and push sender omit the option. Items are
open tasks waiting on the user with instructions and no open dependencies.
The list covers all matching tasks in that Group. It carries ordered event IDs,
not message text. Read the messages separately when expanding a task.
`assignee_title` is the current member's title or null when the assignee
is not a current member or has no title. A rename can change this label
without changing the task revision. Use `assignee` for identity.

`reply_target` names the member to address when writing about this step.
It uses the same rule as the notice for `user_task_step_done`: the assigned
Group member, or the unique enabled foreman if the task has no member
assignee (including when assigned to the user). The title is null if blank.
The target itself is null if neither is available. Older daemons can omit
the field. Resolve it from current membership on each read, even when the
task revision is unchanged.

Send a normal `send` message to the target's explicit ID with a `task_ref`
in the same Group. Do not default to an empty recipient list or use an
instruction as the reply parent. Sending the message does not mark the
step done.

An unreadable task snapshot never erases the reply count, and vice versa.
Task counts are separate from `pending`, `revision` and all Chet counts.
A missing field means that task reporting was not requested or is unsupported.

Each Group is computed from its current ledger when queried, using the same
incremental projection as `user_reply_requests`; polling reads only what was
appended since the last query. `revision` changes whenever the Group's ledger
sources change. A Group that cannot be read, including one with a damaged
record, is `unknown`, never `pending: 0`.
Callers other than the user are refused. Passing a non-boolean
`include_chet_breakdown` fails with `invalid_args`; passing
`include_chet_breakdown: true` with any Actor binding (`_cccc_*_binding`) is
refused with `permission_denied`. When unattended mode is off, `chet_breakdown`
is omitted and Chet history is not read. A `chet_breakdown` error (`unknown`)
never degrades the outer Group `state` or `pending` count. The Web port passes
the Groups the principal may open, requests `include_chet_breakdown` only for
administrators, folds `dispatched_input_ids` against live in-memory Chet status
into an `unattended` summary (`needs_user`, `with_chet`, `unknown`), always
strips `chet_breakdown` before returning HTTP responses, and refuses both reads
and answers in read-only (exhibit) mode.

With `web_reader`, the same projection also checks the last ordinary `send`
addressed explicitly to the user in Group ledger order, including replies.
Copied history before the import marker and outgoing cross-Group source
copies do not count. The private Web supplies `admin` for the local user
and all administrators together, or the public token ID for a scoped
reader. Each scoped token has its own record, keyed also by creation time.
Actor bindings cannot request this view.

`new_message_id` is that event's ID if it is unseen and at least as recent
as the first daemon startup with this feature and the scoped token, if any.
Otherwise it is null. Without a reader or with unreadable view state the
field is absent. Polling never marks messages seen.

With `include_snoozes: true`, require an explicit unbound user and an
authorized `web_reader` for every requested Group. The Web requests this
option with `include_user_tasks`. Every Group row gains one field:

```ts
type SnoozedItem =
  | { kind: "request", id: string, by: string, by_title?: string,
      ts: string, preview: string | null, until: string }
  | { kind: "task", id: string, until: string }
type Snooze = // group.snooze
  | { state: "fresh", pending: number | null, task_count: number | null,
      items: SnoozedItem[], chet_breakdown?: ChetBreakdown }
  | { state: "unknown" }
```

The original totals, task list, revision and message indicator keep their
meaning. The nested counts cover the requests and tasks left after excluding
active snoozes. An unreadable or unrequested source contributes a null count
and no items of that kind. The other source remains usable. The nested
`chet_breakdown` follows the same rules and shape as the outer one, using
only the remaining requests. Web folds both into `unattended` at their
respective levels and strips both internal breakdowns.

`items` lists every active snooze for work still open, independent of
pagination. Look up a task's title and current revision in `user_tasks.items`.
A request carries its original sender, optional sender title, timestamp
and up to 120 characters of its verified question prompt or first nonempty
line of text. Without text the preview is null. An unreadable snooze store
returns `snooze: {state: "unknown"}`. Use the full counts and list and
disable snooze changes until a fresh read. Polling writes nothing.

#### `user_snooze_set`

Set, replace or clear one deadline. All authorized Web users of a Group
share its snoozes, including Group-scoped token holders. The Web route
`POST /api/v1/groups/{group_id}/snooze` supplies the Group from the path
and the identity from the authenticated principal. Only the other fields
below are accepted in the JSON body. Cookie write protection applies.
Exhibit mode and Actor bindings cannot use this operation.

```ts
type SnoozeArgs = {
  group_id: string
  by: "user"
  web_reader: string
  duration_seconds: 10800 | 86400 | 172800 | 259200 | 604800 | null
  if_until: string | null
} & ({ kind: "request", id: string } | { kind: "task", id: string, if_task_rev: number })
```

Under the Group write lock, require the full event ID of an open request or
the task ID and current revision of a step ready for the user. A revision
mismatch on a ready task returns `task_conflict`. A target no longer listed
or a changed deadline returns `snooze_conflict`. Both conflicts use HTTP 409.
Reload the summary before deciding whether to try again.

Pass `if_until: null` for an item with no active snooze. Otherwise send
its current `until` unchanged. A duration counts elapsed seconds from the
server's current time. A null duration clears the matching deadline and
requires a non-null `if_until`. Invalid fields fail with `invalid_args`.
On success return `{group_id, kind, id, until}` with the new RFC 3339 UTC
deadline or null after clearing. A failed store read cannot overwrite it.

A snooze applies only before its deadline. For a task the ordered list of
instruction event IDs must also match the saved list. A title or notes
edit alone leaves it in effect. A later handoff of the same task with the
same list can still match until expiry. Snoozing changes no ledger entry,
reply obligation, task revision or notification. Expiry restores eligibility
on the next read without sending a reminder.

#### `user_message_seen`

Group write for the same unbound user and `web_reader`. The private Web
accepts only the event ID from the body of
`POST /api/v1/groups/{group_id}/messages/seen`. Exhibit mode refuses it.
The IPC arguments are `{ by: "user", group_id, web_reader, event_id }`.
Return `{ seen: true }` only for the latest qualifying ordinary message,
including a repeat confirmation of that ID. A different ID returns
`{ seen: false }` without changing anything. An unreadable store fails
the write. The marker is private to this reader and Group. It creates no
ledger event and changes no receipt, reply obligation or notification.

#### `message_deliver`

Explicitly attempt prompt delivery for one existing message without appending
a second `chat.message`. This promotes Mail or retries a blocked/failed Send.

Args:
```ts
{
  group_id: string
  source_event_id: string
  actor_ids: string[]
  by?: string
  force_ambiguous?: boolean // default false; explicit warning/confirmation required
}
```

Only the source sender or `user` may request delivery. Recipients MUST be
explicit concrete recipients of the source event. Existing `accepted` evidence
is never retried. Existing `claimed` evidence or work already in a delivery
worker's queue reports `delivery_in_progress`. Waiting work keeps its existing
queue slot and takes its own claim when ready.
Existing `ambiguous` evidence is rejected unless `force_ambiguous=true`.
Disabled recipients and recipients switching runtimes return `delivery_blocked`
without creating a delivery claim. The error names the recipient in
`details.actor_id`. A switch has `details.reason="runtime_switch"`.
A request that reserves new claims while the Group is paused or stopped
explicitly resumes the Group before handoff. A conflicting, already accepted,
or otherwise no-op request MUST NOT change lifecycle state. A successful
request records all claims before returning:

```ts
{
  event: CCCSEventV1
  actor_ids: string[]
  delivery_state: "claimed"
}
```

Terminal per-recipient states remain authoritative in `runtime.delivery` and
the normal message-status projection; they may settle before or after this
operation returns.

#### Delivery evidence, Mail notice, and reply notice

For each concrete recipient handoff, the daemon appends `runtime.delivery`
using the CCCS contract. `claimed` precedes external I/O; `accepted`, `failed`,
`ambiguous` or `withdrawn` records the outcome. A transport queue accepting a payload is
an accepted handoff; it is not a claim that the model understood it. Automatic
retry is forbidden after `accepted`, `ambiguous` or `withdrawn`. A `failed`
record with `retryable=false` permits no further automatic retries.
Only an explicit `message_deliver` MAY retry it. An obsolete
notice is withdrawn only when its owner can establish that no external submission
occurred; a stranded claim without that evidence remains ambiguous. Concurrent
claimants treat `claimed` as in-progress. At startup the daemon uses a verified
retained result, including a confirmed Pi refusal, or waits for a pending owner
operation. Other stranded claims become `ambiguous` before runtime recovery.
Automatic catch-up for a Foreman-only Send or an undirected Foreman-only
notification follows the closure rule in CCCS §6.5, including rechecking the
receipt when claiming a source. For a Send closed by another member,
`ledger_statuses` omits the current Foreman from the delivery rows until that
member has its own receipt. For role-addressed Sends, known `accepted`
delivery rows for visible members of the same generation remain in
`ledger_statuses` when the members change roles. The role selector still
resolves against the current roster for history, Mail and explicit
`message_deliver` requests.
Recovery MUST interpret a same-generation legacy `chat.read.event_id` as an
inclusive ledger watermark for that actor, not as a per-event receipt. It MUST
use the furthest valid referenced ledger position and exclude each legacy
`system.notify` at or before that position. A later notification MUST also be
excluded when `data.event_id`, `data.related_event_id`, or
`data.context.event_id` references an event at or before the watermark. Targets
outside the current actor generation or after their `chat.read` record are
invalid compatibility boundaries and MUST be ignored. This rule prevents
already-consumed pre-`runtime.delivery` nudges from being replayed after an
upgrade.

Mail is eligible for an active notice for one recipient only while all of these
hold: the source event belongs to the recipient's current actor generation, is
unread, has `message_mode="mail"`, has no reply from that recipient, and has no
accepted or ambiguous manual-delivery record. Reply and manual delivery suppress
only the active notice; neither advances the Mail cursor nor removes the message
from `inbox_peek` / `inbox_read`. Concrete-recipient Mail batches retain the
earliest eligible deadline. New Mail does not reset it. Broadcast-like Mail
remains visible in the Inbox but does not start an active runtime notice timer.

An enabled running actor whose managed Runtime or existing Antigravity lifecycle
binding positively reports idle may receive one content-free
`system.notify(kind="mail_notice")` after
`min(mail_notice_idle_after_seconds, mail_notice_after_seconds)`. When Mail is
written while a concrete recipient reports idle, that notice is issued
at once by the write itself, under the same Group write permit as the unread
tick, rather than after the idle delay or at the next tick; the write issues
only Mail notices, and only for that Mail's recipients. Working or
unknown Runtime states use `mail_notice_after_seconds`; native PTY output is not
an idle detector. A running execution observed through the Hermes Gateway
precludes idle even when it was started in the terminal. Such a turn does
not by itself become a CCCC task or a target for cancellation.
New Antigravity PTY launches skip lifecycle hook installation
and launch binding and use ordinary Mail timing. A retained Antigravity PTY
with an existing matching binding can still report
`effective_working_reason="antigravity_hook"` until the process restarts.
Before PTY or managed submission, early Mail notices whose `deliver_by` deadline
has not elapsed are withheld if the recipient is no longer idle. Zero for the
idle delay disables this early notice, including
the one issued as Mail is written; zero
for the ordinary delay disables all Mail notices. Both timers retain the batch's
earliest eligible deadline. This creates a notice, never an automatic promotion
or Mail cursor advance. Passive status polling does not create notices.
Before handoff, the owner rechecks whether the batch remains eligible. An obsolete
notice established as unsent is withdrawn, not delivered or automatically retried. The
notice states only that Mail is waiting and directs the actor to `inbox_read`;
it does not copy message bodies, escalate, or create another Inbox obligation.
By default it is issued once per pending batch. With the opt-in
`delivery.mail_notice_repeat_seconds` greater than zero, a notice with an
`accepted` or `ambiguous` handoff stops holding back the next notice once that
many seconds have elapsed since it was issued. Queued, claimed and failed
handoffs retain their original delivery ownership, regardless of age.
The clock starts at issue, not acceptance: delayed delivery can make two
actor-visible notices arrive closer together than this interval.
The next unread pass may issue a fresh notice containing every still-pending
Mail, including later arrivals. An unsent withdrawn notice releases its batching
claim without waiting for the repeat interval. A later notice is a new source,
not a retry of that withdrawn delivery. Repetition remains eligible at the
configured interval while the Mail is pending; there is no attempt budget.
With repetition enabled, expired handed-off claims and withdrawn claims are
pruned from the projection; pending delivery ownership is never pruned by age.
Changes to the interval or Actor generation rebuild the relevant cached state
from the ledger. A read, reply, accepted/ambiguous delivery of
the Mail itself, or Actor-generation change ends that Mail's eligibility as
above; acceptance of the notice itself does not. Runtime restart and
`actor_new_session` preserve the Actor generation and pending Mail; they only
restart the ordinary post-resume notice delay. Each repeat starts its own
interval. Repeating a notice **does not repeat the underlying task execution**,
promote Mail to Push, advance an Inbox cursor, or create a new Mail obligation. Bootstrap, the next explicit Push, and low-frequency coordination
responses MAY carry a passive `mail_pending` count without writing a notice.

A `request_reply` obligation starts its timer only after an accepted runtime
delivery. If no matching `reply_to` message or cancellation has closed it by
`reply_notice_after_seconds`, an enabled Actor with a running receive path may
receive one `system.notify(kind="reply_notice")`. On that same check CCCC may
send one `system.notify(kind="reply_sender_notice")` to the original sender.
If the recipient has no eligible receive path at the check, including
when disabled, CCCC can still remind the sender once the timer expires.
The recipient must still be a visible member with the same registration.
In this case, the sender notice is eligible only through 24 hours after
the original acceptance time plus the configured delay. Resuming a Group
can delay the reminder but cannot extend that cutoff. The sender notice
does not wake the recipient or imply that its process has stopped.
After at least 30 seconds on that timer, a scheduled check that observes
a managed recipient in the error state can bring forward the sender notice.
The recipient notice and any shorter configured delay are unchanged. A sender
already notified for an obligation gets no second notice when the timer
expires. At either check, the sender notice includes `error_at_check: true`
for each recipient then observed in the error state. This observation does
not attribute the error to a particular request.
The sender must be an enabled, running Actor in the same Group with evidence
that the current registration authored the request. Human senders, relayed or
imported requests, and senders whose registration or availability cannot be
confirmed are skipped. Setting `reply_notice_after_seconds` to zero disables
both. Failed, blocked, or ambiguous delivery is ineligible.

The sender notice groups all newly due obligations for that sender in the
check. Each obligation is deduplicated independently by the original recipient's
Actor registration and the source event ID. Its `context.obligations` items
record `recipient_actor_id`, `recipient_actor_created_at`, `source_event_id`
and the durable receipt's `accepted_at`. Its `context.source_event_ids` lists
the distinct original requests. The notice carries no message content and its
rendered age is relative to the notice's `ts`. Each notice reaches only its
`target_actor_id` through existing runtime delivery and exact message history.
Sender notices never enter the member `events_stream`, including its replay.
Neither notice repeats. Once a recipient notice is issued, a sender skipped at
that check receives no later sender notice for the obligation.

Only `system.notify` events authored by `system` establish automatic Mail or
reply notice claims. Ordinary notifications use the normal routing rules
and do not affect reminder eligibility, even when their `data.kind` matches
one of the three automatic notice kinds.

Paused, stopped, or disabled actors are never woken for these notices. Pending
Mail is surfaced at the next start/resume bootstrap and begins a fresh notice
window. Explicit start/resume may recover only blocked Push work from the
current actor generation that has no accepted/ambiguous delivery evidence;
Mail is never automatically promoted. No implementation may depend on a
universal runtime "idle" detector.

### 8.7 Inbox (Mail Cursor)

#### `inbox_peek`

Return unread `chat.message` events whose `message_mode="mail"` without changing
the Mail cursor. This is for UI polling, bootstrap previews, and diagnostics;
agent tooling SHOULD use `inbox_read`. Send, Send + Reply, and `system.notify`
events are never members of this projection.

The current actor generation begins at the latest `actor.add` for that actor id
in ledger append order. Inbox membership and Mail read status MUST exclude
events before that boundary, including after an actor is removed and re-added
with the same id. When a cursor contains a resolvable `event_id`, cursor
advancement and unread membership MUST use ledger append order; timestamp is
informational only.

Passive `mail_pending` summaries MUST preserve these same cursor, recipient and
Actor-generation boundaries without materializing a persistent full-ledger index
merely to count unread Mail. A reverse scan MAY stop at the cursor or generation
boundary; segment discovery and reads MUST share the ledger reader boundary so
concurrent rotation cannot hide events. These reads MUST NOT advance the cursor.

Before attaching a passive summary to an MCP message or task receipt for a
native session or a Web Model, MCP MUST revalidate the original binding for
the same Group and Actor after reading the summary. For Web Models this
includes the conversation pairing and any required turn execution authority.
If the binding cannot be confirmed, MCP MUST omit
`mail_pending` from both the structured result and its text representation.
This check MUST preserve the operation's outcome and MUST NOT retry it.

Native Inbox snapshots retain the active ledger descriptor across rotation and
validate sealed archive identities when opening them on demand. Simultaneous
file descriptors do not grow with the number of archive segments; decoding
runs outside the append lock. Page reads batch selected records by segment,
decoding each selected gzip prefix once while preserving request order and
shared-recipient duplicates. A changed sealed archive, incompatible active
prefix or cursor invalidates the captured page before publication. Ordinary
active-ledger appends do not delay publication of that prefix; subsequent reads
catch up from its committed offsets. Unchanged read errors are returned rather
than hidden by retries.

Args:
```ts
{ group_id: string; actor_id: string; by?: string; limit?: number }
```

Result:
```ts
{ messages: CCCSEventV1[]; cursor: { event_id: string; ts: string } }
```

#### `inbox_summary`

Passively summarize current-generation awaiting Mail across a Group. This is a
Group-wide Inbox view: the existing user/system and Foreman permissions apply;
Peers and unknown actors cannot use it. Stopped and disabled Actors are included.
The operation is a Read and does not start Actors, deliver notices, advance Mail
cursors, write an index, or schedule background sampling.

Args:
```ts
{ group_id: string; cutoff: string; by?: string }
```

`cutoff` MUST be an RFC3339 timestamp no later than the server's `observed_at`.
The boundary is inclusive: an awaiting Mail is overdue when its original
`chat.message.ts <= cutoff`. The cutoff filters **current** awaiting state; it
does not reconstruct Inbox state as of that timestamp. Age is measured from the
original Mail timestamp to `observed_at`, independently of notice delivery or
Actor restart. The observation time is sampled after the captured projection
prefix is loaded, and is resampled if publication validation retries.
A malformed or future Mail timestamp has unknown age and cannot
establish overdue status. Invalid/future request cutoffs are errors.

Result:
```ts
{
  group_id: string
  observed_at: string
  cutoff: string
  actors: {
    actor_id: string
    awaiting_count: number
    overdue_count: number
    oldest_awaiting_at: string | null
    oldest_age_seconds: number | null
  }[]
}
```

Each current Actor has one row, including zero-count rows. Awaiting uses the
existing Mail predicate: unread, not replied, and no `accepted` or `ambiguous`
delivery of the Mail itself to that recipient in the current Actor generation.
Delivery of an Inbox notice is distinct and does not clear its source Mail.
Send, Send + Reply, and `system.notify` are not Mail. The recipient, cursor and
latest-`actor.add` append-order boundaries are the same as Inbox. A reply,
read/cursor advance, or delivery may remove Mail from the current result even
when its original timestamp precedes the cutoff.

`oldest_awaiting_at` and `oldest_age_seconds` are null for an empty row or when
any awaiting Mail has an invalid/future timestamp, since its oldest age cannot
be established. Known ages are nonnegative whole seconds. No message bodies,
source ids, escalation policy or notification action are returned.

All Actor rows MUST share one incremental Group projection snapshot. Warm
polls reuse committed projection offsets rather than rescan full ledger history
per Actor or per poll. The projection retains the existing bounded Group cache,
generation/cursor validation and rotation publication checks.

CLI: `cccc inbox-summary --group <group> --cutoff <RFC3339> [--by <identity>]`.
The consuming `cccc inbox` command is unchanged. No default MCP tool is added.

#### `inbox_read`

Atomically return and consume the next unread Mail prefix for an actor.

Args:
```ts
{ group_id: string; actor_id: string; by?: string; limit?: number }
```

Result:
```ts
{
  messages: CCCSEventV1[]
  cursor: { event_id: string; ts: string; updated_at: string }
  event: CCCSEventV1 | null
}
```

Selection, `mail.read` append, Mail cursor persistence, and returned messages
MUST be one consuming operation under the canonical ledger/cursor transaction
boundary. Ordering is the append order of the Mail projection: non-Mail events
between two Mail events are intentionally skipped and do not acquire read
state. If the event or cursor write fails, the operation returns no message
bodies. An empty Inbox returns `messages=[]` and `event=null` without moving the
cursor.

The ledger `mail.read` event is the authoritative commit record; the cursor file
is a rebuildable projection. Implementations MUST persist
`state/read_cursors.pending.json` before appending `mail.read`, append the event
before advancing the cursor projection, and clear the marker after both writes
commit. The shared recovery marker is:

```json
{
  "schema": 1,
  "group_id": "...",
  "actor_id": "peer1",
  "expected": {"event_id": "...", "ts": "..."},
  "target": {"event_id": "...", "ts": "...", "updated_at": "..."}
}
```

After interruption, a matching `mail.read` fact completes the target cursor;
without that fact the marker is discarded and the old cursor remains. Recovery
MUST never move an already-later cursor backward. This makes a process exit
between the two durable writes recoverable without replaying or silently
skipping Mail.

The canonical cursor file is `state/read_cursors.json` with
`{"schema":1,"cursors":{...}}`. Documents without this Mail-specific schema
are not delivery boundaries and MUST be ignored; in particular, a cursor from
the former all-message read model cannot suppress Mail.

#### `message_history`

Return an actor-visible, non-consuming history of `chat.message` events. This is
the explicit path for inspecting past Send or Send + Reply traffic; it does not
change the Mail cursor.

Args:
```ts
{
  group_id: string
  actor_id: string
  by?: string
  mode?: "all" | "send" | "request_reply" | "mail"
  query?: string // case-insensitive; every whitespace-separated word must occur in the message's visible text, as in ledger_search; quoted originals are not searched
  sender?: string // only messages from this Actor ID, "user" or "svc:chet"
  before_event_id?: string
  event_id?: string // exact visible message/notice; exclusive with filters/pagination
  with_obligation_status?: boolean // include recipient status for an exact chat.message
  limit?: number
  _cccc_mcp_identity?: { version: string; source_id: string } // diagnostic only
}
```

Result:
```ts
{
  messages: CCCSEventV1[]
  has_more: boolean
  delivery_text?: string | null
  obligation_status?: Record<string, object>
}
```

Results are newest-first, limited to the actor's current generation, and MUST
contain only messages sent by or addressed to that actor, with one exception for
`actor_id="user"`. Chet reads as `user` but signs as `svc:chet`, so the history of
`user` also holds the messages with this Group's current Chet provenance and every
recorded Chet answer, including one in copied history. This follows `actor_id`,
not `by`. An agent caller MUST name itself in `actor_id`: the Foreman's access to
a member's Mail does not extend to history, so this operation does not show one
agent what another sent only to the user. It is a boundary of this operation, not
of the machine: agents running as one OS user can reach the ledger file, and a
terminal transcript may show what a runtime rendered. The operation is read-only
and MUST NOT append `mail.read` or mutate any delivery state.

With `event_id`, return exactly that visible `chat.message` or targeted
`system.notify` from the Actor's current generation, with complete rendered
`delivery_text`. A native Actor's own successful exact read includes its current
Preamble when the complete-Preamble recovery marker above is not yet satisfied;
otherwise it includes a concise receiving-context header. Reading on behalf of a
native Actor still returns the complete Preamble without satisfying that Actor's
marker. Lists, searches and unsuccessful reads do not satisfy it. This in-memory
frequency record changes no delivery evidence, claim, acknowledgement or Mail
cursor. A lost response can consume this recovery opportunity; existing periodic
and compaction recovery still apply.
For chat messages, exact reads use the same visibility as the list above. Unknown,
invisible and prior-generation IDs all return `event_not_found`. An `event_id` of
8 to 31 lowercase hexadecimal characters that matches no event exactly is a short
ID, such as the `(reply:<id>)` hint: it resolves to the one event the Actor can
read in its current generation whose ID starts with it. When several such events
match, the read fails with `event_id_ambiguous`, naming only those events;
events the Actor cannot read never match. Exact reads cannot be combined with
`mode`, `query`, `sender`, `before_event_id` or `limit`. They remain
non-consuming and do not acknowledge execution, create a delivery or replay a
handoff.

An exact visible chat read with `with_obligation_status: true` includes
`obligation_status` as defined by `ledger_statuses`. For an Agent reading a
message it received, only that Agent's entry is exposed. For its own outgoing
message, it can see its recipients' entries. Agent results omit
`delivery_reason` and `delivery_reason_code`. A visibility failure returns the
same `event_not_found` as an exact history read without status.

For a successful exact read by a native Actor of its own message, the daemon
MAY prepend a diagnostic when the client does not report `_cccc_mcp_identity`.
Missing metadata does not prove that the caller is an MCP server or that its
tools are old. To limit repetition, this diagnostic is suppressed in memory for
six hours per Group, Actor generation and native session revision; a lost
response can consume that interval. This state is not persisted, grants no
authority and does not change the ledger or Mail cursor. A native MCP sends its
own version and selected-source fingerprint, replacing a tool caller's value;
both are self-reported diagnostics, never authentication. The warning does not
cover agents that never make an exact history read.

The MCP `cccc_message_history` tool presents an exact read as
`{ delivery_text, message, obligation_status? }`, where `message` is the single returned event. From
a `chat.message`, it omits `data.text` (compared without trailing line breaks)
and the normalized `data.insight` only when that complete value appears in
`delivery_text`. From a `system.notify`, it omits a non-empty `data.message`
only when the complete value appears in `delivery_text`. When any fields are
omitted, `mcp_omitted_fields.message` lists their names. All other fields,
including a question, `quote_text`, attachments, references and source fields,
are kept. An event without rendered text is returned whole. The IPC result above
and history lists are unchanged.

### 8.8 Context and Tasks

#### `context_get`

Args:
```ts
{
  group_id: string
  detail?: "overview" | "summary" | "full"
  read_for?: "bootstrap" | "coordination"  // optional MCP transport hint, unpaged reads only
  limit?: number          // 1..500 tasks per page; default 100 once paging
  cursor?: string         // next_cursor of the previous page
  max_bytes?: number      // >= 4096; the page shrinks until the answer,
                          // rendered as pretty JSON, fits
  include_archived?: boolean // paging only; default true
}
```

Result:
```ts
{
  version: string
  tasks_version: string
  truncated?: boolean     // paging only: more tasks follow
  next_cursor?: string | null
  coordination: {
    brief: {
      objective: string
      current_focus: string
      constraints: string[]
      project_brief: string
      project_brief_stale: boolean
      updated_by: string
      updated_at: string
    }
    constraints_rev: number
    constraint_meta: Array<{
      id: string
      recorded_by?: string
      recorded_at?: string
      source_at?: string
      replaces?: { id: string, date?: string }
    }>
    tasks?: Array<Record<string, unknown>>
  }
  agent_states: Array<{
    id: string
    hot: {
      active_task_id?: string | null
      focus?: string | null
      blockers?: string[]
      next_action?: string | null
    }
    warm: {
      what_changed?: string | null
      open_loops?: string[]
      commitments?: string[]
      environment_summary?: string | null
      user_model?: string | null
      persona_notes?: string | null
    }
    updated_at?: string | null
  }>
  actors_runtime?: Array<Record<string, unknown>>
  tasks_summary?: {
    total: number
    done: number
    active: number
    planned: number
    archived: number
    root_count?: number
  }
  attention?: {
    blocked?: number | Array<Record<string, unknown>>
    waiting_user?: number | Array<Record<string, unknown>>
    pending_handoffs?: number | Array<Record<string, unknown>>
  }
  board?: {
    planned?: Array<Record<string, unknown>>
    active?: Array<Record<string, unknown>>
    done?: Array<Record<string, unknown>>
    archived?: Array<Record<string, unknown>>
  }
  meta?: Record<string, unknown>
}
```

Notes:
- Keep `coordination.brief.constraints` as an ordered list of strings.
  `coordination.constraint_meta[i]` describes string `i` in the same snapshot.
  An absent list has zero entries. The revision remains present even when
  there are no entries. All details, pages and read purposes use the same
  alignment. Never match metadata to an entry in a different snapshot.
- `recorded_by` identifies the writer. `recorded_at` is the daemon's UTC time
  of recording. `source_at` is the UTC time of the originating user message.
  Use RFC 3339 for timestamps. Display the source time when available, otherwise
  the recording time, in the reader's time zone. For a replacement,
  `replaces.date` follows the same rule for the previous entry. Omit unknown
  dates and authors. The brief's `updated_at` cannot date an individual entry.
- Only a writable, authorized Web view of the user's original message may
  receive `coordination.constraint_sources` as a map from current constraint
  ID to full message ID. Several entries may point to one message. Omit entries
  whose message cannot be shown. The service MUST select the projection using
  the current Web principal. Neither an untrusted flag nor `by="user"` alone
  can request this mapping. Omit it from ordinary Context and MCP responses,
  assistant inputs, read-only views, shared events and Group copies.
  Revocation or replacement removes the old association on refresh. Losing
  access to a source does not remove the shared requirement.
- Task objects returned in `coordination.tasks`, `board`, or `task_list` include `task_type`.
- In every detail and paging mode, `agent_states` MUST include only states for
  Actors still in the Group's Actor list. Disabled or stopped Actors remain
  eligible. Stored entries left by removed Actors MUST be omitted without
  rewriting the stored context; `version` continues to identify that stored
  context for `context_sync` optimistic concurrency.
- Paging starts when `limit`, `cursor` or `max_bytes` is present and takes
  precedence over `read_for`. A page holds at most `limit` tasks numbered
  after `cursor` in `coordination.tasks` (and, for `full`, in `board`), halved
  until the whole answer fits `max_bytes`, and never fewer than one task. A
  task too large for the page on its own has its longest free text (notes,
  outcome, title or a checklist item) cut to fit, ending in
  `… [clipped to fit the page]`; `task_list` returns it whole. If even that
  page does not fit, the call fails with `invalid_args` and names the size of
  the smallest page.
  `attention` becomes counts and `tasks_summary` still counts every task;
  `task_list` pages the attention tasks themselves. `cccc_context_get` always
  pages, at most 100 tasks and 256 KiB per answer.
- Daemon IPC defaults `detail` to `full`; the Web HTTP route defaults it to
  `summary` for routine refreshes.
- `detail="overview"` does not read task files and omits `coordination.tasks`,
  `tasks_summary`, `attention`, and `board`. It retains the coordination brief,
  agent states, `version`, `tasks_version`, and metadata. Web startup and the
  context modal use this projection before loading task pages separately.
- No detail returns coordination notes (`recent_decisions`, `recent_handoffs`):
  the feature was removed, and notes an older context file holds stay stored
  but unread.
- The ordinary `detail="summary"` snapshot omits `board` and live runtime probing. Its `attention`
  fields are counts, but each task in
  `coordination.tasks` MUST retain every task-editor field, including
  `outcome`, `notes`, and `checklist`, so a summary refresh cannot erase a
  client's editable draft.
- The ordinary `detail="full"` snapshot returns the complete task objects and board projections.
- `read_for` lets the daemon omit data a particular MCP read would discard.
  The daemon still checks the entire task snapshot and resolves dependencies
  before filtering. Both projections retain the brief, `version` and
  `tasks_version`. They are for display only and MUST NOT supply editable drafts.
  Clients MUST also accept the ordinary response when a daemon ignores the hint.
  Other combinations of hint and detail leave the ordinary response unchanged.
  - `bootstrap` with `summary` returns only the caller's state (matched by
    `by`) and all open tasks in their original order, without board, counts
    or attention lists. Task notes and outcomes can be shortened to the recovery
    previews of 240 and 160 characters respectively, including a trailing
    `...` when shortened.
    Only this unpaged projection may include `recovery_times` on the caller's
    state, with optional RFC 3339 strings `execution` and `mind_context` (see
    [Context Ops §3.3](CCCC_CONTEXT_OPS_V1.md#33-agent-state)). Ordinary state
    reads keep the whole record's `updated_at` and omit these internal inputs.
  - `coordination` with `full` (including the default) omits the task list and
    board, returns an empty `agent_states` list and keeps all task counts and
    ordered attention lists. The attention rows omit `notes` and `outcome`.
- MCP convenience tools MUST preserve their focused response contracts instead of
  exposing this complete snapshot: `cccc_coordination(action="get")` returns only
  `version`, `coordination` (the brief, constraint revision and entry metadata), `attention`
  (each list as at most 10 of the `cccc_task` summary rows, see
  `task_list`, plus `<list>_total` when the list is longer) and `tasks_summary`, while
  `cccc_agent_state(action="get")` returns only `version` plus the selected
  `agent_state` (or `agent_states` when no actor is selected). `include_warm=false`
  keeps only `id`, `hot`, and `updated_at`. Both this lookup and
  `cccc_bootstrap.recovery.self_state` use the exact, case-sensitive Actor ID.
  A missing state stays absent even if a differently cased ID has a state.
  Coordination attention lists only open
  tasks, and `tasks_summary` counts every status, archived included.
- For `cccc_bootstrap.recovery.coordination_brief`, reserve 2,048 UTF-8 bytes
  for the constraint block independently of the task and Actor state previews.
  It may also use space left in the existing recovery budget. Measure the
  compact JSON including dates, guidance and any omission notice. Select
  complete entries in their original order. When the next entry cannot fit,
  show the omitted count and the full-read pointer. Never cut a requirement
  in the middle. Keep `constraints` a string array. Optional
  `constraint_dates` supplies a timestamp or null for each displayed
  requirement, excluding the omission notice.
- When constraints are present, a member’s bootstrap and coordination reads include `constraint_guidance` in the
  object containing the list. It explains scope, the priority of later user
  instructions and when to mention a change in a regular update. Recovery
  is a preview.
  Read `cccc_coordination(action="get")` before editing. The delivery rules
  for existing team-rules notices remain unchanged.
- The bounded `cccc_bootstrap.recovery.task_slice` is a preview. Among active
  assignments it favors work without a recorded wait or open dependency, then
  the member's current task and work in progress. Direct handoffs and other
  assignments to that member precede general waiting items in attention.
  Within each class, waits and unresolved dependencies come last. A direct
  handoff with `waiting_on=actor` can call for the recipient's attention now
  if its dependencies are complete. It still counts as blocked on the board.
  Checklist previews show in-progress steps first, then other unfinished steps,
  retaining completed steps only for a fully checked list. These choices do not
  change ownership, order on the task board, or permission to proceed. Read a
  task in full before replacing its checklist.
- MCP `cccc_bootstrap.context_hygiene` uses the execution write for `age_seconds`
  and `stale`, and the mind context write for `mind_context_health.touched_at`
  and `touch_age_seconds`. A section is stale when its age exceeds 1,200
  seconds. Stale execution calls for `refresh_execution_state`. With ready
  execution and only the mind context stale, the recommendation is
  `execution_ready`. Elapsed time and a count of unrelated updates do not
  call for rewriting background information.
- When a section time is unavailable, its time and age and any undetermined
  `stale` value are `null`. An otherwise ready section is `unknown`, with
  `freshness_unknown` if no more specific recommendation applies. Missing
  content still takes precedence. Never substitute the record's `updated_at`.
  Existing data and older daemons can lack either time. An older daemon
  rewriting the Group's agent states can drop times for all members.
- MCP `cccc_bootstrap` checks a saved `active_task_id` against all open tasks
  before limiting the preview. If a complete snapshot excludes that ID and
  execution health would otherwise be `ready` or `unknown`, `context_hygiene` reports
  `execution_health.status="task_not_open"` and `recommendation="check_saved_plan"`.
  This does not establish why the ID is absent or change the member's saved
  plan. Waiting tasks and work assigned to others can still be open.

#### `context_sync`

Args:
```ts
{
  group_id: string
  by?: string
  ops: Array<Record<string, unknown>>
  dry_run?: boolean
  if_version?: string
  include_still_open?: boolean // internal hint used by MCP cccc_task on completion
}
```

Operation item shape (normative minimum):
```ts
type ContextOpV1 = { op: string } & Record<string, unknown>
```

Notes:
- Unknown op names SHOULD be rejected.
- See `docs/standards/CCCC_CONTEXT_OPS_V1.md` for the v3 operation list and permission/storage failure semantics.
- `if_version` is compared with the current locked snapshot; a mismatch returns `version_conflict`.
- Invalid or unauthorized batches do not persist. Unreadable canonical state and persistence failures return `io_error`; after such a failure, reload before retrying because per-file atomic writes do not imply multi-file rollback.

Result:
```ts
{
  success: true
  dry_run: boolean
  changes: Array<Record<string, unknown>>
  version: string
  constraints_rev?: number
  task_revisions?: Record<string, number>
  task_warnings?: Array<{ task_id: string, code: "user_instructions_missing", message: string }>
  still_open?: {
    parent: { id: string; assignee: string | null; waiting_on: string } | null
    my_active_sample: Array<{ id: string; waiting_on: string }>
    note: string
  }
}
```

A successful constraint write returns the final constraint revision for
the batch. Dry runs omit this field. Addition requires the current list revision. A whole-list edit checks
that revision when supplied. Replacement and removal of a single
entry require that entry's current ID. The optional `if_version` separately
guards the entire Context. See Context Ops §3.1
for source eligibility, revision checks, undo and conflict handling.

MCP `cccc_coordination` maps `keep` and `drop` to
`coordination.constraint.keep` and `coordination.constraint.drop`.
Both actions are for the Group's foreman and require the user's
`event_id`. `keep` takes `text` and either `constraints_rev` to add or
`replaces` to replace. `drop` takes `constraint_id`. The
`update_brief` action accepts `constraints_rev` when replacing the list.
The existing rights of callers editing unrelated fields remain unchanged.

MCP `cccc_task` requests `still_open` when an Actor uses `move` or `update` with
`status="done"`. The daemon returns it only for an actual transition to done
that remains committed, when the direct parent is planned or active, or the
writer has other active assignments. The optional field is absent on a dry run,
repeat completion, user or system write, or without the hint. A reopened task
can finish again. The hint is for one completion, not bulk edits.

The parent shows its current assignee (null if unassigned). The sample lists
up to three other active tasks assigned to the writer, excluding that parent.
Both come from the same final snapshot. A missing wait is shown as `none`.
These are reminders, not a priority order or permission to proceed. In
particular, dependencies, holds and handoffs still apply. Read the relevant
task before acting. No extra event, message or wake-up is generated.

Task reads carry `rev`. Existing-task ops may supply `if_task_rev`; a stale
revision rejects the batch with `task_conflict` and details naming the task,
expected revision and actual revision. Unrelated context changes leave this
token usable. Successful writes can return the final `task_revisions` for
surviving tasks directly targeted by the batch. The field is absent for dry
runs. `if_version` remains an independent whole-context guard. See
`CCCC_CONTEXT_OPS_V1.md` for revision, no-op and batch semantics.

For `cccc_task` actions `create` and `update`, MCP rejects the entire call with
`invalid_args` before dispatch or remote forwarding if a top-level argument is
unknown to the loaded tool, even when its value is null or empty. The check
uses the published argument names and also accepts `task_type` as an alias
for `type`. Native sessions consume `hub_id` for routing. This check does not
change which actions accept each field or how the daemon handles context ops.

MCP `cccc_task` rejects `action="move"` with any task edit field
(`task.update` fields other than `task_id` and `if_task_rev`, including the
`type` alias for `task_type`) as `invalid_args` before dispatch or remote
forwarding. This includes an explicit null or empty value. Use
`action="update"` with `status` to apply edits and the move in one batch.

#### `user_task_step_done`

Only an unbound user may submit this operation. Args are
`{group_id, task_id, by: "user", if_task_rev: number}`. The Web route
`POST /api/v1/groups/{group_id}/tasks/{task_id}/user-step-done` takes
`{"if_task_rev":10}` and supplies the user identity. Scope, read-only and
cookie write protections apply. A member or Chet cannot confirm for the user.

Under the Context lock check the revision and the same readiness conditions
as in `user_reply_requests_summary`, including the current dependencies.
A missing task returns `task_not_found`. A stale revision returns the usual
`task_conflict`. A matching revision that is no longer ready returns
`user_task_step_conflict` with `details: {task_id, reason: "not_ready"}`.
Both conflicts use HTTP 409. Reload before deciding what to do.

On success set `waiting_on` to `none`, clear the instruction references,
keep the task status, and emit `context.sync`. Return the committed revision
in `{task_id, rev, notification: "recorded" | "failed"}`. Attempt one
internal `system.notify` addressed to the assignee, or to the current
foreman for an unassigned task, an absent member or a task assigned to
the user. Never broadcast, wake a stopped Group, or post a message as the
user. `recorded` means the notice was appended, not that anyone read it.
If no target is available or that append fails, the step stays marked and
the response is HTTP 200 with `notification: "failed"`. A duplicate click
cannot advance the revision again or send another notice.

#### `task_list`

Args:
```ts
{
  group_id: string
  task_id?: string
  include_parent?: boolean // with task_id only, defaults to false
  read_for?: "open_tasks" // internal MCP hint for the default compatibility listing
  task_ids?: string // comma-separated exact ids, at most 100
  status?: "planned" | "active" | "done" | "archived"
  statuses?: string // comma-separated statuses for an atomic multi-column page
  query?: string
  assignee?: string // use "__unassigned__" for tasks without an assignee
  attention?: "blocked" | "waiting_user" | "handoff" | "unassigned"
  offset?: number
  limit?: number // 1..100
  include_index?: boolean
}
```

Result:
```ts
// Exact lookup when task_id is present:
{
  task: Record<string, unknown> & { children: Array<Record<string, unknown>> }
  parent?: Record<string, unknown> | null // present only with include_parent=true
  tasks_version: string
  delete_info: { allowed: boolean; total: number; reason: string }
}

// Batch exact lookup when task_ids is present:
{
  tasks: Array<Record<string, unknown>> // requested order; missing ids omitted
  tasks_version: string
}

// Paged listing when limit is present:
{
  tasks: Array<Record<string, unknown>>
  count: number
  total_count: number
  offset: number
  limit: number
  has_more: boolean
  tasks_version: string
  facets: {
    status_counts: Record<string, number>
    blocked: number
    waiting_user: number
    pending_handoffs: number
    unassigned: number
    assignees: string[]
  }
}

// Atomic multi-column listing when statuses is present:
{
  pages: Partial<Record<"planned" | "active" | "done" | "archived", {
    tasks: Array<Record<string, unknown>>
    count: number
    total_count: number
    offset: number
    limit: number
    has_more: boolean
  }>>
  tasks_version: string
  facets: {
    status_counts: Record<string, number>
    blocked: number
    waiting_user: number
    pending_handoffs: number
    unassigned: number
    assignees: string[]
  }
  task_index?: Array<{
    id: string
    title: string
    status: string
    assignee?: string | null
    parent_id?: string | null
  }>
}

// Compatibility listing when task_id, task_ids, statuses, and limit are absent:
{ tasks: Array<Record<string, unknown>>; tasks_version: string }
```

Notes:
- Returned task objects include `task_type`. Tasks with nonempty `blocked_by`
  also include read-only `open_blocked_by`, the stored dependency subset whose
  references are not completed: only `done` or `archived` with
  `archived_from=done` releases a dependency. Archiving unfinished work does not.
  Missing references keep blocking. Derivation precedes filtering and paging;
  counts, attention, and rows use that same snapshot. Stored relationships and
  dependent task revisions are unchanged when a dependency completes or reopens.
  An explicit `waiting_on=actor` or `external` still blocks independently.
- `task_id` takes precedence over other arguments, followed by `task_ids`.
  `status` and `statuses` MUST NOT be combined. A `statuses` request reads one
  task snapshot and returns every requested column at the same `tasks_version`.
- `include_parent=true` requires a nonblank `task_id`. Resolve the selected task's
  current `parent_id` in the same snapshot. Return the direct parent record without
  expanding its children or ancestors, or `parent: null` for a root task. A missing
  referenced record fails with `task_not_found`. The response's `tasks_version`
  covers both records. Each task keeps its own revision for subsequent writes.
- `include_index=true` adds an unfiltered, non-archived, lightweight task index.
  It is intended for relationship selectors; it is not a substitute for exact
  task detail.
- `read_for="open_tasks"` lets the daemon replace each done or archived task
  with just its `status` after dependency resolution and sorting. The default
  MCP list counts these tasks but never displays them. Open tasks, row order
  and `tasks_version` stay unchanged. The hint is ignored for exact lookups,
  filtered listings, multi-column reads and daemon-side pages. Unknown hints
  and requests without a hint retain the full response.
- The MCP `cccc_task` tool (`action="list"` without `task_id`) reads the compatibility
  listing with `query`, `assignee` and `attention` as its daemon filters. It
  requests `open_tasks` only without those filters, an explicit status or
  archive inclusion. An older daemon can return complete rows. MCP applies
  its own `limit` and `offset` in either case and returns one page of
  summary rows from that snapshot: `{ tasks, statuses, counts, total, offset, limit,
  has_more, tasks_version, note }`. A row keeps `id`, `title` (longer than 120
  characters it is cut and ends in `...`), `status`, `rev`, `updated_at`, checklist
  progress as `"done/total"`, and `assignee`, `priority`, `task_type`, `parent_id`,
  `handoff_to`, `blocked_by` and `open_blocked_by` (at most 10 ids each, with
  `<field>_total` when there are more) and `waiting_on` when set. An empty
  `open_blocked_by` remains explicit; notes, outcome and checklist text are read with
  `task_id`. Without `status`, rows are planned and active tasks, with `query` also
  done ones, and `include_archived=true` adds archived tasks; an explicit `status`
  lists that status only. Rows keep the compatibility listing's order, most recently
  updated first. `counts` covers every status of the tasks that matched `query`,
  `assignee` and `attention`. `limit` (rows, default 50, 1..100) and `offset`
  (default 0) apply after the status filter; a caller paging on restarts from offset 0
  when `tasks_version` changes.
- With `task_id`, MCP `cccc_task` keeps the selected task in full and projects each
  entry of `children` as the same summary row. A non-empty child list adds the same
  `note`. Read a subtask's notes and checklist with its own `task_id`. The daemon's
  response and Web task tree retain full child records.
- On an exact MCP read, `include_parent=true` requests that same parent record.
  Unless `include_archived=true`, the MCP tool still rejects an archived selected
  task with `archived_hidden` and replaces an archived parent with `parent: null`
  and `parent_hidden: "archived"`. An absent `parent` field does not establish that
  a task has no parent. The tool rejects an incomplete combined read if the
  daemon or remote Hub omits the requested field. The option is valid only
  on reads by task ID. MCP rejects `include_parent=true` on writes before
  dispatch, including when forwarding to a remote Hub.
- For MCP task lists, a null or blank `task_id` counts as omitted and list filters
  remain in effect; a non-string, non-null value fails with `invalid_args`.
- Split `query` on whitespace. Each term must occur as a substring of the task ID,
  title, outcome, notes, assignee, priority, handoff target or the text of a
  checklist item, including completed items. Lowercase both sides for comparison.
  Terms may match different fields or items of the same task in any order. A
  single term cannot span fields or items. Item IDs and statuses are excluded.
  A blank query does not filter tasks. Each matching task is listed at most once.
- Filters are applied before pagination. Planned tasks sort newest-created first;
  other columns sort most-recently-updated first, with numeric task id as a stable
  tie-breaker.
- `offset` requires `limit`. `tasks_version` is the task-specific revision, not
  the broader context revision. Clients MUST discard a continuation response
  and restart all loaded pages when it differs from the initial page revision.

`presence_get` has been removed. Agent state is returned in `context_get.result.agent_states`.

#### Repository backlog

The backlog is a user-owned UTF-8 Markdown file in an attached project, not a
second Context task store. Git tracking is optional. Selecting a file does not
rewrite it. Reads MUST NOT assign IDs, create files or start runtime work.
Configuration is scoped per Group attachment, stored as
`backlogs[scope_key] = {path}` in the Group document. All entry operations are
serialized as Group writes, but arbitrary external editors do not share that
lock.

All operations take `group_id` and the usual port-bound `by`. Reads and entry
mutations require Group membership. Selecting/creating the file or changing
local Git exclusion requires the user or foreman. `backlog_get` defaults to the
caller's effective scope and accepts explicit `scope_key`; other operations
require the snapshot's `scope_key` and `scope_url`. A missing or empty
`scope_key` or `scope_url` on those operations fails with `invalid_args`; a
`scope_url` that differs from the attached scope, or a missing attachment,
fails with `scope_conflict`. Entry mutations, promote and exclude MUST also echo snapshot.path;
changing the configured file invalidates a pending edit even if both files have
identical content. Paths remain inside the selected workspace, including symlink
resolution. Public exhibit Web MUST reject all backlog routes, including GET.

Operations and additional arguments:

| Operation | Arguments | Effect |
| --- | --- | --- |
| `backlog_get` | `scope_key?`, `scope_url?` | Read snapshot; missing configuration/file is an empty state |
| `backlog_use` | `path` | Select existing text file without rewriting it |
| `backlog_create` | `path`, `keep_local?:boolean` (default true) | Create Open/Closed template only if absent, configure it |
| `backlog_exclude` | `path` | Add a literal rooted local Git exclude rule; never untrack a file |
| `backlog_add` | `path`, `section`, `title`, `body`, `if_file_sha256?` | Add topic with stable ID to existing unique section, except Closed |
| `backlog_edit` | `path`, `entry`, `title`, `body`, `if_file_sha256` | Replace selected topic only |
| `backlog_move` | `path`, `entry`, `section`, `if_file_sha256` | Move topic to an existing section, except Closed |
| `backlog_close` | `path`, `entry`, `outcome`, `if_file_sha256` | Append dated outcome, move to Closed; create that section if absent |
| `backlog_promote` | `path`, `entry`, `if_file_sha256`, `task` | Create execution task from topic, or reuse its unfinished task |

`entry` is exactly `{id:string}` or `{line:number}`. Lines are 1-based heading
positions from the same SHA snapshot, used only for entries without an ID. ID
selectors are stable across title edits and moves. Duplicate IDs or target
section names are ambiguous and MUST reject the corresponding write. New IDs
use 12 random lowercase hex digits, checked for collision in the file. Reads
report missing/malformed IDs instead of repairing them. `task` carries the
Context `task.create` fields except `op` and `source`, which the daemon supplies.
Peer assignment restrictions apply unchanged.

The snapshot includes `configured`, `scope_key`, `scope_url`, `path`, `exists`,
`sha256`, `git`, `problems`, and ordered `sections`. Each section has `name`,
`line`, `closed`, and `entries`; each entry has `id` (nullable), `title`, `line`,
`body`, `problems`, and linked task summaries. `body` is the raw Markdown after
the heading line. An unnamed preamble section is always present. Git facts
(`repository`, `tracked`, `ignored`) are advisory; null means unavailable.
Files are limited to the workspace text-read limit (1 MiB). Mutation responses
return the fresh snapshot and `entry_id` where applicable; promote also returns
`task_id` and `reused`.

Column-zero `## ` headings define sections; `### ` headings define topics.
Fenced code headings are ignored. Topic subheadings use `####` or deeper.
Section names and order are user-defined; only exact `Closed` denotes finished
topics. IDs are trailing heading comments: `<!-- id: 3f9a1c07b2e4 -->`.
Unrelated bytes are preserved. Submitted replacement text follows the file's
newline style. An unclosed fence or structural heading in a replacement body is
rejected. Titles and outcomes must be nonempty single lines. Close uses the
daemon machine's local date; task completion alone never closes a topic.

Existing-entry writes require the whole-file SHA256, not just an entry-body
hash: a section move must invalidate old edits too. Stale writes fail with
`backlog_file_conflict` and current `details.sha256`. Each successful file write
returns the new SHA. Hash checking plus atomic replacement fences writes in the
same process; another process/editor can race between the check and replace.
There is no cross-editor transaction or merge.

Promote validates permissions/task fields before writing a missing ID, then
creates the task through existing Context semantics. It stores
`source:{scope_key,path,entry_id}` only on the task, never a private task ID in
the Markdown. `client_request_id` is passed through for task-create retry
identity, including tasks already completed; a token for another source is
rejected. A retry under the token of the same source reuses its task even when
the title was edited since. Reusing an unfinished same-source task is deduplication, not a
substitute for the retry token. A missing ID can have been saved even when task
creation later fails. Callers MUST reload before retrying an unknown result.

File/configuration changes append `context.sync` with `changes` containing
`{op:"backlog.<action>",path,entry_id?}`, and
`backlog:{scope_key,path,sha256}`. Event.scope_key identifies the file's scope.
These file events do not fabricate a Context `version`, or include topic body
or title. Promote's actual Context write emits its own ordinary versioned
event. Consumers MUST reload the backlog explicitly; reloading Context alone
does not refresh a file. External edits have no event and become visible on
reopen, reconnect or explicit refresh; this interface does not watch files.

Failures after known writes use `backlog_partial_failure` with
`details:{applied:{file?:{path,sha256,entry_id?},configured?:boolean,excluded?:boolean},next:"reload",cause_code}`.
An event-append failure must report the file as applied rather than claim the
edit did not happen. Other errors include `backlog_not_configured`,
`backlog_not_found` (also a missing create parent), `backlog_invalid_file`,
`backlog_invalid_entry`, `backlog_ambiguous`, `backlog_git_unavailable`,
`backlog_tracked`, `scope_conflict`, and existing permission/task conflicts.
Local Git exclusion is not a privacy guarantee or a Git commit.

Entry errors expose stable `details.reason`: `entry_not_found`,
`section_not_found`, `ambiguous_entry`, `ambiguous_section`,
`unterminated_fence`, `invalid_title`, `structural_body`, `invalid_outcome`,
`closed_target`, or `entry_problem`. These distinguish a stale selection from
invalid new text without matching an English message.

An actual task transition into done can return
`backlog_followup:[{task_id,source,note}]` from `context_sync`, offering an
explicit source update only if the result affects that topic. It does not read
the source or assert it remains open. Repeated done, archive and restoring
already-finished history produce no follow-up.

### 8.9 Structured Runtime State

#### `headless_status`

Args:
```ts
{ group_id: string; actor_id: string }
```

Result:
```ts
{ state: Record<string, unknown> }
```

For an admitted managed turn, settlement MUST follow the registered session's
matching thread and turn. A structured headless stream MUST record one terminal
outcome: `headless.turn.completed`, `headless.turn.failed`, or
`headless.turn.cancelled`. Native terminal sessions retain their existing
successful-turn projection; published failures or cancellations MUST NOT create
duplicate turn terminals. On the generic ACP path, when CCCC has asked to
cancel an admitted prompt, the prompt's response settles the turn as cancelled
if it carries a cancelled or successful stop reason (such as `end_turn`),
because an agent may answer a cancel that way or finish while the cancel is in
flight. A JSON-RPC error, a missing stop reason or any other stop reason (such
as `max_tokens`) in that response settles it as failed with a bounded,
private-value-redacted reason; the cancel request alone does not prove that the
turn was cancelled.
For Pi RPC sessions, identified `tool_execution_start` and
`tool_execution_end` events project to `headless.activity.started` and
`headless.activity.completed` under one turn-scoped `activity_id`. Failed
calls finish that activity with a failure summary; they do not themselves
fail the model turn. Anonymous titles and streaming tool-result updates stay
transient. The journal retains the tool name and category, with at most a
program/subcommand or file basename of up to 64 characters after private-value
redaction; a longer one is omitted rather than cut. Command arguments,
directories, tool inputs and results are not copied.
Only simple shell commands receive a program/subcommand detail; commands with
shell substitutions or control syntax retain just the tool name, because word
splitting alone cannot safely identify their executable.
For structured managed sessions on the generic ACP path, a `tool_call` that is
pending, in progress or without a status projects to
`headless.activity.started`, and a `completed` or `failed` status, on the
`tool_call` or a later `tool_call_update`, projects to
`headless.activity.completed` under one turn-scoped `activity_id` from the
call's non-empty `toolCallId`. Only titled calls in the active turn are
projected. A finish with no recorded start is still projected, because an
adapter may send only updates. Other updates, and statuses outside ACP's
vocabulary, stay transient. The journal keeps only the title, private-value
redacted and at most 400 characters; a longer title is recorded as
`Tool call` rather than cut. Tool inputs and results are not copied.
Managed failure diagnostics and both tool projections judge private values by
origin. Every value of the member's explicit launch environment counts,
whether it comes from public or private settings or a linked Profile. Only the
fields the launch overwrites (`CCCC_HOME`, `CCCC_GROUP_ID`, `CCCC_ACTOR_ID` and
`CCCC_CLI`) are exempt. An explicit `PATH` is protected both as configured and
as passed to the provider after CCCC prepends its PATH entry.
Inherited values count under credential names or when they carry authorization
headers or URLs with user information. This includes a proxy address with user
information and an implicit HTTP scheme under `HTTP_PROXY`, `HTTPS_PROXY` or
`ALL_PROXY`. An inherited shell level, locale or home directory stays readable.
Common credential shapes such as bearer tokens are redacted as well. The displayed
diagnostic's private values do not change the adapter's ACP prompt admission policy.

Headless journal snapshots restore historical output only; replay MUST NOT
overwrite current Actor or Group runtime state. Independent live streams can
also deliver an older journal event after newer daemon-owned status; clients
MUST retain that event as history without overwriting newer state or retiring
another active turn's output. Native successful turns may
update daemon-owned status without appending a corresponding journal event.
Output settlement is independent of status freshness: a matching turn terminal
MUST close its own stream even if a newer status snapshot arrived first. A
session-stop event MUST clean up that Actor's live output when the daemon already
reports it stopped, without replacing the authoritative stopped snapshot or
reviving the Actor. Late terminals MUST NOT close another turn's output.
Cancelled or interrupted turns settle to `idle`, while provider failures settle
to `error` with a nullable `reason`; Actor listing exposes the same reason through
`effective_working_reason`. That reason MUST be bounded and private-value-redacted
before journal or status publication, using selected diagnostic text rather than
arbitrary nested provider payloads. A later normal status transition clears the
old reason. Cancellation closes the transient stream and its replay boundary
without claiming a fault; completion of a protocol turn does not prove the
business task succeeded or that the provider process stopped.

#### `headless_control_state` / `headless_control`

Read returns `{ state: null | { generation, runtime, runtime_mode, runner, running, working, permissions } }` for the actual managed session. `working` reports whether a cancel had a target when read: a running turn or, for an ACP session, a prompt CCCC finished writing that has not ended, including before the provider reports the turn started. A prompt whose write has not completed does not count. `{ action:"cancel" }` acts on the turn current when the daemon handles it, which may have ended since the read. The Web port exposes GET/POST `/api/v1/groups/{group_id}/actors/{actor_id}/headless/control`. Read does not create a session. Write requires `by="user"`, exact `generation` and `{ action:"permission", request_id, allow:boolean }`, `{ action:"interaction", request_id, response }` or `{ action:"cancel" }`. Permission metadata contains the pending operation for user review, never private environment/configuration. For a still-running Cursor CLI session retained during an upgrade, pending `cursor/ask_question` and `cursor/create_plan` requests remain explicit user decisions. Metadata uses `kind=question` with `questions` or `kind=plan` with `overview` / `plan`; responses contain the documented Cursor `outcome` (answered/skipped/cancelled or accepted/rejected/cancelled). Answers MUST match all pending question IDs and allowed option IDs/cardinality. CCCC MUST bind pending interactions to the active session generation and turn, retire them on cancellation/completion/disconnect, and reject arbitrary RPC replies. Pi extension interactions use `kind=pi_confirm`, `pi_select`, `pi_input` or `pi_editor` with bounded provider title/message/options/placeholder/prefill. Confirmation uses the permission action with boolean `allow`; select/input/editor use the interaction action with `{value:string}` or `{cancelled:true}`. Unrecognized fields MUST NOT be forwarded to the provider. Select values MUST match an advertised option. These are explicit extension decisions, not a claim of native filesystem sandboxing. Voice structured controls use the same interaction action and validator. `request_id` MUST be an opaque CCCC-generated token unique to each pending interaction and bound to its exact turn; clients MUST echo it unchanged. Provider JSON-RPC ids remain private to the adapter and MUST NOT serve as these tokens, because providers may reuse them across turns. Stale tokens, generations and settled requests fail without modifying another session. Cancellation stops the current turn; ordinary queued Group messages remain owned by the ledger.

For interactive ACP `session/request_permission` requests with multiple
`allow_once` or multiple `reject_once` options, the `kind="permission"` entry
includes `choices: string[]` in provider order. The title carries the question
text when available. The list includes only named one-time options with IDs.
The user answers through `action="interaction"` with
`response: { choice_index: number }`, a zero-based index into that request's
`choices`. The session owner MUST send the corresponding original `optionId`.
It MUST reject a boolean, an out-of-range index or an ambiguous ID without
answering or retiring the request. Neither Actor nor Chet controls can grant
a persistent permission through this choice. Ordinary allow/deny requests and
automatic policies retain their existing behavior.

For Pi, `permissions` lists only interactions whose provider-supplied timeout
has yet to elapse, together with interactions that have no timeout. Expired
requests are retired before checking incoming interaction capacity and identity.

#### `headless_set_status`

Args:
```ts
{ group_id: string; actor_id: string; status: "idle" | "working" | "waiting" | "stopped"; task_id?: string | null }
```

Result:
```ts
{ state: Record<string, unknown> | null }
```

### 8.10 System Notifications (Not Chat)

#### `system_notify`

Args:
```ts
{
  group_id: string
  by?: string
  kind?: string
  priority?: "low" | "normal" | "high" | "urgent"
  title?: string
  message?: string
  text?: string                 // further body; delivery shows title, message and text in that order
  target_actor_id?: string | null
  im_visibility?: "internal" | "public" // default: "internal"
  context?: Record<string, unknown>
  to?: string[]
  client_id?: string
  related_event_id?: string
}
```

`system.notify` is internal by default. An IM bridge may forward it only when
`im_visibility="public"`; actor-targeted notifications are never eligible for
external IM delivery. Producers must opt in explicitly instead of relying on
`to`, `actor_id`, or `target_actor_id` inference.

The caller is the event's `by`, and recipients follow the routing rules in
CCCS §7.1. `target_actor_id` (and a legacy `actor_id`) must be a string or
null, and `to` a list of strings or null; the operation rejects other types with
`invalid_args` instead of reading them as no target, which would be a
broadcast. Port authority such as `_cccc_native_binding` is checked before
dispatch and is not stored in the event. The MCP `cccc_notify` tool's `actor_id`
names the caller; the port resolves it into `by` and does not forward it. The
tool sends internal notifications only and refuses any other `im_visibility`.

Result:
```ts
{ event: CCCSEventV1 } // kind="system.notify"
```

There is no generic notification acknowledgement operation. Domain workflows
must expose domain lifecycle operations; chat reply obligations use
`request_reply` and `reply_request_cancel`.

### 8.11 Terminal Diagnostics and Attach

#### `terminal_tail`

Args:
```ts
{ group_id: string; actor_id: string; by?: string; max_chars?: number; strip_ansi?: boolean; compact?: boolean }
```

MCP `cccc_terminal` with `action="tail"` names the terminal in `target_actor_id`.
The MCP port maps it to IPC `actor_id` and keeps the authenticated caller in
`by`, including for native sessions. The Group's transcript visibility checks
use that caller and the selected terminal.

`max_chars` limits the final returned Unicode text. Implementations MUST render the complete
retained PTY backlog before applying this limit; truncating the raw ANSI/VT byte stream first can
start replay inside an escape sequence or incremental screen update and produce corrupt snapshots.

Result:
```ts
{ group_id: string; actor_id: string; warning: string; hint: string; text: string; end_cursor: number }
```

`end_cursor` is the exclusive raw PTY byte cursor captured with the backlog used to produce
`text`. A terminal client MAY display the rendered snapshot and then attach its live stream with
`since=end_cursor`; the stream must replay output produced after the snapshot so the transition is
gap-free.

#### `terminal_snapshot`

Return a bounded rendered screen snapshot and the exact raw cursor boundary used to render it.
This operation is intended for diagnostics; interactive clients use `terminal_replay` so they can
rebuild scrollback from the original ANSI stream.

Args:
```ts
{ group_id: string; actor_id: string; by?: string; limit_bytes?: number }
```

Result:
```ts
{ data: string; start_cursor: number; end_cursor: number }
```

The implementation MUST apply the same group transcript visibility policy as `terminal_tail` and
`terminal_history`.

#### `terminal_replay`

Return one bounded page of raw ANSI output from the active PTY session's in-memory ring. This
operation MUST NOT read the durable archive or a completed session. The first request atomically
captures a UTF-8-complete `replay_end_cursor`. Callers pass that value back as `end_cursor` on every
following page, so output produced during replay cannot extend the initial replay loop.

Args:
```ts
{ group_id: string; actor_id: string; by?: string; after?: number; end_cursor?: number; limit_bytes?: number }
```

Result:
```ts
{
  replay_end_cursor: number
  history: {
    data: string
    start_cursor: number
    end_cursor: number
    has_more: boolean
    cursor_expired: boolean
  }
}
```

The default page limit is 512 KiB. `history.has_more` is relative to the fixed
`replay_end_cursor`, not the moving live tail. The implementation MUST apply the same group
transcript visibility policy as `terminal_tail` and must leave an incomplete UTF-8 suffix for a
later live page.

#### `terminal_history`

Args:
```ts
{ group_id: string; actor_id: string; by?: string; before?: number; render_before?: number; limit_bytes?: number; strip_ansi?: boolean; compact?: boolean }
```

Result:
```ts
{
  group_id: string
  actor_id: string
  warning: string
  hint: string
  text: string
  start_cursor: number
  end_cursor: number
  has_more: boolean
  cursor_expired: boolean
}
```

For backward paging of rendered text, pin the first response's `end_cursor` as
`render_before` on subsequent requests. `before` and `limit_bytes` select the next
older page's start, while the returned range extends through `render_before`.
The server renders that contiguous range once; clients replace their previous
rendering rather than concatenate independently rendered pages. The cumulative
range is limited to 50 MB and excludes output written after the pinned end.
If retention or terminal clear overtakes the pinned range, return an empty
page with `cursor_expired=true`, `has_more=false`, and both cursors at the pinned
end, not `invalid_args`. Clients retain already displayed text when the older
cursor does not advance and show the existing expired-history warning.
Omitting `render_before` preserves the existing per-page contract.
With `strip_ansi=true`, history text preserves inferred pre-redraw frames in
chronological order (blank-line separated), including overwritten and erased
screens. Identical consecutive frames are collapsed; these are inferred terminal
states, not timestamped captures. Rendered frames are bounded to 50 MB; exceeding
that display budget inserts an explicit omission marker before the retained
newest frames. Scrolled-off history lines are retained separately from the 4,096-row screen,
so expanding a cumulative range MUST NOT silently discard previously returned
newer lines. This scrollback uses the same display budget and omission marker.
This does not modify raw `history.data`, cursor semantics,
`terminal_tail`, or live snapshots.

#### `terminal_since`

Args:
```ts
{ group_id: string; actor_id: string; by?: string; after: number; limit_bytes?: number }
```

Result:
```ts
{
  history: {
    data: string
    start_cursor: number
    end_cursor: number
    has_more: boolean
    cursor_expired: boolean
  }
}
```

The cursors count raw PTY bytes. Because `data` is transported as UTF-8 JSON text, an
implementation MUST NOT advance `end_cursor` through an incomplete UTF-8 code point. It MAY return
up to three bytes beyond `limit_bytes` to finish a code point. If the retained stream currently ends
inside a code point, it returns the complete prefix and leaves the incomplete suffix for a later
call.

#### `terminal_clear`

Args:
```ts
{ group_id: string; actor_id: string; by?: string }
```

Result:
```ts
{ group_id: string; actor_id: string; cleared: true }
```

#### `debug_tail_logs`

Tail daemon/web/im-bridge log files or the daemon diagnostics log (developer mode).

Args:
```ts
{ component: "daemon" | "ccccd" | "daemon_diagnostics" | "web" | "im" | "im_bridge"; group_id?: string; by?: string; lines?: number }
```

Result:
```ts
{ component: string; group_id: string; path: string; lines: string[] }
```

Notes:
- `daemon_diagnostics` reads the diagnostics log of a daemon started by the `cccc` CLI: `ccccd-diagnostics.log` and its previous file `ccccd-diagnostics.log.1` in the daemon directory, each at most 1 MiB. `lines` counts across both files, oldest first. Reading, clearing and rotation hold the same lock. A daemon started through the library's `run()` does not install it; an embedding application may opt in with `run_with_diagnostics()`.
- Each line is a JSON object whose `kind` is `start`, `rotation` or `event`, with `ts`, `version` and `source_id`. An `event` line adds `level`, `module` and `line`, and when known `file` (relative to the source tree), `group_id`, `actor_id`, `event_id`, `code` and `action`. Only WARN and ERROR events from the daemon, core and runtime crates are recorded, with one exception. On Linux with glibc, the daemon schedules a request to the allocator to return unused pages to the system at five-minute intervals, the first five minutes after it starts, and records an INFO event with `action` `memory_trim` for the first of these and for any that takes longer than 200 ms. That event adds `duration_ms` (integer milliseconds), optional `rss_before_kib` and `rss_after_kib` (integer KiB estimates read from `/proc/self/status`, present only when they could be read) and `trim_released` (boolean, whether the allocator reported returning memory). A request or maintenance task that takes 1 s or more from asking for its dispatch permit to the end of its handler records a WARN event with `action` `slow_dispatch` once the permit is released. It adds `op` (the operation name, `unknown` for an unrecognized operation, or `delivery_drain` or `automation_group_tick` for maintenance), `permit` (the permit kind) and three integer millisecond fields: `permit_wait_ms` (until permit acquisition returns, including the check whether a `reply` crosses Groups), `worker_wait_ms` (from acquiring the permit until the handler starts on a worker thread) and `handler_ms`. Its `group_id` comes from the request's `group_id` argument or from the Group under maintenance. It is included only if it starts with `g_`, contains only ASCII letters, digits and underscores, and is at most 64 bytes long. This check does not verify that the Group exists. Message text, error text, paths and provider output are never recorded; `code` and `action` come from fixed allow-lists.
- Repeats with the same level, source location, Group, Actor, code and action, and for `slow_dispatch` the same `op`, are written at most once a minute; the next written line carries `suppressed`, the number held back. Repeats held back when the repetition stops are not written.
- Diagnostics are best effort: a write that finds the in-process writer or the file lock busy is skipped rather than waiting for it. A single write may still be delayed by the filesystem, and a write error does not change the result of any daemon operation. The `daemon` log (`ccccd.log`) is separate and not bounded by these limits.

#### `debug_clear_logs`

Truncate daemon/web/im-bridge log files or the daemon diagnostics log (developer mode). `daemon_diagnostics` clears both of its files.

Args:
```ts
{ component: "daemon" | "ccccd" | "daemon_diagnostics" | "web" | "im" | "im_bridge"; group_id?: string; by?: string }
```

Result:
```ts
{ component: string; group_id: string; path: string; cleared: true }
```

#### `term_resize`

Args:
```ts
{ group_id: string; actor_id: string; cols: number; rows: number; attachment_id?: number }
```

`cols` MUST be in `10..=65535` and `rows` MUST be in `2..=65535`; invalid or
missing dimensions return `invalid_size` without resizing the PTY.
When `term_attachment_status=true`, WebSocket attachment bridges MUST include the
positive `attachment_id` returned by `term_attach`. The daemon atomically verifies
that the attachment is still the current writer before resizing; a stale or viewer
attachment returns `terminal_not_writer`. Legacy clients and daemons that advertise
the capability as false omit the field.

Result:
```ts
{ group_id: string; actor_id: string; cols: number; rows: number }
```

#### `term_attachment_status`

Optional extension, advertised by `ping.capabilities.term_attachment_status`.
Clients MUST NOT assume this operation is available when that capability is false.
The `group_id` and `actor_id` must identify a Group member with a PTY. The same
target requirement applies to `terminal_status` and `terminal_write`.

Args:
```ts
{ group_id: string; actor_id: string; attachment_id: number }
```

Result:
```ts
{ terminal_writable: boolean; cols?: number; rows?: number }
```

When the holder can report the current PTY size, `cols` and `rows` are present
together. A retained owner without size reporting can still report writer ownership.

#### `term_attach` (streaming upgrade)

Args:
```ts
{
  group_id: string
  actor_id: string
  since?: number
  mode?: "control" | "viewer"
  takeover?: boolean
  bootstrap?: "snapshot_v1"
  cols?: number
  rows?: number
}
```

Result (handshake):
```ts
{
  group_id: string
  actor_id: string
  attachment_id?: number
  terminal_mode: "control" | "viewer"
  terminal_writable: boolean
  terminal_size_updates?: boolean
  writer_replaced: boolean
  replay_cursor: number
  replay_end_cursor: number
  initial_output?: {
    kind: "replay" | "snapshot"
    bytes: number
    cursor: number
    cols?: number
    rows?: number
  }
}
```

After a successful handshake, the connection becomes a terminal stream (see §4.4).

Notes:
- `term_resize` MUST be sent over a separate daemon connection (the PTY stream is not NDJSON).
- `term_attach` returns `not_pty_actor` when the actor is not effectively running on the PTY runner. An Actor's own PTY stays reachable, running or kept after it exited, until a launch replaces it, whatever Runtime was saved since.
- Control mode MAY recreate a missing native terminal for an already-running managed Actor whose current owner exposes a native terminal, without replacing its provider. Viewer mode only attaches to an existing terminal; it MUST NOT launch one. Neither mode starts a stopped provider.
- Saving a headless runner for the next launch does not disconnect a running
  managed session's PTY. Terminal attachment and terminal operations with
  explicit `by: "user"` follow that session's actual surface. The Web port
  requests this for transcript reads only where terminal viewing is enabled.
  This does not grant member tools additional transcript or terminal access.
- `attachment_id` and `initial_output` are optional extensions. Callers MUST
  consult `ping.capabilities.term_attachment_status` and
  `ping.capabilities.term_attach_snapshot_v1` before depending on them. The
  baseline handshake always provides replay cursors and streams retained output
  from `replay_cursor` through `replay_end_cursor` before live PTY bytes.
- `terminal_size_updates=true` means the holder of this attachment supports
  current PTY size reporting. A controller forwarding an attach from a retained
  owner MUST preserve that owner's field. The WebSocket bridge passes it through
  in opcode `3`. A missing or false field selects local viewport fitting after
  snapshot parsing.
- A successful `term_attach` owns a dedicated connection and MUST NOT be returned
  to an NDJSON request pool. Rust daemon and Web implementations use this raw
  stream directly; terminal output is not transported through polling RPCs.
- `replay_cursor` and `replay_end_cursor` MUST come from the same backlog snapshot that is queued
  for this attachment; sampling either cursor before the actual attach is not sufficient.
- For `initial_output.kind="replay"`, bytes in `[replay_cursor, replay_end_cursor)` are retained history. Clients MUST NOT send
  terminal-generated query replies while rendering that historical range; only live output after
  `replay_end_cursor` may generate PTY input.
- For `initial_output.kind="snapshot"`, `replay_cursor`, `replay_end_cursor`, and
  `initial_output.cursor` MUST be equal. Exactly `initial_output.bytes` bytes at the start of the
  upgraded daemon stream encode the ANSI snapshot and do not consume raw cursor space. All bytes
  after that payload are raw PTY output beginning at `initial_output.cursor`.
- `cols` and `rows` are optional snapshot-size hints (`10..=4096` and `2..=4096`). The Rust daemon
  applies them only to a control attach with `takeover=true`; viewer and non-takeover attaches do
  not resize the shared PTY. Writer registration, this initial resize, and initial-output capture
  MUST be serialized as one runtime operation so concurrent takeovers cannot return a snapshot at
  another controller's dimensions.
- The WebSocket bridge maps a negotiated snapshot to opcode `7` in one binary frame. The browser
  MUST resize its local xterm parser to the advertised snapshot `cols`/`rows` when present, reset
  xterm, parse that frame, and only then commit/ack `initial_output.cursor`. A
  non-writing browser with size updates enabled keeps the PTY's grid after
  parsing. A viewer MUST NOT resize the shared PTY. Opcode `1` remains raw
  replay/live output, and its payload length advances the raw cursor.
- With size updates enabled the WebSocket bridge sends server-to-browser
  opcode `2` with `{cols, rows}` on an observed size change, or when it first
  reads a size without snapshot dimensions to compare against. This frame does
  not advance the raw output cursor. The browser accepts columns in
  `10..=4096` and rows in `2..=4096` for this frame. Client-to-server opcode
  `2` requests a resize under the writer checks on `term_resize`.
- A WebSocket bridge MAY negotiate `output_flow=ack_v1`. The attach frame then advertises
  `output_flow_control.protocol="ack_v1"` and a bounded `window_bytes`. After xterm has parsed an
  output frame, the browser sends opcode `5` with `{cursor}`. The bridge MUST bound unacknowledged
  output and MUST continue accepting input while replay is waiting for acknowledgements. Clients
  and bridges that do not negotiate this extension retain the legacy stream behavior.
- The WebSocket bridge sends opcode `6` with `{terminal_writable}` whenever takeover or disconnect
  changes the attachment's writer ownership. Clients MUST update their writable state from this
  frame instead of retaining the handshake value for the lifetime of the connection.
- `terminal_state_query=true` in the attach frame means the WebSocket bridge answers a
  client-to-server opcode `6` with a current opcode `6` frame. A browser can then tell an idle
  terminal from a connection that died without a close. The bridge MUST NOT forward the question
  to the PTY.

**Group terminals.** A Group terminal is an administrator-operated shell in the Group's workspace.
The daemon runs at most one such shell per Group, independently of Group actor
state. Local IPC trusts its caller to supply the caller identity. Administrator
operations require a real `group_id` and explicit `by: "user"`. They reject
requests carrying a native or Web actor binding or `_voice_origin`. Web verifies
the current instance administrator before granting access and during each
attachment. Member terminal operations cannot address a Group terminal.

The daemon starts the shell in the canonical directory of the active workspace
at the time of explicit start. Without a usable directory, start fails with
`group_workspace_unavailable` or a runtime error. A running shell retains its
working directory if the active workspace changes. On Unix the default is the
account's login shell. On Windows the daemon selects PowerShell from the
installation environment. The launch sets the daemon's `CCCC_HOME` and filters
out other inherited `CCCC_*` settings. It carries no actor identity.

Each new shell receives `CCCC_CLI_TERMINAL` with its owning Group ID, terminal
generation and CCCC home path. The first two colons separate the fields. The
CLI ignores this selector when using a different home. Alternate paths to the
same directory, including symbolic links, keep the terminal selection. The
selector confers no authority and does not set the MCP binding or process
attribution. The shell and its descendants share the CLI selection for that
generation. It starts at the owning Group. An explicit Group argument or a nonempty
`CCCC_GROUP_ID` takes precedence. Without a terminal selector the shared
default still applies. `cccc active` and the mark in `cccc status` show the
effective choice.

Successful `cccc use`, `cccc attach` and `cccc group create` commands update
the shared default. They also update the calling terminal's selection unless
a nonempty `CCCC_GROUP_ID` overrides it. A process with its own Group, including
a member that inherits the selector, neither reads nor writes that selection.
`group_use` only chooses a workspace. Without a record for this generation
under the owning Group's `state/pty/`, the terminal targets its owning Group.
An unreadable or invalid selection must not silently target the shared default.
Reattachment keeps the selection. Opening a replacement shell creates a new
generation. Descendants that outlive the original shell keep their selection
until the owning Group is deleted. Group copies exclude these selections.

Disconnecting a browser detaches that client. Exiting the shell, explicitly
closing the terminal, deleting or resetting the Group, or an ordinary daemon
shutdown ends the session. A terminal started under an independent
owner keeps running during `shutdown_preserving_agents` and can be attached
again at the same generation. A shell started by an earlier daemon with local
ownership ends when that daemon stops.
On Unix, closing hangs up the shell so it can notify its jobs. Processes
deliberately started to outlive the shell may continue to run.
Stopping or pausing the Group's actors leaves its terminal open. Terminal input
and output are not recorded in the Group ledger. Retained output is kept in
memory for live attachments and reconnects to the current generation.

The administrator can invite one local member or Chet into a running
generation. The invited session may read the screen and write to the same PTY.
The user may pause its writes, end its access, or approve a temporary exclusive
step. The invitation, receipts, and recent writes are in memory and end with
the terminal. Removal, restart, or loss of the invited runtime ends its access.
For a retained shell, the previous owner's controller epoch ends its
invitations, read versions, approvals and attachments. Successors check that
previous input has left the input lane before granting new writer access.
The same shell keeps its input state and any interrupted-paste protection.

#### `group_terminal_status`

Args: `{ group_id: string, by: "user" }`. Returns
`{ group_id: string, running: boolean, generation: string | null, collaboration?: GroupTerminalCollaboration }`.
This read also returns `chet_available: boolean`, based on whether the daemon
currently holds a live Group terminal lease for Chet. An invitation rechecks
availability when the request is handled.
When the Group has no running terminal, returns `running: false` and
`generation: null`. Reading status never starts a shell.

```ts
type GroupTerminalCollaboration = {
  rev: number
  invited: { kind: "member", actor_id: string } | { kind: "chet" } | null
  paused: boolean
  lock: { request_id: string, reason: string, minutes: number, expires_at_ms: number | null, held: boolean } | null
  interrupted_paste_id: string | null
  recent_writes: { at_ms: number, action: "run" | "keys", text: string, result: "written" | "uncertain" }[]
}
```

`rev` is monotonic within the generation. A consumer should ignore a status
from an older revision or a different generation. Recent writes are newest
first and show only attempts that put bytes into the PTY.

#### `group_terminal_start`

Args: `{ group_id: string, by: "user", cols?: number, rows?: number }`.
Starts a terminal with a new opaque generation and returns the status above.
If the Group already has a running terminal, returns its current generation.
When supplied, both dimensions must be integers (`cols`: 10–4096,
`rows`: 2–4096). The default is 120 columns and 32 rows. If another runtime
is starting, the server retries briefly between dispatches, and can return
`runtime_start_busy` before creating a terminal.
Only an explicit start request may start a shell.

#### `group_terminal_attach` (streaming upgrade)

Args: `{ group_id: string, generation: string, by: "user", since?: number,
bootstrap?: "snapshot_v1", cols?: number, rows?: number,
mode?: "control" | "viewer", takeover?: boolean }`.
Attaches to an existing running terminal at the exact generation. Snapshots,
output and cursors follow `term_attach`. On the input stream each frame is
a four-byte unsigned big-endian length followed by that many PTY bytes
(1 through 67,108,863). A frame must arrive complete before it is considered
for writing. One frame holds the same input gate used for an agent's write.
The response includes the actual Group ID and generation, and omits `actor_id`.
Reconnects to a live generation can have new attachment IDs without creating
new shells. Fails with `group_terminal_closed` when no shell is running or
`group_terminal_changed` when the generation is stale.

#### `group_terminal_attachment_status`

Args: `{ group_id: string, generation: string, by: "user", attachment_id: number }`.
Returns `{ terminal_writable: boolean, collaboration: GroupTerminalCollaboration }`
for the given attachment to the exact running generation. An exclusive step
blocks user keystrokes without transferring attachment ownership. Web treats
an unverified writer as read-only.

#### `group_terminal_resize`

Args: `{ group_id: string, generation: string, by: "user", attachment_id: number,
cols: number, rows: number }`. Only the current writer of the exact generation
can resize it. Returns `{ cols: number, rows: number }`. Uses the dimension
bounds of `group_terminal_start`. A viewer receives `viewer_only`.

#### `group_terminal_stop`

Args: `{ group_id: string, generation: string, by: "user" }`. Closes and
terminates the running shell of that generation, and returns the status above.
An already closed terminal remains closed. A different running generation is
preserved and returns `group_terminal_changed`.

#### Group terminal collaboration controls

All controls take `{ group_id: string, generation: string, by: "user" }`
and return the current terminal status. They operate only on its exact generation.

| Operation | Extra arguments | Effect |
| --- | --- | --- |
| `group_terminal_invite` | `invitee: { kind: "member", actor_id: string } \| { kind: "chet" }` | Invite the indicated live local session. Replaces any other invitation. |
| `group_terminal_end_collab` | | End the invitation and its exclusive step. |
| `group_terminal_pause` | `paused: boolean` | Pause or resume agent input. Pausing also releases the exclusive step. |
| `group_terminal_lock_decide` | `request_id: string`, `approve: boolean` | Decide the currently pending exclusive step. |
| `group_terminal_unlock` | | Release the current exclusive step or cancel its request. |
| `group_terminal_paste_clear` | `paste_id: string` | Confirm that the indicated interrupted paste was handled in the terminal. |

An obsolete lock decision or paste confirmation fails with
`group_terminal_control_changed`. A held step ends when the user unlocks it,
the agent releases it, the duration elapses, or the invitation or write
permission ends. When a partial write leaves a recorded paste interruption,
agent writes stay blocked until the interruption is cleared.

#### `group_terminal_agent`

Args: `{ group_id: string, by: string, action: "read" | "run" | "keys" | "lock" | "release" | "receipt" }`
plus the relevant fields below. The local MCP port supplies the caller and its
session identity. The daemon checks the live invitation before returning
terminal content or allowing input. A Web model, remote native session, or a
local session outside its own Group cannot use a member invitation. Chet
requires its current host instance to hold a daemon lease.
For a managed local member, the daemon checks the current runtime in that
Group and matches any member or launch stamp supplied by the host.

- `read` accepts `cursor?: number`, `yield_time_ms?: number` (0–30000), and
  `max_output_bytes?: number` (default 20000, capped at 200000). It returns the
  visible screen, displayed text since the cursor with any gap reported, and
  observations of the foreground and input line. It can return an opaque
  one-write `version` tied to the read, invitation and input sequence. After
  recent input from another source it waits briefly before issuing a version.
  Once user text is observed at a shell prompt, editing keys alone MUST NOT
  make the line available for an agent write. Common history, completion,
  search and yank keys can also put input on an empty line. A submit, interrupt or change of
  foreground process group clears this observation. Bracketed paste is data.
  Where the foreground cannot be observed, as on Windows, text the user enters in
  any program counts as an unfinished line until a submit or interrupt.
  Losing local session access revokes the invitation. A Group stop MUST
  attempt to revoke the invited managed member before stopping its process.
  Failure to reach the terminal owner does not block the stop. A Group stop
  leaves Chet and externally owned sessions running. A pending read MUST
  recheck access before returning terminal output, including a fresh read
  accompanying a refused write.
  `output_after_input` reports an observation of output arrival.
- `run` takes one printable `command` line, excluding Enter, and adds Enter.
  `keys` takes a `keys` array of names or printable text. Both take
  `version: string` and a new `request_id: string`. Confirmed input conflicts
  and revoked permissions block the write. Results are `not_written`,
  `written`, or `uncertain`. An uncertain write must not be replayed automatically.
  A refusal due to an absent or stale read version can include a fresh
  `read` result, authorized and sampled like an explicit read.
- `lock` takes `reason: string` and `minutes?: number` (1–10, default 5). A
  pending request confers no exclusive access. `release` ends that request
  or the approved step.
- `receipt` takes `request_id: string` and returns the retained result for it.
  A missing receipt returns `uncertain` with `receipt_found: false`.

#### `group_terminal_chet_lease` (streaming upgrade)

The local Chet host opens this connection with
`{ by: "user", instance: string }` and keeps it open for the life of that
runtime. The server registers the instance and ends its invitations on
disconnect or supersession. Port-supplied Chet instance identity is not a
public tool argument.

### 8.12 Ledger Maintenance

Both operations require an existing Group. For a Group that does not exist,
including one removed by `group_delete`, they MUST fail with `group_not_found`
before taking the ledger lock, and MUST NOT create the Group's directory, ledger
lock, snapshot or segment files.

#### `ledger_snapshot`

Args:
```ts
{ group_id: string; by?: string; reason?: string }
```

Result:
```ts
{ snapshot: Record<string, unknown> }
```

Snapshot metadata counts and hashes the canonical Event array in ledger append
order, including sealed plain or gzip segments. Snapshot and compaction MUST
reject malformed JSON and records that cannot be decoded as Event objects before
publishing snapshot metadata or rotating the active file. They MUST NOT silently
omit unreadable records from a successful integrity report. Maintenance scans do
not require a full-history query index. Stored records MUST contain their
nonempty `id` and `ts`; maintenance MUST NOT invent those fields using construction
defaults. Deterministic defaults for omitted optional fields and the snapshot hash
format remain unchanged for canonical records.

#### `ledger_compact`

Args:
```ts
{ group_id: string; by?: string; reason?: string; force?: boolean }
```

Result: implementation-defined compaction report.

For implementations that share a CCCC home, sealed ledger segment bytes remain
part of the append-only source of truth even when a crash occurs before their
manifest entry is published. Before rotating another active ledger, compaction
MUST reconcile every unambiguous canonical segment present on disk and allocate
a sequence greater than every physical or manifested segment sequence. It MUST
NOT reuse an unpublished physical sequence. If distinct canonical segment files
already claim the same sequence, compaction MUST fail before another rotation
rather than silently selecting, overwriting, or hiding either file.
Compaction MUST hold the same canonical ledger writer lock used by appenders
from its source snapshot through active-ledger replacement and manifest
publication. It MUST NOT rotate or report success while an earlier writer still
owns that lock; snapshot and segment metadata MUST include every write committed
before the lock is released to compaction.

### 8.13 Presentation State

The canonical group Presentation snapshot is
`groups/<group_id>/state/presentation.json`. Ports MUST use the daemon
operations below for snapshot mutations; a browser-surface session is
ephemeral and is not part of this durable state.

#### `presentation_get`

Args:
```ts
{ group_id: string }
```

Result:
```ts
{
  group_id: string
  presentation: {
    v: 1
    updated_at: string
    highlight_slot_id: "" | "slot-1" | "slot-2" | "slot-3" | "slot-4"
    slots: Array<{
      slot_id: "slot-1" | "slot-2" | "slot-3" | "slot-4"
      index: 1 | 2 | 3 | 4
      card?: Record<string, unknown>
    }>
  }
}
```

#### `presentation_publish`

Args:
```ts
{
  group_id: string
  by?: string
  slot?: "auto" | "slot-1" | "slot-2" | "slot-3" | "slot-4"
  card_type?: "markdown" | "table" | "image" | "pdf" | "file" | "web_preview"
  title?: string
  summary?: string
  source_label?: string
  source_ref?: string
  content?: string
  table?: Record<string, unknown> | Array<Record<string, unknown>>
  path?: string
  url?: string
  blob_rel_path?: string
}
```

`by` MUST identify `user`, `system`, or an actor in the group. Workspace paths
MUST resolve below the active scope. A stored remote `url` MUST be an absolute
HTTP(S) URL with a host; local or generated content uses `path`, `content`, or
`blob_rel_path` instead. `auto` selects the first empty slot, then the oldest
published slot.

Result:
```ts
{
  group_id: string
  slot_id: string
  card: Record<string, unknown>
  presentation: Record<string, unknown>
  replaced: boolean
  event: CCCSEventV1
  event_id: string // compatibility alias of event.id
}
```

The event kind is `presentation.publish`; its data is
`{slot_id,title,card_type,source_label,source_ref,summary}`.

#### `presentation_clear`

Args:
```ts
{
  group_id: string
  by?: string
  slot?: "slot-1" | "slot-2" | "slot-3" | "slot-4"
  all?: boolean
}
```

`by` has the same validation as `presentation_publish`. `all=true` clears all
slots regardless of `slot`; an omitted/empty `slot` also means all slots.

Result:
```ts
{
  group_id: string
  slot_id: string // populated only when exactly one occupied slot was cleared
  cleared_slots: string[]
  presentation: Record<string, unknown>
  event: CCCSEventV1
  event_id: string // compatibility alias of event.id
}
```

The event kind is `presentation.clear`; its data is
`{slot_id,cleared_all,cleared_slots}`. For both mutation operations, the
snapshot update and ledger event form one acknowledged transition: if event
append fails, the prior snapshot MUST be restored before failure is returned.

### 8.14 Presentation Browser Surface (Optional)

#### `presentation_browser_attach`

Attach to the currently active slot browser-surface session over a dedicated bidirectional NDJSON stream.

Args:
```ts
{
  group_id: string
  slot: "slot-1" | "slot-2" | "slot-3" | "slot-4"
  by?: string
  viewer_mode?: "auto" | "screencast" | "vnc"
}
```

Handshake result:
```ts
{ group_id: string; slot_id: string }
```

Streaming mode:
- After a successful handshake, the connection upgrades into the browser-surface stream described in §4.6.
- The daemon emits `state` items when runtime/session status changes and `frame` items for captured browser frames.
- The client MAY send browser-control commands (`navigate`, `back`, `refresh`, `click`, `scroll`, `key`, `text`, `resize`, `close`, `disconnect`).
- At most one active controller MAY be attached at a time; a second attach attempt SHOULD fail with a busy-style error.
- If no active browser-surface session exists for the slot, attach SHOULD fail with `browser_surface_not_found`.
- If the underlying browser runtime is no longer active, attach SHOULD fail with `browser_surface_not_active`.

#### `presentation_browser_vnc_attach`

Attach to the currently active slot browser-surface session over a raw RFB/VNC stream.

Args:
```ts
{
  group_id: string
  slot: "slot-1" | "slot-2" | "slot-3" | "slot-4"
  by?: string
}
```

Handshake result:
```ts
{ group_id: string; slot_id: string }
```

Streaming mode:
- After a successful handshake, the connection upgrades into a raw VNC/RFB byte stream.
- The operation SHOULD fail with `browser_vnc_unavailable` when the browser surface is not backed by a local VNC projection.

### 8.15 Event Streaming (Optional)

#### `events_stream`

Subscribe to new ledger events for a group.

Args:
```ts
{
  group_id: string
  by?: string
  since_event_id?: string | null  // resume strictly after this event (preferred)
  since_ts?: string | null        // best-effort resume using timestamps
  kinds?: string[] | null         // optional kind allowlist (exact match)
}
```

Handshake result:
```ts
{ group_id: string }
```

Streaming mode:
- The daemon pushes NDJSON `EventStreamItem` lines (see §4.5).
- A daemon may initially emit only a subset of event kinds. CCCC streams these kinds:
  - `chat.message`, `mail.read`, `chat.reply_request.cancelled`,
    `runtime.delivery`, `system.notify`
- When `kinds` is provided, only matching event kinds SHOULD be emitted.
- If `by` identifies an `actor_id`, a daemon MAY apply the same recipient-routing visibility rules used by messaging (e.g., only emit `chat.message`/`system.notify` addressed to that actor and exclude the actor’s own `chat.message` events). This stream filter is independent of the Mail-only Inbox projection.
- Resume (`since_event_id` / `since_ts`) is best-effort in v1; clients MUST be able to reconcile using `inbox_peek`.
- Ledger compaction preserves event IDs. An established follower MUST retain unseen events across rotation and refill, and MUST NOT advance its cursor when a busy writer defers polling. A missing previously observed cursor is an explicit recovery error, not permission to skip events.
- The stream ends when the client closes the connection or the daemon exits.
- To protect daemon responsiveness, a daemon MAY drop slow subscribers (clients SHOULD reconnect and reconcile).

### 8.16 IM Authentication

The durable group-local IM authority is `group.yaml:im` for provider
configuration and the sibling state files `im_pending_keys.json`,
`im_authorized_chats.json`, and `im_subscribers.json` for delivery targets.
Implementations MUST serialize reads that can cause a write and every
read-modify-write across those classes with
`groups/<group_id>/state/im_state.lock`; a long-running worker MUST refresh
authorization and subscription truth after acquiring that lock rather than
continue from a process-private startup snapshot. Binding and revocation MUST
update their coupled authorization/subscription records under one such
transaction.

The former Rust `group.yaml:im_bridge` durable fields (`config`, `enabled`,
`authorized`, `pending`, and `subscribers`) are a one-way migration source.
Canonical classes win when present, and imported fields MUST be retired after
canonical commit. An explicit IM unset MUST clear the canonical target files
and consume those legacy durable fields so a later native load cannot restore
configuration or delivery authority. Non-durable runtime diagnostics in
`im_bridge` MAY remain.

Per-target `relay` is `all`, `mentions`, or `to_user_only`. The IM `/verbose`
command and Web verbose control MUST update the same relay state and its
`verbose` projection atomically: on selects `all`; off changes `all` to
`mentions` and preserves `to_user_only`. Absent relay uses the existing verbose
setting. These choices MUST agree across authorized and subscribed records.
A Group's own record of a message it sent to another Group, locally or over
Connect (a `chat.message` carrying `dst_group_id`), carries `to: ["user"]` only
so the Web shows what left the Group; the message is addressed to the other
Group's recipients. `mentions` and `to_user_only` MUST NOT treat it as
user-facing, and it MUST NOT complete IM processing feedback; `all` relays it
like other Group traffic.
An IM bridge's `allow_chat_management` setting is kept with the Group's IM
configuration; absent means `true`. When it is `false`, every chat of that
bridge, including chats authorized later, MUST refuse `/verbose`, `/relay`,
`/pause`, `/resume` and `/unsubscribe`, with their aliases, without changing
state, and the check MUST hold under the same IM state lock as the write.
Pairing requests and messages are unaffected, and `/status` and `/help` remain
available; help then omits the refused commands. Saving
credentials or starting and stopping the bridge MUST NOT reset the setting.
Web `POST /api/im/chat-management` sets it and `GET /api/im/status` reports it.
Web `POST /api/im/pause` sets one authorized chat's `paused` flag in the same
records as the IM commands; resuming keeps that chat's relay mode.
Telegram diagnostics distinguish API reachability (`last_api_ok_at`,
`last_api_error`, `last_api_error_at`) from delivery (`last_send_ok_at`,
`last_error`, `last_error_at`). A successful reachability probe is not evidence
that update polling or message delivery succeeded. Recovery clears only that
operation's current error; historical diagnostics remain in bridge logs.
Only a successful Telegram message send or edit may advance `last_send_ok_at`,
clear a delivery error, or record a delivered log entry. Skipped, throttled,
unchanged and duplicate-suppressed events MUST leave delivery diagnostics
unchanged. A partly failed multi-part send remains a failure.

Across IM authentication and subscriber state, `thread_id` is a platform-owned
opaque identifier. Implementations MUST preserve it as either a legacy JSON
number or a non-empty JSON string and MUST NOT coerce string identifiers (for
example, Slack timestamps such as `1710000000.100`) through an integer or
floating-point representation. Omitted, null, empty, integer `0`, and string
`"0"` mean no thread; unsupported JSON value types MAY normalize to numeric `0`.

#### `im_config`

Read a Group's IM configuration. The result contains `group_id` and `im`,
which is null for an unconfigured Group. The Web `GET /api/im/config` uses the
same `im` projection.

The projection MUST omit literal values for `bot_token` (including the legacy
`token` input), `app_token`, `feishu_app_secret`, `dingtalk_app_secret`, and
`wecom_secret`. `saved_secrets` lists the canonical names of the slots with
stored literal values. Configured environment variable names remain visible.

#### `im_set`

Save a Group's provider configuration. Normalize the supplied field names and
credential references before comparing them with the current configuration
under `im_state.lock`. An omitted, null or blank credential retains a saved
literal or environment reference for the same slot only when both platform and
destination match. This applies to the five slots listed for `im_config`.
Mattermost destinations use the canonical site URL including its installation
subpath. Feishu destinations use the effective API domain, with the China
domain as the default. An explicit credential replaces the saved one. Ignore
`saved_secrets` in write requests.

Perform required-credential validation after this merge. A change of
destination requires new credential input. With Web-owned configuration,
delegate to the Web writer with the normalized request before merging any
saved credentials. `POST /api/im/set` uses the same rules. An authenticated
Web caller without instance administrator access can keep an existing host
environment reference in its current field at the same platform and
destination. Only an instance administrator can establish a new reference.

#### `im_start` and `im_stop`

Both take `group_id`. A successful request returns the bridge status.
Starting an unconfigured bridge fails with `invalid_state`.

For these operations and Web-owned `im_set` and `im_unset` requests, the
daemon verifies the running Web service for this `CCCC_HOME` before sending
the request. It never falls back to a saved or default address. If Web
rejects the request or the outcome is unknown, the daemon returns an error
and leaves the state written by Web intact. Check `im_status` before
retrying. A failed stop can leave a bridge running.

Without a verified Web service the call returns `adapter_unavailable`.
Only when the daemon can hold the Web instance lock and the configuration
is unchanged do `im_start` and `im_stop` clear stale running, PID and adapter
availability fields. An offline `im_start` preserves the automatic startup
setting. An offline `im_stop` disables automatic startup and says so in the
error, except for Mattermost, whose setting only Web can change.

#### `im_bind_chat`

Bind a pending one-time key to authorize an IM chat. On success the chat is also auto-subscribed for outbound message delivery.

Args:
```ts
{ group_id: string; key: string }
```

Result:
```ts
{ chat_id: string; thread_id: number | string; platform: string }
```

Errors:
- `missing_key` – `key` is empty.
- `missing_group_id` – `group_id` is empty.
- `group_not_found` – group does not exist.
- `invalid_key` – key not found or expired.

#### `im_list_authorized`

List all authorized IM chats for a group.

Args:
```ts
{ group_id: string }
```

Result:
```ts
{ authorized: Array<Record<string, unknown>> }
```

Errors:
- `missing_group_id` – `group_id` is empty.
- `group_not_found` – group does not exist.

#### `im_list_pending`

List pending one-time bind requests for a group (expired keys are omitted).

Args:
```ts
{ group_id: string }
```

Result:
```ts
{
  pending: Array<{
    key: string
    chat_id: string
    thread_id: number | string
    platform: string
    created_at: number
    expires_at: number
    expires_in_seconds: number
  }>
}
```

Errors:
- `missing_group_id` – `group_id` is empty.
- `group_not_found` – group does not exist.

#### `im_reject_pending`

Reject a pending one-time bind key.

Args:
```ts
{ group_id: string; key: string }
```

Result:
```ts
{ rejected: boolean } // idempotent: false when key is already absent/expired
```

Errors:
- `missing_key` – `key` is empty.
- `missing_group_id` – `group_id` is empty.
- `group_not_found` – group does not exist.

#### `im_revoke_chat`

Revoke authorization for an IM chat.

Args:
```ts
{ group_id: string; chat_id: string; thread_id?: number | string }
```

Result:
```ts
{ revoked: boolean; unsubscribed?: boolean }
```

Notes:
- `thread_id` defaults to `0` when omitted or represented by an unsupported JSON value type.

Errors:
- `missing_chat_id` – `chat_id` is empty.
- `missing_group_id` – `group_id` is empty.
- `group_not_found` – group does not exist.

### 8.17 Remote Access (Contract-Gated)

These operations are optional extensions for productized remote-access control.
Deployments without this feature MAY return `unknown_op`.

#### `remote_access_state`

Read global remote-access state.

Args:
```ts
{ by?: string }
```

Result:
```ts
{
  remote_access: {
    provider: "off" | "manual" | "tailscale" | "reach"
    mode: string
    require_access_token: boolean
    enabled: boolean
    status: "stopped" | "running" | "not_installed" | "not_authenticated" | "misconfigured" | "error"
    endpoint?: string | null
    updated_at?: string | null
    diagnostics?: {
      access_token_present?: boolean
      access_token_source?: "store" | "none" | string
      access_token_count?: number
      admin_access_token_present?: boolean
      admin_access_token_count?: number
      remote_listener_auth_required?: boolean
      remote_listener_auth_requirement_satisfied?: boolean
      allow_unauthenticated_listener_override?: boolean
      web_host?: string
      web_host_source?: "settings" | "env" | "default" | string
      web_port?: number
      web_port_source?: "settings" | "env" | "default" | string
      web_public_url?: string | null
      web_public_url_source?: "settings" | "env" | "none" | string
      web_bind_loopback?: boolean
      web_bind_reachable?: boolean
      mode_supported?: boolean
      tailscale_installed?: boolean | null
      tailscale_backend_state?: string | null
      running_in_wsl?: boolean
      [k: string]: unknown
    }
    config?: {
      web_host?: string
      web_port?: number
      web_public_url?: string | null
      access_token_configured?: boolean
      access_token_count?: number
      admin_access_token_configured?: boolean
      admin_access_token_count?: number
      access_token_source?: "store" | "none" | string
      [k: string]: unknown
    }
    next_steps?: string[]
  }
}
```

#### `remote_access_configure`

Update global remote-access configuration.

Args:
```ts
{
  by?: string
  provider?: "off" | "manual" | "tailscale"
  mode?: string
  require_access_token?: boolean
  web_host?: string
  web_port?: number
  web_public_url?: string
}
```

Result:
```ts
{ remote_access: Record<string, unknown> }
```

A non-local Web binding or a configured public URL requires at least one administrator Access Token before it can be started or applied. Group-scoped tokens do not satisfy this recovery/control-plane requirement. Localhost-only configuration remains available without a token. Implementations MAY expose `CCCC_WEB_ALLOW_UNAUTHENTICATED=1` as an explicit unsafe listener override for deployments that already enforce a trusted network boundary.

#### `remote_access_start`

Start remote access according to configured provider/mode.

Tailscale start/stop commands have a 30-second deadline and bounded captured
output. Missing executables report `remote_access_not_installed`; command
failure or timeout reports `remote_access_start_failed` / `remote_access_stop_failed`.
An error does not mark the desired enabled state as successfully changed. A
timeout does not roll back external network changes; inspect Tailscale before
retrying. Other providers retain their own lifecycle semantics.

Args:
```ts
{ by?: string }
```

Result:
```ts
{ remote_access: Record<string, unknown> }
```

Errors:
- `remote_access_admin_token_required` – remote exposure has no administrator Access Token and the explicit unsafe listener override is not enabled.

#### `remote_access_stop`

Stop remote access service.

Args:
```ts
{ by?: string }
```

Result:
```ts
{ remote_access: Record<string, unknown> }
```

`provider=reach` is not set through `remote_access_configure`. It is owned by the membership reach verbs. Settings may persist `reach` after a successful `membership_reach_on`. While Reach is enabled or its tracked helper is still running, `remote_access_configure` MUST reject every configuration mutation; callers must complete `membership_reach_off` before changing provider, binding, or public URL.

### 8.17.1 Membership reach

The device-authenticated Connect directory, read-only `connect_status` and
`connect_catalog`, user-only `connect_group_status` / `connect_group_select` operations, durable `connect_send` / `connect_send_files`
acceptance, ordinary `reply` / `reply_request_cancel` and upload-preflight integration,
`connect_delivery` / `connect_cancellation` status projections, failure notification
recovery, and signed internal `connect_peer_receive` catalog/message/receipt/cancel port
are specified in [CCCC_CONNECT_V1.md](CCCC_CONNECT_V1.md). Connect is an in-progress
extension; it does not give device credentials Web administrator authority.
`connect_group_status` distinguishes `not_linked`, `syncing`, `ready` and
`unavailable`, with sharing-check time and errors. Only an unexpired confirmed
empty grant means no connections; GET does not perform synchronization.

Optional extension for third-party deployments. The bundled native
implementation implements the complete operation set below. Deployments without
membership MAY return `unknown_op`.

Stable error classes:

- `membership_not_logged_in` – no local device binding exists for an operation that requires one
- `membership_gate` – missing Admin Token, unauthenticated-listener override, or another remote provider is already on
- `membership_disabled`
- `membership_network`
- `membership_subprocess`
- `membership_unsupported_version`
- `membership_unavailable` – account plane origin is not configured
- `membership_not_in_reach`

#### `membership_status`

```ts
{ by?: string }
```

```ts
{
  membership: {
    logged_in: boolean
    device_id?: string | null
    account_label?: string | null
    hostname?: string | null
    web_url?: string | null
    online: boolean
    cut: boolean
    disabled: boolean
    in_reach: boolean
    reach_enabled: boolean
    reach_status: "off" | "connecting" | "online" | "offline" | "unknown"
    checked_at?: string
    reach_supported: boolean
    account_reachable?: boolean | null
    account_origin?: string | null
    last_error?: string | null
    warning?: string
    pending?: {
      user_code: string
      verification_uri: string
      verification_uri_complete?: string | null
      interval: number
      expires_at: string
    } | null
  }
}
```

`membership_status` is user-only. Implementations MUST reject non-user callers before assembling it. `hostname` is the reserved, tokenless device origin; its presence does not prove that DNS or a tunnel has been provisioned. `web_url` is the tokenless Web sign-in address, assembled locally and null while logged out. It MUST NOT contain a bearer credential. The Web port can separately issue a short-lived, one-time Web login grant for the current authorized administrator. Website account sign-in does not authenticate a browser to the local CCCC Web. Private Web Model connector URLs remain part of the administrator-only instance connector API and MUST NOT be selected or exposed through global membership status.

`account_label` is optional display-only identity (currently the verified account
email). The authenticated device status and Connect directory refresh synchronize
it to the issuer-bound local membership state. New device grants clear the prior
label; cut/unlinked devices never expose it. Connect refresh MUST clear it on
confirmed device or credential rejection, independently of `membership_status`.
Transient transport failures retain it, and updates remain bound to the device
and issuer that initiated the request. Older issuers may omit it. It does
not identify the browser's Web Access Token principal or grant any Web rights.

`reach_enabled` is the saved Reach intent; `in_reach` only identifies the selected
provider. Neither proves connectivity. `reach_status` is an ephemeral projection:
`off` when stopped or unlinked/cut, `connecting` immediately after an accepted
start, `offline` when enabled but the helper is absent or the account reports a
disconnected/unprovisioned tunnel, and `unknown` when the running helper has no
current connection confirmation. `online=true` and `reach_status=online` require
enabled Reach, a live tracked helper, and current account-side connection
evidence. A successful process start or an unavailable status service MUST NOT
produce `online=true`. Mutating operations do not claim unperformed connection
checks. `checked_at` is the UTC time of a completed status refresh, including a
failed account check; it is not a cached last-success timestamp.

The account device API adds `connection: not_started | online | offline | unknown`
alongside its existing fields. Native clients preserve `unknown`, including
unrecognized future states; when the field is absent on an older issuer, they
use the existing `online` boolean. This is an additive v1 change.

Tunnel connection evidence is not proof of origin application availability or
browser authorization. Clients label it accordingly and offer the Web sign-in
flow for an actual access check. After an explicit start, clients MAY perform
bounded status confirmation while the panel is visible; they MUST stop on a
deadline and MUST NOT reissue Reach start or change configuration as a retry.
Disconnected Reach still owns its provider/binding settings until explicitly
stopped; configuration controls must not infer ownership from `online`.

`account_reachable` is ephemeral evidence from the current status refresh; it is
omitted when no linked-device probe applies, `true` after a valid account-plane
response, and `false` after a transient account-plane failure. It MUST NOT be
persisted as a second freshness state machine.

`reach_supported` reports whether this CCCC build provides a pinned managed
Reach helper for the current platform. It is independent of account linkage and
helper installation: an unsupported platform can still link and manage its CCCC
Account, but MUST NOT present Reach as startable.

Status refresh may observe an account-side Cut or learn that the bearer for an
already-linked device is definitively absent. Both are terminal revocations: the
daemon MUST stop the tracked helper, persist the disabled state, and clear
Reach-owned `enabled` / `web_public_url` state before returning. A timeout, DNS
failure, 5xx response, or malformed response is transient and MUST preserve the
binding and helper state. Daemons therefore MUST serialize `membership_status`
with membership mutations rather than treating it as a side-effect-free read.
Membership and remote-access operations share exclusive ownership, but their
network waits MUST NOT hold the global Group read/write permit. Global mutations
and Reach restore commits also acquire this ownership before their global permit;
restore still fetches outside both permits and verifies its captured intent before
committing. Ordinary Group reads and writes remain available while the account
service is slow.

#### `membership_login` / `membership_login_poll` / `membership_logout`

```ts
{ by?: string }
```

`membership_login` starts RFC 8628 device-code login against `CCCC_ACCOUNT_ORIGIN` and returns `membership.pending` (`verification_uri`, optional `verification_uri_complete`, `user_code`, `interval`). While an unexpired, still-pollable grant exists, another `membership_login` MUST replay it rather than issue a second device code or retarget it to a different origin. Both verification URLs MUST be absolute HTTP(S) URLs on the configured account origin; clients reject an off-origin authorization URL before storing or opening it. The selected account origin is persisted with the pending login and resulting device grant. Polling and every later authenticated device or Reach request MUST use that issuer-bound origin; a changed daemon environment or per-request override MUST NOT retarget an existing bearer token. The CLI or Web client opens `verification_uri_complete` when present and otherwise presents `verification_uri` plus `user_code`. The advertised interval is a minimum and MUST NOT be capped downward. On `slow_down`, subsequent polling waits MUST increase by at least five seconds. `authorization_pending`, `slow_down`, transport failures, and 5xx responses preserve the pending grant. `access_denied` and `expired_token` are terminal for that grant: the daemon MUST clear the matching pending state before returning the error so the next `membership_login` can issue a fresh code. Once a grant has been committed, an exact or late `membership_login_poll` MUST replay the logged-in status instead of failing because the pending code was consumed.

After a successful user-requested login grant (or its replay), the local daemon
initializes one administrator Access Token if none exists, under the existing
Token store lock. Existing administrator and scoped Tokens are preserved. CLI
login and Web login use the same initialization. Status reads and background
reconnection/directory refresh never create Tokens. The Web port binds a login
cookie only for an already verified direct-loopback local administrator; account
membership alone does not grant an anonymous remote browser administrator access.
Explicit local Web `reach on` can also initialize a previously linked installation
before the daemon's normal remote-access gate. Tokens never enter account requests
or public URLs. Initialization failure is returned and can be retried without
reissuing the already committed account grant.

`membership_logout` first stops any tracked Reach helper and persists disabled
Reach intent, then retires the issuer-bound account device through the account
plane, and only then clears local membership secrets and retired Reach URLs.
Network or account errors preserve the local credential so the user can retry,
but MUST NOT re-enable local Reach through background recovery. An unrelated
remote-access provider is preserved. An already absent or disabled remote device
is treated as retired. The result includes a warning that the next login is a
new device and hostname.

Requests send `CCCC-Membership-Version: 1`. An account plane that no longer supports the client returns `membership_unsupported_version`. `CCCC_ACCOUNT_ORIGIN` MUST be an HTTP(S) origin without user information, a non-root path, query, or fragment. It MUST use HTTPS, except that loopback HTTP is allowed for local development. Clients MUST NOT follow account-plane redirects because authenticated requests carry a device bearer token.

For authenticated device endpoints, absence of an Authorization bearer remains
`401 unauthorized`. When a bearer is present but no active device exists for it
(including after device or account deletion), the account plane MUST return
`403 device_disabled`. Clients talking to an older or third-party issuer MAY
also receive `401` or `404`; if the request used a locally stored device bearer,
those responses are the same terminal revocation, not evidence of a transient
network failure. Relinking first retires the invalid local binding and then
starts a fresh device-code authorization.

#### `membership_reach_install`

```ts
{ upgrade?: boolean, by?: string }
```

Installs the pinned `cloudflared` binary under `CCCC_HOME` after verifying its platform, version, and SHA-256 digest. With `upgrade=true`, an existing unpinned or mismatched managed binary is replaced. Installation does not enable remote access or start a tunnel.

#### `membership_reach_on` / `membership_reach_off`

```ts
{ by?: string }
```

`reach on` requires an administrator Access Token, a logged-in device that is not disabled, and an account origin. It MUST refuse if `CCCC_WEB_ALLOW_UNAUTHENTICATED` is set or if `tailscale` is already enabled. An enabled `manual` public URL remains active while Reach is prepared and is replaced only after the Reach helper starts successfully; any pre-commit failure MUST preserve the manual provider and URL. It installs the pinned `cloudflared` if missing, and refuses a version/hash mismatch unless `membership_reach_install` (`cccc reach install`) was used. The account-plane request includes the port of the currently live, identity-verified Web listener as `origin_port` (1–65535), not merely the desired setting or environment default. The runtime descriptor MUST contain an unguessable Web-instance identifier and an owner-only proof key. Reach MUST send a fresh random challenge, and the loopback `/api/v1/ready` response MUST return the recorded identifier plus an HMAC-SHA256 proof bound to that challenge before Reach may start. The verifier MUST NOT send the expected identifier or proof key to the listener; a live PID, accepting TCP port, or reflected request value alone is not proof that the listener belongs to CCCC. The account plane MUST route the named tunnel to `127.0.0.1:<origin_port>` and MUST NOT accept an arbitrary origin host. A returned Reach hostname MUST normalize to one HTTPS origin without user information, a non-root path, query, or fragment before it can be stored or used to assemble public URLs and origin-bound Web login links. On success it sets `remote_access.provider=reach` and writes `web_public_url`.

The tunnel token MUST NOT appear in process arguments; supported helpers use a permission-restricted token file. Before signaling a persisted helper PID, an implementation MUST verify the live executable against the exact managed executable recorded when the helper started (or use an in-process child handle it still owns); process names and argument substrings are insufficient. The Linux kernel can identify a running helper even after its recorded executable has been unlinked or replaced. When the PID is known to belong to an unrelated process, retire the stale tracking files without signaling it. If the live process cannot be identified, preserve the tracking files and return an error. `reach off` keeps `provider=reach` and succeeds only once no tracked helper remains running and its tracking files are retired. A persisted `enabled` flag alone is not proof that Reach is online: status requires enabled Reach, a live tracked helper, and confirmation of a connected named tunnel at the account plane. If any authenticated device-status or Reach-issuance response reports the device disabled or definitively missing, the helper is stopped, Reach-owned public state is cleared, and status is `cut` before the operation returns.

The daemon MUST reconcile saved `provider=reach, enabled=true` intent after
restart without a CLI action, open browser, or status poll. Only a linked,
non-disabled device with an administrator Access Token may restore. A running,
identity-checked tracked helper is left running; cloudflared owns its transport
reconnection. When the helper has exited, restoration waits for the signed live
Web binding, verifies the already-installed pinned helper, and requests fresh
credentials from the bound account issuer using that Web port. Automatic
restoration MUST NOT download or upgrade helpers. Missing/mismatched helpers
remain offline with an actionable error and require explicit installation.

Restoration is single-flight. Account requests have a fifteen-second deadline and
run outside dispatcher permits; failed attempts back off from five seconds to
at most sixty seconds. Local reconciliation checks run every five seconds when
idle, without cloud calls for a running helper or disabled Reach. Background
work MUST NOT queue a global writer behind Actor startup. Before applying a
result it MUST serialize with membership/settings mutations and recheck the
saved intent, issuer/device binding, administrator prerequisite, live Web port,
and shutdown state. A result superseded by off/logout/relink/configuration
changes is discarded; it MUST NOT resurrect access or overwrite the newer
state. Definitive device rejection clears the matching Reach intent as above;
transient failures preserve it for retry. Status polling observes this work
and MUST NOT trigger restoration. Helper startup alone is not online evidence.

Membership state lives in `CCCC_HOME/secrets/membership.json`. Every
read-modify-write mutation MUST hold
`CCCC_HOME/secrets/membership.json.lock` and preserve the full v1 shape,
including issuer-bound `account_origin`, `device_token`, `tunnel_token`, and
`pending_login`.

### 8.17.2 CCCC Connect and manual Bridge retirement

[CCCC_CONNECT_V1.md](CCCC_CONNECT_V1.md) defines current same-account discovery,
qualified messaging, delivery receipts, browser authorization, and revocation.
Manual pairing/session operations, `remote_send`, `remote_delivery_status`,
`send_cross_group_remote_record`, and remote arbitrary-tool endpoints are removed.
They MUST NOT be used as fallback routes for Connect or local cross-group sends.

Before serving requests, the daemon retires old pairing, registration,
credential, and delivery state under the Home lock. It preserves the stable
instance private key and original Group ledgers. Pending operations are never
replayed or converted into account authority. Confirmed outcomes remain confirmed;
unattempted queued work ends failed; possibly transmitted work ends unconfirmed.
Final `chat.cross_group_receipt` events preserve source scope and operation IDs,
carry `group_bridge_retired=true`, and precede removal of source state. Cleanup
is idempotent across interruption and ledger rotation. Deleted Groups are not
recreated. An early outbound receipt names no source message, so a finished one
(accepted by the remote side) has nothing to project and is removed with the
rest. Unreadable or unprojectable records remain for inspection and retry
at next startup, with a warning; they neither revive old workers nor prevent
ordinary local startup. A deduplicated internal `system.notify` informs the user
in each affected Group. Secrets and original payloads MUST NOT appear in it.

`ledger_statuses` exposes `retired_bridge=true` for affected historical messages;
queries with `with_obligation_status` decorate those messages with
`_retired_bridge=true`. Consumers preserve that marker across raw replay and
hide the reply action. `reply` and its upload preflight independently reject
retired provenance or archived retirement receipts with `group_bridge_retired`,
before writes, even when a local Group happens to share the old destination ID.
Historical sender names and reference text remain readable. Ordinary local
cross-group send and cancellation are preserved.

### 8.18 Group Space (Provider-Backed Shared Memory, dual-lane NotebookLM)

These operations provide a thin control-plane for optional external memory providers.
Provider failures MUST NOT block core collaboration flows (chat/context/actors).

NotebookLM is modeled as two fixed daemon-owned lanes:
- `lane="work"`: project/shared external knowledge, repo `space/` sync, artifacts, general ingest/query.
- `lane="memory"`: query an existing provider-backed memory notebook and inspect
  its historical synchronization status. Automatic daily-memory synchronization
  is retired; CCCC does not automatically create or upload Group memory files.

Normative lane rules:
- Agent-facing surfaces SHOULD pass `lane` explicitly for mutating or lane-targeted actions.
- `group_space_status` MAY omit `lane`; it returns both lanes.
- `group_space_bind|query|sources|jobs|sync` are lane-targeted.
- `group_space_ingest|artifact` are supported only on `lane="work"`.
- `MEMORY.md` MUST remain local-only and MUST NOT be uploaded to NotebookLM.

#### `group_space_status`

Read provider mode, both lane bindings, queue summaries, work-lane repo `space/` sync state,
and memory-lane daily sync summary.

Args:
```ts
{ group_id: string; provider?: "notebooklm" }
```

Result:
```ts
{
  group_id: string
  provider: {
    provider: "notebooklm"
    enabled: boolean
    mode: "disabled" | "active" | "degraded"
    real_adapter_enabled?: boolean
    stub_adapter_enabled?: boolean
    auth_configured?: boolean
    write_ready?: boolean
    readiness_reason?: string
    last_health_at?: string | null
    last_error?: string | null
  }
  bindings: {
    work: {
      group_id: string
      provider: "notebooklm"
      lane: "work"
      remote_space_id: string
      bound_by: string
      bound_at: string
      status: "bound" | "unbound" | "error"
    }
    memory: {
      group_id: string
      provider: "notebooklm"
      lane: "memory"
      remote_space_id: string
      bound_by: string
      bound_at: string
      status: "bound" | "unbound" | "error"
    }
  }
  queue_summary: {
    work: { pending: number; running: number; failed: number }
    memory: { pending: number; running: number; failed: number }
  }
  sync?: {
    available?: boolean
    reason?: string
    space_root?: string
    remote_space_id?: string
    last_run_at?: string
    converged?: boolean
    unsynced_count?: number
    last_error?: string
  }
  memory_sync?: {
    lane: "memory"
    manifest_path: string
    last_scan_at?: string | null
    last_success_at?: string | null
    pending_files: number
    running_files: number
    failed_files: number
    blocked_files: number
    eligible_daily_files: number
    synced_daily_files: number
    empty_daily_skipped: number
    last_eligible_daily_date?: string | null
    last_synced_daily_date?: string | null
  }
}
```

#### `group_space_spaces`

List available remote notebooks/spaces for provider selection UI.

Args:
```ts
{ group_id: string; provider?: "notebooklm" }
```

Result:
```ts
{
  group_id: string
  provider: "notebooklm"
  provider_state: Record<string, unknown>
  bindings: Record<"work" | "memory", Record<string, unknown>>
  spaces: Array<{
    remote_space_id: string
    title?: string
    created_at?: string
    is_owner?: boolean
  }>
}
```

#### `group_space_capabilities`

Return Group Space capability matrix for current group/provider.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
}
```

Result:
```ts
{
  group_id: string
  provider: "notebooklm"
  local_scope_attached: boolean
  space_root: string
  local_file_policy: {
    allowed_extensions: string[]
    max_file_size_bytes: number
    unsupported_error_code: string
    oversize_error_code: string
  }
  ingest: {
    kinds: Array<"context_sync" | "resource_ingest">
    resource_ingest: {
      source_types: string[]
      required_fields: Record<string, string[]>
      optional_fields: Record<string, string[]>
      aliases: Record<string, string>
      examples: Record<string, Record<string, unknown>>
    }
  }
  query: {
    options: {
      source_ids: string
    }
    unsupported_options: Record<string, string>
    examples: Record<string, Record<string, unknown>>
  }
  artifacts: {
    actions: string[]
    kinds: string[]
    options: Record<string, string>
    aliases: Record<string, string>
    examples: Record<string, Record<string, unknown>>
  }
  notes: string[]
  capabilities: string[]
  unavailable_capabilities: string[]
}
```

Capability matrices are implementation-specific runtime truth. Callers MUST NOT
assume an ingest source type or asynchronous behavior that is absent from the
returned matrix. An implementation MUST fail an unavailable operation with
`capability_unavailable`; it MUST NOT silently coerce a file, URL, YouTube, or
Drive source into pasted text.

#### `group_space_bind`

Bind/unbind a group lane to a provider remote notebook.
When `action=bind` and `remote_space_id` is empty, daemon may auto-create
an appropriate notebook and bind it.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
  lane: "work" | "memory"
  action?: "bind" | "unbind"
  remote_space_id?: string
  by?: string
}
```

Result:
```ts
{
  group_id: string
  lane: "work" | "memory"
  provider: Record<string, unknown>
  bindings: Record<"work" | "memory", Record<string, unknown>>
  queue_summary: {
    work: { pending: number; running: number; failed: number }
    memory: { pending: number; running: number; failed: number }
  }
  sync?: Record<string, unknown>         // work-lane repo sync view
  memory_sync?: Record<string, unknown>  // memory-lane manifest summary
  sync_result?: Record<string, unknown>
}
```

#### `group_space_ingest`

Create (or dedupe) a durable work-lane ingest job and execute one provider
attempt. `lane="memory"` MUST be rejected. The job MUST be persisted before the
provider mutation, then settled to `succeeded` or `failed`. A process exit or a
provider response whose remote commit cannot be determined MUST leave the job
`running` to represent an uncertain outcome. Reissuing the same idempotency key
MUST return that job instead of creating another source. 0.4.36 has no
background ingest retry worker: retry after a terminal failure is an explicit
`group_space_jobs action=retry` operation.

A local file is read from one attached project directory: the active scope,
else the first attached one. When the caller omits `idempotency_key`, the
derived key also identifies that directory, so the same path in another
directory is a separate ingest. The job records the directory as
`scope_digest`, a SHA-256 of its path, rather than the path. A local-file
request that omits the key also returns a job saved without `scope_digest`
while it is `running` or `retrying`, because that upload may already be in the
notebook; no other job from before directories were recorded is reused. Without
an attached directory, such a request returns only that kind of job and
otherwise fails with `scope_required`. An explicit `idempotency_key` matches
reusable jobs on the same notebook binding by the rule above, whatever the
directory.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
  lane: "work" | "memory"
  kind?: "context_sync" | "resource_ingest"
  payload?: Record<string, unknown>
  idempotency_key?: string
  by?: string
}
```

Result:
```ts
{
  group_id: string
  lane: "work"
  job_id: string
  accepted: boolean
  completed: boolean
  deduped: boolean
  job: Record<string, unknown>
  ingest_result?: Record<string, unknown>
  source_id?: string
  source_ids?: string[]
  queue_summary: { pending: number; running: number; failed: number }
  provider_mode: "disabled" | "active" | "degraded"
}
```

`accepted=true, completed=false` means durable work remains in progress.
Terminal `succeeded`, `failed`, or `canceled` jobs report
`accepted=false, completed=true`.

#### `group_space_query`

Query provider-backed knowledge for one lane. If provider is degraded, result MAY return
`ok=true` with `degraded=true` and an empty answer.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
  lane: "work" | "memory"
  query: string
  options?: {
    source_ids?: string[] // optional remote source_id filter
  }
}
```

Validation notes:
- `options` only supports `source_ids`.
- `options.language` / `options.lang` are invalid for `group_space_query` because NotebookLM query API does not provide a language parameter.

Result:
```ts
{
  group_id: string
  provider: "notebooklm"
  lane: "work" | "memory"
  provider_mode: "disabled" | "active" | "degraded"
  degraded: boolean
  answer: string
  references: unknown[]
  reference_count: number
  binding_status: "bound" | "unbound" | "error"
  source_basis_hint: "requested_sources_hit" | "requested_sources_mixed" | "requested_sources_only" | "referenced_sources_present" | "context_sync_only" | "materialized_sources_present" | "mixed" | "memory_manifest_only" | "unknown"
  requested_source_ids?: string[]
  referenced_source_ids?: string[]
  references_match_requested?: boolean
  latest_context_sync_at?: string
  remote_sources?: number
  materialized_sources?: number
  memory_last_success_at?: string
  memory_pending_files?: number
  memory_failed_files?: number
  error?: { code: string; message: string } | null
}
```

Notes:
- The extra query fields above are lightweight diagnostics/provenance hints, not retrieval guarantees.
- When `options.source_ids` is provided, `source_basis_hint` SHOULD prefer explicit source scope / actual cited sources over inferred local sync state.
- Work-lane answers may come from synced coordination/context even when repo materialized sources are sparse.
- Memory-lane diagnostics describe sync-manifest health only; they do not promise a semantic hit for every query.

#### `group_space_sources`

List/refresh/rename/delete provider sources in the currently bound lane notebook.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
  lane: "work" | "memory"
  action?: "list" | "refresh" | "rename" | "delete"
  source_id?: string // required for refresh/rename/delete
  new_title?: string // required for rename
  by?: string
}
```

Result (`action=list`):
```ts
{
  group_id: string
  provider: "notebooklm"
  lane: "work" | "memory"
  provider_mode: "disabled" | "active" | "degraded"
  binding: Record<string, unknown>
  action: "list"
  sources: Record<string, unknown>[]
  list_result: Record<string, unknown>
}
```

Result (`action=refresh` | `rename` | `delete`):
```ts
{
  group_id: string
  provider: "notebooklm"
  lane: "work" | "memory"
  provider_mode: "disabled" | "active" | "degraded"
  binding: Record<string, unknown>
  action: "refresh" | "rename" | "delete"
  source_id: string
  refresh_result?: Record<string, unknown>
  rename_result?: Record<string, unknown>
  delete_result?: Record<string, unknown>
}
```

`action=refresh` MUST invoke the provider refresh mutation. Re-listing the
source without refreshing it is not a successful refresh result. A successful
NotebookLM refresh reports `refresh_result.refreshed=true`.

#### `group_space_artifact`

List/generate/download provider artifacts (NotebookLM studio outputs) on `lane="work"`.
`lane="memory"` MUST be rejected.
For `action=generate`, daemon can optionally wait for completion and auto-save
the artifact into local `repo/space/artifacts/...`.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
  lane: "work" | "memory"
  action?: "list" | "generate" | "download"
  kind?: "audio" | "video" | "report" | "study_guide" | "quiz" | "flashcards" | "infographic" | "slide_deck" | "data_table" | "mind_map"
  options?: Record<string, unknown> // for action=generate; language selects output language
  wait?: boolean // action=generate only; default false
  save_to_space?: boolean // generate/download local-save behavior; default false
  output_path?: string // optional local path override
  output_format?: "json" | "markdown" | "html" | "pdf" | "pptx" | "csv"
  artifact_id?: string // optional explicit download target
  timeout_seconds?: number // generate+wait only
  initial_interval?: number // generate+wait only
  max_interval?: number // generate+wait only
  by?: string
}
```

Result (`action=list|generate|download`) mirrors the lane-targeted binding and includes `lane: "work"`.

Generation defaults to `wait=false` and `save_to_space=false`, so a normal
request does not hold a group mutation lane while polling a remote provider and
does not perform an implicit local write. When `wait=false`, an implementation
without a background artifact worker MAY
return after remote generation starts with `saved_to_space=false`; the caller
can later list or download the artifact. It MUST NOT claim that a local file was
saved. `wait=true` plus `save_to_space=true` performs the wait and local save
before returning or reports a provider timeout/failure.

Quiz and flashcard generation include `options.language` when supplied.
NotebookLM chooses their output language when the option is omitted.

When `save_to_space=true`, the implementation MUST validate the local
destination and kind/format download capability before creating the remote
artifact. Unsupported kind/format combinations fail with
`capability_unavailable` without provider-side generation. Authenticated media
downloads MUST require HTTPS and validate an explicit provider host allowlist
for both the initial URL and every redirect hop.

Common provider error semantics:
- `space_provider_not_configured`: required provider credentials or binding configuration is absent; non-transient.
- `space_provider_auth_invalid`: credentials are malformed, expired, or rejected; non-transient until re-authentication.
- `space_provider_not_found`: requested remote resource is absent; non-transient and does not degrade the whole provider.
- `space_provider_compat_mismatch`: provider response schema cannot be decoded; non-transient and degrades the provider until compatibility is restored.
- `space_provider_timeout`: request or provider-side wait timed out; transient and does not by itself degrade the provider.
- `space_provider_rate_limited`: provider refused work because of quota/rate limits; transient and does not by itself degrade the provider.
- `space_provider_outcome_unresolved`: the provider may have committed the mutation, but CCCC cannot prove its result; the durable job remains `running` and MUST NOT be retried until a user inspects/reconciles or cancels it.
- `space_provider_upstream_error`: another provider transport/RPC failure occurred; retryability depends on the operation and provider response.

#### `group_space_jobs`

List/retry/cancel Group Space jobs for one lane.

`retry` accepts only terminal `failed`/`canceled` jobs (and legacy `pending`
jobs). It MUST reject an uncertain `running` job. Before a retry performs any
provider mutation, the job's saved `remote_space_id` MUST equal the lane's
current binding; otherwise it fails with `binding_changed` and leaves the job
unchanged. This prevents an old job from writing into a notebook the Group has
since left. A local-file job is read again only from the attached directory
whose path matches its `scope_digest`, and is confined to it as on first ingest.
If no attached directory matches, or the job has no `scope_digest`, retry fails
with `scope_changed` (details carry `job_id`) and leaves the job unchanged; the
caller starts a new ingest from the current directory, with a new
`idempotency_key` if it passes one.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
  lane: "work" | "memory"
  action?: "list" | "retry" | "cancel"
  job_id?: string
  state?: "pending" | "running" | "succeeded" | "failed" | "canceled"
  limit?: number
  by?: string
}
```

#### `group_space_sync`

Read legacy Python 0.4.35 synchronization state for one lane during a native
upgrade. This compatibility operation is not advertised by the 0.4.36 CLI,
Web API, or MCP surface. Automatic repo/memory mirroring is retired; callers
use explicit `group_space_ingest` and source operations instead.

Args:
```ts
{
  group_id: string
  provider?: "notebooklm"
  lane: "work" | "memory"
  action?: "status"
  by?: string
}
```

Result returns the targeted lane state in `sync`. Implementations that list
`sync.work` or `sync.memory` in `unavailable_capabilities` MUST still expose
canonical read-only status after the upgrade. A legacy client that sends
`action=run` MUST receive `capability_unavailable` before any provider-side
mutation.

#### `group_space_provider_credential_status`

Read provider credential status (masked metadata only, no secret values).

Args:
```ts
{
  provider?: "notebooklm"
  by?: string // user-only
}
```

Result:
```ts
{
  provider: "notebooklm"
  credential: {
    provider: "notebooklm"
    key: string
    configured: boolean
    source: "none" | "store" | "env"
    env_configured: boolean
    store_configured: boolean
    updated_at?: string | null
    masked_value?: string | null
  }
}
```

#### `group_space_provider_credential_update`

Update or clear provider credentials in the daemon secret store.

Args:
```ts
{
  provider?: "notebooklm"
  by?: string // user-only
  auth_json?: string
  clear?: boolean
}
```

Notes:
- `clear=true` removes stored credentials for this provider.
- `auth_json` is write-only and never returned in response payloads.
- Environment credential (`CCCC_NOTEBOOKLM_AUTH_JSON`) has higher precedence than stored credentials.
- Updating or clearing the effective stored credential invalidates its prior verified-ready state;
  callers must run a successful health check before the provider is reported `write_ready=true`.

Result:
```ts
{
  provider: "notebooklm"
  credential: {
    provider: "notebooklm"
    key: string
    configured: boolean
    source: "none" | "store" | "env"
    env_configured: boolean
    store_configured: boolean
    updated_at?: string | null
    masked_value?: string | null
  }
}
```

#### `group_space_provider_health_check`

Run provider health check and update provider state (`active`/`degraded`/`disabled`) accordingly.

Args:
```ts
{
  provider?: "notebooklm"
  by?: string // user-only
  auth_json?: string // optional candidate storage-state JSON
}
```

When `auth_json` is present it is treated as write-only credential material: it is never
returned, persisted, or used to update the current provider state. This candidate-validation
form lets browser-auth controllers verify a captured session before committing it.

Result:
```ts
{
  provider: "notebooklm"
  healthy: boolean
  health?: Record<string, unknown>
  error?: { code: string; message: string }
  provider_state: Record<string, unknown>
  credential: {
    provider: "notebooklm"
    key: string
    configured: boolean
    source: "none" | "store" | "env"
    env_configured: boolean
    store_configured: boolean
    updated_at?: string | null
    masked_value?: string | null
  }
}
```

#### `group_space_provider_auth`

Control provider auth flow (`status`/`start`/`cancel`/`disconnect`) for backend-managed
NotebookLM sign-in.

Args:
```ts
{
  provider?: "notebooklm"
  action?: "status" | "start" | "cancel" | "disconnect"
  timeout_seconds?: number
  projected?: boolean // when true, expose sign-in through the projected browser surface instead of a daemon-host browser window
  by?: string // user-only
}
```

Result:
```ts
{
  provider: "notebooklm"
  provider_state: Record<string, unknown>
  credential: {
    provider: "notebooklm"
    key: string
    configured: boolean
    source: "none" | "store" | "env"
    env_configured: boolean
    store_configured: boolean
    updated_at?: string | null
    masked_value?: string | null
  }
  auth: {
    provider: "notebooklm"
    state: "idle" | "running" | "succeeded" | "failed" | "canceled"
    phase?: string
    delivery?: "local_browser" | "projected_browser" | ""
    session_id?: string
    started_at?: string
    updated_at?: string
    finished_at?: string
    message?: string
    error?: { code: string; message: string } | Record<string, unknown>
    projected_browser?: {
      active: boolean
      state: string
      message?: string
      error?: { code?: string; message?: string } | Record<string, unknown>
      strategy?: string
      url?: string
      width?: number
      height?: number
      started_at?: string
      updated_at?: string
      last_frame_seq?: number
      last_frame_at?: string
      controller_attached?: boolean
    }
  }
}
```

Notes:
- `start` may open a browser on the daemon host for Google sign-in when `projected` is false.
- `start` SHOULD expose the sign-in flow through a projected browser surface when `projected=true`.
- When the daemon advertises both provider-auth browser attach capabilities as
  false and a product Web process owns the browser lifecycle, daemon-level
  `start`/`cancel`/`disconnect` MUST return `capability_unavailable`; `status`
  remains a valid durable credential/provider-state projection.
- Provider write readiness remains gated by `auth_configured` and runtime mode.

#### `space_provider_auth_browser_attach`

Attach to the currently active projected provider-auth browser surface over a dedicated bidirectional NDJSON stream.

Args:
```ts
{
  provider: "notebooklm"
  by?: string // user-only
  viewer_mode?: "auto" | "screencast" | "vnc"
}
```

Handshake result:
```ts
{ provider: "notebooklm" }
```

Streaming mode:
- After a successful handshake, the connection upgrades into the browser-surface stream described in §4.6.
- The daemon emits `state` items when runtime/session status changes and `frame` items for captured browser frames.
- The client MAY send browser-control commands (`navigate`, `back`, `refresh`, `click`, `scroll`, `key`, `text`, `resize`, `close`, `disconnect`).
- At most one active controller MAY be attached at a time; a second attach attempt SHOULD fail with a busy-style error.
- If no active projected auth browser exists, attach SHOULD fail with `browser_surface_not_found`.
- If the underlying browser runtime is no longer active, attach SHOULD fail with `browser_surface_not_active`.

#### `space_provider_auth_browser_vnc_attach`

Attach to the currently active projected provider-auth browser surface over a raw RFB/VNC stream.

Args:
```ts
{
  provider: "notebooklm"
  by?: string // user-only
}
```

Handshake result:
```ts
{ provider: "notebooklm" }
```

Streaming mode:
- After a successful handshake, the connection upgrades into a raw VNC/RFB byte stream.
- The operation SHOULD fail with `browser_vnc_unavailable` when the browser surface is not backed by a local VNC projection.

### 8.19 Web Model Browser Surface (Optional)

ChatGPT browser delivery uses one plain-text submission path for Instant
conversations. The user selects Instant in ChatGPT.

#### `runtime_wait_next_turn`

Accept one pending structured-runtime delivery turn. This operation is mutating:
it claims work, records pull delivery as accepted, and sets the actor's active
turn. It MUST NOT advance the Mail cursor.

Args:
```ts
{
  group_id: string
  actor_id: string
  by: string                 // MUST equal actor_id
  limit?: number             // 1..20, default 20
  transport?: "web_model_pull" | "web_model_browser" // internal browser owner only
  resume_turn_id?: string    // internal browser owner only
}
```

`kind_filter` is not supported. Runtime delivery selects only pending direct
delivery work; ordinary `message_mode="mail"` messages remain in Inbox until an
explicit promotion or a mailbox notice creates direct work.

Result is one of:
```ts
{ status: "stopped"; turn: null }
{ status: "turn_in_progress"; turn: null; active_turn_id: string; event_ids: string[];
  browser_recovery_required?: true }
{ status: "idle"; turn: null; suggested_retry_after_ms: number }
{
  status: "work_available"
  turn: {
    turn_id: string
    group_id: string
    actor_id: string
    event_ids: string[]      // exact canonical delivery batch
    latest_event_id: string
    latest_ts: string
    messages: Event[]
    coalesced_text: string
    system_prompt: string
    delivery: {
      mode: "runtime_delivery"
      transport: "web_model_pull" | "web_model_browser"
      max_events: number
    }
  }
}
```

An `idle` result records the actor as waiting with no active turn. A
`web_model_browser` wait whose stored runtime state already says exactly that
leaves the Group document unchanged, so a browser polling while idle does not
rewrite it; that state's `updated_at` is not a polling heartbeat.

For `web_model_pull`, every returned source event MUST already have a durable
`runtime.delivery` state of `accepted`. For `web_model_browser`, this operation
only establishes the browser claim; `web_model_browser_delivery_record` settles
the claim after the submit boundary. A second wait while the actor owns an active
turn MUST return `turn_in_progress` and MUST NOT replace that turn. The nonempty
`active_turn_id`, rather than a display status such as working/idle/waiting, owns
that turn; status heartbeats do not release it. Completion releases only its
matching active identity and cannot clear a replacement turn. A browser whose
attempt was deferred MAY pass `resume_turn_id` equal to the active turn, with
`transport: "web_model_browser"`, to take that turn back. It receives exactly the
events of the turn, in their order, whatever `limit` and later Mail state say; if
any event is no longer claimed by `web_model_browser`, the result is
`turn_in_progress` and the turn is unchanged. The MCP tool drops `transport` and
`resume_turn_id`: a tool caller always pulls.
For an internal browser wait only, `turn_in_progress` also includes
`browser_recovery_required: true` when every active event's latest delivery is
`ambiguous` or `failed` on `web_model_browser`. This covers claims settled by a
daemon restart and failed turns left by an older version; it does not release
the turn or authorize automatic resubmission. The browser adapter consumes this
signal after its ordinary page-readiness checks, while holding its existing
browser-work lock. It records that exact turn as ambiguous, completes it, and
asks the user to review the conversation before later deliveries resume.
Claimed, accepted, mixed-transport and pull turns do not receive the signal.
`coalesced_text` MUST preserve the complete daemon-rendered batch without a
secondary character-count truncation. Browser-originated oversized text is
converted to a `.txt` attachment before daemon delivery; the canonical
`messages` array remains the source of truth for every structured turn.

The browser adapter MUST wait for a signed-in conversation composer before claiming new work.
A guest composer or provider security-verification page MUST NOT count as ready. While waiting
for sign-in or verification, background delivery MUST NOT navigate to the saved conversation;
existing ambiguous submissions still follow their normal reconciliation contract.
A browser adapter MUST NOT overwrite an unrelated non-empty composer draft.
Legacy draft recovery MAY replace only the exact expected old draft, revalidated
on the same target page immediately before replacement, with no user messages,
submission echo, or response generation. This MUST NOT grant general overwrite
permission or replay an already-submitted message. After
an unverified submission, it MUST fence later deliveries even for an existing
conversation, until direct evidence verifies that submission or the user
explicitly resolves it. User acknowledgement MUST NOT replay the unverified turn
or fabricate an accepted runtime handoff. Ordinary occupied composers detected
before claiming work MUST leave pending daemon work unclaimed. The adapter also
MUST wait while the provider is visibly generating a response.

Immediate submission checks and later recovery MUST use the same receipt:
the current batch, source-event and Actor marker in a user message. Message-node
counts can change when history is loaded or virtualized and MUST NOT acknowledge
a send. Assistant quotes, an emptied composer, generation indicators and a
successful click dispatch are not sufficient receipts. Recovery MUST inspect
the currently owned bound page rather than promote stored weak observations.
Before clicking Send, the adapter MUST recheck the staged draft and the button's
stable, unobstructed viewport position. Background-window dispatch MUST NOT rely
on a rendering callback or activate another Actor's window.

Only one worker and one submission may own an Actor's delivery at a time;
rejected acquisition MUST NOT release the current owner's registration. While a
submission remains unverified, the adapter MAY observe the same owned, bound
conversation for the exact batch, source-event and Actor marker in a user message.
That later receipt (including a manual send) MUST append the accepted handoff
before releasing subsequent work. An empty composer, an unrelated message, an
assistant echo or a different conversation MUST NOT resolve the uncertainty.
Reconciliation MUST NOT click Send, navigate, or modify a draft.

#### `runtime_complete_turn`

Close the actor's exact active structured-runtime turn after processing.

Args:
```ts
{
  group_id: string
  actor_id: string
  by: string                 // MUST equal actor_id
  turn_id: string
  event_ids: string[]        // MUST exactly equal the active turn event_ids
  delivery_id?: string       // default `runtime:<turn_id>`; part of the replay fingerprint
  status?: "done" | "partial" | "failed" | "cancelled" // default done
  summary?: string
}
```

`latest_event_id` is not supported. Every supplied event MUST already have a
terminal handoff fact (`runtime.delivery=accepted|ambiguous`) for this actor.
Completion records runtime progress and releases the active turn; every status,
including `done`, MUST leave the Mail cursor unchanged. An actor consumes
Inbox contents only through `inbox_read` / `cccc_inbox_read`.
The daemon MUST persist a deterministic `runtime.turn.completed` receipt before
acknowledging completion. An exact retry with the same actor, turn, event IDs,
status, and delivery ID MUST replay that receipt even after active-turn state was
cleared. Reusing the turn identity with a different fingerprint MUST fail with
`completion_conflict`.

Common result fields:
```ts
{
  status: "done" | "partial" | "failed" | "cancelled"
  turn_id: string
  delivery_id: string
  completion_event: CCCSEventV1 // kind="runtime.turn.completed"
  processed_event_ids: string[]
  followup_delivery_scheduled: boolean
  summary: string
}
```

#### `web_model_runtime_recover_turn`

Rebuild a previously handed-off Web Model turn without changing runtime state,
delivery state, or the actor Mail cursor. This is used only to reconcile a
persisted browser-delivery attempt after process interruption.

Args:
```ts
{ group_id: string; actor_id: string; event_ids: string[] }
```

Result:
```ts
{
  status: "recovered"
  turn: {
    turn_id: string
    group_id: string
    actor_id: string
    event_ids: string[] // canonical ledger order
    latest_event_id: string
    latest_ts: string
    messages: Event[]
    coalesced_text: string
    system_prompt: string
    delivery: {
      mode: "recovery_no_delivery_mutation"
    }
  }
}
```

Every event MUST exist, be addressed to the actor, have a supported turn kind,
and already have a terminal handoff fact (`runtime.delivery=accepted|ambiguous`).
The operation MUST NOT change delivery state, read state, active runtime state,
or completion state.

#### `web_model_browser_delivery_record` (internal)

Append a browser-delivery observation for a claimed Web Model turn. The browser
owner uses this operation to expose the canonical message status in the Web
surface and to settle the runtime handoff; it does not complete the turn or
advance the actor cursor.

Args:
```ts
{
  group_id: string
  actor_id: string
  by: string                 // MUST equal actor_id
  turn_id: string
  event_ids: string[]        // 1..20 addressed chat.message/system.notify IDs
  delivery_id: string
  browser_delivery: {
    state: "submitting" | "submitted" | "bound" | "pending" | "ambiguous" | "failed"
    detail?: string
    provider?: string
    target_url?: string
    bound_conversation_url?: string
    pending_conversation_url?: string
    auto_bind_new_chat?: boolean
    resolved_pending_new_chat?: boolean
    submission_evidence?: string  // ambiguous and failed only; see below
  }
}
```

Result:
```ts
{ event: CCCSEventV1 }
```

Each call appends an ordinary `web_model.browser_delivery.<state>` event.
For `ambiguous` and `failed`, the event's `error` holds `detail`, the readable
reason, and `submission_evidence` holds the browser's machine-readable evidence
code, such as `composer_occupied` for a batch held back because a different
draft occupied the composer, trimmed and cut to 128 characters; an empty value
is omitted. For the other states, `detail` is itself the evidence and is stored
as `submission_evidence`; a separate `submission_evidence` argument is ignored.
`submitted` and `bound` MUST settle every referenced runtime claim as
`runtime.delivery=accepted`; `ambiguous` and `failed` settle it with the matching
terminal outcome. `failed` means nothing was handed to the conversation: it
releases the matching active turn, and it MUST NOT replace `ambiguous`, which
keeps work out of the queue. A batch that may remain staged in a composer is
`ambiguous`, never `failed`. `submitting` and `pending` remain observations only. The
browser owner MUST record the terminal handoff before `runtime_complete_turn` so
completion cannot outrun delivery evidence. If the record call itself fails, a
verified submission remains completion-pending and reconciliation retries this
operation; it MUST NOT resubmit the browser prompt. A verified late submission
MUST remain recorded even after an earlier ambiguous outcome; it may establish
accepted handoff without changing a newer active turn. Missing active projection
alone MUST NOT convert a claimed submission into a withdrawn notice.

#### `web_model_browser_attach`

Attach to the currently active managed Web Model browser surface over a dedicated bidirectional NDJSON stream.

Args:
```ts
{
  group_id?: string
  actor_id?: string
  by?: string
  viewer_mode?: "auto" | "screencast" | "vnc"
}
```

Handshake result:
```ts
{ group_id: string; actor_id: string }
```

Streaming mode:
- After a successful handshake, the connection upgrades into the browser-surface stream described in §4.6.
- The daemon emits `state` items when runtime/session status changes and `frame` items for captured browser frames.
- The client MAY send browser-control commands (`navigate`, `back`, `refresh`, `click`, `scroll`, `key`, `text`, `resize`, `close`, `disconnect`).
- The daemon owns the browser runtime; Web clients are surface proxies and MUST NOT create a separate browser runtime for the same Actor.
- When `group_id` or `actor_id` is supplied, the Actor MUST exist and use `runtime=web_model|grok_web_model`.
- If no active Web Model browser surface exists, attach SHOULD fail with `browser_surface_not_found`.
- If the underlying browser runtime is no longer active, attach SHOULD fail with `browser_surface_not_active`.

#### `web_model_browser_vnc_attach`

Attach to the currently active managed Web Model browser surface over a raw RFB/VNC stream.

Args:
```ts
{
  group_id?: string
  actor_id?: string
  by?: string
}
```

Handshake result:
```ts
{ group_id: string; actor_id: string }
```

Streaming mode:
- After a successful handshake, the connection upgrades into a raw VNC/RFB byte stream.
- The operation SHOULD fail with `browser_vnc_unavailable` when the browser surface is not backed by a local VNC projection.

### 8.20 Copy Groups

Copy Groups operations export/import durable CCCC group state as a zip package. Copy packages contain CCCC group state only; workspace repository files are not included.

#### `group_copy_export`

Export one group as a base64-encoded zip package.

Args:
```ts
{
  group_id: string
  by?: string
}
```

Result:
```ts
{
  package_b64: string
  filename: string
  manifest: {
    kind: "cccc.group_copy"
    version: number
    source_group_id: string
    source_title?: string
    exported_at: string
    cccc_version?: string
    source_platform?: string
    export_mode: "group_state_only"
    workspace_included: false
    contains_secrets: false
    content_digest?: string
    content?: Record<string, unknown>
  }
}
```

Notes:
- Export MUST exclude live runtime state, browser profiles, credentials, connector secrets, lock files, and rebuildable caches.
- Export and import MUST exclude the Group message pin directory (`state/message_pins/`), including transient files. Copied or imported Groups start with an empty pinned-message list; the original messages remain in the copied ledger.
- Export and import MUST exclude persisted IM credentials and temporary authorization state, including `state/im_weixin_credentials.json`, `state/im_weixin_context_tokens.json`, `state/im_dingtalk_sessions.json`, and `state/im_pending_keys.json`, as well as legacy `state/actor-secrets.json`; import MUST apply exclusions even when an older package declares `contains_secrets: false`.
- Export and import MUST exclude `.tmp`-prefixed files directly in the Group root or `state/` directory, where atomic writes may temporarily contain unredacted data.
- Export MUST scrub actor environment secrets from packaged `group.yaml`.
- `contains_secrets: false` means CCCC-managed live credentials and auth sessions are excluded. The package can still contain user-provided sensitive content such as ledger history, memory, blobs, and attachments.
- This compatibility operation is intended for small packages. Large packages SHOULD use `group_copy_export_file` and pass the returned `package_path` to preview/import.

#### `group_copy_export_file`

Export one group as a zip package stored on the daemon host filesystem.

Args:
```ts
{
  group_id: string
  by?: string
}
```

Result:
```ts
{
  package_path: string
  package_size_bytes: number
  filename: string
  manifest: {
    kind: "cccc.group_copy"
    version: number
    source_group_id: string
    source_title?: string
    exported_at: string
    cccc_version?: string
    source_platform?: string
    export_mode: "group_state_only"
    workspace_included: false
    contains_secrets: false
    content_digest?: string
    content?: Record<string, unknown>
  }
}
```

Notes:
- The package path is a temporary daemon-local file path intended for local download flows.
- This operation uses the large package limit. Secret-scrubbing requirements match `group_copy_export`.

#### `group_copy_preview_import`

Validate a copy package and return an import preview without writing group state.

Args:
```ts
{
  package_b64?: string
  package_path?: string
  by?: string
}
```

Exactly one of `package_b64` or `package_path` is required. `package_b64` is a small-package compatibility path; large local flows SHOULD use `package_path`.

Result:
```ts
{
  preview: {
    manifest: Record<string, unknown>
    source_group_id: string
    source_title: string
    actor_count: number
    actors: Array<{ id: string; title: string; runtime: string; runner: string; enabled: boolean; native_session: boolean }>
    source_workspace_root: string
    workspace_root_exists: boolean
    group_id_conflict: boolean
    target_default_scope_conflict?: boolean
    requires_reconnect?: { chatgpt_web_model: boolean; grok_web_model: boolean; notebooklm_group_space: boolean; native_sessions: boolean }
    workspace_included: false
    contains_secrets: false
    runtime_reset?: Record<string, unknown>
  }
}
```

Errors:
- `invalid_group_copy` when the payload is not a valid supported CCCC group copy.
- `contains_secrets: false` in the preview has the same meaning as export: system credentials are excluded, but user content in ledger history, memory, blobs, and attachments can still be sensitive.
- Preview Actor `enabled` describes the imported state: native-session memberships are disabled, even within the same Home. `native_session` and `requires_reconnect.native_sessions` MUST identify these memberships without guessing from Runtime alone.

#### `group_copy_import`

Import a group copy into the current `CCCC_HOME`.

Args:
```ts
{
  package_b64?: string
  package_path?: string
  workspace_root?: string
  title?: string
  by?: string
}
```

Exactly one of `package_b64` or `package_path` is required. `package_b64` is a small-package compatibility path; large local flows SHOULD use `package_path`.

Result:
```ts
{
  group_id: string
  source_group_id: string
  group_id_conflict: boolean
  workspace_root: string
  active_scope_key: string
}
```

Notes:
- Import MUST stage and validate copy package contents before moving them into `groups/<group_id>`.
- If the source `group_id` conflicts in the target home, import MUST allocate a new group id.
- In the active ledger and archived ledger segments, a history line whose top-level `group_id` identifies the source Group MUST use the imported `group_id`. Its nonempty source active `scope_key`, when present, MUST be mapped to the imported active scope. Other Groups' identities, unidentified records, event ordering, IDs, and event data MUST be preserved. Mapping an identity does not certify an otherwise damaged record as readable.
- When neither Group nor active scope identity changes, archived segment bytes MUST be preserved. Import MUST NOT make later gzip members visible as history when the ledger reader would only read the first member; it MAY reject such a segment when identity rewriting is needed.
- Imported groups MUST start stopped: `running=false`, `state="idle"`.
- Imported native Actors MUST retain their `external_session_id` and history but have `enabled=false`; ordinary managed Actors retain their configured enabled state. Import MUST clear the copied native direct-reuse index and MUST NOT change the source Group. Native memberships require an explicit user resume/admission before they can access tools or receive messages, including when the same Home already has that source alive. Copy packages do not carry lifecycle/receiver authority.
- `workspace_root`, when supplied, remaps the active workspace root during import.
- Import MUST reject unsupported copy package schema versions, workspace-including copy packages, secret-containing copy packages, path traversal, symlinks, duplicate entries, and unsafe package paths.

## 9. Appendix: Example Lines

### 9.1 Ping

Request line:
```json
{"v":1,"op":"ping","args":{}}
```

Response line:
```json
{"v":1,"ok":true,"result":{"version":"0.4.x","implementation":"rust","pid":12345,"ts":"2026-01-13T12:34:56Z","ipc_v":1,"capabilities":{"events_stream":true,"remote_access":true}},"error":null}
```

### 9.2 Error

```json
{"v":1,"ok":false,"result":{},"error":{"code":"missing_group_id","message":"missing group_id","details":{}}}
```


### External ASR Web boundary

External provider credentials are Web-owned configuration, not daemon IPC or
Group settings. Administrator-only Web routes are:

- `GET /api/v1/voice/asr/providers`: redacted provider configuration and credential-presence flags.
- `PUT /api/v1/voice/asr/providers/{provider}`: update Bailian/Volcengine configuration; omitted/blank secrets preserve existing values; `clear_credentials=true` explicitly clears credentials.
- `POST /api/v1/voice/asr/providers/{provider}/probe`: test the saved connection without audio.

Group assistant settings select `recognition_backend=external_provider_asr` and
`external_asr_provider=bailian|volcengine`; they never carry provider secrets.
The existing leased `/transcriptions/ws` route accepts this backend and preserves
`ready`, `partial`, `final`, `final_asr_text`, `error`, and `closed` semantics.
External document checkpoints use `external_provider_asr_streaming` and explicit
`auto_document_max_window_seconds` scheduling (10–300 seconds; absent means 300).
An explicit null disables periodic submission until stop/recovery. Stable sentences
MUST be buffered and flushed in audio-time order; periodic ticks MUST flush due
text even when the provider sends no further sentences. Stop/recovery MUST flush
pending text regardless of this setting. Provider completion MUST NOT bypass
checkpoint recovery: retries retain segment IDs, and a connected browser MUST
receive `final_asr_text` with persistence status even after the final packet's
checkpoint failed. These checkpoints have
`transcript_stage=live`; complete final revisions use
`external_provider_asr_final`, `transcript_stage=final`, and
`supersede_stage=live`. Late live input MUST NOT create another semantic input
once that session has a final cloud revision. Provider errors are sanitized;
`recovered_text` on an error contains only recognized non-document speech for
recovery into the originating composer, not an automatic Agent request.

A complete final revision MUST NOT be submitted while any nonempty cloud
checkpoint lacks acknowledgement. Final revision persistence is not proof of
checkpoint or semantic-input delivery. In this case `final_asr_text` MUST report
`transcript_persistence=failed`, `transcript_persisted=false`, and
`transcript_pending_segments`, in audio-time order. Each pending record contains
the original daemon `segment_id`, `text`, `start_ms`, and `end_ms`; an uncertain
write acknowledgement MUST retain its original idempotency key too.

The browser retries these records sequentially through the existing transcript
append operation using the recording's Group, session, document, language, and
model. Each retry is stable live input (`is_final=true`, `flush=true`,
`transcript_stage=live`, backend `external_provider_asr_streaming`). Only after
all acknowledgements may a complete final result be retried as `final-asr`.
Pending checkpoints take precedence over `partial=true`: partial results MUST
also recover their pending records, but MUST NOT submit a superseding final
revision. A failed browser checkpoint retry stops the sequence and retains the
remaining IDs and text in its error details. The Web UI reports failure and
returns this unconfirmed text to the original Group's composer for user recovery;
it MUST NOT dispatch it automatically, mark it committed, or retry indefinitely.

### Standalone Direct Group administration

The operations below are user-only (`by` must be `user`, default `user`). They do
not require membership and do not grant Web administration to the remote peer.
New Direct grants and approvals require an existing local `group_id`. Administrator
status/revoke/remove also accept an original missing Group ID, permitting cleanup
of records left by an interrupted deletion; another Group ID cannot remove them.

| Operation | Additional arguments | Result |
| --- | --- | --- |
| `connect_direct_status` | `group_id` | Listener configuration, local `addresses: [{interface, bind, address}]` suggestions, fresh runtime diagnostics, redacted relations for this Group |
| `connect_direct_configure` | `listener: {bind, address} \| null`, `display_name?`, `expected_listener?` | `{configured:true}`; actual listener state is checked separately |
| `connect_direct_invite` | `group_id`, `expected_listener?: {bind, address}`, `reusable?: bool`, `expires_in_seconds?: 0` | `{invitation}`. Omitted or false `reusable` issues a 30-minute single-use v1 invitation. With `reusable:true`, omit the lifetime or pass `0` to create a permanent v3 key with `expires_at:"never"`. A nonzero lifetime with `reusable:true` is rejected. |
| `connect_direct_copy_invite` | `group_id`, `id` | `{invitation}`. Explicit administrator-only retrieval of a permanent shared invitation. |
| `connect_direct_delete_invite` | `group_id`, `id` | `{removed:true}`; retires the key and all its pending/approved grants; existing channels lose authorization and old IDs cannot reconnect |
| `connect_direct_join` | `group_id`, `invitation` | `{id}`; persists the request, not approval |
| `connect_direct_approve` | `group_id`, `id` | `{updated:true}`; receiver approves the exact pending pair |
| `connect_direct_revoke` | `group_id`, `id` | `{updated:true}`; authorization is revoked before return |
| `connect_direct_remove` | `group_id`, `id` | `{removed:true}`; only revoked or expired unapproved records |

`connect_direct_status` is read-only; configuration uses its own store
lock without a global dispatcher permit, while invitation/join/approval/revocation/removal use Group write permits
and the shared local store lock. Peer network waits do not hold these permits.
Status never returns the invitation or secret digest. Local addresses are read
from operational interfaces on the daemon machine, excluding loopback, wildcard,
multicast and link-local addresses. Common tunnel and guest network names
rank last. Tunnel addresses in 198.18.0.0/15 are omitted. Each IP appears
once, on its highest-ranked interface. Suggestions do not promise reachability
or change saved settings. Enumeration failure yields an empty list, allowing manual
configuration. Each suggestion carries a matching IPv4/IPv6 wildcard bind and the
configured local port (default 8847). No discovery packet is sent.

Reusable-invitation support is advertised as `capabilities.reusable_invitations:true`; permanent v3 keys and key-wide deletion additionally advertise `permanent_invitations:true` and `invitation_revocation:true`
in Direct status. `shared_invitations` contains only this Group's invitation
metadata (`id`, `address`, `created_at`, `expires_at`, `uses`, `current`, `expired`), never
bearer material. The address is the endpoint stored in the issued invitation, including after the receiver changes its listener.
Saved keys in retired invitation formats have `current:false` and remain available for explicit deletion.
The Web and CLI default to the 30-minute single-use invitation. An explicit permanent selection, including CLI `--permanent`, checks permanent-key capability, requests `reusable:true, expires_in_seconds:0`, and verifies the returned v3 invitation before offering it to the administrator. Receivers persist the
reusable bearer invitation in the existing private Direct store so an explicit
administrator copy action can retrieve it later. Each new admission creates a separate pending grant requiring receiver approval.
A permanent v3 key can have at most eight pending grants. A full key rejects new requests until the receiver reviews a pending grant. Existing requests, approved grants and other keys retain their own state. Duplicate requests do not increment `uses`. Passing a deadline preserves already approved grants. Explicit key deletion retires all of its pending and approved grants, denies old IDs on reconnect, and prevents queued requests from obtaining new authority through that key.
When supplied, `expected_listener` compares the full saved listener under the store
lock: configure accepts null to mean previously disabled; invite requires an object.
A mismatch rejects the mutation instead of overwriting another setup or issuing an
invitation for a different address. Omitted expectations preserve explicit CLI use.
The Web create action can sequence configuration, bounded readiness reads and one
invitation mutation. No peer wait holds a dispatcher permit; closing the page or a
failed/uncertain step must not schedule a delayed invitation or retry a POST. Relation `expires_at`
reports the invitation deadline; it does not expire an already active grant.
For a joining pending record, `expired:true` means the local deadline passed, not
that approval was refused. `state:expired` is the receiver's terminal refusal;
unconfirmed pending records remain reconcilable and require cancellation before
removal. Local deletion/reset retires the old Group's Direct records and catalogs,
retaining their IDs as retirement markers.
`initiated` distinguishes the joining side from the receiving administrator who
must approve. A saved pending request alone does not prove peer contact.
`connect_catalog` includes
approved Direct pairs in `external_groups` without an account; it never grants
instance-wide discovery. `connect_status.group_connections` includes active
Direct relations. `connect_group_status.direct_routes` identifies account link
IDs whose exact pair has an explicit Direct route preference; this is a display
projection, not a replacement grant or confirmation of delivery. The
[Connect standard](CCCC_CONNECT_V1.md#standalone-direct-group-connections)
defines identity, transport, routing and durable delivery semantics.

### Web realtime transport (not daemon IPC)

`GET /api/v1/events/ws` upgrades an authenticated browser connection. The optional
`connect_frame` query parameter carries the existing frame capability. On one
socket the client may maintain one subscription for each `global`, `ledger`, and
`headless` channel. These use the same event sources as their SSE counterparts.

- Subscribe: `{"type":"subscribe","channel":"ledger","id":2,"group_id":"g_example","cursor":"last-event-id"}`.
- Headless subscribe additionally accepts `replay` (default `true`).
- Unsubscribe: `{"type":"unsubscribe","channel":"ledger","id":2}`.
- Ready: `{"type":"ready","channel":"ledger","id":2}`.
- Event: `{"type":"event","channel":"ledger","id":2,"message":{"event":"ledger","id":"event-id","data":{}}}`.
- Producer termination or rejection: `{"type":"closed","channel":"ledger","id":2,"code":"permission_denied"}`; `code` may be absent for EOF.
- Connection-level rejection: `{"type":"fatal","code":"auth_required"}`.
- Heartbeat: `{"type":"heartbeat"}`; WebSocket Ping/Pong also verifies peer liveness.

Subscription IDs must identify the logical subscription, change when a Group is
replaced, and be echoed on all its packets. Subscribing again replaces that channel's
producer; unsubscribe only affects the matching ID. Scope and live authority checks
apply to subscription messages because the socket URL itself contains no Group ID.

The `global` event data contains `v`, `id`, `ts`, `kind` and `group_id` for
Groups the viewer can access. Chat messages explicitly addressed to the user
also carry `user`, set to `request` when they ask the user to reply and
`message` otherwise. Messages from the user and source copies of cross-Group
sends omit this field. The stream carries metadata only. When a Group is first
discovered, the stream can replay a bounded ledger tail. If that tail contains
import markers (`group.create` with `data.imported=true`), replay starts at the
last marker and includes it.

## Web Model instance connector and conversation binding

The private Web port owns one shared ChatGPT browser/profile with a persistent independent window/Page target per Actor. Shared login affects every Actor; global settings own login and connector credentials, Actor settings own conversation pairing. No active-tab switching or model-declared Actor identity is allowed. A manually closed Actor window stays paused for that Actor generation only; Actor/Group removal and generation replacement MUST retire its closed-window marker even after its browser session is gone. Old Actor-specific connector stores require explicit reconfiguration, preserve user history and unresolved delivery evidence, and MUST NOT authorize tools or automatic redelivery.

Shared login and Actor windows MUST become viewable and closable after navigation starts, without waiting for the provider's DOMContentLoaded or load event. Window availability is distinct from delivery readiness: the existing target, composer, draft and running-state checks still apply before claiming or submitting work. The global shared-browser close endpoint MUST close only its provider's owned login Page; it MUST preserve Actor windows, bindings and authenticated profile, without requiring Actors to stop. Where the session owner holds browser resources, it owns the shared process and display: Web shutdown and a stop that keeps agents leave them running, and an ordinary stop closes them. Otherwise Web shutdown closes them.

Browser status MUST distinguish positive sign-in or security-verification evidence from a missing, loading or unrecognized conversation input. An inspection failure MUST NOT imply missing login. Private Web browser-session reads expose the latest `checked_at` and may report `page_not_ready`, `loading`, `unchecked`, or `inspection_failed`; an explicit `inspect=true` recheck observes the existing Page without navigation, prompt submission or task creation. Delivery and pairing MUST share message-role recognition for the current ChatGPT DOM: a batch echo requires a user message, and a pairing receipt requires a subsequent assistant message before the next user boundary. A surrounding turn containing both roles is not an assistant receipt.

These IPC operations use the daemon global write permit and require `by=user`; none is an Actor MCP catalog operation:

| Operation | Required input / effect |
|---|---|
| `web_model_connector_configure` | Optional `provider` (`chatgpt_web`, default, or `grok_web`); boolean `rotate` and `create_only` default to `false`. Without `rotate=true`, atomically create only when absent or revoked: return `outcome=created`, `connector` and the new `secret`, or `outcome=existing` with the unchanged connector and no secret. Explicit `rotate=true` replaces only an active connector's credential and returns `outcome=rotated`, `connector` and the new `secret`; absent or revoked is `connector_unavailable`. Returning an existing connector and rotating it preserve its bindings, pairings, routing keys and Dots state. `create_only` never selects rotation; combining it with `rotate=true`, or supplying a non-boolean flag, is `invalid_argument` before mutation. |
| `web_model_connector_revoke` | `connector_id`; disable all tool routes and pending pairings. |
| `web_model_pairing_begin` | `connector_id`, `group_id`, `actor_id`; optional `automatic=true` requires an enabled, unbound Web Model Actor in a running, non-paused Group; otherwise requires a stopped Actor. Issue one 10-minute code, persisting only its hash and automatic intent. |
| `web_model_pairing_accept` | `connector_id`, `code`, `session_key`; private Web port forwards the authenticated host session hash. Return a unique, idempotent receipt for this candidate/session; receipt alone grants no business authority. |
| `web_model_pairing_confirm` | `connector_id`, `group_id`, `actor_id`, `pairing_id`, `url`; current generation, accepted unexpired pairing and verified stable ChatGPT URL. Recheck the persisted automatic lifecycle condition (or stopped Actor for manual replacement). Bind atomically; reject session/URL collisions. |
| `web_model_pairing_cancel` | `connector_id`, `group_id`, `actor_id`, `pairing_id`; cancel only the named incomplete candidate without changing an existing binding; retain the cancellation to prevent automatic retries. |
| `web_model_pairing_fail` | `connector_id`, `group_id`, `actor_id`, `pairing_id`, `error_code`; retire the named incomplete attempt, reject later acceptance/confirmation, preserve existing bindings and display the failure. A late failure MUST NOT alter a replacement or committed attempt. |
| `web_model_grok_bind` | `connector_id`, `group_id`, `actor_id`, `url`; user-only, no active turn and matching Grok connector. The exclusive daemon operation preserves enabled state. Canonical HTTPS `grok.com/bot/<UUID>` URL, unique within the connector. Saving the same current-generation URL is idempotent. A changed URL requires no canonical active turn. |
| `web_model_binding_remove` | `connector_id`, `group_id`, `actor_id`; stopped Actor with no unresolved delivery; remove only its binding/pairing. |

Normal Actor startup authorizes one initial automatic setup exchange for an enabled, unbound Actor in a running Group. The Web supervisor prepares its owned window; no business delivery is claimed until a binding is verified. An existing current-generation attempt, including expired, failed, cancelled or orphaned attempts, MUST prevent another automatic send. Unrelated Actor setup MUST NOT prune these attempt fences.

The private Web `POST /api/v1/web-model/pairing` exposes `connect` (explicit retry or stopped-Actor replacement), `cancel`, and `remove`. It does not activate the Actor. A bounded Web-owned task sends a one-time code to the captured Page without navigation or overwriting text/attachments. Before `web_model_pairing_confirm`, it MUST verify the returned receipt in an assistant reply after the exact setup message on that same Page, and a stable conversation URL (unchanged for an existing conversation). MCP receipt alone MUST NOT trigger confirmation. The receipt is generated after acceptance and is absent from the setup prompt and status API. On automatic success, release the pairing control permit and resume the existing business delivery worker.

Pairing submission deduplication MUST compare the complete setup message, including its unique code. A shared explanatory prefix from an earlier attempt is not evidence that the current setup message has been sent.

An initial handshake started on the new-chat page MUST wait through ChatGPT's provisional `/c/WEB:<client-id>` URL (including its encoded-colon form) on that same Page. A provisional URL MUST NOT be bound, even with a visible receipt; confirmation still requires the stable conversation URL and receipt proof. This transition allowance MUST NOT apply to a handshake started in an existing conversation. Browser inspection failure is an interruption, not evidence that the user changed conversations.

Pairing/navigation/delivery share the Actor control permit. Cancellation invalidates the exact candidate even while sending. Actor stop/restart/new-session and Group pause/stop invalidate incomplete automatic pairings before the lifecycle transition, so a rapid restart cannot accept a late receipt. Failure, cancellation, expiry and Web shutdown MUST NOT automatically resend a prompt or resume a handshake. Status GETs are observational; an unfinished attempt without its owning Web task is reported as interrupted. Earlier bindings and uncertain delivery evidence remain until an explicitly authorized replacement is verified or removed. An unpaired Actor's `setup_url` is only a persisted browser startup destination; it grants no tool or delivery authority.

Unresolved delivery forbids changing conversations or removing the binding, including persisted completion `ambiguous` and `completion_conflict` states after the daemon has stopped working. Re-pairing the same saved stable URL MAY restore access while retaining all pending evidence. The Web UI MUST keep this manual recovery reachable for a stopped unpaired Actor with a saved conversation, even without an earlier pairing attempt. The browser port observes the owned Page URL and serializes pairing/navigation against delivery; URL opening alone never changes authority. Both preview navigation and saved-conversation alignment MUST preserve unsent text and attachment-only drafts.

The ChatGPT remote MCP entrance advertises one fixed tool schema. Connector-level `cccc_pair` and read-only `cccc_connector_status` work before Actor activation; they are not nested tools in CCCC's `cccc_code_exec`, and do not constrain the host's own connector dispatch mechanism. Pairing MUST be declared state-changing: for browser Actors it records a pending link; for Dots, an explicitly user-issued setup code pairs the fixed event Actor immediately. Neither path reads workspace files or executes tasks. Dots pairing grants claim-only access, never business-tool access. Setup instructions MUST respect host approval requirements and report rejected calls; browser receipt verification activates the Actor route before subsequent calls can use its configured permissions. All business calls require a current enabled Web Model Actor binding. Each call uses host `params._meta["openai/session"]`, scoped by optional `openai/subject` and `openai/organization`; values must be nonempty strings, at most 1,024 bytes, without control characters. Persist only salted hashes, never raw host identifiers. Missing metadata or invalid/stale bindings MUST fail closed; tool arguments, HTTP session IDs, titles and default Actor selection MUST NOT substitute for host metadata.

Code-mode nested calls MUST recheck captured Actor generation and binding revision before executing. Request context fixes the caller (`by`) and Group; `cccc_actor.actor_id` remains the explicit management target and MUST NOT be replaced with the caller. Other identity-bearing tools continue to use the bound Actor. Command stdin/output and code cells MUST remain scoped to their original Actor/binding; re-pairing MUST NOT transfer access to retained work. Credential rotation invalidates the old credential without reassigning conversations; revocation and Actor/Group removal invalidate affected routes. These checks cannot undo an already executed command.

Native execution credentials are tool-argument data. A native host SHOULD retain
the successful claim result, including its `actor_token`, turn ID and exact
event IDs, together in temporary state for that execution. Direct tool calls and
host-side JavaScript orchestration MAY pass the current credential as the
tool's `actor_token` argument, including a literal argument value when required
by the host. This permission MUST NOT extend to `cccc_code_exec` `source`/`code`,
business code, files, commands, logs, saved task instructions or user-facing
messages. No host-specific persistence API is required.

Losing a temporary variable reference does not invalidate its credential: the
same execution MAY read its original successful claim tool result to populate
tool arguments. It MUST NOT claim again to retrieve that value or recover a
credential from another execution, chat history, subscription configuration or
saved memory. Discard temporary context after confirmed completion. If the
original result is unavailable, report the block and preserve unfinished work
for explicit recovery; do not infer another identity, replay work or complete
without the exact turn receipt. These data-flow rules do not change any
admission, epoch, generation, binding-revision or task-ownership checks.


### Grok Bot native Webhook execution

`grok_web_model` is a headless Actor using native Bot Webhook Routines and the existing remote MCP connector. There is no browser delivery, shared Grok login, browser credential or mode selection. All Grok browser-session, browser pairing and shared-browser endpoints MUST reject this Runtime/provider. ChatGPT browser behavior remains separate. A configured Bot link MAY open the provider page manually; it grants no task authority.

The canonical HTTPS `grok.com/bot/<UUID>` URL belongs to the Actor, including linked Profile Actors, and MUST be unique within its Grok connector. Saving an unchanged current-generation native URL is idempotent. Replacing the route or changing Routine credentials requires no canonical active turn; the daemon MUST check this and commit the change under the same exclusive dispatch permit that fences task admission. These native configuration writes preserve the Actor's enabled state and MUST NOT stop/restart it or interrupt accepted work. Removing the route still requires a stopped Actor and no canonical active turn. Local setup drafts MAY be edited while work is active, but MUST NOT apply automatically when work completes. Browser-only integration leftovers MUST NOT block native setup. Old unowned claims on another transport settle as ambiguous, never replay or cause repeated empty wakes. Actors without native configuration project `unconfigured`; there is no browser fallback or inferred default Actor. Provider settings MUST NOT rotate another provider's credentials.

Grok's MCP path does not prove a host Bot identity. Native business calls MUST include the current claim's execution `actor_token`, an opaque credential selecting connector, Group, Actor generation, binding revision, epoch and task. Possession grants that Actor's authority; sharing lends that authority. Group/Actor names, transport sessions, progress tokens and connector names MUST NOT substitute for it. `cccc_connector_status` MAY check connector connectivity without selecting an Actor. Grok MUST NOT advertise `cccc_pair`. The Web MCP boundary removes credentials before dispatch; nested code-mode calls inherit and revalidate the captured execution context while preserving explicit management targets. Credentials MUST NOT enter ledger events, public snapshots, ordinary tool output or diagnostics.

Private configuration is keyed by Group/Actor in `web_model_connectors.yaml` (`grok_webhooks`) and contains the native Bot Routine POST URL, Bearer key, epoch, current wake/execution and last completed execution. It is not Group state, a Profile field or an exported binding. Only HTTPS `api2.cursor.sh/automations/webhook/<id>` without credentials, port, query or fragment is accepted. The Web port does not follow redirects or expose provider response bodies. This is the native Bot Routine Bearer/200 surface, not the separate signed Grok Automations API.

A wake POST contains `{event:"cccc.grok.ready",event_id,actor_token}`. The credential is an opaque HMAC over connector, binding identity/revision, epoch, wake and claim domain. It authorizes only `cccc_runtime_wait_next_turn`; it grants no business tools. A successful `grok_work_claim` calls the existing `runtime_wait_next_turn` with `transport="web_model_pull"`, commits its private projection, and returns a distinct execution `actor_token` bound additionally to the admitted turn. Canonical active-turn ownership fences duplicate claims, including a crash with missing private projection. Competing claims return `turn_in_progress` without task body or credentials. A used wake cannot claim later inputs.

Native execution capabilities and captured code-mode contexts MUST be revalidated against current epoch and canonical active turn, including after waits and under daemon operation permits. After completion, only an exact completion retry may use the previous execution capability; all other business calls fail. At the daemon completion boundary, the requested turn MUST equal the credential's captured turn before any receipt lookup or append. The existing receipt/active-turn checks MUST then enforce that same turn's exact ordered event IDs; a completion-only credential cannot acknowledge a newer task even when its IDs are supplied. The existing exact turn/event completion receipt and append order remain authoritative. The next wake is eligible only after completion releases canonical ownership.

The Web network worker owns only I/O. The daemon leases each attempt for 30 seconds and persists attempt outcomes; HTTP 200 records `delivered`, never business `accepted` or completion. Transient network/429/5xx failures retry the same wake at most three times with 2s/4s backoff. Other HTTP results are terminal for automatic delivery. A delivered wake is not automatically resent; after 120 seconds without a claim it projects `unclaimed`. Explicit retry reuses its identity/capability and cannot replay accepted work. Multiple Web workers share the daemon lease. Network sends are bounded to 15 seconds and independent Actors may progress concurrently.

Actor stop/restart/new-session and Group pause/stop retire native epoch authority. Accepted unfinished work remains canonical, is shown as interrupted, and MUST NOT be automatically replayed. A user may explicitly resolve the exact active turn/event IDs while the Actor is enabled or paused, preserving an already committed completion or appending cancelled completion. Resolution retires old execution authority under the Group write permit and preserves the Actor's enabled state. Claimed inputs with uncertain handoff are settled ambiguous. This is retirement of CCCC authority, not cancellation of provider cloud work. Disconnect, URL replacement, runtime/provider replacement, Actor/Group removal, copy/reset and connector revocation retire private configuration with the binding. Revocation MUST NOT hide an accepted unfinished turn: canonical ownership keeps the recovery view available even without the old connector. An unchanged native URL save retains the configuration.

| Private daemon operation | Inputs and behavior |
| --- | --- |
| `grok_webhook_status` | `group_id`, `actor_id`; read-only connected/bound/configured flags, phase, queued count, active IDs and sanitized last completion. No Webhook URL/key/capability and no runtime work; the viewer may receive the canonical Bot URL. |
| `grok_webhook_configure` | user only; `group_id`, `actor_id`, `url`, `key`. No active turn; check and write under one exclusive permit, preserving enabled state. A `transport` field is rejected. |
| `grok_webhook_retry` | user only; Group/Actor; only failed/unclaimed wake, active Actor, no accepted task. Reuses the current wake. |
| `grok_webhook_next_delivery` | user-owned Web worker only; no selectors required; atomically lease one eligible wake, returning private URL/key/body/epoch/attempt for I/O. |
| `grok_webhook_delivery_record` | user-owned Web worker only; connector/Group/Actor, event_id, epoch, attempt, http_status or null. Late/stale outcomes do not overwrite claims or newer epochs. |
| `grok_work_claim` | bound Actor only; captured claim authority from the authenticated Web MCP port. Runtime wait MUST NOT bypass this path for any Grok Actor. |
| `grok_work_resolve` | user only; exact active turn_id and event_ids; retires old execution authority without changing enabled state, replay or provider cancellation. |

`grok_webhook_status` includes nullable `active_turn_elapsed_seconds`: seconds
since the matching private execution was claimed, calculated by the daemon at
the time of the read. It is available only when the private execution belongs
to the current canonical active turn and has a valid claim time that is not in
the future. An unavailable time, including an older execution without a stored
claim time, is null. This value does not establish that provider work is still
running, has succeeded or failed, or may be replayed; reading status performs no
runtime work.

Private Web `GET /api/v1/web-model/grok-webhook` returns the native state directly from the daemon. POST accepts `instructions`, `bind`, `disconnect`, `configure`, `retry`, or `resolve`. `bind` and `disconnect` call the existing provider-isolated binding operations; `configure` accepts only URL/key, with no delivery mode. Instructions are credential-free and describe creating/updating one native Routine, not a timed poll. The desktop Routine URL/key belong only in the private setup UI. The native viewer MUST NOT use browser-session status or open a browser surface. Setup/connection controls require the same private administrator access as Dots. Routine permissions, provider limits and provider-side pauses remain external constraints.

### ChatGPT Dots event execution

`chatgpt_dots` uses the existing authenticated `chatgpt_web` connector with MCP
Events. Its binding has `transport="mcp_events"` and the fixed viewer URL
`https://chatgpt.com/dots/home`. This URL and model-supplied Actor/Group names
grant no authority. A connector MUST have at most one Dots binding; ordinary
ChatGPT conversation bindings MAY coexist. Browser pairing and browser delivery
MUST NOT be used for Dots, including as a fallback after an event delay.

Subscriptions need not contain OpenAI conversation metadata. The CCCC-issued
subscription credential authorizes only native event subscription, not tool
calls or task claims. It stays in native subscription configuration and MUST
NOT be saved in handler instructions, chat memory or business messages. An
event is only a wake notification and MUST NOT contain an execution credential
or task body.

Native setup explicitly pairs the Dot's host conversation with the selected
Actor through the existing `cccc_pair` tool and a user-issued, 10-minute code.
Only the code hash is persisted. Unlike browser pairing, successful Dots code
acceptance commits the session association under the daemon lifecycle permit;
no browser URL or assistant receipt is an identity proof. The selected Actor
must still be Dots, with the same generation and binding revision, and
must have no accepted unfinished turn. Repeating the same successful pairing
is idempotent and MUST NOT interrupt an active turn. Codes cannot be used by
another session, after expiry, or after lifecycle replacement. A host session
already assigned to another Actor MUST NOT be transferred to Dots.
Pausing or resuming access MUST NOT invalidate an unexpired setup code for the
same Actor binding. Pairing MAY finish while paused, but MUST NOT enable the
Actor or restore task execution authority. Claims and execution credentials
remain fenced by the current enabled state and execution epoch.
For an already paired Dot, `cccc_connector_status` MUST expose `paired`,
`enabled`, `subscribed` and its current phase as `state`. Successful setup MUST
check this status before the optional initial claim. A paused Actor remains
paired: report setup complete and wait for explicit access resumption; do not
enable it, replace its binding or describe the pause as lost pairing.
Tool admission MUST distinguish `paired_actor_stopped` (access paused),
`paired_actor_identity_changed` (generation replaced),
`paired_actor_runtime_changed` (runtime or runner changed), and
`paired_actor_unavailable` (Actor removed). These reasons MUST NOT weaken any
existing generation, enabled-state or binding checks.

Subsequent Dots claims call `cccc_runtime_wait_next_turn` with `{}`. The already
authenticated MCP entrance matches host `openai/session`, with optional subject
and organization, against the explicitly approved salted session hash. The
paired session grants continuous claim-only access to that fixed Actor. It
MUST NOT authorize business tools without the current turn's execution
credential. A subscription credential MUST NOT substitute for pairing, and an
invalid supplied execution credential MUST NOT fall back to a session route.
Missing, changed or unpaired host metadata MUST fail closed; the sole Dot
binding, model-supplied names, subscription parameters and event payloads MUST
NOT be used to guess a caller. A previously paired Actor whose host identity
changed requires explicit user disconnect/connect before a new pairing; setup
instruction reads cannot silently replace its approved session.

The saved native handler contains no literal claim or pairing credential.
Setup updates the existing event task for the same Actor instead of creating a
duplicate. Retrieving instructions for an already paired Actor MUST preserve
its session, subscription, wake, epoch and queued work, and MUST NOT claim work.
After explicit setup, the saved handler MAY run once to claim already queued,
unclaimed work. Idle, stopped or busy results MUST NOT initiate polling, a new
wake or recovery of accepted work. Status distinguishes `waiting_pairing` from
`waiting_subscription`; subscription success alone MUST NOT imply readiness,
and no new wake is sent until the Dot is paired.

Private connector settings retain at most ten recent native subscription,
pairing, claim and completion outcomes, plus failures of published tool calls,
in `events_log`. Entries contain the time, method, optional `tool_name`, success
flag and a fixed reason code; they MUST NOT record call arguments, raw errors,
response bodies or credentials. This history belongs to the shared connector,
including ordinary ChatGPT Actors, and MUST NOT replace a Dots Actor's current
daemon-owned phase. Successful observational calls do not displace this history.
A diagnostic write failure MUST NOT change an already accepted tool result.
Pairing and claim records with valid ChatGPT host metadata MAY additionally
contain `host_identity` fingerprints for `session`, `subject`, and
`organization`; absent optional fields are null. Each fingerprint MUST be a
domain-separated hash scoped by the connector ID and private routing salt,
never a raw host identifier or the routing session key. These fingerprints are
diagnostic only and MUST NOT select an Actor, replace a binding or authorize a
claim. The ten-record bound and shared-connector scope remain unchanged.

The claim captures the current binding, Actor generation, execution epoch and
wake identity before waiting for the daemon's operation permit. The daemon MUST
revalidate that exact snapshot under the permit. An idle claim MUST NOT create a
wake or borrow one created after its snapshot. The first successful claim
persists the accepted execution and returns its `actor_token`; duplicate or
competing claims return no task body or execution credential. The execution
credential is bound to the connector, Actor generation, binding revision, epoch
and wake ID, and authorizes only that persisted turn. Tool arguments cannot
select another Group, Actor or turn. Nested capability/code calls and command IO
retain and revalidate the captured task identity.

Local-power consumers MUST revalidate that captured authority after awaited
scope or execution preparation, and before starting local reads, writes,
processes or command input. Queued blocking workers and command IO waits MUST
recheck when they resume; retained cells and commands MUST recheck before
returning further output. These are admission and output fences, not atomic
revocation of an entire I/O operation. Already admitted OS side effects cannot
be undone, and stopping CCCC access does not guarantee cancellation of cloud
work.

Transient callback delivery failures retry the same event identity with bounded
exponential backoff (up to three attempts, waiting 2s then 4s). A confirmed
handoff or exhausted attempt schedules no retry; HTTP 410 and 413 are permanent
failures. Retrying transport MUST NOT replay an accepted business turn.

Webhook acceptance is transport handoff, not task completion. Completion uses
the existing exact turn ID/event-ID receipt and never advances the Mail cursor.
After completion, the execution credential authorizes only an idempotent retry of
that same completion; it cannot claim more work or keep using business tools.
The daemon MUST match the requested turn to the captured credential's turn before
receipt lookup or append, then enforce its exact ordered event IDs through the
existing receipt/active-turn checks. A previous completion credential MUST NOT
complete a newer turn, including when the caller supplies that newer turn's IDs.
Stop, restart, reset and explicit unbinding MUST retire old execution authority
even when the Actor generation and pending turn IDs remain unchanged. Uncertain
wake/execution facts are retained; lifecycle transitions do not prove that
cloud work stopped and MUST NOT silently replay it. These fences cannot undo
actions already performed in the cloud.

Start resumes the same paired session's continuous permission to claim new queued
work; a late cloud invocation may therefore claim a new current turn. It MUST
NOT recover an accepted unfinished turn's body or execution credential through
the paired session. Explicit unbinding, rebinding or Actor generation replacement
revokes the old pairing and subscription credential as well as its execution authority.

The existing secret connector YAML owns the private Dots subscription, callback,
signing secret, wake and execution state. Public binding/status results, Group
state, ledgers and Group copies MUST NOT contain private credentials or callback
payloads. Required private rollback snapshots remain internal to the existing
in-memory saga and MUST NOT be returned through a public port.

The private Web port uses the following daemon operations. Connection and
subscription changes use the global write permit; claims and unfinished-turn
resolution use the bound Group write permit. These operations are not Actor
MCP tools. Only the authenticated work claim is forwarded with Actor authority;
connection, network receipt and resolution operations require `by="user"`.

| Operation | Inputs and result |
| --- | --- |
| `dots_events_status` | `group_id`, `actor_id`; safe subscription, delivery and canonical turn projection. Read-only; never subscribes, sends or claims work. |
| `dots_events_connect` | User-authorized Actor with no unfinished turn and no previous local runtime still running; creates or reuses the one binding and returns its private subscription credential plus an expiring pairing code while unpaired. The Actor may be enabled; retrieving an already paired binding preserves its session, epoch, subscription and wake. |
| `dots_events_disconnect` | Stopped Actor with no unfinished turn; retires that binding and its private subscription authority. |
| `dots_events_subscribe` | Exact binding revision/epoch and subscription credential, verified callback URL/signing secret, subscription ID and optional `ttl_ms`; persists the subscription after the Web port's signed challenge. Null TTL remains valid until revoked; the Web protocol treats an omitted TTL as null (persistent) and returns the granted `refreshBefore`, which is null for a persistent subscription. |
| `dots_events_unsubscribe` | Exact subscription identity and callback; retires that subscription's task authority. An older callback cannot unsubscribe a replacement. |
| `dots_events_next_delivery` | Claims a bounded sending lease for pending inbox work; returns private callback data and one persisted event identity. It never accepts a business turn. |
| `dots_events_delivery_record` | Exact connector, epoch, event and attempt; records HTTP handoff or a safe error. Bounded retries reuse the same event; HTTP 410/413 are not retried. |
| `dots_work_claim` | Captured binding, epoch and current wake identity; accepts at most one existing canonical turn and returns its private execution `actor_token` only after persistence. Idle, duplicate or competing claims expose no business body or execution credential and do not recover another execution. While a turn is unfinished (a canonical active turn, an active Dots execution, or the captured wake's own execution), a repeated claim returns `turn_in_progress` with `reason_code: "dots_turn_unfinished"` and recovery `instructions`; this check runs first. A repeated claim for a wake whose turn already completed returns `idle` with `reason_code: "dots_wake_already_completed"`. |
| `dots_work_control` | User `action="resolve"` with exact canonical `turn_id` and `event_ids`; reconciles an existing terminal receipt, or cancels unfinished work without replay. Retires old execution authority while preserving the Actor's enabled state; does not terminate ChatGPT cloud work. |

`dots_events_status` exposes the same nullable `active_turn_elapsed_seconds`
semantics as `grok_webhook_status`, using the matching Dots execution's stored
claim time.

After a notification fails before any turn is accepted, explicit Actor stop/start
invalidates the old event and permits a fresh notification of still-pending
inputs. After admission, stop/start preserves the unfinished turn and requires
explicit resolution; it does not automatically replay its body. An expired or
HTTP-410 subscription needs explicit reconnection. Initial connection and
retrieving the same setup instructions do not require pausing the Actor. They
do not restart it or replace pending event authority. Disconnecting still
requires a stopped Actor and no unfinished turn. Expiry blocks new claims but
does not revoke an already admitted execution; that turn may finish with its
existing execution credential. Replacing or unsubscribing the native
subscription retires its epoch and requires explicit resolution of any
unfinished turn; refreshing the same subscription does not.


### LAN session-node extension (protocol 1)

Existing source IDs remain opaque. `local_session_list` reads only this machine's registrations and control state. The host exposes enrolled device sources through a separate administrator directory. An unreadable device directory MUST NOT affect local discovery or local-only admission. A verified iroh peer key identifies a device. Group authority still requires a valid Actor membership. Remote process and cwd metadata MUST NOT be interpreted as local runtime state or an attached filesystem scope. Administrators select device source IDs through `local_session_join` or `local_session_conversation`, which require an available source and its current grant for new admission. Native and cloud callers MUST NOT gain device admission authority.

For an externally owned Actor, `actor_list` adds `external_session_kind: "local" | "device"` to the read projection. It derives the kind from the stored source reference without reading device state, mutating Actor configuration, or granting access. Managed Actors omit the field.

Native callers MUST NOT select remote sources for a new Group or a source-directed send. A call without `hub_id` may bypass the connector descriptor when it can only run on this host. This covers calls without a Group, and Pi and OpenCode calls, which reach a hub only with `hub_id`. `cccc_session list` still returns the local membership result when the device connector descriptor is unreadable. When an unreadable descriptor prevents selecting the intended host, the MCP port MUST return `session_node_connector_state_unreadable` with a diagnostic for the saved connector file.

The daemon owns the host gateway and its restore intent. The trusted local CLI and authenticated administrator Web routes set `by: "user"` for the following operations. Daemon management MUST reject native, cloud, and device-bound callers. The device channel retains its scoped collaboration and delivery operations.

#### `session_node_status`

Takes `{by}` and returns `{transport: "iroh", endpoint, relay, devices, supported_runtimes}`. A stopped or absent gateway has a null endpoint. This read MUST NOT start a gateway, relay, or provider.

The relay projection is `{enabled, effective, public_url}`. The saved switch remains enabled when Remote Access is temporarily unavailable. `public_url` is the currently configured eligible origin or null. `effective` requires the switch, a live gateway, a ready loopback relay, and an eligible origin. Only an effective relay can appear in a new ticket or receive public forwarding. This field describes local readiness. Reachability from the device depends on its network.

Each daemon path that writes Remote Access settings MUST notify an existing gateway after persisting the change so it can reconcile the relay with the new configuration. The gateway clears its loopback address registration before stopping the relay. Status reads MUST NOT trigger reconciliation.

#### `session_node_invite`

Takes `{by, port?: integer}` with `port` in 0–65535 and returns `{ticket, expires_at}`. The daemon starts the gateway if needed and records a ten-minute single-device enrollment before returning the private ticket. If the port is omitted or zero the daemon uses the live port, the saved port, or an available initial port in that order. A different explicit port conflicts with a live gateway. The ticket uses v1 for direct pairing and v2 when a relay is effective.

#### `session_node_stop`

Takes `{by}` and returns `{stopped: true}`. Stop the gateway and its receive paths, invalidate unconsumed tickets, and persist the stop across daemon restarts. Preserve enrolled grants, source IDs, saved endpoint, and Group memberships. Repeating stop succeeds. Only an explicit invitation reopens a stopped gateway. Ordinary daemon shutdown preserves restore intent.

#### `session_node_revoke`

Takes `{by, node_id: string}` and returns `{revoked: true}`. Fence the grant durably and close the device connections. A valid but absent or previously revoked ID succeeds. Pairing again requires a fresh ticket and grant. The native application and Group history are preserved.

#### `session_node_relay_set`

Takes `{by, enabled: boolean}` and returns `{relay}`. Save a separate switch, off by default. Enabling requires an eligible Remote Access origin and cannot start Remote Access or a stopped gateway. Disabling stops relay advertisement and forwarding, closes relay paths, and invalidates outstanding relay bootstrap permissions. Direct paths and the application enrollment authority of unexpired tickets are preserved.

#### `session_node_source_list`

Takes `{by, include_offline?: boolean}` with `include_offline` defaulting to false and returns `{sources: DeviceSessionSource[]}`. Each row contains `source_id`, `source_revision`, `source_kind: "device"`, `runtime`, `node_id`, `node_name`, `title`, display-only `cwd`, and `connected`. The revision is an opaque device lifecycle value for confirming this alias in `actor_runtime_switch`. The default lists sources with a live device grant and receive path, including sources without existing Group membership. The optional flag includes known offline sources for current enabled grants. Responses omit native session identifiers, grant credentials, and connector metadata.

The device MUST publish the source identity, displayed metadata, and revision from the same lifecycle record. A receive-readiness result for a different conversation MUST NOT mark the current one connected.

#### Device management errors and port mapping

Device directory and management errors use the normal IPC error envelope. `permission_denied` rejects callers outside the administrator boundary. `invalid_args` rejects missing or invalid input. `session_node_conflict` covers an incompatible UDP port or exhausted invitation capacity. `session_node_relay_unavailable` reports unavailable relay configuration or startup. `session_node_state_unreadable` identifies the affected device state file without returning its contents. `session_node_unavailable` covers other gateway or persistence failures. `shutdown_in_progress` rejects new writes during shutdown. A port MAY present `unknown_op` on an older daemon as `session_node_upgrade_required`.

- `session_node_capabilities` (read): `{}` returns `{ protocol: 1, relay_ticket_version: 2, runtimes: ["codex","claude","pi","opencode"] }`. The runtime list matches `session_node_status.supported_runtimes`. The authenticated hello response adds the hub's `supported_runtimes`. A connector exports and accepts deliveries only for runtimes in both its own daemon's list and the hub's; an absent list means `codex` and `claude`. An absent capability MUST fail explicitly before enrollment. Connectors MUST NOT take over a running daemon.
- `session_node_incoming` (resource-owned, local bridge only): `{ secret, delivery: { handoff_id, source_id, source_revision, membership, event_ids, text } }`. The private local descriptor binds the live connector's host identity, loopback broker, secret and hub/membership snapshot. The handler revalidates that descriptor, the local native lifecycle revision and the exact enabled membership before durable admission. Returns `outcome: { status: "accepted"|"unavailable" }` or `{ status: "rejected"|"ambiguous", reason }`. Text is bounded to 512 KiB and frames to 1 MiB. Only the active table of pending/ambiguous attempts is bounded to 8,192 records; a table full of unresolved attempts MUST fail before native submission. Determinate results (`accepted`, `rejected`, `unavailable`) MUST be durably archived as exact identity/payload-fingerprint receipts before their active slots are released. Completed receipts are retained indefinitely without TTL/LRU deletion: old identical requests return their recorded outcome, and identifier/payload collisions are rejected. Receipt storage grows with delivery history; total disk usage is not bounded. Unfinished attempts MUST remain ambiguous across restart and MUST NOT be reclaimed under capacity pressure. The active journal uses a version-2 storage envelope, independently of protocol/ticket versions, so old readers fail closed instead of bypassing archived deduplication; direct downgrade or mixed old/new daemons on the same Home is unsupported.
- Hub receiver leases MAY represent remote Codex sources; the node uses its own official Codex queue/steer. This MUST NOT change local Codex's existing queue path. `local_session_receiver_next` adds `actor_generation` for trusted bridge fencing and optional `remote_membership` for a node's locally verified original receiver; ordinary local consumers MAY ignore the extra fields. Every handoff constructor MUST provide the actor generation; ordinary hub/local submissions set `remote_membership` to absent, while a node delivery to its original receiver carries the exact locally verified membership. These are additive receiver fields, not authority supplied by an untrusted caller.
- `local_session_receiver_ack` additionally accepts `state: "unavailable"` **only for remote source aliases**, and only as positive evidence that the remote native adapter did not submit the payload. For the same source, on the same receive connection and for the exact offered handoff, it also settles an offer made under an earlier source revision; the queued event can then be offered again under the current revision with a new `handoff_id` if it is still eligible. Before updating membership or entering native submission, a connector that finds the registered source has changed revision or its owner has exited MUST return unavailable. Timeout/disconnect after offer remains ambiguous, never unavailable.
- A device delivery updates only the supplied member in the authenticated connector's local snapshot. An authoritative Sync applies the full snapshot, including removals. A stream accepted before that Sync may proceed only if its exact member still appears in the new snapshot. At the device's concurrency limit an excess delivery can receive `unavailable` before native submission. Already admitted streams keep their own results.
- A remote Actor's administrator recovery projection adds `remote: true`, keeps the same Group/Actor/source identity, and returns an empty command. Its `cwd` is display metadata. The `device_access_ended` state requires readable persisted authority proving the alias's grant was disabled, replaced, or removed. An unavailable source, temporary disconnect or unreadable grant state does not establish that access ended. Recovery MUST NOT synthesize a local resume command from a remote native ID.

Administrator-only Web routes `GET /api/v1/session_nodes`, `POST /api/v1/session_nodes/invitations`, `POST /api/v1/session_nodes/{node_id}/revoke`, `POST /api/v1/session_nodes/stop`, `PUT /api/v1/session_nodes/relay`, and `GET /api/v1/session_nodes/sources` proxy these operations. They use `Cache-Control: no-store`. A Web restart MUST leave direct device connections active while the same daemon is running. Relayed devices reconnect after the Web relay route is available again. The foreground device connector uses iroh ALPN `cccc/session-node/1` with bounded hello/sync/tool/deliver frames. Authenticated resume uses the saved key. Revocation and re-enrollment create separate grant and source identities. The private broker secret MUST NOT appear in Web management responses, native tool results, network frames, or logs.

IP-only pairing tickets retain version 1. Public-relay tickets use version 2 with origin routing fields `relay_url` and a distinct private `relay_token`. The application protocol remains version 1. Descriptors without relay fields and the version-1 wire format remain readable. Removing the retired development approval format invalidates pending tickets from that storage format and preserves enrolled grants. Older implementations MUST reject version-2 tickets explicitly. Relay-aware connectors MUST check the daemon’s `relay_ticket_version` before persisting a relay route. Endpoint status contains the relay origin only. `/relay` is a WebSocket route for device keys and scoped bootstrap authorization, independent of Web principals. `/ping` and `/generate_204` expose no private data and support native relay selection. All three routes require an effective relay and MUST reject read-only Web modes. Relay bootstrap authorization MUST NOT grant application enrollment or prevent valid direct enrollment. Failed or unknown writes are not replayed on reconnection.

Only explicitly allowed collaboration MCP tools cross the channel, with source, revision, Group and actor-generation checks on every call. Peer roles remain subject to existing MCP/Daemon authorization. The transport MUST NOT expose arbitrary daemon ops, local filesystem/exec/capability/code-mode tools, or native provider credentials. Attachment delivery fails before native handoff in this MVP.
