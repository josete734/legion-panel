#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod platform;

#[cfg(windows)]
fn main() {
    platform::run::<true>(false);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Práctica requiere Windows 11 x64. Usa cargo test para verificar la lógica.");
    std::process::exit(1);
}
