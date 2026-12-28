//! Los contadores (D194): lo que se apunta con un toque y se suma por días.
//! El Agua es el primero y sale de sus ajustes de siempre ([`Counter::water`]);
//! los demás los hace el usuario. Aquí, lo de cualquiera de ellos: los toques
//! de `data.json` (`Store::counts`), cuándo toca recordar (D46) y la cola de
//! los recordatorios (D52, D53). Las unidades del agua, en `water`.

use crate::datetime::{days_from_civil, LocalDateTime};
use crate::geom::{palette, Color};
use crate::settings::WaterSettings;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// El id del Agua. Los de los demás son la hora (Unix) en que se crearon.
pub const WATER: u32 = 0;
/// Los contadores propios que caben: un límite de seguridad.
pub const COUNTERS_MAX: usize = 12;
pub const NAME_MAX: usize = 32;
pub const UNIT_MAX: usize = 12;
/// El texto de un recordatorio: lo que cabe en dos líneas del aviso.
pub const TEXT_MAX: usize = 48;
/// Lo más que se apunta con un toque, y el objetivo más alto.
pub const STEP_MAX: u32 = 100_000;
pub const GOAL_MAX: u32 = 1_000_000;
/// Los iconos que se pueden elegir, por su nombre en `settings.json`. La app
/// tiene el dibujo de cada uno, en el mismo orden.
pub const ICONS: [&str; 16] = [
    "drop",
    "cup",
    "timer",
    "hourglass",
    "clock",
    "sun",
    "bolt",
    "bell",
    "check",
    "list",
    "calendar",
    "file",
    "music",
    "gamepad",
    "face",
    "pin",
];

/// Si toca recordar un contador ahora, con sus toques y su último aviso:
/// [`reminder_due`] o [`reminder_still_wanted`].
pub type Due = fn(&LocalDateTime, &[Entry], Option<LocalDateTime>, &Counter) -> bool;

/// Un toque: cuándo (hora local), cuánto y de qué contador. Los tragos de las
/// versiones 2 a 7 llevaban `ml` y ningún contador: eran del Agua.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub at: LocalDateTime,
    #[serde(alias = "ml")]
    pub n: u32,
    #[serde(default, skip_serializing_if = "is_water")]
    pub of: u32,
}

fn is_water(id: &u32) -> bool {
    *id == WATER
}

/// Los recordatorios de un contador.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remind {
    pub on: bool,
    pub every_min: u32,
    pub from_hour: u8,
    pub to_hour: u8,
    /// Los días, como máscara (bit 0 = domingo); 0 = todos.
    pub days: u8,
    /// Vacío, el de siempre ([`Counter::reminder_text`]).
    pub text: String,
}

/// Un contador.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counter {
    pub id: u32,
    pub name: String,
    /// Índice en [`ICONS`].
    pub icon: usize,
    /// `#RRGGBB`; vacío = el de serie.
    pub color: String,
    pub unit: String,
    /// Al día; 0 = ninguno.
    pub goal: u32,
    /// Lo que se apunta con cada botón; 0 = sin botón.
    pub steps: [u32; 3],
    /// Tiene su página; si no, va con el Agua.
    pub own_page: bool,
    pub remind: Remind,
}

impl Default for Counter {
    fn default() -> Self {
        Self {
            id: WATER,
            name: String::new(),
            icon: 8,
            color: String::new(),
            unit: String::new(),
            goal: 0,
            steps: [1, 0, 0],
            own_page: false,
            remind: Remind {
                on: false,
                every_min: 60,
                from_hour: 9,
                to_hour: 18,
                days: 0,
                text: String::new(),
            },
        }
    }
}

/// Días de toques que se guardan; lo anterior se poda (D45).
pub const KEEP_DAYS: i64 = 30;

fn day_number(t: &LocalDateTime) -> i64 {
    days_from_civil(t.year, t.month, t.day)
}

/// Año, mes y día.
fn day(t: &LocalDateTime) -> (i32, u8, u8) {
    (t.year, t.month, t.day)
}

fn same_day(a: &LocalDateTime, b: &LocalDateTime) -> bool {
    day(a) == day(b)
}

/// Los toques del día de `now`. Van en orden (los pone [`place`], al leer
/// `data.json` y al apuntar): se buscan, sin recorrer los 30 días. Lo pregunta
/// cada anillo del notch cerrado en cada frame.
fn day_slice<'a>(entries: &'a [Entry], now: &LocalDateTime) -> &'a [Entry] {
    let from = entries.partition_point(|e| day(&e.at) < day(now));
    let rest = &entries[from..];
    &rest[..rest.partition_point(|e| day(&e.at) == day(now))]
}

/// Los toques de `id` el día de `now`.
fn of_day<'a>(entries: &'a [Entry], id: u32, now: &LocalDateTime) -> impl Iterator<Item = &'a Entry> {
    day_slice(entries, now).iter().filter(move |e| e.of == id)
}

/// Pone `e` en su sitio por la hora: detrás, salvo que el reloj haya vuelto
/// atrás o que alguien haya tocado el archivo.
#[inline(never)] // ocupa la décima parte que ordenar con `sort`
pub fn place(entries: &mut Vec<Entry>, e: Entry) {
    let i = entries.partition_point(|x| x.at <= e.at);
    entries.insert(i, e);
}

/// Apunta `e` y quita los que ya no se guardan.
pub fn add(entries: &mut Vec<Entry>, e: Entry, now: &LocalDateTime) {
    place(entries, e);
    prune(entries, now);
}

/// Lo apuntado en `id` el día de `now`.
pub fn today(entries: &[Entry], id: u32, now: &LocalDateTime) -> u32 {
    of_day(entries, id, now).fold(0, |a, e| a.saturating_add(e.n))
}

/// Lo apuntado en `id` en cada hora del día de `now`.
pub fn by_hour(entries: &[Entry], id: u32, now: &LocalDateTime) -> [u32; 24] {
    let mut h = [0u32; 24];
    for e in of_day(entries, id, now) {
        let n = &mut h[(e.at.hour as usize).min(23)];
        *n = n.saturating_add(e.n);
    }
    h
}

/// Porcentaje del objetivo, de 0 a 100 (lo de más no pasa de 100).
pub fn percent(n: u32, goal: u32) -> u32 {
    if goal == 0 {
        return 0;
    }
    ((n as u64 * 100 / goal as u64) as u32).min(100)
}

/// Quita los toques de hace más de `KEEP_DAYS` días, de cualquier contador.
pub fn prune(entries: &mut Vec<Entry>, now: &LocalDateTime) {
    let oldest = day_number(now) - KEEP_DAYS;
    entries.retain(|e| day_number(&e.at) >= oldest);
}

/// Si a la hora `now` toca recordar `c` (D46): con sus recordatorios
/// activados, en uno de sus días, dentro de la franja y sin el objetivo de hoy
/// cumplido, cuando han pasado `every_min` minutos desde lo más reciente de
/// hoy entre el inicio de la franja, el último toque y el último recordatorio.
pub fn reminder_due(now: &LocalDateTime, entries: &[Entry], last: Option<LocalDateTime>, c: &Counter) -> bool {
    if !reminders_apply(now, entries, c) {
        return false;
    }
    let anchor = of_day(entries, c.id, now)
        .map(|e| &e.at)
        .chain(last.as_ref().filter(|t| same_day(t, now)))
        .map(|t| t.minute_of_day())
        .fold(c.remind.from_hour as u32 * 60, u32::max);
    now.minute_of_day() >= anchor + c.remind.every_min.max(1)
}

/// Recordatorios activados, un día y una hora de los suyos, y sin el objetivo
/// de hoy cumplido.
fn reminders_apply(now: &LocalDateTime, entries: &[Entry], c: &Counter) -> bool {
    let r = &c.remind;
    let hour = now.hour;
    r.on && (r.days == 0 || r.days >> now.weekday() & 1 == 1)
        && hour >= r.from_hour
        && hour < r.to_hour
        && (c.goal == 0 || today(entries, c.id, now) < c.goal)
}

/// Si un recordatorio que venció con el notch abierto sigue haciendo falta al
/// cerrarlo: lo mismo que para avisar, y sin toques desde ese recordatorio.
pub fn reminder_still_wanted(now: &LocalDateTime, entries: &[Entry], last: Option<LocalDateTime>, c: &Counter) -> bool {
    if !reminders_apply(now, entries, c) {
        return false;
    }
    let since = last.filter(|r| same_day(r, now)).map(|r| r.minute_of_day());
    since.is_none_or(|r| !of_day(entries, c.id, now).any(|e| e.at.minute_of_day() >= r))
}

/// Qué hacer con los recordatorios según lo que pasa en el notch (D52): uno
/// se ve al vencer si el notch está libre; si está abierto, si se ve otro
/// aviso o si una apertura automática lo tapa, espera al cierre; apuntar algo
/// o apagar sus recordatorios lo anula.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reminders {
    /// Los que esperan, en el orden en que vencieron, y si deben sonar.
    pending: Vec<(u32, bool)>,
    /// Cuándo salió el último de cada contador.
    last: Vec<(u32, LocalDateTime)>,
}

impl Reminders {
    pub fn last(&self, id: u32) -> Option<LocalDateTime> {
        self.last.iter().find(|(i, _)| *i == id).map(|(_, t)| *t)
    }

    /// El recordatorio de `id` vence o se ve ahora: el siguiente cuenta desde aquí.
    pub fn seen(&mut self, id: u32, now: LocalDateTime) {
        self.last.retain(|(i, _)| *i != id);
        self.last.push((id, now));
    }

    /// Notchi arranca: vale por el recordatorio de cada contador del usuario
    /// (D194). No se guarda cuándo salió el último, y tras cada reinicio
    /// saldrían todos seguidos. El Agua sigue avisando al arrancar si toca.
    pub fn started(&mut self, list: &[Counter], now: LocalDateTime) {
        for c in list.iter().filter(|c| c.remind.on) {
            self.seen(c.id, now);
        }
    }

    /// Venció el de `id`; `busy`: el notch está abierto o enseña otro aviso.
    /// `Some(sonido)` = mostrarlo ahora.
    pub fn due(&mut self, id: u32, busy: bool) -> Option<bool> {
        if !busy {
            return Some(true);
        }
        self.clear(id);
        self.pending.push((id, true));
        None
    }

    /// El notch se abre solo (fin de una fase) con el recordatorio a la vista:
    /// vuelve a salir al cerrar, el primero y ya sin sonar.
    pub fn hidden_by_auto_open(&mut self, id: u32) {
        self.clear(id);
        self.pending.insert(0, (id, false));
    }

    /// Se apuntó algo o se apagaron sus recordatorios: el que espera no vale.
    pub fn clear(&mut self, id: u32) {
        self.pending.retain(|(i, _)| *i != id);
    }

    /// Se olvidan los de los contadores que ya no recuerdan.
    pub fn keep(&mut self, reminds: impl Fn(u32) -> bool) {
        self.pending.retain(|(i, _)| reminds(*i));
    }

    /// El notch se quedó libre: el siguiente que aún haga falta (`wanted`, con
    /// su último aviso) y si suena. Los que ya no, se olvidan.
    pub fn next(&mut self, wanted: impl Fn(u32, Option<LocalDateTime>) -> bool) -> Option<(u32, bool)> {
        while !self.pending.is_empty() {
            let (id, sound) = self.pending.remove(0);
            if wanted(id, self.last(id)) {
                return Some((id, sound));
            }
        }
        None
    }

    /// Si hay uno esperando (al notch cerrado o a que acabe el silencio).
    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

// Por un `Value`, como las fases del Pomodoro: el mismo código que ya escribe
// y lee el resto.
impl Serialize for Counter {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(s)
    }
}

/// Campo a campo: lo que no se entiende toma el valor de serie; lo que no es
/// un objeto se salta.
impl<'de> Deserialize<'de> for Counter {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        if !v.is_object() {
            return Err(serde::de::Error::custom("counter"));
        }
        Ok(Self::from_value(&v))
    }
}

impl Counter {
    #[inline(never)]
    fn to_value(&self) -> Value {
        let r = &self.remind;
        json!({
            "id": self.id,
            "name": self.name,
            "icon": ICONS[self.icon],
            "color": self.color,
            "unit": self.unit,
            "goal": self.goal,
            "steps": self.steps,
            "own_page": self.own_page,
            "remind": {
                "on": r.on,
                "every_min": r.every_min,
                "from_hour": r.from_hour,
                "to_hour": r.to_hour,
                "days": r.days,
                "text": r.text,
            },
        })
    }

    #[inline(never)]
    fn from_value(v: &Value) -> Self {
        let d = Self::default();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let int = |v: &Value, d: u32| v.as_u64().map_or(d, |n| n.min(u32::MAX as u64) as u32);
        let on = |v: &Value| v.as_bool().unwrap_or(false);
        let (r, steps) = (&v["remind"], &v["steps"]);
        Self {
            id: int(&v["id"], 0),
            name: text(&v["name"]),
            icon: v["icon"]
                .as_str()
                .and_then(|k| ICONS.iter().position(|i| *i == k))
                .unwrap_or(d.icon),
            color: text(&v["color"]),
            unit: text(&v["unit"]),
            goal: int(&v["goal"], 0),
            steps: if steps.is_array() {
                [0, 1, 2].map(|i| int(&steps[i], 0))
            } else {
                d.steps
            },
            own_page: on(&v["own_page"]),
            remind: Remind {
                on: on(&r["on"]),
                every_min: int(&r["every_min"], d.remind.every_min),
                from_hour: int(&r["from_hour"], d.remind.from_hour as u32).min(24) as u8,
                to_hour: int(&r["to_hour"], d.remind.to_hour as u32).min(24) as u8,
                days: int(&r["days"], 0) as u8,
                text: text(&r["text"]),
            },
        }
    }

    /// El Agua, con sus ajustes de siempre.
    #[inline(never)]
    pub fn water(w: &WaterSettings) -> Counter {
        Counter {
            id: WATER,
            icon: 0,
            goal: w.goal_ml,
            steps: [w.sip_ml, w.sip2_ml, w.sip3_ml],
            remind: Remind {
                on: w.reminders,
                every_min: w.every_min,
                from_hour: w.from_hour,
                to_hour: w.to_hour,
                days: w.days,
                text: w.text.clone(),
            },
            ..Default::default()
        }
    }

    pub fn is_water(&self) -> bool {
        self.id == WATER
    }

    pub fn title(&self) -> &str {
        match self.name.trim() {
            _ if self.is_water() => crate::t!("Water"),
            "" => crate::t!("Counter"),
            name => name,
        }
    }

    pub fn reminder_text(&self) -> &str {
        match self.remind.text.trim() {
            "" if self.is_water() => crate::t!("Time to drink some water"),
            "" => self.title(),
            text => text,
        }
    }

    /// Su color, antes de los acentos de la skin.
    #[inline(never)]
    pub fn tint(&self) -> Color {
        let usual = if self.is_water() { palette::WATER } else { palette::BLUE };
        crate::skin::parse(&self.color).map_or(usual, Color::hex)
    }

    /// Las cantidades con botón; a medio escribir (ninguna), de uno en uno.
    #[inline(never)]
    pub fn buttons(&self) -> Vec<u32> {
        let l: Vec<u32> = self.steps.into_iter().filter(|n| *n > 0).collect();
        if l.is_empty() {
            vec![1]
        } else {
            l
        }
    }

    /// Lo de hoy o el objetivo: "1,5 L", "2 tazas".
    #[inline(never)]
    pub fn amount(&self, n: u32) -> String {
        if self.is_water() {
            return crate::water::fmt_volume(n);
        }
        let n = crate::locale::current().int(n as u64);
        match self.unit.trim() {
            "" => n,
            unit => format!("{n} {unit}"),
        }
    }

    /// [`Counter::amount`], con el agua como se haya elegido.
    pub fn amount_as(&self, n: u32, water: usize) -> String {
        if self.is_water() {
            crate::water::fmt_volume_as(n, water)
        } else {
            self.amount(n)
        }
    }

    /// Lo que dice la página debajo de lo que va, con su objetivo: "de 2 L ·
    /// 60 %" o, según `Thing::GoalLine`, una de las dos cosas o lo que falta.
    pub fn goal_line(&self, n: u32, water: usize, how: usize) -> String {
        let liters = self.amount_as(self.goal, water);
        // El porcentaje con el formato de la región (D173).
        let share = crate::i18n::percent(percent(n, self.goal));
        match how {
            1 => crate::tf!("of {liters}", liters),
            2 => share,
            3 => match self.goal.saturating_sub(n) {
                0 => share,
                rest => crate::tf!("{amount} to go", amount = self.amount_as(rest, water)),
            },
            _ => crate::tf!("of {liters} · {share}", liters, share),
        }
    }

    /// Lo de hoy en una línea, para el recordatorio: "750 ml de 1,5 L hoy",
    /// "2 de 4 tazas hoy". La unidad, una vez; la del agua cambia con la cantidad.
    #[inline(never)]
    pub fn day_line(&self, n: u32) -> String {
        if self.goal == 0 {
            return crate::tf!("{n} today", n = self.amount(n));
        }
        let n = if self.is_water() {
            self.amount(n)
        } else {
            crate::locale::current().int(n as u64)
        };
        crate::tf!("{n} of {total} today", n, total = self.amount(self.goal))
    }

    /// [`Counter::day_line`] como se haya elegido (`Thing::CounterNotice`): lo
    /// que va del objetivo, su porcentaje, lo que falta o nada. Sin objetivo no
    /// hay parte que decir.
    pub fn day_line_as(&self, n: u32, how: usize) -> String {
        match how {
            3 => String::new(),
            1 | 2 if self.goal > 0 => self.share(n, how == 2),
            _ => self.day_line(n),
        }
    }

    /// `"60 %"` del objetivo o, con `left`, lo que falta (`"faltan 0,8 L"`);
    /// cumplido, siempre el porcentaje.
    #[inline(never)]
    pub fn share(&self, n: u32, left: bool) -> String {
        match self.goal.saturating_sub(n) {
            0 => crate::i18n::percent(100),
            rest if left => crate::tf!("{amount} to go", amount = self.amount(rest)),
            _ => crate::i18n::percent(percent(n, self.goal) as u8),
        }
    }

    /// Lo que pone el botón que apunta `n`.
    #[inline(never)]
    pub fn button(&self, n: u32) -> String {
        if self.is_water() {
            crate::water::fmt_amount(n)
        } else {
            format!("+{}", crate::locale::current().int(n as u64))
        }
    }
}

/// Un texto de una línea de `max` letras como mucho. Los espacios se quedan:
/// se limpia en cada tecla.
pub fn clean(text: &mut String, max: usize) {
    *text = text.chars().filter(|c| !c.is_control()).take(max).collect();
}

/// Una franja de horas con sentido: la de serie si está vacía.
pub fn clamp_hours(from: &mut u8, to: &mut u8) {
    (*from, *to) = ((*from).min(24), (*to).min(24));
    if from > to {
        std::mem::swap(from, to);
    }
    if from == to {
        (*from, *to) = (9, 18);
    }
}

/// Acota los contadores leídos o editados y da un id a los que no tienen uno
/// suyo: el primero de los repetidos se lo queda, con sus toques.
#[inline(never)]
pub fn sanitize(list: &mut Vec<Counter>) {
    list.truncate(COUNTERS_MAX);
    for i in 0..list.len() {
        let (done, rest) = list.split_at(i);
        let id = rest[0].id;
        if id == WATER || done.iter().any(|c| c.id == id) {
            list[i].id = new_id(list, 0);
        }
        let c = &mut list[i];
        clean(&mut c.name, NAME_MAX);
        clean(&mut c.unit, UNIT_MAX);
        clean(&mut c.remind.text, TEXT_MAX);
        // A medio escribir se queda, como el de una fase.
        if c.color.len() > 7 || !c.color.bytes().all(|b| b == b'#' || b.is_ascii_hexdigit()) {
            c.color.clear();
        }
        c.goal = c.goal.min(GOAL_MAX);
        c.steps = c.steps.map(|n| n.min(STEP_MAX));
        let r = &mut c.remind;
        r.every_min = r.every_min.clamp(15, 240);
        r.days &= 0x7F;
        clamp_hours(&mut r.from_hour, &mut r.to_hour);
    }
}

/// Un id que no tiene ninguno de `list`: la hora, para que no sea tampoco el
/// de uno borrado, o el que siga al mayor.
pub fn new_id(list: &[Counter], unix: i64) -> u32 {
    let top = list.iter().map(|c| c.id).max().unwrap_or(0);
    let now = unix.clamp(1, u32::MAX as i64) as u32;
    if now > top {
        return now;
    }
    let free = |id: &u32| list.iter().all(|c| c.id != *id);
    top.checked_add(1).or_else(|| (1..).find(free)).unwrap_or(1)
}

/// El número de un campo de texto: sus cifras; vacío, 0.
pub fn digits(text: &str, max: u32) -> u32 {
    let n = text.chars().filter_map(|c| c.to_digit(10));
    n.fold(0u32, |a, d| a.saturating_mul(10).saturating_add(d)).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_goes_as_chosen() {
        let mut c = Counter {
            id: 7,
            goal: 4,
            unit: "tazas".into(),
            ..Counter::default()
        };
        let at = |c: &Counter, n| [0, 1, 2, 3].map(|how| c.day_line_as(n, how));
        assert_eq!(at(&c, 1), ["1 de 4 tazas hoy", "25 %", "faltan 3 tazas", ""]);
        assert_eq!(at(&c, 6), ["6 de 4 tazas hoy", "100 %", "100 %", ""], "cumplido");
        c.goal = 0;
        assert_eq!(at(&c, 6), ["6 tazas hoy", "6 tazas hoy", "6 tazas hoy", ""], "sin objetivo");
    }

    fn at(day: u8, hour: u8, minute: u8) -> LocalDateTime {
        LocalDateTime {
            year: 2026,
            month: 10,
            day,
            hour,
            minute,
            second: 0,
        }
    }

    fn drink(day: u8, hour: u8, minute: u8, n: u32) -> Entry {
        Entry {
            at: at(day, hour, minute),
            n,
            of: WATER,
        }
    }

    fn sample() -> Vec<Entry> {
        vec![drink(27, 23, 50, 500), drink(28, 8, 0, 250), drink(28, 13, 10, 250)]
    }

    /// El Agua con sus ajustes de serie: los recordatorios de siempre.
    fn cfg() -> Counter {
        Counter::water(&WaterSettings::default())
    }

    fn coffee() -> Counter {
        Counter {
            id: 7,
            name: "Café".into(),
            icon: 1,
            unit: "tazas".into(),
            goal: 3,
            ..Default::default()
        }
    }

    #[test]
    fn today_counts_only_today() {
        assert_eq!(today(&sample(), WATER, &at(28, 15, 0)), 500);
    }

    #[test]
    fn each_counter_counts_its_own() {
        let mut v = sample();
        v.push(Entry {
            of: 7,
            ..drink(28, 13, 20, 2)
        });
        assert_eq!(today(&v, WATER, &at(28, 15, 0)), 500);
        assert_eq!(today(&v, 7, &at(28, 15, 0)), 2);
        assert_eq!(by_hour(&v, 7, &at(28, 15, 0))[13], 2);
        assert_eq!(by_hour(&v, WATER, &at(28, 15, 0))[13], 250);
    }

    #[test]
    fn huge_counts_from_a_hand_edited_file_do_not_overflow() {
        let v = vec![drink(28, 9, 0, u32::MAX), drink(28, 9, 1, 250)];
        assert_eq!(today(&v, WATER, &at(28, 15, 0)), u32::MAX);
        assert_eq!(by_hour(&v, WATER, &at(28, 15, 0))[9], u32::MAX);
    }

    #[test]
    fn by_hour_buckets() {
        let h = by_hour(&sample(), WATER, &at(28, 15, 0));
        assert_eq!(h[8], 250);
        assert_eq!(h[13], 250);
        assert_eq!(h.iter().sum::<u32>(), 500);
    }

    #[test]
    fn percent_caps_at_100() {
        assert_eq!(percent(750, 1500), 50);
        assert_eq!(percent(2000, 1500), 100);
        assert_eq!(percent(0, 0), 0);
    }

    #[test]
    fn touches_stay_in_order_whatever_the_clock_does() {
        let touch = |d: u8, h: u8, of: u32| Entry { of, ..drink(d, h, 0, 1) };
        let mut v = vec![touch(27, 9, 0), touch(28, 9, 7)];
        // El reloj se fue a mañana y volvió: lo de hoy sigue contando entero.
        add(&mut v, touch(29, 0, 7), &at(29, 0, 0));
        add(&mut v, touch(28, 10, 7), &at(28, 10, 0));
        add(&mut v, touch(28, 10, 0), &at(28, 10, 0));
        assert!(v.windows(2).all(|w| w[0].at <= w[1].at), "{v:?}");
        assert_eq!(v[3], touch(28, 10, 0), "a la misma hora, detrás");
        assert_eq!((today(&v, 7, &at(28, 11, 0)), today(&v, 0, &at(28, 11, 0))), (2, 1));
        assert_eq!((today(&v, 7, &at(29, 11, 0)), today(&v, 7, &at(30, 0, 0))), (1, 0));
        // Y poda: a los 30 días de los primeros quedan los de después.
        add(&mut v, touch(28, 12, 7), &at(28, 12, 0).add_days(30));
        assert!(v.iter().all(|e| e.at.day >= 28), "{v:?}");
    }

    /// El orden de cada idioma, con una plantilla fija, en `i18n`.
    #[test]
    fn the_line_of_the_day_is_one_sentence() {
        use crate::i18n::{scoped, Lang};
        let line = |tag: &str, goal, n| {
            let _l = scoped(Lang::from_tag(tag).unwrap());
            let c = Counter {
                id: 7,
                goal,
                ..Counter::default()
            };
            c.day_line(n)
        };
        assert_eq!(line("en", 8, 3), "3 of 8 today");
        assert_eq!(line("es-ES", 8, 3), "3 de 8 hoy");
        assert_eq!(line("es-ES", 0, 3), "3 hoy");
    }

    /// Cada anillo del notch cerrado lo pregunta en cada frame: solo se miran
    /// los toques de hoy, no los 30 días.
    #[test]
    fn only_the_touches_of_today_are_looked_at() {
        let old: Vec<Entry> = (1..=27)
            .flat_map(|d| (0..480).map(move |i| drink(d, (i / 20) as u8, 0, 1)))
            .collect();
        let mut v = old.clone();
        v.extend([drink(28, 9, 0, 250), drink(28, 10, 0, 500), drink(29, 0, 0, 9)]);
        assert_eq!(day_slice(&v, &at(28, 12, 0)).len(), 2);
        assert_eq!(today(&v, WATER, &at(28, 12, 0)), 750);
        assert!(day_slice(&old, &at(28, 12, 0)).is_empty() && day_slice(&[], &at(28, 12, 0)).is_empty());
    }

    #[test]
    fn prune_keeps_30_days() {
        let now = at(28, 12, 0);
        let old = |d: i64, of: u32| Entry {
            at: now.add_days(d),
            n: 250,
            of,
        };
        let mut v = vec![old(-31, 0), old(-31, 7), old(-29, 0), old(0, 9)];
        prune(&mut v, &now);
        assert_eq!(v, vec![old(-29, 0), old(0, 9)]);
    }

    #[test]
    fn no_reminder_when_off() {
        let mut c = cfg();
        c.remind.on = false;
        assert!(!reminder_due(&at(28, 12, 0), &[], None, &c));
    }

    #[test]
    fn no_reminder_outside_the_window() {
        assert!(!reminder_due(&at(28, 8, 59), &[], None, &cfg()));
        assert!(!reminder_due(&at(28, 18, 0), &[], None, &cfg()));
    }

    #[test]
    fn first_reminder_an_interval_after_the_window_opens() {
        assert!(!reminder_due(&at(28, 9, 59), &[], None, &cfg()));
        assert!(reminder_due(&at(28, 10, 0), &[], None, &cfg()));
    }

    #[test]
    fn a_drink_moves_the_next_reminder() {
        let v = vec![drink(28, 10, 30, 250)];
        assert!(!reminder_due(&at(28, 11, 29), &v, None, &cfg()));
        assert!(reminder_due(&at(28, 11, 30), &v, None, &cfg()));
    }

    #[test]
    fn another_counter_does_not_move_it() {
        let v = vec![Entry {
            of: 7,
            ..drink(28, 10, 30, 1)
        }];
        assert!(reminder_due(&at(28, 10, 40), &v, None, &cfg()));
        assert!(reminder_still_wanted(&at(28, 10, 40), &v, Some(at(28, 10, 0)), &cfg()));
    }

    #[test]
    fn a_reminder_moves_the_next_one() {
        let last = Some(at(28, 10, 0));
        assert!(!reminder_due(&at(28, 10, 59), &[], last, &cfg()));
        assert!(reminder_due(&at(28, 11, 0), &[], last, &cfg()));
    }

    #[test]
    fn no_reminder_once_goal_reached() {
        let v: Vec<_> = (0..6).map(|i| drink(28, 9, i, 250)).collect();
        for h in 10..18 {
            assert!(!reminder_due(&at(28, h, 0), &v, None, &cfg()), "{h}:00");
        }
    }

    #[test]
    fn without_a_goal_it_keeps_reminding() {
        let mut c = coffee();
        c.goal = 0;
        c.remind.on = true;
        let v: Vec<_> = (0..50)
            .map(|i| Entry {
                of: 7,
                ..drink(28, 9, i, 9)
            })
            .collect();
        assert!(reminder_due(&at(28, 11, 0), &v, None, &c));
    }

    #[test]
    fn only_on_the_chosen_days() {
        let mut c = cfg();
        // El 28 de octubre de 2026 es miércoles (bit 3).
        c.remind.days = 1 << 3;
        assert!(reminder_due(&at(28, 12, 0), &[], None, &c));
        assert!(!reminder_due(&at(29, 12, 0), &[], None, &c));
        c.remind.days = 0;
        assert!(reminder_due(&at(29, 12, 0), &[], None, &c));
    }

    #[test]
    fn yesterday_drinks_do_not_anchor_reminders() {
        let v = vec![drink(27, 17, 50, 250)];
        assert!(!reminder_due(&at(28, 9, 30), &v, Some(at(27, 17, 0)), &cfg()));
        assert!(reminder_due(&at(28, 10, 0), &v, Some(at(27, 17, 0)), &cfg()));
    }

    #[test]
    fn pending_reminder_still_wanted_only_if_nothing_changed() {
        let last = Some(at(28, 10, 0));
        assert!(reminder_still_wanted(&at(28, 10, 40), &[], last, &cfg()));
        // Bebió después del recordatorio.
        assert!(!reminder_still_wanted(&at(28, 10, 40), &[drink(28, 10, 20, 250)], last, &cfg()));
        // Un trago de antes del recordatorio no cuenta.
        assert!(reminder_still_wanted(&at(28, 10, 40), &[drink(28, 9, 50, 250)], last, &cfg()));
        // Apagó los recordatorios, se salió de la franja o llegó al objetivo.
        let mut off = cfg();
        off.remind.on = false;
        assert!(!reminder_still_wanted(&at(28, 10, 40), &[], last, &off));
        assert!(!reminder_still_wanted(&at(28, 18, 5), &[], Some(at(28, 17, 30)), &cfg()));
        let v: Vec<_> = (0..6).map(|i| drink(28, 9, i, 250)).collect();
        assert!(!reminder_still_wanted(&at(28, 10, 40), &v, last, &cfg()));
    }

    const ANY: fn(u32, Option<LocalDateTime>) -> bool = |_, _| true;

    #[test]
    fn due_while_closed_shows_with_sound() {
        let mut q = Reminders::default();
        assert_eq!(q.due(WATER, false), Some(true));
        assert_eq!(q.next(ANY), None);
    }

    #[test]
    fn due_while_open_shows_once_after_collapse() {
        let mut q = Reminders::default();
        assert!(!q.is_pending());
        assert_eq!(q.due(WATER, true), None);
        assert!(q.is_pending(), "espera al cierre o a que pase el silencio");
        assert_eq!(q.next(ANY), Some((WATER, true)));
        assert_eq!(q.next(ANY), None);
        assert!(!q.is_pending());
    }

    #[test]
    fn auto_open_requeues_the_visible_reminder_quietly() {
        let mut q = Reminders::default();
        q.due(7, true);
        assert_eq!(q.due(WATER, false), Some(true));
        q.hidden_by_auto_open(WATER);
        assert_eq!(q.next(ANY), Some((WATER, false)), "vuelve el primero");
        assert_eq!(q.next(ANY), Some((7, true)));
    }

    #[test]
    fn several_wait_their_turn_once_each() {
        let mut q = Reminders::default();
        for id in [WATER, 7, 9, 7] {
            q.due(id, true);
        }
        q.clear(9);
        assert_eq!(q.next(ANY), Some((WATER, true)));
        assert_eq!(q.next(ANY), Some((7, true)));
        assert_eq!(q.next(ANY), None);
    }

    #[test]
    fn a_deleted_counter_waits_for_nothing() {
        let mut q = Reminders::default();
        q.due(WATER, true);
        q.due(7, true);
        q.keep(|id| id == WATER);
        assert_eq!(q.next(ANY), Some((WATER, true)));
        assert!(!q.is_pending());
    }

    #[test]
    fn drink_or_reminders_off_drop_the_pending_one() {
        let mut q = Reminders::default();
        q.due(WATER, true);
        q.clear(WATER);
        assert_eq!(q.next(ANY), None);
    }

    #[test]
    fn a_pending_one_no_longer_wanted_is_dropped() {
        let mut q = Reminders::default();
        q.due(WATER, true);
        q.due(7, true);
        q.seen(7, at(28, 10, 0));
        // Pasa al siguiente que sí, y pregunta con su último aviso.
        let next = q.next(|id, last| id == 7 && last == Some(at(28, 10, 0)));
        assert_eq!(next, Some((7, true)));
        assert_eq!(q.next(ANY), None);
    }

    #[test]
    fn each_one_remembers_its_last_reminder() {
        let mut q = Reminders::default();
        q.seen(7, at(28, 10, 0));
        q.seen(WATER, at(28, 11, 0));
        q.seen(7, at(28, 12, 0));
        assert_eq!(
            (q.last(7), q.last(WATER), q.last(9)),
            (Some(at(28, 12, 0)), Some(at(28, 11, 0)), None)
        );
    }

    #[test]
    fn starting_counts_as_a_reminder_already_seen() {
        let mut s = crate::settings::Settings::default();
        s.water.reminders = true;
        for id in [7, 9] {
            let mut c = Counter { id, ..Default::default() };
            c.remind.on = id == 7;
            s.counters.push(c);
        }
        let mut q = Reminders::default();
        q.started(&s.counters, at(28, 12, 0));
        let due = |q: &Reminders, id: u32, now: LocalDateTime, v: &[Entry]| s.reminder(id, &now, v, q.last(id), reminder_due);
        assert!(!due(&q, 7, at(28, 12, 0), &[]), "al arrancar no salen todos a la vez");
        assert!(!due(&q, 7, at(28, 12, 59), &[]));
        assert!(due(&q, 7, at(28, 13, 0), &[]), "el primero, a su intervalo");
        let cup = Entry {
            of: 7,
            ..drink(28, 12, 30, 1)
        };
        assert!(!due(&q, 7, at(28, 13, 0), &[cup]));
        // El Agua, como siempre: al arrancar, si toca (D46). Uno apagado no
        // se anota: al encenderlo avisa si ya tocaba.
        assert!(due(&q, WATER, at(28, 12, 0), &[]));
        assert_eq!(q.last(9), None);
    }

    #[test]
    fn the_water_counter_says_what_its_settings_say() {
        let w = WaterSettings {
            sip2_ml: 500,
            days: 0b10,
            text: "Agua ya".into(),
            ..Default::default()
        };
        let c = Counter::water(&w);
        assert_eq!((c.id, c.goal, c.buttons(), c.own_page), (WATER, 1500, vec![250, 500], false));
        assert_eq!(
            (c.remind.on, c.remind.every_min, c.remind.from_hour, c.remind.to_hour),
            (true, 60, 9, 18)
        );
        assert_eq!((c.remind.days, c.reminder_text(), c.title()), (0b10, "Agua ya", "Agua"));
        assert_eq!(cfg().reminder_text(), "Hora de beber agua");
        assert_eq!((c.amount(1500).as_str(), c.button(250).as_str()), ("1,5 L", "250 ml"));
        assert_eq!(ICONS[c.icon], "drop");
        assert_eq!(c.tint(), palette::WATER);
    }

    #[test]
    fn a_counter_reads_as_the_user_wrote_it() {
        let mut c = coffee();
        assert_eq!((c.amount(2).as_str(), c.button(1).as_str(), c.title()), ("2 tazas", "+1", "Café"));
        assert_eq!(c.reminder_text(), "Café");
        assert_eq!(c.amount(12_500), "12.500 tazas");
        c.unit = " ".into();
        c.name = "  ".into();
        assert_eq!((c.amount(2).as_str(), c.title()), ("2", "Contador"));
        c.color = "#C98B5E".into();
        assert_eq!(c.tint(), Color::hex(0xC98B5E));
        c.color = "#C9".into();
        assert_ne!(c.tint(), palette::WATER, "a medio escribir, el de serie");
        // Sin ninguna cantidad (a medio escribir), se apunta de uno en uno.
        c.steps = [0, 0, 0];
        assert_eq!(c.buttons(), [1]);
        c.steps = [0, 5, 0];
        assert_eq!(c.buttons(), [5]);
    }

    #[test]
    fn counters_round_trip() {
        let c = Counter {
            color: "#C98B5E".into(),
            steps: [1, 2, 0],
            own_page: true,
            remind: Remind {
                on: true,
                every_min: 90,
                from_hour: 8,
                to_hour: 13,
                days: 0b0111110,
                text: "¿Un café?".into(),
            },
            ..coffee()
        };
        let text = serde_json::to_string(&c).unwrap();
        assert!(text.contains(r#""icon":"cup""#) && text.contains(r#""steps":[1,2,0]"#), "{text}");
        assert_eq!(serde_json::from_str::<Counter>(&text).unwrap(), c);
    }

    #[test]
    fn a_wrong_field_costs_only_itself() {
        let bad = r##"{"id":7,"name":4,"icon":"rocket","color":[],"unit":"tazas","goal":-3,"steps":["a",5,99999999999],
            "own_page":"sí","remind":{"on":true,"every_min":"x","from_hour":300,"days":4000,"text":null}}"##;
        let mut l = vec![serde_json::from_str::<Counter>(bad).unwrap()];
        sanitize(&mut l);
        let (c, d) = (&l[0], Counter::default());
        assert_eq!((c.id, c.name.as_str(), c.icon, c.unit.as_str()), (7, "", d.icon, "tazas"));
        assert_eq!((c.goal, c.steps, c.own_page), (0, [0, 5, STEP_MAX], false));
        assert_eq!((c.remind.on, c.remind.every_min, c.remind.days), (true, 60, 4000u32 as u8 & 0x7F));
        assert!(c.remind.from_hour < c.remind.to_hour);
        assert!(serde_json::from_str::<Counter>("5").is_err() && serde_json::from_str::<Counter>("null").is_err());
        let empty: Counter = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Counter::default());
    }

    #[test]
    fn sanitize_gives_every_counter_its_own_id() {
        let mut l = vec![coffee(), coffee(), Counter::default()];
        sanitize(&mut l);
        assert_eq!(l[0].id, 7, "el primero conserva el suyo y sus toques");
        let ids: std::collections::HashSet<u32> = l.iter().map(|c| c.id).collect();
        assert!(ids.len() == 3 && !ids.contains(&WATER), "{ids:?}");
        let was = l.clone();
        sanitize(&mut l);
        assert_eq!(l, was, "ya bien, no cambia nada");
        let mut many = vec![coffee(); COUNTERS_MAX + 5];
        many[0].name = "x".repeat(200) + "\n";
        many[0].remind.text = "y".repeat(200);
        many[0].id = u32::MAX;
        sanitize(&mut many);
        assert_eq!(many.len(), COUNTERS_MAX);
        assert_eq!((many[0].name.len(), many[0].remind.text.len()), (NAME_MAX, TEXT_MAX));
        let ids: std::collections::HashSet<u32> = many.iter().map(|c| c.id).collect();
        assert!(ids.len() == COUNTERS_MAX && !ids.contains(&WATER));
    }

    #[test]
    fn a_new_id_was_never_used() {
        let l = vec![coffee()];
        assert_eq!(new_id(&l, 1_766_480_000), 1_766_480_000);
        // Con el reloj atrasado, o dos en el mismo segundo.
        assert_eq!(new_id(&l, 0), 8);
        assert_eq!(new_id(&l, 7), 8);
        assert_eq!(new_id(&[], -5), 1);
    }

    #[test]
    fn a_number_field_takes_what_reads_as_a_number() {
        assert_eq!(digits("250", 1000), 250);
        assert_eq!(digits("", 1000), 0);
        assert_eq!(digits("12a 5", 1000), 125);
        assert_eq!(digits("99999999999999999999", 1000), 1000);
    }
}
