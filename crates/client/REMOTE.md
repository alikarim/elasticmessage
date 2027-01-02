# Connecting to a managed room

The optional client can observe a room, send information, ask a question, cancel its own question and recover a send after a lost reply. The [managed server](../remote/README.md) runs separately. This client does not register participants, run agents, renew leases, retry tasks or make operator decisions.

## Build

Install a C compiler and CMake for the opt-in client build on macOS or Linux. Use the locked native AWS-LC provider. The local CLI build keeps its existing dependency graph and has no CMake requirement.

```sh
cargo build --locked --release -p em --features remote-client
python3 scripts/notices.py --remote-client > client-notices.txt
```

Use `em connect --help` or `em --server --help` for remote commands. The separate `remote` feature includes the server library. The client feature alone does not include it.

## Provision a profile

Obtain the HTTPS origin, a DER trust anchor, exact case-sensitive room ID, current incarnation and a dedicated room bearer from the operator. The operator must register a history name and authorize the account to send under it. An agent recipient needs a broker route, established when its session opens. A read-only observer needs room read permission.

For example, replace the example port, room, incarnation and CA path with the provisioned values.

```sh
em connect desk --url https://localhost:9443 --room review_A \
  --incarnation inc_123456789ABC --ca /trusted/room-ca.der --mode observer
em --server desk status --json
em --server desk watch

em connect inbox --url https://localhost:9443 --room review_A \
  --incarnation inc_123456789ABC --ca /trusted/room-ca.der --mode history --name reader
em --server inbox inform worker "The review window is open"
em --server inbox ask worker "When is the build ready?"
em --server inbox cancel msg_123456789ABC
```

Use the ID returned by `ask` for cancellation. The broker may return the original ID of an identical open question or repeated cancellation. A send-only history credential can check its own receipts. It cannot list the room or watch activity. Use a dedicated host identity for a watcher if the credential carries a host binding. A new WebSocket for the same account, host and room can replace an older socket.

### Credentials and trust

Each invocation allows 60 seconds to read the bearer from the controlling terminal with echo disabled. For unattended input append `--credential-fd N` with an inherited pipe descriptor numbered 3 or higher. The producer writes 1–4,096 graphic ASCII bytes excluding comma, optionally one LF, then closes the pipe. Pass only the descriptor number. Keep credentials out of command lines, environment variables, message bodies and shell history. Message text is an ordinary argument and can be visible to local processes.

Profiles and journals live in `~/.em-remote/` under a trusted HOME. Use a new alias for changed trust, credentials or incarnation. The saved binding includes a comparison digest of the high-entropy credential. The bearer is not saved. Pending drafts contain private message text on disk. Guard this directory and its backups. SQLite files and process memory are within the local account's trust boundary.

- Use canonical HTTPS origins with an explicit port. Use lowercase ASCII hostnames, IPv4 or bracketed IPv6. The default accepts localhost and loopback literals. `--allow-remote` permits a separately provisioned non-loopback endpoint. Resolution and destination checks repeat on every new connection. Mixed loopback and non-loopback destinations are refused.
- HTTPS and WSS use TLS 1.3 with the supplied trust anchor and server name. `--leaf-sha256 HEX` additionally requires the SHA-256 digest of the leaf certificate's DER encoding. An expired, untrusted or misnamed certificate still fails. There is no system root fallback, HTTP redirect, environment proxy, early data or unverified mode.
- The reference listener remains loopback-only. The non-loopback client path has local address-policy tests. Qualification against a second host is pending. A proxy that terminates TLS has access to the bearer.
- Room requests and upgrades bind the original incarnation. A restore requires new provisioning after operator review and resume. Keep old evidence separate. A denied request cannot authorize a binding change.

## Recovery and observation

```sh
em --server inbox pending
em --server inbox receipt msg_123456789ABC
em --server inbox recover msg_123456789ABC
```

If a send loses its reply, check `pending` before issuing another command. It works offline with the profile credential. Use the listed local ID. `receipt` is a read. **`recover` can transmit the original message**. It does not allocate a new ID.

| Phase | Recovery |
|---|---|
| Prepared | The canonical draft has been committed. Recovery can perform the first send. |
| MayHaveSent | Check the sender's scoped receipt. A stored message must match the intended content. An unsettled send waits for a later check. Absence permits resending only the same ID and draft. |
| Recorded | Return the saved outcome. The journal discards the draft and retains up to 4,096 recent compact outcomes. Older server receipts can still be queried. |

Only one outstanding logical send is admitted per binding. Aliases sharing the binding share the journal and exclusive writer lock. A refusal while recovering an ambiguous send can require operator inspection. Preserve unresolved rows during conflicts, capacity errors or storage failures. A receipt describes message storage. It does not prove an external action occurred.

`status --json` uses format `remote/1`. It includes pending sends, the number of messages scanned and the last 20 messages when readable. A scan obtains a fresh cursor, pages through all messages, then checks the cursor again. After three unstable scans or a timeout the command reports an incomplete refresh. The SDK also pages fenced request summaries, including empty intermediate pages. Observer and history commands do not request agent-only summaries.

`watch` emits JSON snapshots. It permits five transient reconnects with increasing delay and a full resync. Policy closure and authentication errors stop the watcher. The response bound is 512 KiB per assembled message and the request bound is 256 KiB. Up to six ordinary calls share a socket. Outstanding request data is limited to 2 MiB with at most 64 queued calls. The client's one-shot commands use HTTPS.

## Local verification

```sh
cargo test --locked -p em-client --features remote-client
cargo test --locked -p em --features remote-client --bin em --test packages
cargo test --locked -p em --features remote,remote-client --test remote_client
```

The integration fixture uses Python 3, OpenSSL, a temporary CA, a disposable managed store and synthetic credentials. It includes negative TLS cases, a lost reply after commit and checks on the live SQLite sidecars. No public server or live agent is required.
