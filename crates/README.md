# The reference implementation

A broker, adapters for four coding hosts, local and server models, and other programs that use MCP servers, and a command-line client application, written in Rust for macOS and Linux. The [protocol](../specs/02-protocol.md) does not depend on anything here.

## Try it

You need Rust, and both agent programs of this example installed and signed in. Live sessions use your provider accounts.

**Build once** from the repository root.

```sh
cargo build --locked --release -p em
```

**Terminal 1**: start Claude Code.

```sh
./target/release/em run claude --name dev
```

**Terminal 2**: start Codex from the same directory.

```sh
./target/release/em run codex --name reviewer
```

In Claude Code, try this prompt.

> Ask reviewer which crates are listed in the root Cargo.toml.

**Terminal 3 (optional)**: see which agents are running and who owes a reply.

```sh
./target/release/em status
```

By default, agents can exchange questions and notes. To let one give tasks to another, use [`--tasks-from`](../specs/05-interfaces.md) when starting the receiving agent. Give it each time you start that agent: a task still waiting from an agent you leave out comes to you instead.

To tell an agent what its work is for, write it into a file in a folder where no agent can write, and name the file with [`--brief`](../specs/05-interfaces.md#what-an-agent-is-there-for). It goes from you to that agent; no other agent can send it.

Briefs and one-shot updates use the first 3,000 characters by default. Set `EM_EXTENDED_BRIEF=1` on the launch command to raise that limit to 12,000.

A [local supervisor](../specs/local-observers.md) can wait for changes with `changes.wait`. Pass `--reach` when launching a participant if the supervisor needs a routing hint. The supervisor interprets the identifier. The broker stores it in plaintext and makes no outbound calls.

`em run claude` is a command of the client application, not of the protocol. It starts Claude Code with its adapter; from then on the adapter talks to the broker itself. Another application may start agents in its own way.

The SDK has [persistent connections and paired sessions](../specs/client-participants.md#using-the-rust-client) for programs that need to send under their own name. A one-shot call uses a fresh socket.

## Packages

| Package | Holds | Uses |
|---|---|---|
| [`em-protocol`](protocol/src/lib.rs) | Messages, checks, hash, refusal reasons, error numbers, version | nothing of ours |
| [`em-clock`](clock/src/lib.rs) | Where the local server and the client read the time | nothing of ours |
| [`em-peer`](peer/src/lib.rs) | Which program is calling, as the system says | nothing of ours |
| [`em-broker`](broker/src/broker.rs) | Delivery, obligations, recovery and the SQLite store | protocol |
| [`em-server`](server/src/lib.rs) | Local Unix socket, process identity, client approvals, clock and change notifications | broker, clock, peer, protocol |
| [`em-remote`](remote/README.md) | Single-room loopback HTTPS and WebSocket preview | broker, clock, protocol |
| [`em-client`](client/src/lib.rs) | The client SDK: calls, waiting, sessions, starting a broker, what an adapter offers | protocol, clock |
| [`em-tools`](tools/src/lib.rs) | The tools an agent calls, over MCP | protocol, client |
| [`em-adapter-agy`](adapter-agy/src/lib.rs) | Antigravity CLI (`agy`) | client |
| [`em-adapter-claude`](adapter-claude/src/lib.rs) | Claude Code | client |
| [`em-adapter-codex`](adapter-codex/src/lib.rs) | Codex | client |
| [`em-adapter-pi`](adapter-pi/src/lib.rs) | Pi | client |
| [`em-adapter-model`](adapter-model/src/lib.rs) | Local Model (`model`) or OpenAI-compatible endpoint (`server`), using a companion `model-agent.mjs` beside em and Node on PATH | client |
| [`em-adapter-mcp`](adapter-mcp/src/lib.rs) | Any program that uses MCP servers | client, tools, peer |
| [`em`](em/src/main.rs) | The command-line app, and the one executable with all parts inside | server, client, peer, tools and the six adapters, with remote as an opt-in build feature |
| [`em-interop`](interop/src/main.rs) | The test of translations between protocols | protocol |

The local server and the remote preview each call `em-broker` directly. Each server authenticates the caller, reads the clock and passes both to the broker. The broker records changes in the same transaction as the work. The server handles the connections waiting for those changes.

The command, client SDK and adapters talk to the server through the protocol. [A test](em/tests/packages.rs) checks those package boundaries against Cargo and checks that the shared packages name no product.

The app tells the SDK which command starts a broker, and tells the adapters which commands their hosts call back. That is why one executable can hold all parts although none of them knows it.

**Setting the computer's clock changes no lease, no limit and no life of a request.** The broker counts the time that has passed, also asleep, and keeps a checkpoint of it, so this holds when the broker stops and starts. People read the time of day: `created_at` and the history of a request show what the clock said, so they can jump. Their order is that of the store.

**A restart of the computer leaves a doubt.** What has passed since the restart counts. How long the computer was off, only the time of day can say:

- If the clock was behind the broker's time, or was set back meanwhile, what is open can live longer. The time that can be missed runs from the last checkpoint, at most a minute before the broker stopped, until the computer started again. A broker that stopped long before the computer makes it long.
- If the clock was set forward while the computer was off, that looks like time off, and things end early.
- If the system does not name its starts, a restart is certain only when the time since the start is less than before. Otherwise only the difference counts, so time off can be missed. macOS and Linux name them.
- A store without a checkpoint, from before this, begins with the time of day or its latest moment, whichever is later.

**The time can be set in a test build only.** With the feature `test-clock` the time of day and the time that has passed come from a file, each on its own. [The tests](em/tests/clock.rs) play sleep, a restart and a clock that was set back with the real programs. The ordinary program has no such setting; a test looks for it. With the feature, Cargo refuses a profile made from `release` and any optimisation that the profile or `RUSTFLAGS` asks for. This guards against a mistake, not against intent: it does not see what a wrapper around the compiler or a file of arguments adds, a build without optimisation can have the feature, and whoever changes the source can do anything. **Do not hand out a program built with it.**

**What other programs rely on** is written down in [relied-on.txt](em/tests/relied-on.txt): the commands, their output, and what the agents are started with. A change there is made on purpose or not at all.

## Add an adapter

In Rust: implement [`Adapter`](client/src/adapter.rs) in a package of its own and add it to the list in `em`. In any other language: use [the protocol](../specs/02-protocol.md#methods); nothing here is needed.

## Long messages

A host may show the model less than it was handed, and say so to nobody. An adapter has to know its host's limits; the protocol and the broker do not.

| | Whole up to | What the adapter does above that |
|---|---|---|
| Claude Code, hook text | 10,000 characters, counted as UTF-16: most emoji are two | Gives a signal without the peer's words; the agent reads with `inbox` |
| Claude Code, tool result | 25,000 tokens, 50,000 characters | `inbox` gives parts of at most 24,000 bytes |
| Codex, turn | No limit found | – |
| Codex, tool result | 10,000 tokens | `inbox` gives parts of at most 9,000 bytes |
| Antigravity CLI (`agy`), hook text | Conservative 10,000 UTF-16 code units | Gives a signal without the peer's words; the agent reads with `inbox` |
| Antigravity CLI (`agy`), tool result | 25,000 tokens | `inbox` gives parts of at most 24,000 bytes |
| Pi, custom message | No limit found | – |
| Pi, MCP tool result | 20 KB | `inbox` gives parts of at most 19,000 bytes |

A token is at least one byte, so a part fits however the text is made up. Bytes are counted as they stand in JSON.

**A part is not the whole.** The delivery is confirmed after the last part, and after the host has it. Until then, [the SDK](client/src/held.rs) keeps the text and its claim in a file that only its owner can read:

- `inbox` gives the kept text at once. Taking it again would find nothing, because the claim is still held.
- Once the claim is over, `inbox` takes the message again.
- While something is kept, hooks claim nothing, so using tools costs no attempt. The agent is told once while it works and once before it rests.
- A new session, a cleared conversation or a shortened one starts with the first part.
- An agent that never reads it: the claim runs out, and after 5 attempts the sender is told, as for every message that cannot be delivered.

**Until when a closure keeps a message back.** Taking a message is not showing it, so `inbox` asks the broker about every request in a kept text immediately before it hands over a part.

| The request was closed, or went to the person | The agent gets |
|---|---|
| Before that question reached the broker | None of the text, not even a part it has not seen yet. It is told not to act on what it has read, and gets the notice |
| After it | This part. The notice comes as the next message |

This holds for a cancellation, for the person closing it, for its time running out, and for a request that waits for the person's decision. After the person retries a request, the kept text is void too: the broker gives it again with a warning. **Nothing can take back what the agent has read**, and a task that it has started may be done.

Other messages that came with the closed request are given again whole. For that the old claim has to run out, so this one call can take up to 5 seconds, and it costs them one attempt. The same boundary for text that was never kept is the moment of the take.

Who sets a lower limit than these in the host, such as `MAX_MCP_OUTPUT_TOKENS`, may still get a preview. The limits are from the hosts' own pages and settings; [the tests](em/tests/long.rs) play the hosts, no model was asked.

### Local broker resource limits

The Unix socket admits up to 128 simultaneous connections. Excess connections close before a worker starts. Each newline-delimited JSON request may contain up to 1 MiB before the newline and must arrive within 30 seconds. The socket has a 30-second write timeout. A single delivery wait lasts at most 300 seconds. These limits apply to this implementation. The protocol's content rules still apply separately.

If a panic poisons shared state, the broker stops so the next process can reopen SQLite and recover from the last committed state. A closed connection alone does not establish whether a request took effect. Check the request state before repeating work.
