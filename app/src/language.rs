//! Qué idioma habla la interfaz (D147, D171): el elegido en Configuración o,
//! con "Sistema", el de Rusty Files si fija uno o se sigue su aspecto (D403) y
//! si no el primero de la lista de idiomas de Windows que Notchi tenga. Se decide al arrancar y
//! cada vez que cambia la elección; nada lo vigila mientras.

use notchi_core::first_run::installer_language;
use notchi_core::i18n::{self, Lang};
use notchi_core::settings::Settings;
use std::sync::atomic::{AtomicU8, Ordering};
use windows::core::PWSTR;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

/// El idioma que daría "Sistema", para enseñarlo en la lista ("Sistema
/// (Español)"), por su posición en la tabla de idiomas.
static SYSTEM: AtomicU8 = AtomicU8::new(0);

/// Las etiquetas de una lista de cadenas terminadas en nulo, con un nulo
/// más al final (`MULTI_SZ`).
fn multi_sz(buf: &[u16]) -> Vec<String> {
    buf.split(|c| *c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// Los idiomas de la interfaz de Windows en su orden de preferencia
/// (Configuración de Windows > Hora e idioma), no solo el primero.
fn windows_langs() -> Vec<String> {
    let (mut count, mut len) = (0u32, 0u32);
    // Primero el tamaño; luego la lista.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, PWSTR::null(), &mut len) }.is_err() || len == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize];
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, PWSTR(buf.as_mut_ptr()), &mut len) }.is_err() {
        return Vec::new();
    }
    multi_sz(&buf)
}

/// El idioma que pone Rusty Files, si está instalado y pone uno: el fijo de su
/// `settings.toml` o el `--lang` con que abrió Notchi (D149), donde uno que
/// Notchi no tiene da el inglés; si se sigue su aspecto (`follows`), el de su
/// `look.json` (D403).
fn rusty_files_lang(follows: bool) -> Option<Lang> {
    let fixed = crate::addon::rusty_files_setting("language", follows).map(|code| Lang::from_tag(&code).unwrap_or(Lang::EN));
    i18n::from_rusty(follows, crate::rusty::lang().as_deref(), fixed)
}

#[cfg(test)]
thread_local! {
    /// El que da "Sistema" en un test, solo en su hilo: los demás corren a la vez.
    static PINNED: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// Pone el idioma que da "Sistema" en este hilo; `None`, el de verdad.
#[cfg(test)]
pub fn pin_system(l: Option<Lang>) {
    PINNED.set(l);
}

/// El idioma que daría "Sistema" ahora.
pub fn system() -> Lang {
    #[cfg(test)]
    if let Some(l) = PINNED.get() {
        return l;
    }
    Lang::from_index(SYSTEM.load(Ordering::Relaxed)).unwrap_or(Lang::EN)
}

/// Pone el idioma de la app y apunta el que daría "Sistema".
#[cfg(not(test))]
fn put(system: Lang, l: Lang) {
    SYSTEM.store(system.index(), Ordering::Relaxed);
    i18n::set_lang(l);
}

/// En un test, solo en su hilo.
#[cfg(test)]
fn put(system: Lang, l: Lang) {
    pin_system(Some(system));
    std::mem::forget(i18n::scoped(l));
}

/// Lo que hay fuera de los ajustes: el idioma de Rusty Files, si pone uno, el
/// de Windows y la lista de donde sale.
fn detected(follows: bool) -> (Option<Lang>, Lang, Vec<String>) {
    let list = windows_langs();
    let refs: Vec<&str> = list.iter().map(String::as_str).collect();
    let win = i18n::negotiate(&refs);
    (rusty_files_lang(follows), win, list)
}

/// En el primer arranque, guarda en `s` el idioma elegido en el instalador, si
/// es otro que el que saldría solo (D255). `true` si lo hubo.
pub fn take_from_installer(first_run: bool, s: &mut Settings) -> bool {
    if !first_run {
        return false;
    }
    let (rf, win, _) = detected(s.follows_rusty());
    let addon = crate::addon::layout().is_addon();
    let system = i18n::resolve(None, rf, win);
    let Some(l) = installer_language(first_run, addon, crate::addon::launch_lang(), system) else {
        return false;
    };
    (s.language_chosen, s.language) = (true, l.tag().to_string());
    true
}

/// Decide el idioma con estos ajustes y lo pone en toda la app. Devuelve
/// también de dónde sale, para el log. `follows`, si se sigue el aspecto de
/// Rusty Files.
pub fn apply(chosen: bool, tag: &str, follows: bool) -> (Lang, &'static str) {
    let (rf, win, list) = detected(follows);
    let sys = i18n::resolve(None, rf, win);
    let picked = i18n::chosen(chosen, tag);
    let mut l = i18n::resolve(picked, rf, win);
    // Un catálogo que no se puede leer cae al inglés del código.
    if !i18n::readable(l) {
        pwarn!("language: the {l:?} catalog can't be read; using English");
        l = Lang::EN;
    }
    put(sys, l);
    let from = if picked.is_some() {
        "chosen in settings"
    } else if rf.is_some() {
        "from Rusty Files"
    } else {
        "from Windows"
    };
    pinfo!("language: {l:?} ({from}; Windows: {})", list.join(", "));
    (l, from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_multi_sz_list_gives_each_tag() {
        let buf: Vec<u16> = "eu-ES\0es-ES\0en-US\0\0".encode_utf16().collect();
        assert_eq!(multi_sz(&buf), ["eu-ES", "es-ES", "en-US"]);
        assert!(multi_sz(&[0, 0]).is_empty());
        assert!(multi_sz(&[]).is_empty());
    }

    #[test]
    fn the_language_of_the_look_counts_only_while_it_is_followed() {
        let folder = std::env::temp_dir().join(format!("notchi-language-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        crate::rusty::pin(Some(folder.join("look.json")));
        // Sin seguirlo, lo mismo con archivo y sin él.
        let before = rusty_files_lang(false);
        for (tag, lang) in [("tr", Lang::from_tag("tr")), ("xx-XX", None)] {
            std::fs::write(folder.join("look.json"), format!(r#"{{"version":1,"language":"{tag}"}}"#)).unwrap();
            assert!(crate::rusty::reread());
            assert_eq!(rusty_files_lang(true), lang, "{tag}");
            assert_eq!(detected(true).0, lang);
            assert_eq!(rusty_files_lang(false), before, "{tag}");
        }
        // Una versión que no se entiende tampoco cambia nada sin seguirlo.
        std::fs::write(folder.join("look.json"), r#"{"version":9}"#).unwrap();
        assert!(crate::rusty::reread() && crate::rusty::unknown());
        assert_eq!(rusty_files_lang(false), before);
        crate::rusty::pin(None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn windows_answers_with_at_least_one_language() {
        // Lo que diga este PC; solo que la llamada funcione y dé etiquetas.
        let list = windows_langs();
        assert!(!list.is_empty());
        assert!(list.iter().all(|t| t.len() >= 2 && !t.contains('\0')), "{list:?}");
    }
}
