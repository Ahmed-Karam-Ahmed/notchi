//! Las piezas que pintan igual varias páginas.

use crate::gfx::TextStyle;
use crate::icons::Icon;
use crate::ui::{PillStyle, Ui, WidgetId};
use notchi_core::geom::{palette, Color, Rect};
use notchi_core::i18n::Text;

/// La fila de arriba y la lista, relativas al cuerpo (Portapapeles y
/// Escritorios), el alto de cada fila y su letra.
pub const TOP_ROW: Rect = Rect::new(40.0, 36.0, 340.0, 18.0);
pub const LIST: Rect = Rect::new(40.0, 58.0, 340.0, 66.0);
pub const ROW_H: f32 = 22.0;
pub const TEXT_SIZE: f32 = 11.5;

/// El icono de una página vacía.
const EMPTY_ICON: f32 = 18.0;
const PILL_H: f32 = 20.0;
/// Cuánto dura armado un botón de vaciar ("Sure?") esperando el segundo clic
/// (D82).
const ARM_S: f64 = 3.0;

/// El icono de una página vacía, en el centro de `r`; devuelve dónde va el
/// texto de debajo.
pub fn empty_icon(ui: &mut Ui, r: Rect, icon: Icon, color: Color) -> Rect {
    let c = r.center();
    let at = Rect::new(c.x - EMPTY_ICON / 2.0, c.y - EMPTY_ICON, EMPTY_ICON, EMPTY_ICON);
    ui.c.icon(icon, at, color);
    Rect::new(r.x, at.bottom() + 4.0, r.w, 16.0)
}

/// Una página sin nada: el icono y lo que dice, en el centro de lo que ocupan
/// la fila de arriba (`top`) y la lista.
pub fn empty(ui: &mut Ui, top: Rect, list: Rect, icon: Icon, label: &str) {
    let content = Rect::new(list.x, top.y, list.w, list.bottom() - top.y);
    let text = empty_icon(ui, content, icon, palette::TEXT_FAINT);
    ui.c.text(label, text, &TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM).center());
}

/// La rueda sobre `r` mueve de una en una la primera fila a la vista, de 0 a
/// `max`. Si caben todas (`max` es 0) no la toma: cambia de página.
pub fn wheel_rows(ui: &mut Ui, r: Rect, first: &mut usize, max: usize) {
    let wheel = if max > 0 { ui.wheel_in(r) } else { 0.0 };
    *first = scrolled(*first, wheel, max);
}

/// La primera fila a la vista tras mover la rueda `wheel` (positivo: hacia
/// arriba).
fn scrolled(first: usize, wheel: f32, max: usize) -> usize {
    let to = if wheel > 0.0 {
        first.saturating_sub(1)
    } else if wheel < 0.0 {
        first + 1
    } else {
        first
    };
    to.min(max)
}

/// Una pastilla de la fila de arriba que acaba en `right`.
pub fn row_pill(ui: &mut Ui, row: Rect, right: f32, label: &str) -> Rect {
    let w = ui.pill_width(label, false, true);
    Rect::new(right - w, row.center().y - PILL_H / 2.0, w, PILL_H)
}

/// Quita el armado de [`armed_pill`] si se pasó su tiempo.
pub fn disarm(until: &mut f64, now: f64) {
    if *until != 0.0 && now > *until {
        *until = 0.0;
    }
}

/// El botón de vaciar al final de `row`: el primer clic lo arma hasta `until` y
/// el segundo lo confirma. `labels`, lo que dice sin armar y armado. Devuelve su
/// sitio y si se confirmó.
pub fn armed_pill(ui: &mut Ui, id: WidgetId, row: Rect, labels: [Text; 2], until: &mut f64) -> (Rect, bool) {
    let armed = *until > 0.0;
    let label = labels[usize::from(armed)];
    let r = row_pill(ui, row, row.right(), &label);
    let style = if armed {
        PillStyle::UtilityAccent(palette::RED)
    } else {
        PillStyle::Utility
    };
    let clicked = ui.pill(id, r, &label, None, style).clicked;
    if clicked {
        *until = if armed { 0.0 } else { ui.now + ARM_S };
    }
    (r, clicked && armed)
}

/// El aspecto de una pastilla que se elige entre varias.
pub fn choice(on: bool) -> PillStyle {
    if on {
        PillStyle::Primary(palette::TEXT)
    } else {
        PillStyle::Utility
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_moves_one_row_and_stays_inside() {
        assert_eq!(scrolled(0, -1.0, 7), 1);
        assert_eq!(scrolled(1, 1.0, 7), 0);
        assert_eq!(scrolled(0, 1.0, 7), 0, "no pasa de arriba");
        assert_eq!(scrolled(7, -1.0, 7), 7, "no pasa de abajo: 10 - 3");
        assert_eq!(scrolled(0, -1.0, 0), 0, "caben todas");
        assert_eq!(scrolled(5, 0.0, 7), 5, "sin rueda, se queda");
        assert_eq!(scrolled(5, 0.0, 3), 3, "si quedan menos filas, vuelve");
    }
}
