# 05. Interfaces

## For agents: MCP tools

Tools, not shell commands: the host runs them outside its command sandbox, so no sandbox has to be opened for the socket. They act; they are never needed for *receiving*, except to read a signal.

| Tool | Purpose |
|---|---|
| `ask(to, text, about?)` | A question. With `about`, one needed to answer a request the agent owes |
| `tell(to, text, about?)` | A note to one or more agents. Nothing is owed. `["*"]` is everyone who is running in this project: the tool looks up the names, and the message carries them |
| `task(to, text, about?)` | Work, where the person allowed it |
| `answer(id, text, outcome?)` | `reply`, `failed`; for a task also `accepted`, `progress`, `done`. Only what the request needs |
| `answer(id, "declined", reason)` | A refusal: one of five [reasons](02-protocol.md#refusals). Text beside it is dropped, and the agent is told so |
| `cancel(id, text?)` | Withdraw a request |
| `inbox()` | What is waiting and what is owed. What is too long for one result comes in parts, one for each call |
| `agents()` | Who is here and what they are doing |

Sending does not wait. The result says that the answer will be brought, so that the agent does not poll.

## For the person

| Command | Purpose |
|---|---|
| `em run claude\|codex\|agy\|pi --name NAME [--tasks-from A,B] [--resume\|--resume-or-new] [-- HOST ARGUMENTS]` | Start or continue an agent, in its normal interface. `--resume-or-new` begins a new conversation if there is none to continue, so that the same command can start an agent again |
| `em status [--all] [--json]` | Agents, open requests, and what needs a decision |
| `em retry ID`, `em close ID` | Decide |

`em run` begins with four lines: that the agent is connected; its name, host and project; who may give it tasks; and the file with everything it is told, `~/.em/run/NAME.txt`. The agent gets the same text as before, word for word. If the file cannot be written, the text itself is shown.

## Later

A chat screen that shows every conversation. A person's message there needs an identity stronger than "has a terminal", which is why no message can be `from: user` today.
