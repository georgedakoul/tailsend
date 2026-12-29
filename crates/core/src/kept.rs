/// More than this and the oldest pictures are fetched again if someone wants them.
const MOST: usize = 100 << 20;

/// Pictures that were fetched to be looked at, whole or in part. Saving one continues from here, so
/// no byte has to travel twice.
#[derive(Default)]
pub struct Kept(Vec<(usize, Vec<u8>)>);

impl Kept {
    /// Starts or continues a picture. Returns how much of it is here already.
    pub fn open(&mut self, id: usize) -> u64 {
        if let Some(picture) = self.get(id) {
            return picture.len() as u64;
        }
        while self.0.iter().map(|(_, data)| data.len()).sum::<usize>() > MOST {
            self.0.remove(0);
        }
        self.0.push((id, Vec::new()));
        0
    }

    /// Adds what arrived. False when a save has taken over, and the rest is no longer wanted here.
    pub fn add(&mut self, id: usize, data: &[u8]) -> bool {
        let picture = self.0.iter_mut().find(|(other, _)| *other == id);
        picture.map(|(_, kept)| kept.extend(data)).is_some()
    }

    pub fn get(&self, id: usize) -> Option<&[u8]> {
        let picture = self.0.iter().find(|(other, _)| *other == id);
        picture.map(|(_, data)| &data[..])
    }

    /// What a save can start with. A picture that is still arriving is handed over, which ends the
    /// other transfer, and a whole one also stays for another look.
    pub fn for_save(&mut self, id: usize, size: u64) -> Vec<u8> {
        let Some(n) = self.0.iter().position(|(other, _)| *other == id) else {
            return Vec::new();
        };
        if self.0[n].1.len() as u64 == size {
            return self.0[n].1.clone();
        }
        self.0.remove(n).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_kept_whole_and_handed_over_half() {
        let mut kept = Kept::default();
        assert_eq!(kept.open(3), 0);
        assert!(kept.add(3, b"abc"));
        // Looking again goes on where it stood.
        assert_eq!(kept.open(3), 3);
        assert_eq!(kept.for_save(3, 5), b"abc");
        assert!(!kept.add(3, b"de"), "the save fetches the rest");
        assert!(kept.for_save(3, 5).is_empty());

        kept.open(4);
        kept.add(4, b"whole");
        assert_eq!(kept.for_save(4, 5), b"whole");
        assert_eq!(kept.get(4), Some(&b"whole"[..]));
    }

    #[test]
    fn old_pictures_make_room() {
        let mut kept = Kept::default();
        for id in 0..3 {
            kept.open(id);
            kept.add(id, &vec![0; MOST / 2 + 1]);
        }
        assert!(kept.get(0).is_none());
        assert!(kept.get(1).is_some() && kept.get(2).is_some());
    }
}
