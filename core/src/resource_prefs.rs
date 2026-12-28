//! El grupo `resources` de `settings.json` (v26): la página "Recursos del
//! sistema" y lo que miden sus piezas (spec
//! `docs/superpowers/specs/2026-12-24-recursos-del-sistema-design.md`, 5).
//! Está entero desde la fase R3, menos `net` (R6, D470).
//!
//! También, lo que este PC tiene repetido y se puede elegir ([`Parts`]) y qué
//! se ha elegido ([`Picks`]).

use crate::resources::{history_of, speed_text, Kind, Kinds, Limits, Page, Show, Units, View, WINDOWS_DRIVE};
use serde::Serialize;
use serde_json::Value as Json;

/// Cada cuánto se mide, en segundos, con la página abierta y cerrada.
pub const EVERY_S: [u32; 3] = [1, 2, 5];
pub const CLOSED_EVERY_S: [u32; 4] = [2, 5, 10, 30];
/// Entre qué valores va un umbral.
pub const WARN_RANGE: (u8, u8) = (50, 100);
/// Letras de un nombre guardado, como mucho.
const NAME_MAX: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResourcePrefs {
    /// El nombre de la vista elegida: el de una que esta versión no pinta se
    /// guarda igual ([`ResourcePrefs::view`]).
    pub view: String,
    pub show: Show,
    pub every_s: u32,
    pub closed_every_s: u32,
    /// Seguir midiendo con la página cerrada (D375).
    pub keep_measuring: bool,
    /// La red, en bits.
    pub net_bits: bool,
    pub warn: bool,
    pub warn_load: u8,
    pub warn_memory: u8,
    pub warn_space: u8,
    /// La gráfica (su nombre), el disco (su letra) y el adaptador de red (su
    /// nombre) elegidos; vacío, lo que toque. Son de este PC: ni se exportan ni
    /// se importan.
    pub gpu: String,
    pub disk: String,
    pub net: String,
}

/// De qué se elige uno cuando el PC tiene varios.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    Gpu,
    Disk,
    Net,
}

/// Lo que este PC tiene, por su nombre: lo mira la app con Configuración
/// abierta por algo de esto, una vez (D471).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub gpus: Vec<String>,
    /// Las letras de los discos fijos, sin la del de Windows.
    pub disks: Vec<String>,
    /// Los adaptadores de red físicos.
    pub nets: Vec<String>,
    /// La letra del disco de Windows; `None`, no se ha mirado.
    pub windows: Option<char>,
    /// Los recursos que no da.
    pub gone: Kinds,
}

/// Lo elegido, para el muestreador.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picks {
    pub gpu: String,
    pub disk: String,
    pub net: String,
}

impl Parts {
    /// Un PC inventado con dos de cada, para las pruebas visibles: ni miran el
    /// de verdad ni enseñan sus nombres.
    pub fn example() -> Self {
        let names = |all: [&str; 2]| all.map(String::from).to_vec();
        Self {
            gpus: names(["Notchi Graphics 100", "Notchi Graphics 200 Laptop GPU"]),
            disks: vec!["D".into()],
            nets: names(["Ethernet", "Wi-Fi"]),
            windows: Some(WINDOWS_DRIVE),
            gone: Kinds::NONE,
        }
    }

    /// Lo que ha encontrado la app: `there`, un bit por letra de disco; `fixed`,
    /// si una es de un disco del PC; `active`, si se lee su actividad.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn found(
        gpus: Vec<(String, u64)>,
        nets: Vec<(String, u64)>,
        windows: char,
        there: u32,
        fixed: fn(char) -> bool,
        active: fn(char) -> bool,
    ) -> Self {
        let mut p = Self {
            windows: Some(windows),
            ..Self::default()
        };
        p.gpus.extend(gpus.into_iter().map(|g| g.0));
        p.nets.extend(nets.into_iter().map(|n| n.0));
        let mut works = active(windows);
        for i in 0..26u8 {
            let d = char::from(b'A' + i);
            if there >> i & 1 == 1 && d != windows && fixed(d) {
                works = works || active(d);
                p.disks.push(d.into());
            }
        }
        if !works {
            p.gone = Kinds::of(&[Kind::Disk]);
        }
        p
    }

    fn names(&self, pick: PartKind) -> &[String] {
        match pick {
            PartKind::Gpu => &self.gpus,
            PartKind::Disk => &self.disks,
            PartKind::Net => &self.nets,
        }
    }
}

impl Picks {
    /// Los recursos que se leen de otro sitio con `other`.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn changed(&self, other: &Picks) -> Kinds {
        let kinds = |other: bool, k: &[Kind]| if other { Kinds::of(k) } else { Kinds::NONE };
        kinds(self.gpu != other.gpu, &[Kind::Gpu])
            .and(kinds(self.disk != other.disk, &[Kind::Disk, Kind::Space]))
            .and(kinds(self.net != other.net, &[Kind::Network]))
    }

    /// La letra del disco elegido.
    pub fn drive(&self) -> Option<char> {
        self.disk.chars().next()
    }
}

/// Pone su número a los nombres de `all` que se repiten ("X", "X (2)"): dos
/// gráficas iguales también se eligen por separado.
#[inline(never)] // aquí, optimizada para tamaño (D167)
pub fn apart(all: &mut [(String, u64)]) {
    // Desde el último: los de delante siguen como estaban.
    for i in (1..all.len()).rev() {
        let n = all[..i].iter().filter(|a| a.0 == all[i].0).count();
        if n > 0 {
            all[i].0 = format!("{} ({})", all[i].0, n + 1);
        }
    }
}

/// La letra de un disco escrita como se guarda; lo demás no es nada.
fn drive_letter(s: &str) -> String {
    match s.as_bytes() {
        [c] if c.is_ascii_alphabetic() => s.to_ascii_uppercase(),
        _ => String::new(),
    }
}

impl Default for ResourcePrefs {
    fn default() -> Self {
        Self::from_value(&Json::Null)
    }
}

impl ResourcePrefs {
    /// Lo que no se entiende toma el valor de serie, campo a campo (D103).
    pub fn from_value(v: &Json) -> Self {
        let on = |k: &str, or: bool| v.get(k).and_then(Json::as_bool).unwrap_or(or);
        let one_of = |k: &str, all: &[u32], or: u32| {
            let n = v.get(k).and_then(Json::as_u64);
            all.iter().copied().find(|x| Some(u64::from(*x)) == n).unwrap_or(or)
        };
        let warn = |k: &str, or: u8| {
            let n = v.get(k).and_then(Json::as_u64);
            n.map_or(or, |n| n.clamp(WARN_RANGE.0.into(), WARN_RANGE.1.into()) as u8)
        };
        let name = |k: &str| v.get(k).and_then(Json::as_str).filter(|s| s.len() <= NAME_MAX).unwrap_or_default();
        Self {
            view: match name("view") {
                "" => View::default().name().to_string(),
                other => other.to_string(),
            },
            show: Show::from_value(v.get("show").unwrap_or(&Json::Null)),
            every_s: one_of("every_s", &EVERY_S, 1),
            closed_every_s: one_of("closed_every_s", &CLOSED_EVERY_S, 5),
            keep_measuring: on("keep_measuring", false),
            net_bits: on("net_bits", false),
            warn: on("warn", true),
            warn_load: warn("warn_load", 90),
            warn_memory: warn("warn_memory", 85),
            warn_space: warn("warn_space", 90),
            gpu: name("gpu").to_string(),
            disk: drive_letter(name("disk")),
            net: name("net").to_string(),
        }
    }

    /// La vista que se pinta: la elegida, si esta versión la tiene.
    pub fn view(&self) -> View {
        View::from_name(&self.view).unwrap_or_default()
    }

    /// Los umbrales; `None`, sin avisos.
    pub fn limits(&self) -> Option<Limits> {
        self.warn.then_some(Limits {
            load: self.warn_load,
            memory: self.warn_memory,
            space: self.warn_space,
        })
    }

    /// Cómo se escriben los tamaños: como los del Estante, con la región.
    pub fn units(&self) -> Units {
        Units {
            size: crate::locale::current().file_size,
            bits: self.net_bits,
            ..Units::default()
        }
    }

    /// La página, para saber qué hay que medir. `on`, `pages.resources`.
    pub fn page(&self, on: bool) -> Page<'_> {
        Page {
            on,
            view: self.view(),
            show: self.show.kinds(),
            every_s: self.every_s,
            closed_every_s: self.closed_every_s,
            keep_measuring: self.keep_measuring,
        }
    }

    /// Si la vista elegida tiene alguna gráfica: sin ella, "Seguir midiendo"
    /// no hace nada.
    pub fn draws_history(&self) -> bool {
        !history_of(self.view(), self.show.kinds(), Kinds::NONE).is_empty()
    }

    /// "12 MB/s" y "100 Mb/s": la misma velocidad de las dos formas, en la
    /// unidad de los tamaños y con los números de la región.
    pub fn net_labels(&self) -> [String; 2] {
        [false, true].map(|bits| speed_text(12_500_000.0, Units { bits, ..self.units() }))
    }

    fn chosen(&self, pick: PartKind) -> &str {
        match pick {
            PartKind::Gpu => &self.gpu,
            PartKind::Disk => &self.disk,
            PartKind::Net => &self.net,
        }
    }

    /// Lo elegido.
    pub fn picks(&self) -> Picks {
        Picks {
            gpu: self.gpu.clone(),
            disk: self.disk.clone(),
            net: self.net.clone(),
        }
    }

    /// Si hay algo que elegir: más de uno, o uno guardado que ya no está y se
    /// tiene que poder quitar.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn several(&self, pick: PartKind, parts: &Parts) -> bool {
        let least = if pick == PartKind::Disk { 1 } else { 2 };
        parts.names(pick).len() >= least || !self.chosen(pick).is_empty()
    }

    /// Las opciones de `pick` y cuál está elegida: la automática, las de este
    /// PC y, si la guardada no está, también ella.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn options(&self, pick: PartKind, parts: &Parts) -> (Vec<String>, usize) {
        let auto = match pick {
            PartKind::Gpu => crate::t!("The busiest one").to_string(),
            PartKind::Disk => format!("Windows ({}:)", parts.windows.unwrap_or(WINDOWS_DRIVE)),
            PartKind::Net => crate::t!("Automatic").to_string(),
        };
        let written = |n: &String| if pick == PartKind::Disk { format!("{n}:") } else { n.clone() };
        let (names, chosen) = (parts.names(pick), self.chosen(pick).to_string());
        let mut out = vec![auto];
        out.extend(names.iter().map(written));
        if chosen.is_empty() {
            return (out, 0);
        }
        let at = names.iter().position(|n| *n == chosen).unwrap_or_else(|| {
            out.push(written(&chosen));
            names.len()
        });
        (out, at + 1)
    }

    /// Elige la opción `i` de [`ResourcePrefs::options`].
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn choose(&mut self, pick: PartKind, i: usize, parts: &Parts) {
        let name = match i {
            0 => Some(String::new()),
            _ => parts.names(pick).get(i - 1).cloned(),
        };
        // La que ya estaba y este PC no tiene: sigue.
        let Some(name) = name else { return };
        *match pick {
            PartKind::Gpu => &mut self.gpu,
            PartKind::Disk => &mut self.disk,
            PartKind::Net => &mut self.net,
        } = name;
    }

    /// Enseña `k`, detrás de los que ya salen, o lo quita.
    pub fn show_kind(&mut self, k: Kind, on: bool) {
        let mut kinds = self.show.kinds().to_vec();
        kinds.retain(|x| *x != k);
        if on {
            kinds.push(k);
        }
        self.show.set(&kinds);
    }

    /// Mueve el que está en `i` un puesto, hacia arriba (-1) o hacia abajo (1).
    pub fn shift(&mut self, i: usize, by: isize) {
        let mut kinds = self.show.kinds().to_vec();
        let to = i as isize + by;
        if i < kinds.len() && (0..kinds.len() as isize).contains(&to) {
            kinds.swap(i, to as usize);
            self.show.set(&kinds);
        }
    }

    /// Sin lo que es de este PC, para exportarlo.
    pub fn portable(&self) -> Self {
        Self {
            gpu: String::new(),
            disk: String::new(),
            net: String::new(),
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn back(p: &ResourcePrefs) -> ResourcePrefs {
        ResourcePrefs::from_value(&serde_json::to_value(p).unwrap())
    }

    #[test]
    fn the_defaults_are_the_ones_the_owner_chose() {
        let p = ResourcePrefs::default();
        assert_eq!(p.view(), View::Mixed, "D373");
        assert_eq!(p.show.kinds(), [Kind::Cpu, Kind::Memory, Kind::Gpu, Kind::Network], "D374");
        assert!(!p.keep_measuring, "D375");
        assert_eq!((p.every_s, p.closed_every_s, p.net_bits), (1, 5, false));
        let limits = p.limits().unwrap();
        assert_eq!((limits.load, limits.memory, limits.space), (90, 85, 90));
        assert_eq!(p.picks(), Picks::default());
        assert_eq!(back(&p), p);
    }

    #[test]
    fn everything_goes_and_comes_back() {
        let v = json!({
            "view": "mixed", "show": ["disk", "cpu"], "every_s": 5, "closed_every_s": 30, "keep_measuring": true,
            "net_bits": true, "warn": false, "warn_load": 70, "warn_memory": 60, "warn_space": 95, "gpu": "a", "disk": "D", "net": "c"
        });
        let p = ResourcePrefs::from_value(&v);
        assert_eq!(serde_json::to_value(&p).unwrap(), v);
        assert_eq!((back(&p), p.limits()), (p.clone(), None));
        let page = p.page(true);
        assert!(page.on && page.keep_measuring && page.show == [Kind::Disk, Kind::Cpu]);
        let out = p.portable();
        assert!(out.picks() == Picks::default() && out.every_s == 5);
    }

    #[test]
    fn what_makes_no_sense_takes_its_default() {
        let odd = json!({
            "view": 3, "show": "cpu", "every_s": 3, "closed_every_s": -1, "keep_measuring": "x",
            "warn_load": 0, "warn_memory": 1000, "warn_space": null, "gpu": "x".repeat(NAME_MAX + 1),
            "disk": "C:\\", "net": ["Wi-Fi"]
        });
        let p = ResourcePrefs::from_value(&odd);
        let want = ResourcePrefs {
            warn_load: 50,
            warn_memory: 100,
            ..ResourcePrefs::default()
        };
        assert_eq!(p, want);
        assert_eq!(ResourcePrefs::from_value(&json!([1])), ResourcePrefs::default());
        for (written, read) in [("d", "D"), ("Z", "Z"), ("ñ", ""), ("7", ""), ("", ""), ("\u{202e}", "")] {
            assert_eq!(ResourcePrefs::from_value(&json!({ "disk": written })).disk, read, "{written:?}");
        }
    }

    #[test]
    fn there_is_something_to_choose_only_with_more_than_one() {
        let (mut p, one) = (
            ResourcePrefs::default(),
            Parts {
                gpus: vec!["A".into()],
                nets: vec!["Ethernet".into()],
                ..Parts::default()
            },
        );
        for pick in [PartKind::Gpu, PartKind::Disk, PartKind::Net] {
            assert!(!p.several(pick, &Parts::default()) && !p.several(pick, &one), "{pick:?}");
            assert!(p.several(pick, &Parts::example()), "{pick:?}");
        }
        // Una guardada que ya no está se puede quitar.
        p.gpu = "B".into();
        assert!(p.several(PartKind::Gpu, &one));
        assert_eq!(p.options(PartKind::Gpu, &one).1, 2);
        assert_eq!(p.options(PartKind::Gpu, &one).0[1..], ["A", "B"]);
        p.choose(PartKind::Gpu, 2, &one);
        assert_eq!(p.gpu, "B", "la que ya estaba");
        p.choose(PartKind::Gpu, 0, &one);
        assert!(p.gpu.is_empty() && !p.several(PartKind::Gpu, &one));
    }

    #[test]
    fn choosing_and_reading_the_choice_agree() {
        let parts = Parts::example();
        for pick in [PartKind::Gpu, PartKind::Disk, PartKind::Net] {
            let mut p = ResourcePrefs::default();
            let (all, at) = p.options(pick, &parts);
            assert_eq!(at, 0, "{pick:?}");
            for i in (0..all.len()).rev() {
                p.choose(pick, i, &parts);
                assert_eq!(p.options(pick, &parts), (all.clone(), i));
                assert_eq!(back(&p), p);
            }
            assert_eq!(p, ResourcePrefs::default());
        }
        let mut p = ResourcePrefs::default();
        assert_eq!(p.options(PartKind::Disk, &parts).0, ["Windows (C:)", "D:"]);
        p.choose(PartKind::Disk, 1, &parts);
        assert_eq!((p.disk.as_str(), p.picks().drive()), ("D", Some('D')));
    }

    #[test]
    fn a_choice_only_touches_what_it_reads() {
        let picks = |gpu: &str, disk: &str, net: &str| Picks {
            gpu: gpu.into(),
            disk: disk.into(),
            net: net.into(),
        };
        let was = picks("a", "D", "b");
        assert!(was.changed(&was).is_empty());
        assert_eq!(was.changed(&picks("x", "D", "b")), Kinds::of(&[Kind::Gpu]));
        assert_eq!(was.changed(&picks("a", "", "b")), Kinds::of(&[Kind::Disk, Kind::Space]));
        assert_eq!(was.changed(&picks("a", "D", "")), Kinds::of(&[Kind::Network]));
    }

    fn names(all: &[&str]) -> Vec<String> {
        all.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn what_is_found_in_this_pc_becomes_the_choices() {
        let one = |n: &str| vec![(n.to_string(), 7)];
        // A y C, fijos; D, de red. La actividad solo se lee de A.
        let p = Parts::found(one("G"), one("Wi-Fi"), 'C', 0b1101, |d| d != 'D', |d| d == 'A');
        assert_eq!((p.gpus, p.nets, p.windows), (names(&["G"]), names(&["Wi-Fi"]), Some('C')));
        assert_eq!((p.disks, p.gone), (names(&["A"]), Kinds::NONE));
        let p = Parts::found(Vec::new(), Vec::new(), 'C', 0b100, |_| true, |_| false);
        assert_eq!((p.disks.len(), p.gone), (0, Kinds::of(&[Kind::Disk])));
    }

    #[test]
    fn two_of_the_same_are_told_apart() {
        let mut all: Vec<_> = names(&["A", "B", "A", "A"]).into_iter().zip(1..).collect();
        apart(&mut all);
        let all: Vec<_> = all.iter().map(|(n, id)| (n.as_str(), *id)).collect();
        assert_eq!(all, [("A", 1), ("B", 2), ("A (2)", 3), ("A (3)", 4)]);
    }

    #[test]
    fn keeping_on_measuring_only_makes_sense_with_a_chart() {
        let mut p = ResourcePrefs::default();
        assert!(p.draws_history());
        // En la Mixta la gráfica es del primero, y el tiempo encendido no tiene.
        p.show.set(&[Kind::Uptime, Kind::Cpu]);
        assert!(!p.draws_history());
        p.show.set(&[]);
        assert!(!p.draws_history());
    }

    #[test]
    fn the_same_speed_is_written_both_ways() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        assert_eq!(ResourcePrefs::default().net_labels(), ["12 MB/s", "100 Mb/s"]);
    }

    #[test]
    fn a_view_of_a_newer_version_is_kept_but_not_used() {
        let p = ResourcePrefs::from_value(&json!({ "view": "hologram" }));
        assert_eq!((p.view(), back(&p).view.as_str()), (View::Mixed, "hologram"));
        let p = ResourcePrefs::from_value(&json!({ "view": "graphs" }));
        assert_eq!(p.view(), View::Graphs);
    }

    #[test]
    fn the_list_is_changed_one_at_a_time() {
        use Kind::*;
        let mut p = ResourcePrefs::default();
        p.show_kind(Memory, false);
        p.show_kind(Disk, true);
        p.show_kind(Disk, true);
        assert_eq!(p.show.kinds(), [Cpu, Gpu, Network, Disk]);
        p.shift(3, -1);
        p.shift(0, -1);
        p.shift(3, 1);
        p.shift(9, -1);
        assert_eq!(p.show.kinds(), [Cpu, Gpu, Disk, Network]);
        for k in Kind::ALL {
            p.show_kind(k, false);
        }
        assert!(
            p.show.kinds().is_empty() && back(&p).show.kinds().is_empty(),
            "ninguno también vale"
        );
    }
}
