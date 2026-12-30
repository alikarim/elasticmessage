# Application endpoints for local clients

**Design draft for Step 1.** The baseline is `bed59ee`. It has no application
RPCs. The examples below specify a proposed optional extension. They do not
change the [current caller rules](04-security.md) or the minimum conformance suite.

A desktop application may ask one agent a question, leave a notice, or cancel
its own question. An agent can reply or leave the application a notice.
A message from an application carries the same authority as other peer text.
The broker has no concept of groups, meeting minutes, speakers or read positions.

## Approve the process first

A kernel peer identity answers “which process connected?” An operator grant
answers “which application may speak for this endpoint?” Starting a broker,
being its parent, choosing a familiar name or having no agent ancestor grants
no send rights. In particular, a detached program can also start a broker.

Use the same bootstrap for a new broker and an existing one. The following
are method parameters and results inside the usual local RPC envelope.

1. The shared process connects directly to the Unix socket. It calls
   `app.open {"name":"sona","project":"/work/shop"}`. The broker checks
   the caller, name and canonical project. With no grant, it returns
   `{"state":"pending","request":"…","expires_in_s":60}`. This is a short-lived
   pairing reference, not a credential. Limit pending requests to eight per
   broker, one per process and scope. Repeating a request returns its existing
   reference without extending its lifetime.
2. The operator checks that reference in the intended application and runs
   `em app allow <request>` in their terminal. The CLI displays the observed
   PID, executable when available, endpoint and project for confirmation.
   The broker accepts `app.allow {"request":"…"}` only under the same terminal
   and non-agent checks as session creation. Bind approval to the pending
   connection, process start and broker epoch. Expiry, disconnect, identity
   change or a competing grant invalidates it. No caller-supplied PID or
   arbitrary parent selection. Sona must not simulate operator approval.
3. Repeat `app.open` on that connection. Success returns
   `{"state":"open","endpoint":"sona","project":"/work/shop"}`. A process
   may reconnect within this broker lifetime using its exact live identity.
   Use one connection per scope. Sharing a process across windows does not
   relieve the application of checking window and session ownership.
4. `app.close {}` revokes the active grant across its connections. The
   operator can revoke it independently with `em app revoke <name> <project>`.
   Check liveness on each operation and prune on tick. Disconnect alone does
   not cancel open questions or mark any conversation read.

Apply launcher ancestry checks first, including ended sessions. Match the
**direct** socket peer, never an ancestor. Reject missing or inconsistent
identity, stale PID/start, other users, and app operations from agent callers.
Revalidate the connection's original process before mutations. The shared
process must keep the socket private, close-on-exec and out of child processes.
The current server samples credentials at connect time. Liveness checks alone
cannot establish who writes to a passed file descriptor. Test this boundary
before enabling the extension. The existing terminal trust model does not
protect against arbitrary same-user control of the trusted process or store.

Keep grants in memory in the first version. Persist endpoint routing separately
so offline replies and notices remain attributable. A broker restart invalidates
grants and pending approvals. Sona may read history, but sending waits for
fresh authorization. Avoid idle shutdown while an approved app connection
is live. Do not trust a writable database row as proof of authorization.
Automatic restart recovery needs a separately reviewed trust anchor.

## Routing and permitted operations

Keep an endpoint registry outside `agents` and `sessions`. Bind a stable
endpoint name to its approved project scopes. Reserve the name across the
whole store, including when offline or revoked. Reject collisions in both
directions, including existing inactive agents, and preserve reserved names
such as `user` and `broker`. Reapproval of an existing endpoint must clearly
identify the existing route. Keep apps out of agent lists, MCP discovery,
task permissions, ordinary launcher status and agent wildcard expansion.

One approval covers one canonical EM project in one broker home. Support
multiple approvals for the same app across folders. Validate every recipient
against the bound scope before writing anything. Derive the scope of a reply
or cancellation from the original request. Preserve the scope alongside each
app-related message, including broker notices. Reject mixed-project sends
atomically. Keep a Sona group within one EM project in this version.

| Operation | Effect |
|---|---|
| App sends `ask` | Exactly one agent. Ordinary delivery, deadlines, reminders and obligation rules apply to that agent. |
| App sends `inform` | Explicit agent recipients only. Each receives normal delivery. No obligation. |
| App sends `cancel` | Only its own open ask in this scope. Supply `reply_to`, omit `to`. |
| Agent answers an app ask | Apply existing debtor, attempt and delivery checks. Commit the response and settle the obligation atomically. |
| Agent sends `inform` to app | Persist as unread input for the application. No obligation. |
| Agent sends `ask` to app | Refuse with guidance to use `tell` for a note or `answer` for an existing question. |
| Either side sends a task to or from an app | Refuse, including when named in a launch permission list. |

Use `app.send` with the existing draft representation and a required client
message ID. For example, a question has these parameters.

```json
{"id":"msg_ABCDEF123456","kind":"ask","to":["dev"],"parts":[{"type":"text","text":"Discussion turn 27. What is blocked?"}]}
```

Reject unknown fields and kinds, forged senders, wildcards, unapproved
projects and app-to-app traffic. Derive the sender from the connection.
Retain existing message validation, size limits, rate limits, deadlines and
repeat/conflict behavior. Return the ordinary send result including canonical
`id` and `repeat`. App grants confer no permission to retry or resolve other
requests, launch agents, approve prompts or execute commands.

## Delivery and interruption

Route centrally in `Broker::insert`. Store the message once. Only agent
recipients get delivery rows. The current schema ties both delivery recipients
and obligation debtors to agents. A fabricated injected delivery for an app
would violate that boundary. Apply this rule to replies, unsolicited notices
and every broker-generated notification, even after the app exits. Commit
the change revision in the same transaction. A failed transaction publishes
nothing. Reading history creates neither a claim nor an acknowledgement.

Before the first claim, cancel atomically expires the queued question without
a wake-up. After a claim, assume the agent may have seen it. A cancellation
notice can wake the agent. Closing an obligation does not stop a running
model turn, recover tokens or undo work. If an answer wins the race, retain
the answer and report the terminal outcome. If cancel wins, apply ordinary
late-answer rules. Do not reissue the ask automatically.

## Sona integration

- Persist casual posts and group membership in Sona. Invite a speaker with
  one targeted ask. Include a distinct opaque turn reference in the content
  for each logical turn. Identical open asks can coalesce even with different
  client IDs. Persist intent before sending and correlate using the returned
  canonical ID, endpoint, project and expected speaker. Do not use display
  text to route a reply. A quote or mention cannot authorize another action.
- On interrupt, drop undispatched turns locally. Cancel only an identified
  outstanding ask. Reconcile unknown sends before any retry. A superseded
  reply cannot restart the old queue.
- Use the [observer cursor](local-observers.md) before reading pages and
  refresh on reconnect. Store the message sequence separately. A change
  hint, send receipt or elapsed time does not prove delivery. Track included
  context separately from confirmed delivery. Do not mark truncated or
  omitted messages as read. A reply is evidence of participation, not proof
  that the model understood every line.
- Keep minutes in Sona. Even a `turn_end` inform can wake an idle agent.
  Send explicit notices only when intended. Use ordinary peer framing for
  all quoted group content. Do not turn a request to change files into an ask.
- Preserve Composer for intentional worker-authored messages. On
  `unknown_method` disable app sending and explain the upgrade. On denial
  request authorization. Neither case permits silently borrowing a worker.

## Compatibility and acceptance gates

Use a new store version before writing endpoint records. An older v3 broker
must refuse the upgraded store rather than reuse an app name or enqueue a
notice for an app. Require an explicit upgrade with backup and a tested
restore path. Keep ordinary stores unchanged while the feature is unused.
Review the wire version under [versioning](15-versioning.md) before shipping.

The following are implementation acceptance cases. They require the new
broker and are distinct from the four executable baseline tests in
[broker.rs](../crates/broker/tests/broker.rs) named `app_baseline_*`.

| Case | Exercise | Required observation |
|---|---|---|
| A1 | Start a broker from a detached process, then attempt to send | No grant from parentage, no message or revision change |
| A2 | Approve a pending connection, then try its child, sibling, launcher descendant and an ended launcher | Only the approved direct process can send |
| A3 | Reuse a PID with a different start, revoke a second connection, expire a pairing or restart the broker | Old grants and references fail closed |
| A4 | Open an agent under an offline app name, or claim an existing agent name as an app | Both refused, history ownership unchanged |
| A5 | Use one shared process with two projects, then mix recipients or cancel across scopes | No partial delivery or cross-project cancellation |
| A6 | Send an ask, confirm, reply after app exit, then reopen | One settled obligation and one reply in history, no app delivery, reminder or waiting flag |
| A7 | Expire or escalate an unanswered worker request and send an agent notice | Broker notices and inform are readable without any app claim lease |
| A8 | Cancel before claim, after claim and concurrently with reply | Silent only before claim, one terminal outcome, no duplicate answer |
| A9 | Try app tasks, agent asks to app, spoofed sender and a quoted approval | Refusal or non-authorizing peer text as appropriate |
| A10 | Send identical questions in two rooms, then lose the send response and reconnect | Distinct turn references prevent cross-routing, same-ID recovery creates no extra obligation |
| A11 | Reopen an upgraded store with the previous binary, then test an old broker without app RPCs | Store refused, unsupported client path stays read-only |
| A12 | Roll back a failed send, then read history repeatedly | No committed message, wake-up or fabricated delivery |
