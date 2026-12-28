//! La disposición de la ventana de ajustes (spec de ajustes, 5.2; D107):
//! la lista de secciones, las tarjetas con sus filas, el desplazamiento del
//! panel, el orden del foco del teclado y el dibujo de los monitores.

use crate::displays::PxRect;
use crate::geom::Rect;

/// Columna izquierda, alto de fila (con línea secundaria), radio de las
/// tarjetas y margen del panel (dp), como la Configuración de Rusty Files
/// (D145): una tarjeta por ajuste, de 52 dp o de 66 dp con explicación.
pub const SIDEBAR_W: f32 = 240.0;
pub const ROW_H: f32 = 52.0;
pub const ROW_H2: f32 = 66.0;
pub const CARD_R: f32 = 8.0;
pub const PAD: f32 = 28.0;
/// El buscador bajo el título de la columna (D166): dónde empieza y su alto.
pub const SEARCH_Y: f32 = 54.0;
pub const SEARCH_H: f32 = 32.0;
/// Bajo el buscador empieza la lista que se desplaza.
pub const LIST_TOP: f32 = 96.0;
/// Primera fila de la lista de secciones, alto y hueco de cada una.
pub const SIDEBAR_TOP: f32 = 104.0;
pub const SIDEBAR_ITEM_H: f32 = 36.0;
pub const SIDEBAR_GAP: f32 = 2.0;
/// Hueco entre las tarjetas de un mismo grupo y entre grupos, alto de una
/// línea de nota bajo un grupo.
pub const ROW_GAP: f32 = 4.0;
pub const CARD_GAP: f32 = 20.0;
pub const NOTE_LINE_H: f32 = 16.0;

/// El rótulo de cada grupo de la lista de secciones y el hueco de más que
/// lo separa del grupo de arriba.
pub const GROUP_LABEL_H: f32 = 28.0;
pub const GROUP_GAP: f32 = 10.0;

/// La lista de secciones colocada: un rótulo por grupo, las filas de todas
/// las secciones en orden y dónde acaba (para desplazarla).
#[derive(Clone, Debug, PartialEq)]
pub struct SidebarLayout {
    pub labels: Vec<Rect>,
    pub items: Vec<Rect>,
    pub bottom: f32,
}

/// Coloca la lista de secciones: `groups` dice cuántas secciones lleva
/// cada grupo, en orden. Sin desplazar (quien la pinta resta lo que haya
/// bajado).
pub fn sidebar_layout(groups: &[usize]) -> SidebarLayout {
    let x = 12.0;
    let w = SIDEBAR_W - 24.0;
    let mut y = SIDEBAR_TOP;
    let mut labels = Vec::with_capacity(groups.len());
    let mut items = Vec::new();
    let mut bottom = y;
    for (g, n) in groups.iter().enumerate() {
        if g > 0 {
            y += GROUP_GAP;
        }
        labels.push(Rect::new(x, y, w, GROUP_LABEL_H));
        y += GROUP_LABEL_H;
        bottom = y;
        for _ in 0..*n {
            items.push(Rect::new(x, y, w, SIDEBAR_ITEM_H));
            bottom = y + SIDEBAR_ITEM_H;
            y += SIDEBAR_ITEM_H + SIDEBAR_GAP;
        }
    }
    SidebarLayout { labels, items, bottom }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Plain,
    TwoLine,
}

/// Un grupo de tarjetas (una por fila) y las líneas de la nota de debajo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardSpec {
    pub rows: Vec<RowKind>,
    pub footer_lines: u32,
}

/// Coloca las tarjetas una bajo otra en el panel de ancho `width` (el
/// panel empieza en x = 0), a partir de `top`: devuelve la caja de cada
/// fila, la caja de cada tarjeta y el alto total del contenido.
pub fn lay_out(cards: &[CardSpec], width: f32, top: f32) -> (Vec<Vec<Rect>>, Vec<Rect>, f32) {
    let w = (width - 2.0 * PAD).max(0.0);
    let mut y = top;
    let mut rows = Vec::with_capacity(cards.len());
    let mut boxes = Vec::with_capacity(cards.len());
    for (i, card) in cards.iter().enumerate() {
        if i > 0 {
            y += CARD_GAP;
        }
        let start = y;
        let mut r = Vec::with_capacity(card.rows.len());
        for (j, kind) in card.rows.iter().enumerate() {
            if j > 0 {
                y += ROW_GAP;
            }
            let h = match kind {
                RowKind::Plain => ROW_H,
                RowKind::TwoLine => ROW_H2,
            };
            r.push(Rect::new(PAD, y, w, h));
            y += h;
        }
        boxes.push(Rect::new(PAD, start, w, y - start));
        rows.push(r);
        y += card.footer_lines as f32 * NOTE_LINE_H;
    }
    (rows, boxes, y + PAD)
}

/// El desplazamiento del panel, sin pasarse por arriba ni por abajo.
pub fn clamp_scroll(scroll: f32, content_h: f32, view_h: f32) -> f32 {
    scroll.clamp(0.0, (content_h - view_h).max(0.0))
}

/// El siguiente control con el foco del teclado (Tab, o Mayús+Tab si
/// `back`). `None` es la lista de secciones: la vuelta pasa por ella, para
/// que las flechas vuelvan a cambiar de sección.
pub fn next_focus(current: Option<usize>, count: usize, back: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match (current, back) {
        (None, false) => Some(0),
        (None, true) => Some(count - 1),
        (Some(i), false) => (i + 1 < count).then_some(i + 1),
        (Some(i), true) => i.checked_sub(1),
    }
}

/// El siguiente control cuando ninguno tiene el foco pero se sabe por dónde
/// iba: `gap` es el turno del que vendría después (un campo de texto, que no
/// lleva turno, o un control que ya no está). Tab va a ese; Mayús+Tab, al de
/// antes. Pasado un extremo, la lista de secciones, como `next_focus`.
pub fn resume_focus(gap: usize, count: usize, back: bool) -> Option<usize> {
    let gap = gap.min(count);
    if back {
        gap.checked_sub(1)
    } else {
        (gap < count).then_some(gap)
    }
}

/// Lo que hay que sumar al desplazamiento para que lo que va de `top` a
/// `bottom` se vea entero en una vista de `view_h` de alto, con aire; 0 si
/// ya se ve.
pub fn scroll_into_view(top: f32, bottom: f32, view_h: f32) -> f32 {
    if top < 12.0 {
        top - 24.0
    } else if bottom > view_h - 12.0 {
        bottom - view_h + 24.0
    } else {
        0.0
    }
}

/// Lo mismo para lo que enseña un enlace: si no cabe entero, se ve desde
/// donde empieza.
pub fn reveal_scroll(top: f32, bottom: f32, view_h: f32) -> f32 {
    scroll_into_view(top, bottom.min(top + view_h - 48.0), view_h)
}

/// Cuánto sube el panel al salir el aviso de abajo: lo justo para que lo que
/// se acaba de pulsar (`top` y `bottom`) no quede debajo, y nada si se sigue
/// viendo. Si subiera siempre, bajo el puntero quedaría otro botón.
pub fn notice_lift(pressed: Option<(f32, f32)>, useful_h: f32) -> f32 {
    pressed.map_or(0.0, |(top, bottom)| scroll_into_view(top, bottom, useful_h).max(0.0))
}

/// El valor siguiente de un contador (D107): sube o baja al múltiplo de
/// `step` más cercano en esa dirección (1 → 5 → 10, no 1 → 6 → 11),
/// dentro de `min` y `max`.
pub fn step_value(value: u32, up: bool, range: (u32, u32, u32)) -> u32 {
    let (min, max, step) = range;
    let step = step.max(1);
    let next = if up {
        (value / step + 1) * step
    } else {
        value.saturating_sub(1) / step * step
    };
    next.clamp(min, max.max(min))
}

/// Los rangos de "From" y "Until" del agua (D108): cada uno se para antes
/// del otro, así que nunca se cruzan ni se igualan.
pub fn water_hour_ranges(from: u8, to: u8) -> ((u32, u32), (u32, u32)) {
    let (from, to) = (from as u32, to as u32);
    ((0, to.saturating_sub(1)), ((from + 1).min(24), 24))
}

/// Los monitores (rectángulos en píxeles de pantalla: izquierda, arriba,
/// derecha, abajo) dibujados dentro de `area`, con su forma y su posición
/// relativa.
pub fn fit_monitors(rects: &[(i32, i32, i32, i32)], area: Rect) -> Vec<Rect> {
    if rects.is_empty() {
        return Vec::new();
    }
    let left = rects.iter().map(|r| r.0).min().unwrap_or(0) as f32;
    let top = rects.iter().map(|r| r.1).min().unwrap_or(0) as f32;
    let right = rects.iter().map(|r| r.2).max().unwrap_or(0) as f32;
    let bottom = rects.iter().map(|r| r.3).max().unwrap_or(0) as f32;
    let (bw, bh) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let k = (area.w / bw).min(area.h / bh);
    // Centrado dentro del área.
    let ox = area.x + (area.w - bw * k) / 2.0;
    let oy = area.y + (area.h - bh * k) / 2.0;
    rects
        .iter()
        .map(|r| {
            Rect::new(
                ox + (r.0 as f32 - left) * k,
                oy + (r.1 as f32 - top) * k,
                (r.2 - r.0) as f32 * k,
                (r.3 - r.1) as f32 * k,
            )
        })
        .collect()
}

/// Cuántas opciones enseña a la vez una lista desplegable; con más, la
/// lista se desplaza (la de idiomas tiene decenas, D171).
pub const MENU_MAX_ROWS: usize = 10;

/// Las filas que se ven de una lista de `n` opciones.
pub fn menu_visible(n: usize) -> usize {
    n.min(MENU_MAX_ROWS)
}

/// La primera fila a la vista para que `selected` se vea: si ya se ve, no
/// se mueve; si no, queda en el centro, sin pasarse del final.
pub fn menu_scroll_to(scroll: usize, selected: usize, n: usize) -> usize {
    let vis = menu_visible(n);
    let max = n - vis;
    if selected >= scroll && selected < scroll + vis {
        return scroll.min(max);
    }
    selected.saturating_sub(vis / 2).min(max)
}

/// La primera fila tras girar la rueda `wheel` muescas (+ = hacia arriba),
/// tres filas por muesca como en Windows.
pub fn menu_scrolled(scroll: usize, wheel: f32, n: usize) -> usize {
    let max = (n - menu_visible(n)) as f32;
    (scroll as f32 - (wheel * 3.0).round()).clamp(0.0, max) as usize
}

/// El tamaño de la ventana con el del texto (`by`), sin pasar del de la zona
/// de trabajo; una que ya la pasaba no encoge por eso.
pub fn zoomed_size((w, h): (i32, i32), by: f32, room: (i32, i32)) -> (i32, i32) {
    let one = |v: i32, most: i32| ((v as f32 * by).round() as i32).min(most.max(v));
    (one(w, room.0), one(h, room.1))
}

/// La ventana agrandada o encogida alrededor de su centro, dentro de `work`
/// (píxeles).
pub fn zoomed(r: PxRect, by: f32, work: PxRect) -> PxRect {
    let (w, h) = zoomed_size(
        (r.right - r.left, r.bottom - r.top),
        by,
        (work.right - work.left, work.bottom - work.top),
    );
    let put = |from: i32, to: i32, len: i32, lo: i32, hi: i32| ((from + to - len) / 2).min(hi - len).max(lo);
    let left = put(r.left, r.right, w, work.left, work.right);
    let top = put(r.top, r.bottom, h, work.top, work.bottom);
    PxRect {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_size_grows_the_window_about_its_centre_inside_the_screen() {
        let px = |left, top, right, bottom| PxRect { left, top, right, bottom };
        let work = px(0, 0, 1920, 1040);
        let r = px(520, 220, 1400, 820);
        assert_eq!(zoomed(r, 1.0, work), r);
        assert_eq!(zoomed(r, 1.25, work), px(410, 145, 1510, 895));
        let small = zoomed(r, 0.87, work);
        assert_eq!((small.left + small.right, small.top + small.bottom), (1920, 1040));
        // Pegada a un borde no se sale, y más grande que la pantalla, tampoco.
        assert_eq!(zoomed(px(1040, 440, 1920, 1040), 1.25, work), px(820, 290, 1920, 1040));
        assert_eq!(zoomed(px(0, 0, 1050, 720), 1.25, px(0, 0, 1366, 728)), px(0, 0, 1313, 728));
        assert_eq!(
            zoomed_size((2000, 500), 1.0, (1366, 728)),
            (2000, 500),
            "la que ya no cabía se queda"
        );
    }

    #[test]
    fn a_long_menu_shows_ten_rows_and_scrolls_to_the_chosen_one() {
        assert_eq!(menu_visible(3), 3);
        assert_eq!(menu_visible(70), MENU_MAX_ROWS);
        // Corta: nunca se desplaza.
        assert_eq!(menu_scroll_to(0, 2, 3), 0);
        assert_eq!(menu_scroll_to(5, 2, 3), 0);
        // Larga: la elegida a la vista se queda donde está.
        assert_eq!(menu_scroll_to(0, 9, 70), 0);
        assert_eq!(menu_scroll_to(20, 25, 70), 20);
        // Fuera de la vista: al centro, sin pasarse del final.
        assert_eq!(menu_scroll_to(0, 30, 70), 25);
        assert_eq!(menu_scroll_to(0, 69, 70), 60);
        assert_eq!(menu_scroll_to(40, 3, 70), 0);
    }

    #[test]
    fn the_wheel_moves_a_long_menu_three_rows_per_notch_within_its_ends() {
        assert_eq!(menu_scrolled(0, -1.0, 70), 3);
        assert_eq!(menu_scrolled(10, 1.0, 70), 7);
        assert_eq!(menu_scrolled(1, 1.0, 70), 0);
        assert_eq!(menu_scrolled(59, -2.0, 70), 60);
        assert_eq!(menu_scrolled(0, -5.0, 4), 0, "una lista corta no se mueve");
    }

    #[test]
    fn the_search_field_sits_between_the_title_and_the_list() {
        // El título va de 16 a 48 dp; el buscador, debajo; la lista, después.
        assert!(SEARCH_Y >= 48.0);
        assert!(SEARCH_Y + SEARCH_H + 8.0 <= LIST_TOP);
        assert!(LIST_TOP < SIDEBAR_TOP, "el primer rótulo no queda tapado");
        assert_eq!(SIDEBAR_TOP - LIST_TOP, 8.0, "como antes del buscador (52 y 60)");
    }

    #[test]
    fn sidebar_layout_groups_labels_and_items() {
        let l = sidebar_layout(&[6, 8, 3]);
        assert_eq!(l.labels.len(), 3);
        assert_eq!(l.items.len(), 17);
        assert_eq!(l.labels[0].y, SIDEBAR_TOP);
        assert_eq!(l.items[0].y, SIDEBAR_TOP + GROUP_LABEL_H);
        // Cada fila 38 dp más abajo dentro de su grupo.
        assert!((l.items[1].y - l.items[0].y - (SIDEBAR_ITEM_H + SIDEBAR_GAP)).abs() < 1e-4);
        // Antes de cada rótulo, salvo el primero, GROUP_GAP más.
        let end0 = l.items[5].bottom() + SIDEBAR_GAP;
        assert!((l.labels[1].y - (end0 + GROUP_GAP)).abs() < 1e-4);
        assert_eq!(l.items[6].y, l.labels[1].bottom());
        assert_eq!(l.items[14].y, l.labels[2].bottom());
        assert!((l.bottom - l.items[16].bottom()).abs() < 1e-4);
        // Nada se solapa y todo cabe en la columna.
        let mut all: Vec<Rect> = l.labels.iter().chain(&l.items).copied().collect();
        all.sort_by(|a, b| a.y.total_cmp(&b.y));
        for w in all.windows(2) {
            assert!(w[1].y >= w[0].bottom() - 1e-4, "{:?} pisa {:?}", w[1], w[0]);
        }
        assert!(all.iter().all(|r| r.x >= 0.0 && r.right() <= SIDEBAR_W));
        // Un grupo vacío deja su rótulo sin filas.
        let e = sidebar_layout(&[2, 0, 1]);
        assert_eq!(e.items.len(), 3);
        assert_eq!(e.items[2].y, e.labels[2].bottom());
    }

    #[test]
    fn rows_never_overlap() {
        let cards = vec![
            CardSpec {
                rows: vec![RowKind::TwoLine, RowKind::Plain, RowKind::Plain, RowKind::Plain, RowKind::TwoLine],
                footer_lines: 1,
            },
            CardSpec {
                rows: vec![RowKind::Plain, RowKind::Plain],
                footer_lines: 0,
            },
            CardSpec {
                rows: vec![RowKind::Plain; 3],
                footer_lines: 2,
            },
        ];
        let width = 880.0 - SIDEBAR_W;
        let (rows, boxes, h) = lay_out(&cards, width, 70.0);
        assert_eq!(rows.len(), 3);
        assert_eq!(boxes.len(), 3);
        let all: Vec<Rect> = rows.iter().flatten().copied().collect();
        for w in all.windows(2) {
            assert!(w[1].y >= w[0].bottom() - 1e-4, "{w:?}");
        }
        assert!(all.iter().all(|r| r.x >= PAD && r.right() <= width - PAD + 1e-4));
        assert_eq!(rows[0][0].h, ROW_H2);
        assert_eq!(rows[0][1].h, ROW_H);
        for (b, r) in boxes.iter().zip(&rows) {
            assert!((b.y - r[0].y).abs() < 1e-4 && (b.bottom() - r.last().unwrap().bottom()).abs() < 1e-4);
        }
        assert!(h >= boxes[2].bottom() + 2.0 * NOTE_LINE_H);
    }

    #[test]
    fn each_row_is_its_own_card_with_a_gap() {
        let cards = vec![
            CardSpec {
                rows: vec![RowKind::Plain, RowKind::TwoLine],
                footer_lines: 0,
            },
            CardSpec {
                rows: vec![RowKind::Plain],
                footer_lines: 0,
            },
        ];
        let (rows, _, _) = lay_out(&cards, 640.0, 80.0);
        assert!((rows[0][1].y - (rows[0][0].bottom() + ROW_GAP)).abs() < 1e-4, "dentro del grupo");
        assert!((rows[1][0].y - (rows[0][1].bottom() + CARD_GAP)).abs() < 1e-4, "entre grupos");
    }

    #[test]
    fn scroll_stays_in_range() {
        assert_eq!(clamp_scroll(-5.0, 900.0, 520.0), 0.0);
        assert_eq!(clamp_scroll(1000.0, 900.0, 520.0), 380.0);
        assert_eq!(clamp_scroll(50.0, 300.0, 520.0), 0.0, "si cabe, no se desplaza");
    }

    #[test]
    fn focus_cycles_both_ways() {
        assert_eq!(next_focus(None, 4, false), Some(0));
        assert_eq!(next_focus(Some(3), 4, false), None, "tras el último, la lista de secciones");
        assert_eq!(next_focus(Some(0), 4, true), None);
        assert_eq!(next_focus(None, 4, true), Some(3));
        assert_eq!(next_focus(Some(1), 4, false), Some(2));
        assert_eq!(next_focus(Some(1), 0, false), None);
    }

    #[test]
    fn steps_land_on_the_grid() {
        assert_eq!(step_value(25, true, (1, 120, 5)), 30);
        assert_eq!(step_value(1, true, (1, 120, 5)), 5);
        assert_eq!(step_value(5, false, (1, 120, 5)), 1);
        assert_eq!(step_value(23, false, (1, 120, 5)), 20);
        assert_eq!(step_value(23, true, (1, 120, 5)), 25);
        assert_eq!(step_value(120, true, (1, 120, 5)), 120);
        assert_eq!(step_value(1, false, (1, 120, 5)), 1);
        assert_eq!(step_value(9, true, (0, 23, 1)), 10);
    }

    #[test]
    fn water_hours_never_cross() {
        let ((fmin, fmax), (tmin, tmax)) = water_hour_ranges(21, 22);
        assert_eq!((fmin, fmax), (0, 21), "From no llega a Until");
        assert_eq!((tmin, tmax), (22, 24), "Until llega a las 24");
    }

    #[test]
    fn fit_monitors_keeps_shape_and_order() {
        let mons = [(0, 0, 1920, 1080), (1920, 0, 3840, 1080)];
        let area = Rect::new(10.0, 10.0, 400.0, 150.0);
        let r = fit_monitors(&mons, area);
        assert_eq!(r.len(), 2);
        assert!(r[0].x < r[1].x, "el de la izquierda a la izquierda");
        assert!((r[0].w / r[0].h - 16.0 / 9.0).abs() < 0.01, "sin deformar");
        assert!(r.iter().all(|m| m.x >= area.x - 1e-3
            && m.right() <= area.right() + 1e-3
            && m.y >= area.y - 1e-3
            && m.bottom() <= area.bottom() + 1e-3));
        assert!(fit_monitors(&[], area).is_empty());
    }

    #[test]
    fn tab_continues_from_a_text_field_or_a_gone_control() {
        // El hueco está entre el control 2 y el 3.
        assert_eq!(resume_focus(3, 6, false), Some(3));
        assert_eq!(resume_focus(3, 6, true), Some(2));
        // En los extremos, a la lista de secciones.
        assert_eq!(resume_focus(0, 6, true), None);
        assert_eq!(resume_focus(6, 6, false), None);
        // La sección encogió: vale el final.
        assert_eq!(resume_focus(9, 6, true), Some(5));
        assert_eq!(resume_focus(9, 6, false), None);
        assert_eq!(resume_focus(0, 0, false), None);
    }

    #[test]
    fn scrolling_to_a_control_only_moves_what_is_needed() {
        assert_eq!(scroll_into_view(100.0, 132.0, 600.0), 0.0);
        assert_eq!(scroll_into_view(-40.0, -8.0, 600.0), -64.0);
        assert_eq!(scroll_into_view(580.0, 612.0, 600.0), 36.0);
        // Con el aviso de abajo, la vista útil es más corta.
        assert_eq!(scroll_into_view(540.0, 572.0, 544.0), 52.0);
    }

    #[test]
    fn a_link_shows_the_whole_row_or_the_start_of_what_does_not_fit() {
        assert_eq!(reveal_scroll(100.0, 152.0, 600.0), 0.0);
        assert_eq!(reveal_scroll(580.0, 632.0, 600.0), 56.0);
        // Un bloque más alto que la vista: su principio, no su final.
        assert_eq!(reveal_scroll(580.0, 1580.0, 600.0), 556.0);
        assert_eq!(reveal_scroll(24.0, 1024.0, 600.0), 0.0);
    }

    #[test]
    fn a_notice_only_moves_the_panel_if_it_covers_what_was_pressed() {
        // Perfiles: "Usar" de Ligero, lejos del aviso, se queda bajo el
        // puntero. Si el panel subiera, quedaría el "Usar" del siguiente.
        assert_eq!(notice_lift(Some((360.0, 392.0)), 505.0), 0.0);
        // Con el botón debajo del aviso, lo justo para verlo.
        assert_eq!(notice_lift(Some((510.0, 542.0)), 505.0), 61.0);
        // Nunca baja el panel, y sin nada pulsado no se mueve.
        assert_eq!(notice_lift(Some((-10.0, 22.0)), 505.0), 0.0);
        assert_eq!(notice_lift(None, 505.0), 0.0);
    }
}
