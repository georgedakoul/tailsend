# TailSend

Rust workspace: a web app, an Android app and a desktop app that share files over Tailcat. The README explains the
design, `docs/adr/` the decisions.

## Commands

- Tests: `cargo test -p tailsend-core -p tailsend`. and `node --test site/`. Healthy: 10, 6 and 3 passed.
- Lint: `cargo clippy -p tailsend-core -p tailsend --all-targets`, and for the web
  `cargo clippy -p tailsend-worker -p tailsend --features tailsend/web --target wasm32-unknown-unknown`.
- Web: `scripts/build-web.sh`, then `scripts/e2e.mjs` (usage in the file). Healthy: last line `ok`.
- Android: `scripts/build-android.sh x86_64-linux-android` for the emulator, no argument for phones.

- Desktop: `scripts/build-desktop.sh`, on Ubuntu 22.04 or a container of it. Try the packages on a clean
  Ubuntu, Fedora and Arch: each has failed there once while working on the build machine.

- Windows and Mac: `gh workflow run desktop.yml -f codes="<three new ten-character codes>"`, then download
  from `https://tailsend.koulouris.dev/#<code>` while the step "Install and try" runs. A code used before
  belongs to its first sender, so the site refuses it and the test looks broken.

## Traps

- The page's security policy forbids `eval`. `document::eval`, `document::Title` and similar Dioxus
  helpers use it on the web and stop the whole interface. The end-to-end test catches this.
- `dx`, the `dioxus` crate and `wasm-bindgen` need matching versions: 0.7.10, 0.7.10, `Cargo.lock`.
- Closing the Android window ends the process, which the window library does. The service then starts
  a new one, and `platform/native/saved.rs` brings the shares back with the same link.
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
