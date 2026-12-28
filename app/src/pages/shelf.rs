//! Página Shelf (spec del Shelf 6.1 y 6.4, D82): la fila de arriba con el
//! contador (o el nombre de la tarjeta bajo el puntero), Select y Clear; y
//! la tira de tarjetas que se desplaza de lado con la rueda.

use crate::commands::{Command, ShelfCmd};
use crate::gfx::{Canvas, Image, TextStyle};
use crate::icons::Icon;
use crate::pages::kit;
use crate::state::{AppState, View};
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui};
use notchi_core::geom::{palette, Color, Rect};
use notchi_core::i18n::Text;
use notchi_core::shelf::{card_name, count_line, drop_label, file_line, path_name, DropVerdict, ItemKind, PathInfo, Selection, ShelfItem};
use notchi_core::shelf_layout::{card_rect, close_rect, max_scroll, scroll_by, thumb_rect, visible_range, STRIP, TOP_ROW, VISIBLE};
use notchi_core::shown_as::{ShownAs, Thing};

// Textos de la interfaz.
const SELECT: Text = Text::new("Select");
const CLEAR: [Text; 2] = [Text::new("Remove all"), Text::new("Sure?")];
const REMOVE: Text = Text::new("Remove");
const DONE: Text = Text::new("Done");
const FOLDER: Text = Text::new("Folder");
const MISSING: Text = Text::new("Missing");
const EMPTY: Text = Text::new("Drop files or folders here");

/// Lo que hay que mover el puntero con una tarjeta pulsada para empezar a
/// sacarla (como al arrastrar una tarea en el planificador, D74).
const DRAG_START: f32 = 4.0;
/// Cuánto dura la animación de vaciar (D86).
const CLEAR_S: f64 = 0.22;
/// Cuánto suben las tarjetas al vaciar.
const CLEAR_RISE: f32 = 10.0;
/// Opacidad de una tarjeta cuyo archivo ya no está.
const MISSING_ALPHA: f32 = 0.38;

const ROW_SIZE: f32 = 11.5;
const NAME_SIZE: f32 = 10.0;
const META_SIZE: f32 = 9.0;
const PILL_GAP: f32 = 6.0;
const THUMB_RADIUS: f32 = 8.0;
const ICON_SIZE: f32 = 20.0;
const CLOSE_ICON: f32 = 8.0;

/// La zona de soltar, relativa al cuerpo (D83).
const DROP_ZONE: Rect = Rect::new(30.0, 34.0, 360.0, 90.0);
const DROP_RADIUS: f32 = 14.0;
const DROP_SIZE: f32 = 12.0;

/// El violeta de la selección y de la zona de soltar.
pub const ACCENT: Color = palette::TASK_VIOLET;

/// Estado transitorio de la página.
#[derive(Debug, Default)]
pub struct ShelfUi {
    /// Desplazamiento de la tira, en dp.
    pub scroll: f32,
    pub selection: Selection,
    /// Hasta cuándo un clic en Clear vacía el Shelf (0: no está armado).
    pub clear_armed_until: f64,
    /// Vaciando: cuándo empezó, las tarjetas que había y el desplazamiento.
    /// El Shelf ya está vacío; esto solo dibuja su despedida (D86).
    pub clearing: Option<(f64, Vec<ShelfItem>, f32)>,
}

/// Lo que lleva hecho la animación de vaciar (0..1), o None al acabar.
fn clear_progress(started: f64, now: f64) -> Option<f32> {
    let t = now - started;
    (t < CLEAR_S).then(|| ((t / CLEAR_S) as f32).max(0.0))
}

/// La cara de una tarjeta: miniatura o icono, nombre y la línea de debajo.
fn card_face(c: &mut Canvas, card: Rect, name: &str, meta: &str, folder: bool, thumb: Option<&Image>) {
    let t = thumb_rect(card);
    c.fill_rrect(t, THUMB_RADIUS, Color::white(0.10));
    match thumb {
        Some(img) => c.image(img, t, THUMB_RADIUS),
        None => {
            let icon = if folder { Icon::Folder } else { Icon::File };
            c.icon(icon, Rect::from_center(t.center(), ICON_SIZE, ICON_SIZE), palette::TEXT_DIM);
        }
    }
    let name_r = Rect::new(card.x + 2.0, t.bottom() + 3.0, card.w - 4.0, 13.0);
    c.text(name, name_r, &TextStyle::new(NAME_SIZE).color(palette::TEXT).center().user());
    let meta_r = Rect::new(card.x + 2.0, name_r.bottom(), card.w - 4.0, 12.0);
    let st = TextStyle::new(META_SIZE).color(palette::TEXT_FAINT).center();
    // Tipo y tamaño ("DOCX · 45 KB") que no caben: sin el punto y, si tampoco,
    // solo el tamaño.
    let tight = meta.replace(" · ", " ");
    let short = [meta, &tight, meta.rsplit(" · ").next().unwrap_or(meta)];
    let meta = short.into_iter().find(|t| c.fits(t, &st, meta_r.w)).unwrap_or(short[2]);
    c.text(meta, meta_r, &st);
}

/// El nombre de una tarjeta y lo que dice su línea de debajo. Que falta se dice
/// siempre.
fn labels(item: &ShelfItem, info: Option<&PathInfo>, how: &ShownAs) -> (String, String) {
    let name = path_name(&item.path);
    let line = how.get(Thing::ShelfLine);
    let folder = item.kind == ItemKind::Folder || matches!(info, Some(PathInfo::Folder));
    let shown = if folder {
        &name
    } else {
        card_name(&name, how.get(Thing::ShelfName))
    };
    let shown = shown.to_string();
    let meta = match (item.kind, info) {
        (_, Some(PathInfo::Missing)) => MISSING.to_string(),
        _ if folder => {
            if line == 3 {
                String::new()
            } else {
                FOLDER.to_string()
            }
        }
        (_, Some(PathInfo::File(n))) => file_line(&name, Some(*n), line),
        _ => file_line(&name, None, line),
    };
    (shown, meta)
}

/// Lo que ocupan los archivos del Estante que se han podido mirar.
fn total_size(st: &AppState) -> u64 {
    let items = st.store.shelf.items.iter();
    items.map(|i| if let Some(PathInfo::File(n)) = info(st, i) { *n } else { 0 }).sum()
}

fn info<'a>(st: &'a AppState, item: &ShelfItem) -> Option<&'a PathInfo> {
    st.shelf_info.get(&item.path)
}

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, view: &View, body: Rect) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let now = ui.now;

    // Lo que ya no está en el Shelf sale de la selección.
    let order: Vec<u64> = st.store.shelf.items.iter().map(|i| i.id).collect();
    st.ui.shelf.selection.retain(&order);
    kit::disarm(&mut st.ui.shelf.clear_armed_until, now);
    // Nadie pide un frame cuando vence: lo pinta el próximo movimiento.
    ui.until(st.ui.shelf.clear_armed_until);

    // Un arrastre de archivos encima: solo la zona de soltar, con lo que
    // pasaría al soltar (D83).
    if let Some(v) = view.drop_zone {
        draw_drop_zone(ui, at(DROP_ZONE), v);
        return;
    }

    let n = order.len();
    let strip = at(STRIP);
    // Vaciando: las tarjetas que había suben y se funden (D86).
    if let Some((started, ghosts, ghost_scroll)) = &st.ui.shelf.clearing {
        if let Some(p) = clear_progress(*started, now) {
            ui.c.clip(strip);
            for i in visible_range(ghosts.len(), *ghost_scroll) {
                let item = &ghosts[i];
                let card = card_rect(body, i, *ghost_scroll).offset(0.0, -CLEAR_RISE * p);
                let info = info(st, item);
                let folder = item.kind == ItemKind::Folder || matches!(info, Some(PathInfo::Folder));
                let thumb = st.shelf_thumbs.get(&item.path).and_then(|t| t.clone());
                let (name, meta) = labels(item, info, &st.settings.shown_as);
                ui.c.with_alpha(1.0 - p, |c| card_face(c, card, &name, &meta, folder, thumb.as_ref()));
            }
            ui.c.unclip();
            ui.request_anim();
            return;
        }
        st.ui.shelf.clearing = None;
    }
    if n == 0 {
        st.ui.shelf.scroll = 0.0;
        st.ui.shelf.selection.exit();
        return kit::empty(ui, at(TOP_ROW), strip, Icon::Tray, &EMPTY);
    }

    // La rueda solo desplaza si no caben todas; si caben, cambia de página.
    if n > VISIBLE {
        let w = ui.wheel_in(strip);
        if w != 0.0 {
            st.ui.shelf.scroll = scroll_by(st.ui.shelf.scroll, w, n);
        }
    }
    st.ui.shelf.scroll = st.ui.shelf.scroll.clamp(0.0, max_scroll(n));
    let scroll = st.ui.shelf.scroll;

    // Las tarjetas, recortadas a la tira.
    let mut hovered: Option<usize> = None;
    let mut close_for: Option<(u64, Rect)> = None;
    let mut want = Vec::new();
    ui.c.clip(strip);
    for i in visible_range(n, scroll) {
        let item = &st.store.shelf.items[i];
        let card = card_rect(body, i, scroll);
        let id = item.id;
        let resp = ui.interact(wid_n("shelf.card", id), card.inset(1.0, 0.0), CursorKind::Hand);
        let close = close_rect(card);
        if resp.hovered || ui.hovered(close) {
            hovered = Some(i);
            close_for = Some((id, close));
        }
        let info = info(st, item);
        let missing = matches!(info, Some(PathInfo::Missing));
        let selected = st.ui.shelf.selection.contains(id);
        if resp.hovered {
            ui.c.fill_rrect(card.inset(1.0, -1.0), 8.0, Color::white(0.06));
        }
        let alpha = if missing { MISSING_ALPHA } else { 1.0 };
        let (name, meta) = labels(item, info, &st.settings.shown_as);
        let folder = item.kind == ItemKind::Folder || matches!(info, Some(PathInfo::Folder));
        // Miniaturas solo de los archivos a la vista que no faltan (D84).
        let thumb = if folder || missing {
            None
        } else {
            match st.shelf_thumbs.get(&item.path) {
                Some(t) => t.clone(),
                None => {
                    want.push(item.path.clone());
                    None
                }
            }
        };
        ui.c.with_alpha(alpha, |c| card_face(c, card, &name, &meta, folder, thumb.as_ref()));
        // Pulsada y movida 4 dp: sacarla, con las demás seleccionadas si lo
        // está (D85). Las que faltan no se sacan.
        if let Some((dx, dy)) = resp.drag {
            if dx * dx + dy * dy >= DRAG_START * DRAG_START && !missing {
                let ids = if selected {
                    order.iter().copied().filter(|i| st.ui.shelf.selection.contains(*i)).collect()
                } else {
                    vec![id]
                };
                st.cmds.push(Command::Shelf(ShelfCmd::DragOut(ids)));
            }
        }
        if selected {
            ui.c.stroke_rrect(thumb_rect(card).inset(-2.0, -2.0), THUMB_RADIUS + 2.0, ACCENT, 2.0);
        }
        if resp.clicked {
            let sel = &mut st.ui.shelf.selection;
            if ui.input.shift {
                sel.extend_to(id, &order);
            } else if sel.on || ui.input.ctrl {
                sel.toggle(id);
            } else if !missing {
                // Un clic abre con su programa; una que falta no hace nada.
                st.cmds.push(Command::Shelf(ShelfCmd::Open(id)));
            }
        }
    }
    ui.c.unclip();
    if !want.is_empty() {
        st.cmds.push(Command::Shelf(ShelfCmd::WantThumbs(want)));
    }

    // El ✕ de la tarjeta bajo el puntero, fuera del recorte: asoma por encima.
    if let Some((id, close)) = close_for.filter(|(_, r)| r.center().x >= strip.x && r.center().x <= strip.right()) {
        let resp = ui.button(wid_n("shelf.close", id), close);
        let fill = if resp.hovered { Color::white(0.40) } else { Color::white(0.28) };
        ui.c.fill_circle(close.center(), close.w / 2.0, fill);
        ui.c.icon(
            Icon::Close,
            Rect::from_center(close.center(), CLOSE_ICON, CLOSE_ICON),
            palette::TEXT,
        );
        if resp.clicked {
            st.cmds.push(Command::Shelf(ShelfCmd::Remove(vec![id])));
        }
    }

    // La fila de arriba.
    let row = at(TOP_ROW);
    let sel_on = st.ui.shelf.selection.on;
    let mut left = row.right();
    if sel_on {
        let done_r = kit::row_pill(ui, row, left, &DONE);
        if ui.pill(wid("shelf.done"), done_r, &DONE, None, PillStyle::Primary(ACCENT)).clicked {
            st.ui.shelf.selection.exit();
        }
        let remove_r = kit::row_pill(ui, row, done_r.x - PILL_GAP, &REMOVE);
        if ui.pill(wid("shelf.remove"), remove_r, &REMOVE, None, PillStyle::Utility).clicked {
            let ids = st.ui.shelf.selection.ids().to_vec();
            if !ids.is_empty() {
                st.cmds.push(Command::Shelf(ShelfCmd::Remove(ids)));
            }
            st.ui.shelf.selection.exit();
        }
        left = remove_r.x;
    } else {
        let until = &mut st.ui.shelf.clear_armed_until;
        let (clear_r, clear) = kit::armed_pill(ui, wid("shelf.clear"), row, CLEAR, until);
        if clear {
            // Se vacía ya; la página solo dibuja la despedida.
            st.ui.shelf.clearing = Some((now, st.store.shelf.items.clone(), scroll));
            st.cmds.push(Command::Shelf(ShelfCmd::Clear));
        }
        let select_r = kit::row_pill(ui, row, clear_r.x - PILL_GAP, &SELECT);
        if ui.pill(wid("shelf.select"), select_r, &SELECT, None, PillStyle::Utility).clicked {
            st.ui.shelf.selection.on = true;
        }
        left = select_r.x;
    }
    let label_r = Rect::new(row.x, row.y, (left - PILL_GAP - row.x).max(0.0), row.h);
    let (label, color) = match hovered {
        Some(i) => {
            let item = &st.store.shelf.items[i];
            // Entero, se vea como se vea en su tarjeta.
            let (name, m) = labels(item, info(st, item), &ShownAs::default());
            (if m.is_empty() { name } else { format!("{name} · {m}") }, palette::TEXT)
        }
        None if sel_on => (selected_label(st.ui.shelf.selection.ids().len()), ACCENT),
        None => {
            let how = st.settings.shown_as.get(Thing::ShelfCount);
            let size = if how == 2 { total_size(st) } else { 0 };
            let mut line = count_line(n, size, how);
            // Con los botones de un idioma largo, el tamaño puede no caber.
            if size > 0 && !ui.c.fits(&line, &TextStyle::new(ROW_SIZE), label_r.w) {
                line = count_line(n, 0, how);
            }
            (line, palette::TEXT_DIM)
        }
    };
    ui.c.text(&label, label_r, &TextStyle::new(ROW_SIZE).color(color));
}

/// La zona de soltar: violeta si cabe, naranja si no.
fn draw_drop_zone(ui: &mut Ui, zone: Rect, v: DropVerdict) {
    let color = if matches!(v, DropVerdict::Keep(_)) {
        ACCENT
    } else {
        palette::ORANGE
    };
    ui.c.fill_rrect(zone, DROP_RADIUS, color.with_alpha(0.10));
    ui.c.stroke_rrect(zone, DROP_RADIUS, color.mul_alpha(0.8), 1.5);
    let text = kit::empty_icon(ui, zone, Icon::Tray, color);
    if let Some(label) = drop_label(v) {
        ui.c.text(&label, text, &TextStyle::new(DROP_SIZE).color(color).center());
    }
}

/// Cuántas tarjetas hay elegidas: "1 elegido", "3 elegidos".
fn selected_label(n: usize) -> String {
    notchi_core::tn!("{n} selected", "{n} selected", n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_selected_is_singular() {
        assert_eq!(selected_label(1), "1 elegido");
        assert_eq!(selected_label(3), "3 elegidos");
    }

    #[test]
    fn clear_progress_runs_for_220_ms() {
        assert_eq!(clear_progress(10.0, 10.0), Some(0.0));
        assert_eq!(clear_progress(10.0, 10.11), Some(0.5));
        assert_eq!(clear_progress(10.0, 10.22), None);
        assert_eq!(clear_progress(10.0, 11.0), None);
    }
}
