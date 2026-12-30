# 13. The view

What a person sees of the participants that work for them. **It answers one question first: does anything need me?** Any client app can show it.

## What it shows

| Place | Shows | Source |
|---|---|---|
| **Needs You**, first in the side bar | Requests that are `uncertain` or `escalated`, and why each stopped | `requests.list` |
| Participants | Name, host, state, how much each owes; the project only if it is another one. `blocked` stands first: its terminal waits for the person. One whose request needs a decision has a mark beside its state | `participants.list`, `requests.list` |
| Paired clients, when supported | Name, project and approved process ID. An offline route still receives notes. | [`client.list`](client-participants.md#seeing-and-withdrawing-access) |
| Open Requests | Who owes whom what, since when, and whom it waits for | `requests.list` |
| Conversations | Every thread, the latest first | `messages.list` |
| A conversation, below the terminals | All messages of a thread, notes and notices included | `messages.list` |
| Needs You, below the terminals | One card for each decision | `requests.list` |
| Status bar | How many run, how many requests need the person | The same |

**A request belongs to one place at a time.** `open` and `accepted`: it is live. `uncertain` and `escalated`: it needs the person, and nobody else owes it. Every other state: neither. **Two numbers are shown for what is live:** all of it, and what was confirmed to its receiver and is still owed ([D7](12-broker.md#delivery)). What a participant does (its state) and what it owes are shown apart.

**Nothing covers the participants.** Conversations and decisions open below the terminals, which stay visible. An empty section is closed and opens with its first entry. Every colour has an icon and a word beside it.

A card begins with what the decision depends on: what stopped, the request in its own words, who asked whom, why it stopped, how old it is, and which attempt this was. After a restart of unknown length it says "at least so old". **If the receiver has looked, its findings stand here**, as what the receiver *says*, not as what is so ([C9](12-broker.md#check-first)). Then the choices, each with a button that copies its command. Ids, exact times and the history of states are under Technical Details.

> **Give the task back.** It is asked for again, as the next attempt; the receiver checks first what is already done. `em retry msg_… 2 1`
> **Close the task.** It is not attempted again, and both are told. `em close msg_… 2 1`

The two numbers are the attempt and how many findings were shown, left out as long as they are 1 and 0. If something new was reported since, the command is refused and shows it ([A2](12-broker.md#attempts)).

A request that the receiver has not been shown yet is marked so, and one of which it is not known whether it came in time ([P5](12-broker.md#when-a-limit-passes)).

## How it connects

Use the broker socket. A view can start its bundled broker when needed. On a dedicated watch connection, call [`changes.wait`](local-observers.md) with `{}` before reading `participants.list`, `requests.list` and `messages.list`. Keep the last message `seq` separately.

Wait with the saved `epoch` and `after_rev`. On change, keep the returned cursor before refreshing. Coalesce bursts into one refresh. After a disconnect, take a fresh cursor and reread the lists. On `unknown_method`, poll once a second for that connection. On `rate_limited`, poll temporarily and back off before trying another wait.

When the broker advertises `reach`, the operator can request `include_reach` on `participants.list`. A `delivery_waiting` flag on a gone participant is a reason to inspect the queue. It grants no authority to repeat work. The view reads broker replies and leaves the store alone.

## What can go wrong

| Risk | Rule |
|---|---|
| An agent starts the program to read everybody's messages | The broker knows who asks: below `em run` it is refused, also after the agent has ended its session |
| A message contains HTML, a link or a fake button | Peer text is shown as plain text under the name of its sender. Nothing in it can be clicked |
| A message imitates "Needs You" | That list is made from states, never from the text of messages |

## Client access

A live client grant can keep the broker running even after the last agent exits.
Show enough detail for the person to use `em client revoke NAME PROJECT`.
Only the person should confirm a pairing. A program able to create a terminal
can appear to the broker as the person. Hiding that terminal does not close
the gap. See [what the broker cannot verify](client-participants.md#what-this-does-not-stop).

## Composing a message

A desktop application can offer an optional [Composer](../README.md#desktop-integration) through `EM_COMPOSER`. The person chooses the sender, recipient and message. The launcher sends as that participant under the usual permissions. A receipt confirms submission only.

## Retry and close

The broker requires [a terminal outside participant launchers](04-security.md#who-is-calling) for these decisions. A click proves less: an agent that controls the screen or a browser can click too. Buttons for retry and close need an answer to that first.

**A terminal inside an editor has the same gap:** an extension can open one and type into it, and the broker takes that for the person. Commands of the editor type too, so hiding a terminal does not help. Therefore an editor that shows this view should run no foreign extension that the person has not allowed, and have no buttons for retry and close.

## Starting agents

One form asks for the host, a name, and who may give this agent tasks; nobody is chosen beforehand. It may also ask what the agent is there for, and hand that over with [`--brief`](05-interfaces.md#what-an-agent-is-there-for). It suggests a free name and turns what the person types into a valid one: "Code Reviewer" becomes `code-reviewer`, and is shown as Code Reviewer.

The view may start `em run` in a terminal of its own, where the person sees and uses the agent as in any other terminal. It types nothing into it. It uses `--resume-or-new`, so that the same command starts an agent and later continues it, and finds an agent's terminal by the `pid` in `participants.list`. Before a program ends that agents run in, it asks if one of them is `working` or `blocked`.

## How we will know that it helps

Measured with a person, against `em status` alone: the time until they notice that something needs them, the time to decide, and whether they had to open an agent's terminal to understand it. If the last does not fall, the item says too little.
