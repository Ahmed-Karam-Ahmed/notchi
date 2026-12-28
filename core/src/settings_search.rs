//! El buscador de Configuración (plan de Configuración, fase 3; D166): qué
//! filas casan con lo escrito y en qué orden. Cada palabra tiene que estar,
//! sin mirar mayúsculas ni tildes, en el título o la explicación de la fila
//! (en el idioma activo, en español y en inglés), el rótulo de su grupo, el nombre de su sección, sus
//! claves de `settings.json` o sus palabras de búsqueda.

use crate::i18n::Lang;
use crate::resources::Kind;
use crate::settings::Settings;
use crate::settings_schema::{blocks, entries, rusty_parts, Block, Control, Entry, Label, Layer, Section, RUSTY_PARTS};

/// En minúsculas y sin tildes ni diéresis, para comparar.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// La opción a la que salta una lista al escribir una letra con ella
/// enfocada, como en Windows: la siguiente después de `from` que empieza
/// por esa letra (sin mayúsculas ni tildes), dando la vuelta. `None` si
/// ninguna empieza así.
pub fn jump(labels: &[&str], from: usize, c: char) -> Option<usize> {
    let want = fold(&c.to_string());
    let n = labels.len();
    (1..=n).map(|k| (from + k) % n).find(|&i| fold(labels[i]).starts_with(&want))
}

/// Las palabras de lo escrito, ya comparables.
pub fn terms(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_string).collect()
}

fn label_text(l: &Label, s: &Settings, out: &mut String) {
    match l {
        // En el idioma activo, en español y en inglés (los dos de antes, D166).
        Label::Text(t) => {
            let active = crate::i18n::lang();
            if active != Lang::ES && active != Lang::EN {
                out.push_str(t.get());
                out.push(' ');
            }
            out.push_str(t.get_in(Lang::ES));
            out.push(' ');
            out.push_str(t.get_in(Lang::EN));
        }
        Label::Dynamic(f) => out.push_str(&f(s)),
    }
    out.push(' ');
}

/// El rótulo del grupo de tarjetas donde está la fila `id` en su sección.
fn header_of(section: Section, id: &str) -> Option<crate::i18n::Text> {
    let mut header = None;
    for b in blocks(section) {
        match b {
            Block::Header(t) => header = Some(*t),
            Block::Card(ids) | Block::Special(_, ids) if ids.contains(&id) => return header,
            _ => {}
        }
    }
    None
}

/// Todo el texto donde se busca una fila, ya comparable.
pub fn haystack(e: &Entry, s: &Settings) -> String {
    let mut out = String::new();
    label_text(&e.title, s, &mut out);
    if let Some(sub) = &e.subtitle {
        label_text(sub, s, &mut out);
    }
    if let Some(h) = header_of(e.section, e.id) {
        label_text(&Label::Text(h), s, &mut out);
    }
    out.push_str(e.home().title());
    out.push(' ');
    for k in e.keys {
        out.push_str(k);
        out.push(' ');
    }
    if let Some(w) = e.words {
        label_text(&Label::Text(w), s, &mut out);
    }
    if e.id == "set.res.show" {
        // Cada recurso de la lista, por su nombre.
        for name in Kind::LABELS {
            label_text(&Label::Text(name), s, &mut out);
        }
    }
    fold(&out)
}

/// Si cada palabra está en `hay`.
pub fn matches(terms: &[String], hay: &str) -> bool {
    terms.iter().all(|t| hay.contains(t.as_str()))
}

fn title_text(e: &Entry, s: &Settings) -> String {
    let mut t = String::new();
    label_text(&e.title, s, &mut t);
    fold(&t)
}

/// Las filas que salen en el buscador: las de su sección y las de "Todos
/// los ajustes"; no las de enlace (sale aquella a la que llevan) ni lo que
/// la app apunta para sí.
fn searchable(e: &Entry) -> bool {
    matches!(e.layer, Layer::Shown | Layer::AllSettings) && !matches!(e.control, Control::Link(_))
}

/// Dónde va la fila en su sección, para ordenar como se ven.
fn place(e: &Entry) -> usize {
    let mut i = 0;
    for b in blocks(e.section) {
        if let Block::Card(ids) | Block::Special(_, ids) = b {
            if let Some(at) = ids.iter().position(|x| *x == e.id) {
                return i + at;
            }
            i += ids.len();
        }
    }
    usize::MAX
}

/// Si la fila hace algo ahora: todas menos las partes de Rusty Files que no
/// ([`rusty_parts`]).
fn works(e: &Entry, s: &Settings, look: bool) -> bool {
    !RUSTY_PARTS.contains(&e.id) || rusty_parts(s, look).contains(&e.id)
}

/// Las filas que casan con `query`: primero las que lo tienen en el título;
/// dentro, en el orden de las secciones y como se ven. Vacío si no hay nada
/// escrito. `look`, si hay un `look.json` de Rusty Files.
pub fn search(query: &str, s: &Settings, look: bool) -> Vec<&'static Entry> {
    let t = terms(query);
    if t.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(bool, usize, usize, &'static Entry)> = entries()
        .iter()
        .filter(|e| searchable(e) && works(e, s, look) && matches(&t, &haystack(e, s)))
        .map(|e| {
            let sec = Section::ALL.iter().position(|x| *x == e.home()).unwrap_or(0);
            (!matches(&t, &title_text(e, s)), sec, place(e), e)
        })
        .collect();
    found.sort_by_key(|(not_title, sec, place, _)| (*not_title, *sec, *place));
    found.into_iter().map(|(.., e)| e).collect()
}

/// Las filas de `rows` que casan con `query` (el filtro de "Todos los
/// ajustes"), en su orden; todas las que hacen algo si no hay nada escrito.
pub fn filter<'a>(query: &str, rows: &[&'a Entry], s: &Settings, look: bool) -> Vec<&'a Entry> {
    let t = terms(query);
    rows.iter()
        .copied()
        .filter(|e| works(e, s, look) && matches(&t, &haystack(e, s)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{scoped, Lang};

    fn ids(query: &str) -> Vec<&'static str> {
        search(query, &Settings::default(), true).iter().map(|e| e.id).collect()
    }

    #[test]
    fn a_letter_jumps_to_the_next_option_that_starts_with_it() {
        let langs = [
            "Sistema (Español)",
            "Deutsch",
            "English",
            "Español",
            "Français",
            "Ελληνικά",
            "Íslenska",
        ];
        assert_eq!(jump(&langs, 0, 'e'), Some(2));
        assert_eq!(jump(&langs, 2, 'E'), Some(3), "la siguiente, no la misma");
        assert_eq!(jump(&langs, 3, 'e'), Some(2), "da la vuelta");
        assert_eq!(jump(&langs, 0, 'i'), Some(6), "sin tildes");
        assert_eq!(jump(&langs, 0, 'ε'), Some(5), "otras escrituras también");
        assert_eq!(jump(&langs, 0, 'z'), None);
        assert_eq!(jump(&[], 0, 'a'), None);
    }

    #[test]
    fn search_ignores_case_and_accents() {
        let _es = scoped(Lang::ES);
        assert_eq!(fold("Música Ñandú ÁÉÍÓÚ"), "musica nandu aeiou");
        assert!(ids("MASCOTA").contains(&"set.mascot"));
        assert!(ids("musica").contains(&"set.music.page"));
        assert!(ids("Ecualízador").contains(&"set.closed.right"));
        assert!(ids("").is_empty() && ids("   ").is_empty());
    }

    #[test]
    fn every_word_has_to_match() {
        let _es = scoped(Lang::ES);
        let both = ids("pantalla completa");
        assert!(both.contains(&"set.fullscreen"));
        assert!(!both.contains(&"set.scale"), "\"completa\" no está en el tamaño");
        assert!(ids("mascota zzz").is_empty());
    }

    #[test]
    fn the_parts_of_rusty_files_are_found_only_while_it_is_followed() {
        assert!(!ids("rusty.font").contains(&"set.rusty.font"));
        let _addon = crate::addon::scoped(true);
        assert!(ids("rusty.font").contains(&"set.rusty.font"));
    }

    #[test]
    fn a_part_that_does_nothing_is_not_among_all_the_settings() {
        let rows = crate::settings_edit::all_rows();
        let mut s = Settings {
            follow_rusty_skin: true,
            ..Settings::default()
        };
        let shown = |s: &Settings, look: bool| -> Vec<&'static str> {
            let all = filter("", &rows, s, look);
            all.iter().map(|e| e.id).filter(|id| RUSTY_PARTS.contains(id)).collect()
        };
        assert!(shown(&s, true).is_empty(), "suelto");
        assert_eq!(
            filter("", &rows, &s, false).len(),
            rows.len() - RUSTY_PARTS.len(),
            "las demás, todas"
        );
        let _addon = crate::addon::scoped(true);
        assert_eq!(shown(&s, true), RUSTY_PARTS);
        // Un Rusty Files sin `look.json` no dice su letra ni su tamaño.
        assert_eq!(shown(&s, false), ["set.rusty.material", "set.rusty.accent"]);
        assert!(search("rusty.font", &s, false).is_empty());
        s.choose_own_style(crate::settings::Style::Smoke);
        assert_eq!(shown(&s, true), RUSTY_PARTS, "con un estilo propio se sigue el resto");
        s.follow_rusty_skin = false;
        assert!(shown(&s, true).is_empty(), "sin seguirlo");
    }

    #[test]
    fn english_titles_and_keys_are_found() {
        let _es = scoped(Lang::ES);
        assert!(ids("equalizer").contains(&"set.closed.left"), "las palabras en inglés");
        assert!(ids("with music").contains(&"set.closed.music"), "el título en inglés");
        assert!(ids("hide_in_capture").contains(&"set.capture"), "la clave");
        assert!(ids("lyrics_mode").contains(&"set.lyrics_mode"), "una de Todos los ajustes");
        // El rótulo del grupo: "Ocultar el notch" encuentra sus dos filas.
        let hide = ids("ocultar el notch");
        assert!(hide.contains(&"set.fullscreen") && hide.contains(&"set.capture"));
        // El nombre de la sección.
        assert!(ids("dispositivos umbral").contains(&"set.dev.threshold"));
    }

    #[test]
    fn words_find_rows() {
        let _es = scoped(Lang::ES);
        assert!(ids("bolitas").contains(&"set.mascot"));
        assert!(ids("backup").contains(&"set.export"));
        assert!(ids("arranque").contains(&"set.autostart"));
    }

    #[test]
    fn the_resources_are_found_by_their_names() {
        let _es = scoped(Lang::ES);
        for q in [
            "CPU",
            "RAM",
            "procesador",
            "memoria",
            "gráfica",
            "red",
            "disco",
            "espacio",
            "batería",
            "encendido",
        ] {
            assert!(ids(q).contains(&"set.res.show"), "{q}");
        }
        assert!(ids("adaptador").contains(&"set.res.net"));
        assert!(ids("disco").contains(&"set.res.disk") && ids("wi-fi").is_empty());
        // En otro idioma, por el suyo.
        let _fr = scoped(Lang::from_tag("fr-FR").unwrap());
        assert!(ids("processeur").contains(&"set.res.show"));
    }

    #[test]
    fn links_and_internal_rows_never_show() {
        let _es = scoped(Lang::ES);
        let all = ids("capturas");
        assert!(all.contains(&"set.capture"));
        assert!(all.iter().all(|id| !id.starts_with("set.link.")), "{all:?}");
        assert!(ids("autostart_asked").is_empty());
        assert!(ids("settings_version").is_empty());
    }

    #[test]
    fn title_matches_come_first() {
        let _es = scoped(Lang::ES);
        // "ocultar" está en el título de los enlaces (que no salen) y en el
        // rótulo de las filas de Notch; "Ocultar…" no es el título de nada a
        // la vista, así que se ordenan por sección.
        let r = ids("cristal");
        let first_glass = r.iter().position(|id| *id == "set.glass").unwrap();
        let first_field = r.iter().position(|id| id.starts_with("set.frost.")).unwrap();
        assert!(first_glass < first_field, "{r:?}");
        // Con el título por delante de la explicación.
        let r = ids("música");
        let titled = r.iter().position(|id| *id == "set.closed.music").unwrap();
        let by_sub = r.iter().position(|id| *id == "set.lyrics").unwrap();
        assert!(titled < by_sub, "{r:?}");
    }

    #[test]
    fn the_filter_keeps_the_order_and_everything_without_words() {
        let rows: Vec<&Entry> = entries().iter().take(10).collect();
        assert_eq!(filter("", &rows, &Settings::default(), true).len(), 10);
        let f = filter("autostart", &rows, &Settings::default(), true);
        assert!(f.iter().any(|e| e.id == "set.autostart"));
    }
}
