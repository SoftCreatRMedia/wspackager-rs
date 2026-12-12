use std::{env, io, path::PathBuf};
use windows_sys::Win32::{
    System::Console::FreeConsole,
    UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW},
};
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
    let (text, icon) = match &result {
        Ok(build) => {
            crate::update::background();
            (
                format!(
                    "Package generated ({})\n\n{}",
                    build.result.filesize,
                    build.result.path.display()
                ),
                MB_ICONINFORMATION,
            )
        }
        Err(err) => (
            format!("Could not build the WoltLab package.\n\n{err}"),
            MB_ICONERROR,
        ),
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    // SAFETY: both UTF-16 buffers are NUL-terminated and live throughout the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(&text).as_ptr(),
            wide("WoltLab Suite Packager").as_ptr(),
            MB_OK | icon,
        );
    }
    result.map(|_| String::new()).map_err(io::Error::other)
}

pub fn command(args: &[String]) -> Option<io::Result<String>> {
    match args {
        [cmd, dir] if cmd == "--explorer-build" => Some(explorer(dir)),
        _ => None,
    }
}
