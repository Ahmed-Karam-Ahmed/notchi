//! Los patrones de fecha y hora de Windows (`"ddd d MMM"`, `"HH:mm"`): se
//! parten en campos y texto, se acortan (D173) y, desde la fase 16 de
//! Configuración (D195), se validan los que escribe el usuario, se les ponen o
//! quitan los segundos y se les cambia el orden, el separador, el mes y el año.

/// Lo que se usa de un patrón escrito a mano; el resto se corta.
pub const PATTERN_MAX: usize = 40;
/// Lo que se guarda de él, para poder corregirlo.
pub const PATTERN_KEPT: usize = 80;

/// De qué es un patrón.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Time,
    Date,
}

/// Lo que le pasa a un patrón escrito a mano.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Vacío: vale el de Windows.
    Empty,
    /// No se puede usar: vale el de Windows.
    Invalid,
    /// Más de [`PATTERN_MAX`]: valen los primeros.
    Long,
}

/// El patrón que se usa de `text`, y qué le pasa.
#[inline(never)]
pub fn check(text: &str, kind: Kind) -> (Option<String>, Option<Problem>) {
    let text = text.trim();
    if text.is_empty() {
        return (None, Some(Problem::Empty));
    }
    let long = text.chars().count() > PATTERN_MAX;
    let used: String = text.chars().take(PATTERN_MAX).collect();
    let used = used.trim();
    // Las letras de su clase, y las que no pueden faltar.
    let (mine, one_of) = match kind {
        Kind::Time => ("Hhmst", "Hh"),
        Kind::Date => ("dMyg", "dMy"),
    };
    // Los saltos y los controles que cambian la dirección de lo de alrededor;
    // las marcas sueltas (U+200E, U+200F) las usa Windows.
    let odd = |c: char| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    // Una comilla sin cerrar deja un número impar de ellas.
    let mut good = !used.contains(odd) && used.matches('\'').count().is_multiple_of(2);
    let mut found = false;
    for x in &pieces(used) {
        match x {
            Piece::Field(c, _) => {
                good &= mine.contains(*c);
                found |= one_of.contains(*c);
            }
            // Una palabra sin comillas ("d de MMMM") no es texto: es un error.
            Piece::Lit(t, false) => good &= !t.contains(|c: char| c.is_ascii_alphabetic()),
            Piece::Lit(_, true) => {}
        }
    }
    if !(good && found) {
        return (None, Some(Problem::Invalid));
    }
    (Some(used.to_string()), long.then_some(Problem::Long))
}

fn has_letters(p: Option<&Piece>) -> bool {
    matches!(p, Some(Piece::Lit(t, _)) if t.contains(char::is_alphabetic))
}

/// Un patrón de hora con segundos, o sin ellos.
#[inline(never)]
pub fn with_seconds(pattern: &str, on: bool) -> String {
    let mut p = pieces(pattern);
    let at = p.iter().position(|x| matches!(x, Piece::Field('s', _)));
    if on {
        let minutes = p.iter().rposition(|x| matches!(x, Piece::Field('m', _)));
        if let (None, Some(i)) = (at, minutes) {
            // Con lo que separa la hora de los minutos, si no es una palabra.
            let sep = match i.checked_sub(1).map(|j| &p[j]) {
                Some(Piece::Lit(t, false)) if !t.contains(char::is_alphabetic) => t.clone(),
                _ => ":".to_string(),
            };
            p.insert(i + 1, Piece::Lit(sep, false));
            p.insert(i + 2, Piece::Field('s', 2));
        }
    } else if let Some(i) = at {
        // Se van con lo que los une: lo de delante o, si son los primeros o
        // llevan su propia palabra detrás ("ss秒"), lo de detrás.
        let after = i == 0 || has_letters(p.get(i - 1));
        p.remove(i);
        let j = if after { i } else { i - 1 };
        // Un espacio detrás separa lo siguiente ("ss tt"), no los segundos.
        let theirs = |t: &str| !after || !t.starts_with(' ') || t.contains(char::is_alphabetic);
        if matches!(p.get(j), Some(Piece::Lit(t, _)) if theirs(t)) {
            p.remove(j);
        }
        return with_seconds(&render(&p), false);
    }
    render(&p)
}

/// Un patrón de hora con dos cifras siempre en la hora (`"HH:mm"`), o no.
pub fn hour_digits(pattern: &str, two: bool) -> String {
    let mut p = pieces(pattern);
    for x in &mut p {
        if let Piece::Field('H' | 'h', n) = x {
            *n = if two { 2 } else { 1 };
        }
    }
    render(&p)
}

/// Lo que se cambia de los patrones de fecha de Windows (6.18).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DateStyle {
    /// En qué orden van el día, el mes y el año: `"dMy"`.
    pub order: Option<&'static str>,
    /// Lo que va entre ellos cuando el mes es un número.
    pub separator: Option<&'static str>,
    /// El mes con nombre (`true`) o con número.
    pub named: Option<bool>,
    /// El año con cuatro cifras (`true`) o con dos.
    pub long_year: Option<bool>,
}

impl DateStyle {
    /// `pattern` con lo elegido; `sep` es el separador de la fecha corta, para
    /// los meses que pasan a número.
    #[inline(never)]
    pub fn apply(&self, pattern: &str, sep: &str) -> String {
        let mut p = pieces(pattern);
        let at: Vec<usize> = (0..p.len()).filter(|i| p[*i].in_order().is_some()).collect();
        let (Some(first), Some(last)) = (at.first().copied(), at.last().copied()) else {
            return pattern.to_string();
        };
        let field = |i: &usize| match p[*i] {
            Piece::Field(c, n) => (c, n),
            Piece::Lit(..) => (' ', 0),
        };
        let mut f: Vec<(char, usize)> = at.iter().map(field).collect();
        let day = f.iter().find(|x| x.0 == 'd').map(|x| x.1);
        // El mes que pasa a número, con las cifras del día.
        let mut changed = false;
        for x in &mut f {
            match (x, self.named, self.long_year) {
                (('M', n), Some(named), _) if named != (*n > 2) => {
                    *n = if named { 3 } else { day.unwrap_or(1) };
                    changed = true;
                }
                (('y', n), _, Some(long)) => *n = if long { 4 } else { 2 },
                _ => {}
            }
        }
        let number = !f.iter().any(|x| x.0 == 'M' && x.1 > 2);
        let mut moved = false;
        if let Some(order) = self.order {
            let place = |x: &(char, usize)| order.find(x.0);
            // Son tres: `sort_by_key` ocupaba 3 KB del exe.
            for i in 1..f.len() {
                for j in (1..=i).rev() {
                    if place(&f[j - 1]) > place(&f[j]) {
                        f.swap(j - 1, j);
                        moved = true;
                    }
                }
            }
        }
        let words = p[first..=last].iter().any(|x| has_letters(Some(x)));
        // Lo que va ahora entre los campos; nada, lo que había.
        let glue = if !number {
            (changed || moved).then_some(" ")
        } else if changed || (moved && words) {
            Some(self.separator.unwrap_or(sep))
        } else {
            self.separator
        };
        for (i, (c, n)) in at.iter().zip(f) {
            p[*i] = Piece::Field(c, n);
        }
        let Some(glue) = glue else {
            return render(&p);
        };
        // Lo pegado al último campo (`日`, un punto) se va con lo de en medio.
        if let Some(Piece::Lit(t, _)) = p.get_mut(last + 1) {
            let rest = t.find(|c: char| c.is_whitespace() || c == ',').unwrap_or(t.len());
            *t = t[rest..].to_string();
        }
        for w in at.windows(2).rev() {
            let between = &mut p[w[0] + 1..w[1]];
            if between.iter().all(|x| matches!(x, Piece::Lit(..))) {
                // Lo que había se queda en nada: `render` no lo escribe.
                between.fill(Piece::Lit(String::new(), false));
                p.insert(w[0] + 1, Piece::Lit(glue.to_string(), false));
            }
        }
        render(&p)
    }
}

/// En qué orden van el día, el mes y el año de `pattern`, aunque le falte
/// alguno (`"MMMM d"` → `"Mdy"`); `None` si es otro orden.
pub fn order_of(pattern: &str) -> Option<&'static str> {
    let fields: Vec<char> = pieces(pattern).iter().filter_map(Piece::in_order).collect();
    ["dMy", "Mdy", "yMd", "ydM"]
        .into_iter()
        .find(|o| fields.windows(2).all(|w| o.find(w[0]) <= o.find(w[1])))
}

/// La fecha `region` de una región que habla otro idioma, para escribirla con
/// los nombres del de `names`, que es la misma fecha en él (D247). Vale tal
/// cual si entre sus campos solo hay espacios y comas (`"dddd, MMMM d, yyyy"`);
/// si no ("de", "年", el punto del ordinal alemán), la de `names` en el orden
/// de la región.
#[inline(never)]
pub fn in_words(names: &str, region: &str, sep: &str) -> String {
    let p = pieces(region);
    let named = |p: &[Piece]| p.iter().any(|x| matches!(x, Piece::Field('M', n) if *n > 2));
    let plain = |x: &Piece| !matches!(x, Piece::Lit(t, _) if t.contains(|c| c != ' ' && c != ','));
    if named(&p) && named(&pieces(names)) && p.iter().all(plain) {
        return region.to_string();
    }
    DateStyle {
        order: order_of(region),
        ..DateStyle::default()
    }
    .apply(names, sep)
}

/// Lo que separa los campos de una fecha corta (`"dd/MM/yyyy"` → `"/"`).
pub fn separator_of(short_date: &str) -> String {
    let p = pieces(short_date);
    let between = p.iter().skip_while(|x| x.in_order().is_none()).nth(1);
    match between {
        Some(Piece::Lit(t, _)) if !t.contains(char::is_alphabetic) && !t.trim().is_empty() => t.trim().to_string(),
        _ => "/".to_string(),
    }
}

/// Una fecha corta sin su año ni lo que lo separa: `"dd/MM/yyyy"` → `"dd/MM"`,
/// `"yyyy-MM-dd"` → `"MM-dd"`.
pub fn without_year(short_date: &str) -> String {
    let mut p = pieces(short_date);
    while let Some(i) = p.iter().position(|x| matches!(x, Piece::Field('y' | 'g', _))) {
        p.remove(i);
        let field = |x: &Piece| matches!(x, Piece::Field(..));
        if !p[i..].iter().any(field) {
            // El último: fuera también lo que lo separaba y lo que lo seguía.
            p.truncate(p.iter().rposition(field).map_or(0, |last| last + 1));
        } else if !field(&p[i]) {
            p.remove(i);
        }
    }
    render(&p)
}

/// Un trozo de un patrón de Windows: letras de campo repetidas o texto.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    Field(char, usize),
    /// Texto; `quoted` si iba entre comillas.
    Lit(String, bool),
}

impl Piece {
    /// El día en número, el mes o el año: los campos que tienen un orden.
    fn in_order(&self) -> Option<char> {
        match self {
            Piece::Field('d', n) if *n > 2 => None,
            Piece::Field(c, _) if "dMy".contains(*c) => Some(*c),
            _ => None,
        }
    }
}

const FIELD_CHARS: &str = "dMyghHmst";

pub(crate) fn pieces(pattern: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            let mut lit = String::new();
            loop {
                match chars.next() {
                    None => break,
                    Some('\'') if chars.peek() == Some(&'\'') => {
                        chars.next();
                        lit.push('\'');
                    }
                    Some('\'') => break,
                    Some(x) => lit.push(x),
                }
            }
            if lit.is_empty() {
                // `''` fuera de comillas: una comilla.
                lit.push('\'');
            }
            out.push(Piece::Lit(lit, true));
        } else if FIELD_CHARS.contains(c) {
            let mut n = 1;
            while chars.peek() == Some(&c) {
                chars.next();
                n += 1;
            }
            out.push(Piece::Field(c, n));
        } else {
            match out.last_mut() {
                Some(Piece::Lit(s, false)) => s.push(c),
                _ => out.push(Piece::Lit(c.to_string(), false)),
            }
        }
    }
    out
}

fn render(pieces: &[Piece]) -> String {
    let mut s = String::new();
    for p in pieces {
        match p {
            Piece::Field(c, n) => s.extend(std::iter::repeat_n(*c, *n)),
            Piece::Lit(t, _) if t.is_empty() => {}
            Piece::Lit(t, quoted) if *quoted || t.chars().any(|c| FIELD_CHARS.contains(c) || c == '\'') => {
                s.push('\'');
                s.push_str(&t.replace('\'', "''"));
                s.push('\'');
            }
            Piece::Lit(t, _) => s.push_str(t),
        }
    }
    s
}

/// Quita el día de la semana (`ddd`, `dddd`) y lo que lo separa del resto.
pub(crate) fn strip_weekday(pattern: &str) -> String {
    let mut p = pieces(pattern);
    if let Some(i) = p.iter().position(|x| matches!(x, Piece::Field('d', n) if *n >= 3)) {
        p.remove(i);
        let is_sep = |c: char| c.is_whitespace() || c == ',' || c == '،';
        // Delante, se va el separador que lo sigue; si no, el que lo precede.
        let (at, front) = if i == 0 { (0, true) } else { (i - 1, false) };
        if let Some(Piece::Lit(t, _)) = p.get_mut(at) {
            *t = if front {
                t.trim_start_matches(is_sep)
            } else {
                t.trim_end_matches(is_sep)
            }
            .to_string();
            if t.is_empty() {
                p.remove(at);
            }
        }
    }
    tidy(render(&p))
}

/// El mes abreviado y sin las palabras sueltas entre comillas que unen los
/// campos (`d' de 'MMMM` → `d MMM`; `d 'de' MMMM` → `d MMM`): las de la
/// escritura china, japonesa o coreana (`yyyy'年'M'月'`) se quedan, porque
/// van pegadas al número.
pub(crate) fn shorten(pattern: &str) -> String {
    let p = pieces(pattern);
    let mut out: Vec<Piece> = Vec::with_capacity(p.len());
    for (i, x) in p.iter().enumerate() {
        match x {
            Piece::Field('M', n) if *n >= 4 => out.push(Piece::Field('M', 3)),
            Piece::Lit(t, true) => {
                let word = t.trim();
                let wordy = !word.is_empty() && word.chars().all(|c| c.is_alphabetic() || c == '.');
                let spaced_inside = t.starts_with(' ') || t.ends_with(' ');
                let spaced_left = i > 0 && matches!(&p[i - 1], Piece::Lit(l, false) if l.ends_with(' '));
                if wordy && (spaced_inside || spaced_left) {
                    out.push(Piece::Lit(" ".into(), false));
                } else {
                    out.push(x.clone());
                }
            }
            _ => out.push(x.clone()),
        }
    }
    tidy(render(&out))
}

/// Sin espacios dobles ni sobrantes en los extremos.
pub(crate) fn tidy(s: String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.trim().chars() {
        if c == ' ' {
            if !space {
                out.push(c);
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_of_a_pattern() {
        for (pattern, order) in [
            ("d MMMM", Some("dMy")),
            ("dddd, d 'de' MMMM 'de' yyyy", Some("dMy")),
            ("MMMM d, yyyy", Some("Mdy")),
            ("yyyy年M月d日", Some("yMd")),
            ("yyyy-dd-MM", Some("ydM")),
            ("dd MM yyyy MMMM dd", None),
        ] {
            assert_eq!(order_of(pattern), order, "{pattern}");
        }
    }

    #[test]
    fn a_region_in_another_language_gives_its_order_and_not_its_words() {
        for (names, region, says) in [
            // Solo campos, espacios y comas: el de la región, tal cual.
            ("d 'de' MMMM", "MMMM d", "MMMM d"),
            ("MMMM d", "d MMMM", "d MMMM"),
            // Con palabras o signos de su idioma: el de Notchi, en su orden.
            ("MMMM d", "d 'de' MMMM", "d MMMM"),
            ("d 'de' MMMM", "M月d日", "MMMM d"),
        ] {
            assert_eq!(in_words(names, region, "/"), says, "{names} y {region}");
        }
    }

    #[test]
    fn a_short_date_loses_its_year() {
        for (with, without) in [
            ("dd/MM/yyyy", "dd/MM"),
            ("M/d/yyyy", "M/d"),
            ("yyyy-MM-dd", "MM-dd"),
            ("dd.MM.yy", "dd.MM"),
            ("yyyy年M月d日", "M月d日"),
            ("yyyy. M. d.", "M. d."),
            ("d.M.yyyy 'г.'", "d.M"),
            ("dd/MM/yyyy g", "dd/MM"),
            ("gyy/MM/dd", "MM/dd"),
            ("d/M", "d/M"),
        ] {
            assert_eq!(without_year(with), without, "{with}");
        }
    }

    const DATES: [&str; 14] = [
        "dddd, d' de 'MMMM' de 'yyyy",
        "dddd, MMMM d, yyyy",
        "dddd, d. MMMM yyyy",
        "d MMMM yyyy 'г.'",
        "yyyy. MMMM d., dddd",
        "yyyy'年'M'月'd'日'",
        "yyyy'년' M'월' d'일' dddd",
        "dd/MM/yyyy",
        "M/d/yyyy",
        "yyyy. MM. dd.",
        "d. M. yyyy",
        "ddd d MMM",
        "M月d日",
        "d' de 'MMMM",
    ];

    fn ok(p: &str) -> (Option<String>, Option<Problem>) {
        (Some(p.to_string()), None)
    }

    #[test]
    fn a_written_pattern_has_to_make_sense() {
        for p in [
            "HH:mm",
            "H'h'mm",
            "h:mm tt",
            "tt hh:mm",
            "HH",
            "HH:mm:ss",
            "'es la' H",
            "H''mm",
            "H時mm分",
        ] {
            assert_eq!(check(p, Kind::Time), ok(p), "{p}");
        }
        for p in [
            "ddd d MMM yyyy",
            "yyyy-MM-dd",
            "d' de 'MMMM",
            "yyyy年M月d日",
            "gg y",
            "dddd",
            "d.M.",
            "d\u{200f}/M",
        ] {
            assert_eq!(check(p, Kind::Date), ok(p), "{p}");
        }
        assert_eq!(check("  HH:mm ", Kind::Time), ok("HH:mm"), "sin los espacios de los lados");
    }

    #[test]
    fn hostile_patterns_never_pass() {
        let bad = |p: &str, kind| assert_eq!(check(p, kind), (None, Some(Problem::Invalid)), "{p:?}");
        for p in ["", " ", "\t\n", "\u{3000}"] {
            assert_eq!(check(p, Kind::Time), (None, Some(Problem::Empty)), "{p:?}");
            assert_eq!(check(p, Kind::Date), (None, Some(Problem::Empty)), "{p:?}");
        }
        // Solo texto, solo AM/PM, letras de la fecha en la hora y al revés.
        for p in ["'hola'", ":", "tt", "mm", "HH:mm d", "dd/MM", "''", "午前"] {
            bad(p, Kind::Time);
        }
        for p in ["'hoy'", "-", "g", "HH:mm", "d MMM HH", "tt", "العربية", "🙂"] {
            bad(p, Kind::Date);
        }
        // Letras que Windows no conoce y palabras sin comillas.
        for p in ["YYYY-DD", "d de MMMM", "dd/MM/aaaa", "d MMM %s", "{d}{x}"] {
            bad(p, Kind::Date);
        }
        // Comillas sin cerrar, saltos de línea y controles de dirección.
        for p in [
            "d 'de MMMM",
            "d'",
            "d'''",
            "d\nM",
            "d\0M",
            "d\u{202e}M",
            "d\u{2067}M",
            "d\u{2028}M",
            "d'\r'M",
        ] {
            bad(p, Kind::Date);
        }
    }

    #[test]
    fn a_long_pattern_is_cut_and_says_so() {
        let long = format!("HH:mm'{}'", "a".repeat(200));
        assert_eq!(
            check(&long, Kind::Time),
            (None, Some(Problem::Invalid)),
            "cortado, sin cerrar la comilla"
        );
        let long = "dd/MM/yyyy ".repeat(9);
        let (p, why) = check(&long, Kind::Date);
        assert_eq!(why, Some(Problem::Long));
        assert_eq!(p.as_deref(), Some(long[..PATTERN_MAX].trim()));
        // Se cuentan letras, no bytes: cortar no parte ninguna.
        let (p, why) = check(&"d月".repeat(500), Kind::Date);
        assert_eq!((p.unwrap().chars().count(), why), (PATTERN_MAX, Some(Problem::Long)));
        assert_eq!(check(&"d".repeat(PATTERN_MAX), Kind::Date).1, None);
    }

    #[test]
    fn seconds_go_after_the_minutes() {
        let cases = [
            ("H:mm", "H:mm:ss"),
            ("h:mm tt", "h:mm:ss tt"),
            ("tt h:mm", "tt h:mm:ss"),
            ("H.mm", "H.mm.ss"),
            ("H'h'mm", "H'h'mm:ss"),
            ("H時mm分", "H時mm分ss秒"),
            ("HH", "HH"),
        ];
        for (without, with) in cases {
            if !with.contains('秒') {
                assert_eq!(with_seconds(without, true), with, "{without}");
            }
            assert_eq!(with_seconds(with, true), with, "{with}");
            assert_eq!(with_seconds(with, false), without, "{with}");
        }
        assert_eq!(with_seconds("ss:mm:HH", false), "mm:HH");
        assert_eq!(with_seconds("HH:mm:ss' s'", false), "HH:mm' s'");
        // Lo que los une a los minutos se va aunque lleve espacios; lo de
        // detrás, solo si es suyo.
        for (with, without) in [
            ("HH : mm : ss", "HH : mm"),
            ("HH mm ss", "HH mm"),
            ("h:mm ss tt", "h:mm tt"),
            ("h:mm tt ss", "h:mm tt"),
            ("H'h' mm'min' ss tt", "H'h' mm'min' tt"),
            ("HH' h 'mm' min 'ss' s'", "HH' h 'mm' min '"),
        ] {
            assert_eq!(with_seconds(with, false), without, "{with}");
        }
    }

    #[test]
    fn the_hour_takes_one_digit_or_two() {
        assert_eq!(hour_digits("H:mm", true), "HH:mm");
        assert_eq!(hour_digits("tt hh'h'mm", false), "tt h'h'mm");
    }

    #[test]
    fn dates_change_their_order_and_their_parts() {
        let s = DateStyle::default();
        for p in DATES {
            assert_eq!(s.apply(p, "/"), p, "sin nada elegido, el de Windows");
        }
        let ymd = DateStyle { order: Some("yMd"), ..s };
        assert_eq!(ymd.apply("dd/MM/yyyy", "/"), "yyyy/MM/dd");
        assert_eq!(ymd.apply("dddd, d' de 'MMMM' de 'yyyy", "/"), "dddd, yyyy MMMM d");
        assert_eq!(ymd.apply("ddd d MMM", "/"), "ddd MMM d");
        let dmy = DateStyle { order: Some("dMy"), ..s };
        assert_eq!(dmy.apply("dddd, MMMM d, yyyy", "/"), "dddd, d MMMM yyyy");
        assert_eq!(dmy.apply("yyyy'年'M'月'd'日'", "/"), "d/M/yyyy");
        assert_eq!(dmy.apply("dd/MM/yyyy", "/"), "dd/MM/yyyy", "ya iba así");
        let dash = DateStyle { separator: Some("-"), ..s };
        assert_eq!(dash.apply("dd/MM/yyyy", "/"), "dd-MM-yyyy");
        assert_eq!(dash.apply("yyyy. MM. dd.", "."), "yyyy-MM-dd");
        assert_eq!(dash.apply("d MMMM yyyy", "/"), "d MMMM yyyy", "solo con el mes en número");
        let number = DateStyle { named: Some(false), ..s };
        assert_eq!(number.apply("dddd, d' de 'MMMM' de 'yyyy", "/"), "dddd, d/M/yyyy");
        assert_eq!(number.apply("ddd d MMM", "."), "ddd d.M");
        let name = DateStyle { named: Some(true), ..s };
        assert_eq!(name.apply("dd/MM/yyyy", "/"), "dd MMM yyyy");
        let short = DateStyle {
            long_year: Some(false),
            ..s
        };
        assert_eq!(short.apply("dd/MM/yyyy", "/"), "dd/MM/yy");
        let long = DateStyle {
            long_year: Some(true),
            ..s
        };
        assert_eq!(long.apply("d/M/yy", "/"), "d/M/yyyy");
        let all = DateStyle {
            order: Some("Mdy"),
            separator: Some("."),
            named: Some(false),
            long_year: Some(false),
        };
        assert_eq!(all.apply("dddd, d' de 'MMMM' de 'yyyy", "/"), "dddd, M.d.yy");
    }

    /// Ninguna mezcla pierde un campo, inventa otro ni deja comillas sueltas.
    #[test]
    fn no_style_loses_a_field() {
        let fields = |p: &str| {
            let mut f: Vec<char> = pieces(p)
                .iter()
                .filter_map(|x| match x {
                    Piece::Field(c, _) => Some(*c),
                    Piece::Lit(..) => None,
                })
                .collect();
            f.sort_unstable();
            f
        };
        for p in DATES {
            for order in [None, Some("dMy"), Some("Mdy"), Some("yMd")] {
                for separator in [None, Some("-"), Some(" ")] {
                    for named in [None, Some(true), Some(false)] {
                        for long_year in [None, Some(true), Some(false)] {
                            let s = DateStyle {
                                order,
                                separator,
                                named,
                                long_year,
                            };
                            let out = s.apply(p, "/");
                            assert_eq!(fields(&out), fields(p), "{p} {s:?} → {out}");
                            assert_eq!(s.apply(&out, "/"), out, "{p} {s:?}: otra vez, igual");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_separator_is_the_one_of_the_short_date() {
        for (p, sep) in [
            ("dd/MM/yyyy", "/"),
            ("d. M. yyyy", "."),
            ("yyyy-MM-dd", "-"),
            ("yyyy'年'M'月'd'日'", "/"),
            ("", "/"),
        ] {
            assert_eq!(separator_of(p), sep, "{p}");
        }
    }
}
