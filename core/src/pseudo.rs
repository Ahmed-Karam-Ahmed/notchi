//! Los idiomas de pega (plan de internacionalización, 4.5; D202): el inglés
//! del código escrito con otras letras, para ver qué no pasa por el catálogo y
//! qué no cabe, sin depender de traducciones que aún no existen. Solo están
//! en los tests: los activa la característica `pseudo`, que la app pide en sus
//! `dev-dependencies`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Uno de los idiomas de pega.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pseudo {
    /// `[Çļéåŕ åļļ···· ····]`: latino con signos y un 40 % más largo, como el
    /// alemán o el finés; hasta 10 letras, el doble, que es lo que crecen las
    /// palabras sueltas.
    Long,
    /// Letras tailandesas, con marcas arriba y abajo y sin espacios.
    Thai,
    /// Devanagari: más alto que el latín.
    Hindi,
    /// Japonés: letras anchas, dos por cada tres sílabas, y sin espacios.
    Japanese,
    /// Letras árabes, de derecha a izquierda.
    Arabic,
    /// Las mismas letras que [`Pseudo::Arabic`] sin dar la vuelta a la
    /// interfaz: así se sabe dónde estaría cada caja. No está en [`ALL`].
    ArabicUnturned,
}

/// Los que pasan por el banco.
pub const ALL: [Pseudo; 5] = [Pseudo::Long, Pseudo::Thai, Pseudo::Hindi, Pseudo::Japanese, Pseudo::Arabic];

const ACCENTED: [char; 52] = [
    'å', 'ƀ', 'ç', 'ð', 'é', 'ƒ', 'ĝ', 'ĥ', 'î', 'ĵ', 'ķ', 'ļ', 'ɱ', 'ñ', 'ö', 'þ', 'ǫ', 'ŕ', 'š', 'ţ', 'û', 'ṽ', 'ŵ', 'ẋ', 'ý', 'ž', 'Å',
    'Ɓ', 'Ç', 'Ð', 'É', 'Ƒ', 'Ĝ', 'Ĥ', 'Î', 'Ĵ', 'Ķ', 'Ļ', 'Ṁ', 'Ñ', 'Ö', 'Þ', 'Ǫ', 'Ŕ', 'Š', 'Ţ', 'Û', 'Ṽ', 'Ŵ', 'Ẋ', 'Ý', 'Ž',
];

/// Sílabas de verdad de cada escritura; se van turnando.
const THAI: [&str; 8] = ["ที่", "กำ", "ผู้", "น้ำ", "รื่", "ปุ่", "ลั", "อี้"];
const HINDI: [&str; 8] = ["कि", "र्मी", "सू", "त्रों", "हैं", "द्धि", "ने", "ज्ञा"];
const ARABIC: [&str; 8] = ["ال", "مي", "قا", "ئي", "سُ", "ها", "رج", "ظّ"];
const JAPANESE: [&str; 8] = ["設", "定", "を", "開", "く", "音", "量", "の"];

/// `en` con las letras de `p`. Los marcadores (`{n}`), los números y los
/// signos se quedan como están.
pub fn write(p: Pseudo, en: &str) -> String {
    let (body, letters) = letters(p, en);
    if p != Pseudo::Long {
        return body;
    }
    let mut out = format!("[{body}");
    // El relleno, en palabras: un texto largo se parte como uno de verdad.
    let pad = if letters <= 10 { letters } else { (letters * 2).div_ceil(5) };
    for i in 0..pad {
        if i % 7 == 4 {
            out.push(' ');
        }
        out.push('·');
    }
    out.push(']');
    out
}

/// Las abreviaturas (días y meses cortos, a. m. y p. m.), que en ningún
/// idioma crecen: las mismas letras, sin corchetes ni relleno.
pub fn short(p: Pseudo, en: &str) -> String {
    letters(p, en).0
}

fn letters(p: Pseudo, en: &str) -> (String, usize) {
    let mut out = String::new();
    let mut letters = 0usize;
    let mut word = 0usize;
    let mut rest = en;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("{{") {
            out.push_str("{{");
            rest = &rest[2..];
            continue;
        }
        if c == '{' {
            let end = rest.find('}').map_or(rest.len(), |i| i + 1);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            word = 0;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if !c.is_ascii_alphabetic() {
            // El tailandés y el japonés no separan las palabras.
            if !(c == ' ' && word > 0 && matches!(p, Pseudo::Thai | Pseudo::Japanese)) {
                out.push(c);
            }
            word = 0;
            continue;
        }
        letters += 1;
        word += 1;
        match p {
            Pseudo::Long => {
                let i = (c.to_ascii_lowercase() as u8 - b'a') as usize;
                out.push(ACCENTED[if c.is_ascii_uppercase() { i + 26 } else { i }]);
            }
            // Una sílaba por cada dos letras, como en una traducción real; el
            // japonés, una por cada tres.
            Pseudo::Thai if word % 2 == 1 => out.push_str(THAI[letters % 8]),
            Pseudo::Hindi if word % 2 == 1 => out.push_str(HINDI[letters % 8]),
            Pseudo::Arabic | Pseudo::ArabicUnturned if word % 2 == 1 => out.push_str(ARABIC[letters % 8]),
            Pseudo::Japanese if word % 3 == 1 => out.push_str(JAPANESE[letters % 8]),
            _ => {}
        }
    }
    (out, letters)
}

/// [`write`], hecho una vez por texto: `t!` devuelve `&'static str`.
pub fn text(p: Pseudo, en: &str) -> &'static str {
    type Seen = HashMap<(Pseudo, String), &'static str>;
    static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = seen.get(&(p, en.to_string())) {
        return s;
    }
    let s: &'static str = Box::leak(write(p, en).into_boxed_str());
    seen.insert((p, en.to_string()), s);
    s
}

thread_local! {
    static SHORT: std::cell::RefCell<HashMap<String, &'static str>> = std::cell::RefCell::default();
}

/// Da una forma corta a `text` en este hilo: ningún catálogo de verdad tiene
/// por qué llevar una que probar.
pub fn set_short(text: &str, short: &'static str) {
    SHORT.with(|s| s.borrow_mut().insert(text.to_string(), short));
}

pub fn short_of(text: &str) -> Option<&'static str> {
    SHORT.with(|s| s.borrow().get(text).copied())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{scoped, Lang, Text};

    #[test]
    fn the_long_one_wraps_and_pads_and_keeps_the_placeholders() {
        // Hasta 10 letras, el doble; con más, un 40 %.
        assert_eq!(write(Pseudo::Long, "Clear all"), "[Çļéåŕ åļļ···· ····]");
        assert_eq!(write(Pseudo::Long, "Characters"), "[Çĥåŕåçţéŕš···· ······]");
        assert_eq!(write(Pseudo::Long, "Description"), "[Ðéšçŕîþţîöñ···· ·]");
        assert_eq!(write(Pseudo::Long, "{n} of {total}"), "[{n} öƒ {total}··]");
        assert_eq!(write(Pseudo::Long, "{{x}} 5"), "[{{ẋ}} 5·]");
        let long = write(Pseudo::Long, "Read the battery of the wireless devices");
        assert!(long.split(' ').all(|w| w.chars().count() < 12), "{long}");
        assert!(!long.contains(|c: char| c.is_ascii_alphabetic()), "{long}");
    }

    #[test]
    fn the_other_scripts_have_no_latin_letters() {
        for p in [Pseudo::Thai, Pseudo::Hindi, Pseudo::Japanese, Pseudo::Arabic] {
            let s = write(p, "Clear all {n} items");
            assert!(s.contains("{n}"), "{s}");
            assert!(!s.replace("{n}", "").contains(|c: char| c.is_ascii_alphabetic()), "{s}");
        }
        assert!(!write(Pseudo::Thai, "Clear all").contains(' '));
        assert!(write(Pseudo::Hindi, "Clear all").contains(' '));
    }

    #[test]
    fn the_right_to_left_one_has_a_twin_that_does_not_turn() {
        let (a, b) = (Lang::pseudo(Pseudo::Arabic), Lang::pseudo(Pseudo::ArabicUnturned));
        assert!(a.rtl() && !b.rtl());
        assert_eq!((a.tag(), a.locale()), ("qps-plar", b.locale()));
        assert_eq!(a.as_pseudo(), Some(Pseudo::Arabic));
        assert_eq!(b.as_pseudo(), Some(Pseudo::ArabicUnturned));
        let text = |l| {
            let _l = scoped(l);
            (crate::t!("Clear all"), crate::locale::current().days.clone())
        };
        assert_eq!(text(a), text(b));
        assert!(crate::bidi::is_rtl(text(a).0, false, true));
    }

    #[test]
    fn a_pseudo_language_translates_every_macro_and_stays_out_of_the_lists() {
        let l = Lang::pseudo(Pseudo::Long);
        assert!(Lang::all().all(|x| x != l));
        assert!(crate::i18n::menu().iter().all(|x| *x != l));
        assert_eq!(Lang::from_index(l.index()), None);
        assert_eq!(l.tag(), "qps-ploc");
        let _l = scoped(l);
        assert_eq!(crate::t!("Clear all"), "[Çļéåŕ åļļ···· ····]");
        assert_eq!(&*Text::new("Clear all"), "[Çļéåŕ åļļ···· ····]");
        assert_eq!(crate::tf!("{n} of {total}", n = 1, total = 5), "[1 öƒ 5··]");
        assert_eq!(crate::tn!("{n} item", "{n} items", 1), "[1 îţéɱ····]");
        assert_eq!(crate::tn!("{n} item", "{n} items", 2), "[2 îţéɱš···· ·]");
        // Los nombres de los días y los meses, también.
        let f = crate::locale::current();
        assert!(f.days.iter().chain(&f.months).all(|d| d.starts_with('[')), "{:?}", f.days);
    }
}
