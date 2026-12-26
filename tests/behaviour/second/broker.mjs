// An em/0.2 broker written from the specification alone, in memory, with the driver of
// tests/behaviour/README.md. It follows specs/12 call by call. D, R, W, I are rules of specs/11;
// (N..) are entries of NOTES3.md.
const LEASE = 5, ATTEMPTS = 5, HOPS = 8, REMINDERS = 2, PROGRESS = 5, PROLONG = 4, RATE = 20, ASK_LIFE = 1800, CHARS = 8000;
const REASONS = ['needs_task', 'needs_person', 'unsafe', 'out_of_scope', 'private'];
const NEW = ['inform', 'ask', 'task'], REQUEST = ['ask', 'task'];
const CLOSES = { reply: 'answered', done: 'answered', failed: 'failed', decline: 'declined', cancel: 'cancelled' };
const FITS = { accept: ['task'], progress: ['task'], done: ['task'], reply: ['ask'], failed: REQUEST, decline: REQUEST, cancel: REQUEST };
const ID = /^msg_[0-9A-Z]{10,26}$/, NAME = /^[a-z][a-z0-9-]{0,31}$/;          // schema

const refuse = (name) => { throw { refused: name }; };
const canon = (v) => JSON.stringify(v, (_, x) => x && typeof x === 'object' && !Array.isArray(x)
  ? Object.fromEntries(Object.keys(x).sort().map((k) => [k, x[k]])) : x);
const same = (a, b) => canon(a) === canon(b);

// Everything that lasts. Plain JSON: `restart` writes it out and reads it back.
let db = { seq: 0, sessions: {}, latest: {}, messages: {}, requests: {}, deliveries: [], claims: {} };

const live = (r) => r.state === 'open' || r.state === 'accepted';
const withPerson = (r) => r.state === 'escalated' || r.state === 'uncertain';
const closed = (r) => !live(r) && !withPerson(r);
const allRequests = () => Object.values(db.requests).sort((a, b) => a.seq - b.seq);
const liveOf = (agent) => allRequests().filter((r) => r.debtor === agent && live(r));
const deliveryOf = (r) => db.deliveries.find((d) => d.message === r.id && !d.notice);
const givenOut = (r) => deliveryOf(r).attempts > 0;                          // since it was sent or last retried
const everGivenOut = (r) => deliveryOf(r).number > 0;
const paused = (r) => r.waitsFor !== null && !closed(db.requests[r.waitsFor]); // W3
const owed = (agent) => liveOf(agent).filter((r) => deliveryOf(r).state === 'injected');
const due = (agent) => owed(agent).filter((r) => !paused(r));

// ---- what changes a request ----------------------------------------------------------------

function enqueue(message, to, timing = 'soon', notice = null) {
  db.deliveries.push({ seq: db.seq, message, to, timing, notice, state: 'queued', number: 0, attempts: 0, session: null, leaseEnds: null });
}

function tell(agent, about, notice) { db.seq++; enqueue(about, agent, 'soon', notice); }

function handOver(r, state) { r.state = state; tell(r.requester, r.id, state); } // escalated, uncertain

function finish(r, state) {                                                  // R1, D5
  r.state = state;
  const d = deliveryOf(r);
  if (d.state === 'queued' || d.state === 'claimed') d.state = 'expired';
}

function fail(d) {
  d.state = 'failed';
  if (d.notice) return;                                                      // nobody is told
  const r = db.requests[d.message];
  if (r) handOver(r, 'escalated'); else tell(db.messages[d.message].from, d.message, 'failed');
}

const escalateSpent = (agent) => { for (const r of due(agent)) if (r.reminders >= REMINDERS) handOver(r, 'escalated'); };

// ---- sessions ------------------------------------------------------------------------------

function sessionOf(q) {
  const s = db.sessions[q.session];
  return s && s.state !== 'gone' ? s : refuse('denied');
}

// R7: whether the live session of the debtor, if there is one, takes this request from its requester.
function allowed(r) {
  const s = db.sessions[db.latest[r.debtor]];
  return r.kind !== 'task' || s.state === 'gone' || s.tasksFrom.includes(r.requester);
}

function open(q) {
  if (!NAME.test(q.agent) || q.agent === 'broker' || q.agent === 'user') refuse('invalid');
  const last = db.sessions[db.latest[q.agent]];
  if (last && (last.state !== 'gone' || last.project !== q.project)) refuse('denied');
  const conversation = q.conversation ?? null;
  db.sessions[q.session] = { label: q.session, agent: q.agent, project: q.project, tasksFrom: q.tasks_from ?? [], conversation, state: 'starting', prolonged: 0 };
  db.latest[q.agent] = q.session;
  for (const r of liveOf(q.agent)) {
    if (givenOut(r) && (conversation === null || db.sessions[r.seenBy].conversation !== conversation)) handOver(r, 'uncertain'); // I2
    else if (r.state === 'open' && !allowed(r)) handOver(r, 'escalated');    // R7
  }
}

function conversation(q) {
  const s = sessionOf(q), name = q.conversation ?? null;
  if (name === null || name === s.conversation) return;
  if (s.conversation !== null) for (const r of liveOf(s.agent)) if (givenOut(r)) handOver(r, 'uncertain'); // I2
  s.conversation = name;
}

function state(q) {
  const s = sessionOf(q);
  s.state = q.state;
  if (q.state !== 'blocked') s.prolonged = 0;
}

function endSession(s) {
  s.state = 'gone';
  for (const r of liveOf(s.agent)) if (r.kind === 'task' && givenOut(r)) handOver(r, 'uncertain'); // I1
  for (const d of db.deliveries) if (d.state === 'claimed' && d.session === s.label) d.state = 'queued';
}

function tick(q, at) {
  for (const label of q.gone ?? []) if (db.sessions[label] && db.sessions[label].state !== 'gone') endSession(db.sessions[label]);
  for (const r of allRequests()) if (!closed(r) && r.ends !== null && at >= r.ends) { finish(r, 'expired'); tell(r.requester, r.id, 'expired'); }
  for (const label of Object.values(db.latest)) {
    const s = db.sessions[label];
    if (s.state === 'idle') escalateSpent(s.agent);
  }
}

// ---- sending -------------------------------------------------------------------------------

const depth = (v) => (v && typeof v === 'object' ? 1 + Math.max(0, ...Object.values(v).map(depth)) : 0);

function checkShape(q) {                                                     // 02 Message, Parts, Refusals; the schema
  const bad = () => refuse('invalid');
  const { kind, parts, to = [] } = q;
  if (!ID.test(q.id) || !(NEW.includes(kind) || FITS[kind])) bad();
  if (![undefined, null, 'soon', 'turn_end'].includes(q.timing)) bad();
  if (q.expires_in_s != null && !(Number.isInteger(q.expires_in_s) && q.expires_in_s >= 1)) bad();
  if (NEW.includes(kind) ? !Array.isArray(to) || new Set(to).size !== to.length : q.reply_to == null) bad();
  if (!Array.isArray(parts) || parts.length === 0) bad();
  if (kind === 'decline') {
    const reason = parts[0]?.data?.reason;
    if (!REASONS.includes(reason) || !same(parts, [{ type: 'data', data: { reason } }])) bad();
  }
  let size = 0;
  if (q.inexact) bad();
  for (const p of parts) {
    if (p?.type === 'text') {
      if (typeof p.text !== 'string' || p.text === '') bad();
      size += [...p.text].length;
    } else if (p?.type === 'data') {
      if (p.data === undefined || depth(p.data) > 24) bad();
      size += [...canon(p.data)].length;
    } else if (p?.type === 'file') {
      if ((p.path == null) === (p.blob == null) || p.path === '') bad();
      if (p.blob != null && !/^sha256:[0-9a-f]{64}$/.test(p.blob) || p.lines != null && !/^[0-9]+(-[0-9]+)?$/.test(p.lines)) bad();
    } else if (p?.type === 'url') {
      if (!/^https?:\/\//.test(p.url)) bad();
    } else bad();
  }
  if (size > CHARS) bad();
}

function send(q, at) {
  const s = sessionOf(q);
  checkShape(q);
  const { id, kind, parts } = q, reply_to = q.reply_to ?? null, isNew = NEW.includes(kind);
  const life = q.expires_in_s ?? (kind === 'ask' ? ASK_LIFE : null);
  // What the sender chose. `to` of an answer is ignored, so it is no part of it.
  const content = { from: s.agent, kind, to: isNew ? q.to ?? [] : [], parts, reply_to, timing: q.timing ?? 'soon', life };

  const first = db.messages[id];
  if (first) return same(first.content, content) ? { id, repeat: true } : refuse('conflict');
  const known = isNew ? checkNew(content, s, at) : checkAnswer(content);
  if (known) return { id: known, repeat: true };

  // R6: from here on nothing can refuse.
  const r = isNew ? null : db.requests[reply_to];
  const to = isNew ? content.to : [kind === 'cancel' ? r.debtor : r.requester];
  db.seq++;
  db.messages[id] = { id, seq: db.seq, from: s.agent, to, kind, reply_to, at, hops: reply_to ? db.messages[reply_to].hops + 1 : 0, content };
  if (kind !== 'cancel' || everGivenOut(r)) for (const name of to) enqueue(id, name, content.timing);
  if (REQUEST.includes(kind)) {
    db.requests[id] = { id, seq: db.seq, kind, requester: s.agent, debtor: to[0], state: 'open', ends: life === null ? null : at + life,
      reminders: 0, progress: 0, waitsFor: null, seenBy: null, acceptedBy: null, begun: false, retried: false };
    const about = db.requests[reply_to];
    if (about && about.debtor === s.agent && !closed(about)) about.waitsFor = id; // the newest question (N1)
  } else if (kind === 'accept') { r.state = 'accepted'; r.acceptedBy = id; r.begun = true; }
  else if (kind === 'progress') { r.progress++; r.reminders = 0; r.begun = true; }           // W2
  else if (CLOSES[kind]) finish(r, CLOSES[kind]);
  return { id, repeat: false };
}

// Both checks return the id of the message that this one repeats, or nothing.
function checkNew(m, s, at) {
  const request = REQUEST.includes(m.kind);
  const twin = request && allRequests().find((r) => !closed(r) && same(db.messages[r.id].content, m));
  if (twin) return twin.id;                                                  // R5; before every refusal
  if (request && m.to.length > 1) refuse('ambiguous_recipient');
  if (m.to.length === 0) refuse('unknown_recipient');
  const peers = m.to.map((name) => db.sessions[db.latest[name]]);
  if (peers.some((p) => !p || p.agent === s.agent || p.project !== s.project)) refuse('unknown_recipient');
  const about = db.messages[m.reply_to];
  if (m.reply_to !== null && !about) refuse('invalid');
  if (about && about.from !== s.agent && !about.to.includes(s.agent)) refuse('not_yours');
  if (m.kind === 'task' && (peers[0].state === 'gone' || !peers[0].tasksFrom.includes(s.agent))) refuse('denied');
  if (about && about.hops + 1 > HOPS) refuse('hop_limit');                   // W6
  const recent = Object.values(db.messages).filter((x) => x.from === s.agent && NEW.includes(x.kind) && x.at > at - 60);
  if (recent.length >= RATE) refuse('rate_limited');
}

function checkAnswer(m) {
  const r = db.requests[m.reply_to];
  if (!r) refuse('not_open');
  if (m.from !== (m.kind === 'cancel' ? r.requester : r.debtor)) refuse('not_yours'); // R2
  if (!FITS[m.kind].includes(r.kind)) refuse('invalid');
  if (CLOSES[m.kind]) {
    const twin = Object.values(db.messages).find((x) => same(x.content, m));
    if (twin) return twin.id;
  }
  if (closed(r)) refuse('not_open');
  if (m.kind === 'decline' && r.begun) refuse('denied');                      // R8
  if (CLOSES[m.kind]) return;
  if (withPerson(r)) refuse('denied');                                       // R3
  if (m.kind === 'accept' && r.state === 'accepted') return same(db.messages[r.acceptedBy].content, m) ? r.acceptedBy : refuse('not_open');
  if (m.kind === 'progress' && r.progress >= PROGRESS) refuse('denied');
}

// ---- taking --------------------------------------------------------------------------------

// Free at this point, whether or not attempts are left. D1, I1.
const free = (s, point, at) => db.deliveries.filter((d) => d.to === s.agent
  && (d.state === 'queued' || d.state === 'claimed' && (at >= d.leaseEnds || d.session !== s.label))
  && (point !== 'working' || d.timing === 'soon')
  && (d.notice || !db.requests[d.message] || live(db.requests[d.message])));

function pending(q, at) {
  const s = sessionOf(q);
  if (s.state === 'working') return free(s, 'working', at).length > 0;
  return s.state === 'idle' && (free(s, 'idle', at).length > 0 || due(s.agent).some((r) => r.reminders < REMINDERS));
}

function take(q, at) {
  const s = sessionOf(q), { point } = q, rest = point === 'turn_end' || point === 'idle';
  if (point === 'idle' && s.state === 'blocked') return [];                  // D6
  const tired = point === 'turn_end' && s.prolonged >= PROLONG;
  const items = tired ? [] : gather(s, point, q.claim, at);
  s.state = items.length || !rest ? 'working' : 'idle';
  if (point === 'idle' || point === 'turn_end' && !items.length) s.prolonged = 0;
  else if (point === 'turn_end') s.prolonged++;
  return items;
}

function gather(s, point, claim, at) {
  const items = [], shown = new Set();
  const show = (r, item) => {
    shown.add(r.id);
    r.seenBy = s.label;
    items.push(r.retried ? { ...item, check_first: true } : item);           // I3
  };
  const batch = [];
  for (const d of free(s, point, at)) if (d.attempts < ATTEMPTS) batch.push(d); else fail(d);

  db.claims[claim] = [];
  for (const d of batch) {
    const repeat = d.number > 0;                                             // D4
    Object.assign(d, { state: 'claimed', number: d.number + 1, attempts: d.attempts + 1, session: s.label, leaseEnds: at + LEASE }); // D2
    db.claims[claim].push({ seq: d.seq, to: d.to, number: d.number });
    const r = !d.notice && db.requests[d.message];
    if (d.notice) items.push({ notice: d.message });
    else if (r) show(r, { message: d.message, repeat });
    else items.push({ message: d.message, repeat });

    // The request that waited comes along, once its question is closed.
    const question = d.notice ? d.message : db.messages[d.message].reply_to;
    const back = question && owed(s.agent).find((x) => x.waitsFor === question);
    if (back && !paused(back) && !shown.has(back.id)) show(back, { with: back.id });
  }

  if (point === 'inbox' || point !== 'working' && !batch.length) {
    if (point !== 'inbox') escalateSpent(s.agent);                           // W1
    for (const r of point === 'inbox' ? owed(s.agent) : due(s.agent)) {
      if (shown.has(r.id)) continue;
      const interrupted = r.seenBy !== s.label;
      if (point !== 'inbox' || interrupted && r.reminders < REMINDERS) r.reminders++;
      show(r, { owed: r.id, interrupted });
    }
  }
  return items;
}

function confirm(q) {                                                        // D3
  const s = sessionOf(q);
  for (const c of db.claims[q.claim] ?? []) {
    const d = db.deliveries.find((x) => x.seq === c.seq && x.to === c.to);
    if (d.state === 'claimed' && d.number === c.number && d.session === s.label) d.state = 'injected';
  }
}

// ---- the person ----------------------------------------------------------------------------

function retry(q) {
  const r = db.requests[q.id];
  if (!r || !withPerson(r)) refuse('not_open');
  if (!allowed(r)) refuse('denied');                                         // R7
  Object.assign(r, { state: 'open', reminders: 0, begun: false, retried: true });
  Object.assign(deliveryOf(r), { state: 'queued', attempts: 0, session: null }); // the number stays: D2
}

function close(q) {
  const r = db.requests[q.id];
  if (!r || closed(r)) refuse('not_open');
  const told = everGivenOut(r) ? [r.requester, r.debtor] : [r.requester];
  finish(r, 'cancelled');
  for (const agent of told) tell(agent, r.id, 'closed');
}

// ---- reading conversations -----------------------------------------------------------------

// `of` is a message id in the driver; the method itself takes its seq as `before` or `after`.
function messages(q) {
  const of = q.of == null ? null : db.messages[q.of];
  if (of === undefined || q.side != null && !of) return null;                // README: whoever asks
  if (q.session != null) refuse('denied');                                   // only for the person
  const limit = q.limit ?? 100;
  if (!Number.isInteger(limit) || limit < 1 || limit > 200) refuse('invalid');
  const all = [...Object.values(db.messages).map((m) => ({ seq: m.seq, item: { message: m.id } })),
    ...db.deliveries.filter((d) => d.notice).map((d) => ({ seq: d.seq, item: { notice: d.message } }))].sort((a, b) => a.seq - b.seq);
  const range = all.filter((x) => q.side === 'after' ? x.seq > of.seq : q.side === 'before' ? x.seq < of.seq : true);
  const page = q.side === 'after' ? range.slice(0, limit) : range.slice(-limit);
  return { items: page.map((x) => x.item), more: range.length > page.length };
}

// ---- the driver ----------------------------------------------------------------------------

const ops = {
  open, conversation, state, send, pending, take, confirm, tick, retry, close, messages,
  requests: () => Object.fromEntries(allRequests().map((r) => [r.id, r.state])),
  agents: () => Object.fromEntries(Object.entries(db.latest).map(([name, label]) => [name, db.sessions[label].state])),
  restart() { db = JSON.parse(JSON.stringify(db)); },
};

// A line ends at a line feed and nowhere else. Node's readline also ends one at U+2028, which a text may contain.
async function* lines(input) {
  let rest = '';
  for await (const chunk of input.setEncoding('utf8')) { const all = (rest + chunk).split('\n'); rest = all.pop(); yield* all; }
  if (rest) yield rest;
}

for await (const line of lines(process.stdin)) {
  if (!line.trim()) continue;
  // 02 Parts: an integer that a double cannot hold is refused, and so is half of a surrogate pair. Only the text shows the first.
  let inexact = false;
  const q = JSON.parse(line, (key, v, { source } = {}) => {
    if (typeof v === 'number' && /^-?\d+$/.test(source) && String(v) !== source && v !== 0 || typeof v === 'string' && !v.isWellFormed() || !key.isWellFormed()) inexact = true;
    return v;
  });
  q.inexact = inexact;
  let answer;
  try { answer = { ok: ops[q.op](q, q.at) ?? null }; }
  catch (e) { if (!e?.refused) throw e; answer = { error: e.refused }; }
  process.stdout.write(JSON.stringify(answer) + '\n');
}
