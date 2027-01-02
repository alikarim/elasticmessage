# Loopback transport preview

The [Stage 6.5b library](../../specs/remote-servers.md) serves multiple durable rooms over loopback TLS. Embedders can also open one standalone room or supply a preconfigured preview fixture. The default CLI is unchanged. The `remote` feature on `em` opts into the build dependency. It adds no command, listener or background service.

## Run the tests

```sh
cargo test --locked -p em-remote
cargo test --locked -p em-remote --features test-clock
cargo check --locked -p em --features remote
```

The [network tests](src/tests/network.rs) use the local `openssl` command to create a temporary localhost certificate. Each test server binds a loopback port chosen by the OS. The client trusts the test certificate and verifies the hostname. The question-and-reply test sends over HTTPS, observes the reply over WSS and recovers the receipt after reconnecting. Its worker receives and replies directly through the test fixture.

## Embedding a managed store

Call `LocalRoomStore::open(root, mode, policy, limits)` on a blocking thread. Supply a new directory name in a trusted private parent for `OpenMode::CreateNew`. Use `OpenMode::Resume` with the original root and current policy after a restart. Treat startup failure as unavailable. Pass a clone of the store to `serve_store` with a loopback listener, rustls provider, certificate chain and private key. TLS 1.3 is required.

Give each allowed room ID a `RoomPolicy` with an owner, explicitly delegated administrators, tokens, membership, host scopes and any dedicated operator subjects. The optional evidence provider defaults to `DenyAll`. Set separate provisioning and metrics credentials on `StorePolicy`. Provisioners may create rooms for their own account. Grant the owner a dedicated administrator credential for later changes. Use `RoomStore::revoke` locally for a member or credential. It records the revocation in the catalog and closes the room’s current connections. Reconnect unaffected clients. Provisioned membership comes from the embedder on each boot and persisted revocations still apply.

### Creating and changing a room

Send a bearer-authenticated `POST /v0.3/rooms` with the following JSON body.

```json
{"room":"review_A","action":"create","expected_version":0,"operation_id":"op_0000000001"}
```

Use the returned `incarnation` as the single `X-EM-Incarnation` header on managed RPCs, participant changes, evictions, reconciliation and WebSocket upgrades. Each HTTP request resolves its room independently. A socket retains one room for its lifetime. IDs contain 1–128 ASCII letters, digits, underscores or hyphens. Case matters. Percent-encoded aliases are rejected.

Send subsequent changes to `POST /v0.3/rooms/review_A/state`. Omit `room` from the body and use the last receipt’s version. Choose a new operation ID for each change. Replay the same input to recover a lost receipt. A changed payload or stale version returns 409. A historical reply describes the original outcome.

| Action | Starting state | Result |
| --- | --- | --- |
| `suspend` | Active | Closes admission, interrupts waits, evicts sessions through the journal and stops the worker. |
| `resume` | Suspended | Rechecks the pair and opens admission for fresh sessions. |
| `archive` | Suspended | Requires drained work and deliveries. Returns an inventory seal over the stopped files. Retains history and receipts. |
| `reopen` | Archived | Verifies the seal and returns the unchanged archive to suspended state. |
| `delete` | Archived | Requires the exact `inventory` from the archive receipt. Commits a permanent ID tombstone before file reclamation. |

The store locks its root and owns `control/catalog.db`, generated lowercase directories under `slots/`, and their sibling manifests. Keep the catalog outside any room image. Managed remote metadata uses version 3. Standalone rooms retain metadata version 2. The broker schema is unchanged. To adopt a stopped standalone pair, use the local `import` method with provisioning authority. End sessions and settle the journal first. Import copies the pair under lock, issues a new incarnation, and leaves the source fenced with `restore_hold`. Keep that marker in place.

### Managed backup and recovery

Use `LocalRoomStore::open_with_recovery` with a dedicated local recovery credential, distinct from every room and server role. The standard constructor has no backup or restore authority. These controls are local to the embedder. The network listener remains loopback-only.

1. Call `backup(key, room, operation, version)` on an active room. Keep the receipt's `inventory` value as the backup ID. The room worker gates admission, checks the journal and copies both databases with SQLite online backup under one barrier. The store syncs and registers the image before releasing the barrier. A reader can keep an earlier WAL view. The backup reads the worker's current committed view.
2. Call `restore(key, room, operation, version, image)` on an active or suspended room. Use a fresh operation ID. To recover when the original pair is missing, stop the store and use `LocalRoomStore::restore_offline` with the surviving catalog and an `OfflineRestore` request. Keep any current credentials in the policy through this step. A retry with identical parameters returns the original receipt.
3. Restore closes the old worker, reserves a new incarnation, revokes previously configured room credentials and stages a separate slot. Startup rebuilds an interrupted installation from the registered image. The catalog publishes one verified pair in **suspended** state. A failed recovery keeps admission closed. Investigate the original error and preserve the catalog, images and slot files.
4. Reopen with newly issued room credentials after publication. A new administrator calls `recovery_items` with the new incarnation, reconciles each page offline, and returns that exact page to `acknowledge_recovery`. Repeat until the page is empty. Each page contains at most 64 references. A missing reference can represent an operation that had an external effect. Acknowledgement records the administrator's review and grants no execution authority.
5. Issue a separate versioned `resume` and refresh observer cursors. Reauthorize grants and open fresh sessions. Restore holds all live tasks as uncertain and questions as escalated, including untimed work. Pending deliveries are withdrawn. Earlier evidence remains historical. Inspect each held request again before deciding whether to close or retry it.

For managed retries, the evidence provider receives the current incarnation and the highest reserved attempt as `through_attempt`. Cover every earlier attempt, including possible activity beyond the snapshot. The deduplication key for a managed obligation is its original message ID in the room. A target must enforce that key across incarnations. For an absence proof, first exclude outstanding execution, including calls already dispatched by old workers. Keep the barrier through redispatch. Leave the default `DenyAll` policy in place when that guarantee is unavailable.

**Capacity and trust.** Protect the entire store root. The trusted catalog must survive rollback and remain under one writer. A coordinated rollback of the catalog and all trusted copies is outside this recovery model. Each database is limited to 512 MiB for backup. The worker checks a five-second copy budget between batches and before publication. This preview retains up to four registered images and sixteen restore generations per room. It retains prior slots and recovery receipts for offline review. Budget disk space for those copies even after the active slot is deleted.

From the first backup, the catalog tracks up to 65,536 work references per room, including live requests at the cut and later reservations. A failed send may consume a reservation. At capacity fresh sends return 429. Existing receipts, session stops, evictions, expiry and revocations have separate admission. This preview has no automatic image or recovery-index collection. Keep the original IDs when investigating an ambiguous result.

### Capacity and telemetry

The default limits allow 1,024 catalog names, 64 per owner, 16 resident workers, four per owner, two simultaneous loads and two maintenance slots. Startup fits the worker and socket budgets to the process descriptor limit. After 60 idle seconds a worker without leases, queued work, subscriptions or unexported events can unload. A one-use in-process ticket preserves its cursor. Actual restarts rotate observer epochs and reconcile possible live leases before readiness. Disconnected leases pin workers through grace. Retry a cold load after a 429 when capacity returns.

Managed listeners share up to 128 connections. Active room permits are capped at 32 per room and eight per account. The server reserves 64 MiB of message buffers overall and 8 MiB per room. Ordinary calls use a 256-call pool, 16 waits per room and token buckets of 128 calls per account per room and 2,048 globally per second. Session stops bypass the ordinary rate and call limits. The disk watermark defaults to 32 GiB with a 64 MiB reserve. The periodic measurement includes the catalog, archives, WAL and logs. Allow extra disk space for writes between samples.

Use the dedicated metrics credential with `GET /metrics`. JSON includes lifecycle totals, capacity, lease counts, audit backlog and process counters. The six latency buckets cover activation then drain, each at 0–10 ms, 11–100 ms and above 100 ms. An incomplete sample is identified explicitly. The asynchronous sink appends allowlisted events to `control/audit.jsonl` and retains four prior files, rotating at 4 MiB. Deduplicate repeated `event_id` values within a store after an interrupted acknowledgement. Reject incomplete final lines. The room outbox holds 8,192 events and the catalog holds 65,536. Ordinary admission slows before capacity so safety events have space. Rejection counters are aggregated separately and dropped telemetry is counted.

The [managed tests](src/tests/network/leases/journal/managed.rs) exercise these boundaries with disposable rooms. The independent [broker fault tests](src/tests/network/leases/journal/crashes.rs) continue to run under the same opt-in clock.

## Embedding a standalone durable room

Use `Room::open_durable(id, path, mode, tokens, members)`. Choose `OpenMode::CreateNew` in a trusted local parent with a new directory name. Choose `OpenMode::Resume` for the same room and original pair of files. Supply current credentials and policy on every startup. The embedding program owns revocation across restarts. Use `serve` and the local revocation methods described below.

The worker locks the directory, verifies the sibling `<directory>.activation` manifest and reconciles the [journal](src/leases/journal.sql) before readiness. Keep the manifest outside snapshots and give the worker exclusive access to both databases. A `restore_hold` file inside the directory, missing or mismatched identities, an unresolved write or unavailable storage prevents activation. Keep the endpoint offline or pass `Room::unavailable(id)` to `serve` to return 503. A new room requires a fresh path. A restored room must remain offline. In-place file rollback can evade file identity checks. Use managed recovery for R20.

### Embedding the original preview fixture

1. Provision a dedicated, disposable `em_broker::Broker`. Use the same opaque room ID for every agent project and history route. Register those routes in the fixture before startup. Keep the store separate from the local server. Supply only the fixture's live identity tuples.
2. Pass the broker, live set, `Authenticator` and `Authorizer` to `Room::start`. The included `Tokens` map takes digests of opaque bearer secrets. Bind each credential to its account, optional verified host and history name, read and send scopes, and expiration. Configure `Membership` separately with room roles and history owners. These are trusted, in-memory inputs.
3. Run `serve` with a loopback listener, a clone of the room handle, the embedding application's rustls provider, certificate chain and private key. Only TLS 1.3 is enabled. Use a native client with one Authorization header carrying a Bearer credential. Query strings and browser origins are refused on the room routes.
4. Use the local handle to revoke a credential or membership. Await the result before treating a revocation as effective. The room thread serializes policy changes with broker operations and signals waiting calls and sockets. Data already written to the network cannot be recalled. Dropping the serve future stops the listener and signals existing connections.

## Preview calls and transport

`GET /healthz` and `GET /readyz` expose no room data. `GET /v0.3/capabilities` reports enabled calls and limits. Use `POST /v0.3/rooms/{room}/rpc` or upgrade `GET /v0.3/rooms/{room}/ws`. Each text frame contains one [em/0.3 request](../../specs/02-protocol.md#methods). Use distinct correlation IDs for concurrent calls. Replies can arrive out of order.

| Methods | Required authority |
| --- | --- |
| `participants.list`, `messages.list`, `changes.wait` | Current membership and explicit account-level room read scope. Participant rows include only name, state, project and the operator's `you` flag. |
| `message.send` | Member or owner, send scope and the authenticated account's preconfigured history participant. The broker accepts only asks, informs and cancellation of that participant's own questions. |
| `client.receipt` | Same sender binding. Supply the message ID. An optional scope must match the bound name and exact project or room ID. |

Use a stable message ID when sending. Receipts return `stored` with the original message, `unsettled` while an admitted send could still commit, or `absent` when there is no matching send for this scope. A foreign message ID looks absent. Serialize sends across connections. Absence cannot rule out a future submission. Follow [cursor refresh order](../../specs/local-observers.md) on reconnect.

HTTP rejects bad credentials, denied authority, oversized requests, overload and unavailable storage with 401, 403, 413, 429 and 503 respectively. Admitted broker refusals retain their EM error object and HTTP 200. WebSockets use the same response envelopes. Revocation and host replacement invalidate the old connection.

## Limits and exclusions

- The standalone listener permits 32 connections. The room queue holds 64 jobs. Each socket has eight in-flight calls including queued responses. A revision watch keeps only the latest change. A stalled socket write has a five-second deadline.
- A request may contain up to 256 KiB across all fragments. Responses are bounded at 512 KiB. Message pages target 192 KiB and return whole messages. A larger individual message can travel alone if it fits. Use `more` and the returned sequence numbers to continue in the requested direction.
- Local pairing methods return `unknown_method`. Remote session control, delivery, task execution, operator decisions, unbounded request history, persistent ownership, lease recovery and cross-store operations are outside the original disposable fixture. The fixture live set stays fixed for the lifetime of a room. Use a fresh store per run.

## Durable participants and leases

The [lease tests](src/tests/network/leases.rs) use two temporary on-disk stores per room. The room worker owns the broker and a separate SQLite registry in `meta.db`. Only the broker writes `em.db`. The [cross-store interface](src/leases/lifecycle.rs) uses the [durable journal](src/leases/journal.rs) in public agent rooms. The disposable adapter remains confined to `cfg(test)` for comparison. The [fault tests](src/tests/network/leases/journal/crashes.rs) stop child processes at transaction boundaries and verify the reopened pair.

Run `cargo test --locked -p em-remote --features test-clock` for the full suite. The opt-in [clock scenarios](src/tests/network/leases/clock.rs) run in isolated child processes. They advance server elapsed time explicitly and synchronize on room jobs. The earlier stalled-reader test uses an actual socket write deadline.

### Replay and admission

Supply a stable `operation_id` (`op_` followed by 10–26 uppercase letters or digits) for participant registration, retirement, grants, session open, ref, state, end, eviction and operator decisions. With HTTPS, `Idempotency-Key` can carry that ID instead. If both appear they must match. Retry the original operation with the same ID and input, even after a disconnect. A replayed lease describes the original open. Check the current fence with a heartbeat before resuming. A 409 signals conflicting input, stale review or a proven unapplied operation (`not_applied`). An actor mismatch returns 403.

Client receipts persist for the room lifetime. The limits are 65,536 per room and 16,384 per account. Each of up to 256 live leases reserves capacity for a stop. At capacity, new work returns 429. Replay, stops and expiry remain available. Use ordinary EM message IDs for sends and the current debtor fence, attempt and finding key for `request.checked`.

### Participant and session rules

- Use a verified supervisor credential belonging to a room member or owner. Host scopes default to empty. At `POST /v0.3/rooms/{room}/participants`, register an agent or authorized history name with `action=register`, `name` and `mode`. Room owners with admin scope can retire drained participants. Retirement advances the reservation generation. The name stays reserved, including across restarts.
- The recipient owner sets `action=grants`, `name` and `allow_tasks_from` (up to 128 distinct cross-account sender names). The registry stores participant IDs. A recipient accepts same-owner agents by default. New grants apply on the recipient's next open. An explicit `tasks_from` at open can narrow the set. The effective list may contain up to 256 senders. Revocation applies to the next send, including delegation. Removing and re-adding a grant requires a new open.
- `session.open` returns `session_id`, `lease_id`, `lease_epoch` and the expiry in broker milliseconds. Supply all three identity fields in the RPC parameters for session updates, heartbeat, end, delivery, agent sends and findings. The worker checks the current credential, host, owner, participation mode, generation, deadline and broker binding. Sends and debtor-only findings also require send scope. The room owner with admin scope can evict an exact session via RPC or by posting `{}` to `/v0.3/rooms/{room}/sessions/{session_id}/evict`.
- At 20 seconds since heartbeat the session disconnects. Its inbox can still queue work. The host can renew or end it until expiry, normally 300 seconds. At expiry, end or eviction, attempts to renew return `denied` with reason `stale_epoch`. Known downtime grants surviving leases at least 20 seconds to reconnect. Unknown downtime or reboot ends all prior leases before readiness.
- On reconnect, renew the existing session only if the local worker is still alive. With room read scope, obtain a fresh `changes.wait` cursor before refreshing lists and re-arm with that cursor. Participant rows add only `remote` with owner, host, presence and advisory `can_task` for a bound sender. A new socket alone cannot renew authority.
- An online supervisor can page its own unresolved sender/debtor summaries using `requests.list` with the triple, `after` (start at zero) and `limit` (1–50). Follow `next` even on an empty page until it is null. The scan covers at most 256 sequence numbers per call. Delivery claims keep the broker's five-second window and late confirmation rules. Delivery and acceptance time budgets use `left_ms`.
- `POST /v0.3/rooms/{room}/reconciliation` accepts late evidence from the prior supervisor for a terminal session with a matching unreleased claim. Supply `session_id`, `operation_id`, `obligation_id` (original message ID), current `attempt` and a nonblank `note` of at most 4,000 Unicode characters without NUL. The limits are 16 notes per obligation and 256 per room across restarts. Excess returns HTTP 429. The body `operation_id` identifies the external action. Send a separate, distinct `Idempotency-Key` header for the append itself. Replaying that header and body returns the original note ID. Recording evidence changes no finding, attempt or lease.

### Operator review

Implement `Authenticator::operator_subject` for a dedicated read-enabled operator credential belonging to the debtor's account. A room owner also needs explicit `Authorizer::room_owner_may_decide` delegation to decide for other accounts. Increment `decision_revision` when policy changes. Keep operator credentials separate from host, history and admin credentials.

Call `request.inspect` with `id` and follow `next` using `after` and the returned `snapshot`. Review the current attempt, findings total and late evidence. Send `id`, `attempt`, `findings` (the full `findings_total`), `snapshot` and a fresh `operation_id` to `request.close` or `request.retry`. Refresh on a stale snapshot. A close does not establish the outcome of an external action.

`Room::open_durable` uses `DenyAll` for retry evidence. To enable retry, use `Room::with_evidence` with a trusted local `EvidencePolicy`. The `proof` parameter references evidence that the provider verifies against the reviewed request before and after journal preparation. The provider must guarantee target deduplication or keep outstanding execution excluded through redispatch after an authoritative absence check. See the [operator contract](../../specs/remote-servers.md#operator-decisions-in-the-durable-profile).

`decision_audit` joins to `operations` by sequence number for durable outcomes. The local handle's `recent_events()` also exposes up to 256 redacted worker events since activation. No public audit endpoint is enabled.
