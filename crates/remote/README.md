# Single-room transport preview

This library exercises [Stage 6.2](../../specs/remote-servers.md#12-phased-implementation-sequence-inside-elasticmessage) on loopback. It accepts one dedicated broker with preconfigured test participants. The default CLI is unchanged. The `remote` feature on `em` opts into the build dependency. It adds no command, listener or background service.

## Run the tests

```sh
cargo test --locked -p em-remote
cargo check --locked -p em --features remote
```

The [network tests](src/tests/network.rs) use the local `openssl` command to create a temporary localhost certificate. Each test server binds a loopback port chosen by the OS. The client trusts the test certificate and verifies the hostname. The question-and-reply test sends over HTTPS, observes the reply over WSS and recovers the receipt after reconnecting. Its worker receives and replies directly through the test fixture.

## Embedding boundary

1. Provision a dedicated, disposable `em_broker::Broker`. Use the same opaque room ID for every agent project and history route. Register those routes in the fixture before startup. Keep the store separate from the local server. Supply only the fixture's live identity tuples.
2. Pass the broker, live set, `Authenticator` and `Authorizer` to `Room::start`. The included `Tokens` map takes digests of opaque bearer secrets. Bind each credential to its account, optional verified host and history name, read and send scopes, and expiration. Configure `Membership` separately with room roles and history owners. These are trusted, in-memory inputs.
3. Run `serve` with a loopback listener, a clone of the room handle, the embedding application's rustls provider, certificate chain and private key. Only TLS 1.3 is enabled. Use a native client with one Authorization header carrying a Bearer credential. Query strings and browser origins are refused on the room routes.
4. Use the local handle to revoke a credential or membership. Await the result before treating a revocation as effective. The room thread serializes policy changes with broker operations and signals waiting calls and sockets. Data already written to the network cannot be recalled. Dropping the serve future stops the listener and signals existing connections.

## Supported calls

`GET /healthz` and `GET /readyz` expose no room data. `GET /v0.3/capabilities` reports enabled calls and limits. Use `POST /v0.3/rooms/{room}/rpc` or upgrade `GET /v0.3/rooms/{room}/ws`. Each text frame contains one [em/0.3 request](../../specs/02-protocol.md#methods). Use distinct correlation IDs for concurrent calls. Replies can arrive out of order.

| Methods | Required authority |
| --- | --- |
| `participants.list`, `messages.list`, `changes.wait` | Current membership and explicit account-level room read scope. Participant rows include only name, state, project and the operator's `you` flag. |
| `message.send` | Member or owner, send scope and the authenticated account's preconfigured history participant. The broker accepts only asks, informs and cancellation of that participant's own questions. |
| `client.receipt` | Same sender binding. Supply the message ID. An optional scope must match the bound name and exact project or room ID. |

Use a stable message ID when sending. Receipts return `stored` with the original message, `unsettled` while an admitted send could still commit, or `absent` when there is no matching send for this scope. A foreign message ID looks absent. Serialize sends across connections. Absence cannot rule out a future submission. Follow [cursor refresh order](../../specs/local-observers.md) on reconnect.

HTTP rejects bad credentials, denied authority, oversized requests, overload and unavailable storage with 401, 403, 413, 429 and 503 respectively. Admitted broker refusals retain their EM error object and HTTP 200. WebSockets use the same response envelopes. Revocation and host replacement invalidate the old connection.

## Limits and exclusions

- The listener permits 32 connections. The room queue holds 64 jobs. Each socket has eight in-flight calls including queued responses. A revision watch keeps only the latest change. A stalled socket write has a five-second deadline.
- A request may contain up to 256 KiB across all fragments. Responses are bounded at 512 KiB. Message pages target 192 KiB and return whole messages. A larger individual message can travel alone if it fits. Use `more` and the returned sequence numbers to continue in the requested direction.
- Local pairing methods return `unknown_method`. Remote session control, delivery, task execution, operator decisions, unbounded request history, persistent ownership, lease recovery and cross-store operations are outside this preview. The fixture live set stays fixed for the lifetime of a room. Use a fresh store per run.
- The tests exercise R09, R17 and the relevant denials from R10 and R18. Pending delivery, crash recovery and full remote conformance remain open.

## Stage 6.3 lease fixtures

The [lease tests](src/tests/network/leases.rs) use two temporary on-disk stores per room. The room worker owns the broker and a separate SQLite registry in `meta.db`. Only the broker writes `em.db`. The [cross-store interface](src/leases/lifecycle.rs) has a single disposable implementation under `cfg(test)`. A partial write requires discarding the pair. The public constructor still offers only the preview described above. Reusable agent rooms need the Stage 6.4 crash journal and operation replay.

Run `cargo test --locked -p em-remote --features test-clock` for the full suite. The opt-in [clock scenarios](src/tests/network/leases/clock.rs) run in isolated child processes. They advance server elapsed time explicitly and synchronize on room jobs. The earlier stalled-reader test uses an actual socket write deadline.

### Participant and session rules in the fixtures

- Use a verified supervisor credential belonging to a room member or owner. Host scopes default to empty. At `POST /v0.3/rooms/{room}/participants`, register an agent or authorized history name with `action=register`, `name` and `mode`. Room owners with admin scope can retire drained participants. Retirement advances the reservation generation. The name stays reserved, including across restarts.
- The recipient owner sets `action=grants`, `name` and `allow_tasks_from` (a list of cross-account sender names). The registry stores participant IDs. A recipient accepts same-owner agents by default. New grants apply on the recipient's next open. An explicit `tasks_from` at open can narrow the set. Revocation applies to the next send, including delegation. Removing and re-adding a grant requires a new open.
- `session.open` returns `session_id`, `lease_id`, `lease_epoch` and the expiry in broker milliseconds. Supply all three identity fields in the RPC parameters for session updates, heartbeat, end, delivery, agent sends and findings. The worker checks the current credential, host, owner, participation mode, generation, deadline and broker binding. Sends and debtor-only findings also require send scope. The room owner with admin scope can evict an exact session via RPC or by posting `{}` to `/v0.3/rooms/{room}/sessions/{session_id}/evict`.
- At 20 seconds since heartbeat the session disconnects. Its inbox can still queue work. The host can renew or end it until expiry, normally 300 seconds. At expiry, end or eviction, attempts to renew return `denied` with reason `stale_epoch`. Known downtime grants surviving leases at least 20 seconds to reconnect. Unknown downtime or reboot ends all prior leases before readiness.
- On reconnect, renew the existing session only if the local worker is still alive. With room read scope, obtain a fresh `changes.wait` cursor before refreshing lists and re-arm with that cursor. Participant rows add only `remote` with owner, host, presence and advisory `can_task` for a bound sender. A new socket alone cannot renew authority.
- An online supervisor can page its own unresolved sender/debtor summaries using `requests.list` with the triple, `after` (start at zero) and `limit` (1–50). Follow `next` even on an empty page until it is null. The scan covers at most 256 sequence numbers per call. Delivery claims keep the broker's five-second window and late confirmation rules. Delivery and acceptance time budgets use `left_ms`.
- `POST /v0.3/rooms/{room}/reconciliation` accepts late evidence from the prior supervisor for a terminal session with a matching unreleased claim. Supply `session_id`, `operation_id`, `obligation_id` (original message ID), current `attempt` and a nonblank `note` of at most 4,000 Unicode characters without NUL. The limits are 16 notes per obligation and 256 per room across restarts. Excess returns HTTP 429. The operation ID is context only. Recording evidence changes no finding, attempt or lease. Operator retry, closure and unpaged request history remain disabled.
