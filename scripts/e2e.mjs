// Sends real files between two browsers over the real relays and compares hashes.
// FRIENDS=1 runs only the part about friends.
// With WEBKIT=1 it also plays an iPhone, as recipient and as sender.
// Usage: PLAYWRIGHT=/path/to/playwright-core CHROME=/usr/bin/chromium node scripts/e2e.mjs [shots-dir] [MB]
import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import assert from "node:assert/strict";
import site from "../site/worker.js";

const { chromium, webkit, devices } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? "playwright-core");
const [shots, megabytes = "8"] = process.argv.slice(2);
if (shots) mkdirSync(shots, { recursive: true });
const sha = (data) => createHash("sha256").update(data).digest("hex");

// Real headers matter: the deployed security policy is part of what is under test.
const headers = {};
for (const line of readFileSync("dist/_headers", "utf8").split("\n")) {
  const match = line.match(/^\s+(Content-Security-Policy): (.*)$/);
  if (match) headers[match[1]] = match[2];
}
const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png" };
const records = new Map();
const limiter = { limit: async () => ({ success: true }) };
const env = {
  READS: limiter,
  WRITES: limiter,
  LINKS: {
    getWithMetadata: async (id) => ({ value: records.get(id)?.value ?? null, metadata: records.get(id)?.metadata ?? null }),
    put: async (id, value, { metadata }) => void records.set(id, { value, metadata }),
  },
};
// The ones that lead to a device. A share that was stopped leaves only a mark.
const live = () => [...records.values()].filter(({ metadata }) => !metadata.stopped).length;
let storageWorks = true;
// Lets the test move the worker's clock, because a share lasts a day at least.
const clock = `const now = Date.now; let skew = 0; Date.now = () => now() + skew;
new BroadcastChannel("clock").onmessage = (event) => { skew = event.data; };\n`;
const server = createServer(async (request, response) => {
  const path = new URL(request.url, "http://x").pathname;
  if (path.startsWith("/api/")) {
    if (!storageWorks) return response.writeHead(500).end();
    const chunks = await Array.fromAsync(request);
    const body = chunks.length ? Buffer.concat(chunks) : undefined;
    const answer = await site.fetch(new Request(`http://x${path}`, { method: request.method, headers: request.headers, body }), env);
    return response.writeHead(answer.status).end(Buffer.from(await answer.arrayBuffer()));
  }
  try {
    let body = readFileSync(join("dist", path === "/" ? "index.html" : path));
    if (path === "/net/worker.js") body = clock + body;
    response.writeHead(200, { ...headers, "Content-Type": types[extname(path || "/")] ?? "text/html" }).end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const origin = `http://127.0.0.1:${server.address().port}`;

const browser = await chromium.launch({ executablePath: process.env.CHROME, args: ["--no-sandbox"] });
const errors = [];
async function open(url, viewport) {
  const context = await browser.newContext({ viewport, deviceScaleFactor: 2, acceptDownloads: true, permissions: ["clipboard-read", "clipboard-write"] });
  const page = await context.newPage();
  page.on("pageerror", (error) => errors.push(String(error)));
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text());
  });
  await page.goto(url);
  return page;
}
let n = 0;
const shot = async (page, name) => shots && page.screenshot({ path: join(shots, `${String(++n).padStart(2, "0")}-${name}.png`) });
const phone = { width: 390, height: 844 };

const folder = mkdtempSync(join(tmpdir(), "tailsend-e2e-"));
const host = await open(origin, phone);
await host.getByText("Choose anything").waitFor();
await shot(host, "intro");
await host.getByRole("button", { name: "Next" }).click();
await shot(host, "intro");
await host.getByRole("button", { name: "Next" }).click();
await shot(host, "intro");
await host.getByRole("button", { name: "Next" }).click();
await host.getByLabel("Your name").fill("Μαρία");
await shot(host, "intro-name");
await host.getByRole("button", { name: "Get started" }).click();
await shot(host, "home-empty");
await host.getByText("No cookies and no tracking.").waitFor();
for (const page of ["privacy", "terms", "report"]) {
  const legal = await open(`${origin}/${page}.html`, phone);
  await legal.getByRole("heading", { level: 1 }).waitFor();
  await shot(legal, page);
  await legal.close();
}
await host.getByRole("button", { name: "Support", exact: true }).click();
await host.getByRole("button", { name: "Support me on GitHub" }).waitFor();
await shot(host, "support");
await host.getByRole("button", { name: "Home", exact: true }).click();
await host.getByRole("button", { name: "New share" }).click();

// Pictures drawn by the browser, so that previews have something to decode.
const pictures = await host.evaluate(() =>
  Promise.all([30, 200, 330].map(async (hue, n) => {
    const canvas = Object.assign(document.createElement("canvas"), { width: 1600, height: n === 1 ? 2000 : 1100 });
    const context = canvas.getContext("2d");
    const paint = context.createLinearGradient(0, 0, 1600, 1100);
    paint.addColorStop(0, `hsl(${hue} 70% 70%)`);
    paint.addColorStop(1, `hsl(${hue + 60} 60% 35%)`);
    context.fillStyle = paint;
    context.fillRect(0, 0, 1600, 2000);
    const blob = await new Promise((done) => canvas.toBlob(done, "image/jpeg", 0.9));
    return [...new Uint8Array(await blob.arrayBuffer())];
  })));
const files = {
  "Παραλία.jpg": Buffer.from(pictures[0]),
  "Portrait.jpg": Buffer.from(pictures[1]),
  "Sunset.jpg": Buffer.from(pictures[2]),
  "Holiday.mp4": randomBytes(Number(megabytes) * 1e6),
  "Empty.txt": Buffer.alloc(0),
};
for (const [name, data] of Object.entries(files)) writeFileSync(join(folder, name), data);
if (process.env.FRIENDS) {
  await friends();
  process.exit(0);
}
const chooser = host.waitForEvent("filechooser");
await host.getByRole("button", { name: "Choose files" }).click();
await (await chooser).setFiles(Object.keys(files).map((name) => join(folder, name)));
await host.getByText("5 files").waitFor();
await host.getByLabel("Name").fill("Νάξος 2026");
await host.getByRole("radio", { name: "3 days" }).check();
const cover = host.waitForEvent("filechooser");
await host.getByRole("button", { name: "Choose a folder picture" }).click();
await (await cover).setFiles(join(folder, "Portrait.jpg"));
await host.getByText("Remove the picture").waitFor();
await shot(host, "create");
await host.getByRole("button", { name: "Create link" }).click();
await host.getByText("Your share is open").waitFor({ timeout: 30_000 });
await host.getByText("3 days left").waitFor();
await shot(host, "open");
await host.getByRole("button", { name: "Copy link" }).click();
const link = await host.evaluate(() => navigator.clipboard.readText());
assert.match(link, /^https:\/\/tailsend\.koulouris\.dev\/#[1-9A-HJ-NP-Za-km-z]{10}$/);

const guest = await open(origin + "/" + new URL(link).hash, phone);
await guest.getByRole("heading", { name: "5 files" }).waitFor({ timeout: 40_000 });
await guest.waitForFunction(() => document.querySelectorAll(".preview img").length === 3, null, { timeout: 30_000 });
await guest.getByRole("button", { name: "Open in the app" }).waitFor();
assert.deepEqual(await guest.context().cookies(), [], "the privacy policy says that there are no cookies");
await shot(guest, "received");
assert.equal(await guest.getByText("Choose anything").count(), 0, "a recipient sees no tour");
await guest.getByRole("heading", { name: "Νάξος 2026" }).waitFor();
await guest.getByText("Μαρία").waitFor();
await guest.getByText("3 days left").waitFor();
assert.equal(await guest.locator(".title-row .folder img").evaluate((image) => image.decode().then(() => image.naturalWidth)), 360);
await host.getByText("1 person", { exact: true }).waitFor();

await guest.getByRole("button", { name: "View Portrait.jpg" }).click();
await guest.locator(".stage .spinner").waitFor({ state: "detached", timeout: 30_000 });
assert.equal(await guest.locator(".stage img").evaluate((image) => image.decode().then(() => image.naturalHeight)), 2000);
await shot(guest, "viewer");
await guest.keyboard.press("Escape");

// Saving a picture that was looked at must not send it a second time.
const sent = () => host.locator("dt", { hasText: "Sent" }).locator("xpath=../dd").innerText();
await host.waitForTimeout(1500);
const sentOnce = await sent();
assert.notEqual(sentOnce, "0 B");
await guest.getByRole("checkbox", { name: "Select Portrait.jpg" }).click();
const looked = guest.waitForEvent("download");
await guest.getByRole("button", { name: "Downloads" }).click();
assert.equal(sha(readFileSync(await (await looked).path())), sha(files["Portrait.jpg"]));
await host.waitForTimeout(1500);
assert.equal(await sent(), sentOnce, "a picture travelled twice");
await guest.getByRole("checkbox", { name: "Select Portrait.jpg" }).click();

// One selected file through Downloads.
await guest.getByRole("checkbox", { name: "Select Sunset.jpg" }).click();
await shot(guest, "selected");
const one = guest.waitForEvent("download");
await guest.getByRole("button", { name: "Downloads" }).click();
const download = await one;
assert.equal(download.suggestedFilename(), "Sunset.jpg");
assert.equal(sha(readFileSync(await download.path())), sha(files["Sunset.jpg"]));
await guest.getByText("1 file saved to Downloads.").waitFor();
await guest.getByRole("checkbox", { name: "Select Sunset.jpg" }).click();

// Everything into a folder that already holds a file with one of the names. The browser's private
// storage stands in for the folder, because a test cannot click a system dialog.
await guest.evaluate(async () => {
  const folder = await (await navigator.storage.getDirectory()).getDirectoryHandle("picked", { create: true });
  await folder.getFileHandle("Sunset.jpg", { create: true });
  window.showDirectoryPicker = async () => folder;
});
const started = Date.now();
await guest.getByRole("button", { name: "Save all to folder" }).click();
await guest.getByText(/Saving 4 of 5/).waitFor({ timeout: 60_000 });
await guest.waitForTimeout(1500);
await shot(guest, "saving");

// A dropped connection in the middle must resume, not restart or corrupt.
await guest.context().setOffline(true);
await guest.waitForTimeout(1500);
await guest.context().setOffline(false);

await guest.getByText("5 files saved to your folder.").waitFor({ timeout: 600_000 });
const seconds = (Date.now() - started) / 1000;
await shot(guest, "saved");
const saved = await guest.evaluate(async () => {
  const folder = await (await navigator.storage.getDirectory()).getDirectoryHandle("picked");
  const result = {};
  for await (const [name, handle] of folder.entries()) {
    const digest = await crypto.subtle.digest("SHA-256", await (await handle.getFile()).arrayBuffer());
    result[name] = [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
  }
  return result;
});
const expected = Object.fromEntries(Object.entries(files).map(([name, data]) => [name, sha(data)]));
expected["Sunset (2).jpg"] = expected["Sunset.jpg"];
expected["Sunset.jpg"] = sha("");
assert.deepEqual(saved, expected);
console.log(`folder save: ${megabytes} MB in ${seconds.toFixed(1)} s, including 1.5 s offline`);

// The page speaks the language of the browser, and another one when asked to.
const kept = new Set(records.keys());
const greek = await browser.newContext({ locale: "el-GR", viewport: phone, deviceScaleFactor: 2 });
const reader = await greek.newPage();
reader.on("pageerror", (error) => errors.push(String(error)));
await reader.goto(origin + "/" + new URL(link).hash);
await reader.getByText("5 αρχεία").waitFor({ timeout: 60_000 });
await shot(reader, "greek-received");
await reader.goto(origin);
await reader.getByRole("button", { name: "Παράλειψη" }).click();
await shot(reader, "greek-home");
await reader.getByRole("button", { name: "Φίλοι" }).click();
await shot(reader, "greek-friends");
await reader.getByRole("button", { name: "Προφίλ" }).click();
await shot(reader, "greek-profile");
await reader.getByRole("button", { name: "Ρυθμίσεις" }).click();
await reader.getByLabel("Γλώσσα").waitFor();
await shot(reader, "greek-settings");
await reader.getByLabel("Γλώσσα").selectOption("de");
await reader.getByRole("heading", { name: "Einstellungen" }).waitFor();
assert.equal(await reader.locator("html").getAttribute("lang"), "de");
await reader.reload();
await reader.getByRole("button", { name: "Profil" }).waitFor();
await greek.close();
// Their Profile page gave them a code for friends, whose record outlives the visit by two days.
for (const id of records.keys()) if (!kept.has(id)) records.delete(id);

const desktop = await open(origin + "/" + new URL(link).hash, { width: 1280, height: 800 });
await desktop.waitForFunction(() => document.querySelectorAll(".preview img").length === 3, null, { timeout: 60_000 });
await shot(desktop, "desktop");

if (process.env.WEBKIT) await iphone();

// A second share runs beside the first, and works without the site's storage through a long link.
storageWorks = false;
await host.getByRole("button", { name: "Back" }).click();
await host.getByRole("button", { name: "New share" }).click();
const more = host.waitForEvent("filechooser");
await host.getByRole("button", { name: "Choose files" }).click();
await (await more).setFiles(join(folder, "Sunset.jpg"));
await host.getByRole("radio", { name: "1 day", exact: true }).check();
await host.getByRole("button", { name: "Create link" }).click();
const long = await host.locator(".link").innerText({ timeout: 40_000 });
assert.match(long, /#tc[\w-]{40,}$/);
storageWorks = true;
await host.goBack();
await host.getByRole("heading", { name: "2 open shares" }).waitFor();
await shot(host, "home");
const second = await open(`${origin}/${long.slice(long.indexOf("#"))}`, phone);
await second.getByRole("heading", { name: "Photos" }).waitFor({ timeout: 40_000 });

// A day later the second share closes by itself, and the first one stays.
await host.evaluate(() => new BroadcastChannel("clock").postMessage(25 * 3_600_000));
await host.getByRole("heading", { name: "1 open share" }).waitFor();
await host.getByText("Time is up").waitFor();
await shot(host, "home-ended");
// It opens again for as long as its owner likes, and under the same link each time.
const clockAt = (hours) => host.evaluate((ms) => new BroadcastChannel("clock").postMessage(ms), hours * 3_600_000);
const again = async (days) => {
  await host.getByRole("button", { name: /Photos/ }).click();
  await host.getByRole("radio", { name: days, exact: true }).check();
  await shot(host, "ended");
  await host.getByRole("button", { name: "Open again" }).click();
  const link = await host.locator(".link").innerText({ timeout: 40_000 });
  await host.goBack();
  await host.getByRole("heading", { name: "2 open shares" }).waitFor();
  return link;
};
await clockAt(0);
const firstTime = await again("1 day");
assert.match(firstTime, /#\w{10}$/);
await clockAt(30);
await host.getByRole("heading", { name: "1 open share" }).waitFor();
assert.equal(await again("30 days"), firstTime, "the link changed");
const returned = await open(`${origin}/${firstTime.slice(firstTime.indexOf("#"))}`, phone);
await returned.getByRole("heading", { name: "Photos" }).waitFor({ timeout: 40_000 });
await returned.waitForFunction(() => document.querySelectorAll(".preview img").length === 1, null, { timeout: 60_000 });

// Whoever opened a folder finds it again later, until its sender stops it or they take it off.
await returned.goto(origin + "/" + new URL(link).hash);
await returned.reload();
await returned.getByRole("heading", { name: /Νάξος/ }).waitFor({ timeout: 40_000 });
await returned.goto(origin);
await returned.getByRole("button", { name: "Skip" }).click();
await returned.getByRole("heading", { name: "Shared with you" }).waitFor();
const cards = returned.locator(".folder-card");
assert.equal(await cards.count(), 2);
await until(async () => (await returned.locator(".folder-card img").count()) === 2);
await shot(returned, "opened-before");
await cards.filter({ hasText: "Photos" }).click();
await returned.getByRole("heading", { name: "Photos" }).waitFor({ timeout: 40_000 });
await returned.getByRole("button", { name: "Back" }).click();
await returned.getByRole("button", { name: "Remove Photos" }).click();
await shot(returned, "remove-opened");
await returned.getByRole("button", { name: "Keep" }).click();
assert.equal(await cards.count(), 2);
await returned.getByRole("button", { name: "Remove Photos" }).click();
await returned.getByRole("button", { name: "Remove", exact: true }).click();
await cards.filter({ hasText: "Photos" }).waitFor({ state: "detached" });
await returned.reload();
await cards.filter({ hasText: "Νάξος" }).waitFor();
assert.equal(await cards.count(), 1);
await host.getByRole("button", { name: /Photos/ }).click();
await host.getByRole("button", { name: "Stop sharing" }).click();
await host.getByRole("button", { name: "Close the link" }).click();
await host.getByRole("button", { name: /Νάξος/ }).click();

for (let i = 0; i < 20 && live() > 1; i++) await host.waitForTimeout(250);
assert.equal(live(), 1);
await host.getByRole("button", { name: "Stop sharing" }).click();
await host.getByRole("button", { name: "Close the link" }).click();
await host.getByRole("heading", { name: "Send files of any size" }).waitFor();
const late = await open(origin + "/" + new URL(link).hash, phone);
await late.getByText("This share is not open").waitFor({ timeout: 40_000 });
await shot(late, "closed");
assert.equal(live(), 0, "a stopped share leaves no address");
await returned.reload();
await returned.getByRole("heading", { name: "Send files of any size" }).waitFor();
await returned.close();

await host.getByRole("button", { name: "Profile", exact: true }).click();
const photo = host.waitForEvent("filechooser");
await host.getByRole("button", { name: "Choose your photo" }).click();
await (await photo).setFiles(join(folder, "Sunset.jpg"));
await host.locator(".photo img").waitFor();
await shot(host, "profile");
await host.reload();
await host.getByRole("button", { name: "Profile", exact: true }).click();
await host.locator(".photo img").waitFor();
assert.equal(await host.getByLabel("Your name").inputValue(), "Μαρία", "the profile is remembered");

async function friends() {
  const join_ = async (name) => {
    const page = await open(origin, phone);
    for (let i = 0; i < 3; i++) await page.getByRole("button", { name: "Next" }).click();
    await page.getByLabel("Your name").fill(name);
    await page.getByRole("button", { name: "Get started" }).click();
    return page;
  };
  const tab = (page, name) => page.getByRole("button", { name, exact: true }).click();
  const ann = await join_("Ann");
  await tab(ann, "Profile");
  const code = await ann.locator(".my-code .link").innerText();
  await shot(ann, "my-code");
  await tab(ann, "Friends");
  assert.match(code, /#@[1-9A-HJ-NP-Za-km-z]{10}$/);
  await shot(ann, "friends-empty");
  const bob = await join_("Bob");
  await tab(bob, "Profile");
  const picker = bob.waitForEvent("filechooser");
  await bob.getByRole("button", { name: "Choose your photo" }).click();
  await (await picker).setFiles(join(folder, "Portrait.jpg"));
  await bob.getByRole("button", { name: "Remove the photo" }).waitFor();
  await tab(bob, "Friends");
  // Ann's address takes a moment to reach the site.
  await until(() => records.size >= 2);
  await bob.getByLabel("A friend's link").fill(code);
  await bob.getByRole("heading", { name: "Ann" }).waitFor({ timeout: 40_000 });
  await shot(bob, "meet");
  await bob.getByRole("button", { name: "Add friend" }).click();
  await ann.getByRole("heading", { name: "Bob wants to be your friend" }).waitFor({ timeout: 40_000 });
  // In the question and in the list behind it.
  await until(async () => (await ann.locator(".sheet img, .people img").count()) === 2);
  await shot(ann, "request");
  await ann.getByRole("button", { name: "Accept" }).last().click();
  await bob.getByText("You are friends.").waitFor({ timeout: 40_000 });
  await bob.getByRole("button", { name: "Back" }).click();

  const share = async (file, name) => {
    await tab(ann, "Home");
    await ann.getByRole("button", { name: "New share" }).click();
    const chooser = ann.waitForEvent("filechooser");
    await ann.getByRole("button", { name: "Choose files" }).click();
    await (await chooser).setFiles(join(folder, file));
    await ann.getByLabel("Name").fill(name);
    await ann.getByRole("checkbox", { name: "Bob" }).check();
    await shot(ann, "invite");
    await ann.getByRole("button", { name: "Create link" }).click();
    await bob.getByRole("heading", { name: "Ann wants to share files with you" }).waitFor({ timeout: 60_000 });
  };
  await share("Portrait.jpg", "Secret plans");
  await shot(bob, "offer");
  // Before the answer Bob's device has neither the name nor the picture nor the link.
  const known = await bob.evaluate(() => document.body.innerHTML + JSON.stringify(localStorage));
  assert.ok(!known.includes("Secret plans"), "the name arrives only after accepting");
  assert.equal(JSON.parse(await bob.evaluate(() => localStorage["tailsend-friends"])).friends[0].offers[0].offer.link, "");
  await bob.getByRole("button", { name: "Accept" }).click();
  await ann.getByText("Accepted").waitFor({ timeout: 40_000 }).catch(async (error) => {
    console.log("ANN", await ann.evaluate(() => localStorage["tailsend-friends"].slice(0, 1500)), "\nBOB", await bob.evaluate(() => localStorage["tailsend-friends"].slice(0, 1500)), errors);
    await shot(ann, "fail-ann"); await shot(bob, "fail-bob");
    throw error;
  });
  await shot(ann, "accepted");
  await bob.getByRole("button", { name: /^Secret plans/ }).waitFor({ timeout: 40_000 });
  await shot(bob, "shared-with-me");
  await bob.getByRole("button", { name: /^Secret plans/ }).click();
  await bob.getByRole("heading", { name: "Secret plans" }).waitFor({ timeout: 40_000 });
  const save = bob.waitForEvent("download");
  await bob.getByRole("button", { name: "Downloads" }).click();
  assert.equal(sha(readFileSync(await (await save).path())), sha(files["Portrait.jpg"]));
  await bob.getByRole("button", { name: "Back" }).click();

  // It leaves Bob's list when Ann stops, and a refusal is seen by Ann.
  await ann.getByRole("button", { name: "Stop sharing" }).click();
  await ann.getByRole("button", { name: "Close the link" }).click();
  await bob.getByRole("button", { name: /^Secret plans/ }).waitFor({ state: "detached", timeout: 40_000 });
  await share("Sunset.jpg", "More plans");
  await bob.getByRole("button", { name: "Decline" }).click();
  await ann.getByText("Declined").waitFor({ timeout: 40_000 });
  // Taking an accepted folder off the list is a refusal too.
  await ann.getByRole("button", { name: "Back" }).click();
  await share("Sunset.jpg", "Last plans");
  await bob.getByRole("button", { name: "Accept" }).click();
  await bob.getByRole("button", { name: "Remove Last plans" }).click({ timeout: 40_000 });
  await bob.getByRole("button", { name: "Remove", exact: true }).last().click();
  await bob.getByRole("button", { name: /^Last plans/ }).waitFor({ state: "detached" });
  await ann.getByText("Declined").waitFor({ timeout: 40_000 });

  // A new visit remembers the friend, and a removal reaches the other side.
  await ann.close();
  await bob.reload();
  await tab(bob, "Friends");
  await bob.locator(".people").getByText("Ann").waitFor();
  await shot(bob, "friends");
  assert.equal(await bob.getByRole("alertdialog").count(), 0);
  console.log("friends ok");
}

async function until(condition) {
  for (let i = 0; i < 200; i++) {
    if (await condition()) return;
    await new Promise((next) => setTimeout(next, 200));
  }
  throw new Error("nothing happened for 40 seconds");
}

async function iphone() {
  const before = new Set(records.keys());
  const safari = await webkit.launch();
  const context = await safari.newContext(devices["iPhone 15"]);
  // The test engine has no share sheet, so this one records what it would have been given.
  await context.addInitScript(() => {
    navigator.share = async ({ files }) => {
      window.shared = await Promise.all([...files].map(async (file) => {
        const digest = await crypto.subtle.digest("SHA-256", await file.arrayBuffer());
        return [file.name, file.type, [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("")];
      }));
    };
  });
  const phone = await context.newPage();
  phone.on("pageerror", (error) => errors.push(`iphone: ${error}`));
  phone.on("console", (message) => message.type() === "error" && errors.push(`iphone: ${message.text()}`));
  await phone.goto(origin + "/" + new URL(link).hash);
  await phone.waitForFunction(() => document.querySelectorAll(".preview img").length === 3, null, { timeout: 60_000 });
  assert.equal(await phone.getByRole("button", { name: "Open in the app" }).count(), 0, "an iPhone has no app to open");
  await phone.getByRole("button", { name: "Save all" }).click();
  await phone.getByText("5 files ready.").waitFor({ timeout: 600_000 });
  await shot(phone, "iphone-ready");
  await phone.getByRole("button", { name: "Save to Photos or Files" }).click();
  await phone.waitForFunction(() => window.shared);
  const shared = await phone.evaluate(() => window.shared);
  assert.deepEqual(Object.fromEntries(shared.map(([name, , hash]) => [name, hash])), Object.fromEntries(Object.entries(files).map(([name, data]) => [name, sha(data)])));
  assert.equal(shared.find(([name]) => name === "Sunset.jpg")[1], "image/jpeg");

  const sender = await context.newPage();
  await sender.goto(origin);
  await sender.getByRole("button", { name: "Next" }).click();
  await sender.getByRole("button", { name: "Next" }).click();
  await sender.locator(".tip").waitFor();
  await shot(sender, "iphone-intro");
  await sender.getByRole("button", { name: "Skip" }).click();
  await sender.getByRole("button", { name: "New share" }).click();
  const chooser = sender.waitForEvent("filechooser");
  // A phone chooses between its photos and other files.
  await sender.getByRole("button", { name: "Gallery" }).waitFor();
  await sender.getByRole("button", { name: "Files" }).click();
  await (await chooser).setFiles(join(folder, "Portrait.jpg"));
  await sender.getByRole("button", { name: "Create link" }).click();
  const shown = await sender.locator(".link").innerText({ timeout: 40_000 });
  await shot(sender, "iphone-open");
  const friend = await open(origin + "/" + shown.slice(shown.indexOf("#")), { width: 390, height: 844 });
  await friend.waitForFunction(() => document.querySelectorAll(".preview img").length === 1, null, { timeout: 60_000 });
  const save = friend.waitForEvent("download");
  await friend.getByRole("button", { name: "Downloads" }).click();
  assert.equal(sha(readFileSync(await (await save).path())), sha(files["Portrait.jpg"]));
  await safari.close();
  // A closed page cannot delete its record. The real one expires.
  for (const id of records.keys()) if (!before.has(id)) records.delete(id);
  console.log("iphone ok");
}

await friends();

const unexpected = errors.filter((text) => !/ERR_INTERNET_DISCONNECTED|WebSocket|status of (404|410|500)/.test(text));
assert.deepEqual(unexpected, []);
console.log("ok");
await browser.close();
server.close();
