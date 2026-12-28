//! Avanzado > Todos los ajustes (plan de Configuración, 6.8; D166): cada
//! valor de `settings.json`, por secciones, con su nombre, sus claves, su
//! valor de serie, un punto en los cambiados y el control de su fila. Lo que
//! no tiene control de fila sale con su valor y lleva a su sección. Las filas
//! que no se ven no se pintan, pero guardan su turno del tabulador.

use super::{field_look, icon_of, paint_entry, special, Env, Panel};
use crate::settings_window::controls::{card_box, link_row, row, value_text, Ctl};
use crate::ui::{wid, wid_n, Ui};
use notchi_core::geom::{Point, Rect};
use notchi_core::settings::Settings;
use notchi_core::settings_edit::{all_row_subtitle, all_rows, changed, editable, shown_value};
use notchi_core::settings_layout::{lay_out, CardSpec, RowKind, CARD_GAP, PAD};
use notchi_core::settings_schema::{Control, CustomRow, Entry, Layer, Section};

/// Lo que se puede escribir en el filtro.
const FILTER_MAX: usize = 60;

pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let field = Rect::new(p.x + PAD, p.y, p.w - 2.0 * PAD, 32.0);
    let look = field_look(ctl);
    let mut query = std::mem::take(&mut ctl.all_filter);
    ctl.text_field(
        ui,
        wid("set.all.filter"),
        field,
        &mut query,
        notchi_core::t!("Filter by name or key"),
        FILTER_MAX,
        &look,
    );
    p.y = field.bottom() + CARD_GAP;
    p.after_card = false;
    let mut rows = notchi_core::settings_search::filter(&query, &all_rows(), s, env.live.rusty_look);
    // Las que ahora no harían nada tampoco salen aquí, menos el interruptor de
    // varias pantallas, que se puede dejar puesto con una sola (D355, D357).
    let always = |e: &Entry| matches!(e.control, Control::Custom(CustomRow::SeveralDisplays));
    rows.retain(|e| always(e) || special::offered(e, s, env));
    ctl.all_filter = query;
    if rows.is_empty() {
        p.note(ui, ctl, notchi_core::t!("No setting matches."));
        return;
    }
    for section in Section::ALL {
        let mine: Vec<&Entry> = rows.iter().copied().filter(|e| e.section == section).collect();
        if mine.is_empty() {
            continue;
        }
        p.header(ui, ctl, section.title());
        let spec = CardSpec {
            rows: vec![RowKind::TwoLine; mine.len()],
            footer_lines: 0,
        };
        let (mut laid, boxes, _) = lay_out(&[spec], p.w, p.y);
        let view_h = ctl.view_h();
        for (e, r) in mine.into_iter().zip(laid.remove(0)) {
            let r = r.offset(p.x, 0.0);
            let slots = focus_slots(e, s);
            let seen = r.bottom() >= 0.0 && r.y <= view_h;
            if ctl.reveal == Some(e.id) {
                ctl.reveal_rect = Some(r);
            }
            if !seen && !ctl.would_focus(slots) && ctl.reveal != Some(e.id) {
                ctl.skip_focus(slots);
                continue;
            }
            card_box(ui, r, ctl.c());
            paint(ui, ctl, r, e, s, env);
        }
        p.y = boxes[0].bottom() + CARD_GAP;
        p.after_card = true;
    }
}

/// Los turnos del tabulador que toma la fila: uno por control, ninguno el
/// campo de texto (no entra en el orden del tabulador) ni una fila atenuada.
fn focus_slots(e: &Entry, s: &Settings) -> usize {
    if !editable(e) {
        return usize::from(goes_to(e).is_some());
    }
    match e.control {
        Control::Text { .. } => 0,
        _ if !e.enabled(s) => 0,
        _ => 1,
    }
}

/// La sección adonde lleva una fila sin control propio: la suya, si sale.
fn goes_to(e: &Entry) -> Option<Section> {
    (e.layer != Layer::Internal && Section::visible().contains(&e.section) && e.section != Section::Advanced).then_some(e.section)
}

fn paint(ui: &mut Ui, ctl: &mut Ctl, r: Rect, e: &'static Entry, s: &mut Settings, env: &Env) {
    let c = ctl.c();
    if changed(e, s) {
        // El punto de los cambiados, a la izquierda del título.
        ui.c.fill_circle(Point::new(r.x + 9.0, r.y + 22.0), 3.0, c.selected);
    }
    if editable(e) {
        paint_entry(ui, ctl, r, e, s, env, |e, s| Some(all_row_subtitle(e, s)));
        return;
    }
    let sub = all_row_subtitle(e, s);
    let title = e.title.text(s);
    let value = shown_value(e, s);
    match goes_to(e) {
        Some(to) => {
            let id = wid_n("set.all.go", wid(e.id));
            if link_row(ui, ctl, id, r, e.icon.map(icon_of), &title, &sub, &value) {
                ctl.goto = Some((to, Some(e.id)));
            }
        }
        None => {
            let slot = row(ui, r, e.icon.map(icon_of), &title, Some(&sub), 200.0, c);
            value_text(ui, slot, &value, c);
        }
    }
}
