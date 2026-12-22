# 16. Packages

**A design, not yet built.** It divides the code along the [layers](01-architecture.md#layers). The protocol does not change: no new method, field, state or error.

## Goal

Each part can be read, tested, replaced and released without the others. A person still installs one program, `em`.

## Packages

| Package | Holds | From today's | May use |
|---|---|---|---|
| `em-protocol` | Messages, checks, hash, kinds, reasons, errors and their numbers, version | `crates/core`; `REASONS` from `broker.rs`; the error numbers from `server.rs` | nothing of ours |
| `em-broker` | Rules, store, socket server, who is calling | `broker.rs`, `server.rs`, `peer.rs` | protocol |
| `em-client` | The client SDK: calls, waiting, starting a broker, private files, opening a session, the notice | `client.rs`; the parts of `run` in `main.rs` that any launcher needs | protocol |
| `em-tools` | The tools an agent calls, over MCP | `mcp.rs` | protocol, client |
| `em-adapter-claude` | Claude Code | `claude.rs` | protocol, client |
| `em-adapter-codex` | Codex | `codex.rs` | protocol, client |
| `em` | The client app: commands, output, and the one executable | `main.rs` | all of them |
| `em-interop` | The translators and their test | unchanged | protocol |

Sona is a client app in its own repository. It has its own client in TypeScript and uses the executable `em`. The [conformance suite](../tests/conform/README.md) stays as it is: it knows the protocol only, and needs none of these packages.

```
 em-protocol ◀── em-broker ◀───────────────────────────┐
      ▲                                                 em
      └───────── em-client ◀── em-tools ◀──────────────┤
                     ▲──────── em-adapter-claude ◀─────┤
                     └──────── em-adapter-codex ◀──────┘
```

**The rule that matters:** nothing but `em` may use `em-broker`. A test reads the dependencies from Cargo and fails otherwise. Adapters do not know each other, and the SDK does not know them.

## One executable

`em` contains all parts and stays one file. Its commands are what others rely on, Sona included, so they stay exactly as they are: `run`, `status`, `retry`, `close`, and for programs `broker`, `mcp`, `hook`, `guard`, with `--home` and `EM_HOME`.

A separate `em-broker` program costs a few lines once the packages exist. It is not part of this work, because nobody needs it yet.

## What ties the parts together today

Found by reading the code. The compiler does not object to any of these now; after the separation it would, or the part would silently depend on `em`.

| # | Tie | How it is cut |
|---|---|---|
| 1 | The tools read the list of reasons from the broker | The list is part of the protocol and moves there |
| 2 | The client starts a broker by calling *itself* with `broker` | The app tells the SDK which command starts a broker |
| 3 | The adapters give the host commands of *this* executable: `hook`, `mcp`, `guard` | The app gives them the commands to use |
| 4 | `main.rs` asks in six places whether the host is `claude` or `codex` | A small interface, below |
| 5 | The notice, the project and the session are made in `main.rs`, so another launcher in Rust would copy them | They move to the SDK |
| 6 | Two of the broker's error texts say "started with `em run`" | They say "started by a client app" |
| 7 | The broker gives at most 9,500 characters at once, which is Claude Code's limit | **Stays.** An adapter that names its own limit needs a new field in `delivery.take`, which is a change of the protocol |

## What an adapter offers to a client app

| | |
|---|---|
| Name | `claude`, and "Claude Code" for people |
| New conversation | Its id, if the app has to choose it |
| Start | From the session, the notice, the commands to call back and the person's own arguments: the program to run in the terminal, and whatever has to run beside it |
| Called back | What to do when the host runs one of its hooks |

It is an interface inside our Rust code, not a part of the protocol. An adapter in another language only needs the protocol.

## Steps

Each is one commit that can be undone alone, and after each everything below still holds.

1. **Fix what must not change:** a test of the commands and their output that Sona uses, and of the exact arguments given to Claude Code and Codex.
2. `em-protocol`: rename `core`, add the reasons and the error numbers. Cuts tie 1.
3. `em-broker`: move the three files and their tests. Cuts tie 6.
4. `em-client`, then `em-tools`. Cuts 2 and 5.
5. The two adapters with their interface. Cuts 3 and 4.
6. `em` is what remains. The test of the dependencies is switched on, and the pages follow.

The [list of requirements](../tests/coverage/README.md) names code by file, in 122 places, and 59 ways to break a rule name one too. These paths move with the code in the same commit; the check fails if one is forgotten.

## How we know that nothing changed

| Check | Has to be |
|---|---|
| `em-conform --strict` against the Rust broker | Nothing failed, the same suite number |
| Generated exchanges against the JavaScript broker | No disagreement |
| Coverage | 145 of 148 verified, every broken rule noticed |
| All tests of the workspace | Pass, with no test removed or weakened |
| `specs/` 02, 03, 04, 11, 12, 15 and `schemas/` | Not touched, except links to moved files |
| A store written before | Opens, with its open requests |
| Sona, packaged with the new `em` | Its own test passes |

## Not part of this

New methods or fields, other systems than macOS, remote connections, more adapters, publishing to crates.io, and splitting the repository. Separate packages in one repository can be released apart later; separate repositories would need three pull requests for a change that concerns three parts.

## To decide

1. **Names.** `em-protocol` instead of `em-core` says what it is. Nothing is published yet, so renaming costs nothing now.
2. **The tools** could belong to the SDK. They are apart because an adapter for a program without MCP does not need them.
