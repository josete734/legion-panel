//! A last resort kept outside the panel's directory. It only ever starts
//! the system Explorer, once, in the current user's input desktop.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(test, windows))]
mod manual {
    use legion_panel::rescue::{self, Desktop, Outcome};
    use std::ffi::OsString;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Mode {
        Ask,
        Check,
    }

    pub fn mode(mut args: impl Iterator<Item = OsString>) -> Option<Mode> {
        match args.next() {
            None => Some(Mode::Ask),
            Some(arg) if arg == "--comprobar" && args.next().is_none() => Some(Mode::Check),
            _ => None,
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[repr(u8)]
    pub enum Status {
        Ready = 0,
        Blocked = 10,
        PanelOpen = 11,
        Absent = 12,
        Partial = 13,
        Cancelled = 17,
    }

    pub fn run(
        mode: Mode,
        allowed: impl Fn() -> bool,
        idle: impl Fn() -> bool,
        inspect: impl Fn() -> Desktop,
        ask: impl FnOnce() -> bool,
        restore: impl FnOnce() -> bool,
    ) -> Status {
        let blocked = || {
            if !allowed() {
                Some(Status::Blocked)
            } else if !idle() {
                Some(Status::PanelOpen)
            } else {
                None
            }
        };
        if let Some(reason) = blocked() {
            return reason;
        }
        let first = inspect();
        if let Some(reason) = blocked() {
            return reason;
        }
        match first {
            Desktop::Ready => return Status::Ready,
            Desktop::Partial => return Status::Partial,
            Desktop::Absent if mode == Mode::Check => return Status::Absent,
            Desktop::Absent if !ask() => return Status::Cancelled,
            Desktop::Absent => (),
        }
        // The confirmation may have been open for minutes. Repeat every
        // check from scratch, including the absence of the panel itself.
        let outcome = rescue::ensure(
            || {
                if blocked().is_none() {
                    inspect()
                } else {
                    Desktop::Partial
                }
            },
            || blocked().is_none() && restore(),
        );
        blocked().unwrap_or(match outcome {
            Outcome::Unchanged | Outcome::Restored => Status::Ready,
            Outcome::Unverified => Status::Partial,
        })
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use legion_panel::rescue::windows::{
        PANEL_CLASS, inspect_stable, recovery_permitted, restore_manually,
    };
    use manual::{Mode, Status};
    use std::ptr::{null, null_mut};
    use windows_sys::{Win32::UI::WindowsAndMessaging::*, core::w};

    let Some(mode) = manual::mode(std::env::args_os().skip(1)) else {
        return 64.into();
    };
    let idle = || {
        [
            PANEL_CLASS,
            w!("LegionPanel.Home.v1"),
            w!("LegionPanel.Strip.v1"),
        ]
        .into_iter()
        .all(|class| unsafe { FindWindowW(class, null()).is_null() })
    };
    let dialog = |message, style| unsafe {
        MessageBoxW(
            null_mut(),
            message,
            w!("Rescate de Windows · Legion Panel"),
            style | MB_SETFOREGROUND,
        )
    };
    let status = manual::run(
        mode,
        recovery_permitted,
        idle,
        inspect_stable,
        || {
            dialog(
                w!(
                    "Faltan el escritorio y la barra de Windows.\n\n¿Abrir Explorer una vez en esta sesión? Se conservará la configuración de inicio."
                ),
                MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) == IDOK
        },
        || restore_manually(idle),
    );
    if mode == Mode::Ask && recovery_permitted() {
        match status {
            Status::Ready => {
                dialog(
                    w!(
                        "Explorer responde. Comprueba Inicio, la barra y una carpeta. El próximo inicio de sesión conserva su configuración."
                    ),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            Status::PanelOpen => {
                dialog(
                    w!(
                        "Cierra primero Legion Panel. Si estás en el ensayo, pulsa Ctrl + Mayús + F11."
                    ),
                    MB_OK | MB_ICONWARNING,
                );
            }
            Status::Partial => {
                dialog(
                    w!(
                        "No se pudo verificar Explorer. Espera a que termine de iniciar. Si sigue fallando, usa la cuenta de recuperación o el punto de control de la máquina virtual."
                    ),
                    MB_OK | MB_ICONWARNING,
                );
            }
            _ => (),
        }
    }
    (status as u8).into()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("El rescate requiere Windows 11 x64.");
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::manual::*;
    use legion_panel::rescue::Desktop;
    use std::cell::Cell;

    #[test]
    fn no_arguments_can_force_explorer_or_select_a_different_program() {
        let parse = |args: &[&str]| mode(args.iter().map(Into::into));
        assert_eq!(parse(&[]), Some(Mode::Ask));
        assert_eq!(parse(&["--comprobar"]), Some(Mode::Check));
        for invalid in [&["--recuperar"][..], &["cmd.exe"], &["--comprobar", "a"]] {
            assert_eq!(parse(invalid), None);
        }
    }

    #[test]
    fn a_partial_desktop_an_active_panel_or_a_read_only_check_never_prompts() {
        for (allowed, idle, sample, status) in [
            (true, true, Desktop::Ready, Status::Ready),
            (true, true, Desktop::Partial, Status::Partial),
            (true, false, Desktop::Absent, Status::PanelOpen),
            (false, true, Desktop::Absent, Status::Blocked),
            (true, true, Desktop::Absent, Status::Absent),
        ] {
            let mode = if status == Status::Absent {
                Mode::Check
            } else {
                Mode::Ask
            };
            assert_eq!(
                run(
                    mode,
                    || allowed,
                    || idle,
                    || sample,
                    || panic!(),
                    || panic!()
                ),
                status
            );
        }
    }

    #[test]
    fn confirmation_never_overrides_an_unlock_a_panel_or_an_explorer_restart() {
        for (confirm, allowed, idle, sample, status) in [
            (false, true, true, Desktop::Absent, Status::Cancelled),
            (true, false, true, Desktop::Absent, Status::Blocked),
            (true, true, false, Desktop::Absent, Status::PanelOpen),
            (true, true, true, Desktop::Ready, Status::Ready),
            (true, true, true, Desktop::Partial, Status::Partial),
        ] {
            let asked = Cell::new(false);
            assert_eq!(
                run(
                    Mode::Ask,
                    || !asked.get() || allowed,
                    || !asked.get() || idle,
                    || if asked.get() { sample } else { Desktop::Absent },
                    || {
                        asked.set(true);
                        confirm
                    },
                    || panic!(),
                ),
                status
            );
            assert!(asked.get());
        }
    }

    #[test]
    fn a_single_launch_requires_a_verified_result() {
        for (after, status) in [
            (Desktop::Ready, Status::Ready),
            (Desktop::Partial, Status::Partial),
            (Desktop::Absent, Status::Partial),
        ] {
            let launched = Cell::new(false);
            let result = run(
                Mode::Ask,
                || true,
                || true,
                || {
                    if launched.get() {
                        after
                    } else {
                        Desktop::Absent
                    }
                },
                || true,
                || !launched.replace(true),
            );
            assert_eq!(result, status);
            assert!(launched.get());
        }
    }
}
