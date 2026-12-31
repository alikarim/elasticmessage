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

**With a start limit, the result of `accepted` says whether the agent may begin and how long it has.** It also gives a command to put in front of the one that does the work: `em in-time …` lets it run only while there is time, and once. If `em` cannot note that it was begun, for example because the agent's sandbox forbids it, only the time counts.

**A task that was given back comes as a question first:** was it done? Only after the answer `not_done` does the tool take `accepted`. A new conversation does not remember what an earlier one did. The tool cannot check whether the answer is true.

Sending does not wait for the recipient to answer. The result says that the answer will be brought, so that the agent does not poll.

For a new standalone `task` without time limits, the MCP server can retry a send that the broker explicitly refused with `rate_limited`. Each connection can hold up to 64 such calls for retry. Each waits 1, 2, 4, 8, 8 and 8 seconds between attempts within a 35-second window. Other tools remain available and an inbox check returns immediately while a retry is pending. Cancellation removes only the named request. Keep input open until the replies arrive. Closing input stops retries and returns outstanding rate-limit errors if output is still connected. A full queue or exhausted retry budget also returns the refusal. The server does not replay answers or sends whose outcome is unknown. An interrupted task still requires the person's decision.

## For the person

| Command | Purpose |
|---|---|
| `em run claude\|codex\|agy\|pi --name NAME [--tasks-from A,B] [--brief FILE] [--reach JSON] [--worktree DIR] [--resume\|--resume-or-new] [-- HOST ARGUMENTS]` | Start or continue an agent, in its normal interface. `--resume-or-new` begins a new conversation if there is none to continue, so that the same command can start an agent again |
| `em run model\|server --name NAME [--tasks-from A,B] [--brief FILE] [--reach JSON] -- --config /absolute/path/to/config` | Start a model through the desktop application's trusted Node companion, `model-agent.mjs`. A remote endpoint receives the prompts. |
| `em run mcp --name NAME [-- PROGRAM ARGUMENTS]` | [Any other program](adapters/mcp.md) that uses MCP servers. Without a program, an application connects, and the person is asked |
| `em status [--all] [--json]` | Agents, client routes, open requests and what needs a decision |
| `em retry ID [ATTEMPT [SEEN]]`, `em close ID [ATTEMPT [SEEN]]` | Give a request back, or close it. `em status` shows the whole command, with the attempt and how many findings you were shown |

`em run` begins with four lines: that the agent is connected; its name, host and project; who may give it tasks; and the file with everything it is told, `~/.em/run/NAME.txt`. The agent gets the same text as before, word for word. If the file cannot be written, the text itself is shown. A note about the place of a brief can stand before them.

### Work in a linked Git checkout

Run from the original project. With Git installed, create a linked worktree and name its root at launch.

```sh
git worktree add -b patch ../patch HEAD
em run claude --name builder --worktree ../patch
```

The four CLI hosts above can start in a different registered worktree of the same repository. EM still registers the agent in the original project. A separate clone or a subdirectory is refused before registration. Launching EM directly from the other checkout still selects a different project.

Use the same directory again when resuming. EM leaves the branch and files in place. The directory sets where the host starts. It does not restrict file access or override the permissions of the host. Use trusted checkouts and keep briefs outside both. Do not pass a second directory option to the host.

### Pair a local client

A program can [speak under its own name](client-participants.md). Run `em client allow REQUEST` in your terminal with the same `--home`. Compare the reference with the one shown in the program. Check the executable, PID, name and project before typing `yes`.

`em status` lists client routes and shows the approved PID or `offline`. An offline program can still receive notes. Use `em client revoke NAME PROJECT` to stop new notes and withdraw sending permission. Copy the project path from status. Explicit paths do not search parent directories. See [revocation](client-participants.md#seeing-and-withdrawing-access) for the `.` shorthand and `--exact`. Earlier questions keep their deadlines and replies remain in history.

### How a supervisor finds an offline participant

With [`--reach JSON`](local-observers.md#reach), the launcher registers a local routing hint. The CLI checks that the broker advertises support before registering it. If an older broker lacks support, omit the option to launch without a route. Choose a short opaque identifier. The broker stores it in plaintext and does not run a command or contact a service.

### What an agent is there for

Messages say what *participants* want from each other. What **the person** wants from an agent is something else, and no participant may set it. `--brief FILE` names a text file in which the person, or an application that they use, writes it: a goal, a role, what counts as finished.

```sh
mkdir -p ~/briefs
echo "Goal: the parser accepts empty lines. Done when the test passes." > ~/briefs/dev.txt
em run claude --name dev --brief ~/briefs/dev.txt
```

For a longer brief, use this alternative launch command.

```sh
EM_EXTENDED_BRIEF=1 em run claude --name dev --brief ~/briefs/dev.txt
```

**Keep the file in a folder where no agent can write.** Whoever can change the file, or write `FILE.now` beside it, speaks for you. The project is the wrong place, because agents work there: `em` then says so, and does not refuse it.

| | What the agent is told |
|---|---|
| It starts or is resumed | The text |
| The file changes | The new text, the next time its adapter looks: mostly with the next step or turn. A short turn can pass before that. An agent that rests is not woken |
| The file is emptied or deleted | That the brief no longer holds |
| Something is written to `FILE.now` | That text, when it rests; this wakes it. `em` takes the file away as soon as it does so. An agent that the person has stopped is left alone. What was written before the start, or was not shown before the last end, is told too |
| Its program shortens the conversation | A change since the start is told again. With Antigravity it can get lost |

- **It is no part of the protocol.** The broker does not see it, and it is in no message and not in the store. The agent is told that a `<brief>` inside a message of another agent is not the person's.
- While an agent is known to ask you for a permission, nothing is put in. If it begins to ask in the same moment, that can be too late, as with any message. Antigravity [does not say](adapters/agy.md) that it asks.
- It gives no permission. What an agent may do is set in its own program.
- By default only the first 3,000 characters are used, because they are part of every turn. A launcher that sets `EM_EXTENDED_BRIEF=1` opts into a limit of 12,000 characters for its brief and one-shot updates. A file that cannot be read as text changes nothing. If a program ends at the wrong moment, a text can be told twice, or a `FILE.now` be left under another name beside it. What was given, but not confirmed as shown, can be given again after 30 seconds. While `em` cannot write its own notes, nothing is told. A longer `FILE.now` should be written under another name and then renamed: `em` may look while it is being written.
- What was told is kept in `~/.em/run/NAME.brief`, and the first text also in `~/.em/run/NAME.txt`. While the agent runs, the first text can be seen in the list of processes, because it is handed to the agent's program on its command line; Antigravity gets it in a file in `~/.em/run`. So put no secret into it.
- `em run mcp` has no `--brief`: there `em` does not start the conversation.
- **Tried by ourselves with real Codex, without published logs:** in 5 of 5 runs it knew its brief at the start, the new one after a change, and that it was withdrawn; `FILE.now` woke it each time. While it asked for a permission it was given nothing, in 3 of 3. Real Claude Code, Antigravity and Pi were not tried with a brief; the tests use scripted stand-ins for all four. Whether a brief keeps an agent on its goal over a long time was not measured.

## Later

A chat screen that shows every conversation. A person's message there needs an identity stronger than "has a terminal", which is why no message can be `from: user` today.
