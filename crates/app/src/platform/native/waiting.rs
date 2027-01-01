//! Hears from friends while the window is closed: a small process without a window, which starts with
//! the computer and makes room as soon as a window opens.

use super::super::Notice;
use super::folder;
#[cfg(feature = "desktop")]
use super::{REQUESTS, claim_folder, restore};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::words::t;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::path::PathBuf;
#[cfg(any(feature = "desktop", target_os = "linux"))]
use std::process::{Command, Stdio};
#[cfg(any(feature = "desktop", target_os = "linux"))]
use std::time::Duration;
use tailsend_core::Link;

pub const ARGUMENT: &str = "--wait-for-friends";
const APP: &str = "dev.koulouris.tailsend";
/// This file means that the person does not want it.
const OFF: &str = "not-while-closed";

pub fn waits() -> bool {
    folder().is_some_and(|folder| !folder.join(OFF).exists())
}

pub fn set_waiting(on: bool) {
    let Some(folder) = folder() else { return };
    let off = folder.join(OFF);
    let changed = if on {
        std::fs::remove_file(off)
    } else {
        std::fs::write(off, "")
    };
    if let Err(error) = changed {
        eprintln!("changing what happens while closed: {error}");
    }
    met_friends();
}

/// Whether there is anyone to hear from.
fn is_needed() -> bool {
    let state = &super::super::data().state;
    state.settings.nearby || !state.book.friends.is_empty()
}

/// Starts with the computer from the first friend on.
pub fn met_friends() {
    // A test with its own folder must not change how the computer starts.
    if std::env::var_os("TAILSEND_DATA").is_some() {
        return;
    }
    let changed = match program() {
        Some(program) if waits() && is_needed() => start_with_computer(&program),
        _ => stay_out_of_start(),
    };
    if let Err(error) = changed {
        eprintln!("starting with the computer: {error}");
    }
}

/// What starts this TailSend again. The program inside an AppImage is gone once that closes.
fn program() -> Option<PathBuf> {
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Some(image.into());
    }
    let program = std::env::current_exe().ok()?;
    // A Mac runs an app that was not moved to Applications from a place that disappears.
    let borrowed = program.starts_with("/Volumes") || program.starts_with("/private/var/folders");
    (!borrowed).then_some(program)
}

/// Runs until a window wants the folder.
#[cfg(feature = "desktop")]
pub fn wait_for_friends() {
    // The window that just closed may still be on its way out.
    let lock = (0..50).find_map(|_| {
        std::thread::sleep(Duration::from_millis(200));
        claim_folder().ok()
    });
    let Some((_only, folder)) = lock.zip(folder()) else {
        return;
    };
    super::super::friends::set_watched(false);
    restore(false);
    // One that nobody took, perhaps because of a crash, must not keep this from running.
    let fresh = |request: std::fs::DirEntry| {
        let written = request.metadata().and_then(|about| about.modified()).ok()?;
        Some(written.elapsed().unwrap_or_default() < Duration::from_secs(60))
    };
    let wanted = || {
        let mut requests = std::fs::read_dir(folder.join(REQUESTS))
            .into_iter()
            .flatten()
            .flatten();
        requests.any(|request| fresh(request) == Some(true))
    };
    while !wanted() {
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The window closes, and leaves the friends to a process without one.
#[cfg(feature = "desktop")]
pub fn take_over() {
    if waits() && is_needed() {
        start(&[ARGUMENT]);
    }
}

#[cfg(any(feature = "desktop", target_os = "linux"))]
fn start(arguments: &[&str]) {
    let Some(program) = program() else { return };
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Its own group, so that closing a terminal does not end it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if let Err(error) = command.spawn() {
        eprintln!("starting TailSend again: {error}");
    }
}

#[cfg(target_os = "linux")]
fn entry() -> std::io::Result<PathBuf> {
    let config = dirs::config_dir().ok_or(std::io::ErrorKind::NotFound)?;
    Ok(config.join("autostart").join(format!("{APP}.desktop")))
}

#[cfg(target_os = "macos")]
fn entry() -> std::io::Result<PathBuf> {
    let home = dirs::home_dir().ok_or(std::io::ErrorKind::NotFound)?;
    let agents = home.join("Library/LaunchAgents");
    Ok(agents.join(format!("{APP}.plist")))
}

#[cfg(unix)]
fn start_with_computer(program: &std::path::Path) -> std::io::Result<()> {
    let program = program
        .to_str()
        .ok_or(std::io::ErrorKind::InvalidFilename)?;
    let (entry, text) = (entry()?, entry_text(program));
    if std::fs::read_to_string(&entry).is_ok_and(|old| old == text) {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let first = !entry.exists();
    std::fs::create_dir_all(entry.parent().expect("it lies in a folder"))?;
    std::fs::write(entry, text)?;
    // A Mac asks for permission at the first notification, which should not be one that matters.
    #[cfg(target_os = "macos")]
    if first {
        let _ = show(
            t("TailSend tells you here"),
            t("When a friend sends you something."),
            None,
            None,
        );
    }
    Ok(())
}

#[cfg(unix)]
fn stay_out_of_start() -> std::io::Result<()> {
    match std::fs::remove_file(entry()?) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(target_os = "linux")]
fn entry_text(program: &str) -> String {
    // The format reads escapes twice: once for any value, once inside the quotes.
    let mut quoted = String::new();
    for letter in program.chars() {
        match letter {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend([r"\\", &letter.to_string()]),
            '%' => quoted.push_str("%%"),
            letter => quoted.push(letter),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=TailSend\nComment=Hears from friends\n\
         Exec=\"{quoted}\" {ARGUMENT}\nNoDisplay=true\n"
    )
}

#[cfg(target_os = "macos")]
fn entry_text(program: &str) -> String {
    let program = plain(program);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{APP}</string>
  <key>ProgramArguments</key><array><string>{program}</string><string>{ARGUMENT}</string></array>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
"#
    )
}

#[cfg(windows)]
const START: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn start_with_computer(program: &std::path::Path) -> std::io::Result<()> {
    let command = format!("\"{}\" {ARGUMENT}", program.display());
    let start = windows_registry::CURRENT_USER.create(START)?;
    Ok(start.set_string("TailSend", command)?)
}

#[cfg(windows)]
fn stay_out_of_start() -> std::io::Result<()> {
    let start = windows_registry::CURRENT_USER.create(START)?;
    // It may not be there.
    let _ = start.remove_value("TailSend");
    Ok(())
}

/// Text for a place that would read it as markup.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Shows a notification that opens the window when it is clicked.
pub fn show_notice(_: Notice, title: &str, hint: &str, link: Option<&Link>, photo: Option<&str>) {
    // The same address as on the website, which leads to the app.
    let link = link.map(Link::app_url);
    let photo = photo.and_then(|photo| STANDARD.decode(photo).ok());
    if let Err(error) = show(title, hint, link, photo) {
        eprintln!("showing a notification: {error}");
    }
}

#[cfg(target_os = "linux")]
fn show(
    text: &str,
    hint: &str,
    link: Option<String>,
    photo: Option<Vec<u8>>,
) -> Result<(), dbus::Error> {
    use dbus::arg::{PropMap, Variant};
    use dbus::blocking::Connection;
    use dbus::message::MatchRule;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU8, Ordering};
    const NAME: &str = "org.freedesktop.Notifications";
    const CLICKED: u8 = 1;
    const GONE: u8 = 2;

    let bus = Connection::new_session()?;
    let mut hints = PropMap::new();
    if let Some(face) = photo.and_then(|jpeg| face(&jpeg)) {
        // Width, height, bytes in a row, transparency, bits in a sample, samples in a pixel.
        let (side, row) = (FACE as i32, 3 * FACE as i32);
        let face = (side, side, row, false, 8i32, 3i32, face);
        hints.insert("image-data".into(), Variant(Box::new(face)));
    } else if let Some(icon) = folder().map(|folder| folder.join("icon.png")) {
        let _ = std::fs::write(&icon, include_bytes!("../../../icons/256.png"));
        let icon = icon.to_string_lossy().into_owned();
        hints.insert("image-path".into(), Variant(Box::new(icon)));
    }
    // Asked for first, because a quick click could come before the number of the notification.
    let end = Arc::new(AtomicU8::new(0));
    let (clicked, gone) = (end.clone(), end.clone());
    let shown = Arc::new(std::sync::OnceLock::new());
    let (one, other) = (shown.clone(), shown.clone());
    let signal = |name| MatchRule::new_signal(NAME, name);
    bus.add_match(
        signal("ActionInvoked"),
        move |(id, _): (u32, String), _, _| {
            if one.get().is_none_or(|shown| *shown == id) {
                clicked.store(CLICKED, Ordering::Relaxed);
            }
            true
        },
    )?;
    bus.add_match(
        signal("NotificationClosed"),
        move |(id, _): (u32, u32), _, _| {
            if other.get() == Some(&id) {
                let _ = gone.compare_exchange(0, GONE, Ordering::Relaxed, Ordering::Relaxed);
            }
            true
        },
    )?;
    let desktop = bus.with_proxy(
        NAME,
        "/org/freedesktop/Notifications",
        Duration::from_secs(5),
    );
    let actions = vec!["default", t("Open TailSend")];
    let content = ("TailSend", 0u32, "", text, hint, actions, hints, -1i32);
    let (id,): (u32,) = desktop.method_call(NAME, "Notify", content)?;
    let _ = shown.set(id);
    std::thread::spawn(move || {
        // A notification that went to a list can still be clicked much later.
        while end.load(Ordering::Relaxed) == 0 {
            if bus.process(Duration::from_secs(60)).is_err() {
                return;
            }
        }
        if end.load(Ordering::Relaxed) == CLICKED {
            start(link.as_deref().as_slice());
        }
    });
    Ok(())
}

/// The pixels of a photo that came from someone else's device, cut to a square.
#[cfg(target_os = "linux")]
fn face(jpeg: &[u8]) -> Option<Vec<u8>> {
    use image::{ImageFormat, imageops::FilterType};
    let photo = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).ok()?;
    let face = photo.resize_to_fill(FACE, FACE, FilterType::Triangle);
    Some(face.to_rgb8().into_raw())
}

#[cfg(target_os = "linux")]
const FACE: u32 = 128;

/// Windows wants a photo as a file, and keeps a notification in its list for three days.
#[cfg(windows)]
fn face_file(jpeg: &[u8]) -> std::io::Result<PathBuf> {
    let faces = folder().ok_or(std::io::ErrorKind::NotFound)?.join("faces");
    std::fs::create_dir_all(&faces)?;
    for old in std::fs::read_dir(&faces)?.flatten() {
        let age = old.metadata()?.modified()?.elapsed();
        if age.is_ok_and(|age| age.as_secs() > 3 * 86_400) {
            std::fs::remove_file(old.path())?;
        }
    }
    let name = u64::from_ne_bytes(tailsend_core::random());
    let file = faces.join(format!("{name:x}.jpg"));
    std::fs::write(&file, jpeg)?;
    Ok(file)
}

#[cfg(windows)]
fn show(
    text: &str,
    hint: &str,
    link: Option<String>,
    photo: Option<Vec<u8>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::HSTRING;

    // Windows shows nothing from a program without a name and a picture of its own.
    let about =
        windows_registry::CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{APP}"))?;
    about.set_string("DisplayName", "TailSend")?;
    if let Some(icon) = folder().map(|folder| folder.join("icon.png")) {
        std::fs::write(&icon, include_bytes!("../../../icons/256.png"))?;
        about.set_string("IconUri", icon.to_string_lossy().as_ref())?;
    }
    let face = photo.and_then(|jpeg| face_file(&jpeg).ok());
    let face = face.map(|file| {
        let file = plain(&file.to_string_lossy());
        format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="file:///{file}"/>"#)
    });
    // A click opens the same address as a link on the website does.
    let content = format!(
        r#"<toast activationType="protocol" launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text>{}</binding></visual></toast>"#,
        plain(&link.unwrap_or_else(|| format!("{}://open/", super::APP_SCHEME))),
        plain(text),
        plain(hint),
        face.unwrap_or_default(),
    );
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(content))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Show(&toast)?;
    Ok(())
}

/// A click opens the app, as on its icon.
#[cfg(target_os = "macos")]
#[allow(deprecated)] // The newer way refuses apps without a paid certificate.
fn show(
    text: &str,
    hint: &str,
    _: Option<String>,
    photo: Option<Vec<u8>>,
) -> Result<(), std::convert::Infallible> {
    use objc2::rc::{Allocated, Retained};
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::{NSData, NSString, NSUserNotification, NSUserNotificationCenter};
    let notification = NSUserNotification::new();
    // Without a name of its own it would take the place of the one before.
    let name = super::super::now_ms().to_string();
    notification.setIdentifier(Some(&NSString::from_str(&name)));
    notification.setTitle(Some(&NSString::from_str(text)));
    notification.setInformativeText(Some(&NSString::from_str(hint)));
    if let Some(jpeg) = photo.map(|jpeg| NSData::with_bytes(&jpeg)) {
        // SAFETY: NSImage gives nothing for what is no image, and the property takes an NSImage.
        unsafe {
            let image: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
            let image: Option<Retained<AnyObject>> = msg_send![image, initWithData: &*jpeg];
            let _: () = msg_send![&*notification, setContentImage: image.as_deref()];
        }
    }
    NSUserNotificationCenter::defaultUserNotificationCenter().deliverNotification(&notification);
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_any_folder_starts_with_the_computer() {
        let text = entry_text("/home/a b/50% \"x\"/Tail");
        let command = format!(
            "Exec=\"/home/a b/50%% {0}x{0}/Tail\" {ARGUMENT}\n",
            "\\\\\""
        );
        assert!(text.contains(&command), "{text}");
    }
}
