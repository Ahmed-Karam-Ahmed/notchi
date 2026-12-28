//! El planificador (spec del planificador, 6.2): el notch crece hasta
//! 760×460 dp (`Mode::Planner`) con el mes, el día elegido, "No date" y el
//! editor de una tarea. Se abre desde la página To-do y conserva el teclado
//! mientras está abierto (D63). La disposición está en `core::planner_layout`.

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::kit;
use crate::pages::todo::{check_cmd, entry_row, ListKey, RowResp};
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui, WidgetId};
use notchi_core::datetime::{add_months, month_grid, Date};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::{Lang, Text};
use notchi_core::limits::Limit;
use notchi_core::locale::{Calendar, Formats, OtherDay};
use notchi_core::memo::Memo;
use notchi_core::planner_layout::{
    is_drag, layout, list_editor, menu_item, menu_rect, menu_scroll_to, menu_visible, panel_rect, panel_row, part, widened, DropTarget,
    PlannerLayout, AGENDA_HEADER_H, ROW_H,
};
use notchi_core::shown_as::{ShownAs, Thing};
use notchi_core::todo::{
    default_time, fmt_day_as, fmt_heading_as, fmt_month_as, fmt_time, lead_label, lead_text, step_time, weekday_name, DayEntry, DayMark,
    End, EntrySource, EntryState, Filter, ListColor, Priority, Repeat, Row, Task, TaskOrder, Todo, Unit, EVERY_MAX, LEADS_MAX, LEAD_MAX,
    MAX_LIST_NAME, MAX_TAG, TAGS_MAX, TIMES_MAX,
};
use std::borrow::Cow;

// Textos de la interfaz; el inglés es la clave del catálogo (D171).
const TODAY: Text = Text::new("Today");
const NO_DATE: Text = Text::new("No date");
const NOTHING_ON_DAY: Text = Text::new("Nothing on this day");
const ADD_NO_DATE: Text = Text::new("Add without a date…");
const BACK: Text = Text::new("Back");
const DAY: Text = Text::new("Day");
const TIME: Text = Text::new("Time");
const NOTE: Text = Text::new("Note");
const TITLE_PLACEHOLDER: Text = Text::new("Task title");
const NOTE_PLACEHOLDER: Text = Text::new("Add a note…");
const HINT: Text = Text::new("Click a day in the calendar to move it");
const DELETE: Text = Text::new("Delete");
const DONE: Text = Text::ctx("task", "Done");
// El botón que cierra el editor de una lista (no marca nada como hecho).
const LIST_DONE: Text = Text::ctx("close the editor", "Done");
const REOPEN: Text = Text::new("Reopen");
const NO_TIME: &str = "—";
const LIST: Text = Text::new("List");
const REPEAT: Text = Text::new("Repeat");
const NEW_LIST_ITEM: Text = Text::new("New list…");
const RENAME: Text = Text::new("Rename");
const MONTH: Text = Text::new("Month");
const NEXT_7_DAYS: Text = Text::new("Next 7 days");
const NOTHING_THIS_WEEK: Text = Text::new("Nothing in the next 7 days");
const NOTHING_FILTERED: Text = Text::new("Nothing with this filter");
const FILTER: Text = Text::new("Filter");
const ORDER: Text = Text::new("Order");
const PRIORITY: Text = Text::new("Priority");
const TAG: Text = Text::new("Tag");
const ANY: Text = Text::new("Any");
const TAGS: Text = Text::new("Tags");
const TAGS_PLACEHOLDER: Text = Text::new("Tags, with commas…");
const HINT_UNTIL: Text = Text::new("Click a day in the calendar to end it there");
// Los avisos de una tarea.
const NO_ALERTS: Text = Text::new("No alerts");
const USUAL_ALERT: Text = Text::new("As in Settings");
const OTHER_LEAD: Text = Text::new("Another lead time…");
const ADD: Text = Text::new("Add");
/// Las antelaciones que se ofrecen, en minutos.
const LEADS: [u32; 7] = [0, 5, 10, 15, 30, 60, 1_440];
const LEAD_UNITS: [Text; 3] = [Text::new("Minutes"), Text::new("Hours"), Text::new("Days")];
/// Los minutos de cada unidad, con cuántas empieza y de cuántas en cuántas va.
const LEAD_STEPS: [(u32, u32, u32); 3] = [(1, 45, 5), (60, 3, 1), (1_440, 2, 1)];
/// Ancho del panel "Otra antelación", y el menor de cada menú.
const LEAD_PANEL_W: f32 = 230.0;
const MENU_MIN_W: f32 = 200.0;
// La repetición a medida.
const EVERY: Text = Text::ctx("repeat", "Every");
const UNITS: [Text; 3] = [Text::new("Days"), Text::new("Weeks"), Text::new("Months")];
const ENDS: [Text; 3] = [Text::new("Always"), Text::new("Until"), Text::new("Times")];
const PANEL_ROWS: usize = 5;
/// Opacidad del punto de una ocurrencia futura.
const GHOST_ALPHA: f32 = 0.45;
/// Arrastrar: relleno del día de destino y ancho de la fila fantasma.
const DROP_ALPHA: f32 = 0.25;
const GHOST_W: f32 = 220.0;
/// El nombre de una lista nueva.
const NEW_LIST: Text = Text::new("New list");

/// Selectores, menús y editor de lista (D72).
const CHIP_SIZE: f32 = 12.5;
const CHIP_RADIUS: f32 = 8.0;
const MENU_RADIUS: f32 = 10.0;
/// Fondo opaco de los menús, un poco más claro que el notch.
const MENU_BG: Color = Color::rgba(0.11, 0.11, 0.12, 1.0);

/// Tamaños de letra y del punto de cada día.
const TITLE_SIZE: f32 = 15.0;
const WEEKDAY_SIZE: f32 = 9.5;
const DAY_SIZE: f32 = 12.0;
/// El número del día en el segundo calendario.
const OTHER_SIZE: f32 = 8.0;
const ROW_SIZE: f32 = 13.0;
const SECTION_SIZE: f32 = 12.0;
const LABEL_SIZE: f32 = 11.5;
const VALUE_SIZE: f32 = 13.0;
const HINT_SIZE: f32 = 9.5;
const ARROW_ICON: f32 = 14.0;
const DOT: f32 = 5.0;
/// El punto va a esta distancia del borde inferior de la celda.
const DOT_FROM_BOTTOM: f32 = 9.0;
const CELL_RADIUS: f32 = 8.0;

/// Lo que el planificador recuerda mientras está abierto.
#[derive(Debug, Default)]
pub struct PlannerUi {
    /// El mes que muestra el calendario.
    pub year: i32,
    pub month: u8,
    /// El día elegido.
    pub selected: Date,
    /// Lo que se escribe en "Add to …" y en "Add without a date…".
    pub day_buf: String,
    pub nodate_buf: String,
    /// Primera fila visible de cada lista.
    pub day_scroll: usize,
    pub nodate_scroll: usize,
    /// La tarea abierta en el editor, y la que cargó sus campos.
    pub editing: Option<u64>,
    pub loaded: Option<u64>,
    /// Lo que dicen los campos del editor.
    pub title_buf: String,
    pub note_buf: String,
    pub tags_buf: String,
    /// La vista de la columna derecha, y lo desplazada que está la agenda.
    pub view: PlannerView,
    pub agenda_scroll: usize,
    /// La fila que se está arrastrando (D74).
    pub drag: Option<Drag>,
    /// El menú desplegable abierto, si hay.
    pub menu: Option<Menu>,
    /// La primera opción que se ve en un menú que se desplaza, o `None`
    /// recién abierto: en el de listas se pone para que se vea la de la tarea.
    pub menu_scroll: Option<usize>,
    /// El panel abierto en el editor, si hay.
    pub panel: Option<Panel>,
    /// Qué tareas se enseñan; se olvida al cerrar el planificador.
    pub filter: Filter,
    /// La lista que se está editando (nombre y color), y su nombre.
    pub list_edit: Option<u32>,
    pub list_name_buf: String,
    /// Las marcas del calendario desde su primer día: recorren todas las
    /// tareas y su historial (O25).
    pub marks: Memo<(ListKey, Date), Vec<DayMark>>,
    /// Las filas de las listas, ya filtradas y ordenadas: las del día
    /// elegido, "No date" y "Next 7 days", con el encabezado de cada día
    /// (`None`). También recorren todas.
    day: Memo<(ListKey, Date), Vec<Row>>,
    nodate: Memo<ListKey, Vec<Row>>,
    agenda: Memo<ListKey, Vec<(Date, Option<Row>)>>,
    /// Las etiquetas del menú del filtro.
    tags: Memo<u64, Vec<String>>,
    /// Los días del mes que se mira en el segundo calendario (D195).
    other: Memo<OtherKey, Vec<OtherDay>>,
}

/// De qué son los días en otro calendario: el primero de la cuadrícula, el
/// calendario y el idioma de los nombres.
type OtherKey = (Date, Calendar, Lang);

/// Lo que muestra la columna derecha sin el editor: el día elegido (con "No
/// date") o "Next 7 days" (D73).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlannerView {
    #[default]
    Month,
    Week,
}

/// Una fila arrastrada: su tarea, su título y el color de su lista (D74).
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub id: u64,
    pub title: String,
    pub color: ListColor,
}

/// Los menús desplegables: los del editor (D72) y el del filtro y el orden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    List,
    Repeat,
    Alerts,
    Priority,
    View,
}

/// Los paneles del editor (D188): la repetición a medida y otra antelación,
/// con cuántas y de qué unidad ([`LEAD_STEPS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Repeat,
    Lead(u32, usize),
}

impl PlannerUi {
    /// Al abrir: el día de la tarea si lo tiene, si no hoy, y su mes; con
    /// una tarea, su editor.
    pub fn open_at(today: Date, task: Option<&Task>) -> PlannerUi {
        let mut p = PlannerUi::default();
        p.select(task.and_then(|t| t.date).unwrap_or(today));
        p.editing = task.map(|t| t.id);
        p
    }

    /// Elige `day` y muestra su mes.
    fn select(&mut self, day: Date) {
        self.selected = day;
        self.year = day.year;
        self.month = day.month;
    }

    /// El primer día de la cuadrícula y todos en el segundo calendario; ninguno
    /// si no hay o Windows no supo. Se piden una vez por mes que se mira.
    fn other_days(&mut self, f: &Formats) -> (Date, &[OtherDay]) {
        let days = month_grid(self.year, self.month, f.first_day);
        let Some(cal) = f.second_calendar else { return (days[0], &[]) };
        let ask = || crate::calendars::days(days[0], days.len(), cal, f.lang.nls());
        (days[0], self.other.get((days[0], cal, f.lang), ask))
    }

    fn close_editor(&mut self) {
        self.editing = None;
        self.loaded = None;
        self.show(None, None);
    }

    /// Abre este menú o este panel y cierra lo demás que flota.
    fn show(&mut self, menu: Option<Menu>, panel: Option<Panel>) {
        self.menu = menu;
        self.menu_scroll = None;
        self.panel = panel;
        self.list_edit = None;
    }

    /// Cierra lo que flota sobre el planificador; `false` si no había nada.
    pub fn close_top(&mut self) -> bool {
        let open = self.menu.is_some() || self.panel.is_some() || self.list_edit.is_some();
        self.show(None, None);
        open
    }
}

/// Dibuja el planificador sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let mut l = layout(body.w, body.h);
    let mut want = |text: &str, r: Rect| ui.pill_fit(text, r.w);
    let (day, month, seven) = (want(&TODAY, l.today), want(&MONTH, l.view_month), want(&NEXT_7_DAYS, l.view_week));
    l.fit_bar(day, month, seven);
    let today = Date::of(&st.local);

    top_bar(ui, st, &l, body, today);
    calendar(ui, st, &l, body, today);
    let top = Point::new(body.x + l.divider_x, body.y + 50.0);
    ui.c.line(top, Point::new(top.x, body.bottom() - 30.0), Color::white(0.10), 1.0);

    // A la derecha, el editor si hay una tarea abierta (y existe); si no, las listas.
    match st.ui.planner.editing.filter(|id| st.store.todo.task(*id).is_some()) {
        Some(id) => {
            editor(ui, st, &l, body, today, id);
            overlays(ui, st, &l, body, today, id);
        }
        None => {
            if st.ui.planner.editing.is_some() {
                st.ui.planner.close_editor();
            }
            match st.ui.planner.view {
                PlannerView::Month => lists(ui, st, &l, body, today),
                PlannerView::Week => week(ui, st, &l, body, today),
            }
            drag_layer(ui, st, &l, body);
        }
    }
    if st.ui.planner.menu == Some(Menu::View) {
        view_menu(ui, st, &l, body);
    }
}

/// El día elegido con su lista y su campo, y "No date" con los suyos.
fn lists(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let p = &mut st.ui.planner;
    let heading = TextStyle::new(TITLE_SIZE).weight(Weight::Semibold);
    // Con un segundo calendario, el día en él junto al título (D173, D195).
    let title = fmt_heading_as(p.selected, st.settings.shown_as.get(Thing::DayTitle));
    let f = notchi_core::locale::current();
    let selected = p.selected;
    let (first, others) = p.other_days(&f);
    let other = usize::try_from(selected.days() - first.days()).ok().and_then(|i| others.get(i));
    let title = match other {
        Some(o) => format!("{title} · {}", f.second_date(selected, o)),
        None => title,
    };
    ui.c.text(&title, at(l.day_title), &heading);
    let todo = &st.store.todo;
    let full = st.ui.todo.is_full(st.store_rev, todo);
    let key = ListKey::new(st.store_rev, today, st.settings.todo.order, &p.filter);
    let shown = p.selected;
    let entries = p.day.get((key.clone(), shown), || key.rows(todo.day_view(shown, today)));
    let how = &st.settings.shown_as;
    let look = |r: Rect| (at(r), ROW_H, ROW_SIZE);
    let (scroll, rows) = (&mut p.day_scroll, look(l.day_rows));
    let day = list(ui, "planner.day", (todo, entries), rows, scroll, (today, shown, how), &mut st.cmds);
    if entries.is_empty() {
        let empty = TextStyle::new(SECTION_SIZE).color(palette::TEXT_DIM).center();
        let text = if p.filter.is_on() { NOTHING_FILTERED } else { NOTHING_ON_DAY };
        ui.c.text(&text, at(l.day_rows), &empty);
    }
    let w = weekday_name(p.selected);
    let placeholder = notchi_core::tf!("Add on {w}…", w);
    let max = st.settings.limits.get(Limit::Title);
    let added = |ui: &mut Ui, key: &str, r: Rect, buf: &mut String, hint: &str| {
        let field = ui.text_field(wid(key), r, buf, hint, max);
        // Con las que caben ya abiertas, el campo conserva lo escrito (D72).
        (field.submitted && !full).then(|| std::mem::take(buf))
    };
    if let Some(title) = added(ui, "planner.day.add", at(l.day_add), &mut p.day_buf, &placeholder) {
        let (date, filter) = (Some(p.selected), p.filter.clone());
        st.cmds.push(Command::Todo(TodoCmd::Add { title, date, filter }));
    }

    let section = TextStyle::new(SECTION_SIZE).weight(Weight::Semibold).color(palette::TEXT_DIM);
    ui.c.text(&NO_DATE, at(l.nodate_title), &section);
    let entries = p.nodate.get(key.clone(), || key.rows(todo.no_date_view()));
    let (scroll, rows) = (&mut p.nodate_scroll, look(l.nodate_rows));
    let nodate = list(
        ui,
        "planner.nodate",
        (todo, entries),
        rows,
        scroll,
        (today, today, how),
        &mut st.cmds,
    );
    if let Some(title) = added(ui, "planner.nodate.add", at(l.nodate_add), &mut p.nodate_buf, &ADD_NO_DATE) {
        let filter = p.filter.clone();
        st.cmds.push(Command::Todo(TodoCmd::Add { title, date: None, filter }));
    }
    // Mientras se arrastra, soltar sobre un título no abre el editor (D74).
    if p.drag.is_none() {
        if let Some(id) = day.opened.or(nodate.opened) {
            p.editing = Some(id);
        }
        p.drag = day.drag.or(nodate.drag);
    }
}

/// El editor de la tarea `id` (spec 6.2): título, día, hora, avisos, lista,
/// prioridad, repetición, nota y etiquetas, que se
/// aplican al momento (el guardado lleva el debounce de 500 ms), y Delete y
/// Done; "‹ Back" vuelve a las listas (D65).
fn editor(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, id: u64) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let e = &l.editor;
    let p = &mut st.ui.planner;
    let Some(task) = st.store.todo.task(id) else {
        return;
    };
    if p.loaded != Some(id) {
        p.title_buf = task.title.clone();
        p.note_buf = task.note.clone();
        p.tags_buf = task.tags.join(", ");
        p.loaded = Some(id);
    }
    let edit = |c: TodoCmd| Command::Todo(c);
    let label = TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM);
    let value = TextStyle::new(VALUE_SIZE);

    if ui
        .pill(
            wid("planner.edit.back"),
            at(e.back),
            &BACK,
            Some(Icon::ChevronLeft),
            PillStyle::Utility,
        )
        .clicked
    {
        p.close_editor();
        return;
    }

    let title = ui.text_field(
        wid("planner.edit.title"),
        at(e.title),
        &mut p.title_buf,
        &TITLE_PLACEHOLDER,
        st.settings.limits.get(Limit::Title),
    );
    if title.changed {
        st.cmds.push(edit(TodoCmd::SetTitle(id, p.title_buf.clone())));
    }

    // El día: el que tiene o "No date"; un clic en el calendario lo cambia.
    ui.c.text(&DAY, at(e.day_label), &label);
    let day = task.date.map_or_else(
        || NO_DATE.to_string(),
        |d| fmt_day_as(d, today, st.settings.shown_as.get(Thing::EditorDate)),
    );
    ui.c.text(&day, at(e.day_value), &value);
    if task.date.is_some()
        && ui
            .pill(wid("planner.edit.nodate"), at(e.no_date), &NO_DATE, None, PillStyle::Utility)
            .clicked
    {
        st.cmds.push(edit(TodoCmd::SetDate(id, None)));
    }
    let hint = if p.picks_end(task) { HINT_UNTIL } else { HINT };
    ui.c.text(&hint, at(e.hint), &TextStyle::new(HINT_SIZE).color(palette::TEXT_DIM));

    // La hora: − y + a cuartos de hora, × la quita.
    ui.c.text(&TIME, at(e.time_label), &label);
    let start = default_time(&st.local, task.date);
    if arrow(ui, wid("planner.edit.minus"), at(e.minus), Icon::Minus) {
        st.cmds.push(edit(TodoCmd::SetTime(id, Some(step_time(task.time, -1, start)))));
    }
    let time = task.time.map_or_else(|| NO_TIME.to_string(), fmt_time);
    ui.c.text(&time, at(e.time_value), &value.center());
    if arrow(ui, wid("planner.edit.plus"), at(e.plus), Icon::Plus) {
        st.cmds.push(edit(TodoCmd::SetTime(id, Some(step_time(task.time, 1, start)))));
    }
    if task.time.is_some() && arrow(ui, wid("planner.edit.clear"), at(e.clear), Icon::Close) {
        st.cmds.push(edit(TodoCmd::SetTime(id, None)));
    }
    // Sus avisos, si tiene cuándo; atenuados si salen los de Configuración o
    // si están apagados allí.
    if let Some(moment) = task.moment() {
        let todo = &st.settings.todo;
        let lead_text = |lead| lead_text(moment, lead, st.settings.shown_as.get(Thing::TaskLead));
        let text = match task.leads.as_deref() {
            None => lead_text(todo.lead_minutes()),
            Some([]) => NO_ALERTS.to_string(),
            Some([lead]) => lead_text(*lead),
            Some(leads) => notchi_core::tn!("{n} alert", "{n} alerts", leads.len()),
        };
        let own = task.leads.is_some() && todo.alerts;
        let color = if own { palette::TEXT } else { palette::TEXT_DIM };
        if chip(
            ui,
            wid("planner.edit.alerts"),
            at(e.alerts),
            Some((Some(Icon::Bell), color)),
            &text,
            color,
        ) {
            p.show(Some(Menu::Alerts), None);
        }
    }

    // La lista, la prioridad y la repetición, con sus menús (D72).
    ui.c.text(&LIST, at(e.list_label), &label);
    let list = st.store.todo.list(task.list);
    let dot = Some((None, list.color.color()));
    if chip(ui, wid("planner.edit.list"), at(e.list_value), dot, &list.name, palette::TEXT) {
        p.show(Some(Menu::List), None);
    }
    let (text, color) = match task.priority {
        Priority::None => (PRIORITY.to_string(), palette::TEXT_DIM),
        p => (format!("{} {}", p.mark(), p.label()), palette::TEXT),
    };
    if chip(ui, wid("planner.edit.priority"), at(e.priority), None, &text, color) {
        p.show(Some(Menu::Priority), None);
    }
    ui.c.text(&REPEAT, at(e.repeat_label), &label);
    // Una a medida se cuenta entera, hasta el borde.
    let (repeat_r, text) = if task.repeat == Repeat::Custom {
        let wide = Rect::new(e.repeat_value.x, e.repeat_value.y, e.note.w, e.repeat_value.h);
        (wide, Cow::Owned(task.custom.summary()))
    } else {
        (e.repeat_value, Cow::Borrowed(task.repeat.label()))
    };
    if chip(ui, wid("planner.edit.repeat"), at(repeat_r), None, &text, palette::TEXT) {
        p.show(Some(Menu::Repeat), None);
    }

    ui.c.text(&NOTE, at(e.note_label), &label);
    let note = ui.text_field(
        wid("planner.edit.note"),
        at(e.note),
        &mut p.note_buf,
        &NOTE_PLACEHOLDER,
        st.settings.limits.get(Limit::Note),
    );
    if note.changed {
        st.cmds.push(edit(TodoCmd::SetNote(id, p.note_buf.clone())));
    }

    ui.c.text(&TAGS, at(e.tags_label), &label);
    let tags = ui.text_field(
        wid("planner.edit.tags"),
        at(e.tags),
        &mut p.tags_buf,
        &TAGS_PLACEHOLDER,
        TAGS_MAX * (MAX_TAG + 2),
    );
    if tags.changed {
        st.cmds.push(edit(TodoCmd::SetTags(id, p.tags_buf.clone())));
    }

    let delete = PillStyle::UtilityAccent(palette::RED);
    if ui.pill(wid("planner.edit.delete"), at(e.delete), &DELETE, None, delete).clicked {
        st.cmds.push(edit(TodoCmd::Delete(id)));
        p.close_editor();
        return;
    }
    let color = st.store.todo.list(task.list).color.color();
    let label = if task.done { REOPEN } else { DONE };
    if ui
        .pill(wid("planner.edit.done"), at(e.done), &label, None, PillStyle::Primary(color))
        .clicked
    {
        // Una hecha se reabre; una abierta (o la siguiente de una repetida) se marca.
        let c = if task.done {
            TodoCmd::Uncheck(id, today)
        } else {
            TodoCmd::Check(id)
        };
        st.cmds.push(edit(c));
        p.close_editor();
    }
}

/// Una opción de un menú.
struct MenuItem<'a> {
    text: Cow<'a, str>,
    /// El color de su punto, si lo lleva.
    dot: Option<Color>,
    /// Si lleva la marca de elegida.
    on: bool,
    kind: ItemKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    Choice,
    /// Ahora no se puede elegir.
    Off,
    /// El título de las que siguen.
    Header,
}

fn item<'a>(text: impl Into<Cow<'a, str>>, on: bool) -> MenuItem<'a> {
    MenuItem {
        text: text.into(),
        dot: None,
        on,
        kind: ItemKind::Choice,
    }
}

impl MenuItem<'_> {
    fn enabled(mut self, on: bool) -> Self {
        if !on {
            self.kind = ItemKind::Off;
        }
        self
    }

    fn header(mut self) -> Self {
        self.kind = ItemKind::Header;
        self
    }
}

/// Un selector del editor: fondo de campo, un icono (o el punto de su lista)
/// si lo hay y su texto. Devuelve si se pulsó.
fn chip(ui: &mut Ui, id: WidgetId, r: Rect, icon: Option<(Option<Icon>, Color)>, text: &str, color: Color) -> bool {
    let resp = ui.button(id, r);
    let bg = if resp.hovered { palette::SURFACE_HOVER } else { palette::SURFACE };
    ui.c.fill_rrect(r, CHIP_RADIUS, bg);
    let mut x = r.x + 10.0;
    match icon {
        Some((None, c)) => {
            ui.c.fill_circle(Point::new(x + 4.0, r.center().y), 4.0, c);
            x += 14.0;
        }
        Some((Some(icon), c)) => {
            ui.c.icon(icon, Rect::new(x - 1.0, r.center().y - 6.0, 12.0, 12.0), c);
            x += 16.0;
        }
        None => {}
    }
    let tr = Rect::new(x, r.y, (r.right() - x - 8.0).max(0.0), r.h);
    // Con punto, el nombre de una lista.
    let own = matches!(icon, Some((None, _)));
    ui.c.text(text, tr, &TextStyle::new(CHIP_SIZE).color(color).user_if(own));
    resp.clicked
}

/// Dibuja un menú y devuelve la opción que se pulsó. Las `scrolling`
/// primeras que no caben se desplazan con la rueda, con la `at` a la vista
/// al abrir; las demás se quedan abajo, siempre a la vista (D187). `room`:
/// el alto de cuerpo con que cuentan.
#[allow(clippy::too_many_arguments)]
fn menu(
    ui: &mut Ui,
    body: Rect,
    anchor: Rect,
    items: &[MenuItem],
    (scrolling, at): (usize, usize),
    room: f32,
    scroll: &mut Option<usize>,
) -> Option<usize> {
    let abs = |r: Rect| r.offset(body.x, body.y);
    let fixed = items.len() - scrolling;
    let shown = if scrolling > 0 { menu_visible(scrolling, fixed, room) } else { 0 };
    let m = menu_rect(anchor, shown + fixed, body.h);
    let panel = abs(m);
    let mut first = 0;
    if shown < scrolling {
        first = scroll.unwrap_or_else(|| menu_scroll_to(at, scrolling, shown));
        kit::wheel_rows(ui, panel, &mut first, scrolling - shown);
        *scroll = Some(first);
    }
    floating(ui, panel.inset(-4.0, -4.0));
    let mut picked = None;
    for row in 0..shown + fixed {
        let i = if row < shown { first + row } else { scrolling + row - shown };
        let it = &items[i];
        let r = abs(menu_item(m, row));
        let choice = it.kind == ItemKind::Choice;
        let resp = ui.button(wid_n("planner.menu.item", i as u64), r);
        if resp.hovered && choice {
            ui.c.fill_rrect(r, 6.0, Color::white(0.08));
        }
        let mut x = r.x + 10.0;
        if let Some(c) = it.dot {
            ui.c.fill_circle(Point::new(x + 4.0, r.center().y), 4.0, c);
            x += 14.0;
        }
        let mut right = r.right() - 8.0;
        if it.on {
            right -= 14.0;
            ui.c.icon(Icon::Check, Rect::new(right, r.center().y - 6.0, 12.0, 12.0), palette::TEXT);
        }
        let style = match it.kind {
            ItemKind::Choice => TextStyle::new(CHIP_SIZE).color(palette::TEXT),
            ItemKind::Off => TextStyle::new(CHIP_SIZE).color(palette::DISABLED),
            ItemKind::Header => TextStyle::new(LABEL_SIZE).weight(Weight::Semibold).color(palette::TEXT_DIM),
        };
        // Los nombres de las listas y las etiquetas son del usuario.
        let own = it.dot.is_some() || it.text.starts_with('#');
        ui.c.text(&it.text, Rect::new(x, r.y, (right - x).max(0.0), r.h), &style.user_if(own));
        if resp.clicked && choice {
            picked = Some(i);
        }
    }
    if shown < scrolling {
        // Dónde está lo que se ve entre todas.
        let track = abs(menu_item(m, 0));
        let h = shown as f32 * track.h;
        let part = |n: usize| h * n as f32 / scrolling as f32;
        let bar = Rect::new(panel.right() - 1.0, track.y + part(first), 2.0, part(shown));
        ui.c.fill_rrect(bar, 1.0, Color::white(0.25));
    }
    picked
}

/// El fondo de lo que flota sobre el planificador.
fn floating(ui: &mut Ui, r: Rect) {
    ui.c.fill_rrect(r, MENU_RADIUS, MENU_BG);
    ui.c.stroke_rrect(r, MENU_RADIUS, Color::white(0.12), 1.0);
}

/// Un botón pequeño de icono; devuelve si se pulsó.
fn arrow(ui: &mut Ui, id: WidgetId, r: Rect, icon: Icon) -> bool {
    ui.icon_button(id, r, icon, palette::TEXT_DIM, ARROW_ICON).clicked
}

/// `− texto +` en `r`: cuánto se pidió con los botones y con la rueda.
fn stepper(ui: &mut Ui, key: &str, r: Rect, text: &str) -> (i32, i32) {
    let side = |x: f32| Rect::new(x, r.y, r.h, r.h);
    let mut clicks = 0;
    if arrow(ui, wid_n(key, 0), side(r.x), Icon::Minus) {
        clicks -= 1;
    }
    if arrow(ui, wid_n(key, 1), side(r.right() - r.h), Icon::Plus) {
        clicks += 1;
    }
    let value = Rect::new(r.x + r.h, r.y, (r.w - 2.0 * r.h).max(0.0), r.h);
    ui.c.text(text, value, &TextStyle::new(CHIP_SIZE).center());
    let wheel = ui.wheel_in(r);
    (clicks, (wheel > 0.0) as i32 - (wheel < 0.0) as i32)
}

/// Una fila de tres pastillas, con la `on` elegida. Devuelve la que se pulsó.
/// Iguales, o cada una según su rótulo si alguno no cabe.
fn three(ui: &mut Ui, key: &str, row: Rect, texts: &[Text; 3], on: usize) -> Option<usize> {
    const GAP: f32 = 4.0;
    let widths = notchi_core::fit::split(row.w - 2.0 * GAP, texts.map(|t| ui.pill_min(&t)));
    let mut x = row.x;
    let rects = widths.map(|w| {
        let r = Rect::new(x, row.y, w, row.h);
        x += w + GAP;
        r
    });
    (0..3).fold(None, |picked, i| {
        let style = kit::choice(i == on);
        let resp = ui.pill(wid_n(key, i as u64), rects[i], &texts[i], None, style);
        resp.clicked.then_some(i).or(picked)
    })
}

impl PlannerUi {
    /// Si un clic en el calendario dice hasta cuándo se repite `task` en vez
    /// de moverla.
    fn picks_end(&self, task: &Task) -> bool {
        self.panel == Some(Panel::Repeat) && matches!(task.custom.end, End::Until(_))
    }
}

/// La repetición a medida (D188): cada cuánto, qué días de la semana y hasta
/// cuándo. Todo se aplica al momento.
fn repeat_panel(ui: &mut Ui, p: &mut PlannerUi, task: &Task, panel: Rect, today: Date, cmds: &mut Vec<Command>) {
    let f = notchi_core::locale::current();
    let date = task.date.unwrap_or(today);
    let row = |i: usize| panel_row(panel, i);
    let mut c = task.custom;

    let r = row(0);
    ui.c.text(&EVERY, r, &TextStyle::new(CHIP_SIZE).color(palette::TEXT_DIM));
    let (clicks, wheel) = stepper(
        ui,
        "planner.repeat.every",
        Rect::new(r.right() - 104.0, r.y, 104.0, r.h),
        &f.int(c.every.into()),
    );
    c.every = (i32::from(c.every) + clicks + wheel).clamp(1, EVERY_MAX.into()) as u16;
    if let Some(i) = three(ui, "planner.repeat.unit", row(1), &UNITS, c.unit as usize) {
        c.unit = Unit::ALL[i];
    }
    match c.unit {
        Unit::Week => {
            // Sin días elegidos, el de la tarea antes de moverla.
            let own = task.series_day().unwrap_or(date);
            let days = if c.days == 0 { 1 << own.weekday() } else { c.days };
            for (i, wd) in f.week_order().into_iter().enumerate() {
                let on = days >> wd & 1 == 1;
                let style = kit::choice(on);
                let text = &f.days_min[wd as usize];
                let resp = ui.pill(wid_n("planner.repeat.day", wd.into()), part(row(2), i, 7), text, None, style);
                // El último no se quita: sin ninguno no se repetiría.
                if resp.clicked && days ^ (1 << wd) != 0 {
                    c.days = days ^ (1 << wd);
                }
            }
        }
        Unit::Month => {
            let n = task.repeat_day.unwrap_or(date.day);
            let text = notchi_core::tf!("On day {n}", n);
            ui.c.text(&text, row(2), &TextStyle::new(CHIP_SIZE).color(palette::TEXT_DIM));
        }
        Unit::Day => {}
    }
    let rule = task.rule();
    let on = match c.end {
        End::Never => 0,
        End::Until(_) => 1,
        End::Left(_) => 2,
    };
    if let Some(i) = three(ui, "planner.repeat.end", row(3), &ENDS, on).filter(|i| *i != on) {
        c.end = match i {
            0 => End::Never,
            1 => End::Until(rule.map_or(date, |r| r.nth_after(date, 4))),
            _ => End::Left(5),
        };
    }
    let r = row(4);
    let value = Rect::new(r.x, r.y, r.w - 68.0, r.h);
    match &mut c.end {
        End::Never => {}
        End::Until(last) => {
            // De una vez en una; el calendario pone cualquier día.
            let text = f.date(&f.day_month_year(), *last);
            let (clicks, wheel) = stepper(ui, "planner.repeat.until", value, &text);
            if let Some(rule) = rule {
                *last = match clicks + wheel {
                    0 => *last,
                    n if n > 0 => rule.next_after(*last),
                    _ => rule.prev_before(*last).max(date),
                };
            }
        }
        End::Left(n) => {
            let text = notchi_core::tn!("{n} time", "{n} times", *n);
            let (clicks, wheel) = stepper(ui, "planner.repeat.times", value, &text);
            *n = (i32::from(*n) + clicks + wheel).clamp(1, TIMES_MAX.into()) as u16;
        }
    }
    if c != task.custom {
        cmds.push(Command::Todo(TodoCmd::SetCustom(task.id, c)));
    }
    let done = Rect::new(r.right() - 60.0, r.y, 60.0, r.h);
    if ui
        .pill(wid("planner.repeat.done"), done, &LIST_DONE, None, PillStyle::Neutral)
        .clicked
    {
        p.panel = None;
    }
}

/// "Otra antelación" (D188): cuánto y de qué unidad, y "Añadir".
fn lead_panel(ui: &mut Ui, p: &mut PlannerUi, task: &Task, panel: Rect, (mut n, mut unit): (u32, usize), cmds: &mut Vec<Command>) {
    let r = panel_row(panel, 0);
    let (size, _, step) = LEAD_STEPS[unit];
    let value = Rect::new(r.x, r.y, r.w - 68.0, r.h);
    let (clicks, wheel) = stepper(ui, "planner.lead.value", value, &lead_label(n * size));
    n = n.saturating_add_signed(clicks * step as i32 + wheel).clamp(1, LEAD_MAX / size);
    if let Some(i) = three(ui, "planner.lead.unit", panel_row(panel, 1), &LEAD_UNITS, unit).filter(|i| *i != unit) {
        (n, unit) = (LEAD_STEPS[i].1, i);
    }
    p.panel = Some(Panel::Lead(n, unit));
    let add = Rect::new(r.right() - 64.0, r.y, 64.0, r.h);
    if ui.pill(wid("planner.lead.add"), add, &ADD, None, PillStyle::Neutral).clicked {
        let mut leads = task.leads.clone().unwrap_or_default();
        leads.push(n * LEAD_STEPS[unit].0);
        cmds.push(Command::Todo(TodoCmd::SetLeads(task.id, Some(leads))));
        p.panel = None;
    }
}

/// Lo que va encima de todo con el editor abierto (D72): un menú, un panel o
/// el editor de lista. Se dibuja al final para quedar
/// encima y registra antes un fondo que se traga los clics de debajo.
fn overlays(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, id: u64) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let todo = &st.store.todo;
    let p = &mut st.ui.planner;
    let Some(task) = todo.task(id) else {
        return;
    };
    let e = &l.editor;
    let right = l.w - 24.0;
    if let Some(which) = p.menu.filter(|m| *m != Menu::View) {
        // Un clic fuera de las opciones cierra el menú.
        if ui.interact(wid("planner.menu.backdrop"), body, CursorKind::Arrow).clicked {
            p.menu = None;
            return;
        }
        let mut scrolling = (0, 0);
        // Las antelaciones del menú de avisos, con las propias de la tarea.
        let own = task.leads.as_deref().unwrap_or_default();
        let mut leads: Vec<u32> = LEADS.iter().chain(own).copied().collect();
        leads.sort_unstable();
        leads.dedup();
        let (anchor, items): (Rect, Vec<MenuItem>) = match which {
            Menu::List => {
                let mut items: Vec<MenuItem> = todo
                    .lists
                    .iter()
                    .map(|list| MenuItem {
                        dot: Some(list.color.color()),
                        ..item(&list.name, false)
                    })
                    .collect();
                let mine = todo.lists.iter().position(|x| x.id == task.list).unwrap_or(0);
                scrolling = (items.len(), mine);
                items.push(item(NEW_LIST_ITEM.get(), false).enabled(todo.lists.len() < st.settings.limits.get(Limit::Lists)));
                items.push(item(RENAME.get(), false));
                items.push(item(DELETE.get(), false).enabled(todo.can_delete_list(task.list)));
                (e.list_value, items)
            }
            Menu::Repeat => (
                e.repeat_value,
                Repeat::ALL.iter().map(|r| item(r.label(), *r == task.repeat)).collect(),
            ),
            Menu::Alerts => {
                let room = own.len() < LEADS_MAX;
                let mut items = vec![
                    item(USUAL_ALERT.get(), task.leads.is_none()),
                    item(NO_ALERTS.get(), task.leads.as_ref().is_some_and(Vec::is_empty)),
                ];
                items.extend(leads.iter().map(|lead| {
                    let on = own.contains(lead);
                    item(lead_label(*lead), on).enabled(on || room)
                }));
                scrolling = (items.len(), 0);
                items.push(item(OTHER_LEAD.get(), false).enabled(room));
                (widened(e.alerts, MENU_MIN_W, right), items)
            }
            Menu::Priority | Menu::View => (
                widened(e.priority, 130.0, right),
                Priority::ALL.iter().map(|p| item(p.label(), *p == task.priority)).collect(),
            ),
        };
        let Some(i) = menu(ui, body, anchor, &items, scrolling, body.h, &mut p.menu_scroll) else {
            return;
        };
        // El de avisos sigue abierto: se eligen varios.
        if which != Menu::Alerts {
            p.menu = None;
        }
        match which {
            Menu::Repeat => {
                if task.repeat != Repeat::ALL[i] {
                    st.cmds.push(Command::Todo(TodoCmd::SetRepeat(id, Repeat::ALL[i])));
                }
                if Repeat::ALL[i] == Repeat::Custom {
                    p.show(None, Some(Panel::Repeat));
                }
            }
            Menu::Priority | Menu::View => st.cmds.push(Command::Todo(TodoCmd::SetPriority(id, Priority::ALL[i]))),
            Menu::Alerts if i == items.len() - 1 => p.show(None, Some(Panel::Lead(LEAD_STEPS[0].1, 0))),
            Menu::Alerts => {
                let new = match i {
                    0 => None,
                    1 => Some(Vec::new()),
                    _ => {
                        let lead = leads[i - 2];
                        let mut new: Vec<u32> = own.iter().copied().filter(|l| *l != lead).collect();
                        if new.len() == own.len() {
                            new.push(lead);
                        }
                        Some(new)
                    }
                };
                st.cmds.push(Command::Todo(TodoCmd::SetLeads(id, new)));
            }
            Menu::List => {
                let n = todo.lists.len();
                if i < n {
                    st.cmds.push(Command::Todo(TodoCmd::SetList(id, todo.lists[i].id)));
                } else if i == n {
                    st.cmds.push(Command::Todo(TodoCmd::AddList {
                        for_task: id,
                        name: NEW_LIST.to_string(),
                    }));
                } else if i == n + 1 {
                    p.list_edit = Some(task.list);
                    p.list_name_buf = todo.list(task.list).name.clone();
                } else {
                    st.cmds.push(Command::Todo(TodoCmd::DeleteList(task.list)));
                }
            }
        }
        return;
    }

    if let Some(open) = p.panel {
        let (anchor, rows) = match open {
            Panel::Repeat => (e.repeat_value, PANEL_ROWS),
            Panel::Lead(..) => (widened(e.alerts, LEAD_PANEL_W, right), 2),
        };
        // Quitada la repetición o la hora por otro lado, sobra.
        let stale = match open {
            Panel::Repeat => task.repeat != Repeat::Custom,
            Panel::Lead(..) => task.moment().is_none(),
        };
        if stale {
            p.panel = None;
            return;
        }
        let panel = at(panel_rect(anchor, right, rows, body.h));
        // Se traga los clics para que no lleguen a lo de debajo.
        ui.interact(wid("planner.panel"), panel, CursorKind::Arrow);
        floating(ui, panel);
        match open {
            Panel::Repeat => repeat_panel(ui, p, task, panel, today, &mut st.cmds),
            Panel::Lead(n, unit) => lead_panel(ui, p, task, panel, (n, unit), &mut st.cmds),
        }
        return;
    }

    let Some(lid) = p.list_edit else {
        return;
    };
    let Some(list) = todo.lists.iter().find(|list| list.id == lid) else {
        p.list_edit = None;
        return;
    };
    let le = list_editor(l.editor.list_value, l.w - 24.0, body.h);
    let panel = at(le.panel);
    // El panel se traga los clics para que no lleguen a la nota de debajo.
    ui.interact(wid("planner.listedit.panel"), panel, CursorKind::Arrow);
    floating(ui, panel);
    let name = ui.text_field(
        wid("planner.listedit.name"),
        at(le.name),
        &mut p.list_name_buf,
        &NEW_LIST,
        MAX_LIST_NAME,
    );
    if name.changed {
        st.cmds.push(Command::Todo(TodoCmd::RenameList(lid, p.list_name_buf.clone())));
    }
    let mut close = name.submitted;
    for (i, color) in ListColor::ALL.iter().enumerate() {
        let r = at(le.swatches[i]);
        if ui.button(wid_n("planner.listedit.color", i as u64), r).clicked {
            st.cmds.push(Command::Todo(TodoCmd::RecolorList(lid, *color)));
        }
        ui.c.fill_circle(r.center(), r.w / 2.0 - 1.0, color.color());
        if *color == list.color {
            ui.c.stroke_circle(r.center(), r.w / 2.0 + 2.0, Color::white(0.9), 1.5);
        }
    }
    if todo.can_delete_list(lid)
        && ui
            .pill(
                wid("planner.listedit.delete"),
                at(le.delete),
                &DELETE,
                None,
                PillStyle::UtilityAccent(palette::RED),
            )
            .clicked
    {
        st.cmds.push(Command::Todo(TodoCmd::DeleteList(lid)));
        close = true;
    }
    let done = PillStyle::Primary(list.color.color());
    if ui.pill(wid("planner.listedit.done"), at(le.done), &LIST_DONE, None, done).clicked {
        close = true;
    }
    if close {
        p.list_edit = None;
        ui.blur();
    }
}

/// Lo que dice el botón del filtro cuando hay uno puesto.
fn filter_label(f: &Filter) -> String {
    let priority = match f.priority {
        Priority::None => None,
        Priority::High => Some(Priority::High.label().to_string()),
        p => Some(at_least(p)),
    };
    let tag = f.tag.as_ref().map(|t| format!("#{t}"));
    priority.into_iter().chain(tag).collect::<Vec<_>>().join(" · ")
}

/// "Media o más".
fn at_least(p: Priority) -> String {
    notchi_core::tf!("{priority} or higher", priority = p.label())
}

/// El menú del filtro y el orden (D188). Sigue abierto al elegir, para
/// combinar; se cierra con un clic fuera o con Escape.
fn view_menu(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect) {
    if ui.interact(wid("planner.menu.backdrop"), body, CursorKind::Arrow).clicked {
        st.ui.planner.menu = None;
        return;
    }
    // De más a menos importante, después de "Cualquiera".
    const LEVELS: [Priority; 4] = [Priority::None, Priority::High, Priority::Medium, Priority::Low];
    let order = st.settings.todo.order;
    let p = &mut st.ui.planner;
    let todo = &st.store.todo;
    let tags = p.tags.get(st.store_rev, || todo.tags().into_iter().map(str::to_string).collect());
    let mut items = vec![item(ORDER.get(), false).header()];
    items.extend(TaskOrder::NAMED.iter().map(|o| item(o.label(), *o == order)));
    items.push(item(PRIORITY.get(), false).header());
    items.extend(LEVELS.iter().map(|x| {
        let text = match x {
            Priority::None => Cow::Borrowed(ANY.get()),
            Priority::High => Cow::Borrowed(x.label()),
            _ => Cow::Owned(at_least(*x)),
        };
        item(text, *x == p.filter.priority)
    }));
    let first_level = 1 + TaskOrder::NAMED.len() + 1;
    let first_tag = first_level + LEVELS.len() + 2;
    if !tags.is_empty() || p.filter.tag.is_some() {
        items.push(item(TAG.get(), false).header());
        items.push(item(ANY.get(), p.filter.tag.is_none()));
        let on = |tag: &str| p.filter.tag.as_ref().is_some_and(|t| t.to_lowercase() == tag.to_lowercase());
        items.extend(tags.iter().map(|tag| item(format!("#{tag}"), on(tag))));
    }
    let anchor = widened(Rect::new(l.filter.x, l.filter.y, 0.0, l.filter.h), MENU_MIN_W, l.w - 24.0);
    let room = body.h - anchor.bottom();
    let Some(i) = menu(ui, body, anchor, &items, (items.len(), 0), room, &mut p.menu_scroll) else {
        return;
    };
    if i < first_level {
        st.cmds.push(Command::Todo(TodoCmd::SetOrder(TaskOrder::NAMED[i - 1])));
        return;
    }
    if i < first_tag - 1 {
        p.filter.priority = LEVELS[i - first_level];
    } else {
        p.filter.tag = i.checked_sub(first_tag).map(|i| tags[i].to_string());
    }
    // Con otras filas, las listas empiezan por arriba.
    (p.day_scroll, p.nodate_scroll, p.agenda_scroll) = (0, 0, 0);
}

/// "Next 7 days" (D73): la columna derecha es una agenda de hoy (con sus
/// atrasadas) a dentro de 6 días, con un encabezado por día y sin los días
/// vacíos; la rueda la desplaza de elemento en elemento.
fn week(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date) {
    let r = l.agenda.offset(body.x, body.y);
    let todo = &st.store.todo;
    let p = &mut st.ui.planner;
    let key = ListKey::new(st.store_rev, today, st.settings.todo.order, &p.filter);
    // Una lista plana: el encabezado de cada día y sus filas.
    let items = p.agenda.get(key.clone(), || {
        let mut days = todo.agenda(today, 7);
        days.iter_mut().for_each(|(_, view)| key.arrange(view));
        // Las filas de los siete días de una vez, y cada una con su día.
        let of: Vec<Date> = days.iter().flat_map(|(d, view)| view.iter().map(|_| *d)).collect();
        let all: Vec<DayEntry> = days.into_iter().flat_map(|(_, view)| view).collect();
        let mut items = Vec::with_capacity(all.len() + 7);
        for (d, row) in of.into_iter().zip(Todo::rows(&all)) {
            if items.last().is_none_or(|(last, _)| *last != d) {
                items.push((d, None));
            }
            items.push((d, Some(row)));
        }
        items
    });
    if items.is_empty() {
        let empty = TextStyle::new(SECTION_SIZE).color(palette::TEXT_DIM).center();
        let text = if p.filter.is_on() { NOTHING_FILTERED } else { NOTHING_THIS_WEEK };
        ui.c.text(&text, r, &empty);
        return;
    }
    let height = |item: &(Date, Option<Row>)| if item.1.is_some() { ROW_H } else { AGENDA_HEADER_H };
    // El desplazamiento más grande deja el último elemento a la vista.
    let mut max_scroll = items.len();
    let mut tail = 0.0;
    while max_scroll > 0 && tail + height(&items[max_scroll - 1]) <= r.h {
        max_scroll -= 1;
        tail += height(&items[max_scroll]);
    }
    kit::wheel_rows(ui, r, &mut p.agenda_scroll, max_scroll);
    let heading = TextStyle::new(SECTION_SIZE).weight(Weight::Semibold).color(palette::TEXT_DIM);
    let mut y = r.y;
    for item in items.iter().skip(p.agenda_scroll) {
        let h = height(item);
        if y + h > r.bottom() + 0.5 {
            break;
        }
        let row = Rect::new(r.x, y, r.w, h);
        match item {
            (d, None) => {
                ui.c.text(&fmt_heading_as(*d, st.settings.shown_as.get(Thing::DayTitle)), row, &heading)
            }
            (d, Some(kept)) => {
                let Some(e) = &todo.at_row(kept) else { continue };
                let resp = entry_row(
                    ui,
                    wid_n("planner.week", d.days() as u64),
                    e,
                    row,
                    (today, &st.settings.shown_as),
                    ROW_SIZE,
                );
                let EntrySource::Task(id) = e.source;
                if resp.toggled {
                    st.cmds.extend(check_cmd(e, *d));
                }
                if p.drag.is_none() {
                    if resp.opened {
                        p.editing = Some(id);
                    }
                    p.drag = drag_start(e, &resp);
                }
            }
        }
        y += h;
    }
}

/// Lo que pasó en una lista este frame: el título que se pulsó y la fila que
/// empezó a arrastrarse.
#[derive(Debug, Default)]
pub struct ListResp {
    pub opened: Option<u64>,
    drag: Option<Drag>,
}

/// La fila de `e` empieza a arrastrarse si el puntero ya se movió bastante
/// con el botón pulsado sobre su título (D74). Solo las abiertas y las
/// atrasadas: una proyectada movería la tarea real y una hecha no cambia
/// nada que se vea (D77).
fn drag_start(e: &DayEntry, resp: &RowResp) -> Option<Drag> {
    if !matches!(e.state, EntryState::Open | EntryState::Overdue(_)) {
        return None;
    }
    let (dx, dy) = resp.drag?;
    let EntrySource::Task(id) = e.source;
    is_drag(dx, dy).then(|| Drag {
        id,
        title: e.title.to_string(),
        color: e.color,
    })
}

/// La fila que se arrastra (D74): resalta el destino bajo el puntero, dibuja
/// la fila fantasma y, al soltar el botón, mueve la tarea a ese día o a "No
/// date". Soltar fuera de un destino solo termina el arrastre.
fn drag_layer(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect) {
    let p = &mut st.ui.planner;
    let Some(drag) = p.drag.as_ref() else {
        return;
    };
    let nodate_visible = p.view == PlannerView::Month && p.editing.is_none();
    let rel = |pt: Point| Point::new(pt.x - body.x, pt.y - body.y);
    if let Some((_, pos)) = ui.input.released {
        if let Some(target) = l.drop_target(rel(pos), nodate_visible) {
            let date = match target {
                DropTarget::Day(i) => Some(month_grid(p.year, p.month, notchi_core::locale::current().first_day)[i]),
                DropTarget::NoDate => None,
            };
            st.cmds.push(Command::Todo(TodoCmd::SetDate(drag.id, date)));
        }
        p.drag = None;
        return;
    }
    // El botón se soltó sin avisar (la captura se perdió): se cancela.
    let Some(m) = ui.input.down.then(|| ui.input.mouse.get()).flatten() else {
        p.drag = None;
        return;
    };
    let color = drag.color.color();
    match l.drop_target(rel(m), nodate_visible) {
        Some(DropTarget::Day(i)) => {
            let cell = l.cell_rect(i).offset(body.x, body.y).inset(2.0, 2.0);
            ui.c.fill_rrect(cell, CELL_RADIUS, color.with_alpha(DROP_ALPHA));
        }
        Some(DropTarget::NoDate) => {
            let zone = l.nodate_zone().offset(body.x, body.y).inset(-4.0, -2.0);
            ui.c.stroke_rrect(zone, CELL_RADIUS, color, 1.0);
        }
        None => {}
    }
    let ghost = Rect::new(m.x - 20.0, m.y - ROW_H / 2.0, GHOST_W, ROW_H);
    ui.c.fill_rrect(ghost, CELL_RADIUS, MENU_BG.mul_alpha(0.9));
    ui.c.icon(
        Icon::Circle,
        Rect::from_center(Point::new(ghost.x + 12.0, ghost.center().y), 14.0, 14.0),
        color,
    );
    let text = Rect::new(ghost.x + 24.0, ghost.y, ghost.w - 30.0, ghost.h);
    ui.c.text(&drag.title, text, &TextStyle::new(ROW_SIZE).user());
    ui.request_anim();
}

/// El mes con ‹ ›, "Today", el filtro y el botón de cerrar (⤡).
fn top_bar(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let p = &mut st.ui.planner;
    let title = TextStyle::new(TITLE_SIZE).weight(Weight::Semibold);
    ui.c.text(
        &fmt_month_as(p.year, p.month, st.settings.shown_as.get(Thing::MonthTitle)),
        at(l.title),
        &title,
    );
    let mut step = 0;
    if arrow(ui, wid("planner.prev"), at(l.prev), Icon::ChevronLeft) {
        step = -1;
    }
    if arrow(ui, wid("planner.next"), at(l.next), Icon::ChevronRight) {
        step = 1;
    }
    if step != 0 {
        (p.year, p.month) = add_months(p.year, p.month, step);
    }
    if ui.pill(wid("planner.today"), at(l.today), &TODAY, None, PillStyle::Neutral).clicked {
        p.select(today);
    }
    // El filtro: lo que está puesto, o "Filter"; sin sitio, solo su icono.
    let on = p.filter.is_on();
    let mut text = if on { filter_label(&p.filter) } else { FILTER.to_string() };
    // "Media o más" que ni encogida cabe se queda en "Media".
    if on && p.filter.tag.is_none() && ui.pill_width(&text, true, true) * notchi_core::fit::LEAST > l.filter.w {
        text = p.filter.priority.label().to_string();
    }
    let wide = l.filter.w >= 80.0;
    let text = if wide { text.as_str() } else { "" };
    let w = ui.pill_width(text, true, true).min(l.filter.w);
    let style = kit::choice(on);
    let r = Rect::new(l.filter.x, l.filter.y, w, l.filter.h);
    // Una etiqueta es del usuario.
    let own = p.filter.tag.is_some();
    if ui
        .pill_with(wid("planner.filter"), at(r), text, Some(Icon::Sliders), style, own)
        .clicked
    {
        p.show(Some(Menu::View), None);
    }
    // El selector de vista: la activa resaltada (D73).
    for (view, rect, text, key) in [
        (PlannerView::Month, l.view_month, MONTH, "planner.view.month"),
        (PlannerView::Week, l.view_week, NEXT_7_DAYS, "planner.view.week"),
    ] {
        let style = kit::choice(p.view == view);
        if ui.pill(wid(key), at(rect), &text, None, style).clicked {
            p.view = view;
            p.agenda_scroll = 0;
        }
    }
    if arrow(ui, wid("planner.close"), at(l.close), Icon::Collapse) {
        st.cmds.push(Command::ClosePlanner);
    }
}

/// La cuadrícula del mes: hoy recuadrado, el elegido relleno, los días de
/// otros meses atenuados y un punto en los días con tareas (D59). Con el
/// editor abierto, un clic en un día se lo pone a la tarea.
fn calendar(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let weekday = TextStyle::new(WEEKDAY_SIZE).color(palette::TEXT_DIM).center();
    // Las iniciales de Windows, desde el primer día de la semana (D173).
    let f = notchi_core::locale::current();
    for (c, wd) in f.week_order().iter().enumerate() {
        let r = Rect::new(l.grid.x + c as f32 * l.cell_w, l.weekdays.y, l.cell_w, l.weekdays.h);
        ui.c.text(&f.days_min[*wd as usize], at(r), &weekday);
    }
    let p = &mut st.ui.planner;
    let days = month_grid(p.year, p.month, f.first_day);
    // El número de cada semana, en el margen (D195).
    for (row, week) in days.chunks(7).enumerate() {
        if let Some(n) = f.week_number_of(week[0]) {
            let first = l.cell_rect(row * 7);
            let r = Rect::new(0.0, first.y, first.x, first.h - DOT_FROM_BOTTOM);
            ui.c.text(&f.int(n as u64), at(r), &weekday);
        }
    }
    let small = TextStyle::new(OTHER_SIZE).color(palette::TEXT_FAINT).end();
    let others: Vec<u8> = p.other_days(&f).1.iter().map(|o| o.day).collect();
    let todo = &st.store.todo;
    // El orden no cambia las marcas.
    let key = ListKey::new(st.store_rev, today, TaskOrder::Time, &p.filter);
    let marks = p
        .marks
        .get((key, days[0]), || todo.marks(days[0], days.len(), today, &p.filter))
        .clone();
    let mut picked = None;
    for (i, (&day, mark)) in days.iter().zip(&marks).enumerate() {
        let r = at(l.cell_rect(i));
        let resp = ui.button(wid_n("planner.cell", i as u64), r);
        let cell = r.inset(2.0, 2.0);
        if day == p.selected {
            ui.c.fill_rrect(cell, CELL_RADIUS, Color::white(0.14));
        } else if resp.hovered {
            ui.c.fill_rrect(cell, CELL_RADIUS, Color::white(0.06));
        }
        if day == today {
            ui.c.stroke_rrect(cell, CELL_RADIUS, Color::white(0.5), 1.0);
        }
        let color = if day.month == p.month { palette::TEXT } else { palette::TEXT_FAINT };
        let number = Rect::new(r.x, r.y, r.w, r.h - DOT_FROM_BOTTOM);
        ui.c.text(
            &f.digits(&day.day.to_string()),
            number,
            &TextStyle::new(DAY_SIZE).color(color).center(),
        );
        if let Some(n) = others.get(i) {
            let corner = Rect::new(r.x, r.y + 3.0, r.w - 6.0, OTHER_SIZE + 3.0);
            ui.c.text(&f.int(*n as u64), corner, &small);
        }
        // El de una tarea abierta; si no, el atenuado de una ocurrencia
        // futura (D69); si no, el apagado de un día con algo hecho.
        let dot = match (mark.dot, mark.ghost) {
            (Some(c), _) => Some(c.color()),
            (None, Some(g)) => Some(g.color().mul_alpha(GHOST_ALPHA)),
            (None, None) if mark.did && day <= today => Some(Color::white(0.35)),
            _ => None,
        };
        if let Some(c) = dot {
            ui.c.fill_circle(Point::new(r.center().x, r.bottom() - DOT_FROM_BOTTOM), DOT / 2.0, c);
        }
        if resp.clicked {
            picked = Some(day);
        }
    }
    // Con "Hasta" en la repetición a medida, un día le pone fin (D188).
    let ending = p.editing.and_then(|id| todo.task(id)).filter(|t| p.picks_end(t));
    if let (Some(day), Some(task)) = (picked, ending) {
        let mut custom = task.custom;
        custom.end = End::Until(day.max(task.date.unwrap_or(today)));
        st.cmds.push(Command::Todo(TodoCmd::SetCustom(task.id, custom)));
        return;
    }
    if let Some(day) = picked {
        p.select(day);
        p.day_scroll = 0;
        // Elegir un día vuelve a la vista Mes, con su lista (D73).
        p.view = PlannerView::Month;
        if let Some(id) = p.editing {
            st.cmds.push(Command::Todo(TodoCmd::SetDate(id, Some(day))));
        }
    }
}

/// Las filas de una lista que caben en `r`, de alto `row_h` y con letra
/// `size`, con la rueda si no caben todas. La usa también la página To-do.
/// `days` es (hoy, el día de la lista), para las fechas y para deshacer lo
/// hecho ese día, y cómo se escribe cada cosa. Devuelve el título que se pulsó y la fila que empieza a
/// arrastrarse.
pub fn list(
    ui: &mut Ui,
    key: &str,
    (todo, entries): (&Todo, &[Row]),
    (r, row_h, size): (Rect, f32, f32),
    scroll: &mut usize,
    days: (Date, Date, &ShownAs),
    cmds: &mut Vec<Command>,
) -> ListResp {
    let (today, day, how) = days;
    let fit = (r.h / row_h).floor().max(0.0) as usize;
    let max_scroll = entries.len().saturating_sub(fit);
    kit::wheel_rows(ui, r, scroll, max_scroll);
    let mut out = ListResp::default();
    let shown = entries.iter().skip(*scroll).take(fit);
    for (i, e) in shown.filter_map(|r| todo.at_row(r)).enumerate() {
        let e = &e;
        let row = Rect::new(r.x, r.y + i as f32 * row_h, r.w, row_h);
        let resp = entry_row(ui, wid(key), e, row, (today, how), size);
        let EntrySource::Task(id) = e.source;
        if resp.toggled {
            cmds.extend(check_cmd(e, day));
        }
        if resp.opened {
            out.opened = Some(id);
        }
        out.drag = out.drag.or(drag_start(e, &resp));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchi_core::settings::Settings;
    use notchi_core::store::Store;

    /// El planificador con `n` listas (`Lista 1`…) y el menú de listas de una
    /// tarea de la lista `of` abierto.
    fn list_menu(n: usize, of: usize, scroll: Option<usize>) -> Vec<crate::gfx::Drawn> {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let mut settings = Settings::default();
        settings.limits.set(Limit::Lists, 30);
        let mut st = AppState::new(settings, Store::default());
        st.store.todo.lists[0].name = "Lista 1".into();
        for i in 2..=n {
            st.store.todo.add_list(&format!("Lista {i}"), ListColor::Coral).unwrap();
        }
        let id = st.store.todo.add("Comprar", None, st.local).unwrap();
        let list = st.store.todo.lists[of].id;
        st.store.todo.set_list(id, list);
        st.ui.planner = PlannerUi::open_at(Date::of(&st.local), st.store.todo.task(id));
        st.ui.planner.menu = Some(Menu::List);
        st.ui.planner.menu_scroll = scroll;
        let (w, h) = (crate::pages::PLANNER_W, crate::pages::PLANNER_H);
        let (drawn, g) = crate::paint_bench::paint(w as i32, h as i32, |ui| {
            ui.c.fill_rect(Rect::new(0.0, 0.0, w, h), Color::black(1.0));
            draw(ui, &mut st, Rect::new(0.0, 0.0, w, h));
        });
        crate::paint_bench::dump(&g, &format!("menu-listas-{n}-{of}"));
        drawn
    }

    /// Las opciones del menú, por el orden en que se pintan.
    fn options(drawn: &[crate::gfx::Drawn]) -> Vec<&str> {
        let from = drawn.iter().rposition(|d| d.text.starts_with("Eliminar")).unwrap();
        let start = drawn[..from]
            .iter()
            .rposition(|d| !d.text.starts_with("Lista") && !d.text.starts_with("Nueva lista") && d.text != "Renombrar")
            .map_or(0, |i| i + 1);
        drawn[start..=from].iter().map(|d| d.text.as_str()).collect()
    }

    #[test]
    fn a_list_menu_that_does_not_fit_shows_the_lists_around_and_its_actions() {
        // Con ocho, todas y sus tres acciones, como siempre.
        let few = list_menu(8, 0, None);
        assert_eq!(options(&few).len(), 11, "{:?}", options(&few));
        for (of, scroll, sees) in [(0, None, "Lista 1"), (29, None, "Lista 30"), (0, Some(99), "Lista 30")] {
            let many = list_menu(30, of, scroll);
            let o = options(&many);
            assert!(o.len() < 33 && o.contains(&sees), "{sees}: {o:?}");
            assert!(o.contains(&"Renombrar"), "{o:?}");
            let bottom = many.iter().map(|d| d.rect.bottom()).fold(0.0, f32::max);
            assert!(bottom <= crate::pages::PLANNER_H, "{bottom}");
        }
    }

    #[test]
    fn only_open_and_overdue_rows_drag() {
        let resp = RowResp {
            toggled: false,
            opened: false,
            drag: Some((20.0, 0.0)),
        };
        let past = Date {
            year: 2026,
            month: 10,
            day: 27,
        };
        for (state, drags) in [
            (EntryState::Open, true),
            (EntryState::Overdue(past), true),
            (EntryState::Done, false),
            (EntryState::Projected, false),
        ] {
            let e = DayEntry {
                source: EntrySource::Task(1),
                place: 0,
                title: "a",
                time: None,
                color: ListColor::Violet,
                state,
                priority: Priority::None,
                tags: &[],
            };
            assert_eq!(drag_start(&e, &resp).is_some(), drags, "{state:?}");
        }
    }

    // ------------------------------------------------ tareas sin corsé (D188)

    /// Pinta el planificador en `w`×`h` con esta entrada y aplica lo que
    /// pide, como la app: los textos y las órdenes.
    fn frame(st: &mut AppState, (w, h): (f32, f32), input: crate::ui::Input, name: &str) -> (Vec<crate::gfx::Drawn>, Vec<Command>) {
        let (drawn, g) = crate::paint_bench::paint_with(w as i32, h as i32, input, |ui| {
            ui.c.fill_rect(Rect::new(0.0, 0.0, w, h), Color::black(1.0));
            draw(ui, st, Rect::new(0.0, 0.0, w, h));
        });
        if !name.is_empty() {
            crate::paint_bench::dump(&g, name);
        }
        let cmds = std::mem::take(&mut st.cmds);
        let today = Date::of(&st.local);
        for c in &cmds {
            let todo = &mut st.store.todo;
            match c {
                Command::Todo(TodoCmd::SetRepeat(id, r)) => todo.set_repeat(*id, *r, today),
                Command::Todo(TodoCmd::SetCustom(id, c)) => todo.set_custom(*id, *c, today),
                Command::Todo(TodoCmd::SetLeads(id, l)) => todo.set_leads(*id, l.clone()),
                Command::Todo(TodoCmd::SetPriority(id, p)) => todo.set_priority(*id, *p),
                Command::Todo(TodoCmd::SetOrder(o)) => {
                    st.settings.todo.order = *o;
                    true
                }
                c => panic!("{c:?}"),
            };
            st.store_rev += 1;
        }
        (drawn, cmds)
    }

    const FULL: (f32, f32) = (crate::pages::PLANNER_W, crate::pages::PLANNER_H);

    /// Un clic en este widget.
    fn click(st: &mut AppState, size: (f32, f32), id: WidgetId) -> Vec<Command> {
        let input = crate::ui::Input {
            clicked: Some((id, crate::ui::MouseButton::Left)),
            ..Default::default()
        };
        frame(st, size, input, "").1
    }

    fn opt(i: u64) -> WidgetId {
        wid_n("planner.menu.item", i)
    }

    /// El planificador con el editor de una tarea de hoy a las 10:00.
    fn editing() -> (AppState, u64) {
        let mut st = AppState::new(Settings::default(), Store::default());
        // Miércoles.
        st.local = notchi_core::datetime::LocalDateTime {
            year: 2026,
            month: 12,
            day: 23,
            hour: 8,
            minute: 0,
            second: 0,
        };
        let today = Date::of(&st.local);
        let id = st.store.todo.add("Regar las plantas", Some(today), st.local).unwrap();
        st.store.todo.set_time(id, Some(600));
        st.ui.planner = PlannerUi::open_at(today, st.store.todo.task(id));
        (st, id)
    }

    fn has(drawn: &[crate::gfx::Drawn], text: &str) -> bool {
        drawn.iter().any(|d| d.text == text)
    }

    #[test]
    fn the_today_button_fits_its_text_in_every_language() {
        use notchi_core::i18n::Lang;
        // El francés es el más largo de los tres ("Aujourd’hui").
        for lang in [Lang::EN, Lang::ES, Lang::from_tag("fr-FR").unwrap()] {
            let _l = notchi_core::i18n::scoped(lang);
            let today = TODAY.get();
            for w in [760.0, 600.0] {
                let (mut st, _) = editing();
                st.ui.planner.close_editor();
                let (drawn, _) = frame(&mut st, (w, 460.0), Default::default(), &format!("hoy-{today}-{w}"));
                // El de la barra; "Hoy" puede salir también en la lista.
                let bar: Vec<_> = drawn.iter().filter(|d| d.rect.y < 40.0).collect();
                let button = bar.iter().find(|d| d.text == today).unwrap();
                assert!(!button.cut, "{w}: {button:?}");
                // Ninguno de los de al lado se le echa encima.
                for d in bar.iter().filter(|d| d.rect.x > button.rect.x) {
                    assert!(d.rect.x >= button.rect.right(), "{w}: {d:?} sobre {button:?}");
                }
                // Y sigue llevando a hoy.
                st.ui.planner.month = 5;
                click(&mut st, (w, 460.0), wid("planner.today"));
                assert_eq!(st.ui.planner.month, 12);
            }
        }
    }

    #[test]
    fn a_custom_repeat_is_made_with_clicks() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        for (size, name) in [(FULL, "rep"), ((760.0, 360.0), "rep-bajo"), ((600.0, 400.0), "rep-estrecho")] {
            let (mut st, id) = editing();
            click(&mut st, size, wid("planner.edit.repeat"));
            assert_eq!(st.ui.planner.menu, Some(Menu::Repeat));
            click(&mut st, size, opt(5));
            assert_eq!((st.ui.planner.menu, st.ui.planner.panel), (None, Some(Panel::Repeat)));
            // Cada dos semanas, también el lunes, siete veces.
            click(&mut st, size, wid_n("planner.repeat.every", 1));
            click(&mut st, size, wid_n("planner.repeat.day", 1));
            click(&mut st, size, wid_n("planner.repeat.end", 2));
            click(&mut st, size, wid_n("planner.repeat.times", 1));
            click(&mut st, size, wid_n("planner.repeat.times", 1));
            let (drawn, _) = frame(&mut st, size, Default::default(), name);
            let text = "Cada 2 semanas · lun, mié · quedan 7 veces";
            assert_eq!(st.store.todo.task(id).unwrap().custom.summary(), text);
            assert!(has(&drawn, text) && has(&drawn, "7 veces") && has(&drawn, "Siempre"));
            // El último día de la semana que queda no se quita.
            click(&mut st, size, wid_n("planner.repeat.day", 1));
            assert_eq!(click(&mut st, size, wid_n("planner.repeat.day", 3)), []);
            // Al mes, el día en que toca.
            click(&mut st, size, wid_n("planner.repeat.unit", 2));
            let (drawn, _) = frame(&mut st, size, Default::default(), "");
            assert!(has(&drawn, "El día 23"));
            click(&mut st, size, wid("planner.repeat.done"));
            assert_eq!(st.ui.planner.panel, None);
        }
    }

    #[test]
    fn the_kept_lists_follow_everything_that_changes_them() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        for view in [PlannerView::Month, PlannerView::Week] {
            let (mut st, first) = editing();
            let today = Date::of(&st.local);
            let todo = &mut st.store.todo;
            todo.set_title(first, "Alfa");
            let beta = todo.add("Beta", Some(today), st.local).unwrap();
            todo.set_priority(beta, Priority::High);
            todo.set_tags(beta, "casa");
            let gamma = todo.add("Gamma", Some(today.add_days(1)), st.local).unwrap();
            todo.add("Delta", None, st.local).unwrap();
            st.ui.planner = PlannerUi::open_at(today, None);
            st.ui.planner.view = view;
            st.store_rev += 1;
            let week = view == PlannerView::Week;
            // Los títulos que se ven a la derecha, en su orden.
            let shown = |st: &mut AppState| -> Vec<String> {
                let names = ["Alfa", "Beta", "Gamma", "Delta"];
                let (drawn, _) = frame(st, FULL, Default::default(), "");
                let title = |t: &str| names.iter().find(|n| t.trim_start_matches("! ").trim_start_matches("!!! ") == **n);
                drawn.iter().filter_map(|d| title(&d.text)).map(|n| n.to_string()).collect()
            };
            let last = if week { "Gamma" } else { "Delta" };
            assert_eq!(shown(&mut st), ["Alfa", "Beta", last]);
            st.settings.todo.order = TaskOrder::Priority;
            assert_eq!(shown(&mut st), ["Beta", "Alfa", last], "el orden");
            st.ui.planner.filter.tag = Some("casa".into());
            assert_eq!(shown(&mut st), ["Beta"], "el filtro");
            st.ui.planner.filter = Filter::default();
            st.store.todo.set_date(gamma, Some(today));
            st.store_rev += 1;
            assert!(shown(&mut st).contains(&"Gamma".to_string()), "una tarea");
            // Al día siguiente todas son atrasadas y siguen en hoy.
            st.local.day += 1;
            if !week {
                st.ui.planner.selected = Date::of(&st.local);
            }
            assert_eq!(shown(&mut st).len(), if week { 3 } else { 4 }, "hoy");
            if !week {
                st.ui.planner.selected = today.add_days(3);
                assert_eq!(shown(&mut st), ["Delta"], "el día elegido");
            }
        }
    }

    #[test]
    fn a_moved_task_shows_the_days_of_its_series() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        for unit in [Unit::Week, Unit::Month] {
            let (mut st, id) = editing();
            let today = Date::of(&st.local);
            let custom = notchi_core::todo::Custom {
                unit,
                ..Default::default()
            };
            st.store.todo.set_custom(id, custom, today);
            // Del miércoles 23 al viernes 25: la serie sigue en miércoles y en 23.
            st.store.todo.set_date(id, Some(today.add_days(2)));
            st.ui.planner.show(None, Some(Panel::Repeat));
            let (drawn, _) = frame(&mut st, FULL, Default::default(), "");
            assert_eq!(has(&drawn, "El día 23"), unit == Unit::Month);
            if unit == Unit::Week {
                assert_eq!(
                    click(&mut st, FULL, wid_n("planner.repeat.day", 3)),
                    [],
                    "es el último: no se quita"
                );
                click(&mut st, FULL, wid_n("planner.repeat.day", 1));
                assert_eq!(st.store.todo.task(id).unwrap().custom.days, 0b000_1010);
            }
        }
    }

    #[test]
    fn a_click_on_the_calendar_ends_the_repeat() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let (mut st, id) = editing();
        let date = st.store.todo.task(id).unwrap().date;
        st.store.todo.set_repeat(id, Repeat::Custom, date.unwrap());
        st.ui.planner.show(None, Some(Panel::Repeat));
        click(&mut st, FULL, wid_n("planner.repeat.end", 1));
        let end = |st: &AppState| st.store.todo.task(id).unwrap().custom.end;
        let day = |y, m, d| Date { year: y, month: m, day: d };
        assert_eq!(end(&st), End::Until(day(2027, 1, 20)), "cuatro veces más");
        click(&mut st, FULL, wid_n("planner.repeat.until", 1));
        assert_eq!(end(&st), End::Until(day(2027, 1, 27)));
        // El mes empieza el lunes 30 de noviembre: la celda 31 es el 31.
        let _ = click(&mut st, FULL, wid_n("planner.cell", 31));
        assert_eq!(end(&st), End::Until(day(2026, 12, 31)));
        assert_eq!(st.store.todo.task(id).unwrap().date, date, "la tarea no se mueve");
        // Antes de la tarea no puede acabar, ni con el calendario ni con −.
        click(&mut st, FULL, wid_n("planner.cell", 3));
        assert_eq!(Some(end(&st)), date.map(End::Until));
        click(&mut st, FULL, wid_n("planner.repeat.until", 0));
        assert_eq!(Some(end(&st)), date.map(End::Until));
        let (drawn, _) = frame(&mut st, FULL, Default::default(), "rep-hasta");
        assert!(has(&drawn, "Pulse un día del calendario para acabar ahí"));
    }

    #[test]
    fn alerts_are_picked_one_by_one() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        for (size, name) in [
            (FULL, "avisos"),
            ((760.0, 360.0), "avisos-bajo"),
            ((600.0, 400.0), "avisos-estrecho"),
        ] {
            let (mut st, id) = editing();
            let leads = |st: &AppState| st.store.todo.task(id).unwrap().leads.clone();
            click(&mut st, size, wid("planner.edit.alerts"));
            // "A la hora" y "1 día antes": el menú sigue abierto.
            click(&mut st, size, opt(2));
            click(&mut st, size, opt(8));
            assert_eq!(leads(&st), Some(vec![0, 1_440]));
            let (drawn, _) = frame(&mut st, size, Default::default(), name);
            assert!(has(&drawn, "2 avisos") && has(&drawn, "1 día antes") && has(&drawn, "Otra antelación…"));
            // Otra: 45 minutos, y 40 con un −.
            click(&mut st, size, opt(9));
            assert_eq!(st.ui.planner.panel, Some(Panel::Lead(45, 0)));
            click(&mut st, size, wid_n("planner.lead.value", 0));
            let (drawn, _) = frame(&mut st, size, Default::default(), &format!("{name}-otra"));
            assert!(has(&drawn, "40 min antes"));
            click(&mut st, size, wid("planner.lead.add"));
            assert_eq!((leads(&st), st.ui.planner.panel), (Some(vec![0, 40, 1_440]), None));
            // La propia sale en el menú y se quita desde él.
            click(&mut st, size, wid("planner.edit.alerts"));
            click(&mut st, size, opt(7));
            assert_eq!(leads(&st), Some(vec![0, 1_440]));
            click(&mut st, size, opt(1));
            assert_eq!(leads(&st), Some(vec![]));
            let (drawn, _) = frame(&mut st, size, Default::default(), "");
            assert!(has(&drawn, "Sin avisos"));
            click(&mut st, size, opt(0));
            assert_eq!(leads(&st), None);
        }
        // Con los que caben, otro no entra.
        let (mut st, id) = editing();
        st.store.todo.set_leads(id, Some((1..=8).map(|n| n * 7).collect()));
        click(&mut st, FULL, wid("planner.edit.alerts"));
        frame(&mut st, FULL, Default::default(), "avisos-ocho");
        assert_eq!(click(&mut st, FULL, opt(2)), []);
        // Sin hora no hay de qué avisar.
        st.ui.planner.show(None, None);
        st.store.todo.set_time(id, None);
        assert_eq!(click(&mut st, FULL, wid("planner.edit.alerts")), []);
        assert_eq!(st.ui.planner.menu, None);
    }

    #[test]
    fn the_filter_menu_filters_and_orders() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        for (size, name) in [
            (FULL, "filtro"),
            ((760.0, 360.0), "filtro-bajo"),
            ((600.0, 400.0), "filtro-estrecho"),
        ] {
            let (mut st, id) = editing();
            let today = Date::of(&st.local);
            let todo = &mut st.store.todo;
            todo.set_tags(id, "casa");
            for (title, priority, tags) in [
                ("Comprar pan", Priority::Medium, "casa, compra"),
                ("Llamar al banco", Priority::High, "banco"),
                ("Leer", Priority::Low, ""),
            ] {
                let id = todo.add(title, Some(today), st.local).unwrap();
                todo.set_priority(id, priority);
                todo.set_tags(id, tags);
            }
            st.ui.planner = PlannerUi::open_at(today, None);
            let titles = |st: &mut AppState, name: &str| {
                let (drawn, _) = frame(st, size, Default::default(), name);
                let all = ["Regar las plantas", "Comprar pan", "Llamar al banco", "Leer"];
                drawn
                    .iter()
                    .filter_map(|d| all.iter().find(|t| **t == d.text))
                    .copied()
                    .collect::<Vec<_>>()
            };
            titles(&mut st, &format!("{name}-antes"));
            click(&mut st, size, wid("planner.filter"));
            assert_eq!(st.ui.planner.menu, Some(Menu::View));
            // Por prioridad.
            click(&mut st, size, opt(2));
            assert_eq!(st.settings.todo.order, TaskOrder::Priority);
            let seen = titles(&mut st, &format!("{name}-menu"));
            let sorted = ["Llamar al banco", "Comprar pan", "Leer", "Regar las plantas"];
            assert!(sorted.starts_with(&seen) && seen.len() >= 3, "{seen:?}");
            // Media o más, y de la casa.
            click(&mut st, size, opt(7));
            assert_eq!(titles(&mut st, ""), ["Llamar al banco", "Comprar pan"]);
            let casa = 11 + st.store.todo.tags().iter().position(|t| *t == "casa").unwrap() as u64;
            st.ui.planner.menu_scroll = Some(99);
            click(&mut st, size, opt(casa));
            assert_eq!(titles(&mut st, ""), ["Comprar pan"]);
            assert!(st.ui.planner.close_top() && !st.ui.planner.close_top());
            assert_eq!(titles(&mut st, name), ["Comprar pan"]);
            // Y sin él, todas.
            st.ui.planner.filter = Filter::default();
            assert!(titles(&mut st, "").len() >= 3);
        }
    }

    #[test]
    fn the_new_rows_of_the_editor_fit_in_every_language() {
        use notchi_core::i18n::{scoped, Lang};
        for name in ["es-ES", "fr-FR", "en-US"] {
            let _l = scoped(Lang::from_tag(name).unwrap());
            let (mut st, id) = editing();
            st.store.todo.set_priority(id, Priority::Medium);
            st.store.todo.set_tags(id, "casa, plantas");
            click(&mut st, FULL, wid("planner.edit.priority"));
            let (drawn, _) = frame(&mut st, FULL, Default::default(), &format!("editor-{name}"));
            for text in [TAGS.get(), PRIORITY.get(), Priority::Medium.label()] {
                for d in drawn.iter().filter(|d| d.text.ends_with(text)) {
                    assert!(!d.cut, "{name}: {text} no cabe");
                }
            }
        }
    }

    #[test]
    fn the_calendar_shows_the_other_day_and_the_week() {
        use notchi_core::locale::{scoped, Overrides, WeekNumber};
        let paint = |o: Overrides, name: &str| {
            let _es = notchi_core::i18n::scoped(Lang::ES);
            let _f = scoped(Formats::es_es().with_overrides(&o));
            let day = Date {
                year: 2026,
                month: 12,
                day: 22,
            };
            let mut st = AppState::new(Settings::default(), Store::default());
            st.ui.planner = PlannerUi::open_at(day, None);
            let (w, h) = (crate::pages::PLANNER_W, crate::pages::PLANNER_H);
            let (drawn, g) = crate::paint_bench::paint(w as i32, h as i32, |ui| {
                ui.c.fill_rect(Rect::new(0.0, 0.0, w, h), Color::black(1.0));
                draw(ui, &mut st, Rect::new(0.0, 0.0, w, h));
            });
            crate::paint_bench::dump(&g, name);
            assert!(drawn.iter().all(|d| !d.cut), "{name}: {drawn:?}");
            let small = drawn.iter().filter(|d| d.rect.h == OTHER_SIZE + 3.0).count();
            (drawn.into_iter().map(|d| d.text).collect::<Vec<_>>(), small)
        };
        let (plain, small) = paint(Overrides::default(), "planificador");
        assert_eq!(small, 0);
        assert!(!plain.iter().any(|t| t.contains("5787") || t == "53"));
        let (both, small) = paint(
            Overrides {
                second_calendar: Some(Calendar::Hebrew),
                week_number: WeekNumber::Iso,
                ..Default::default()
            },
            "planificador-hebreo",
        );
        assert_eq!(small, 42);
        assert!(both.iter().any(|t| t.contains(" · 12 ") && t.contains("5787")), "{both:?}");
        for week in ["49", "52", "53", "1"] {
            assert!(both.iter().any(|t| t == week), "{week}: {both:?}");
        }
    }
}
