use ::windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{ToastNotification, ToastNotificationManager},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::{HSTRING, Result as WindowsResult, h},
};
use std::{env, io, path::PathBuf};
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

fn notification_content(title: &str, detail: &str) -> WindowsResult<XmlDocument> {
    let xml = XmlDocument::new()?;
    xml.LoadXml(h!(r#"<toast><visual><binding template="ToastGeneric"><text/><text/></binding></visual></toast>"#))?;
    let fields = xml.GetElementsByTagName(h!("text"))?;
    // Paths and errors can contain XML metacharacters. Insert them as text nodes.
    fields.Item(0)?.SetInnerText(&HSTRING::from(title))?;
    fields.Item(1)?.SetInnerText(&HSTRING::from(detail))?;
    Ok(xml)
}

fn notify(title: &str, detail: &str) -> WindowsResult<()> {
    // SAFETY: this command owns the calling thread. All WinRT objects are released
    // inside the closure before balancing the successful initialization.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let result = (|| {
        let xml = notification_content(title, detail)?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
    })();
    // SAFETY: matches the successful RoInitialize on this thread, including S_FALSE.
    unsafe { RoUninitialize() };
    result
}

fn explorer(path: &str) -> io::Result<String> {
    // SAFETY: this process was started by the Explorer verb and needs no console.
    unsafe {
        FreeConsole();
    }
    let options = Options {
        source: path.into(),
        destination: path.into(),
        ..Options::default()
    };
    let result = run(&options);
    let feedback = match &result {
        Ok(build) => {
            crate::update::background();
            notify(
                &format!("Package generated ({})", build.result.filesize),
                &build.result.path.to_string_lossy(),
            )
        }
        Err(err) => notify("Could not build the WoltLab package", &err.to_string()),
    };
    // Notification policy and Windows session availability must not change the build result.
    if let Err(err) = feedback {
        eprintln!("Windows notification failed: {err}");
    }
    result.map(|_| String::new()).map_err(io::Error::other)
}

pub fn command(args: &[String]) -> Option<io::Result<String>> {
    match args {
        [cmd, dir] if cmd == "--explorer-build" => Some(explorer(dir)),
        _ => None,
    }
}
