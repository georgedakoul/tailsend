use crate::host::{RENEW_LINK_MS, listen};
use crate::js::{self, TailcatConn};
use crate::links::ShortLink;
use crate::post;
use futures_util::future::join_all;
use gloo_timers::future::TimeoutFuture;
use js_sys::Uint8Array;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Error, Result};
use std::rc::Rc;
use tailsend_core::bridge::FromWorker;
use tailsend_core::friends::{Book, Change, Circle, look, sync, welcome};
use tailsend_core::{Code, FRIENDS_PORT, Locker};
use wasm_bindgen_futures::spawn_local;

const VISIT_EVERY_MS: u32 = 60_000;

struct Shared {
    book: RefCell<Book>,
    /// Deriving a locker is slow on purpose, and a friend is visited every minute.
    lockers: RefCell<HashMap<String, Locker>>,
}

#[derive(Clone)]
pub struct Friends(Rc<Shared>);

impl Friends {
    pub fn start(book: Book) -> Self {
        let friends = Self(Rc::new(Shared {
            book: RefCell::new(book),
            lockers: RefCell::default(),
        }));
        let service = friends.clone();
        spawn_local(async move {
            if js::claim_friends().await.is_truthy() {
                service.with(Book::open);
                service.run().await;
            } else {
                post(&FromWorker::BookBusy, None);
            }
        });
        friends
    }

    pub fn change(&self, change: Change) {
        let codes = self.with(|book| book.apply(change));
        self.visit(codes, true);
    }

    pub fn look(&self, code: String) {
        let friends = self.clone();
        spawn_local(async move {
            let card = look(&friends, &code).await.ok();
            post(&FromWorker::Looked { code, card }, None);
        });
    }

    fn visit(&self, codes: Vec<String>, news: bool) {
        for code in codes {
            let friends = self.clone();
            // A friend who is away hears of it on the next visit.
            spawn_local(async move { drop(sync(&friends, &code, news).await) });
        }
    }

    async fn run(self) {
        let identity = self.0.book.borrow().identity.clone();
        let visitors = self.clone();
        let opened = loop {
            let visitors = visitors.clone();
            let on_connection = move |port, conn| {
                if port != FRIENDS_PORT {
                    return;
                }
                let friends = visitors.clone();
                spawn_local(async move {
                    if let Ok(news) = welcome(&friends, conn).await {
                        friends.visit(news, false);
                    }
                });
            };
            match listen(&identity, on_connection).await {
                Ok(opened) => break opened,
                Err(_) => TimeoutFuture::new(15_000).await,
            }
        };
        let (_listener, address, identity) = opened;
        let link = self.with(|book| {
            book.identity = identity;
            let code = Code::parse(&book.code).unwrap_or_else(Code::random);
            ShortLink::existing(code, book.owner.clone())
        });
        let mut renewed = f64::MIN;
        loop {
            let now = js_sys::Date::now();
            if now - renewed > RENEW_LINK_MS && link.publish(&address).await.is_ok() {
                renewed = now;
            }
            let codes = self.0.book.borrow().to_visit();
            for some in codes.chunks(6) {
                join_all(some.iter().map(|code| sync(&self, code, false))).await;
            }
            TimeoutFuture::new(VISIT_EVERY_MS).await;
        }
    }
}

impl Circle for Friends {
    type Conn = TailcatConn;

    async fn reach(&self, code: &str) -> Result<TailcatConn> {
        let known = self.0.lockers.borrow().get(code).cloned();
        let locker = match known {
            Some(locker) => locker,
            None => {
                let parsed = Code::parse(code).ok_or_else(|| Error::other("not a code"))?;
                let locker = parsed.locker();
                let mut lockers = self.0.lockers.borrow_mut();
                lockers.insert(code.to_owned(), locker.clone());
                locker
            }
        };
        let record = js::call(&js::fetch(&locker.path()).await?, "arrayBuffer").await?;
        let address = locker.open(&Uint8Array::new(&record).to_vec());
        let address = address.ok_or_else(|| Error::other("the link is damaged"))?;
        TailcatConn::dial(&address, FRIENDS_PORT).await
    }

    fn with<T>(&self, action: impl FnOnce(&mut Book) -> T) -> T {
        let before = self.0.book.borrow().clone();
        let result = action(&mut self.0.book.borrow_mut());
        let book = self.0.book.borrow();
        if *book != before {
            post(&FromWorker::Book(book.clone()), None);
        }
        result
    }
}
