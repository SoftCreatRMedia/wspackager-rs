mod explorer;
mod links;
mod log;

use ::windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::{DateTime, IReference, PropertyValue},
    UI::Notifications::{ToastNotification, ToastNotificationManager},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::{HRESULT, HSTRING, Interface, Result as WindowsResult, h},
};
use std::{
    env,
    io::{self, Write},
    path::PathBuf,
};
use windows_sys::Win32::System::Console::FreeConsole;
use winreg::{HKCU, RegKey};
use wspackager::{Options, run};

pub fn installation() -> Option<RegKey> {
    let key = HKCU.open_subkey(r"Software\SoftCreatR\wspackager").ok()?;
    let dir: String = key.get_value("Location").ok()?;
    let cli = std::fs::canonicalize(PathBuf::from(dir).join("wspackager.exe")).ok()?;
    (cli == std::fs::canonicalize(env::current_exe().ok()?).ok()?).then_some(key)
}

pub fn automatic() -> bool {
    installation().and_then(|k| k.get_value::<u32, _>("AutoUpdate").ok()) == Some(1)
}

// The Explorer feature registers this identity and its icon for the current user.
const APP_ID: &str = "SoftCreatR.wspackager";

pub fn system32() -> io::Result<PathBuf> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer = [0; 32768];
    // SAFETY: the buffer contains exactly the number of writable UTF-16 units supplied.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}

enum Outcome<'a> {
    Success(Option<&'a str>),
    Failure(Option<&'a str>),
}

fn icon_uri(outcome: &Outcome<'_>) -> Option<HSTRING> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::UrlCreateFromPathW;

    let filename = match outcome {
        Outcome::Success(_) => "success.png",
        Outcome::Failure(_) => "error.png",
    };
    let path = env::current_exe().ok()?.with_file_name(filename);
    if !path.is_file() {
        return None;
    }
    let input: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut buffer = vec![0; 32768];
    let mut len = buffer.len() as u32;
    // SAFETY: input is NUL terminated. len is the capacity in writable UTF-16 units.
    let result = unsafe { UrlCreateFromPathW(input.as_ptr(), buffer.as_mut_ptr(), &mut len, 0) };
    HRESULT(result).ok().ok()?;
    Some(HSTRING::from_wide(&buffer[..len as usize]))
}

fn notification_content(
    title: &str,
    detail: &str,
    outcome: &Outcome<'_>,
) -> WindowsResult<XmlDocument> {
    let xml = XmlDocument::new()?;
    xml.LoadXml(h!(r#"<toast><visual><binding template="ToastGeneric"><text/><text/></binding></visual></toast>"#))?;
    let fields = xml.GetElementsByTagName(h!("text"))?;
    // Paths and errors can contain XML metacharacters. Insert them as text nodes.
    fields.Item(0)?.SetInnerText(&HSTRING::from(title))?;
    fields.Item(1)?.SetInnerText(&HSTRING::from(detail))?;
    let binding = xml.GetElementsByTagName(h!("binding"))?.Item(0)?;
    let (link, message) = match outcome {
        Outcome::Success(uri) => (uri, h!("Click to show the package in File Explorer")),
        Outcome::Failure(uri) => (uri, h!("Click to open the error log")),
    };
    if let Some(uri) = link {
        let root = xml.DocumentElement()?;
        root.SetAttribute(h!("activationType"), h!("protocol"))?;
        root.SetAttribute(h!("launch"), &HSTRING::from(*uri))?;
        let hint = xml.CreateElement(h!("text"))?;
        hint.SetAttribute(h!("placement"), h!("attribution"))?;
        hint.SetInnerText(message)?;
        binding.AppendChild(&hint)?;
    }
    if let Some(uri) = icon_uri(outcome) {
        let image = xml.CreateElement(h!("image"))?;
        image.SetAttribute(h!("placement"), h!("appLogoOverride"))?;
        image.SetAttribute(h!("src"), &uri)?;
        binding.AppendChild(&image)?;
    }
    Ok(xml)
}

fn expires_at() -> WindowsResult<IReference<DateTime>> {
    use windows_sys::Win32::{
        Foundation::FILETIME, System::SystemInformation::GetSystemTimeAsFileTime,
    };
    let mut now = FILETIME::default();
    // SAFETY: the OS writes a FILETIME to a valid, writable buffer.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    // Both Windows time formats count 100 ns ticks since 1601.
    let ticks = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
    PropertyValue::CreateDateTime(DateTime {
        UniversalTime: ticks + links::LIFETIME.as_secs() as i64 * 10_000_000,
    })?
    .cast()
}

fn notify(title: &str, detail: &str, outcome: Outcome<'_>) -> WindowsResult<()> {
    // SAFETY: this command owns the calling thread. All WinRT objects are released
    // inside the closure before balancing the successful initialization.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let result = (|| {
        let xml = notification_content(title, detail, &outcome)?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        if let Outcome::Success(Some(_)) | Outcome::Failure(Some(_)) = outcome {
            toast.SetExpirationTime(&expires_at()?)?;
        }
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
    })();
    // SAFETY: matches the successful RoInitialize on this thread, including S_FALSE.
    unsafe { RoUninitialize() };
    result
}

fn explorer(path: &str) -> io::Result<String> {
    let options = Options {
        source: path.into(),
        destination: path.into(),
        ..Options::default()
    };
    let result = run(&options);
    let feedback = match &result {
        Ok(build) => {
            crate::update::background();
            let path = build.result.path.to_string_lossy();
            let uri = links::ARCHIVE.save(&path);
            if let Err(failure) = &uri {
                let _ = writeln!(io::stderr(), "Cannot save the package location: {failure}");
            }
            notify(
                &format!("Package generated ({})", build.result.filesize),
                &path,
                Outcome::Success(uri.as_deref().ok()),
            )
        }
        Err(err) => {
            let uri = log::write(&options.source, err);
            if let Err(failure) = &uri {
                let _ = writeln!(io::stderr(), "Cannot save the build log: {failure}");
            }
            notify(
                "Could not build the WoltLab package",
                &err.to_string(),
                Outcome::Failure(uri.as_deref().ok()),
            )
        }
    };
    // Notification policy and Windows session availability must not change the build result.
    if let Err(err) = feedback {
        let _ = writeln!(io::stderr(), "Windows notification failed: {err}");
    }
    result.map(|_| String::new()).map_err(io::Error::other)
}

pub fn command(args: &[String]) -> Option<io::Result<String>> {
    let [cmd, value] = args else {
        return None;
    };
    let action = match cmd.as_str() {
        "--explorer-build" => explorer,
        "--open-log" => log::open,
        "--show-package" => links::show,
        _ => return None,
    };
    // SAFETY: shell actions run in a dedicated process and do not need a console.
    unsafe {
        FreeConsole();
    }
    links::cleanup();
    Some(action(value))
}
