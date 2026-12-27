import init, { run } from "./tailsend_worker.js";

// The page may speak before the module has loaded.
const early = [];
self.onmessage = (event) => early.push(event);
await init();
run();
for (const event of early) self.onmessage(event);
