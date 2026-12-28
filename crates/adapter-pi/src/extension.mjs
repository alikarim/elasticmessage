import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";

const TOOLS = __TOOLS__;
const HOOK = __HOOK__;

function callHook(event, payload) {
  try {
    const out = execFileSync(HOOK[0], [...HOOK.slice(1), event], {
      input: JSON.stringify(payload ?? {}),
      encoding: "utf8",
      timeout: 2000,
    }).trim();
    return out ? JSON.parse(out) : null;
  } catch {
    return null;
  }
}

// A step of the agent is followed by another one only if it used tools. Otherwise the run is about to end.
const goesOn = event => event.outcome === "completed" && event.toolResults.length > 0;

export default function (pi) {
  pi.registerMcpServer("em", {
    command: TOOLS[0],
    args: TOOLS.slice(1),
    exposure: "direct",
    description: "Elastic Message: exchange questions, tasks, and notes with other coding agents",
  });

  let activeCtx = null;
  let interrupted = false;
  let promptCount = 0;
  let stopped = false;
  let waiter = null;
  let timer = null;
  // Given to Pi, but not yet seen on its way to the model: id -> receipt. Whatever is still here when Pi ends stays
  // unconfirmed, so that the broker gives it again. A continued conversation holds older ones, so no id may come twice.
  const given = new Map();

  /** The messages for this moment, as Pi keeps them in the conversation. */
  function take(point) {
    const taken = callHook("take", { point });
    if (!taken || typeof taken.text !== "string" || taken.text.length === 0) return null;
    const id = randomUUID();
    given.set(id, taken.receipt);
    return { customType: "elastic-message", content: taken.text, display: true, details: { em: id } };
  }

  function stopWaiter() {
    if (timer) { clearTimeout(timer); timer = null; }
    if (waiter) {
      const child = waiter;
      waiter = null;
      try { child.kill("SIGTERM"); } catch {}
    }
  }

  function scheduleWait(ms) {
    if (stopped || timer || waiter) return;
    timer = setTimeout(() => {
      timer = null;
      startWaiter();
    }, ms);
  }

  function startWaiter() {
    if (stopped || waiter) return;
    let out = "";
    const child = spawn(HOOK[0], [...HOOK.slice(1), "wait"], {
      stdio: ["ignore", "pipe", "ignore"],
    });
    waiter = child;
    child.stdout.on("data", chunk => { out += String(chunk); });
    child.on("error", () => {
      if (waiter === child) waiter = null;
      scheduleWait(1000);
    });
    child.on("close", code => {
      if (waiter === child) waiter = null;
      if (stopped) return;
      // Only an agent at rest is woken here. While it works, `turn_end` below hands messages over.
      if (code === 0 && out.trim() === "idle" && !interrupted && promptCount === 0 && activeCtx?.isIdle()) {
        const message = take("idle");
        if (message) {
          try { pi.sendMessage(message, { deliverAs: "steer", triggerTurn: true }); } catch {}
          // Pi starts the turn later and tells nobody here if it cannot. Then the agent rests again, and the message is still due.
          setTimeout(() => {
            if (!stopped && !interrupted && given.has(message.details.em) && activeCtx?.isIdle()) {
              given.delete(message.details.em);
              callHook("idle", {});
            }
          }, 2000);
        }
      }
      scheduleWait(code === 0 ? 500 : 1000);
    });
  }

  pi.on("session_start", (event, ctx) => {
    stopped = false;
    interrupted = false;
    promptCount = 0;
    activeCtx = ctx;
    callHook("start", {
      sessionId: ctx.sessionManager.getSessionId(),
      reason: event.reason,
      idle: ctx.isIdle(),
    });
    startWaiter();
  });

  pi.on("session_compact", () => {
    callHook("compact", {});
  });

  pi.on("before_agent_start", (event) => {
    if (event.messageType === "user") interrupted = false;
    callHook("working", {});
  });

  pi.on("ui_prompt_start", () => {
    promptCount += 1;
    callHook("blocked", {});
  });

  pi.on("ui_prompt_end", (_event, ctx) => {
    promptCount = Math.max(0, promptCount - 1);
    if (promptCount === 0) callHook("unblocked", { idle: ctx.isIdle(), interrupted });
  });

  // Entries returned from here are in the conversation before the next request to the model. A message sent with
  // `sendMessage` during a run would only wait in Pi's memory, and be lost if Pi ended.
  function append(event, point) {
    if (promptCount > 0) return; // the person is being asked something
    const message = take(point);
    return message && { entries: [...event.entries, { type: "custom_message", ...message }] };
  }

  pi.on("turn_end", (event) => goesOn(event) ? append(event, "working") ?? undefined : undefined);

  pi.on("agent_before_settle", (event) => {
    const more = append(event, "turn_end");
    return more ? { ...more, continue: true } : undefined;
  });

  // What the model is about to be sent. Only now is a message delivered.
  pi.on("context", (event) => {
    if (given.size === 0) return;
    for (const message of event.messages) {
      const id = message.customType === "elastic-message" ? message.details?.em : undefined;
      if (given.has(id)) {
        callHook("confirm", { receipt: given.get(id) });
        given.delete(id);
      }
    }
  });

  pi.on("agent_settled", (event) => {
    if (event.aborted) {
      interrupted = true;
      callHook("interrupted", {});
    } else {
      callHook("idle", {});
    }
  });

  pi.on("session_shutdown", () => {
    stopped = true;
    activeCtx = null;
    stopWaiter();
  });
}
