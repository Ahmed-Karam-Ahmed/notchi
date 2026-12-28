//! Idioma y región (7.1b, D195): la línea de ejemplo con todos los formatos,
//! la región, los preajustes y los días laborables uno a uno.

use super::kit::{undoable, Line};
use super::Panel;
use crate::gfx::TextStyle;
use crate::settings_window::controls::{dropdown_in, Ctl};
use crate::ui::{wid_in, Ui, WidgetId};
use notchi_core::format_prefs::follows;
use notchi_core::settings::Settings;
use notchi_core::t;

/// Ancho de la lista de regiones, que son cientos: no se miden.
const REGION_W: f32 = 240.0;

/// Lo que la ventana recuerda de las regiones hasta que se cierra.
#[derive(Default)]
pub struct RegionsUi {
    /// Todas, por su nombre; vacía hasta que hace falta.
    all: Vec<(String, String)>,
    /// La elegida y su nombre, para no preguntarlo en cada fotograma.
    chosen: (String, String),
}

/// Todo lo elegido en una línea, con la fecha y la hora de ahora.
#[inline(never)]
pub(super) fn sample(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel) {
    let text = notchi_core::locale::current().sample(&crate::clock::local_now());
    let st = TextStyle::new(14.0).color(ctl.c().text).center().wrap();
    let w = p.w - 2.0 * notchi_core::settings_layout::PAD - 36.0;
    let h = ui.c.measure(&text, &st, w).1.ceil();
    let area = p.free_card(ui, ctl, h + 32.0);
    ui.c.text(&text, area.inset(18.0, 14.0), &st);
}

/// Pone todos los formatos de golpe, los de `region` (vacía, la de Windows) o
/// los ISO 8601, y deja "Deshacer".
#[inline(never)]
fn set_all(ctl: &mut Ctl, s: &mut Settings, name: &str, region: Option<&str>) {
    let last = ctl.notice.as_ref().and_then(|n| n.undo.as_ref());
    if let Some(undo) = notchi_core::format_prefs::set_all(s, region, last) {
        undoable(ctl, notchi_core::tf!("Formats set: {name}.", name = name), undo);
    }
}

/// "Región de formatos": la de Windows y todas las que conoce. La lista se pide
/// al desplegarla o al llegar con el teclado; hasta entonces basta la elegida.
#[inline(never)]
pub(super) fn region_row(ui: &mut Ui, ctl: &mut Ctl, mut line: Line, s: &mut Settings) {
    let mut regions = std::mem::take(&mut ctl.regions);
    if regions.chosen.0 != s.formats.region {
        let tag = s.formats.region.clone();
        let name = crate::winfmt::region_name(&tag);
        regions.chosen = (tag, name);
    }
    let id = line.id;
    if regions.all.is_empty() && ctl.attends(id) {
        regions.all = crate::winfmt::regions();
    }
    let slot = line.place(ui, REGION_W);
    // Sin la lista, la elegida; con ella, su sitio (0 es "Como Windows").
    let list = match (regions.all.is_empty(), regions.chosen.0.is_empty()) {
        (true, true) => &[],
        (true, false) => std::slice::from_ref(&regions.chosen),
        (false, _) => &regions.all[..],
    };
    let mut names = vec![t!("Like Windows")];
    names.extend(list.iter().map(|(_, name)| name.as_str()));
    let at = list.iter().position(|(tag, _)| *tag == s.formats.region).map_or(0, |i| i + 1);
    let picked = dropdown_in(ui, ctl, id, slot, REGION_W, &names, at);
    if let Some(i) = picked {
        let tag = i.checked_sub(1).map(|j| list[j].0.clone()).unwrap_or_default();
        set_all(ctl, s, names[i], Some(&tag));
    }
    // Se acaba de abrir sin la lista: en el fotograma siguiente está entera, y
    // por la elegida.
    if regions.all.is_empty() && ctl.attends(id) {
        regions.all = crate::winfmt::regions();
        let at = regions
            .all
            .iter()
            .position(|(tag, _)| *tag == s.formats.region)
            .map_or(0, |i| i + 1);
        ctl.menu_grew(at, regions.all.len() + 1);
        ui.request_repaint();
    }
    ctl.regions = regions;
}

/// Los preajustes: un botón cada uno.
#[inline(never)]
pub(super) fn preset_row(ui: &mut Ui, ctl: &mut Ctl, mut line: Line, s: &mut Settings) {
    // Con una región elegida, sus formatos otra vez, tras cambiar alguno.
    let own = !s.formats.region.is_empty() && !follows(s);
    let mut labels = vec![t!("Like Windows"), "ISO 8601"];
    if own {
        labels.push(t!("Like its region"));
    }
    let id = |i: usize| wid_in(line.id, "", i as u64);
    let list: Vec<(WidgetId, &str)> = labels.iter().enumerate().map(|(i, l)| (id(i), *l)).collect();
    let Some(i) = line.buttons(ui, ctl, &list) else { return };
    let region = s.formats.region.clone();
    let whole = match i {
        0 => Some(""),
        1 => None,
        _ => Some(&*region),
    };
    set_all(ctl, s, labels[i], whole);
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchi_core::format_prefs::Pick;

    /// Cada flecha en la lista de regiones elige una: "Deshacer" vuelve a lo de
    /// antes de la primera, y dice la última.
    #[test]
    fn walking_the_regions_keeps_the_first_undo() {
        let mut own = Settings::default();
        own.formats.set(Pick::Decimal, 1);
        let mut ctl = Ctl::default();
        let mut s = own.clone();
        set_all(&mut ctl, &mut s, "uno", Some("ja-JP"));
        set_all(&mut ctl, &mut s, "dos", Some("ko-KR"));
        // La que ya está no quita el aviso.
        set_all(&mut ctl, &mut s, "tres", Some("ko-KR"));
        let notice = ctl.notice.unwrap();
        assert!(notice.text.contains("dos"), "{}", notice.text);
        let (before, keys) = notice.undo.unwrap();
        notchi_core::settings_edit::undo(&mut s, &before, &keys);
        assert_eq!(s, own);
    }
}
