# Remote servers and cross-machine communication

*Stage 6 specification for cross-machine servers, authentication, authorization, lease fencing, and recovery (`em/0.3`).*

Elastic Message defines [messages and calls](02-protocol.md), [delivery and obligations](03-delivery-and-obligations.md), and [recovery](11-guarantees.md) independently of how a server authenticates clients or carries bytes ([01. Architecture](01-architecture.md)).

The reference local server uses a Unix socket, kernel process identity (`em-peer`), and a controlling terminal. Those mechanisms exist only on one computer. This specification defines how a **remote Elastic Message server** establishes identity, enforces authorization, maintains participant continuity, tracks liveness without inspecting remote OS processes, reconciles crashes, and carries `em/0.3` calls over TLS.

The [Stage 6.5b library](../crates/remote/README.md#embedding-a-managed-store) serves managed rooms and standalone pairs over loopback TLS 1.3. Managed data routes require the room incarnation. Managed backup and R20 restore are local embedding operations. The [opt-in remote client](../crates/client/REMOTE.md) supports observation and history messaging (6.6a). Remote agent supervision and public network service remain later stages. The endpoint list below describes the full target.

---

## 1. Fundamental remote invariants

Elastic Message distinguishes **participant liveness**, **execution authority**, and **operation outcome**. Lease expiration revokes session authority without establishing process termination. Fencing prevents stale operations only on resources that enforce the corresponding authority. Interrupted operations retain their uncertainty until sufficient evidence establishes their outcome: absence of observed effects does not establish that an operation cannot still complete.

Every remote server, transport binding, storage backend, and deployment profile MUST uphold these ten invariants:

1. **A disconnected participant may still be executing.** Network silence never proves work stopped.
2. **An expired lease establishes loss of broker authority, never proof of termination.** Fencing broker mutations and fencing external side effects are separate responsibilities.
3. **A participant’s identity survives session replacement.** Obligations belong to the persistent participant, never to an ephemeral connection or process.
4. **A delivery acknowledgment establishes delivery only.** It never establishes acceptance, completion, or truth of results.
5. **An execution claim requires the evidence appropriate to its acceptance policy.**
6. **An unanswered request remains an obligation despite communication failure.**
7. **An uncertain external operation must never be automatically repeated.** Safe repetition requires an independently established condition:

```text
SafeRetry = Authorized ∧ (DuplicateEffectPrevented ∨ (NoPriorEffect ∧ NoOutstandingExecution))
```

   *Temporal ordering rule:* `NoPriorEffect` MUST be established **after** `NoOutstandingExecution` holds. Checking while an in-flight external call or live zombie still exists can establish `no_evidence_found` only, never `confirmed_not_done` (otherwise an in-flight call can land between check and retry).

8. **A remote authorization decision cannot weaken broker-level restrictions.** Effective permission is always the strict intersection of remote policy and broker rules.
9. **A server restart must never silently resurrect expired authority.**
10. **Every unresolved obligation must retain an identifiable responsible participant or an explicit operator escalation path.**

---

## 2. Design goal: open protocol, zero forced middleman

A remote Elastic Message server is **not** a mandatory third-party service. Any team or organization can operate its own endpoint under its own domain, authentication boundary, and data store (`https://em.store.example.com`) through three zero-lock-in paths:

| Adoption path | How it works | When to use it |
|---|---|---|
| **Reference server / sidecar (`em serve`)** | Run the Apache-2.0 `em` binary inside your VPC, Tailscale network, or server behind your TLS/auth gateway. | Multi-machine Sona collaboration or self-hosted service sidecars in any language. |
| **Embeddable library / SDK** | Mount the remote HTTP/WebSocket binding inside an existing Rust, TypeScript, or Python backend using your own auth middleware and storage. | Applications exposing EM directly on an existing API server. |
| **Independent implementation** | Implement the wire binding and broker rules directly and validate against `em-conform` ([10. Conformance](10-conformance.md)). | Organizations that allow no third-party binaries. |

### Positioning alongside MCP and other protocols

MCP and Elastic Message address different layers and compose cleanly on the same domain:
- **MCP** provides tool, resource, prompt, and asynchronous task invocation interfaces.
- **Elastic Message** provides **durable obligations, explicit responsibility across participants, canonical receipts, uncertainty tracking, and check-first recovery decisions** when work spans interruptions, machines, or human approval boundaries.

An organization can expose `https://mcp.store.example.com` for tool/service invocation and `https://em.store.example.com` where cross-party responsibility, check-first recovery, and operator escalation are required.

---

## 3. Identity and lifetime hierarchy

Remote operation distinguishes **ten concepts with distinct lifetimes** so recovery never conflates an account, an obligation owner, a running process, and a temporary token:

```mermaid
flowchart TD
    A[Account] --> PR[Principal]
    PR --> H[Host]
    PR --> M[Room Membership]
    M --> R[Room]
    R --> PA[Participant]
    A -->|Owns| PA
    H --> S[Session]
    PA --> S
    S --> L[Session Lease]
    S --> DC[Delivery Claim]
    PA --> O[Obligation]
```

| Concept | Definition | Lifetime |
|---|---|---|
| **Account** (`account_id`) | Human user or service identity (e.g., `alice`, `bob`, `svc_orders`). | Until account deletion. |
| **Principal** | Authenticated caller resolved from a verified credential (carries `account_id`, optional `host_id`, credential scopes, and expiry). | Until credential expiry or revocation. |
| **Room** (`room_id`) | Logical isolation boundary (shared project, team space, or customer interaction). Maps to canonical broker project scope `room_id` (never local filesystem paths). | Created → active → suspended → archived → deleted. |
| **Membership** | `(room_id, account_id, role)` where `role ∈ { owner, member, observer }`. | Until modified or revoked. |
| **Host** (`host_id`) | Local supervisor (e.g., a developer’s Sona IDE or a backend worker pod) bound to one `account_id`. | Until unpaired or revoked. |
| **Participant** (`participant_id`) | Persistent named identity inside a room (`room_id, name, owner_account_id, mode, generation, status`). **Owns obligation continuity.** | Until explicitly retired (outlives sessions). |
| **Session** (`session_id`) | One active execution instance of an `agent`-mode participant running on one `host_id`. | Execution lifetime (`open → gone`). |
| **Session Lease** (`lease_id, lease_epoch`) | Time-bounded server authority for one live session to mutate broker state. | Renewed by heartbeats; expires on `eviction_ttl_s`, `session.end`, or `session.evict`. |
| **Delivery Claim** (`receipt`) | Broker’s 5-second claim window for handing a single queued item to a session. | Temporary delivery attempt (distinct from session lease). |
| **Obligation** | Open request (`ask` or `task`) owed by a participant. | Until answered, declined, canceled, or closed by an authorized operator. |

### Participant continuity rule (prevents obligation hijacking)

A participant name (e.g., `@architect`) is permanently bound to `(room_id, owner_account_id, mode)` until explicitly retired.
- If Alice owns `@architect` and her session expires, **Bob MUST NOT register `@architect`** and silently inherit Alice’s open obligations.
- If Alice later starts a new session for `@architect` on her host, it attaches to the same `participant_id` with a new `session_id` and strictly higher `lease_epoch`, resuming obligation continuity cleanly.
- Explicit admin retirement advances the name reservation generation. The reference server keeps retired names permanently reserved because the broker addresses inboxes by name. Historical obligations stay with the original `participant_id`. Any implementation supporting reassignment would need an explicit admin action and a distinct, isolated broker identity.

---

## 4. Deployment profiles

| Profile | Description | Stage 6 priority |
|---|---|---|
| **Profile A — Multi-user collaboration (e.g., Remote Sona IDE)** | Multiple accounts (`alice`, `bob`) join one shared room. Each developer’s Sona IDE runs as its own `host_id`, supervises its own local OS processes and worktrees, sees remote collaborators **read-only**, and communicates under room and participant policy. | **Primary target (validate first).** |
| **Profile B — Organization-owned service endpoint (e.g., Online Store)** | Organization runs `https://em.store.example.com`. Internal service participants (`@orders`, `@returns`, `@support`) operate inside isolated per-customer or per-account rooms. External customer agents connect with org-issued credentials. Customer agents that initiate `task` obligations register as `agent`-mode participants; read/ask-only UIs may use `history` mode. | **Secondary target (after Profile A passes conformance).** |
| **Profile C — Federated independent organizations** | Independent servers (e.g., `em.university.edu` ↔ `em.publisher.com`) exchange cross-server obligations, trust roots, and receipts. | **Explicitly out of scope for Stage 6**; architectural space reserved via globally scoped room/participant identifiers. |

---

## 5. Layering over `em-broker` and logical `RoomStore`

### Broker integration seam

In the reference Rust engine (`em-broker`):
- `Caller` is constructed directly from the authenticated principal and participant mode:
  - `Caller::Agent { session, name }` — an active session of an `agent`-mode participant (`delivery.*`, full `message.send`, `request.checked` when `o.debtor == name`).
  - `Caller::History { name, project }` — a `history`-mode participant (`ask`, `inform`, and `cancel` of its own open questions only; receives `inform` and answers in history).
  - `Caller::Operator` — an authorized operator action (`session.open`, `request.retry`, `request.close`, room-wide read queries).
- `Broker::open_with_reach(..., pid: (i64, i64), ...)` and `Broker::tick(now, alive)` accept an opaque `(i64, i64)` identity. The remote server maps `(lease_id, lease_epoch)` onto this tuple and wraps it in a semantic type (`LivenessIdentity::RemoteLease { lease_id, epoch }`) at the server boundary.
- Inside `em-broker`, the `project` string is set to the canonical opaque `room_id` (e.g., `room_01J9…`). Local developer paths never enter the remote broker.

### Logical `RoomStore` abstraction

The specification requires **logical room isolation**; it does not mandate one physical database layout for every implementation:

```rust
pub trait RoomStore {
    fn open(&self, room: &RoomId) -> Result<BrokerHandle>;
    fn suspend(&self, room: &RoomId) -> Result<()>;
    fn archive(&self, room: &RoomId) -> Result<()>;
    fn restore(&self, room: &RoomId) -> Result<BrokerHandle>;
}
```

- **Reference implementation (`crates/remote`):** one standard `em/0.3` SQLite WAL database per room (`rooms/<room_id>/em.db`), lazy-loaded with idle eviction, plus a separate metadata/journal database (`meta.db`).
- **High-cardinality Profile B deployments** (e.g., millions of customers) may back `RoomStore` with sharded SQLite, partitioned Postgres, or tenant-scoped rooms while preserving identical observable protocol behavior.

---

## 6. Authentication and orthogonal authorization

### Authentication (AuthN)

All remote traffic MUST use **TLS 1.3** (loopback `127.0.0.1` / `::1` exempted for local development only). The server MUST ignore any caller-supplied `from`, `pid`, or unverified `host_id` in request payloads.

A conforming server supports pluggable `Authenticator` implementations:
1. **Scoped revocable bearer tokens** (stored hashed in `meta.db`, bound to `account_id`, optional `host_id`, scopes, and `expires_at` — default for `em serve` and host pairing).
2. **OIDC / JWT** (asymmetric JWKS verification for SSO and API gateways).
3. **Ed25519 request signatures or mTLS client certificates** (for service workers and high-assurance hosts).

### Orthogonal authorization model

A caller may simultaneously be a room `owner`, an owning `host`, and a participant owner. Authorization therefore evaluates **five orthogonal dimensions**, taking their strict intersection:

```text
P_effective = P_credential ∩ P_membership ∩ P_participant_mode ∩ P_ownership ∩ P_broker
```

**Remote authorization MUST NEVER permit an operation that `em-broker` denies for that `Caller` mode.**

| Dimension | Checked invariant |
|---|---|
| **`P_credential`** | Token/cert is valid, unexpired, unrevoked, and carries the required scope (`room:read`, `room:send`, `host:supervise`, `room:admin`, `operator:decide`). |
| **`P_membership`** | `principal.account_id` holds an active membership in `room_id`: `observer` (read-only), `member` (read + communicate + own participants), or `owner` (+ room administration). |
| **`P_participant_mode`** | **`history` mode** (`Caller::History`) may ONLY `ask`, `inform`, and `cancel` its own open questions. It MUST NOT `answer`, `decline`, send `task`, call `delivery.*`, or submit `request.checked`. **`agent` mode** (`Caller::Agent`) supports acknowledged delivery, `answer`/`decline`, `task` (if authorized), and `request.checked` (debtor only). |
| **`P_ownership`** | `session.open`, `session.ref`, `session.state`, `session.end`, `host.heartbeat`, and `delivery.*` require `principal.host_id == session.host_id` AND `principal.account_id == participant.owner_account_id`.<br>`request.checked` requires an active `Caller::Agent` session for `obligation.debtor` **only**; the requester MUST NOT submit recovery findings on the debtor’s behalf.<br>`message.send` with `kind = "task"` targeting another account’s participant is **denied by default** unless that participant’s `allow_tasks_from` explicitly lists the sender.<br>`request.retry` and `request.close` require an operator-scoped credential (`operator:decide`, never an agent session token) owned by the responsible account or room `owner` per room policy, and are always audited. |
| **`P_broker`** | `em-broker` enforces all `em/0.3` rules (`tasks_from`, hop limits, idempotency, attempt/findings version checks, delivery receipts). |

The reference server applies `allow_tasks_from` revocations to the next send, including delegated tasks. New cross-account grants take effect on the recipient’s next `session.open`, subject to that session’s `tasks_from`. Removing and re-adding a sender cannot reactivate an existing session’s old grant.

### Revocation during active connections

Revoking a credential or room membership MUST:
1. Immediately reject all new `/rpc` calls with `401` / `403`.
2. Close active WebSocket connections bound to the revoked credential/membership within one server tick.
3. Prevent any further `delivery.take`, `message.send`, or `changes.wait` wakeups on in-flight handlers before committing state.

---

## 7. Process checking, lease fencing, and two-stage liveness

**The remote server checks zero OS processes.** Local OS process checking is **optional**: a local supervisor (such as Sona / `em` launching a CLI coding agent) MAY inspect local PIDs via `em-peer` for fast `<1s` crash reporting, while direct HTTP/WebSocket clients and services without a local sidecar rely solely on leases and obligation deadlines.

### Three independent dimensions

Remote recovery keeps three epistemic dimensions strictly independent:

| Dimension | Values | Example simultaneous state after eviction |
|---|---|---|
| **Liveness** | `ALIVE`, `UNREACHABLE`, `TERMINATED`, `UNKNOWN` | `UNKNOWN` |
| **Authority** | `AUTHORIZED`, `EXPIRED`, `REVOKED`, `SUPERSEDED` | `REVOKED` |
| **Execution outcome** | `NOT_STARTED`, `IN_PROGRESS`, `COMPLETED`, `PARTIALLY_COMPLETED`, `FAILED`, `UNCERTAIN` | `UNCERTAIN` |

### Local `em-peer` vs. remote lease guarantees

| Property | Local `em-peer` | Remote lease |
|---|---|---|
| Process termination established | Yes, for the identified process | **No** |
| Session authority revoked | Yes, through broker handling | Yes, through generation fencing |
| Original process can continue executing | No, once terminated | **Possibly** |
| Previously issued external requests may complete | Yes | Yes |
| External effect established | No | No |
| Check-first recovery required | Yes | Yes |

### Four recovery mechanisms

Because fencing constrains only resources that validate the fencing token, and check-first investigates prior effects (`NoPriorEffect`) without proving `NoOutstandingExecution`, end-to-end safety relies on four distinct mechanisms:

| Mechanism | Responsibility |
|---|---|
| **Lease** | Detect loss of communication and bound waiting time. |
| **Fencing** | Prevent unauthorized stale mutations on broker state and any downstream resource enforcing `(lease_id, lease_epoch)`. |
| **Check-first** | Investigate authoritative evidence of what has happened so far before deciding next steps. |
| **Effect protection** | Prevent duplicate external consequences (provider idempotency keys, resource-level fencing, conditional writes, transactional execution, or authoritative cancellation). When unavailable, uncertainty MUST remain explicit. |

### Fencing every session mutation

Every session-authorized RPC (`session.ref`, `session.state`, `session.end`, `delivery.take`, `delivery.confirm`, `delivery.release`, `delivery.wait`, `message.send` as `Caller::Agent`, `request.checked`, and `host.heartbeat`) MUST carry or bind to the session’s current lease generation:

```json
{
  "session_id": "ses_01J9...",
  "lease_id": 42,
  "lease_epoch": 7
}
```

**Normative fencing rules:**
1. **Stale generation rejection:** Any mutation bearing an expired or superseded `(lease_id, lease_epoch)` MUST be refused with `denied` (`lease_expired` / `stale_epoch`).
2. **No resurrection:** Once a lease has passed `eviction_ttl_s`, been ended via `session.end`, or been evicted via `session.evict`, a late `host.heartbeat` MUST NOT reactivate it. The host MUST open a new session (receiving a new `session_id` and strictly higher `lease_epoch`).
3. **Late evidence preservation:** If a partitioned host finishes an external operation after its lease was evicted and reconnects, its fenced session cannot mutate the active obligation state directly, but the host MAY submit a read-only reconciliation note (`reconciliation.note`, bound to `operation_id`, `obligation_id`, and prior `session_id`) stored in the audit/evidence log so a human operator or check-first recovery can inspect what happened without silently repeating work.
4. **Delivery claim (5s) vs. session lease (300s):** The broker’s 5-second delivery claim lease and its existing late-confirmation semantics MUST be preserved unchanged. Delivery claim expiration never authorizes repeating an external operation.

### Two-stage liveness timeline

1. **Fast crash path (`<1s`):** Alice’s local host detects `em-peer::alive(pid, start) == false` and immediately sends `session.end` (fenced by `(lease_id, lease_epoch)`). The server marks the session `ended` and releases its lease immediately.
2. **Network partition / laptop sleep path:**

| Elapsed since last valid heartbeat | Presence overlay (`participants.list`) | `Broker::tick` `alive()` | Behavior |
|---|---|---|---|
| `< presence_ttl_s` (default `< 20s`) | `online` | `true` | Normal delivery and push. |
| `presence_ttl_s .. < eviction_ttl_s` (default `20s .. < 300s`) | `disconnected` | `true` (grace window) | Remote peers see `disconnected`. Unconfirmed deliveries return to queue after `em-broker`’s 5s claim window; new messages queue durably in `em.db`. If the host reconnects strictly before `eviction_ttl_s` (`now < expires_at_broker_ms`) and verifies the local PID is still alive, `host.heartbeat` restores `online` with the same `(lease_id, lease_epoch)`. |
| `>= eviction_ttl_s` (`now >= expires_at_broker_ms`, or explicit `session.end` / `session.evict`) | `ended` | **`false`** | At the exact deadline (`now == expires_at_broker_ms`), the lease is permanently expired and revoked; `Broker::tick` marks the session `gone` and triggers `em/0.3` check-first recovery. |

### Server restart and clock rules

- Active leases persist `(lease_id, lease_epoch, expires_at_broker_ms)` in `meta.db`, measured strictly on the server’s monotonic `Time` clock (never client clocks). A lease is valid strictly while `now < expires_at_broker_ms`; at `now >= expires_at_broker_ms` it is expired.
- **No resurrection on restart (Invariant 9):**
  - **Known monotonic downtime (`em-clock` `Since::Same`):** Leases with `now >= expires_at_broker_ms` MUST remain permanently expired. Restart grace applies **only** to leases still valid (`now < expires_at_broker_ms`), extending their remaining window to `max(expires_at_broker_ms, now + presence_ttl_s)` so live hosts can reconnect.
  - **Uncertain downtime (`em-clock` `Since::Unknown` or `Since::Restarted`, e.g., host reboot or untrusted clock jump):** Because elapsed time cannot be bounded, the server MUST fail closed and evict **all** pre-restart leases immediately; no restart grace may be granted when downtime is unknown.

---

## 8. Cross-store crash consistency and operation idempotency

### Two-store crash-consistent journal (`meta.db` + `em.db`)

Any mutation that spans both `meta.db` and a room’s `em.db` (`session.open`, `session.end`, `session.evict`, `participant.retire`) MUST execute through a durable operation journal in `meta.db`:

```mermaid
stateDiagram-v2
    [*] --> Prepared
    Prepared --> BrokerApplied
    BrokerApplied --> MetadataCommitted
    MetadataCommitted --> Confirmed
    Prepared --> Aborted
    Prepared --> Reconciliation
    BrokerApplied --> Reconciliation
    Reconciliation --> BrokerApplied
    Reconciliation --> MetadataCommitted
```

The room has one writer. Keep admission closed throughout recovery and serialize ticks, permissions and application on that writer. Acquire a `meta.db` writer reservation before privileged work, including broker-only writes. Reacquire it after each durable boundary. A lost reservation or uncertain commit closes admission with `503 unavailable`.

| Durable phase | Required behavior |
|---|---|
| `Prepared` | Commit the normalized request digest, actor, target preimage, operation ID, broker clock cut and any reserved lease pair. An abandoned allocation stays consumed. |
| `BrokerApplied` | Inspect the target after the broker call and persist its positive witness. A cursor change alone proves nothing about this operation. |
| `MetadataCommitted` | Check the witness again. Atomically install ownership or lease changes, any decision audit and the original result. |
| `Confirmed` | Release the saved result. Discard the transient intent and witness. A socket acknowledgement is unnecessary. |
| `Aborted` | Record a proven refusal or a provably unapplied, interrupted operation. Return the stored broker error or `409 conflict` with reason `not_applied` respectively. |
| `Reconciliation` | Preserve the pending intent while resolving partial application. Missing or contradictory evidence keeps the room unavailable. |

Registration or retirement of an agent, grant edits and late notes change only metadata and commit atomically with their receipts. History registration and retirement also change the broker route. Retirement preserves the history name. The journal covers broker changes with durable receipts, including reference and state updates, findings and operator decisions.

On startup, resolve the pending operation **before** ticking the broker or interpreting a missing binding as death. For a pending open, require exactly one new `starting` session with the reserved pair, participant, project, host, empty initial reference and frozen grants. Recover its original random session ID and the debtor's `owed` and `undecided` counts. Install the original deadline. A proven absence consumes the reservation without opening a session. A pending end or eviction finishes only against its original fence. A partial expiry resumes its frozen target set. A decision requires the matching operator event and exact resulting attempt and state. Recovery cannot issue a fresh retry.

Validate both directions of the bindings and apply the restart rules in section 7 before opening admission. Persist the first recovery cut and remember unknown downtime through further crashes. The cut bounds broker time from below and limits the grace extension. Unknown downtime includes every previously live lease in the sweep, including an open recovered from broker evidence.

### Distinct identifiers and retry semantics

Every remote request separates correlation from mutation identity:

| Identifier | Scope and purpose |
|---|---|
| `rpc_id` | Transport correlation between one request frame and one response frame. **Never establishes idempotency.** |
| `operation_id` | Caller-generated idempotency key (e.g., `op_01J9…`) identifying one logical control-plane mutation. |
| `message_id` | Protocol message ID (`msg_…`) governed by `em/0.3` duplicate/conflict rules. |
| `participant_id` | Persistent obligation owner within a room. |
| `session_id` | One execution instance of a participant. |
| `lease_epoch` | Strictly increasing fencing generation for session authority. |
| `attempt` | Specific attempt number of an `em/0.3` obligation. |

For the durable single-room profile, participant registration, retirement, grants, session open, reference, state, end, eviction, retry and close require an `operation_id`. Supply an `op_` ID in the body or the `Idempotency-Key` HTTP header. If both are present they must agree. Use body parameters over WSS. Authenticate each replay. Bind the receipt to the room, stable account and host or operator subject, method and versioned canonical input. Sort distinct sender sets. Omitted `tasks_from` selects all permitted senders and `[]` selects none. A changed method or payload from the original actor returns 409. Another actor receives 403. A replay carries the current RPC correlation ID and the original outcome. Replaying a historical open confers no authority.

The profile keeps up to 65,536 lifetime client receipts per room and 16,384 per account. Each of at most 256 live leases reserves one stop slot against both limits. Refuse new work that would consume reserves with 429. Replay and expiry remain available. The internal `system.expire` batch has separate capacity. Remove its targets and journal row together after completion. Intent, witness and result limits are 16 KiB, 2 KiB and 2 KiB respectively. Check grants (128) and effective task senders (256) before preparing. For `request.checked`, scope the finding key by participant, obligation and attempt, and store a digest of `[found, note]` in the intent. Keep the receipt after the broker's five most recent findings rotate.

Required retry behavior when the same `operation_id` is replayed with an identical `request_hash` (replaying the same `operation_id` with different parameters MUST return `conflict`):

| Mutation | Idempotent replay behavior |
|---|---|
| `session.open` | Returns the original `{ session_id, lease_id, lease_epoch, ... }` without opening a second session. |
| `session.end` | Returns `null` if already ended by that operation/session. |
| `session.evict` | Preserves original eviction outcome without re-evicting a newer replacement session. |
| `session.ref`, `session.state` | Delayed retries return the saved outcome without undoing a newer update. |
| `request.retry` | Never creates a second attempt (combined with `em/0.3`’s `attempt` + `findings` guard). |
| `request.close` | Preserves original closure outcome. |
| Room / membership / host pairing | Returns existing resource or `conflict` on mismatched parameters; never creates duplicates. |

### Operator decisions in the durable profile

A dedicated `operator:decide` credential with room read permission identifies the operator. Host, supervisor, admin and history credentials cannot decide. The responsible account owns the debtor. Room owners need explicit delegation in addition to the dedicated scope. The default grants neither operator authority nor retry proof.

- `request.inspect` takes the original message `id`. It returns parties, state, attempt, findings total, retained findings, late notes and a snapshot digest. Continue with `after` set to `next` and the same `snapshot`. Pages stop at record boundaries within 192 KiB. A stale snapshot returns 409.
- `request.close` and `request.retry` require `operation_id`, `id`, `attempt`, `findings` (the full current attempt count) and `snapshot`. The snapshot binds the reviewed account, policy revision, obligation event, findings, notes, grant revision and debtor lease. A close records an operator decision without certifying any external effect.
- Retry additionally requires uncertain or escalated work and a `proof` reference. A task must still have an online eligible recipient and sender permission. The local `EvidencePolicy` must verify target deduplication or enforce quiescence through redispatch with a later authoritative absence observation. Verify before and after preparation. A finding or an operator assertion alone is insufficient. The default `DenyAll` refuses retries.
- Link each prepared decision outcome to the actor digest, room, action, obligation, attempt, findings count, snapshot and proof digests, time and recovery flag. Keep bearer secrets, raw proofs, notes and message text out of the decision audit.

---

## 9. Wire binding, reconnection, and backpressure

The remote wire envelope uses a **JSON-RPC-style structure with EM-specific versioning and error semantics** (preserving `em/0.3`’s exact `{"v":"em/0.3","id":…,"method":…,"params":…}` frame rather than adding a redundant JSON-RPC 2.0 `jsonrpc` header).

### Endpoints

| Method & Path | Purpose |
|---|---|
| `GET /v0.3/capabilities` | Advertises supported EM protocol version, auth schemes, max frame bytes, lease defaults, and enabled extensions. |
| `POST /v0.3/rooms/{room_id}/rpc` | Executes one `em/0.3` call; carries optional `Idempotency-Key: <operation_id>` header and session fencing headers/fields. |
| `GET /v0.3/rooms/{room_id}/ws` | Multiplexed authenticated WebSocket carrying `host.heartbeat`, `changes.wait` notifications, `delivery.wait` wakeups, and pipelined `em/0.3` RPC calls. |
| `POST /v0.3/rooms` · `POST /v0.3/rooms/{room_id}/state` | Room lifecycle: create, suspend, archive, restore, delete (`owner` / admin). |
| `POST /v0.3/rooms/{room_id}/members` · `DELETE .../members/{account_id}` | Room membership management (`owner` only). |
| `POST /v0.3/rooms/{room_id}/participants` | Register or retire a persistent participant and configure `allow_tasks_from`. |
| `POST /v0.3/hosts/pair` · `DELETE /v0.3/hosts/{host_id}` | Host registration and revocation. |
| `POST /v0.3/rooms/{room_id}/sessions/{session_id}/evict` | Explicit eviction of a stale/abandoned session. |
| `POST /v0.3/rooms/{room_id}/reconciliation` | Record late evidence from a fenced session. The body `operation_id` identifies the external action. A **distinct, required** HTTP `Idempotency-Key` identifies this note append. Reuse that header and unchanged body to recover the original `note_id` without restoring session authority. |
| `GET /healthz` · `GET /readyz` · `GET /metrics` | Operational health and metrics (no room/message data on unauthenticated probes). |

### Ordering, reconnection, and backpressure

- **Event ordering:** All mutations within one room serialize through that room’s broker lock and advance a single monotonic `(epoch, rev)` cursor. Cross-room ordering is unspecified.
- **Reconnection & stale connection replacement:** Opening a new WebSocket for the same `(host_id, room_id)` cleanly supersedes any older stale socket for that host/room; on reconnect, clients MUST follow [local-observers.md](local-observers.md) (fetch a fresh `changes.wait` cursor before refreshing lists and rechecking open obligations).
- **Backpressure & overload:** Each WebSocket outbound queue is strictly bounded (default `64` coalesced cursor/wakeup frames). Because `changes.wait` notifications are coalescing hints, slow consumers have intermediate cursor hints dropped rather than growing server memory unboundedly; persistently stalled consumers are closed cleanly so they reconnect and refresh from current state.
- **HTTP status mapping:** Pre-broker rejections return `401` (`unauthenticated`), `403` (`denied`), `409` (`conflict`), `413` (frame `> 256 KiB`), `429` (`rate_limited`), or `503` (`unavailable`, e.g., `meta.db` failure). Authorized broker-level refusals on `/rpc` return HTTP `200` with the exact `em/0.3` error object so existing `em` clients decode them identically to local Unix sockets.
- **Local-only methods:** `client.open`, `client.inspect`, `client.allow`, `client.list`, `client.close`, and `client.revoke` return `unknown_method` (`-32601`) over remote transports (`client.receipt` remains supported via `messages.list` / receipt lookup for authorized `history` participants).
- **Advisory presence overlay:** On `participants.list`, a remote server MAY attach an optional `remote` object (`{"owner":"alice","host":"host_alice_mbp","presence":"online","can_task":false}`). Clients that do not recognize `remote` MUST ignore it per [02. Protocol](02-protocol.md#evolution).

---

## 10. Operational lifecycle, retention, and security boundaries

**Stage 6.4 restore hold.** The trusted directory owner must mark a restore with `restore_hold` before replacing files. A marker, missing or mismatched sibling activation manifest, wrong incarnation or mismatched file identities blocks activation before delivery. Keep the endpoint offline or serve 503. File identities cannot detect an undeclared in-place rollback of the same files. Use the managed recovery path for R20.

**Managed recovery (6.5b).** The [local recovery API](../crates/remote/README.md#managed-backup-and-recovery) takes one worker barrier and one committed cut of the room databases. An external catalog retains authority, immutable image identities, receipts and bounded references to work after the cut. Allocate omitted message IDs before reserving them. At 65,536 references, decline new sends with 429 and preserve safety operations.

The durable order is held, staged, quarantined, sealed, published suspended and separately resumed. Broker quarantine precedes ordinary timer processing. Withdraw outstanding deliveries, keep closed obligations and history, hold live questions as escalated and hold every live task as uncertain. This includes untimed queued tasks. Preserve visibility, attempts and evidence. Fence sessions and leases, advance allocation floors, clear grants and rotate room credentials. An interrupted installation rebuilds under the same identity. Selection happens in one catalog transaction. Review post-cut exceptions before resume. Require a fresh operator snapshot and evidence covering the full external attempt history for retry.

- **Retention & backup:** Rooms transition `active → suspended → archived → deleted`. Backups MUST snapshot `meta.db` and `rooms/<room_id>/em.db` consistently (via SQLite online backup / WAL checkpoint) and record an explicit restore marker so restored uncertain obligations never auto-repeat (Conformance `R20`).
- **Observability:** Emit structured audit events (excluding message bodies and credentials) plus counters for active rooms, online/disconnected/evicted sessions, AuthZ denials, lease expirations, journal reconciliations, and rate-limit hits.
- **What this does not stop:**
  - *Stolen host credential:* acts as that host until revoked (mitigate via OS keychain, short-lived tokens, per-host scoping).
  - *Compromised server operator:* sees plaintext `em.db` on that server (mitigate by self-hosting inside your own trust boundary).
  - *Persuasive peer text (prompt injection):* AuthN/AuthZ identify *who* spoke, not whether their text is safe; receiving hosts MUST still escape peer text and enforce local sandboxes ([04. Security](04-security.md#rules)).
  - *Unfenced external side effects:* Lease expiration fences broker state only; external APIs (payments, deployments, Git pushes) still require external idempotency or check-first evidence.

---

## 11. Reliability boundary, formal invariants, and Stage 6 verification

### Reliability promise and three guarantee tiers

> **Elastic Message cannot guarantee that every operation succeeds exactly once. It can guarantee, under its stated assumptions, that interrupted responsibility is preserved, uncertainty is explicitly represented, and the broker never silently authorizes blind repetition of uncertain work.**

| Tier | What belongs here | Verification method |
|---|---|---|
| **Formally & deterministically verifiable** | Broker state transitions, obligation durability, lease/epoch fencing, orthogonal AuthZ intersection, cross-store journal recovery | Exhaustive state-space model checking ([specs/formal](formal/README.md)), property tests, deterministic fault injection (`R01–R20`), `em-conform` |
| **Experimentally measured** | Live agent compliance, check-first finding accuracy, operational latency and token cost | Controlled live-agent probes and multi-host trials |
| **Externally dependent** | External side-effect deduplication (payment providers, Git remotes, DB writes), authoritative external evidence, human escalation decisions | Target-side effect protection and operator policy |

### Eight formal safety invariants

The Stage 6 state machine (`Participant`, `Session`, `LeaseEpoch`, `OperationJournal`, independent in-flight external execution, known/uncertain-downtime crash/restart, and `Obligation`) is formally modeled in [specs/formal/RemoteLease.tla](formal/RemoteLease.tla) and exhaustively verified by [specs/formal/check_model.py](formal/check_model.py) against eight state-derived safety invariants and strict clock monotonicity (`now' >= now` and `realNow' >= realNow`), with a named fault-injection suite covering ownership, fencing, attempt matching, `SafeRetry` temporal ordering, exact deadlines, disconnected/uncertain-downtime restarts, and journal reconciliation:

1. **No obligation vanishes:** An unresolved obligation never silently disappears or transfers ownership.
2. **No stale-epoch mutation:** An independent authorization observer confirms every accepted broker mutation matches an active, online, unexpired `lease_epoch` outside `evictedEpochs` with a reconciled journal.
3. **No duplicate external effect under SafeRetry:** External execution never lands more than once (`externalEffects <= 1`), even across partitioned zombies and in-flight external requests outliving host termination.
4. **Delivery is not completion:** Acknowledging delivery never alone transitions an obligation to completed without confirmed completion evidence and an actual external effect.
5. **No stale-attempt resolution:** A completed obligation is resolved strictly by its current `oblAttempt`, never a superseded or future attempt.
6. **No accidental authority inheritance:** Another account never inherits a persistent participant’s ownership or obligations after session expiration.
7. **No expired-lease resurrection:** Neither a late heartbeat nor a server restart (known or uncertain downtime) resurrects or retains an expired or evicted lease (`online` or `disconnected`), and all live leases satisfy `now < leaseExpires` and `realNow < leaseRealExpires`.
8. **No orphaned broker session:** After journal reconciliation, `em.db` never retains an active session without a matching lease in `meta.db`.

The `Prop_Recovery` action property also checks matching recovery of a broker-applied open, preservation of the original cut across crashes and eviction after unknown downtime. The bounded model abstracts database evidence. The [journal tests](../crates/remote/src/tests/network/leases/journal/crashes.rs) check the concrete SQLite rows across abrupt process exits.

### Local vs. remote applicability

All `em-conform` message format cases and shared broker behavior traces MUST pass identically over `POST /v0.3/rooms/{room_id}/rpc`. Local-only Unix pairing (`client.open`/`inspect`/`allow`) and OS PID-ancestry checks are explicitly marked **local-only** in the applicability matrix and replaced by `R01–R20` below.

Separately, the measured `2/10` no-trace `not_done` misclassification documented in [03. Delivery and obligations](03-delivery-and-obligations.md) will be probed before any future core finding-enum change (testing whether separating `no_evidence_found` from `confirmed_not_done` eliminates false `not_done` findings without adding classification noise).

### Mandatory remote conformance scenarios (`R01–R20`)

All 20 scenarios MUST pass under deterministic simulated clocks and fault injection before real-network qualification:

| ID | Scenario | Required invariant |
|---|---|---|
| **R01** | Lost `session.open` HTTP response, retried with same `operation_id` | Exactly one logical session registration; original lease returned |
| **R02** | Duplicate `request.retry` with same `operation_id` | Exactly one new attempt created |
| **R03** | `host.heartbeat` received after session eviction | Refused (`stale_epoch`); no session resurrection |
| **R04** | Network partition during active task execution | Uncertain work is never automatically repeated |
| **R05** | Host reconnects before `eviction_ttl_s` with live local process | Session continuity preserved (`disconnected → online`) |
| **R06** | Host reconnects after `eviction_ttl_s` | Must open replacement session with strictly higher `lease_epoch` |
| **R07** | Server crash between `em.db` write and `meta.db` commit during `session.open` | Journal reconciles on restart; no usable unowned session |
| **R08** | Server crash mid-eviction | Deterministic reconciliation to `ended` on restart |
| **R09** | Credential revoked while WebSocket is open | Active connection closed; subsequent calls refused (`401`) |
| **R10** | Room membership revoked with pending deliveries | No subsequent reads, takes, or sends permitted (`403`) |
| **R11** | Owner’s participant session expires; another member tries to register same name | Refused (`denied`); no obligation hijacking |
| **R12** | Concurrent `session.open` for same participant with distinct `operation_id`s | At most one authoritative active session/generation |
| **R13** | Delayed `delivery.confirm` after 5-second claim window | Existing `em-broker` late-confirmation semantics preserved |
| **R14** | Server restarts after leases already expired during downtime | Expired leases remain expired; restart grace never resurrects them |
| **R15** | Duplicate external completion / answer report (`message_id` replay) | Idempotent; no duplicate completion transition |
| **R16** | `meta.db` unavailable / locked failure | All privileged mutations fail closed (`503`) |
| **R17** | Slow WebSocket consumer ignores reads during message burst | Bounded server memory; cursor hints coalesce or slow socket closes |
| **R18** | Remote member attempts `delivery.take`, `session.end`, `request.checked`, or ungranted `task` on peer’s agent | Every unauthorized call refused (`denied`) |
| **R19** | Late evidence submitted from an evicted session via reconciliation endpoint | Evidence preserved for audit/recovery without restoring session authority |
| **R20** | Room and metadata restored from backup while an obligation was in flight | Obligation enters check-first / uncertain state; never silently repeated |

---

## 12. Phased implementation sequence inside `elasticmessage`

Keep protocol, local server, remote server, and client transport version-locked in the main `elasticmessage` workspace (`crates/remote`, exposed via `em serve` and `em connect`):

| Stage | Scope |
|---|---|
| **6.1** | Finalize `specs/remote-servers.md` (identity, ownership, AuthZ, fencing, journal) |
| **6.2** | `crates/remote`: single-room HTTPS/WS transport + `Authenticator` / `Authorizer` + `em-broker` wrapper |
| **6.3** | Persistent participant registry, two-stage leases, generation fencing, and reconnection |
| **6.4** | Cross-store operation journal (`meta.db` ↔ `em.db`) and `operation_id` idempotency |
| **6.5a** | Multi-room `RoomStore`, quotas, backpressure, audit log, and room lifecycle |
| **6.5b** | Consistent backup, ordered restore and broker-owned R20 quarantine |
| **6.6a** | Remote transport in `crates/client` (`em connect` / `--server`) for observer and history profiles |
| **6.6b** | Supervised local agent launches, lease continuity and late evidence |
| **6.7** | **Profile A validation:** two-machine remote Sona IDE collaboration (read-only view + communication + opt-in tasks) |
| **6.8** | **Profile B validation:** self-hosted service endpoint reference example (e.g., store orders/refunds alongside MCP) |
| **6.9** | Deterministic clock + fault-injection conformance suite (`R01–R20` + shared `em-conform` cases) |
| **6.10** | Independent third-party implementation validation |
