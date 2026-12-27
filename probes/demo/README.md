# The film

![Claude Code gives Codex a task, Codex is killed halfway, looks at what was done, and a person decides](demo.gif)

One real run with Claude Code and Codex, 2026-12-27, `em/0.3`, macOS. [run.py](run.py) made it, [render.mjs](render.mjs) drew it.

1. Claude Code gives Codex a task: send five invoices, one after the other.
2. After two, the script kills Codex and everything that Codex started.
3. Codex is started again. It is asked to look, and reports that 101 and 102 were sent.
4. The script does what a person would do: it reads `em status` and runs `em retry`.
5. Codex sends 103, 104 and 105. Each invoice is on the list once.

## What is real, and what is drawn

- **Real:** what both agents say and do, and the commands and their output. The [messages](messages.jsonl) are those of this run. The only instruction to the agents is the one that you see.
- **Drawn:** the sentences at the top, the frames, the dimmed window, and the typing of the commands. `sent.log` is shown as it changed.
- **Time:** about 92 seconds became 54. The film says where waiting is shortened. Less than a second is cut out.
- **Left out:** the name of a plan and how much of it was used.
- **Made up:** the invoices. A small script only writes them to a list.

## What it does not show

- **How often this works.** There were two runs, and both ended like this. The first was not used, because its text was too small. The measurements are in [NATIVE.md](../NATIVE.md).
- **That it would go wrong without Elastic Message.** Codex also said by itself that it would look at the list first. Runs with and without it are in [COMPARISON.md](../COMPARISON.md).
- **That an agent cannot repeat work by itself.** Elastic Message does not hand out the task again by itself, and asks the agent to look first. It cannot stop an agent that acts anyway, and cannot guarantee that an action outside happens exactly once.
