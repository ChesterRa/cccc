# CCCC Context Ops Contract v3

Status: Active (Context v3 in the native CCCC workspace)

This document defines the operation list and payload shapes for daemon IPC:
- `context_sync` (see `docs/standards/CCCC_DAEMON_IPC_V1.md`)

The goal is to make `context_sync` usable from SDKs and MCP/Web ports without reading daemon source code.

## 0. Conformance Language

The key words **MUST**, **MUST NOT**, **SHOULD**, **SHOULD NOT**, and **MAY** are to be interpreted as described in RFC 2119.

## 1. Overview

`context_sync` applies a batch of small operations to a group's context v3 storage:
- `coordination` = shared control plane (`brief`)
- `tasks` = shared dispatch truth
- `agent_states` = per-actor short-term working memory
- `meta` = restricted projection-support metadata

Read-only projections such as `board` and `attention` are daemon-computed and are not directly writable via context ops.

All operations are applied in order. Each operation is authorized against the
in-memory result of the preceding operations under the Context storage lock.
If any operation is invalid or unauthorized, the daemon rejects the entire
batch before writing payload files. Task IDs used for authorization MUST match
the IDs used by the corresponding operation, including accepted whitespace.

Canonical Context files that are unreadable, malformed, or contain inconsistent
identity metadata MUST cause an explicit error; they MUST NOT be interpreted as
empty state and overwritten by a later update. Missing files still support new
Groups and the documented legacy migration path.

Context uses atomic replacement of individual files, not a multi-file database
transaction. A storage failure can leave part of a validated batch written. The
revision is reserved before payload writes so such a failure invalidates prior
`if_version` tokens. After an I/O error, callers MUST reload the current state
before deciding what to retry; a newer revision alone is not a success receipt.
Dry runs and rejected batches do not reserve a revision.

New task records are written in their ordered creation sequence before updates
to previously stored tasks. Creation references resolve to earlier tasks, so a
new reference target is durable before the create that names it. This ordering
also applies across task-number digit widths; lexical filename order MUST NOT
let a dependent create survive alone and replay stale references on retry.

Task numbers are durable identities within a Group. Deleting a task, including
its unexecuted descendants, MUST NOT make a reserved number available for a later
task. The existing Context version record retains the allocation high-water mark
and reserves newly allocated numbers before payload writes. This forward
guarantee starts with the persisted allocation record; task numbers already
deleted before that record existed cannot be reconstructed from current task
files. A partial storage
failure may leave gaps; it MUST NOT allow a deleted or reserved ID to identify
different work. Dry runs and rejected batches do not consume numbers.

Legacy migration MUST preserve existing references whose targets were present
in canonical storage before migration, even when a legacy task with the same ID
is imported under a new number. Matching the referencing task's identity does
not prove its references are legacy. Newly imported tasks use the legacy ID
mapping. Recovery of missing references requires a proven task identity and
reference mapping; ambiguous recovery MUST fail before changing existing files
or recording migration success.

`context_sync` only mutates the Context v3 stores named by its operations. It
MUST NOT implicitly write the separate legacy Group memory files.

## 2. Operation Item Shape

Each item in `args.ops` MUST be a JSON object with:

```ts
type ContextOpV3 = { op: string } & Record<string, unknown>
```

Rules:
- `op` MUST be one of the strings listed in §3.
- Unknown `op` values MUST be rejected.
- Unknown fields MAY be ignored unless an op explicitly forbids them.

## 3. Operation List

### 3.1 Coordination

#### `coordination.brief.update`

```ts
{
  op: "coordination.brief.update"
  objective?: string
  current_focus?: string
  constraints?: string[]
  constraints_rev?: number
  project_brief?: string
  project_brief_stale?: boolean
}
```

Permission: `foreman` or `user`.

Notes:
- Only provided fields change. Supplying `constraints`, including `[]`, replaces
  the entire list. Supply the `constraints_rev` of the edited list to reject
  intervening changes. An older writer can still replace the list without
  this guard and overwrite intervening changes. Editing other fields alone
  needs no list revision.
- An unchanged list preserves every entry and its provenance. Reordering or
  retaining an unchanged entry preserves its ID, dates and source. Match entire
  strings exactly, matching equal occurrences in their previous order. A new
  string gets a fresh ID and a recording time. Never attach an old source to a
  different string by matching its position. Use the single-entry operation to
  replace a specific occurrence or give it a source.
- The existing notification compares the ordered text before and after the
  whole batch. Metadata changes alone do not trigger a notification.
- A committed change to `constraints` is announced to running local native sessions and
  daemon-launched PTY, managed and ACP members on their next delivery
  that has room for it, as a pointer to the current rules (see "Team-rules notice" in
  `CCCC_DAEMON_IPC_V1.md`). Writing the same list again announces nothing. An absent list and an
  empty list are equivalent for the notice. Clearing a nonempty list still announces a change.
- Daemon sets `updated_by` and `updated_at` automatically.
- `project_brief_stale` is a manual marker that only the foreman or user sets.
  It refers to `project_brief` and defaults to false; false does not show that
  the brief is current.
- MCP `cccc_bootstrap` recovery returns the brief's own `updated_at` as
  `coordination_brief.updated_at` when it exists, and omits it otherwise. It is
  the time of the last brief update, whichever fields that update provided,
  including `constraints` alone; it is not a check that the content is current.
  Other Context writes do not change it.

Coordination notes (`coordination.note.add`, stored as `recent_decisions` and
`recent_handoffs`) were removed; the op is rejected as unknown. Notes an older
context file already holds stay in that file unchanged and are never returned.

#### `coordination.constraint.keep` and `coordination.constraint.drop`

```ts
type KeepConstraint = {
  op: "coordination.constraint.keep"
  text: string
  event_id?: string
} & (
  | { constraints_rev: number, replaces?: never }
  | { replaces: string, constraints_rev?: never }
)

type DropConstraint = {
  op: "coordination.constraint.drop"
  constraint_id: string
  event_id?: string
}
```

These operations require an explicit `by` identifying the user or the Group's
current foreman. Peers, system writers and Chet cannot perform either action.
Whole-list callers keep their existing access under the local IPC trust
boundary. When a whole-list edit carries a verified Chet origin, the
service is the writer of new entries. It cannot attach a source message
or mark a removal as a personal withdrawal.

- To add, append one nonblank requirement using the current list revision.
  To replace, supply the current ID in `replaces` and keep that position. The
  replacement gets a fresh ID and refers to its immediate predecessor. A drop
  removes only the indicated current ID. It never reinstates a predecessor.
- A foreman MUST supply the full `event_id` of the user's instruction for
  each keep or drop. The daemon checks the target Group, direct user
  authorship, addressing to this foreman and visibility in this Actor generation.
  A member present at reset or import may use messages after that boundary.
  Subsequent removal and re-creation start a new Actor generation.
  Where an older Group has no recorded join, the same history available
  through an exact message read applies, subject to the import boundary.
  A local member's stdio MCP binds single-entry edits to its launch Group,
  Actor and, when available, generation, including raw Context batches.
  Exclude forwarded and cross-Group copies, imported history and assistant
  answers. A message may settle more than one requirement. Its existence
  alone does not establish consent to share its contents.
- A direct user edit or removal needs no message. A user restoring an entry
  may reference their own still-available direct message in this Group. Restore
  by adding with the revision returned by the removal, even when the prior
  entry had no source. Assign a fresh ID. A stale undo MUST NOT overwrite
  intervening changes.
- A single-entry replacement or removal, or a user edit removing a
  sourced entry from the whole list, retires its source for future
  foreman `keep` operations in this Group. The same message cannot authorize another addition or
  replacement by a foreman, even after a fresh read or daemon restart.
  Other active entries from that message remain intact. The user can still
  undo the removal. This check matches a source ID. It cannot recognize
  equivalent wording in a different message or an unsourced whole-list edit.
- Persist only the retired source ID for this check, in the same private
  state and the same write as the removal. A dry run or rejected edit MUST
  NOT retire a source. Never include retired IDs in public projections,
  ledger changes, error details or Group copies.
- Share only the lasting requirement the user authorized this Group to know.
  A clear preference can be phrased as a question. Open proposals, temporary
  holds and one-time permissions stay with their work. A summary grants no
  wider authority. The daemon checks provenance and permissions. The caller
  remains responsible for scope and meaning.
- IDs are opaque and never reused within the Group. `constraints_rev` is a
  nonnegative integer, initially zero. Each operation changing the list or
  replacing an entry advances it under the Context lock, even when the last
  entry is removed. Other Context edits leave it unchanged. Validate against
  the in-memory result of earlier operations in the same batch.
- Keep the entries, revision, per-entry metadata and private source mapping
  together in the same atomic Context file write. A read MUST NOT write IDs
  or dates to disk. Existing strings remain addressable and keep unknown
  provenance until explicitly changed. Only the daemon derives authors,
  dates and predecessor metadata.
- Reject malformed or missing guards with `invalid_args`, a stale revision
  or noncurrent target with `version_conflict`, and an unauthorized writer
  with `permission_denied`. Return `event_not_found` for an ineligible
  or unavailable source, including a retired source on a foreman keep.
  Reject the entire batch before writing any payload.

### 3.2 Tasks

Task statuses:

```ts
type TaskStatus = "planned" | "active" | "done" | "archived"
```

Checklist statuses:

```ts
type ChecklistStatus = "pending" | "in_progress" | "done"
```

Waiting values:

```ts
type TaskWaitingOn = "none" | "user" | "actor" | "external"
```

Task type values:

```ts
type TaskType =
  | "free"
  | "standard"
  | "optimization"
```

Task source references are optional metadata:

```ts
type BacklogSource = { scope_key: string; path: string; entry_id: string }
```

`path` MUST be a normalized workspace-relative path without traversal. `entry_id`
MUST contain exactly 12 lowercase hexadecimal characters. `scope_key` MUST be
nonempty. Other source fields are rejected. A source reference does not grant
file access, read the file, or write backlog content. The referenced file or
entry may later disappear; clients MUST show a missing source rather than
silently matching another entry by title.

`ever_executed` is daemon-owned, monotonic execution history. Entering `active`
or `done` through create, move, or restore records it; clients cannot set or
clear it. Returning to `planned` does not make executed work deletable. Older
records which had already returned to planned before this marker existed have
no reconstructible execution history; no history is invented for them.

Reads of tasks with a nonempty `blocked_by` include read-only `open_blocked_by`:
the stored `blocked_by` subset whose referenced tasks are not completed.
A dependency is completed only in `done`, or `archived` with `archived_from=done`.
Archiving unfinished work, or an archive without a known prior status, does not
release its dependents. Missing references remain unresolved. This is computed
from the full task snapshot before filtering or
paging; completing a dependency does not rewrite the dependent task or its
revision, and reopening it makes it block again. Explicit `waiting_on=actor` or
`external` remains blocked independently. Clients MUST edit `blocked_by`, not
this projection; `task.create` and `task.update` ignore `open_blocked_by` input.

Every task read exposes a daemon-owned unsigned `rev`. Existing task files with
no stored revision read as `rev: 0` without being rewritten; new tasks start at
`rev: 1`. A semantic task change advances its revision once per operation,
including tasks changed indirectly. `rev` and the derived `updated_at` timestamp
are excluded when detecting an identical patch, which retains both values.
Revision overflow is rejected before persistence. Clients MUST NOT set `rev`.

Every operation targeting an existing task MAY include `if_task_rev: number`.
The guard is checked under the Context lock against that operation's preceding
in-memory result. A mismatch rejects the entire batch with `task_conflict` and
`details {task_id, expected, actual}`. Unrelated task or agent-state writes do not
invalidate this guard. A supplied whole-context `if_version` still applies
independently and is checked first. Invalid guards (including null, negative,
fractional and string values) are rejected. Dry runs validate/project revisions
without writing. After any I/O failure reload the task before retrying; task
files atomically contain their content and revision, but the Context file batch
is not a multi-file transaction. A delete guard covers its named root, not
independent revisions of every descendant.

`task.create` has no existing task revision and rejects `if_task_rev`; retry
identity is separate from revision fencing. Task ID non-reuse prevents a deleted
task's token from referring to later work. Direct file editors must coordinate
with the Context writer and maintain revisions; this API cannot fence edits
that bypass its storage lock and metadata.

#### Steps for the user

An open task (`planned` or `active`) with `waiting_on: "user"` can carry
`user_instructions`, an ordered list of message event IDs. Send the steps to
the user first. The task references the messages, including their attachments.
It makes no copy of their contents. A reply to a message never clears a step.

- On create or update, a nonempty list requires an open task waiting on the user
  after that operation. Each ID MUST identify an ordinary `chat.message` in
  this Group explicitly addressed to the user, with `message_mode: "send"`.
  Questions, requests for a reply, relay copies, and messages between members
  are ineligible. Members can name only events readable by their current
  generation. Short IDs follow the event prefix rule. Store full IDs in order
  of first occurrence. Reject an invalid reference without applying the batch.
- An omitted field leaves existing instructions alone. A supplied list replaces
  them all. An empty list removes the field. Ending the wait or moving to
  `done` or `archived` clears the field. Reopening cannot bring it back.
  Changing the assignee, handoff or dependencies alone leaves the references
  intact. Importing a Group copy drops these links from the imported tasks.
- The Web inbox includes such a task when it has instructions and no open
  dependencies. The board's `waiting_user` filter still includes all open tasks
  waiting on the user. Marking a step done uses `user_task_step_done` in the
  IPC standard. Ordinary task edits never generate that notification.

#### `task.create`

```ts
{
  op: "task.create"
  title: string
  outcome?: string
  status?: TaskStatus
  parent_id?: string | null
  assignee?: string | null
  priority?: string
  blocked_by?: string[]
  waiting_on?: TaskWaitingOn
  user_instructions?: string[]
  handoff_to?: string | null
  task_type?: TaskType
  notes?: string
  checklist?: Array<{ id?: string; text: string; status?: ChecklistStatus }>
  source?: BacklogSource | null
  client_request_id?: string
  parent_ref?: string
  blocked_by_refs?: string[]
}
```

Permission: any actor.

Rules:
- `title` is required.
- `source` is optional. A null source has no association; non-null references are
  validated as described above. This operation never changes the source file.
- The daemon assigns the next unused `T<number>` ID. Clients MUST use the assigned
  ID from authoritative task reads, or from the operation's change entry
  (`task_id`, see §6), rather than infer it from the current task count.
- If `parent_id` is provided, the parent task MUST exist.
- `client_request_id` is the caller's own id for the task and is stored on it,
  with `client_request_title_sha256`, the SHA-256 of the trimmed title the task
  was created with; the daemon writes that field and drops one supplied in the
  operation. If the same caller (`by`) already created a task with that
  `client_request_id`, the operation creates nothing and its change entry names
  the existing task with `replayed: true`. A `title`, when given, must be a
  nonempty string and the one the task was created with, both trimmed, or, for
  a task created before that digest was stored, its current title. A different
  title rejects the batch as `invalid_args`, because the id was reused for
  another task. The operation's other fields are not compared or applied. A
  deleted task no longer reserves its `client_request_id`.
- `parent_ref` names the parent by the `client_request_id` of a task the same
  caller created, earlier in the same batch or before it. It MUST NOT be
  combined with `parent_id`. Each `blocked_by_refs` entry is resolved the same
  way and appended to `blocked_by`. A ref that names no such task MUST reject
  the batch. One `context_sync` can then create a whole tree, validated as a
  whole; a retry of that batch, after a lost reply or a storage failure,
  returns the tasks already written and creates only the missing ones.
- Peer actors MUST NOT create a task assigned to another peer.
- A non-empty `assignee` or `handoff_to` MUST exactly match the actor_id of a current
  group member or the literal `user`; anything else rejects the batch as invalid_args
  naming the valid ids. Empty or null leaves the task unheld. Disabled members remain
  members. This validation applies only to values the operation writes: a replayed
  `client_request_id` creates nothing and is not validated again.
- If `task_type` is provided, it MUST be one of the allowed task-type ids above.
- If `task_type` is omitted, the daemon MUST persist `standard` for a root task and `free` for a subtask.
- `task_type` stores the durable work kind. It MUST NOT be treated as lifecycle state or parent/child structure.
- `task_type` does not auto-seed `notes` or `checklist`; those remain ordinary editable task content.

#### `task.update`

```ts
{
  op: "task.update"
  task_id: string
  if_task_rev?: number // unsigned revision from the task read
  title?: string
  outcome?: string
  parent_id?: string | null
  assignee?: string | null
  priority?: string
  blocked_by?: string[]
  waiting_on?: TaskWaitingOn
  user_instructions?: string[]
  handoff_to?: string | null
  task_type?: TaskType
  notes?: string
  checklist?: Array<{ id?: string; text: string; status?: ChecklistStatus }>
  source?: BacklogSource | null
}
```

Permission: assignee / handoff target / foreman / user. A peer MAY also claim a
planned or active task that has neither an assignee nor a handoff target by
setting `assignee` to itself in this update.

A changed non-empty `assignee` or `handoff_to` follows the same membership rule
as task.create. A field that carries the task's stored value unchanged writes
nothing new and is not validated, so tasks holding legacy values stay editable;
clearing the field or setting a valid value passes this membership validation; permission and revision rules still apply.

Omitted `source` preserves the existing association; null removes it. Setting a
source follows the same task authorization and revision guard as other fields.

Rules:
- Partial patch: omitted editable fields stay unchanged, and each provided field replaces its stored value whole. `notes` is not appended to, and `checklist` is not merged item by item.
- If `parent_id` changes, the daemon MUST reject cycles.
- `task.update` does not change lifecycle status.
- If `task_type` is provided, it MUST be one of the allowed task-type ids above.

#### `task.move`

```ts
{
  op: "task.move"
  task_id: string
  if_task_rev?: number // unsigned revision from the task read
  status: TaskStatus
}
```

Permission: assignee / handoff target / foreman / user.

Notes:
- This is the canonical lifecycle transition op.
- `task.move` only accepts `task_id`, `status` and optional `if_task_rev`. Fields such as `outcome`, `notes`, `checklist`, or `task_type` MUST go through `task.update`.
- Moving to `archived` records `archived_from`.
- This operation changes only task lifecycle state. It does not implicitly
  rewrite an assignee's `agent_state` or append daily/stable memory.

#### `task.restore`

```ts
{ op: "task.restore"; task_id: string; if_task_rev?: number }
```

Permission: assignee / handoff target / foreman / user.

Rules:
- The task MUST currently be archived.

#### `task.delete`

```ts
{ op: "task.delete"; task_id: string; if_task_rev?: number }
```

Permission: assignee / handoff target / foreman / user. A peer MUST be the
assignee or handoff target of every task in the affected subtree; otherwise the
entire batch is rejected before reserving a revision or writing any state.

Rules:
- This operation is for removing work that never entered execution, not for erasing task history.
- The target task and every descendant MUST be `planned`, or `archived` directly from `planned`.
- If the target or any descendant has execution history, the entire operation MUST be rejected.
- A successful delete removes the complete target subtree atomically.
- Task deletion does not implicitly rewrite actor-owned `agent_state`; an actor
  or the local `user` recovery authority may reconcile stale working-state hints
  explicitly.

### 3.3 Agent State

Agent states are keyed by `actor_id`.

Agent state is actor-owned short-term working context. Task and coordination
operations MUST NOT implicitly update or clear it. Normal writes are explicit
self-writes through the operations below; the local `user` principal remains
the recovery authority described in §4.

#### `agent_state.update`

```ts
{
  op: "agent_state.update"
  actor_id: string
  active_task_id?: string | null
  focus?: string
  blockers?: string[]
  next_action?: string
  what_changed?: string
  open_loops?: string[]
  commitments?: string[]
  environment_summary?: string
  user_model?: string
  persona_notes?: string
}
```

Permission: self / user.

Notes:
- Partial patch.
- Daemon stores data into `hot` (`active_task_id`, `focus`, `blockers`, `next_action`) and `warm` (the rest).
- Each update sets the record's `updated_at`. In the same write the daemon
  records the time for each section supplied, including empty values and
  explicit writes of the same value. Execution covers the four hot fields
  and `what_changed`. Mind context covers `environment_summary`, `user_model`
  and `persona_notes`, including their accepted aliases. An update to
  `open_loops` or `commitments` alone advances neither section's time.
  These times describe the latest write to any field in a section. They do
  not attest to the accuracy of every field. Clients cannot set them.
- `open_loops` is the current memo for unfinished work, unresolved facts, risks, assumptions, and follow-ups.
- `commitments` records promises made to users or other actors.
- `agent_state` is actor-owned working state. Foreman should guide peers via tasks, coordination, or help/role-notes, not by directly rewriting a peer's `agent_state`.
- `resume_hint` is not part of this contract; clients must use `open_loops` for current memo entries.
- State writes require `actor_id`. After authorization, updates and clears
  trim surrounding whitespace as the storage reader does. Actor self-write
  authorization still requires the exact caller ID.
- Legacy aliases `environment`, `user_profile`, and `notes` are tolerated by the daemon but SHOULD NOT be used by new clients.

#### `agent_state.clear`

```ts
{ op: "agent_state.clear"; actor_id: string }
```

Permission: self / user.

Notes:
- Clears both `hot` and `warm` and their recovery times, then refreshes `updated_at`.
- The stored entry can remain after its Actor is removed. Context read projections
  MUST omit states whose Actor ID is no longer in the Group's Actor list, including
  entries left by earlier removals. Disabled or stopped Actors still in that list
  remain eligible; clearing state does not itself change membership.

### 3.4 Restricted Meta

#### `meta.merge`

```ts
{
  op: "meta.merge"
  data: {
    project_status?: string | null
  }
}
```

Permission: `foreman` or `user`.

Rules:
- Only `project_status` is allowed.
- Resulting `meta` payload MUST stay within daemon size limits.

## 4. Optimistic Concurrency (CAS)

`context_sync` accepts an optional `if_version` field:

```ts
{ group_id: string; ops: [...]; if_version?: string }
```

Rules:
- If `if_version` is provided and does not match the current context version hash, the entire batch MUST be rejected with error code `version_conflict`.
- Omitting `if_version` skips the whole-Context check only. Constraint guards
  in §3.1 and task guards in §3.2 still apply.

## 5. Dry Run

If `context_sync.args.dry_run == true`, the daemon MUST NOT persist changes and SHOULD still return a computed `changes` list.

## 6. Result Notes

`task_warnings?: Array<{task_id: string, code: "user_instructions_missing", message: string}>`
reports an open task newly waiting on the user without instructions, or one
whose last instruction was removed while still waiting. A write can succeed
with this warning. Check the final state once per affected task, excluding
dry runs, ordinary edits to an existing wait and replayed creates. The
warning belongs to the result only. Do not store it in `context.sync`.

`context_sync` returns `changes: Array<{ index, op, detail }>` where `detail` is intended for logs/UI. SDKs SHOULD NOT parse `detail` as a stable machine contract.

A successful non-dry-run batch writing constraints returns the final
`constraints_rev` at the top level, including after removal of the last entry.
The `context.sync` event is a refresh signal. Its changes and details
MUST NOT expose source IDs or private message text. Constraint errors also
omit private content and source IDs. A dry run returns no
committed revision and sends no change notice. After an I/O error or an
uncertain response, reload before deciding what happened. Never refresh the
guard on an earlier request and replay it without a new decision.

A `task.create` entry also carries `task_id`: the task the operation created or,
for a replayed `client_request_id`, the existing task, with `replayed: true`.

A successful non-dry-run response includes `task_revisions` when at least one
task directly targeted by the batch still exists. It maps each such task ID to
its revision in this batch's final committed snapshot. This includes created or
replayed tasks and unchanged targets. Tasks deleted by the batch are omitted.
The field is absent for dry runs and batches with no surviving task targets.
Clients can use these values in a subsequent `if_task_rev` guard. A replayed
create returns the revision of the existing task. Read its current field values
before merging or appending to them using that revision. The `context.sync`
event keeps its existing payload.

The MCP task tool can request a bounded `still_open` reminder on completion
(see `context_sync` in the daemon IPC standard). It is returned only to the
writer. It does not change the stored context, ownership, or task revisions.

Task writes do not return `review_reminder`. If an older Group has a
`meta.finished_since_review_reminder` value, task writes leave it unchanged.

## 7. Permission Model

| Role | Allowed ops |
|------|------------|
| `user` | All ops |
| `foreman` | All ops except changing another actor's `agent_state` |
| `peer` | `task.create`, `task.update` (own assigned / handed-off), `task.move` (own assigned / handed-off), `task.restore` (own assigned / handed-off), `task.delete` (own assigned / handed-off), `agent_state.update` (self), `agent_state.clear` (self) |

Permission checks use `context_sync.args.by`.
