use super::*;
use crate::gfx::Gfx;
use crate::paint_bench::paint_with;
use crate::ui::{Input, MouseButton};
use notchi_core::i18n::Lang;
use notchi_core::mirror::Area;
use notchi_core::resource_prefs::ResourcePrefs;
use serde_json::{json, Value};

const BODY: Rect = Rect::new(0.0, 0.0, 420.0, 140.0);
const GB: f64 = 1_073_741_824.0;

fn photo(ago: f64, cpu: f64) -> Value {
    json!({
        "ago": ago, "cpu": cpu, "memory": { "used": 9.8 * GB, "total": 16.0 * GB },
        "gpu": { "load": 18, "memory": 2.0 * GB }, "network": { "down": 1_258_291, "up": 81_920 },
        "disk": { "busy": 5, "bytes": 12_582_912 }, "space": { "drive": "C", "used": 840, "total": 1000 },
        "battery": { "percent": 73, "charging": true }, "uptime": 11_520
    })
}

fn state(show: &[&str], photos: &[Value]) -> AppState {
    let mut st = AppState::new(Default::default(), Default::default());
    st.settings.pages.resources = true;
    st.settings.resources = ResourcePrefs::from_value(&json!({ "show": show }));
    sample(&mut st, photos);
    st
}

const USUAL: [&str; 4] = ["cpu", "memory", "gpu", "network"];
const ALL: [&str; 8] = ["cpu", "memory", "gpu", "network", "disk", "space", "battery", "uptime"];

/// Lo mismo en la vista `view`.
fn state_in(view: View, show: &[&str], photos: &[Value]) -> AppState {
    let mut st = state(show, photos);
    st.settings.resources.view = view.name().to_string();
    sample(&mut st, photos);
    st
}

fn texts_with(st: &mut AppState, input: Input) -> Vec<String> {
    let (drawn, _) = paint_with(420, 140, input, |ui| draw(ui, st, BODY));
    let texts = drawn.into_iter().map(|d| d.text.to_string());
    texts.filter(|t| !t.is_empty()).collect()
}

/// La página a `dpi`, con el `Gfx` vestido por `dress`.
fn paint_as(dpi: f32, dress: impl FnOnce(&mut Gfx), f: impl FnOnce(&mut Ui)) -> Gfx {
    let mut g = Gfx::software(dpi, Default::default()).unwrap();
    dress(&mut g);
    let full = windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: (BODY.w * dpi / 96.0) as i32,
        bottom: (BODY.h * dpi / 96.0) as i32,
    };
    g.set_surface(full.right, full.bottom).unwrap();
    let (mut input, mut hits) = (Input::default(), Vec::new());
    let mut c = g.begin(full).unwrap();
    f(&mut Ui::new(&mut c, &mut input, &mut hits, 0.0));
    drop(c);
    g.end().unwrap();
    g
}

fn texts(st: &mut AppState) -> Vec<String> {
    texts_with(st, Input::default())
}

#[test]
fn each_state_says_its_own() {
    // Lo de serie, con la primera en grande y los detalles solo en ella.
    let mut st = state(&USUAL, &[photo(0.0, 42.0)]);
    let list = ["Memoria", "61 %", "Gráfica", "18 %", "Red", "↓ 1,2 MB/s"];
    assert_eq!(texts(&mut st), [&["Procesador", "42 %"][..], &list].concat());
    // La red en grande dice también la subida.
    let mut st = state(&["network"], &[photo(0.0, 42.0)]);
    assert_eq!(texts(&mut st), ["↑ 80 KB/s", "Red", "↓ 1,2 MB/s"]);
    // El tiempo encendido no tiene ni barra ni gráfica.
    let mut st = state(&["uptime"], &[photo(0.0, 42.0)]);
    assert_eq!(texts(&mut st), ["Tiempo encendido", "3 h 12 min"]);
    // Antes de la primera lectura, cada uno en su sitio y sin cifra.
    let mut st = state(&["cpu", "memory"], &[]);
    assert_eq!(texts(&mut st), ["Procesador", "—", "Memoria", "—"]);
}

#[test]
fn what_this_pc_does_not_have_takes_no_room() {
    let mut p = photo(0.0, 42.0);
    p.as_object_mut().unwrap().remove("gpu");
    let mut st = state(&USUAL, &[p]);
    let texts = texts(&mut st);
    assert!(!texts.iter().any(|t| t == "Gráfica") && texts.len() == 6, "{texts:?}");
}

#[test]
fn with_nothing_to_show_it_leads_to_its_section() {
    let mut st = state(&[], &[photo(0.0, 42.0)]);
    assert_eq!(texts(&mut st), ["No hay ningún recurso elegido", "Elegir"]);
    let input = Input {
        clicked: Some((wid("resources.choose"), MouseButton::Left)),
        ..Input::default()
    };
    texts_with(&mut st, input);
    assert_eq!(st.cmds, [Command::OpenSettings]);
    assert_eq!(notchi_core::settings_schema::page_section("resources").key(), "resources");
}

#[test]
fn the_wheel_moves_only_the_list() {
    let mut st = state(&ALL, &[photo(0.0, 42.0)]);
    let at = |x: f32, wheel: f32| Input {
        mouse: Some(Point::new(x, 80.0)).into(),
        wheel,
        ..Input::default()
    };
    let t = texts_with(&mut st, at(300.0, -1.0));
    assert_eq!((t[0].as_str(), t[2].as_str()), ("Procesador", "Gráfica"));
    // Sobre el bloque grande no es suya: cambia de página.
    let mut left = 0.0;
    paint_with(420, 140, at(100.0, -1.0), |ui| {
        draw(ui, &mut st, BODY);
        left = ui.input.wheel;
    });
    assert_eq!((left, st.ui.resources_first), (-1.0, 1));
    // Si caben todas, tampoco.
    let mut st = state(&USUAL, &[photo(0.0, 42.0)]);
    paint_with(420, 140, at(300.0, -1.0), |ui| {
        draw(ui, &mut st, BODY);
        left = ui.input.wheel;
    });
    assert_eq!((left, st.ui.resources_first), (-1.0, 0));
}

/// Cuántos puntos de esa zona de la imagen son casi de ese color.
fn count(px: &[u8], c: Color, area: Rect) -> usize {
    let near = |a: u8, b: f32| (f32::from(a) - b * 255.0).abs() < 40.0;
    let w = BODY.w as usize;
    let inside = |i: usize| area.contains(Point::new((i % w) as f32, (i / w) as f32));
    let same = |p: &[u8]| p[3] > 230 && near(p[0], c.b) && near(p[1], c.g) && near(p[2], c.r);
    px.chunks(4).enumerate().filter(|(i, p)| inside(*i) && same(p)).count()
}

fn pixels(st: &mut AppState) -> Vec<u8> {
    let (_, g) = paint_with(420, 140, Input::default(), |ui| {
        let turned = ui.facing(Area::Notch, BODY);
        ui.c.fill_rect(BODY, palette::ISLAND);
        draw(ui, st, BODY);
        ui.unturn(turned);
    });
    g.pixels().2
}

#[test]
fn a_high_one_is_orange_and_carries_a_triangle() {
    let lasting = |cpu: f64| {
        let photos: Vec<Value> = (0..12).rev().map(|i| photo(f64::from(i), cpu)).collect();
        state(&["memory", "cpu"], &photos)
    };
    let list = Rect::new(212.0, 36.0, 168.0, 84.0);
    let orange = |st: &mut AppState| count(&pixels(st), palette::ORANGE, list);
    let (calm, high) = (orange(&mut lasting(42.0)), orange(&mut lasting(97.0)));
    assert_eq!(calm, 0);
    // La barra, de 163 × 4, y además el triángulo.
    assert!(high > 163 * 3, "{high}");
    let mut st = state(&["memory", "cpu"], &[photo(0.0, 97.0)]);
    assert!(!st.resources.rows[1].high, "hace falta que dure");
    let calm = texts(&mut st);
    st.resources.rows[1].high = true;
    assert_eq!(texts(&mut st), calm, "el triángulo no quita ni cambia ningún texto");
}

#[test]
fn right_to_left_the_bars_and_the_graph_are_turned() {
    // Medio minuto medido y una barra al 61 %: de izquierda a derecha, la
    // gráfica queda a la derecha de su bloque y la barra empieza a la izquierda.
    let photos: Vec<Value> = (0..29).rev().map(|i| photo(f64::from(i), 90.0)).collect();
    let mut st = state(&["cpu", "memory"], &photos);
    st.settings.resources.warn = false;
    sample(&mut st, &photos);
    let halves = |r: Rect, px: &[u8]| {
        let (a, b) = r.split_left(r.w / 2.0);
        (count(px, ACCENT, a), count(px, ACCENT, b))
    };
    let (big, list) = (Rect::new(40.0, 36.0, 156.0, 84.0), Rect::new(212.0, 36.0, 168.0, 84.0));
    let px = pixels(&mut st);
    let (graph, bar) = (halves(big, &px), halves(list, &px));
    assert!(graph.0 < 10 && graph.1 > 60, "{graph:?}");
    assert!(bar.0 > 2 * bar.1 && bar.1 > 0, "{bar:?}");
    let _rtl = notchi_core::i18n::scoped(Lang::pseudo(notchi_core::pseudo::Pseudo::Arabic));
    let px = pixels(&mut st);
    let (graph, bar) = (halves(big.mirrored(BODY), &px), halves(list.mirrored(BODY), &px));
    assert!(graph.1 < 10 && graph.0 > 60, "{graph:?}");
    assert!(bar.1 > 2 * bar.0 && bar.0 > 0, "{bar:?}");
}

#[test]
fn a_hundred_readings_do_not_empty_the_shape_cache() {
    // La gráfica es otra en cada lectura: guardada, echaría de la caché la
    // silueta y los anillos, que se repiten (spec, 7.1).
    let mut g = crate::gfx::Gfx::software(96.0, Default::default()).unwrap();
    g.set_surface(420, 140).unwrap();
    let full = windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 420,
        bottom: 140,
    };
    let mut kept = Vec::new();
    for i in 0..100 {
        // Las vistas, por turno, y todas las cifras distintas en cada lectura.
        let view = View::ALL[i as usize % View::ALL.len()];
        let mut now = photo(0.0, f64::from(i));
        now["memory"]["used"] = json!(f64::from(100 - i) * 0.16 * GB);
        now["gpu"]["load"] = json!((i * 7) % 100);
        now["network"]["down"] = json!(i * 10_000);
        let mut st = state_in(view, &USUAL, &[photo(1.0, f64::from(100 - i)), now]);
        let (mut input, mut hits) = (Input::default(), Vec::new());
        let mut c = g.begin(full).unwrap();
        c.ring(Point::new(20.0, 20.0), 7.0, 2.0, 0.4, palette::TRACK, ACCENT);
        draw(&mut Ui::new(&mut c, &mut input, &mut hits, 0.0), &mut st, BODY);
        drop(c);
        g.end().unwrap();
        kept.push(g.shapes_kept());
    }
    assert!(kept.iter().all(|n| *n == 1), "solo el anillo: {kept:?}");
}

#[test]
fn the_look_of_rusty_files_reaches_the_bars_and_the_graph() {
    // Su énfasis en vez del azul de Notchi, con la pantalla al 125 % (D388).
    let accent = notchi_core::geom::Color::hex(0x60CDFF);
    let count = |accents: notchi_core::skin::Accents, of: notchi_core::geom::Color, left: bool| {
        let mut st = state(&USUAL, &minute(|_| 50.0));
        let g = paint_as(120.0, |g| g.set_accents(accents), |ui| draw(ui, &mut st, BODY));
        let (w, _, px) = g.pixels();
        let near = |a: u8, b: f32| (f32::from(a) - b * 255.0).abs() < 3.0;
        px.chunks_exact(4)
            .enumerate()
            .filter(|(i, p)| ((i % w as usize) < 250) == left && near(p[0], of.b) && near(p[1], of.g) && near(p[2], of.r))
            .count()
    };
    let rusty = || notchi_core::skin::Accents {
        blue: Some(accent),
        ..Default::default()
    };
    for left in [true, false] {
        assert!(count(Default::default(), ACCENT, left) > 20);
        assert!(count(rusty(), accent, left) > 20, "{left}");
        assert_eq!(count(rusty(), ACCENT, left), 0, "{left}");
    }
}

#[test]
fn the_bars_say_everything_in_one_line() {
    let mut st = state_in(View::Bars, &USUAL, &[photo(0.0, 42.0)]);
    let mut said = texts(&mut st);
    said.sort();
    let mut want = [
        "Procesador",
        "42 %",
        "Memoria",
        "61 %",
        "9,8 de 16 GB",
        "Gráfica",
        "18 %",
        "2,0 GB",
        "Red",
        "↓ 1,2 MB/s",
        "↑ 80 KB/s",
    ];
    want.sort();
    assert_eq!(said, want);
    let mut st = state_in(View::Bars, &["cpu", "uptime"], &[]);
    assert_eq!(texts(&mut st), ["Procesador", "—", "Tiempo encendido", "—"]);
}

#[test]
fn the_figures_come_first_and_their_names_under_them() {
    let mut st = state_in(View::Figures, &USUAL, &[photo(0.0, 42.0)]);
    let want = ["42 %", "Procesador", "61 %", "Memoria", "9,8 de 16 GB", "18 %", "Gráfica", "2,0 GB"];
    let net = ["↓ 1,2 MB/s", "Red", "↑ 80 KB/s"];
    assert_eq!(texts(&mut st), [&want[..], &net].concat());
    let mut st = state_in(View::Figures, &["uptime"], &[]);
    assert_eq!(texts(&mut st), ["—", "Tiempo encendido"]);
}

#[test]
fn the_rings_carry_their_figure_inside() {
    let mut st = state_in(View::Rings, &USUAL, &[photo(0.0, 42.0)]);
    let want = ["42 %", "Procesador", "61 %", "Memoria", "9,8 de 16 GB", "18 %", "Gráfica", "2,0 GB"];
    assert_eq!(texts(&mut st), [&want[..], &["1,2", "Red", "↓ MB/s"]].concat());
    // Sin parte no hay anillo, solo su cifra.
    let mut st = state_in(View::Rings, &["uptime"], &[photo(0.0, 42.0)]);
    assert_eq!(texts(&mut st), ["3 h 12 min", "Tiempo encendido"]);
    let track = |st: &mut AppState| pixels(st).chunks(4).filter(|p| p[0] == p[1] && (30..=60).contains(&p[0])).count();
    assert!(track(&mut st) < 100);
    // Recién abierta, el anillo vacío.
    let mut st = state_in(View::Rings, &["cpu"], &[]);
    assert_eq!(texts(&mut st), ["—", "Procesador"]);
    assert!(track(&mut st) > 400, "{}", track(&mut st));
}

#[test]
fn each_graph_has_its_last_minute() {
    let line = minute(|ago| 40.0 + 30.0 * (ago * 0.3).sin());
    let mut st = state_in(View::Graphs, &["memory", "network", "uptime"], &line);
    let want = ["Memoria", "61 %", "Red", "↓ 737 KB/s", "Tiempo encendido", "3 h 12 min"];
    assert_eq!(texts(&mut st), want);
    let shape = |g: &Graph| (g.dots.is_empty(), g.up.is_empty());
    let graphs: Vec<_> = st.resources.graphs.iter().map(shape).collect();
    assert_eq!(graphs, [(false, true), (false, false), (true, true)]);
    // Sola, o con otra, dice también su detalle.
    let mut st = state_in(View::Graphs, &["memory", "cpu"], &line);
    assert_eq!(texts(&mut st)[..3], ["9,8 de 16 GB", "Memoria", "61 %"]);
    // Las vistas sin gráfica no llevan puntos.
    for view in [View::Bars, View::Figures, View::Rings] {
        let st = state_in(view, &USUAL, &line);
        assert!(st.resources.graphs.iter().all(|g| g.dots.is_empty() && g.up.is_empty()), "{view:?}");
    }
    // La muestra de Configuración, llena, con la subida.
    let example = board(&Monitor::example(Kinds::NONE), &st.settings, EXAMPLE_AT);
    assert!(example.graphs.iter().all(|g| g.dots.len() > 20));
    let mut st = state_in(View::Graphs, &["network"], &[]);
    st.resources = board(&Monitor::example(Kinds::NONE), &st.settings, EXAMPLE_AT);
    assert!(st.resources.graphs[0].up.len() > 20);
}

#[test]
fn a_name_in_two_lines_is_never_broken_inside_a_word() {
    let w = lay(View::Figures, 4, 0)[0].rect.w - 2.0 * COLUMN_PAD;
    let mut bad = Vec::new();
    for lang in Lang::all() {
        let _l = notchi_core::i18n::scoped(lang);
        paint_with(420, 140, Input::default(), |ui| {
            let names = Kind::ALL.iter().map(|k| k.label()).filter(|n| short(n).is_none());
            for word in names.flat_map(str::split_whitespace) {
                if !ui.c.fits(word, &TextStyle::new(TEXT_SIZE), w) {
                    bad.push(format!("{} {word}", lang.tag()));
                }
            }
        });
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn every_view_shows_in_every_style() {
    // Con la letra y los colores de cada estilo, sobre un fondo oscuro y uno
    // claro: lo del cristal lo pone la pantalla de detrás. Con `NOTCHI_DUMP`
    // deja las imágenes.
    use notchi_core::settings::Style;
    let photos = minute(|ago| if ago < 12.0 { 97.0 } else { 45.0 + 30.0 * (ago * 0.4).sin() });
    for (lang, tag) in [(Lang::ES, "es"), (Lang::pseudo(notchi_core::pseudo::Pseudo::Arabic), "ar")] {
        let _l = notchi_core::i18n::scoped(lang);
        for view in View::ALL {
            let mut st = state_in(view, &USUAL, &photos);
            let styles = [Style::Classic, Style::Smoke, Style::Light, Style::Frost, Style::Liquid];
            for (style, back) in styles.into_iter().flat_map(|s| [(s, 0x202428), (s, 0xE8ECEF)]) {
                let look = st.settings.skin.params(style, None).look;
                let shot = |st: &mut AppState, on: bool| {
                    paint_as(
                        96.0,
                        |g| g.set_look(look),
                        |ui| {
                            ui.c.unthemed(|c| c.fill_rect(BODY, Color::hex(back)));
                            let turned = ui.facing(Area::Notch, BODY);
                            ui.c.fill_rect(BODY, palette::ISLAND);
                            if on {
                                draw(ui, st, BODY);
                            }
                            ui.unturn(turned);
                        },
                    )
                };
                let (empty, full) = (shot(&mut st, false), shot(&mut st, true));
                crate::paint_bench::dump(&full, &format!("{}-{style:?}-{back:x}-{tag}", view.name()));
                // Lo que se distingue bien de su fondo, en cada recurso.
                let seen = |r: Rect| {
                    let (a, b) = (empty.pixels().2, full.pixels().2);
                    let far = |i: usize| (0..3).map(|c| a[4 * i + c].abs_diff(b[4 * i + c]) as u32).sum::<u32>() > 90;
                    (0..420 * 140)
                        .filter(|i| r.contains(Point::new((i % 420) as f32, (i / 420) as f32)) && far(*i))
                        .count()
                };
                for p in lay(view, USUAL.len(), 0) {
                    let n = seen(p.rect);
                    assert!(n > 150, "{view:?} {style:?} {back:x} {tag} {}: {n}", p.row);
                }
            }
        }
    }
}
