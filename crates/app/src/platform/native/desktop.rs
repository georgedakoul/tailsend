//! Windows, macOS and Linux.

use super::nearby::noticed;
use super::{Offered, RUNTIME, Slot, add, picture_of, restore, set_picture};
use dioxus::prelude::spawn;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, Rgba, RgbaImage};
use rfd::AsyncFileDialog;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tailsend_core::numbered;

pub const KEEP_OPEN: &str = "Links work while TailSend is open and this computer is awake. Close it and they pause, then return with the same link when you open it again.";
const THUMB_SIDE: u32 = 480;

static FOLDER: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    // The end-to-end test sets this to stay out of the user's own shares.
    let chosen = std::env::var_os("TAILSEND_DATA").map(PathBuf::from);
    chosen.or_else(|| dirs::data_local_dir().map(|data| data.join("tailsend")))
});

/// Where the app may keep things.
pub(super) fn folder() -> Option<&'static PathBuf> {
    FOLDER.as_ref()
}

/// Opens the window and returns when it closes.
#[cfg(feature = "desktop")]
pub fn run(app: fn() -> dioxus::prelude::Element) {
    use dioxus::desktop::{Config, LogicalSize, WindowBuilder, icon_from_memory};

    // Two processes with the keys of one share would keep taking its guests from each other.
    let _only = match claim_folder() {
        Ok(lock) => lock,
        Err(reason) => {
            rfd::MessageDialog::new()
                .set_title("TailSend")
                .set_description(reason)
                .show();
            return;
        }
    };
    restore();
    // Files dropped on the app's icon, or opened with it, arrive as arguments.
    let files = std::env::args_os().skip(1).map(PathBuf::from).collect();
    RUNTIME.spawn_blocking(move || open_all(files));

    let window = WindowBuilder::new()
        .with_title("TailSend")
        .with_inner_size(LogicalSize::new(980.0, 800.0))
        .with_min_inner_size(LogicalSize::new(380.0, 560.0));
    let mut config = Config::new()
        .with_window(window)
        .with_background_color((250, 250, 250, 255));
    if let Some(folder) = folder() {
        // On Windows the default lies beside the program, where it may not write.
        config = config.with_data_directory(folder.join("webview"));
    }
    if let Ok(icon) = icon_from_memory(include_bytes!("../../../icons/256.png")) {
        config = config.with_icon(icon);
    }
    // A Mac takes its copy and paste keys from the menu, the others only lose space to it.
    if !cfg!(target_os = "macos") {
        config = config.with_menu(None);
    }
    dioxus::LaunchBuilder::desktop()
        .with_cfg(config)
        .launch(app);
}

#[cfg(feature = "desktop")]
fn claim_folder() -> Result<File, String> {
    let folder = folder().ok_or("This computer has no folder for app data.")?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    let lock = builder
        .create(folder)
        .and_then(|()| File::create(folder.join("lock")))
        .map_err(|error| format!("TailSend cannot write to {}: {error}", folder.display()))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(_) => Err("TailSend is already open.".into()),
    }
}

/// Nothing keeps a desktop program from running.
pub(super) fn keep_running() {}
pub(super) fn shares_changed() {}
pub(super) fn release(_: &str) {}

pub(super) fn reopen(path: &str) -> Option<File> {
    File::open(path).ok()
}

/// The window is right there, and shows the same as a question.
pub(super) fn notify(_: &str) {}

/// Creates a file under a free name. Returns it with its place, for [`keep`] or [`discard`].
pub(super) fn create(folder: Option<&str>, name: &str, _: &str) -> std::io::Result<(File, String)> {
    let folder = match folder {
        Some(folder) => PathBuf::from(folder),
        // A bare Linux names no such folder, but everyone looks for it here.
        None => dirs::download_dir()
            .or_else(|| Some(dirs::home_dir()?.join("Downloads")))
            .ok_or(std::io::ErrorKind::NotFound)?,
    };
    std::fs::create_dir_all(&folder)?;
    let mut n = 1;
    loop {
        let path = match n {
            1 => folder.join(name),
            _ => folder.join(numbered(name, n)),
        };
        match File::create_new(&path) {
            Ok(file) => return Ok((file, path.to_string_lossy().into_owned())),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn keep(_: &str) {}

pub(super) fn discard(path: &str) {
    let _ = std::fs::remove_file(path);
}

/// Asks for a folder to save in. `None` when the person changed their mind.
pub async fn pick_folder() -> Option<super::Destination> {
    let folder = AsyncFileDialog::new().pick_folder().await?;
    Some(Some(folder.path().to_str()?.to_owned()))
}

pub fn can_install() -> bool {
    false
}

pub fn can_share() -> bool {
    false
}

pub fn pick() {
    // Created here, because a Mac only opens dialogs from the thread of the window.
    let dialog = AsyncFileDialog::new().pick_files();
    spawn(async move {
        let files = dialog.await.unwrap_or_default();
        let files = files.iter().map(|file| file.path().to_owned()).collect();
        RUNTIME.spawn_blocking(move || open_all(files));
    });
}

pub fn pick_picture(slot: Slot) {
    let dialog = AsyncFileDialog::new()
        .add_filter(
            "Pictures",
            &["jpg", "jpeg", "png", "webp", "gif", "bmp", "tif", "tiff"],
        )
        .pick_file();
    spawn(async move {
        if let Some(file) = dialog.await {
            RUNTIME.spawn_blocking(move || {
                if let Some(jpeg) = thumbnail(file.path()) {
                    set_picture(slot, Some(picture_of(&jpeg)));
                }
            });
        }
    });
}

fn open_all(paths: Vec<PathBuf>) {
    for path in paths {
        if let Err(error) = open(&path) {
            eprintln!("{} could not be opened: {error}", path.display());
        }
    }
}

fn open(path: &Path) -> std::io::Result<()> {
    // Whole, because the next run may start in another folder.
    let path = std::path::absolute(path)?;
    let file = File::open(&path)?;
    let about = file.metadata()?;
    let (Some(name), Some(uri)) = (path.file_name(), path.to_str()) else {
        return Err(std::io::ErrorKind::InvalidFilename.into());
    };
    if !about.is_file() {
        return Err(std::io::ErrorKind::IsADirectory.into());
    }
    let mime = mime_guess::from_path(&path).first_raw().unwrap_or_default();
    // shortcut: videos and HEIC photos get no preview on a PC, which has no decoder to rely on.
    let thumb = mime.starts_with("image/").then(|| thumbnail(&path));
    let offered = Offered {
        uri: uri.to_owned(),
        file,
        thumb: thumb.flatten(),
    };
    let name = name.to_string_lossy().into_owned();
    add(offered, name, about.len(), mime.to_owned());
    Ok(())
}

fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    // Phones store photos sideways and note how to turn them.
    let orientation = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    let shorter = picture.width().min(picture.height());
    if shorter > THUMB_SIDE {
        let scaled =
            |side: u32| (u64::from(side) * u64::from(THUMB_SIDE) / u64::from(shorter)) as u32;
        picture = picture.thumbnail_exact(scaled(picture.width()), scaled(picture.height()));
    }
    if picture.color().has_alpha() {
        // JPEG has no transparency, and it would come out black.
        let white = Rgba([255; 4]);
        let mut paper = RgbaImage::from_pixel(picture.width(), picture.height(), white);
        image::imageops::overlay(&mut paper, &picture, 0, 0);
        picture = paper.into();
    }
    let mut jpeg = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut jpeg, 80);
    picture.to_rgb8().write_with_encoder(encoder).ok()?;
    Some(jpeg)
}

/// Holds what sends and hears the signal. Dropping it ends both.
static SIGNAL: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);

pub(super) fn stop_signal() {
    if let Ok(mut signal) = SIGNAL.lock()
        && let Some(signal) = signal.take()
    {
        signal.abort();
    }
}

/// Sends a service number over Bluetooth and listens for those of others.
pub(super) async fn start_signal(service: [u8; 16]) -> Result<(), String> {
    use ble_peripheral_rust::{Peripheral, PeripheralImpl};
    use btleplug::api::{Central, Manager as _, ScanFilter};
    use futures_util::StreamExt;

    stop_signal();
    const OFF: &str = "Bluetooth is off, or this computer has none.";
    let manager = btleplug::platform::Manager::new().await;
    let adapters = manager.map_err(|_| OFF)?.adapters().await;
    let adapter = adapters.map_err(|_| OFF)?.into_iter().next().ok_or(OFF)?;
    let mut heard = adapter.events().await.map_err(|_| OFF)?;
    let scan = adapter.start_scan(ScanFilter::default()).await;
    scan.map_err(|error| format!("{OFF} ({error})"))?;

    let task = RUNTIME.spawn(async move {
        // The events are about readable data, which a signal does not have.
        let (events, _unused) = tokio::sync::mpsc::channel(8);
        let mut sender = Peripheral::new(events).await.ok();
        if let Some(sender) = &mut sender {
            for _ in 0..20 {
                if sender.is_powered().await.unwrap_or(false) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            let number = uuid::Uuid::from_bytes(service);
            // Linux and Windows only announce services that exist, so this one is there and empty.
            let empty = ble_peripheral_rust::gatt::service::Service {
                uuid: number,
                primary: true,
                characteristics: Vec::new(),
            };
            let _ = sender.add_service(&empty).await;
            // Hearing others still works on a computer that cannot send.
            if let Err(error) = sender.start_advertising("", &[number]).await {
                eprintln!("sending over Bluetooth: {error}");
            }
        }
        // Dropped with the task, which stops the sending.
        let _sender = Sending(sender);
        while let Some(event) = heard.next().await {
            use btleplug::api::CentralEvent::ServicesAdvertisement;
            if let ServicesAdvertisement { services, .. } = event {
                services
                    .iter()
                    .for_each(|number| noticed(*number.as_bytes()));
            }
        }
    });
    if let Ok(mut signal) = SIGNAL.lock() {
        *signal = Some(task.abort_handle());
    }
    Ok(())
}

struct Sending(Option<ble_peripheral_rust::Peripheral>);

impl Drop for Sending {
    fn drop(&mut self) {
        if let Some(mut sender) = self.0.take() {
            RUNTIME.spawn(async move {
                use ble_peripheral_rust::PeripheralImpl;
                let _ = sender.stop_advertising().await;
            });
        }
    }
}

pub fn copy(text: &str) {
    // Kept, because on Linux the copied text belongs to the program and goes with this object.
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let mut clipboard = CLIPBOARD
        .lock()
        .unwrap_or_else(|broken| broken.into_inner());
    if clipboard.is_none() {
        *clipboard = arboard::Clipboard::new().ok();
    }
    if let Some(clipboard) = &mut *clipboard
        && let Err(error) = clipboard.set_text(text)
    {
        eprintln!("copying: {error}");
    }
}

pub fn share_link(link: &str) {
    copy(link);
}

pub fn open_page(url: &str) {
    if let Err(error) = webbrowser::open(url) {
        eprintln!("opening {url}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_are_small_upright_and_never_black_where_clear() {
        let folder = std::env::temp_dir().join(format!("tailsend-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("clear.png");
        RgbaImage::new(2000, 1000).save(&path).unwrap();
        let small = image::load_from_memory(&thumbnail(&path).unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (960, 480));
        assert!(small.to_rgb8().get_pixel(5, 5).0[0] > 250);
        std::fs::write(&path, "not a picture").unwrap();
        assert_eq!(thumbnail(&path), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
