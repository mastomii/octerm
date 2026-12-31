// Octerm sync relay. Runs as a Cloudflare Worker with one D1 database bound as `DB`.
//
// The worker never sees plain data: every item arrives sealed by the devices (XChaCha/ChaCha20-
// Poly1305 under a vault key that never leaves them). It keeps rows, hands out revisions, checks
// device tokens and relays the pairing handshake. Tokens and the recovery secret are stored as
// SHA-256 hashes only.
//
// The first device is the main device. Only the main device adds devices (pairing), removes
// other devices or makes a new recovery key, and nobody can remove it from elsewhere: a lost or stolen phone cannot lock the
// owner out. Moving the main role to another device takes the recovery key.
//
// Device tokens rotate: a device asks for a new token now and then (POST /v1/token). The new one
// waits in `pending_tokens` and replaces the old one the first time it is used, so a reply lost on
// the way never locks the device out, and a copied old token stops working.
//
// Requests are rate limited per address in the isolate's memory before anything touches D1. That
// stops guessing and keeps a flood away from the database; it cannot stop the requests themselves
// from reaching the worker (only Cloudflare can, in front of it).

const SCHEMA = [
  "CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v INTEGER NOT NULL)",
  "INSERT OR IGNORE INTO meta (k, v) VALUES ('rev', 0)",
  "CREATE TABLE IF NOT EXISTS vault (id INTEGER PRIMARY KEY CHECK(id=1), epoch INTEGER NOT NULL, job TEXT NOT NULL, digest TEXT NOT NULL)",
  "INSERT OR IGNORE INTO vault VALUES (1,1,'','')",
  "CREATE TABLE IF NOT EXISTS recipients (device TEXT PRIMARY KEY, pub TEXT NOT NULL, proof TEXT NOT NULL, envelope TEXT NOT NULL)",
  "CREATE TABLE IF NOT EXISTS staged (rev INTEGER PRIMARY KEY, blob TEXT NOT NULL)",
  "CREATE TABLE IF NOT EXISTS vault_guard (ok INTEGER CONSTRAINT current_vault CHECK(ok=1))",
  "CREATE TABLE IF NOT EXISTS items (kind TEXT NOT NULL, id TEXT NOT NULL, rev INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, blob TEXT NOT NULL, device TEXT NOT NULL, updated INTEGER NOT NULL, PRIMARY KEY (kind, id))",
  "CREATE INDEX IF NOT EXISTS items_rev ON items (rev)",
  "CREATE TABLE IF NOT EXISTS devices (id TEXT PRIMARY KEY, name TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE, created INTEGER NOT NULL, seen INTEGER NOT NULL)",
  "CREATE TABLE IF NOT EXISTS recovery (id INTEGER PRIMARY KEY CHECK (id = 1), auth_hash TEXT NOT NULL, wrapped TEXT NOT NULL)",
  "CREATE TABLE IF NOT EXISTS pending_tokens (device TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE, created INTEGER NOT NULL)",
  "CREATE TABLE IF NOT EXISTS master (id INTEGER PRIMARY KEY CHECK (id = 1), device TEXT NOT NULL)",
  "CREATE TABLE IF NOT EXISTS pairing (code TEXT PRIMARY KEY, owner TEXT NOT NULL, owner_pub TEXT NOT NULL, created INTEGER NOT NULL, joiner_pub TEXT, joiner_name TEXT, sealed TEXT, device_id TEXT, token TEXT)",
];

const PAIR_TTL_MS = 10 * 60 * 1000;
const PAGE = 500;
const MAX_BLOB = 256 * 1024;
// Raised when the app needs a newer worker: the app then offers to update it (version 2 added
// the main device, version 3 token rotation and rate limits, version 4 pairing only from the
// main device).
const VERSION = 6;

// Requests per address per minute. Pairing polls every 1.5 s, so 40 a minute is normal there.
const LIMITS = {
  public: 120, // ping, joining, pairing results
  recover: 10, // recovery key attempts
  badToken: 20, // requests with a token that is not (or no longer) valid
  signedIn: 600, // everything a signed-in device does
};
const WINDOW_MS = 60 * 1000;
const hits = new Map();

// Count one request in `bucket` for `who`; false once the limit for this minute is reached.
function allow(bucket, who) {
  const now = Date.now();
  const key = bucket + "|" + who;
  let h = hits.get(key);
  if (!h || now - h.start >= WINDOW_MS) {
    h = { start: now, n: 0 };
    hits.set(key, h);
  }
  h.n += 1;
  if (hits.size > 5000) {
    for (const [k, v] of hits) if (now - v.start >= WINDOW_MS) hits.delete(k);
  }
  return h.n <= LIMITS[bucket];
}

function peek(bucket, who) {
  const h = hits.get(bucket + "|" + who);
  return !h || Date.now() - h.start >= WINDOW_MS || h.n < LIMITS[bucket];
}

function tooMany() {
  return new Response(JSON.stringify({ error: "Too many requests from this network. Wait a minute and try again." }), {
    status: 429,
    headers: { "content-type": "application/json", "cache-control": "no-store", "retry-after": "60" },
  });
}

let ready = false;

async function ensureSchema(db) {
  if (ready) return;
  await db.batch(SCHEMA.map((s) => db.prepare(s)));
  ready = true;
}

function json(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });
}

function fail(status, error) {
  return json({ error }, status);
}

async function sha256(text) {
  const d = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function randomToken(bytes = 32) {
  const a = new Uint8Array(bytes);
  crypto.getRandomValues(a);
  return btoa(String.fromCharCode(...a)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

const CODE_ALPHABET = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";

function pairCode() {
  const a = new Uint8Array(8);
  crypto.getRandomValues(a);
  const s = [...a].map((b) => CODE_ALPHABET[b % CODE_ALPHABET.length]).join("");
  return s.slice(0, 4) + "-" + s.slice(4);
}

function normCode(c) {
  const s = String(c || "").toUpperCase().replace(/[^0-9A-Z]/g, "");
  return s.length === 8 ? s.slice(0, 4) + "-" + s.slice(4) : "";
}

async function body(req) {
  try {
    return await req.json();
  } catch {
    return {};
  }
}

async function device(req, db) {
  const h = req.headers.get("authorization") || "";
  const token = h.startsWith("Bearer ") ? h.slice(7) : "";
  if (!token) return null;
  const hash = await sha256(token);
  let row = await db.prepare("SELECT id, name FROM devices WHERE token_hash = ?").bind(hash).first();
  if (!row) {
    // First use of a rotated token: it replaces the old one from now on.
    const p = await db.prepare("SELECT d.id, d.name FROM pending_tokens p JOIN devices d ON d.id = p.device WHERE p.token_hash = ?").bind(hash).first();
    if (p) {
      await db.batch([
        db.prepare("UPDATE devices SET token_hash = ? WHERE id = ?").bind(hash, p.id),
        db.prepare("DELETE FROM pending_tokens WHERE device = ?").bind(p.id),
      ]);
      row = p;
    }
  }
  if (row) {
    // At most one write per device every five minutes, to stay well inside the free tier.
    const now = Date.now();
    await db.prepare("UPDATE devices SET seen = ? WHERE id = ? AND seen < ?").bind(now, row.id, now - 5 * 60 * 1000).run();
  }
  return row;
}

async function newDevice(db, name, state, authorize, args, main = false) {
  const id = "dev-" + randomToken(9);
  const token = randomToken(32);
  const now = Date.now();
  await guarded(db, db.prepare(`INSERT INTO vault_guard SELECT EXISTS(SELECT 1 FROM vault WHERE epoch=? AND job=? AND (${authorize}))`).bind(state.epoch,state.job,...args), [
    db.prepare('INSERT INTO devices (id,name,token_hash,created,seen) VALUES (?,?,?,?,?)').bind(id, String(name || 'Device').slice(0,80), await sha256(token), now, now),
    ...(main ? [db.prepare('INSERT OR REPLACE INTO master VALUES(1,?)').bind(id)] : []),
  ]);
  return { id, token };
}

async function pull(url, db, who) {
  const since = Number(url.searchParams.get("since") || 0);
  const { results } = await db
    .prepare("SELECT kind, id, rev, deleted, blob, device FROM items WHERE rev > ? ORDER BY rev LIMIT ?")
    .bind(since, PAGE + 1)
    .all();
  const more = results.length > PAGE;
  const items = results.slice(0, PAGE).map((r) => ({ kind: r.kind, id: r.id, rev: r.rev, deleted: !!r.deleted, blob: r.blob, device: r.device }));
  const top = await db.prepare("SELECT v FROM meta WHERE k = 'rev'").first();
  const rev = more ? items[items.length - 1].rev : top ? top.v : 0;
  // The caller's public address, for its access log (the blob itself is sealed on the device).
  return json({ items, rev, more, ip: who === "local" ? "" : who });
}

// A failed CHECK rolls back the entire D1 batch, including writes already in flight at revoke.
function guard(db, dev, state, main = false, extra = '1', args = []) {
  const owner = main ? ' AND id=(SELECT device FROM master)' : '';
  return db.prepare(`INSERT INTO vault_guard SELECT EXISTS(SELECT 1 FROM vault WHERE epoch=? AND job=? AND EXISTS(SELECT 1 FROM devices WHERE id=?${owner}) AND (${extra}))`)
    .bind(state.epoch, state.job, dev.id, ...args);
}

async function guarded(db, check, statements) {
  await db.batch([check, ...statements, db.prepare('DELETE FROM vault_guard')]);
}

async function push(req, db, dev, state) {
  const b = await body(req);
  const list = Array.isArray(b.items) ? b.items : [];
  if (list.length > PAGE) return fail(413, "too many items in one push");
  const now = Date.now();
  const stmts = [];
  for (const it of list) {
    const kind = String(it.kind || "");
    const id = String(it.id || "");
    const blob = String(it.blob || "");
    if (!kind || !id || kind.length > 40 || id.length > 200 || blob.length > MAX_BLOB) return fail(400, "bad item");
    stmts.push(db.prepare("UPDATE meta SET v = v + 1 WHERE k = 'rev'"));
    stmts.push(
      db
        .prepare(
          "INSERT INTO items (kind, id, rev, deleted, blob, device, updated) VALUES (?, ?, (SELECT v FROM meta WHERE k = 'rev'), ?, ?, ?, ?) " +
            "ON CONFLICT (kind, id) DO UPDATE SET rev = excluded.rev, deleted = excluded.deleted, blob = excluded.blob, device = excluded.device, updated = excluded.updated"
        )
        .bind(kind, id, it.deleted ? 1 : 0, blob, dev.id, now)
    );
  }
  if (stmts.length) await guarded(db, guard(db, dev, state), stmts);
  const top = await db.prepare("SELECT v FROM meta WHERE k = 'rev'").first();
  return json({ ok: true, rev: top ? top.v : 0, count: list.length });
}

async function pairStart(req, db, dev) {
  const b = await body(req);
  const pub = String(b.pub || "");
  if (!pub) return fail(400, "missing key");
  await db.prepare("DELETE FROM pairing WHERE created < ?").bind(Date.now() - PAIR_TTL_MS).run();
  const code = pairCode();
  await db.prepare("INSERT INTO pairing (code, owner, owner_pub, created) VALUES (?, ?, ?, ?)").bind(code, dev.id, pub, Date.now()).run();
  return json({ code, ttl: PAIR_TTL_MS });
}

async function livePair(db, code) {
  if (!code) return null;
  const row = await db.prepare("SELECT * FROM pairing WHERE code = ?").bind(code).first();
  if (!row) return null;
  if (row.created < Date.now() - PAIR_TTL_MS) {
    await db.prepare("DELETE FROM pairing WHERE code = ?").bind(code).run();
    return null;
  }
  return row;
}

// The owner's public keys for a pairing code, so the joining device can encapsulate its
// post-quantum secret to them before it joins. Public data; the code still works once.
async function pairHello(req, db) {
  const b = await body(req);
  const row = await livePair(db, normCode(b.code));
  if (!row) return fail(404, "That code is unknown or has expired.");
  if (row.joiner_pub) return fail(409, "That code has already been used.");
  return json({ owner_pub: row.owner_pub });
}

async function pairJoin(req, db) {
  const b = await body(req);
  const row = await livePair(db, normCode(b.code));
  if (!row) return fail(404, "That code is unknown or has expired.");
  if (row.joiner_pub) return fail(409, "That code has already been used.");
  const pub = String(b.pub || "");
  if (!pub) return fail(400, "missing key");
  await db.prepare("UPDATE pairing SET joiner_pub = ?, joiner_name = ? WHERE code = ? AND joiner_pub IS NULL").bind(pub, String(b.name || "Device").slice(0, 80), row.code).run();
  return json({ owner_pub: row.owner_pub });
}

async function pairStatus(url, db, dev) {
  const row = await livePair(db, normCode(url.searchParams.get("code")));
  if (!row || row.owner !== dev.id) return json({ state: "gone" });
  if (row.device_id) return json({ state: "done" });
  if (row.joiner_pub) return json({ state: "joined", pub: row.joiner_pub, name: row.joiner_name });
  return json({ state: "waiting" });
}

async function pairApprove(req, db, dev, state) {
  const b = await body(req);
  const row = await livePair(db, normCode(b.code));
  if (!row || row.owner !== dev.id || !row.joiner_pub) return fail(404, "Nothing to approve.");
  if (String(b.pub || "") !== row.joiner_pub) return fail(409, "The joining device changed.");
  const sealed = String(b.sealed || "");
  if (!sealed) return fail(400, "missing key");
  const d = await newDevice(db, row.joiner_name, state, 'EXISTS(SELECT 1 FROM pairing WHERE code=? AND owner=(SELECT device FROM master) AND sealed IS NULL)', [row.code]);
  await db.prepare("UPDATE pairing SET sealed = ?, device_id = ?, token = ? WHERE code = ?").bind(sealed, d.id, d.token, row.code).run();
  return json({ ok: true, device_id: d.id });
}

async function pairDeny(req, db, dev) {
  const b = await body(req);
  await db.prepare("DELETE FROM pairing WHERE code = ? AND owner = ?").bind(normCode(b.code), dev.id).run();
  return json({ ok: true });
}

async function pairResult(req, db) {
  const b = await body(req);
  const row = await livePair(db, normCode(b.code));
  if (!row) return json({ state: "gone" });
  if (!row.joiner_pub || row.joiner_pub !== String(b.pub || "")) return json({ state: "gone" });
  if (!row.device_id) return json({ state: "waiting" });
  await db.prepare("DELETE FROM pairing WHERE code = ?").bind(row.code).run();
  return json({ state: "done", owner_pub: row.owner_pub, sealed: row.sealed, device_id: row.device_id, token: row.token });
}

// The main device's id. Servers set up before there was a main device, and a server whose only
// device left, give the role to the oldest device.
async function masterId(db) {
  const row = await db.prepare("SELECT d.id FROM master m JOIN devices d ON d.id = m.device WHERE m.id = 1").first();
  if (row) return row.id;
  const first = await db.prepare("SELECT id FROM devices ORDER BY created, id LIMIT 1").first();
  if (!first) return null;
  await setMasterRow(db, first.id);
  return first.id;
}

async function setMasterRow(db, id) {
  await db.prepare("INSERT INTO master (id, device) VALUES (1, ?) ON CONFLICT (id) DO UPDATE SET device = excluded.device").bind(id).run();
}

// The recovery row, if `auth` is the secret derived from the recovery key.
async function recoveryMatches(db, auth) {
  const row = await db.prepare("SELECT auth_hash, wrapped FROM recovery WHERE id = 1").first();
  if (!row || !auth || (await sha256(String(auth))) !== row.auth_hash) return null;
  return row;
}

const WRONG_KEY = "That recovery key does not match this sync server.";

async function recover(req, db, state) {
  const b = await body(req);
  const row = await recoveryMatches(db, b.auth);
  if (!row) return fail(403, WRONG_KEY);
  const d = await newDevice(db, b.name, state, '(SELECT auth_hash FROM recovery)=?', [row.auth_hash], b.master);
  return json({ device_id: d.id, token: d.token, wrapped: row.wrapped, master: (await masterId(db)) === d.id });
}

// Make a device the main device. Proven with the recovery key, from any signed-in device.
async function setMaster(req, db, dev, state) {
  const b = await body(req);
  if (!(await recoveryMatches(db, b.auth))) return fail(403, WRONG_KEY);
  const to = String(b.to || dev.id);
  const row = await db.prepare("SELECT id FROM devices WHERE id = ?").bind(to).first();
  if (!row) return fail(404, "That device no longer syncs.");
  await guarded(db, guard(db, dev, state, false, '(SELECT auth_hash FROM recovery)=? AND EXISTS(SELECT 1 FROM devices WHERE id=?)', [await sha256(b.auth), to]), [db.prepare('INSERT OR REPLACE INTO master VALUES(1,?)').bind(to)]);
  return json({ ok: true, master: to });
}

async function setRecovery(req, db, dev, state) {
  if (dev.id !== (await masterId(db))) return fail(403, "Only the main device can make a new recovery key.");
  const b = await body(req);
  const auth = String(b.auth || "");
  const wrapped = String(b.wrapped || "");
  if (!auth || !wrapped) return fail(400, "missing recovery data");
  await guarded(db, guard(db, dev, state, true), [db.prepare("INSERT OR REPLACE INTO recovery VALUES (1, ?, ?)").bind(await sha256(auth), wrapped)]);
  return json({ ok: true });
}

async function devices(db, dev) {
  const master = await masterId(db);
  const { results } = await db.prepare("SELECT id, name, created, seen FROM devices ORDER BY created").all();
  return json({ me: dev.id, master, devices: results });
}

async function rotate(db, dev) {
  const token = randomToken(32);
  await db
    .prepare("INSERT INTO pending_tokens (device, token_hash, created) VALUES (?, ?, ?) ON CONFLICT (device) DO UPDATE SET token_hash = excluded.token_hash, created = excluded.created")
    .bind(dev.id, await sha256(token), Date.now())
    .run();
  return json({ token });
}

async function revoke(db, dev, id, state) {
  const master = await masterId(db);
  if (id === master) {
    if (dev.id !== master) return fail(403, "The main device cannot be removed from another device. Make another device the main device first; that takes the recovery key.");
    const { n } = await db.prepare("SELECT count(*) AS n FROM devices").first();
    if (n > 1) return fail(409, "This is the main device. Make another device the main device before turning sync off here.");
  } else if (id !== dev.id && dev.id !== master) {
    return fail(403, "Only the main device can remove other devices.");
  }
  if (id !== dev.id) {
    if (!await db.prepare('SELECT id FROM devices WHERE id=?').bind(id).first()) return fail(404, 'Device already removed.');
    await begin(db, dev, state, id);
    return fail(409, pendingMessage);
  }
  if (state.job && id === master) return fail(409, pendingMessage);
  await guarded(db, guard(db, dev, state, false, 'NOT EXISTS(SELECT 1 FROM master WHERE device=?) OR (SELECT count(*) FROM devices)=1', [id]), [
    ...removeDevice(db, id), db.prepare('DELETE FROM master WHERE device=?').bind(id),
  ]);
  return json({ ok: true, self: id === dev.id });
}

const pendingMessage = 'Device access changed. On the updated main device, choose Rotate vault key to finish securing sync.';

function removeDevice(db, id) {
  return [db.prepare('DELETE FROM devices WHERE id=?').bind(id), db.prepare('DELETE FROM pending_tokens WHERE device=?').bind(id),
    db.prepare('DELETE FROM recipients WHERE device=?').bind(id), db.prepare('DELETE FROM pairing WHERE owner=? OR device_id=?').bind(id, id)];
}

// A new attempt supersedes interrupted staging, never the last readable snapshot.
async function begin(db, dev, state, target) {
  const job = randomToken();
  await guarded(db, guard(db, dev, state, true), [
    ...(target ? removeDevice(db, target) : []), db.prepare('DELETE FROM pairing'), db.prepare('DELETE FROM staged'),
    db.prepare('UPDATE vault SET job=?').bind(job),
  ]);
  return job;
}

async function vaultRequest(path, db, dev, state, b, epoch) {
  const action = path.slice('/v1/vault/'.length);
  const own = await db.prepare('SELECT * FROM recipients WHERE device=?').bind(dev.id).first();
  if (action === 'status') {
    return json({ epoch: state.epoch, digest: state.digest, pending: !!state.job, pub: own?.pub, envelope: own?.envelope });
  }
  if (action === 'unlock' || action === 'begin') {
    const record = await recoveryMatches(db, b.auth);
    if (!record) return fail(403, WRONG_KEY);
    if (action === 'unlock') return json({ wrapped: record.wrapped, epoch: state.epoch, digest: state.digest });
  }
  if (epoch !== state.epoch) return fail(409, 'Unlock the current vault key first.');
  if (action === 'register') {
    if (state.job) return fail(409, pendingMessage);
    if (typeof b.pub !== 'string' || b.pub.length !== 1580 || typeof b.proof !== 'string' || b.proof.length !== 80) return fail(400, 'Invalid device key.');
    await guarded(db, guard(db, dev, state), [db.prepare("INSERT OR IGNORE INTO recipients VALUES (?,?,?,'')").bind(dev.id,b.pub,b.proof)]);
    const row = await db.prepare('SELECT pub FROM recipients WHERE device=?').bind(dev.id).first();
    return row?.pub === b.pub ? json({ok:true}) : fail(409, 'Device key changed. Pair this device again.');
  }
  if (dev.id !== await masterId(db)) return fail(403, 'Only the main device can rotate the vault key.');
  if (action === 'begin') {
    const target = String(b.target || '');
    if (target && !await db.prepare('SELECT id FROM devices WHERE id=?').bind(target).first()) return fail(409, 'Device already removed. Choose Rotate vault key to finish.');
    if (target === dev.id) return fail(400, 'Cannot revoke the rotating device.');
    const job = await begin(db, dev, state, target);
    const {results} = await db.prepare('SELECT device,pub,proof FROM recipients JOIN devices ON devices.id=recipients.device').all();
    return json({job, recipients:results});
  }
  if (!state.job || b.job !== state.job) return fail(409, 'Rotation changed. Start again.');
  if (action === 'page') {
    const {results} = await db.prepare('SELECT kind,id,rev,blob FROM items WHERE deleted=0 AND rev>? ORDER BY rev LIMIT 24').bind(b.since).all();
    return json({items:results});
  }
  if (action === 'stage') {
    if (!Array.isArray(b.items) || b.items.length > 24 || b.items.some(i => !Number.isSafeInteger(i.rev) || typeof i.blob !== 'string' || !i.blob || i.blob.length > MAX_BLOB)) return fail(400, 'Invalid rotation page.');
    await guarded(db, guard(db, dev, state, true), b.items.map(i => db.prepare('INSERT OR REPLACE INTO staged VALUES (?,?)').bind(i.rev,i.blob)));
    return json({ok:true});
  }
  if (action !== 'commit') return fail(404, 'Unknown vault action.');
  if (!/^[a-f0-9]{64}$/.test(b.digest) || typeof b.wrapped !== 'string' || b.wrapped.length !== 80 || !Array.isArray(b.keys) ||
      b.keys.some(k => typeof k.envelope !== 'string' || k.envelope.length !== 1533 || typeof k.proof !== 'string' || k.proof.length !== 80)) return fail(400,'Invalid rotation data.');
  const updates = b.keys.map(k => db.prepare('UPDATE recipients SET envelope=?,proof=? WHERE device=?').bind(k.envelope,k.proof,k.device));
  const complete = 'NOT EXISTS(SELECT 1 FROM items i WHERE deleted=0 AND NOT EXISTS(SELECT 1 FROM staged s WHERE s.rev=i.rev)) AND (SELECT auth_hash FROM recovery)=?';
  await guarded(db, guard(db, dev, state, true, complete, [await sha256(b.auth)]), [
    db.prepare('UPDATE items SET blob=(SELECT blob FROM staged WHERE staged.rev=items.rev) WHERE deleted=0'),
    db.prepare('UPDATE recovery SET wrapped=?').bind(b.wrapped),
    db.prepare("UPDATE recipients SET envelope=''"), ...updates,
    db.prepare("INSERT INTO vault_guard SELECT NOT EXISTS(SELECT 1 FROM recipients WHERE envelope='')"),
    db.prepare("UPDATE vault SET epoch=epoch+1, job='', digest=?").bind(b.digest), db.prepare('DELETE FROM staged'),
  ]);
  return json({epoch:state.epoch+1});
}

async function route(req, env) {
  const url = new URL(req.url);
  const p = url.pathname.replace(/\/+$/, "");
  const db = env.DB;
  if (!db) return fail(500, "The D1 database is not bound as DB.");
  const who = req.headers.get("cf-connecting-ip") || "local";
  const signedIn = (req.headers.get("authorization") || "").startsWith("Bearer ");

  // Limits first, so a flood never reaches the database.
  if (!signedIn && !allow("public", who)) return tooMany();
  if (req.method === 'POST' && ['/v1/recover','/v1/vault/unlock','/v1/vault/begin'].includes(p) && !allow('recover', who)) return tooMany();
  if (signedIn && (!peek("badToken", who) || !allow("signedIn", who))) return tooMany();

  await ensureSchema(db);

  if (p === "" || p === "/v1/ping") return json({ app: "octerm-sync", version: VERSION });
  const state = await db.prepare('SELECT * FROM vault').first();
  const epoch = Number(req.headers.get('x-octerm-epoch') ?? 1);
  if (state.job && p.startsWith('/v1/pair/')) return fail(409, pendingMessage);
  if (req.method === "POST" && p === "/v1/pair/hello") return pairHello(req, db);
  if (req.method === "POST" && p === "/v1/pair/join") return pairJoin(req, db);
  if (req.method === "POST" && p === "/v1/pair/result") return pairResult(req, db);
  if (req.method === "POST" && p === "/v1/recover") return recover(req, db, state);

  const dev = await device(req, db);
  if (!dev) {
    allow("badToken", who);
    return fail(401, "This device is not signed in to sync (it may have been removed).");
  }

  if (p.startsWith('/v1/vault/') && req.method === 'POST') return vaultRequest(p, db, dev, state, await body(req), epoch);
  if (p === '/v1/items' || p === '/v1/recovery' || p.startsWith('/v1/pair/') || p === '/v1/master') {
    if (state.job) return fail(409, pendingMessage);
    if (epoch !== state.epoch) return fail(409, 'Update Octerm and unlock the new vault key to continue syncing. Local data is kept.');
  }
  if (req.method === "GET" && p === "/v1/items") return pull(url, db, who);
  if (req.method === "POST" && p === "/v1/items") return push(req, db, dev, state);
  if (req.method === "GET" && p === "/v1/devices") return devices(db, dev);
  if (req.method === "DELETE" && p.startsWith("/v1/devices/")) return revoke(db, dev, decodeURIComponent(p.slice(12)), state);
  if (req.method === "POST" && p === "/v1/recovery") return setRecovery(req, db, dev, state);
  if (req.method === "POST" && p === "/v1/master") return setMaster(req, db, dev, state);
  if (req.method === "POST" && p === "/v1/token") return rotate(db, dev);
  // Adding a device hands over the vault key, so only the main device does it: a lost phone that
  // gets removed cannot have let in a device of its own that stays behind.
  if (p.startsWith("/v1/pair/") && dev.id !== (await masterId(db))) return fail(403, "Only the main device can add devices. Add it from the main device, or restore it with the recovery key.");
  if (req.method === "POST" && p === "/v1/pair/start") return pairStart(req, db, dev);
  if (req.method === "GET" && p === "/v1/pair/status") return pairStatus(url, db, dev);
  if (req.method === "POST" && p === "/v1/pair/approve") return pairApprove(req, db, dev, state);
  if (req.method === "POST" && p === "/v1/pair/deny") return pairDeny(req, db, dev);
  return fail(404, "not found");
}

export default {
  async fetch(req, env) {
    try {
      return await route(req, env);
    } catch (e) {
      if (String(e).includes('current_vault')) return fail(409, 'Sync changed. Refresh devices and try again.');
      return fail(500, String((e && e.message) || e));
    }
  },
};
