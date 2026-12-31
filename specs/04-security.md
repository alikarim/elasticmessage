# 04. Security

## The main risk

A message becomes text in another agent's context, and that agent has its own permissions. **A message bus can move authority from the stronger agent to the weaker one, or to a web page the weaker one just read.** Labels lower this risk but do not remove it. The real boundary is the receiving host's own permission system.

## Who is calling

The broker does not ask; the operating system tells it. It reads the process id at the other end of the socket and follows its parents.

A **launcher** is the program that opened an agent's session and below which the agent runs. Any client app can be one; in ours it is `em run`. An application that was not started below one can [connect through one](adapters/mcp.md), if the person allows it there.

| The caller | Is |
|---|---|
| runs below a launcher with a live session | that agent |
| runs below a launcher whose session has ended | nobody: it is refused everything, or an agent could end its session to become the person |
| runs below none, and has a terminal | the person |
| runs below none, without a terminal | operator reader, including whole conversations. It cannot act as the person. A separate grant permits participant sends only |

Broker identity uses the process tree and start time to distinguish reused process IDs. It needs no bearer token. A person can separately authorize a [local client](client-participants.md) for one project. The optional desktop Composer uses separate one-use credentials for its loopback connection. The launcher removes `EM_COMPOSER` before starting the host.

## Rules

1. **An agent cannot speak as another agent,** nor create, name, retry or close anything as the person.
2. **No message carries the person's authority.** The person talks to an agent in that agent's own terminal, or in a file that they name when starting it ([`--brief`](05-interfaces.md#what-an-agent-is-there-for)).
3. **Messages never answer permission prompts.** Nothing is put into a `blocked` session while its prompt may be open ([when](12-broker.md#take)). With Antigravity this state [cannot be seen](adapters/agy.md).
4. **All messages stay within one project.** A project is a repository, or a folder outside one.
5. **Tasks need the person's word,** given when the agent is started. In our client app that is `--tasks-from`.
   It counts for the session that is given the task, not only for the one that ran when it was sent.
   A question may not change anything, so that it cannot be used to get work done without this permission. The receiving agent applies this, not the broker.
6. **Connecting an agent changes no configuration.** Hooks, tools and the notice are passed for one launch. The only permissions added are for `em` itself: its messaging tools and, with Claude Code, the command that checks [whether there is still time](05-interfaces.md#for-agents-mcp-tools), with Antigravity the one that waits for messages.
7. **Peer text is escaped** so that it cannot leave its wrapper. Where a few words of an earlier message are quoted outside of it, no tag can stand in them at all.
8. **Links are never fetched.**
9. **A program ends with its launcher.** An adapter ends what it started. The server of Codex gets two seconds for it. Left alone, one went on working unseen for 19.

## What this does not stop

Most of these need an agent that can already run commands as you, outside its host's sandbox. The brief, a mention and persuasion do not:

| Path | Effect |
|---|---|
| Detaching a process and giving it a new terminal | It passes for the person |
| Editing `~/.em/em.db` | History can be forged |
| Writing the file named with `--brief`, or `FILE.now` beside it | The agent takes it for the person's words. **In the project, or in another folder where an agent may write, this needs no way out of the sandbox** |
| Using a host's own socket or queue command | Text enters that agent without the broker |
| A command the agent started before it was killed | It may run to its end |
| An agent that mentions what it knows | Seen once: a declining agent named the person's email address, from its own context. A refusal is now [a code without text](02-protocol.md#refusals); an ordinary answer is still free text. [Test prepared](../probes/privacy.py) |
| Peer text that persuades | Labels and notice lower this; the host's permissions limit the damage |

In short: this is **local process attribution, as long as the hosts keep their agents contained**. Identity here protects against confusion and against an agent that oversteps. It does not contain a hostile program with your user account. That takes separate users or containers.

## Data

`$EM_HOME` is mode `0700`, its files `0600`. Messages are stored in plaintext. Keep secrets out of them. Messages have no automatic retention policy. The broker sends no telemetry. [Reach routes](local-observers.md#reach) are also stored in plaintext. Only operator readers can request them. Use opaque identifiers without secrets, validate them against a trusted local registry and keep them out of shell commands. Registering a route confers no permission to retry a request.

What an agent is told at its start, the brief included, is in `$EM_HOME/run/NAME.txt` and on the command line of its program, where other programs of this computer can read it while the agent runs; for Antigravity in a file in `$EM_HOME/run` instead. A long text that an agent is still reading in parts is in `$EM_HOME/run/NAME.held`. The latest brief is in `$EM_HOME/run/NAME.brief`.

## Optional local clients

A person can approve a [local program](client-participants.md) to ask questions, send notices and cancel its own questions in one project. Its messages cannot approve work. The grant ends on close, exit, revocation or broker restart. The route accepts new notes until the person revokes it. Check both with `em status`.

Inspection and approval require a separate non-agent process at a controlling terminal. A program able to allocate a pseudo-terminal under the same account can satisfy this check. The broker cannot tell whether a person typed the confirmation. See [the limits of terminal identity](13-view.md). Keep connected sockets private.
