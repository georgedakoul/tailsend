# tailcat-rs is a pinned submodule

The browser half of tailcat-rs is not on crates.io and is declared as a `cdylib` only, so Cargo
cannot depend on it. `crates/tailcat-web` is a manifest with no code whose library path points into
the submodule. That gives us the upstream source unmodified and one pinned commit for both the
native and the browser side. Copying the code in would have meant maintaining a fork.
