# tailcat-rs is a pinned submodule

The browser half of tailcat-rs is not on crates.io and is declared as a `cdylib` only, so Cargo
cannot depend on it. `crates/tailcat-web` is a manifest with no code whose library path points into
the submodule. That gives us the upstream source unmodified and one pinned commit for both the
native and the browser side. Copying the code in would have meant maintaining a fork.

Since 0.7.1 the submodule points to a fork, `georgedakoul/tailcat-rs`, branch `tailsend`, with one commit on
top of upstream: the loop of the native half slept for 2 ms at a time even with nothing to do, which cost a
waiting computer over 2% of a core. The fork goes away once upstream has a fix. Until then, take new upstream
versions by rebasing that branch, and keep it this small.
