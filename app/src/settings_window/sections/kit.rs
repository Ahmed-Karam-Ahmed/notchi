//! Una fila de Configuración con su control: medirlo, pintar la fila con ese
//! hueco y poner el control en él, en ese orden, una sola vez para la tabla y
//! para las secciones que se pintan a su manera.

use super::rules::LIST_W;
use super::special::{armed_button, armed_w, buttons, buttons_w, inert_button};
use super::{field_look, Panel, SLIDER_W};
use crate::icons::Icon;
use crate::settings_window::controls::{
    button_w, dropdown, dropdown_w, link_button, row, row_slot, slider_live, stepper, stepper_w, switch_w, toggle_switch, Ctl, Notice,
    SliderOut,
};
use crate::ui::{Ui, WidgetId};
use notchi_core::geom::Rect;
use notchi_core::settings::Settings;
use notchi_core::settings_theme::SettingsColors;

/// Cómo responde el botón de una fila: a la primera, a la segunda pulsación
/// (lo que no se deshace) o apagado, sin responder.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Press {
    Once,
    Twice,
    Never,
}

/// Una fila: su caja, el id de su control y sus textos.
pub(super) struct Line<'a> {
    pub r: Rect,
    pub id: WidgetId,
    pub icon: Option<Icon>,
    pub title: &'a str,
    pub sub: Option<&'a str>,
    pub c: &'a SettingsColors,
    /// El hueco de su control; la fila entera hasta que se pinta.
    pub slot: Rect,
}

impl<'a> Line<'a> {
    pub fn new(r: Rect, id: WidgetId, title: &'a str, sub: Option<&'a str>, c: &'a SettingsColors) -> Line<'a> {
        Line {
            r,
            id,
            icon: None,
            title,
            sub,
            c,
            slot: r,
        }
    }

    /// Una fila suelta, en su tarjeta, pegada a la siguiente.
    pub fn next(ui: &mut Ui, ctl: &Ctl, p: &mut Panel, id: WidgetId, title: &'a str) -> Line<'a> {
        Line::new(p.one(ui, ctl), id, title, None, ctl.c())
    }

    /// Pinta la fila y deja `w` de ancho para su control.
    #[inline(never)] // D178
    pub fn place(&mut self, ui: &mut Ui, w: f32) -> Rect {
        self.slot = row(ui, self.r, self.icon, self.title, self.sub, w, self.c);
        self.slot
    }

    /// Con un interruptor; el valor nuevo, si se pulsó.
    #[inline(never)]
    pub fn switch(&mut self, ui: &mut Ui, ctl: &mut Ctl, on: bool) -> Option<bool> {
        let w = switch_w(ui);
        let slot = self.place(ui, w);
        toggle_switch(ui, ctl, self.id, slot, on)
    }

    /// Con una lista desplegable de `max` como mucho; la opción elegida.
    #[inline(never)]
    pub fn list(&mut self, ui: &mut Ui, ctl: &mut Ctl, labels: &[&str], max: f32, at: usize) -> Option<usize> {
        let w = dropdown_w(ui, labels, max);
        let slot = self.place(ui, w);
        dropdown(ui, ctl, self.id, slot, labels, at)
    }

    /// Con una lista de valores, cada uno con su rótulo. Dice si se eligió
    /// alguno: el mismo otra vez también cuenta.
    pub fn choose<T: Copy + PartialEq>(
        &mut self,
        ui: &mut Ui,
        ctl: &mut Ctl,
        all: &[T],
        label: fn(T) -> &'static str,
        value: &mut T,
    ) -> bool {
        let labels: Vec<&str> = all.iter().map(|x| label(*x)).collect();
        let at = all.iter().position(|x| x == value).unwrap_or(0);
        let hit = self.list(ui, ctl, &labels, LIST_W, at);
        if let Some(i) = hit {
            *value = all[i];
        }
        hit.is_some()
    }

    /// Con un contador − + de `max` como mucho; el número nuevo.
    #[inline(never)]
    pub fn count(&mut self, ui: &mut Ui, ctl: &mut Ctl, value: u32, range: (u32, u32, u32), label: &str, max: f32) -> Option<u32> {
        let w = stepper_w(ui, label, max);
        let slot = self.place(ui, w);
        stepper(ui, ctl, self.id, slot, value, range, label)
    }

    /// Con un deslizador. Va antes que los textos de la fila: mientras se
    /// mueve, su explicación es la que `sub` da para el valor de ahora, y la
    /// cifra cambia con la bola.
    #[inline(never)]
    pub fn slider(
        &mut self,
        ui: &mut Ui,
        ctl: &mut Ctl,
        value: f32,
        range: (f32, f32, f32),
        sub: &dyn Fn(f32) -> Option<String>,
    ) -> SliderOut {
        let out = slider_live(ui, ctl, self.id, row_slot(self.r, SLIDER_W), value, range);
        let moved = out.held.or(out.done).filter(|v| *v != value).map(sub);
        let sub = moved.as_ref().map_or(self.sub, |s| s.as_deref());
        self.slot = row(ui, self.r, self.icon, self.title, sub, SLIDER_W, self.c);
        out
    }

    /// Con un campo de texto de `w` de ancho.
    #[inline(never)]
    pub fn text(&mut self, ui: &mut Ui, ctl: &mut Ctl, w: f32, text: &mut String, (placeholder, max): (&str, usize)) {
        let slot = self.place(ui, w);
        let rect = Rect::new(slot.right() - w, slot.center().y - 15.0, w, 30.0);
        let look = field_look(ctl);
        ctl.text_field(ui, self.id, rect, text, placeholder, max, &look);
    }

    /// Con un botón; `true` si se pulsó (o se confirmó).
    #[inline(never)]
    pub fn button(&mut self, ui: &mut Ui, ctl: &mut Ctl, label: &str, press: Press) -> bool {
        let w = if press == Press::Twice {
            armed_w(ui, label)
        } else {
            button_w(ui, label)
        };
        let slot = self.place(ui, w);
        match press {
            Press::Once => link_button(ui, ctl, self.id, slot, label),
            Press::Twice => armed_button(ui, ctl, self.id, slot, label),
            Press::Never => {
                inert_button(ui, ctl, self.id, slot, label);
                false
            }
        }
    }

    /// Con unos botones seguidos, cada uno con su id; el pulsado.
    #[inline(never)]
    pub fn buttons(&mut self, ui: &mut Ui, ctl: &mut Ctl, list: &[(WidgetId, &str)]) -> Option<usize> {
        let w = buttons_w(ui, list);
        let slot = self.place(ui, w);
        buttons(ui, ctl, slot, list)
    }
}

/// Lo hecho, en la línea de abajo, con su "Deshacer": los ajustes de antes y
/// las claves que cambió.
pub(super) fn undoable(ctl: &mut Ctl, text: String, undo: (Settings, Vec<&'static str>)) {
    ctl.notice = Some(Notice { text, undo: Some(undo) });
}

/// Las opciones de una lista, prestadas.
pub(super) fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}
