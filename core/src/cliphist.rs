//! El historial del portapapeles (spec
//! `superpowers/specs/2026-12-21-rustyfiles-portapapeles-design.md`, 3; D142).
//!
//! Solo texto. Las entradas fijadas no salen al llenarse la lista ni al
//! vaciarla. Vive en memoria; con "Guardar el historial" se escribe en
//! `clipboard.json`, aparte de `data.json`.

use crate::limits::{Limit, Limits};
use serde::{Deserialize, Serialize};

/// Lo que ocupan como mucho todos los textos juntos, en bytes: con cada
/// límite al máximo cabrían 240 MB (D187). Con los de siempre no se llega.
pub const BUDGET: usize = 8 * 1024 * 1024;
/// Como mucho tantos caracteres en la línea que se ve.
pub const LINE_CHARS: usize = 120;
/// La versión de `clipboard.json`.
pub const VERSION: u32 = 1;

/// Una entrada.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: u64,
    pub text: String,
    /// Cuándo se copió por última vez (segundos Unix).
    pub at: i64,
    #[serde(default)]
    pub pinned: bool,
    /// La línea que se ve (`line_of(text)`); no se guarda.
    #[serde(skip)]
    pub line: String,
}

/// El historial: la entrada más nueva primero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipHistory {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub items: Vec<Clip>,
    #[serde(default)]
    pub next_id: u64,
    /// Cuánto cabe: lo pone la app desde los ajustes (D187).
    #[serde(skip)]
    pub limits: Limits,
}

impl Default for ClipHistory {
    fn default() -> Self {
        Self {
            version: VERSION,
            items: Vec::new(),
            next_id: 1,
            limits: Limits::default(),
        }
    }
}

/// El texto de una entrada en una línea: los espacios y saltos seguidos se
/// juntan en uno, sin los de los bordes, y cortada con "…".
pub fn line_of(text: &str) -> String {
    let mut out = String::new();
    let mut n = 0usize;
    let mut cut = false;
    for word in text.split_whitespace() {
        for ch in (!out.is_empty()).then_some(' ').into_iter().chain(word.chars()) {
            if n == LINE_CHARS {
                cut = true;
                break;
            }
            out.push(ch);
            n += 1;
        }
        if cut {
            break;
        }
    }
    if cut {
        out.pop();
        out.push('…');
    }
    out
}

/// Lo que se guarda de un texto copiado: cortado a `max` caracteres, o
/// `None` si está vacío o solo son espacios.
pub fn keepable(text: &str, max: usize) -> Option<&str> {
    if text.trim().is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(max) {
        Some((at, _)) => &text[..at],
        None => text,
    })
}

impl ClipHistory {
    /// Apunta un texto copiado en `now`. Uno que ya está sube arriba (con su
    /// chincheta). Devuelve su id, o `None` si no se guarda (vacío).
    pub fn add(&mut self, text: &str, now: i64) -> Option<u64> {
        let cut = keepable(text, self.limits.get(Limit::ClipChars))?;
        // Primero el texto entero: una entrada de cuando el límite era mayor
        // sube arriba en vez de repetirse cortada.
        let find = |t: &str| self.items.iter().position(|c| c.text == t);
        if let Some(pos) = find(text).or_else(|| find(cut)) {
            let mut clip = self.items.remove(pos);
            clip.at = now;
            let id = clip.id;
            self.items.insert(0, clip);
            return Some(id);
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let line = line_of(cut);
        self.items.insert(
            0,
            Clip {
                id,
                text: cut.to_string(),
                at: now,
                pinned: false,
                line,
            },
        );
        self.trim();
        Some(id)
    }

    /// Quita las no fijadas más viejas que pasen del límite o de [`BUDGET`].
    /// Las fijadas solo se sueltan si pasan del máximo de seguridad o de la
    /// mitad del total, y eso solo lo trae un archivo editado a mano: bajar
    /// el límite no suelta ninguna (D187).
    fn trim(&mut self) {
        let (mut pinned, mut bytes) = (0, 0);
        for c in self.items.iter_mut().filter(|c| c.pinned) {
            if pinned == Limit::Pinned.ceiling() || bytes + c.text.len() > BUDGET / 2 {
                c.pinned = false;
            } else {
                pinned += 1;
                bytes += c.text.len();
            }
        }
        let (mut loose, max) = (0, self.limits.get(Limit::Clips));
        self.items.retain(|c| {
            if c.pinned {
                return true;
            }
            loose += 1;
            bytes += c.text.len();
            loose <= max && bytes <= BUDGET
        });
    }

    pub fn get(&self, id: u64) -> Option<&Clip> {
        self.items.iter().find(|c| c.id == id)
    }

    /// Fija o suelta una entrada. `false` si no está, si ya hay tantas
    /// fijadas como deja el límite o si pasarían de la mitad de [`BUDGET`].
    pub fn set_pinned(&mut self, id: u64, pinned: bool) -> bool {
        let full = self.pinned_count() >= self.limits.get(Limit::Pinned);
        let bytes: usize = self.items.iter().filter(|c| c.pinned).map(|c| c.text.len()).sum();
        match self.items.iter_mut().find(|c| c.id == id) {
            Some(c) if c.pinned == pinned => true,
            Some(c) if pinned && (full || bytes + c.text.len() > BUDGET / 2) => false,
            Some(c) => {
                c.pinned = pinned;
                true
            }
            None => false,
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|c| c.id != id);
    }

    /// Quita las no fijadas.
    pub fn clear_unpinned(&mut self) {
        self.items.retain(|c| c.pinned);
    }

    pub fn pinned_count(&self) -> usize {
        self.items.iter().filter(|c| c.pinned).count()
    }

    /// Las entradas en el orden de la página: las fijadas arriba, después el
    /// resto; dentro de cada grupo, la más nueva primero. Sin reservar.
    pub fn ordered(&self) -> impl Iterator<Item = &Clip> {
        self.items
            .iter()
            .filter(|c| c.pinned)
            .chain(self.items.iter().filter(|c| !c.pinned))
    }

    /// Repara lo leído de disco: quita vacías y repetidas, corta los textos
    /// en su máximo de seguridad, acota cuántas hay, rehace las líneas y los ids repetidos o a 0.
    pub fn sanitize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        let mut next = self.next_id.max(1);
        for c in &self.items {
            next = next.max(c.id.saturating_add(1));
        }
        self.items.retain_mut(|c| {
            let Some(len) = keepable(&c.text, Limit::ClipChars.ceiling()).map(str::len) else {
                return false;
            };
            c.text.truncate(len);
            if !seen.insert(c.text.clone()) {
                return false;
            }
            c.line = line_of(&c.text);
            if c.id == 0 || !ids.insert(c.id) {
                c.id = next;
                next += 1;
                ids.insert(c.id);
            }
            true
        });
        self.next_id = next;
        self.version = VERSION;
        self.trim();
    }
}

/// Cuánto hace que se copió, para la columna de la derecha: "ahora", "5 min",
/// "2 h", "ayer", "3 d" ("now" y "yesterday" en inglés).
pub fn age_label(now: i64, at: i64) -> String {
    let secs = (now - at).max(0);
    match secs {
        s if s < 60 => crate::t!("now").to_string(),
        s if s < 3600 => crate::i18n::minutes((s / 60) as u64),
        s if s < 86_400 => {
            let n = crate::locale::current().int((s / 3600) as u64);
            crate::tf!("{n} h", n)
        }
        s if s < 2 * 86_400 => crate::t!("yesterday").to_string(),
        s => {
            let n = crate::locale::current().int((s / 86_400) as u64);
            crate::tf!("{n} d", ctx = "days", n = n)
        }
    }
}

/// Cuántos hay, como se haya elegido (`Thing::ClipCount`): "4 copiados", "4" o
/// nada.
pub fn count_label(n: usize, how: usize) -> String {
    match how {
        1 => crate::locale::current().int(n as u64),
        2 => String::new(),
        _ => crate::tn!("{n} copied", "{n} copied", n),
    }
}

/// Lo de hace `secs` segundos como se haya elegido (`Thing::ClipAge`):
/// [`age_label`], lo mismo con sus minutos y según "Duraciones", la hora (o el
/// día) o nada.
pub fn age_label_as(secs: i64, now: &crate::datetime::LocalDateTime, how: usize) -> String {
    match how {
        1 if secs >= 60 => crate::resources::uptime_text(secs as u64),
        2 => crate::shown_as::moment(now, secs as f64),
        3 => String::new(),
        _ => age_label(secs, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_ITEMS: usize = 50;
    const MAX_PINNED: usize = 20;
    const MAX_CHARS: usize = 16_000;

    fn bytes(h: &ClipHistory) -> usize {
        h.items.iter().map(|c| c.text.len()).sum()
    }

    #[test]
    fn with_everything_at_the_top_the_history_never_passes_its_budget() {
        let mut h = ClipHistory::default();
        for l in [Limit::Clips, Limit::Pinned, Limit::ClipChars] {
            h.limits.set(l, l.ceiling() as u32);
        }
        // Cuatro bytes por carácter: lo peor que se puede copiar.
        let big = "\u{1F600}".repeat(100_000);
        let mut refused = 0;
        for i in 0..150 {
            let id = h.add(&format!("{i}{big}"), i).unwrap();
            assert_eq!(h.items[0].id, id, "la recién copiada siempre queda");
            refused += usize::from(!h.set_pinned(id, true));
            assert!(bytes(&h) <= BUDGET, "{} bytes", bytes(&h));
        }
        assert!(refused > 0 && h.pinned_count() == 10, "{} fijadas", h.pinned_count());
        assert!(h.items.iter().any(|c| !c.pinned), "queda sitio para copiar");
        // Y con muchas cortas se llega a los límites, no antes.
        let mut h = ClipHistory {
            limits: h.limits,
            ..Default::default()
        };
        for i in 0..700 {
            h.add(&format!("t{i}"), i);
        }
        assert_eq!(h.items.len(), 500);
    }

    #[test]
    fn the_usual_limits_never_reach_the_budget() {
        let mut h = ClipHistory::default();
        let big = "\u{1F600}".repeat(MAX_CHARS);
        for i in 0..(MAX_ITEMS + MAX_PINNED) {
            let id = h.add(&format!("{i:02}{big}"), i as i64).unwrap();
            if i < MAX_PINNED {
                assert!(h.set_pinned(id, true));
            }
        }
        assert_eq!(h.items.len(), MAX_ITEMS + MAX_PINNED);
    }

    #[test]
    fn lowering_the_limits_keeps_pins_and_long_texts() {
        let mut h = ClipHistory::default();
        let long = "a".repeat(10_000);
        let id = h.add(&long, 0).unwrap();
        for i in 0..30 {
            let id = h.add(&format!("t{i}"), i).unwrap();
            h.set_pinned(id, i < 10);
        }
        h.limits.set(Limit::Pinned, 5);
        h.limits.set(Limit::ClipChars, 4_000);
        h.sanitize();
        assert_eq!(h.pinned_count(), 10, "siguen fijadas");
        assert!(!h.set_pinned(id, true), "pero no se fija otra");
        assert_eq!(h.get(id).unwrap().text.len(), 10_000);
        // Volver a copiarla la sube entera; no deja otra cortada.
        let n = h.items.len();
        assert_eq!(h.add(&long, 99), Some(id));
        assert_eq!((h.items.len(), h.items[0].text.len()), (n, 10_000));
        assert_eq!(h.items[h.items.len() - 1].text, "t0");
        let other = h.add(&"b".repeat(10_000), 100).unwrap();
        assert_eq!(h.get(other).unwrap().text.len(), 4_000);
        // Las sueltas de más salen con la copia siguiente.
        h.limits.set(Limit::Clips, 25);
        for i in 0..10 {
            h.add(&format!("u{i}"), 200);
        }
        assert_eq!(h.items.len(), 25 + 10);
    }

    #[test]
    fn a_hostile_history_is_cut_on_load() {
        let items: Vec<Clip> = (0..150)
            .map(|i| Clip {
                id: i + 1,
                text: format!("{i}{}", "x".repeat(200_000)),
                at: 0,
                pinned: true,
                line: String::new(),
            })
            .collect();
        let mut h = ClipHistory {
            items,
            ..Default::default()
        };
        h.sanitize();
        assert!(h.pinned_count() <= Limit::Pinned.ceiling());
        assert!(bytes(&h) <= BUDGET);
        assert!(h.items.iter().all(|c| c.text.chars().count() <= Limit::ClipChars.ceiling()));
    }

    #[test]
    fn lines_collapse_whitespace_and_are_cut() {
        assert_eq!(line_of("  hola\n\n  mundo\t!  "), "hola mundo !");
        let long = "a".repeat(LINE_CHARS + 10);
        let l = line_of(&long);
        assert_eq!(l.chars().count(), LINE_CHARS);
        assert!(l.ends_with('…'));
        assert_eq!(line_of(&"é".repeat(LINE_CHARS)), "é".repeat(LINE_CHARS), "justo cabe: sin cortar");
    }

    #[test]
    fn blank_text_is_not_kept_and_long_text_is_cut() {
        assert_eq!(keepable("", MAX_CHARS), None);
        assert_eq!(keepable(" \r\n\t ", MAX_CHARS), None);
        assert_eq!(keepable("x", MAX_CHARS), Some("x"));
        assert_eq!(keepable(" x ", MAX_CHARS), Some(" x "), "se guarda tal cual se copió");
        let big = "ñ".repeat(MAX_CHARS + 5);
        assert_eq!(keepable(&big, MAX_CHARS).unwrap().chars().count(), MAX_CHARS);
    }

    #[test]
    fn newest_first_and_no_repeats() {
        let mut h = ClipHistory::default();
        let a = h.add("uno", 10).unwrap();
        let b = h.add("dos", 20).unwrap();
        assert_ne!(a, b);
        assert_eq!(h.items[0].text, "dos");
        assert_eq!(h.items[0].line, "dos");
        assert_eq!(h.add("uno", 30), Some(a), "el repetido conserva su id");
        assert_eq!(h.items.len(), 2);
        assert_eq!(h.items[0].text, "uno");
        assert_eq!(h.items[0].at, 30);
        assert_eq!(h.add("   ", 40), None);
        assert_eq!(h.items.len(), 2);
    }

    #[test]
    fn a_full_list_drops_the_oldest_unpinned() {
        let mut h = ClipHistory::default();
        let first = h.add("primero", 0).unwrap();
        assert!(h.set_pinned(first, true));
        let second = h.add("segundo", 1).unwrap();
        for i in 0..MAX_ITEMS {
            h.add(&format!("t{i}"), 2 + i as i64);
        }
        assert!(h.get(first).is_some(), "la fijada se queda");
        assert!(h.get(second).is_none(), "la más vieja sin fijar sale");
        assert_eq!(h.items.iter().filter(|c| !c.pinned).count(), MAX_ITEMS);
    }

    #[test]
    fn a_repeated_pinned_copy_stays_pinned() {
        let mut h = ClipHistory::default();
        let id = h.add("fija", 0).unwrap();
        h.set_pinned(id, true);
        h.add("otra", 1);
        h.add("fija", 2);
        assert!(h.get(id).unwrap().pinned);
    }

    #[test]
    fn pins_have_a_limit() {
        let mut h = ClipHistory::default();
        let ids: Vec<u64> = (0..=MAX_PINNED).map(|i| h.add(&format!("p{i}"), i as i64).unwrap()).collect();
        for id in &ids[..MAX_PINNED] {
            assert!(h.set_pinned(*id, true));
        }
        assert!(!h.set_pinned(ids[MAX_PINNED], true), "ya hay MAX_PINNED");
        assert!(h.set_pinned(ids[0], false));
        assert!(h.set_pinned(ids[MAX_PINNED], true));
        assert!(!h.set_pinned(999, true), "una que no está");
    }

    #[test]
    fn pinned_come_first_in_the_page() {
        let mut h = ClipHistory::default();
        let a = h.add("a", 0).unwrap();
        h.add("b", 1);
        h.add("c", 2);
        h.set_pinned(a, true);
        let order: Vec<&str> = h.ordered().map(|c| c.text.as_str()).collect();
        assert_eq!(order, ["a", "c", "b"]);
    }

    #[test]
    fn clearing_keeps_the_pinned() {
        let mut h = ClipHistory::default();
        let a = h.add("a", 0).unwrap();
        h.add("b", 1);
        h.set_pinned(a, true);
        h.clear_unpinned();
        assert_eq!(h.items.len(), 1);
        h.remove(a);
        assert!(h.items.is_empty());
    }

    #[test]
    fn what_is_read_from_disk_is_repaired() {
        let json = r#"{"version":1,"next_id":2,"items":[
            {"id":1,"text":"hola\nmundo","at":5,"pinned":true},
            {"id":1,"text":"otra","at":4},
            {"id":0,"text":"  ","at":3},
            {"id":7,"text":"hola\nmundo","at":2}
        ]}"#;
        let mut h: ClipHistory = serde_json::from_str(json).unwrap();
        h.sanitize();
        let texts: Vec<&str> = h.items.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["hola\nmundo", "otra"], "sin vacías ni repetidas");
        assert_eq!(h.items[0].line, "hola mundo");
        assert_ne!(h.items[0].id, h.items[1].id, "ids sin repetir");
        assert!(h.items.iter().all(|c| c.id != 0 && c.id < h.next_id));
        let id = h.add("nueva", 9).unwrap();
        assert_eq!(h.items.iter().filter(|c| c.id == id).count(), 1);
    }

    #[test]
    fn too_many_on_disk_are_trimmed() {
        let mut h = ClipHistory::default();
        let pins = Limit::Pinned.ceiling();
        for i in 0..(pins + MAX_ITEMS + 10) {
            h.items.push(Clip {
                id: i as u64 + 1,
                text: format!("t{i}"),
                at: 0,
                pinned: i < pins + 5,
                line: String::new(),
            });
        }
        h.sanitize();
        assert_eq!(h.pinned_count(), pins);
        assert!(h.items.iter().filter(|c| !c.pinned).count() <= MAX_ITEMS);
    }

    #[test]
    fn ages_read_naturally() {
        assert_eq!(age_label(100, 100), "ahora");
        assert_eq!(age_label(100, 50), "ahora");
        assert_eq!(age_label(1000, 1000 - 5 * 60), "5 min");
        assert_eq!(age_label(10_000, 10_000 - 2 * 3600), "2 h");
        assert_eq!(age_label(200_000, 200_000 - 30 * 3600), "ayer");
        assert_eq!(age_label(1_000_000, 1_000_000 - 3 * 86_400), "3 d");
        assert_eq!(age_label(0, 100), "ahora", "un reloj que fue hacia atrás");
    }

    #[test]
    fn ages_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        assert_eq!(age_label(100, 90), "now");
        assert_eq!(age_label(1_000_000, 1_000_000 - 90_000), "yesterday");
    }
}
