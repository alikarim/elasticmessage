// A reader of em/0.3 messages, written from specs/02 and the schema alone. See README.md.
import { createHash } from 'node:crypto';

const NEW = ['inform', 'ask', 'task'], ANSWER = ['accept', 'progress', 'reply', 'done', 'failed', 'decline', 'cancel'];
const ID = /^msg_[0-9A-Z]{10,26}$/, THREAD = /^thr_[0-9A-Z]{10,26}$/, NAME = /^[a-z][a-z0-9-]{0,31}$/;
const META = /^(traceparent|tracestate|[a-z0-9_-]+(\.[a-z0-9_-]+)+)$/;
const FIELDS = { text: ['text'], data: ['data', 'media_type'], file: ['path', 'blob', 'media_type', 'lines'], url: ['url', 'media_type'] };

// RFC 8785. JSON.stringify already writes numbers and strings as it asks.
const canon = (v) => Array.isArray(v) ? `[${v.map(canon)}]` : v && typeof v === 'object'
  ? `{${Object.keys(v).sort().map((k) => JSON.stringify(k) + ':' + canon(v[k]))}}` : JSON.stringify(v);
const depth = (v) => (v && typeof v === 'object' ? 1 + Math.max(0, ...Object.values(v).map(depth)) : 0);
const whole = (v, least) => Number.isInteger(v) && v >= least;
const string = (v) => typeof v === 'string';
const object = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const must = (ok) => { if (!ok) throw 'refused'; };

function parse(text) {
  return JSON.parse(text, (key, v, { source } = {}) => {
    must(key.isWellFormed() && (!string(v) || v.isWellFormed()));
    must(typeof v !== 'number' || !/^-?\d+$/.test(source) || v === 0 || String(v) === source); // exact as a double
    return v;
  });
}

function part(p) {
  must(object(p) && Object.hasOwn(FIELDS, p.type));
  if (p.media_type != null) must(string(p.media_type));
  let size = 0;
  if (p.type === 'text') { must(string(p.text) && p.text !== ''); size = [...p.text].length; }
  if (p.type === 'data') { must(p.data !== undefined && depth(p.data) <= 24); size = [...canon(p.data)].length; }
  if (p.type === 'file') {
    must((p.path == null) !== (p.blob == null));
    if (p.path != null) must(string(p.path) && p.path !== '');
    if (p.blob != null) must(/^sha256:[0-9a-f]{64}$/.test(p.blob));
    if (p.lines != null) must(/^[0-9]+(-[0-9]+)?$/.test(p.lines));
  }
  if (p.type === 'url') must(string(p.url) && /^https?:\/\//.test(p.url));
  const known = { type: p.type };
  for (const f of FIELDS[p.type]) if (p[f] != null || f === 'data') known[f] = p[f];
  return [known, size];
}

function read(text) {
  const m = parse(text);
  must(object(m) && m.v === 'em/0.3');
  must(NEW.includes(m.kind) || ANSWER.includes(m.kind));
  must(ID.test(m.id) && THREAD.test(m.thread) && string(m.from) && NAME.test(m.from) && whole(m.seq, 1) && whole(m.hops, 0) && string(m.created_at));
  must(Array.isArray(m.to) && m.to.length > 0 && m.to.every((n) => string(n) && NAME.test(n.replace(/^[@#]/, ''))));
  must(new Set(m.to).size === m.to.length);
  if (m.kind === 'ask' || m.kind === 'task') must(m.to.length === 1);
  if (m.reply_to != null) must(ID.test(m.reply_to)); else must(NEW.includes(m.kind));
  if (NEW.includes(m.kind)) must(m.hops <= 8);
  must([undefined, 'soon', 'turn_end'].includes(m.timing));
  // Page 02: which kind can have which limit. A limit elsewhere is refused.
  const limits = { deliver_within_s: ['inform', 'ask', 'task'], start_within_s: ['task'], expires_in_s: ['ask', 'task'] };
  for (const f in limits) if (m[f] != null) must(limits[f].includes(m.kind) && whole(m[f], 1));
  // A2 to A5: on an answer, on a question or task about a request, and on a notice of the broker.
  if (m.attempt != null) must(whole(m.attempt, 1) && (m.from === 'broker' || (m.reply_to != null && !['inform', 'cancel'].includes(m.kind))));
  if (m.origin != null) must(object(m.origin) && ['protocol', 'source', 'id'].every((f) => string(m.origin[f])));
  if (m.meta !== undefined) must(object(m.meta) && Object.keys(m.meta).every((k) => META.test(k)) && Object.values(m.meta).every((v) => depth(v) <= 24));
  must(Array.isArray(m.parts) && m.parts.length > 0);
  const parts = m.parts.map(part);
  must(parts.reduce((n, [, size]) => n + size, 0) <= 8000);

  // What is hashed: known fields only, without defaults and empty ones.
  const h = { parts: parts.map(([p]) => p) };
  for (const f of ['v', 'id', 'seq', 'thread', 'from', 'to', 'kind', 'hops', 'created_at']) h[f] = m[f];
  for (const f of ['reply_to', 'deliver_within_s', 'start_within_s', 'expires_in_s']) if (m[f] != null) h[f] = m[f];
  if (m.attempt != null && m.attempt !== 1) h.attempt = m.attempt;
  if (m.origin != null) h.origin = { protocol: m.origin.protocol, source: m.origin.source, id: m.origin.id };
  if (m.timing === 'turn_end') h.timing = m.timing;
  if (m.meta && Object.keys(m.meta).length) h.meta = m.meta;
  return createHash('sha256').update(canon(h)).digest('hex');
}

// A line ends at a line feed and nowhere else. Node's readline also ends one at U+2028, which a text may contain.
async function* lines(input) {
  let rest = '';
  for await (const chunk of input.setEncoding('utf8')) { const all = (rest + chunk).split('\n'); rest = all.pop(); yield* all; }
  if (rest) yield rest;
}

// Without the original token a rounded integer looks like a valid, different value.
if (JSON.parse('9007199254740993', (_key, _value, context) => context?.source) !== '9007199254740993') {
  throw new Error('The message reader needs JSON.parse source support (Node.js 22 or newer).');
}

for await (const line of lines(process.stdin)) {
  let answer;
  try { answer = { hash: read(line) }; } catch (e) { if (e !== 'refused' && !(e instanceof SyntaxError)) throw e; answer = { refused: true }; }
  process.stdout.write(JSON.stringify(answer) + '\n');
}
