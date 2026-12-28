//! La bienvenida y el aspecto nuevo (plan de Configuración, 6.17 y regla 6;
//! D182), en la ventana de Configuración sin su columna. Los pasos son
//! bloques de la tabla, que pinta el mismo código que las secciones; aquí van
//! el título, por qué paso va, los botones de abajo y lo que cambia el
//! aspecto nuevo.

use super::{draw_blocks, news, special, title_rect, Env, Panel};
use crate::gfx::TextStyle;
use crate::settings_window::controls::{link_button, row, Ctl, GuideAct};
use crate::settings_window::Guide;
use crate::ui::{wid_n, Ui};
use notchi_core::geom::{Point, Rect};
use notchi_core::settings::Settings;
use notchi_core::settings_edit::{all_rows, shown_value};
use notchi_core::settings_layout::{RowKind, PAD};
use notchi_core::settings_theme::SettingsColors;
use notchi_core::t;
use notchi_core::welcome::{apply_look, Step};

/// El alto de la tira de los botones, quieta abajo.
pub const FOOTER_H: f32 = 64.0;
/// Alto de la tarjeta con el notch de ahora y el nuevo.
const LOOK_H: f32 = 132.0;

/// Pinta el paso (o el aspecto nuevo) en `area`; devuelve los ajustes
/// cambiados, si los hay, y el alto de su contenido.
pub fn draw_guide(
    ui: &mut Ui,
    ctl: &mut Ctl,
    area: Rect,
    scroll: f32,
    guide: &Guide,
    settings: &Settings,
    env: &Env,
) -> (Option<Settings>, f32) {
    let c = ctl.c();
    let mut s = settings.clone();
    let title = match guide {
        Guide::Welcome(step) => step.title(),
        Guide::Look(_) => t!("A new default look"),
        Guide::News(_) => t!("What's new in Notchi"),
    };
    let head = title_rect(area, scroll);
    let mut p = Panel::titled(ui, ctl, area, scroll, title, 110.0);
    match guide {
        Guide::Welcome(step) => {
            count(ui, head, *step as usize + 1, Step::ALL.len(), c);
            draw_blocks(ui, ctl, &mut p, &mut s, env, step.blocks());
        }
        Guide::Look(new) => look(ui, ctl, &mut p, settings, new),
        Guide::News(tour) => {
            let (n, total) = tour.place();
            count(ui, head, n, total, c);
            if let Some(screen) = tour.screen() {
                // Bajo el título, con sitio para las letras que cuelgan.
                let at = Rect::new(head.x + 2.0, head.bottom(), head.w - 4.0, 18.0);
                ui.c.text(&news::version_label(screen.version), at, &TextStyle::new(13.0).color(c.text2));
            }
            p.y += 4.0;
            news::draw(ui, ctl, &mut p, settings, tour, area.bottom() - 4.0);
        }
    }
    ((s != *settings).then_some(s), p.content_h(ctl, scroll))
}

/// Por cuál va, enfrente del título.
fn count(ui: &mut Ui, head: Rect, n: usize, total: usize, c: &SettingsColors) {
    let at = notchi_core::tf!("{n} of {total}", n = n, total = total);
    ui.c.text(&at, head, &TextStyle::new(14.0).color(c.text2).end());
}

/// El notch de ahora, el nuevo y cada ajuste que cambiaría.
fn look(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &Settings, new: &Settings) {
    let mut after = s.clone();
    let keys = apply_look(&mut after, new);
    p.note(
        ui,
        ctl,
        t!("Nothing changes until you press Apply, and what you set yourself stays as it is."),
    );
    let area = p.free_card(ui, ctl, LOOK_H);
    let label = TextStyle::new(14.0).color(ctl.c().text);
    for (i, (name, x)) in [(t!("Now"), s), (t!("New"), &after)].into_iter().enumerate() {
        let y = area.y + 40.0 + 52.0 * i as f32;
        ui.c.text(name, Rect::new(area.x + 16.0, y - 10.0, 100.0, 20.0), &label);
        special::sample_notch(ui, Point::new(area.center().x, y), x, &x.closed);
    }
    let rows: Vec<_> = all_rows().into_iter().filter(|e| e.keys.iter().any(|k| keys.contains(k))).collect();
    if rows.is_empty() {
        return;
    }
    let boxes = p.card(ui, ctl, &vec![RowKind::TwoLine; rows.len()]);
    for (e, r) in rows.iter().zip(boxes) {
        let sub = notchi_core::tf!("{before} → {after}", before = shown_value(e, s), after = shown_value(e, &after));
        row(ui, r, None, &e.title.text(s), Some(&sub), 0.0, ctl.c());
    }
}

/// Los botones de abajo; el pulsado queda en `ctl.guide`.
pub fn draw_footer(ui: &mut Ui, ctl: &mut Ctl, area: Rect, guide: &Guide) {
    let c = ctl.c();
    // Con el material de Rusty Files detrás, el color de la ventana ya está
    // puesto: otra capa translúcida lo haría más opaco aquí.
    if c.window.a >= 1.0 {
        ui.c.fill_rect(area, c.window);
    }
    ui.c.fill_rect(Rect::new(area.x, area.y, area.w, 1.0), c.border);
    // El principal, el otro si lo hay y Atrás. Salir a medias es cerrar la
    // ventana (✕ o Escape): queda lo elegido (D185). Las novedades, además,
    // con Saltar: son muchas y nadie las pidió (D490).
    let back = (t!("Back"), GuideAct::Back);
    let buttons = match guide {
        Guide::Welcome(Step::Hello) => vec![(t!("Next"), GuideAct::Next)],
        Guide::Welcome(Step::Done) => vec![(t!("Finish"), GuideAct::Close), (t!("Open Settings"), GuideAct::Settings), back],
        Guide::Welcome(_) => vec![(t!("Next"), GuideAct::Next), back],
        Guide::Look(_) => vec![(t!("Apply"), GuideAct::Apply), (t!("Not now"), GuideAct::Close)],
        Guide::News(tour) => {
            let mut all = if tour.is_last() {
                vec![(t!("Finish"), GuideAct::Close), (t!("Full list on GitHub"), GuideAct::FullList)]
            } else {
                vec![(t!("Continue"), GuideAct::Next), (t!("Skip"), GuideAct::Close)]
            };
            all.extend((!tour.is_first()).then_some(back));
            all
        }
    };
    let mut right = area.right() - PAD;
    // Se pintan de derecha a izquierda; Tab los recorre igual.
    for (i, (label, act)) in buttons.into_iter().enumerate() {
        // `link_button` se pega a la derecha de su hueco: aquí es justo.
        let w = (ui.c.measure(label, &TextStyle::new(14.0), 260.0).0 + 24.0).max(80.0);
        let x = if act == GuideAct::Back { area.x + PAD } else { right - w };
        if link_button(ui, ctl, wid_n("guide.button", i as u64), Rect::new(x, area.y, w, area.h), label) {
            ctl.guide = Some(act);
        }
        right = x - 12.0;
    }
}
