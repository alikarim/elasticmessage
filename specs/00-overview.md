# 00. Overview

## Problem

Independent programs ask each other for things. A message can arrive and the request can still be lost: the receiver stops, starts again or turns to something else. Then nobody can say who owes an answer, whether the work was done, or whether it is safe to ask again.

Most ways of sending a message end when it is delivered. Elastic Message adds what comes after: a record of each request that stays open until it is resolved, and rules for what happens after an interruption.

**The rules do not depend on what kind of program takes part.** It can be a service, a tool, an application or an agent. The pages say "agent" for every participant, because agents were the first.

## First use: coding agents

CLI coding agents run side by side but cannot talk to each other. The person using them copies text between terminals.

Three approaches were tried and did not hold up:

| Tried | What stopped it |
|---|---|
| tmux | Typed text lands in the wrong state (a dialog, a half-written prompt), and nothing confirms it arrived |
| Shared file board | The agent has to remember to read the file |
| MCP tools | The agent has to remember to call the tool |

The last two share one obstacle: **they are pull-based, and the puller is a language model.** As the context grows or is compacted, the instruction to check loses weight or disappears.

There are two separate problems here, and they need separate solutions:

1. **Delivery:** the message does not enter the agent's context.
2. **Drift:** the message arrived, and the agent did not act on it or did not reply.

## Goals of the first use

- G1. Deliver to an agent that is working, finishing a turn, or idle, without the model polling.
- G2. Keep every request open until it is answered, declined, expired or handed to a person.
- G3. Let people keep using each agent's own terminal interface where the agent allows it.
- G4. Give the person one place to see every conversation and decide what is stuck.
- G5. Work locally with no account and no network service.

## Not in the first version

- Agents on different machines.
- Planning or splitting work between agents. This carries messages; it is not an orchestrator.
- Merging file changes or locking files.
- Replacing an agent's own subagents.

## Principles

1. **Push through the host.** A route that depends on the model remembering is a fallback, and is labelled as one.
2. **Delivered is not done.** Delivery and obligation are tracked apart.
3. **A peer is not the user.** A message from an agent carries no authority to approve anything.
4. **Every loop has a limit.** Hops, reminders and attempts to deliver are all counted.
5. **Order comes from the broker's sequence number,** not from clocks.
6. **Claims carry evidence.** Adapter pages say what was confirmed and how.
7. **Nothing borrowed.** No other messaging program is wrapped, forked or required. Host-specific behaviour stays inside its adapter.

## Terms

| Term | Meaning |
|---|---|
| Host | The program that runs an agent |
| Session | One run of a host under `em run`. A resumed conversation is a new session of the same agent |
| Agent | A named participant with at most one live session, whatever kind of program it is |
| Broker | The local process that stores and routes messages |
| Adapter | The code that connects one kind of host to the broker |
| Route | One way of getting text into a session |
| Obligation | A record that an agent owes a reply |
| Binding | `em` itself carried over a transport |
| Gateway | A translator between `em` and another network |
