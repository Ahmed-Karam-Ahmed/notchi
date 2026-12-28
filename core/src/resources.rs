//! Cómo va el PC, sin llamadas a Windows: de dos lecturas a los porcentajes y
//! las velocidades, de ahí a las filas ya escritas de la página "Recursos del
//! sistema" y a las cifras del notch cerrado, y qué hay que medir según lo que
//! se ve. Diseño: `docs/superpowers/specs/2026-12-24-recursos-del-sistema-design.md`.
//!
//! Lo llena el muestreador (`services::resources` de la app) y lo pinta
//! `pages::resources`. Las horas (`at`, `now`) son segundos de un mismo reloj
//! que cuenta también lo que el PC pasa suspendido.

use crate::closed_formats::Format;
use crate::i18n::Text;
use crate::locale::{current, Durations, FileSize};
use crate::shelf::in_unit;
use serde::{Serialize, Serializer};
use serde_json::Value as Json;
use std::collections::VecDeque;
use std::rc::Rc;

/// Entre dos lecturas, más de esto es que no se medía (o que el PC dormía): lo
/// que salga no es "ahora". El ritmo más lento es de 30 s.
pub const MAX_GAP_S: f64 = 90.0;
/// Menos de esto es el mismo instante.
const MIN_GAP_S: f64 = 0.1;
/// Lecturas que se enseña "—" de lo que ha dejado de contestar.
const MISSES: u8 = 3;
/// Lo que tiene que durar una carga alta para avisar.
const HOLD_S: f64 = 10.0;
/// Lo mínimo contra lo que se mide la red, en bytes por segundo: un goteo no
/// parece llenarla.
const PEAK_MIN: f64 = 1_048_576.0;
/// Lo que se guarda del historial.
const SPAN_MS: u32 = 60_000;
const POINTS: usize = 64;
/// La segunda vuelta, tras la primera: hasta ella no hay cifras.
const QUICK_S: f64 = 0.3;
/// Lo mínimo entre dos vueltas cuando se añade un recurso.
const APART_S: f64 = 0.15;
/// Cada cuánto se lee el espacio de un disco, como mucho.
const SPACE_EVERY_S: u32 = 60;
/// Sin cifra todavía.
const NONE_YET: &str = "—";

// ------------------------------------------------------------ qué recursos

names! {
    /// Un recurso del PC: su nombre en `settings.json`, y el de la página y su
    /// sección de Configuración.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Cpu = "cpu" => Text::new("Processor"),
        Memory = "memory" => Text::new("Memory"),
        Gpu = "gpu" => Text::new("Graphics"),
        Network = "network" => Text::new("Network"),
        /// Lo ocupado que está el disco.
        Disk = "disk" => Text::new("Disk"),
        /// Lo lleno que está.
        Space = "space" => Text::new("Disk space"),
        Battery = "battery" => Text::new("Battery"),
        Uptime = "uptime" => Text::new("Uptime"),
    }
}

impl Kind {
    /// Los que tienen pieza en el notch cerrado. La gráfica no: leerla tiene
    /// abiertos unos 7 MB (D411). La batería ya tiene la suya.
    pub const PIECES: [Kind; 5] = [Kind::Cpu, Kind::Memory, Kind::Network, Kind::Disk, Kind::Space];

    /// Si su cifra sale de restar dos lecturas.
    pub fn needs_two(self) -> bool {
        matches!(self, Kind::Cpu | Kind::Gpu | Kind::Network | Kind::Disk)
    }
}

/// Unos cuantos recursos, sin orden ni repetidos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kinds(u8);

impl Kinds {
    pub const NONE: Kinds = Kinds(0);

    pub fn of(kinds: &[Kind]) -> Kinds {
        Kinds(kinds.iter().fold(0, |set, k| set | 1 << *k as u8))
    }

    pub fn has(self, k: Kind) -> bool {
        self.0 & 1 << k as u8 != 0
    }

    pub fn and(self, other: Kinds) -> Kinds {
        Kinds(self.0 | other.0)
    }

    pub fn without(self, k: Kind) -> Kinds {
        Kinds(self.0 & !(1 << k as u8))
    }

    /// De estos, los que tienen pieza.
    fn with_piece(self) -> Kinds {
        Kinds(self.0 & Kinds::of(&Kind::PIECES).0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Kind> {
        Kind::ALL.iter().copied().filter(move |k| self.has(*k))
    }
}

names! {
    /// Las cinco formas de ver la página (D371).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum View {
        /// El primero en grande, con su gráfica, y el resto en barras.
        #[default]
        Mixed = "mixed" => Text::ctx("view", "Mixed"),
        Bars = "bars" => Text::ctx("view", "Bars"),
        Figures = "figures" => Text::ctx("view", "Large figures"),
        Rings = "rings" => Text::ctx("view", "Rings"),
        Graphs = "graphs" => Text::ctx("view", "Graphs"),
    }
}

/// Qué recursos salen y en qué orden (`resources.show`). Los nombres que esta
/// versión no conoce no cuentan, pero se guardan: son de una más nueva.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Show {
    names: Vec<String>,
    kinds: Vec<Kind>,
}

/// Nombres desconocidos que se guardan, y sus letras, como mucho.
const STRANGERS: usize = 16;
const STRANGER_LEN: usize = 32;

impl Default for Show {
    fn default() -> Show {
        let mut s = Show {
            names: Vec::new(),
            kinds: Vec::new(),
        };
        s.set(&[Kind::Cpu, Kind::Memory, Kind::Gpu, Kind::Network]);
        s
    }
}

impl Show {
    /// Lo que no es una lista es la de serie; una vacía es "ninguno".
    pub fn from_value(v: &Json) -> Show {
        let Some(list) = v.as_array() else { return Show::default() };
        let mut s = Show {
            names: Vec::new(),
            kinds: Vec::new(),
        };
        for name in list.iter().filter_map(Json::as_str) {
            let known = Kind::from_name(name);
            let fits = known.is_some() || name.len() <= STRANGER_LEN && s.names.len() - s.kinds.len() < STRANGERS;
            if fits && !s.names.iter().any(|n| n == name) {
                s.names.push(name.to_string());
                s.kinds.extend(known);
            }
        }
        s
    }

    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    /// Cambia la lista; lo desconocido se queda detrás.
    pub fn set(&mut self, kinds: &[Kind]) {
        self.kinds.clear();
        for k in kinds {
            if !self.kinds.contains(k) {
                self.kinds.push(*k);
            }
        }
        self.names.retain(|n| Kind::from_name(n).is_none());
        self.names.splice(0..0, self.kinds.iter().map(|k| k.name().to_string()));
    }
}

impl Serialize for Show {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(&self.names)
    }
}

// ------------------------------------------------------------- lo que se lee

/// `GetSystemTimes`: lo parado y el total (núcleo, que ya lleva lo parado, más
/// usuario), en sus unidades.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle: u64,
    pub total: u64,
}

/// Bytes de la memoria o de un disco.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub free: u64,
    pub total: u64,
}

/// La gráfica: el motor más ocupado, de 0 a 100, que en la primera lectura, o
/// si Windows no da ninguno, no se sabe, y su memoria dedicada en uso, si la
/// dice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuLoad {
    pub load: Option<f64>,
    pub memory: Option<u64>,
}

/// Un adaptador de red conectado: su id (el LUID) y los bytes que lleva.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub id: u64,
    pub down: u64,
    pub up: u64,
}

/// `IOCTL_DISK_PERFORMANCE`: bytes leídos y escritos, y el tiempo parado con
/// la hora de su reloj, en las mismas unidades.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskTimes {
    pub bytes: u64,
    pub idle: u64,
    pub clock: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Charge {
    pub percent: u8,
    pub charging: bool,
}

/// Lo que contesta Windows de un recurso; `None`, que no lo da.
#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    Cpu(Option<CpuTimes>),
    Memory(Option<Room>),
    Gpu(Option<GpuLoad>),
    Network(Option<Vec<Link>>),
    Disk(Option<DiskTimes>),
    /// Con la letra de su unidad.
    Space(char, Option<Room>),
    Battery(Option<Charge>),
    /// Segundos desde que arrancó Windows.
    Uptime(u64),
}

impl Read {
    pub fn kind(&self) -> Kind {
        match self {
            Read::Cpu(_) => Kind::Cpu,
            Read::Memory(_) => Kind::Memory,
            Read::Gpu(_) => Kind::Gpu,
            Read::Network(_) => Kind::Network,
            Read::Disk(_) => Kind::Disk,
            Read::Space(..) => Kind::Space,
            Read::Battery(_) => Kind::Battery,
            Read::Uptime(_) => Kind::Uptime,
        }
    }

    /// Si este PC lo da.
    pub fn answered(&self) -> bool {
        !matches!(
            self,
            Read::Cpu(None)
                | Read::Memory(None)
                | Read::Gpu(None)
                | Read::Network(None)
                | Read::Disk(None)
                | Read::Space(_, None)
                | Read::Battery(None)
        )
    }
}

/// Una vuelta del muestreador: solo lo que tocaba leer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Raw {
    pub at: f64,
    pub reads: Vec<Read>,
}

/// Una foto de mentira, para las pruebas: dos lecturas separadas un segundo.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    /// Los segundos que hace de la última. Con varias fotos hacia atrás se
    /// llena la gráfica, o se cumplen los 10 s de un aviso.
    pub ago: f64,
    pub before: Vec<Read>,
    pub now: Vec<Read>,
}

impl Photo {
    /// `{"ago","cpu","memory":{"used","total"},"gpu":{"load","memory"},
    /// "network":{"down","up"},"disk":{"busy","bytes"},"space":{"drive",
    /// "used","total"},"battery":{"percent","charging"},"uptime"}`:
    /// porcentajes de 0 a 100, bytes, bytes por segundo y segundos. El recurso
    /// que no esté es que este PC no lo tiene.
    pub fn from_value(v: &Json) -> Photo {
        let num = |v: Option<&Json>, k: &str| Some(v?.get(k)?.as_f64()?.max(0.0));
        let part = |k: &str| v.get(k).filter(|x| x.is_object());
        let bytes = |v: Option<&Json>, k: &str| num(v, k).unwrap_or(0.0) as u64;
        // Una carga, en un reloj que va de 0 a 10 000 entre las dos lecturas.
        let idle = |load: f64| (10_000.0 - load.min(100.0) * 100.0) as u64;
        let room = |x: Option<&Json>| {
            let total = num(x, "total")? as u64;
            Some(Room {
                free: total.saturating_sub(bytes(x, "used")),
                total,
            })
        };
        let (cpu, net, disk, space, battery) = (num(Some(v), "cpu"), part("network"), part("disk"), part("space"), part("battery"));
        let mut before = Vec::new();
        before.extend(cpu.map(|_| Read::Cpu(Some(CpuTimes::default()))));
        before.extend(net.map(|_| Read::Network(Some(vec![Link::default()]))));
        before.extend(disk.map(|_| Read::Disk(Some(DiskTimes::default()))));
        let mut now = vec![
            Read::Cpu(cpu.map(|load| CpuTimes {
                idle: idle(load),
                total: 10_000,
            })),
            Read::Memory(room(part("memory"))),
            Read::Gpu(part("gpu").map(|g| GpuLoad {
                load: num(Some(g), "load"),
                memory: num(Some(g), "memory").map(|m| m as u64),
            })),
            Read::Network(net.map(|_| {
                vec![Link {
                    id: 0,
                    down: bytes(net, "down"),
                    up: bytes(net, "up"),
                }]
            })),
            Read::Disk(disk.map(|_| DiskTimes {
                bytes: bytes(disk, "bytes"),
                idle: idle(num(disk, "busy").unwrap_or(0.0)),
                clock: 10_000,
            })),
            Read::Space(
                space
                    .and_then(|s| s.get("drive")?.as_str()?.chars().next())
                    .unwrap_or(WINDOWS_DRIVE),
                room(space),
            ),
            Read::Battery(num(battery, "percent").map(|p| Charge {
                percent: p.min(100.0) as u8,
                charging: battery.and_then(|b| b.get("charging")?.as_bool()).unwrap_or(false),
            })),
        ];
        now.extend(num(Some(v), "uptime").map(|s| Read::Uptime(s as u64)));
        Photo {
            ago: num(Some(v), "ago").unwrap_or(0.0),
            before,
            now,
        }
    }
}

/// Cómo va un recurso. Los porcentajes, de 0 a 100; las velocidades, en bytes
/// por segundo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Cpu(f64),
    Memory(Room),
    Gpu { load: f64, memory: Option<u64> },
    Network { down: f64, up: f64 },
    Disk { busy: f64, bytes: f64 },
    Space(char, Room),
    Battery(Charge),
    Uptime(u64),
}

/// Lo que sale de una lectura.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    /// No contesta, o este PC no lo tiene.
    Gone,
    /// Contesta, pero hace falta otra lectura para tener una cifra.
    Waiting,
    Is(Value),
}

/// De la lectura de antes y la de ahora, cómo va cada recurso de la de ahora.
pub fn rates(prev: Option<&Raw>, next: &Raw) -> Vec<(Kind, Reading)> {
    let dt = prev.map_or(0.0, |p| next.at - p.at);
    let prev = prev.filter(|_| (MIN_GAP_S..=MAX_GAP_S).contains(&dt));
    let one = |now: &Read| {
        let before = prev.and_then(|p| p.reads.iter().find(|b| b.kind() == now.kind()));
        (now.kind(), rate(before, now, dt))
    };
    next.reads.iter().map(one).collect()
}

/// Lo que ha avanzado un contador; `None` si ha vuelto atrás (se reinició).
fn grown(before: u64, now: u64) -> Option<f64> {
    now.checked_sub(before).map(|d| d as f64)
}

/// Qué parte de `total` no estuvo parada, en tanto por ciento.
fn busy(idle: f64, total: f64) -> f64 {
    (100.0 - idle * 100.0 / total).clamp(0.0, 100.0)
}

fn rate(before: Option<&Read>, now: &Read, dt: f64) -> Reading {
    let room = |r: &Option<Room>| r.filter(|r| r.total > 0);
    let value = match now {
        Read::Cpu(Some(n)) => {
            let Some(Read::Cpu(Some(b))) = before else {
                return Reading::Waiting;
            };
            grown(b.idle, n.idle)
                .zip(grown(b.total, n.total).filter(|t| *t > 0.0))
                .map(|(idle, total)| Value::Cpu(busy(idle, total)))
        }
        Read::Memory(r) => match room(r) {
            Some(r) => Some(Value::Memory(r)),
            None => return Reading::Gone,
        },
        Read::Space(drive, r) => match room(r) {
            Some(r) => Some(Value::Space(*drive, r)),
            None => return Reading::Gone,
        },
        Read::Gpu(Some(g)) => g.load.map(|load| Value::Gpu { load, memory: g.memory }),
        Read::Network(Some(links)) => {
            let Some(Read::Network(Some(old))) = before else {
                return Reading::Waiting;
            };
            // Adaptador por adaptador: uno que se enchufa trae la cuenta de
            // antes, y sumada parecería tráfico de ahora.
            let (mut down, mut up, mut known) = (0.0, 0.0, links.is_empty());
            for n in links {
                let b = old.iter().find(|b| b.id == n.id);
                if let Some((d, u)) = b.and_then(|b| grown(b.down, n.down).zip(grown(b.up, n.up))) {
                    (down, up, known) = (down + d, up + u, true);
                }
            }
            known.then_some(Value::Network {
                down: down / dt,
                up: up / dt,
            })
        }
        Read::Disk(Some(n)) => {
            let Some(Read::Disk(Some(b))) = before else {
                return Reading::Waiting;
            };
            let clock = grown(b.clock, n.clock).filter(|c| *c > 0.0);
            grown(b.idle, n.idle)
                .zip(clock)
                .zip(grown(b.bytes, n.bytes))
                .map(|((idle, clock), bytes)| Value::Disk {
                    busy: busy(idle, clock),
                    bytes: bytes / dt,
                })
        }
        Read::Battery(Some(c)) => Some(Value::Battery(*c)),
        Read::Uptime(s) => Some(Value::Uptime(*s)),
        Read::Cpu(None) | Read::Gpu(None) | Read::Network(None) | Read::Disk(None) | Read::Battery(None) => return Reading::Gone,
    };
    value.map_or(Reading::Waiting, Reading::Is)
}

impl Room {
    fn used(self) -> f64 {
        self.total.saturating_sub(self.free) as f64
    }
}

impl Value {
    /// Lo que se apunta en su gráfica: de 0 a 100 o, en la red, la bajada.
    fn level(&self) -> f64 {
        match *self {
            Value::Cpu(load) | Value::Gpu { load, .. } | Value::Disk { busy: load, .. } => load,
            Value::Memory(r) | Value::Space(_, r) => r.used() * 100.0 / r.total as f64,
            Value::Network { down, .. } => down,
            Value::Battery(c) => f64::from(c.percent),
            Value::Uptime(_) => 0.0,
        }
    }
}

/// Un porcentaje sin decimales, de 0 a 100.
fn whole(percent: f64) -> u8 {
    percent.round().clamp(0.0, 100.0) as u8
}

// ------------------------------------------- lo que se recuerda de cada uno

/// La cifra tranquila: no cambia si el valor se mueve menos de dos puntos. Los
/// extremos se alcanzan siempre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Steady(Option<u8>);

impl Steady {
    pub fn show(&mut self, percent: f64) -> u8 {
        let n = whole(percent);
        let same = |old: &u8| old.abs_diff(n) < 2 && !matches!(n, 0 | 100);
        *self.0.insert(self.0.filter(same).unwrap_or(n))
    }
}

/// Un umbral que hay que pasar un rato seguido, por la hora de las lecturas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Alarm {
    since: Option<f64>,
    last: f64,
}

impl Alarm {
    /// Si avisa: `over` lleva al menos `hold` segundos.
    pub fn check(&mut self, over: bool, at: f64, hold: f64) -> bool {
        // Tras un rato sin medir, o con el reloj hacia atrás, de cero.
        if !over || !(0.0..=MAX_GAP_S).contains(&(at - self.last)) {
            self.since = None;
        }
        self.last = at;
        over && at - *self.since.get_or_insert(at) >= hold
    }
}

/// La mayor velocidad de red del último minuto, el que enseña su gráfica:
/// contra ella se miden su línea y su barra (D478). Con la mayor desde que se
/// empezó a medir, una descarga rápida las dejaba planas hasta cerrar la app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peak {
    /// Hora y velocidad de las que aún pueden ser la mayor: cada una es más
    /// lenta que la anterior, así que manda la primera.
    seen: VecDeque<(f64, f64)>,
}

impl Peak {
    pub fn see(&mut self, at: f64, speed: f64) {
        // Con el reloj hacia atrás, de cero.
        let recent = 0.0..=f64::from(SPAN_MS) / 1000.0;
        while self.seen.front().is_some_and(|s| !recent.contains(&(at - s.0))) {
            self.seen.pop_front();
        }
        if speed.is_nan() {
            return;
        }
        while self.seen.back().is_some_and(|s| s.1 <= speed) {
            self.seen.pop_back();
        }
        // Un tope por si las lecturas van muy seguidas, como en el historial.
        if self.seen.len() < POINTS {
            self.seen.push_back((at, speed));
        }
    }

    pub fn top(&self) -> f64 {
        self.seen.front().map_or(PEAK_MIN, |s| s.1.max(PEAK_MIN))
    }
}

/// Si un recurso está en este PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    /// Todavía no se le ha preguntado.
    #[default]
    New,
    Here,
    /// Contestaba y lleva estas lecturas sin hacerlo.
    Missing(u8),
    Gone,
}

impl Presence {
    pub fn answer(&mut self, ok: bool) {
        *self = match *self {
            _ if ok => Presence::Here,
            Presence::Here => Presence::Missing(1),
            Presence::Missing(n) if n < MISSES => Presence::Missing(n + 1),
            _ => Presence::Gone,
        };
    }

    /// Si no ocupa sitio.
    pub fn gone(self) -> bool {
        self == Presence::Gone
    }
}

#[derive(Clone, Copy, Debug)]
struct Point {
    value: f32,
    /// Milisegundos desde el anterior.
    gap: u16,
    /// Si se midió sin parar desde el anterior.
    joined: bool,
}

/// El último minuto de un recurso, sin reservar nada hasta el primer punto.
#[derive(Clone, Debug, Default)]
pub struct History {
    points: Vec<Point>,
    last: f64,
    every_s: u32,
}

/// Un punto de la gráfica.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    /// Segundos que hace, de 60 a 0.
    pub age: f32,
    pub value: f32,
    /// Si una línea lo une con el anterior.
    pub joined: bool,
}

impl History {
    /// Apunta `value`; `every_s` es cada cuánto se mide ahora.
    pub fn push(&mut self, at: f64, value: f32, every_s: u32) {
        let gap = at - self.last;
        if self.points.is_empty() {
            self.points.reserve_exact(POINTS);
        } else if gap == 0.0 {
            return;
        } else if !(0.0..=f64::from(SPAN_MS) / 1000.0).contains(&gap) {
            self.points.clear();
        }
        let first = self.points.is_empty();
        if self.points.len() == POINTS {
            self.points.remove(0);
        }
        self.points.push(Point {
            value,
            gap: if first { 0 } else { (gap * 1000.0).round() as u16 },
            // Una lectura perdida no es un hueco; ni cambiar de ritmo.
            joined: !first && gap <= 2.5 * f64::from(every_s.max(self.every_s)),
        });
        (self.last, self.every_s) = (at, every_s);
        while self.span() > SPAN_MS {
            self.points.remove(0);
        }
    }

    /// Milisegundos del primer punto al último.
    fn span(&self) -> u32 {
        self.points.iter().skip(1).map(|p| u32::from(p.gap)).sum()
    }

    /// Los puntos del último minuto, del más viejo al más nuevo.
    pub fn dots(&self, now: f64) -> impl Iterator<Item = Dot> + '_ {
        let since = (now - self.last).max(0.0) as f32;
        let mut ahead = self.span();
        let mut first = true;
        self.points.iter().enumerate().filter_map(move |(i, p)| {
            ahead -= if i == 0 { 0 } else { u32::from(p.gap) };
            let age = since + ahead as f32 / 1000.0;
            if age > SPAN_MS as f32 / 1000.0 {
                return None;
            }
            // El primero que se ve no se une con uno que ya no sale.
            let joined = p.joined && !first;
            first = false;
            Some(Dot {
                age,
                value: p.value,
                joined,
            })
        })
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Lo que ocupan sus puntos.
    pub fn bytes(&self) -> usize {
        self.points.capacity() * size_of::<Point>()
    }
}

// ------------------------------------------------------------ qué se mide

/// La página, como está en los ajustes.
#[derive(Clone, Copy, Debug)]
pub struct Page<'a> {
    pub on: bool,
    pub view: View,
    pub show: &'a [Kind],
    pub every_s: u32,
    pub closed_every_s: u32,
    pub keep_measuring: bool,
}

/// Lo que se ve en un notch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// La página, abierta y a la vista.
    pub page: bool,
    /// Las piezas que se están pintando de verdad, y las que se pintarían si
    /// este PC las diera.
    pub pieces: Kinds,
    /// Escondido por una ventana a pantalla completa.
    pub hidden: bool,
}

/// Lo que hay que medir.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub kinds: Kinds,
    pub every_s: u32,
    /// De cuáles se apunta el historial.
    pub history: Kinds,
}

/// Los recursos con gráfica en la vista `view`. `gone`, los que este PC no
/// tiene ([`Monitor::gone`]): en la Mixta, la gráfica es del primero que sale.
#[inline(never)] // aquí va optimizada para tamaño; dentro de `app`, no
pub fn history_of(view: View, show: &[Kind], gone: Kinds) -> Kinds {
    let mut there = show.iter().filter(|k| !gone.has(**k));
    let drawn = match view {
        View::Mixed => there.next().map_or(Kinds::NONE, |k| Kinds::of(&[*k])),
        View::Graphs => there.fold(Kinds::NONE, |all, k| all.and(Kinds::of(&[*k]))),
        View::Bars | View::Figures | View::Rings => Kinds::NONE,
    };
    drawn.without(Kind::Uptime)
}

/// Qué se mide con lo que se ve en todos los notches; `None`, nada, y el hilo
/// sobra. `away`: la sesión está bloqueada o la pantalla, apagada. No reserva
/// memoria: se puede preguntar en cada fotograma.
#[inline(never)]
pub fn needs(seen: &[Seen], away: bool, page: &Page, gone: Kinds) -> Option<Needs> {
    let mut out = Needs {
        every_s: u32::MAX,
        ..Needs::default()
    };
    let mut add = |kinds: Kinds, every_s: u32, history: Kinds| {
        if !kinds.is_empty() {
            out.kinds = out.kinds.and(kinds);
            out.every_s = out.every_s.min(every_s.max(1));
            out.history = out.history.and(history);
        }
    };
    let drawn = history_of(page.view, page.show, gone);
    for s in seen.iter().filter(|s| !s.hidden && !away) {
        if s.page && page.on {
            add(Kinds::of(page.show), page.every_s, drawn);
        }
        let pieces = s.pieces.with_piece();
        // Las que este PC no da se siguen pidiendo, por si vuelven; solas, o
        // con el espacio, una vez por minuto.
        let quiet = pieces.without(Kind::Space).0 & !gone.0 == 0;
        let every_s = if quiet { SPACE_EVERY_S } else { page.closed_every_s };
        add(pieces, every_s, Kinds::NONE);
        if page.on && page.keep_measuring {
            add(drawn, page.closed_every_s, drawn);
        }
    }
    if out.kinds == Kinds::of(&[Kind::Space]) {
        out.every_s = out.every_s.max(SPACE_EVERY_S);
    }
    (!out.kinds.is_empty()).then_some(out)
}

/// Lo que está a la vista de lo que se mide: con esto se decide si una lectura
/// pide un frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// En la página abierta.
    pub page: Kinds,
    /// En el notch cerrado.
    pub pieces: Kinds,
    /// Con gráfica: avanza en cada lectura, aunque la cifra no cambie.
    pub graphs: Kinds,
}

/// Lo que se ve en todos los notches, con lo mismo que recibe [`needs`]. Lo
/// que solo se mide para tener llena la gráfica no está: no se ve.
#[inline(never)]
pub fn shown(seen: &[Seen], away: bool, page: &Page, gone: Kinds) -> Shown {
    let mut out = Shown::default();
    for s in seen.iter().filter(|s| !s.hidden && !away) {
        if s.page && page.on {
            out.page = Kinds::of(page.show);
            out.graphs = history_of(page.view, page.show, gone);
        }
        out.pieces = out.pieces.and(s.pieces.with_piece());
    }
    out
}

/// Una vuelta ya hecha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Round {
    pub at: f64,
    /// Algún recurso se leyó por primera vez y necesita otra lectura.
    pub quick: bool,
}

impl Needs {
    /// Cuándo toca la vuelta siguiente. `new`, se ha pedido un recurso que aún
    /// no se ha leído.
    pub fn next_round(&self, last: Option<Round>, new: bool) -> f64 {
        let Some(last) = last else { return 0.0 };
        last.at
            + match (new, last.quick) {
                (true, _) => APART_S,
                (_, true) => QUICK_S,
                _ => f64::from(self.every_s),
            }
    }

    /// Si toca leer `k`, leído por última vez en `last`.
    pub fn due(&self, k: Kind, last: Option<f64>, now: f64) -> bool {
        let every = match k {
            Kind::Space => self.every_s.max(SPACE_EVERY_S),
            _ => self.every_s,
        };
        // Media vuelta de margen: el temporizador no es exacto.
        let slack = f64::from(self.every_s) / 2.0;
        self.kinds.has(k) && last.is_none_or(|l| now < l || now - l > f64::from(every) - slack)
    }
}

// --------------------------------------------------------------- las cifras

/// Cómo se escriben los tamaños y las velocidades.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Units {
    pub size: FileSize,
    /// La red, en bits.
    pub bits: bool,
    /// Cómo se escribe cada pieza del notch cerrado, por su sitio en
    /// [`Kind::ALL`]; en la página no cuenta.
    pub pieces: [Format; 8],
    /// Las filas de la página.
    pub rows: RowLook,
}

/// Cómo se escribe cada fila de la página (D540); de serie, como
/// siempre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowLook {
    /// 0, qué parte y "9,8 de 16 GB"; 1, "9,8 GB" y qué parte; 2, qué parte y
    /// lo libre.
    pub memory: u8,
    /// 0, qué parte y lo libre; 1, qué parte y "420 de 500 GB"; 2, "420 GB" y
    /// qué parte.
    pub space: u8,
    /// La red: 0, bajada y subida; 1, solo la bajada; 2, solo la subida.
    pub network: u8,
    /// Solo la cifra, sin lo que dice además.
    pub bare: bool,
    /// CPU, RAM y GPU en vez de su nombre.
    pub short: bool,
}

/// Los umbrales, en tanto por ciento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Procesador, gráfica y disco.
    pub load: u8,
    pub memory: u8,
    pub space: u8,
}

/// Cuántos KB tiene un MB.
fn thousand(size: FileSize) -> f64 {
    if size == FileSize::Decimal {
        1000.0
    } else {
        1024.0
    }
}

/// `v` en su escalón, de KB (1) a GB (3): sin llegar a cuatro cifras, para que
/// quepa siempre en el mismo sitio. En el último, las que haga falta.
fn scaled(v: f64, k: f64) -> (f64, usize) {
    let (mut n, mut step) = (v.max(0.0) / k, 1);
    while step < 3 && n.round() >= 1000.0 {
        (n, step) = (n / k, step + 1);
    }
    (n, step)
}

/// `"80"`, `"1,2"`, `"120"`: dos cifras o las que tenga, como los tamaños del
/// Estante.
fn number(n: f64, step: usize) -> String {
    let f = current();
    if step > 1 && n < 9.95 {
        f.decimal(n, 1)
    } else {
        f.int(n.round() as u64)
    }
}

fn in_bits(n: String, step: usize) -> String {
    match step {
        1 => crate::tf!("{n} kb", n),
        2 => crate::tf!("{n} Mb", n),
        _ => crate::tf!("{n} Gb", n),
    }
}

pub fn size_text(bytes: f64, u: Units) -> String {
    let (n, step) = scaled(bytes, thousand(u.size));
    in_unit(number(n, step), step, u.size == FileSize::Binary)
}

pub fn speed_text(bytes: f64, u: Units) -> String {
    let size = if u.bits {
        let (n, step) = scaled(bytes * 8.0, 1000.0);
        in_bits(number(n, step), step)
    } else {
        size_text(bytes, u)
    };
    crate::tf!("{size}/s", size)
}

pub fn uptime_text(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60);
    let f = current();
    let n = |n: u64| f.int(n);
    // Dos cifras con su unidad, una tras otra: así juntan las unidades de
    // tiempo todos los idiomas (CLDR), y no hace falta una frase.
    match (f.durations, d, h) {
        (Durations::Clock, ..) => crate::i18n::minutes(secs / 60),
        (_, 0, 0) => crate::i18n::minutes(m),
        (Durations::Letter, 0, _) => format!("{}h {}m", n(h), n(m)),
        (Durations::Letter, ..) => format!("{}d {}h", n(d), n(h)),
        (_, 0, _) => format!("{} {}", crate::tf!("{n} h", n = n(h)), crate::i18n::minutes(m)),
        _ => format!("{} {}", crate::tf!("{n} d", ctx = "days", n = n(d)), crate::tf!("{n} h", n = n(h))),
    }
}

/// `"9,8"` y `"16 GB"`: lo usado, en la unidad del total.
fn used_and_total(r: Room, u: Units) -> (String, String) {
    let k = thousand(u.size);
    let (total, step) = scaled(r.total as f64, k);
    let used = number(r.used() / k.powi(step as i32), step);
    (used, in_unit(number(total, step), step, u.size == FileSize::Binary))
}

/// `"9,8 de 16 GB"`.
fn used_text(r: Room, u: Units) -> String {
    let (n, total) = used_and_total(r, u);
    crate::tf!("{n} of {total}", n, total)
}

/// La pieza de la red en el formato `f`, con sus dos velocidades ya escritas.
fn net_text(f: Format, down: &str, up: &str) -> String {
    match f {
        Format::NoArrow => down.to_string(),
        Format::Up => up_text(up),
        Format::Both => format!("{} {}", down_text(down), up_text(up)),
        _ => down_text(down),
    }
}

/// La memoria o el disco en un formato de los que dicen cuánto y no qué parte.
fn room_text(f: Format, r: Room, u: Units) -> String {
    let free = || size_text(r.free as f64, u);
    match f {
        Format::OfTotal => {
            let (n, total) = used_and_total(r, u);
            format!("{n} / {total}")
        }
        Format::Free => crate::tf!("{size} free", size = free()),
        Format::FreeSize => free(),
        _ => size_text(r.used(), u),
    }
}

fn down_text(speed: &str) -> String {
    format!("↓ {speed}")
}

fn up_text(speed: &str) -> String {
    format!("↑ {speed}")
}

/// Las velocidades más largas, una por unidad: con menos se movería el notch.
fn widest_speeds(u: Units) -> [String; 3] {
    [1, 2, 3].map(|step| {
        let n = current().int(888);
        let size = if u.bits {
            in_bits(n, step)
        } else {
            in_unit(n, step, u.size == FileSize::Binary)
        };
        crate::tf!("{size}/s", size)
    })
}

/// Los textos más largos de la memoria o del disco en el formato `f`: con todo
/// ocupado, con todo libre y con un decimal. Sin haber leído cuánto hay, con lo
/// que suele haber.
fn widest_rooms(f: Format, k: Kind, room: Option<Room>, u: Units) -> Vec<String> {
    let usual = if k == Kind::Memory { 88 << 30 } else { 888 << 30 };
    let total = room.map_or(usual, |r| r.total);
    let short = (8.8 * (1u64 << 30) as f64) as u64;
    [total, short.min(total)]
        .map(|n| match f {
            Format::Free | Format::FreeSize => Room { free: n, total },
            _ => Room { free: total - n, total },
        })
        .map(|r| room_text(f, r, u))
        .into()
}

/// El disco de Windows, mientras no se sepa cuál se lee.
pub const WINDOWS_DRIVE: char = 'C';

/// La cifra de un recurso con su nombre corto; `None` si no tiene pieza. CPU y
/// RAM se escriben igual en todos los idiomas.
fn piece_text(k: Kind, drive: Option<char>, figure: &str) -> Option<String> {
    Some(match k {
        Kind::Cpu => format!("CPU {figure}"),
        Kind::Memory => format!("RAM {figure}"),
        Kind::Network => figure.to_string(),
        Kind::Disk => crate::tf!("Disk {percent}", percent = figure),
        Kind::Space => drive.map_or(figure.to_string(), |d| format!("{d}: {figure}")),
        Kind::Gpu | Kind::Battery | Kind::Uptime => return None,
    })
}

impl Kind {
    /// Su nombre o, con `short` y si la tiene, su sigla, igual en todos los
    /// idiomas.
    pub fn title(self, short: bool) -> &'static str {
        match self {
            Kind::Cpu if short => "CPU",
            Kind::Memory if short => "RAM",
            Kind::Gpu if short => "GPU",
            k => k.label(),
        }
    }
}

/// Una fila de la página, ya escrita.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    /// Con el nombre corto.
    pub short: bool,
    pub figure: String,
    /// La cifra es una cantidad con su unidad, y no una parte.
    pub sized: bool,
    pub detail: String,
    /// Lo lleno de su barra o de su anillo, de 0 a 100; `None`, no tiene.
    pub part: Option<u8>,
    /// Por encima de su umbral.
    pub high: bool,
}

/// La cifra corta de un recurso en el notch cerrado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Short {
    pub text: String,
    pub high: bool,
}

/// Una de las formas de una pieza.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    /// Con el icono del recurso delante.
    pub icon: bool,
    pub text: String,
    /// Los más largos que puede tener `text`: se reserva el ancho del mayor.
    pub widest: Vec<String>,
    /// La mínima: el signo de porcentaje deja su sitio al triángulo, por
    /// encima del umbral, y al tercer número, con un 100.
    pub tight: bool,
}

/// Una pieza con todo lo que hace falta para pintarla y para reservar su sitio.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// La del formato elegido y, detrás, las que la relevan cuando no cabe:
    /// `"CPU 42 %"`, `"42 %"` y la mínima.
    pub forms: Vec<Form>,
    /// `"42"`, para la mínima.
    pub number: String,
    pub high: bool,
    /// Puede avisar: guarda sitio para el triángulo.
    pub warns: bool,
    /// Hasta cuándo vale la cifra; `None`, no hay ninguna.
    pub until: Option<f64>,
}

/// Las piezas que se han pedido alguna vez; `None`, este PC no la da.
pub type Chips = Vec<(Kind, Option<Rc<Chip>>)>;

/// Lo que mide el triángulo de una pieza en esa forma, y con su hueco.
pub const fn chip_mark(tight: bool) -> (f32, f32) {
    if tight {
        (10.0, 12.0)
    } else {
        (12.0, 15.0)
    }
}

impl Chip {
    /// La pieza de `k` antes de medir nada: su sitio y "—". `None`, no tiene.
    pub fn blank(k: Kind, u: Units, warn: Option<Limits>) -> Option<Chip> {
        Chip::with(k, u, warn, None)
    }

    /// Si su cifra es de hace demasiado. No dice que ya no se mida: puede haber
    /// lecturas iguales después ([`Monitor::write_chips`] las cuenta).
    pub fn expired(&self, now: f64) -> bool {
        self.until.is_some_and(|t| now > t)
    }

    /// Su texto en la forma `f`.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn text<'a>(&'a self, f: &'a Form) -> &'a str {
        if f.tight && (self.high || f.text == crate::i18n::percent(100)) {
            &self.number
        } else {
            &f.text
        }
    }

    /// El sitio que pide esa forma, con `measure` para lo que mide un texto: el
    /// de su cifra más larga siempre, para que el notch no cambie de ancho con
    /// cada lectura.
    #[inline(never)]
    pub fn room(&self, f: &Form, measure: &mut dyn FnMut(&str) -> f32) -> f32 {
        let widest = f.widest.iter().map(|t| measure(t)).fold(0.0, f32::max);
        if !f.tight {
            return widest;
        }
        // El triángulo no encoge con el número.
        let mark = if self.warns { chip_mark(true).1 / crate::fit::LEAST } else { 0.0 };
        widest.max(measure(&current().int(100)) + mark)
    }

    /// Con cifras inventadas: la muestra de Configuración, que no mide.
    #[inline(never)]
    pub fn example(k: Kind, u: Units, warn: Option<Limits>) -> Option<Chip> {
        // En centésimas de lo que tiene.
        let part = |used: u64, total: u64| Room {
            free: (100 - used) * (total << 30) / 100,
            total: total << 30,
        };
        let value = match k {
            Kind::Cpu => Value::Cpu(42.0),
            Kind::Memory => Value::Memory(part(61, 16)),
            Kind::Network => Value::Network {
                down: 1_258_291.0,
                up: 81_920.0,
            },
            Kind::Disk => Value::Disk { busy: 5.0, bytes: 0.0 },
            Kind::Space => Value::Space(WINDOWS_DRIVE, part(84, 500)),
            Kind::Gpu | Kind::Battery | Kind::Uptime => return None,
        };
        // No caduca.
        Chip::with(k, u, warn, Some(value)).map(|c| Chip { until: None, ..c })
    }

    #[inline(never)]
    fn with(k: Kind, u: Units, warn: Option<Limits>, value: Option<Value>) -> Option<Chip> {
        let mut m = Monitor::default();
        if let Some(v) = value {
            m.drive = Some(WINDOWS_DRIVE);
            m.slots[k as usize].take(0.0, Reading::Is(v), PEAK_MIN, None);
        }
        m.chip(k, u, warn, 0.0)
    }
}

/// Lo que se ve, ya escrito: si dos son iguales, no hay nada que repintar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    rows: Vec<Row>,
    pieces: Vec<Option<Short>>,
}

/// Lo último que el muestreador dijo a la interfaz, para no repetírselo.
#[derive(Debug, Default)]
pub struct Told {
    look: Look,
    at: f64,
}

impl Told {
    /// Si la lectura de `at`, ya apuntada en `m`, cambia algo de lo que se ve.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn news(&mut self, m: &Monitor, shown: Shown, u: Units, at: f64) -> bool {
        let look = m.look(shown, u, at);
        // Tras un rato sin leer (el PC dormía), lo dicho ya caducó: aunque la
        // cifra sea la misma, la interfaz puede estar enseñando "—".
        let late = !(0.0..=MAX_GAP_S).contains(&(at - self.at)) && look != Look::default();
        self.at = at;
        // Las gráficas avanzan en cada lectura.
        let new = late || !shown.graphs.is_empty() || look != self.look;
        self.look = look;
        new
    }
}

/// Lo que se sabe de un recurso.
#[derive(Clone, Debug, Default)]
struct Slot {
    presence: Presence,
    value: Option<Value>,
    at: f64,
    steady: Steady,
    part: u8,
    /// La parte de la subida de la red.
    up_part: u8,
    alarm: Alarm,
    high: bool,
    history: History,
}

impl Row {
    /// Cómo se llama su fila.
    pub fn title(&self) -> &'static str {
        self.kind.title(self.short)
    }

    /// La cifra partida en su número y lo demás, para quien no la enseña de una
    /// vez: `"↓ 1,2 MB/s"` son `"1,2"` y `"↓ MB/s"`. Sin número, entera.
    #[inline(never)]
    pub fn number(&self) -> (&str, String) {
        let f = &self.figure[..];
        let Some(at) = f.find(char::is_numeric) else {
            return (f, String::new());
        };
        let (before, rest) = f.split_at(at);
        let number = rest.trim_end_matches(|c: char| !c.is_numeric());
        let unit = [before.trim_end(), &rest[number.len()..]].concat();
        // Sin nada delante a la vista, sin su hueco: va centrada.
        match crate::bidi::plain(&unit).strip_prefix(' ') {
            Some(alone) => (number, alone.to_string()),
            None => (number, unit),
        }
    }
}

impl Slot {
    fn take(&mut self, at: f64, reading: Reading, peak: f64, warn: Option<Limits>) {
        self.presence.answer(reading != Reading::Gone);
        self.at = at;
        self.value = match reading {
            Reading::Is(v) => Some(v),
            Reading::Gone | Reading::Waiting => None,
        };
        self.high = false;
        let Some(v) = self.value else { return };
        if let Value::Network { up, .. } = v {
            self.up_part = whole(up * 100.0 / peak);
        }
        self.part = match v {
            Value::Network { down, .. } => whole(down * 100.0 / peak),
            // La batería dice lo mismo que su pieza de siempre.
            Value::Battery(c) => c.percent.min(100),
            _ => self.steady.show(v.level()),
        };
        let limit = warn.and_then(|w| match v {
            Value::Cpu(_) | Value::Gpu { .. } | Value::Disk { .. } => Some((w.load, HOLD_S)),
            Value::Memory(_) => Some((w.memory, 0.0)),
            Value::Space(..) => Some((w.space, 0.0)),
            Value::Network { .. } | Value::Battery(_) | Value::Uptime(_) => None,
        });
        // Con la cifra que se ve: nunca avisa un 89 % con el umbral en 90.
        self.high = limit.is_some_and(|(n, hold)| self.alarm.check(self.part >= n, at, hold));
    }

    /// Lo que vale todavía en `now`.
    fn value_at(&self, now: f64) -> Option<Value> {
        self.value.filter(|_| now - self.at <= MAX_GAP_S)
    }

    fn row(&self, kind: Kind, u: Units, now: f64) -> Row {
        let value = self.value_at(now);
        let look = u.rows;
        let mut sized = matches!(kind, Kind::Network | Kind::Uptime);
        let (figure, mut detail) = match value {
            None => (NONE_YET.to_string(), String::new()),
            Some(Value::Network { down, up }) => {
                let (down, up) = (down_text(&speed_text(down, u)), up_text(&speed_text(up, u)));
                match look.network {
                    0 => (down, up),
                    1 => (down, String::new()),
                    _ => (up, String::new()),
                }
            }
            Some(Value::Uptime(s)) => (uptime_text(s), String::new()),
            Some(v) => {
                let detail = match v {
                    // Lo usado, en la cifra: qué parte es va detrás.
                    Value::Memory(r) if look.memory == 1 => size_text(r.used(), u),
                    Value::Space(_, r) if look.space == 2 => size_text(r.used(), u),
                    Value::Space(_, r) if look.space == 1 => used_text(r, u),
                    Value::Memory(r) if look.memory == 0 => used_text(r, u),
                    Value::Gpu { memory: Some(m), .. } => size_text(m as f64, u),
                    // Los discos, siempre en bytes: los bits son de la red.
                    Value::Disk { bytes, .. } => speed_text(bytes, Units { bits: false, ..u }),
                    Value::Memory(r) | Value::Space(_, r) => crate::tf!("{size} free", size = size_text(r.free as f64, u)),
                    Value::Battery(c) if c.charging => crate::t!("Charging").to_string(),
                    _ => String::new(),
                };
                let part = crate::i18n::percent(self.part);
                sized = match v {
                    Value::Memory(_) => look.memory == 1,
                    Value::Space(..) => look.space == 2,
                    _ => false,
                };
                if sized {
                    (detail, part)
                } else {
                    (part, detail)
                }
            }
        };
        let up = kind == Kind::Network && look.network == 2;
        if look.bare {
            detail.clear();
        }
        Row {
            kind,
            short: look.short,
            figure,
            sized,
            detail,
            part: (kind != Kind::Uptime).then_some(value.map_or(0, |_| if up { self.up_part } else { self.part })),
            high: self.high && value.is_some(),
        }
    }
}

/// La hora de la última lectura de [`Monitor::example`], y sus cifras.
pub const EXAMPLE_AT: f64 = 60.0;
static EXAMPLE: [Value; 8] = [
    Value::Cpu(42.0),
    Value::Memory(Room {
        free: 6 << 30,
        total: 16 << 30,
    }),
    Value::Gpu {
        load: 18.0,
        memory: Some(2 << 30),
    },
    Value::Network { down: 7e5, up: 8e4 },
    Value::Disk { busy: 12.0, bytes: 9e6 },
    Value::Space(
        WINDOWS_DRIVE,
        Room {
            free: 110 << 30,
            total: 500 << 30,
        },
    ),
    Value::Battery(Charge {
        percent: 73,
        charging: true,
    }),
    Value::Uptime(11_520),
];

/// Todo lo que se recuerda entre lectura y lectura.
#[derive(Clone, Debug, Default)]
pub struct Monitor {
    slots: [Slot; 8],
    /// La subida; en el hueco de la red va la bajada.
    up: History,
    peak: Peak,
    prev: Option<Raw>,
    drive: Option<char>,
}

impl Monitor {
    /// Apunta una lectura. `warn`, los umbrales; `None`, sin avisos.
    pub fn take(&mut self, raw: Raw, needs: &Needs, warn: Option<Limits>) {
        for (kind, reading) in rates(self.prev.as_ref(), &raw) {
            if let Reading::Is(Value::Network { down, up }) = reading {
                self.peak.see(raw.at, down.max(up));
            }
            if let Reading::Is(Value::Space(drive, _)) = reading {
                self.drive = Some(drive);
            }
            let top = self.peak.top();
            self.slots[kind as usize].take(raw.at, reading, top, warn);
        }
        for k in needs.history.iter() {
            let slot = &mut self.slots[k as usize];
            // El que no tocaba leer ahora sigue como estaba: su línea avanza.
            if let Some(v) = slot.value_at(raw.at) {
                slot.history.push(raw.at, v.level() as f32, needs.every_s);
                if let Value::Network { up, .. } = v {
                    self.up.push(raw.at, up as f32, needs.every_s);
                }
            }
        }
        self.prev = Some(raw);
    }

    /// Olvida lo leído de `kinds`: desde ahora se leen de otro sitio (otra
    /// gráfica, otro disco), y una resta entre los dos no dice nada.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn forget(&mut self, kinds: Kinds) {
        for k in kinds.iter() {
            self.slots[k as usize] = Slot::default();
        }
        if kinds.has(Kind::Network) {
            (self.up, self.peak) = Default::default();
        }
        if kinds.has(Kind::Space) {
            self.drive = None;
        }
        if let Some(prev) = &mut self.prev {
            prev.reads.retain(|r| !kinds.has(r.kind()));
        }
    }

    /// Un PC inventado y su último minuto, que acaba en [`EXAMPLE_AT`]: para la
    /// muestra de Configuración, que no mide. Sin `gone`, los que este no tiene.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn example(gone: Kinds) -> Monitor {
        let mut m = Monitor::default();
        for (i, (slot, v)) in m.slots.iter_mut().zip(&EXAMPLE).enumerate() {
            if gone.has(Kind::ALL[i]) {
                slot.presence = Presence::Gone;
                continue;
            }
            slot.take(EXAMPLE_AT, Reading::Is(*v), PEAK_MIN, None);
            // Un vaivén que acaba en la cifra: cada uno el suyo.
            for ago in (0..=60).rev().step_by(2).map(f64::from) {
                let wave = 1.0 + 0.4 * (ago * (0.2 + 0.05 * i as f64)).sin();
                slot.history.push(EXAMPLE_AT - ago, (v.level() * wave) as f32, 2);
                if let Value::Network { up, .. } = v {
                    m.up.push(EXAMPLE_AT - ago, (up * wave) as f32, 2);
                }
            }
        }
        m
    }

    /// Los que este PC no tiene, o han dejado de contestar.
    pub fn gone(&self) -> Kinds {
        let gone = |k: &Kind| self.slots[*k as usize].presence.gone();
        Kind::ALL
            .iter()
            .filter(|k| gone(k))
            .fold(Kinds::NONE, |all, k| all.and(Kinds::of(&[*k])))
    }

    /// Las filas de `show`, en su orden, sin los que no están.
    pub fn rows(&self, show: &[Kind], u: Units, now: f64) -> Vec<Row> {
        let there = show.iter().filter(|k| !self.slots[**k as usize].presence.gone());
        there.map(|k| self.slots[*k as usize].row(*k, u, now)).collect()
    }

    /// La pieza de `k`; `None` si no tiene o este PC no lo da: no ocupa sitio.
    pub fn piece(&self, k: Kind, u: Units, now: f64) -> Option<Short> {
        let slot = &self.slots[k as usize];
        if slot.presence.gone() {
            return None;
        }
        Some(Short {
            text: self.forms(k, u, now)?.swap_remove(0).text,
            high: slot.high && slot.value_at(now).is_some(),
        })
    }

    /// Las formas de la pieza de `k` con el formato que le toca; `None`, no
    /// tiene pieza.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    fn forms(&self, k: Kind, u: Units, now: f64) -> Option<Vec<Form>> {
        let slot = &self.slots[k as usize];
        let value = slot.value_at(now);
        let chosen = u.pieces[k as usize];
        let none = || NONE_YET.to_string();
        if k == Kind::Network {
            let write = |f: Format| {
                let text = match value {
                    Some(Value::Network { down, up }) => net_text(f, &speed_text(down, u), &speed_text(up, u)),
                    _ => none(),
                };
                let widest = widest_speeds(u).iter().map(|s| net_text(f, s, s)).collect();
                Form {
                    icon: false,
                    text,
                    widest,
                    tight: false,
                }
            };
            // Las dos, si no caben, se quedan en la bajada.
            let more = (chosen == Format::Both).then_some(Format::Full);
            return Some([chosen].into_iter().chain(more).map(write).collect());
        }
        let whole = |f: fn(u8) -> String| value.map_or_else(none, |_| f(slot.part));
        let int = |n: u8| current().int(n.into());
        let write = |f: Format, tight: bool| -> Option<Form> {
            let (text, widest) = match f {
                Format::Icon | Format::Figure => {
                    let most = if tight { 99 } else { 100 };
                    (whole(crate::i18n::percent), vec![crate::i18n::percent(most)])
                }
                Format::IconNumber | Format::Number => (whole(int), vec![int(100)]),
                Format::Used | Format::OfTotal | Format::Free | Format::FreeSize => {
                    let room = match value {
                        Some(Value::Memory(r) | Value::Space(_, r)) => Some(r),
                        _ => None,
                    };
                    let text = room.map_or_else(none, |r| room_text(f, r, u));
                    (text, widest_rooms(f, k, room, u))
                }
                _ => {
                    let most = crate::i18n::percent(100);
                    let drive = self.drive.or(Some(WINDOWS_DRIVE));
                    (
                        piece_text(k, self.drive, &whole(crate::i18n::percent))?,
                        vec![piece_text(k, drive, &most)?],
                    )
                }
            };
            Some(Form {
                icon: matches!(f, Format::Icon | Format::IconNumber),
                text,
                widest,
                tight,
            })
        };
        // El que lo releva si no cabe, y si después queda la mínima.
        let (next, tight) = match chosen {
            Format::IconNumber => (Some(Format::Number), true),
            Format::Figure | Format::Number => (None, true),
            Format::OfTotal => (Some(Format::Used), false),
            Format::Free => (Some(Format::FreeSize), false),
            Format::Used | Format::FreeSize => (None, false),
            _ => (Some(Format::Figure), true),
        };
        let mut forms = vec![write(chosen, false)?];
        forms.extend(next.and_then(|f| write(f, false)));
        if tight {
            forms.extend(write(next.unwrap_or(chosen), true));
        }
        Some(forms)
    }

    /// Escribe en `chips` las de `seen` y las que ya estaban: esas, al volver a
    /// verse, enseñan su última cifra.
    #[inline(never)]
    pub fn write_chips(&self, chips: &mut Chips, seen: Kinds, u: Units, warn: Option<Limits>, now: f64) {
        let kinds = chips.iter().fold(seen, |all, (k, _)| all.and(Kinds::of(&[*k])));
        chips.clear();
        chips.extend(kinds.iter().map(|k| (k, self.chip(k, u, warn, now).map(Rc::new))));
    }

    /// La pieza de `k` con lo que pide su dibujo; `None`, como [`Monitor::piece`].
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn chip(&self, k: Kind, u: Units, warn: Option<Limits>, now: f64) -> Option<Chip> {
        let slot = &self.slots[k as usize];
        let forms = self.forms(k, u, now).filter(|_| !slot.presence.gone())?;
        let known = slot.value_at(now).is_some();
        Some(Chip {
            forms,
            number: if known {
                current().int(slot.part.into())
            } else {
                NONE_YET.to_string()
            },
            high: slot.high && known,
            // La velocidad no tiene umbral.
            warns: k != Kind::Network && warn.is_some(),
            until: known.then_some(slot.at + MAX_GAP_S),
        })
    }

    /// Lo que se ve de `shown`, para compararlo con lo de antes.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn look(&self, shown: Shown, u: Units, now: f64) -> Look {
        let page: Vec<Kind> = shown.page.iter().collect();
        Look {
            rows: self.rows(&page, u, now),
            pieces: shown.pieces.iter().map(|k| self.piece(k, u, now)).collect(),
        }
    }

    pub fn history(&self, k: Kind) -> &History {
        &self.slots[k as usize].history
    }

    /// La subida de la red.
    pub fn history_up(&self) -> &History {
        &self.up
    }

    /// Contra qué se mide la gráfica de `k`.
    pub fn top(&self, k: Kind) -> f32 {
        match k {
            Kind::Network => self.peak.top() as f32,
            _ => 100.0,
        }
    }

    /// Suelta el historial de los que no están en `kinds` ([`history_of`] de la
    /// vista elegida). Al cerrar la página no se llama: los puntos se quedan.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn keep_history(&mut self, kinds: Kinds) {
        for k in Kind::ALL.into_iter().filter(|k| !kinds.has(*k)) {
            self.slots[k as usize].history = History::default();
            if k == Kind::Network {
                self.up = History::default();
            }
        }
    }
}

#[cfg(test)]
#[path = "resources_tests.rs"]
mod tests;
