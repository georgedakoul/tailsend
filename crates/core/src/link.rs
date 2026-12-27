const BASE: &str = "https://tailsend.koulouris.dev/#";

/// The address sits in the fragment because browsers never send that part to the web server.
pub fn share_link(address: &str) -> String {
    format!("{BASE}{address}")
}

/// Accepts a whole link, a bare fragment or a bare address.
pub fn address_from_link(link: &str) -> Option<&str> {
    let address = link.rsplit('#').next()?.trim();
    let valid = address.len() > 40
        && address.len() < 4096
        && address.starts_with("tc")
        && address
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then_some(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_round_trips_and_junk_is_refused() {
        let address = format!("tc{}", "aB3-_".repeat(12));
        assert_eq!(address_from_link(&share_link(&address)), Some(&*address));
        assert_eq!(address_from_link(&format!("#{address}")), Some(&*address));
        assert_eq!(address_from_link(&address), Some(&*address));
        for junk in ["", "#", "tc", "https://tailsend.koulouris.dev/"] {
            assert_eq!(address_from_link(junk), None);
        }
        assert_eq!(address_from_link(&format!("#{address}\"><script>")), None);
    }
}
