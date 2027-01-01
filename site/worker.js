// Keeps the records behind short links, and wakes phones. A record is encrypted with a key that only
// the link holds, so nothing here can open a share. Everything else on the site is a static file.
const LONGEST_SECONDS = 2 * 24 * 60 * 60;
const LARGEST_RECORD = 2048;
// For as long, people who opened a share learn that it was stopped, rather than that its sender is away.
const STOPPED_SECONDS = 30 * 24 * 60 * 60;

const sha256 = async (text) => {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
};
const reply = (status, body = null) =>
  new Response(body, {
    status,
    headers: { "Cache-Control": "no-store", "Content-Type": "application/octet-stream", "X-Content-Type-Options": "nosniff" },
  });

const base64url = (bytes) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
let access = { token: "", until: 0 };

// Google hands out a pass for an hour to whoever signs with the key of the service account.
async function pass(env) {
  const now = Math.floor(Date.now() / 1000);
  if (access.until > now) return access.token;
  const account = JSON.parse(env.FCM_ACCOUNT);
  const part = (value) => base64url(new TextEncoder().encode(JSON.stringify(value)));
  const claim = { iss: account.client_email, scope: "https://www.googleapis.com/auth/firebase.messaging", aud: "https://oauth2.googleapis.com/token", iat: now, exp: now + 3600 };
  const unsigned = `${part({ alg: "RS256", typ: "JWT" })}.${part(claim)}`;
  const der = Uint8Array.from(atob(account.private_key.replace(/-----[^-]+-----|\s/g, "")), (c) => c.charCodeAt(0));
  const rsa = { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" };
  const key = await crypto.subtle.importKey("pkcs8", der, rsa, false, ["sign"]);
  const signature = await crypto.subtle.sign(rsa, key, new TextEncoder().encode(unsigned));
  const body = new URLSearchParams({ grant_type: "urn:ietf:params:oauth:grant-type:jwt-bearer", assertion: `${unsigned}.${base64url(new Uint8Array(signature))}` });
  const answer = await fetch("https://oauth2.googleapis.com/token", { method: "POST", body });
  if (!answer.ok) throw new Error(`no pass from Google: ${answer.status}`);
  access = { token: (await answer.json()).access_token, until: now + 3000 };
  return access.token;
}

// Passes a knock on to a phone. Google sees that it was woken and nothing else: not by whom, and not
// what for. Nothing is stored here.
async function wake(request, env, visitor) {
  if (request.method !== "POST") return reply(405);
  const phone = await request.text();
  if (!/^[A-Za-z0-9:_-]{20,499}$/.test(phone)) return reply(400);
  const allowed = await Promise.all([env.WRITES.limit({ key: visitor }), env.WAKES.limit({ key: await sha256(phone) })]);
  if (allowed.some(({ success }) => !success)) return reply(429);
  const message = { token: phone, data: { news: "1" }, android: { priority: "HIGH", ttl: "86400s", collapse_key: "news" } };
  try {
    const project = JSON.parse(env.FCM_ACCOUNT).project_id;
    const answer = await fetch(`https://fcm.googleapis.com/v1/projects/${project}/messages:send`, {
      method: "POST",
      headers: { Authorization: `Bearer ${await pass(env)}`, "Content-Type": "application/json" },
      body: JSON.stringify({ message }),
    });
    // The app may be gone from that phone.
    if (answer.status === 404 || answer.status === 400) return reply(410);
    if (!answer.ok) console.error("waking a phone:", answer.status);
    return reply(answer.ok ? 204 : 502);
  } catch (error) {
    console.error("waking a phone:", error.message);
    return reply(502);
  }
}

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    const visitor = request.headers.get("CF-Connecting-IP") ?? "";
    if (path === "/api/wake") return wake(request, env, visitor);
    const id = path.match(/^\/api\/link\/([0-9a-f]{32})$/)?.[1];
    if (!id) return reply(404);

    const reading = request.method === "GET";
    const { success } = await (reading ? env.READS : env.WRITES).limit({ key: visitor });
    if (!success) return reply(429);

    if (reading) {
      const { value, metadata } = await env.LINKS.getWithMetadata(id, "arrayBuffer");
      if (metadata?.stopped) return reply(410);
      return value ? reply(200, value) : reply(404);
    }
    if (request.method !== "PUT" && request.method !== "DELETE") return reply(405);

    const token = request.headers.get("X-Owner") ?? "";
    if (!/^[0-9a-f]{32}$/.test(token)) return reply(401);
    const owner = await sha256(token);
    const { metadata } = await env.LINKS.getWithMetadata(id, "arrayBuffer");
    if (metadata && metadata.owner !== owner) return reply(403);

    if (request.method === "DELETE") {
      // The address goes, and a mark stays. The owner may still open the share again.
      if (metadata) await env.LINKS.put(id, "", { expirationTtl: STOPPED_SECONDS, metadata: { owner, stopped: true } });
      return reply(204);
    }
    if (Number(request.headers.get("Content-Length") ?? 0) > LARGEST_RECORD) return reply(413);
    const record = await request.arrayBuffer();
    if (record.byteLength === 0 || record.byteLength > LARGEST_RECORD) return reply(413);
    // Hosts renew their records twice a day, so one that vanished leaves nothing behind for long.
    await env.LINKS.put(id, record, { expirationTtl: LONGEST_SECONDS, metadata: { owner } });
    return reply(204);
  },
};
