//! Los límites que elige el usuario (6.13 del plan de Configuración, D187):
//! cuántas cosas caben en el Estante, en el portapapeles o en Tareas, y lo
//! largos que son sus textos. Cada uno tiene un máximo de seguridad, para que
//! un `settings.json` editado a mano no agote la memoria.

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

/// Un límite. El orden es el de [`Limits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// Elementos del Estante.
    Shelf,
    /// Copias sin fijar del portapapeles.
    Clips,
    /// Copias fijadas.
    Pinned,
    /// Caracteres de cada copia.
    ClipChars,
    /// Listas de tareas.
    Lists,
    /// Tareas abiertas.
    Tasks,
    /// Caracteres del título de una tarea.
    Title,
    /// Caracteres de su nota.
    Note,
    /// Caracteres del nombre de una fase del Pomodoro.
    PhaseName,
}

/// Lo que vale y puede valer un límite.
struct Spec {
    /// Su clave en `limits`.
    key: &'static str,
    /// El de serie: lo que valía cuando estaba escrito en el código, menos en
    /// Tareas, que se quedó sin tope (D188).
    usual: u32,
    /// Mínimo, máximo de seguridad y paso del contador.
    range: (u32, u32, u32),
}

const fn spec(key: &'static str, usual: u32, range: (u32, u32, u32)) -> Spec {
    Spec { key, usual, range }
}

const SPECS: [Spec; 9] = [
    spec("shelf", 100, (25, 1_000, 25)),
    spec("clips", 50, (25, 500, 25)),
    spec("pinned", 20, (5, 100, 5)),
    spec("clip_chars", 16_000, (4_000, 100_000, 4_000)),
    spec("lists", 200, (1, 200, 1)),
    spec("tasks", 10_000, (50, 10_000, 50)),
    spec("title", 200, (50, 500, 50)),
    spec("note", 300, (100, 1_000, 100)),
    spec("phase_name", 24, (8, 60, 4)),
];

impl Limit {
    /// Mínimo, máximo de seguridad y paso.
    pub const fn range(self) -> (u32, u32, u32) {
        SPECS[self as usize].range
    }

    /// El máximo de seguridad: con él se lee lo guardado, sea cual sea el
    /// límite elegido, para que bajarlo no pierda nada.
    pub const fn ceiling(self) -> usize {
        self.range().1 as usize
    }
}

/// Los límites en uso, por el orden de [`Limit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits([u32; SPECS.len()]);

impl Default for Limits {
    /// Los de serie.
    fn default() -> Self {
        Self(SPECS.each_ref().map(|s| s.usual))
    }
}

impl Limits {
    pub fn get(&self, l: Limit) -> usize {
        self.0[l as usize] as usize
    }

    pub fn set(&mut self, l: Limit, v: u32) {
        self.0[l as usize] = v;
    }

    /// Los de la v16: ocho listas y doscientas tareas eran los de serie, así
    /// que quien los tiene no los eligió y pasa a los de ahora (D188).
    pub fn migrated(mut self) -> Self {
        for (l, was) in [(Limit::Lists, 8), (Limit::Tasks, 200)] {
            if self.get(l) == was {
                self.set(l, SPECS[l as usize].usual);
            }
        }
        self
    }

    /// Lee `limits` de `settings.json`: lo que falta o no es un número
    /// entero vale lo de serie.
    pub fn from_value(v: &Value) -> Self {
        Self(SPECS.each_ref().map(|s| {
            let n = v.get(s.key).and_then(Value::as_u64);
            n.map_or(s.usual, |n| n.min(u32::MAX as u64) as u32)
        }))
    }

    /// Cada uno entre su mínimo y su máximo de seguridad.
    pub fn sanitized(mut self) -> Self {
        for (v, s) in self.0.iter_mut().zip(&SPECS) {
            *v = (*v).clamp(s.range.0, s.range.1);
        }
        self
    }
}

impl Serialize for Limits {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(SPECS.len()))?;
        for (v, spec) in self.0.iter().zip(&SPECS) {
            m.serialize_entry(spec.key, v)?;
        }
        m.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Limit; 9] = [
        Limit::Shelf,
        Limit::Clips,
        Limit::Pinned,
        Limit::ClipChars,
        Limit::Lists,
        Limit::Tasks,
        Limit::Title,
        Limit::Note,
        Limit::PhaseName,
    ];

    #[test]
    fn the_usual_limits_are_the_ones_in_the_code_but_for_tasks() {
        let l = Limits::default();
        assert_eq!(ALL.map(|x| l.get(x)), [100, 50, 20, 16_000, 200, 10_000, 200, 300, 24]);
        assert_eq!(l.sanitized(), l, "y caben en sus rangos");
        // Las listas y las tareas, sin tope: el de seguridad (D188).
        for l in [Limit::Lists, Limit::Tasks] {
            assert_eq!(Limits::default().get(l), l.ceiling());
        }
    }

    #[test]
    fn every_step_starts_and_ends_on_the_counter() {
        for (i, l) in ALL.into_iter().enumerate() {
            assert_eq!(l as usize, i, "el orden es el de la tabla");
            let (min, max, step) = l.range();
            assert!(min < max && min % step == 0 && max % step == 0, "{l:?}");
            assert_eq!(SPECS[i].usual % step, 0, "{l:?}: subir y bajar vuelve al de siempre");
        }
    }

    #[test]
    fn limits_round_trip_by_name() {
        let mut l = Limits::default();
        for (i, x) in ALL.into_iter().enumerate() {
            l.set(x, x.range().0 + i as u32);
        }
        let v = serde_json::to_value(l).unwrap();
        assert_eq!(v["clip_chars"], 4_003);
        assert_eq!(v.as_object().unwrap().len(), ALL.len());
        assert_eq!(Limits::from_value(&v), l);
    }

    #[test]
    fn a_hostile_file_never_passes_the_ceilings() {
        for text in ["18446744073709551615", "4294967296", "999999999"] {
            let v: Value = serde_json::from_str(&format!(r#"{{"shelf":{text},"clip_chars":{text},"note":{text}}}"#)).unwrap();
            let l = Limits::from_value(&v).sanitized();
            assert_eq!(l.get(Limit::Shelf), Limit::Shelf.ceiling(), "{text}");
            assert_eq!(l.get(Limit::ClipChars), Limit::ClipChars.ceiling(), "{text}");
            assert_eq!(l.get(Limit::Note), Limit::Note.ceiling(), "{text}");
        }
        for text in ["-5", "1e300", "2.5", "\"900\"", "[9]", "null", "{\"a\":1}"] {
            let v: Value = serde_json::from_str(&format!(r#"{{"shelf":{text}}}"#)).unwrap();
            assert_eq!(Limits::from_value(&v).sanitized(), Limits::default(), "{text}");
        }
        for text in ["7", "[]", "null", "\"x\""] {
            assert_eq!(
                Limits::from_value(&serde_json::from_str(text).unwrap()),
                Limits::default(),
                "{text}"
            );
        }
        let zero = Limits::from_value(&serde_json::json!({"shelf": 0, "lists": 0})).sanitized();
        assert_eq!((zero.get(Limit::Shelf), zero.get(Limit::Lists)), (25, 1));
    }
}
