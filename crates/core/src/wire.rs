use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Error, ErrorKind, Result};

const MAX_REQUEST: usize = 4 << 10;
const MAX_REPLY: usize = 8 << 20;
const MAX_THUMB: u64 = 2 << 20;
const CHUNK: usize = 64 << 10;

/// A byte stream: a Tokio stream on Android, a Tailcat WebAssembly connection in a browser.
pub trait Conn {
    /// The next bytes, or `None` once the other side has finished.
    async fn read(&mut self) -> Result<Option<Vec<u8>>>;
    async fn write(&mut self, data: &[u8]) -> Result<()>;
}

/// The files a host offers to one connection.
pub trait Source {
    fn folder(&self) -> Folder;
    fn size(&self, id: usize) -> Option<u64>;
    async fn read_at(&self, id: usize, offset: u64, len: usize) -> Result<Vec<u8>>;
    /// A small JPEG, when the file has a picture to show.
    async fn thumb(&self, id: usize) -> Option<Vec<u8>>;
    /// Called as file bytes leave, for the host's counter.
    fn sent(&self, bytes: u64);
}

/// Everything a recipient sees before asking for a file. The parts that arrived after the first
/// version may be missing, because the other side may still run it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub files: Vec<Entry>,
    #[serde(default)]
    pub name: String,
    /// A small base64 JPEG.
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub sender: Option<Person>,
    /// When the share closes by itself, in milliseconds since 1970.
    #[serde(default)]
    pub ends: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    /// A small base64 JPEG.
    #[serde(default)]
    pub photo: Option<String>,
}

/// One offered file. Its position in the manifest is its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub mime: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Request {
    List,
    Thumb { id: usize },
    File { id: usize, offset: u64 },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Reply {
    Files(Folder),
    /// `len` raw bytes follow.
    Data {
        len: u64,
    },
    Missing,
}

/// Answers one recipient until they disconnect.
pub async fn serve<C: Conn, S: Source>(conn: C, source: &S) -> Result<()> {
    let mut wire = Wire::new(conn);
    while let Some(request) = wire.receive::<Request>(MAX_REQUEST).await? {
        match request {
            Request::List => {
                wire.send(&Reply::Files(source.folder())).await?;
            }
            Request::Thumb { id } => match source.thumb(id).await {
                Some(jpeg) if jpeg.len() as u64 <= MAX_THUMB => {
                    let len = jpeg.len() as u64;
                    wire.send(&Reply::Data { len }).await?;
                    wire.conn.write(&jpeg).await?;
                }
                _ => wire.send(&Reply::Missing).await?,
            },
            Request::File { id, offset } => {
                let size = source.size(id);
                let Some(len) = size.and_then(|size| size.checked_sub(offset)) else {
                    wire.send(&Reply::Missing).await?;
                    continue;
                };
                wire.send(&Reply::Data { len }).await?;
                let mut sent = 0;
                while sent < len {
                    let want = (len - sent).min(CHUNK as u64) as usize;
                    let data = source.read_at(id, offset + sent, want).await?;
                    if data.is_empty() || data.len() > want {
                        // The length is already promised, so only a dropped connection is honest.
                        return Err(Error::new(ErrorKind::UnexpectedEof, "the file changed"));
                    }
                    wire.conn.write(&data).await?;
                    sent += data.len() as u64;
                    source.sent(data.len() as u64);
                }
            }
        }
    }
    Ok(())
}

/// The recipient's side of a connection.
pub struct Client<C> {
    wire: Wire<C>,
    /// Bytes of the current file still on their way.
    left: u64,
}

impl<C: Conn> Client<C> {
    pub fn new(conn: C) -> Self {
        Self {
            wire: Wire::new(conn),
            left: 0,
        }
    }

    pub async fn list(&mut self) -> Result<Folder> {
        match self.ask(&Request::List).await? {
            Reply::Files(folder) => Ok(folder),
            _ => Err(invalid("unexpected reply")),
        }
    }

    pub async fn thumb(&mut self, id: usize) -> Result<Option<Vec<u8>>> {
        match self.ask(&Request::Thumb { id }).await? {
            Reply::Data { len } if len <= MAX_THUMB => {
                self.wire.fill(len as usize).await?;
                Ok(Some(self.wire.buffer.drain(..len as usize).collect()))
            }
            Reply::Missing => Ok(None),
            _ => Err(invalid("unexpected reply")),
        }
    }

    /// Starts a file at `offset` and returns how many bytes follow. Read them with [`Self::next`].
    pub async fn file(&mut self, id: usize, offset: u64) -> Result<u64> {
        match self.ask(&Request::File { id, offset }).await? {
            Reply::Data { len } => {
                self.left = len;
                Ok(len)
            }
            _ => Err(Error::new(ErrorKind::NotFound, "the file is not shared")),
        }
    }

    /// The next piece of the current file, or `None` at its end.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        if self.left == 0 {
            return Ok(None);
        }
        if self.wire.buffer.is_empty() {
            self.wire.fill(1).await?;
        }
        let mut data = std::mem::take(&mut self.wire.buffer);
        if data.len() as u64 > self.left {
            self.wire.buffer = data.split_off(self.left as usize);
        }
        self.left -= data.len() as u64;
        Ok(Some(data))
    }

    async fn ask(&mut self, request: &Request) -> Result<Reply> {
        if self.left > 0 {
            return Err(invalid("a file is still arriving"));
        }
        self.wire.send(request).await?;
        self.wire
            .receive(MAX_REPLY)
            .await?
            .ok_or_else(|| Error::new(ErrorKind::UnexpectedEof, "the share closed"))
    }
}

pub(crate) struct Wire<C> {
    conn: C,
    buffer: Vec<u8>,
}

impl<C: Conn> Wire<C> {
    pub(crate) fn new(conn: C) -> Self {
        Self {
            conn,
            buffer: Vec::new(),
        }
    }

    pub(crate) async fn send(&mut self, message: &impl Serialize) -> Result<()> {
        let body = serde_json::to_vec(message)?;
        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend(body);
        self.conn.write(&frame).await
    }

    /// `None` when the other side finished cleanly between messages.
    pub(crate) async fn receive<T: DeserializeOwned>(&mut self, max: usize) -> Result<Option<T>> {
        if self.buffer.is_empty() {
            match self.conn.read().await? {
                Some(data) => self.buffer = data,
                None => return Ok(None),
            }
        }
        self.fill(4).await?;
        let len = u32::from_be_bytes(self.buffer[..4].try_into().unwrap()) as usize;
        if len > max {
            return Err(invalid("message too large"));
        }
        self.fill(4 + len).await?;
        let message = serde_json::from_slice(&self.buffer[4..4 + len])?;
        self.buffer.drain(..4 + len);
        Ok(Some(message))
    }

    async fn fill(&mut self, len: usize) -> Result<()> {
        while self.buffer.len() < len {
            match self.conn.read().await? {
                Some(data) => self.buffer.extend(data),
                None => return Err(Error::new(ErrorKind::UnexpectedEof, "the share closed")),
            }
        }
        Ok(())
    }
}

pub(crate) fn invalid(message: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

    /// Delivers bytes in awkward 7-byte pieces, so framing never lines up with reads.
    struct Pipe(UnboundedSender<Vec<u8>>, UnboundedReceiver<Vec<u8>>);
    impl Conn for Pipe {
        async fn read(&mut self) -> Result<Option<Vec<u8>>> {
            Ok(self.1.recv().await)
        }
        async fn write(&mut self, data: &[u8]) -> Result<()> {
            for piece in data.chunks(7) {
                self.0
                    .send(piece.to_vec())
                    .map_err(|_| Error::from(ErrorKind::BrokenPipe))?;
            }
            Ok(())
        }
    }
    fn pipes() -> (Pipe, Pipe) {
        let (a, b) = unbounded_channel();
        let (c, d) = unbounded_channel();
        (Pipe(a, d), Pipe(c, b))
    }

    struct Files {
        files: Vec<Vec<u8>>,
        sent: Cell<u64>,
        /// Pretends file 0 is this much longer than it is.
        overstate: u64,
    }
    impl Source for Files {
        fn folder(&self) -> Folder {
            let files = self.files.iter().enumerate().map(|(id, data)| Entry {
                name: format!("{id}.bin"),
                size: data.len() as u64 + self.overstate,
                mime: "image/png".into(),
            });
            Folder {
                files: files.collect(),
                name: "Test".into(),
                ..Default::default()
            }
        }
        fn size(&self, id: usize) -> Option<u64> {
            self.folder().files.get(id).map(|entry| entry.size)
        }
        async fn read_at(&self, id: usize, offset: u64, len: usize) -> Result<Vec<u8>> {
            let data = &self.files[id][(offset as usize).min(self.files[id].len())..];
            Ok(data[..len.min(data.len())].to_vec())
        }
        async fn thumb(&self, id: usize) -> Option<Vec<u8>> {
            (id == 0).then(|| b"jpeg".to_vec())
        }
        fn sent(&self, bytes: u64) {
            self.sent.set(self.sent.get() + bytes);
        }
    }
    fn source(files: Vec<Vec<u8>>) -> Files {
        Files {
            files,
            sent: Cell::new(0),
            overstate: 0,
        }
    }

    async fn collect(client: &mut Client<Pipe>, id: usize, offset: u64) -> Result<Vec<u8>> {
        client.file(id, offset).await?;
        let mut all = Vec::new();
        while let Some(data) = client.next().await? {
            all.extend(data);
        }
        Ok(all)
    }

    #[tokio::test]
    async fn a_session_lists_previews_downloads_and_resumes() {
        let big: Vec<u8> = (0..200_000u32).map(|n| n as u8).collect();
        let source = source(vec![big.clone(), vec![]]);
        let (host, guest) = pipes();
        let guest = async {
            let mut client = Client::new(guest);
            let Folder { files, name, .. } = client.list().await.unwrap();
            assert_eq!(name, "Test");
            assert_eq!((files.len(), files[0].size), (2, 200_000));
            assert_eq!(client.thumb(0).await.unwrap().unwrap(), b"jpeg");
            assert_eq!(client.thumb(1).await.unwrap(), None);
            assert_eq!(client.thumb(99).await.unwrap(), None);
            assert_eq!(collect(&mut client, 0, 0).await.unwrap(), big);
            assert_eq!(
                collect(&mut client, 0, 150_000).await.unwrap(),
                big[150_000..]
            );
            assert!(collect(&mut client, 0, 200_000).await.unwrap().is_empty());
            assert!(collect(&mut client, 1, 0).await.unwrap().is_empty());
            // Refusals leave the connection usable.
            assert!(client.file(0, 200_001).await.is_err());
            assert!(client.file(7, 0).await.is_err());
            assert_eq!(client.list().await.unwrap().files.len(), 2);
        };
        let (served, ()) = tokio::join!(serve(host, &source), guest);
        served.unwrap();
        assert_eq!(source.sent.get(), 250_000);
    }

    #[tokio::test]
    async fn a_file_that_shrank_ends_the_connection_instead_of_padding() {
        let mut source = source(vec![vec![1; 100]]);
        source.overstate = 50;
        let (host, guest) = pipes();
        let mut client = Client::new(guest);
        let (served, received) = tokio::join!(serve(host, &source), collect(&mut client, 0, 0));
        assert!(served.is_err() && received.is_err());
    }

    #[test]
    fn a_first_version_host_is_understood() {
        let old = r#"{"kind":"files","files":[{"name":"a","size":1,"mime":""}]}"#;
        let Reply::Files(folder) = serde_json::from_str(old).unwrap() else {
            panic!("expected files");
        };
        assert_eq!(
            (folder.files.len(), folder.sender, folder.ends),
            (1, None, None)
        );
    }

    #[tokio::test]
    async fn oversized_and_malformed_requests_are_refused() {
        for bytes in [
            u32::MAX.to_be_bytes().to_vec(),
            [&3u32.to_be_bytes()[..], b"{}}"].concat(),
            [&22u32.to_be_bytes()[..], br#"{"op":"thumb","id":-1}"#].concat(),
        ] {
            let (host, mut guest) = pipes();
            guest.write(&bytes).await.unwrap();
            assert!(serve(host, &source(vec![])).await.is_err());
        }
    }
}
