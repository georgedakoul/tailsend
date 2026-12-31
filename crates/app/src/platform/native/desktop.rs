//! Windows, macOS and Linux.

#[path = "waiting.rs"]
mod waiting;

use super::nearby::noticed;
use super::{Offered, RUNTIME, Slot, add, open_link, picture_of, restore, set_picture};
use crate::words::{k, t};
use dioxus::prelude::spawn;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, Rgba, RgbaImage};
use rfd::AsyncFileDialog;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tailsend_core::{APP_SCHEME, numbered};

pub const KEEP_OPEN: &str = k(
    "Links work while TailSend is open and this computer is awake. Close it and they pause, then return with the same link when you open it again.",
);
pub const CAN_NOTIFY: bool = true;
/// A window or the process that waits for friends: both are here to hear from them.
pub(super) const MEETS_AT_ONCE: bool = true;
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

    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments
        .first()
        .is_some_and(|first| first == waiting::ARGUMENT)
    {
        return waiting::wait_for_friends();
    }
    arguments = arguments.into_iter().map(whole_path).collect();
    // Two processes with the keys of one share would keep taking its guests from each other.
    let _only = match claim_folder().or_else(|busy| match busy {
        None => hand_over(&arguments)
            .ok_or(None)
            .inspect(|_| arguments.clear()),
        reason => Err(reason),
    }) {
        Ok(lock) => lock,
        Err(None) => return,
        Err(Some(reason)) => {
            rfd::MessageDialog::new()
                .set_title("TailSend")
                .set_description(reason)
                .show();
            return;
        }
    };
    register_links();
    restore(true);
    RUNTIME.spawn_blocking(move || {
        open_arguments(arguments);
        take_over_requests();
    });

    let window = WindowBuilder::new()
        .with_title("TailSend")
        .with_inner_size(LogicalSize::new(980.0, 800.0))
        .with_min_inner_size(LogicalSize::new(380.0, 560.0));
    let mut config = Config::new()
        .with_window(window)
        .with_background_color((250, 250, 250, 255));
    // A Mac hands links to the running program instead of starting it with them.
    config = config.with_custom_event_handler(|event, _| {
        use dioxus::desktop::tao::event::{Event, WindowEvent};
        match event {
            Event::Opened { urls } => {
                urls.iter().for_each(|url| open_link(url.as_str()));
                RAISE.store(true, Ordering::Relaxed);
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(focused),
                ..
            } => super::friends::set_watched(*focused),
            Event::LoopDestroyed => waiting::take_over(),
            _ => (),
        }
    });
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

/// Fails without a reason when another TailSend has the folder.
#[cfg(feature = "desktop")]
fn claim_folder() -> Result<File, Option<String>> {
    let missing = || Some("This computer has no folder for app data.".to_owned());
    let folder = folder().ok_or_else(missing)?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    let lock = builder
        .create(folder.join(REQUESTS))
        .and_then(|()| File::create(folder.join("lock")))
        .map_err(|error| {
            let folder = folder.display();
            Some(format!("TailSend cannot write to {folder}: {error}"))
        })?;
    lock.try_lock().map_err(|_| None)?;
    Ok(lock)
}

/// Where a second start leaves what it was asked to open, for the TailSend that already runs.
const REQUESTS: &str = "requests";
/// Whether the window should come to the front.
static RAISE: AtomicBool = AtomicBool::new(false);

/// Passes on what this start was asked to open. Returns the folder's lock if the other TailSend was
/// only waiting for friends, which makes room for a window.
#[cfg(feature = "desktop")]
fn hand_over(arguments: &[String]) -> Option<File> {
    let folder = folder()?;
    let name = format!("{}-{}", super::now_ms(), std::process::id());
    let request = folder.join(REQUESTS).join(name);
    let json = serde_json::to_vec(arguments).expect("text always serializes");
    // Written aside first, so that the other side never reads half of it.
    let unfinished = folder.join("request.tmp");
    let written = std::fs::write(&unfinished, json);
    if let Err(error) = written.and_then(|()| std::fs::rename(&unfinished, &request)) {
        eprintln!("telling the open TailSend: {error}");
        return None;
    }
    // A window takes the request within a moment. One that is only waiting leaves it and ends.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        if !request.exists() {
            return None;
        }
        if let Ok(lock) = claim_folder() {
            return Some(lock);
        }
    }
    None
}

/// Opens what later starts were asked for, until the program ends.
fn take_over_requests() {
    let Some(requests) = folder().map(|folder| folder.join(REQUESTS)) else {
        return;
    };
    loop {
        std::thread::sleep(Duration::from_millis(400));
        for request in std::fs::read_dir(&requests).into_iter().flatten().flatten() {
            let json = std::fs::read(request.path()).unwrap_or_default();
            let _ = std::fs::remove_file(request.path());
            open_arguments(serde_json::from_slice(&json).unwrap_or_default());
            RAISE.store(true, Ordering::Relaxed);
        }
    }
}

/// Links start with the scheme the app is registered for. Everything else is a file.
fn open_arguments(arguments: Vec<String>) {
    let (links, files): (Vec<_>, Vec<_>) = arguments.into_iter().partition(|text| is_link(text));
    links.iter().for_each(|link| open_link(link));
    open_all(files.into_iter().map(PathBuf::from).collect());
}

fn is_link(argument: &str) -> bool {
    let scheme = argument.split_once(':').map(|(scheme, _)| scheme);
    scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case(APP_SCHEME))
}

/// The program that already runs may have started in another folder.
#[cfg(feature = "desktop")]
fn whole_path(argument: String) -> String {
    if is_link(&argument) {
        return argument;
    }
    let whole = std::path::absolute(&argument).ok();
    let whole = whole.and_then(|path| path.to_str().map(str::to_owned));
    whole.unwrap_or(argument)
}

/// Brings the window to the front if something asked for it.
#[cfg(feature = "desktop")]
pub fn raise_window() {
    if RAISE.swap(false, Ordering::Relaxed) {
        let window = dioxus::desktop::window();
        window.set_minimized(false);
        window.set_visible(true);
        window.set_focus();
    }
}

/// Makes this program the one that opens TailSend links. A Mac reads that from the app itself, and a
/// Debian package brings its own entry.
#[cfg(feature = "desktop")]
fn register_links() {
    #[cfg(windows)]
    if let Err(error) = register_with_windows() {
        eprintln!("registering for links: {error}");
    }
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE")
        && let Err(error) = register_appimage(Path::new(&image))
    {
        eprintln!("registering for links: {error}");
    }
}

#[cfg(all(windows, feature = "desktop"))]
fn register_with_windows() -> Result<(), Box<dyn std::error::Error>> {
    use windows_registry::CURRENT_USER;
    let program = std::env::current_exe()?;
    let scheme = CURRENT_USER.create(format!("Software\\Classes\\{APP_SCHEME}"))?;
    scheme.set_string("", "URL:TailSend")?;
    scheme.set_string("URL Protocol", "")?;
    let command = scheme.create("shell\\open\\command")?;
    command.set_string("", format!("\"{}\" \"%1\"", program.display()))?;
    Ok(())
}

/// An AppImage is not installed, so nothing else tells the desktop about it. The entry stays out of
/// the menu, which is the user's own.
#[cfg(all(target_os = "linux", feature = "desktop"))]
fn register_appimage(image: &Path) -> std::io::Result<()> {
    const NAME: &str = "tailsend-appimage.desktop";
    let applications = dirs::data_dir().map(|data| data.join("applications"));
    let applications = applications.ok_or(std::io::ErrorKind::NotFound)?;
    // Outside the large desktops `xdg-open` does not understand quoted names, and people do keep
    // programs in folders with spaces. So links go through a short way to the image.
    let way = folder()
        .ok_or(std::io::ErrorKind::NotFound)?
        .join("appimage");
    if std::fs::read_link(&way).ok().as_deref() != Some(image) {
        let _ = std::fs::remove_file(&way);
        std::os::unix::fs::symlink(image, &way)?;
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=TailSend\nExec={} %U\nNoDisplay=true\n\
         MimeType=x-scheme-handler/{APP_SCHEME};\n",
        way.display()
    );
    let file = applications.join(NAME);
    if std::fs::read_to_string(&file).is_ok_and(|old| old == entry) {
        return Ok(());
    }
    std::fs::create_dir_all(&applications)?;
    std::fs::write(file, entry)?;
    let kind = format!("x-scheme-handler/{APP_SCHEME}");
    std::process::Command::new("xdg-mime")
        .args(["default", NAME, &kind])
        .status()?;
    Ok(())
}

/// Nothing keeps a desktop program from running.
pub(super) fn keep_running() {}
pub(super) fn shares_changed() {}
pub(super) fn release(_: &str) {}

pub(super) fn reopen(path: &str) -> Option<File> {
    File::open(path).ok()
}

pub(super) use waiting::show_notice;

/// Each system has its own switch for that, and says so itself.
pub fn may_notify() -> bool {
    true
}

pub fn allow_notices() {}
pub(super) fn ask_to_notify() {}
/// Only a phone has to be woken.
pub(super) fn change_wake() {}
/// Being visible nearby is a reason to wait too.
pub(super) fn settings_changed() {
    waiting::met_friends();
}

/// The languages of the system, the preferred one first.
pub fn languages() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        // LANGUAGE may name several.
        ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .flat_map(|value| value.split(':').map(str::to_owned).collect::<Vec<_>>())
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        let languages = objc2_foundation::NSLocale::preferredLanguages();
        languages.iter().map(|tag| tag.to_string()).collect()
    }
    #[cfg(windows)]
    {
        let languages = windows::System::UserProfile::GlobalizationPreferences::Languages();
        languages.map_or(Vec::new(), |tags| {
            tags.into_iter().map(|tag| tag.to_string()).collect()
        })
    }
}

pub const CAN_WAIT: bool = true;
pub(super) use waiting::met_friends;
pub use waiting::{set_waiting, waits};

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

/// A computer has one dialog for all files.
pub fn has_gallery() -> bool {
    false
}

pub fn pick_media() {
    pick();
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
            t("Pictures"),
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
    let off = t("Bluetooth is off, or this computer has none.");
    let manager = btleplug::platform::Manager::new().await;
    let adapters = manager.map_err(|_| off)?.adapters().await;
    let adapter = adapters.map_err(|_| off)?.into_iter().next().ok_or(off)?;
    let mut heard = adapter.events().await.map_err(|_| off)?;
    let scan = adapter.start_scan(ScanFilter::default()).await;
    scan.map_err(|error| format!("{off} ({error})"))?;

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
    fn links_and_files_are_told_apart() {
        assert!(is_link("tailsend://open/#k7Fq2xP9mR"));
        assert!(is_link("TailSend:#k7Fq2xP9mR"));
        for file in [
            "/home/a/b.jpg",
            "C:\\a\\b.jpg",
            "tailsend.txt",
            "https://x/#a",
        ] {
            assert!(!is_link(file), "{file}");
        }
    }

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
