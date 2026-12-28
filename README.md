# TailSend

Send photos, videos and any other file straight from your phone, with one link and no size limit.

You pick files and get a link. While you keep the share open, anyone with the link sees the files in
their browser and saves one, some or all of them. They install nothing. The files are never uploaded
to a server: they travel end-to-end encrypted from your device to theirs, over
[Tailcat](https://github.com/tailscale/tailcat). The app is written in Rust.

| Introduction | Sending from Android | Receiving in a browser |
| :---: | :---: | :---: |
| ![The first step of the introduction](docs/images/intro.webp) | ![An open share with its QR code](docs/images/share.webp) | ![The recipient's view of the files](docs/images/receive.webp) |

## Use it

| Device | How to get it | What you can do |
| --- | --- | --- |
| Android 10 or newer | The APK from [Releases](https://github.com/georgedakoul/tailsend/releases) | Send. The share stays open while the phone is locked. |
| iPhone and iPad | [tailsend.koulouris.dev](https://tailsend.koulouris.dev) in Safari, then Share, then Add to Home Screen | Send while the screen is on. Receive. |
| PC and Mac | [tailsend.koulouris.dev](https://tailsend.koulouris.dev) | Send while the tab is open. Receive. |

**To send:** choose files, press Create link, and send the link or show the QR code. Press Stop when
everyone has the files.

**To receive:** open the link. Tap a photo to see it in full, tick the files you want, or save
everything.

Where saved files go depends on what the browser allows:

- Chrome and Edge on a computer let you choose a folder, or use Downloads.
- An iPhone opens the share sheet, where you choose Photos or Files.
- Other browsers save to Downloads.

### Installing the APK

An APK installs an Android app without Google Play. Download it on the phone, open it, and allow your
browser to install apps when Android asks. Android warns about every app that comes from outside the
store. Updates do not arrive by themselves, so check Releases for a newer version.

## How it works

```mermaid
sequenceDiagram
    participant S as Sender's device
    participant R as Tailcat relay
    participant W as tailsend.koulouris.dev
    participant B as Recipient's browser

    S->>S: Make a new key and listen
    S->>R: Wait for visitors at the nearest relay
    S-->>B: Send the link in any chat
    B->>W: Load the web page (the part after # is not sent)
    W-->>B: Page and WebAssembly
    B->>R: Connect with the address from the link
    R->>S: Pass on encrypted packets
    Note over S,B: WireGuard tunnel from end to end. The relay sees only ciphertext.
    B->>S: List the files
    S-->>B: Names, sizes and previews
    B->>S: File 3, from byte 0
    S-->>B: The file
    Note over S,B: The connection drops and comes back
    B->>S: File 3, from byte 48000000
    S-->>B: The rest of the file
```

1. **The link is the key.** Pressing Create link makes a new Tailcat address, which holds the public
   key and a secret of that share. It sits after the `#` of the link, and browsers never send that
   part to a web server.
2. **The web server only serves the app.** It is a set of static files. It never sees a file, a file
   name or an address.
3. **The relay joins two devices that cannot reach each other.** It forwards WireGuard packets that
   it cannot read.
4. **The sender's device answers requests.** It lists the files, makes small previews, and reads each
   file from disk as it goes out. Nothing outside the chosen files can be asked for.
5. **The recipient writes to disk as bytes arrive.** They go to the chosen folder, or to the
   browser's private storage first. An interrupted file continues where it stopped.
6. **Stop ends everything.** The key is thrown away, so the old link can never work again.

## Limits worth knowing

- **There is no cap on size, but there is one on speed.** A browser cannot make a direct Tailcat
  connection, so transfers pass through the free relays that Tailscale runs, which limit their rate
  and promise no uptime. In our tests one recipient got between 0.7 and 1.5 MB/s, which is 11 to 24
  minutes for a gigabyte.
- **An iPhone pauses web apps.** A share from an iPhone stops while the screen is off or another app
  is in front. The page keeps the screen on while a share is open.
- **On Android, swiping TailSend out of the recent apps ends the share.** Locking the phone, pressing
  Home or using other apps does not.
- **Some Android makers stop background apps** in spite of the notification. If shares die on such a
  phone, turn off battery optimization for TailSend.
- **The recipient needs free space** for what they save. Private browsing windows may keep files in
  memory, so use a normal window for large videos.
- **Videos sent from a browser have no preview picture.** Videos sent from the Android app do.

## Security

- Anyone who has the link can see and save the files while the share is open. Treat it like the files
  themselves.
- Tailscale's relays can see the network addresses of both sides and how much data passes, but not
  the contents.
- The recipient's browser treats names and types from the sender as untrusted, and the page runs
  under a strict Content Security Policy.
- The networking comes from [tailcat-rs](https://github.com/spullara/tailcat-rs), an independent Rust
  port of Tailcat that calls itself experimental. It has had no security audit, and neither has
  TailSend.

Please report a vulnerability through
[a private advisory](https://github.com/georgedakoul/tailsend/security/advisories/new), not an issue.

## Code

| Path | What it holds |
| --- | --- |
| `crates/core` | The wire protocol, file name safety and links. No platform code. |
| `crates/app` | The interface, in [Dioxus](https://dioxuslabs.com). `src/platform` holds what differs between Android and the web, `android` the Kotlin that Rust cannot replace: file picker, notification, service. |
| `crates/worker` | Networking for the web, in a Web Worker so that a hidden tab keeps its speed. |
| `crates/tailcat-web` | A manifest that builds the browser half of tailcat-rs as a library. |
| `vendor/tailcat-rs` | The pinned upstream source, as a git submodule. |
| `docs/adr` | Why things are the way they are. |

### The protocol

A connection carries requests one after another. Each is a 4-byte big-endian length and JSON:

| Request | Answer |
| --- | --- |
| `{"op":"list"}` | `{"kind":"files","files":[{"name","size","mime"}]}` |
| `{"op":"thumb","id":2}` | `{"kind":"data","len":N}` and N bytes of JPEG, or `{"kind":"missing"}` |
| `{"op":"file","id":2,"offset":0}` | `{"kind":"data","len":N}` and the file from that offset, or `{"kind":"missing"}` |

A recipient uses one connection to browse and another to save, so previews keep loading during a large
download.

## Build

You need Rust 1.99 or newer, clang, and:

```sh
git clone --recurse-submodules https://github.com/georgedakoul/tailsend.git
cd tailsend
rustup target add wasm32-unknown-unknown aarch64-linux-android
cargo install dioxus-cli --version 0.7.10 --locked
cargo install wasm-bindgen-cli --version 0.2.131 --locked   # must equal the version in Cargo.lock
```

**Web**, into `dist/`:

```sh
scripts/build-web.sh
```

It needs a secure origin, so serve `dist/` over HTTPS or from `localhost`.

**Android**, into `dist-android/tailsend.apk`. This also needs JDK 17 and an Android SDK with platform
36, build tools and an NDK:

```sh
export ANDROID_HOME=~/Android/Sdk
scripts/build-android.sh
```

Set `KEYSTORE` and `KEYSTORE_PASSWORD` to sign with your own key. Without them the debug key is used.

## Test

```sh
cargo test -p tailsend-core -p tailsend
```

The end-to-end test builds on the web output. It sends files between real browsers over the real
relays, cuts the connection, and compares SHA-256 hashes:

```sh
PLAYWRIGHT=/path/to/node_modules/playwright-core CHROME=/usr/bin/chromium node scripts/e2e.mjs
```

Add `WEBKIT=1` to play an iPhone too, as recipient and as sender.

## Host your own

The web app is static. `wrangler.jsonc` publishes it to Cloudflare with `npx wrangler deploy`. On
another host, send the headers in `crates/app/public/_headers`. Change the domain in
`crates/core/src/link.rs` and `wrangler.jsonc`.

To use [your own relay](https://github.com/tailscale/tailscale/tree/main/cmd/derper#derp) instead of
Tailscale's, publish a relay map with CORS enabled, then point `RELAY_MAP` in `crates/worker/src/js.rs`
and `fetch_derp_map` in `crates/app/src/platform/android.rs` at it.

## License

[MIT](LICENSE). tailcat-rs is BSD-3-Clause, see `vendor/tailcat-rs/LICENSE` and its
`THIRD_PARTY_NOTICES.md`. The web app carries both texts at `/licenses.txt`.

TailSend is not affiliated with Tailscale. WireGuard is a registered trademark of Jason A. Donenfeld.
