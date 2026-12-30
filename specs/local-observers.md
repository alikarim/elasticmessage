# Optional local change notifications

An operator (the same reader as for `messages.list`, including a detached UI)
can call `changes.wait` with `{}` to obtain a cursor before reading the
participant and request lists and any message pages. A response looks like
`{"epoch":"epoch_4FNA8GM9PEWR","rev":42,"changed":true,"reach":true}`. Pass both fields back
as `{"epoch":"epoch_4FNA8GM9PEWR","after_rev":42,"seconds":20}`. The default
wait is 20 seconds, capped at 30. Zero checks immediately. A missing cursor,
a different broker epoch or a different revision returns immediately with
`changed:true`. An unchanged timeout returns the same cursor and `changed:false`.

This is a hint. It gives no authority, claims no delivery and contains no
message or participant data. Revisions need only increase within one epoch.
Several changes may coalesce. Session state, messages, delivery state and
obligation changes advance the revision. Reads, clock checkpoints and rolled
back changes do not. Use the returned cursor **before** refreshing the lists
and reuse it for the next wait. Changes during refresh then cause another
wake. On reconnect read a fresh cursor and refresh even if the number matches.
Keep the message sequence separately. This does not replay intermediate states.

Use a dedicated connection with a timeout longer than the requested wait.
The reference broker allows eight blocked observers within its connection
budget. On `rate_limited`, back off and poll. On `unknown_method` (-32601),
use ordinary polling for that connection. The extension is optional in em/0.3.

## Watch a session

For a working example, run `python3 skills/elastic-message/scripts/observer.py` from the repository root with the broker's `EM_HOME`. The [observer](../skills/elastic-message/scripts/observer.py) prints a snapshot and reports subsequent changes to the displayed fields. Add `--once` to read a single snapshot. The example reads no conversation history and omits routes and message text from its output.

Use the [broker socket](02-protocol.md#methods) from an operator process. A detached reader can observe changes. Registering a launch still requires a person at a terminal.

1. Call `changes.wait` with `{}` and save the returned epoch and revision.
2. Read `participants.list`, `requests.list` and any new messages. Use `include_reach` only if the broker advertised `reach`.
3. Wait with the saved epoch and revision. On timeout, wait again. On a change, save the returned cursor **before** refreshing the lists. One refresh covers a burst of changes.
4. On disconnect, reconnect and start at step 1. Recheck unresolved requests even if the old revision number matches.

For example, after reading revision 42, send this line with the epoch the broker actually returned.

```json
{"v":"em/0.3","id":"watch-1","method":"changes.wait","params":{"epoch":"epoch_4FNA8GM9PEWR","after_rev":42,"seconds":20}}
```

A participant waiting for its own deliveries uses `delivery.wait`. An observer cannot take a delivery through `changes.wait`.

## Reach

The reference broker advertises `"reach":true` in its change cursor. Probe
before registration. Earlier brokers can silently ignore an unfamiliar field.
The person can register a route on the participant's existing launch.

```sh
em run claude --name reviewer --reach '{"via":"sona","target":"agent-42","resume":true}'
```

This is an example of advisory data. It does not install a handler. The
optional `session.open` field `reach` takes exactly these fields. The required
`via` matches `[a-z][a-z0-9._-]{0,31}`. The required `target` is a nonblank
opaque identifier up to 256 UTF-8 bytes without controls, directional controls
or line separators. Optional `resume` is a boolean preference. The compact
object is limited to 512 bytes. Do not put credentials or commands in it.
The route is stored locally in plaintext. An unsuccessful launch transaction
does not replace it. It survives disconnect and broker restart. A new session
replaces it or clears it on omission.

Operators request `participants.list` with `{"include_reach":true}` to see
registered routes and a `delivery_waiting` boolean on offline rows. This flag
means queued or claimed items exist, including notices. It does not guarantee
immediate eligibility or authorize delivery. Agent callers see neither field.
New tasks still require a live authorized recipient. A missing or stale
route leaves ordinary recovery intact.

Supervisors should resolve known identifiers against a trusted local registry.
Treat descriptors as untrusted. The broker does not dial, execute or restart
anything. A wake is not consent to retry, close or repeat interrupted work.
The supervisor must recheck current state, permissions and launch identity.
