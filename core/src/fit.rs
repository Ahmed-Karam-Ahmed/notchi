//! Que un rótulo quepa en su hueco (internacionalización, fase 3; D201):
//! antes de cortarlo se encoge la letra, en pasos y hasta un mínimo que
//! todavía se lee.

/// Los tamaños que se prueban tras el normal, de mayor a menor. En pasos, y
/// no lo justo: dos rótulos parecidos de una misma lista salen iguales.
pub const STEPS: [f32; 3] = [0.95, 0.9, LEAST];

/// Lo más que se encoge un rótulo.
pub const LEAST: f32 = 0.85;

/// Lo que puede pasarse un texto de su hueco (dp): solo el redondeo de las
/// cuentas, porque DirectWrite corta lo que se pasa de verdad.
pub const SLACK: f32 = 0.01;

/// Si `size` cabe en `room`.
pub fn fits(size: f32, room: f32) -> bool {
    size <= room + SLACK
}

/// Si `s` tiene letras de una escritura que apila signos o une las letras, y
/// que en pequeño se emborrona antes que las demás: árabe, las de la India,
/// tailandés, lao, tibetano, birmano y jemer.
pub fn dense(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c as u32,
            0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF // árabe
            | 0x0900..=0x109F // de devanagari a birmano
            | 0x1780..=0x17FF // jemer
            | 0xFB50..=0xFDFF | 0xFE70..=0xFEFE) // árabe, formas unidas
    })
}

/// Hasta qué parte de su tamaño `size` (dp) se puede encoger el rótulo `s`:
/// el 85 %, sin bajar de 10 dp, u 11 en las escrituras de [`dense`]. Uno que
/// ya mide menos se queda como está.
pub fn least(size: f32, s: &str) -> f32 {
    let floor = if dense(s) { 11.0 } else { 10.0 };
    (floor / size).clamp(LEAST, 1.0)
}

/// A qué parte de su tamaño se escribe un texto que mide `natural` para caber
/// en `room`: 1.0 si cabe. `measure` da lo que mide a cada tamaño (no es
/// proporcional si el texto se parte en líneas). Si ni al menor cabe, el
/// menor: se verá lo más posible.
/// No baja de `least` ([`least`]).
pub fn scale(natural: f32, room: f32, least: f32, mut measure: impl FnMut(f32) -> f32) -> f32 {
    let mut at = 1.0;
    let mut size = natural;
    for step in STEPS {
        let step = step.max(least);
        if step >= at || fits(size, room) {
            break;
        }
        at = step;
        size = measure(step);
    }
    at
}

/// Dos huecos seguidos de anchos `w` cuyos rótulos piden `need`: el que se
/// queda corto toma del otro lo que a este le sobra; si no llega para los
/// dos, a cada uno según lo que pide, y se encogen por igual. La suma no
/// cambia, y si los dos caben, tampoco el reparto.
pub fn share(w: [f32; 2], need: [f32; 2]) -> [f32; 2] {
    let (total, asked) = (w[0] + w[1], need[0] + need[1]);
    let first = if asked > total {
        total * need[0] / asked
    } else {
        // No `clamp`: por el redondeo, el mínimo puede pasar del máximo.
        w[0].max(need[0]).min(total - need[1])
    };
    [first, total - first]
}

/// Los anchos de `N` huecos seguidos que suman `total` y cuyos rótulos piden
/// `need`: iguales mientras quepan todos; si no, a cada uno lo que pide y su
/// parte de lo que sobra, o de lo que falta.
pub fn split<const N: usize>(total: f32, need: [f32; N]) -> [f32; N] {
    let (even, asked) = (total / N as f32, need.iter().sum::<f32>());
    if need.iter().all(|n| fits(*n, even)) {
        [even; N]
    } else if asked > total {
        need.map(|n| total * n / asked)
    } else {
        need.map(|n| n + (total - asked) / N as f32)
    }
}

/// Si `s` lleva algún emoji, de los que se pintan con su color.
pub fn has_emoji(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '\u{231a}'..='\u{23ff}' | '\u{2600}'..='\u{27bf}' | '\u{2b05}'..='\u{2b55}' | '\u{fe0f}' | '\u{1f000}'..='\u{1faff}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_even_until_one_does_not_fit() {
        assert_eq!(split(180.0, [20.0, 60.0, 40.0]), [60.0; 3]);
        assert_eq!(split(180.0, [30.0, 90.0, 30.0]), [40.0, 100.0, 40.0]);
        assert_eq!(split(180.0, [60.0, 120.0, 60.0]), [45.0, 90.0, 45.0]);
    }

    #[test]
    fn two_neighbours_lend_each_other_the_room_they_do_not_use() {
        assert_eq!(share([66.0, 46.0], [50.0, 40.0]), [66.0, 46.0], "caben: como estaban");
        assert_eq!(share([66.0, 46.0], [50.0, 52.0]), [60.0, 52.0]);
        assert_eq!(share([66.0, 46.0], [70.0, 40.0]), [70.0, 42.0]);
        assert_eq!(share([66.0, 46.0], [80.0, 60.0]), [64.0, 48.0], "a los dos les falta: por igual");
    }

    #[test]
    fn sharing_never_panics_by_a_rounding() {
        // Lo que piden suma lo que hay, pero restando sale un pelo menos.
        let mut odd = 0;
        for i in 1..2000 {
            let need = [i as f32 * 0.1, (2000 - i) as f32 * 0.037];
            let w = [need[0] + need[1], 0.0];
            odd += (need[0] > w[0] - need[1]) as u32;
            let got = share(w, need);
            assert!(got[0] >= 0.0 && got[1] >= -0.001, "{need:?}: {got:?}");
        }
        assert!(odd > 0, "ninguno prueba el redondeo");
    }

    fn line(natural: f32, room: f32) -> f32 {
        scale(natural, room, LEAST, |s| natural * s)
    }

    #[test]
    fn emoji_are_told_from_letters_and_signs() {
        for s in ["😀", "Agua 💧", "\u{2764}\u{fe0f}", "1\u{fe0f}\u{20e3}", "⭐", "⏰ 9:00", "🇪🇸"] {
            assert!(has_emoji(s), "{s}");
        }
        for s in ["", "Canción (feat. Ñ) – 1/2 · 50 % …", "한국어", "ที่นี่", "日本語", "→ × −"] {
            assert!(!has_emoji(s), "{s}");
        }
    }

    #[test]
    fn a_label_never_goes_below_what_can_be_read() {
        // Con 14 dp manda el 85 %; con 11, los 10 dp; con menos, no se encoge.
        assert_eq!(least(14.0, "Clear all"), 0.85);
        assert_eq!(least(11.0, "Ñandú Ж Ω 設定 한국"), 10.0 / 11.0);
        assert_eq!((least(10.0, "a"), least(9.5, "a")), (1.0, 1.0));
        // Las letras con signos arriba y abajo piden 11.
        for s in ["إعدادات", "सेटिंग", "সেটিংস", "సెట్టింగ్", "ตั้งค่า", "அமைப்பு", "ការកំណត់", "ဆက်တင်", "5 में"]
        {
            assert_eq!((least(12.0, s), least(11.0, s)), (11.0 / 12.0, 1.0), "{s}");
        }
        // El último paso se queda en el suelo, y de ahí no baja.
        let floor = 10.0 / 11.0;
        assert_eq!(scale(84.0, 80.0, floor, |s| 84.0 * s), 0.95);
        assert_eq!(scale(200.0, 80.0, floor, |s| 200.0 * s), floor);
        assert_eq!(scale(200.0, 80.0, 1.0, |_| panic!("ya está en el suelo")), 1.0);
    }

    #[test]
    fn a_label_that_fits_keeps_its_size_and_is_not_measured_again() {
        assert_eq!(scale(50.0, 80.0, LEAST, |_| panic!("no hace falta")), 1.0);
        assert_eq!(scale(80.005, 80.0, LEAST, |_| panic!("es el redondeo")), 1.0);
    }

    #[test]
    fn a_long_label_shrinks_only_what_it_needs() {
        assert_eq!(line(84.0, 80.0), 0.95);
        assert_eq!(line(88.0, 80.0), 0.9);
        assert_eq!(line(94.0, 80.0), 0.85);
        assert_eq!(line(200.0, 80.0), 0.85, "ni así cabe: el menor");
    }

    #[test]
    fn a_paragraph_is_measured_at_each_size() {
        // Tres líneas que pasan a dos al 90 %.
        let mut asked = Vec::new();
        let at = scale(48.0, 34.0, LEAST, |s| {
            asked.push(s);
            if s > 0.92 {
                45.6
            } else {
                28.8
            }
        });
        assert_eq!((at, asked), (0.9, vec![0.95, 0.9]));
    }
}
