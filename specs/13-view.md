# 13. The view

What a person sees of their agents. **It answers one question first: does anything need me?** The first program that shows it is **Sona**, a desktop application of its own, built on Code - OSS. Elastic Message does not depend on it: another program can show the same, and `em status` does so in a terminal.

## What it shows

| Place | Shows | Source |
|---|---|---|
| **Needs You**, first in the side bar | Requests that are `uncertain` or `escalated`, and why each stopped | `requests.list` |
| Agents | Name, host, state, project, how much each owes. `blocked` stands first: its terminal waits for the person | `agents.list` |
| Open | Who owes whom what, since when, and whom it waits for | `requests.list` |
| Conversations | Every thread, the latest first | `messages.list` |
| A conversation, as an editor | All messages of a thread, notes and notices included | `messages.list` |
| Status bar | How many run, how many requests need the person | The same |

A conversation with a request that needs the person begins with what the decision depends on: the request in its own words, who asked, when it was sent, the last sign of life, and why it stopped. Then what each choice means, with the command to copy:

> **Do it again.** It may already be done; the agent is told to check first. `em retry msg_…`
> **Let it go.** Both agents are told that nothing more is owed. `em close msg_…`

## How it connects

Over the broker's socket, with one connection that stays open; the broker does not leave while it is. It asks once a second while a window shows it, and not at all otherwise. It keeps the last `seq`, so it misses nothing after a pause. If no broker runs, it starts the one it brings along.

It uses only `agents.list`, `requests.list` and `messages.list`. It does not read the store's file and decides nothing itself: every rule stays in the broker.

## What can go wrong

| Risk | Rule |
|---|---|
| An agent starts the program to read everybody's messages | The broker knows who asks: below `em run` it is refused, also after the agent has ended its session |
| A message contains HTML, a link or a fake button | Peer text is shown as plain text under the name of its sender. Nothing in it can be clicked |
| A message imitates "Needs You" | That list is made from states, never from the text of messages |

## Deciding there comes later

Today "the person" means "has a terminal" ([04](04-security.md#who-is-calling)). A click proves less: an agent that controls the screen or a browser can click too. Buttons for retry and close need an answer to that first.

**A terminal inside an editor has the same gap:** an extension can open one and type into it, and the broker takes that for the person. Commands of the editor type too, so hiding a terminal does not help. Therefore Sona runs only its built-in extensions until the person allows others one by one, and still has no buttons for retry and close.

## Starting agents

The view may start `em run` in a terminal of its own, where the person sees and uses the agent as in any other terminal. It types nothing into it. It uses `--resume-or-new`, so that the same command starts an agent and later continues it, and finds an agent's terminal by the `pid` in `agents.list`. Before a program ends that agents run in, it asks if one of them is `working` or `blocked`.

## How we will know that it helps

Measured with a person, against `em status` alone: the time until they notice that something needs them, the time to decide, and whether they had to open an agent's terminal to understand it. If the last does not fall, the item says too little.
