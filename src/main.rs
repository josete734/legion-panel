#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(all(test, not(windows)))]
#[path = "platform/icons.rs"]
mod icons;
#[cfg(windows)]
mod platform;

#[cfg(windows)]
fn main() {
    use legion_panel::rescue::{
        self, Outcome,
        windows::{
            FAILURE, Guardian, LAUNCHER, inspect, interactive, permitted, recovery_permitted,
            restore, supervisor_ready,
        },
    };
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    if !interactive() || !legion_panel::desktop::allowed() {
        return;
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--panel-escritorio")) {
        let Some(owner) = args
            .next()
            .and_then(|s| s.to_str()?.parse().ok())
            .and_then(Guardian::attach)
        else {
            return platform::warn("Para probar el escritorio abre Escritorio.exe.");
        };
        if !permitted() {
            return;
        }
        platform::run::<false>(Some(&owner));
        if !owner.alive()
            && supervisor_ready()
            && recovery_permitted()
            && rescue::ensure(inspect, restore) == Outcome::Unverified
        {
            platform::warn(FAILURE);
        }
        return;
    }
    // Drop the normal panel's mutex, windows and hotkey before rehearsing.
    if mode.as_deref() == Some(std::ffi::OsStr::new("--escritorio")) || platform::run::<false>(None)
    {
        if !permitted() {
            return platform::warn("Cierra Cometa y abre el ensayo sin permisos de administrador.");
        }
        if std::env::current_exe()
            .and_then(|path| std::process::Command::new(path.with_file_name(LAUNCHER)).spawn())
            .is_err()
        {
            platform::warn("No se pudo abrir Escritorio.exe. Comprueba los archivos del paquete.");
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Legion Panel requiere Windows 11 x64. Usa cargo test para verificar la lógica.");
    std::process::exit(1);
}
