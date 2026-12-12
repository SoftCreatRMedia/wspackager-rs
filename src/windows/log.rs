use super::links::LOG;
use std::{
    env, io,
    path::Path,
    process::{Command, Stdio},
};
use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetSystemTime};
use wspackager::Error;

fn timestamp() -> String {
    let mut now = SYSTEMTIME::default();
    // SAFETY: GetSystemTime initializes the supplied writable SYSTEMTIME.
    unsafe { GetSystemTime(&mut now) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

fn report(source: &Path, error: &Error) -> String {
    let mut report = format!(
        "WoltLab Suite Packager {} ({})\n{}\n\nSource folder\n{}\n\n{} [{}]\n{}\n",
        crate::VERSION,
        env::consts::ARCH,
        timestamp(),
        source.display(),
        error.name,
        error.code.as_deref().unwrap_or("UNKNOWN"),
        error.message
    );
    if !error.meta.is_null() {
        report.push_str(&format!("\nDetails\n{:#}\n", error.meta));
    }
    report
}

pub fn write(source: &Path, error: &Error) -> io::Result<String> {
    LOG.save(&report(source, error))
}

pub fn open(uri: &str) -> io::Result<String> {
    let path = LOG.resolve(uri)?;
    Command::new(super::system32()?.join("notepad.exe"))
        .arg(path)
        // Explorer launches a detached process. Notepad must not inherit invalid
        // console handles or hold open the caller's redirected streams.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_log_keeps_the_source_and_full_message() {
        let err = Error::from(io::Error::other("one\ntwo"));
        let text = report(Path::new("One & Two"), &err);
        assert!(text.contains("One & Two") && text.contains("one\ntwo"));
    }
}
