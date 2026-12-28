//! `notchi.exe --do <acción>` y `--list-actions` (D186), el lado que manda:
//! comprueba la orden, la pasa al Notchi que ya está abierto y dice qué pasó
//! por la salida y con el código. Nunca arranca Notchi ni escribe nada en el
//! disco. Qué se puede pedir está en `notchi_core::command`.

use notchi_core::command::*;
use notchi_core::rules::Step;
use notchi_core::t;
use std::ffi::OsString;
use std::io::Write;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Console::{
    AttachConsole, GetStdHandle, WriteConsoleW, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};

/// El código de salida si los argumentos (con el exe delante) son una orden
/// de estas; `None` si no.
pub fn run(args: &[String]) -> Option<i32> {
    let request = request(args)?;
    use_language();
    let (code, text) = answer(request, |step| {
        // Un número: ni textos ni rutas entre los dos procesos.
        to_code(step).and_then(crate::addon::send_remote)
    });
    if !text.is_empty() {
        print(&text, code != EXIT_OK);
    }
    Some(code)
}

/// Lo que se contesta; `send` da la respuesta de Notchi, o `None` si no está.
fn answer(request: Request, send: impl FnOnce(&Step) -> Option<usize>) -> (i32, String) {
    let step = match request {
        Request::List => return (EXIT_OK, commands().join("\n")),
        Request::Do(Ok(step)) => step,
        Request::Do(Err(e)) => {
            let why = match e {
                CommandError::Unknown => t!("There is no such command. --list-actions shows them all."),
                CommandError::BadValue => t!("That value isn't valid. --list-actions shows the ones that are."),
                CommandError::NotFromOutside => t!("Notices, sounds and opening programs are left to rules."),
            };
            return (EXIT_BAD_COMMAND, why.to_string());
        }
    };
    match send(&step).map(|r| r as isize) {
        Some(REPLY_DONE) => (EXIT_OK, String::new()),
        Some(_) => (EXIT_NOT_DONE, t!("Notchi couldn't do it now.").to_string()),
        None => (EXIT_NOT_RUNNING, t!("Notchi isn't open.").to_string()),
    }
}

/// Los argumentos como texto. Lo que no lo sea lleva `\u{fffd}` y no coincide
/// con nada; `std::env::args` se caería (y sin consola nadie vería por qué).
pub fn lossy(args: impl Iterator<Item = OsString>) -> Vec<String> {
    args.map(|a| a.to_string_lossy().into_owned()).collect()
}

/// El idioma elegido en Notchi, leído sin tocar el archivo.
fn use_language() {
    let read = std::fs::read_to_string(crate::paths::settings_path()).ok();
    let v: serde_json::Value = read.and_then(|t| notchi_core::store::parse_json(&t).ok()).unwrap_or_default();
    let chosen = v.get("language_chosen").and_then(|b| b.as_bool()).unwrap_or(false);
    let lang = v.get("language").and_then(|l| l.as_str()).unwrap_or_default();
    // Sin mirar el aspecto de Rusty Files: aquí no se ha leído.
    crate::language::apply(chosen, lang, false);
}

/// Escribe en la salida que haya: la redirigida, o la consola desde la que
/// se lanzó (una app de ventanas nace sin ella).
fn print(text: &str, error: bool) {
    let which = if error { STD_ERROR_HANDLE } else { STD_OUTPUT_HANDLE };
    // SAFETY: llamadas Win32 sin punteros que vivan más que la llamada.
    unsafe {
        if GetStdHandle(which).is_ok_and(|h| !h.is_invalid() && h != HANDLE::default()) {
            let line = format!("{text}\n");
            let _ = if error {
                std::io::stderr().write_all(line.as_bytes())
            } else {
                std::io::stdout().write_all(line.as_bytes())
            };
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return;
        }
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        let none = FILE_FLAGS_AND_ATTRIBUTES(0);
        if let Ok(out) = CreateFileW(w!("CONOUT$"), access, FILE_SHARE_WRITE, None, OPEN_EXISTING, none, None) {
            // El intérprete ya enseñó su línea: se empieza en otra.
            let wide: Vec<u16> = format!("\r\n{}\r\n", text.replace('\n', "\r\n")).encode_utf16().collect();
            let _ = WriteConsoleW(out, &wide, None, None);
            let _ = CloseHandle(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &[&str], reply: Option<usize>) -> (i32, String, bool) {
        let args: Vec<String> = std::iter::once("notchi.exe")
            .chain(line.iter().copied())
            .map(String::from)
            .collect();
        let mut sent = false;
        let (code, text) = answer(request(&args).expect("es una orden"), |_| {
            sent = true;
            reply
        });
        (code, text, sent)
    }

    #[test]
    fn an_argument_that_is_not_text_is_an_unknown_command_and_not_a_crash() {
        use std::os::windows::ffi::OsStringExt;
        let broken = std::ffi::OsString::from_wide(&[0x70, 0xd800, 0x71]);
        let args = lossy(["notchi.exe".into(), "--do".into(), broken].into_iter());
        assert_eq!(args[2], "p\u{fffd}q");
        let (code, _) = answer(request(&args).unwrap(), |_| panic!("no se manda"));
        assert_eq!(code, EXIT_BAD_COMMAND);
    }

    #[test]
    fn with_notchi_closed_the_command_says_so_and_starts_nothing() {
        let (code, text, sent) = ask(&["--do", "pomodoro.toggle"], None);
        assert_eq!((code, sent), (EXIT_NOT_RUNNING, true));
        assert!(!text.is_empty());
    }

    #[test]
    fn a_path_or_a_strange_value_is_never_sent() {
        for bad in [
            &["--do", r"open=C:\Windows\System32\where.exe"][..],
            &["--do", r"C:\Windows\System32\where.exe"],
            &["--do", "water.add=999999999"],
            &["--do", "page=../x"],
            &["--do", "pomodoro.toggle", "C:\\a.exe"],
            &["--do"],
        ] {
            let (code, text, sent) = ask(bad, Some(1));
            assert_eq!((code, sent), (EXIT_BAD_COMMAND, false), "{bad:?}");
            assert!(!text.is_empty());
        }
    }

    #[test]
    fn the_answer_of_notchi_is_the_exit_code() {
        assert_eq!(ask(&["--do", "dnd=on"], Some(1)), (EXIT_OK, String::new(), true));
        assert_eq!(ask(&["--do", "dnd=on"], Some(2)).0, EXIT_NOT_DONE);
        // Un Notchi de antes no conoce la orden y contesta 0.
        assert_eq!(ask(&["--do", "dnd=on"], Some(0)).0, EXIT_NOT_DONE);
    }

    #[test]
    fn the_list_has_one_command_per_line() {
        let (code, text, sent) = ask(&["--list-actions"], None);
        assert_eq!((code, sent), (EXIT_OK, false));
        assert_eq!(text.lines().count(), commands().len());
    }

    #[test]
    fn other_arguments_are_not_commands() {
        for args in [&["notchi.exe"][..], &["notchi.exe", "--settings"], &["notchi.exe", "--quit"]] {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            assert_eq!(request(&args), None);
        }
    }
}
