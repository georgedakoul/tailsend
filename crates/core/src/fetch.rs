use crate::{Client, Conn};
use std::io::{Error, ErrorKind, Result};

const ATTEMPTS: u32 = 5;
const REPORT_EVERY_MS: u64 = 150;

/// A way to a share, and a clock to be patient by.
pub trait Road {
    type Conn: Conn;
    async fn dial(&self) -> Result<Self::Conn>;
    async fn pause(&self, ms: u32);
    fn now_ms(&self) -> u64;
}

/// Where an arriving file is written.
pub trait Sink {
    async fn write(&mut self, data: &[u8]) -> Result<()>;
}

pub enum Unfinished {
    Cancelled,
    Failed(Error),
}

/// Receives a whole file, and continues after a broken connection from where it stood.
///
/// `have` is the part of the file that is here already. `slot` keeps the connection for the next file. `report` hears how many bytes have arrived, and
/// returns whether to go on.
pub async fn fetch<R: Road, S: Sink>(
    road: &R,
    slot: &mut Option<Client<R::Conn>>,
    (id, size): (usize, u64),
    have: &[u8],
    sink: &mut S,
    mut report: impl FnMut(u64) -> bool,
) -> std::result::Result<(), Unfinished> {
    // More than the whole cannot be right, and then none of it is trusted.
    let have = if have.len() as u64 > size { &[] } else { have };
    let mut bytes = have.len() as u64;
    if !have.is_empty() {
        sink.write(have).await.map_err(Unfinished::Failed)?;
        if !report(bytes) {
            return Err(Unfinished::Cancelled);
        }
    }
    let mut attempts = 0;
    let mut reported = 0;
    while bytes < size {
        let before = bytes;
        let mut advance = async || {
            if slot.is_none() {
                *slot = Some(Client::new(road.dial().await.map_err(retry)?));
            }
            let client = slot.as_mut().expect("connected above");
            let left = match client.file(id, bytes).await {
                Err(error) if error.kind() == ErrorKind::NotFound => return Err(failed(error)),
                left => left.map_err(retry)?,
            };
            if left != size - bytes {
                return Err(failed(Error::other("the sender changed this file")));
            }
            while let Some(data) = client.next().await.map_err(retry)? {
                sink.write(&data).await.map_err(failed)?;
                bytes += data.len() as u64;
                let now = road.now_ms();
                if now - reported > REPORT_EVERY_MS || bytes == size {
                    reported = now;
                    if !report(bytes) {
                        return Err(Some(Unfinished::Cancelled));
                    }
                }
            }
            Ok(())
        };
        let Err(stop) = advance().await else {
            continue;
        };
        // Bytes already written stay valid, but this connection has the rest of a file in it.
        *slot = None;
        if let Some(stop) = stop {
            return Err(stop);
        }
        attempts = if bytes > before { 1 } else { attempts + 1 };
        if attempts > ATTEMPTS {
            let error = Error::new(ErrorKind::TimedOut, "the sender went offline");
            return Err(Unfinished::Failed(error));
        }
        if !report(bytes) {
            return Err(Unfinished::Cancelled);
        }
        road.pause(1000 * attempts).await;
    }
    Ok(())
}

/// The connection broke, which another attempt may mend.
fn retry(_: Error) -> Option<Unfinished> {
    None
}

fn failed(error: Error) -> Option<Unfinished> {
    Some(Unfinished::Failed(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entry, Folder, Source, serve};
    use std::cell::Cell;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    struct Stream(DuplexStream, usize);
    impl Conn for Stream {
        async fn read(&mut self) -> Result<Option<Vec<u8>>> {
            // Breaks once its allowance is used up.
            if self.1 == 0 {
                return Err(ErrorKind::ConnectionReset.into());
            }
            let mut data = vec![0; self.1.min(1000)];
            let n = self.0.read(&mut data).await?;
            self.1 -= n;
            data.truncate(n);
            Ok((n > 0).then_some(data))
        }
        async fn write(&mut self, data: &[u8]) -> Result<()> {
            self.0.write_all(data).await
        }
    }

    struct Digits;
    impl Source for Digits {
        fn folder(&self) -> Folder {
            let entry = |size| Entry {
                name: "x".into(),
                size,
                mime: String::new(),
            };
            Folder {
                files: vec![entry(50_000)],
                ..Default::default()
            }
        }
        fn size(&self, id: usize) -> Option<u64> {
            (id == 0).then_some(50_000)
        }
        async fn read_at(&self, _: usize, offset: u64, len: usize) -> Result<Vec<u8>> {
            Ok((offset..offset + len as u64).map(|n| n as u8).collect())
        }
        async fn thumb(&self, _: usize) -> Option<Vec<u8>> {
            None
        }
        fn sent(&self, _: u64) {}
    }

    struct Bumpy {
        dials: Cell<u32>,
        allowance: usize,
    }
    impl Road for Bumpy {
        type Conn = Stream;
        async fn dial(&self) -> Result<Stream> {
            self.dials.set(self.dials.get() + 1);
            if self.dials.get() == 2 {
                return Err(ErrorKind::TimedOut.into());
            }
            let (host, guest) = tokio::io::duplex(4096);
            tokio::spawn(async move { serve(Stream(host, usize::MAX), &Digits).await });
            Ok(Stream(guest, self.allowance))
        }
        async fn pause(&self, _: u32) {}
        fn now_ms(&self) -> u64 {
            1000
        }
    }

    impl Sink for Vec<u8> {
        async fn write(&mut self, data: &[u8]) -> Result<()> {
            self.extend(data);
            Ok(())
        }
    }

    async fn run(have: usize, allowance: usize, stop_at: u64) -> (Vec<u8>, bool, u32) {
        let road = Bumpy {
            dials: Cell::new(0),
            allowance,
        };
        let mut sink = Vec::new();
        let have: Vec<u8> = (0..have).map(|n| n as u8).collect();
        let result = fetch(&road, &mut None, (0, 50_000), &have, &mut sink, |n| {
            n < stop_at
        })
        .await;
        (sink, result.is_ok(), road.dials.get())
    }

    #[tokio::test]
    async fn a_file_survives_broken_connections_byte_for_byte() {
        let (data, complete, dials) = run(0, 20_000, u64::MAX).await;
        assert!(complete && dials > 3);
        assert!(data.iter().enumerate().all(|(n, byte)| *byte == n as u8));
        assert_eq!(data.len(), 50_000);
    }

    #[tokio::test]
    async fn what_is_here_already_is_not_fetched_again() {
        let whole: Vec<u8> = (0..50_000).map(|n| n as u8).collect();
        // The connection breaks after 21000 bytes, so only the missing 20000 fit through.
        let (data, complete, dials) = run(30_000, 21_000, u64::MAX).await;
        assert!(complete && data == whole);
        assert_eq!(dials, 1);
        let (data, complete, dials) = run(50_000, 0, u64::MAX).await;
        assert!(complete && data == whole);
        assert_eq!(dials, 0);
        assert!(run(50_001, usize::MAX, u64::MAX).await.0 == whole);
    }

    #[tokio::test]
    async fn it_gives_up_when_nothing_arrives_and_stops_when_told() {
        assert!(!run(0, 0, u64::MAX).await.1);
        assert!(!run(0, usize::MAX, 10).await.1);
    }
}
