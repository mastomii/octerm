// Runs worker.js locally on Node's built-in SQLite, standing in for Cloudflare Workers + D1.
// Used by the end-to-end sync test (`cargo test sync_end_to_end`) and handy for trying sync
// without a Cloudflare account:
//
//   node cloud/devserver.mjs [port] [database-file]
//
// Prints `listening <port>` once it accepts requests. Port 0 picks a free one.

import { DatabaseSync } from "node:sqlite";
import { createServer } from "node:http";
import { pathToFileURL, fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const worker = (await import(pathToFileURL(path.join(here, "worker.js")).href)).default;

const file = process.argv[3] || ":memory:";
const sqlite = new DatabaseSync(file);

class Stmt {
  constructor(sql, args = []) {
    this.sql = sql;
    this.args = args;
  }
  bind(...args) {
    return new Stmt(this.sql, args);
  }
  run() {
    const r = sqlite.prepare(this.sql).run(...this.args);
    return { success: true, meta: { changes: Number(r.changes) } };
  }
  all() {
    return { success: true, results: sqlite.prepare(this.sql).all(...this.args) };
  }
  first() {
    return sqlite.prepare(this.sql).get(...this.args) ?? null;
  }
}

const D1 = {
  prepare: (sql) => new Stmt(sql),
  async batch(stmts) {
    sqlite.exec("BEGIN");
    try {
      const out = stmts.map((s) => s.run());
      sqlite.exec("COMMIT");
      return out;
    } catch (e) {
      sqlite.exec("ROLLBACK");
      throw e;
    }
  },
  exec: async (sql) => sqlite.exec(sql),
};

const env = { DB: D1 };

// The D1 HTTP query endpoint the app uses while setting up, so set-up can be tested too:
// POST /__d1/query {sql, params}
async function d1Query(req) {
  const b = await req.json();
  const st = new Stmt(b.sql, b.params || []);
  const results = /^\s*select/i.test(b.sql) ? st.all().results : (st.run(), []);
  return new Response(JSON.stringify({ success: true, result: [{ results, success: true }] }), { headers: { "content-type": "application/json" } });
}

const server = createServer(async (req, res) => {
  const chunks = [];
  for await (const c of req) chunks.push(c);
  const url = `http://${req.headers.host}${req.url}`;
  const init = { method: req.method, headers: req.headers };
  if (chunks.length && req.method !== "GET" && req.method !== "HEAD") init.body = Buffer.concat(chunks);
  const request = new Request(url, init);
  let resp;
  try {
    resp = new URL(url).pathname === "/__d1/query" ? await d1Query(request) : await worker.fetch(request, env);
  } catch (e) {
    resp = new Response(JSON.stringify({ error: String(e) }), { status: 500 });
  }
  res.writeHead(resp.status, Object.fromEntries(resp.headers));
  res.end(Buffer.from(await resp.arrayBuffer()));
});

server.listen(Number(process.argv[2] || 8787), "127.0.0.1", () => {
  console.log(`listening ${server.address().port}`);
});
