//! La página de un contador (D194), que es la del Agua (sección 5.6 del
//! diseño): lo de hoy, objetivo y porcentaje con su barra, Drink (siempre
//! activo, D50), el interruptor de recordatorios y el gráfico de lo apuntado
//! por hora. Con más de una cantidad, un botón por cantidad, y el interruptor
//! sube a la línea del objetivo (D181). Donde hay varios contadores, su
//! nombre entre dos flechas sobre el gráfico; el Agua sola no lo lleva.

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::{counter_on, PageKind};
use crate::state::{AppState, View};
use crate::ui::{wid_n, PillStyle, Ui};
use notchi_core::counter::{by_hour, percent, today, Counter, ICONS};
use notchi_core::geom::{palette, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::shown_as::Thing;

// Textos de la interfaz; el inglés es la clave del catálogo (D171).
const DRINK: Text = Text::new("Drink");
// "Avisos" y no "Recordatorios", que no cabe en los 56 dp del rótulo; en la
// ventana de ajustes, con sitio, sí se llama así (D111).
const REMINDERS: Text = Text::ctx("short", "Reminders");

/// Litros de hoy, objetivo y porcentaje, barra.
const AMOUNT: (f32, f32, f32, f32) = (48.0, 44.0, 150.0, 26.0);
/// La cantidad con letras que pueden bajar más que las latinas: más arriba,
/// para no pisar el objetivo (hindi, bengalí, persa).
const AMOUNT_UP: (f32, f32, f32, f32) = (48.0, 40.0, 150.0, 26.0);
const AMOUNT_SIZE: f32 = 22.0;
const GOAL: (f32, f32, f32, f32) = (48.0, 70.0, 150.0, 14.0);
const GOAL_SIZE: f32 = 11.5;
const BAR: (f32, f32, f32, f32) = (48.0, 88.0, 150.0, 4.0);
/// Drink, la etiqueta del interruptor y el interruptor.
const DRINK_PILL: (f32, f32, f32, f32) = (48.0, 100.0, 76.0, 22.0);
const REMINDERS_LABEL: (f32, f32, f32, f32) = (130.0, 100.0, 56.0, 22.0);
const SMALL_SIZE: f32 = 9.5;
const SWITCH: (f32, f32, f32, f32) = (190.0, 103.0, 30.0, 16.0);
/// Con varios tamaños: los botones a lo ancho de la columna, y la campana
/// y el interruptor en la línea del objetivo.
const SIPS: (f32, f32, f32, f32) = (48.0, 100.0, 178.0, 22.0);
const SIP_GAP: f32 = 4.0;
const BELL: (f32, f32, f32, f32) = (176.0, 69.0, 14.0, 14.0);
const SWITCH_UP: (f32, f32, f32, f32) = (196.0, 68.0, 30.0, 16.0);
/// Gráfico por horas: área, ancho de barra, marcas de hora debajo.
const CHART: (f32, f32, f32, f32) = (236.0, 46.0, 140.0, 62.0);
const CHART_BAR_W: f32 = 4.0;
const CHART_LABEL_Y: f32 = 118.0;
const CHART_LABEL_HOURS: [usize; 4] = [0, 6, 12, 18];
/// El sitio de cada marca cuando lleva AM o PM.
const CHART_LABEL_WIDE: f32 = 33.0;
/// Opacidad de las horas que no son la actual.
const PAST_ALPHA: f32 = 0.45;
/// El nombre del contador, sobre el gráfico, y las flechas que lo cambian.
const NAME: (f32, f32, f32, f32) = (254.0, 28.0, 104.0, 16.0);
const NAME_ARROWS: [(f32, f32, f32, f32); 2] = [(236.0, 28.0, 16.0, 16.0), (360.0, 28.0, 16.0, 16.0)];

/// El dibujo de cada icono de contador, en el orden de `counter::ICONS`.
const DRAWINGS: [Icon; ICONS.len()] = [
    Icon::Drop,
    Icon::Coffee,
    Icon::Timer,
    Icon::Hourglass,
    Icon::Clock,
    Icon::Sun,
    Icon::Bolt,
    Icon::Bell,
    Icon::CheckCircle,
    Icon::ListChecks,
    Icon::Calendar,
    Icon::File,
    Icon::Music,
    Icon::Gamepad,
    Icon::Face,
    Icon::Pin,
];

pub fn drawing(icon: usize) -> Icon {
    DRAWINGS[icon % DRAWINGS.len()]
}

pub fn icon(c: &Counter) -> Icon {
    drawing(c.icon)
}

/// Lo que pone el botón que apunta `n`: "Beber" si el Agua solo tiene uno.
pub fn drink_label(c: &Counter, n: u32) -> String {
    if c.is_water() {
        DRINK.to_string()
    } else {
        c.button(n)
    }
}

/// El nombre del contador que se ve; con más de uno en la página, entre las
/// flechas al anterior y al siguiente.
fn name_row(ui: &mut Ui, view: &mut View, body: Rect, c: &Counter, shared: &[u32]) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let dim = palette::TEXT_DIM;
    let title = TextStyle::new(11.5).color(dim).center().user_if(!c.is_water());
    ui.c.text(c.title(), at(NAME), &title);
    let n = shared.len();
    let Some(i) = shared.iter().position(|id| *id == c.id).filter(|_| n > 1) else {
        return;
    };
    let to = [(i + n - 1) % n, (i + 1) % n];
    for (k, r) in NAME_ARROWS.into_iter().enumerate() {
        let icon = [Icon::ChevronLeft, Icon::ChevronRight][k];
        if ui.icon_button(wid_n("counter.go", k as u64), at(r), icon, dim, 10.0).clicked {
            view.counter = shared[to[k]];
            ui.request_repaint();
        }
    }
}

/// Dónde va la cantidad `text`. La de un contador sube siempre, para que no
/// salte al pasar de uno a otro; la del Agua, solo si su unidad lo pide.
fn amount_box(water: bool, text: &str) -> (f32, f32, f32, f32) {
    if water && text.is_ascii() {
        AMOUNT
    } else {
        AMOUNT_UP
    }
}

/// Dibuja la página `page` sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, view: &mut View, body: Rect, page: PageKind) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let Some(c) = st.settings.counter(counter_on(page, st, view)) else {
        return;
    };
    let shared = match page {
        PageKind::Counter(_) => Vec::new(),
        _ => st.settings.shared_counters(),
    };
    if !c.is_water() || shared.len() > 1 {
        name_row(ui, view, body, &c, &shared);
    }
    let (id, tint) = (c.id, c.tint());
    let now = &st.local;
    let n = today(&st.store.counts, id, now);
    let pct = percent(n, c.goal);

    let how = &st.settings.shown_as;
    let water = how.get(Thing::WaterAmount);
    let amount = c.amount_as(n, water);
    ui.c.text(
        &amount,
        at(amount_box(c.is_water(), &amount)),
        &TextStyle::new(AMOUNT_SIZE).weight(Weight::Bold),
    );
    let goal = if c.goal == 0 {
        notchi_core::t!("today").to_string()
    } else {
        c.goal_line(n, water, how.get(Thing::GoalLine))
    };
    let steps = c.buttons();
    let mut goal_r = at(GOAL);
    if steps.len() > 1 {
        goal_r.w = BELL.0 - GOAL.0 - 4.0; // la campana va en su línea
    }
    ui.c.text(&goal, goal_r, &TextStyle::new(GOAL_SIZE).color(palette::TEXT_DIM));
    if c.goal > 0 {
        let bar = at(BAR);
        ui.c.fill_rrect(bar, bar.h / 2.0, palette::TRACK);
        if pct > 0 {
            let fill = Rect::new(bar.x, bar.y, bar.w * pct as f32 / 100.0, bar.h);
            ui.c.fill_rrect(fill, bar.h / 2.0, tint);
        }
    }

    let small = TextStyle::new(SMALL_SIZE).color(palette::TEXT_DIM);
    // El id lleva el contador: el botón de uno a medio pulsar no es del otro.
    let button = |i: usize| wid_n("water.sip", (id as u64) << 2 | i as u64);
    let switch_r = if steps.len() > 1 {
        let row = at(SIPS);
        let w = (row.w - SIP_GAP * (steps.len() - 1) as f32) / steps.len() as f32;
        for (i, n) in steps.iter().enumerate() {
            let r = Rect::new(row.x + i as f32 * (w + SIP_GAP), row.y, w, row.h);
            if ui.pill(button(i), r, &c.button(*n), None, PillStyle::Primary(tint)).clicked {
                st.cmds.push(Command::Count(id, *n));
            }
        }
        ui.c.icon(Icon::Bell, at(BELL), palette::TEXT_DIM);
        at(SWITCH_UP)
    } else {
        let label = drink_label(&c, steps[0]);
        let drink = ui.pill(button(0), at(DRINK_PILL), &label, Some(icon(&c)), PillStyle::Primary(tint));
        if drink.clicked {
            st.cmds.push(Command::Count(id, steps[0]));
        }
        // Un rótulo que no cabe ni encogido deja su sitio a la campana, como
        // con varios tamaños.
        let r = at(REMINDERS_LABEL);
        if ui.c.fits(&REMINDERS, &small, r.w) {
            ui.c.text(&REMINDERS, r, &small.end());
        } else {
            let c = Point::new(r.right() - BELL.2 / 2.0, r.center().y);
            ui.c.icon(Icon::Bell, Rect::from_center(c, BELL.2, BELL.3), palette::TEXT_DIM);
        }
        at(SWITCH)
    };
    if ui.switch(wid_n("water.reminders", id as u64), switch_r, c.remind.on, tint) {
        st.cmds.push(Command::SetReminders(id, !c.remind.on));
    }

    // Gráfico: la altura de cada hora frente a la más alta (o dos toques,
    // para que uno solo no llene la barra).
    let hours = by_hour(&st.store.counts, id, now);
    let chart = at(CHART);
    let slot = chart.w / 24.0;
    let scale = hours.iter().copied().max().unwrap_or(0).max(2 * steps[0]).max(1) as f32;
    let now_hour = now.hour as usize;
    for (h, &v) in hours.iter().enumerate() {
        let x = chart.x + h as f32 * slot + (slot - CHART_BAR_W) / 2.0;
        if v == 0 {
            let stub = Rect::new(x, chart.bottom() - 2.0, CHART_BAR_W, 2.0);
            ui.c.fill_rrect(stub, 1.0, palette::TRACK);
            continue;
        }
        let bh = (v as f32 / scale * chart.h).max(2.0);
        let color = if h == now_hour { tint } else { tint.with_alpha(PAST_ALPHA) };
        ui.c.fill_rrect(Rect::new(x, chart.bottom() - bh, CHART_BAR_W, bh), CHART_BAR_W / 2.0, color);
    }
    // Con el reloj de la región: "18" o "6 PM" (D247).
    let f = notchi_core::locale::current();
    for h in CHART_LABEL_HOURS {
        let cx = chart.x + (h as f32 + 0.5) * slot;
        let text = f.axis_hour(h as u32);
        let w = if text.contains(' ') { CHART_LABEL_WIDE } else { 20.0 };
        let r = Rect::new(cx - w / 2.0, body.y + CHART_LABEL_Y - 6.0, w, 12.0);
        ui.c.text(&text, r, &small.center());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_water_in_plain_letters_keeps_its_place() {
        assert_eq!(amount_box(true, "1,15 L"), AMOUNT);
        // Una unidad traducida o la que escribe el usuario pueden bajar más.
        assert_eq!(amount_box(true, "५ कप"), AMOUNT_UP);
        assert_eq!(amount_box(false, "2 tazas"), AMOUNT_UP);
    }
}
