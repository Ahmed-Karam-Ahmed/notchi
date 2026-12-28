//! Los escritorios virtuales de Windows, sin llamadas a Windows: de lo que lee
//! la app a lo que enseña la página "Escritorios", y de cada clic a lo que hay
//! que hacer. Diseño: `docs/superpowers/specs/2026-12-23-escritorios-design.md`.
//!
//! A otro escritorio se va con Win+Ctrl+flecha, un paso cada vez y esperando a
//! que Windows lo confirme ([`Trip`], D364). Aquí no hay textos: la página pone
//! los suyos según [`Label`], [`Page`] y [`Top`].

use crate::displays::{found, pick, resolve, Connected, DisplayRef, Ref, Show};
use crate::fit::fits;
use serde::Serialize;
use serde_json::Value;
use std::fmt;

/// Escritorios que se leen, como mucho.
pub const MAX_DESKTOPS: usize = 64;
/// Ventanas que se guardan de una lectura, como mucho.
pub const MAX_WINDOWS: usize = 256;
/// Letras que se guardan de un nombre o de un título: más no caben en una fila.
pub const MAX_TEXT: usize = 120;
/// Filas a la vista.
pub const VISIBLE: usize = 3;
/// Segundos que se espera a que Windows confirme un paso.
pub const CONFIRM_S: f64 = 1.0;
/// Lo que dura un viaje como mucho, aunque vaya avanzando.
pub const TRIP_S: f64 = 10.0;

/// El identificador de un escritorio, con los bytes como están en el registro.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesktopId(pub [u8; 16]);

impl DesktopId {
    /// Su subclave de `VirtualDesktops\Desktops`, donde está el nombre. Los
    /// tres primeros grupos de un GUID se guardan del revés.
    pub fn key(self) -> String {
        let b = self.0;
        let swapped = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
        let digit = |d: u8| char::from(b"0123456789ABCDEF"[usize::from(d)]);
        let mut out = String::from("{");
        for (n, i) in swapped.into_iter().enumerate() {
            if matches!(n, 4 | 6 | 8 | 10) {
                out.push('-');
            }
            out.push(digit(b[i] >> 4));
            out.push(digit(b[i] & 15));
        }
        out.push('}');
        out
    }
}

/// `VirtualDesktopIDs`: un id cada 16 bytes, en el orden de Windows.
pub fn parse_ids(raw: &[u8]) -> Vec<DesktopId> {
    let mut out: Vec<DesktopId> = Vec::new();
    for id in raw.as_chunks::<16>().0.iter().filter_map(|c| parse_current(c)) {
        if out.len() < MAX_DESKTOPS && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// `CurrentVirtualDesktop`.
pub fn parse_current(raw: &[u8]) -> Option<DesktopId> {
    let id: [u8; 16] = raw.get(..16)?.try_into().ok()?;
    Some(DesktopId(id)).filter(|d| *d != DesktopId::default())
}

/// Un texto de fuera, en una línea y sin pasar de [`MAX_TEXT`].
fn one_line(s: &str) -> String {
    let line: String = s
        .trim()
        .chars()
        .take(MAX_TEXT)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    line.trim().to_string()
}

/// Lo que contesta `GetWindowDesktopId` de una ventana.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    On(DesktopId),
    /// Windows dice que no es de ninguno (0x8002802B).
    Nowhere,
    /// No contesta, o no se le puede preguntar.
    #[default]
    Unknown,
}

/// Quién esconde una ventana (`DWMWA_CLOAKED`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cloak {
    #[default]
    No,
    /// Windows, por estar en otro escritorio o por dormir su app.
    Shell,
    /// Su propia app: no se enseña.
    App,
}

/// Una ventana de la barra de tareas, como la lee la app.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub hwnd: isize,
    pub pid: u32,
    /// De dónde sale su icono: el programa o el id de la app.
    pub app: String,
    pub title: String,
    pub place: Place,
    /// `IsWindowOnCurrentVirtualDesktop`; `None` si no contesta. Dice que sí
    /// también de las que no son de ningún escritorio.
    pub here: Option<bool>,
    pub minimized: bool,
    pub cloak: Cloak,
}

/// Una lectura entera. `listed` vacía: el registro no está o no se entiende.
#[derive(Clone, Default)]
pub struct Reading {
    pub listed: Vec<DesktopId>,
    pub current: Option<DesktopId>,
    pub names: Vec<(DesktopId, String)>,
    /// De delante hacia atrás.
    pub windows: Vec<Seen>,
}

/// Cómo se llama un escritorio.
#[derive(Clone, PartialEq, Eq)]
pub enum Label {
    /// El que le puso el usuario.
    Name(String),
    /// Sin nombre: su puesto, desde 1.
    Number(usize),
    /// Ni nombre ni puesto: se dedujo de una ventana.
    Unnamed,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Window {
    pub hwnd: isize,
    pub pid: u32,
    pub app: String,
    pub title: String,
    pub minimized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktop {
    pub id: DesktopId,
    pub label: Label,
    pub windows: Vec<Window>,
}

/// Lo que enseña la página. Dos iguales no piden otro frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub desktops: Vec<Desktop>,
    pub current: Option<usize>,
    /// El orden es el de Windows. Si salió de las ventanas, no se sabe.
    pub ordered: bool,
}

/// Qué forma tiene la página.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Aún no hay lectura: vacía, sin mensajes que parpadeen.
    Loading,
    /// Windows no enseña aquí sus escritorios.
    Unavailable,
    /// Un solo escritorio: una fila por ventana, con su título.
    Windows,
    /// Una fila por escritorio.
    Desktops,
}

/// Qué dice la línea de arriba.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Top {
    Nothing,
    Unavailable,
    /// Lo último que se pidió no salió.
    Failed(Miss),
    /// El título de la ventana que tiene el puntero encima.
    Title,
    /// "Aquí no se puede cambiar de escritorio".
    CannotSwitch,
    One,
    Count(usize),
}

/// Si aquí se puede cambiar de escritorio. No se guarda: dura hasta cerrar Notchi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Means {
    /// Los viajes seguidos en los que nadie atendió las teclas.
    misses: u8,
}

/// Con cuántos seguidos se dejan de ofrecer: uno solo puede ser casualidad.
const MISSES: u8 = 2;

/// Qué parte de lo que se pidió no salió.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// "No se pudo cambiar de escritorio".
    Desktop,
    /// "No se pudo mostrar esa ventana": ya no está, o Windows no deja.
    Window,
}

/// Lo que se pulsa, por índice en [`Board::desktops`] y en sus ventanas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// Su fila, y con ella el "+N".
    Desktop(usize),
    Window(usize, usize),
}

/// Por puesto en la lista, también si la escritura va de derecha a izquierda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Una tecla que se simula: se pulsa o se suelta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub vk: u16,
    pub up: bool,
}

/// Lo que hay que pedirle a Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// Nada: ya se está ahí, o no se puede. Lo que da esto no se pulsa.
    Stay,
    /// Poner delante esa ventana. Antes hay que mirar que siga siendo del
    /// mismo proceso: Windows reutiliza los números.
    Front { hwnd: isize, pid: u32 },
    /// Un paso con las teclas, y esperar a que se confirme.
    Step(Side),
}

/// Un cambio pedido que Windows aún no ha confirmado. Tiene fin: cada paso
/// acerca, el que no se confirma en [`CONFIRM_S`] lo acaba, y a los [`TRIP_S`]
/// se deja.
#[derive(Clone, Debug, PartialEq)]
pub struct Trip {
    to: DesktopId,
    /// La ventana que se pone delante al llegar.
    then: Option<Go>,
    /// Escritorios que faltaban al dar el último paso.
    left: usize,
    /// Cuándo se dio, y cuándo el primero.
    since: f64,
    started: f64,
}

/// Cómo va un [`Trip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Wait,
    Do(Go),
    Done,
    /// No se llega: el destino ya no está, se fue hacia el otro lado o tarda.
    Failed,
    /// Nadie atendió el último paso.
    Ignored,
}

/// Medidas de una fila, en dp.
#[derive(Clone, Copy, Debug)]
pub struct Measures {
    pub icon: f32,
    /// Entre iconos sin título.
    pub gap: f32,
    /// Del icono a su título.
    pub text_gap: f32,
    /// De un título al icono siguiente.
    pub item_gap: f32,
    /// Con menos que esto, un título cortado no se lee.
    pub min_title: f32,
    /// Lo que ocupa "+N".
    pub more: f32,
}

/// Una ventana en su fila: `x` desde el principio de la fila y lo que mide su
/// título, o 0 si solo lleva el icono.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub x: f32,
    pub title_w: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowFit {
    pub slots: Vec<Slot>,
    /// Las que no caben, y dónde va su "+N".
    pub more: usize,
    pub more_x: f32,
}

/// El grupo `desktops` de `settings.json` (v25, D360). Si la página está
/// encendida va en `pages.desktops`, como las demás.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DesktopPrefs {
    /// "Títulos de las ventanas". Apagado, solo iconos, también al pasar el
    /// puntero.
    pub titles: bool,
    /// En qué pantallas sale (B-5): [`Show::All`] es donde haya un notch.
    pub show: Show,
    /// Las pantallas elegidas; se conservan aunque `show` no las use.
    pub chosen: Vec<DisplayRef>,
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self {
            titles: true,
            show: Show::All,
            chosen: Vec::new(),
        }
    }
}

impl DesktopPrefs {
    /// Se lee a mano, como `Displays` (D177): un campo que no se entiende toma
    /// el de serie y los demás se quedan (D103).
    pub fn from_value(v: &Value) -> Self {
        Self {
            titles: v.get("titles").and_then(Value::as_bool).unwrap_or(true),
            show: Show::read(v.get("show")).unwrap_or(Show::All),
            chosen: DisplayRef::chosen(v),
        }
    }

    /// En qué pantallas conectadas sale la página con [`Show::Chosen`], por
    /// índice: las elegidas o, si no hay ninguna conectada, la principal.
    pub fn picked(&self, connected: &[Connected]) -> Vec<usize> {
        resolve(Show::Chosen, &self.chosen, connected).map_or(Vec::new(), |r| r.on)
    }

    /// Cuáles de estas pantallas, que son las que tienen notch, son de las
    /// elegidas. Se casan como las de "Pantalla", sin preguntar a Windows.
    pub fn chosen_among(&self, notches: &[&DisplayRef]) -> Vec<bool> {
        let on: Vec<Ref> = notches.iter().map(|r| (r.id.as_str(), r.name.as_str())).collect();
        let found = found(&self.chosen, &on);
        (0..on.len()).map(|i| found.contains(&Some(i))).collect()
    }

    /// Pone o quita la pantalla `i` de las elegidas ([`pick`]).
    pub fn pick(&mut self, i: usize, on: bool, connected: &[Connected]) {
        pick(&mut self.chosen, i, on, connected);
    }
}

/// Un notch, para saber si la página sale en él.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Notch {
    /// Está en la pantalla principal.
    pub primary: bool,
    /// Su pantalla es una de las elegidas para la página.
    pub chosen: bool,
    /// Algo a pantalla completa lo tapa.
    pub covered: bool,
}

impl Board {
    pub fn new(r: Reading) -> Board {
        let ordered = !r.listed.is_empty();
        let mut seen = r.windows;
        seen.retain(|w| !w.is_asleep());
        seen.truncate(MAX_WINDOWS);

        let mut ids = r.listed;
        if !ordered {
            for w in &seen {
                match w.desktop() {
                    Some(id) if !ids.contains(&id) => ids.push(id),
                    _ => {}
                }
            }
        }
        ids.truncate(MAX_DESKTOPS);
        let index = |id: DesktopId| ids.iter().position(|d| *d == id);
        let place = |w: &Seen| w.desktop().and_then(index);

        let written = r.current.and_then(index);
        let mut in_sight = seen.iter().filter(|w| w.is_here()).filter_map(place);
        let first = in_sight.next();
        // Las ventanas mandan, salvo que alguna le dé la razón al registro.
        let current = match written {
            Some(_) if first == written || in_sight.any(|i| Some(i) == written) => written,
            _ => first.or(written),
        };

        let mut desktops: Vec<Desktop> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let name = r.names.iter().find(|(of, _)| of == id).map(|(_, n)| one_line(n));
                Desktop {
                    id: *id,
                    label: match name.filter(|n| !n.is_empty()) {
                        Some(n) => Label::Name(n),
                        None if ordered => Label::Number(i + 1),
                        None => Label::Unnamed,
                    },
                    windows: Vec::new(),
                }
            })
            .collect();
        for w in seen {
            // Sin un escritorio de la lista: si está a la vista, es de todos o no
            // se sabe, y va con el actual; si no, no se le inventa ninguno.
            let Some(i) = place(&w).or(current.filter(|_| w.is_here())) else {
                continue;
            };
            desktops[i].windows.push(Window {
                hwnd: w.hwnd,
                pid: w.pid,
                app: w.app,
                title: one_line(&w.title),
                minimized: w.minimized,
            });
        }
        Board {
            desktops,
            current,
            ordered,
        }
    }

    /// Filas de la página.
    pub fn rows(&self, page: Page) -> usize {
        match page {
            Page::Loading | Page::Unavailable => 0,
            Page::Windows => self.desktops.first().map_or(0, |d| d.windows.len()),
            Page::Desktops => self.desktops.len(),
        }
    }

    /// Qué hace un clic. [`Go::Stay`]: ahí no se pulsa.
    pub fn go(&self, click: Click, means: Means) -> Go {
        let (i, window) = click.target();
        let Some(d) = self.desktops.get(i) else {
            return Go::Stay;
        };
        let front = window.map(|w| d.front(w));
        match front {
            Some(None) => Go::Stay,
            Some(Some(go)) if self.current == Some(i) => go,
            _ if means.keys() => self.step(i),
            _ => Go::Stay,
        }
    }

    /// Lo que hace un clic y, si cambia de escritorio, el viaje que hay que
    /// seguir hasta que Windows lo confirme.
    pub fn start(&self, click: Click, means: Means, now: f64) -> (Go, Option<Trip>) {
        let go = self.go(click, means);
        let (i, window) = click.target();
        let trip = matches!(go, Go::Step(_)).then(|| Trip {
            to: self.desktops[i].id,
            then: window.and_then(|w| self.desktops[i].front(w)),
            left: self.current.map_or(0, |c| c.abs_diff(i)),
            since: now,
            started: now,
        });
        (go, trip)
    }

    /// El paso con las teclas hacia el escritorio `to`. Sin saber dónde se
    /// está ni el orden, no hay hacia dónde.
    fn step(&self, to: usize) -> Go {
        match self.current {
            Some(c) if self.ordered && to != c => Go::Step(if to < c { Side::Left } else { Side::Right }),
            _ => Go::Stay,
        }
    }
}

impl Desktop {
    fn front(&self, w: usize) -> Option<Go> {
        let w = self.windows.get(w)?;
        Some(Go::Front { hwnd: w.hwnd, pid: w.pid })
    }
}

impl Side {
    /// Win+Ctrl+flecha con `send`, que dice cuántas de las teclas que le dan
    /// aceptó Windows. Van las seis juntas, pulsar y soltar, para que ninguna
    /// quede abajo ni se cuele otra en medio; si solo acepta algunas, se sueltan
    /// las que pulsó. `Err`: no se dio el paso, y cuántas siguen abajo.
    pub fn press(self, send: &mut dyn FnMut(&[Key]) -> usize) -> Result<(), usize> {
        let arrow = if self == Side::Left { 0x25 } else { 0x27 };
        let [win, ctrl] = [0x5B, 0x11];
        let key = |vk, up| Key { vk, up };
        let keys = [
            key(win, false),
            key(ctrl, false),
            key(arrow, false),
            key(arrow, true),
            key(ctrl, true),
            key(win, true),
        ];
        let taken = send(&keys);
        if taken >= keys.len() {
            return Ok(());
        }
        // Las tres últimas sueltan las tres primeras, en orden inverso.
        let down = taken.min(keys.len() - taken);
        let mut held = &keys[keys.len() - down..];
        for _ in 0..keys.len() {
            if held.is_empty() {
                break;
            }
            held = &held[send(held).min(held.len())..];
        }
        Err(held.len())
    }
}

impl Click {
    /// El escritorio y, si se pulsó una, la ventana.
    fn target(self) -> (usize, Option<usize>) {
        match self {
            Click::Desktop(i) => (i, None),
            Click::Window(i, w) => (i, Some(w)),
        }
    }
}

impl Seen {
    /// El escritorio que dice Windows, si dice uno: hay ventanas que contestan
    /// con un id a cero.
    fn desktop(&self) -> Option<DesktopId> {
        match self.place {
            Place::On(id) if id != DesktopId::default() => Some(id),
            _ => None,
        }
    }

    /// Si no se enseña en ningún escritorio: la esconde su app, o la esconde
    /// Windows estando en el de ahora, que es como quedan las de la Tienda al
    /// cerrarlas (Configuración, el teclado táctil).
    fn is_asleep(&self) -> bool {
        self.cloak == Cloak::App || (self.cloak == Cloak::Shell && self.here == Some(true))
    }

    /// Si está en el escritorio de ahora.
    fn is_here(&self) -> bool {
        self.here.unwrap_or(self.cloak == Cloak::No)
    }
}

impl Trip {
    /// Hasta cuándo se espera sin que cambie nada.
    pub fn due(&self) -> f64 {
        (self.since + CONFIRM_S).min(self.started + TRIP_S)
    }

    /// Con cada lectura, y al llegar [`Trip::due`] sin ninguna.
    pub fn check(&mut self, b: &Board, now: f64) -> Next {
        let Some(to) = b.desktops.iter().position(|d| d.id == self.to) else {
            return Next::Failed;
        };
        if b.current == Some(to) {
            return self.then.take().map_or(Next::Done, Next::Do);
        }
        let left = b.current.map_or(self.left, |at| at.abs_diff(to));
        if left > self.left || now >= self.started + TRIP_S {
            return Next::Failed;
        }
        if left < self.left {
            self.left = left;
            self.since = now;
            return match b.step(to) {
                Go::Stay => Next::Failed,
                go => Next::Do(go),
            };
        }
        if now >= self.since + CONFIRM_S {
            Next::Ignored
        } else {
            Next::Wait
        }
    }
}

impl Means {
    /// Win+Ctrl+flechas. De partida se ofrecen, sea cual sea el shell.
    pub fn keys(self) -> bool {
        self.misses < MISSES
    }

    /// Nadie atendió las teclas ([`Next::Ignored`]). A la segunda seguida no se
    /// ofrecen más, porque caen en el programa de delante.
    pub fn ignored(&mut self) {
        self.misses = self.misses.saturating_add(1);
    }

    /// Se ha visto cambiar el escritorio actual, por las teclas o por otro
    /// camino: se vuelven a ofrecer.
    pub fn worked(&mut self) {
        self.misses = 0;
    }
}

/// Qué forma tiene la página. `titles`: el ajuste "Títulos de las ventanas".
pub fn page(b: Option<&Board>, titles: bool) -> Page {
    let Some(b) = b else {
        return Page::Loading;
    };
    match &b.desktops[..] {
        [] => Page::Unavailable,
        [one] if titles && !one.windows.is_empty() => Page::Windows,
        _ => Page::Desktops,
    }
}

/// Qué dice la línea de arriba. `title`: el puntero está sobre una ventana y los
/// títulos se enseñan. `failed`: lo último que se pidió falló hace poco; gana al título,
/// porque el puntero sigue sobre lo que se pulsó.
pub fn top(b: Option<&Board>, means: Means, title: bool, failed: Option<Miss>) -> Top {
    let Some(b) = b else {
        return Top::Nothing;
    };
    let can = means.keys() && b.ordered && b.current.is_some();
    match b.desktops.len() {
        0 => Top::Unavailable,
        n => match failed {
            Some(miss) => Top::Failed(miss),
            None if title => Top::Title,
            None if n == 1 => Top::One,
            None if !can => Top::CannotSwitch,
            None => Top::Count(n),
        },
    }
}

/// La primera fila a la vista al abrir la página: que se vea el actual.
pub fn first_row(current: Option<usize>, rows: usize) -> usize {
    current.unwrap_or(0).saturating_sub(1).min(rows.saturating_sub(VISIBLE))
}

/// La primera fila a la vista tras la rueda (positiva: hacia arriba).
pub fn scrolled(first: usize, wheel: f32, rows: usize) -> usize {
    let to = match wheel {
        w if w > 0.0 => first.saturating_sub(1),
        w if w < 0.0 => first + 1,
        _ => first,
    };
    to.min(rows.saturating_sub(VISIBLE))
}

/// Las `n` ventanas con su título, si caben. Al que pide poco se le da todo; lo
/// que queda se reparte por igual entre los demás.
fn titled(width: f32, n: usize, need: &[f32], m: &Measures) -> Option<Vec<Slot>> {
    let room = width - n as f32 * (m.icon + m.text_gap + m.item_gap) + m.item_gap;
    if n == 0 || need.len() != n || need.iter().map(|w| w.min(m.min_title)).sum::<f32>() > room {
        return None;
    }
    // Sin ordenarlos, que ocupa más en el exe: en cada vuelta, los que piden menos
    // que su parte dejan lo que les sobra a los demás.
    let mut cap = room / n as f32;
    for _ in 0..n {
        let (mut left, mut over) = (room, 0);
        for w in need {
            if *w > cap {
                over += 1;
            } else {
                left -= w;
            }
        }
        if over == 0 {
            cap = f32::INFINITY;
            break;
        }
        cap = left / over as f32;
    }
    let mut x = 0.0;
    let slot = |need: &f32| {
        let s = Slot { x, title_w: need.min(cap) };
        x += m.icon + m.text_gap + s.title_w + m.item_gap;
        s
    };
    Some(need.iter().map(slot).collect())
}

/// Cómo se reparten `n` ventanas en una fila de `width` dp. `need` es lo que mide
/// cada título, o vacía si no se enseñan. Con título van todas o ninguna: si a
/// alguna no le llega el sitio para leerse, solo iconos, y los que no caben se
/// cuentan en "+N".
pub fn fit_row(width: f32, n: usize, need: &[f32], m: &Measures) -> RowFit {
    if let Some(slots) = titled(width, n, need, m) {
        return RowFit {
            slots,
            ..RowFit::default()
        };
    }
    let pitch = m.icon + m.gap;
    let all = n as f32 * pitch - m.gap;
    let shown = if n == 0 || fits(all, width) {
        n
    } else {
        (((width - m.more) / pitch).max(0.0) as usize).min(n - 1)
    };
    RowFit {
        slots: (0..shown)
            .map(|i| Slot {
                x: i as f32 * pitch,
                title_w: 0.0,
            })
            .collect(),
        more: n - shown,
        more_x: if shown < n { shown as f32 * pitch } else { 0.0 },
    }
}

/// Si la página sale en el notch `i`. Si ninguno es de los pedidos, en el de la
/// principal; y si tampoco hay, en el primero a la vista.
pub fn page_on(show: Show, notches: &[Notch], i: usize) -> bool {
    let wanted = |n: &Notch| match show {
        Show::All => true,
        Show::Main => n.primary,
        Show::Chosen => n.chosen,
    };
    if notches.iter().any(wanted) {
        return notches.get(i).is_some_and(wanted);
    }
    let home = |is: fn(&Notch) -> bool| notches.iter().position(is);
    i < notches.len() && i == home(|n| n.primary).or_else(|| home(|n| !n.covered)).unwrap_or(0)
}

/// Qué notch abre `page=desktops`: `wanted`, el que abriría cualquier otra página,
/// o el primero a la vista que la tenga.
pub fn open_on(wanted: Option<usize>, show: Show, notches: &[Notch]) -> Option<usize> {
    let free = |i: &usize| notches.get(*i).is_some_and(|n| !n.covered) && page_on(show, notches, *i);
    wanted.filter(free).or_else(|| (0..notches.len()).find(free))
}

// A mano: los nombres, los títulos y los programas no pueden acabar en el log.

impl fmt::Debug for Seen {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Seen")
            .field("hwnd", &self.hwnd)
            .field("place", &self.place)
            .field("here", &self.here)
            .field("minimized", &self.minimized)
            .field("cloak", &self.cloak)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Reading {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Reading")
            .field("listed", &self.listed)
            .field("current", &self.current)
            .field("names", &self.names.len())
            .field("windows", &self.windows)
            .finish()
    }
}

impl fmt::Debug for Label {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Label::Name(_) => f.write_str("Name"),
            Label::Number(n) => write!(f, "Number({n})"),
            Label::Unnamed => f.write_str("Unnamed"),
        }
    }
}

impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Window")
            .field("hwnd", &self.hwnd)
            .field("minimized", &self.minimized)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "desktops_tests.rs"]
mod tests;
