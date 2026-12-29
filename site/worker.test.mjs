import assert from "node:assert/strict";
import test from "node:test";
import worker from "./worker.js";

const id = "0123456789abcdef".repeat(2);
const owner = "a".repeat(32);
function setup(allowed = true) {
  const records = new Map();
  const limiter = { limit: async () => ({ success: allowed }) };
  const env = {
    READS: limiter,
    WRITES: limiter,
    LINKS: {
      get: async (key) => records.get(key)?.value ?? null,
      getWithMetadata: async (key) => ({ value: records.get(key)?.value ?? null, metadata: records.get(key)?.metadata ?? null }),
      put: async (key, value, options) => void records.set(key, { value, ...options }),
      delete: async (key) => void records.delete(key),
    },
  };
  const call = async (method, { path = `/api/link/${id}`, token = owner, body } = {}) =>
    worker.fetch(new Request(`https://x${path}`, { method, body, headers: { "X-Owner": token } }), env);
  return { records, call };
}

test("a record is stored, read, renewed and deleted by its owner", async () => {
  const { records, call } = setup();
  assert.equal((await call("GET")).status, 404);
  assert.equal((await call("PUT", { body: "one" })).status, 204);
  assert.equal(await (await call("GET", { token: "" })).text(), "one");
  assert.equal((await call("PUT", { body: "two" })).status, 204);
  assert.equal(records.get(id).expirationTtl, 172800);
  assert.ok(!JSON.stringify(records.get(id).metadata).includes(owner), "the token itself is not kept");
  assert.equal((await call("DELETE")).status, 204);
  assert.equal((await call("GET")).status, 404);
});

test("a link that was switched off stays off", async () => {
  const { records, call } = setup();
  await call("PUT", { body: "one" });
  // What scripts/block-link.sh writes.
  records.set(id, { value: "blocked", metadata: { owner: "blocked" } });
  assert.equal((await call("PUT", { body: "again" })).status, 403);
  assert.equal((await call("DELETE")).status, 403);
  assert.equal(await (await call("GET")).text(), "blocked");
});

test("nobody else can change or delete it", async () => {
  const { call } = setup();
  await call("PUT", { body: "one" });
  const token = "b".repeat(32);
  assert.equal((await call("PUT", { body: "evil", token })).status, 403);
  assert.equal((await call("DELETE", { token })).status, 403);
  assert.equal((await call("PUT", { body: "x", token: "" })).status, 401);
  assert.equal(await (await call("GET")).text(), "one");
});

test("bad requests are refused", async () => {
  const { call } = setup();
  for (const path of ["/api/link/x", "/api/link/", "/api", `/api/link/${id}/..`]) assert.equal((await call("GET", { path })).status, 404);
  assert.equal((await call("PUT", { body: "" })).status, 413);
  assert.equal((await call("PUT", { body: "x".repeat(2049) })).status, 413);
  assert.equal((await call("POST", { body: "x" })).status, 405);
  assert.equal((await setup(false).call("GET")).status, 429);
});
