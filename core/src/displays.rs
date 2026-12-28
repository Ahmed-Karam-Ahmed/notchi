//! En qué pantallas hay notch, dónde se pone cada uno y a cuál le toca un
//! aviso, sin llamadas a Windows. Diseño:
//! `docs/superpowers/specs/2026-12-23-notch-en-varias-pantallas-design.md`.

use serde::Serialize;
use serde_json::Value;

/// Una pantalla elegida, como se guarda. `id` vacío: viene de la versión 1 de
/// `settings.json`, que solo apuntaba el nombre.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DisplayRef {
    pub id: String,
    pub name: String,
}

/// Un rectángulo en píxeles de pantalla; `right` y `bottom` quedan fuera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Lo que mide una pantalla: entera, sin las barras y su DPI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub rect: PxRect,
    pub work: PxRect,
    pub dpi: u32,
}

/// Una pantalla conectada. En espejo, Windows da una sola.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Connected {
    pub id: String,
    pub name: String,
    pub primary: bool,
    pub screen: Screen,
}

impl Connected {
    pub fn to_ref(&self) -> DisplayRef {
        DisplayRef {
            id: self.id.clone(),
            name: self.name.clone(),
        }
    }
}

names! {
    /// En qué pantallas sale el notch.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Show {
        #[default]
        Main = "main",
        Chosen = "chosen",
        All = "all",
    }
}

names! {
    /// Dónde salen los avisos y el HUD.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum AlertsOn {
        #[default]
        Cursor = "cursor",
        All = "all",
        Fixed = "fixed",
    }
}

/// Cuántas pantallas elegidas se guardan como mucho.
pub const CHOSEN_MAX: usize = 16;

/// El grupo `displays` de `settings.json` (v23, D340): en qué pantallas sale
/// el notch y en cuáles los avisos. De serie, lo de siempre: uno, en la
/// principal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Displays {
    pub show: Show,
    /// Las elegidas; se conservan aunque `show` no las use.
    pub chosen: Vec<DisplayRef>,
    pub alerts: AlertsOn,
    /// La de [`AlertsOn::Fixed`].
    pub alerts_on: Option<DisplayRef>,
}

impl DisplayRef {
    /// `{"id", "name"}`; `None` si no trae ninguno de los dos.
    pub(crate) fn from_value(v: &Value) -> Option<Self> {
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let r = Self {
            id: text("id"),
            name: text("name"),
        };
        (!r.id.is_empty() || !r.name.is_empty()).then_some(r)
    }

    /// Las elegidas (`chosen`) de un grupo de los ajustes.
    #[inline(never)]
    pub(crate) fn chosen(group: &Value) -> Vec<Self> {
        let list = group.get("chosen").and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Self::from_value).take(CHOSEN_MAX).collect()
    }
}

impl Displays {
    /// Se lee a mano, sin otra copia de serde (D177): un campo que no se
    /// entiende toma el de serie y los demás se quedan (D103).
    pub fn from_value(v: &Value) -> Self {
        Self {
            show: Show::read(v.get("show")).unwrap_or_default(),
            chosen: DisplayRef::chosen(v),
            alerts: AlertsOn::read(v.get("alerts")).unwrap_or_default(),
            alerts_on: v.get("alerts_on").and_then(DisplayRef::from_value),
        }
    }

    /// El notch, solo en `on`.
    pub fn only(&mut self, on: DisplayRef) {
        self.show = Show::Chosen;
        self.chosen = vec![on];
    }

    /// Si está encendida la opción de tener más de un notch, experimental en
    /// la 0.3 (D354, D355). No se guarda aparte: sale de lo elegido, así que
    /// quedarse con una sola pantalla es apagarla.
    pub fn several(&self) -> bool {
        match self.show {
            Show::Main => false,
            Show::Chosen => self.chosen.len() > 1,
            Show::All => true,
        }
    }

    /// Enciende o apaga la opción (D356). Encendida, un notch en cada pantalla,
    /// o en las de una lista de varias que esperaba sin usarse. Apagada, uno:
    /// donde estaba antes de encenderla o, si no se sabe, en la principal; y si
    /// en esa no lo había, en la primera de las que lo tenían.
    pub fn set_several(&mut self, on: bool, connected: &[Connected]) {
        if on == self.several() {
            return;
        }
        if on {
            let list = self.chosen.len() > 1;
            if self.show == Show::Main && !list {
                // Una elegida de antes de seguir a la principal: al apagarla no
                // tiene que volver.
                self.chosen.clear();
            }
            self.show = if list { Show::Chosen } else { Show::All };
        } else if self.show == Show::All && self.chosen.len() == 1 {
            self.show = Show::Chosen;
        } else {
            let on = resolve(self.show, &self.chosen, connected).map_or(Vec::new(), |r| r.on);
            match on.first() {
                Some(&first) if !on.iter().any(|&i| connected[i].primary) => self.only(connected[first].to_ref()),
                _ => (self.show, self.chosen) = (Show::Main, Vec::new()),
            }
        }
    }

    /// Un clic en la pantalla `i` del dibujo: con un solo notch, lo lleva a
    /// ella; con varios, lo pone o lo quita. El último no se quita, y las
    /// elegidas que no están conectadas siguen en la lista. Marcarlas todas es
    /// [`Show::All`].
    pub fn click(&mut self, i: usize, connected: &[Connected]) {
        let Some(on) = connected.get(i) else { return };
        if !self.several() {
            return self.only(on.to_ref());
        }
        let shown = resolve(self.show, &self.chosen, connected).map_or(Vec::new(), |r| r.on);
        if self.show == Show::All {
            if connected.len() > 1 {
                self.chosen = connected.iter().filter(|d| d.id != on.id).map(Connected::to_ref).collect();
                self.show = Show::Chosen;
            }
        } else if shown.contains(&i) {
            pick(&mut self.chosen, i, false, connected);
        } else if self.chosen.len() < CHOSEN_MAX {
            self.chosen.push(on.to_ref());
            if shown.len() + 1 == connected.len() && self.chosen.len() == connected.len() {
                (self.show, self.chosen) = (Show::All, Vec::new());
            }
        }
    }

    /// "Seguir a la pantalla principal". Al dejar de seguirla vuelve la lista de
    /// varias, si la había (A153); si no, el notch se queda donde está, que
    /// ahora es una elegida.
    pub fn follow_main(&mut self, on: bool, connected: &[Connected]) {
        if on {
            self.show = Show::Main;
        } else if self.chosen.len() > 1 {
            self.show = Show::Chosen;
        } else if let Some(r) = resolve(self.show, &self.chosen, connected) {
            self.only(connected[r.on[0]].to_ref());
        }
    }

    /// Dónde salen los avisos, como una sola lista: 0, en la del cursor; 1, en
    /// todas; de 2 en adelante, en esa de las conectadas. Una fija que no está
    /// conectada es la del cursor, que es lo que pasa entonces (D350).
    pub fn alerts_choice(&self, connected: &[Connected]) -> usize {
        match self.alerts {
            AlertsOn::Cursor => 0,
            AlertsOn::All => 1,
            AlertsOn::Fixed => {
                let fixed = self.alerts_on.as_ref();
                let at = fixed.and_then(|f| found(std::slice::from_ref(f), &refs(connected))[0]);
                at.map_or(0, |i| i + 2)
            }
        }
    }

    /// Elige la opción `i` de la lista de [`Displays::alerts_choice`].
    pub fn set_alerts(&mut self, i: usize, connected: &[Connected]) {
        self.alerts_on = i.checked_sub(2).and_then(|i| connected.get(i)).map(Connected::to_ref);
        self.alerts = match i {
            1 => AlertsOn::All,
            _ if self.alerts_on.is_some() => AlertsOn::Fixed,
            _ => AlertsOn::Cursor,
        };
    }

    /// Con el notch movido a la pantalla que sigue a la suya, en el orden de
    /// Windows (el de los números de Ajustes > Pantalla) y de la última a la
    /// primera (D135). `None` si no hay otra, o si salen varios notches: a cuál
    /// mover queda para la versión siguiente (A166 del ROADMAP).
    pub fn next(&self, connected: &[Connected]) -> Option<Self> {
        let on = resolve(self.show, &self.chosen, connected)?.on;
        if connected.len() < 2 || on.len() != 1 {
            return None;
        }
        let to = connected[(on[0] + 1) % connected.len()].to_ref();
        let mut new = self.clone();
        let mut picked = pair(&self.chosen, &refs(connected)).into_iter();
        match picked.position(|m| m.is_some_and(|(i, _)| i == on[0])) {
            // Otra elegida, sin conectar ahora, se queda en la lista.
            Some(at) if self.show == Show::Chosen => new.chosen[at] = to,
            _ => new.only(to),
        }
        Some(new)
    }
}

/// El `monitor` de hasta la v22 (`"Primary"`, `{"Named": nombre}` o
/// `{"Device": {id, name}}`): la pantalla elegida, si no era la principal.
pub fn v22_monitor(v: &Value) -> Option<DisplayRef> {
    let named = |n: &Value| {
        let name = n.as_str().filter(|n| !n.is_empty())?.to_string();
        Some(DisplayRef { id: String::new(), name })
    };
    v.get("Device")
        .and_then(DisplayRef::from_value)
        .or_else(|| v.get("Named").and_then(named))
}

/// Lo que contesta [`resolve`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    /// Las pantallas con notch, por índice en la lista de conectadas y sin
    /// repetir; con [`Show::Chosen`], en el orden en que se eligieron.
    pub on: Vec<usize>,
    /// Ninguna de las elegidas está conectada: el notch sale en la principal
    /// y la elección se conserva.
    pub fallback: bool,
}

/// Lo que contesta [`diff`]: los ids de los notches que faltan y que sobran.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes<'a> {
    pub create: Vec<&'a str>,
    pub destroy: Vec<&'a str>,
}

/// Un notch visto desde fuera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    /// Su pantalla, por índice en la lista de conectadas.
    pub display: usize,
    pub primary: bool,
    /// Algo a pantalla completa la tapa.
    pub covered: bool,
}

/// Con qué se llega a un notch cerrado mientras hay otro abierto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Pointer,
    Click,
}

/// Qué retiene abierto un notch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    #[default]
    Nothing,
    Text,
    Planner,
}

impl Screen {
    /// De dónde cuelga el notch: bajo una barra que ocupe todo el borde de
    /// arriba; si no, del borde de la pantalla.
    pub fn top(&self) -> i32 {
        if self.work.top > self.rect.top && self.work.left <= self.rect.left && self.work.right >= self.rect.right {
            self.work.top
        } else {
            self.rect.top
        }
    }

    /// Píxeles por dp con el "Tamaño del notch" de los ajustes.
    pub fn scale(&self, user_scale: f32) -> f32 {
        self.dpi as f32 * user_scale / 96.0
    }

    /// El ancho de la pantalla y el alto útil bajo el borde del notch, en dp.
    pub fn room(&self, user_scale: f32) -> (f32, f32) {
        let s = self.scale(user_scale);
        (
            (self.rect.right - self.rect.left) as f32 / s,
            (self.work.bottom - self.top()) as f32 / s,
        )
    }
}

/// Por qué una elegida es una de las conectadas (spec, 4.6).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Match {
    Id,
    Model,
    Name,
}

/// El id y el nombre de una pantalla: lo que hace falta para casarla.
pub(crate) type Ref<'a> = (&'a str, &'a str);

fn refs(connected: &[Connected]) -> Vec<Ref<'_>> {
    connected.iter().map(|d| (d.id.as_str(), d.name.as_str())).collect()
}

/// El modelo que lleva el id de Windows (`\\?\DISPLAY#MSI40B4#…`).
fn model(id: &str) -> Option<&str> {
    let mut parts = id.split('#');
    let model = parts.nth(1)?;
    (!model.is_empty() && parts.next().is_some()).then_some(model)
}

/// Qué pantalla conectada es cada elegida: por id; por modelo, si queda una
/// sola elegida y una sola conectada de él sin casar; y por nombre, solo la
/// que no tiene id (spec, 4.6).
fn pair(chosen: &[DisplayRef], on: &[Ref]) -> Vec<Option<(usize, Match)>> {
    let by_id = |c: &DisplayRef| on.iter().position(|d| !c.id.is_empty() && d.0 == c.id);
    let ids: Vec<Option<usize>> = chosen.iter().map(by_id).collect();
    let by_model = |c: &DisplayRef| {
        let m = model(&c.id)?;
        let mut waiting = chosen
            .iter()
            .zip(&ids)
            .filter(|(c, found)| found.is_none() && model(&c.id) == Some(m));
        let mut free = (0..on.len()).filter(|i| !ids.contains(&Some(*i)) && model(on[*i].0) == Some(m));
        let only = free.next()?;
        waiting.next()?;
        (waiting.next().is_none() && free.next().is_none()).then_some(only)
    };
    let by_name = |c: &DisplayRef| on.iter().position(|d| c.id.is_empty() && d.1 == c.name);
    chosen
        .iter()
        .zip(&ids)
        .map(|(c, id)| {
            id.map(|i| (i, Match::Id))
                .or_else(|| by_model(c).map(|i| (i, Match::Model)))
                .or_else(|| by_name(c).map(|i| (i, Match::Name)))
        })
        .collect()
}

/// Qué pantalla conectada es cada elegida, por índice.
pub(crate) fn found(chosen: &[DisplayRef], on: &[Ref]) -> Vec<Option<usize>> {
    pair(chosen, on).into_iter().map(|m| m.map(|(i, _)| i)).collect()
}

/// Pone o quita la pantalla `i` de las elegidas. La última no se quita, como la
/// última página, y las que no están conectadas se conservan.
pub fn pick(chosen: &mut Vec<DisplayRef>, i: usize, on: bool, connected: &[Connected]) {
    let mut want = resolve(Show::Chosen, chosen, connected).map_or(Vec::new(), |r| r.on);
    want.retain(|w| *w != i);
    if on {
        want.push(i);
    }
    if want.is_empty() || i >= connected.len() {
        return;
    }
    let found = found(chosen, &refs(connected));
    let mut keep = found.iter().map(|f| f.is_none_or(|f| want.contains(&f)));
    chosen.retain(|_| keep.next() == Some(true));
    want.retain(|w| !found.contains(&Some(*w)));
    chosen.extend(want.into_iter().map(|w| connected[w].to_ref()));
}

/// En qué pantallas hay notch. `None` si no hay ninguna conectada, que pasa un
/// momento al cambiar de pantallas o al suspender: se deja todo como está.
pub fn resolve(show: Show, chosen: &[DisplayRef], connected: &[Connected]) -> Option<Resolved> {
    if connected.is_empty() {
        return None;
    }
    let mut on = Vec::new();
    match show {
        Show::Main => {}
        Show::All => on.extend(0..connected.len()),
        Show::Chosen => {
            for (i, _) in pair(chosen, &refs(connected)).into_iter().flatten() {
                if !on.contains(&i) {
                    on.push(i);
                }
            }
        }
    }
    let fallback = show == Show::Chosen && !chosen.is_empty() && on.is_empty();
    if on.is_empty() {
        on.push(connected.iter().position(|d| d.primary).unwrap_or(0));
    }
    Some(Resolved { on, fallback })
}

/// Las elegidas con el id al día, para guardarlas; `None` si nada cambia. Se
/// completa el de las que solo tenían nombre, y se cambia el de la que se pasó
/// a otro puerto.
///
/// `seen` son los ids de las pantallas vistas desde que arrancó Notchi, con las
/// que había al arrancar y sin las que acaban de llegar. Una que ya estaba no
/// es la elegida en otro puerto, sino otra del mismo modelo: [`resolve`] puede
/// poner ahí el notch mientras la elegida falta, pero guardarla perdería la
/// elección (D205).
pub fn relink(chosen: &[DisplayRef], connected: &[Connected], seen: &[String]) -> Option<Vec<DisplayRef>> {
    let mut changed = false;
    let mut out: Vec<DisplayRef> = Vec::with_capacity(chosen.len());
    for (c, found) in chosen.iter().zip(pair(chosen, &refs(connected))) {
        let new = match found {
            Some((i, Match::Name)) => Some(&connected[i]),
            Some((i, Match::Model)) if !seen.contains(&connected[i].id) => Some(&connected[i]),
            _ => None,
        };
        changed |= new.is_some();
        let kept = new.map_or_else(|| c.clone(), Connected::to_ref);
        // Una elegida por su nombre puede ser otra que ya estaba por su id.
        if new.is_none() || !(chosen.iter().chain(&out)).any(|o| o.id == kept.id) {
            out.push(kept);
        }
    }
    changed.then_some(out)
}

/// Qué notches crear y cuáles quitar, por id de pantalla.
pub fn diff<'a>(have: &[&'a str], want: &[&'a str]) -> Changes<'a> {
    let missing = |from: &[&'a str], other: &[&str]| from.iter().filter(|id| !other.contains(id)).copied().collect();
    Changes {
        create: missing(want, have),
        destroy: missing(have, want),
    }
}

/// El rectángulo de la ventana del notch, en píxeles: centrada, colgando de
/// [`Screen::top`]. `size_dip` ya lleva el sitio del rebote, las orejas y el
/// margen de clics.
pub fn place(on: &Screen, size_dip: (f32, f32), user_scale: f32) -> PxRect {
    let s = on.scale(user_scale);
    let across = on.rect.right - on.rect.left;
    let mut w = (size_dip.0 * s).ceil() as i32;
    // Un margen par a ambos lados pone el centro en el centro de la pantalla.
    if (across - w) % 2 != 0 {
        w += 1;
    }
    let left = on.rect.left + (across - w) / 2;
    let top = on.top();
    PxRect {
        left,
        top,
        right: left + w,
        bottom: top + (size_dip.1 * s).ceil() as i32,
    }
}

/// La pantalla de un punto; en un hueco, la más cercana.
pub fn at_point(connected: &[Connected], x: i32, y: i32) -> Option<usize> {
    let off = |v: i32, from: i32, to: i32| (from as i64 - v as i64).max(v as i64 - (to as i64 - 1)).max(0);
    (0..connected.len()).min_by_key(|&i| {
        let r = &connected[i].screen.rect;
        off(x, r.left, r.right).pow(2) + off(y, r.top, r.bottom).pow(2)
    })
}

/// En qué notches sale un aviso, por índice en `notches`. Vacío: están todos
/// tapados y espera en la cola. `cursor` y `fixed` son pantallas, por índice en
/// la lista de conectadas; `fixed` es `None` si la elegida no está conectada, y
/// entonces manda el cursor.
pub fn alert_targets(mode: AlertsOn, fixed: Option<usize>, cursor: Option<usize>, notches: &[Spot]) -> Vec<usize> {
    let one = |display| Vec::from_iter(open_target(display, notches));
    match mode {
        AlertsOn::All => (0..notches.len()).filter(|&i| !notches[i].covered).collect(),
        AlertsOn::Cursor => one(cursor),
        AlertsOn::Fixed => one(fixed.or(cursor)),
    }
}

/// Qué notch abre la bandeja, un gesto o `--do`, por índice en `notches`: el de
/// la pantalla del cursor; si no tiene o está tapado, el de la principal; y si
/// tampoco, el primero libre.
pub fn open_target(cursor: Option<usize>, notches: &[Spot]) -> Option<usize> {
    let free = |wanted: &dyn Fn(&Spot) -> bool| notches.iter().position(|n| !n.covered && wanted(n));
    free(&|n| Some(n.display) == cursor)
        .or_else(|| free(&|n| n.primary))
        .or_else(|| free(&|_| true))
}

/// A qué pantalla se muda el notch pulsado con "Otra pantalla": la siguiente
/// sin notch, y tras la última, la primera.
pub fn next_free(from: usize, taken: &[usize], count: usize) -> Option<usize> {
    (1..count).map(|step| (from + step) % count).find(|i| !taken.contains(i))
}

/// Si el puntero o un clic en otro notch puede cerrar el que está abierto:
/// rozarlo no interrumpe a quien escribe, pulsarlo es una orden (spec, 4.2).
pub fn may_take_over(by: By, open: Holds) -> bool {
    by == By::Click || open == Holds::Nothing
}

/// Lo que oyen las reglas al pasar de `before` a `now` pantallas tapadas:
/// `Some(true)` con la primera, `Some(false)` al liberarse la última.
pub fn cover_edge(before: usize, now: usize) -> Option<bool> {
    ((before == 0) != (now == 0)).then_some(now > 0)
}

#[cfg(test)]
#[path = "displays_tests.rs"]
mod tests;
