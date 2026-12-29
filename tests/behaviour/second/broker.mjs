// A broker for em/0.3 written from the specification alone, in memory, with the driver of ../README.md.
// T, A, D, S, P, G, I, C, K are rules of specs/12-broker.md; "11 D3" is a rule of specs/11-guarantees.md, where it is
// called DG3 now; "note 3" is an entry of notes-4.md.
const LEASE = 5, ATTEMPTS = 5, HOPS = 8, REMINDERS = 2, PROGRESS = 5, PROLONG = 4, RATE = 20, ASK_LIFE = 1800, CHARS = 8000, FINDINGS = 5, KEY = 64;
const REASONS = ['needs_task', 'needs_person', 'unsafe', 'out_of_scope', 'private'];
const NEW = ['inform', 'ask', 'task'], REQUEST = ['ask', 'task'];
const CLOSES = { reply: 'answered', done: 'answered', failed: 'failed', decline: 'declined', cancel: 'cancelled' };
const FITS = { accept: ['task'], progress: ['task'], done: ['task'], reply: ['ask'], failed: REQUEST, decline: REQUEST, cancel: REQUEST };
const OUTCOMES = ['reply', 'done', 'failed', 'decline'];                       // P5
const NUMBERED = ['accept', 'progress', ...OUTCOMES];                          // these name the attempt (A2)
const LIMITS = { deliver_within_s: NEW, start_within_s: ['task'], expires_in_s: REQUEST }; // which kind may have which
const CAUSE = { delivery: 'undelivered', start: 'not_accepted', outcome: 'unresolved' };
const ID = /^msg_[0-9A-Z]{10,26}$/, NAME = /^[a-z][a-z0-9-]{0,31}$/;          // schema

const refuse = (name) => { throw { refused: name }; };
const canon = (v) => JSON.stringify(v, (_, x) => x && typeof x === 'object' && !Array.isArray(x)
  ? Object.fromEntries(Object.keys(x).sort().map((k) => [k, x[k]])) : x);
const same = (a, b) => canon(a) === canon(b);

// Everything that lasts. Plain JSON: `restart` writes it out and reads it back.
// A limit in it (d.deliverBy, r.startBy, r.outcomeBy) is the second at which it is over, and null when
// there is none, when it is met and when it has acted. So each acts once.
let now = 0;                                                                 // the second that is being dealt with
let db = { seq: 0, sessions: {}, latest: {}, messages: {}, requests: {}, deliveries: [], claims: {}, accepts: {}, names: {} };

const live = (r) => r.state === 'open' || r.state === 'accepted';
const withPerson = (r) => r.state === 'escalated' || r.state === 'uncertain';
const closed = (r) => !live(r) && !withPerson(r);
const allRequests = () => Object.values(db.requests).sort((a, b) => a.seq - b.seq);
const liveOf = (agent) => allRequests().filter((r) => r.debtor === agent && live(r));
const deliveryOf = (r) => db.deliveries.find((d) => d.message === r.id && !d.notice);
const givenOut = (r) => deliveryOf(r).claims.length > 0;                     // since the last asking; also what was released (D2)
const everGivenOut = (r) => deliveryOf(r).number > 0;                        // in any attempt
const running = (d) => d.state === 'claimed' && now < d.claimEnds;
const endClaim = (d) => { if (running(d)) d.claimEnds = now; };
// "May the work have begun?"
const mayHaveBegun = (r) => r.kind === 'task' && everGivenOut(r) && (r.start === null || r.everAccepted || r.progress > 0);
const paused = (r) => r.waitsFor !== null && !closed(db.requests[r.waitsFor]); // 11 W3
const owed = (agent) => liveOf(agent).filter((r) => deliveryOf(r).state === 'injected');
const due = (agent) => owed(agent).filter((r) => !paused(r));

// ---- what changes a request ----------------------------------------------------------------

function enqueue(message, to, timing = 'soon', notice = null, deliverBy = null) {
  db.deliveries.push({ seq: db.seq, message, to, timing, notice, deliverBy, state: 'queued', number: 0, attempts: 0, claimEnds: 0, pausedUntil: 0, claims: [] });
}

// `says` and `cause` only for the events of "Who is told". It names the attempt that the request has now (A5): tell after the change.
function tell(agent, about, says, cause = null, deliverBy = null) {
  const attempt = db.requests[about]?.attempt;
  db.seq++;
  enqueue(about, agent, 'soon', { ...says && { says, cause }, ...attempt > 1 && { attempt } }, deliverBy);
}

// Notices that `agent` has not confirmed are not handed over any more, and their numbers count for nothing (G3, P2).
function withdraw(agent, which) {
  for (const d of db.deliveries) if (d.notice && d.to === agent && (d.state === 'queued' || d.state === 'claimed') && which(d)) d.state = 'expired';
}
const howItStands = (d) => d.notice.says === 'how_does_it_stand';
const isCheck = (d) => d.notice?.says === 'check';

// What was said last in this attempt, else whether its check was confirmed (the calls: `checked`).
const said = (r) => r.findings.filter((f) => f.attempt === r.attempt);
const checkedOf = (r) => said(r).at(-1)?.found ?? (r.checkedBy ? 'asked' : null);
// C6: the checks that this session confirmed in this conversation, and about which nothing was said yet.
const unanswered = (s) => allRequests().filter((r) => withPerson(r) && checkedOf(r) === 'asked' && r.checkedBy.session === s.label && r.checkedBy.changes === s.changes);
const remindable = (s) => unanswered(s).filter((r) => r.reminders < REMINDERS && !paused(r)); // 11 W3

const withdrawCheck = (r) => withdraw(r.debtor, (d) => isCheck(d) && d.message === r.id);

function change(r, state, cause = null) {
  Object.assign(r, { state, cause });
  r.history.push([now, state, cause]);
}

function handOver(r, state, cause = null) {                                  // to the person: escalated, uncertain
  endClaim(deliveryOf(r));                                                   // stays `claimed`, but the claim is over
  change(r, state, cause);
}

function interrupt(r) {                                                      // I1: no cause
  handOver(r, 'uncertain');
  tell(r.requester, r.id, 'with_person');
  if (r.kind !== 'task') return;                                             // an `ask` never counts as interrupted
  r.interrupted = true;                                                      // this attempt, until it is given back
  // C1. Once in an attempt: only what is live is interrupted (C7). C2: a delivery limit that is still to come is its own too.
  tell(r.debtor, r.id, 'check', null, r.heard ? null : deliveryOf(r).deliverBy);
}
// I1: everything that `which` names of what the agent was given since the last asking. A task that is with the person
// already only counts as interrupted: its state and cause stay, and nobody is told or asked (C7: it gets no check).
function interruptAll(agent, which = () => true) {
  for (const r of allRequests()) {
    if (r.debtor !== agent || !givenOut(r) || !which(r)) continue;
    if (live(r)) interrupt(r);
    else if (withPerson(r) && r.kind === 'task') r.interrupted = true;
  }
}
function escalate(r) { handOver(r, 'escalated'); tell(r.requester, r.id); }  // as in em/0.2 (note 2)

function finish(r, state, cause = null) {                                    // 11 R1, D5
  change(r, state, cause);
  const d = deliveryOf(r);
  if (d.state === 'queued' || d.state === 'claimed') d.state = 'expired';
  withdrawCheck(r);                                                          // C8
}

function expire(r, cause) {                                                  // P3; "Who is told", rows 1 and 2
  finish(r, 'expired', cause);
  tell(r.requester, r.id, everGivenOut(r) ? 'maybe_seen' : 'not_seen', cause);
  if (everGivenOut(r)) tell(r.debtor, r.id, 'unwanted', cause);
}

function expireInform(d, cause) {                                            // only the sender is told
  Object.assign(d, { state: 'expired', deliverBy: null });
  tell(db.messages[d.message].from, d.message, d.number > 0 ? 'maybe_seen' : 'not_seen', cause);
}

function decide(r, cause) {                                                  // uncertain by a limit or by doubt
  // A live session has had it since the last asking: handed over to it and not released unshown.
  const had = deliveryOf(r).claims.some((c) => !c.released && db.sessions[c.session].state !== 'gone');
  handOver(r, 'uncertain', cause);
  const [sender, receiver] = cause !== CAUSE.outcome ? ['with_person', 'person_decides']
    : had ? ['running', 'how_does_it_stand'] : ['unclear', 'person_decides'];
  tell(r.requester, r.id, sender, cause);
  if (everGivenOut(r)) tell(r.debtor, r.id, receiver, cause);
}

function fail(d) {
  d.state = 'failed';
  if (d.notice) return;                                                      // nobody is told
  const r = db.requests[d.message];
  if (r) escalate(r); else tell(db.messages[d.message].from, d.message);
}

// ---- the limits ----------------------------------------------------------------------------

// T1: every limit that is over acts at its own moment, in the order of these moments; in the same second
// delivery, start, outcome; then in the order of the messages. T2: at exactly its moment it is over.
function limits() {
  const until = now;
  for (;;) {
    const over = [];
    const add = (moment, rank, seq, act) => { if (moment <= until) over.push({ moment, rank, seq, act }); };
    for (const d of db.deliveries) {
      const r = !d.notice && db.requests[d.message];                         // only a check is a notice with a limit (C2)
      if (d.deliverBy === null || (r ? closed(r) : d.state !== 'queued' && d.state !== 'claimed')) continue;
      add(d.state === 'claimed' ? Math.max(d.deliverBy, d.claimEnds) : d.deliverBy, 0, d.seq, // D1: it waits for a running claim
        () => r ? pass(r, 'delivery') : d.notice ? d.state = 'expired' : expireInform(d, CAUSE.delivery));
    }
    for (const r of allRequests()) {
      if (closed(r)) continue;                                               // D1: closing goes first
      if (r.startBy !== null) add(r.startBy, 1, r.seq, () => pass(r, 'start'));
      if (r.outcomeBy !== null) add(r.outcomeBy, 2, r.seq, () => pass(r, 'outcome'));
    }
    if (!over.length) break;
    const next = over.reduce((a, b) => (b.moment - a.moment || b.rank - a.rank || b.seq - a.seq) < 0 ? b : a);
    now = next.moment;
    next.act();
  }
  now = until;
}

function pass(r, limit) {                                                    // "When a limit passes"
  const d = deliveryOf(r);
  if (limit === 'delivery') {
    d.deliverBy = null;
    if (d.state === 'queued' || d.state === 'claimed') d.state = 'expired';
  } else r[limit === 'start' ? 'startBy' : 'outcomeBy'] = null;
  if (!mayHaveBegun(r)) expire(r, CAUSE[limit]);                             // every ask; S4
  else if (live(r)) decide(r, CAUSE[limit]);                                 // P1: nothing is cancelled
  else if (limit === 'outcome') tell(r.requester, r.id, 'overdue', CAUSE.outcome); // note 3
}

const escalateSpent = (agent) => { for (const r of due(agent)) if (r.reminders >= REMINDERS) escalate(r); };

// ---- sessions ------------------------------------------------------------------------------

function sessionOf(q) {
  const s = db.sessions[q.session];
  return s && s.state !== 'gone' ? s : refuse('denied');
}

// D8: whether the live session of the debtor, if there is one, takes this request from its sender.
function allowed(r) {
  const s = db.sessions[db.latest[r.debtor]];
  return r.kind !== 'task' || s.state === 'gone' || s.tasksFrom.includes(r.requester);
}

function open(q) {
  if (!NAME.test(q.agent) || q.agent === 'broker' || q.agent === 'user') refuse('invalid');
  const last = db.sessions[db.latest[q.agent]];
  if (last && (last.state !== 'gone' || last.project !== q.project)) refuse('denied');
  const conversation = q.conversation ?? null;
  db.sessions[q.session] = { label: q.session, agent: q.agent, project: q.project, tasksFrom: q.tasks_from ?? [], conversation, state: 'starting', prolonged: 0, changes: 0,
    opened: Object.keys(db.sessions).length };
  db.latest[q.agent] = q.session;
  for (const r of liveOf(q.agent)) {                                         // in one go, in the order of the messages
    if (givenOut(r) && (conversation === null || db.sessions[r.seenBy].conversation !== conversation)) interrupt(r); // I1, 11 I2
    else if (r.state === 'open' && !allowed(r)) escalate(r);                 // D8
  }
}

function conversation(q) {
  const s = sessionOf(q), name = q.conversation ?? null;
  if (name === null || name === s.conversation) return;
  if (s.conversation !== null) {                                             // I1: another conversation
    s.changes++;
    for (const r of liveOf(s.agent)) if (givenOut(r)) endClaim(deliveryOf(r));
    for (const d of db.deliveries) if (isCheck(d) && d.to === s.agent) endClaim(d); // C7: it waits for this one
    limits();                                                                // D1: the waiting limit first
    interruptAll(s.agent);
    withdraw(s.agent, howItStands);                                          // P2: it was for the conversation before
  }
  s.conversation = name;
}

function state(q) {
  const s = sessionOf(q);
  s.state = q.state;
  if (q.state !== 'blocked') s.prolonged = 0;
}

function endSession(s) {
  s.state = 'gone';
  for (const d of db.deliveries) if (d.claims.at(-1)?.session === s.label) endClaim(d); // may be handed over again
  limits();                                                                  // D1: the waiting limit first
  interruptAll(s.agent, (r) => r.kind === 'task');                           // I1
  withdraw(s.agent, howItStands);                                            // P2: nobody else is asked
}

const inOrder = (labels) => labels.map((x) => db.sessions[x]).filter(Boolean).sort((a, b) => a.opened - b.opened); // T1

function tick(q) {                                                           // the limits have acted already (T1)
  for (const s of inOrder(q.gone ?? [])) if (s.state !== 'gone') endSession(s);
  for (const s of inOrder(Object.values(db.latest))) {
    if (s.state === 'idle') escalateSpent(s.agent);                          // still needs the clock (note 8)
  }
}

function restart(q) {
  db = JSON.parse(JSON.stringify(db));                                       // T3: moments are stored, not what is left
  if (!q.computer) return;
  // T4: the claims end, the limits act, then the doubt, then the sessions end.
  for (const d of db.deliveries) endClaim(d);
  limits();
  for (const m of Object.values(db.messages).sort((a, b) => a.seq - b.seq)) {
    const r = db.requests[m.id];
    if (!r) {
      for (const d of db.deliveries) if (d.message === m.id && !d.notice && d.deliverBy !== null && (d.state === 'queued' || d.state === 'claimed')) expireInform(d, 'time_unknown');
      continue;
    }
    if (closed(r)) continue;
    r.doubt = true;                                                          // P5
    for (const d of db.deliveries) if (isCheck(d) && d.message === r.id && d.deliverBy !== null) withdrawCheck(r); // C2: nobody is told
    const unmet = deliveryOf(r).deliverBy !== null || r.startBy !== null;
    if (unmet && r.kind === 'ask') expire(r, 'time_unknown');
    else if (unmet && live(r)) decide(r, 'time_unknown');                    // its limits go on counting
  }
  for (const s of inOrder(Object.keys(db.sessions))) if (s.state !== 'gone') endSession(s);
}

// ---- sending -------------------------------------------------------------------------------

const isAttempt = (x) => Number.isInteger(x) && x >= 1;

const depth = (v) => (v && typeof v === 'object' ? 1 + Math.max(0, ...Object.values(v).map(depth)) : 0);

function checkShape(q) {                                                     // 02 Message, Parts, Refusals; the schema
  const bad = () => refuse('invalid');
  const { kind, parts, to = [] } = q;
  if (!ID.test(q.id) || !(NEW.includes(kind) || FITS[kind])) bad();
  if (![undefined, null, 'soon', 'turn_end'].includes(q.timing)) bad();
  for (const [name, kinds] of Object.entries(LIMITS)) {                      // whole seconds from 1 (note 9)
    if (q[name] != null && !(Number.isInteger(q[name]) && q[name] >= 1 && kinds.includes(kind))) bad();
  }
  const numbered = NUMBERED.includes(kind) || REQUEST.includes(kind) && q.reply_to != null;
  if (q.attempt != null && !(numbered && isAttempt(q.attempt))) bad();       // A3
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

// A2: an answer or a `cancel` that names receivers names exactly the other side, before anything else is looked at.
function checkOtherSide({ kind, to, reply_to }) {
  const r = db.requests[reply_to];
  if (NEW.includes(kind) || to == null || same(to, [])) return;
  if (r && !same(to, [kind === 'cancel' ? r.debtor : r.requester])) refuse('invalid');
}

// A repeated ask or task names what holds (P4).
function repeated(id) {
  const m = db.messages[id], r = db.requests[id];
  return r ? { id, repeat: true, state: r.state, created_at: m.at, deliver_within_s: m.content.deliver, start_within_s: r.start, expires_in_s: r.life } : { id, repeat: true };
}

// What an `accept` with this id, sent in that `attempt`, permits now (S2). For 0, the first reason that fits.
function permission(r, id, attempt) {
  const by = Math.min(r.asked + (r.start ?? Infinity), r.asked + (r.life ?? Infinity)); // whichever comes first
  const why = r.state !== 'accepted' || r.attempt !== attempt ? 'over' : r.permitted !== id ? 'taken' : r.start !== null && now >= by ? 'too_late' : null;
  return { state: r.state, attempt: r.attempt, left: why ? 0 : r.start === null ? null : by - now, why };
}

// The start limit is met. `by`: the `accept` that has the permission of this attempt, or the report that took it (S3).
function begin(r, by) { change(r, 'accepted'); Object.assign(r, { startBy: null, everAccepted: true, reported: true, permitted: by }); }

// The last asking: by sending it, or by giving it back (A1, G2). All three limits count from here.
function ask(r) {
  Object.assign(r, { attempt: r.attempt + 1, asked: now, reminders: 0, confirmedBy: null, interrupted: false, checkedBy: null, found: 0, reported: false, waitsFor: null, startBy: r.start && now + r.start, outcomeBy: r.life && now + r.life });
  change(r, 'open');
}

function send(q) {
  const s = sessionOf(q);
  checkShape(q);
  checkOtherSide(q);
  const { id, kind, parts } = q, reply_to = q.reply_to ?? null, isNew = NEW.includes(kind);
  // What the sender chose. `to` of an answer can only be the other side, so it is no part of it.
  const content = { from: s.agent, kind, to: isNew ? q.to ?? [] : [], parts, reply_to, timing: q.timing ?? 'soon', attempt: q.attempt ?? 1,
    deliver: q.deliver_within_s ?? null, start: q.start_within_s ?? null, life: q.expires_in_s ?? (kind === 'ask' ? ASK_LIFE : null) };

  // The same id: before the attempt or anything else is looked at (A2). `accepts`: every accept that was answered (S2).
  // `names`: the ids of repeats, each with the content that came with it (P4).
  const before = db.accepts[id] ?? db.names[id] ?? db.messages[id];
  if (before && !same(before.content, content)) refuse('conflict');          // also with other limits
  if (before && db.accepts[id]) return permission(db.requests[reply_to], id, content.attempt);
  if (before) return repeated(before.first ?? id);                           // changes nothing, not even what waits (A4)
  const first = isNew ? checkNew(content, s) : checkAnswer(content, s);
  if (first) {
    db.names[id] = { content, first };
    const about = waiting(content);
    if (about && about.waitsFor === null) about.waitsFor = first;            // A4: this attempt has waited for no question yet
    return repeated(first);
  }

  // 11 R6: from here on nothing can refuse.
  const r = isNew ? null : db.requests[reply_to];
  if (kind === 'accept') db.accepts[id] = { content };
  if (kind === 'accept' && r.state === 'accepted') return permission(r, id, content.attempt); // S2: changes nothing, is no message
  const to = isNew ? content.to : [kind === 'cancel' ? r.debtor : r.requester];
  db.seq++;
  const m = db.messages[id] = { id, seq: db.seq, from: s.agent, to, kind, reply_to, at: now, hops: reply_to ? db.messages[reply_to].hops + 1 : 0, content };
  if (kind !== 'cancel' || everGivenOut(r)) for (const name of to) enqueue(id, name, content.timing, null, content.deliver && now + content.deliver);
  if (REQUEST.includes(kind)) {
    // sent: P5. heard: a delivery was ever confirmed (D4). doubt: T4.
    const request = db.requests[id] = { id, seq: db.seq, kind, requester: s.agent, debtor: to[0], start: content.start, life: content.life, sent: now, attempt: 0,
      progress: 0, seenBy: null, heard: false, everAccepted: false, doubt: false, late: null, findings: [], history: [] };
    ask(request);
    const about = waiting(content);
    if (about) about.waitsFor = id;                                          // the newest question
  } else if (kind === 'accept') {
    begin(r, id);
    return permission(r, id, content.attempt);
  } else if (kind === 'progress') {
    Object.assign(r, { progress: r.progress + 1, reported: true, reminders: 0 }); // 11 W2
    if (r.state === 'open') begin(r, id);                                      // S3. With the person it stays there (P2)
  } else if (CLOSES[kind]) {
    if (OUTCOMES.includes(kind) && r.life !== null) r.late = m.late = now >= r.sent + r.life ? 'late' : r.doubt ? 'unknown' : null; // P5
    if (kind === 'done' && r.interrupted) m.interrupted = true;                // C9
    finish(r, CLOSES[kind]);                                                   // `done` without `accept` is one change (S3)
  }
  return { id, repeat: false };
}

// A4: the request that would wait for this question: one that its sender owes, in the present attempt.
function waiting(m) {
  const r = REQUEST.includes(m.kind) && db.requests[m.reply_to];
  return r && r.debtor === m.from && !closed(r) && m.attempt === r.attempt ? r : null;
}

// P2: the session that confirmed the text since the last asking, as long as its conversation has not changed (note 5).
const hasText = (r, s) => r.confirmedBy?.session === s.label && r.confirmedBy.changes === s.changes;

// A4: whoever may not do the work now may not have it done either (note 58).
const mayWork = (r, s) => r.state === 'open' ? r.confirmedBy !== null && r.start === null : !withPerson(r) || r.reported && hasText(r, s);

// Both checks return the id of the message that this one repeats, or nothing.
function checkNew(m, s) {
  const request = REQUEST.includes(m.kind);
  const work = m.kind === 'task' && db.requests[m.reply_to];                 // A4: only for work that is still wanted; before every repeat
  if (work && work.debtor === m.from && (closed(work) || m.attempt !== work.attempt)) refuse('not_open');
  if (work && work.debtor === m.from && !mayWork(work, s)) refuse('denied');
  const plain = (content) => ({ ...content, deliver: null, start: null, life: null, attempt: 1 }); // P4, A4: other limits or another attempt, the same request
  const twin = request && allRequests().find((r) => !closed(r) && same(plain(db.messages[r.id].content), plain(m)));
  if (twin) return twin.id;                                                  // 11 R5; before every refusal
  if (request && m.to.length > 1) refuse('ambiguous_recipient');
  if (m.to.length === 0) refuse('unknown_recipient');
  const peers = m.to.map((name) => db.sessions[db.latest[name]]);
  if (peers.some((p) => !p || p.agent === s.agent || p.project !== s.project)) refuse('unknown_recipient');
  const about = db.messages[m.reply_to];
  if (m.reply_to !== null && !about) refuse('invalid');
  if (about && about.from !== s.agent && !about.to.includes(s.agent)) refuse('not_yours');
  if (m.kind === 'task' && (peers[0].state === 'gone' || !peers[0].tasksFrom.includes(s.agent))) refuse('denied');
  if (about && about.hops + 1 > HOPS) refuse('hop_limit');                   // 11 W6
  const recent = Object.values(db.messages).filter((x) => x.from === s.agent && NEW.includes(x.kind) && x.at > now - 60);
  if (recent.length >= RATE) refuse('rate_limited');
}

function checkAnswer(m, s) {
  const r = db.requests[m.reply_to];
  if (!r) refuse('not_open');
  if (m.from !== (m.kind === 'cancel' ? r.requester : r.debtor)) refuse('not_yours'); // 11 R2
  if (!FITS[m.kind].includes(r.kind)) refuse('invalid');
  if (CLOSES[m.kind]) {
    const twin = Object.values(db.messages).find((x) => same(x.content, m));
    if (twin) return twin.id;
  }
  if (closed(r)) refuse('not_open');                                         // P3
  if (m.kind === 'cancel') return;                                           // A3: whatever the attempt
  if (m.attempt !== r.attempt) refuse('not_open');                           // A2 (note 23)
  if (!(withPerson(r) ? r.heard : r.confirmedBy)) refuse('denied');          // D5, S2, S3
  if (m.kind === 'decline' && r.reported) refuse('denied');                  // S3: it says that nobody began a task
  if (r.interrupted && (m.kind === 'failed' || m.kind === 'decline')) refuse('denied'); // C4: a conclusion goes to the person
  if (CLOSES[m.kind]) return;                                                // P2: from any session
  if (withPerson(r)) {
    if (m.kind === 'accept') refuse('denied');                               // 11 R3
    if (!hasText(r, s)) refuse('denied');                                    // P2
  }
  if (m.kind === 'progress' && r.progress >= PROGRESS) refuse('denied');     // in all: giving back does not renew them
}

// ---- taking --------------------------------------------------------------------------------

// D3: the seconds until the first limit would act if nothing else happened, just after handing over. The delivery limit
// waits for the claim (D1). What is only shown again has no claim, and its delivery limit is met.
function secondsLeft(r, d = null) {
  const moments = [d?.deliverBy && Math.max(d.deliverBy, d.claimEnds), r?.startBy, r?.outcomeBy].filter((x) => x != null);
  return moments.length ? Math.min(...moments) - now : null;
}

// A6: the tasks that the receiver of this request gave on for it, not closed yet, and perhaps no longer wanted.
const openTasks = (r) => allRequests().filter((x) => x.kind === 'task' && x.requester === r.debtor && db.messages[x.id].reply_to === r.id && !closed(x)
  && (['cancelled', 'expired'].includes(r.state) || !closed(r) && db.messages[x.id].content.attempt < r.attempt && x.id !== r.waitsFor)).map((x) => x.id);

// Free at this point, whether or not attempts are left. A lease needs no clock, nor do the 5 seconds after a release (D2).
const free = (s, point) => db.deliveries.filter((d) => d.to === s.agent
  && (d.state === 'queued' || d.state === 'claimed' && !running(d) && now >= d.pausedUntil)
  && (point !== 'working' || d.timing === 'soon')
  && (!isCheck(d) || s.tasksFrom.includes(db.requests[d.message].requester)) // C1: for every other session it does not exist
  && (d.notice || !db.requests[d.message] || db.requests[d.message].state === 'open')); // D7

// D9: an `accept` wakes nobody and does not prolong a turn. At rest it only comes along with what is handed over.
const quiet = (d) => !d.notice && db.messages[d.message].kind === 'accept';

function pending(q) {
  const s = sessionOf(q);
  if (s.state === 'working') return free(s, 'working').length > 0;
  return s.state === 'idle' && (free(s, 'idle').some((d) => !quiet(d)) || due(s.agent).some((r) => r.reminders < REMINDERS) || remindable(s).length > 0);
}

const rest = (point) => point === 'turn_end' || point === 'idle';

function take(q) {
  const s = sessionOf(q), { point } = q;
  if (point === 'idle' && s.state === 'blocked') return [];                  // 11 D6
  const tired = point === 'turn_end' && s.prolonged >= PROLONG;
  const items = tired ? [] : gather(s, point, q.claim);
  s.state = items.length || !rest(point) ? 'working' : 'idle';
  if (point === 'idle' || point === 'turn_end' && !items.length) s.prolonged = 0;
  else if (point === 'turn_end') s.prolonged++;
  return items;
}

function gather(s, point, claim) {
  const items = [], shown = new Set();
  const show = (r, item) => {
    shown.add(r.id);
    r.seenBy = s.label;
    items.push(r.attempt > 1 ? { ...item, check_first: true, attempt: r.attempt } : item); // 11 I3, A1
  };
  const batch = [];
  let ready = free(s, point);
  if (rest(point) && !ready.some((d) => !quiet(d) && d.attempts < ATTEMPTS)) ready = ready.filter((d) => !quiet(d)); // D9 (notes 60, 61)
  for (const d of ready) if (d.attempts < ATTEMPTS) batch.push(d); else fail(d);

  db.claims[claim] = [];
  for (const d of batch) {
    const repeat = d.number > 0;                                             // 11 D4
    Object.assign(d, { state: 'claimed', number: d.number + 1, attempts: d.attempts + 1, claimEnds: now + LEASE }); // 11 D2
    d.claims.push({ number: d.number, session: s.label, changes: s.changes, released: false });
    db.claims[claim][items.length] = { seq: d.seq, to: d.to, number: d.number }; // at the item's position
    const r = !d.notice && db.requests[d.message];
    const m = db.messages[d.message], { late, interrupted } = m, about = db.requests[!d.notice && m.kind === 'cancel' ? m.reply_to : d.message]; // a notice about a `cancel` is about no request
    const left = secondsLeft(r, d);                                          // of the notices only a check can have a limit, and no other than this (C2)
    const open_tasks = about?.debtor === s.agent ? openTasks(about) : [], more = open_tasks.length > 0 && { open_tasks }; // A6
    if (d.notice) items.push({ notice: d.message, left, state: about?.state ?? null, ...d.notice, ...more });
    else if (r) show(r, { message: d.message, repeat, left, ...more });
    else items.push({ message: d.message, repeat, left, ...late && { late }, ...interrupted && { interrupted }, ...more });

    // The request that waited comes along, once its question is closed.
    const question = d.notice ? d.message : db.messages[d.message].reply_to;
    const back = question && owed(s.agent).find((x) => x.waitsFor === question);
    if (back && !paused(back) && !shown.has(back.id)) show(back, { with: back.id, left: secondsLeft(back) });
  }

  if (point === 'inbox' || point !== 'working' && !batch.length) {
    if (point !== 'inbox') escalateSpent(s.agent);                           // 11 W1
    for (const r of point === 'inbox' ? owed(s.agent) : due(s.agent)) {
      if (shown.has(r.id)) continue;
      const interrupted = r.seenBy !== s.label;
      if (point !== 'inbox' || interrupted && r.reminders < REMINDERS) r.reminders++;
      show(r, { owed: r.id, interrupted, left: secondsLeft(r) });
    }
    // Leave the final continuation available for deliveries and owed requests.
    if (point === 'turn_end' && s.prolonged === PROLONG - 1) return items;
    // C6: at rest only if there was nothing else to give, a request that is owed included (note 38). An inbox does not count.
    for (const r of point === 'inbox' ? unanswered(s) : items.length ? [] : remindable(s)) {
      if (point !== 'inbox') r.reminders++;
      items.push({ check: r.id, left: null, state: r.state, ...r.attempt > 1 && { attempt: r.attempt } });
    }
  }
  return items;
}

// The claims at the positions `items` of what was taken under this label, if this session holds them.
function claimsOf(q) {
  const s = sessionOf(q), all = db.claims[q.claim] ?? [];
  return (q.items ? q.items.map((i) => all[i]) : all).filter(Boolean).map((c) => {
    const d = db.deliveries.find((x) => x.seq === c.seq && x.to === c.to);
    return { d, c: d.claims.find((x) => x.number === c.number && x.session === s.label && !x.released), latest: c.number === d.number };
  }).filter((x) => x.c);                                                     // given back or released: counts for nothing
}

function confirm(q) {
  for (const { d, c, latest } of claimsOf(q)) {
    if (isCheck(d)) { if (latest && d.state === 'claimed') confirmCheck(d, c, q.session); continue; }
    const r = !d.notice && db.requests[d.message];
    if (!(r && withPerson(r)) && !(latest && d.state === 'claimed')) continue; // D6: with the person, any claim that was shown
    // The limits have acted already: one that is left is not over, or waits for this very claim. So this is in time.
    if (latest) d.deliverBy = null;                                          // (note 6)
    d.state = 'injected';
    if (!r) continue;
    Object.assign(r, { heard: true, confirmedBy: { session: c.session, changes: c.changes } });
    for (const x of db.deliveries) if (isCheck(x) && x.message === r.id) x.deliverBy = null; // C2: the text is visible in another way (D6)
  }
}

// C3: the text counts as shown, but no limit is met and nothing is permitted.
function confirmCheck(d, c, session) {
  if (c.changes !== db.sessions[session].changes) return;                    // C7: it waits for the present conversation
  Object.assign(d, { state: 'injected', deliverBy: null });
  Object.assign(db.requests[d.message], { heard: true, reminders: 0, checkedBy: { session: c.session, changes: c.changes } });
}

function release(q) {                                                        // D2
  for (const { d, c, latest } of claimsOf(q)) {
    if (!latest || !running(d)) continue;                                    // too late: nothing changes (note 17)
    c.released = true;                                                       // still handed over, but no attempt
    endClaim(d);
    d.attempts--;
    d.pausedUntil = now + LEASE;                                             // for every session; a limit does not wait for it
  }
  limits();                                                                  // one that waited for it acts now (note 7)
}

// ---- what the receiver found (C4, C5) ---------------------------------------------------------

function checked(q) {                                                        // from any session of the receiver
  const s = sessionOf(q), { key, found, note } = q;
  if (!['not_done', 'unclear'].includes(found) || q.attempt != null && !isAttempt(q.attempt)) refuse('invalid');
  const text = (x, most) => typeof x === 'string' && x !== '' && [...x].length <= most;
  if (!text(key, KEY) || !text(note, CHARS) || q.inexact) refuse('invalid');
  const r = db.requests[q.id];
  if (!r) refuse('not_open');
  if (r.debtor !== s.agent) refuse('not_yours');
  if (closed(r) || (q.attempt ?? 1) !== r.attempt) refuse('not_open');
  if (!r.interrupted || !r.heard) refuse('denied');
  const before = said(r).find((f) => f.key === key);
  if (before && (before.found !== found || before.note !== note)) refuse('conflict');
  if (before) return;                                                        // sent again: it covers up nothing newer
  r.findings.push({ attempt: r.attempt, key, found, note, at: now });        // the state stays
  r.found++;                                                                 // all are counted, the newest are kept (note 62)
  if (said(r).length > FINDINGS) r.findings.splice(r.findings.indexOf(said(r)[0]), 1);
  withdrawCheck(r);                                                          // C8
}

// ---- the person ----------------------------------------------------------------------------

// The request that the person decides about. The decision names its present attempt (A2); left out, it means 1.
// Then how many findings of this attempt had been reported when the person was shown them; left out, it means 0.
function decided(q) {
  if (q.attempt != null && !isAttempt(q.attempt)) refuse('invalid');
  if (q.findings != null && q.findings !== 'all' && !(Number.isInteger(q.findings) && q.findings >= 0)) refuse('invalid');
  const r = db.requests[q.id];
  if (!r || closed(r) || r.attempt !== (q.attempt ?? 1)) refuse('not_open');
  const shown = q.findings === 'all' ? r.found : q.findings ?? 0;
  if (shown !== r.found) refuse(shown < r.found ? 'conflict' : 'invalid');
  return r;
}

function retry(q) {                                                          // G1: whichever limit has passed
  const r = decided(q);
  if (!withPerson(r)) refuse('not_open');
  if (!allowed(r)) refuse('denied');                                         // D8
  const d = deliveryOf(r), { deliver } = db.messages[r.id].content;
  ask(r);                                                                    // G2: what was permitted before is gone
  Object.assign(d, { state: 'queued', attempts: 0, claims: [], deliverBy: deliver && now + deliver, pausedUntil: 0 }); // the number stays: 11 D2; the pause does not: 11 D2
  // G3: what the agent has not confirmed about the attempt before is withdrawn. What it was given then counts for nothing.
  withdraw(r.debtor, (n) => n.message === r.id);
  tell(r.requester, r.id, 'given_back');
}

function close(q) {
  const r = decided(q), told = everGivenOut(r) ? [r.requester, r.debtor] : [r.requester];
  finish(r, 'cancelled');
  for (const agent of told) tell(agent, r.id);
}

// ---- reading ---------------------------------------------------------------------------------

function sees(q) {                                                           // D4
  const agent = q.session == null ? null : sessionOf(q).agent, r = db.requests[q.id];
  if (!r || agent !== null && agent !== r.requester && agent !== r.debtor) return null;
  return agent !== r.debtor || r.heard;
}

function findings(q) {                                                       // C5: only the person and the receiver read them
  const agent = q.session == null ? null : sessionOf(q).agent, r = db.requests[q.id];
  return r && (agent === null || agent === r.debtor) ? r.findings.map((f) => [f.attempt, f.found, f.note]) : null;
}

function request(q) {
  const seen = sees(q), r = db.requests[q.id];
  if (seen === null) return null;
  const mine = q.session == null || sessionOf(q).agent === r.debtor;         // C5: the sender does not see `checked`
  return { state: r.state, attempt: r.attempt, cause: r.cause, late: r.late, interrupted: r.interrupted, ...mine && { checked: checkedOf(r) } };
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

// What a stored message says. `thread`: named by its first message (02 Message: a thread is inherited through `reply_to`).
function stored({ id }) {
  const m = db.messages[id]; if (!m) return null;
  let first = m; while (first.reply_to) first = db.messages[first.reply_to];
  const { parts, timing, attempt, deliver, start, life } = m.content;
  return { from: m.from, to: m.to, kind: m.kind, parts, reply_to: m.reply_to, thread: first.id, hops: m.hops, timing, attempt, expires_in_s: life, deliver_within_s: deliver, start_within_s: start };
}

// ---- the driver ----------------------------------------------------------------------------

const ops = {
  open, conversation, state, send, pending, take, confirm, release, tick, retry, close, checked, findings, messages, restart, sees, request, stored,
  history: ({ id }) => db.requests[id]?.history,
  requests: () => Object.fromEntries(allRequests().map((r) => [r.id, r.state])),
  agents: () => Object.fromEntries(Object.entries(db.latest).map(([name, label]) => [name, db.sessions[label].state])),
};

// A line ends at a line feed and nowhere else. Node's readline also ends one at U+2028, which a text may contain.
async function* lines(input) {
  let rest = '';
  for await (const chunk of input.setEncoding('utf8')) { const all = (rest + chunk).split('\n'); rest = all.pop(); yield* all; }
  if (rest) yield rest;
}

// Without the original token a rounded integer looks like a valid, different value.
if (JSON.parse('9007199254740993', (_key, _value, context) => context?.source) !== '9007199254740993') {
  throw new Error('The second broker needs JSON.parse source support (Node.js 22 or newer).');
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
  now = q.at;
  limits();                                                                  // T1: before anything else, also if the line is refused
  let answer;
  try { answer = { ok: ops[q.op](q) ?? null }; }
  catch (e) { if (!e?.refused) throw e; answer = { error: e.refused }; }
  process.stdout.write(JSON.stringify(answer) + '\n');
}
