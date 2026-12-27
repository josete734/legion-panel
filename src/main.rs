#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(all(test, not(windows)))]
#[path = "platform/icons.rs"]
mod icons;
#[cfg(windows)]
mod platform;
#[cfg(any(test, windows))]
mod recovery;

#[cfg(windows)]
fn main() {
    let mode = std::env::args_os().nth(1);
    let child = mode.as_deref() == Some(std::ffi::OsStr::new("--panel-escritorio"));
    // Drop the normal panel's mutex, windows and hotkey before rehearsing.
    if mode.as_deref() == Some(std::ffi::OsStr::new("--escritorio"))
        || platform::run::<false>(child) && !child
    {
        recovery::windows::run();
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Legion Panel requiere Windows 11 x64. Usa cargo test para verificar la lógica.");
    std::process::exit(1);
}
