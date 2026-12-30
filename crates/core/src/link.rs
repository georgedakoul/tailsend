use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use sha2::Sha256;

pub const SITE: &str = "https://tailsend.koulouris.dev";
/// What the apps are registered for with their system.
pub const APP_SCHEME: &str = "tailsend";
/// No 0, O, I or l, which people misread.
const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const CODE_LENGTH: usize = 10;
/// Makes each guess at a code expensive for someone who holds the stored records.
const ROUNDS: u32 = 100_000;
const NONCE: usize = 24;

/// What a link holds after its `#`. Browsers never send that part to the web server.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// The whole Tailcat address.
    Address(String),
    /// A short code that finds and decrypts the address.
    Code(Code),
    /// The code of a person rather than a share.
    Person(Code),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code(String);

impl Link {
    /// Accepts a whole link, a bare fragment or its content.
    pub fn parse(link: &str) -> Option<Self> {
        let secret = link.rsplit('#').next()?.trim();
        if let Some(person) = secret.strip_prefix('@') {
            return Code::parse(person).map(Self::Person);
        }
        if let Some(code) = Code::parse(secret) {
            return Some(Self::Code(code));
        }
        is_address(secret).then(|| Self::Address(secret.to_owned()))
    }

    pub fn url(&self) -> String {
        format!("{SITE}/{}", self.fragment())
    }

    /// The same link in the form that opens an installed app instead of a browser.
    pub fn app_url(&self) -> String {
        format!("{APP_SCHEME}://open/{}", self.fragment())
    }

    pub fn fragment(&self) -> String {
        match self {
            Self::Address(secret) | Self::Code(Code(secret)) => format!("#{secret}"),
            Self::Person(Code(secret)) => format!("#@{secret}"),
        }
    }
}

fn is_address(text: &str) -> bool {
    text.len() > 40
        && text.len() < 4096
        && text.starts_with("tc")
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Code {
    pub fn random() -> Self {
        let mut code = String::new();
        while code.len() < CODE_LENGTH {
            let byte = random::<1>()[0] as usize;
            // Bytes past the last whole multiple of 58 would favour the first letters.
            if byte < 232 {
                code.push(ALPHABET[byte % 58] as char);
            }
        }
        Self(code)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == CODE_LENGTH && text.bytes().all(|b| ALPHABET.contains(&b));
        valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Slow on purpose, so keep the result.
    pub fn locker(&self) -> Locker {
        let mut derived = [0; 48];
        let salt = b"tailsend short link v1";
        pbkdf2::pbkdf2_hmac::<Sha256>(self.0.as_bytes(), salt, ROUNDS, &mut derived);
        let (id, key) = derived.split_at(16);
        Locker {
            id: id.iter().map(|byte| format!("{byte:02x}")).collect(),
            key: key.try_into().expect("48 bytes hold a 32-byte key"),
        }
    }
}

/// Where a code's record is stored, and the key that opens it. The server learns only the id.
#[derive(Clone)]
pub struct Locker {
    pub id: String,
    key: [u8; 32],
}

impl Locker {
    pub fn url(&self) -> String {
        format!("{SITE}{}", self.path())
    }

    pub fn path(&self) -> String {
        format!("/api/link/{}", self.id)
    }

    pub fn seal(&self, address: &str) -> Vec<u8> {
        let nonce = random::<NONCE>();
        let sealed = XChaCha20Poly1305::new(&self.key.into())
            .encrypt(XNonce::from_slice(&nonce), address.as_bytes())
            .expect("an address is far below the cipher's limit");
        [&nonce[..], &sealed].concat()
    }

    pub fn open(&self, record: &[u8]) -> Option<String> {
        let (nonce, sealed) = record.split_at_checked(NONCE)?;
        let address = XChaCha20Poly1305::new(&self.key.into())
            .decrypt(XNonce::from_slice(nonce), sealed)
            .ok()?;
        String::from_utf8(address).ok().filter(|a| is_address(a))
    }
}

/// Where a phone is woken. The body is what its owner gave to friends for that.
pub const WAKE_PATH: &str = "/api/wake";

/// Proves to the server that a later change comes from whoever stored the record.
pub fn owner_token() -> String {
    random::<16>()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::getrandom(&mut bytes).expect("the system has a random source");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address() -> String {
        format!("tc{}", "aB3-_".repeat(12))
    }

    #[test]
    fn a_record_stays_where_the_script_that_blocks_links_looks() {
        let code = Code::parse("k7Fq2xP9mR").unwrap();
        assert_eq!(code.locker().id, "fdc3d984a5487bb718f90e69af74e870");
    }

    #[test]
    fn links_round_trip_and_junk_is_refused() {
        for link in [
            Link::Address(address()),
            Link::Code(Code::random()),
            Link::Person(Code::random()),
        ] {
            assert_eq!(Link::parse(&link.url()).as_ref(), Some(&link));
            assert_eq!(Link::parse(&link.app_url()).as_ref(), Some(&link));
            let secret = link.url().split_off(SITE.len() + 1);
            assert_eq!(Link::parse(&secret).as_ref(), Some(&link));
        }
        for junk in [
            "",
            "#",
            "tc",
            "https://tailsend.koulouris.dev/",
            "#0OIl567890",
            "#short",
            "#@",
            "#@short",
        ] {
            assert_eq!(Link::parse(junk), None, "{junk}");
        }
        assert_eq!(Link::parse(&format!("#{}\"><script>", address())), None);
    }

    #[test]
    fn only_the_code_opens_its_record() {
        let locker = Code::random().locker();
        let record = locker.seal(&address());
        assert_eq!(locker.open(&record), Some(address()));
        assert_ne!(record, locker.seal(&address()), "every sealing is fresh");
        assert_eq!(Code::random().locker().open(&record), None);
        let mut changed = record.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(locker.open(&changed), None);
        assert_eq!(locker.open(&record[..10]), None);
        assert_eq!(locker.open(&locker.seal("not an address")), None);
        assert_eq!(locker.id.len(), 32);
    }
}
