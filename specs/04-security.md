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
| runs below none, without a terminal | nobody: it may look, also at whole conversations, not act |

There are no tokens to leak, copy or renew. A reused process id is not mistaken for the old process, because its start time is compared too.

## Rules

1. **An agent cannot speak as another agent,** nor create, name, retry or close anything as the person.
2. **No message carries the person's authority.** The person talks to an agent in that agent's own terminal, or in a file that they name when starting it ([`--brief`](05-interfaces.md#what-an-agent-is-there-for)).
3. **Messages never answer permission prompts.** Nothing is put into a `blocked` session while its prompt may be open ([when](12-broker.md#take)).
4. **All messages stay within one project.** A project is a repository, or a folder outside one.
5. **Tasks need the person's word,** given when the agent is started. In our client app that is `--tasks-from`.
   It counts for the session that is given the task, not only for the one that ran when it was sent.
   A question may not change anything, so that it cannot be used to get work done without this permission. The receiving agent applies this, not the broker.
6. **Connecting an agent changes no configuration.** Hooks, tools and the notice are passed for one launch. The only permission added is to use the messaging tools.
7. **Peer text is escaped** so that it cannot leave its wrapper.
8. **Links are never fetched.**
9. **A program ends with its launcher.** Whatever an adapter started is ended within 2 seconds. Left alone, one went on working unseen for 19.

## What this does not stop

All of these need an agent that can already run commands as you, outside its host's sandbox:

| Path | Effect |
|---|---|
| Detaching a process and giving it a new terminal | It passes for the person |
| Editing `~/.em/em.db` | History can be forged |
| Editing the file named with `--brief` | The agent takes it for the person's words |
| Using a host's own socket or queue command | Text enters that agent without the broker |
| A command the agent started before it was killed | It may run to its end |
| An agent that mentions what it knows | Seen once: a declining agent named the person's email address, from its own context. A refusal is now [a code without text](02-protocol.md#refusals); an ordinary answer is still free text. [Test prepared](../probes/privacy.py) |
| Peer text that persuades | Labels and notice lower this; the host's permissions limit the damage |

In short: this is **local process attribution, as long as the hosts keep their agents contained**. Identity here protects against confusion and against an agent that oversteps. It does not contain a hostile program with your user account. That takes separate users or containers.

## Data

`$EM_HOME` is mode `0700`, its files `0600`. Bodies are stored as plain text; send file references, not secrets. Nothing is deleted yet: retention is *later*. No telemetry.
