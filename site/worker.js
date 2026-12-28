// Keeps the records behind short links. A record is encrypted with a key that only the link holds,
// so nothing here can open a share. Everything else on the site is a static file.
const LONGEST_SECONDS = 2 * 24 * 60 * 60;
const LARGEST_RECORD = 2048;

const sha256 = async (text) => {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
};
const reply = (status, body = null) =>
  new Response(body, {
    status,
    headers: { "Cache-Control": "no-store", "Content-Type": "application/octet-stream", "X-Content-Type-Options": "nosniff" },
  });

export default {
  async fetch(request, env) {
    const id = new URL(request.url).pathname.match(/^\/api\/link\/([0-9a-f]{32})$/)?.[1];
    if (!id) return reply(404);

    const reading = request.method === "GET";
    const visitor = request.headers.get("CF-Connecting-IP") ?? "";
    const { success } = await (reading ? env.READS : env.WRITES).limit({ key: visitor });
    if (!success) return reply(429);

    if (reading) {
      const record = await env.LINKS.get(id, "arrayBuffer");
      return record ? reply(200, record) : reply(404);
    }
    if (request.method !== "PUT" && request.method !== "DELETE") return reply(405);

    const token = request.headers.get("X-Owner") ?? "";
    if (!/^[0-9a-f]{32}$/.test(token)) return reply(401);
    const owner = await sha256(token);
    const { metadata } = await env.LINKS.getWithMetadata(id, "arrayBuffer");
    if (metadata && metadata.owner !== owner) return reply(403);

    if (request.method === "DELETE") {
      if (metadata) await env.LINKS.delete(id);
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
