use crate::host::{RENEW_LINK_MS, close, listen};
use crate::js::{self, TailcatConn};
use crate::links::ShortLink;
use crate::post;
use futures_util::future::{Either, select};
use gloo_timers::future::TimeoutFuture;
use js_sys::Uint8Array;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Error, Result};
use std::pin::pin;
use std::rc::Rc;
use tailsend_core::bridge::FromWorker;
use tailsend_core::friends::{Book, Change, Circle, RETRIES, look, sync, welcome};
use tailsend_core::{Code, FRIENDS_PORT, Locker, WAKE_PATH};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::spawn_local;

/// Friends tell each other of news at once, so this only catches what got lost.
const VISIT_EVERY_MS: u32 = 600_000;
const PATIENCE_MS: u32 = 45_000;
/// How long a friend's phone may take to answer before it is woken.
const ASLEEP_AFTER_MS: u32 = 6_000;
/// Upstream keeps a place for everyone who ever visited, and has 1024.
const MOST_VISITORS: u32 = 500;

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
        let offers = matches!(
            change,
            Change::Offer(_) | Change::Invite { invited: true, .. }
        );
        let codes = self.with(|book| book.apply(change));
        self.visit(codes, true, offers);
    }

    pub fn look(&self, code: String) {
        let friends = self.clone();
        spawn_local(async move {
            let card = in_time(look(&friends, &code)).await.ok();
            post(&FromWorker::Looked { code, card }, None);
        });
    }

    fn visit(&self, codes: Vec<String>, news: bool, wake: bool) {
        for code in codes {
            let friends = self.clone();
            spawn_local(async move {
                let visiting = pin!(friends.keep_visiting(&code, news));
                if !wake {
                    return visiting.await;
                }
                let asleep = TimeoutFuture::new(ASLEEP_AFTER_MS);
                if let Either::Right(((), visiting)) = select(visiting, asleep).await {
                    friends.wake_phone(&code).await;
                    visiting.await;
                }
            });
        }
    }

    async fn keep_visiting(&self, code: &str, news: bool) {
        for pause in RETRIES {
            if in_time(sync(self, code, news)).await.is_ok() {
                return;
            }
            TimeoutFuture::new(pause * 1000).await;
        }
    }

    /// Has a friend's phone start TailSend, which then asks this page what is new.
    async fn wake_phone(&self, code: &str) {
        let wake = {
            let book = self.0.book.borrow();
            book.friend(code).and_then(|friend| friend.wake.clone())
        };
        if let Some(wake) = wake {
            // Without it the phone looks for itself after a while.
            let _ = js::post(WAKE_PATH, &wake).await;
        }
    }

    async fn run(self) {
        let mut link: Option<ShortLink> = None;
        loop {
            let visitors = Rc::new(Cell::new(0));
            let (listener, address) = self.open(visitors.clone()).await;
            let link = link.get_or_insert_with(|| {
                let book = self.0.book.borrow();
                let code = Code::parse(&book.code).unwrap_or_else(Code::random);
                ShortLink::existing(code, book.owner.clone())
            });
            let mut renewed = f64::MIN;
            while visitors.get() < MOST_VISITORS {
                let now = js_sys::Date::now();
                if now - renewed > RENEW_LINK_MS && link.publish(&address).await.is_ok() {
                    renewed = now;
                }
                let codes = self.0.book.borrow().to_visit();
                // "I am back" is news, and makes them visit too.
                self.visit(codes, true, false);
                TimeoutFuture::new(VISIT_EVERY_MS).await;
            }
            // Opens again under the same address, with all places free.
            close(&listener);
        }
    }

    /// Waits for friends at my permanent address.
    async fn open(&self, visitors: Rc<Cell<u32>>) -> (JsValue, String) {
        loop {
            let (friends, visitors) = (self.clone(), visitors.clone());
            let on_connection = move |port, conn| {
                visitors.set(visitors.get() + 1);
                if port != FRIENDS_PORT {
                    return;
                }
                let friends = friends.clone();
                spawn_local(async move {
                    if let Ok(news) = in_time(welcome(&friends, conn)).await {
                        friends.visit(news, false, false);
                    }
                });
            };
            let identity = self.0.book.borrow().identity.clone();
            match listen(&identity, on_connection).await {
                Ok((listener, address, identity)) => {
                    self.with(|book| book.identity = identity);
                    return (listener, address);
                }
                Err(_) => TimeoutFuture::new(15_000).await,
            }
        }
    }
}

async fn in_time<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    match select(pin!(work), TimeoutFuture::new(PATIENCE_MS)).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => Err(Error::other("no answer")),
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
