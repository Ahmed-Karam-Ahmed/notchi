//! El formato de un bloque de catálogo (internacionalización; D171, D245):
//! cómo van los textos de un idioma, ya descomprimidos. Lo usan `core/build.rs`
//! (que incluye este mismo archivo con `#[path]`, así que no usa nada de
//! `crate::`) para escribirlos y comprobarlos, y `i18n` para leerlos.
//!
//! Un bloque tiene una entrada por clave de la tabla común, en su orden: los
//! textos en UTF-8, seguidos, cada uno con un byte 0 (`END`) detrás. Una
//! entrada vacía es una clave que ese idioma no tiene: gasta ese byte y nada
//! más. No lleva posiciones: `split` las saca una vez, al descomprimir, en una
//! tabla de `u32`, así que un idioma puede ocupar hasta 4 GiB. Una entrada de
//! plural lleva sus seis formas (`zero`, `one`, `two`, `few`, `many`,
//! `other`) separadas por `PLURAL_SEP`; las que el idioma no usa, vacías.

/// La versión del formato. `build.rs` la escribe en la tabla que genera e
/// `i18n` no compila si no es la suya. Sube si cambia lo que da [`pack`].
pub const FORMAT: u32 = 2;

/// El final de cada entrada; ningún texto lo lleva.
pub const END: char = '\0';

/// El separador de las formas de una entrada de plural (unidad de CLDR: el
/// separador de unidades de ASCII, que ningún texto lleva).
pub const PLURAL_SEP: char = '\u{1f}';

/// La clave de la forma corta del texto de clave `key` (D204).
pub const fn short_key(key: u32) -> u32 {
    (key ^ 0x73).wrapping_mul(0x0100_0193)
}

/// Junta las entradas de un idioma en un bloque. `None` si alguna lleva `END`.
pub fn pack(entries: &[String]) -> Option<Vec<u8>> {
    let mut out = String::new();
    for e in entries {
        if e.contains(END) {
            return None;
        }
        out.push_str(e);
        out.push(END);
    }
    Some(out.into_bytes())
}

/// Lee un bloque de `n` entradas: dónde acaba cada una y los textos. `None` si
/// no tiene justo `n` entradas acabadas o los textos no son UTF-8.
pub fn split(raw: Vec<u8>, n: usize) -> Option<(Vec<u32>, String)> {
    let body = String::from_utf8(raw).ok()?;
    // Cada entrada gasta al menos un byte: un `n` mayor es falso y no merece
    // reservar memoria.
    if n > body.len() {
        return None;
    }
    let mut ends = Vec::with_capacity(n);
    let mut rest = body.as_str();
    while let Some(i) = rest.find(END) {
        if ends.len() == n {
            return None;
        }
        ends.push(u32::try_from(body.len() - rest.len() + i).ok()?);
        rest = &rest[i + 1..];
    }
    (ends.len() == n && rest.is_empty()).then_some((ends, body))
}

/// La entrada `i`, o `None` si está vacía (el idioma no la tiene) o no hay
/// tantas.
pub fn entry<'a>(ends: &[u32], body: &'a str, i: usize) -> Option<&'a str> {
    let start = match i.checked_sub(1) {
        Some(before) => *ends.get(before)? as usize + 1,
        None => 0,
    };
    let end = *ends.get(i)? as usize;
    body.get(start..end).filter(|s| !s.is_empty())
}

/// La forma `index` (0 `zero` … 5 `other`) de una entrada de plural; si está
/// vacía, la de `other`.
pub fn plural_form(entry: &str, index: usize) -> &str {
    let mut forms = entry.split(PLURAL_SEP);
    let pick = forms.clone().nth(index).filter(|s| !s.is_empty());
    pick.or_else(|| forms.nth(5)).unwrap_or(entry)
}

/// Si `short` vale de forma corta de `normal` (D204): más corta, sin espacios
/// de más y las dos sin marcadores, que nadie rellenaría. Lo exige `build.rs`.
pub fn short_fits(normal: &str, short: &str) -> bool {
    let brace = |s: &str| s.contains(['{', '}']);
    !brace(normal) && !brace(short) && short.trim() == short && !short.contains("  ") && short.chars().count() < normal.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_form_is_shorter_and_plain() {
        assert!(short_fits("Speichern", "Sichern"));
        assert!(short_fits("Änderungen", "Ändern"), "se cuentan letras, no bytes");
        for bad in ["{n}", "{{", "a}", " Sich", "Sich ", "Si  ch", "Speichern", "Speicherung"] {
            assert!(!short_fits("Speichern", bad), "{bad:?}");
        }
        assert!(!short_fits("{n} Elemente", "Elem."));
    }

    fn strings(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_block_gives_back_each_entry_and_none_for_the_missing() {
        let raw = pack(&strings(&["Borrar todo", "", "Configuración", "全部清除", ""])).unwrap();
        let (ends, body) = split(raw, 5).unwrap();
        assert_eq!(entry(&ends, &body, 0), Some("Borrar todo"));
        assert_eq!(entry(&ends, &body, 1), None);
        assert_eq!(entry(&ends, &body, 2), Some("Configuración"));
        assert_eq!(entry(&ends, &body, 3), Some("全部清除"));
        assert_eq!(entry(&ends, &body, 4), None, "la última, vacía");
        assert_eq!(entry(&ends, &body, 5), None, "fuera de la tabla");
        assert_eq!(split(vec![], 0), Some((vec![], String::new())));
    }

    #[test]
    fn a_language_can_be_bigger_than_a_mebibyte() {
        // Con finales de 16 bits no podía pasar de 64 KiB, y el tamil se
        // quedaba a 2 (A53).
        let entries: Vec<String> = (0..4000).map(|i| format!("{i} {}", "அமைப்புகள் ".repeat(12))).collect();
        let raw = pack(&entries).expect("cabe");
        assert!(raw.len() > 1 << 20, "{}", raw.len());
        let (ends, body) = split(raw, entries.len()).unwrap();
        for (i, e) in entries.iter().enumerate() {
            assert_eq!(entry(&ends, &body, i), Some(e.as_str()));
        }
    }

    #[test]
    fn a_missing_entry_costs_one_byte() {
        let all = pack(&strings(&["uno", "dos", "tres"])).unwrap();
        let gap = pack(&strings(&["uno", "", "tres"])).unwrap();
        assert_eq!(all.len() - gap.len(), "dos".len());
        assert_eq!(pack(&strings(&["", "", ""])).unwrap().len(), 3);
    }

    #[test]
    fn a_damaged_block_is_refused() {
        let raw = pack(&strings(&["abc", "", "ñandú"])).unwrap();
        assert!(split(raw.clone(), 3).is_some());
        assert!(split(raw.clone(), 2).is_none(), "le sobran entradas");
        assert!(split(raw.clone(), 4).is_none(), "le faltan entradas");
        assert!(split(raw.clone(), usize::MAX).is_none(), "un número imposible no reserva memoria");
        for cut in 0..raw.len() {
            assert!(split(raw[..cut].to_vec(), 3).is_none(), "cortado en {cut}");
        }
        let mut more = raw.clone();
        more.push(b'x');
        assert!(split(more, 3).is_none(), "texto suelto detrás");
        let mut bad = raw.clone();
        bad[1] = 0xFF;
        assert!(split(bad, 3).is_none(), "no es UTF-8");
        assert!(split(vec![], 1).is_none());
        assert!(pack(&strings(&["a\0b"])).is_none(), "un texto con el final dentro");
        // Una tabla que no es de estos textos: nada, sin pánico.
        assert_eq!(entry(&[9, 4], "ñandú", 0), None, "se sale");
        assert_eq!(entry(&[9, 4], "ñandú", 1), None, "del revés");
        assert_eq!(entry(&[1], "ñandú", 0), None, "a mitad de una letra");
        assert_eq!(entry(&[u32::MAX, u32::MAX], "ñandú", 1), None);
    }

    #[test]
    fn the_format_is_version_two() {
        // Si esto cambia, sube `FORMAT`.
        assert_eq!(FORMAT, 2);
        assert_eq!(pack(&strings(&["ab", "", "ñ"])).unwrap(), b"ab\0\0\xc3\xb1\0");
    }

    #[test]
    fn plural_forms_fall_back_to_other() {
        let e = "\u{1f}{n} elemento\u{1f}\u{1f}\u{1f}{n} de elementos\u{1f}{n} elementos";
        assert_eq!(plural_form(e, 1), "{n} elemento");
        assert_eq!(plural_form(e, 4), "{n} de elementos");
        assert_eq!(plural_form(e, 5), "{n} elementos");
        assert_eq!(plural_form(e, 3), "{n} elementos", "few vacía: other");
        assert_eq!(plural_form("sin formas", 1), "sin formas");
    }
}
