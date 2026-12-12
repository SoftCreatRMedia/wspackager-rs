#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod fonts;
#[cfg(windows)]
mod wizard;

#[cfg(windows)]
fn main() {
    std::process::exit(wizard::run());
}

#[cfg(not(windows))]
fn main() {
    panic!("Windows setup requires a Windows target");
}
