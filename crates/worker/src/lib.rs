//! Networking for the web app. It lives in a Web Worker because browsers slow the timers of a
//! background tab's main thread, which would stall a share the moment its tab is hidden.
#![cfg(target_arch = "wasm32")]

mod guest;
mod host;
mod js;
mod links;
mod sink;

use js_sys::Array;
use std::collections::HashMap;
use tailsend_core::bridge::{FromWorker, ToWorker};
use wasm_bindgen::prelude::*;
use web_sys::{DedicatedWorkerGlobalScope, MessageEvent};

// Links the module whose start function publishes `tailcatListen` and `tailcatDial`.
use tailcat_web as _;

fn scope() -> DedicatedWorkerGlobalScope {
    js_sys::global().unchecked_into()
}

fn post(message: &FromWorker, beside: Option<&JsValue>) {
    let json = serde_json::to_string(message).expect("bridge messages always serialize");
    let parts = Array::of1(&json.into());
    if let Some(value) = beside {
        parts.push(value);
    }
    if let Err(error) = scope().post_message(&parts) {
        web_sys::console::error_1(&error);
    }
}

#[wasm_bindgen]
pub fn run() {
    let mut hosts = HashMap::new();
    let mut guest = None;
    let receive = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        let parts: Array = event.data().unchecked_into();
        let json = parts.shift().as_string().unwrap_or_default();
        let Ok(message) = serde_json::from_str::<ToWorker>(&json) else {
            return;
        };
        match message {
            ToWorker::Host { id, folder } => {
                hosts.insert(id, host::Host::start(id, folder, parts.iter().collect()));
            }
            ToWorker::StopHosting(id) => {
                hosts.remove(&id);
            }
            ToWorker::Open(link) => guest = Some(guest::Guest::open(link)),
            other => {
                if let Some(guest) = &guest {
                    guest.handle(other, parts.iter().next());
                }
            }
        }
    });
    scope().set_onmessage(Some(receive.as_ref().unchecked_ref()));
    receive.forget();
}
