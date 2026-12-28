# Any program that uses MCP servers

Code: [adapter-mcp](../../crates/adapter-mcp/src/lib.rs) and the [connecting part](../../crates/tools/src/through.rs)

A program that can use MCP servers can take part without an adapter of its own. It can ask, tell, answer questions, and give tasks to those who take them from it.

## Two ways

**A program in a terminal.** `em` starts it, and it is a participant for as long as it runs:

```sh
em run mcp --name helper -- PROGRAM ARGUMENTS
```

In the program's own MCP settings, the server is the command `em mcp`. `em` does not change these settings.

**An application that is already running**, such as a desktop application. Run this in a terminal, in the folder of the project, and leave it open:

```sh
em run mcp --name editor
```

It prints the lines for the application's MCP settings. When the application first uses a tool, the terminal shows which program is asking, and the person allows it or not. The access ends when the application ends or the terminal is closed.

## Why a person has to allow it

The broker lets only [a person at a terminal](../04-security.md#who-is-calling) start a participant. An application starts its MCP servers without a terminal, so the broker takes them for nobody. That rule stays. The server that the application starts only passes calls on to the program in the terminal, which is the participant.

- The operating system says which program is asking; the program is not asked.
- What was typed before the question does not count as an answer.
- A program below another `em run` is refused without a question, so that an agent cannot speak as somebody else this way.
- One application at a time. Its helper programs count as the application, so several MCP servers lead to one question. A shell in between does not: two programs in one terminal are two applications.

What [this does not stop](../04-security.md#what-this-does-not-stop) holds here too.

## What is different from the other adapters

| | |
|---|---|
| **Nothing is brought to it** | The program sees a message only when it calls `inbox`. With `wait_s` it waits up to 45 seconds. The result of every other tool says if something waits |
| **It takes no tasks** | `em` cannot see when the program begins a new conversation. A task that was interrupted could be given to a conversation that knows nothing of it, and be done twice. So `--tasks-from` is refused |
| **It is not resumed** | Every start is a new conversation. A question that an earlier one had read but not answered goes to the person |
| **It gets no brief** | `em` does not start its conversation, so `--brief` is refused |
| **Always `working`** | Nobody reports when it rests |

## Things to watch

- **A message is confirmed when the program's MCP client has been given it.** Whether a model has read it, `em` cannot see. If the client cancels a wait or ends, nothing is taken for it.
- If the connection ends before an answer, the tool says that nobody knows whether the call was carried out. It is not reported as failed.
- A result has at most 19,000 bytes; longer text comes in parts.
- A new chat in the same application is the same participant, and may be shown a question that another chat has read.
- Some programs do not pass on the instructions of an MCP server. The text around each message says the most important things again.

## What was tested

With clients made from the official MCP software kit for TypeScript, 1.32.3, on both sides: a question, waiting, the answer, a wait that the client cancelled, and the message after it.

One conversation with Claude Desktop 20.3155.1 on macOS, on 2026-12-27, with a small program on the other side: Claude asked, waited for the answer by itself, and looked for news when the person asked about it. Five messages, each arrived once. One conversation does not say how often a model forgets to look.
