//! Las tareas (spec del planificador, 6.5, y "Tareas sin corsé"): el modelo
//! de `data.json` v6, con día, hora, lista, nota, repetición, avisos,
//! prioridad y etiquetas, y lo que se hace con ellas. Un valor imposible
//! escrito a mano se lee como su valor por defecto (D66).

use crate::datetime::{at_minute, Date, LocalDateTime};
use crate::geom::{palette, Color};
use crate::i18n::Text;
use crate::limits::{Limit, Limits};
use crate::locale;
use crate::recur::{Rule, Week};
use crate::textedit::clean;
use serde::de::DeserializeOwned;
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// Largo máximo del nombre de una lista (D67).
pub const MAX_LIST_NAME: usize = 30;
/// Cuánto aplaza Snooze el aviso "Time's up" (spec 6.4).
#[cfg(test)]
pub const SNOOZE_MIN: i64 = 10;

/// Lee un campo y, si su valor es imposible (una fecha que no existe, un
/// número enorme, un nombre desconocido), usa su valor por defecto en vez de
/// rechazar el archivo entero (D66).
pub(crate) fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

/// Una lista en la que cada elemento se lee por su cuenta: los que no se
/// pueden leer se pierden solos, no la lista entera; lo que no es una lista
/// queda vacío (D77).
pub(crate) fn lenient_list<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::Array(items) => items.into_iter().filter_map(|i| serde_json::from_value(i).ok()).collect(),
        _ => Vec::new(),
    })
}

/// Como [`lenient_list`], pero lo que no es una lista es un error.
pub(crate) fn strict_list<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let items = Vec::<Value>::deserialize(d)?.into_iter();
    Ok(items.filter_map(|i| serde_json::from_value(i).ok()).collect())
}

/// Las tareas de `data.json`. Cada una se lee por su cuenta y campo a campo,
/// para que una mal escrita a mano no se pierda ni pierda a las demás: una
/// que es solo un texto se lee como su título. Lo que no es una lista sí es
/// un error: el archivo se aparta entero en vez de quedarse sin tareas.
fn read_tasks<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Task>, D::Error> {
    Ok(Vec::<Value>::deserialize(d)?.into_iter().filter_map(Task::from_value).collect())
}

/// Las listas, igual.
fn read_lists<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<TodoList>, D::Error> {
    let lists = Vec::<Value>::deserialize(d)?.into_iter();
    Ok(lists.filter_map(TodoList::from_value).collect())
}

/// El campo `key`, o su valor por defecto si falta o no se entiende.
fn field<T: DeserializeOwned + Default>(m: &mut Map<String, Value>, key: &str) -> T {
    m.remove(key).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

/// Un texto; un número o un sí o no escritos a mano sin comillas también lo
/// son.
fn text_field(m: &mut Map<String, Value>, key: &str) -> String {
    match m.remove(key) {
        Some(Value::String(s)) => s,
        Some(v @ (Value::Number(_) | Value::Bool(_))) => v.to_string(),
        _ => String::new(),
    }
}

/// Los elementos de una lista que se entienden.
fn each<T>(m: &Map<String, Value>, key: &str, read: impl FnMut(&Value) -> Option<T>) -> Option<Vec<T>> {
    Some(m.get(key)?.as_array()?.iter().filter_map(read).collect())
}

names! {
    /// Cada cuánto se repite una tarea (spec 6.3, plan B): cómo se escribe en
    /// `data.json` y cómo se llama en el editor.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Repeat {
        #[default]
        Never = "never" => Text::new("Never"),
        Daily = "daily" => Text::new("Every day"),
        Weekdays = "weekdays" => Text::new("Weekdays"),
        Weekly = "weekly" => Text::new("Every week"),
        Monthly = "monthly" => Text::new("Every month"),
        /// Lo que diga [`Task::custom`].
        Custom = "custom" => Text::new("Custom…"),
    }
}

names! {
    /// En qué se cuenta una repetición a medida.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Unit {
        Day = "day",
        #[default]
        Week = "week",
        Month = "month",
    }
}

/// Hasta cuándo se repite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum End {
    #[default]
    Never,
    /// La última ocurrencia es ese día o antes.
    Until(Date),
    /// Cuántas veces quedan por hacer, contando la que toca; 1 o más.
    Left(u16),
}

/// Una repetición a medida: cada `every` días, semanas o meses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Custom {
    pub every: u16,
    pub unit: Unit,
    /// Con semanas, en qué días (bit 0 = domingo); 0, el de la tarea.
    pub days: u8,
    pub end: End,
    /// El día que tocaba, si la tarea se movió: la serie sigue contando
    /// desde él y no desde el día al que se llevó.
    pub from: Option<Date>,
}

/// Lo más espaciada que puede ser una repetición y lo más que puede durar.
pub const EVERY_MAX: u16 = 365;
pub const TIMES_MAX: u16 = 999;

impl Default for Custom {
    fn default() -> Self {
        Custom {
            every: 1,
            unit: Unit::Week,
            days: 0,
            end: End::Never,
            from: None,
        }
    }
}

impl Custom {
    /// La repetición a medida que hace lo mismo que `repeat` en una tarea de
    /// `date`: con lo que empieza el panel "Personalizada".
    pub fn like(repeat: Repeat, date: Date) -> Custom {
        let (unit, days) = match repeat {
            Repeat::Daily => (Unit::Day, 0),
            Repeat::Monthly => (Unit::Month, 0),
            Repeat::Weekdays => (Unit::Week, locale::current().workdays & 0x7F),
            Repeat::Never | Repeat::Weekly | Repeat::Custom => (Unit::Week, 1 << date.weekday()),
        };
        Custom {
            unit,
            days,
            ..Custom::default()
        }
    }

    /// Dentro de sus máximos.
    fn tidy(mut self) -> Custom {
        self.every = self.every.clamp(1, EVERY_MAX);
        self.days &= 0x7F;
        if let End::Left(n) = &mut self.end {
            *n = (*n).clamp(1, TIMES_MAX);
        }
        self
    }

    fn is_default(&self) -> bool {
        *self == Custom::default()
    }

    fn from_value(v: Option<Value>) -> Custom {
        let Some(Value::Object(m)) = v else {
            return Custom::default();
        };
        let number = |key| m.get(key).and_then(Value::as_u64).map(|n| n.min(u16::MAX.into()) as u16);
        let day = |v: &Value| crate::rules::DAY_NAMES.iter().position(|n| Some(*n) == v.as_str());
        let until = m.get("until").and_then(Value::as_str).and_then(Date::parse);
        Custom {
            every: number("every").unwrap_or(1),
            unit: Unit::read(m.get("unit")).unwrap_or_default(),
            days: each(&m, "days", day).unwrap_or_default().into_iter().fold(0, |d, i| d | 1 << i),
            end: match (until, number("left")) {
                (Some(d), _) => End::Until(d),
                (None, Some(n)) if n > 0 => End::Left(n),
                _ => End::Never,
            },
            from: m.get("from").and_then(Value::as_str).and_then(Date::parse),
        }
        .tidy()
    }

    /// Qué días de la semana lleva, desde el primero del usuario.
    fn weekdays(&self) -> impl Iterator<Item = usize> + '_ {
        let order = locale::current().week_order();
        order.into_iter().map(usize::from).filter(|d| self.days >> d & 1 == 1)
    }

    /// `"Cada 2 semanas · lun, mié · quedan 7"`, como sale en el editor.
    pub fn summary(&self) -> String {
        let n = self.every;
        let f = locale::current();
        let mut out = match (self.unit, n) {
            (Unit::Day, 1) => crate::t!("Every day").to_string(),
            (Unit::Week, 1) => crate::t!("Every week").to_string(),
            (Unit::Month, 1) => crate::t!("Every month").to_string(),
            (Unit::Day, _) => crate::tn!("Every {n} day", "Every {n} days", n),
            (Unit::Week, _) => crate::tn!("Every {n} week", "Every {n} weeks", n),
            (Unit::Month, _) => crate::tn!("Every {n} month", "Every {n} months", n),
        };
        if self.unit == Unit::Week && self.days != 0 {
            let days: Vec<&str> = self.weekdays().map(|d| f.days_short[d].as_str()).collect();
            out = format!("{out} · {}", days.join(", "));
        }
        match self.end {
            End::Never => out,
            End::Until(d) => {
                let date = f.date(&f.day_month_year(), d);
                format!("{out} · {}", crate::tf!("until {date}", date))
            }
            End::Left(n) => format!("{out} · {}", crate::tn!("{n} time left", "{n} times left", n)),
        }
    }
}

impl Serialize for Custom {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("every", &self.every)?;
        m.serialize_entry("unit", &self.unit)?;
        if self.days != 0 {
            let days = (0..7).filter(|d| self.days >> d & 1 == 1);
            m.serialize_entry("days", &days.map(|d| crate::rules::DAY_NAMES[d]).collect::<Vec<_>>())?;
        }
        match self.end {
            End::Never => {}
            End::Until(d) => m.serialize_entry("until", &d.to_string())?,
            End::Left(n) => m.serialize_entry("left", &n)?,
        }
        if let Some(d) = self.from {
            m.serialize_entry("from", &d.to_string())?;
        }
        m.end()
    }
}

names! {
    /// Lo importante que es una tarea. Ordena de menos a más.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Priority {
        #[default]
        None = "none" => Text::new("No priority"),
        Low = "low" => Text::ctx("priority", "Low"),
        Medium = "medium" => Text::ctx("priority", "Medium"),
        High = "high" => Text::ctx("priority", "High"),
    }
}

impl Priority {
    /// Lo que se ve en una fila, delante del título.
    pub fn mark(self) -> &'static str {
        &"!!!"[..self as usize]
    }

    /// Lo que se ve en su lugar, según `Thing::TaskPriority`: sus signos, un
    /// punto o su nombre.
    pub fn shown(self, how: usize) -> &'static str {
        match how {
            1 => "●",
            2 => self.label(),
            _ => self.mark(),
        }
    }

    fn is_none(&self) -> bool {
        *self == Priority::None
    }
}

/// Cuántos avisos propios puede llevar una tarea y lo más que puede
/// adelantarse uno: cuatro semanas.
pub const LEADS_MAX: usize = 8;
pub const LEAD_MAX: u32 = 4 * 7 * 24 * 60;

/// Cuánto antes avisa, con la unidad más grande que lo dice entero:
/// `"A la hora"`, `"45 min antes"`, `"2 horas antes"`, `"1 semana antes"`.
pub fn lead_label(min: u32) -> String {
    const HOUR: u32 = 60;
    const DAY: u32 = 24 * HOUR;
    const WEEK: u32 = 7 * DAY;
    if min == 0 {
        crate::t!("At the time").to_string()
    } else if min.is_multiple_of(WEEK) {
        crate::tn!("{n} week before", "{n} weeks before", min / WEEK)
    } else if min.is_multiple_of(DAY) {
        crate::tn!("{n} day before", "{n} days before", min / DAY)
    } else if min.is_multiple_of(HOUR) {
        crate::tn!("{n} hour before", "{n} hours before", min / HOUR)
    } else {
        crate::tf!("{n} min before", n = min)
    }
}

/// [`lead_label`] o, con `Thing::TaskLead`, a qué hora avisa de lo de `at`; si
/// es otro día, con él.
pub fn lead_text(at: LocalDateTime, lead: u32, how: usize) -> String {
    if how != 1 {
        return lead_label(lead);
    }
    let when = at.add_minutes(-i64::from(lead));
    let time = fmt_time(when.minute_of_day() as u16);
    match Date::of(&when) {
        d if d == Date::of(&at) => time,
        d => format!("{} · {time}", locale::current().date("ddd d", d)),
    }
}

/// Las etiquetas de una fila, según `Thing::TaskTags`.
pub fn tags_text(tags: &[String], how: usize) -> String {
    match how {
        1 => tags.join(", "),
        2 => String::new(),
        _ => format!("#{}", tags.join(" #")),
    }
}

/// Lo de hoy, según `Thing::TodoCount`: "2/5 hoy", "3 por hacer" o "40 %".
pub fn day_count(done: usize, total: usize, how: usize) -> String {
    let f = locale::current();
    match how {
        1 => crate::tn!("{n} left", "{n} left", total.saturating_sub(done)),
        2 if total > 0 => crate::i18n::percent((done * 100 / total) as i64),
        _ => format!("{}/{} {}", f.int(done as u64), f.int(total as u64), crate::t!("today")),
    }
}

/// Cuántas etiquetas puede llevar una tarea y lo larga que puede ser cada una.
pub const TAGS_MAX: usize = 10;
pub const MAX_TAG: usize = 30;

/// Las etiquetas de un texto separado por comas, sin `#`, sin vacías y sin
/// repetidas (tampoco por las mayúsculas).
fn tidy_tags<'a>(tags: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags.flat_map(|t| t.split(',')) {
        let tag = tidy_title(tag.trim().trim_start_matches('#'), MAX_TAG);
        let tag = tag.trim_end();
        if !tag.is_empty() && out.len() < TAGS_MAX && !has_tag(&out, tag) {
            out.push(tag.to_string());
        }
    }
    out
}

/// Si `tags` lleva `tag`, sin mirar las mayúsculas.
fn has_tag(tags: &[String], tag: &str) -> bool {
    let tag = tag.to_lowercase();
    tags.iter().any(|t| t.to_lowercase() == tag)
}

names! {
    /// Los colores de las listas.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub enum ListColor {
        Sky = "sky",
        Coral = "coral",
        Mint = "mint",
        Sun = "sun",
        #[default]
        Violet = "violet",
    }
}

impl ListColor {
    pub fn color(self) -> Color {
        match self {
            ListColor::Sky => palette::TASK_SKY,
            ListColor::Coral => palette::TASK_CORAL,
            ListColor::Mint => palette::TASK_MINT,
            ListColor::Sun => palette::TASK_SUN,
            ListColor::Violet => palette::TASK_VIOLET,
        }
    }
}

/// Una lista de tareas (Personal, Trabajo…).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TodoList {
    pub id: u32,
    pub name: String,
    pub color: ListColor,
}

impl TodoList {
    fn from_value(v: Value) -> Option<TodoList> {
        let Value::Object(mut m) = v else { return None };
        Some(TodoList {
            id: field(&mut m, "id"),
            name: text_field(&mut m, "name"),
            color: ListColor::read(m.get("color")).unwrap_or_default(),
        })
    }
}

/// Una tarea. Sin día va a "No date"; con hora avisará (plan B). Lo que
/// llegó con la v6 solo se escribe si tiene algo.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Task {
    pub id: u64,
    pub title: String,
    pub date: Option<Date>,
    /// Minutos desde medianoche.
    pub time: Option<u16>,
    pub list: u32,
    pub note: String,
    pub repeat: Repeat,
    /// La repetición a medida; solo cuenta con [`Repeat::Custom`].
    #[serde(rename = "rule", skip_serializing_if = "Custom::is_default")]
    pub custom: Custom,
    /// El día del mes al que vuelve una mensual (los meses cortos usan el
    /// último); sin él, el día de `date` (D66).
    pub repeat_day: Option<u8>,
    pub done: bool,
    pub done_at: Option<LocalDateTime>,
    /// Los días en que se hizo una tarea repetida.
    pub completions: Vec<Date>,
    /// Sus avisos, en minutos antes de su hora y de menor a mayor. `None`,
    /// los de Configuración; vacío, ninguno.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leads: Option<Vec<u32>>,
    pub snoozed_until: Option<LocalDateTime>,
    /// Hasta qué momento de aviso se ha avisado: los de antes ya no salen.
    pub alerted: Option<LocalDateTime>,
    #[serde(skip_serializing_if = "Priority::is_none")]
    pub priority: Priority,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub created: LocalDateTime,
}

impl Task {
    fn from_value(v: Value) -> Option<Task> {
        let mut m = match v {
            Value::Object(m) => m,
            Value::String(title) => return Some(Task { title, ..Task::default() }),
            _ => return None,
        };
        let day = |v: &Value| v.as_str().and_then(Date::parse);
        let lead = |v: &Value| v.as_u64().map(|n| n.min(LEAD_MAX.into()) as u32);
        // Vacía es "Sin avisos"; una en la que nada se entiende, los de serie.
        let silent = m.get("leads").and_then(Value::as_array).is_some_and(Vec::is_empty);
        Some(Task {
            repeat: Repeat::read(m.get("repeat")).unwrap_or_default(),
            priority: Priority::read(m.get("priority")).unwrap_or_default(),
            completions: each(&m, "completions", day).unwrap_or_default(),
            leads: each(&m, "leads", lead).filter(|l| silent || !l.is_empty()),
            tags: each(&m, "tags", |v| v.as_str().map(str::to_string)).unwrap_or_default(),
            custom: Custom::from_value(m.remove("rule")),
            id: field(&mut m, "id"),
            title: text_field(&mut m, "title"),
            date: field(&mut m, "date"),
            time: field(&mut m, "time"),
            list: field(&mut m, "list"),
            note: text_field(&mut m, "note"),
            repeat_day: field(&mut m, "repeat_day"),
            done: field(&mut m, "done"),
            done_at: field(&mut m, "done_at"),
            snoozed_until: field(&mut m, "snoozed_until"),
            alerted: field(&mut m, "alerted"),
            created: field(&mut m, "created"),
        })
    }

    /// Su día y su hora, si tiene los dos.
    pub fn moment(&self) -> Option<LocalDateTime> {
        Some(at_minute(self.date?, self.time?))
    }

    /// Los momentos en que avisa: los de sus avisos y el final del
    /// aplazamiento, sin antelación, si lo hay (D70).
    fn alert_moments(&self, lead: u32) -> Vec<LocalDateTime> {
        let mut out = self.own_moments(lead);
        out.extend(self.snoozed_until);
        out
    }

    /// Uno por cada aviso suyo o, si no tiene propios, `lead` minutos antes
    /// de su hora ("Avisar antes", D181).
    fn own_moments(&self, lead: u32) -> Vec<LocalDateTime> {
        let Some(at) = self.moment() else {
            return Vec::new();
        };
        let leads = self.leads.as_deref().unwrap_or(std::slice::from_ref(&lead));
        leads.iter().map(|l| at.add_minutes(-i64::from(*l))).collect()
    }

    /// Si con el aviso de `at` vence: ya pasó el último de los suyos y no se
    /// había avisado hasta ahí. El aplazamiento no cuenta.
    fn comes_due(&self, at: LocalDateTime, lead: u32) -> bool {
        let last = self.own_moments(lead).into_iter().max();
        last.is_some_and(|last| last <= at && self.alerted.is_none_or(|a| a < last))
    }

    /// Si su aviso sale antes de su hora, también tras posponerlo.
    pub fn alert_is_early(&self, now: &LocalDateTime) -> bool {
        self.moment().is_some_and(|at| at > *now)
    }

    /// El día que le tocaba en su serie: el suyo, si no se movió.
    pub fn series_day(&self) -> Option<Date> {
        self.custom.from.or(self.date)
    }

    /// Desde cuándo se busca la siguiente ocurrencia: después de lo más tarde
    /// entre su día, el que le tocaba y hoy (spec 6.3, D68).
    fn next_from(&self, today: Date) -> Date {
        [self.date, self.custom.from].into_iter().flatten().fold(today, Date::max)
    }

    /// Su regla de repetición, si se repite y tiene día.
    pub fn rule(&self) -> Option<Rule> {
        // Lo de casi todas, sin pedir los formatos.
        if self.repeat == Repeat::Never {
            return None;
        }
        self.rule_in(Week::current())
    }

    /// [`Self::rule`] con la semana ya pedida, para recorrer muchas.
    fn rule_in(&self, week: Week) -> Option<Rule> {
        let anchor = self.series_day()?;
        Rule::new(self.repeat, &self.custom, anchor, self.repeat_day.unwrap_or(anchor.day), week)
    }

    /// Las ocurrencias que vendrán después de la que toca (D69), vistas
    /// `today`. Una atrasada seguirá desde hoy, como al marcarla: las que
    /// pasaron sin hacerse no gastan ninguna de sus veces.
    fn upcoming(&self, today: Date, week: Week) -> Option<Upcoming> {
        let rule = self.rule_in(week)?;
        let after = self.next_from(today);
        let last = match self.custom.end {
            End::Never => None,
            End::Until(last) => Some(last),
            End::Left(n) if n > 1 => Some(rule.nth_after(after, u32::from(n) - 1)),
            End::Left(_) => return None,
        };
        Some(Upcoming { rule, after, last })
    }

    /// Si vuelve al mismo día del mes.
    fn is_monthly(&self) -> bool {
        self.repeat == Repeat::Monthly || (self.repeat == Repeat::Custom && self.custom.unit == Unit::Month)
    }

    /// Tras cambiar la repetición: el día que no tenía pasa a ser hoy, una
    /// mensual recuerda el día del mes, y si el día no es una ocurrencia
    /// ("Weekdays" en fin de semana), pasa a la siguiente (spec 6.3, D68).
    fn settle_repeat(&mut self, was_monthly: bool, today: Date) {
        let date = *self.date.get_or_insert(today);
        let own = self.series_day().unwrap_or(date);
        if !self.is_monthly() {
            self.repeat_day = None;
        } else if !was_monthly || self.repeat_day.is_none() {
            self.repeat_day = Some(own.day);
        }
        if self.rule().is_none_or(|r| r.occurs_on(own)) {
            return;
        }
        // Una movida cuya serie ya no cae donde caía empieza de nuevo.
        self.custom.from = None;
        if let Some(rule) = self.rule().filter(|r| !r.occurs_on(date)) {
            self.date = Some(rule.next_after(date));
            self.snoozed_until = None;
        }
    }
}

/// Un aviso de una tarea.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskAlert {
    pub id: u64,
    /// El momento en que tocaba avisar.
    pub at: LocalDateTime,
    /// El día y la hora de la tarea de los que avisa.
    pub of: Option<LocalDateTime>,
    /// Con él vence la tarea (la regla de D186): es el último de los suyos, o
    /// el primero que sale después. Uno pospuesto no la hace vencer otra vez.
    pub last: bool,
}

/// Las ocurrencias calculadas de una repetida: las de su regla después de
/// `after` y hasta `last`, si acaba.
struct Upcoming {
    rule: Rule,
    after: Date,
    last: Option<Date>,
}

impl Upcoming {
    fn on(&self, day: Date) -> bool {
        day > self.after && self.last.is_none_or(|last| day <= last) && self.rule.occurs_on(day)
    }
}

/// Todas las tareas y sus listas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Todo {
    #[serde(deserialize_with = "read_tasks")]
    pub tasks: Vec<Task>,
    #[serde(deserialize_with = "read_lists")]
    pub lists: Vec<TodoList>,
    #[serde(deserialize_with = "lenient")]
    pub next_id: u64,
    /// Cuántas caben y lo largos que son sus textos: lo pone la app desde los
    /// ajustes (D187).
    #[serde(skip)]
    pub limits: Limits,
}

impl Default for Todo {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            lists: vec![personal()],
            next_id: 1,
            limits: Limits::default(),
        }
    }
}

/// La lista que siempre hay: Personal, en violeta.
fn personal() -> TodoList {
    TodoList {
        id: 1,
        name: "Personal".into(),
        color: ListColor::Violet,
    }
}

/// Minutos de un día: una hora válida es menor.
const DAY_MINUTES: u16 = 24 * 60;

/// Un título como se guarda: en una línea, sin espacios repetidos ni en los
/// extremos, y cortado a `max` caracteres (D57).
fn tidy_title(s: &str, max: usize) -> String {
    clean(s)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Una nota como se guarda: en una línea, sin espacios en los extremos y
/// cortada a `max` caracteres.
fn tidy_note(s: &str, max: usize) -> String {
    clean(s).trim().chars().take(max).collect()
}

/// El nombre de una lista: como un título, cortado a `MAX_LIST_NAME`.
fn tidy_list_name(s: &str) -> String {
    tidy_title(s, MAX_LIST_NAME)
}

impl Todo {
    /// Repara lo que un `data.json` editado a mano pueda traer: al menos una
    /// lista, tareas en listas que existen, títulos y notas dentro de sus
    /// máximos de seguridad (no del límite elegido: bajarlo no corta nada),
    /// horas válidas y un `next_id` por encima de todos los ids.
    pub fn sanitize(&mut self) {
        if self.lists.is_empty() {
            self.lists.push(personal());
        }
        // Una lista sin id o con el de otra anterior: el siguiente libre.
        let mut next = self.lists.iter().map(|l| l.id).max().unwrap_or(0);
        let mut seen = std::collections::HashSet::new();
        for l in &mut self.lists {
            if l.id == 0 || !seen.insert(l.id) {
                next = next.wrapping_add(1);
                l.id = next;
                seen.insert(next);
            }
        }
        let first = self.lists[0].id;
        let lists: Vec<u32> = self.lists.iter().map(|l| l.id).collect();
        for t in &mut self.tasks {
            if !lists.contains(&t.list) {
                t.list = first;
            }
            t.title = tidy_title(&t.title, Limit::Title.ceiling());
            t.note = tidy_note(&t.note, Limit::Note.ceiling());
            if t.time.is_some_and(|m| m >= DAY_MINUTES) {
                t.time = None;
            }
            if t.repeat_day.is_some_and(|d| !(1..=31).contains(&d)) {
                t.repeat_day = None;
            }
            if t.repeat != Repeat::Custom {
                t.custom = Custom::default();
            }
            if t.date.is_none() || t.custom.from == t.date {
                t.custom.from = None;
            }
            // Una mensual sin su día del mes (v3 o editada a mano) lo toma de
            // su fecha: si no, se correría tras el primer mes corto (D77).
            if t.is_monthly() && t.repeat_day.is_none() {
                t.repeat_day = t.series_day().map(|d| d.day);
            }
            for m in [&mut t.done_at, &mut t.snoozed_until, &mut t.alerted] {
                if m.is_some_and(|m| !m.is_valid()) {
                    *m = None;
                }
            }
            t.tags = tidy_tags(t.tags.iter().map(String::as_str));
            t.leads = t.leads.take().map(tidy_leads);
            // "Avisado" más allá de su último aviso: hasta la v5 podía quedar
            // así al adelantar la hora, y callaría el que falta.
            if t.alerted > t.moment().max(t.snoozed_until) {
                t.alerted = None;
            }
        }
        // Ids repetidos o a 0: los siguientes libres, en orden (D66).
        let mut next = self.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        let mut seen = std::collections::HashSet::new();
        for t in &mut self.tasks {
            if t.id == 0 || !seen.insert(t.id) {
                t.id = next;
                seen.insert(next);
                next += 1;
            }
        }
        self.next_id = self.next_id.max(next).max(1);
    }

    /// Una lista nueva. `None` si el nombre queda vacío o no caben más.
    pub fn add_list(&mut self, name: &str, color: ListColor) -> Option<u32> {
        let name = tidy_list_name(name);
        if name.is_empty() || self.lists.len() >= self.limits.get(Limit::Lists) {
            return None;
        }
        let id = self.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
        self.lists.push(TodoList { id, name, color });
        Some(id)
    }

    /// Cambia el nombre de una lista; uno vacío no se aplica.
    pub fn rename_list(&mut self, id: u32, name: &str) -> bool {
        let name = tidy_list_name(name);
        match self.lists.iter_mut().find(|l| l.id == id) {
            Some(l) if !name.is_empty() => {
                l.name = name;
                true
            }
            _ => false,
        }
    }

    pub fn recolor_list(&mut self, id: u32, color: ListColor) -> bool {
        self.lists.iter_mut().find(|l| l.id == id).map(|l| l.color = color).is_some()
    }

    /// Se puede borrar toda lista que exista salvo la de por defecto (D67).
    pub fn can_delete_list(&self, id: u32) -> bool {
        id != self.default_list() && self.lists.iter().any(|l| l.id == id)
    }

    /// Borra una lista; sus tareas pasan a la de por defecto.
    pub fn delete_list(&mut self, id: u32) -> bool {
        if !self.can_delete_list(id) {
            return false;
        }
        let default = self.default_list();
        for t in self.tasks.iter_mut().filter(|t| t.list == id) {
            t.list = default;
        }
        self.lists.retain(|l| l.id != id);
        true
    }

    /// Pone la tarea en una lista que exista.
    pub fn set_list(&mut self, task: u64, list: u32) -> bool {
        if !self.lists.iter().any(|l| l.id == list) {
            return false;
        }
        self.task_mut(task).map(|t| t.list = list).is_some()
    }

    /// El color de una lista nueva: el primero que no use ninguna; si están
    /// todos, el siguiente por turno.
    pub fn next_free_color(&self) -> ListColor {
        ListColor::ALL
            .into_iter()
            .find(|c| self.lists.iter().all(|l| l.color != *c))
            .unwrap_or(ListColor::ALL[self.lists.len() % ListColor::ALL.len()])
    }

    /// La lista por defecto: la primera.
    pub fn default_list(&self) -> u32 {
        self.lists.first().map_or(1, |l| l.id)
    }

    /// La lista `id`, o la primera si no existe.
    pub fn list(&self, id: u32) -> &TodoList {
        static FALLBACK: std::sync::OnceLock<TodoList> = std::sync::OnceLock::new();
        self.lists
            .iter()
            .find(|l| l.id == id)
            .or(self.lists.first())
            .unwrap_or_else(|| FALLBACK.get_or_init(personal))
    }

    pub fn task(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    fn task_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// Las tareas sin hacer.
    pub fn open_count(&self) -> usize {
        self.tasks.iter().filter(|t| !t.done).count()
    }

    /// Si ya hay tantas abiertas como deja el límite; las hechas no cuentan
    /// ni se borran.
    pub fn is_full(&self) -> bool {
        self.open_count() >= self.limits.get(Limit::Tasks)
    }

    /// Una tarea nueva en la lista por defecto. `None` si el título queda
    /// vacío o ya no caben más abiertas ([`Self::is_full`]).
    pub fn add(&mut self, title: &str, date: Option<Date>, now: LocalDateTime) -> Option<u64> {
        self.add_in(title, date, now, 0)
    }

    /// Una tarea nueva en la lista `list` ("Lista para las tareas nuevas",
    /// D181); 0 o una que ya no existe, la primera.
    pub fn add_in(&mut self, title: &str, date: Option<Date>, now: LocalDateTime, list: u32) -> Option<u64> {
        let title = tidy_title(title, self.limits.get(Limit::Title));
        if title.is_empty() || self.is_full() {
            return None;
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let list = if self.lists.iter().any(|l| l.id == list) {
            list
        } else {
            self.default_list()
        };
        self.tasks.push(Task {
            id,
            title,
            date,
            list,
            created: now,
            ..Default::default()
        });
        Some(id)
    }

    /// Pone a una tarea la prioridad y la etiqueta que pide un filtro, para
    /// que la que se añade con él puesto no desaparezca.
    pub fn fit_filter(&mut self, id: u64, filter: &Filter) {
        if let Some(t) = self.task_mut(id) {
            t.priority = t.priority.max(filter.priority);
            if let Some(tag) = filter.tag.as_ref().filter(|tag| !has_tag(&t.tags, tag)) {
                t.tags.push(tag.clone());
            }
        }
    }

    /// Marca la tarea como hecha `now`. Una repetida apunta hoy en
    /// `completions` y pasa a su siguiente ocurrencia después de lo más tarde
    /// entre su día y hoy (spec 6.3, D68); si ya no le queda ninguna, queda
    /// hecha del todo.
    pub fn check(&mut self, id: u64, now: LocalDateTime) -> bool {
        let today = Date::of(&now);
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        if let Some(rule) = t.rule() {
            let next = rule.next_after(t.next_from(today));
            let ended = match &mut t.custom.end {
                End::Never => false,
                End::Until(last) => next > *last,
                End::Left(n) if *n <= 1 => true,
                End::Left(n) => {
                    *n -= 1;
                    false
                }
            };
            if !ended {
                t.completions.push(today);
                t.date = Some(next);
                t.custom.from = None;
                t.snoozed_until = None;
                return true;
            }
        }
        t.done = true;
        t.done_at = Some(now);
        true
    }

    /// Reabre la tarea. Una hecha (aunque luego se le pusiera repetición)
    /// vuelve a estar abierta. En una repetida quita la marca de `day` (false
    /// si no había); si era la última, deshace su paso y la tarea vuelve a la
    /// ocurrencia anterior; si no, solo corrige el historial (D76). Reabrir
    /// (o volver a la ocurrencia anterior) quita el aplazamiento; corregir el
    /// historial, no (D77). Cada marca que se quita es una vez más por hacer.
    pub fn uncheck(&mut self, id: u64, day: Date) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        let rule = t.rule();
        // Una repetida que ya acabó se reabre desde el día en que acabó; en
        // los demás, su marca es historial como el de cualquiera.
        let marked = t.completions.contains(&day);
        let ended_then = t.done_at.is_some_and(|at| Date::of(&at) == day);
        if rule.is_none() || (t.done && (ended_then || !marked)) {
            t.done = false;
            t.done_at = None;
            t.snoozed_until = None;
            return true;
        }
        let Some(i) = t.completions.iter().position(|d| *d == day) else {
            return false;
        };
        t.completions.remove(i);
        if let End::Left(n) = &mut t.custom.end {
            *n = (*n + 1).min(TIMES_MAX);
        }
        if let (Some(rule), Some(own), false) = (rule, t.series_day(), t.done) {
            if t.completions.iter().all(|d| *d <= day) {
                t.date = Some(rule.prev_before(own));
                t.custom.from = None;
                // Vuelve a otra ocurrencia: su aplazamiento ya no vale. Si solo
                // se corrige el historial, el de hoy sigue (D77).
                t.snoozed_until = None;
            }
        }
        true
    }

    /// Pone una repetición. Sin día, el día pasa a ser hoy; una mensual
    /// recuerda el día del mes; si el día no es una ocurrencia ("Weekdays" en
    /// fin de semana), pasa a la siguiente (spec 6.3, D68). "Personalizada"
    /// empieza haciendo lo mismo que la que había.
    pub fn set_repeat(&mut self, id: u64, repeat: Repeat, today: Date) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        // La misma: nada cambia (un mensual del 31 no baja al 30, D77).
        if t.repeat == repeat {
            return true;
        }
        let was_monthly = t.is_monthly();
        t.custom = if repeat == Repeat::Custom {
            Custom::like(t.repeat, t.date.unwrap_or(today))
        } else {
            Custom::default()
        };
        t.repeat = repeat;
        if repeat == Repeat::Never {
            t.repeat_day = None;
        } else {
            t.settle_repeat(was_monthly, today);
        }
        true
    }

    /// Cambia la repetición a medida de la tarea. Si se movió, la serie
    /// sigue donde estaba mientras la regla nueva caiga en su día.
    pub fn set_custom(&mut self, id: u64, custom: Custom, today: Date) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        let was_monthly = t.is_monthly();
        t.repeat = Repeat::Custom;
        t.custom = Custom {
            from: t.custom.from,
            ..custom.tidy()
        };
        t.settle_repeat(was_monthly, today);
        true
    }

    /// Cambia sus avisos, en minutos antes de su hora; `None`, los de
    /// Configuración, y vacío, ninguno.
    pub fn set_leads(&mut self, id: u64, leads: Option<Vec<u32>>) -> bool {
        self.task_mut(id).map(|t| t.leads = leads.map(tidy_leads)).is_some()
    }

    pub fn set_priority(&mut self, id: u64, priority: Priority) -> bool {
        self.task_mut(id).map(|t| t.priority = priority).is_some()
    }

    /// Cambia sus etiquetas, escritas con comas entre ellas.
    pub fn set_tags(&mut self, id: u64, tags: &str) -> bool {
        self.task_mut(id).map(|t| t.tags = tidy_tags(std::iter::once(tags))).is_some()
    }

    /// Cambia el título; uno que queda vacío no se aplica. Uno más largo que
    /// el límite, de cuando era mayor, puede menguar pero no crecer (D187).
    pub fn set_title(&mut self, id: u64, title: &str) -> bool {
        let was = self.task(id).map_or(0, |t| t.title.chars().count());
        let title = tidy_title(title, self.limits.get(Limit::Title).max(was));
        match self.task_mut(id) {
            Some(t) if !title.is_empty() => {
                t.title = title;
                true
            }
            _ => false,
        }
    }

    /// Cambia el día. Con una repetición a medida vale para esa vez y la
    /// serie no se mueve (D188); una mensual de las fijas pasa a volver a ese
    /// día del mes; sin día, una repetida deja de repetirse (D68). Quita el
    /// aplazamiento (D70).
    pub fn set_date(&mut self, id: u64, date: Option<Date>) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        // El mismo día: nada cambia (D77).
        if t.date == date {
            return true;
        }
        let own = t.series_day();
        t.date = date;
        t.snoozed_until = None;
        match date {
            Some(_) if t.repeat == Repeat::Custom && own.is_some() => t.custom.from = own.filter(|d| Some(*d) != date),
            Some(d) if t.is_monthly() => t.repeat_day = Some(d.day),
            None => {
                t.repeat = Repeat::Never;
                t.custom = Custom::default();
                t.repeat_day = None;
            }
            _ => {}
        }
        true
    }

    /// Cambia la hora (minutos desde medianoche); una hora imposible la quita.
    /// Quita el aplazamiento (D70).
    pub fn set_time(&mut self, id: u64, time: Option<u16>) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        t.time = time.filter(|m| *m < DAY_MINUTES);
        t.snoozed_until = None;
        true
    }

    /// Las tareas a las que toca avisar `now` (spec 6.4, D70): abiertas, con
    /// un momento de aviso de hoy que ya llegó y es posterior al último del
    /// que se avisó; los de otro día no avisan. Cada tarea sale una vez, con
    /// el último. En el orden en que vencieron.
    /// `lead`: los minutos de "Avisar antes".
    pub fn due_alerts(&self, now: &LocalDateTime, lead: u32) -> Vec<TaskAlert> {
        let today = Date::of(now);
        let due = |t: &Task| {
            let moments = t.alert_moments(lead).into_iter();
            moments
                .filter(|m| Date::of(m) == today && m <= now && t.alerted.is_none_or(|a| *m > a))
                .max()
        };
        let open = self.tasks.iter().filter(|t| !t.done);
        let alert = |t: &Task| {
            let at = due(t)?;
            Some(TaskAlert {
                id: t.id,
                at,
                of: t.moment(),
                last: t.comes_due(at, lead),
            })
        };
        let mut v: Vec<TaskAlert> = open.filter_map(alert).collect();
        v.sort_unstable_by_key(|a| (a.at, a.id));
        v
    }

    /// Si `alert`, que ya se apuntó, sigue valiendo (D76): la tarea sigue
    /// abierta, a la misma hora del mismo día, y ese es el último de sus
    /// avisos. Marcarla (también una repetida, que pasa a otro día), cambiarle
    /// el día, la hora o los avisos, o borrarla lo anulan.
    pub fn alert_pending(&self, alert: &TaskAlert, lead: u32) -> bool {
        self.task(alert.id)
            .is_some_and(|t| !t.done && t.moment() == alert.of && t.alerted == Some(alert.at) && t.alert_moments(lead).contains(&alert.at))
    }

    /// El último aviso de `id` que se apuntó.
    pub fn last_alert(&self, id: u64) -> Option<TaskAlert> {
        let t = self.task(id)?;
        Some(TaskAlert {
            id,
            at: t.alerted?,
            of: t.moment(),
            last: false,
        })
    }

    /// Lo que toca avisar `now` ([`Self::due_alerts`]), ya apuntado: un
    /// reinicio no lo repite.
    pub fn take_alerts(&mut self, now: &LocalDateTime, lead: u32) -> Vec<TaskAlert> {
        let due = self.due_alerts(now, lead);
        for a in &due {
            self.mark_alerted(a.id, a.at);
        }
        due
    }

    /// Apunta que ya se avisó del momento `at`: un reinicio no lo repite.
    pub fn mark_alerted(&mut self, id: u64, at: LocalDateTime) -> bool {
        self.task_mut(id).map(|t| t.alerted = Some(at)).is_some()
    }

    /// Snooze: el aviso vuelve `SNOOZE_MIN` minutos después de `now` (en
    /// punto de minuto).
    #[cfg(test)]
    pub fn snooze(&mut self, id: u64, now: &LocalDateTime) -> bool {
        self.snooze_for(id, now, SNOOZE_MIN)
    }

    /// Snooze de `minutes` minutos (ajuste "Snooze", D105).
    pub fn snooze_for(&mut self, id: u64, now: &LocalDateTime, minutes: i64) -> bool {
        let mut at = now.add_minutes(minutes);
        at.second = 0;
        self.task_mut(id).map(|t| t.snoozed_until = Some(at)).is_some()
    }

    /// Tras cambiar el día, la hora, la repetición o los avisos: los momentos
    /// que ya pasaron se dan por avisados; poner una hora pasada no avisa
    /// (D70). Los que faltan avisarán.
    pub fn settle_alert(&mut self, id: u64, now: &LocalDateTime, lead: u32) {
        if let Some(t) = self.task_mut(id) {
            t.alerted = t.alert_moments(lead).into_iter().filter(|m| m <= now).max();
        }
    }

    pub fn set_note(&mut self, id: u64, note: &str) -> bool {
        let was = self.task(id).map_or(0, |t| t.note.chars().count());
        let note = tidy_note(note, self.limits.get(Limit::Note).max(was));
        self.task_mut(id).map(|t| t.note = note).is_some()
    }

    pub fn delete(&mut self, id: u64) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        self.tasks.len() != before
    }
}

/// Unos avisos sin repetir, de menor a mayor y dentro de sus máximos.
fn tidy_leads(mut leads: Vec<u32>) -> Vec<u32> {
    leads.iter_mut().for_each(|l| *l = (*l).min(LEAD_MAX));
    leads.sort_unstable();
    leads.dedup();
    leads.truncate(LEADS_MAX);
    leads
}

/// Lo que se escribe en el campo de la página To-do (spec 6.1): el título y
/// si va a "No date", que se pide empezando por `-`. `None` si no queda título.
/// El límite del título lo pone `add_in`.
pub fn parse_quick_add(s: &str) -> Option<(String, bool)> {
    let s = s.trim();
    let (rest, no_date) = match s.strip_prefix('-') {
        Some(rest) => (rest, true),
        None => (s, false),
    };
    let title = tidy_title(rest, Limit::Title.ceiling());
    (!title.is_empty()).then_some((title, no_date))
}

// ---------------------------------------------------------------- vistas

/// De dónde sale una cosa del día. Las citas de calendarios de otras apps
/// (fase 6 de la hoja de ruta) entrarán como otra fuente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntrySource {
    Task(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryState {
    Open,
    /// Abierta y con fecha de un día anterior al de la vista.
    Overdue(Date),
    Done,
    /// Una ocurrencia futura de una repetida, calculada (D69).
    Projected,
    /// Abierta y con fecha de un día posterior al de la vista ("Próximos 7
    /// días" de la página, D181).
    Ahead(Date),
}

/// Una fila de una lista del día, lista para dibujar.
#[derive(Clone, Debug, PartialEq)]
pub struct DayEntry<'a> {
    pub source: EntrySource,
    /// Su sitio en `Todo::tasks`.
    pub place: u32,
    pub title: &'a str,
    pub time: Option<u16>,
    pub color: ListColor,
    pub state: EntryState,
    pub priority: Priority,
    pub tags: &'a [String],
}

/// Una fila de una vista guardada: su tarea (el sitio en `Todo::tasks`) y su
/// estado ese día. 16 bytes, y no toma prestado nada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    task: u32,
    pub state: EntryState,
}

/// Qué tareas enseña el planificador.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    /// Esta prioridad o más.
    pub priority: Priority,
    /// Solo las que llevan esta etiqueta.
    pub tag: Option<String>,
}

impl Filter {
    pub fn is_on(&self) -> bool {
        *self != Filter::default()
    }

    fn passes(&self, priority: Priority, tags: &[String]) -> bool {
        priority >= self.priority && self.tag.as_ref().is_none_or(|tag| has_tag(tags, tag))
    }
}

names! {
    /// Cómo se ordenan las tareas de un día.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum TaskOrder {
        /// Las atrasadas primero y después por hora (lo de siempre).
        #[default]
        Time => Text::new("By time"),
        /// De más a menos importante.
        Priority => Text::new("By priority"),
        /// Por su primera etiqueta; las que no llevan, al final.
        Tag => Text::new("By tag"),
    }
}

/// Deja las filas que pasan el filtro, en el orden elegido: primero lo que
/// está por hacer, después las ocurrencias futuras y al final lo hecho; a
/// igualdad, como estaban.
pub fn arrange(rows: &mut Vec<DayEntry>, filter: &Filter, order: TaskOrder) {
    rows.retain(|e| filter.passes(e.priority, e.tags));
    if order == TaskOrder::Time {
        return;
    }
    rows.sort_by_cached_key(|e| {
        let group = match e.state {
            EntryState::Open | EntryState::Overdue(_) | EntryState::Ahead(_) => 0,
            EntryState::Projected => 1,
            EntryState::Done => 2,
        };
        // Lo hecho sigue por cuándo se hizo.
        let ordered = group < 2;
        let priority = if ordered && order == TaskOrder::Priority {
            e.priority
        } else {
            Priority::None
        };
        let tag = e.tags.first().filter(|_| ordered && order == TaskOrder::Tag);
        let untagged = ordered && order == TaskOrder::Tag && tag.is_none();
        (group, std::cmp::Reverse(priority), untagged, tag.map(|t| t.to_lowercase()))
    });
}

/// Lo que el calendario marca en un día.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayMark {
    /// El color de la primera tarea abierta con fecha de ese día.
    pub dot: Option<ListColor>,
    /// Sin `dot`: el color de la primera ocurrencia futura de ese día (D69).
    pub ghost: Option<ListColor>,
    /// Ese día se hizo algo.
    pub did: bool,
}

/// Si la tarea se hizo el día `day`: hecha ese día, o marcada ese día si se
/// repite.
fn did_on(t: &Task, day: Date) -> bool {
    (t.done && t.done_at.as_ref().map(Date::of) == Some(day)) || t.completions.contains(&day)
}

/// Ordena por `key`, que acaba en el id y no empata nunca. Una sola función
/// para todas las vistas: con un tipo de clave cada una, el exe llevaba una
/// copia de la ordenación por vista.
fn sort_tasks(v: &mut [&Task], key: fn(&Task) -> (i64, u16, u64)) {
    v.sort_unstable_by_key(|t| key(t));
}

/// Orden dentro de un día: primero las que tienen hora (por hora), después
/// las demás, por id (el orden en que se crearon).
fn in_day_order(t: &Task) -> (i64, u16, u64) {
    (0, t.time.unwrap_or(u16::MAX), t.id)
}

/// Las hechas del todo, la última primero; después las demás, por id.
fn last_done_first(t: &Task) -> (i64, u16, u64) {
    let second = |at: LocalDateTime| {
        let (h, m, s) = (i64::from(at.hour), i64::from(at.minute), i64::from(at.second));
        Date::of(&at).days() * 86_400 + h * 3_600 + m * 60 + s
    };
    (t.done_at.filter(|_| t.done).map_or(i64::MAX, |at| -second(at)), 0, t.id)
}

impl Todo {
    /// Las filas de una vista ya ordenada, para guardarlas y no volver a
    /// calcularla en cada frame (O25). Valen mientras no cambien las tareas.
    pub fn rows(view: &[DayEntry]) -> Vec<Row> {
        let row = |e: &DayEntry| Row {
            task: e.place,
            state: e.state,
        };
        view.iter().map(row).collect()
    }

    /// Lo que se enseña en esa fila.
    pub fn at_row(&self, row: &Row) -> Option<DayEntry<'_>> {
        Some(self.entry(self.tasks.get(row.task as usize)?, row.state))
    }

    fn entry<'a>(&'a self, t: &'a Task, state: EntryState) -> DayEntry<'a> {
        // `t` es siempre una de `tasks`: su sitio sale de su dirección, sin buscarla.
        let from_start = std::ptr::from_ref(t) as usize - self.tasks.as_ptr() as usize;
        DayEntry {
            source: EntrySource::Task(t.id),
            place: (from_start / size_of::<Task>()) as u32,
            title: &t.title,
            time: t.time,
            color: self.list(t.list).color,
            state,
            priority: t.priority,
            tags: &t.tags,
        }
    }

    /// Las abiertas con fecha `day`, en el orden del día.
    fn open_on(&self, day: Date) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| !t.done && t.date == Some(day)).collect();
        sort_tasks(&mut v, in_day_order);
        v
    }

    /// Las hechas el día `day`, una vez cada una: las que tienen hora de
    /// hecho, la última primero; después las repetidas marcadas ese día, por id.
    fn done_on(&self, day: Date) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| did_on(t, day)).collect();
        sort_tasks(&mut v, last_done_first);
        v
    }

    /// Las repetidas abiertas con una ocurrencia calculada en `day`, posterior
    /// a su día y a hoy, en el orden del día.
    fn projected_on(&self, day: Date, today: Date) -> Vec<&Task> {
        let week = Week::current();
        // La fecha descarta sin hacer la regla a las que aún no llegan.
        let mut v: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|t| !t.done && t.repeat != Repeat::Never && t.date.is_some_and(|d| d < day))
            .filter(|t| t.upcoming(today, week).is_some_and(|u| u.on(day)))
            .collect();
        sort_tasks(&mut v, in_day_order);
        v
    }

    /// Lo de hoy (spec 6.1): atrasadas (por día, hora e id), las de hoy con
    /// hora, las de hoy sin hora y lo hecho hoy, lo último primero.
    pub fn today_view(&self, today: Date) -> Vec<DayEntry<'_>> {
        let mut overdue: Vec<&Task> = self.tasks.iter().filter(|t| !t.done && t.date.is_some_and(|d| d < today)).collect();
        sort_tasks(&mut overdue, |t| {
            let (_, time, id) = in_day_order(t);
            (t.date.map_or(0, |d| d.days()), time, id)
        });
        let mut out: Vec<DayEntry> = overdue
            .into_iter()
            .map(|t| self.entry(t, EntryState::Overdue(t.date.unwrap_or(today))))
            .collect();
        out.extend(self.open_on(today).into_iter().map(|t| self.entry(t, EntryState::Open)));
        out.extend(self.done_on(today).into_iter().map(|t| self.entry(t, EntryState::Done)));
        out
    }

    /// Lo que enseña la página Tareas según su ajuste (D181): hoy sin las
    /// atrasadas, hoy con ellas (`today_view`) o, además, las abiertas de los
    /// seis días siguientes, por día, antes de lo hecho hoy.
    pub fn page_view(&self, today: Date, show: crate::settings::TodoShow) -> Vec<DayEntry<'_>> {
        use crate::settings::TodoShow;
        let mut out = self.today_view(today);
        match show {
            TodoShow::TodayOverdue => {}
            TodoShow::Today => out.retain(|e| !matches!(e.state, EntryState::Overdue(_))),
            TodoShow::Week => {
                let at = out.iter().position(|e| e.state == EntryState::Done).unwrap_or(out.len());
                let ahead: Vec<DayEntry> = (1..7)
                    .map(|n| today.add_days(n))
                    .flat_map(|d| self.open_on(d).into_iter().map(move |t| (d, t)))
                    .map(|(d, t)| self.entry(t, EntryState::Ahead(d)))
                    .collect();
                out.splice(at..at, ahead);
            }
        }
        out
    }

    /// La lista de un día del planificador: hoy, como `today_view`; un día
    /// futuro, sus abiertas y después las ocurrencias calculadas de las
    /// repetidas (D69); uno pasado, sus abiertas (atrasadas) y después su
    /// historial, lo último primero.
    pub fn day_view(&self, day: Date, today: Date) -> Vec<DayEntry<'_>> {
        if day == today {
            return self.today_view(today);
        }
        let state = if day < today { EntryState::Overdue(day) } else { EntryState::Open };
        let mut out: Vec<DayEntry> = self.open_on(day).into_iter().map(|t| self.entry(t, state)).collect();
        if day < today {
            out.extend(self.done_on(day).into_iter().map(|t| self.entry(t, EntryState::Done)));
        } else {
            out.extend(
                self.projected_on(day, today)
                    .into_iter()
                    .map(|t| self.entry(t, EntryState::Projected)),
            );
        }
        out
    }

    /// "Next 7 days": `day_view` de cada día desde hoy, sin los días vacíos.
    pub fn agenda(&self, today: Date, days: usize) -> Vec<(Date, Vec<DayEntry<'_>>)> {
        (0..days as i64)
            .map(|n| today.add_days(n))
            .map(|d| (d, self.day_view(d, today)))
            .filter(|(_, e)| !e.is_empty())
            .collect()
    }

    /// "No date": las abiertas sin día, por id.
    pub fn no_date_view(&self) -> Vec<DayEntry<'_>> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| !t.done && t.date.is_none()).collect();
        sort_tasks(&mut v, |t| (0, 0, t.id));
        v.into_iter().map(|t| self.entry(t, EntryState::Open)).collect()
    }

    /// Las etiquetas de las tareas abiertas, por orden alfabético y una vez
    /// cada una.
    pub fn tags(&self) -> Vec<&str> {
        let mut out: Vec<(String, &str)> = Vec::new();
        for tag in self.tasks.iter().filter(|t| !t.done).flat_map(|t| &t.tags) {
            let key = tag.to_lowercase();
            if let Err(i) = out.binary_search_by(|(k, _)| k.cmp(&key)) {
                out.insert(i, (key, tag));
            }
        }
        out.into_iter().map(|(_, tag)| tag).collect()
    }

    /// Si hay una tarea abierta atrasada: de un día pasado, o de hoy con su
    /// hora ya llegada ("Página al abrir: Inteligente", D177).
    pub fn has_overdue(&self, now: &LocalDateTime) -> bool {
        let (today, min) = (Date::of(now), now.hour as u16 * 60 + now.minute as u16);
        self.tasks.iter().any(|t| {
            !t.done
                && t.date
                    .is_some_and(|d| d < today || (d == today && t.time.is_some_and(|m| m <= min)))
        })
    }

    /// El contador de la página To-do: (hechas hoy, hechas hoy + abiertas de
    /// hoy y atrasadas). Cada tarea cuenta una vez, aunque se marque dos (D69).
    pub fn counter(&self, today: Date) -> (usize, usize) {
        let done = self.tasks.iter().filter(|t| did_on(t, today)).count();
        let open = self.tasks.iter().filter(|t| !t.done && t.date.is_some_and(|d| d <= today)).count();
        (done, done + open)
    }

    /// Lo que el calendario marca en los `n` días desde `first` (D59): el
    /// punto de la primera abierta de cada día, el atenuado de la primera
    /// ocurrencia de las repetidas en los días después de hoy y de su día
    /// (D69, D76) y si ese día se hizo algo. Solo cuentan las que pasan el
    /// filtro.
    pub fn marks(&self, first: Date, n: usize, today: Date, filter: &Filter) -> Vec<DayMark> {
        let start = first.days();
        let week = Week::current();
        let mut out = vec![
            DayMark {
                dot: None,
                ghost: None,
                did: false,
            };
            n
        ];
        let slot = |d: Date| usize::try_from(d.days() - start).ok().filter(|i| *i < n);
        // La primera abierta (y la primera proyectada) de cada día, en el orden del día.
        let mut best: Vec<Option<(i64, u16, u64)>> = vec![None; n];
        let mut best_ghost: Vec<Option<(i64, u16, u64)>> = vec![None; n];
        for t in self.tasks.iter().filter(|t| filter.passes(t.priority, &t.tags)) {
            for c in &t.completions {
                if let Some(i) = slot(*c) {
                    out[i].did = true;
                }
            }
            if let Some(i) = t.done_at.filter(|_| t.done).map(|d| Date::of(&d)).and_then(slot) {
                out[i].did = true;
            }
            if t.done {
                continue;
            }
            let key = in_day_order(t);
            let color = self.list(t.list).color;
            if let Some(i) = t.date.and_then(slot) {
                if best[i].is_none_or(|b| key < b) {
                    best[i] = Some(key);
                    out[i].dot = Some(color);
                }
            }
            let Some(upcoming) = t.upcoming(today, week) else {
                continue;
            };
            for (i, mark) in out.iter_mut().enumerate() {
                let day = first.add_days(i as i64);
                if best_ghost[i].is_none_or(|b| key < b) && upcoming.on(day) {
                    best_ghost[i] = Some(key);
                    mark.ghost = Some(color);
                }
            }
        }
        for m in &mut out {
            if m.dot.is_some() {
                m.ghost = None;
            }
        }
        out
    }
}

// Los nombres de los días y los meses, los patrones y la hora salen de
// Windows (`core::locale`, fase 2 de internacionalización; D173).

/// Una hora con el formato de hora de ahora: `"09:05"`, `"9:05 AM"`
/// (Configuración > Idioma y región > Formato de hora; antes siempre 24 h, D59).
pub fn fmt_time(min: u16) -> String {
    locale::current().short_time_of(min)
}

/// La fecha de una atrasada: `"ayer"`, `"lun 26"` en la última semana,
/// si no `"12 oct"` (con el año si es otro). En inglés, `"yesterday"`,
/// `"Mon 26"`, `"Oct 12"` y `"Oct 12, 2025"`.
#[inline(never)]
pub fn fmt_due(date: Date, today: Date) -> String {
    let f = locale::current();
    let ago = today.days() - date.days();
    if ago == 1 {
        crate::t!("yesterday").into()
    } else if (-6..=6).contains(&ago) {
        f.date("ddd d", date)
    } else {
        fmt_date(date, today)
    }
}

/// `"12 oct"`, con el año si es otro.
pub fn fmt_date(date: Date, today: Date) -> String {
    let f = locale::current();
    let pattern = if date.year == today.year {
        f.day_month()
    } else {
        f.day_month_year()
    };
    f.date(&pattern, date)
}

/// [`fmt_due`] como se haya elegido (`Thing::TaskDue`): el día, cuánto hace
/// (`"hace 2 días"`; lo que aún no ha llegado, su día) o siempre la fecha.
pub fn fmt_due_as(date: Date, today: Date, how: usize) -> String {
    match (how, today.days() - date.days()) {
        (1, ago @ 2..) => crate::tn!("{n} day ago", "{n} days ago", ago),
        (2, _) => fmt_date(date, today),
        _ => fmt_due(date, today),
    }
}

/// Lo que dice el aviso de una tarea: "Es la hora · 09:30", su hora también
/// tras posponerlo (D77); con "Avisar antes", antes de su hora, "A las 09:30"
/// (D181), y con un aviso de otro día, "Mañana · 09:30" (D188). Según
/// `Thing::TaskNotice`, en su lugar o detrás, lo que falta: "en 10 min".
pub fn alert_label(task: &Task, now: &LocalDateTime, how: usize) -> String {
    let today = Date::of(now);
    let up = crate::t!("It's time");
    let Some(m) = task.time else { return up.to_string() };
    let (day, time) = (task.date.unwrap_or(today), fmt_time(m));
    let left = (day.days() - today.days()) * 1440 + i64::from(m) - i64::from(now.minute_of_day());
    let left = (left > 0 && how > 0).then(|| crate::tf!("in {time}", time = crate::resources::uptime_text(left as u64 * 60)));
    let when = if day > today {
        format!("{} · {time}", fmt_day(day, today))
    } else if task.alert_is_early(now) {
        crate::tf!("At {time}", time)
    } else if how == 1 {
        return left.unwrap_or_else(|| up.to_string());
    } else {
        format!("{up} · {time}")
    };
    match (how, left) {
        (1, Some(left)) => left,
        (_, Some(left)) => format!("{when} · {left}"),
        _ => when,
    }
}

/// La que cabe donde esa no: `"2 d"` o la fecha en números.
pub fn fmt_due_least(date: Date, today: Date, how: usize) -> String {
    match (how, today.days() - date.days()) {
        (1, ago @ 2..) => crate::tf!("{n} d", ctx = "days", n = locale::current().int(ago as u64)),
        _ => fmt_due_short(date),
    }
}

/// La misma en números, para donde esa no cabe: un patrón propio puede ser
/// largo (D195).
#[inline(never)]
pub fn fmt_due_short(date: Date) -> String {
    let f = locale::current();
    f.date(&f.short_date, date)
}

/// El día de una tarea en el editor: `"Hoy"`, `"Mañana"`, `"Ayer"`, si no
/// `"vie 30 oct"` (con el año si es otro). En inglés, `"Today"`,
/// `"Tomorrow"`, `"Yesterday"` y `"Fri, Oct 30"` (`"Fri, Oct 30, 2025"`).
pub fn fmt_day(date: Date, today: Date) -> String {
    match date.days() - today.days() {
        0 => crate::t!("Today").into(),
        1 => crate::t!("Tomorrow").into(),
        -1 => crate::t!("Yesterday").into(),
        _ => {
            let f = locale::current();
            f.date(&f.weekday_day_month(date.year != today.year), date)
        }
    }
}

/// El encabezado del día elegido: `"Miércoles 28"`.
pub fn fmt_heading(date: Date) -> String {
    let f = locale::current();
    format!("{} {}", f.capitalized(&weekday_name(date)), f.date("d", date))
}

/// El título del calendario: `"Octubre de 2026"` (`"October 2026"`), con el
/// patrón de mes y año de Windows.
pub fn fmt_month(year: i32, month: u8) -> String {
    let f = locale::current();
    f.capitalized(&f.date(&f.year_month, Date { year, month, day: 1 }))
}

/// [`fmt_day`] o, con `Thing::EditorDate`, siempre la fecha.
pub fn fmt_day_as(date: Date, today: Date, how: usize) -> String {
    if how == 0 {
        return fmt_day(date, today);
    }
    let f = locale::current();
    f.date(&f.weekday_day_month(date.year != today.year), date)
}

/// [`fmt_heading`] o, con `Thing::DayTitle`, `"Mié 28 oct"` o `"28 de octubre"`.
pub fn fmt_heading_as(date: Date, how: usize) -> String {
    let f = locale::current();
    match how {
        1 => f.capitalized(&f.date(&f.weekday_day_month(false), date)),
        2 => f.capitalized(&f.date(&f.month_day, date)),
        _ => fmt_heading(date),
    }
}

/// [`fmt_month`] o, con `Thing::MonthTitle`, `"Octubre"` o `"10/2026"`.
pub fn fmt_month_as(year: i32, month: u8, how: usize) -> String {
    let f = locale::current();
    let of = |pattern: &str| f.capitalized(&f.date(pattern, Date { year, month, day: 1 }));
    match how {
        1 => of("MMMM"),
        2 => of("MM/yyyy"),
        _ => fmt_month(year, month),
    }
}

/// La abreviatura de un día: `"mié"` (`"Wed"`).
#[cfg(test)]
pub fn weekday_short(date: Date) -> String {
    locale::current().days_short[date.weekday() as usize % 7].clone()
}

/// La abreviatura de un mes (1 a 12): `"oct"` (`"Oct"`).
#[cfg(test)]
pub fn month_short(month: u8) -> String {
    locale::current().months_short[(month.clamp(1, 12) - 1) as usize].clone()
}

/// `"miércoles"` (`"Wednesday"`).
pub fn weekday_name(date: Date) -> String {
    locale::current().days[date.weekday() as usize % 7].clone()
}

/// Paso del − y el + de la hora del editor.
const TIME_STEP: u16 = 15;
/// La última hora que se puede poner con + (23:45).
const LAST_TIME: u16 = DAY_MINUTES - TIME_STEP;

/// La hora tras pulsar − o + `steps` veces: al cuarto de hora anterior o
/// siguiente, entre 00:00 y 23:45. Sin hora, `start` (D65).
pub fn step_time(cur: Option<u16>, steps: i32, start: u16) -> u16 {
    let Some(mut m) = cur else {
        return start;
    };
    for _ in 0..steps.unsigned_abs() {
        m = if steps > 0 {
            (m / TIME_STEP + 1) * TIME_STEP
        } else if m % TIME_STEP == 0 {
            m.saturating_sub(TIME_STEP)
        } else {
            m - m % TIME_STEP
        };
    }
    m.min(LAST_TIME)
}

/// La primera hora que se le pone a una tarea: el siguiente cuarto de hora
/// si es de hoy, si no las 9:00 (D65).
pub fn default_time(now: &LocalDateTime, date: Option<Date>) -> u16 {
    if date == Some(Date::of(now)) {
        let m = now.minute_of_day() as u16;
        ((m / TIME_STEP + 1) * TIME_STEP).min(LAST_TIME)
    } else {
        9 * 60
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_TITLE: usize = 200;
    const MAX_NOTE: usize = 300;
    const MAX_OPEN: usize = 200;
    const MAX_LISTS: usize = 8;

    #[test]
    fn lowering_the_limits_neither_deletes_nor_cuts() {
        let now = at(2026, 12, 22, 9, 0);
        let mut t = Todo::default();
        t.limits.set(Limit::Lists, 12);
        t.limits.set(Limit::Title, 400);
        t.limits.set(Limit::Note, 900);
        let id = t.add(&"t".repeat(500), None, now).unwrap();
        assert!(t.set_note(id, &"n".repeat(2_000)));
        assert_eq!(t.task(id).unwrap().title.len(), 400);
        assert_eq!(t.task(id).unwrap().note.len(), 900);
        while t.add_list("otra", ListColor::Sun).is_some() {}
        assert_eq!(t.lists.len(), 12);
        for _ in 0..60 {
            t.add("más", None, now).unwrap();
        }
        t.limits = Limits::default();
        t.limits.set(Limit::Tasks, 50);
        t.limits.set(Limit::Lists, MAX_LISTS as u32);
        let json = serde_json::to_string(&t).unwrap();
        assert!(!json.contains("limits"));
        let mut back: Todo = serde_json::from_str(&json).unwrap();
        back.sanitize();
        assert_eq!((back.lists.len(), back.tasks.len()), (12, 61));
        assert_eq!(back.task(id).unwrap().title.len(), 400);
        assert_eq!(back.task(id).unwrap().note.len(), 900);
        // Lo que ya es largo mengua y no vuelve a crecer; y no entra otra.
        assert!(t.set_title(id, &"t".repeat(390)));
        assert!(t.set_title(id, &"t".repeat(400)));
        assert_eq!(t.task(id).unwrap().title.len(), 390);
        assert!(t.set_note(id, "corta"));
        assert!(t.set_note(id, &"n".repeat(900)));
        assert_eq!(t.task(id).unwrap().note.len(), MAX_NOTE);
        assert!(t.is_full() && t.add("una", None, now).is_none());
        assert_eq!(t.add_list("una", ListColor::Sun), None);
    }

    #[test]
    fn what_is_read_is_cut_at_the_ceiling() {
        let mut t = Todo::default();
        t.tasks.push(Task {
            id: 1,
            title: "z".repeat(9_000),
            note: "n".repeat(9_000),
            ..Default::default()
        });
        t.sanitize();
        assert_eq!(t.tasks[0].title.len(), Limit::Title.ceiling());
        assert_eq!(t.tasks[0].note.len(), Limit::Note.ceiling());
    }

    fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> LocalDateTime {
        LocalDateTime {
            year,
            month,
            day,
            hour,
            minute,
            second: 0,
        }
    }

    fn day(year: i32, month: u8, d: u8) -> Date {
        Date { year, month, day: d }
    }

    #[test]
    fn default_has_the_personal_list() {
        let t = Todo::default();
        assert_eq!(t.lists, vec![personal()]);
        assert_eq!(t.lists[0].name, "Personal");
        assert_eq!(t.lists[0].color, ListColor::Violet);
        assert_eq!(t.default_list(), 1);
        assert_eq!(t.next_id, 1);
    }

    #[test]
    fn add_cleans_and_limits() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        t.limits.set(Limit::Tasks, MAX_OPEN as u32);
        let id = t.add("  Buy   bread ", Some(day(2026, 10, 28)), now).unwrap();
        let task = t.task(id).unwrap();
        assert_eq!(task.title, "Buy bread");
        assert_eq!(task.list, 1);
        assert_eq!(task.created, now);
        assert_eq!(task.date, Some(day(2026, 10, 28)));
        assert_eq!(t.add("   ", None, now), None);
        let long = t.add(&"x".repeat(500), None, now).unwrap();
        assert_eq!(t.task(long).unwrap().title.chars().count(), MAX_TITLE);
        while t.open_count() < MAX_OPEN {
            t.add("more", None, now).unwrap();
        }
        assert_eq!(t.add("one too many", None, now), None);
        assert!(t.check(id, now));
        assert!(t.add("fits again", None, now).is_some());
    }

    #[test]
    fn ids_are_never_reused() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        let a = t.add("a", None, now).unwrap();
        assert!(t.delete(a));
        assert!(!t.delete(a));
        let b = t.add("b", None, now).unwrap();
        assert_eq!(b, a + 1);
    }

    #[test]
    fn check_stamps_and_uncheck_clears() {
        let now = at(2026, 10, 28, 9, 30);
        let mut t = Todo::default();
        let id = t.add("a", None, now).unwrap();
        assert!(t.check(id, now));
        assert!(t.task(id).unwrap().done);
        assert_eq!(t.task(id).unwrap().done_at, Some(now));
        assert_eq!(t.open_count(), 0);
        assert!(t.uncheck(id, Date::of(&now)));
        assert!(!t.task(id).unwrap().done);
        assert_eq!(t.task(id).unwrap().done_at, None);
        assert!(!t.check(99, now));
    }

    #[test]
    fn edits_change_one_field() {
        let now = at(2026, 10, 28, 9, 30);
        let mut t = Todo::default();
        let id = t.add("a", None, now).unwrap();
        assert!(t.set_title(id, "  New   title "));
        assert!(t.set_date(id, Some(day(2026, 11, 2))));
        assert!(t.set_time(id, Some(555)));
        assert!(t.set_note(id, &format!("bring\nUSB {}", "y".repeat(400))));
        let task = t.task(id).unwrap();
        assert_eq!(task.title, "New title");
        assert_eq!(task.date, Some(day(2026, 11, 2)));
        assert_eq!(task.time, Some(555));
        assert!(task.note.starts_with("bring USB y"));
        assert_eq!(task.note.chars().count(), MAX_NOTE);
        assert!(!t.set_time(99, None));
    }

    #[test]
    fn blank_title_is_ignored() {
        let now = at(2026, 10, 28, 9, 30);
        let mut t = Todo::default();
        let id = t.add("keep me", None, now).unwrap();
        assert!(!t.set_title(id, "  "));
        assert_eq!(t.task(id).unwrap().title, "keep me");
    }

    #[test]
    fn sanitize_repairs_hand_edited_data() {
        let mut t = Todo {
            tasks: vec![Task {
                id: 5,
                title: "z".repeat(600),
                list: 9,
                time: Some(1500),
                ..Default::default()
            }],
            lists: Vec::new(),
            next_id: 0,
            ..Todo::default()
        };
        t.sanitize();
        assert_eq!(t.lists, vec![personal()]);
        assert_eq!(t.tasks[0].list, 1);
        assert_eq!(t.tasks[0].time, None);
        assert_eq!(t.tasks[0].title.chars().count(), Limit::Title.ceiling());
        assert_eq!(t.next_id, 6);
    }

    #[test]
    fn unknown_list_falls_back_to_the_first() {
        let t = Todo::default();
        assert_eq!(t.list(42).name, "Personal");
    }

    #[test]
    fn lists_are_added_renamed_recolored() {
        let mut t = Todo::default();
        assert_eq!(t.add_list("  Work  ", ListColor::Coral), Some(2));
        assert_eq!(t.list(2).name, "Work");
        assert!(!t.rename_list(2, "  "));
        assert!(t.recolor_list(2, ListColor::Mint));
        assert_eq!(t.list(2).color, ListColor::Mint);
        assert!(t.rename_list(2, &"n".repeat(50)));
        assert_eq!(t.list(2).name.chars().count(), MAX_LIST_NAME);
        assert_eq!(t.add_list("", ListColor::Sun), None);
        t.limits.set(Limit::Lists, MAX_LISTS as u32);
        while t.lists.len() < MAX_LISTS {
            t.add_list("more", ListColor::Sun).unwrap();
        }
        assert_eq!(t.add_list("one too many", ListColor::Sun), None);
    }

    #[test]
    fn deleting_a_list_moves_its_tasks_to_the_default() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        let work = t.add_list("Work", ListColor::Coral).unwrap();
        let id = t.add("a", None, now).unwrap();
        assert!(t.set_list(id, work));
        assert_eq!(t.task(id).unwrap().list, work);
        assert!(t.can_delete_list(work));
        assert!(t.delete_list(work));
        assert_eq!(t.task(id).unwrap().list, 1);
        assert_eq!(t.lists.len(), 1);
        assert!(!t.can_delete_list(1));
        assert!(!t.delete_list(1));
        assert!(!t.set_list(id, 9));
    }

    #[test]
    fn next_free_color_skips_used_ones() {
        let mut t = Todo::default();
        assert_eq!(t.next_free_color(), ListColor::Sky);
        for c in [ListColor::Sky, ListColor::Coral, ListColor::Mint, ListColor::Sun] {
            t.add_list("x", c).unwrap();
        }
        assert_eq!(t.next_free_color(), ListColor::Sky);
        t.add_list("y", ListColor::Sky).unwrap();
        assert_eq!(t.next_free_color(), ListColor::Coral);
    }

    #[test]
    fn lenient_fields_fall_back_to_defaults() {
        let t: Todo = serde_json::from_str(
            r#"{"tasks":[{"id":1,"title":"a","date":"2026-02-30","time":99999,"repeat":"Daily","done_at":"x","list":"two"}],
                "lists":[{"id":1,"name":"P","color":"red"}]}"#,
        )
        .unwrap();
        let task = &t.tasks[0];
        assert_eq!(task.title, "a");
        assert_eq!(task.date, None);
        assert_eq!(task.time, None);
        assert_eq!(task.repeat, Repeat::Never);
        assert_eq!(task.done_at, None);
        assert_eq!(task.list, 0);
        assert_eq!(t.lists[0].color, ListColor::Violet);
    }

    #[test]
    fn sanitize_renumbers_duplicate_and_zero_ids() {
        let mut t = Todo {
            tasks: vec![
                Task {
                    id: 1,
                    title: "a".into(),
                    ..Default::default()
                },
                Task {
                    id: 1,
                    title: "b".into(),
                    repeat_day: Some(40),
                    ..Default::default()
                },
                Task {
                    id: 0,
                    title: "c".into(),
                    repeat_day: Some(31),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        t.sanitize();
        let ids: Vec<u64> = t.tasks.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![1, 2, 3]);
        assert_eq!(t.next_id, 4);
        assert_eq!(t.tasks[1].repeat_day, None);
        assert_eq!(t.tasks[2].repeat_day, Some(31));
    }

    #[test]
    fn repeat_labels() {
        let labels: Vec<&str> = Repeat::ALL.iter().map(|r| r.label()).collect();
        assert_eq!(
            labels,
            vec!["Nunca", "Cada día", "Entre semana", "Cada semana", "Cada mes", "Personalizada…"]
        );
    }

    #[test]
    fn parse_quick_add_cases() {
        assert_eq!(parse_quick_add("Buy bread"), Some(("Buy bread".to_string(), false)));
        assert_eq!(parse_quick_add("-  Call mom "), Some(("Call mom".to_string(), true)));
        assert_eq!(parse_quick_add("-"), None);
        assert_eq!(parse_quick_add("- "), None);
        assert_eq!(parse_quick_add("   "), None);
    }

    #[test]
    fn list_color_is_lowercase_in_json() {
        assert_eq!(serde_json::to_string(&ListColor::Violet).unwrap(), "\"violet\"");
        assert_eq!(serde_json::to_string(&Repeat::Weekdays).unwrap(), "\"weekdays\"");
        assert_eq!(ListColor::Coral.color(), palette::TASK_CORAL);
    }

    // ------------------------------------------------------------ vistas

    const A: u64 = 1;
    const B: u64 = 2;
    const C: u64 = 3;
    const D: u64 = 4;
    const E: u64 = 5;
    const F: u64 = 6;
    const G: u64 = 7;
    const H: u64 = 8;
    const I: u64 = 9;

    fn today() -> Date {
        day(2026, 10, 28)
    }

    fn task(id: u64, date: Option<Date>, time: Option<u16>, list: u32, done_at: Option<LocalDateTime>) -> Task {
        Task {
            id,
            title: format!("t{id}"),
            date,
            time,
            list,
            done: done_at.is_some(),
            done_at,
            ..Default::default()
        }
    }

    /// Hoy es el miércoles 2026-10-28. Lista 1 violeta, lista 2 coral.
    fn sample() -> Todo {
        let t = Some(today());
        let past = Some(day(2026, 10, 26));
        Todo {
            tasks: vec![
                task(A, past, None, 1, None),
                task(B, t, Some(14 * 60), 1, None),
                task(C, t, Some(9 * 60), 2, None),
                task(D, t, None, 1, None),
                task(E, t, None, 1, Some(at(2026, 10, 28, 10, 0))),
                task(F, t, None, 1, Some(at(2026, 10, 28, 11, 0))),
                task(G, None, None, 1, None),
                task(H, Some(day(2026, 10, 29)), None, 1, None),
                task(I, past, None, 1, Some(at(2026, 10, 26, 15, 0))),
            ],
            lists: vec![
                personal(),
                TodoList {
                    id: 2,
                    name: "Work".into(),
                    color: ListColor::Coral,
                },
            ],
            next_id: 10,
            ..Todo::default()
        }
    }

    fn ids(v: &[DayEntry]) -> Vec<u64> {
        v.iter()
            .map(|e| match e.source {
                EntrySource::Task(id) => id,
            })
            .collect()
    }

    #[test]
    fn today_view_orders_overdue_timed_untimed_done() {
        let t = sample();
        let v = t.today_view(today());
        assert_eq!(ids(&v), vec![A, C, B, D, F, E]);
        assert_eq!(v[0].state, EntryState::Overdue(day(2026, 10, 26)));
        assert_eq!(v[1].state, EntryState::Open);
        assert_eq!(v[1].color, ListColor::Coral);
        assert_eq!(v[1].time, Some(540));
        assert_eq!(v[1].title, "t3");
        assert_eq!(v[4].state, EntryState::Done);
        assert_eq!(v[5].state, EntryState::Done);
    }

    #[test]
    fn overdue_is_an_open_task_past_its_day_or_its_hour() {
        let mut t = sample();
        assert!(t.has_overdue(&at(2026, 10, 28, 8, 0)), "A es de ayer");
        t.tasks.retain(|x| x.id != A);
        assert!(!t.has_overdue(&at(2026, 10, 28, 8, 59)), "C es a las 9:00");
        assert!(t.has_overdue(&at(2026, 10, 28, 9, 0)));
        t.tasks.retain(|x| x.id != C && x.id != B);
        assert!(!t.has_overdue(&at(2026, 10, 28, 23, 0)), "sin hora no vence en el día");
    }

    #[test]
    fn counter_counts_done_today_over_today_and_overdue() {
        assert_eq!(sample().counter(today()), (2, 6));
    }

    #[test]
    fn past_day_shows_its_history_and_what_is_still_open() {
        let t = sample();
        let v = t.day_view(day(2026, 10, 26), today());
        assert_eq!(ids(&v), vec![A, I]);
        assert_eq!(v[0].state, EntryState::Overdue(day(2026, 10, 26)));
        assert_eq!(v[1].state, EntryState::Done);
        assert!(t.day_view(day(2026, 10, 27), today()).is_empty());
    }

    #[test]
    fn future_day_shows_only_its_open_tasks() {
        let t = sample();
        assert_eq!(ids(&t.day_view(day(2026, 10, 29), today())), vec![H]);
        assert_eq!(ids(&t.day_view(today(), today())), ids(&t.today_view(today())));
    }

    #[test]
    fn no_date_lists_open_undated() {
        let mut t = sample();
        assert_eq!(ids(&t.no_date_view()), vec![G]);
        t.check(G, at(2026, 10, 28, 12, 0));
        assert!(t.no_date_view().is_empty());
        assert_eq!(ids(&t.today_view(today()))[4], G);
    }

    #[test]
    fn todays_task_is_overdue_after_midnight() {
        let t = sample();
        let tomorrow = day(2026, 10, 29);
        let v = t.today_view(tomorrow);
        assert_eq!(ids(&v), vec![A, C, B, D, H]);
        for e in &v[1..4] {
            assert_eq!(e.state, EntryState::Overdue(today()));
        }
        assert_eq!(t.counter(tomorrow), (0, 5));
    }

    #[test]
    fn marks_use_the_first_open_task_and_dim_for_done() {
        let m = sample().marks(day(2026, 10, 26), 4, day(2026, 10, 28), &Filter::default());
        assert_eq!(
            m,
            vec![
                DayMark {
                    dot: Some(ListColor::Violet),
                    ghost: None,
                    did: true
                },
                DayMark {
                    dot: None,
                    ghost: None,
                    did: false
                },
                DayMark {
                    dot: Some(ListColor::Coral),
                    ghost: None,
                    did: true
                },
                DayMark {
                    dot: Some(ListColor::Violet),
                    ghost: None,
                    did: false
                },
            ]
        );
    }

    #[test]
    fn fmt_due_cases() {
        assert_eq!(fmt_due(day(2026, 10, 27), today()), "ayer");
        assert_eq!(fmt_due(day(2026, 10, 26), today()), "lun 26");
        assert_eq!(fmt_due(day(2026, 10, 12), today()), "12 oct");
        assert_eq!(fmt_due(day(2025, 10, 12), today()), "12 oct 2025");
    }

    #[test]
    fn fmt_day_and_heading() {
        assert_eq!(fmt_day(today(), today()), "Hoy");
        assert_eq!(fmt_day(day(2026, 10, 29), today()), "Mañana");
        assert_eq!(fmt_day(day(2026, 10, 27), today()), "Ayer");
        assert_eq!(fmt_day(day(2026, 10, 30), today()), "vie 30 oct");
        assert_eq!(fmt_day(day(2027, 1, 4), today()), "lun 4 ene 2027");
        assert_eq!(fmt_heading(today()), "Miércoles 28");
        assert_eq!(fmt_month(2026, 10), "Octubre de 2026");
        assert_eq!(weekday_name(today()), "miércoles");
        assert_eq!(weekday_name(day(2026, 10, 31)), "sábado");
        assert_eq!(locale::current().capitalized("miércoles"), "Miércoles");
    }

    #[test]
    fn abbreviations_never_split_a_letter() {
        for d in 0..7 {
            let date = day(2026, 10, 25 + d);
            let (full, short) = (weekday_name(date), weekday_short(date));
            assert!(full.starts_with(&short), "{full} / {short}");
        }
        for m in 1..=12 {
            assert!(locale::current().months[(m - 1) as usize].starts_with(&month_short(m)), "{m}");
        }
        assert_eq!(weekday_short(day(2026, 10, 28)), "mié");
        assert_eq!(month_short(9), "sept");
    }

    #[test]
    fn fmt_time_pads() {
        assert_eq!(fmt_time(545), "09:05");
        assert_eq!(fmt_time(0), "00:00");
        assert_eq!(fmt_time(23 * 60 + 45), "23:45");
    }

    #[test]
    fn step_time_moves_in_quarters_and_clamps() {
        assert_eq!(step_time(None, 1, 540), 540);
        assert_eq!(step_time(None, -1, 540), 540);
        assert_eq!(step_time(Some(540), 1, 0), 555);
        assert_eq!(step_time(Some(545), 1, 0), 555);
        assert_eq!(step_time(Some(545), -1, 0), 540);
        assert_eq!(step_time(Some(540), -2, 0), 510);
        assert_eq!(step_time(Some(0), -1, 0), 0);
        assert_eq!(step_time(Some(1425), 1, 0), 1425);
    }

    #[test]
    fn default_time_is_the_next_quarter_today_else_nine() {
        let now = at(2026, 10, 28, 10, 7);
        assert_eq!(default_time(&now, Some(today())), 615);
        assert_eq!(default_time(&now, Some(day(2026, 10, 29))), 540);
        assert_eq!(default_time(&now, None), 540);
        assert_eq!(default_time(&at(2026, 10, 28, 23, 50), Some(today())), 1425);
    }
    // ------------------------------------------------------------ repetición

    fn repeating(t: &mut Todo, date: Option<Date>, repeat: Repeat) -> u64 {
        let id = t.add("r", date, at(2026, 10, 20, 8, 0)).unwrap();
        assert!(t.set_repeat(id, repeat, day(2026, 10, 28)));
        id
    }

    #[test]
    fn checking_a_daily_task_moves_it_and_counts_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        assert!(t.check(id, at(2026, 10, 28, 10, 0)));
        let task = t.task(id).unwrap();
        assert_eq!(task.completions, vec![day(2026, 10, 28)]);
        assert_eq!(task.date, Some(day(2026, 10, 29)));
        assert!(!task.done);
        assert_eq!(task.done_at, None);
    }

    #[test]
    fn an_overdue_repeat_jumps_from_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 25)), Repeat::Daily);
        t.check(id, at(2026, 10, 28, 10, 0));
        let task = t.task(id).unwrap();
        assert_eq!(task.date, Some(day(2026, 10, 29)));
        assert_eq!(task.completions, vec![day(2026, 10, 28)]);
    }

    #[test]
    fn checking_early_skips_to_the_following_occurrence() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 11, 6)));
    }

    #[test]
    fn checking_clears_the_snooze() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 40));
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(t.task(id).unwrap().snoozed_until, None);
    }

    #[test]
    fn unchecking_today_brings_it_back_to_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        let now = at(2026, 10, 28, 10, 0);
        t.check(id, now);
        assert!(t.uncheck(id, day(2026, 10, 28)));
        let task = t.task(id).unwrap();
        assert!(task.completions.is_empty());
        assert_eq!(task.date, Some(day(2026, 10, 28)));
        assert!(!t.uncheck(id, day(2026, 10, 27)));
    }

    #[test]
    fn unchecking_an_older_mark_only_fixes_the_history() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 26)), Repeat::Daily);
        t.check(id, at(2026, 10, 26, 10, 0));
        t.check(id, at(2026, 10, 27, 10, 0));
        assert!(t.uncheck(id, day(2026, 10, 26)));
        let task = t.task(id).unwrap();
        assert_eq!(task.completions, vec![day(2026, 10, 27)]);
        assert_eq!(task.date, Some(day(2026, 10, 28)));
    }

    #[test]
    fn unchecking_the_last_mark_of_a_past_day_makes_it_overdue_again() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 23)), Repeat::Weekly);
        t.check(id, at(2026, 10, 23, 18, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 30)));
        assert!(t.uncheck(id, day(2026, 10, 23)));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 23)));
    }

    #[test]
    fn undoing_an_early_weekly_check_restores_its_day() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 11, 6)));
        assert!(t.uncheck(id, day(2026, 10, 28)));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 30)));
        // Sigue cayendo en viernes.
        assert_eq!(t.task(id).unwrap().rule().unwrap().next_after(day(2026, 10, 30)), day(2026, 11, 6));
    }

    #[test]
    fn undoing_a_double_check_steps_back_once_each() {
        let today = day(2026, 10, 28);
        let now = at(2026, 10, 28, 10, 0);
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(today), Repeat::Daily);
        t.check(id, now);
        t.check(id, now);
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 30)));
        assert!(t.uncheck(id, today));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 29)));
        // Hoy sale una vez, hecha, sin la abierta repetida al lado.
        assert_eq!(entry_ids(&t.today_view(today)), vec![(id, EntryState::Done)]);
        assert!(t.uncheck(id, today));
        assert_eq!(t.task(id).unwrap().date, Some(today));
    }

    #[test]
    fn a_done_task_given_a_repeat_can_be_reopened_and_projects_nothing() {
        let now = at(2026, 10, 28, 10, 0);
        let mut t = Todo::default();
        let id = t.add("a", Some(day(2026, 10, 28)), now).unwrap();
        t.check(id, now);
        assert!(t.set_repeat(id, Repeat::Daily, day(2026, 10, 28)));
        assert!(t.day_view(day(2026, 10, 30), day(2026, 10, 28)).is_empty());
        assert!(t.uncheck(id, day(2026, 10, 28)));
        assert!(!t.task(id).unwrap().done);
        assert_eq!(t.task(id).unwrap().done_at, None);
    }

    #[test]
    fn set_repeat_without_a_day_uses_today_and_weekdays_skip_weekends() {
        let mut t = Todo::default();
        let id = repeating(&mut t, None, Repeat::Daily);
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 28)));
        let sat = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Weekdays);
        assert_eq!(t.task(sat).unwrap().date, Some(day(2026, 11, 2)));
        let m = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        assert_eq!(t.task(m).unwrap().repeat_day, Some(31));
        assert!(t.set_repeat(m, Repeat::Never, day(2026, 10, 28)));
        assert_eq!(t.task(m).unwrap().repeat_day, None);
        assert!(!t.set_repeat(99, Repeat::Daily, day(2026, 10, 28)));
    }

    #[test]
    fn removing_the_day_of_a_repeat_stops_it() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        assert!(t.set_date(id, None));
        assert_eq!(t.task(id).unwrap().repeat, Repeat::Never);
        assert_eq!(t.task(id).unwrap().rule(), None);
    }

    #[test]
    fn moving_a_monthly_task_re_anchors_it() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        assert!(t.set_date(id, Some(day(2026, 11, 15))));
        assert_eq!(t.task(id).unwrap().repeat_day, Some(15));
        let r = t.task(id).unwrap().rule().unwrap();
        assert_eq!(r.next_after(day(2026, 11, 15)), day(2026, 12, 15));
    }

    #[test]
    fn editing_the_day_or_time_clears_the_snooze() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        let id = t.add("a", Some(day(2026, 10, 28)), now).unwrap();
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 40));
        t.set_time(id, Some(600));
        assert_eq!(t.task(id).unwrap().snoozed_until, None);
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 40));
        t.set_date(id, Some(day(2026, 10, 29)));
        assert_eq!(t.task(id).unwrap().snoozed_until, None);
    }

    // ------------------------------------------------------------ vistas con repetición

    fn entry_ids(v: &[DayEntry]) -> Vec<(u64, EntryState)> {
        v.iter()
            .map(|e| match e.source {
                EntrySource::Task(id) => (id, e.state),
            })
            .collect()
    }

    #[test]
    fn a_repeat_done_today_shows_once_as_done_and_counts() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(entry_ids(&t.today_view(day(2026, 10, 28))), vec![(id, EntryState::Done)]);
        assert_eq!(t.counter(day(2026, 10, 28)), (1, 1));
        t.check(id, at(2026, 10, 28, 11, 0));
        assert_eq!(t.counter(day(2026, 10, 28)).0, 1);
        assert_eq!(entry_ids(&t.today_view(day(2026, 10, 28))), vec![(id, EntryState::Done)]);
    }

    #[test]
    fn future_days_show_projected_occurrences() {
        let mut t = Todo::default();
        let fri = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        let today = day(2026, 10, 28);
        assert_eq!(entry_ids(&t.day_view(day(2026, 11, 6), today)), vec![(fri, EntryState::Projected)]);
        assert_eq!(entry_ids(&t.day_view(day(2026, 10, 30), today)), vec![(fri, EntryState::Open)]);
        let rent = repeating(&mut t, Some(day(2026, 11, 1)), Repeat::Monthly);
        assert_eq!(entry_ids(&t.day_view(day(2026, 12, 1), today)), vec![(rent, EntryState::Projected)]);
        // Las abiertas de ese día van antes que las proyectadas.
        let real = t.add("dentist", Some(day(2026, 11, 6)), at(2026, 10, 28, 9, 0)).unwrap();
        assert_eq!(
            entry_ids(&t.day_view(day(2026, 11, 6), today)),
            vec![(real, EntryState::Open), (fri, EntryState::Projected)]
        );
    }

    #[test]
    fn projections_never_show_in_the_past_or_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 26)), Repeat::Daily);
        let today = day(2026, 10, 28);
        assert!(t.day_view(day(2026, 10, 27), today).is_empty());
        assert_eq!(entry_ids(&t.today_view(today)), vec![(id, EntryState::Overdue(day(2026, 10, 26)))]);
    }

    #[test]
    fn a_repeat_done_on_a_past_day_is_in_its_history() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.tasks[0].completions = vec![day(2026, 10, 26)];
        assert_eq!(
            entry_ids(&t.day_view(day(2026, 10, 26), day(2026, 10, 28))),
            vec![(id, EntryState::Done)]
        );
        assert!(t.marks(day(2026, 10, 26), 1, day(2026, 10, 28), &Filter::default())[0].did);
    }

    #[test]
    fn marks_show_ghosts_after_the_real_date() {
        let mut t = Todo::default();
        let coral = t.add_list("Work", ListColor::Coral).unwrap();
        let fri = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        t.set_list(fri, coral);
        let m = t.marks(day(2026, 10, 26), 14, day(2026, 10, 28), &Filter::default());
        assert_eq!(m[4].dot, Some(ListColor::Coral));
        assert_eq!(m[4].ghost, None);
        assert_eq!(m[11].dot, None);
        assert_eq!(m[11].ghost, Some(ListColor::Coral));
        assert_eq!((m[3].dot, m[3].ghost), (None, None));
    }

    #[test]
    fn an_overdue_repeat_has_no_ghosts_up_to_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 20)), Repeat::Daily);
        t.tasks[0].completions = vec![day(2026, 10, 27)];
        let m = t.marks(day(2026, 10, 26), 4, day(2026, 10, 28), &Filter::default());
        let ghosts: Vec<bool> = m.iter().map(|m| m.ghost.is_some()).collect();
        assert_eq!(ghosts, vec![false, false, false, true]);
        // El punto de lo hecho el 27 se ve.
        assert!(m[1].did);
        assert!(t
            .day_view(day(2026, 10, 27), day(2026, 10, 28))
            .iter()
            .all(|e| e.state == EntryState::Done));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 20)));
    }

    #[test]
    fn agenda_skips_empty_days() {
        let now = at(2026, 10, 28, 9, 0);
        let today = day(2026, 10, 28);
        let mut t = Todo::default();
        t.add("today", Some(today), now).unwrap();
        t.add("sat", Some(day(2026, 10, 31)), now).unwrap();
        let a = t.agenda(today, 7);
        let days: Vec<(Date, usize)> = a.iter().map(|(d, e)| (*d, e.len())).collect();
        assert_eq!(days, vec![(today, 1), (day(2026, 10, 31), 1)]);
        repeating(&mut t, Some(today), Repeat::Daily);
        assert_eq!(t.agenda(today, 7).len(), 7);
    }

    // ------------------------------------------------------------ avisos

    /// Lo que toca avisar: qué tarea y de qué momento.
    fn alerts_at(t: &Todo, now: &LocalDateTime, lead: u32) -> Vec<(u64, LocalDateTime)> {
        t.due_alerts(now, lead).iter().map(|d| (d.id, d.at)).collect()
    }

    /// Si el último aviso de la tarea, puesto ahora en la cola, valdría.
    fn waits(t: &Todo, id: u64, lead: u32) -> bool {
        t.last_alert(id).is_some_and(|a| t.alert_pending(&a, lead))
    }

    fn timed(t: &mut Todo, date: Date, time: u16) -> u64 {
        let id = t.add("call", Some(date), at(2026, 10, 27, 8, 0)).unwrap();
        t.set_time(id, Some(time));
        id
    }

    #[test]
    fn a_time_alerts_once_when_it_arrives() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        assert!(alerts_at(&t, &at(2026, 10, 28, 9, 29), 0).is_empty());
        let due = alerts_at(&t, &at(2026, 10, 28, 9, 30), 0);
        assert_eq!(due, vec![(id, at(2026, 10, 28, 9, 30))]);
        assert!(t.mark_alerted(id, due[0].1));
        assert!(alerts_at(&t, &at(2026, 10, 28, 9, 31), 0).is_empty());
        assert!(!t.mark_alerted(99, due[0].1));
    }

    #[test]
    fn an_alerted_moment_never_repeats() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        t.mark_alerted(id, at(2026, 10, 28, 9, 30));
        let back: Todo = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert!(back.due_alerts(&at(2026, 10, 28, 10, 0), 0).is_empty());
    }

    #[test]
    fn yesterdays_time_does_not_alert() {
        let mut t = Todo::default();
        timed(&mut t, day(2026, 10, 27), 9 * 60 + 30);
        assert!(alerts_at(&t, &at(2026, 10, 28, 8, 0), 0).is_empty());
        assert!(alerts_at(&t, &at(2026, 10, 28, 10, 0), 0).is_empty());
    }

    #[test]
    fn snooze_moves_the_alert_ten_minutes() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        t.mark_alerted(id, at(2026, 10, 28, 9, 30));
        let mut now = at(2026, 10, 28, 9, 31);
        now.second = 45;
        assert!(t.snooze(id, &now));
        assert_eq!(t.task(id).unwrap().snoozed_until, Some(at(2026, 10, 28, 9, 41)));
        assert!(alerts_at(&t, &at(2026, 10, 28, 9, 40), 0).is_empty());
        assert_eq!(alerts_at(&t, &at(2026, 10, 28, 9, 41), 0), vec![(id, at(2026, 10, 28, 9, 41))]);
    }

    #[test]
    fn snooze_across_midnight_alerts_the_next_day() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 23 * 60 + 50);
        t.mark_alerted(id, at(2026, 10, 28, 23, 50));
        t.snooze(id, &at(2026, 10, 28, 23, 55));
        assert_eq!(alerts_at(&t, &at(2026, 10, 29, 0, 5), 0), vec![(id, at(2026, 10, 29, 0, 5))]);
    }

    #[test]
    fn setting_a_past_time_does_not_alert() {
        let mut t = Todo::default();
        let id = t.add("a", Some(day(2026, 10, 28)), at(2026, 10, 28, 8, 0)).unwrap();
        let now = at(2026, 10, 28, 10, 0);
        t.set_time(id, Some(9 * 60));
        t.settle_alert(id, &now, 0);
        assert!(alerts_at(&t, &now, 0).is_empty());
        t.set_time(id, Some(11 * 60));
        t.settle_alert(id, &now, 0);
        assert!(alerts_at(&t, &now, 0).is_empty());
        assert_eq!(alerts_at(&t, &at(2026, 10, 28, 11, 0), 0), vec![(id, at(2026, 10, 28, 11, 0))]);
    }

    #[test]
    fn done_tasks_and_no_time_never_alert() {
        let now = at(2026, 10, 28, 12, 0);
        let mut t = Todo::default();
        t.add("no time", Some(day(2026, 10, 28)), now).unwrap();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60);
        t.check(id, now);
        assert!(alerts_at(&t, &now, 0).is_empty());
    }

    #[test]
    fn alerts_come_in_the_order_they_were_due() {
        let mut t = Todo::default();
        let late = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let early = timed(&mut t, day(2026, 10, 28), 9 * 60);
        let ids: Vec<u64> = alerts_at(&t, &at(2026, 10, 28, 10, 0), 0).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, vec![early, late]);
    }

    #[test]
    fn a_waiting_alert_lapses_when_its_task_changes() {
        let due = at(2026, 10, 28, 9, 30);
        let later = at(2026, 10, 28, 9, 40);
        let mut t = Todo::default();
        let daily = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        t.set_repeat(daily, Repeat::Daily, day(2026, 10, 28));
        let once = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let moved = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let gone = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let kept = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        for (id, m) in alerts_at(&t, &due, 0) {
            t.mark_alerted(id, m);
        }
        assert!([daily, once, moved, gone, kept].iter().all(|id| waits(&t, *id, 0)));
        // Marcada desde la lista mientras esperaba: una repetida no queda
        // "hecha", pero su aviso ya no vale.
        t.check(daily, later);
        t.check(once, later);
        t.set_time(moved, Some(11 * 60));
        t.delete(gone);
        assert!(!waits(&t, daily, 0));
        assert!(!waits(&t, once, 0));
        assert!(!waits(&t, moved, 0));
        assert!(!waits(&t, gone, 0));
        assert!(waits(&t, kept, 0));
        // Sin avisar nunca, no hay aviso que esperar.
        let fresh = timed(&mut t, day(2026, 10, 28), 12 * 60);
        assert!(!waits(&t, fresh, 0));
    }

    #[test]
    fn a_waiting_alert_does_not_pass_to_the_next_time() {
        // Con un aviso de víspera, el de mañana es a la misma hora que el de
        // hoy que espera: sin mirar de qué día era, volvía a salir (D76).
        let today = day(2026, 12, 23);
        let due = at(2026, 12, 23, 9, 30);
        let change: [fn(&mut Todo, u64); 3] = [
            |t, id| assert!(t.check(id, at(2026, 12, 23, 9, 31))),
            |t, id| assert!(t.set_date(id, Some(day(2026, 12, 24)))),
            |t, id| assert!(t.set_leads(id, Some(vec![1_440]))),
        ];
        for (i, change) in change.into_iter().enumerate() {
            let mut t = Todo::default();
            let id = timed(&mut t, today, 9 * 60 + 30);
            t.set_repeat(id, Repeat::Daily, today);
            t.set_leads(id, Some(vec![0, 1_440]));
            let waiting = t.due_alerts(&due, 0)[0];
            t.mark_alerted(id, waiting.at);
            assert!(t.alert_pending(&waiting, 0));
            change(&mut t, id);
            t.settle_alert(id, &at(2026, 12, 23, 9, 31), 0);
            assert!(!t.alert_pending(&waiting, 0), "cambio {i}");
        }
    }

    // ------------------------------------------------------------ limpieza (D77)

    #[test]
    fn a_monthly_without_its_day_takes_it_from_its_date() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        t.tasks[0].repeat_day = None; // como un data.json v3 o editado a mano
        t.sanitize();
        assert_eq!(t.task(id).unwrap().repeat_day, Some(31));
        t.check(id, at(2026, 10, 31, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 11, 30)));
        t.check(id, at(2026, 11, 30, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 31)));
    }

    #[test]
    fn choosing_the_same_repeat_or_day_changes_nothing() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        t.check(id, at(2026, 10, 31, 9, 0)); // pasa al 30 de noviembre
        t.tasks[0].snoozed_until = Some(at(2026, 11, 30, 9, 10));
        assert!(t.set_repeat(id, Repeat::Monthly, day(2026, 11, 2)));
        assert!(t.set_date(id, Some(day(2026, 11, 30))));
        let task = t.task(id).unwrap();
        assert_eq!(task.repeat_day, Some(31));
        assert_eq!(task.snoozed_until, Some(at(2026, 11, 30, 9, 10)));
        t.check(id, at(2026, 11, 30, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 31)));
    }

    #[test]
    fn reopening_clears_the_snooze() {
        let mut t = Todo::default();
        let once = timed(&mut t, day(2026, 10, 28), 15 * 60);
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 10));
        t.check(once, at(2026, 10, 28, 10, 0));
        assert!(t.uncheck(once, day(2026, 10, 28)));
        assert_eq!(t.task(once).unwrap().snoozed_until, None);
        let now = at(2026, 10, 28, 16, 0);
        t.settle_alert(once, &now, 0);
        assert!(alerts_at(&t, &now, 0).is_empty());
        // Una repetida aplazada, igual.
        let daily = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.check(daily, at(2026, 10, 28, 10, 0));
        t.tasks.iter_mut().find(|x| x.id == daily).unwrap().snoozed_until = Some(at(2026, 10, 29, 9, 10));
        assert!(t.uncheck(daily, day(2026, 10, 28)));
        assert_eq!(t.task(daily).unwrap().snoozed_until, None);
    }

    #[test]
    fn correcting_old_history_keeps_todays_snooze() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 26)), Repeat::Daily);
        t.check(id, at(2026, 10, 26, 10, 0));
        t.check(id, at(2026, 10, 27, 10, 0));
        let snoozed = Some(at(2026, 10, 28, 9, 10));
        t.tasks[0].snoozed_until = snoozed;
        // Quitar la marca del 26 solo corrige el historial: el aviso
        // aplazado de hoy sigue en pie.
        assert!(t.uncheck(id, day(2026, 10, 26)));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 28)));
        assert_eq!(t.task(id).unwrap().snoozed_until, snoozed);
    }

    #[test]
    fn a_bad_completion_or_date_time_only_loses_itself() {
        let json = r#"{"tasks":[
            {"id":1,"title":"a","date":"2026-10-28","repeat":"daily",
             "completions":["2026-10-26","2026-13-40",7,"2026-10-27"],
             "done_at":{"year":2026,"month":13,"day":1,"hour":0,"minute":0,"second":0},
             "snoozed_until":{"year":2026,"month":10,"day":28,"hour":25,"minute":0,"second":0},
             "alerted":{"year":2026,"month":2,"day":30,"hour":9,"minute":0,"second":0}},
            {"id":2,"title":"b","completions":"2026-10-26"}],
            "lists":[],"next_id":3}"#;
        let mut t: Todo = serde_json::from_str(json).unwrap();
        t.sanitize();
        let a = t.task(1).unwrap();
        assert_eq!(a.completions, vec![day(2026, 10, 26), day(2026, 10, 27)]);
        assert_eq!((a.done_at, a.snoozed_until, a.alerted), (None, None, None));
        assert_eq!(a.repeat, Repeat::Daily);
        let b = t.task(2).unwrap();
        assert!(b.completions.is_empty());
        assert_eq!(b.title, "b");
    }

    #[test]
    fn local_date_time_validity() {
        assert!(at(2028, 2, 29, 23, 59).is_valid());
        assert!(!at(2026, 2, 29, 9, 0).is_valid());
        assert!(!at(2026, 0, 1, 9, 0).is_valid());
        assert!(!at(2026, 10, 28, 24, 0).is_valid());
        assert!(!at(2026, 10, 28, 9, 60).is_valid());
        assert!(!LocalDateTime {
            second: 60,
            ..at(2026, 10, 28, 9, 0)
        }
        .is_valid());
    }

    #[test]
    fn dates_read_naturally_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let t = today();
        assert_eq!(fmt_heading(t), "Wednesday 28");
        assert_eq!(fmt_month(2026, 10), "October 2026");
        assert_eq!(weekday_name(t), "Wednesday");
        assert_eq!(fmt_due(day(2026, 10, 27), t), "yesterday");
        assert_eq!(fmt_due(day(2026, 10, 26), t), "Mon 26");
        assert_eq!(fmt_due(day(2026, 9, 12), t), "Sep 12");
        assert_eq!(fmt_due(day(2025, 10, 12), t), "Oct 12, 2025");
        assert_eq!(fmt_day(t, t), "Today");
        assert_eq!(fmt_day(day(2026, 10, 29), t), "Tomorrow");
        assert_eq!(fmt_day(day(2026, 10, 27), t), "Yesterday");
        assert_eq!(fmt_day(day(2026, 10, 30), t), "Fri, Oct 30");
        assert_eq!(fmt_day(day(2027, 1, 1), t), "Fri, Jan 1, 2027");
        assert_eq!(Repeat::Weekdays.label(), "Weekdays");
    }

    #[test]
    fn the_page_shows_what_its_setting_says() {
        use crate::settings::TodoShow;
        let mut t = sample();
        t.tasks.push(task(10, Some(day(2026, 11, 3)), None, 1, None));
        t.tasks.push(task(11, Some(day(2026, 11, 4)), None, 1, None));
        assert_eq!(ids(&t.page_view(today(), TodoShow::TodayOverdue)), ids(&t.today_view(today())));
        assert_eq!(
            ids(&t.page_view(today(), TodoShow::Today)),
            vec![C, B, D, F, E],
            "sin la atrasada A"
        );
        let week = t.page_view(today(), TodoShow::Week);
        // Las de los seis días siguientes (H mañana, 10 el martes 3), antes de
        // lo hecho; la del día 4 se queda fuera, y las sin fecha también.
        assert_eq!(ids(&week), vec![A, C, B, D, H, 10, F, E]);
        assert_eq!(week[4].state, EntryState::Ahead(day(2026, 10, 29)));
        assert_eq!(week[5].state, EntryState::Ahead(day(2026, 11, 3)));
    }

    #[test]
    fn new_tasks_go_to_the_chosen_list() {
        let mut t = sample();
        let now = at(2026, 10, 28, 8, 0);
        let id = t.add_in("a", None, now, 2).unwrap();
        assert_eq!(t.task(id).unwrap().list, 2);
        let id = t.add_in("b", None, now, 0).unwrap();
        assert_eq!(t.task(id).unwrap().list, 1, "0: la primera");
        let id = t.add_in("c", None, now, 77).unwrap();
        assert_eq!(t.task(id).unwrap().list, 1, "una que ya no existe: la primera");
    }

    #[test]
    fn alerts_come_ahead_of_time_when_asked() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        assert!(alerts_at(&t, &at(2026, 10, 28, 9, 14), 15).is_empty());
        let due = alerts_at(&t, &at(2026, 10, 28, 9, 15), 15);
        assert_eq!(due, vec![(id, at(2026, 10, 28, 9, 15))]);
        assert!(t.task(id).unwrap().alert_is_early(&at(2026, 10, 28, 9, 15)));
        assert!(!t.task(id).unwrap().alert_is_early(&at(2026, 10, 28, 9, 30)));
        t.mark_alerted(id, due[0].1);
        assert!(waits(&t, id, 15));
        assert!(alerts_at(&t, &at(2026, 10, 28, 9, 20), 15).is_empty(), "no se repite");
        // Cambiar la antelación cambia el momento: el apuntado ya no vale.
        assert!(!waits(&t, id, 10));
        // Un aplazamiento avisa a su hora, sin antelación; sigue siendo
        // "antes" si la de la tarea no ha llegado (D188).
        t.snooze_for(id, &at(2026, 10, 28, 9, 16), 10);
        assert_eq!(alerts_at(&t, &at(2026, 10, 28, 9, 26), 15), vec![(id, at(2026, 10, 28, 9, 26))]);
        assert!(t.task(id).unwrap().alert_is_early(&at(2026, 10, 28, 9, 26)));
    }

    #[test]
    fn an_early_alert_can_cross_midnight() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 29), 10);
        // 30 min antes de las 00:10 del 29 son las 23:40 del 28.
        assert_eq!(alerts_at(&t, &at(2026, 10, 28, 23, 40), 30), vec![(id, at(2026, 10, 28, 23, 40))]);
        t.settle_alert(id, &at(2026, 10, 28, 23, 50), 30);
        assert!(alerts_at(&t, &at(2026, 10, 29, 0, 5), 30).is_empty(), "ya avisó");
    }

    // ------------------------------------------------ tareas sin corsé (D188)

    fn custom(every: u16, unit: Unit, days: u8, end: End) -> Custom {
        Custom {
            every,
            unit,
            days,
            end,
            from: None,
        }
    }

    /// Una tarea con esta repetición a medida desde `date`.
    fn customized(t: &mut Todo, date: Date, c: Custom) -> u64 {
        let id = t.add("regar", Some(date), at(2026, 12, 23, 8, 0)).unwrap();
        assert!(t.set_custom(id, c, date));
        id
    }

    #[test]
    fn a_custom_repeat_starts_as_the_one_it_replaces() {
        let _es = crate::locale::scoped(crate::locale::Formats::es_es());
        let wed = day(2026, 12, 23);
        for (repeat, unit, days) in [
            (Repeat::Never, Unit::Week, 0b000_1000),
            (Repeat::Weekly, Unit::Week, 0b000_1000),
            (Repeat::Daily, Unit::Day, 0),
            (Repeat::Weekdays, Unit::Week, 0b011_1110),
            (Repeat::Monthly, Unit::Month, 0),
        ] {
            let mut t = Todo::default();
            let id = repeating(&mut t, Some(wed), repeat);
            let before = t.task(id).unwrap().rule().map(|r| r.next_after(wed));
            assert!(t.set_repeat(id, Repeat::Custom, wed));
            let task = t.task(id).unwrap();
            assert_eq!(task.custom, custom(1, unit, days, End::Never), "{repeat:?}");
            assert_eq!(task.date, Some(wed), "{repeat:?}");
            let after = task.rule().map(|r| r.next_after(wed));
            assert!(before.is_none() || before == after, "{repeat:?}");
        }
        // Una mensual del 31 que hoy cae en 30 no se queda en el 30.
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        t.check(id, at(2026, 10, 31, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 11, 30)));
        t.set_repeat(id, Repeat::Custom, day(2026, 11, 2));
        assert_eq!(t.task(id).unwrap().repeat_day, Some(31));
        t.set_repeat(id, Repeat::Monthly, day(2026, 11, 2));
        assert_eq!(t.task(id).unwrap().repeat_day, Some(31));
        assert_eq!(t.task(id).unwrap().custom, Custom::default(), "una fija no guarda la de antes");
    }

    #[test]
    fn choosing_other_days_moves_the_task_to_the_next_one() {
        let mut t = Todo::default();
        let id = customized(&mut t, day(2026, 12, 23), custom(1, Unit::Week, 0b000_1000, End::Never));
        t.tasks[0].snoozed_until = Some(at(2026, 12, 23, 9, 10));
        // El miércoles y el lunes: hoy sigue valiendo.
        t.set_custom(id, custom(1, Unit::Week, 0b000_1010, End::Never), day(2026, 12, 23));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 23)));
        assert!(t.task(id).unwrap().snoozed_until.is_some());
        // Solo el lunes: pasa al 28.
        t.set_custom(id, custom(1, Unit::Week, 0b000_0010, End::Never), day(2026, 12, 23));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 28)));
        assert_eq!(t.task(id).unwrap().snoozed_until, None);
        // Llevarla al martes vale para esa vez.
        t.set_date(id, Some(day(2026, 12, 29)));
        t.check(id, at(2026, 12, 29, 10, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2027, 1, 4)));
        // Sin día no se repite, ni guarda cómo se repetía.
        t.set_date(id, None);
        let task = t.task(id).unwrap();
        assert_eq!((task.repeat, task.custom, task.rule()), (Repeat::Never, Custom::default(), None));
    }

    #[test]
    fn moving_one_time_leaves_the_rest_of_the_series_where_it_was() {
        let first = day(2026, 12, 23); // miércoles
        let moved = |c: Custom, to: Date| {
            let mut t = Todo::default();
            let id = customized(&mut t, first, c);
            assert!(t.set_date(id, Some(to)));
            (t, id)
        };
        let done = |t: &mut Todo, id, d: Date| {
            t.check(id, at(d.year, d.month, d.day, 10, 0));
            t.task(id).unwrap().date.unwrap()
        };
        let wednesdays = custom(2, Unit::Week, 0b000_1000, End::Never);
        let third_day = custom(3, Unit::Day, 0, End::Never);
        // Cada dos semanas en miércoles, llevada al lunes de la otra semana.
        let (mut t, id) = moved(wednesdays, day(2026, 12, 28));
        assert_eq!(ghosts(&t, first, first), [day(2027, 1, 6), day(2027, 1, 20)]);
        assert_eq!(done(&mut t, id, day(2026, 12, 28)), day(2027, 1, 6));
        assert_eq!(done(&mut t, id, day(2027, 1, 6)), day(2027, 1, 20));
        // Cada tres días, un día más tarde y un día antes: la siguiente es la misma.
        for to in [day(2026, 12, 24), day(2026, 12, 22)] {
            let (mut t, id) = moved(third_day, to);
            assert_eq!(done(&mut t, id, to), day(2026, 12, 26), "movida al {to}");
            assert_eq!(done(&mut t, id, day(2026, 12, 26)), day(2026, 12, 29));
        }
        // Más allá de la siguiente: la primera de la serie después de ella.
        let (mut t, id) = moved(third_day, day(2026, 12, 27));
        assert_eq!(done(&mut t, id, day(2026, 12, 27)), day(2026, 12, 29));
        // Cada mes: el día al que vuelve no cambia.
        let (mut t, id) = moved(custom(1, Unit::Month, 0, End::Never), day(2026, 12, 28));
        assert_eq!(t.task(id).unwrap().repeat_day, Some(23));
        assert_eq!(done(&mut t, id, day(2026, 12, 28)), day(2027, 1, 23));
        // Sin días elegidos, el de la serie, no el de la movida.
        let (mut t, id) = moved(custom(1, Unit::Week, 0, End::Never), day(2026, 12, 25));
        assert_eq!(done(&mut t, id, day(2026, 12, 25)), day(2026, 12, 30));
        // Moverla otra vez, y devolverla a su día, no pierde la serie.
        let (mut t, id) = moved(third_day, day(2026, 12, 24));
        t.set_date(id, Some(day(2026, 12, 25)));
        assert_eq!(t.task(id).unwrap().custom.from, Some(first));
        t.set_date(id, Some(first));
        assert_eq!(t.task(id).unwrap().custom, third_day);
        // Las fijas siguen como siempre: una semanal movida cambia de día (D68).
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(first), Repeat::Weekly);
        t.set_date(id, Some(day(2026, 12, 25)));
        assert_eq!(done(&mut t, id, day(2026, 12, 25)), day(2027, 1, 1));
        assert_eq!(t.task(id).unwrap().custom, Custom::default());
    }

    #[test]
    fn undoing_and_changing_a_moved_time_keeps_the_series() {
        let first = day(2026, 12, 23);
        let third_day = custom(3, Unit::Day, 0, End::Never);
        let mut t = Todo::default();
        let id = customized(&mut t, first, third_day);
        t.check(id, at(2026, 12, 23, 10, 0));
        t.set_date(id, Some(day(2026, 12, 28)));
        // Deshacer la del 23 con la del 26 movida al 28: vuelve al 23.
        assert!(t.uncheck(id, first));
        assert_eq!((t.task(id).unwrap().date, t.task(id).unwrap().custom), (Some(first), third_day));
        // Cambiar otra cosa de la regla no toca el día elegido ni la serie.
        t.set_date(id, Some(day(2026, 12, 24)));
        let shown = t.task(id).unwrap().custom;
        t.set_custom(
            id,
            Custom {
                end: End::Left(4),
                ..shown
            },
            first,
        );
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 24)));
        assert_eq!(t.task(id).unwrap().custom.from, Some(first));
        // Con unos días en los que la serie ya no cae, empieza de nuevo.
        t.set_custom(id, custom(1, Unit::Week, 0b000_0010, End::Never), first);
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 28)));
        assert_eq!(t.task(id).unwrap().custom.from, None);
        // Al pasar a una fija o quitarle el día no queda rastro.
        t.set_date(id, Some(day(2026, 12, 30)));
        assert_eq!(t.task(id).unwrap().custom.from, Some(day(2026, 12, 28)));
        t.set_repeat(id, Repeat::Daily, first);
        assert_eq!(t.task(id).unwrap().custom, Custom::default());
    }

    #[test]
    fn a_moved_time_survives_the_file() {
        let mut t = Todo::default();
        let id = customized(&mut t, day(2026, 12, 23), custom(3, Unit::Day, 0, End::Never));
        t.set_date(id, Some(day(2026, 12, 24)));
        let text = serde_json::to_string(&t).unwrap();
        assert!(text.contains(r#""rule":{"every":3,"unit":"day","from":"2026-12-23"}"#), "{text}");
        assert_eq!(serde_json::from_str::<Todo>(&text).unwrap(), t);
        // Sin mover, el archivo no dice nada; y un ancla que sobra se quita.
        let read = |rule: &str| {
            let task = format!(r#"{{"id":1,"title":"a","date":"2026-12-24","repeat":"custom","rule":{rule}}}"#);
            let mut t: Todo = serde_json::from_str(&format!(r#"{{"tasks":[{task}]}}"#)).unwrap();
            t.sanitize();
            t.tasks[0].custom.from
        };
        assert_eq!(read(r#"{"every":3,"unit":"day","from":"2026-12-24"}"#), None);
        assert_eq!(read(r#"{"every":3,"unit":"day","from":"ayer"}"#), None);
        assert_eq!(read(r#"{"every":3,"unit":"day","from":"2026-12-23"}"#), Some(day(2026, 12, 23)));
    }

    #[test]
    fn a_repeat_ends_after_its_last_day() {
        let mut t = Todo::default();
        let end = End::Until(day(2026, 12, 30));
        let id = customized(&mut t, day(2026, 12, 23), custom(3, Unit::Day, 0, end));
        let shown = |t: &Todo, d| t.day_view(d, day(2026, 12, 23)).len();
        assert_eq!([26, 29].map(|d| shown(&t, day(2026, 12, d))), [1, 1]);
        assert_eq!(shown(&t, day(2027, 1, 1)), 0, "después del final no se proyecta");
        t.check(id, at(2026, 12, 23, 10, 0));
        t.check(id, at(2026, 12, 26, 10, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 29)));
        assert!(!t.task(id).unwrap().done);
        t.check(id, at(2026, 12, 29, 10, 0));
        let task = t.task(id).unwrap();
        assert!(task.done && task.done_at == Some(at(2026, 12, 29, 10, 0)));
        assert_eq!(task.date, Some(day(2026, 12, 29)));
        assert_eq!(t.open_count(), 0);
        assert_eq!(t.counter(day(2026, 12, 29)), (1, 1), "se cuenta una vez");
        // Atrasada más allá del final: marcarla la acaba.
        let late = customized(&mut t, day(2026, 12, 29), custom(1, Unit::Day, 0, end));
        t.check(late, at(2027, 1, 10, 10, 0));
        assert!(t.task(late).unwrap().done);
    }

    /// Los días del `from` en adelante (31) que el calendario proyecta.
    fn ghosts(t: &Todo, from: Date, today: Date) -> Vec<Date> {
        let marks = t.marks(from, 31, today, &Filter::default());
        let days: Vec<Date> = (0..31).map(|n| from.add_days(n)).collect();
        let out: Vec<Date> = days
            .iter()
            .zip(&marks)
            .filter(|(_, m)| m.ghost.is_some())
            .map(|(d, _)| *d)
            .collect();
        // La lista del día dice lo mismo.
        for d in days.into_iter().filter(|d| *d > today) {
            let listed = t.day_view(d, today).iter().any(|e| e.state == EntryState::Projected);
            assert_eq!(listed, out.contains(&d), "{d}");
        }
        out
    }

    #[test]
    fn an_overdue_task_does_not_spend_the_times_it_missed() {
        // Tres veces por hacer desde el 18 y hoy es 23: la de hoy, 24 y 25.
        let mut t = Todo::default();
        let id = customized(&mut t, day(2026, 12, 18), custom(1, Unit::Day, 0, End::Left(3)));
        let today = day(2026, 12, 23);
        assert_eq!(ghosts(&t, today, today), [day(2026, 12, 24), day(2026, 12, 25)]);
        // Al hacerla, quedan esas dos: la que toca y otra.
        t.check(id, at(2026, 12, 23, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 24)));
        assert_eq!(ghosts(&t, today, today), [day(2026, 12, 25)]);
        // La última no proyecta nada.
        t.check(id, at(2026, 12, 24, 9, 0));
        assert_eq!(ghosts(&t, today, day(2026, 12, 24)), []);
    }

    #[test]
    fn a_number_of_times_counts_what_is_done() {
        let mut t = Todo::default();
        let id = customized(&mut t, day(2026, 12, 23), custom(1, Unit::Day, 0, End::Left(3)));
        let marks = t.marks(day(2026, 12, 21), 14, day(2026, 12, 23), &Filter::default());
        let ghosts: Vec<usize> = (0..14).filter(|i| marks[*i].ghost.is_some()).collect();
        assert_eq!(ghosts, [3, 4], "el 24 y el 25");
        t.check(id, at(2026, 12, 23, 10, 0));
        assert_eq!(t.task(id).unwrap().custom.end, End::Left(2));
        // Dos días sin marcarla no gastan ninguna vez.
        t.check(id, at(2026, 12, 26, 10, 0));
        assert_eq!(t.task(id).unwrap().custom.end, End::Left(1));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 27)));
        assert!(t.day_view(day(2026, 12, 28), day(2026, 12, 26)).is_empty());
        t.check(id, at(2026, 12, 27, 10, 0));
        assert!(t.task(id).unwrap().done);

        // Deshacer: la última vuelve a estar por hacer, con una vez.
        assert!(t.uncheck(id, day(2026, 12, 27)));
        let task = t.task(id).unwrap();
        assert_eq!(
            (task.done, task.date, task.custom.end),
            (false, Some(day(2026, 12, 27)), End::Left(1))
        );
        // Y las de antes, una a una, con las suyas.
        assert!(t.uncheck(id, day(2026, 12, 26)));
        assert_eq!(t.task(id).unwrap().custom.end, End::Left(2));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 26)));
        assert!(!t.uncheck(id, day(2026, 12, 26)), "esa marca ya no está");
        assert_eq!(t.task(id).unwrap().custom.end, End::Left(2));
    }

    #[test]
    fn correcting_the_history_of_an_ended_repeat_does_not_reopen_it() {
        let mut t = Todo::default();
        let id = customized(&mut t, day(2026, 12, 23), custom(1, Unit::Day, 0, End::Left(2)));
        t.check(id, at(2026, 12, 23, 10, 0));
        t.check(id, at(2026, 12, 24, 10, 0));
        assert!(t.task(id).unwrap().done);
        assert!(t.uncheck(id, day(2026, 12, 23)));
        let task = t.task(id).unwrap();
        assert!(task.done && task.completions.is_empty());
        assert_eq!(task.date, Some(day(2026, 12, 24)));
        assert!(t.uncheck(id, day(2026, 12, 24)));
        assert!(!t.task(id).unwrap().done);
    }

    #[test]
    fn the_editor_says_how_it_repeats() {
        let _es = crate::locale::scoped(crate::locale::Formats::es_es());
        let say = |c: Custom| c.summary();
        assert_eq!(say(custom(1, Unit::Day, 0, End::Never)), "Cada día");
        assert_eq!(say(custom(10, Unit::Day, 0, End::Left(1))), "Cada 10 días · queda 1 vez");
        assert_eq!(
            say(custom(2, Unit::Week, 0b000_1011, End::Left(7))),
            "Cada 2 semanas · lun, mié, dom · quedan 7 veces"
        );
        let until = say(custom(1, Unit::Month, 0, End::Until(day(2027, 6, 30))));
        assert!(until.starts_with("Cada mes · hasta el 30 ") && until.ends_with("2027"), "{until}");
        assert_eq!(
            [0, 45, 60, 90, 120, 1_440, 2_880, 10_080, 20_160].map(lead_label),
            [
                "A la hora",
                "45 min antes",
                "1 hora antes",
                "90 min antes",
                "2 horas antes",
                "1 día antes",
                "2 días antes",
                "1 semana antes",
                "2 semanas antes"
            ]
        );
    }

    #[test]
    fn a_task_can_have_several_alerts() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 12, 24), 10 * 60);
        assert!(t.set_leads(id, Some(vec![1_440, 0, 30, 30])));
        assert_eq!(t.task(id).unwrap().leads, Some(vec![0, 30, 1_440]));
        // Con los suyos, "Avisar antes" de Configuración no cuenta.
        let mut heard = Vec::new();
        for (d, h) in [(23, 9), (23, 10), (23, 11), (24, 9), (24, 10)] {
            for m in 0..60 {
                for a in t.take_alerts(&at(2026, 12, d, h, m), 5) {
                    heard.push((a.at.day, a.at.hour, a.at.minute, a.last));
                }
            }
        }
        assert_eq!(heard, [(23, 10, 0, false), (24, 9, 30, false), (24, 10, 0, true)]);
        // Ninguno: calla.
        let mute = timed(&mut t, day(2026, 12, 24), 10 * 60);
        t.set_leads(mute, Some(Vec::new()));
        assert!(alerts_at(&t, &at(2026, 12, 24, 10, 0), 5).is_empty());
        // Y otra vez los de Configuración.
        t.set_leads(mute, None);
        assert_eq!(alerts_at(&t, &at(2026, 12, 24, 9, 55), 5), vec![(mute, at(2026, 12, 24, 9, 55))]);
        let many: Vec<u32> = (0..50).map(|n| n * 100_000).collect();
        t.set_leads(mute, Some(many));
        assert!(t
            .task(mute)
            .unwrap()
            .leads
            .as_ref()
            .is_some_and(|l| l.len() <= LEADS_MAX && l.iter().all(|m| *m <= LEAD_MAX)));
    }

    #[test]
    fn a_task_comes_due_once_however_it_alerts() {
        // Los minutos en los que "vence" (la regla de D186), minuto a minuto.
        let came = |leads: Vec<u32>, snooze: &[(u8, u8)], hours: std::ops::Range<u8>| {
            let mut t = Todo::default();
            let id = timed(&mut t, day(2026, 12, 23), 10 * 60);
            t.set_leads(id, Some(leads));
            let mut out = Vec::new();
            for (h, m) in hours.flat_map(|h| (0..60).map(move |m| (h, m))) {
                let now = at(2026, 12, 23, h, m);
                for a in t.take_alerts(&now, 0) {
                    if a.last {
                        out.push((h, m));
                    }
                }
                if snooze.contains(&(h, m)) {
                    t.snooze(id, &now);
                }
            }
            out
        };
        assert_eq!(came(vec![0, 30], &[], 9..12), [(10, 0)]);
        // Posponer el último, dos veces, no la hace vencer otra vez.
        assert_eq!(came(vec![0, 30], &[(10, 0), (10, 10)], 9..12), [(10, 0)]);
        // Posponer uno de antes, tampoco, aunque vuelva después de su hora.
        assert_eq!(came(vec![0, 5], &[(9, 55)], 9..12), [(10, 0)]);
        // El último puede ser antes de su hora.
        assert_eq!(came(vec![30], &[(9, 30)], 9..12), [(9, 30)]);
        assert_eq!(came(vec![], &[], 9..12), []);
        // El PC despierta a las 11 con el último y su aplazamiento pasados.
        assert_eq!(came(vec![0, 30], &[], 11..12), [(11, 0)]);

        // Dormido entre medias: vence con el aplazamiento, que es posterior.
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 12, 23), 10 * 60);
        t.set_leads(id, Some(vec![0, 5]));
        let last = |v: Vec<TaskAlert>| v.iter().map(|a| a.last).collect::<Vec<_>>();
        assert_eq!(last(t.take_alerts(&at(2026, 12, 23, 9, 55), 0)), [false]);
        t.snooze(id, &at(2026, 12, 23, 9, 55));
        assert_eq!(last(t.take_alerts(&at(2026, 12, 23, 10, 30), 0)), [true]);
        assert!(t.take_alerts(&at(2026, 12, 23, 10, 31), 0).is_empty());

        // La siguiente ocurrencia vence por su cuenta.
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 12, 23), 10 * 60);
        t.set_repeat(id, Repeat::Daily, day(2026, 12, 23));
        for d in [23, 24] {
            let now = at(2026, 12, d, 10, 0);
            assert_eq!(last(t.take_alerts(&now, 0)), [true]);
            t.check(id, now);
            t.settle_alert(id, &now, 0);
        }
    }

    #[test]
    fn missed_alerts_come_out_as_one() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 12, 23), 10 * 60);
        t.set_leads(id, Some(vec![0, 5, 10, 60]));
        // El PC despierta a las 9:57: han pasado tres y sale el último.
        let now = at(2026, 12, 23, 9, 57);
        assert_eq!(alerts_at(&t, &now, 0), vec![(id, at(2026, 12, 23, 9, 55))]);
        t.mark_alerted(id, at(2026, 12, 23, 9, 55));
        assert!(alerts_at(&t, &now, 0).is_empty(), "ni los dos de antes");
        assert!(waits(&t, id, 0));
        assert_eq!(alerts_at(&t, &at(2026, 12, 23, 10, 0), 0), vec![(id, at(2026, 12, 23, 10, 0))]);
    }

    #[test]
    fn a_snooze_keeps_the_alerts_to_come() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 12, 24), 10 * 60);
        t.set_leads(id, Some(vec![0, 1_440]));
        let early = at(2026, 12, 23, 10, 0);
        t.mark_alerted(id, early);
        t.snooze(id, &early);
        assert_eq!(alerts_at(&t, &at(2026, 12, 23, 10, 10), 0), vec![(id, at(2026, 12, 23, 10, 10))]);
        t.mark_alerted(id, at(2026, 12, 23, 10, 10));
        assert!(alerts_at(&t, &at(2026, 12, 23, 23, 0), 0).is_empty());
        assert!(t.task(id).unwrap().alert_is_early(&at(2026, 12, 23, 10, 10)));
        assert_eq!(alerts_at(&t, &at(2026, 12, 24, 10, 0), 0), vec![(id, at(2026, 12, 24, 10, 0))]);
    }

    #[test]
    fn bringing_an_alerted_task_forward_alerts_again() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 12, 23), 10 * 60);
        t.mark_alerted(id, at(2026, 12, 23, 10, 0));
        let now = at(2026, 12, 23, 10, 5);
        // Con más avisos: los que ya pasaron se callan y los que faltan, no.
        t.set_time(id, Some(10 * 60 + 30));
        t.set_leads(id, Some(vec![0, 10, 60]));
        t.settle_alert(id, &now, 0);
        assert!(alerts_at(&t, &now, 0).is_empty());
        assert_eq!(alerts_at(&t, &at(2026, 12, 23, 10, 20), 0), vec![(id, at(2026, 12, 23, 10, 20))]);
        // Una v5 que avisó a las 10 y se adelantó a las 9:55 del mismo día.
        let mut old = Todo::default();
        let id = timed(&mut old, day(2026, 12, 23), 9 * 60 + 55);
        old.tasks[0].alerted = Some(at(2026, 12, 23, 10, 0));
        old.sanitize();
        assert_eq!(old.task(id).unwrap().alerted, None);
        // La que avisó tras posponerla sigue avisada.
        old.tasks[0].snoozed_until = Some(at(2026, 12, 23, 10, 5));
        old.tasks[0].alerted = Some(at(2026, 12, 23, 10, 5));
        old.sanitize();
        assert!(old.due_alerts(&at(2026, 12, 23, 10, 30), 0).is_empty());
    }

    #[test]
    fn tags_are_split_cleaned_and_joined() {
        let mut t = Todo::default();
        let id = t.add("a", None, at(2026, 12, 23, 9, 0)).unwrap();
        assert!(t.set_tags(id, " #Casa, banco ,, casa,#,  dos   palabras "));
        assert_eq!(t.task(id).unwrap().tags, ["Casa", "banco", "dos palabras"]);
        let long = format!(
            "{},{}",
            "x".repeat(99),
            (0..99).map(|n| n.to_string()).collect::<Vec<_>>().join(",")
        );
        t.set_tags(id, &long);
        let tags = &t.task(id).unwrap().tags;
        assert_eq!((tags.len(), tags[0].len()), (TAGS_MAX, MAX_TAG));
        t.set_tags(id, "");
        assert!(t.task(id).unwrap().tags.is_empty());
        // Las que se ofrecen: de las abiertas, por orden y una vez.
        for (tags, done) in [("zumo, Ático", false), ("ático,banco", false), ("vieja", true)] {
            let id = t.add("b", None, at(2026, 12, 23, 9, 0)).unwrap();
            t.set_tags(id, tags);
            if done {
                t.check(id, at(2026, 12, 23, 9, 0));
            }
        }
        assert_eq!(t.tags(), ["banco", "zumo", "Ático"]);
    }

    #[test]
    fn the_filter_and_the_order_rule_what_is_seen() {
        let today = day(2026, 12, 23);
        let mut t = Todo::default();
        let mut add = |title: &str, date, time, priority, tags| {
            let id = t.add(title, Some(date), at(2026, 12, 20, 9, 0)).unwrap();
            t.set_time(id, time);
            t.set_priority(id, priority);
            t.set_tags(id, tags);
            id
        };
        let late = add("late", day(2026, 12, 21), None, Priority::Low, "");
        let nine = add("nine", today, Some(540), Priority::None, "zumo");
        let ten = add("ten", today, Some(600), Priority::High, "Casa");
        let any = add("any", today, None, Priority::High, "banco, casa");
        let done = add("done", today, None, Priority::High, "casa");
        t.check(done, at(2026, 12, 23, 9, 0));
        let ids = |filter: &Filter, order| {
            let mut v = t.today_view(today);
            arrange(&mut v, filter, order);
            v.iter()
                .map(|e| {
                    let EntrySource::Task(id) = e.source;
                    id
                })
                .collect::<Vec<_>>()
        };
        let all = Filter::default();
        assert!(!all.is_on());
        assert_eq!(ids(&all, TaskOrder::Time), [late, nine, ten, any, done]);
        assert_eq!(ids(&all, TaskOrder::Priority), [ten, any, late, nine, done]);
        assert_eq!(ids(&all, TaskOrder::Tag), [any, ten, nine, late, done]);
        let filter = |priority, tag: Option<&str>| Filter {
            priority,
            tag: tag.map(str::to_string),
        };
        assert_eq!(ids(&filter(Priority::Low, None), TaskOrder::Time), [late, ten, any, done]);
        assert_eq!(ids(&filter(Priority::None, Some("casa")), TaskOrder::Time), [ten, any, done]);
        assert_eq!(ids(&filter(Priority::High, Some("banco")), TaskOrder::Time), [any]);
        // Los puntos del calendario, igual.
        let dot = |f: &Filter| t.marks(today, 1, today, f)[0];
        assert!(dot(&all).dot.is_some() && dot(&all).did);
        assert_eq!(
            (
                dot(&filter(Priority::None, Some("zumo"))).dot.is_some(),
                dot(&filter(Priority::None, Some("zumo"))).did
            ),
            (true, false)
        );
        assert_eq!(dot(&filter(Priority::None, Some("nada"))).dot, None);
        // Lo que se añade con un filtro puesto lo pasa.
        let f = filter(Priority::Medium, Some("Casa"));
        let new = t.add("new", Some(today), at(2026, 12, 23, 9, 0)).unwrap();
        t.fit_filter(new, &f);
        t.fit_filter(new, &f);
        let task = t.task(new).unwrap();
        assert_eq!((task.priority, task.tags.as_slice()), (Priority::Medium, &["Casa".to_string()][..]));
    }

    #[test]
    fn what_is_new_round_trips_and_an_old_task_weighs_the_same() {
        let mut t = Todo::default();
        let plain = t.add("de siempre", None, at(2026, 12, 23, 9, 0)).unwrap();
        let text = serde_json::to_string(t.task(plain).unwrap()).unwrap();
        for key in ["rule", "leads", "priority", "tags"] {
            assert!(!text.contains(&format!("\"{key}\"")), "{text}");
        }
        for (i, c) in [
            custom(2, Unit::Week, 0b000_1010, End::Until(day(2027, 6, 30))),
            custom(3, Unit::Day, 0, End::Left(7)),
            custom(365, Unit::Month, 0, End::Never),
        ]
        .into_iter()
        .enumerate()
        {
            let id = customized(&mut t, day(2026, 12, 23), c);
            t.set_priority(id, Priority::ALL[i + 1]);
            t.set_tags(id, "casa, banco");
            t.set_leads(id, Some(vec![0; i]));
        }
        let text = serde_json::to_string(&t).unwrap();
        let rule = r#""repeat":"custom","rule":{"every":2,"unit":"week","days":["mon","wed"],"until":"2027-06-30"}"#;
        assert!(text.contains(rule), "{text}");
        assert!(text.contains(r#""priority":"high","tags":["casa","banco"]"#), "{text}");
        let mut back: Todo = serde_json::from_str(&text).unwrap();
        back.sanitize();
        assert_eq!(back, t);
        // Cada nombre que se escribe se vuelve a leer.
        for r in Repeat::ALL {
            assert_eq!(serde_json::to_value(r).unwrap(), Repeat::NAMES[r as usize]);
        }
        for p in Priority::ALL {
            assert_eq!(serde_json::to_value(p).unwrap(), Priority::NAMES[p as usize]);
            assert_eq!(p.mark().len(), p as usize);
        }
        for c in ListColor::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), ListColor::NAMES[c as usize]);
        }
    }

    #[test]
    fn kept_rows_give_the_same_view_without_going_through_the_tasks() {
        let t = sample();
        let today = today();
        let mut views = vec![t.no_date_view(), t.page_view(today, crate::settings::TodoShow::Week)];
        views.extend((-3..8).map(|n| t.day_view(today.add_days(n), today)));
        assert!(views.iter().any(|v| v.iter().any(|e| e.state == EntryState::Done)));
        for view in views {
            let rows = Todo::rows(&view);
            let again: Vec<DayEntry> = rows.iter().filter_map(|r| t.at_row(r)).collect();
            assert_eq!(again, view);
        }
        // Una fila de antes de borrar tareas no enseña otra ni falla.
        let rows = Todo::rows(&t.no_date_view());
        let empty = Todo::default();
        assert!(!rows.is_empty() && rows.iter().all(|r| empty.at_row(r).is_none()));
    }

    #[test]
    fn alerts_nobody_understands_are_not_silence() {
        let read = |leads: &str| {
            let json = format!(r#"{{"tasks":[{{"id":1,"title":"a","leads":{leads}}}]}}"#);
            serde_json::from_str::<Todo>(&json).unwrap().tasks.remove(0).leads
        };
        // Solo una lista vacía dice "Sin avisos"; una mal escrita, los de serie.
        assert_eq!(read("[]"), Some(Vec::new()));
        for bad in [r#"["10"]"#, "[-5]", "[null, {}]", "10", "null"] {
            assert_eq!(read(bad), None, "{bad}");
        }
        assert_eq!(read(r#"["10", 30]"#), Some(vec![30]), "lo que se entiende, vale");
    }

    #[test]
    fn a_hand_edited_file_never_loses_a_task() {
        let json = r#"{"next_id":"x","tasks":[
            "Comprar pan",
            {"id":"uno","title":2027,"note":["a"],"done":"no","created":"ayer"},
            {"id":3,"title":"a","date":"2026-12-23","repeat":"custom","rule":{"every":0,"unit":"year","days":["mon","lunes",3],"left":99999999},
             "leads":[99999999,"10",-5,0,0],"priority":"urgent","tags":["  #casa ","CASA",5,""]},
            {"id":4,"title":"b","date":"2026-12-23","repeat":"custom","rule":"cada mes","leads":7,"tags":"casa"},
            {"id":4,"title":"c","repeat":"yearly","rule":{"every":-2}},
            {},
            null, 7, ["x"]],
            "lists":[{"id":"dos","name":"Trabajo"},{"id":0,"name":5,"color":"red"},{"id":1,"name":"Uno"},{"id":1,"name":"Otra"},"x"]}"#;
        let mut t: Todo = serde_json::from_str(json).unwrap();
        t.sanitize();
        let titles: Vec<&str> = t.tasks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Comprar pan", "2027", "a", "b", "c", ""]);
        let ids: std::collections::HashSet<u64> = t.tasks.iter().map(|t| t.id).collect();
        assert!(ids.len() == 6 && !ids.contains(&0) && t.next_id > *ids.iter().max().unwrap());
        let a = &t.tasks[2];
        assert_eq!(a.custom, custom(1, Unit::Week, 0b000_0010, End::Left(TIMES_MAX)));
        assert_eq!(a.leads, Some(vec![0, LEAD_MAX]));
        assert_eq!((a.priority, a.tags.as_slice()), (Priority::None, &["casa".to_string()][..]));
        let b = &t.tasks[3];
        assert_eq!((b.repeat, b.custom, &b.leads), (Repeat::Custom, Custom::default(), &None));
        assert_eq!(
            b.rule().unwrap().next_after(day(2026, 12, 23)),
            day(2026, 12, 30),
            "sin regla, cada semana"
        );
        assert_eq!((t.tasks[4].repeat, t.tasks[4].custom), (Repeat::Never, Custom::default()));
        // Las listas: las cuatro, cada una con su id.
        let lists: std::collections::HashSet<u32> = t.lists.iter().map(|l| l.id).collect();
        assert_eq!((t.lists.len(), lists.len(), lists.contains(&0)), (4, 4, false));
        assert_eq!(t.lists[1].name, "5");
        assert!(t.tasks.iter().all(|x| lists.contains(&x.list)));
        // Lo que no es una lista no se toma por "sin tareas".
        for bad in [r#"{"tasks":{"1":{"title":"a"}}}"#, r#"{"tasks":null}"#, r#"{"lists":5}"#] {
            assert!(serde_json::from_str::<Todo>(bad).is_err(), "{bad}");
        }
    }
}
