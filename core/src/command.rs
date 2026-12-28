//! Las órdenes desde fuera (plan de Configuración, 6.14, decisión 13; D186):
//! `notchi.exe --do <acción>` y `--list-actions`. Entre el proceso que la
//! manda y el Notchi abierto viaja solo un número, que aquí se escribe y se
//! lee: ni textos ni rutas. Puro.

use crate::actions::{Action, Source, SIMPLE};
use crate::profiles::Profile;
use crate::rules::{Step, SKINS, SWITCHES, WATER_RANGE};
use crate::settings::PAGE_KEYS;

/// La orden de una acción, en los 8 bits bajos del `wParam` de
/// `WM_APP_REMOTE`, junto a las de `addon::Remote` y `addon::SECTION_CODE`:
/// encima, 8 bits con la clase y 16 con el valor.
pub const COMMAND_CODE: usize = 6;

/// Los códigos de salida de `--do`.
pub const EXIT_OK: i32 = 0;
pub const EXIT_NOT_RUNNING: i32 = 1;
pub const EXIT_BAD_COMMAND: i32 = 2;
pub const EXIT_NOT_DONE: i32 = 3;

/// Lo que contesta la ventana: 0 es lo que da un Notchi que no conoce estas
/// órdenes.
pub const REPLY_DONE: isize = 1;
pub const REPLY_REFUSED: isize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// No está en la lista.
    Unknown,
    /// Existe, pero no con ese valor.
    BadValue,
    /// Avisar, sonar y abrir son solo de las reglas: por la línea de órdenes
    /// no llega ni un texto ni una ruta.
    NotFromOutside,
}

/// Lo que se pide con estos argumentos, si es una orden de estas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    List,
    Do(Result<Step, CommandError>),
}

pub fn request(args: &[String]) -> Option<Request> {
    let rest = args.get(1..)?;
    if rest.iter().any(|a| a == "--list-actions") {
        return Some(Request::List);
    }
    let i = rest.iter().position(|a| a == "--do")?;
    Some(Request::Do(match &rest[i + 1..] {
        [one] => parse(one),
        _ => Err(CommandError::Unknown),
    }))
}

/// La orden de un nombre de la lista, con su valor acotado.
pub fn parse(s: &str) -> Result<Step, CommandError> {
    if let Some((k, _)) = s.split_once('=') {
        return match k {
            "open" | "notice" | "sound" => Err(CommandError::NotFromOutside),
            "page" | "water.add" | "dnd" | "profile" | "skin" | "on" | "off" => Step::from_name(s).ok_or(CommandError::BadValue),
            _ => Err(CommandError::Unknown),
        };
    }
    SIMPLE[1..]
        .iter()
        .find(|(a, name)| *name == s && a.allowed_from(Source::Command))
        .map(|(a, _)| Step::Do(*a))
        .ok_or(CommandError::Unknown)
}

/// El número de una orden; `None` si desde fuera no se puede pedir.
pub fn to_code(step: &Step) -> Option<usize> {
    let (kind, value) = match step {
        Step::Do(Action::Page(i)) => (2, *i as usize),
        Step::Do(a) => (1, SIMPLE.iter().position(|x| x.0 == *a).filter(|i| *i > 0)?),
        Step::Water(ml) => (3, *ml as usize),
        Step::Alerts(on) => (4, *on as usize),
        Step::Profile(p) => (5, Profile::ALL.iter().position(|x| x == p)?),
        Step::Skin(s) => (6, SKINS.iter().position(|(_, x)| x == s)?),
        Step::Switch(i, on) => (7, *i as usize * 2 + *on as usize),
        Step::Notice(_) | Step::Sound(_) | Step::Open(_) => return None,
    };
    Some(COMMAND_CODE | kind << 8 | value << 16)
}

/// La orden de un número, que puede venir de cualquier programa del usuario.
pub fn from_code(code: usize) -> Option<Step> {
    if code & 0xff != COMMAND_CODE {
        return None;
    }
    let value = code >> 16;
    let step = match code >> 8 & 0xff {
        1 => SIMPLE.get(value).filter(|a| a.0 != Action::Nothing).map(|a| Step::Do(a.0)),
        2 => (value < PAGE_KEYS.len()).then_some(Step::Do(Action::Page(value as u8))),
        3 => u32::try_from(value).ok().map(Step::Water).filter(Step::valid),
        4 => (value < 2).then_some(Step::Alerts(value == 1)),
        5 => Profile::ALL.get(value).map(|p| Step::Profile(*p)),
        6 => SKINS.get(value).map(|(_, s)| Step::Skin(*s)),
        7 => (value / 2 < SWITCHES.len()).then_some(Step::Switch((value / 2) as u8, value % 2 == 1)),
        _ => None,
    };
    step.filter(|s| !matches!(s, Step::Do(a) if !a.allowed_from(Source::Command)))
}

/// Lo que enseñan `--list-actions` y Configuración, una orden por línea.
pub fn commands() -> Vec<String> {
    let mut out: Vec<String> = SIMPLE[1..].iter().map(|a| a.1.to_string()).collect();
    out.push(format!("water.add=<{}-{}>", WATER_RANGE.0, WATER_RANGE.1));
    out.extend(PAGE_KEYS.iter().map(|k| format!("page={k}")));
    out.extend(["dnd=on".to_string(), "dnd=off".to_string()]);
    out.extend(Profile::ALL.iter().map(|p| format!("profile={}", p.key())));
    out.extend(SKINS.iter().map(|(n, _)| format!("skin={n}")));
    for on in ["on", "off"] {
        out.extend(SWITCHES.iter().map(|(n, ..)| format!("{on}={n}")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Step;

    #[test]
    fn every_listed_command_travels_and_comes_back() {
        let list = commands();
        assert!(list.len() > 40, "{}", list.len());
        for c in &list {
            let name = c.replace("=<50-1000>", "=250");
            let step = parse(&name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let code = to_code(&step).unwrap_or_else(|| panic!("{name} no tiene número"));
            assert_eq!(code & 0xff, COMMAND_CODE);
            assert_eq!(from_code(code), Some(step), "{name}");
        }
    }

    #[test]
    fn the_numbers_do_not_change_between_versions() {
        // Un Notchi puede recibir la orden de un exe de otra versión.
        for (name, code) in [
            ("notch.toggle", 0x1_0106),
            ("alerts.pause", 0xf_0106),
            ("settings.open", 0xe_0106),
            ("look.back", 0x10_0106),
            ("page=music", 0x0_0206),
            ("page=clipboard", 0x6_0206),
            ("page=desktops", 0x7_0206),
            ("page=resources", 0x8_0206),
            ("water.add=250", 0xfa_0306),
            ("dnd=on", 0x1_0406),
            ("dnd=off", 0x0_0406),
            ("profile=light", 0x1_0506),
            ("skin=liquid", 0x3_0606),
            ("on=music", 0x1_0706),
            ("off=pomodoro", 0x2_0706),
            ("on=desktops", 0x15_0706),
            ("on=resources", 0x17_0706),
        ] {
            assert_eq!(to_code(&parse(name).unwrap()), Some(code), "{name}");
        }
    }

    #[test]
    fn nothing_that_opens_says_or_plays_comes_from_outside() {
        for s in [
            r"open=C:\Windows\System32\where.exe",
            "open=https://example.com",
            "notice=Hola",
            "sound=mail",
        ] {
            assert_eq!(parse(s), Err(CommandError::NotFromOutside), "{s}");
            assert_eq!(to_code(&Step::from_name(s).unwrap()), None, "{s}");
        }
    }

    #[test]
    fn unknown_commands_and_absurd_values_are_refused() {
        for s in [
            "",
            "nope",
            "nothing",
            "Minimal",
            "--do",
            "pomodoro.toggle ",
            "POMODORO.TOGGLE",
            r"C:\a.exe",
            "water.add;calc",
        ] {
            assert_eq!(parse(s), Err(CommandError::Unknown), "{s:?}");
        }
        for s in [
            "water.add=-5",
            "water.add=0",
            "water.add=99999999999999",
            "water.add=",
            "page=apps",
            "dnd=quizá",
            "on=lyrics",
            "skin=\u{202e}",
        ] {
            assert_eq!(parse(s), Err(CommandError::BadValue), "{s:?}");
        }
    }

    #[test]
    fn a_forged_number_is_nothing() {
        for code in [
            0,
            COMMAND_CODE,
            COMMAND_CODE | 1 << 8,
            COMMAND_CODE | 1 << 8 | SIMPLE.len() << 16,
            COMMAND_CODE | 2 << 8 | PAGE_KEYS.len() << 16,
            COMMAND_CODE | 3 << 8 | 49 << 16,
            COMMAND_CODE | 3 << 8 | 1001 << 16,
            COMMAND_CODE | 4 << 8 | 2 << 16,
            COMMAND_CODE | 5 << 8 | 99 << 16,
            COMMAND_CODE | 6 << 8 | 5 << 16,
            COMMAND_CODE | 7 << 8 | 0xffff << 16,
            COMMAND_CODE | 8 << 8,
            COMMAND_CODE | 1 << 8 | 1 << 16 | 1 << 32,
            usize::MAX,
        ] {
            assert_eq!(from_code(code), None, "{code:#x}");
        }
        // Las órdenes de siempre no se confunden con estas.
        assert!((0..=crate::addon::SECTION_CODE).all(|c| from_code(c | 1 << 16).is_none()));
    }

    #[test]
    fn the_arguments_of_the_command_line() {
        let args = |a: &[&str]| request(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(args(&["notchi.exe"]), None);
        assert_eq!(args(&["notchi.exe", "--settings"]), None);
        assert_eq!(args(&["notchi.exe", "--list-actions"]), Some(Request::List));
        assert_eq!(args(&["notchi.exe", "--do", "dnd=on"]), Some(Request::Do(Ok(Step::Alerts(true)))));
        assert_eq!(args(&["notchi.exe", "--do"]), Some(Request::Do(Err(CommandError::Unknown))));
        // Una sola orden: lo que venga detrás no son argumentos para nadie.
        assert_eq!(
            args(&["notchi.exe", "--do", "dnd=on", r"C:\a.exe"]),
            Some(Request::Do(Err(CommandError::Unknown)))
        );
    }

    #[test]
    fn each_way_of_failing_has_its_own_exit_code() {
        assert_eq!([EXIT_OK, EXIT_NOT_RUNNING, EXIT_BAD_COMMAND, EXIT_NOT_DONE], [0, 1, 2, 3]);
    }
}
