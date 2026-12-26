#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(all(test, not(windows)))]
#[path = "platform/icons.rs"]
mod icons;
#[cfg(windows)]
mod platform;

#[cfg(windows)]
fn main() {
    platform::run::<false>();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Legion Panel requiere Windows 11 x64. Usa cargo test para verificar la lógica.");
    std::process::exit(1);
}
