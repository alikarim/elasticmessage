// An em/0.2 broker written from the specification alone, in memory, with the driver of
// tests/behaviour/README.md. D, R, W, I are rules of specs/11; (N..) are entries of NOTES.md.
import { createInterface } from 'node:readline';

const LEASE = 5, ATTEMPTS = 5, HOPS = 8, REMINDERS = 2, RESETS = 5, PROLONG = 4, RATE = 20, ASK_LIFE = 1800, CHARS = 8000;
const REASONS = ['needs_task', 'needs_person', 'unsafe', 'out_of_scope', 'private'];
const NEW = ['inform', 'ask', 'task'], REQUEST = ['ask', 'task'];
const CLOSES = { reply: 'answered', done: 'answered', failed: 'failed', decline: 'declined', cancel: 'cancelled' };
const KINDS = [...NEW, 'accept', 'progress', ...Object.keys(CLOSES)];

const refuse = (name) => { throw { refused: name }; };
const same = (a, b) => canon(a) === canon(b);
const canon = (v) => JSON.stringify(v, (_, x) => x && typeof x === 'object' && !Array.isArray(x)
  ? Object.fromEntries(Object.keys(x).sort().map((k) => [k, x[k]])) : x);

// Everything that lasts. Plain JSON: `restart` writes it out and reads it back.
let db = { seq: 0, sessions: {}, latest: {}, messages: {}, requests: {}, deliveries: [], claims: {} };

const live = (r) => r.state === 'open' || r.state === 'accepted';           // the agent's turn
const waiting = (r) => r.state === 'escalated' || r.state === 'uncertain';  // the person's turn
const unclosed = (r) => live(r) || waiting(r);
const deliveryOf = (id) => db.deliveries.find((d) => d.message === id && !d.notice);
const owedBy = (agent) => Object.values(db.requests).filter((r) => r.debtor === agent && live(r)).sort((a, b) => a.seq - b.seq);

// ---- storing -------------------------------------------------------------------------------

function enqueue(message, to, fields = {}) {
  db.deliveries.push({ seq: db.seq, message, to, notice: false, timing: 'soon', state: 'queued',
    number: 0, attempts: 0, session: null, leaseEnds: null, lapsed: false, ends: null, ...fields });
}

function tell(agent, about) { db.seq++; enqueue(about, agent, { notice: true }); }  // (N20, N24)

function finish(r, state) {                                                  // R1, D5
  r.state = state;
  const d = deliveryOf(r.id);
  if (d.state === 'queued' || d.state === 'claimed') d.state = 'expired';
}

function escalate(r) { r.state = 'escalated'; tell(r.requester, r.id); }     // 03, rule 1

// ---- sessions ------------------------------------------------------------------------------

function open(q) {
  if (q.agent === 'broker' || q.agent === 'user') refuse('denied');          // (N7)
  const last = db.sessions[db.latest[q.agent]];
  if (last && last.state !== 'gone') refuse('denied');                       // (N6)
  db.sessions[q.session] = { label: q.session, agent: q.agent, project: q.project ?? null, tasksFrom: q.tasks_from ?? [],
    conversation: q.conversation ?? null, state: 'starting', prolonged: 0 };
  db.latest[q.agent] = q.session;
  if (q.conversation != null) settle(db.sessions[q.session]);
}

function nameConversation(q) {
  const s = db.sessions[q.session];
  if (!s || s.state === 'gone' || q.conversation == null) return;
  for (const r of owedBy(s.agent)) {
    if (r.orphan || r.seen?.session !== s.label) continue;
    if (r.seen.conversation === null) r.seen.conversation = q.conversation;  // the first name
    else if (r.seen.conversation !== q.conversation) r.state = 'uncertain';  // I2 (N53)
  }
  s.conversation = q.conversation;
  settle(s);
}

// Interrupted asks are judged when the next conversation is known (N47).
function settle(s) {
  for (const r of owedBy(s.agent)) {
    if (!r.orphan) continue;
    r.orphan = false;
    if (s.conversation !== null && s.conversation === r.seen.conversation) {
      r.interrupted = true;
      r.seen.session = s.label;
      const d = deliveryOf(r.id);
      if (d.state === 'claimed') { d.state = 'injected'; d.session = null; } // from now on it is owed (N48)
    } else r.state = 'uncertain';                                            // I2
  }
}

function endSession(s) {
  s.state = 'gone';
  for (const r of owedBy(s.agent)) {
    if (!r.seen) continue;                                                   // not yet seen: the next session gets it
    if (r.kind === 'task') r.state = 'uncertain'; else r.orphan = true;      // I1
  }
  for (const d of db.deliveries) {
    if (d.state !== 'claimed' || d.session !== s.label) continue;
    d.lapsed = true;
    if (d.attempts >= ATTEMPTS && (d.notice || !db.requests[d.message])) fail(d); // (N58)
  }
}

// ---- time ----------------------------------------------------------------------------------

function fail(d) {
  d.state = 'failed';
  if (d.notice) return;
  const r = db.requests[d.message];
  if (r) { if (live(r)) escalate(r); }                                       // (N57)
  else tell(db.messages[d.message].from, d.message);
}

function tick(q, at) {                                                       // order: (N4)
  for (const label of q.gone ?? []) {
    const s = db.sessions[label];
    if (s && s.state !== 'gone') endSession(s);
  }
  for (const r of Object.values(db.requests)) if (unclosed(r) && r.ends !== null && at >= r.ends) finish(r, 'expired');
  for (const d of db.deliveries)
    if ((d.state === 'queued' || d.state === 'claimed') && d.ends !== null && at >= d.ends) d.state = 'expired'; // (N83)
  for (const d of [...db.deliveries]) {
    if (d.state !== 'claimed' || d.lapsed || at < d.leaseEnds) continue;
    d.lapsed = true;
    if (d.attempts >= ATTEMPTS) fail(d);
  }
}

// ---- sending -------------------------------------------------------------------------------

const depth = (v) => (v && typeof v === 'object' ? 1 + Math.max(0, ...Object.values(v).map(depth)) : 0);

function checkParts(kind, parts) {                                           // 02 Parts, Refusals (N69)
  const bad = () => refuse('unsupported_part');
  if (!Array.isArray(parts) || parts.length === 0) bad();
  if (kind === 'decline') {
    const [p] = parts;
    if (parts.length !== 1 || !same(p, { type: 'data', data: { reason: p?.data?.reason } }) || !REASONS.includes(p.data.reason)) bad();
  }
  let size = 0;
  for (const p of parts) {
    if (p?.type === 'text') {
      if (typeof p.text !== 'string' || p.text === '') bad();
      size += [...p.text].length;
    } else if (p?.type === 'data') {
      if (p.data === undefined || depth(p.data) > 24) bad();
      size += [...JSON.stringify(p.data)].length;
    } else if (p?.type === 'file') {
      if ((p.path == null) === (p.blob == null)) bad();
    } else if (p?.type === 'url') {
      if (!/^https?:\/\//.test(p.url)) bad();
    } else bad();
  }
  if (size > CHARS) bad();
}

function send(q, at) {
  const s = db.sessions[q.session];
  if (!s || s.state === 'gone') refuse('denied');                            // (N8)
  const from = s.agent, kind = q.kind, parts = q.parts, reply_to = q.reply_to ?? null;
  const life = q.expires_in_s ?? (kind === 'ask' ? ASK_LIFE : null);
  const m = { id: q.id, from, kind, to: q.to ?? [], parts, reply_to, timing: q.timing ?? 'soon', life };

  const first = db.messages[q.id];                                           // R5 (N61)
  if (first) return same(first.sent, m) ? { id: q.id, repeat: true } : refuse('conflict');
  if (!KINDS.includes(kind)) refuse('denied');
  checkParts(kind, parts);

  const to = NEW.includes(kind) ? checkNew(m, s, at) : checkAnswer(m);
  if (to.repeat) return { id: to.repeat, repeat: true };

  // R6: from here on nothing can refuse.
  const about = db.messages[reply_to];
  db.seq++;
  db.messages[q.id] = { id: q.id, seq: db.seq, from, kind, parts, reply_to, at, hops: about ? about.hops + 1 : 0, sent: m };
  const ends = life === null ? null : at + life;
  for (const name of to) enqueue(q.id, name, { timing: m.timing, ends });
  if (REQUEST.includes(kind)) {
    const parent = db.requests[reply_to];
    db.requests[q.id] = { id: q.id, seq: db.seq, kind, requester: from, debtor: to[0], state: 'open', ends, reminders: 0, resets: 0,
      needed: kind === 'ask' && parent && parent.debtor === from && unclosed(parent) ? reply_to : null, // the request that waits for this
      seen: null, orphan: false, interrupted: false, retried: false };
  } else if (kind !== 'inform') applyAnswer(db.requests[reply_to], kind);
  return { id: q.id, repeat: false };
}

function checkNew(m, s, at) {
  const to = [...new Set(m.to)], request = REQUEST.includes(m.kind);
  if (request && to.length > 1) refuse('ambiguous_recipient');
  if (to.length === 0 || to.some((n) => !db.latest[n])) refuse('unknown_recipient');
  for (const name of to) {
    const peer = db.sessions[db.latest[name]];
    if (name === m.from) refuse('denied');                                   // (N75)
    if (m.kind === 'task' ? !peer.tasksFrom.includes(m.from) : peer.project !== s.project) refuse('denied'); // 04, rules 4, 5 (N76)
  }
  if (request) {
    const twin = Object.values(db.requests).find((r) => unclosed(r) && r.requester === m.from && r.debtor === to[0]
      && r.kind === m.kind && db.messages[r.id].reply_to === m.reply_to && same(db.messages[r.id].parts, m.parts));
    if (twin) return { repeat: twin.id };                                    // R5 (N62, N63)
  }
  const about = db.messages[m.reply_to];
  if (m.reply_to !== null && !about) refuse('not_open');                     // (N68)
  if (about && about.hops + 1 > HOPS) refuse('hop_limit');                   // W6
  const recent = Object.values(db.messages).filter((x) => x.from === m.from && NEW.includes(x.kind) && x.at > at - 60);
  if (recent.length >= RATE) refuse('rate_limited');                         // (N5)
  return to;
}

function checkAnswer(m) {
  const r = db.requests[m.reply_to];
  if (!r) refuse('not_open');                                                // (N68)
  const byRequester = m.kind === 'cancel';
  if (m.from !== (byRequester ? r.requester : r.debtor)) refuse('not_yours'); // R2
  if (m.kind !== 'progress' && (m.kind !== 'accept' || r.state === 'accepted')) { // the same answer twice (N64)
    const twin = Object.values(db.messages).find((x) => x.reply_to === r.id && x.from === m.from && x.kind === m.kind && same(x.parts, m.parts));
    if (twin) return { repeat: twin.id };
  }
  if (!unclosed(r)) refuse('not_open');                                      // R1
  if (m.kind === 'reply' && r.kind !== 'ask' || m.kind === 'done' && r.kind !== 'task') refuse('denied'); // (N66)
  if (waiting(r) && !CLOSES[m.kind]) refuse('denied');                       // R3 (N67)
  return [byRequester ? r.debtor : r.requester];
}

function applyAnswer(r, kind) {
  if (CLOSES[kind]) finish(r, CLOSES[kind]);
  else if (kind === 'accept') r.state = 'accepted';
  else if (r.resets < RESETS) { r.resets++; r.reminders = 0; }               // W2 (N33, N34)
}

// ---- taking --------------------------------------------------------------------------------

const deliverable = (agent, point) => db.deliveries.filter((d) => {
  if (d.to !== agent || !(d.state === 'queued' || d.state === 'claimed' && d.lapsed)) return false; // D1
  if (point === 'working' && d.timing === 'turn_end') return false;
  const r = !d.notice && db.requests[d.message];
  return !r || live(r) && !r.orphan;                                         // I1: not while the person has it
});

const paused = (r) => Object.values(db.requests).some((x) => x.needed === r.id && unclosed(x)); // W3 (N42)
const owed = (agent) => owedBy(agent).filter((r) => !r.orphan && deliveryOf(r.id).state === 'injected'); // (N31)
const due = (agent) => owed(agent).filter((r) => !paused(r));

function pending(q) {                                                        // (N13, N28)
  const s = db.sessions[q.session];
  if (!s || s.state === 'gone' || s.state === 'blocked') return false;       // D6
  const point = s.state === 'working' ? 'working' : 'idle';
  if (deliverable(s.agent, point).length) return true;
  if (point === 'working') return false;
  return due(s.agent).some((r) => r.reminders < REMINDERS);
}

function take(q, at) {
  const s = db.sessions[q.session], { point } = q;
  if (!s || s.state === 'gone' || s.state === 'blocked') return [];          // D6
  settle(s);                                                                 // a conversation without a name is another one
  if (point === 'idle') s.prolonged = 0;
  if (point === 'turn_end' && s.prolonged >= PROLONG) { s.prolonged = 0; return []; } // 03, rule 3 (N35, N36)

  const items = [], shown = new Set();
  const show = (r, item) => {
    shown.add(r.id);
    r.seen = { session: s.label, conversation: s.conversation };
    items.push(r.retried ? { ...item, check_first: true } : item);           // I3 (N56)
  };

  const batch = deliverable(s.agent, point);                                 // in order of seq
  const direct = new Set(batch.filter((d) => !d.notice).map((d) => d.message));
  for (const d of batch) {
    const repeat = d.number > 0;                                             // D4 (N19)
    Object.assign(d, { state: 'claimed', number: d.number + 1, attempts: d.attempts + 1, session: s.label, leaseEnds: at + LEASE, lapsed: false }); // D2
    (db.claims[q.claim] ??= []).push({ seq: d.seq, to: d.to, number: d.number, session: s.label });
    if (d.notice) { items.push({ notice: d.message }); continue; }
    const r = db.requests[d.message];
    if (r) { show(r, { message: d.message, repeat }); continue; }
    items.push({ message: d.message, repeat });
    // The answer to a question brings back the request it was needed for (N43, N44, N39).
    const m = db.messages[d.message], back = CLOSES[m.kind] && m.kind !== 'cancel' && db.requests[db.requests[m.reply_to].needed];
    if (back && live(back) && !back.orphan && !shown.has(back.id) && !direct.has(back.id)) show(back, { with: back.id });
  }

  const remind = (r) => { show(r, { owed: r.id, interrupted: r.interrupted }); r.interrupted = false; };
  if (point === 'inbox') owed(s.agent).filter((r) => !shown.has(r.id)).forEach(remind); // 03, rule 6
  else if (point !== 'working' && items.length === 0) {                      // the one rule against forgetting
    for (const r of due(s.agent)) {
      if (r.reminders >= REMINDERS) escalate(r);                             // W1 (N27)
      else { r.reminders++; remind(r); }
    }
  }
  if (point === 'turn_end') s.prolonged = items.length ? s.prolonged + 1 : 0;
  return items;
}

function confirm(q) {                                                        // D3
  for (const c of db.claims[q.claim] ?? []) {
    const d = db.deliveries.find((x) => x.seq === c.seq && x.to === c.to);
    if (d.state === 'claimed' && d.number === c.number && d.session === q.session && c.session === q.session) d.state = 'injected';
  }
}

// ---- the person ----------------------------------------------------------------------------

function retry(q) {
  const r = db.requests[q.id];
  if (!r || !unclosed(r)) refuse('not_open');
  if (!waiting(r)) refuse('denied');                                         // (N70)
  Object.assign(r, { state: 'open', reminders: 0, seen: null, orphan: false, interrupted: false, retried: true });
  Object.assign(deliveryOf(r.id), { state: 'queued', attempts: 0, session: null, lapsed: false }); // the number stays: D2 (N18)
}

function close(q) {
  const r = db.requests[q.id];
  if (!r || !unclosed(r)) refuse('not_open');
  finish(r, 'cancelled');
}

// ---- the driver ----------------------------------------------------------------------------

const ops = {
  open, conversation: nameConversation, send, pending, take, confirm, tick, retry, close,
  state(q) {
    const s = db.sessions[q.session];
    if (!s || s.state === 'gone') return;
    s.state = q.state;
    if (q.state === 'idle') s.prolonged = 0;
  },
  requests: () => Object.fromEntries(Object.values(db.requests).map((r) => [r.id, r.state])),
  agents: () => Object.fromEntries(Object.entries(db.latest).map(([name, label]) => [name, db.sessions[label].state])),
  restart() { db = JSON.parse(JSON.stringify(db)); },
};

for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue;
  const q = JSON.parse(line);
  let answer;
  try { answer = { ok: ops[q.op](q, q.at) ?? null }; }
  catch (e) { if (!e?.refused) throw e; answer = { error: e.refused }; }
  process.stdout.write(JSON.stringify(answer) + '\n');
}
