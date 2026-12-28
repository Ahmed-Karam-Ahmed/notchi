//! Página Escritorios (spec `2026-12-23-escritorios-design.md`, 2 y 5; D360): los
//! escritorios de Windows, en cuál se está y qué tiene abierto cada uno. Qué
//! enseña en cada caso lo dice `core::desktops`; la foto la trae
//! `services::desktops` mientras la página se ve.
//!
//! Un clic en una fila va a ese escritorio, y en una ventana, a ella
//! (`App::go_to_desktop`, D364). Lo que no llevaría a ningún sitio según
//! `Board::go` no pide zona: ni mano ni resalte.

use crate::commands::Command;
use crate::gfx::{Canvas, Image, TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::kit::{self, LIST, ROW_H, TEXT_SIZE, TOP_ROW};
use crate::services::shelf_worker::ICON_FRACTION;
use crate::state::AppState;
use crate::ui::{wid_n, Ui};
use notchi_core::desktops::{self, Board, Click, Desktop, Go, Label, Means, Measures, Miss, Page, RowFit, Top, Window, VISIBLE};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::{Lang, Text};
use notchi_core::shown_as::{desktop_count, desktop_name, Thing};
use std::collections::HashMap;
use std::sync::Arc;

// Textos de la interfaz.
const ONE: Text = Text::new("One desktop");
const NO_WINDOWS: Text = Text::new("No windows");
const UNAVAILABLE: Text = Text::new("Windows doesn't show its desktops here");
const CANNOT: Text = Text::new("You can't switch desktops here");
const FAILED: Text = Text::new("Couldn't switch desktops");
const NOT_SHOWN: Text = Text::new("Couldn't show that window");

/// El punto del escritorio actual, y dónde empieza su nombre.
const DOT_R: f32 = 2.5;
const NAME_X: f32 = 11.0;
/// Los nombres toman lo que pide el más largo, entre estos dos; el resto es de
/// las ventanas.
const NAME_MIN: f32 = 60.0;
const NAME_MAX: f32 = 140.0;
const NAME_GAP: f32 = 9.0;
const MEASURES: Measures = Measures {
    icon: 14.0,
    gap: 5.0,
    text_gap: 4.0,
    item_gap: 10.0,
    min_title: 44.0,
    more: 24.0,
};
/// El icono lleva aire alrededor en su imagen (`shelf_worker`).
const IMAGE: f32 = MEASURES.icon / ICON_FRACTION;
const TITLE_SIZE: f32 = 10.5;
/// Lo que se apaga una ventana minimizada.
const MINIMIZED: f32 = 0.5;

/// A cuántos píxeles se pide un icono con la escala `scale`.
pub fn icon_px(scale: f32) -> u32 {
    (IMAGE * scale).ceil() as u32
}

/// Estado transitorio de la página.
#[derive(Debug, Default)]
pub struct DesktopsUi {
    /// Primera fila a la vista; `None` al abrir, y entonces la que enseñe el actual.
    first: Option<usize>,
    /// El actual del último frame: si cambia, su fila vuelve a la vista.
    current: Option<usize>,
    /// Cómo se reparte cada fila, por escritorio. Se mide al verse, no en cada
    /// frame.
    fits: Vec<Option<RowFit>>,
    /// Lo que mide la columna de los nombres; se mide con ellas.
    name_w: f32,
    /// Con qué se midieron: el ajuste de los títulos, la letra
    /// (`Kit::font_turn`), el idioma y cómo van los nombres; cambian con la página abierta.
    with: Option<(bool, u32, Lang, usize)>,
    /// Lo que no salió, hasta que la app lo quite.
    pub failed: Option<Miss>,
}

impl DesktopsUi {
    /// La primera fila a la vista de `rows`, tras la rueda.
    fn scroll(&mut self, current: Option<usize>, rows: usize, wheel: f32) -> usize {
        let moved = self.current != current;
        self.current = current;
        let first = match self.first {
            Some(f) if !moved || current.is_none_or(|c| (f..f + VISIBLE).contains(&c)) => f,
            _ => desktops::first_row(current, rows),
        };
        let first = desktops::scrolled(first, wheel, rows);
        self.first = Some(first);
        first
    }
}

/// Pone la foto nueva; `None`, al dejar de verse la página: se olvida todo, y la
/// próxima vez vuelve a empezar por el actual. Menos el aviso: mientras dura no se
/// pulsa, y eso no depende de cerrar el notch.
pub fn set(st: &mut AppState, board: Option<Arc<Board>>) {
    if board.is_none() {
        st.ui.desktops = DesktopsUi {
            failed: st.ui.desktops.failed,
            ..Default::default()
        };
    }
    st.ui.desktops.fits.clear();
    st.desktops = board;
}

/// Las apps de la foto cuyo icono aún no se ha pedido, sin repetir.
pub fn icons_wanted(st: &AppState) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in st.desktops.iter().flat_map(|b| &b.desktops).flat_map(|d| &d.windows) {
        if !w.app.is_empty() && !st.app_icons.contains_key(&w.app) && !out.contains(&w.app) {
            out.push(w.app.clone());
        }
    }
    out
}

/// Cómo se llama en la página.
fn name(l: &Label) -> String {
    match l {
        Label::Name(n) => n.clone(),
        Label::Number(n) => notchi_core::tf!("Desktop {n}", n = notchi_core::locale::current().int(*n as u64)),
        Label::Unnamed => notchi_core::t!("Desktop").into(),
    }
}

/// Y su nombre en la fila `i`, como se haya elegido.
fn row_name(board: &Board, i: usize, how: usize) -> String {
    let d = &board.desktops[i];
    desktop_name(name(&d.label), board.ordered.then_some(i + 1), d.windows.len(), how)
}

fn title_style() -> TextStyle {
    TextStyle::new(TITLE_SIZE).color(palette::TEXT_DIM).user()
}

/// Dibuja la página sobre `body`.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let titles = st.settings.desktops.titles;
    let how = &st.settings.shown_as;
    let (names, count) = (how.get(Thing::DesktopName), how.get(Thing::DesktopCount));
    let page = desktops::page(st.desktops.as_deref(), titles);
    // Sin foto todavía, nada: ni un mensaje que parpadee.
    let Some(board) = &st.desktops else { return };
    let (top_row, list) = (at(TOP_ROW), at(LIST));
    let mut over = None;
    if page == Page::Unavailable {
        kit::empty(ui, top_row, list, Icon::Desktops, &UNAVAILABLE);
    } else {
        let du = &mut st.ui.desktops;
        let with = Some((titles, ui.c.font_turn(), notchi_core::i18n::lang(), names));
        if du.with != with || du.fits.len() != board.desktops.len() {
            du.with = with;
            du.fits = vec![None; board.desktops.len()];
            let st = TextStyle::new(TEXT_SIZE).weight(Weight::Semibold);
            let widths = (0..board.desktops.len()).map(|i| {
                let name = row_name(board, i, names);
                ui.c.measure(&name, &st, NAME_MAX).0.ceil() + 1.0
            });
            du.name_w = widths.fold(NAME_MIN, f32::max).min(NAME_MAX);
        }
        let windows_x = NAME_X + du.name_w + NAME_GAP;
        let rows = board.rows(page);
        // La rueda solo desplaza si no caben todas; si caben, cambia de página.
        let wheel = if rows > VISIBLE { ui.wheel_in(list) } else { 0.0 };
        let current = board.current.filter(|_| page == Page::Desktops);
        let first = du.scroll(current, rows, wheel);
        let mut r = Rows {
            icons: &st.app_icons,
            windows_x,
            names,
            board,
            means: st.desktop_means,
            waiting: du.failed == Some(Miss::Desktop),
            over: None,
            clicked: None,
        };
        for i in first..rows.min(first + VISIBLE) {
            let row = Rect::new(list.x, list.y + (i - first) as f32 * ROW_H, list.w, ROW_H);
            if page == Page::Windows {
                r.window(ui, i, &board.desktops[0].windows[i], row);
                continue;
            }
            let d = &board.desktops[i];
            let fit = du.fits[i].get_or_insert_with(|| measure(ui, d, titles, list.w - windows_x));
            r.desktop(ui, i, d, current == Some(i), fit, row);
        }
        over = r.over;
        st.cmds.extend(r.clicked.map(Command::Desktops));
    }
    let title = over.filter(|_| titles).and_then(|c| match c {
        Click::Window(i, w) => board.desktops.get(i)?.windows.get(w),
        _ => None,
    });
    let st_top = TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM);
    match desktops::top(Some(board), st.desktop_means, title.is_some(), st.ui.desktops.failed) {
        Top::Title => {
            ui.c.text(title.map_or("", |w| &w.title), top_row, &st_top.color(palette::TEXT).user())
        }
        Top::One => ui.c.text(&ONE, top_row, &st_top),
        Top::Count(n) => ui.c.text(
            &desktop_count(n, board.current.filter(|_| board.ordered).map(|i| i + 1), count),
            top_row,
            &st_top,
        ),
        Top::Failed(miss) => {
            let text = if miss == Miss::Desktop { &FAILED } else { &NOT_SHOWN };
            ui.c.text(text, top_row, &st_top.color(palette::TEXT))
        }
        Top::CannotSwitch => ui.c.text(&CANNOT, top_row, &st_top),
        // Sin escritorios, el mensaje va en el centro.
        Top::Nothing | Top::Unavailable => {}
    }
}

/// Lo que cabe en la fila de `d`, con `width` para sus ventanas.
fn measure(ui: &mut Ui, d: &Desktop, titles: bool, width: f32) -> RowFit {
    let mut need = Vec::new();
    if titles {
        let style = title_style();
        need.extend(d.windows.iter().map(|w| ui.c.measure(&w.title, &style, width).0.ceil() + 1.0));
    }
    desktops::fit_row(width, d.windows.len(), &need, &MEASURES)
}

/// Las filas, la ventana que tiene el puntero encima y lo que se pulsó.
struct Rows<'a> {
    icons: &'a HashMap<String, Option<Image>>,
    /// Dónde empiezan las ventanas en su fila.
    windows_x: f32,
    /// Cómo van los nombres.
    names: usize,
    board: &'a Board,
    means: Means,
    /// El último paso aún puede llegar tarde: hasta que caduque el aviso no se
    /// pulsa nada.
    waiting: bool,
    over: Option<Click>,
    clicked: Option<Click>,
}

impl Rows<'_> {
    /// La zona de `click`, con mano y resalte, si lleva a algún sitio. `id` es del
    /// escritorio o de la ventana, no de su puesto: si la foto cambia entre pulsar
    /// y soltar, no se va a otro.
    fn zone(&mut self, ui: &mut Ui, click: Click, id: u64, r: Rect) {
        if self.waiting || self.board.go(click, self.means) == Go::Stay {
            return;
        }
        let resp = ui.button(wid_n("desk", id), r);
        if resp.hovered {
            ui.c.fill_rrect(r, 5.0, Color::white(0.07));
        }
        if resp.clicked {
            self.clicked = Some(click);
        }
    }

    /// Un escritorio: el punto si es el actual, su nombre y sus ventanas.
    fn desktop(&mut self, ui: &mut Ui, i: usize, d: &Desktop, current: bool, fit: &RowFit, row: Rect) {
        let id = d.id.0.iter().fold(0u64, |h, b| h.wrapping_mul(0x100000001b3) ^ u64::from(*b));
        self.zone(ui, Click::Desktop(i), id, row);
        let mut style = TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM);
        if current {
            ui.c.fill_circle(Point::new(row.x + DOT_R + 1.0, row.center().y), DOT_R, palette::TEXT);
            style = style.color(palette::TEXT).weight(Weight::Semibold);
        }
        let own = matches!(d.label, Label::Name(_)) && self.names != 1;
        ui.c.text(
            &row_name(self.board, i, self.names),
            Rect::new(row.x + NAME_X, row.y, self.windows_x - NAME_X - NAME_GAP, row.h),
            &style.user_if(own),
        );
        let x0 = row.x + self.windows_x;
        if d.windows.is_empty() {
            let style = TextStyle::new(TITLE_SIZE).color(palette::TEXT_FAINT);
            ui.c.text(&NO_WINDOWS, Rect::new(x0, row.y, row.right() - x0, row.h), &style);
            return;
        }
        for (n, (w, slot)) in d.windows.iter().zip(&fit.slots).enumerate() {
            let text_x = MEASURES.icon + MEASURES.text_gap;
            let wide = if slot.title_w > 0.0 { text_x + slot.title_w } else { MEASURES.icon };
            let cell = Rect::new(x0 + slot.x, row.y, wide, row.h);
            // Un poco más ancha que el icono, sin llegar a la de al lado.
            let zone = Rect::new(cell.x - 2.0, row.y, wide + 4.0, row.h);
            self.zone(ui, Click::Window(i, n), w.hwnd as u64, zone);
            ui.c.with_alpha(dim(w), |c| {
                self.icon(c, w, cell);
                if slot.title_w > 0.0 {
                    c.text(&w.title, Rect::new(cell.x + text_x, cell.y, slot.title_w, cell.h), &title_style());
                }
            });
            if ui.hovered(cell) {
                self.over = Some(Click::Window(i, n));
            }
        }
        if fit.more > 0 {
            let more = format!("+{}", notchi_core::locale::current().int(fit.more as u64));
            let r = Rect::new(x0 + fit.more_x, row.y, MEASURES.more, row.h);
            ui.c.text(&more, r, &TextStyle::new(TITLE_SIZE).color(palette::TEXT_DIM));
        }
    }

    /// Con un solo escritorio, una fila por ventana. El título ya está entero en
    /// la suya, o tan entero como cabría arriba.
    fn window(&mut self, ui: &mut Ui, n: usize, w: &Window, row: Rect) {
        self.zone(ui, Click::Window(0, n), w.hwnd as u64, row);
        ui.c.with_alpha(dim(w), |c| {
            self.icon(c, w, Rect::new(row.x + 2.0, row.y, MEASURES.icon, row.h));
            let x = 2.0 + MEASURES.icon + 7.0;
            let style = TextStyle::new(TEXT_SIZE).color(palette::TEXT).user();
            c.text(&w.title, Rect::new(row.x + x, row.y, row.w - x, row.h), &style);
        });
    }

    /// El icono de su app, al principio de `cell`; mientras no llega, o si no lo
    /// tiene, el de una ventana cualquiera.
    fn icon(&self, c: &mut Canvas, w: &Window, cell: Rect) {
        let at = Point::new(cell.x + MEASURES.icon / 2.0, cell.center().y);
        match self.icons.get(&w.app) {
            Some(Some(img)) => c.image(img, Rect::from_center(at, IMAGE, IMAGE), 0.0),
            _ => c.icon(Icon::File, Rect::from_center(at, MEASURES.icon, MEASURES.icon), palette::TEXT_FAINT),
        }
    }
}

fn dim(w: &Window) -> f32 {
    if w.minimized {
        MINIMIZED
    } else {
        1.0
    }
}

/// Una foto inventada, para las novedades y los bancos de pintado: un escritorio
/// por elemento, con su nombre y los títulos de sus ventanas; el actual, `current`.
pub fn sample(current: usize, list: &[(&str, &[&str])]) -> Arc<Board> {
    let windows = |d: usize, titles: &[&str]| {
        titles
            .iter()
            .enumerate()
            .map(|(i, t)| Window {
                hwnd: (d * 100 + i) as isize + 1,
                pid: 1,
                app: String::new(),
                title: t.to_string(),
                minimized: false,
            })
            .collect()
    };
    Arc::new(Board {
        desktops: list
            .iter()
            .enumerate()
            .map(|(i, (name, titles))| Desktop {
                id: desktops::DesktopId([i as u8 + 1; 16]),
                label: match *name {
                    "" => Label::Number(i + 1),
                    n => Label::Name(n.into()),
                },
                windows: windows(i, titles),
            })
            .collect(),
        current: (current < list.len()).then_some(current),
        ordered: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Input;

    const BODY: Rect = Rect::new(0.0, 0.0, 420.0, 140.0);

    fn state(board: Option<Arc<Board>>) -> AppState {
        let mut st = AppState::new(Default::default(), Default::default());
        st.settings.pages.desktops = true;
        set(&mut st, board);
        st
    }

    /// Los textos que pinta, con el puntero en `mouse`.
    fn texts(st: &mut AppState, mouse: Option<Point>, wheel: f32) -> Vec<String> {
        let input = Input {
            mouse: mouse.into(),
            wheel,
            ..Default::default()
        };
        let (drawn, _) = crate::paint_bench::paint_with(420, 140, input, |ui| draw(ui, st, BODY));
        drawn.iter().map(|d| d.text.to_string()).collect()
    }

    #[test]
    fn each_state_says_its_own() {
        assert!(texts(&mut state(None), None, 0.0).is_empty(), "sin foto, nada que parpadee");
        let none = texts(&mut state(Some(Default::default())), None, 0.0);
        assert_eq!(none, ["Windows no muestra aquí sus escritorios"]);
        let one = texts(&mut state(Some(sample(0, &[("", &["Informe", "Correo"])]))), None, 0.0);
        assert_eq!(one, ["Informe", "Correo", "Un solo escritorio"]);
        let empty = texts(&mut state(Some(sample(0, &[("", &[])]))), None, 0.0);
        assert_eq!(empty, ["Escritorio 1", "Sin ventanas", "Un solo escritorio"]);
        let two = texts(&mut state(Some(sample(1, &[("Trabajo", &["Informe"]), ("", &[])]))), None, 0.0);
        assert_eq!(two, ["Trabajo", "Informe", "Escritorio 2", "Sin ventanas", "2 escritorios"]);
    }

    #[test]
    fn many_windows_are_icons_and_the_rest_a_number() {
        let titles: Vec<String> = (0..30).map(|i| format!("Ventana {i}")).collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let mut st = state(Some(sample(0, &[("Trabajo", &titles), ("Casa", &[])])));
        let drawn = texts(&mut st, None, 0.0);
        let more = drawn.iter().find(|t| t.starts_with('+')).expect("+N");
        let shown = st.ui.desktops.fits[0].as_ref().unwrap().slots.len();
        assert_eq!(more, &format!("+{}", 30 - shown));
        assert!(
            !drawn.iter().any(|t| t.starts_with("Ventana")),
            "o todos los títulos o ninguno: {drawn:?}"
        );
        // El de la tercera, entero, al pasar el puntero por su icono.
        let x = LIST.x + NAME_X + st.ui.desktops.name_w + NAME_GAP + 2.0 * (MEASURES.icon + MEASURES.gap) + 3.0;
        let at = Some(Point::new(x, LIST.y + ROW_H / 2.0));
        assert!(texts(&mut st, at, 0.0).contains(&"Ventana 2".to_string()));
        // Con los títulos apagados, tampoco arriba.
        st.settings.desktops.titles = false;
        let drawn = texts(&mut st, at, 0.0);
        assert!(!drawn.iter().any(|t| t.starts_with("Ventana")) && drawn.contains(&"2 escritorios".to_string()));
    }

    #[test]
    fn another_font_or_language_measures_the_rows_again() {
        // La de Rusty Files cambia con la página abierta (D384), y su idioma.
        let mut st = state(Some(sample(0, &[("Trabajo", &["Informe", "Correo"]), ("", &["Notas"])])));
        let mut g = crate::gfx::Gfx::software(120.0, Default::default()).unwrap();
        g.set_surface(525, 175).unwrap();
        let mut frame = |g: &mut crate::gfx::Gfx, name: &str| {
            g.drawn.clear();
            let full = windows::Win32::Foundation::RECT {
                right: 525,
                bottom: 175,
                ..Default::default()
            };
            let (mut input, mut hits) = (Input::default(), Vec::new());
            let mut c = g.begin(full).unwrap();
            draw(&mut Ui::new(&mut c, &mut input, &mut hits, 0.0), &mut st, BODY);
            drop(c);
            g.end().unwrap();
            crate::paint_bench::dump(g, &format!("escritorios-125-{name}"));
            assert!(g.drawn.iter().all(|d| !d.cut), "al 125 % cabe todo: {:?}", g.drawn);
            (st.ui.desktops.name_w, st.ui.desktops.fits.clone())
        };
        let stock = frame(&mut g, "serie");
        assert!(g.kit.set_family(Some("Verdana")));
        let wide = frame(&mut g, "ancha");
        assert!(wide.0 > stock.0 && wide.1 != stock.1, "{stock:?} {wide:?}");
        g.kit.set_family(None);
        assert_eq!(frame(&mut g, "serie-otra-vez"), stock);
        let _l = notchi_core::i18n::scoped(notchi_core::i18n::Lang::from_tag("el").unwrap());
        assert_ne!(frame(&mut g, "griego").0, stock.0);
    }

    #[test]
    fn a_single_desktop_without_titles_is_a_row_of_icons() {
        let mut st = state(Some(sample(0, &[("", &["Informe", "Correo"])])));
        st.settings.desktops.titles = false;
        assert_eq!(texts(&mut st, None, 0.0), ["Escritorio 1", "Un solo escritorio"]);
    }

    #[test]
    fn it_opens_on_the_current_one_and_the_wheel_moves_a_row() {
        let list: Vec<(&str, &[&str])> = (0..7).map(|_| ("", &[] as &[&str])).collect();
        let mut st = state(Some(sample(5, &list)));
        let on = Some(LIST.center());
        let first = |st: &mut AppState, wheel| {
            let t = texts(st, on, wheel);
            t.into_iter().find(|t| t.starts_with("Escritorio")).unwrap()
        };
        assert_eq!(first(&mut st, 0.0), "Escritorio 5");
        assert_eq!(first(&mut st, 1.0), "Escritorio 4");
        assert_eq!(first(&mut st, 1.0), "Escritorio 3");
        assert_eq!(
            first(&mut st, 0.0),
            "Escritorio 3",
            "se queda donde la dejó, sin el actual a la vista"
        );
        // Otra foto con el mismo actual no la mueve; al cambiar de escritorio, sí.
        set(&mut st, Some(sample(5, &list)));
        assert_eq!(first(&mut st, 0.0), "Escritorio 3");
        set(&mut st, Some(sample(0, &list)));
        assert_eq!(first(&mut st, 0.0), "Escritorio 1");
        set(&mut st, Some(sample(1, &list)));
        assert_eq!(first(&mut st, 0.0), "Escritorio 1", "el nuevo ya se veía");
        // Y al volver a abrirse empieza por el actual.
        set(&mut st, None);
        set(&mut st, Some(sample(6, &list)));
        assert_eq!(first(&mut st, 0.0), "Escritorio 5");
    }

    /// Pulsa en `at` y devuelve lo que pide la página; `None` si ahí no hay mano.
    fn press(st: &mut AppState, at: Point) -> Option<Click> {
        let mut hit = None;
        crate::paint_bench::paint(420, 140, |ui| {
            draw(ui, st, BODY);
            hit = ui.hits.iter().rfind(|h| h.rect.contains(at)).map(|h| (h.id, h.cursor));
        });
        let (id, cursor) = hit?;
        assert_eq!(cursor, crate::ui::CursorKind::Hand);
        let input = Input {
            mouse: Some(at).into(),
            clicked: Some((id, crate::ui::MouseButton::Left)),
            ..Default::default()
        };
        crate::paint_bench::paint_with(420, 140, input, |ui| draw(ui, st, BODY));
        match std::mem::take(&mut st.cmds)[..] {
            [Command::Desktops(c)] => Some(c),
            ref other => panic!("{other:?}"),
        }
    }

    fn row(i: usize, x: f32) -> Point {
        Point::new(LIST.x + x, LIST.y + (i as f32 + 0.5) * ROW_H)
    }

    #[test]
    fn a_click_asks_for_the_desktop_or_the_window_under_it() {
        let mut st = state(Some(sample(
            0,
            &[("Trabajo", &["Informe"]), ("Casa", &["Notas", "Fotos"]), ("", &[])],
        )));
        assert_eq!(press(&mut st, row(1, 20.0)), Some(Click::Desktop(1)), "el nombre");
        let windows_x = NAME_X + st.ui.desktops.name_w + NAME_GAP;
        assert_eq!(press(&mut st, row(1, windows_x + 5.0)), Some(Click::Window(1, 0)));
        let second = st.ui.desktops.fits[1].as_ref().unwrap().slots[1].x;
        assert_eq!(press(&mut st, row(1, windows_x + second + 5.0)), Some(Click::Window(1, 1)));
        assert_eq!(press(&mut st, row(1, LIST.w - 3.0)), Some(Click::Desktop(1)), "el resto de la fila");
        assert_eq!(press(&mut st, row(2, windows_x + 5.0)), Some(Click::Desktop(2)), "uno vacío");
        // El de ahora no se pulsa, pero sus ventanas sí.
        assert_eq!(press(&mut st, row(0, 20.0)), None);
        assert_eq!(press(&mut st, row(0, windows_x + 5.0)), Some(Click::Window(0, 0)));
        // Con uno solo, cada fila es una ventana.
        let mut st = state(Some(sample(0, &[("", &["Informe", "Correo"])])));
        assert_eq!(press(&mut st, row(1, 200.0)), Some(Click::Window(0, 1)));
    }

    #[test]
    fn a_variant_says_it_like_the_language_it_comes_from() {
        use notchi_core::i18n::scoped;
        for (tag, says) in [
            (
                "en-GB",
                [
                    "You can't switch desktops here",
                    "Couldn't switch desktops",
                    "Couldn't show that window",
                ],
            ),
            (
                "es-419",
                [
                    "Aquí no se puede cambiar de escritorio",
                    "No se pudo cambiar de escritorio",
                    "No se pudo mostrar esa ventana",
                ],
            ),
        ] {
            let _lang = scoped(Lang::from_tag(tag).unwrap());
            assert_eq!([&CANNOT, &FAILED, &NOT_SHOWN].map(|t| t.get()), says, "{tag}");
        }
    }

    #[test]
    fn where_it_cannot_switch_it_says_so_and_offers_nothing() {
        let mut st = state(Some(sample(0, &[("Trabajo", &["Informe"]), ("Casa", &["Notas"])])));
        st.ui.desktops.failed = Some(Miss::Window);
        assert!(texts(&mut st, None, 0.0).contains(&"No se pudo mostrar esa ventana".to_string()));
        assert_eq!(press(&mut st, row(1, 20.0)), Some(Click::Desktop(1)), "se puede volver a pulsar");
        st.ui.desktops.failed = Some(Miss::Desktop);
        assert!(texts(&mut st, None, 0.0).contains(&"No se pudo cambiar de escritorio".to_string()));
        assert_eq!(press(&mut st, row(1, 20.0)), None, "hasta que caduque el aviso");
        st.ui.desktops.failed = None;
        st.desktop_means.ignored();
        st.desktop_means.ignored();
        assert!(texts(&mut st, None, 0.0).contains(&"Aquí no se puede cambiar de escritorio".to_string()));
        let windows_x = NAME_X + st.ui.desktops.name_w + NAME_GAP;
        assert_eq!(press(&mut st, row(1, 20.0)), None);
        assert_eq!(press(&mut st, row(1, windows_x + 5.0)), None);
        assert_eq!(press(&mut st, row(0, windows_x + 5.0)), Some(Click::Window(0, 0)), "aquí sí");
    }

    #[test]
    fn each_icon_is_asked_for_once() {
        let mut b = Arc::unwrap_or_clone(sample(0, &[("", &["a", "b", "c"]), ("", &["d"])]));
        b.desktops[0].windows[0].app = "x.exe".into();
        b.desktops[0].windows[1].app = "x.exe".into();
        b.desktops[1].windows[0].app = "y.exe".into();
        let mut st = state(Some(b.into()));
        assert_eq!(icons_wanted(&st), ["x.exe", "y.exe"]);
        st.app_icons.insert("x.exe".into(), None);
        assert_eq!(icons_wanted(&st), ["y.exe"]);
        assert_eq!((icon_px(1.0), icon_px(2.0)), (20, 39));
    }
}
