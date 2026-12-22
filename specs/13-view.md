# 13. The view

What a person sees of their agents. **It answers one question first: does anything need me?** The first program that shows it is **Sona**, a desktop application of its own, built on Code - OSS. Elastic Message does not depend on it: another program can show the same, and `em status` does so in a terminal.

## What it shows

| Place | Shows | Source |
|---|---|---|
| **Needs You**, first in the side bar | Requests that are `uncertain` or `escalated`, and why each stopped | `requests.list` |
| Agents | Name, host, state, how much each owes; the project only if it is another one. `blocked` stands first: its terminal waits for the person. An agent whose request needs a decision has a mark beside its state | `agents.list`, `requests.list` |
| Open Requests | Who owes whom what, since when, and whom it waits for | `requests.list` |
| Conversations | Every thread, the latest first | `messages.list` |
| A conversation, below the terminals | All messages of a thread, notes and notices included | `messages.list` |
| Needs You, below the terminals | One card for each decision | `requests.list` |
| Status bar | How many run, how many requests need the person | The same |

**A request belongs to one place at a time.** `open` and `accepted`: the agent owes it. `uncertain` and `escalated`: it needs the person, and no agent owes it. Every other state: neither. All counts use this one rule. What an agent does (its state) and what it owes are shown apart.

**Nothing covers the agents.** Conversations and decisions open below the terminals, which stay visible. An empty section is closed and opens with its first entry. Every colour has an icon and a word beside it.

A card begins with what the decision depends on: what stopped, the request in its own words, who asked whom, and why it stopped. Then the choices, each with a button that copies its command. Ids, exact times and the history of states are under Technical Details.

> **Retry task.** The agent checks what is already done and continues. `em retry msg_…`
> **Close task.** It is not attempted again, and both agents are told. `em close msg_…`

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

One form asks for the host, a name, and who may give this agent tasks; nobody is chosen beforehand. It suggests a free name and turns what the person types into a valid one: "Code Reviewer" becomes `code-reviewer`, and is shown as Code Reviewer.

The view may start `em run` in a terminal of its own, where the person sees and uses the agent as in any other terminal. It types nothing into it. It uses `--resume-or-new`, so that the same command starts an agent and later continues it, and finds an agent's terminal by the `pid` in `agents.list`. Before a program ends that agents run in, it asks if one of them is `working` or `blocked`.

## How we will know that it helps

Measured with a person, against `em status` alone: the time until they notice that something needs them, the time to decide, and whether they had to open an agent's terminal to understand it. If the last does not fall, the item says too little.
