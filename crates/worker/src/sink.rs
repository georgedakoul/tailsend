use crate::js::{self, Directory, FileHandle, SyncAccess, Writable};
use js_sys::{Array, Reflect, Uint8Array};
use std::io::Result;
use tailsend_core::{Entry, numbered, safe_name};
use wasm_bindgen::prelude::*;
use web_sys::{Blob, BlobPropertyBag, File, FilePropertyBag};

const DAY_MS: f64 = 86_400_000.0;
const PREFIX: &str = "tailsend-";

/// Where one arriving file is written.
pub enum Sink {
    /// A folder the user picked. The file is finished when it is closed.
    Folder {
        folder: Directory,
        name: String,
        file: Writable,
    },
    /// The browser's private disk storage, for browsers that cannot write to a folder.
    Private {
        handle: FileHandle,
        file: SyncAccess,
    },
    /// Private browsing has no disk storage. Blobs let the browser spill to disk if it wants to.
    Memory(Array),
}

impl Sink {
    pub async fn open(folder: Option<&Directory>, id: usize, entry: &Entry) -> Result<Self> {
        if let Some(folder) = folder {
            let folder = JsValue::from(folder).unchecked_into();
            return Self::in_folder(folder, &safe_name(&entry.name)).await;
        }
        match Self::private(id).await {
            Ok(sink) => Ok(sink),
            Err(_) => Ok(Self::Memory(Array::new())),
        }
    }

    async fn in_folder(folder: Directory, wanted: &str) -> Result<Self> {
        let mut name = wanted.to_owned();
        let mut n = 1;
        // Never overwrite something that is already in the user's folder.
        while exists(&folder, &name).await? {
            n += 1;
            name = numbered(wanted, n);
        }
        let handle = folder.file(&name, &create()).await.map_err(js::error)?;
        let handle: FileHandle = handle.unchecked_into();
        let file = handle.writable().await.map_err(js::error)?.unchecked_into();
        Ok(Self::Folder { folder, name, file })
    }

    async fn private(id: usize) -> Result<Self> {
        let folder = private_folder().await?;
        // Unique, because an earlier save of the same file may still be waiting to be shared.
        let name = format!("{id}-{}", js_sys::Math::random());
        let handle = folder.file(&name, &create()).await.map_err(js::error)?;
        let handle: FileHandle = handle.unchecked_into();
        let file = handle.sync_access().await.map_err(js::error)?;
        Ok(Self::Private {
            handle,
            file: file.unchecked_into(),
        })
    }

    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        match self {
            Self::Folder { file, .. } => {
                file.write(Uint8Array::from(data))
                    .await
                    .map_err(js::error)?;
            }
            Self::Private { file, .. } => {
                let written = file.write(data).map_err(js::error)?;
                if written as usize != data.len() {
                    return Err(std::io::Error::other("this device is out of space"));
                }
            }
            Self::Memory(parts) => {
                let part = blob(&Array::of1(&Uint8Array::from(data)), "")?;
                parts.push(&part);
            }
        }
        Ok(())
    }

    /// Returns the file, unless it is already in its folder.
    pub async fn finish(self, entry: &Entry) -> Result<Option<File>> {
        let parts = match self {
            Self::Folder { file, .. } => {
                file.close().await.map_err(js::error)?;
                return Ok(None);
            }
            Self::Private { handle, file } => {
                file.close();
                Array::of1(&handle.get_file().await.map_err(js::error)?)
            }
            Self::Memory(parts) => parts,
        };
        let options = FilePropertyBag::new();
        options.set_type(&entry.mime);
        File::new_with_blob_sequence_and_options(&parts, &safe_name(&entry.name), &options)
            .map(Some)
            .map_err(js::error)
    }

    pub async fn discard(self) {
        match self {
            Self::Folder { folder, name, file } => {
                let _ = file.abort().await;
                let _ = folder.remove(&name, &js::options([])).await;
            }
            Self::Private { file, .. } => file.close(),
            Self::Memory(_) => (),
        }
    }
}

pub fn blob(parts: &Array, mime: &str) -> Result<Blob> {
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    Blob::new_with_blob_sequence_and_options(parts, &options).map_err(js::error)
}

fn create() -> js_sys::Object {
    js::options([("create", true.into())])
}

async fn exists(folder: &Directory, name: &str) -> Result<bool> {
    match folder.file(name, &js::options([])).await {
        Ok(_) => Ok(true),
        Err(error) => match Reflect::get(&error, &"name".into())
            .ok()
            .and_then(|name| name.as_string())
            .as_deref()
        {
            Some("NotFoundError") => Ok(false),
            Some("TypeMismatchError") => Ok(true),
            _ => Err(js::error(error)),
        },
    }
}

async fn private_root() -> Result<Directory> {
    let storage = crate::scope().navigator().storage();
    Ok(js::call(&storage, "getDirectory").await?.unchecked_into())
}

thread_local! {
    static STARTED: f64 = js_sys::Date::now();
}

/// This visit's folder. It is dated so that a later visit can tell it has been abandoned.
async fn private_folder() -> Result<Directory> {
    let name = STARTED.with(|started| format!("{PREFIX}{started}"));
    let root = private_root().await?;
    let folder = root.directory(&name, &create()).await.map_err(js::error)?;
    Ok(folder.unchecked_into())
}

/// Frees what earlier visits left behind. Another open tab may still need anything recent.
pub async fn sweep() -> Result<()> {
    let root = private_root().await?;
    let names = root.keys().map_err(js::error)?;
    let mut old = Vec::new();
    loop {
        let step = names.next().map_err(js::error)?;
        let step = wasm_bindgen_futures::JsFuture::from(step)
            .await
            .map_err(js::error)?;
        let Some(name) = Reflect::get(&step, &"value".into())
            .ok()
            .and_then(|name| name.as_string())
        else {
            break;
        };
        let started = name
            .strip_prefix(PREFIX)
            .and_then(|t| t.parse::<f64>().ok());
        if started.is_some_and(|started| js_sys::Date::now() - started > DAY_MS) {
            old.push(name);
        }
    }
    for name in old {
        let _ = root
            .remove(&name, &js::options([("recursive", true.into())]))
            .await;
    }
    Ok(())
}
