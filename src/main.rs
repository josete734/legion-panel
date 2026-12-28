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
            FAILURE, Guardian, LAUNCHER, inspect_stable, interactive, may_restore, permitted,
            restore, supervisor_ready,
        },
    };
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    // Machine-readable provisioning over redirected pipes, never a UI
    // launch. Reject even misspelled Neo commands without opening a window.
    if let Some(flag) = mode.as_deref().and_then(|s| s.to_str())
        && flag.starts_with("--neo-")
    {
        std::process::exit(if args.next().is_none() {
            legion_panel::neo_link::command(flag)
        } else {
            2
        });
    }
    if !interactive() || !legion_panel::desktop::allowed() {
        return;
    }
    let first_run = match legion_panel::onboarding::windows::first_run() {
        Ok(welcome) => welcome,
        Err(problem) => {
            if legion_panel::rescue::windows::active_desktop() && legion_panel::desktop::allowed() {
                platform::warn(problem);
            }
            return;
        }
    };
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
        platform::run::<false>(Some(&owner), false);
        if !owner.alive()
            && supervisor_ready()
            && may_restore()
            && rescue::ensure(inspect_stable, restore) == Outcome::Unverified
        {
            platform::warn(FAILURE);
        }
        return;
    }
    // Drop the normal panel's mutex, windows and hotkey before rehearsing.
    let setup = mode.as_deref() == Some(std::ffi::OsStr::new("--configurar"));
    if setup && args.next().is_some() {
        return;
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--escritorio"))
        || platform::run::<false>(None, setup || first_run)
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
