//! La cabecera común de las páginas (sección 5.6 del diseño): barra de
//! estado arriba (batería, fecha y hora; sitio para el ecualizador a la
//! derecha), puntos de página abajo que al pasar el ratón se convierten en
//! una barra de iconos, y flechas laterales para cambiar de página.

use crate::activities::{battery_color, device_level, draw_battery_ring, RING_D};
use crate::commands::Command;
use crate::gfx::TextStyle;
use crate::icons::Icon;
use crate::pages::PageKind;
use crate::state::{AppState, View};
use crate::ui::{wid, wid_n, Ui};
use crate::winfmt;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::percent;
use notchi_core::shown_as::Thing;
use notchi_core::spring::Spring;

/// Fila superior: centro vertical.
const TOP_Y: f32 = 18.0;
/// Fila de puntos: centro vertical y centro horizontal (en dp desde el cuerpo).
const DOTS_Y: f32 = 133.0;
const DOTS_X: f32 = 210.0;
/// Punto inactivo, activo y hueco entre puntos.
const DOT: f32 = 3.6;
const DOT_ACTIVE: f32 = 15.0;
pub const DOT_GAP: f32 = 4.5;
const DOT_H: f32 = 3.6;
/// La placa de los puntos: su alto y lo que sobra a cada lado.
const PLATE_H: f32 = 11.0;
const PLATE_PAD: f32 = 6.0;
/// Barra de iconos (al pasar sobre los puntos): botón y hueco.
pub const ICON_BTN: f32 = 22.0;
pub const ICON_GAP: f32 = 8.0;
const ICON_SIZE: f32 = 14.0;
/// Lo más ancha que puede ser, con su fondo dentro de la página de 420.
const ICON_BAR_MAX: f32 = 396.0;
/// Flechas laterales: diámetro y centros (en la fila superior, para que la
/// carátula de Música no las pise).
const ARROW: f32 = 22.0;
const ARROW_Y: f32 = 18.0;
const ARROW_LEFT_X: f32 = 22.0;
const ARROW_RIGHT_X: f32 = 395.0;
/// Zona en la que pasar el ratón despliega la barra de iconos.
/// Media anchura y media altura de la zona que despliega la barra de iconos.
const DOTS_HOVER_HALF: (f32, f32) = (90.0, 12.0);
/// Ancho de página para el que están pensadas las posiciones fijas.
const BASE_W: f32 = 420.0;
/// Centro de la batería en la página de 420, y lo que hay hasta la fecha.
const BATTERY_X: f32 = 146.0;
const DATE_GAP: f32 = 17.0;
/// Entre la fecha y la hora, y entre la hora y la flecha.
const TIME_GAP: f32 = 6.0;
/// En modo Letras, el centro de la batería: su borde izquierdo en la columna
/// de texto de Música (x=100), a la derecha de la carátula (D118).
const LYRICS_BATTERY_X: f32 = 100.0 + crate::activities::RING_D / 2.0;

/// Hueco entre los anillos de dispositivo, y hasta el del PC.
pub const DEVICE_RING_GAP: f32 = 4.0;
/// En la barra caben dos dispositivos; el resto va como "+N" (spec de
/// dispositivos, 6.1).
pub const BAR_DEVICES: usize = 2;
/// Ancho del "+N".
const MORE_W: f32 = 18.0;
/// El icono de un dispositivo con su cifra detrás, y entre los dos
/// (`Thing::HeaderDevices`).
const CELL_ICON: f32 = 10.0;
const CELL_GAP: f32 = 3.0;
/// Lo más a la izquierda que llegan los anillos: a 8 dp de la flecha.
const RINGS_MIN_X: f32 = ARROW_LEFT_X + ARROW / 2.0 + 8.0;
/// Dónde acaba la carátula de la página Música.
const ART_RIGHT: f32 = 22.0 + notchi_core::music_layout::ART;
/// Hasta el primer anillo; con 4 dp pisaba la carátula de Música.
const MORE_GAP: f32 = 2.0;

/// Dónde acaban (a la derecha) los anillos de dispositivo: junto al del PC, o
/// en su sitio si el PC no tiene batería.
pub fn device_rings_right(pc_ring: bool) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    if pc_ring {
        BATTERY_X - r - DEVICE_RING_GAP
    } else {
        BATTERY_X + r
    }
}

/// Dónde va cada anillo de dispositivo (de izquierda a derecha) y el "+N"
/// con su número.
pub struct DeviceBar {
    pub rings: Vec<Rect>,
    pub more: Option<(Rect, usize)>,
}

/// Los anillos (o lo que se haya elegido, de ancho `cell`) de `count`
/// dispositivos y el "+N" de `overflow` más, acabando en `right` (dp desde el
/// cuerpo). Nada pasa a la izquierda de `min_x`: los que no caben se suman al
/// "+N".
pub fn device_ring_rects(right: f32, (cy, min_x): (f32, f32), (count, cell): (usize, f32), overflow: usize) -> DeviceBar {
    let width = |n: usize, more: usize| {
        let rings = n as f32 * cell + n.saturating_sub(1) as f32 * DEVICE_RING_GAP;
        rings + if more > 0 { MORE_W + MORE_GAP } else { 0.0 }
    };
    let (mut n, mut more) = (count, overflow);
    while n > 0 && right - width(n, more) < min_x {
        n -= 1;
        more += 1;
    }
    let mut x = right - width(n, 0);
    let rings = (0..n)
        .map(|_| {
            let r = Rect::new(x, cy - RING_D / 2.0, cell, RING_D);
            x += cell + DEVICE_RING_GAP;
            r
        })
        .collect::<Vec<_>>();
    let left = rings.first().map_or(right, |r| r.x);
    let more = (more > 0).then(|| (Rect::new(left - MORE_GAP - MORE_W, cy - 10.0, MORE_W, 20.0), more));
    DeviceBar { rings, more }
}

/// El icono de su tipo o, cargando, el rayo.
fn device_glyph(d: &notchi_core::devices::Device) -> Icon {
    if device_level(d, 0).0 {
        Icon::Bolt
    } else {
        crate::activities::device_icon(d.kind)
    }
}

/// El anillo de un dispositivo: como el del PC (rojo con poca batería, rayo
/// cargando), con el icono de su tipo dentro; atenuado si duerme.
pub fn draw_device_ring(ui: &mut Ui, d: &notchi_core::devices::Device, c: Point, threshold: u8) {
    let alpha = if d.asleep { 0.45 } else { 1.0 };
    let r = crate::activities::RING_D / 2.0;
    let (_, pct, fill) = device_level(d, threshold);
    let fill = fill.with_alpha(alpha);
    let frac = pct.unwrap_or(0) as f32 / 100.0;
    ui.c.ring(c, r, 2.0, frac, fill.with_alpha(0.28 * alpha), fill);
    ui.c.icon(device_glyph(d), Rect::from_center(c, 8.0, 8.0), Color::white(0.95 * alpha));
}

/// Estado animado de la cabecera, dentro de `PageUiState`.
#[derive(Clone, Debug)]
pub struct HeaderUi {
    /// Ancho de cada punto: uno por página que se ve, en su orden (con 5
    /// fijos, la sexta, Apps, se salía y la app caía al abrirse, D127).
    dots: Vec<Spring>,
    /// 0 = puntos, 1 = barra de iconos.
    pub reveal: Spring,
    pub last_t: f64,
}

impl Default for HeaderUi {
    fn default() -> Self {
        Self {
            dots: Vec::new(),
            reveal: Spring::smooth(0.0),
            last_t: 0.0,
        }
    }
}

/// Centro x de la flecha derecha para un cuerpo de ancho `body_w` (dp, relativo al cuerpo).
pub fn arrow_right_x(body_w: f32) -> f32 {
    ARROW_RIGHT_X + (body_w - BASE_W)
}

/// Centro x de la fila de puntos para un cuerpo de ancho `body_w`.
pub fn dots_x(body_w: f32) -> f32 {
    DOTS_X + center_shift(body_w)
}

/// Cuánto se desplaza la barra de estado: nada en la página de 420; en el
/// modo Letras, a la columna de texto de la izquierda, alineada con el título
/// (centrada sobre la columna caía encima de la carátula; D118).
pub fn status_shift(body_w: f32) -> f32 {
    if body_w > BASE_W {
        LYRICS_BATTERY_X - BATTERY_X
    } else {
        0.0
    }
}

/// Dónde empieza lo que haya más a la izquierda en la barra de estado de la
/// página de 420: el "+N" o el primer anillo de dispositivo, el anillo del PC
/// o la fecha.
fn status_left(pc_ring: bool, devices: Option<&DeviceBar>) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    let pc = if pc_ring { BATTERY_X - r } else { BATTERY_X + DATE_GAP };
    devices.map_or(pc, |b| b.more.map(|m| m.0.x).or(b.rings.first().map(|r| r.x)).unwrap_or(pc))
}

/// Cuánto se desplaza la barra de estado con un vídeo en la página Música:
/// lo justo para que nada pise la miniatura, alineada con el título (D158).
fn video_shift(left: f32) -> f32 {
    (notchi_core::music_layout::VIDEO_TEXT_X - left).max(0.0)
}

/// Lo que hay para el texto de la fecha y la hora, desde la fecha hasta la
/// flecha derecha, cuyo centro está `to_arrow` más allá. En el modo Letras no
/// más que en la página de 420: a la derecha va la letra.
fn status_room(to_arrow: f32) -> f32 {
    (to_arrow - ARROW / 2.0 - TIME_GAP).min(ARROW_RIGHT_X - BATTERY_X - DATE_GAP - ARROW / 2.0 - TIME_GAP) - TIME_GAP
}

/// Lo que ocupan la fecha y la hora en `room`: la hora, entera hasta la mitad;
/// a la fecha se le corta lo que falte.
fn status_widths(room: f32, date: f32, time: f32) -> (f32, f32) {
    let time = time.min((room / 2.0).max(room - date));
    (date.min(room - time).max(0.0), time.max(0.0))
}

/// Cuánto se desplaza lo que va centrado (barra de estado, puntos) en un
/// cuerpo más ancho que la página de 420 (el modo Letras).
fn center_shift(body_w: f32) -> f32 {
    (body_w - BASE_W) / 2.0
}

/// Dónde empieza cada punto (x) para que la fila, con esos anchos, quede centrada en `cx`.
pub fn dot_lefts(cx: f32, widths: &[f32]) -> Vec<f32> {
    let total: f32 = widths.iter().sum::<f32>() + DOT_GAP * widths.len().saturating_sub(1) as f32;
    let mut x = cx - total / 2.0;
    widths
        .iter()
        .map(|w| {
            let left = x;
            x += w + DOT_GAP;
            left
        })
        .collect()
}

/// La zona que despliega la barra de iconos y la mantiene abierta: la de
/// siempre (±90 dp alrededor de los puntos) o, si la barra de `pages`
/// páginas y el engranaje es más ancha, toda la barra con su fondo. Si no,
/// ir al engranaje o al primer icono la cerraba.
fn dots_hover_zone(body: Rect, pages: usize) -> Rect {
    let (hw, hh) = DOTS_HOVER_HALF;
    let r = icon_bar_rects(0.0, 0.0, pages);
    let bar_half = r[r.len() - 1].right() + 6.0;
    let hw = hw.max(bar_half);
    Rect::new(body.x + dots_x(body.w) - hw, body.y + DOTS_Y - hh, hw * 2.0, hh * 2.0)
}

/// Donde van los puntos y los iconos de su barra: lo que hay debajo decide si
/// llevan placa (D613).
pub fn foot(body: Rect, pages: usize) -> Rect {
    let r = icon_bar_rects(body.x + dots_x(body.w), body.y + DOTS_Y, pages);
    let (x, right) = (r[0].x, r[r.len() - 1].right());
    Rect::new(x, body.y + DOTS_Y - ICON_SIZE / 2.0, right - x, ICON_SIZE)
}

/// Los botones de la barra de iconos (uno por página encendida y el
/// engranaje), centrados en `cx`. Con muchos se juntan, y si aun así no
/// caben entre los bordes de la página, se estrechan (D194).
pub fn icon_bar_rects(cx: f32, cy: f32, pages: usize) -> Vec<Rect> {
    let n = pages + 1;
    let w = (ICON_BAR_MAX / n as f32).min(ICON_BTN);
    let gap = ((ICON_BAR_MAX - n as f32 * w) / (n as f32 - 1.0)).clamp(0.0, ICON_GAP);
    let total = n as f32 * w + (n as f32 - 1.0) * gap;
    (0..n)
        .map(|i| Rect::new(cx - total / 2.0 + i as f32 * (w + gap), cy - ICON_BTN / 2.0, w, ICON_BTN))
        .collect()
}

/// Dibuja la cabecera, los puntos (o la barra de iconos) y las flechas, y
/// pide el cambio de página que el usuario haya pulsado.
pub fn draw(ui: &mut Ui, st: &mut AppState, view: &View, body: Rect) {
    let page = view.page;
    // Solo las páginas encendidas en los ajustes (D105).
    let pages = crate::pages::enabled_pages(&st.settings, view.without);
    // --- barra de estado
    let cy = body.y + TOP_Y;
    let lyrics = body.w > BASE_W;
    // En el modo Letras no hay sitio a la izquierda (la carátula).
    let video = page == PageKind::Music && st.media.as_ref().is_some_and(|m| m.is_video());
    // Con cifras, a la derecha de la carátula de una canción.
    let song = page == PageKind::Music && !video;
    let bar = if lyrics { None } else { device_bar(ui, st, song) };
    let shift = if video && !lyrics {
        video_shift(status_left(has_pc_ring(st), bar.as_ref()))
    } else {
        status_shift(body.w)
    };
    let battery = Point::new(body.x + shift + BATTERY_X, cy);
    let battery_w = draw_battery(ui, st, battery, bar.is_some());
    if let Some(bar) = bar {
        draw_device_rings(ui, st, &bar, Point::new(body.x + shift, body.y));
    }
    let how = st.settings.shown_as.get(Thing::HeaderDate);
    let mut date = match how {
        1 => winfmt::date_long(&st.local, st.settings.date_format),
        _ => winfmt::date_as(&st.local, how),
    };
    let time = winfmt::time_short(&st.local);
    let date_st = TextStyle::footnote().color(palette::TEXT_DIM);
    let time_st = TextStyle::footnote().weight(crate::gfx::Weight::Semibold).tabular();
    let x0 = body.x + shift + BATTERY_X + DATE_GAP + battery_w;
    let tw = ui.c.measure(&time, &time_st, 400.0).0 + 2.0;
    let mut dw = ui.c.measure(&date, &date_st, 400.0).0;
    let room = status_room(body.x + arrow_right_x(body.w) - x0).min(status_room(f32::MAX) - battery_w);
    // La larga del notch cerrado no entra en la columna de la letra.
    let room = if lyrics && how == 1 {
        room.min(body.x + notchi_core::music_layout::LYRICS_SPLIT_X - x0 - TIME_GAP)
    } else {
        room
    };
    // Un patrón propio puede ser largo (D195): si no cabe, en números.
    if dw + tw > room && !date.is_empty() {
        date = winfmt::date_numeric(&st.local);
        dw = ui.c.measure(&date, &date_st, 400.0).0;
    }
    let (dw, tw) = status_widths(room, dw, tw);
    let date_gap = if date.is_empty() { 0.0 } else { TIME_GAP };
    ui.c.text(&date, Rect::new(x0, cy - 10.0, dw + 2.0, 20.0), &date_st);
    ui.c.text(&time, Rect::new(x0 + dw + date_gap, cy - 10.0, tw, 20.0), &time_st);

    // --- flechas laterales
    let arrow = |ui: &mut Ui, id: &str, x: f32, icon: Icon| -> bool {
        let r = Rect::from_center(Point::new(body.x + x, body.y + ARROW_Y), ARROW, ARROW);
        ui.c.fill_circle(r.center(), ARROW / 2.0, Color::white(0.28));
        ui.icon_button(wid(id), r, icon, palette::TEXT, 12.0).clicked
    };
    if pages.first() != Some(&page) && arrow(ui, "hdr.prev", ARROW_LEFT_X, Icon::ChevronLeft) {
        st.cmd(Command::SetPage(page.prev_on(&st.settings, view.without)));
    }
    if pages.last() != Some(&page) && arrow(ui, "hdr.next", arrow_right_x(body.w), Icon::ChevronRight) {
        st.cmd(Command::SetPage(page.next_on(&st.settings, view.without)));
    }

    // --- puntos y barra de iconos
    let now = ui.now;
    let h = &mut st.ui.header;
    let dt = if h.last_t == 0.0 {
        1.0 / 60.0
    } else {
        (now - h.last_t).clamp(0.0, 0.05) as f32
    };
    h.last_t = now;
    // Con más páginas que las de siempre (contadores propios), la barra entera
    // solo cuenta ya abierta: cerrada taparía los botones de Música.
    let wide = if h.reveal.value > 0.5 {
        pages.len()
    } else {
        pages.len().min(PageKind::ALL.len())
    };
    let hover_zone = dots_hover_zone(body, wide);
    let hovered = ui.hovered(hover_zone);
    h.reveal.set_target(if hovered { 1.0 } else { 0.0 });
    h.reveal.step(dt);
    h.dots.resize(pages.len(), Spring::smooth(DOT));
    for (p, s) in pages.iter().zip(&mut h.dots) {
        s.set_target(if *p == page { DOT_ACTIVE } else { DOT });
        s.step(dt);
    }
    let k = h.reveal.value.clamp(0.0, 1.0);
    let widths: Vec<f32> = h.dots.iter().map(|d| d.value.max(DOT)).collect();
    let moving = !h.reveal.is_settled_eps(0.002) || h.dots.iter().any(|s| !s.is_settled());
    if moving {
        ui.request_anim();
    }
    let dots_y = body.y + DOTS_Y;
    let cx = body.x + dots_x(body.w);
    // Sobre una franja del color de la tinta no se verían: una placa del
    // contrario, que crece con la barra de iconos (D613).
    if view.plate > 0.0 {
        let r = icon_bar_rects(cx, dots_y, pages.len());
        let dots = widths.iter().sum::<f32>() + DOT_GAP * widths.len().saturating_sub(1) as f32 + 2.0 * PLATE_PAD;
        let w = dots + (r[r.len() - 1].right() - r[0].x + 12.0 - dots) * k;
        let h = PLATE_H + (ICON_BTN + 4.0 - PLATE_H) * k;
        let under = if ui.c.light_ground() {
            Color::white(view.plate)
        } else {
            Color::black(view.plate)
        };
        let plate = Rect::from_center(Point::new(cx, dots_y), w, h);
        ui.c.unthemed(|c| c.fill_rrect(plate, h / 2.0, under));
    }
    // Puntos (se desvanecen cuando aparece la barra de iconos).
    if k < 0.999 {
        let lefts = dot_lefts(cx, &widths);
        for (i, w) in widths.iter().enumerate() {
            let active = pages[i] == page;
            let c = if active { Color::white(1.0) } else { Color::white(0.45) };
            ui.c.fill_rrect(
                Rect::new(lefts[i], dots_y - DOT_H / 2.0, *w, DOT_H),
                DOT_H / 2.0,
                c.mul_alpha(1.0 - k),
            );
        }
        // Un botón invisible sobre los puntos para que el cursor cambie y se pueda saltar de página al clicar uno.
        let _ = ui.button(wid("hdr.dots"), hover_zone);
    }
    // Barra de iconos.
    if k > 0.001 {
        let rects = icon_bar_rects(cx, dots_y, pages.len());
        ui.c.with_alpha(k, |c| {
            c.fill_rrect(
                Rect::new(
                    rects[0].x - 6.0,
                    dots_y - ICON_BTN / 2.0 - 2.0,
                    rects[rects.len() - 1].right() - rects[0].x + 12.0,
                    ICON_BTN + 4.0,
                ),
                (ICON_BTN + 4.0) / 2.0,
                // Con la placa ya se ve el fondo, y aclararla le quitaría contraste.
                Color::white(0.08 * (1.0 - 3.0 * view.plate).max(0.0)),
            )
        });
        let mut go: Option<PageKind> = None;
        for (i, p) in pages.iter().enumerate() {
            let color = if *p == page { palette::TEXT } else { palette::TEXT_FAINT };
            let resp = ui.icon_button(
                wid_n("hdr.icon", i as u64),
                rects[i],
                p.icon(&st.settings),
                color.mul_alpha(k),
                ICON_SIZE,
            );
            if resp.clicked && *p != page {
                go = Some(*p);
            }
        }
        // El engranaje: abre la ventana de ajustes (D106).
        let gear = rects[rects.len() - 1];
        if ui
            .icon_button(wid("hdr.gear"), gear, Icon::Gear, palette::TEXT_FAINT.mul_alpha(k), ICON_SIZE)
            .clicked
        {
            st.cmd(Command::OpenSettings);
        }
        if let Some(p) = go {
            st.cmd(Command::SetPage(p));
        }
    }
}

/// El rectángulo que cubre `a` y `b`.
fn hull(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// Si la barra de estado lleva el anillo de la batería del PC.
fn has_pc_ring(st: &AppState) -> bool {
    st.power.has_battery && st.power.percent.is_some()
}

/// La batería del equipo con el centro de su anillo en `c`, como se haya elegido
/// (`Thing::HeaderBattery`). Devuelve lo que ocupa de más que su anillo.
fn draw_battery(ui: &mut Ui, st: &AppState, c: Point, after_devices: bool) -> f32 {
    let p = &st.power;
    let how = st.settings.shown_as.get(Thing::HeaderBattery);
    if how < 2 || !has_pc_ring(st) {
        draw_battery_ring(ui, p, c);
    }
    let Some(level) = p.percent.filter(|_| how > 0 && has_pc_ring(st)) else {
        return 0.0;
    };
    let r = RING_D / 2.0;
    let x = match how {
        1 => c.x + r + CELL_GAP,
        // Sin su anillo, separada de los dispositivos: no es la cifra del último.
        _ if after_devices => c.x - r + CELL_ICON,
        _ => c.x - r,
    };
    // Verde solo mientras carga; en rojo, si queda poca.
    let color = match battery_color(level, p.charging) {
        palette::GREEN if !p.charging => palette::TEXT,
        color => color,
    };
    let text = TextStyle::footnote().color(color).tabular();
    let level = percent(level);
    let w = ui.c.measure(&level, &text, 100.0).0.ceil() + 1.0;
    ui.c.text(&level, Rect::new(x, c.y - 10.0, w, 20.0), &text);
    (x + w - c.x - r).max(0.0)
}

/// Cuántos dispositivos caben en la barra: dos o, si se elige, el que menos
/// batería tiene.
fn bar_devices(st: &AppState) -> (Vec<notchi_core::devices::Device>, usize) {
    let hidden = &st.settings.devices.hidden;
    if st.settings.shown_as.get(Thing::HeaderDevices) == 2 {
        (st.devices.bar(hidden, 1).0, 0)
    } else {
        st.devices.bar(hidden, BAR_DEVICES)
    }
}

/// La cifra de un dispositivo en la barra y su letra.
fn device_figure(d: &notchi_core::devices::Device, threshold: u8) -> (String, TextStyle) {
    let (_, level, color) = device_level(d, threshold);
    let color = if color == palette::RED { color } else { palette::TEXT };
    let alpha = if d.asleep { 0.45 } else { 1.0 };
    let st = TextStyle::footnote().color(color.mul_alpha(alpha)).tabular();
    (level.map_or_else(|| "—".into(), percent), st)
}

/// Los anillos de dispositivo que tocan en la barra de estado, si hay.
fn device_bar(ui: &mut Ui, st: &AppState, song: bool) -> Option<DeviceBar> {
    let s = &st.settings.devices;
    if !(s.enabled && s.in_bar) {
        return None;
    }
    let (shown, rest) = bar_devices(st);
    let mut cell = RING_D;
    if st.settings.shown_as.get(Thing::HeaderDevices) == 1 {
        for d in &shown {
            let (text, style) = device_figure(d, s.low_threshold);
            cell = cell.max(CELL_ICON + CELL_GAP + ui.c.measure(&text, &style, 100.0).0.ceil() + 1.0);
        }
    }
    if shown.is_empty() {
        return None;
    }
    let right = device_rings_right(has_pc_ring(st));
    if cell > RING_D {
        let min_x = if song { ART_RIGHT + MORE_GAP } else { RINGS_MIN_X };
        let bar = device_ring_rects(right, (TOP_Y, min_x), (shown.len(), cell), rest);
        // Si no cabe ni una cifra, los anillos de siempre.
        if !bar.rings.is_empty() {
            return Some(bar);
        }
    }
    Some(device_ring_rects(right, (TOP_Y, RINGS_MIN_X), (shown.len(), RING_D), rest))
}

/// Los anillos de los dispositivos (spec de dispositivos, 6.1) de `bar`, con
/// su origen en `at`; un clic abre la página Dispositivos si está encendida.
fn draw_device_rings(ui: &mut Ui, st: &mut AppState, bar: &DeviceBar, at: Point) {
    let s = &st.settings.devices;
    let (shown, _) = bar_devices(st);
    let threshold = s.low_threshold;
    let mut area: Option<Rect> = None;
    for (d, r) in shown.iter().zip(&bar.rings) {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        // Más ancho que un anillo: con su cifra.
        if r.w > RING_D {
            let (text, style) = device_figure(d, threshold);
            let icon = Rect::new(r.x, r.center().y - CELL_ICON / 2.0, CELL_ICON, CELL_ICON);
            ui.c.icon(device_glyph(d), icon, Color::white(if d.asleep { 0.45 } else { 0.95 }));
            let x = icon.right() + CELL_GAP;
            ui.c.text(&text, Rect::new(x, r.center().y - 10.0, r.right() - x, 20.0), &style);
        } else {
            draw_device_ring(ui, d, r.center(), threshold);
        }
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some((r, n)) = bar.more {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        let st_more = TextStyle::footnote().color(palette::TEXT_DIM).end().tabular();
        ui.c.text(&format!("+{}", notchi_core::locale::current().int(n as u64)), r, &st_more);
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some(a) = area {
        if st.settings.pages.devices && ui.button(wid("hdr.devices"), a).clicked {
            st.cmd(Command::SetPage(PageKind::Devices));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_rings_stay_clear_of_the_arrow() {
        let min = RINGS_MIN_X;
        for right in [device_rings_right(true), device_rings_right(false)] {
            let bar = device_ring_rects(right, (TOP_Y, RINGS_MIN_X), (2, RING_D), 3);
            assert_eq!(bar.rings.len(), 2);
            assert_eq!(bar.more.map(|m| m.1), Some(3));
            let left = bar.more.map(|m| m.0.x).unwrap_or(bar.rings[0].x);
            assert!(left >= min, "{left} pisa la flecha ({min})");
            // Con muchos, el "+N" se queda los que no caben.
            let many = device_ring_rects(right, (TOP_Y, RINGS_MIN_X), (9, RING_D), 0);
            let left = many.more.map(|m| m.0.x).unwrap_or(many.rings[0].x);
            assert!(left >= min, "{left}");
            assert_eq!(many.rings.len() + many.more.map(|m| m.1).unwrap_or(0), 9);
        }
    }

    #[test]
    fn device_rings_sit_left_of_pc_ring() {
        let bar = device_ring_rects(device_rings_right(true), (TOP_Y, RINGS_MIN_X), (2, RING_D), 0);
        let last = bar.rings.last().unwrap();
        assert_eq!(last.right(), BATTERY_X - crate::activities::RING_D / 2.0 - DEVICE_RING_GAP);
        assert!(bar.more.is_none());
        // Sin batería en el PC, el último ocupa su sitio.
        let bar = device_ring_rects(device_rings_right(false), (TOP_Y, RINGS_MIN_X), (1, RING_D), 0);
        assert_eq!(bar.rings[0].center().x, BATTERY_X);
    }

    #[test]
    fn the_status_bar_clears_the_video_thumbnail() {
        use notchi_core::music_layout::{video_layout, VIDEO_TEXT_X};
        let art = video_layout(Rect::new(0.0, 0.0, 420.0, 140.0)).art;
        let more = device_ring_rects(device_rings_right(true), (TOP_Y, RINGS_MIN_X), (2, RING_D), 3);
        let rings = device_ring_rects(device_rings_right(false), (TOP_Y, RINGS_MIN_X), (1, RING_D), 0);
        for left in [
            status_left(true, None),
            status_left(true, Some(&more)),
            status_left(false, Some(&rings)),
        ] {
            // Lo de más a la izquierda queda alineado con el título.
            let shift = video_shift(left);
            assert_eq!(left + shift, VIDEO_TEXT_X, "{left}");
            assert!(left + shift >= art.right() + 8.0);
            // Con todo puesto, la fecha y la hora (unos 120 dp en 12 h) no
            // llegan a la flecha.
            assert!(BATTERY_X + 17.0 + shift + 120.0 <= ARROW_RIGHT_X - ARROW / 2.0 - 8.0, "{shift}");
        }
        // Sin anillos la fecha ya queda a la derecha: no se mueve.
        assert_eq!(video_shift(status_left(false, None)), 0.0);
    }

    #[test]
    fn arrows_and_dots_follow_the_body_width() {
        // Página de 420: como siempre.
        assert_eq!(arrow_right_x(420.0), 395.0);
        assert_eq!(dots_x(420.0), 210.0);
        // Modo Letras de 520: la flecha al borde derecho, los puntos centrados.
        assert_eq!(arrow_right_x(520.0), 495.0);
        assert_eq!(dots_x(520.0), 260.0);
    }

    #[test]
    fn status_bar_moves_over_the_left_column_in_lyrics_mode() {
        use notchi_core::geom::Rect;
        use notchi_core::music_layout::{layout, LYRICS_SPLIT_X};
        assert_eq!(status_shift(420.0), 0.0);
        // A 520 la barra de estado (batería, fecha, hora) va a la columna de
        // texto: ni encima de la carátula ni pasado el separador.
        let s = status_shift(520.0);
        let l = layout(Rect::new(0.0, 0.0, 520.0, 140.0), true);
        let battery_left = BATTERY_X + s - crate::activities::RING_D / 2.0;
        assert!(
            battery_left >= l.art.right() + 8.0,
            "{battery_left} pisa la carátula ({})",
            l.art.right()
        );
        assert_eq!(battery_left, l.title.x, "alineada con el título");
        // La fecha y la hora ocupan unos 100 dp ("30/10/2026 16:05" a 12 dp).
        let text_end = BATTERY_X + 17.0 + s + 100.0;
        assert!(text_end < LYRICS_SPLIT_X - 8.0, "{text_end}");
    }

    #[test]
    fn music_controls_stay_clear_of_the_page_dots() {
        use notchi_core::geom::Rect;
        use notchi_core::music_layout::{layout, video_layout};
        // La barra de iconos se pinta y se registra después de la página:
        // un botón de Música dentro de su zona quedaba tapado al pasar el
        // ratón y su franja de abajo se la llevaban los puntos.
        for (w, lyrics) in [(420.0, false), (520.0, true)] {
            let body = Rect::new(0.0, 0.0, w, 140.0);
            let l = layout(body, lyrics);
            let zone = dots_hover_zone(body, PageKind::ALL.len());
            for r in [l.prev, l.play, l.next, l.lyrics_btn, l.volume_btn] {
                let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
                assert!(apart, "{r:?} pisa la zona de los puntos {zone:?} (letras: {lyrics})");
            }
        }
        let body = Rect::new(0.0, 0.0, 420.0, 140.0);
        let (v, zone) = (video_layout(body), dots_hover_zone(body, PageKind::ALL.len()));
        for r in [v.open_btn, v.lyrics_btn, v.prev, v.back, v.play, v.forward, v.next, v.volume_btn] {
            let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
            assert!(apart, "{r:?} pisa la zona de los puntos {zone:?} (vídeo)");
        }
    }

    #[test]
    fn dots_are_centred_on_the_page_centre() {
        // Cuatro puntos inactivos (3,6) y uno activo (15) con hueco de 4,5: 47,4 de ancho, centrado en x=210.
        let widths = [15.0, 3.6, 3.6, 3.6, 3.6];
        let xs = dot_lefts(210.0, &widths);
        assert!((xs[0] - (210.0 - 47.4 / 2.0)).abs() < 1e-3, "{xs:?}");
        assert!((xs[4] + 3.6 - (210.0 + 47.4 / 2.0)).abs() < 1e-3, "{xs:?}");
        assert!((xs[1] - (xs[0] + 15.0 + DOT_GAP)).abs() < 1e-3);
    }

    /// Con cualquier número de páginas, hasta las 21 (nueve y doce
    /// contadores), ningún icono pisa a otro ni se sale de la página.
    #[test]
    fn the_icons_of_the_bar_never_overlap() {
        for pages in 1..=PageKind::ALL.len() + notchi_core::counter::COUNTERS_MAX {
            let r = icon_bar_rects(210.0, DOTS_Y, pages);
            assert_eq!(r.len(), pages + 1);
            for w in r.windows(2) {
                assert!(w[0].right() <= w[1].x + 1e-3, "{pages}: {w:?}");
            }
            assert!(r[0].x >= 12.0 - 1e-3 && r[pages].right() <= 408.0 + 1e-3, "{pages}: {r:?}");
            // El dibujo cabe en su botón con 2 dp a cada lado, y hasta 17 páginas es el de siempre.
            assert!(r[0].w >= ICON_SIZE + 4.0 - 1e-3 && r[0].h == ICON_BTN, "{pages}: {r:?}");
            assert_eq!(r[0].w == ICON_BTN, pages <= 17, "{pages}");
        }
    }

    #[test]
    fn a_page_per_counter_fits_in_the_bar() {
        use notchi_core::counter::{Counter, COUNTERS_MAX};
        let mut st = AppState::new(Default::default(), Default::default());
        st.settings.pages.desktops = true;
        st.settings.pages.devices = true;
        st.settings.pages.resources = true;
        for id in 1..=COUNTERS_MAX as u32 {
            st.settings.counters.push(Counter {
                id,
                own_page: true,
                ..Default::default()
            });
        }
        let mut view = View::new(&st);
        let pages = crate::pages::enabled_pages(&st.settings, view.without).len();
        assert_eq!(pages, PageKind::ALL.len() + COUNTERS_MAX);
        let body = Rect::new(0.0, 0.0, 420.0, 140.0);
        for page in [PageKind::Counter(COUNTERS_MAX as u32), PageKind::Clipboard, PageKind::Music] {
            view.page = page;
            crate::paint_bench::paint(420, 140, |ui| draw(ui, &mut st, &view, body));
            assert_eq!(st.ui.header.dots.len(), pages);
        }
        // Pasar por el botón de volumen de Música, a la derecha de la barra de
        // siempre, no la abre; ya abierta, llega hasta el último icono.
        let r = icon_bar_rects(dots_x(420.0), DOTS_Y, pages);
        let volume = notchi_core::music_layout::layout(body, false).volume_btn.center();
        let mut reveal = |at: Point| {
            let input = crate::ui::Input {
                mouse: Some(at).into(),
                ..Default::default()
            };
            st.ui.header.last_t = 0.0;
            crate::paint_bench::paint_with(420, 140, input, |ui| draw(ui, &mut st, &view, body));
            st.ui.header.reveal.target
        };
        assert_eq!(reveal(Point::new(volume.x, DOTS_Y - 5.0)), 0.0);
        for _ in 0..60 {
            assert_eq!(reveal(Point::new(210.0, DOTS_Y)), 1.0);
        }
        assert_eq!(reveal(r[pages].center()), 1.0);
        assert!(r[0].x >= 12.0 - 1e-3 && r[pages].right() <= 408.0 + 1e-3, "{r:?}");
        assert!(r[1].x - r[0].x > 15.0, "cada uno sigue siendo pulsable");
        // Al quitarlos vuelven los de siempre.
        st.settings.counters.clear();
        crate::paint_bench::paint(420, 140, |ui| draw(ui, &mut st, &view, body));
        assert_eq!(st.ui.header.dots.len(), PageKind::ALL.len());
    }

    #[test]
    fn icon_bar_has_a_button_per_page_and_a_gear() {
        let r = icon_bar_rects(210.0, 133.0, PageKind::ALL.len());
        assert_eq!(r.len(), PageKind::ALL.len() + 1);
        assert_eq!(icon_bar_rects(210.0, 133.0, 3).len(), 4, "tres páginas encendidas y el engranaje");
        let first = r[0];
        let last = r[r.len() - 1];
        assert!((first.x + (last.right() - first.x) / 2.0 - 210.0).abs() < 1e-3, "centred on 210");
        assert!(r.iter().all(|b| b.w == ICON_BTN && b.h == ICON_BTN));
        assert!((r[1].x - (r[0].right() + ICON_GAP)).abs() < 1e-3);
    }

    #[test]
    fn the_whole_icon_bar_keeps_it_open() {
        // Con seis páginas y el engranaje la barra medía más que la zona
        // fija de ±90 dp: al ir al engranaje o al primer icono se cerraba.
        let body = Rect::new(0.0, 0.0, 420.0, 140.0);
        for pages in 1..=PageKind::ALL.len() {
            let zone = dots_hover_zone(body, pages);
            let r = icon_bar_rects(dots_x(body.w), DOTS_Y, pages);
            for b in [r[0], r[r.len() - 1]] {
                assert!(
                    b.x >= zone.x && b.right() <= zone.right(),
                    "{pages} páginas: {b:?} fuera de {zone:?}"
                );
                assert!(
                    b.y >= zone.y && b.bottom() <= zone.bottom(),
                    "{pages} páginas: {b:?} fuera de {zone:?}"
                );
            }
        }
        let few = dots_hover_zone(body, 1);
        assert!(
            (few.w - DOTS_HOVER_HALF.0 * 2.0).abs() < 1e-3,
            "con pocas páginas sigue la zona de siempre"
        );
    }

    #[test]
    fn every_page_has_an_icon() {
        let icons: Vec<Icon> = PageKind::ALL.iter().map(|p| p.icon(&Default::default())).collect();
        for (i, a) in icons.iter().enumerate() {
            assert!(!icons[..i].contains(a), "icon {a:?} used twice");
        }
    }

    #[test]
    fn the_time_keeps_its_place_next_to_a_long_date() {
        let room = status_room(ARROW_RIGHT_X - BATTERY_X - DATE_GAP);
        assert_eq!(status_widths(room, 60.0, 34.0), (60.0, 34.0), "lo normal, sin tocar");
        for (date, time) in [(400.0, 60.0), (400.0, 400.0), (20.0, 400.0), (0.0, 0.0)] {
            let (d, t) = status_widths(room, date, time);
            assert!(d >= 0.0 && t >= 0.0 && d + t <= room + 0.01, "{date} {time}: {d} {t}");
            assert!(t >= time.min(room / 2.0), "{date} {time}: {t}");
        }
        // En el modo Letras, igual que en la página de 420.
        assert_eq!(status_room(2000.0), room);
    }

    #[test]
    fn a_long_pattern_never_reaches_the_arrow() {
        use notchi_core::locale::{scoped, Formats, Overrides};
        let paint = |date: &str, time: &str, name: &str| {
            let _f = scoped(Formats::es_es().with_overrides(&Overrides {
                date_pattern: Some(date.into()),
                time_pattern: Some(time.into()),
                ..Default::default()
            }));
            let mut st = AppState::new(Default::default(), notchi_core::store::Store::default());
            st.local = notchi_core::datetime::LocalDateTime {
                year: 2026,
                month: 12,
                day: 23,
                hour: 18,
                minute: 55,
                second: 0,
            };
            let view = View::new(&st);
            let (drawn, g) = crate::paint_bench::paint(420, 140, |ui| {
                ui.c.fill_rect(Rect::new(0.0, 0.0, 420.0, 140.0), Color::black(1.0));
                draw(ui, &mut st, &view, Rect::new(0.0, 0.0, 420.0, 140.0));
            });
            crate::paint_bench::dump(&g, name);
            let end = drawn.iter().map(|d| d.rect.right()).fold(0.0, f32::max);
            assert!(end <= ARROW_RIGHT_X - ARROW / 2.0, "{end}: {drawn:?}");
            (drawn, winfmt::date_numeric(&st.local))
        };
        let (drawn, _) = paint("yyyy-MM-dd", "HH:mm", "cabecera-iso");
        assert!(drawn.iter().all(|d| !d.cut), "{drawn:?}");
        let (drawn, numeric) = paint("dddd, d 'de' MMMM 'de' yyyy", "HH:mm", "cabecera-larga");
        assert!(
            drawn.iter().any(|d| *d.text == *numeric) && drawn.iter().all(|d| !d.cut),
            "{drawn:?}"
        );
        paint("dddd dddd dddd dddd", "'son las' HH 'horas y' mm 'minutos'", "cabecera-hora");
    }
}
