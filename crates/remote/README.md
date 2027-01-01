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
