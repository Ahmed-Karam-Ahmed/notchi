//! El primer arranque se configura solo (plan de internacionalización, 4.7;
//! D255). Sin `settings.json`, el idioma sale de Rusty Files si Notchi es su
//! complemento, del instalador si el usuario eligió allí otro que el
//! propuesto, o de la lista de idiomas de Windows (`i18n::negotiate`). Lo
//! demás se queda en "Sistema" y no se copia a los ajustes: se lee de Windows
//! cada vez.

use crate::i18n::{Lang, Text};

/// La pregunta del desinstalador. Va aquí para traducirse con los demás
/// textos; quien la usa es `tools/installer_messages.py`, y `core/build.rs`
/// no mete en el exe los textos de este contexto.
pub const ALSO_DELETE_DATA: Text = Text::ctx("installer", "Also delete your Notchi settings and data (tasks, Shelf, water)?");

/// El idioma que hay que guardar como elegido: el que el instalador pasa en
/// `--lang` (solo si el usuario cambió el propuesto), en el primer arranque y
/// si no es ya el que daría "Sistema" (`system`). Como complemento, `--lang`
/// es el idioma de Rusty Files: se sigue y no se guarda (D149).
pub fn installer_language(first_run: bool, addon: bool, asked: Option<&str>, system: Lang) -> Option<Lang> {
    if !first_run || addon {
        return None;
    }
    crate::addon::fixed(asked).and_then(Lang::from_tag).filter(|l| *l != system)
}

/// Lo detectado, en una línea para el log.
pub fn summary(lang: Lang, from: &str, formats: &str) -> String {
    let reads = if lang.rtl() { "right to left" } else { "left to right" };
    format!("first run: language {} ({from}), formats {formats}, {reads}", lang.tag())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Formats;
    use crate::settings::Settings;

    fn tag(t: &str) -> Lang {
        Lang::from_tag(t).unwrap()
    }

    #[test]
    fn the_language_picked_in_the_installer_is_kept_only_if_it_is_another_one() {
        let pick = |asked: Option<&str>, system: Lang| installer_language(true, false, asked, system);
        assert_eq!(pick(Some("de_DE"), Lang::ES), Some(tag("de-DE")), "el nombre que usa el instalador");
        assert_eq!(pick(Some("en"), Lang::ES), Some(Lang::EN));
        // El que ya saldría solo se queda en «Sistema»: así sigue a Windows.
        assert_eq!(pick(Some("es-ES"), Lang::ES), None);
        assert_eq!(pick(None, Lang::ES), None);
        // Lo que Notchi no habla (el corso) o no dice nada no cuenta.
        for nothing in ["co", "", "system", "xx-YY"] {
            assert_eq!(pick(Some(nothing), Lang::ES), None, "{nothing}");
        }
    }

    #[test]
    fn neither_an_update_nor_rusty_files_change_what_the_user_has() {
        assert_eq!(installer_language(false, false, Some("de-DE"), Lang::ES), None, "ya tenía ajustes");
        assert_eq!(
            installer_language(true, true, Some("de-DE"), Lang::ES),
            None,
            "el --lang de Rusty Files se sigue, no se guarda"
        );
    }

    #[test]
    fn a_new_install_leaves_everything_to_windows() {
        // 4.7: idioma y formatos en «Sistema», sin copiar a los ajustes lo que
        // Windows diga hoy; quien cambia de región no tiene que tocar Notchi.
        let mut s = Settings::default();
        crate::welcome::start(&mut s, true, crate::welcome::LOOK_VERSION);
        assert!(!s.language_chosen);
        let o = s.format_overrides();
        for windows in [Formats::es_es(), Formats::en_us(), Formats::fr_fr()] {
            assert_eq!(windows.clone().with_overrides(&o), windows);
        }
    }

    #[test]
    fn the_log_says_what_was_found_in_one_line() {
        assert_eq!(
            summary(tag("ar"), "from Windows", "ar-SA"),
            "first run: language ar (from Windows), formats ar-SA, right to left"
        );
        assert_eq!(
            summary(tag("ja-JP"), "from Rusty Files", "ja-JP"),
            "first run: language ja-JP (from Rusty Files), formats ja-JP, left to right"
        );
    }
}
