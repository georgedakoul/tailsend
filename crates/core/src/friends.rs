//! Friends: who they are, what each may see, and how two devices tell each other.
//!
//! A person has a permanent Tailcat address behind a permanent code. Devices only talk while both
//! run, so nothing is a one-time message: each visit ([`sync`]) carries the whole state between two
//! friends, and whatever was missed arrives with the next one.

use crate::names::{display_name, picture_url};
use crate::wire::{Wire, invalid};
use crate::{Code, Conn, Link, Person, owner_token};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Result;

const MAX_MESSAGE: usize = 4 << 20;
const MAX_FRIENDS: usize = 60;
/// Unanswered requests from strangers. More than this is somebody's idea of a joke.
const MAX_ASKING: usize = 20;
const MAX_OFFERS: usize = 50;
/// Seconds to wait after each failed visit. The shared relays lose an attempt now and then, and the
/// site may remember for a minute that a new friend had no address yet. A friend who is away hears
/// of the news when they come back and visit.
pub const RETRIES: [u32; 7] = [3, 5, 10, 20, 40, 80, 160];

/// How a person introduces themselves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub code: String,
    #[serde(flatten)]
    pub person: Person,
    /// Wakes their phone when TailSend is closed on it. Only friends get it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<String>,
}

/// A share as a friend hears of it. Until they accept, only its size and end are sent: nothing that
/// someone could look at, open or be tricked by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub cover: Option<String>,
    pub count: usize,
    pub size: u64,
    #[serde(default)]
    pub ends: Option<u64>,
    /// When it was opened, or opened again. Versions before 0.8 do not send it.
    #[serde(default)]
    pub opened: Option<u64>,
    pub link: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Bond {
    /// I asked and wait for an answer.
    Asked,
    /// They asked and I have not answered.
    Asking,
    Friends,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub code: String,
    pub person: Person,
    pub bond: Bond,
    /// Shown on every visit to them. They know no other proof that it is me.
    token: String,
    /// The tokens that prove a visit is theirs.
    known: Vec<String>,
    /// Whether my request reached them.
    delivered: bool,
    pub offers: Vec<Received>,
    #[serde(default)]
    pub wake: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Received {
    pub offer: Offer,
    /// Accepted, declined, or not answered yet.
    pub answer: Option<bool>,
}

/// One of my shares, and the friends it is for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mine {
    /// Missing until the share has a link.
    pub offer: Option<Offer>,
    /// By the code of the friend.
    pub answers: BTreeMap<String, Option<bool>>,
}

impl Offer {
    fn teaser(&self) -> Self {
        Self {
            name: String::new(),
            cover: None,
            link: String::new(),
            ..self.clone()
        }
    }
}

/// Everything one person knows about their friends.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    /// The permanent code. Empty until the person first uses friends.
    pub code: String,
    /// Proves to the site that the record behind the code is mine.
    pub owner: String,
    /// The Tailcat identity, in the form the platform keeps it.
    pub identity: String,
    pub me: Person,
    pub friends: Vec<Friend>,
    pub mine: BTreeMap<u64, Mine>,
    /// What wakes my phone, if it is one that can be woken.
    #[serde(default)]
    pub wake: Option<String>,
    /// People I removed. Their requests stay unheard.
    removed: Vec<String>,
}

/// Something the person did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Change {
    Me(Person),
    Ask(Card),
    Accept(String),
    /// Declines a request or ends a friendship.
    Remove(String),
    Answer {
        code: String,
        id: u64,
        accept: bool,
    },
    /// Adds a friend to a share, or takes them off it.
    Invite {
        id: u64,
        code: String,
        invited: bool,
    },
    Offer(Offer),
    /// The time of a share is up. The same friends hear of it if it opens again.
    Pause(u64),
    Close(u64),
    Wake(Option<String>),
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Greeting {
    /// Who are you?
    Card,
    /// Will you be my friend?
    Befriend { token: String, card: Card },
    /// Here is my side. What is yours?
    Sync {
        token: String,
        card: Card,
        friends: bool,
        /// By the id of the share. Not a map, whose number keys would not survive this enum's JSON.
        answers: Vec<(u64, bool)>,
        /// There is something new here, so please visit me too.
        news: bool,
        /// What I offer, so that one visit is enough. Versions before 0.6 do not send it.
        #[serde(default)]
        offers: Option<Vec<Offer>>,
    },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Welcome {
    Card(Card),
    Heard,
    Synced {
        card: Card,
        friends: bool,
        offers: Vec<Offer>,
    },
    /// I do not know you, or no longer.
    Stranger,
}

impl Card {
    /// Text and pictures from somewhere else, made fit to keep and show.
    fn checked(mut self) -> Self {
        self.person = checked(self.person);
        let plain = |c: char| c.is_ascii_alphanumeric() || ":_-".contains(c);
        self.wake = self
            .wake
            .filter(|wake| wake.len() < 500 && wake.chars().all(plain));
        self
    }

    fn is_real(&self) -> bool {
        Code::parse(&self.code).is_some()
    }
}

fn checked(person: Person) -> Person {
    let name = display_name(&person.name);
    Person {
        name: if name.is_empty() {
            "Someone".into()
        } else {
            name
        },
        photo: person
            .photo
            .filter(|photo| photo.len() < 200_000 && picture_url(photo).is_some()),
    }
}

impl Book {
    /// Gives the person a code, if they have none yet.
    pub fn open(&mut self) {
        if self.code.is_empty() {
            self.code = Code::random().as_str().to_owned();
            self.owner = owner_token();
        }
    }

    pub fn card(&self) -> Card {
        Card {
            code: self.code.clone(),
            person: self.me.clone(),
            wake: self.wake.clone(),
        }
    }

    /// My card for anyone who has my code. They get my photo once I ask or accept them.
    fn card_for_strangers(&self) -> Card {
        let mut card = self.card();
        card.person.photo = None;
        card.wake = None;
        card
    }

    pub fn friend(&self, code: &str) -> Option<&Friend> {
        self.friends.iter().find(|friend| friend.code == code)
    }

    pub fn has_friends(&self) -> bool {
        self.friends.iter().any(|f| f.bond == Bond::Friends)
    }

    /// Whether a link is that of a folder I accepted from a friend.
    pub fn has_folder(&self, link: &str) -> bool {
        let mut offers = self.friends.iter().flat_map(|friend| &friend.offers);
        offers.any(|got| got.answer == Some(true) && got.offer.link == link)
    }

    /// Whether this is me, someone I dealt with before, or someone I removed.
    pub fn knows(&self, code: &str) -> bool {
        code == self.code || self.friend(code).is_some() || self.removed.iter().any(|c| c == code)
    }

    fn friend_mut(&mut self, code: &str) -> Option<&mut Friend> {
        self.friends.iter_mut().find(|friend| friend.code == code)
    }

    /// The friends worth visiting.
    pub fn to_visit(&self) -> Vec<String> {
        let waiting = |friend: &&Friend| friend.bond != Bond::Asking;
        let codes = self.friends.iter().filter(waiting);
        codes.map(|friend| friend.code.clone()).collect()
    }

    /// A copy for storage. Covers are the bulk of it and arrive again with the next visit.
    pub fn for_storage(&self) -> Self {
        let mut book = self.clone();
        for received in book.friends.iter_mut().flat_map(|f| f.offers.iter_mut()) {
            received.offer.cover = None;
        }
        book
    }

    /// Applies what the person did, and returns the friends who should hear of it at once.
    pub fn apply(&mut self, change: Change) -> Vec<String> {
        match change {
            Change::Me(person) => {
                let new_photo = self.me.photo != person.photo;
                self.me = person;
                // A name arrives letter by letter, so that waits for the next visit.
                if !new_photo {
                    return Vec::new();
                }
                let friends = self.friends.iter().filter(|f| f.bond == Bond::Friends);
                friends.map(|friend| friend.code.clone()).collect()
            }
            Change::Ask(card) => {
                let known = self.friend(&card.code).map(|friend| friend.bond);
                if card.code == self.code || !card.is_real() || known == Some(Bond::Friends) {
                    return Vec::new();
                }
                self.removed.retain(|code| *code != card.code);
                if known == Some(Bond::Asking) {
                    return self.apply(Change::Accept(card.code));
                }
                if known.is_none() && self.friends.len() < MAX_FRIENDS {
                    let token = owner_token();
                    self.friends.push(Friend {
                        code: card.code.clone(),
                        person: checked(card.person),
                        bond: Bond::Asked,
                        known: vec![token.clone()],
                        token,
                        delivered: false,
                        offers: Vec::new(),
                        wake: None,
                    });
                }
                vec![card.code]
            }
            Change::Accept(code) => match self.friend_mut(&code) {
                Some(friend) => {
                    friend.bond = Bond::Friends;
                    vec![code]
                }
                None => Vec::new(),
            },
            Change::Remove(code) => {
                self.friends.retain(|friend| friend.code != code);
                for mine in self.mine.values_mut() {
                    mine.answers.remove(&code);
                }
                if !self.removed.contains(&code) {
                    self.removed.push(code);
                }
                Vec::new()
            }
            Change::Answer { code, id, accept } => {
                let friend = self.friend_mut(&code);
                let offers = friend.into_iter().flat_map(|f| f.offers.iter_mut());
                offers
                    .filter(|received| received.offer.id == id)
                    .for_each(|received| received.answer = Some(accept));
                vec![code]
            }
            Change::Invite { id, code, invited } => {
                if self.friend(&code).is_none_or(|f| f.bond != Bond::Friends) {
                    return Vec::new();
                }
                let mine = self.mine.entry(id).or_default();
                if invited {
                    mine.answers.entry(code.clone()).or_insert(None);
                } else {
                    mine.answers.remove(&code);
                }
                // Before there is a link, there is nothing to tell.
                match mine.offer {
                    Some(_) => vec![code],
                    None => Vec::new(),
                }
            }
            Change::Offer(offer) => {
                let mine = self.mine.entry(offer.id).or_default();
                let news = mine.offer.as_ref() != Some(&offer);
                mine.offer = Some(offer);
                if news {
                    mine.answers.keys().cloned().collect()
                } else {
                    Vec::new()
                }
            }
            Change::Pause(id) => {
                let mine = self.mine.get_mut(&id);
                let Some(mine) = mine.filter(|mine| mine.offer.is_some()) else {
                    return Vec::new();
                };
                mine.offer = None;
                // They are asked again, because by then they may have saved it.
                mine.answers.values_mut().for_each(|answer| *answer = None);
                mine.answers.keys().cloned().collect()
            }
            Change::Wake(wake) => {
                if self.wake == wake {
                    return Vec::new();
                }
                self.wake = wake;
                self.to_visit()
            }
            Change::Close(id) => match self.mine.remove(&id) {
                Some(mine) => mine.answers.into_keys().collect(),
                None => Vec::new(),
            },
        }
    }

    /// Answers a visitor. Also returns the friend to visit in turn, if they have news.
    pub fn greeted(&mut self, greeting: Greeting) -> (Welcome, Option<String>) {
        match greeting {
            Greeting::Card => (Welcome::Card(self.card_for_strangers()), None),
            Greeting::Befriend { token, card } => {
                self.asked_by(token, card.checked());
                // The same answer whatever I think of them, now or later.
                (Welcome::Heard, None)
            }
            Greeting::Sync {
                token,
                card,
                friends,
                answers,
                news,
                offers,
            } => {
                let (stranger, mine) = (self.card_for_strangers(), self.card());
                let friend = self.friends.iter_mut().find(|f| f.known.contains(&token));
                let Some(friend) = friend else {
                    return (Welcome::Stranger, None);
                };
                friend.introduced(card);
                if friends && friend.bond == Bond::Asked {
                    friend.bond = Bond::Friends;
                }
                let (code, is_friend) = (friend.code.clone(), friend.bond == Bond::Friends);
                let told = offers.is_some();
                if let (true, Some(offers)) = (is_friend, offers) {
                    friend.offered(offers);
                }
                for (id, accept) in answers.iter().filter(|_| is_friend) {
                    let share = self.mine.get_mut(id);
                    if let Some(answer) = share.and_then(|share| share.answers.get_mut(&code)) {
                        *answer = Some(*accept);
                    }
                }
                let offers = if is_friend {
                    self.offers_for(&code)
                } else {
                    Vec::new()
                };
                let welcome = Welcome::Synced {
                    card: if is_friend { mine } else { stranger },
                    friends: is_friend,
                    offers,
                };
                (welcome, (news && is_friend && !told).then_some(code))
            }
        }
    }

    /// My shares for a friend, with no more than they have accepted.
    fn offers_for(&self, code: &str) -> Vec<Offer> {
        let offers = self.mine.values().filter_map(|share| {
            let (answer, offer) = (share.answers.get(code)?, share.offer.as_ref()?);
            Some(match answer {
                Some(true) => offer.clone(),
                _ => offer.teaser(),
            })
        });
        offers.collect()
    }

    fn asked_by(&mut self, token: String, card: Card) {
        let refused = !card.is_real()
            || token.len() != 32
            || card.code == self.code
            || self.removed.contains(&card.code);
        if refused {
            return;
        }
        let asking = |friend: &&Friend| friend.bond == Bond::Asking;
        let crowded = self.friends.iter().filter(asking).count() >= MAX_ASKING
            || self.friends.len() >= MAX_FRIENDS + MAX_ASKING;
        match self.friend_mut(&card.code) {
            // Anyone may claim a friend's code, so this cannot replace the proof I already have.
            Some(friend) if friend.bond == Bond::Friends => (),
            Some(friend) => {
                friend.bond = Bond::Asking;
                friend.person = card.person;
                if !friend.known.contains(&token) {
                    friend.known.truncate(1);
                    friend.known.push(token.clone());
                }
                friend.token = token;
            }
            None if crowded => (),
            None => self.friends.push(Friend {
                code: card.code,
                person: card.person,
                bond: Bond::Asking,
                known: vec![token.clone()],
                token,
                delivered: true,
                offers: Vec::new(),
                wake: None,
            }),
        }
    }

    /// What to say on a visit to a friend.
    fn greeting(&self, code: &str, news: bool) -> Option<Greeting> {
        let friend = self.friend(code)?;
        let token = friend.token.clone();
        // My photo goes along with a request, so that they can tell who is asking.
        let mut card = self.card();
        card.wake = card.wake.filter(|_| friend.bond == Bond::Friends);
        Some(match friend.bond {
            Bond::Asking => return None,
            Bond::Asked if !friend.delivered => Greeting::Befriend { token, card },
            bond => Greeting::Sync {
                token,
                card,
                friends: bond == Bond::Friends,
                answers: friend
                    .offers
                    .iter()
                    .filter_map(|received| Some((received.offer.id, received.answer?)))
                    .collect(),
                news,
                offers: (bond == Bond::Friends).then(|| self.offers_for(code)),
            },
        })
    }

    /// Whether a visit has to go on after this greeting: a request is followed by a real visit, and
    /// someone who became a friend meanwhile may now have my photo and folders.
    fn has_more(&self, code: &str, said: &Greeting) -> bool {
        match said {
            Greeting::Befriend { .. } => true,
            Greeting::Sync { friends, .. } => {
                !friends && self.friend(code).is_some_and(|f| f.bond == Bond::Friends)
            }
            Greeting::Card => false,
        }
    }

    /// Takes in what a friend answered on a visit.
    fn welcomed(&mut self, code: &str, welcome: Welcome) {
        let Some(friend) = self.friend_mut(code) else {
            return;
        };
        match welcome {
            Welcome::Heard => friend.delivered = true,
            // They declined, or removed me.
            Welcome::Stranger => {
                self.friends.retain(|friend| friend.code != code);
                for mine in self.mine.values_mut() {
                    mine.answers.remove(code);
                }
            }
            Welcome::Synced {
                card,
                friends,
                offers,
            } => {
                friend.introduced(card);
                if friends && friend.bond == Bond::Asked {
                    friend.bond = Bond::Friends;
                }
                friend.offered(offers);
            }
            Welcome::Card(_) => (),
        }
    }
}

impl Friend {
    fn introduced(&mut self, card: Card) {
        let card = card.checked();
        self.person = card.person;
        self.wake = card.wake;
    }

    /// Takes in what they share with me now.
    fn offered(&mut self, offers: Vec<Offer>) {
        let before = std::mem::take(&mut self.offers);
        for mut offer in offers.into_iter().take(MAX_OFFERS) {
            let answered = before.iter().find(|old| old.offer.id == offer.id);
            let answer = answered.and_then(|old| old.answer);
            let readable = matches!(
                Link::parse(&offer.link),
                Some(Link::Code(_) | Link::Address(_))
            );
            // A sender that does not wait for the answer is not listened to.
            if answer != Some(true) || !readable {
                offer = offer.teaser();
            }
            offer.name = display_name(&offer.name);
            offer.cover = offer.cover.filter(|cover| picture_url(cover).is_some());
            self.offers.push(Received { offer, answer });
        }
    }
}

/// What the platform provides: the book, and a way to a person.
pub trait Circle {
    type Conn: Conn;
    async fn reach(&self, code: &str) -> Result<Self::Conn>;
    /// Runs on the book, then stores and shows it.
    fn with<T>(&self, action: impl FnOnce(&mut Book) -> T) -> T;
}

/// Answers one visitor, and returns the friends to visit in turn.
pub async fn welcome<C: Circle>(circle: &C, conn: impl Conn) -> Result<Vec<String>> {
    let mut wire = Wire::new(conn);
    let mut news = Vec::new();
    while let Some(greeting) = wire.receive::<Greeting>(MAX_MESSAGE).await? {
        let (welcome, friend) = circle.with(|book| book.greeted(greeting));
        news.extend(friend);
        wire.send(&welcome).await?;
    }
    Ok(news)
}

/// Visits a friend, so that both know the same afterwards.
pub async fn sync<C: Circle>(circle: &C, code: &str, news: bool) -> Result<()> {
    if circle.with(|book| book.greeting(code, news)).is_none() {
        return Ok(());
    }
    let mut wire = Wire::new(circle.reach(code).await?);
    // Asked again, because connecting takes seconds in which something may have changed.
    while let Some(greeting) = circle.with(|book| book.greeting(code, news)) {
        let welcome = ask(&mut wire, &greeting).await?;
        let more = circle.with(|book| {
            book.welcomed(code, welcome);
            book.has_more(code, &greeting)
        });
        if !more {
            break;
        }
    }
    Ok(())
}

/// Asks who is behind a code.
pub async fn look<C: Circle>(circle: &C, code: &str) -> Result<Card> {
    let mut wire = Wire::new(circle.reach(code).await?);
    match ask(&mut wire, &Greeting::Card).await? {
        // A code used for a short while leads to a card with the permanent one.
        Welcome::Card(card) if card.is_real() => Ok(card.checked()),
        _ => Err(invalid("unexpected answer")),
    }
}

async fn ask<C: Conn>(wire: &mut Wire<C>, greeting: &Greeting) -> Result<Welcome> {
    wire.send(greeting).await?;
    let answer = wire.receive(MAX_MESSAGE).await?;
    answer.ok_or_else(|| invalid("no answer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str) -> Book {
        let mut book = Book {
            me: Person {
                name: name.into(),
                photo: Some("AAAA".into()),
            },
            ..Default::default()
        };
        book.open();
        book
    }

    /// What arrives of a message on the other side.
    fn sent<T: Serialize + serde::de::DeserializeOwned>(message: &T) -> T {
        serde_json::from_slice(&serde_json::to_vec(message).unwrap()).unwrap()
    }

    /// One visit from `from` to `to`, as [`sync`] and [`welcome`] do it.
    fn visit(from: &mut Book, to: &mut Book, news: bool) -> Option<String> {
        let code = to.code.clone();
        let mut back = None;
        while let Some(greeting) = from.greeting(&code, news) {
            let (welcome, friend) = to.greeted(sent(&greeting));
            back = friend;
            from.welcomed(&code, sent(&welcome));
            if !from.has_more(&code, &greeting) {
                break;
            }
        }
        back
    }

    fn friends() -> (Book, Book) {
        let (mut ann, mut bob) = (person("Ann"), person("Bob"));
        bob.apply(Change::Ask(ann.card()));
        visit(&mut bob, &mut ann, true);
        ann.apply(Change::Accept(bob.code.clone()));
        visit(&mut ann, &mut bob, true);
        (ann, bob)
    }

    fn offer(id: u64) -> Offer {
        Offer {
            id,
            name: "Naxos".into(),
            cover: Some("AAAA".into()),
            count: 3,
            size: 9,
            ends: None,
            opened: None,
            link: Link::Code(Code::random()).url(),
        }
    }

    #[test]
    fn a_request_needs_an_answer_before_anything_is_shared() {
        let (mut ann, mut bob) = (person("Ann"), person("Bob"));
        let card = ann.card_for_strangers();
        assert_eq!(bob.apply(Change::Ask(card)), [ann.code.clone()]);
        visit(&mut bob, &mut ann, true);
        assert_eq!(ann.friends[0].bond, Bond::Asking);
        assert_eq!(ann.friends[0].person.name, "Bob");
        assert!(ann.friends[0].person.photo.is_some(), "Ann sees who asks");
        // Ann cannot invite someone she has not accepted, and Bob still waits.
        let invite = Change::Invite {
            id: 1,
            code: bob.code.clone(),
            invited: true,
        };
        ann.apply(Change::Offer(offer(1)));
        assert!(ann.apply(invite).is_empty());
        visit(&mut bob, &mut ann, false);
        assert_eq!(bob.friends[0].bond, Bond::Asked);
        assert!(bob.friends[0].offers.is_empty());
        assert!(ann.friends[0].person.photo.is_some(), "and still does");
        // Bob asked with what anyone with Ann's code gets to see.
        assert_eq!(bob.friends[0].person.photo, None);

        assert_eq!(ann.apply(Change::Accept(bob.code.clone())), [&*bob.code]);
        // Bob hears of it on his own next visit, even if Ann's never arrived.
        visit(&mut bob, &mut ann, false);
        assert_eq!(bob.friends[0].bond, Bond::Friends);
        // The same visit brings both photos, because there may not be another one for long.
        assert!(ann.friends[0].person.photo.is_some());
        assert!(bob.friends[0].person.photo.is_some());
    }

    #[test]
    fn a_folder_is_offered_answered_and_withdrawn() {
        let (mut ann, mut bob) = friends();
        let (a, b) = (ann.code.clone(), bob.code.clone());
        let invite = |id, invited| Change::Invite {
            id,
            code: b.clone(),
            invited,
        };
        // Chosen before the link exists, told once it does.
        assert!(ann.apply(invite(7, true)).is_empty());
        assert_eq!(ann.apply(Change::Offer(offer(7))), [&*b]);
        ann.apply(Change::Offer(offer(8)));
        // One visit is enough. Bob does not have to reach Ann to hear of it.
        assert_eq!(visit(&mut ann, &mut bob, true), None);
        let received = &bob.friend(&a).unwrap().offers;
        assert_eq!(received.len(), 1, "share 8 is not for Bob");
        assert_eq!((received[0].offer.id, received[0].answer), (7, None));
        let teaser = &received[0].offer;
        assert_eq!((teaser.count, teaser.size), (3, 9));
        assert!(teaser.name.is_empty() && teaser.cover.is_none() && teaser.link.is_empty());

        bob.apply(Change::Answer {
            code: a.clone(),
            id: 7,
            accept: true,
        });
        visit(&mut bob, &mut ann, true);
        assert_eq!(ann.mine[&7].answers[&b], Some(true));
        let accepted = &bob.friend(&a).unwrap().offers[0];
        assert_eq!(
            (accepted.answer, &*accepted.offer.name),
            (Some(true), "Naxos")
        );
        assert!(accepted.offer.cover.is_some() && Link::parse(&accepted.offer.link).is_some());
        assert_eq!(bob.for_storage().friends[0].offers[0].offer.cover, None);

        assert_eq!(ann.apply(Change::Close(7)), [&*b]);
        visit(&mut ann, &mut bob, true);
        assert!(bob.friend(&a).unwrap().offers.is_empty());
    }

    #[test]
    fn a_share_that_opens_again_asks_the_same_friends_again() {
        let (mut ann, mut bob) = friends();
        let (a, b) = (ann.code.clone(), bob.code.clone());
        ann.apply(Change::Invite {
            id: 7,
            code: b.clone(),
            invited: true,
        });
        ann.apply(Change::Offer(offer(7)));
        visit(&mut ann, &mut bob, true);
        bob.apply(Change::Answer {
            code: a.clone(),
            id: 7,
            accept: true,
        });
        visit(&mut bob, &mut ann, true);
        assert_eq!(ann.mine[&7].answers[&b], Some(true));

        assert_eq!(ann.apply(Change::Pause(7)), [&*b]);
        assert!(ann.apply(Change::Pause(7)).is_empty());
        visit(&mut ann, &mut bob, true);
        assert!(bob.friend(&a).unwrap().offers.is_empty());
        assert_eq!(ann.apply(Change::Offer(offer(7))), [&*b]);
        visit(&mut ann, &mut bob, true);
        let again = &bob.friend(&a).unwrap().offers[0];
        assert_eq!((again.answer, again.offer.link.as_str()), (None, ""));
        assert_eq!(ann.mine[&7].answers[&b], None);
    }

    #[test]
    fn only_friends_learn_what_wakes_a_phone() {
        let (mut ann, mut bob) = (person("Ann"), person("Bob"));
        ann.apply(Change::Wake(Some("dQw4:APA91b-x_Y".into())));
        bob.apply(Change::Ask(ann.card_for_strangers()));
        visit(&mut bob, &mut ann, true);
        assert_eq!(bob.friends[0].wake, None);
        assert!(bob.knows(&ann.code) && !bob.knows(Code::random().as_str()));
        ann.apply(Change::Accept(bob.code.clone()));
        visit(&mut ann, &mut bob, true);
        assert_eq!(bob.friends[0].wake.as_deref(), Some("dQw4:APA91b-x_Y"));
        // A new one is told, and one that is no such thing is not kept.
        assert_eq!(ann.apply(Change::Wake(Some("a b\n".into()))), [&*bob.code]);
        visit(&mut ann, &mut bob, true);
        assert_eq!(bob.friends[0].wake, None);
    }

    #[test]
    fn a_new_photo_is_told_at_once_and_a_new_name_is_not() {
        let (mut ann, bob) = friends();
        let mut me = ann.me.clone();
        me.name = "Anna".into();
        assert!(ann.apply(Change::Me(me.clone())).is_empty());
        me.photo = Some("BBBB".into());
        assert_eq!(ann.apply(Change::Me(me)), [bob.code]);
    }

    #[test]
    fn an_older_version_is_still_asked_to_visit() {
        let (mut ann, bob) = friends();
        let mut old = serde_json::to_value(bob.greeting(&ann.code, true).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("offers");
        let (_, back) = ann.greeted(serde_json::from_value(old).unwrap());
        assert_eq!(back, Some(bob.code));
    }

    #[test]
    fn a_friend_who_skips_the_question_is_not_listened_to() {
        let (ann, mut bob) = friends();
        let welcome = Welcome::Synced {
            card: ann.card(),
            friends: true,
            offers: vec![offer(3)],
        };
        bob.welcomed(&ann.code, welcome);
        let received = &bob.friends[0].offers[0];
        assert_eq!(received.answer, None);
        assert!(received.offer.link.is_empty() && received.offer.cover.is_none());
    }

    #[test]
    fn declining_and_removing_are_final() {
        let (mut ann, mut bob) = (person("Ann"), person("Bob"));
        bob.apply(Change::Ask(ann.card()));
        visit(&mut bob, &mut ann, true);
        ann.apply(Change::Remove(bob.code.clone()));
        visit(&mut bob, &mut ann, false);
        assert!(bob.friends.is_empty() && ann.friends.is_empty());
        // Asking again is not heard, until Ann asks herself.
        bob.apply(Change::Ask(ann.card()));
        visit(&mut bob, &mut ann, true);
        assert!(ann.friends.is_empty());
        bob.apply(Change::Ask(ann.card()));
        ann.apply(Change::Ask(bob.card()));
        visit(&mut ann, &mut bob, true);
        assert_eq!(bob.friends[0].bond, Bond::Asking);

        let (mut ann, mut bob) = friends();
        ann.apply(Change::Offer(offer(1)));
        ann.apply(Change::Invite {
            id: 1,
            code: bob.code.clone(),
            invited: true,
        });
        ann.apply(Change::Remove(bob.code.clone()));
        visit(&mut bob, &mut ann, false);
        assert!(bob.friends.is_empty());
        assert!(ann.mine[&1].answers.is_empty());
    }

    #[test]
    fn two_people_who_ask_each_other_become_friends() {
        let (mut ann, mut bob) = (person("Ann"), person("Bob"));
        bob.apply(Change::Ask(ann.card()));
        ann.apply(Change::Ask(bob.card()));
        visit(&mut bob, &mut ann, true);
        visit(&mut ann, &mut bob, true);
        ann.apply(Change::Accept(bob.code.clone()));
        bob.apply(Change::Accept(ann.code.clone()));
        visit(&mut ann, &mut bob, true);
        visit(&mut bob, &mut ann, true);
        assert_eq!(ann.friends[0].bond, Bond::Friends);
        assert_eq!(bob.friends[0].bond, Bond::Friends);
    }

    #[test]
    fn strangers_learn_nothing_and_cannot_pose_as_a_friend() {
        let (mut ann, bob) = friends();
        let mut eve = person("Eve");
        ann.apply(Change::Offer(offer(1)));
        ann.apply(Change::Invite {
            id: 1,
            code: bob.code.clone(),
            invited: true,
        });
        // Eve knows Bob's code, but not the token between Ann and Bob.
        eve.code = bob.code.clone();
        eve.apply(Change::Ask(ann.card()));
        visit(&mut eve, &mut ann, true);
        assert_eq!(ann.friends.len(), 1);
        assert_eq!(ann.friends[0].person.name, "Bob");
        assert!(eve.friends.is_empty(), "Ann called her a stranger");
        assert_eq!(ann.mine[&1].answers[&bob.code], None);
    }

    #[test]
    fn hostile_cards_are_cleaned_or_ignored() {
        let mut ann = person("Ann");
        let card = |code: &str, name: &str, photo: &str| Card {
            code: code.into(),
            person: Person {
                name: name.into(),
                photo: Some(photo.into()),
            },
            wake: None,
        };
        let ask = |card| Greeting::Befriend {
            token: owner_token(),
            card,
        };
        ann.greeted(ask(card("not a code", "x", "AAAA")));
        ann.greeted(ask(card(&ann.code.clone(), "myself", "AAAA")));
        assert!(ann.friends.is_empty());
        ann.greeted(ask(card(
            Code::random().as_str(),
            "\u{202e}\n",
            "\" onerror=",
        )));
        assert_eq!(ann.friends[0].person.name, "Someone");
        assert_eq!(ann.friends[0].person.photo, None);
        for _ in 0..100 {
            ann.greeted(ask(card(Code::random().as_str(), "x", "AAAA")));
        }
        assert_eq!(ann.friends.len(), MAX_ASKING);
    }
}
