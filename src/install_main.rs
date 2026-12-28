//! Setup is a separate, optional per-user download. Nothing in the portable
//! panel can install it, select a directory, or silently confirm a change.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use legion_panel::{
        desktop,
        distribution::sha256,
        installer::{Bundle, Mode, VERSION, mode},
    };
    #[cfg(bundled_setup)]
    let bytes = include_bytes!(env!("LEGION_SETUP_PAYLOAD")).as_slice();
    #[cfg(not(bundled_setup))]
    let bytes = &[][..];
    let Some(command) = mode(std::env::args_os().skip(1)) else {
        return 64.into();
    };
    if !desktop::allowed() {
        return 10.into();
    }
    let payload = Bundle::parse(bytes, VERSION, sha256);
    if command == Mode::Verify {
        return if payload.is_some() && desktop::allowed() {
            0.into()
        } else {
            3.into()
        };
    }
    if !legion_panel::rescue::windows::active_desktop() {
        return 10.into();
    }
    ui::run(payload).into()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("El instalador empaquetado requiere Windows 11 x64.");
    std::process::exit(1);
}

#[cfg(windows)]
mod ui {
    use legion_panel::{
        desktop,
        input::{Action, Input, read_pad},
        installer::{Bundle, Choice, State, VERSION, windows::Setup},
        rescue::windows as rescue,
    };
    use std::{
        cell::RefCell,
        ptr::{null, null_mut},
    };
    use windows_sys::{
        Win32::{
            Foundation::HWND,
            System::SystemInformation::GetTickCount64,
            UI::{
                Controls::*,
                Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled},
                WindowsAndMessaging::*,
            },
        },
        core::w,
    };

    const FIRST: i32 = 101;
    thread_local! { static GAMEPAD: RefCell<Option<Pad>>=const{RefCell::new(None)}; }

    struct Pad {
        dialog: HWND,
        choices: usize,
        timer: usize,
        input: Input,
        focus: HWND,
        check: u64,
        scan: u64,
    }

    fn activation(action: Action, focused: i32, choices: usize) -> Option<i32> {
        let close = if choices == 0 { IDOK } else { IDCANCEL };
        match action {
            Action::Back => Some(close),
            Action::Confirm if focused == close => Some(close),
            Action::Confirm if (FIRST..FIRST + choices as i32).contains(&focused) => Some(focused),
            _ => None,
        }
    }

    #[test]
    fn only_a_focused_visible_choice_or_the_close_button_can_fire() {
        for choices in 0..=3 {
            let close = if choices == 0 { IDOK } else { IDCANCEL };
            for id in -1..=FIRST + 4 {
                let expected = id == close || (FIRST..FIRST + choices as i32).contains(&id);
                assert_eq!(
                    activation(Action::Confirm, id, choices),
                    expected.then_some(id)
                );
                assert_eq!(activation(Action::Back, id, choices), Some(close));
                assert_eq!(activation(Action::Right, id, choices), None);
            }
        }
    }

    /// The small dialog pump uses the same neutral/release rules as the
    /// panel. Only dispatch to a button in this foreground task dialog,
    /// never to the OS input queue or to another window.
    unsafe extern "system" fn tick(_: HWND, _: u32, id: usize, _: u32) {
        let Some((hwnd, action, focus, choices)) = GAMEPAD.with_borrow_mut(|state| {
            let pad = state.as_mut()?;
            if pad.timer != id {
                return None;
            }
            // SAFETY: queried handles are borrowed, and the callback and
            // dialog run on one thread. Never send messages in this borrow.
            let (time, front, focus) =
                unsafe { (GetTickCount64(), GetForegroundWindow(), GetFocus()) };
            if front != pad.dialog || pad.focus != focus {
                pad.focus = focus;
                pad.input.reset();
                pad.check = 0;
                pad.scan = 0;
                return None;
            }
            if time >= pad.check {
                if !desktop::allowed() || !rescue::active_desktop() {
                    return Some((front, Action::Back, focus, pad.choices));
                }
                pad.check = time + 350;
            }
            if pad.input.slot().is_none() && time < pad.scan {
                return None;
            }
            let pads = read_pad(pad.input.slot());
            if pads.iter().all(Option::is_none) {
                pad.scan = time + 450;
            }
            Some((front, pad.input.poll(time, pads)?, focus, pad.choices))
        }) else {
            return;
        };
        // SAFETY: a synchronous activation may destroy the dialog, so no
        // state borrow is kept across it. No focus change can confirm an item.
        unsafe {
            if GetForegroundWindow() != hwnd || GetFocus() != focus {
                return;
            }
            match action {
                Action::Back | Action::Confirm => {
                    if let Some(button) = activation(action, GetDlgCtrlID(focus), choices)
                        && (action == Action::Back
                            || (IsChild(hwnd, focus) != 0
                                && GetDlgItem(hwnd, button) == focus
                                && IsWindowVisible(focus) != 0
                                && IsWindowEnabled(focus) != 0))
                    {
                        SendMessageW(hwnd, TDM_CLICK_BUTTON as u32, button as usize, 0);
                    }
                }
                Action::Up | Action::Down | Action::Left | Action::Right => {
                    let prev = matches!(action, Action::Up | Action::Left);
                    SendMessageW(hwnd, WM_NEXTDLGCTL, prev as usize, 0);
                }
                _ => {}
            }
        }
    }

    unsafe extern "system" fn events(
        hwnd: HWND,
        message: u32,
        _: usize,
        _: isize,
        data: isize,
    ) -> i32 {
        match message as i32 {
            TDN_CREATED => {
                // SAFETY: no HWND timer id collision. It is torn down on
                // TDN_DESTROYED, with a second cleanup on function return.
                let timer = unsafe { SetTimer(null_mut(), 0, 16, Some(tick)) };
                if timer != 0 {
                    GAMEPAD.set(Some(Pad {
                        dialog: hwnd,
                        choices: data as usize,
                        timer,
                        input: Input::default(),
                        focus: null_mut(),
                        check: 0,
                        scan: 0,
                    }));
                }
            }
            TDN_DESTROYED => stop(),
            _ => {}
        }
        0
    }

    fn stop() {
        if let Some(pad) = GAMEPAD.take() {
            // SAFETY: the dialog owns this thread timer.
            unsafe {
                KillTimer(null_mut(), pad.timer);
            }
        }
    }

    fn dialog(title: &str, body: &str, choices: &[String]) -> Result<Option<usize>, &'static str> {
        if !desktop::allowed() || !rescue::active_desktop() {
            return Ok(None);
        }
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let (heading, content) = (wide(title), wide(body));
        let labels: Vec<_> = choices.iter().map(|s| wide(s)).collect();
        let buttons: Vec<_> = labels
            .iter()
            .enumerate()
            .map(|(i, b)| TASKDIALOG_BUTTON {
                nButtonID: FIRST + i as i32,
                pszButtonText: b.as_ptr(),
            })
            .collect();
        let config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_COMMAND_LINKS,
            dwCommonButtons: if choices.is_empty() {
                TDCBF_OK_BUTTON
            } else {
                TDCBF_CANCEL_BUTTON
            },
            pszWindowTitle: w!("Legion Panel · Instalación"),
            pszMainInstruction: heading.as_ptr(),
            pszContent: content.as_ptr(),
            cButtons: buttons.len() as u32,
            pButtons: if buttons.is_empty() {
                null()
            } else {
                buttons.as_ptr()
            },
            nDefaultButton: if choices.is_empty() { IDOK } else { IDCANCEL },
            pszFooter: w!("Cruceta para moverte    ·    A para elegir    ·    B para cerrar"),
            pfCallback: Some(events),
            lpCallbackData: choices.len() as isize,
            cxWidth: 305,
            ..Default::default()
        };
        let mut button = 0;
        // SAFETY: the blocking dialog borrows text and button buffers until return.
        let hr = unsafe { TaskDialogIndirect(&config, &mut button, null_mut(), null_mut()) };
        stop();
        if hr < 0 {
            return Err("Windows no pudo abrir el instalador.");
        }
        Ok((FIRST..FIRST + choices.len() as i32)
            .contains(&button)
            .then(|| (button - FIRST) as usize))
    }

    fn label(choice: Choice, state: &State) -> String {
        match choice {
            Choice::Install if state.active.is_some() => format!(
                "Instalar {VERSION} y usarla en Inicio\nConserva la versión actual para poder volver."
            ),
            Choice::Install => format!(
                "Instalar {VERSION} para mí\nAñade Legion Panel al menú Inicio de esta cuenta."
            ),
            Choice::Activate => {
                format!("Usar {VERSION} en Inicio\nEsta copia ya está instalada y verificada.")
            }
            Choice::Open => {
                "Abrir el asistente\nComprueba el equipo o repasa las pruebas pendientes.".into()
            }
            Choice::Revert => format!(
                "Volver a {}\nConserva también la {VERSION}.",
                state.prior.as_ref().map_or("", |r| &r.number)
            ),
            Choice::Remove => format!("Desinstalar {VERSION}…\nRevisa primero qué se va a quitar."),
        }
    }

    fn ask(payload: &Bundle<'_>) -> Result<(), &'static str> {
        let setup = Setup::begin(payload)?;
        let state = setup.state();
        let current = state.active.as_ref().map_or_else(
            || "Aún no hay un acceso en Inicio.".to_string(),
            |r| format!("El menú Inicio abre ahora la {}.", r.number),
        );
        let body = format!(
            "{current}\n\n{}  ·  {:.1} MB\n\nSe mantienen Explorer y tus preferencias. Nada se añade al inicio de sesión. Guarda este instalador para cambiar de versión o retirarla.",
            setup.destination().display(),
            payload.size() as f64 / 1_000_000.
        );
        let choices = state.choices();
        let labels: Vec<_> = choices.iter().map(|&c| label(c, state)).collect();
        let Some(i) = dialog(&format!("Legion Panel {VERSION}"), &body, &labels)? else {
            return Ok(());
        };
        let choice = choices[i];
        if choice == Choice::Remove {
            let effect = if !state.selected() {
                "El menú Inicio no cambia.".to_owned()
            } else if let Some(other) = state.after_removal() {
                format!("El menú Inicio volverá a abrir la {}.", other.number)
            } else {
                "Se quitará su acceso del menú Inicio.".to_owned()
            };
            let body = format!(
                "Se eliminará solo esta carpeta verificada.\n{}\n\n{effect}\n\nSe conservan las copias portátiles, tus preferencias y el vínculo de Neo.",
                setup.destination().display()
            );
            if dialog(
                &format!("¿Desinstalar la {VERSION}?"),
                &body,
                &["Desinstalar esta versión".into()],
            )? != Some(0)
            {
                return Ok(());
            }
        }
        setup.commit(choice)?;
        match choice {
            Choice::Open => {}
            Choice::Remove => {
                dialog(
                    "Versión retirada",
                    "Las preferencias y el vínculo de Neo se conservan en tu cuenta.",
                    &[],
                )?;
            }
            Choice::Revert => {
                dialog(
                    "Versión anterior recuperada",
                    "Ábrela desde el menú Inicio. Puedes volver a cambiarla con este instalador.",
                    &[],
                )?;
            }
            Choice::Install | Choice::Activate => {
                if dialog(
                    "Legion Panel está listo",
                    "También puedes abrirlo después desde Inicio. El asistente está en Preferencias.",
                    &["Abrir el asistente".into()],
                )? == Some(0)
                {
                    Setup::begin(payload)?.commit(Choice::Open)?;
                }
            }
        }
        Ok(())
    }

    pub fn run(payload: Option<Bundle<'_>>) -> u8 {
        let result = payload.as_ref()
            .ok_or("Faltan datos o los archivos del instalador no coinciden. Verifica la copia original.")
            .and_then(ask);
        if let Err(message) = result {
            if rescue::active_desktop()
                && desktop::allowed()
                && dialog("Revisa la instalación", message, &[]).is_err()
                && rescue::active_desktop()
                && desktop::allowed()
            {
                let text: Vec<_> = message.encode_utf16().chain([0]).collect();
                // SAFETY: both UTF-16 buffers live until the message box returns.
                unsafe {
                    MessageBoxW(
                        null_mut(),
                        text.as_ptr(),
                        w!("Legion Panel · Instalación"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
            return 1;
        }
        0
    }
}
