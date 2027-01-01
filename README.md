# TailSend

Send photos, videos and any other file straight from your phone, with one link and no size limit.

You put files in a folder, give it a name and a picture, and get a short link. While the share is open, anyone with the link sees the files in
their browser and saves one, some or all of them. They install nothing. The files are never uploaded
to a server: they travel end-to-end encrypted from your device to theirs, over
[Tailcat](https://github.com/tailscale/tailcat). The app is written in Rust.

![TailSend on a computer and on a phone](docs/images/showcase.webp)

| First page | One share | What people see |
| :---: | :---: | :---: |
| ![The first page of the Android app](docs/images/home.webp) | ![An open share with its QR code](docs/images/share.webp) | ![The recipient's view of the files](docs/images/receive.webp) |

## Use it

| Device | How to get it | What you can do |
| --- | --- | --- |
| Android 10 or newer | The APK from [Releases](https://github.com/georgedakoul/tailsend/releases) | Send. Shares stay open while the phone is locked, after TailSend is closed, and after a restart. |
| Windows, macOS, Linux | [Installer for your system](https://github.com/georgedakoul/tailsend/releases) | Send while the app is open. Shares return with the same link at the next start. |
| iPhone and iPad | [tailsend.koulouris.dev](https://tailsend.koulouris.dev) in Safari, then Share, then Add to Home Screen | Send while the screen is on. Receive. |
| Any computer | [tailsend.koulouris.dev](https://tailsend.koulouris.dev) | Send while the tab is open. Receive. |

**To send:** press New share and choose files. On a phone, Gallery shows your photos and videos and Files shows
everything else. Android removes the location from photos picked in Gallery, and Files sends them untouched. Give the folder a name and a picture if you like, and
choose how long it stays open: 1, 3, 7 or 30 days, or until you stop it. Press Create link, then send
the link or show the QR code. You can have several shares open at once and stop each one at any time.

**Friends** get folders without a link. Add someone by letting them scan the QR code on your Profile
page, by opening their link, or with **Visible nearby**, which finds people around you over Bluetooth,
also while the app is closed, and tells you once about each of them. It works in the Android and desktop apps. They have to accept first. Then choose them when you make a share,
and they are asked again: they see who offers how many files, and nothing else until they accept. You
see their answer on the share. Accepted folders appear under Shared with you. On a computer a small part
of TailSend waits for friends after you close the window, starts with the computer, and shows a
notification when one of them sends you something. With the Android app closed, their device wakes
yours through Google, which learns only that. The phone then asks their device what is new.

**Settings,** on the Profile page, has the language and what you are notified about: folders and requests
from friends, and folders that close soon, yours or a friend's you have not saved. TailSend speaks
Albanian, Bulgarian, Dutch, English, French, German, Greek, Italian, Polish, Portuguese, Romanian,
Spanish, Turkish and Ukrainian, and starts in the language of the device.

**Your profile** is a name and a photo that people see on your shares. It starts with an invented name
and is kept only on your device.

**To receive:** open the link or scan the QR code. With the Android app installed it opens there. On a computer it
opens in the browser, where **Open in the app** continues in the installed app. Tap a photo to see it in full, tick the files you want, or save
everything.

Where saved files go depends on what the browser allows:

- The apps, and Chrome and Edge on a computer, let you choose a folder, or use Downloads.
- An iPhone opens the share sheet, where you choose Photos or Files.
- Other browsers save to Downloads.

### Installing on Windows and macOS

Neither app is signed with a paid certificate, so both systems warn you the first time.

- **Windows 10 and 11:** open `tailsend-windows.exe`. If SmartScreen appears, choose More info, then Run
  anyway. It installs for your user only and needs no administrator.
- **Mac:** open the .dmg for your chip (`apple` for M1 and newer, `intel` for older Macs) and drag
  TailSend to Applications. Open it once, then go to System Settings, Privacy & Security, and choose
  Open Anyway.

### Installing on Linux

The AppImage runs on any recent distribution: make it executable and open it. On Ubuntu and Debian the
.deb adds TailSend to the menu: `sudo apt install ./tailsend-linux.deb`. Files given on the command
line, or dropped on the icon, go straight into a new share.

### Installing the APK

An APK installs an Android app without Google Play. Download it on the phone, open it, and allow your
browser to install apps when Android asks. Android warns about every app that comes from outside the
store. Updates do not arrive by themselves, so check Releases for a newer version.

## How it works

```mermaid
sequenceDiagram
    participant S as Sender's device
    participant W as tailsend.koulouris.dev
    participant R as Tailcat relay
    participant B as Recipient's browser

    S->>S: Make a new key and a ten-character code
    S->>R: Wait for visitors at the nearest relay
    S->>W: Store the address, encrypted with the code
    S-->>B: Send the link in any chat
    B->>W: Load the web page (the code after # is not sent)
    W-->>B: Page, WebAssembly and the encrypted address
    B->>B: Decrypt the address with the code
    B->>R: Connect to the address
    R->>S: Pass on encrypted packets
    Note over S,B: WireGuard tunnel from end to end. The relay sees only ciphertext.
    B->>S: List the files
    S-->>B: Folder name, sender, file names, sizes and previews
    B->>S: File 3, from byte 0
    S-->>B: The file
    Note over S,B: The connection drops and comes back
    B->>S: File 3, from byte 48000000
    S-->>B: The rest of the file
```

1. **The link is the key.** Each share gets its own Tailcat address and a random code. The code sits
   after the `#` of the link, and browsers never send that part to a web server.
2. **The web server cannot open a share.** It serves the app and keeps one small record per share: the
   address, encrypted with a key that only the code yields. It never sees a file or a name. The
   address is deleted when the share stops, and expires within two days if the sender disappears. A
   mark that the share was stopped stays for 30 days, for the people who have it in their list.
3. **The relay joins two devices that cannot reach each other.** It forwards WireGuard packets that
   it cannot read.
4. **The sender's device answers requests.** It lists the files, makes small previews, and reads each
   file from disk as it goes out, unchanged. Nothing outside the chosen files can be asked for.
5. **The recipient writes to disk as bytes arrive.** They go to the chosen folder, or to the
   browser's private storage first. An interrupted file continues where it stopped.
6. **Stop ends everything.** The key is thrown away, so the old link can never work again. A share whose
   time is up only closes: it turns grey, and its owner can open it again under the same link.
7. **The apps remember open shares.** Their keys and the places of their files are kept in the app's
   private storage, so after a restart each share returns with the same link. Files that were
   deleted or edited meanwhile are left out.

8. **The recipient's app remembers what was opened.** A folder opened with a link or a QR code stays
   under "Shared with you" until its sender stops it, its time is up, or the recipient removes it.
9. **Friends' devices visit each other.** Each person has a permanent code, stored like a share's, and
   friends hold a secret between them that proves who is visiting. No server knows who is friends with
   whom. While both apps are open, news travels at once, otherwise when the other one opens.
10. **Nothing arrives before it is accepted.** Until then the sender's device does not send the folder's
    name, its picture or its link, and the receiving one drops them if it does. A person's photo
    goes to their friends and to those they ask to become one.

| People nearby | An offered folder |
| :---: | :---: |
| ![People nearby on the Friends page](docs/images/nearby.webp) | ![The question before a folder opens](docs/images/question.webp) |

## Limits worth knowing

- **A phone without Google services hears of a folder within about 15 minutes,** or later when it saves
  battery. Others are woken within seconds. A friend request waits until the app is opened.
- **Friends of a browser live in that browser.** Clearing its data clears them, and one tab at a time
  can use them.
- **Visible nearby needs Bluetooth on both sides,** and no browser has it, so an iPhone uses the QR code
  or a link.

- **There is no cap on size, but there is one on speed.** A browser cannot make a direct Tailcat
  connection, so transfers pass through the free relays that Tailscale runs, which limit their rate
  and promise no uptime. In our tests one recipient got between 0.7 and 1.5 MB/s, which is 11 to 24
  minutes for a gigabyte.
- **An iPhone pauses web apps.** A share from an iPhone stops while the screen is off or another app
  is in front. The page keeps the screen on while a share is open.
- **Shares from a browser end with the page.** The apps bring them back.
- **A computer that sleeps or closes TailSend pauses its shares.** They return with the same link.
- **Some Android makers stop background apps** in spite of the notification. If shares die on such a
  phone, turn off battery optimization for TailSend.
- **The recipient needs free space** for what they save. Private browsing windows may keep files in
  memory, so use a normal window for large videos.
- **Videos sent from a browser or a computer have no preview picture.** Videos sent from the Android
  app do.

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
| `crates/core` | The wire protocol, resuming downloads, friends, file name safety and links. No platform code. |
| `crates/app` | The interface, in [Dioxus](https://dioxuslabs.com). `src/platform/native` hosts shares on phones and computers, `src/platform/web.rs` in a browser. `android` holds the Kotlin that Rust cannot replace: file picker, notification, service. |
| `crates/worker` | Networking for the web, in a Web Worker so that a hidden tab keeps its speed. |
| `site` | The Cloudflare Worker that keeps the encrypted records behind short links. |
| `crates/tailcat-web` | A manifest that builds the browser half of tailcat-rs as a library. |
| `vendor/tailcat-rs` | The pinned upstream source, as a git submodule. |
| `docs/adr` | Why things are the way they are. |

### The protocol

A connection carries requests one after another. Each is a 4-byte big-endian length and JSON:

| Request | Answer |
| --- | --- |
| `{"op":"list"}` | `{"kind":"files","files":[{"name","size","mime"}],"name","cover","sender","ends"}` |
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

**Desktop**, into `dist-desktop/`, for the system it runs on:

```sh
scripts/build-desktop.sh
```

On Linux it needs the development packages of WebKitGTK 4.1, D-Bus and `libxdo`, `patchelf` and
`squashfs-tools`. Build on Ubuntu 22.04, or a container of it, because the result only runs on systems
at least as new as the one that built it. The Windows and Mac apps come from the `desktop` workflow on
GitHub, which also installs each one and opens a test share. Give it three new codes per run.

For Android, set `KEYSTORE` and `KEYSTORE_PASSWORD` to sign with your own key. Without them the debug key is used.

## Test

```sh
cargo test -p tailsend-core -p tailsend
node --test site/
```

The end-to-end test builds on the web output. It sends files between real browsers over the real
relays, cuts the connection, and compares SHA-256 hashes:

```sh
PLAYWRIGHT=/path/to/node_modules/playwright-core CHROME=/usr/bin/chromium node scripts/e2e.mjs
```

Add `WEBKIT=1` to play an iPhone too, as recipient and as sender. `FRIENDS=1` runs only the part about
friends.

## Host your own

`npx wrangler deploy` publishes the web app and the Worker to Cloudflare. First create your own KV
namespace with `npx wrangler kv namespace create tailsend-links`, put its id in `wrangler.jsonc`, and
change the domain there and in `crates/core/src/link.rs`. On another host, send the headers in
`crates/app/public/_headers`. Without the Worker, links are long but work.

To use [your own relay](https://github.com/tailscale/tailscale/tree/main/cmd/derper#derp) instead of
Tailscale's, publish a relay map with CORS enabled, then point `RELAY_MAP` in `crates/worker/src/js.rs`
and `fetch_derp_map` in `crates/app/src/platform/android.rs` at it.

## Support

TailSend is free and has no ads. If it saves you time, you can
[sponsor its development](https://github.com/sponsors/georgedakoul).

## License

[MIT](LICENSE). tailcat-rs is BSD-3-Clause, see `vendor/tailcat-rs/LICENSE` and its
`THIRD_PARTY_NOTICES.md`. The web app carries both texts at `/licenses.txt`.

The photos are from [Unsplash](https://unsplash.com/license), by Margaret Barley, Martin Wessely, Anton
Sulsky, May Pamintuan and others.

TailSend is not affiliated with Tailscale. WireGuard is a registered trademark of Jason A. Donenfeld.
