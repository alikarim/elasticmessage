// Recomputes every message hash without any of the Rust code: canonical JSON (RFC 8785) + SHA-256.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
const canon = v => Array.isArray(v) ? `[${v.map(canon)}]` : v && typeof v === "object"
  ? `{${Object.keys(v).sort().map(k => JSON.stringify(k) + ":" + canon(v[k]))}}` : JSON.stringify(v);
const rows = readFileSync("report/vectors.jsonl", "utf8").trim().split("\n").map(l => JSON.parse(l));
const bad = rows.filter(r => createHash("sha256").update(canon(JSON.parse(r.message))).digest("hex") !== r.sha256);
console.log(`${rows.length - bad.length} of ${rows.length} hashes agree with an independent implementation`);
bad.slice(0, 5).forEach(r => console.log("  differs:", r.message.slice(0, 160)));
process.exit(bad.length || !rows.length ? 1 : 0);
