import init, { run } from "./tailsend_worker.js";

// The page may speak before the module has loaded.
const early = [];
self.onmessage = (event) => early.push(event);
// Resolves to whether this tab may talk with friends, and holds the right until the tab closes.
self.claimFriends = () =>
  new Promise((answer) =>
    navigator.locks.request("tailsend-friends", { ifAvailable: true }, (lock) => {
      answer(Boolean(lock));
      return lock && new Promise(() => {});
    }));
await init();
run();
for (const event of early) self.onmessage(event);
