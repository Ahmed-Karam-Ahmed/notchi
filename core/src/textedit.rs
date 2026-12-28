//! El campo de texto de una línea (spec del planificador, 6.6): el texto, el
//! cursor y la selección, sin nada de pantalla. La app mide dónde cae cada
//! carácter y dibuja; aquí se decide qué hace cada tecla y cada pulsación.

/// Hacia dónde se mueve el cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Home,
    End,
}

impl Motion {
    /// La misma tecla en un texto que se escribe de derecha a izquierda
    /// (`rtl`): la flecha izquierda lleva a la letra siguiente.
    pub fn reading(self, rtl: bool) -> Motion {
        match self {
            Motion::Left if rtl => Motion::Right,
            Motion::Right if rtl => Motion::Left,
            m => m,
        }
    }
}

/// El texto de un campo con su cursor y su selección (de `anchor` a `caret`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    chars: Vec<char>,
    caret: usize,
    anchor: usize,
    max_chars: usize,
    /// Dónde puede ir el cursor (una entrada por frontera): fuera de un emoji
    /// compuesto (D71). Sin ella, en cualquier frontera.
    stops: Option<Vec<bool>>,
}

/// Cuántas letras se miran más allá de las que caben al cortar un pegado.
const LOOK_AHEAD: usize = 64;

impl TextEdit {
    /// Un campo con `text` (limpio y cortado a `max_chars`), el cursor al
    /// final y sin selección.
    pub fn new(text: &str, max_chars: usize) -> Self {
        let mut e = Self {
            chars: Vec::new(),
            caret: 0,
            anchor: 0,
            max_chars,
            stops: None,
        };
        e.set_text(text);
        e
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Posición del cursor, en caracteres.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// La selección (inicio, fin), o `None` si está vacía.
    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.anchor != self.caret).then(|| (self.anchor.min(self.caret), self.anchor.max(self.caret)))
    }

    /// Dónde puede ir el cursor, una entrada por frontera (`cluster_starts`).
    /// Una lista de otro largo se ignora; cualquier cambio de texto la quita
    /// hasta el siguiente frame.
    pub fn set_stops(&mut self, starts: Vec<bool>) {
        self.stops = (starts.len() == self.chars.len() + 1).then_some(starts);
    }

    /// Si el texto cambió desde `set_stops`.
    pub fn needs_stops(&self) -> bool {
        self.stops.is_none()
    }

    fn allowed(&self, i: usize) -> bool {
        self.stops.as_ref().is_none_or(|s| s.get(i).copied().unwrap_or(true))
    }

    /// La frontera permitida anterior a `i` (0 si no hay).
    fn prev_stop(&self, i: usize) -> usize {
        (0..i).rev().find(|j| self.allowed(*j)).unwrap_or(0)
    }

    /// La frontera permitida siguiente a `i` (el final si no hay).
    fn next_stop(&self, i: usize) -> usize {
        (i + 1..=self.chars.len()).find(|j| self.allowed(*j)).unwrap_or(self.chars.len())
    }

    /// `i`, o si cae dentro de un clúster, su principio (el más cercano en x:
    /// dentro de un clúster todas las fronteras tienen la x de su principio).
    fn snap(&self, i: usize) -> usize {
        let i = i.min(self.chars.len());
        if self.allowed(i) {
            i
        } else {
            self.prev_stop(i)
        }
    }

    /// Lo que admite el campo desde ahora. No corta lo que ya hay: un texto
    /// más largo que un límite que bajó solo puede menguar (D187).
    pub fn set_max(&mut self, max_chars: usize) {
        self.max_chars = max_chars.max(self.chars.len());
    }

    /// La página cambió el texto: cursor al final, sin selección.
    pub fn set_text(&mut self, s: &str) {
        self.chars = clean(s).chars().take(self.max_chars).collect();
        self.caret = self.chars.len();
        self.anchor = self.caret;
        self.stops = None;
    }

    /// Escribe o pega `s` en lugar de la selección: lo limpia y mete lo que
    /// quepa. Devuelve si cambió el texto.
    pub fn insert(&mut self, s: &str) -> bool {
        let removed = self.remove_selection();
        let room = self.max_chars.saturating_sub(self.chars.len());
        let add: Vec<char> = clean(s).chars().take(room).collect();
        let n = add.len();
        self.chars.splice(self.caret..self.caret, add);
        self.caret += n;
        self.anchor = self.caret;
        if n > 0 {
            self.stops = None;
        }
        removed || n > 0
    }

    /// Pega `s` como [`TextEdit::insert`], pero si no cabe entero lo corta
    /// entre grupos de letras: medio emoji o una sílaba sin su vocal son otro
    /// texto. `starts` da las fronteras de un texto (`cluster_starts`) y solo
    /// se llama si hay que cortar.
    pub fn paste(&mut self, s: &str, starts: impl FnOnce(&str) -> Vec<bool>) -> bool {
        let s = clean(s);
        let (a, b) = self.selection().unwrap_or((0, 0));
        let room = self.max_chars.saturating_sub(self.chars.len() - (b - a));
        if s.chars().count() <= room {
            return self.insert(&s);
        }
        // Maquetar un portapapeles entero son decenas de milisegundos: basta
        // con lo que cabe y el final de su última letra.
        let starts = starts(&s.chars().take(room + LOOK_AHEAD).collect::<String>());
        let cut = (0..=room).rev().find(|i| starts.get(*i).copied().unwrap_or(true)).unwrap_or(0);
        // Ni la primera letra: lo seleccionado se queda.
        cut > 0 && self.insert(&s.chars().take(cut).collect::<String>())
    }

    /// Retroceso: la selección, o lo de antes del cursor (un emoji compuesto
    /// entero).
    pub fn backspace(&mut self) -> bool {
        let (from, to) = self.selection().unwrap_or_else(|| (self.prev_stop(self.caret), self.caret));
        self.erase(from, to)
    }

    /// Supr: la selección, o lo de después del cursor (un emoji compuesto
    /// entero).
    pub fn delete(&mut self) -> bool {
        let (from, to) = self.selection().unwrap_or_else(|| (self.caret, self.next_stop(self.caret)));
        self.erase(from, to)
    }

    /// Mueve el cursor; con `extend` (Mayús) la selección crece desde el
    /// ancla. Sin `extend` y con selección, Izquierda y Derecha la cierran
    /// en su inicio o en su fin.
    pub fn move_caret(&mut self, m: Motion, extend: bool) {
        let to = match (m, self.selection(), extend) {
            (Motion::Left, Some((a, _)), false) => a,
            (Motion::Right, Some((_, b)), false) => b,
            (Motion::Left, ..) => self.prev_stop(self.caret),
            (Motion::Right, ..) => self.next_stop(self.caret),
            (Motion::Home, ..) => 0,
            (Motion::End, ..) => self.chars.len(),
        };
        self.place(to, extend);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.chars.len();
    }

    pub fn selected_text(&self) -> String {
        match self.selection() {
            Some((a, b)) => self.chars[a..b].iter().collect(),
            None => String::new(),
        }
    }

    /// Ctrl+X: quita la selección y la devuelve.
    pub fn cut(&mut self) -> Option<String> {
        let s = self.selected_text();
        self.remove_selection().then_some(s)
    }

    /// Una pulsación del ratón en el carácter `idx`; con `extend` (Mayús)
    /// la selección va desde el ancla.
    pub fn place(&mut self, idx: usize, extend: bool) {
        self.caret = self.snap(idx);
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Arrastrar con el botón pulsado: el cursor sigue al ratón, el ancla se queda.
    pub fn drag_to(&mut self, idx: usize) {
        self.caret = self.snap(idx);
    }

    fn remove_selection(&mut self) -> bool {
        self.selection().is_some_and(|(from, to)| self.erase(from, to))
    }

    /// Quita lo que va de `from` a `to` y deja ahí el cursor; dice si había algo.
    fn erase(&mut self, from: usize, to: usize) -> bool {
        if from >= to {
            return false;
        }
        self.chars.drain(from..to);
        self.caret = from;
        self.anchor = from;
        self.stops = None;
        true
    }
}

/// Dónde puede ir el cursor: en las fronteras de carácter que empiezan un
/// grupo de DirectWrite (`clusters`, el largo de cada uno en UTF-16,
/// `Canvas::text_clusters`), no dentro de un emoji compuesto (❤️, tonos de
/// piel, ZWJ), ni entre lo que DirectWrite separa y se ve como una letra: las
/// dos mitades de una bandera, sus etiquetas (la de Escocia) y los jamos de una sílaba
/// coreana. Los grupos no dependen de la dirección del texto, así que en
/// hebreo o árabe cada letra sigue siendo una parada (D71, D76). Si no cuadran
/// con el texto, todas lo son.
pub fn cluster_starts(text: &str, clusters: &[u16]) -> Vec<bool> {
    let bounds = utf16_boundaries(text);
    let all = vec![true; bounds.len()];
    let mut starts = Vec::with_capacity(clusters.len() + 1);
    let mut at = 0u32;
    starts.push(at);
    for len in clusters {
        at += u32::from(*len);
        starts.push(at);
    }
    if bounds.last() != starts.last() {
        return all;
    }
    let mut out: Vec<bool> = bounds.iter().map(|b| starts.binary_search(b).is_ok()).collect();
    // Las letras regionales van de dos en dos: cuántas seguidas hay antes.
    let mut flags = 0;
    let mut before = '\0';
    for (i, c) in text.chars().enumerate() {
        let regional = ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
        let tag = ('\u{E0020}'..='\u{E007F}').contains(&c);
        if i > 0 && (tag || (regional && flags % 2 == 1) || jamos_join(before, c)) {
            out[i] = false;
        }
        flags = if regional { flags + 1 } else { 0 };
        before = c;
    }
    out
}

/// Si `b` sigue la sílaba coreana de `a`: consonante, vocal y consonante
/// final, sueltas o con lo primero ya compuesto.
fn jamos_join(a: char, b: char) -> bool {
    let (a, b) = (a as u32, b as u32);
    let lead = |c| matches!(c, 0x1100..=0x115F | 0xA960..=0xA97C);
    let vowel = |c| matches!(c, 0x1160..=0x11A7 | 0xD7B0..=0xD7C6);
    let tail = |c| matches!(c, 0x11A8..=0x11FF | 0xD7CB..=0xD7FB);
    let whole = |c| matches!(c, 0xAC00..=0xD7A3);
    let open = |c| whole(c) && (c - 0xAC00) % 28 == 0;
    match b {
        _ if lead(b) || whole(b) => lead(a),
        _ if vowel(b) => lead(a) || vowel(a) || open(a),
        _ if tail(b) => vowel(a) || tail(a) || whole(a),
        _ => false,
    }
}

/// Lo que entra en un campo de una línea: los saltos de línea, los
/// separadores de línea y de párrafo (U+2028, U+2029) y los tabuladores
/// pasan a un espacio (`"\r\n"` a uno solo) y los demás caracteres de
/// control se quitan.
pub fn clean(s: &str) -> String {
    s.replace("\r\n", " ")
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// El índice UTF-16 de cada frontera de carácter de `s` (uno más que
/// caracteres): DirectWrite cuenta en UTF-16.
pub fn utf16_boundaries(s: &str) -> Vec<u32> {
    let mut out = Vec::with_capacity(s.len() + 1);
    let mut at = 0u32;
    out.push(0);
    for c in s.chars() {
        at += c.len_utf16() as u32;
        out.push(at);
    }
    out
}

/// La frontera de carácter más cercana a `x` (`stops`: la x de cada una).
pub fn index_at_x(stops: &[f32], x: f32) -> usize {
    let mut best = 0;
    for (i, s) in stops.iter().enumerate() {
        if (s - x).abs() < (stops[best] - x).abs() {
            best = i;
        }
    }
    best
}

/// Las franjas, de izquierda a derecha, que tapa la selección de `a` a `b`
/// (`boxes`: el principio y el ancho de cada carácter). En un texto que mezcla
/// sentidos, lo seguido puede verse en trozos sueltos.
pub fn selection_spans(boxes: &[(f32, f32)], a: usize, b: usize) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = boxes.get(a..b).unwrap_or_default().to_vec();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    spans.dedup_by(|next, prev| {
        let joined = next.0 <= prev.0 + prev.1 + 0.5;
        if joined {
            prev.1 = prev.1.max(next.0 + next.1 - prev.0);
        }
        joined
    });
    spans
}

/// Margen que se deja entre el cursor y el borde al desplazar el texto.
pub const SCROLL_MARGIN: f32 = 8.0;

/// El desplazamiento horizontal que deja el cursor (en `caret_x`) a la vista
/// de un campo de `view_w` con un texto de `content_w`, cambiando lo menos
/// posible desde `scroll`.
pub fn scroll_to_show(caret_x: f32, scroll: f32, view_w: f32, content_w: f32) -> f32 {
    let max = (content_w + SCROLL_MARGIN - view_w).max(0.0);
    let s = if caret_x - scroll > view_w - SCROLL_MARGIN {
        caret_x - view_w + SCROLL_MARGIN
    } else if caret_x - scroll < SCROLL_MARGIN {
        caret_x - SCROLL_MARGIN
    } else {
        scroll
    };
    s.clamp(0.0, max)
}

/// [`scroll_to_show`] en un texto que se lee de derecha a izquierda (`rtl`): la
/// holgura del cursor va al final, a la izquierda, y el principio se queda
/// pegado a su lado.
pub fn scroll_to_read(caret_x: f32, scroll: f32, view_w: f32, content_w: f32, rtl: bool) -> f32 {
    if !rtl {
        return scroll_to_show(caret_x, scroll, view_w, content_w);
    }
    // Lo mismo, contado desde la derecha.
    let hidden = content_w - view_w;
    if hidden <= 0.0 {
        return 0.0;
    }
    hidden - scroll_to_show(content_w - caret_x, hidden - scroll, view_w, content_w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_read_from_the_right_scrolls_as_the_mirror_of_the_other() {
        let (view, content) = (180.0, 300.0);
        // Al principio (a la derecha), quieto; al final, con su holgura.
        assert_eq!(scroll_to_read(300.0, 120.0, view, content, true), 120.0);
        assert_eq!(scroll_to_read(0.0, 120.0, view, content, true), -SCROLL_MARGIN);
        for (caret, scroll) in [(0.0, 0.0), (90.0, 40.0), (250.0, 0.0), (300.0, 10.0)] {
            let ltr = scroll_to_read(caret, scroll, view, content, false);
            let rtl = scroll_to_read(content - caret, content - view - scroll, view, content, true);
            assert_eq!(rtl, content - view - ltr);
        }
        // Si cabe, no se desplaza.
        assert_eq!(scroll_to_read(179.0, 0.0, view, 179.0, true), 0.0);
    }

    #[test]
    fn insert_cleans_newlines_and_respects_max() {
        let mut e = TextEdit::new("", 10);
        assert!(e.insert("uno\r\ndos\tx"));
        assert_eq!(e.text(), "uno dos x");
        assert_eq!(e.caret(), 9);
        assert!(e.insert("abcdef"));
        assert_eq!(e.text(), "uno dos xa");
        assert!(!e.insert("z"));
        assert_eq!(e.text(), "uno dos xa");
    }

    #[test]
    fn a_paste_that_does_not_fit_is_cut_between_groups() {
        // "ab❤️": con sitio para tres, el corazón no entra a medias.
        let text = "ab\u{2764}\u{FE0F}";
        let starts = |_: &str| vec![true, true, true, false, true];
        let mut e = TextEdit::new("", 3);
        assert!(e.paste(text, starts));
        assert_eq!(e.text(), "ab");
        // Lo seleccionado deja su sitio.
        let mut e = TextEdit::new("xyz", 4);
        e.select_all();
        assert!(e.paste(text, |_| unreachable!("cabe entero")));
        assert_eq!(e.text(), text);
        // Ni el primer grupo cabe: lo seleccionado se queda.
        let mut e = TextEdit::new("xyz", 3);
        e.move_caret(Motion::Left, true);
        assert!(!e.paste("\u{2764}\u{FE0F}", |_| vec![true, false, true]));
        assert_eq!((e.text().as_str(), e.selection()), ("xyz", Some((2, 3))));
        // Pegar nada sobre una selección la borra, como antes.
        assert!(e.paste("", |_| unreachable!()));
        assert_eq!(e.text(), "xy");
        // De un texto enorme solo se miran las letras que podrían entrar.
        let mut e = TextEdit::new("", 10);
        assert!(e.paste(&"a".repeat(500_000), |s| {
            assert_eq!(s.len(), 10 + LOOK_AHEAD);
            vec![true; s.len() + 1]
        }));
        assert_eq!(e.len(), 10);
        // Lleno: ni cambia ni se rompe.
        let mut e = TextEdit::new("xyz", 3);
        assert!(!e.paste(text, starts));
        assert_eq!(e.text(), "xyz");
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut e = TextEdit::new("hola mundo", 200);
        e.select_all();
        assert!(e.insert("x"));
        assert_eq!(e.text(), "x");
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn shift_arrows_extend_and_plain_arrows_collapse() {
        let mut e = TextEdit::new("abcd", 200);
        e.move_caret(Motion::Left, true);
        e.move_caret(Motion::Left, true);
        assert_eq!(e.selection(), Some((2, 4)));
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 2);
        assert_eq!(e.selection(), None);
        e.move_caret(Motion::Right, true);
        assert_eq!(e.selection(), Some((2, 3)));
        e.move_caret(Motion::Right, false);
        assert_eq!(e.caret(), 3);
        assert_eq!(e.selection(), None);
        e.move_caret(Motion::Home, true);
        assert_eq!(e.selection(), Some((0, 3)));
        e.move_caret(Motion::End, false);
        assert_eq!(e.caret(), 4);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn backspace_and_delete_remove_the_selection_first() {
        let mut e = TextEdit::new("abcd", 200);
        e.place(1, false);
        e.drag_to(3);
        assert!(e.backspace());
        assert_eq!(e.text(), "ad");
        assert_eq!(e.caret(), 1);
        e.move_caret(Motion::End, false);
        assert!(!e.delete());
        assert!(e.backspace());
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn cut_returns_the_selected_text() {
        let mut e = TextEdit::new("hola mundo", 200);
        e.place(0, false);
        e.drag_to(4);
        assert_eq!(e.selected_text(), "hola");
        assert_eq!(e.cut(), Some("hola".to_string()));
        assert_eq!(e.text(), " mundo");
        assert_eq!(e.cut(), None);
    }

    #[test]
    fn shift_click_extends_from_the_anchor() {
        let mut e = TextEdit::new("abcdef", 200);
        e.place(1, false);
        e.place(4, true);
        assert_eq!(e.selection(), Some((1, 4)));
        e.place(2, false);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn set_text_moves_the_caret_to_the_end() {
        let mut e = TextEdit::new("hola", 200);
        e.select_all();
        e.set_text("xy");
        assert_eq!(e.text(), "xy");
        assert_eq!(e.caret(), 2);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn a_text_over_a_lowered_limit_can_only_shrink() {
        let mut e = TextEdit::new("abcdefgh", 8);
        e.set_max(4);
        assert_eq!(e.text(), "abcdefgh", "bajar el límite no corta");
        assert!(!e.insert("x"));
        e.backspace();
        e.set_max(4);
        assert!(!e.insert("x"), "lo que mengua no vuelve a crecer");
        for _ in 0..4 {
            e.backspace();
        }
        e.set_max(4);
        assert!(e.insert("xyz"));
        assert_eq!(e.text(), "abcx");
    }

    #[test]
    fn new_cuts_to_max_and_cleans() {
        let e = TextEdit::new("a\nbcdef", 4);
        assert_eq!(e.text(), "a bc");
        assert_eq!(e.len(), 4);
        assert!(!e.is_empty());
        assert_eq!(clean("x\u{7}y\r\nz"), "xy z");
    }

    #[test]
    fn utf16_boundaries_count_surrogate_pairs() {
        assert_eq!(utf16_boundaries("a😀b"), vec![0, 1, 3, 4]);
        assert_eq!(utf16_boundaries(""), vec![0]);
        assert_eq!(utf16_boundaries("ñ"), vec![0, 1]);
    }

    #[test]
    fn index_at_x_picks_the_nearest_boundary() {
        let stops = [0.0, 10.0, 20.0, 30.0];
        assert_eq!(index_at_x(&stops, -5.0), 0);
        assert_eq!(index_at_x(&stops, 4.0), 0);
        assert_eq!(index_at_x(&stops, 6.0), 1);
        assert_eq!(index_at_x(&stops, 26.0), 3);
        assert_eq!(index_at_x(&stops, 99.0), 3);
    }

    #[test]
    fn scroll_keeps_the_caret_in_view() {
        assert_eq!(scroll_to_show(50.0, 0.0, 100.0, 300.0), 0.0);
        assert_eq!(scroll_to_show(150.0, 0.0, 100.0, 300.0), 58.0);
        // Dentro de la vista y lejos de los bordes: no se mueve.
        assert_eq!(scroll_to_show(100.0, 58.0, 100.0, 300.0), 58.0);
        // A 2 px del borde izquierdo: vuelve lo justo para dejar el margen.
        assert_eq!(scroll_to_show(60.0, 58.0, 100.0, 300.0), 52.0);
        assert_eq!(scroll_to_show(20.0, 58.0, 100.0, 300.0), 12.0);
        for caret in [0.0, 40.0, 80.0] {
            assert_eq!(scroll_to_show(caret, 30.0, 100.0, 80.0), 0.0);
        }
    }

    #[test]
    fn cursor_skips_the_inside_of_a_cluster() {
        // "a" y "❤️" (corazón + selector de variante): la frontera 2 cae dentro
        // del emoji: DirectWrite da dos grupos, de 1 y 2 unidades UTF-16.
        let stops = cluster_starts("a\u{2764}\u{FE0F}", &[1, 2]);
        assert_eq!(stops, vec![true, true, false, true]);
        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 1);
        e.move_caret(Motion::Right, true);
        assert_eq!(e.selection(), Some((1, 3)));

        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        assert!(e.backspace());
        assert_eq!(e.text(), "a");

        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        e.place(2, false);
        assert_eq!(e.caret(), 1);
        e.drag_to(2);
        assert_eq!(e.caret(), 1);
        assert!(e.delete());
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn what_directwrite_splits_is_still_one_letter() {
        // Los grupos que da DirectWrite de verdad (el test del campo en `app`
        // los pide) y cuántos caracteres tiene cada letra que se ve.
        let flags = "\u{1F1EA}\u{1F1F8}\u{1F1EB}\u{1F1F7}\u{1F1EF}";
        let scotland = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}";
        let cases: [(&str, &[u16], &[usize]); 11] = [
            // Dos banderas y una letra regional suelta.
            (flags, &[2; 5], &[2, 2, 1]),
            (scotland, &[2; 7], &[7]),
            // "한국" descompuesto, y una sílaba hecha con su consonante final
            // aparte.
            ("\u{1112}\u{1161}\u{11AB}\u{1100}\u{116E}\u{11A8}", &[1; 6], &[3, 3]),
            ("\u{D558}\u{11AB}\u{AC00}", &[1; 3], &[2, 1]),
            // Dos sílabas enteras no se juntan.
            ("\u{D55C}\u{AD6D}", &[1; 2], &[1, 1]),
            // Lo que ya venía junto.
            ("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", &[8], &[5]),
            ("\u{1F44D}\u{1F3FD}", &[4], &[2]),
            ("1\u{FE0F}\u{20E3}", &[3], &[3]),
            ("\u{E17}\u{E35}\u{E48}", &[3], &[3]),
            ("\u{939}\u{93F}", &[2], &[2]),
            // Una letra regional entre otras.
            ("a\u{1F1EA}b", &[1, 2, 1], &[1, 1, 1]),
        ];
        for (text, clusters, letters) in cases {
            let starts = cluster_starts(text, clusters);
            let mut want = vec![false; text.chars().count() + 1];
            let mut at = 0;
            want[0] = true;
            for n in letters {
                at += n;
                want[at] = true;
            }
            assert_eq!(starts, want, "{text}");
        }
    }

    #[test]
    fn right_to_left_letters_are_one_stop_each() {
        // En hebreo la x de las fronteras baja; cada letra es su propio grupo.
        let text = "Call \u{05D0}\u{05DE}\u{05D0} now";
        assert_eq!(cluster_starts(text, &[1; 12]), vec![true; 13]);
        let mut e = TextEdit::new("\u{05E9}\u{05DC}\u{05D5}\u{05DD}", 200);
        e.set_stops(cluster_starts(&e.text(), &[1, 1, 1, 1]));
        assert!(e.backspace());
        assert_eq!(e.text(), "\u{05E9}\u{05DC}\u{05D5}");
    }

    #[test]
    fn the_arrows_follow_the_reading_of_the_text() {
        assert_eq!(Motion::Left.reading(false), Motion::Left);
        assert_eq!(Motion::Left.reading(true), Motion::Right);
        assert_eq!(Motion::Right.reading(true), Motion::Left);
        // El principio es el principio en los dos.
        assert_eq!(Motion::Home.reading(true), Motion::Home);
        assert_eq!(Motion::End.reading(true), Motion::End);
    }

    #[test]
    fn a_selection_is_one_strip_unless_the_text_mixes_directions() {
        let left = [(0.0, 10.0), (10.0, 5.0), (15.0, 10.0)];
        assert_eq!(selection_spans(&left, 0, 3), [(0.0, 25.0)]);
        assert_eq!(selection_spans(&left, 1, 2), [(10.0, 5.0)]);
        // Un emoji compuesto: sus dos caracteres dan la misma caja.
        assert_eq!(selection_spans(&[(0.0, 10.0), (10.0, 18.0), (10.0, 18.0)], 0, 3), [(0.0, 28.0)]);
        // De derecha a izquierda.
        let right = [(20.0, 10.0), (10.0, 10.0), (0.0, 10.0)];
        assert_eq!(selection_spans(&right, 0, 2), [(10.0, 20.0)]);
        // "ab" y dos letras hebreas: la primera se ve al final.
        let mixed = [(0.0, 10.0), (10.0, 10.0), (30.0, 10.0), (20.0, 10.0)];
        assert_eq!(selection_spans(&mixed, 0, 4), [(0.0, 40.0)]);
        assert_eq!(selection_spans(&mixed, 1, 3), [(10.0, 10.0), (30.0, 10.0)]);
        assert!(selection_spans(&mixed, 2, 2).is_empty());
    }

    #[test]
    fn clusters_count_utf16_units() {
        // 😀 son dos unidades UTF-16 y un solo carácter: un grupo de 2.
        assert_eq!(cluster_starts("a\u{1F600}b", &[1, 2, 1]), vec![true; 4]);
        // Una familia ZWJ (mujer, ZWJ, niña): 5 unidades, 3 caracteres, un grupo.
        assert_eq!(cluster_starts("\u{1F469}\u{200D}\u{1F467}", &[5]), vec![true, false, false, true]);
        // Grupos que no cuadran con el texto (DirectWrite falló): todo vale.
        assert_eq!(cluster_starts("ab", &[]), vec![true; 3]);
        assert_eq!(cluster_starts("ab", &[1, 5]), vec![true; 3]);
        assert_eq!(cluster_starts("", &[]), vec![true]);
    }

    #[test]
    fn stops_are_dropped_after_an_edit() {
        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(cluster_starts("a\u{2764}\u{FE0F}", &[1, 2]));
        assert!(e.insert("b"));
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 3);
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 2);
        // Una lista de fronteras de otro largo no vale.
        e.set_stops(vec![true; 2]);
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 1);
    }

    #[test]
    fn line_and_paragraph_separators_become_spaces() {
        assert_eq!(clean("a\u{2028}b\u{2029}c"), "a b c");
    }
}
