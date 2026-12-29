# 10. Conformance

**Question:** does a payload that enters as protocol A leave as protocol B unchanged?

```
message ─hash─▶ A ─▶ em ─▶ B ─▶ message ─hash─▶ equal?
```

A and B always differ. The same protocol on both sides would only show that `em` did no harm where it was not needed.

## Two kinds of protocol

| Kind | Protocols | What a matching hash shows |
|---|---|---|
| **Translated** into the protocol's own fields | A2A, MCP, ACP, AG-UI, CloudEvents, gRPC | The mapping is correct in both directions |
| **Carried**: the body is `em` JSON | Unix socket, stdio, HTTP, SSE, WebSocket, webhook, MQTT, NATS, AMQP, Kafka, SSH, FTP | The transport does not alter it |

A translator puts what the protocol has a field for into that field, and only the rest into the protocol's extension slot. Reading fails if the extension repeats a native field.

## What runs

| Stage | Checks |
|---|---|
| Matrix | Every message through every ordered pair of different protocols |
| Raw HTTP | A client that knows nothing about `em` posts bytes; the payload is compared after every other protocol |
| Chain | Each message through all protocols in a row, in 5 shuffled orders |
| Official schemas | A2A, MCP, ACP and CloudEvents frames, against the published schemas in `tests/official` |
| Peer without `em` | What is left when the extension is ignored |
| Delivery | Bursts in order, repeats, conflicting ids, eight senders, reconnecting, altered webhooks |

Links use real sockets. stdio and ACP run the other end as a separate process. NATS, RabbitMQ and Kafka are the real servers in Docker; the MQTT broker is embedded.

**SSH** starts the other end through the real `ssh` and `sshd`, with keys made for the run, over one connection on the same computer. **FTP** sends each message as a file, which is moved into the receiver's folder only when it is whole. Its server and client are libraries by others, joined over a real socket and without encryption. For use between computers it would have to be SFTP or FTPS, which is not tested.

## Can the test fail?

- Changing or removing any single value must change the hash.
- 26 translators that are wrong on purpose must each be exposed by at least one message. Five of them also run over a live link.
- Invalid messages must be refused with the expected code.
- A Node script recomputes the hashes without the Rust code.

## Messages

62 are chosen by hand: line endings, NUL, combining characters, joined emoji, right-to-left text, text that imitates SSE, JSON-RPC or our wrapper, the smallest and largest doubles, awkward JSON keys, binary files, paths with reserved characters, every kind, every field set, and content exactly at the limits. The rest are random with a printed seed.

## What this does not show

1. **Agents.** Nothing here wakes Codex or Claude, or makes one reply. See [07](07-evaluation.md).
2. **Agreement with other implementations.** Both ends of the 18-protocol comparison are ours. A [separate test](../tests/README.md#official-sdk-round-trips) passes text and a file with a line range through the official A2A and MCP Python SDKs. It compares the returned message hashes. The handlers echo data locally. This leaves other message shapes, independent ACP implementations and deployed agents untested.
3. **Files over carriers.** A2A, MCP and ACP transfer the bytes. The others, FTP too, transfer only the reference, which is enough on one machine but not between two.
4. **JSON formatting.** JSON is compared by meaning. Spacing, key order and repeated keys are not kept. A sender that signs exact bytes has to send a file.
5. **Failures in the middle.** Killing a broker or a process during a transfer is not tested.

## Not built

Matrix and XMPP. ANP and SLIM need more study first. IBM's ACP has merged into A2A. gRPC uses our own service definition, not A2A's gRPC form.
