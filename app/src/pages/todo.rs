//! La página To-do (spec del planificador, 6.1): el contador de hoy, el
//! campo para apuntar al vuelo y las tareas de hoy y las atrasadas, con
//! check. La fila de una tarea (`entry_row`) la comparte el planificador.

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::planner;
use crate::state::AppState;
use crate::ui::{wid, wid_in, PillStyle, Ui, WidgetId};
use notchi_core::datetime::Date;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::limits::Limit;
use notchi_core::memo::Memo;
use notchi_core::settings::TodoShow;
use notchi_core::shown_as::{ShownAs, Thing};
use notchi_core::todo::{
    arrange, day_count, fmt_due_as, fmt_due_least, fmt_time, parse_quick_add, tags_text, DayEntry, EntrySource, EntryState, Filter,
    Priority, Row, TaskOrder, Todo,
};

// Textos de la interfaz; el inglés es la clave del catálogo (D171).
const ADD_PLACEHOLDER: Text = Text::new("Add a task…");
const NOTHING: Text = Text::new("Nothing for today");
const FULL: Text = Text::ctx("list full", "Full");
const PLANNER: Text = Text::new("Calendar");

/// Contador, campo y filas (dp, relativos al cuerpo de 420×140).
const COUNTER: (f32, f32, f32, f32) = (40.0, 40.0, 64.0, 22.0);
const COUNTER_SIZE: f32 = 11.5;
/// Lo más que crece el contador a costa del campo.
const COUNTER_MORE: f32 = 50.0;
const FIELD: (f32, f32, f32, f32) = (108.0, 40.0, 164.0, 22.0);
const PLANNER_PILL: (f32, f32, f32, f32) = (278.0, 40.0, 102.0, 22.0);
const ROWS: (f32, f32, f32, f32) = (40.0, 66.0, 340.0, 60.0);
const ROW_H: f32 = 20.0;
const ROW_SIZE: f32 = 12.5;
const EMPTY_SIZE: f32 = 12.0;

/// Fila de una tarea: zona del check a la izquierda, ancho de la etiqueta de
/// la derecha (hora o fecha de una atrasada) y su tamaño.
const CHECK_W: f32 = 20.0;
const CHECK_ICON: f32 = 14.0;
const LABEL_W: f32 = 64.0;
const LABEL_SIZE: f32 = 11.0;
/// Con menos sitio tras el título, las etiquetas no se ponen.
const TAGS_MIN_W: f32 = 36.0;
/// Opacidad de una ocurrencia futura de una repetida.
const PROJECTED_ALPHA: f32 = 0.45;

/// Estado transitorio de la página.
#[derive(Debug, Default)]
pub struct TodoUi {
    /// Lo que se está escribiendo en el campo.
    pub add_buf: String,
    /// Primera fila visible.
    pub scroll: usize,
    /// El contador (hechas, total) por (revisión del almacén, hoy) (O25).
    pub counter: Memo<(u64, Date), (usize, usize)>,
    /// Las filas ya filtradas y ordenadas, y si caben más abiertas (O25).
    pub rows: Memo<(ListKey, TodoShow), Vec<Row>>,
    full: Memo<(u64, usize), bool>,
}

impl TodoUi {
    /// Si ya no caben más tareas abiertas. Lo pregunta también el
    /// planificador.
    pub fn is_full(&mut self, rev: u64, todo: &Todo) -> bool {
        *self.full.get((rev, todo.limits.get(Limit::Tasks)), || todo.is_full())
    }
}

/// Lo que decide qué filas salen en una lista y en qué orden, además del día
/// que enseña: con lo mismo no se vuelve a calcular (O25). La revisión del
/// almacén cambia también con los formatos, que deciden la semana.
#[derive(Clone, Debug, PartialEq)]
pub struct ListKey {
    rev: u64,
    today: Date,
    order: TaskOrder,
    filter: Filter,
}

// Las dos sin copiarse en cada vista: medio KB menos de exe.
impl ListKey {
    #[inline(never)]
    pub fn new(rev: u64, today: Date, order: TaskOrder, filter: &Filter) -> ListKey {
        ListKey {
            rev,
            today,
            order,
            filter: filter.clone(),
        }
    }

    /// Deja en `view` lo que se enseña, en su orden.
    pub fn arrange(&self, view: &mut Vec<DayEntry>) {
        arrange(view, &self.filter, self.order);
    }

    /// Las filas de `view` que se enseñan, en su orden.
    #[inline(never)]
    pub fn rows(&self, mut view: Vec<DayEntry>) -> Vec<Row> {
        self.arrange(&mut view);
        Todo::rows(&view)
    }
}

/// Lo que se hizo con una fila este frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowResp {
    /// Clic en el check.
    pub toggled: bool,
    /// Clic en el título.
    pub opened: bool,
    /// Con el botón pulsado sobre el título: cuánto se movió el puntero
    /// (para arrastrar la fila, D74).
    pub drag: Option<(f32, f32)>,
}

/// La fecha de una atrasada o de una próxima; en números si no cabe.
#[inline(never)]
fn due_label(ui: &mut Ui, date: Date, today: Date, how: usize) -> String {
    let label = fmt_due_as(date, today, how);
    if ui.c.measure(&label, &TextStyle::new(LABEL_SIZE), 400.0).0 > LABEL_W {
        return fmt_due_least(date, today, how);
    }
    label
}

/// Una fila de tarea: el check del color de su lista, su prioridad (`!`,
/// `!!` o `!!!`), el título (tachado si está hecha), sus etiquetas si caben,
/// y a la derecha la hora, o la fecha en rojo si está atrasada.
/// `key` separa los ids de los widgets de cada lista.
pub fn entry_row(ui: &mut Ui, key: WidgetId, e: &DayEntry, r: Rect, (today, how): (Date, &ShownAs), size: f32) -> RowResp {
    let EntrySource::Task(id) = e.source;
    let check_r = Rect::new(r.x, r.y, CHECK_W, r.h);
    let title_r = Rect::new(r.x + CHECK_W, r.y, (r.w - CHECK_W - LABEL_W).max(0.0), r.h);
    let label_r = Rect::new(r.right() - LABEL_W, r.y, LABEL_W, r.h);
    let done = e.state == EntryState::Done;
    // Una ocurrencia futura de una repetida: atenuada y sin check (D69).
    let projected = e.state == EntryState::Projected;
    let fade = if projected { PROJECTED_ALPHA } else { 1.0 };

    let title = ui.button(wid_in(key, ".title", id), title_r);
    if title.hovered {
        ui.c.fill_rrect(r, 6.0, Color::white(0.06));
    }
    let check = if projected {
        Default::default()
    } else {
        ui.button(wid_in(key, ".check", id), check_r)
    };
    let color = e.color.color();
    let icon = if done { Icon::CheckCircle } else { Icon::Circle };
    let icon_color = if check.hovered { color } else { color.mul_alpha(0.85 * fade) };
    ui.c.icon(icon, Rect::from_center(check_r.center(), CHECK_ICON, CHECK_ICON), icon_color);

    let text = if done { palette::TEXT_DIM } else { palette::TEXT.mul_alpha(fade) };
    let st = TextStyle::new(size).color(text).user();
    let mut text_r = Rect::new(title_r.x + 2.0, title_r.y, (title_r.w - 4.0).max(0.0), title_r.h);
    if e.priority != Priority::None {
        let high = e.priority == Priority::High && !done;
        let look = how.get(Thing::TaskPriority);
        let color = match e.priority {
            _ if high => palette::RED,
            // Los puntos solo se distinguen por el color.
            Priority::Medium if look == 1 && !done => palette::ORANGE,
            _ => palette::TEXT_DIM,
        };
        let mark = e.priority.shown(look);
        let st = TextStyle::new(size).weight(Weight::Semibold).color(color.mul_alpha(fade));
        ui.c.text(mark, text_r, &st);
        let (w, _) = ui.c.measure(mark, &st, text_r.w);
        text_r = Rect::new(text_r.x + w + 5.0, text_r.y, (text_r.w - w - 5.0).max(0.0), text_r.h);
    }
    ui.c.text(e.title, text_r, &st);
    let tags = how.get(Thing::TaskTags);
    if !e.tags.is_empty() && tags != 2 {
        let (w, _) = ui.c.measure(e.title, &st, text_r.w);
        let r = Rect::new(text_r.x + w + 8.0, text_r.y, text_r.w - w - 8.0, text_r.h);
        if r.w >= TAGS_MIN_W {
            let tags = tags_text(e.tags, tags);
            let st = TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM.mul_alpha(fade)).user();
            ui.c.text(&tags, r, &st);
        }
    }
    if done {
        let (w, _) = ui.c.measure(e.title, &st, text_r.w);
        let y = text_r.center().y;
        ui.c.line(
            Point::new(text_r.x, y),
            Point::new(text_r.x + w.min(text_r.w), y),
            palette::TEXT_DIM,
            1.0,
        );
    }

    let due = how.get(Thing::TaskDue);
    let (label, label_color) = match e.state {
        EntryState::Overdue(d) => (due_label(ui, d, today, due), palette::RED),
        // Una de los próximos días (D181): su día, que cabe en la columna.
        EntryState::Ahead(d) => (due_label(ui, d, today, due), palette::TEXT_DIM),
        _ => (e.time.map(fmt_time).unwrap_or_default(), palette::TEXT_DIM.mul_alpha(fade)),
    };
    if !label.is_empty() {
        ui.c.text(&label, label_r, &TextStyle::new(LABEL_SIZE).color(label_color).end());
    }
    RowResp {
        toggled: check.clicked,
        opened: title.clicked,
        drag: title.drag,
    }
}

/// Lo que hace el check de una fila del día `day`: una hecha se reabre (en
/// una repetida, se quita la marca de ese día); una abierta o atrasada se
/// marca; una ocurrencia futura no hace nada (D68, D69).
pub fn check_cmd(e: &DayEntry, day: Date) -> Option<Command> {
    let EntrySource::Task(id) = e.source;
    match e.state {
        EntryState::Done => Some(Command::Todo(TodoCmd::Uncheck(id, day))),
        EntryState::Projected => None,
        EntryState::Open | EntryState::Overdue(_) | EntryState::Ahead(_) => Some(Command::Todo(TodoCmd::Check(id))),
    }
}

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let today = Date::of(&st.local);

    // Con tantas abiertas como deja el límite no cabe otra: el contador lo
    // dice y el campo conserva lo escrito (D72, D187).
    let limits = st.settings.limits;
    let full = st.ui.todo.is_full(st.store_rev, &st.store.todo);
    let mut more = 0.0;
    if full {
        let st = TextStyle::new(COUNTER_SIZE).color(palette::RED);
        let max = notchi_core::locale::current().int(limits.get(Limit::Tasks) as u64);
        let mut text = format!("{FULL} ({max})");
        // "Lleno (10.000)" ya no cabe: solo que está lleno.
        if ui.c.measure(&text, &st, 200.0).0 > COUNTER.2 {
            text = FULL.to_string();
        }
        ui.c.text(&text, at(COUNTER), &st);
    } else {
        let todo = &st.store.todo;
        let (done, total) = *st.ui.todo.counter.get((st.store_rev, today), || todo.counter(today));
        let counter = TextStyle::new(COUNTER_SIZE).color(palette::TEXT_DIM);
        let text = day_count(done, total, st.settings.shown_as.get(Thing::TodoCount));
        // Uno largo ("0/0 aujourd’hui") corre el campo.
        more = (ui.c.measure(&text, &counter, 200.0).0.ceil() - COUNTER.2).clamp(0.0, COUNTER_MORE);
        let r = at(COUNTER);
        ui.c.text(&text, Rect { w: r.w + more, ..r }, &counter);
    }

    // Apuntar al vuelo: a hoy, o a "No date" si empieza por `-`; el campo
    // se queda listo para la siguiente.
    let field = ui.text_field(
        wid("todo.add"),
        at((FIELD.0 + more, FIELD.1, FIELD.2 - more, FIELD.3)),
        &mut st.ui.todo.add_buf,
        &ADD_PLACEHOLDER,
        limits.get(Limit::Title),
    );
    if field.submitted && !full {
        if let Some((title, no_date)) = parse_quick_add(&st.ui.todo.add_buf) {
            let date = (!no_date).then_some(today);
            let filter = Filter::default();
            st.cmds.push(Command::Todo(TodoCmd::Add { title, date, filter }));
        }
        st.ui.todo.add_buf.clear();
    }

    let planner = ui.pill(
        wid("todo.planner"),
        at(PLANNER_PILL),
        &PLANNER,
        Some(Icon::Expand),
        PillStyle::Neutral,
    );
    if planner.clicked {
        st.cmds.push(Command::OpenPlanner(None));
    }

    let rows = at(ROWS);
    let todo = &st.store.todo;
    let key = ListKey::new(st.store_rev, today, st.settings.todo.order, &Filter::default());
    let show = st.settings.todo.show;
    let entries = st.ui.todo.rows.get((key.clone(), show), || key.rows(todo.page_view(today, show)));
    let (scroll, look) = (&mut st.ui.todo.scroll, (rows, ROW_H, ROW_SIZE));
    let list = planner::list(
        ui,
        "todo",
        (todo, entries),
        look,
        scroll,
        (today, today, &st.settings.shown_as),
        &mut st.cmds,
    );
    if entries.is_empty() {
        let st = TextStyle::new(EMPTY_SIZE).color(palette::TEXT_DIM).center();
        ui.c.text(&NOTHING, rows, &st);
    }
    // El título abre el planificador con la tarea en el editor.
    if let Some(id) = list.opened {
        st.cmds.push(Command::OpenPlanner(Some(id)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchi_core::locale::{scoped, Formats, Overrides};
    use notchi_core::todo::ListColor;

    /// Un patrón propio largo no cabe en la columna de la fecha: sale en
    /// números, como en la cabecera, y no "miércoles…" (D195).
    #[test]
    fn a_date_that_does_not_fit_the_column_goes_in_numbers() {
        let day = |month: u8, day: u8| Date { year: 2026, month, day };
        let label_as = |pattern: Option<&str>, state: EntryState, due: usize| {
            let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
            let _f = scoped(Formats::es_es().with_overrides(&Overrides {
                date_pattern: pattern.map(Into::into),
                ..Default::default()
            }));
            let e = DayEntry {
                source: EntrySource::Task(1),
                place: 0,
                title: "Pan",
                time: None,
                color: ListColor::default(),
                state,
                priority: Priority::None,
                tags: &[],
            };
            let (mut drawn, _) = crate::paint_bench::paint(340, 20, |ui| {
                let mut how = ShownAs::default();
                how.set(Thing::TaskDue, due);
                entry_row(ui, wid("t"), &e, Rect::new(0.0, 0.0, 340.0, 20.0), (day(12, 22), &how), ROW_SIZE);
            });
            let last = drawn.pop().unwrap();
            assert!(!last.cut, "{}", last.text);
            last.text
        };
        let label = |pattern, state| label_as(pattern, state, 0);
        let long = Some("dddd, d 'de' MMMM yyyy");
        assert_eq!(label(long, EntryState::Overdue(day(10, 28))), "28/10/2026");
        assert_eq!(label(long, EntryState::Ahead(day(12, 30))), "30/12/2026");
        // Lo que cabe, como siempre.
        assert_eq!(label(None, EntryState::Overdue(day(10, 28))), "28 oct");
        assert_eq!(label(Some("yyyy-MM-dd"), EntryState::Overdue(day(10, 28))), "2026-10-28");
        assert_eq!(label(long, EntryState::Overdue(day(12, 21))), "ayer");
        // Cuánto hace, y si no cabe, con la unidad corta; siempre la fecha.
        assert_eq!(label_as(None, EntryState::Overdue(day(12, 20)), 1), "hace 2 días");
        assert_eq!(label_as(None, EntryState::Overdue(day(2, 1)), 1), "324 d");
        assert_eq!(label_as(None, EntryState::Ahead(day(12, 24)), 1), "jue 24");
        assert_eq!(label_as(None, EntryState::Overdue(day(12, 21)), 2), "21 dic");
        assert_eq!(label_as(long, EntryState::Overdue(day(12, 21)), 2), "21/12/2026");
    }
}
