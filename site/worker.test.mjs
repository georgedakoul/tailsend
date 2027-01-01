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
    WAKES: limiter,
    LINKS: {
      getWithMetadata: async (key) => ({ value: records.get(key)?.value ?? null, metadata: records.get(key)?.metadata ?? null }),
      put: async (key, value, options) => void records.set(key, { value, ...options }),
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
  assert.deepEqual([records.get(id).value, records.get(id).expirationTtl], ["", 2592000], "only a mark is left");
  assert.equal((await call("GET")).status, 410);
  assert.equal((await call("PUT", { body: "other", token: "b".repeat(32) })).status, 403);
  // Its owner opens it again.
  assert.equal((await call("PUT", { body: "three" })).status, 204);
  assert.equal(await (await call("GET")).text(), "three");
});

test("stopping what is not there leaves nothing", async () => {
  const { records, call } = setup();
  assert.equal((await call("DELETE")).status, 204);
  assert.equal(records.size, 0);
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

test("a phone is woken with a signed pass, and nothing about the sender goes along", async (t) => {
  const { privateKey, publicKey } = await crypto.subtle.generateKey({ name: "RSASSA-PKCS1-v1_5", hash: "SHA-256", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]) }, true, ["sign", "verify"]);
  const pem = Buffer.from(await crypto.subtle.exportKey("pkcs8", privateKey)).toString("base64").replace(/(.{64})/g, "$1\n");
  const env = { WRITES: { limit: async () => ({ success: true }) }, WAKES: { limit: async () => ({ success: true }) }, FCM_ACCOUNT: JSON.stringify({ client_email: "a@b", project_id: "p", private_key: `-----BEGIN PRIVATE KEY-----\n${pem}\n-----END PRIVATE KEY-----\n` }) };
  const sent = [];
  let known = true;
  t.mock.method(globalThis, "fetch", async (url, init) => {
    sent.push([url, init]);
    if (url.includes("oauth2")) return Response.json({ access_token: "pass" });
    return new Response("{}", { status: known ? 200 : 404 });
  });
  const call = (body, method = "POST") => worker.fetch(new Request("https://x/api/wake", { method, body, headers: { "CF-Connecting-IP": "203.0.113.9" } }), env);
  const phone = "dQw4w9WgXcQ:APA91b-x_Y0123456789";
  assert.equal((await call(phone)).status, 204);
  const [header, claim, signature] = sent[0][1].body.get("assertion").split(".");
  assert.ok(await crypto.subtle.verify("RSASSA-PKCS1-v1_5", publicKey, Buffer.from(signature, "base64url"), Buffer.from(`${header}.${claim}`)));
  assert.equal(sent[1][1].headers.Authorization, "Bearer pass");
  assert.deepEqual(JSON.parse(sent[1][1].body).message.data, { news: "1" });
  assert.ok(!sent[1][1].body.includes("203.0.113.9"));
  known = false;
  assert.equal((await call(phone)).status, 410);
  assert.equal(sent.filter(([url]) => url.includes("oauth2")).length, 1, "the pass is used again");
  assert.equal((await call("not a phone")).status, 400);
  assert.equal((await call(undefined, "GET")).status, 405);
});
