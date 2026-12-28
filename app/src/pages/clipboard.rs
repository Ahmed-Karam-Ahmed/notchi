//! Página Portapapeles (spec `2026-12-21-rustyfiles-portapapeles-design.md`,
//! 3; D142): lo último que se copió como texto, las fijadas arriba. Un clic
//! en una fila la vuelve a copiar; la chincheta la fija; la ✕ la quita;
//! Vaciar (armado 3 s, como en el Shelf) quita las no fijadas.

use crate::commands::{ClipCmd, Command};
use crate::gfx::TextStyle;
use crate::icons::Icon;
use crate::pages::kit::{self, LIST, ROW_H, TEXT_SIZE, TOP_ROW};
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, Ui};
use notchi_core::cliphist::{age_label_as, count_label};
use notchi_core::geom::{palette, Color, Rect};
use notchi_core::i18n::Text;
use notchi_core::shown_as::Thing;

// Textos de la interfaz.
const EMPTY: Text = Text::new("Nothing copied yet");
const COPIED: Text = Text::new("Copied");
const CLEAR: [Text; 2] = [Text::new("Clear all"), Text::new("Sure?")];

/// Filas que caben en la lista.
const VISIBLE: usize = 3;
const AGE_W: f32 = 40.0;
const AGE_MAX: f32 = 80.0;
/// Con sus minutos ("2 h 15 min"), algo más.
const AGE_LONG: f32 = 110.0;
const BTN: f32 = 18.0;
const ICON: f32 = 11.0;
const AGE_SIZE: f32 = 9.5;
/// Cuánto se ve "Copiado".
const COPIED_S: f64 = 1.5;

/// El azul de la página (el de su interruptor en Ajustes).
pub const ACCENT: Color = Color::hex(0x0A84FF);

/// Estado transitorio de la página.
#[derive(Debug, Default)]
pub struct ClipUi {
    /// Primera fila a la vista.
    pub scroll: usize,
    /// Hasta cuándo un clic en Vaciar vacía (0: no está armado).
    pub clear_armed_until: f64,
    /// Hasta cuándo la fila de arriba dice "Copiado".
    pub copied_until: f64,
}

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let now = ui.now;
    let wall = st.wall as i64;
    let cu = &mut st.ui.clipboard;
    kit::disarm(&mut cu.clear_armed_until, now);
    // Nadie pide un frame cuando vencen (ni la pregunta de Vaciar, ni el
    // "Copiado", ni la edad de cada fila): lo pinta el próximo movimiento.
    ui.until(cu.clear_armed_until);
    ui.until(cu.copied_until);

    let n = st.clips.items.len();
    let list = at(LIST);
    if n == 0 {
        cu.scroll = 0;
        return kit::empty(ui, at(TOP_ROW), list, Icon::Clipboard, &EMPTY);
    }

    kit::wheel_rows(ui, list, &mut cu.scroll, n.saturating_sub(VISIBLE));
    let first = cu.scroll;

    for (row, clip) in st.clips.ordered().skip(first).take(VISIBLE).enumerate() {
        let r = Rect::new(list.x, list.y + row as f32 * ROW_H, list.w, ROW_H);
        let id = clip.id;
        let resp = ui.interact(wid_n("clip.row", id), r, CursorKind::Hand);
        let pin_r = Rect::new(r.x, r.center().y - BTN / 2.0, BTN, BTN);
        let close_r = Rect::new(r.right() - BTN, r.center().y - BTN / 2.0, BTN, BTN);
        let over = resp.hovered || ui.hovered(pin_r) || ui.hovered(close_r);
        if over {
            ui.c.fill_rrect(r, 7.0, Color::white(0.06));
        }
        // La chincheta: siempre en las fijadas, con el puntero en las demás.
        if clip.pinned || over {
            let (icon, color) = if clip.pinned {
                (Icon::PinFill, ACCENT)
            } else {
                (Icon::Pin, palette::TEXT_DIM)
            };
            if ui.icon_button(wid_n("clip.pin", id), pin_r, icon, color, ICON).clicked {
                st.cmds.push(Command::Clip(ClipCmd::Pin(id, !clip.pinned)));
            }
        }
        let text_x = pin_r.right() + 4.0;
        let right = if over { close_r.x - 4.0 } else { r.right() };
        let how = st.settings.shown_as.get(Thing::ClipAge);
        if how < 2 {
            ui.counts_minutes(st.wall - clip.at as f64);
        }
        let age_st = TextStyle::new(AGE_SIZE).color(palette::TEXT_FAINT).end();
        let mut age = age_label_as(wall - clip.at, &st.local, how);
        let most = if how == 1 { AGE_LONG } else { AGE_MAX };
        if how > 0 && ui.c.measure(&age, &age_st, 200.0).0 > most {
            age = age_label_as(wall - clip.at, &st.local, 0);
        }
        // "maintenant" pide más que "ahora"; lo cede el texto copiado.
        let age_w = match age.is_empty() {
            true => 0.0,
            _ => ui.c.measure(&age, &age_st, 200.0).0.ceil().clamp(AGE_W, most),
        };
        let age_r = Rect::new(right - age_w, r.y, age_w, r.h);
        let text_r = Rect::new(text_x, r.y, (age_r.x - 6.0 - text_x).max(0.0), r.h);
        ui.c.text(&clip.line, text_r, &TextStyle::new(TEXT_SIZE).color(palette::TEXT).user());
        ui.c.text(&age, age_r, &age_st);
        if over
            && ui
                .icon_button(wid_n("clip.close", id), close_r, Icon::Close, palette::TEXT_DIM, 8.0)
                .clicked
        {
            st.cmds.push(Command::Clip(ClipCmd::Remove(id)));
        } else if resp.clicked && !ui.hovered(pin_r) && !ui.hovered(close_r) {
            st.cmds.push(Command::Clip(ClipCmd::Copy(id)));
            st.ui.clipboard.copied_until = now + COPIED_S;
        }
    }

    // La fila de arriba: el contador (o "Copiado") y Vaciar si hay sin fijar.
    let cu = &mut st.ui.clipboard;
    let row = at(TOP_ROW);
    let mut left = row.right();
    if st.clips.items.iter().any(|c| !c.pinned) {
        let (r, clear) = kit::armed_pill(ui, wid("clip.clear"), row, CLEAR, &mut cu.clear_armed_until);
        if clear {
            cu.scroll = 0;
            st.cmds.push(Command::Clip(ClipCmd::Clear));
        }
        left = r.x;
    }
    let label_r = Rect::new(row.x, row.y, (left - 6.0 - row.x).max(0.0), row.h);
    if now < cu.copied_until {
        ui.c.text(&COPIED, label_r, &TextStyle::new(TEXT_SIZE).color(ACCENT));
    } else {
        ui.c.text(
            &count_label(n, st.settings.shown_as.get(Thing::ClipCount)),
            label_r,
            &TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_is_singular_for_one() {
        assert_eq!(count_label(1, 0), "1 copiado");
        assert_eq!(count_label(4, 0), "4 copiados");
    }
}
