# TailSend

Rust workspace: a web app, an Android app and a desktop app that share files over Tailcat. The README explains the
design, `docs/adr/` the decisions.

## Commands

- Tests: `cargo test -p tailsend-core -p tailsend`. and `node --test site/`. Healthy: 29, 15 and 6 passed.
- Lint: `cargo clippy -p tailsend-core -p tailsend --all-targets`, and for the web
  `cargo clippy -p tailsend-worker -p tailsend --features tailsend/web --target wasm32-unknown-unknown`.
- Web: `scripts/build-web.sh`, then `scripts/e2e.mjs` (usage in the file). Healthy: last line `ok`.
- Android: `scripts/build-android.sh x86_64-linux-android` for the emulator, no argument for phones.

- Google Play: `docs/play-store.md` has every answer for Play Console, and the signing trap.
- A reported share: `scripts/block-link.sh '<link>'` switches its short link off for good.
- Desktop: `scripts/build-desktop.sh`, on Ubuntu 22.04 or a container of it. Try the packages on a clean
  Ubuntu, Fedora and Arch: each has failed there once while working on the build machine.

- Windows and Mac: `gh workflow run desktop.yml -f codes="<three new ten-character codes>"`, then download
  from `https://tailsend.koulouris.dev/#<code>` while the step "Install and try" runs. A code used before
  belongs to its first sender, so the site refuses it and the test looks broken.

- Bluetooth: two emulators started with `-read-only -port 5554` and `-port 5556` hear each other. Disable
  `com.android.vending` in them first, or its update of WebView closes the app in the middle of a test.

## Traps

- Messages between friends are internally tagged enums. Maps with number keys do not survive that JSON.
- The browser half of tailcat-rs keeps a place for every visitor forever and has 1024, and the native half
  keeps greeting visitors that left. `worker/friends.rs` and `native/road.rs` work around both.
- What a friend may see before accepting is ADR 0006. Keep the names, covers and links of folders out of it.

- `crates/app/public/privacy.html` states what is stored and sent. A change to storage, permissions, relays or
  the Worker has to change it too.
- The page's security policy forbids `eval`. `document::eval`, `document::Title` and similar Dioxus
  helpers use it on the web and stop the whole interface. The end-to-end test catches this.
- `dx`, the `dioxus` crate and `wasm-bindgen` need matching versions: 0.7.10, 0.7.10, `Cargo.lock`.
- On a PC a process without a window (`--wait-for-friends`, ADR 0007) may hold the lock on the app's folder. It ends
  when a window asks for it. With `TAILSEND_DATA` set, nothing is registered to start with the computer.
- Closing the Android window ends the process, which the window library does. The service then starts
  a new one, and `platform/native/saved.rs` brings the shares back with the same link.
- `tailsend://` links are registered in a different place on each system: `AndroidManifest.xml`, `complete_dmg`
  in `scripts/build-desktop.sh`, `icons/tailsend.desktop` for the .deb, and `register_links` in
  `native/desktop.rs` for Windows and AppImages. The `[deep_links]` part of `Dioxus.toml` did not reach the Mac app.
- Android opens `https` links in the app only when it is signed with the release key, which `assetlinks.json` names.
- Every text on the screen goes through `words.rs` (`t`, `tf`, `n_of`, `k`, and `say` in Kotlin). The English is the key
  in `crates/app/lang/*.json`, and a test names what each language lacks. `LIST_TEXTS=<file>` writes all keys.
- `cmd jobscheduler run -f dev.koulouris.tailsend 2` makes an emulator look for news at once, also with the app closed.
- Waking a phone (ADR 0009) needs the Worker secret `FCM_ACCOUNT`. The emulator image has Google services, so it can be
  tested there, also in deep sleep: `dumpsys deviceidle force-idle`.
  Two emulators from one AVD are one phone to Google: a wake-up goes to the other one, which has no TailSend, and the
  token then answers `NotRegistered`. Use an AVD of its own.
- Two emulators beside other work overload this laptop. An app that stops responding then waits for graphics.
- The site stores each visit to a code in KV, which allows 1000 writes a day for free. The job that looks for news
  only reads, so keep `publish` out of it.
- Text fields use `initial_value`. A controlled `value` loses letters under fast typing on Android.
- The wire format has users in the field: new parts of `Folder` need `#[serde(default)]`.
- Do not open extra connections to beat the shared relays' rate limit. They are a free public service.
- Deploying is `npx wrangler deploy` after a web build. It goes live at once, so ask first.
- Cloudflare Access locks every `*.koulouris.dev` name by default. The entry "tailsend (public)" opens
  this one, and without it every shared link ends at a login page.

## Agent skills

### Issue tracker

GitHub issues in `georgedakoul/tailsend`. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default labels. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context. See `docs/agents/domain.md`.
