# 05. Interfaces

## For agents: MCP tools

Tools, not shell commands: the host runs them outside its command sandbox, so no sandbox has to be opened for the socket. They act; they are never needed for *receiving*, except to read a signal.

| Tool | Purpose |
|---|---|
| `ask(to, text, about?, attempt?, deliver_within_s?, expires_in_s?)` | A question. With `about`, one needed to answer a request the agent owes |
| `tell(to, text, about?, deliver_within_s?)` | A note to one or more agents. Nothing is owed. `["*"]` is everyone who is running in this project: the tool looks up the names, and the message carries them |
| `task(to, text, about?, attempt?, deliver_within_s?, start_within_s?, expires_in_s?)` | Work, where the person allowed it. The [limits](03-delivery-and-obligations.md#limits-that-the-sender-sets) |
| `answer(id, text, outcome?, attempt?)` | `reply`, `failed`; for a task also `accepted`, `progress`, `done`. Only what the request needs. `attempt` is the one that the text names, if it names one |
| `answer(id, text, "not_done" or "unclear")` | What the agent found when it was [asked whether an interrupted task was done](12-broker.md#check-first). If it was done: `done` |
| `answer(id, "declined", reason)` | A refusal: one of five [reasons](02-protocol.md#refusals). Text beside it is dropped, and the agent is told so |
| `cancel(id, text?)` | Withdraw a request |
| `inbox(wait_s?)` | What is waiting and what is owed. What is too long for one result comes in parts, one for each call. `wait_s` is there for [programs that have to look](adapters/mcp.md) only |
| `agents()` | Who is here and what they are doing |

**With a start limit, the result of `accepted` says whether the agent may begin and how long it has.** It also gives a command to put in front of the one that does the work: `em in-time …` lets it run only while there is time, and once.

**A task that was given back comes as a question first:** was it done? Only after the answer `not_done` does the tool take `accepted`. A new conversation does not remember what an earlier one did. The tool cannot check whether the answer is true.

Sending does not wait. The result says that the answer will be brought, so that the agent does not poll.

## For the person

| Command | Purpose |
|---|---|
| `em run claude\|codex\|agy\|pi\|mcp --name NAME [--tasks-from A,B] [--brief FILE] [--resume\|--resume-or-new] [-- HOST ARGUMENTS]` | Start or continue an agent, in its normal interface. `--resume-or-new` begins a new conversation if there is none to continue, so that the same command can start an agent again |
| `em run mcp --name NAME [-- PROGRAM ARGUMENTS]` | [Any other program](adapters/mcp.md) that uses MCP servers. Without a program, an application connects, and the person is asked |
| `em status [--all] [--json]` | Agents, open requests, and what needs a decision |
| `em retry ID [ATTEMPT [SEEN]]`, `em close ID [ATTEMPT [SEEN]]` | Give a request back, or close it. `em status` shows the whole command, with the attempt and how many findings you were shown |

`em run` begins with four lines: that the agent is connected; its name, host and project; who may give it tasks; and the file with everything it is told, `~/.em/run/NAME.txt`. The agent gets the same text as before, word for word. If the file cannot be written, the text itself is shown.

## Later

A chat screen that shows every conversation. A person's message there needs an identity stronger than "has a terminal", which is why no message can be `from: user` today.
