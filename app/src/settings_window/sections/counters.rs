//! Los contadores del usuario (D194): se elige uno y sus valores se cambian
//! debajo, al momento, como las fases del Pomodoro.

use super::kit::{undoable, Line};
use super::rules::{count, day_row, move_card, pick};
use super::special::color_field;
use super::{field_look, Panel};
use crate::pages::water::drawing;
use crate::settings_window::controls::{choice_tile, Ctl};
use crate::ui::{wid, wid_n, Ui, WidgetId};
use notchi_core::counter::{self, digits, Counter, COUNTERS_MAX, GOAL_MAX, ICONS, STEP_MAX};
use notchi_core::geom::Rect;
use notchi_core::i18n::{minutes, Text};
use notchi_core::pomodoro::{edit_items, ListEdit};
use notchi_core::settings::Settings;
use notchi_core::settings_edit::DELETED_COUNTER;
use notchi_core::settings_layout::{water_hour_ranges, RowKind};
use notchi_core::t;

const NAME: Text = Text::new("Name");
const UNIT: Text = Text::new("Unit");
const STEPS: Text = Text::new("Each tap adds");
const GOAL: Text = Text::new("Daily goal");
const REMIND_TEXT: Text = Text::new("Reminder text");
const TEXT_W: f32 = 240.0;
/// Un número: el objetivo y cada una de las tres cantidades.
const NUMBER_W: f32 = 76.0;
const GAP: f32 = 6.0;
/// El lado de un icono y lo que hay de uno al siguiente.
const TILE: f32 = 20.0;
const TILE_STEP: f32 = 28.0;

/// Una fila con un texto de `max` letras.
#[inline(never)]
fn text(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, id: WidgetId, title: Text, buf: &mut String, place: (&str, usize)) {
    Line::next(ui, ctl, p, id, title.get()).text(ui, ctl, TEXT_W, buf, place);
}

/// Una fila con `fields` números; vacío es 0, y se lee "Ninguno".
#[inline(never)]
fn numbers(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, id: WidgetId, title: Text, fields: &mut [u32], max: u32) {
    let w = fields.len() as f32 * (NUMBER_W + GAP) - GAP;
    let slot = Line::next(ui, ctl, p, id, title.get()).place(ui, w);
    let look = field_look(ctl);
    for (i, n) in fields.iter_mut().enumerate() {
        let x = slot.right() - w + i as f32 * (NUMBER_W + GAP);
        let b = Rect::new(x, slot.center().y - 15.0, NUMBER_W, 30.0);
        let mut text = if *n == 0 { String::new() } else { n.to_string() };
        ctl.text_field(ui, id ^ i as u64, b, &mut text, t!("None"), 7, &look);
        *n = digits(&text, max);
    }
}

/// Uno nuevo, vacío, al final; devuelve su sitio.
#[inline(never)]
fn add(l: &mut Vec<Counter>) -> usize {
    l.push(Counter {
        id: counter::new_id(l, crate::clock::unix_now()),
        ..Default::default()
    });
    l.len() - 1
}

#[inline(never)]
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let l = &mut s.counters;
    if l.is_empty() {
        let id = wid("set.counter.first");
        let mut line = Line::next(ui, ctl, p, id, t!("Coffee, breaks, pills… whatever you want to count"));
        if line.buttons(ui, ctl, &[(id, t!("Add a counter"))]).is_some() {
            ctl.which = add(l);
            ui.request_repaint();
        }
        return;
    }
    let n = l.len();
    ctl.which = ctl.which.min(n - 1);
    let names: Vec<&str> = l.iter().map(|c| c.title()).collect();
    if let Some(i) = pick(ui, ctl, p, wid("set.counter"), t!("Counter"), &names, ctl.which) {
        ctl.which = i;
    }
    let i = ctl.which;
    let tint = l[i].tint();
    let shown = s.shown_color(tint);
    let x = &mut s.counters[i];
    // Cada contador, con sus propios controles: lo que se está escribiendo no
    // pasa a otro.
    let id = |k: u64| wid_n("set.counter.row", (x.id as u64) << 8 | k);
    let ids: [WidgetId; 15] = std::array::from_fn(|k| id(k as u64 * 4));
    let c0 = ctl.c();
    text(ui, ctl, p, ids[0], NAME, &mut x.name, (t!("Counter"), counter::NAME_MAX));
    let w = ICONS.len() as f32 * TILE_STEP;
    let slot = Line::next(ui, ctl, p, 0, t!("Icon")).place(ui, w);
    for k in 0..ICONS.len() {
        let cx = slot.right() - w + (k as f32 + 0.5) * TILE_STEP;
        let b = Rect::new(cx - TILE / 2.0, slot.center().y - TILE / 2.0, TILE, TILE);
        if choice_tile(ui, ctl, wid_n("set.counter.icon", k as u64), b, k == x.icon) {
            x.icon = k;
        }
        ui.c.icon(drawing(k), b.inset(1.0, 1.0), c0.text);
    }
    let mut line = Line::next(ui, ctl, p, ids[1], t!("Color"));
    color_field(ui, ctl, &mut line, ids[2], false, &mut x.color, shown);
    text(ui, ctl, p, ids[3], UNIT, &mut x.unit, (t!("cups, steps…"), counter::UNIT_MAX));
    numbers(ui, ctl, p, ids[4], STEPS, &mut x.steps, STEP_MAX);
    numbers(ui, ctl, p, ids[5], GOAL, std::slice::from_mut(&mut x.goal), GOAL_MAX);
    let r = p.card(ui, ctl, &[RowKind::TwoLine])[0];
    p.y = r.bottom() + 4.0;
    let sub = Some(t!("Otherwise it shares the page of the water"));
    let mut line = Line::new(r, wid("set.counter.page"), t!("A page of its own"), sub, c0);
    x.own_page = line.switch(ui, ctl, x.own_page).unwrap_or(x.own_page);
    let mut line = Line::next(ui, ctl, p, wid("set.counter.remind"), t!("Reminders"));
    x.remind.on = line.switch(ui, ctl, x.remind.on).unwrap_or(x.remind.on);
    let title = x.title().to_string();
    let m = &mut x.remind;
    if m.on {
        let (a, b) = water_hour_ranges(m.from_hour, m.to_hour);
        for (id, name, r, h) in [(ids[6], t!("From"), a, &mut m.from_hour), (ids[7], t!("Until"), b, &mut m.to_hour)] {
            let label = notchi_core::locale::current().hour(u32::from(*h));
            if let Some(v) = count(ui, ctl, p, id, name, *h as u32, (r.0, r.1, 1), &label) {
                *h = v as u8;
            }
        }
        let every = minutes(m.every_min as u64);
        if let Some(v) = count(ui, ctl, p, ids[8], t!("Every"), m.every_min, (15, 240, 15), &every) {
            m.every_min = v;
        }
        let line = Line::next(ui, ctl, p, wid("set.counter.day"), t!("Only on these days"));
        day_row(ui, ctl, line, &mut m.days);
        text(ui, ctl, p, ids[9], REMIND_TEXT, &mut m.text, (&title, counter::TEXT_MAX));
    }
    let hit = move_card(ui, ctl, p, "set.counter.do", (i, n, COUNTERS_MAX), t!("Add a counter"));
    if let Some(m) = hit {
        ctl.which = match m {
            ListEdit::Add => add(&mut s.counters),
            // Sus toques siguen en `data.json` hasta que se podan: deshacer lo
            // devuelve entero, también en su ranura, y no toca los demás.
            ListEdit::Delete => {
                let text = notchi_core::tf!("Counter “{name}” deleted.", name = title);
                undoable(ctl, text, (s.clone(), vec![DELETED_COUNTER]));
                edit_items(&mut s.counters, i, m)
            }
            _ => edit_items(&mut s.counters, i, m),
        };
        ctl.clear_focus();
        ui.request_repaint();
    }
}
