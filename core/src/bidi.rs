//! En qué dirección se escribe cada texto (plan de internacionalización,
//! 4.6). El orden de las letras lo pone DirectWrite; aquí se decide el sentido
//! del párrafo: de qué lado empieza y por cuál se corta.

/// Lo que dice una letra de su sentido: `Some(true)`, de derecha a izquierda;
/// `None`, un número, un signo o un espacio.
fn strong(c: char) -> Option<bool> {
    match c as u32 {
        // Hebreo, árabe y las demás de esa parte de Unicode, y sus formas de
        // presentación; sus signos y sus cifras no son letras.
        0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x1_0800..=0x1_0FFF | 0x1_E800..=0x1_EFFF => c.is_alphabetic().then_some(true),
        // Las marcas invisibles de dirección.
        0x200E => Some(false),
        0x200F => Some(true),
        _ => c.is_alphabetic().then_some(false),
    }
}

/// Hacia dónde van las letras de un texto, una a una, sin las de lo que va
/// aislado (`isolate`): son de otro.
fn sides(s: &str) -> impl Iterator<Item = bool> + '_ {
    let mut inside = 0;
    let mut chars = s.chars().peekable();
    std::iter::from_fn(move || loop {
        let c = chars.next()?;
        match c {
            // La marca de antes y la de después son del trozo.
            RLM if chars.peek() == Some(&LRE) => {}
            LRE => inside += 1,
            PDF if inside > 0 => {
                inside -= 1;
                chars.next_if_eq(&RLM);
            }
            _ if inside == 0 => {
                if let Some(side) = strong(c) {
                    return Some(side);
                }
            }
            _ => {}
        }
    })
}

/// Lo que dice de su sentido la primera letra de un texto.
fn first(s: &str) -> Option<bool> {
    sides(s).next()
}

/// Si una letra de canción se lee de derecha a izquierda: lo dicen la mayoría
/// de sus líneas y, si empatan, la primera que tenga letras.
pub fn most_rtl<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    let (mut sum, mut tie) = (0i32, false);
    let mut none_yet = true;
    for rtl in lines.filter_map(first) {
        if std::mem::take(&mut none_yet) {
            tie = rtl;
        }
        sum += if rtl { 1 } else { -1 };
    }
    sum > 0 || sum == 0 && tie
}

/// Si `s` se escribe de derecha a izquierda. Lo del usuario (`user`), según su
/// primera letra; un rótulo, según el idioma (`rtl`), salvo que todas sus
/// letras sean del otro sentido (el nombre de un idioma en él mismo). Sin
/// letras ("−10", "3:20", "72 %"), de izquierda a derecha.
pub fn is_rtl(s: &str, user: bool, rtl: bool) -> bool {
    // Casi todo en casi todos los idiomas: nada que mirar.
    if s.is_ascii() {
        return false;
    }
    if user {
        return first(s) == Some(true);
    }
    let any = |side| sides(s).any(|x| x == side);
    any(true) && (rtl || !any(false))
}

/// Los signos invisibles de Unicode que abren y cierran un trozo escrito de
/// izquierda a derecha, y el que vale por una letra de derecha a izquierda.
/// DirectWrite no hace caso de los aislantes (U+2066 a U+2069): los pinta como
/// si no estuvieran.
const LRE: char = '\u{202a}';
const PDF: char = '\u{202c}';
const RLM: char = '\u{200f}';

/// Aísla lo que hay en `out` desde `from` si se escribe de izquierda a derecha:
/// dentro de una frase árabe, los signos de "C++", "1.5 L" o "72 %" se irían al
/// otro lado, y "Best of فيروز" saldría con sus dos partes cambiadas. Las marcas
/// de los extremos evitan que dos trozos seguidos ("100 % ← 72 %") se lean como
/// uno. Un número suelto no lo necesita.
#[inline(never)]
pub fn isolate(out: &mut String, from: usize) {
    let s = &out[from..];
    if first(s) != Some(true) && !s.bytes().all(|b| b.is_ascii_digit()) {
        out.insert_str(from, "\u{200f}\u{202a}");
        out.push_str("\u{202c}\u{200f}");
    }
}

/// Escribe en `out` un trozo de la plantilla de una frase con sus flechas hacia
/// el otro lado, y dice si tenía alguna. Unicode voltea "›" o "(" en un texto
/// de derecha a izquierda, pero no "→".
#[inline(never)]
pub fn turn_arrows(out: &mut String, piece: &str) -> bool {
    let from = out.len();
    out.extend(piece.chars().map(|c| match c {
        '→' => '←',
        '←' => '→',
        c => c,
    }));
    out[from..] != *piece
}

/// La frase `out` con flechas se lee de derecha a izquierda aunque no lleve ni
/// una letra ("100 % ← 72 %").
pub fn read_rtl(out: &mut String) {
    out.insert(0, RLM);
}

/// `s` sin signos invisibles de dirección: para guardarlo o compararlo.
pub fn plain(s: &str) -> String {
    s.replace([LRE, PDF, RLM, '\u{200e}'], "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_a_side_and_numbers_do_not() {
        for c in "אعپٹﭏ\u{200f}".chars() {
            assert_eq!(strong(c), Some(true), "{c:?}");
        }
        for c in "añдक日ท\u{200e}".chars() {
            assert_eq!(strong(c), Some(false), "{c:?}");
        }
        for c in "7٣۷ +−%:·…“(\u{60c}".chars() {
            assert_eq!(strong(c), None, "{c:?}");
        }
    }

    #[test]
    fn the_users_text_goes_by_its_first_letter() {
        for ui in [false, true] {
            assert!(!is_rtl("Rosalía - Motomami", true, ui));
            assert!(is_rtl("فيروز - Live", true, ui));
            assert!(is_rtl("1. שלום", true, ui));
            assert!(!is_rtl("Best of فيروز", true, ui));
        }
    }

    #[test]
    fn most_of_its_lines_speak_for_a_song() {
        let lines = |l: &[&str]| most_rtl(l.iter().copied());
        // Un tarareo o un crédito al principio no cambia el lado.
        assert!(lines(&["Oh oh", "", "نسّم علينا الهوى", "من مفرق الوادي"]));
        assert!(!lines(&["نسّم علينا الهوى", "Hello", "it is me"]));
        // Empatadas, la primera que tenga letras.
        assert!(lines(&["", "♪ (2)", "نسّم علينا الهوى", "Hello"]));
        assert!(!lines(&["♪", "Hello", "نسّم علينا الهوى"]));
        assert!(!lines(&[]) && !lines(&["♪", ""]));
    }

    #[test]
    fn a_label_goes_by_the_language() {
        assert!(is_rtl("USB-C متصل", false, true), "empieza por un nombre");
        assert!(!is_rtl("Editing “שלום”", false, false));
        assert!(!is_rtl("“שלום” in use", false, false));
        // Todo del otro sentido: un nombre propio o el de un idioma.
        assert!(!is_rtl("Rusty Files", false, true));
        assert!(is_rtl("العربية (مصر)", false, false));
    }

    #[test]
    fn what_goes_inside_a_sentence_keeps_its_signs() {
        use crate::i18n::{scoped, Lang};
        use crate::pseudo::Pseudo;
        let said = |name: &str| crate::tf!("{name} (copy)", name);
        {
            let _l = scoped(Lang::pseudo(Pseudo::Arabic));
            for name in ["C++", "1.5 L", "Best of فيروز", "72 %", "−10"] {
                assert!(
                    said(name).starts_with(&format!("\u{200f}\u{202a}{name}\u{202c}\u{200f} ")),
                    "{name}"
                );
                assert!(plain(&said(name)).starts_with(&format!("{name} (")));
                assert_eq!(first(&said(name)), Some(true), "la letra de fuera es la que cuenta");
            }
            // Lo demás no los necesita.
            assert!(said("عمل").starts_with("عمل ") && said("25").starts_with("25 "));
        }
        for l in [Lang::EN, Lang::pseudo(Pseudo::ArabicUnturned)] {
            let _l = scoped(l);
            assert!(said("C++").starts_with("C++ "));
        }
    }

    #[test]
    fn an_arrow_points_where_the_reading_goes() {
        use crate::i18n::{scoped, Lang};
        use crate::pseudo::Pseudo;
        let change = |before: &str, after: &str| crate::tf!("{before} → {after}", before, after);
        {
            let _l = scoped(Lang::pseudo(Pseudo::Arabic));
            // También sin una sola letra: el sentido lo pone el idioma.
            let s = change("100 %", "72 %");
            assert_eq!(plain(&s), "100 % ← 72 %");
            assert!(is_rtl(&s, false, true));
            assert!(is_rtl(&change("عمل", "Rusty"), false, true));
            // La flecha de un valor es del valor.
            assert!(plain(&change("a → b", "2")).starts_with("a → b ← "));
            // Sin flecha, nada: "72 %" sigue siendo "72 %".
            assert_eq!(crate::i18n::format("{n} / {t}", &[("n", &1), ("t", &2)]), "1 / 2");
        }
        for l in [Lang::EN, Lang::ES, Lang::pseudo(Pseudo::ArabicUnturned)] {
            let _l = scoped(l);
            assert_eq!(change("100 %", "72 %"), "100 % → 72 %");
        }
    }

    #[test]
    fn numbers_keep_their_order() {
        for s in ["−10", "+10", "-2:10", "3:20", "72 %", "12/22", "", "—"] {
            for ui in [false, true] {
                assert!(!is_rtl(s, false, ui) && !is_rtl(s, true, ui), "{s}");
            }
        }
    }
}
