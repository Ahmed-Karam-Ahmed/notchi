//! Página "Recursos del sistema" (spec
//! `docs/superpowers/specs/2026-12-24-recursos-del-sistema-design.md`, 3): cómo
//! va el PC. Aquí solo se pinta: el sitio de cada cosa lo da
//! `core::resources_view`, y las filas, ya escritas, la app
//! (`app/resources_run.rs`), con cada lectura del muestreador.

use crate::activities::battery_color;
use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, PillStyle, Ui};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::{short, Text};
use notchi_core::resources::{Dot, Kind, Kinds, Monitor, Row, View, EXAMPLE_AT};
use notchi_core::resources_view::{curve, lay, scrolled, wheel_zone, AREA};
use notchi_core::settings::Settings;

// Textos de la interfaz.
const NOTHING: Text = Text::new("No resource chosen");
const CHOOSE: Text = Text::new("Choose");

/// El azul de la página (el de su interruptor en Ajustes).
pub const ACCENT: Color = palette::BLUE;

/// Los tamaños de letra: nombres y cifras de la lista, detalles y la cifra en
/// grande.
const TEXT_SIZE: f32 = 11.5;
const DETAIL_SIZE: f32 = 10.5;
const BIG_SIZE: f32 = 24.0;
/// La línea de los nombres, la de los detalles y la cifra en grande.
const NAME_H: f32 = 16.0;
const DETAIL_H: f32 = 14.0;
const BIG_H: f32 = 28.0;
/// Alto de la gráfica, al pie del bloque grande.
const GRAPH_H: f32 = 36.0;
/// La barra de una fila de la lista: desde arriba y de alto.
const BAR_Y: f32 = 20.0;
const BAR_H: f32 = 4.0;
/// Barras: el nombre y el detalle, como poco (en un idioma largo, lo que pidan:
/// lo pone la barra), y el alto de la barra.
const NAME_W: f32 = 84.0;
const DETAIL_W: f32 = 76.0;
const LONG_H: f32 = 6.0;
/// Cifras: la de un porcentaje y las que llevan unidad, que son más largas; el
/// alto de su línea y dónde empieza.
const LARGE_SIZE: f32 = 23.0;
const UNIT_SIZE: f32 = 14.0;
const LARGE_H: f32 = 34.0;
const LARGE_Y: f32 = 3.0;
/// Anillos: lo que mide uno de lado a lado, su grueso, su cifra y el triángulo.
const RING: f32 = 52.0;
const RING_W: f32 = 4.5;
const RING_SIZE: f32 = 12.5;
const RING_WARN: f32 = 11.0;
/// Lo que se deja a los lados de una columna.
const COLUMN_PAD: f32 = 1.0;
/// Un nombre que no cabe en una línea va en dos.
const TWO_LINES_H: f32 = 30.0;
/// Sitio que se guarda para la cifra de una fila, con su triángulo: la de un
/// porcentaje y la de una velocidad. Así el nombre no cambia de tamaño con
/// cada lectura.
const PERCENT_W: f32 = 48.0;
const SPEED_W: f32 = 66.0;
/// Entre dos cosas de la misma línea, y del triángulo a su cifra.
const GAP: f32 = 6.0;
const WARN_GAP: f32 = 3.0;

/// Lo que enseña la página: lo pone la app antes de pintarla.
#[derive(Debug, Default)]
pub struct Board {
    pub rows: Vec<Row>,
    /// La gráfica de cada fila: vacía si la vista no la pinta.
    pub graphs: Vec<Graph>,
}

/// El último minuto de un recurso.
#[derive(Debug, Default)]
pub struct Graph {
    pub dots: Vec<Dot>,
    /// La subida de la red.
    pub up: Vec<Dot>,
    /// Lo que mide de arriba abajo.
    pub top: f32,
}

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let n = st.resources.rows.len();
    if n == 0 {
        return nothing(ui, st, body);
    }
    let view = st.settings.resources.view();
    // La rueda solo mueve la lista si no caben todas; si caben, cambia de página.
    let wheel = wheel_zone(view, n).map_or(0.0, |z| ui.wheel_in(z.offset(body.x, body.y)));
    let first = scrolled(view, st.ui.resources_first, wheel, n);
    st.ui.resources_first = first;
    paint(ui, &st.resources, view, st.power.charging, first, body);
}

/// La vista `view` con lo que hay en `board`.
#[inline(never)] // la página y su muestra: una sola copia en el exe
fn paint(ui: &mut Ui, board: &Board, view: View, charging: bool, first: usize, body: Rect) {
    let cols = if view == View::Bars { columns(ui, &board.rows) } else { [0.0; 3] };
    for p in lay(view, board.rows.len(), first) {
        let (row, r) = (&board.rows[p.row], p.rect.offset(body.x, body.y));
        let g = &board.graphs[p.row];
        let color = tint(row, charging);
        match view {
            _ if p.big => big(ui, row, g, color, r),
            View::Bars => long(ui, row, color, r, cols),
            View::Figures => column(ui, row, r),
            View::Rings => ring(ui, row, color, r),
            View::Graphs => plot(ui, row, g, color, r),
            View::Mixed => small(ui, row, color, r),
        }
    }
}

/// Alto de la tarjeta de la muestra: la página sin su cabecera ni sus puntos.
pub const PREVIEW_H: f32 = 120.0;

/// La muestra de Configuración, dentro de `card`: la vista elegida con los
/// recursos elegidos, menos los que este PC no tiene, y cifras inventadas. No
/// mide.
pub fn preview(ui: &mut Ui, card: Rect, s: &Settings, gone: Kinds) {
    let island = Rect::from_center(card.center(), AREA.w + 36.0, AREA.h + 20.0);
    ui.c.fill_rrect(island, 14.0, Color::hex(0x000000));
    let board = board(&Monitor::example(gone), s, EXAMPLE_AT);
    if board.rows.is_empty() {
        return say_nothing(ui, island);
    }
    let body = Rect::new(island.center().x - AREA.center().x, island.center().y - AREA.center().y, 0.0, 0.0);
    paint(ui, &board, s.resources.view(), true, 0, body);
}

fn say_nothing(ui: &mut Ui, r: Rect) {
    ui.c.text(&NOTHING, r, &TextStyle::body().color(palette::TEXT_DIM).center());
}

/// Ninguno elegido, o este PC no da ninguno de los elegidos.
fn nothing(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let area = AREA.offset(body.x, body.y);
    let text = Rect::new(area.x, area.y + 14.0, area.w, 20.0);
    say_nothing(ui, text);
    let w = ui.pill_fit(&CHOOSE, 80.0);
    let pill = Rect::from_center(Point::new(area.center().x, text.bottom() + 20.0), w, 24.0);
    if ui.pill(wid("resources.choose"), pill, &CHOOSE, None, PillStyle::Neutral).clicked {
        // Abre Configuración en la sección de la página que se ve.
        st.cmd(Command::OpenSettings);
    }
}

/// El color de lo que va lleno. El aviso no es solo el color: la cifra lleva
/// además un triángulo.
fn tint(row: &Row, charging: bool) -> Color {
    match (row.kind, row.part) {
        _ if row.high => palette::ORANGE,
        (Kind::Battery, Some(p)) => battery_color(p, charging),
        _ => ACCENT,
    }
}

/// El que va en grande, con su gráfica del último minuto.
fn big(ui: &mut Ui, row: &Row, g: &Graph, color: Color, r: Rect) {
    let detail_st = detail_style();
    let w = width(ui, &row.detail, &detail_st);
    let (name, detail) = Rect { h: NAME_H, ..r }.split_right(w);
    ui.c.text(&row.detail, detail, &detail_st);
    label(ui, row, Rect { w: name.w - GAP, ..name });
    let mut line = Rect::new(r.x, r.y + NAME_H, r.w, BIG_H);
    if row.high {
        warning(ui, line.x, line.center().y, BIG_SIZE * 0.8);
        line = line.split_left(BIG_SIZE * 0.8 + WARN_GAP).1;
    }
    ui.c.text(&row.figure, line, &figure_style(BIG_SIZE));
    if row.part.is_some() {
        graph(ui, g, color, r.split_bottom(GRAPH_H).1);
    }
}

/// Una fila de la lista: el nombre, la cifra al final y su barra.
fn small(ui: &mut Ui, row: &Row, color: Color, r: Rect) {
    head(ui, row, Rect::new(r.x, r.y + 2.0, r.w, NAME_H));
    if let Some(part) = row.part {
        bar(ui, part, color, Rect::new(r.x, r.y + BAR_Y, r.w, BAR_H));
    }
}

/// Una celda de la vista Gráficas: el nombre, la cifra y su último minuto.
fn plot(ui: &mut Ui, row: &Row, g: &Graph, color: Color, r: Rect) {
    let (line, rest) = r.split_top(NAME_H);
    if row.part.is_some() {
        head(ui, row, line);
        graph(ui, g, color, rest.split_top(2.0).1);
    } else {
        // Sin gráfica, su sitio es de la cifra.
        label(ui, row, line);
        ui.c.text(&row.figure, rest, &figure_style(UNIT_SIZE));
    }
}

/// Lo que ocupan en Barras los nombres, las cifras y los detalles: lo mismo en
/// todas las filas, también en las que tapa la rueda.
fn columns(ui: &mut Ui, rows: &[Row]) -> [f32; 3] {
    let mut cols = [NAME_W, SPEED_W, DETAIL_W];
    // La que no tiene barra tiene también su sitio.
    for row in rows.iter().filter(|r| r.part.is_some()) {
        let texts = [
            (row.title(), TextStyle::new(TEXT_SIZE)),
            (&row.figure, figure_style(TEXT_SIZE)),
            (&row.detail, detail_style()),
        ];
        for (col, (text, st)) in cols.iter_mut().zip(&texts) {
            *col = col.max(width(ui, text, st));
        }
    }
    cols
}

fn width(ui: &mut Ui, text: &str, st: &TextStyle) -> f32 {
    ui.c.measure(text, st, 400.0).0.ceil()
}

/// Una fila de la vista Barras: todo en una línea.
fn long(ui: &mut Ui, row: &Row, color: Color, r: Rect, [name_w, figure_w, detail_w]: [f32; 3]) {
    let (line, detail) = r.split_right(detail_w);
    ui.c.text(&row.detail, detail, &detail_style());
    let line = Rect { w: line.w - GAP, ..line };
    let Some(part) = row.part else { return head(ui, row, line) };
    let (name, rest) = line.split_left(name_w);
    label(ui, row, name);
    let (rest, end) = rest.split_right(figure_w);
    let y = r.center().y - LONG_H / 2.0;
    bar(ui, part, color, Rect::new(rest.x + GAP, y, rest.w - 2.0 * GAP, LONG_H));
    figure(ui, row, end);
}

/// Una columna de la vista Cifras: la cifra, su nombre y su detalle.
fn column(ui: &mut Ui, row: &Row, r: Rect) {
    let r = r.inset(COLUMN_PAD, 0.0);
    let large = Rect::new(r.x, r.y + LARGE_Y, r.w, LARGE_H);
    let percent = row.part.is_some() && !row.sized;
    // Con el triángulo delante, algo menor: "100 %" llena la columna.
    let size = match percent {
        true if row.high => LARGE_SIZE - 3.0,
        true => LARGE_SIZE,
        _ => UNIT_SIZE,
    };
    let st = figure_style(size);
    let warn_w = if row.high { UNIT_SIZE + WARN_GAP } else { 0.0 };
    let w = (width(ui, &row.figure, &st) + warn_w).min(r.w);
    let line = Rect::from_center(large.center(), w, LARGE_H);
    if row.high {
        warning(ui, line.x, line.center().y, UNIT_SIZE);
    }
    lines(ui, &row.figure, line.split_left(warn_w).1, LARGE_H, st);
    under(ui, row, &row.detail, r.split_top(LARGE_Y + LARGE_H).1);
}

/// Una columna de la vista Anillos: la cifra dentro del suyo. De una cantidad (la
/// red), dentro solo cabe el número, y la unidad va debajo.
#[inline(never)]
fn ring(ui: &mut Ui, row: &Row, color: Color, r: Rect) {
    // Sin parte no hay anillo.
    let Some(part) = row.part else { return column(ui, row, r) };
    let r = r.inset(COLUMN_PAD, 0.0);
    let (top, rest) = r.split_top(RING);
    let c = top.center();
    let progress = f32::from(part) / 100.0;
    ui.c.ring_once(c, (RING - RING_W) / 2.0, RING_W, progress, palette::TRACK, color);
    let mut text = Rect::from_center(c, RING - 2.0 * RING_W, RING_SIZE * 1.5);
    if row.high {
        warning(ui, c.x - RING_WARN / 2.0, c.y - RING_WARN, RING_WARN);
        text = text.offset(0.0, RING_WARN / 2.0);
    }
    let (number, unit) = row.number();
    let (figure, detail) = if row.sized {
        (number, &unit)
    } else {
        (&row.figure[..], &row.detail)
    };
    ui.c.text(figure, text, &figure_style(RING_SIZE).center());
    under(ui, row, detail, rest);
}

/// `text` centrado en lo alto de `r`: en una línea de `h` o, si no cabe ni
/// tiene una forma corta, en dos; si tampoco hay sitio para dos, no sale. Devuelve lo que queda debajo.
fn lines(ui: &mut Ui, text: &str, r: Rect, h: f32, st: TextStyle) -> Rect {
    let (h, st) = if ui.c.fits(text, &st, r.w) || short(text).is_some() {
        (h, st)
    } else {
        (h.max(TWO_LINES_H), st.wrap())
    };
    let (line, rest) = r.split_top(h);
    if line.h >= h {
        ui.c.text(text, line, &st.center());
    }
    rest
}

/// El nombre de una columna y, debajo, lo que dice además. Un nombre largo puede
/// quedarse con el sitio del detalle: en las otras vistas está.
fn under(ui: &mut Ui, row: &Row, detail: &str, r: Rect) {
    let st = TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM);
    let rest = lines(ui, row.title(), r, NAME_H, st);
    lines(ui, detail, rest, DETAIL_H, detail_style());
}

/// El nombre y, al final de la línea, la cifra.
#[inline(never)]
fn head(ui: &mut Ui, row: &Row, r: Rect) {
    let least = match row.kind {
        Kind::Network => SPEED_W,
        _ if row.part.is_some() && row.sized => SPEED_W,
        _ if row.part.is_some() => PERCENT_W,
        _ => 0.0,
    };
    let st = figure_style(TEXT_SIZE);
    let warn_w = if row.high { TEXT_SIZE + WARN_GAP } else { 0.0 };
    let w = (width(ui, &row.figure, &st) + warn_w).max(least);
    label(ui, row, Rect { w: r.w - w - GAP, ..r });
    figure(ui, row, r);
}

/// La cifra, al final de `r` y con su triángulo delante.
#[inline(never)]
fn figure(ui: &mut Ui, row: &Row, r: Rect) {
    let st = figure_style(TEXT_SIZE).end();
    let w = width(ui, &row.figure, &st);
    if row.high {
        warning(ui, r.right() - w - TEXT_SIZE - WARN_GAP, r.center().y, TEXT_SIZE);
    }
    ui.c.text(&row.figure, r.split_right(w).1, &st);
}

fn figure_style(size: f32) -> TextStyle {
    TextStyle::new(size).weight(Weight::Semibold).tabular()
}

fn detail_style() -> TextStyle {
    TextStyle::new(DETAIL_SIZE).color(palette::TEXT_DIM).tabular().end()
}

#[inline(never)] // de aquí abajo, una sola copia de cada pieza en el exe
fn label(ui: &mut Ui, row: &Row, r: Rect) {
    ui.c.text(row.title(), r, &TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM));
}

fn warning(ui: &mut Ui, x: f32, y: f32, size: f32) {
    ui.c.icon(Icon::Warning, Rect::new(x, y - size / 2.0, size, size), palette::ORANGE);
}

// ------------------------------------- las piezas comunes a todas las vistas

/// Una barra de 0 a 100, que se llena por donde empieza la lectura.
#[inline(never)]
fn bar(ui: &mut Ui, part: u8, color: Color, r: Rect) {
    ui.c.fill_rrect(r, r.h / 2.0, palette::TRACK);
    if part > 0 {
        let w = (r.w * f32::from(part) / 100.0).max(r.h);
        ui.c.fill_rrect(Rect { w, ..r }, r.h / 2.0, color);
    }
}

/// El último minuto: la línea, además del relleno, que sobre un fondo claro se
/// pierde. La subida de la red, solo con línea.
#[inline(never)]
fn graph(ui: &mut Ui, g: &Graph, color: Color, r: Rect) {
    ui.c.fill_rrect(Rect::new(r.x, r.bottom() - 1.0, r.w, 1.0), 0.5, palette::TRACK);
    // Media línea por cada lado, para que no se salga.
    let r = r.inset(0.0, 1.0);
    let up = curve(&g.up, g.top, r);
    let c = curve(&g.dots, g.top, r);
    ui.c.path_once(&c.fill, Some(color.with_alpha(0.24)), None);
    ui.c.path_once(&up.line, None, Some((palette::TEXT_DIM, 1.2)));
    ui.c.path_once(&c.line, None, Some((color, 1.6)));
}

/// Lo que pinta la página con estas fotos, de la más vieja a la más nueva: lo
/// mismo que hace la app, sin hilo. Para las novedades y los bancos de pintado.
pub fn sample(st: &mut AppState, photos: &[serde_json::Value]) {
    use notchi_core::resources::{history_of, Needs, Photo, Raw};
    let mut m = Monitor::default();
    let now = 1_000.0;
    let page = st.settings.resources.page(true);
    let needs = Needs {
        kinds: Kinds::of(page.show),
        every_s: 1,
        history: history_of(page.view, page.show, Kinds::NONE),
    };
    for p in photos {
        let p = Photo::from_value(p);
        let at = now - p.ago;
        let before = Raw {
            at: at - 1.0,
            reads: p.before,
        };
        m.take(before, &Needs::default(), None);
        m.take(Raw { at, reads: p.now }, &needs, st.settings.resources.limits());
    }
    st.resources = board(&m, &st.settings, now);
}

/// Un minuto de un PC inventado, para las novedades, las pruebas y las imágenes
/// del README. El procesador va y viene; lo demás, quieto.
pub fn minute(cpu: impl Fn(f64) -> f64) -> Vec<serde_json::Value> {
    let gb = 1024f64.powi(3);
    let at = |ago: f64| {
        let wave = 0.6 + 0.4 * (ago * 0.31).sin();
        serde_json::json!({
            "ago": ago, "cpu": cpu(ago), "memory": { "used": 9.8 * gb, "total": 16.0 * gb },
            "gpu": { "load": 18, "memory": 2.0 * gb }, "network": { "down": 1_258_291.0 * wave, "up": 81_920.0 * wave },
            "disk": { "busy": 5, "bytes": 12_582_912 }, "space": { "drive": "C", "used": 380.0 * gb, "total": 500.0 * gb },
            "battery": { "percent": 73, "charging": true }, "uptime": 11_520
        })
    };
    (0..60).rev().map(|ago| at(f64::from(ago))).collect()
}

/// Lo que se enseña de lo que sabe el muestreador.
pub fn board(m: &Monitor, s: &Settings, now: f64) -> Board {
    let p = &s.resources;
    let rows = m.rows(p.show.kinds(), s.resource_units(), now);
    // El que no se pinta con gráfica no tiene historial: no hay nada que copiar.
    let graph = |r: &Row| Graph {
        dots: m.history(r.kind).dots(now).collect(),
        up: match r.kind {
            Kind::Network => m.history_up().dots(now).collect(),
            _ => Vec::new(),
        },
        top: m.top(r.kind),
    };
    let graphs = rows.iter().map(graph).collect();
    Board { rows, graphs }
}

#[cfg(test)]
#[path = "resources_tests.rs"]
mod tests;
