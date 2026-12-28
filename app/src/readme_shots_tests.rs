//! Las escenas del README de GitHub, pintadas por la propia app sin ventana
//! ni ratón (como `paint_bench`) y con datos de ejemplo. Solo pinta si está
//! `NOTCHI_DUMP`; `tools/readme_shots.py` les pone el fondo.

use super::*;
use crate::gfx::{notch_segments, ImageData};
use crate::state::HudKind;
use notchi_core::closed_layout::Piece;
use notchi_core::counter::{Counter, Entry, WATER};
use notchi_core::devices::DeviceKind;
use notchi_core::i18n::{scoped, Lang};
use notchi_core::pomodoro::Phase;
use notchi_core::resources::{Chip, Kind};
use notchi_core::settings::{Settings, Style};
use notchi_core::store::Store;
use notchi_core::todo::{ListColor, Priority};

const DPI: f32 = 192.0;
const WALL: f64 = 1_790_000_000.0;
/// El reloj de la animación de las escenas, parado: con el de verdad el
/// ecualizador y la barra de la canción cambian de una pasada a otra.
pub(super) const NOW: f64 = 1000.0;

fn at(day: u8, hour: u8, minute: u8) -> LocalDateTime {
    LocalDateTime {
        year: 2026,
        month: 12,
        day,
        hour,
        minute,
        second: 0,
    }
}

/// Una imagen dibujada aquí: un sol sobre franjas de color, sin nada de nadie.
fn art(w: u32, h: u32, top: [f32; 3], bottom: [f32; 3], sun: [f32; 3]) -> crate::gfx::Image {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    let (cx, cy, r) = (w as f32 * 0.5, h as f32 * 0.52, h as f32 * 0.27);
    for y in 0..h {
        for x in 0..w {
            let t = y as f32 / h as f32;
            let mut c = [0, 1, 2].map(|i| top[i] + (bottom[i] - top[i]) * t);
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            let k = (r - d + 0.5).clamp(0.0, 1.0);
            // Las olas de abajo tapan el sol.
            let wave = h as f32 * 0.66 + (x as f32 / w as f32 * 9.0).sin() * h as f32 * 0.03;
            c = [0, 1, 2].map(|i| c[i] + (sun[i] - c[i]) * k);
            let under = (y as f32 - wave).clamp(0.0, 1.0);
            c = [0, 1, 2].map(|i| c[i] + (bottom[i] * 0.55 - c[i]) * under);
            px.extend([c[2], c[1], c[0]].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8));
            px.push(255);
        }
    }
    ImageData::new(w, h, px)
}

fn song(st: &mut AppState, es: bool) {
    let (title, artist) = if es {
        ("Un verano", "Los Ejemplos")
    } else {
        ("One Summer", "The Examples")
    };
    let json = format!(
        r#"{{"media":{{"title":"{title}","artist":"{artist}","app":"Spotify","duration":214,"position":83,"playing":true,"art":"square"}}}}"#
    );
    if let Some(AppEvent::Media(m)) = crate::sim::parse(&json) {
        st.media = m;
    }
    if let Some(m) = st.media.as_mut() {
        m.timeline.sampled_at = NOW;
        let a = art(248, 248, [0.98, 0.55, 0.35], [0.55, 0.20, 0.55], [1.0, 0.86, 0.55]);
        m.art_color = Some(a.accent_color().for_island_accent());
        m.art = Some(a);
    }
    let lines = if es {
        "[01:10.0]La tarde se quedó dormida\n[01:15.0]con la ventana sin cerrar\n[01:21.0]y el mar contaba despacito\n[01:27.0]lo que tardamos en llegar\n[01:33.0]Un verano cabe entero\n[01:38.0]en un minuto de sol"
    } else {
        "[01:10.0]The afternoon had fallen sleepy\n[01:15.0]we left the window open wide\n[01:21.0]the sea was slowly counting backwards\n[01:27.0]the days we never tried to hide\n[01:33.0]One whole summer fits inside\n[01:38.0]a single minute of the sun"
    };
    if let Some(m) = &st.media {
        st.lyrics = crate::state::LyricsState {
            track_key: m.track_key.clone(),
            status: crate::state::LyricsStatus::Found,
            lyrics: Some(notchi_core::lrc::parse_lrc(lines)),
            source: "LRCLIB".into(),
        };
    }
}

pub(super) fn video(st: &mut AppState, es: bool) {
    let (title, who) = if es {
        ("Cómo funcionan las mareas", "Ciencia de Ejemplo")
    } else {
        ("How the tides work", "Example Science")
    };
    let json = format!(
        r#"{{"media":{{"title":"{title}","artist":"{who}","app":"YouTube","duration":742,"position":318,"playing":true,"video":true,"art":"wide"}}}}"#
    );
    if let Some(AppEvent::Media(m)) = crate::sim::parse(&json) {
        st.media = m;
    }
    if let Some(m) = st.media.as_mut() {
        m.timeline.sampled_at = NOW;
        let a = art(440, 248, [0.20, 0.45, 0.80], [0.10, 0.50, 0.60], [0.95, 0.97, 1.0]);
        m.art_color = Some(a.accent_color().for_island_accent());
        m.art = Some(a);
    }
}

fn tasks(st: &mut AppState, es: bool) {
    let todo = &mut st.store.todo;
    let now = at(22, 9, 0);
    let home = todo.add_list(if es { "Casa" } else { "Home" }, ListColor::Mint);
    let work = todo.add_list(if es { "Trabajo" } else { "Work" }, ListColor::Sky);
    let trip = todo.add_list(if es { "Viaje" } else { "Trip" }, ListColor::Coral);
    let day = |d: u8| Some(Date::of(&at(d, 0, 0)));
    let all: [(&str, &str, Option<Date>, Option<u16>, Option<u32>); 13] = [
        ("Send the invoice", "Enviar la factura", day(22), Some(18 * 60 + 30), work),
        ("Water the plants", "Regar las plantas", day(22), None, home),
        ("Call Ana", "Llamar a Ana", day(22), Some(20 * 60), None),
        ("Review the budget", "Revisar el presupuesto", day(22), None, work),
        ("Buy train tickets", "Comprar los billetes de tren", day(23), Some(10 * 60), trip),
        ("Pack the suitcase", "Hacer la maleta", day(26), None, trip),
        ("Team meeting", "Reunión de equipo", day(28), Some(9 * 60 + 30), work),
        ("Change the filter", "Cambiar el filtro", day(17), None, home),
        ("Dentist", "Dentista", day(29), Some(16 * 60), None),
        ("Return the books", "Devolver los libros", day(10), None, home),
        ("Frame the photos", "Enmarcar las fotos", None, None, home),
        ("Learn a new recipe", "Aprender una receta nueva", None, None, None),
        ("Plan the summer trip", "Planear el viaje de verano", None, None, trip),
    ];
    let mut ids = Vec::new();
    for (en, sp, date, time, list) in all {
        let id = todo.add(if es { sp } else { en }, date, now).expect("tarea");
        if let Some(l) = list {
            todo.set_list(id, l);
        }
        if time.is_some() {
            todo.set_time(id, time);
        }
        ids.push(id);
    }
    todo.check(ids[1], at(22, 9, 40));
    todo.check(ids[7], at(17, 12, 0));
    todo.check(ids[9], at(10, 12, 0));
}

fn shelf(st: &mut AppState, es: bool) {
    let names = if es {
        ["Portada.png", "Informe final.pdf", "Fotos del viaje", "Notas.docx"]
    } else {
        ["Cover.png", "Final report.pdf", "Trip photos", "Notes.docx"]
    };
    let paths: Vec<String> = names.iter().map(|n| format!(r"C:\Demo\{n}")).collect();
    st.store.shelf.add(&paths, at(22, 12, 0));
    use notchi_core::shelf::PathInfo;
    let info = [
        PathInfo::File(2_410_000),
        PathInfo::File(884_000),
        PathInfo::Folder,
        PathInfo::File(46_000),
    ];
    for (p, i) in paths.iter().zip(info) {
        st.shelf_info.insert(p.clone(), i);
    }
    let folder = st.store.shelf.items.iter().find(|i| i.path == paths[2]).map(|i| i.id);
    if let Some(id) = folder {
        st.store.shelf.set_folder(id, true);
    }
    let a = art(192, 128, [0.98, 0.55, 0.35], [0.55, 0.20, 0.55], [1.0, 0.86, 0.55]);
    st.shelf_thumbs.insert(paths[0].clone(), Some(a));
}

pub(super) fn devices(st: &mut AppState, es: bool) {
    for (id, name, kind, percent, charging) in [
        ("a", if es { "Auriculares" } else { "Headphones" }, "headset", 85, false),
        ("b", if es { "Ratón" } else { "Mouse" }, "mouse", 62, false),
        ("c", if es { "Mando" } else { "Controller" }, "gamepad", 34, false),
        ("d", if es { "Teclado" } else { "Keyboard" }, "keyboard", 91, true),
    ] {
        let read = |kind: &str| {
            crate::sim::parse(&format!(
                r#"{{"device":{{"id":"{id}","source":"bluetooth","name":"{name}","kind":"{kind}","battery":{percent},"charging":{charging}}}}}"#
            ))
        };
        let caps = kind[..1].to_uppercase() + &kind[1..];
        match read(kind).or_else(|| read(&caps)) {
            Some(AppEvent::Device(r)) => st.devices.upsert(r, 0.0),
            _ => panic!("{name}"),
        };
    }
}

fn clips(st: &mut AppState, es: bool) {
    let now = WALL as i64;
    let texts = if es {
        [
            ("Calle del Ejemplo 12, 3.º B", 8000),
            ("La reunión pasa a las 10:30, en la sala pequeña.", 2500),
            ("git log --oneline --graph", 1300),
            ("https://github.com/NiAlCa/notchi", 20),
        ]
    } else {
        [
            ("12 Example Street, 3rd floor", 8000),
            ("The meeting moves to 10:30, in the small room.", 2500),
            ("git log --oneline --graph", 1300),
            ("https://github.com/NiAlCa/notchi", 20),
        ]
    };
    for (i, (t, ago)) in texts.into_iter().enumerate() {
        let id = st.clips.add(t, now - ago);
        if i == 0 {
            st.clips.set_pinned(id.unwrap(), true);
        }
    }
}

pub(super) fn state(es: bool, style: Style) -> AppState {
    let mut s = Settings::default();
    s.style = style;
    s.devices.enabled = true;
    s.pages.devices = true;
    let mut store = Store::default();
    for (h, m, ml) in [(9, 5, 250), (10, 40, 250), (12, 15, 250), (14, 0, 250), (16, 30, 150)] {
        store.counts.push(Entry {
            at: at(22, h, m),
            n: ml,
            of: WATER,
        });
    }
    let mut st = AppState::new(s, store);
    st.power.has_battery = true;
    st.power.percent = Some(72);
    st.volume = crate::state::VolumeState {
        level: 0.6,
        muted: false,
        known: true,
    };
    st.local = at(22, 18, 9);
    st.now = NOW;
    st.wall = WALL;
    song(&mut st, es);
    tasks(&mut st, es);
    shelf(&mut st, es);
    clips(&mut st, es);
    let p = &mut st.ui.planner;
    (p.year, p.month, p.selected) = (2026, 12, Date::of(&st.local));
    st.pomodoro.set_phase(Phase::Focus);
    st.pomodoro.start(WALL - 9.0 * 60.0 - 24.0);
    st
}

/// Lo que solo enseñan las imágenes del README: tareas con prioridad y
/// etiquetas, y un contador propio. Fuera de `state`, que lo usan otros tests.
fn extras(st: &mut AppState, es: bool) {
    let marks = [
        ("Send the invoice", "Enviar la factura", Priority::High, "clients", "clientes"),
        ("Review the budget", "Revisar el presupuesto", Priority::Medium, "money", "dinero"),
        (
            "Plan the summer trip",
            "Planear el viaje de verano",
            Priority::Low,
            "family",
            "familia",
        ),
    ];
    let todo = &mut st.store.todo;
    for (en, sp, priority, tag, etiqueta) in marks {
        let title = if es { sp } else { en };
        let id = todo.tasks.iter().find(|t| t.title == title).expect("tarea").id;
        todo.set_priority(id, priority);
        todo.set_tags(id, if es { etiqueta } else { tag });
    }
    let coffees = Counter {
        id: 1,
        name: if es { "Cafés" } else { "Coffees" }.into(),
        icon: 1, // la taza
        goal: 3,
        ..Default::default()
    };
    for hour in [9, 16] {
        let e = Entry {
            at: at(22, hour, 20),
            n: 1,
            of: coffees.id,
        };
        notchi_core::counter::place(&mut st.store.counts, e);
    }
    st.settings.counters.push(coffees);
}

/// El notch cerrado sin nada sonando y con tres piezas elegidas (`closed` es
/// el de una canción, con su carátula).
fn closed_scenes(es: bool, tag: &str) {
    let mut st = state(es, Style::Classic);
    st.media = None;
    let mut view = View::new(&st);
    still(&mut st, &mut view, &Mode::Closed, &format!("closed-idle-{tag}"));
    // Con batería, el ahorro quita las cifras del PC.
    st.power.ac_online = true;
    let r = &st.settings.resources;
    let cpu = Chip::example(Kind::Cpu, r.units(), r.limits()).expect("una cifra");
    st.chips = vec![(Kind::Cpu, Some(std::rc::Rc::new(cpu)))];
    let c = &mut st.settings.closed;
    (c.left, c.center, c.right) = (Piece::Resource(Kind::Cpu), Piece::Time, Piece::Water);
    still(&mut st, &mut view, &Mode::Closed, &format!("closed-own-{tag}"));
}

/// Mientras vive, `lang` y sus formatos con la hora de 24 h (los pone
/// `install_formats` en la app).
pub(super) fn speaking(lang: Lang) -> (notchi_core::locale::Scoped, impl Drop) {
    let l = scoped(lang);
    let own = notchi_core::locale::Overrides {
        h24: Some(true),
        ..Default::default()
    };
    let formats = (*notchi_core::locale::current()).clone().with_overrides(&own);
    (notchi_core::locale::scoped(formats), l)
}

fn dress(g: &mut Gfx, st: &AppState) {
    let skin = st.settings.skin.params(st.settings.style, None);
    g.set_look(skin.look);
    g.set_accents(skin.accents);
}

fn whole(w: f32, h: f32) -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: (w * DPI / 96.0).round() as i32,
        bottom: (h * DPI / 96.0).round() as i32,
    }
}

/// Un modo quieto, con sitio para las orejas.
fn still(st: &mut AppState, view: &mut View, mode: &Mode, name: &str) {
    let mut g = Gfx::software(DPI, HWND::default()).expect("Direct2D por software");
    dress(&mut g, st);
    // La primera pasada mide; los puntos de página necesitan 1 s para asentarse.
    let end = st.now;
    for i in (0..30).rev() {
        st.now = end - i as f64 / 30.0;
        let geom = geom_for_mode(mode, st, view, false);
        let (w, h) = ((geom.w / 2.0).round() * 2.0 + 48.0, geom.h + 4.0);
        let full = whole(w, h);
        g.set_surface(full.right, full.bottom).expect("DIB");
        let body = Rect::new((w - geom.w) / 2.0, 0.0, geom.w, geom.h);
        let mut c = g.begin(full).expect("begin");
        paint_body(&mut c, body, geom.r, shoulder_for(geom.r));
        draw_content(&mut c, &mut Input::default(), &mut Vec::new(), st, view, mode, body, st.now);
        drop(c);
        g.end().expect("end");
    }
    crate::paint_bench::dump(&g, name);
}

/// Un frame de un cambio de forma en una superficie de `w` de ancho, como el de
/// `App::render`: lo que se va (con los segundos que lleva yéndose y su
/// tamaño) y lo que entra, cada uno en su capa recortada a la silueta, dentro
/// del recorte del cuerpo.
fn morph_frame(
    g: &mut Gfx,
    st: &mut AppState,
    view: &mut View,
    island: &Island,
    ghost: Option<(&Mode, f64, crate::island::Geom)>,
    mode: &Mode,
    full: RECT,
    w: f32,
) {
    let now = st.now;
    let geom = island.current();
    let body = island.body_rect_at(w / 2.0);
    let goal = island.target();
    let lay = Rect::new(w / 2.0 - goal.w / 2.0, 0.0, goal.w, goal.h);
    let alpha = island.content_alpha();
    let mut c = g.begin(full).expect("begin");
    paint_body(&mut c, body, geom.r, shoulder_for(geom.r));
    let pivot = Point::new(body.center().x, body.y);
    c.clip(body);
    let segs = notch_segments(body, geom.r, shoulder_for(geom.r));
    if let Some((m, gone, og)) = ghost {
        let old = Rect::new(body.center().x - og.w / 2.0, 0.0, og.w, og.h);
        let shrink = (geom.w / og.w.max(1.0)).clamp(GHOST_MIN_SCALE, 1.0);
        c.layered_in(Some(&segs), old, outgoing_left(gone), scale_about(pivot, shrink), |c| {
            draw_content(c, &mut Input::default(), &mut Vec::new(), st, view, m, old, now);
        });
    }
    let grow = scale_about(pivot, CONTENT_SCALE_FROM + (1.0 - CONTENT_SCALE_FROM) * alpha);
    let xf = grow * windows::Foundation::Numerics::Matrix3x2::translation(0.0, -CONTENT_DROP * (1.0 - alpha));
    c.layered_in(Some(&segs), lay, alpha, xf, |c| {
        draw_content(c, &mut Input::default(), &mut Vec::new(), st, view, mode, lay, now);
    });
    c.unclip();
    drop(c);
    g.end().expect("end");
}

/// Abrir una página (o cerrarla) entero, frame a frame, por software o sobre
/// Direct3D (`d3d`). Con `masks`, cada capa con su máscara de Direct2D
/// (`PushLayer`) y en su superficie, como antes de D241.
fn morph(page: PageKind, closing: bool, d3d: bool, masks: bool) -> (i32, Vec<Vec<u8>>) {
    const W: f32 = 520.0;
    let mut st = state(true, Style::Classic);
    let mut view = View::new(&st);
    view.page = page;
    // Sin su ecualizador: aquí se miran las capas.
    st.media = None;
    let start = st.now;
    let full = whole(W, 164.0);
    let mut stage = d3d.then(|| crate::gfx::OnD3d::new(full.right, full.bottom, DPI));
    let mut soft = Gfx::software(DPI, HWND::default()).expect("Direct2D por software");
    soft.set_surface(full.right, full.bottom).expect("DIB");
    let g = stage.as_mut().map_or(&mut soft, |s| &mut s.g);
    dress(g, &st);
    if masks {
        g.fail = Some(crate::gfx::LayerPart::Brush);
        g.own_layers = true;
    }
    let (from, to) = if closing {
        (Mode::Open(page), Mode::Closed)
    } else {
        (Mode::Closed, Mode::Open(page))
    };
    let og = geom_for_mode(&from, &st, &view, false);
    let mut island = Island::new(og);
    island.set_target(geom_for_mode(&to, &st, &view, false), 0.0, true);
    let mut frames = Vec::new();
    for i in 1..=60 {
        let t = f64::from(i) / 60.0;
        island.step(1.0 / 60.0, t);
        if island.settled() {
            break;
        }
        st.now = start + t;
        let ghost = (t < OUTGOING_FADE).then_some((&from, t, og));
        frames.push(match stage.as_mut() {
            Some(s) => s.frame(|g| morph_frame(g, &mut st, &mut view, &island, ghost, &to, full, W)),
            None => {
                morph_frame(&mut soft, &mut st, &mut view, &island, ghost, &to, full, W);
                soft.pixels().2
            }
        });
    }
    (full.right, frames)
}

#[test]
fn opening_and_closing_look_as_with_the_direct2d_mask() {
    // Las dos capas seguidas en la misma superficie, compuestas con un `Flush`
    // dentro del recorte del cuerpo, dan lo mismo que con máscara y una
    // superficie cada una (D241).
    let _l = speaking(Lang::ES);
    for (closing, d3d) in [(false, false), (true, false), (false, true), (true, true)] {
        let shot = |masks| morph(PageKind::Pomodoro, closing, d3d, masks);
        let ((w, new), (_, old)) = (shot(false), shot(true));
        assert!(new.len() > 10 && new.len() == old.len(), "{} y {} frames", new.len(), old.len());
        assert!(new.windows(2).any(|f| f[0] != f[1]), "se mueve");
        for (i, (a, b)) in new.iter().zip(&old).enumerate() {
            // Las filas en las que algo cambia más de 2 niveles de 255.
            let row = w as usize * 4;
            let apart = |(x, y): (&[u8], &[u8])| x.iter().zip(y).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
            let rows = a.chunks(row).zip(b.chunks(row)).map(apart).enumerate();
            let rows: Vec<(usize, u8)> = rows.filter(|(_, d)| *d > 2).collect();
            assert!(
                rows.is_empty(),
                "cierra: {closing}, Direct3D: {d3d}, frame {i}: (fila, niveles) {rows:?}"
            );
        }
    }
}

/// La animación de la cabecera: los muelles y los fundidos de verdad
/// (`Island` y lo mismo que hace `App::render`), a `FPS` imágenes por segundo.
fn film(es: bool, tag: &str) {
    let headphones = Mode::Peek(PeekKind::Headphones {
        name: if es { "Auriculares" } else { "Headphones" }.into(),
        battery: Some(85),
    });
    let script = [
        (Mode::Closed, 1.2),
        (Mode::Open(PageKind::Music), 2.2),
        (Mode::Open(PageKind::Pomodoro), 1.9),
        (Mode::Open(PageKind::Water), 1.7),
        (Mode::Open(PageKind::Shelf), 1.7),
        (Mode::Open(PageKind::Todo), 1.9),
        (Mode::Closed, 1.3),
        (headphones, 2.0),
        (Mode::Closed, 0.6),
    ];
    let mut st = state(es, Style::Classic);
    extras(&mut st, es);
    reel(st, &format!("film-{tag}"), &script);
}

/// Un guion de modos con lo que dura cada uno, frame a frame:
/// `<prefix>-NNNN`.
fn reel(mut st: AppState, prefix: &str, script: &[(Mode, f64)]) {
    const FPS: f64 = 25.0;
    const SUB: usize = 4;
    const W: f32 = 520.0;
    const H: f32 = 164.0;
    let mut view = View::new(&st);
    let start = st.now;
    let mut g = Gfx::software(DPI, HWND::default()).expect("Direct2D por software");
    dress(&mut g, &st);
    let full = whole(W, H);
    g.set_surface(full.right, full.bottom).expect("DIB");
    // Mide el notch cerrado antes de empezar.
    {
        let mut c = g.begin(full).expect("begin");
        let b = Rect::new(W / 2.0 - 75.0, 0.0, 150.0, 30.0);
        draw_content(
            &mut c,
            &mut Input::default(),
            &mut Vec::new(),
            &mut st,
            &mut view,
            &Mode::Closed,
            b,
            start,
        );
        drop(c);
        g.end().expect("end");
    }
    let mut island = Island::new(geom_for_mode(&Mode::Closed, &st, &view, false));
    let mut outgoing: Option<(Mode, f64, crate::island::Geom)> = None;
    let mut mode = Mode::Closed;
    let (mut t, mut n) = (0.0f64, 0usize);
    let mut until = 0.0;
    for (next, secs) in script.iter().cloned() {
        if next != mode {
            outgoing = Some((mode.clone(), t, island.target()));
            island.set_target(geom_for_mode(&next, &st, &view, false), t, true);
            mode = next;
            if let Mode::Open(p) = &mode {
                view.page = *p;
            }
        }
        until += secs;
        while t < until - 1e-6 {
            for _ in 0..SUB {
                t += 1.0 / FPS / SUB as f64;
                island.step((1.0 / FPS / SUB as f64) as f32, t);
            }
            st.now = start + t;
            st.wall = WALL + t;
            if outgoing.as_ref().is_some_and(|(_, t0, _)| t - t0 >= OUTGOING_FADE) {
                outgoing = None;
            }
            let ghost = outgoing.as_ref().map(|(m, t0, og)| (m, t - t0, *og));
            morph_frame(&mut g, &mut st, &mut view, &island, ghost, &mode, full, W);
            crate::paint_bench::dump(&g, &format!("{prefix}-{n:04}"));
            n += 1;
        }
    }
}

/// Tres escritorios con lo que suele haber en cada uno.
fn desktops(es: bool) -> std::sync::Arc<notchi_core::desktops::Board> {
    let list: [(&str, &[&str]); 3] = if es {
        [
            ("Trabajo", &["Informe", "Presupuesto"]),
            ("Estudio", &["Apuntes"]),
            ("", &["Fotos", "Música"]),
        ]
    } else {
        [("Work", &["Report", "Budget"]), ("Study", &["Notes"]), ("", &["Photos", "Music"])]
    };
    crate::pages::desktops::sample(0, &list)
}

/// Las escenas quietas en un idioma.
fn stills(es: bool, tag: &str, lang: Lang) {
    if std::env::var_os("NOTCHI_DUMP").is_none() {
        return;
    }
    {
        let _l = speaking(lang);
        closed_scenes(es, tag);
        let mut st = state(es, Style::Classic);
        extras(&mut st, es);
        let mut view = View::new(&st);
        for p in PageKind::ALL {
            view.page = p;
            // Nacen apagadas: cada una, encendida solo en su imagen, para que
            // su punto salga marcado y las demás enseñen lo de serie.
            st.settings.pages.desktops = p == PageKind::Desktops;
            st.settings.pages.resources = p == PageKind::Resources;
            // Solo en su página: con cuatro, los anillos de la cabecera llegan
            // a la carátula.
            if p == PageKind::Devices {
                devices(&mut st, es);
            } else {
                st.forget_devices();
            }
            if p == PageKind::Desktops {
                crate::pages::desktops::set(&mut st, Some(desktops(es)));
            }
            if p == PageKind::Resources {
                let cpu = |ago: f64| 38.0 + 16.0 * (ago * 0.21).sin() + 9.0 * (ago * 0.83).cos();
                crate::pages::resources::sample(&mut st, &crate::pages::resources::minute(cpu));
            }
            still(&mut st, &mut view, &Mode::Open(p), &format!("page-{}-{tag}", p.key()));
        }
        (st.settings.pages.desktops, st.settings.pages.resources) = (false, false);
        view.page = PageKind::Music;
        still(&mut st, &mut view, &Mode::Lyrics, &format!("lyrics-{tag}"));
        view.page = PageKind::Todo;
        still(&mut st, &mut view, &Mode::Planner, &format!("planner-{tag}"));
        still(&mut st, &mut view, &Mode::Closed, &format!("closed-{tag}"));
        let task = st.store.todo.tasks[0].id;
        for (name, mode) in [
            (
                "charger",
                Mode::Peek(PeekKind::Charger {
                    charging: true,
                    percent: Some(72),
                }),
            ),
            (
                "headphones",
                Mode::Peek(PeekKind::Headphones {
                    name: if es { "Auriculares" } else { "Headphones" }.into(),
                    battery: Some(85),
                }),
            ),
            (
                "low",
                Mode::Peek(PeekKind::LowBattery {
                    name: if es { "Ratón" } else { "Mouse" }.into(),
                    kind: DeviceKind::Mouse,
                    percent: 12,
                }),
            ),
            ("task", Mode::Peek(PeekKind::Task(task))),
            ("water", Mode::Peek(PeekKind::Counter(WATER))),
            ("volume", Mode::Hud(HudKind::Volume { level: 60, muted: false })),
            ("brightness", Mode::Hud(HudKind::Brightness(75))),
            ("caps", Mode::Hud(HudKind::CapsLock(true))),
        ] {
            still(&mut st, &mut view, &mode, &format!("{name}-{tag}"));
        }
        video(&mut st, es);
        view.page = PageKind::Music;
        still(&mut st, &mut view, &Mode::Open(PageKind::Music), &format!("video-{tag}"));
        st.media = None;
        st.mascot = Some(Mascot::new(NOW - 2.0, 1, 60.0));
        still(&mut st, &mut view, &Mode::Rest, &format!("mascot-{tag}"));
        st.mascot = Some(Mascot::new(NOW - 30.0, 1, 10.0));
        still(&mut st, &mut view, &Mode::Rest, &format!("mascot-asleep-{tag}"));
        for (name, style) in [("classic", Style::Classic), ("smoke", Style::Smoke), ("light", Style::Light)] {
            let mut st = state(es, style);
            let mut view = View::new(&st);
            still(&mut st, &mut view, &Mode::Open(PageKind::Music), &format!("style-{name}-{tag}"));
        }
    }
}

/// Lo que `film` no recorre: los tres HUD, las demás páginas, la letra y el
/// planificador, entrando y saliendo.
fn film_rest() {
    let mut st = state(true, Style::Classic);
    devices(&mut st, true);
    crate::pages::desktops::set(&mut st, Some(desktops(true)));
    let cpu = |ago: f64| 38.0 + 16.0 * (ago * 0.21).sin() + 9.0 * (ago * 0.83).cos();
    crate::pages::resources::sample(&mut st, &crate::pages::resources::minute(cpu));
    let script = [
        (Mode::Closed, 0.6),
        (Mode::Hud(HudKind::Volume { level: 60, muted: false }), 1.2),
        (Mode::Closed, 0.8),
        (Mode::Hud(HudKind::Brightness(75)), 1.2),
        (Mode::Closed, 0.8),
        (Mode::Hud(HudKind::CapsLock(true)), 1.2),
        (Mode::Closed, 0.8),
        (Mode::Open(PageKind::Devices), 1.4),
        (Mode::Open(PageKind::Clipboard), 1.4),
        (Mode::Open(PageKind::Desktops), 1.4),
        (Mode::Open(PageKind::Resources), 1.4),
        (Mode::Open(PageKind::Music), 1.2),
        (Mode::Lyrics, 1.6),
        (Mode::Open(PageKind::Music), 1.2),
        (Mode::Closed, 0.8),
        (Mode::Planner, 1.6),
        (Mode::Closed, 0.8),
    ];
    reel(st, "film-resto", &script);
}

/// Lo que se mueve solo dentro de un modo, frame a frame y con el reloj
/// simulado: `frames` imágenes cada `dt` segundos, `mov-<name>-NNN`. `each`
/// cambia el estado o el puntero antes de cada una (recibe el cuerpo). Es para
/// comparar dos versiones del código: tienen que salir iguales.
fn moving(name: &str, mut st: AppState, mode: &Mode, frames: usize, dt: f64, each: &dyn Fn(usize, &mut AppState, &mut Input, Rect)) {
    let mut view = View::new(&st);
    if let Mode::Open(p) = mode {
        view.page = *p;
    }
    let mut g = Gfx::software(DPI, HWND::default()).expect("Direct2D por software");
    dress(&mut g, &st);
    let mut input = Input::default();
    let (now, wall) = (st.now, st.wall);
    // Como `still`: treinta frames antes, para que todo esté asentado.
    for i in -30..frames as i32 {
        let t = if i < 0 { f64::from(i) / 30.0 } else { f64::from(i) * dt };
        (st.now, st.wall) = (now + t, wall + t);
        let geom = geom_for_mode(mode, &st, &view, false);
        let (w, h) = ((geom.w / 2.0).round() * 2.0 + 48.0, geom.h + 4.0);
        let full = whole(w, h);
        g.set_surface(full.right, full.bottom).expect("DIB");
        let body = Rect::new((w - geom.w) / 2.0, 0.0, geom.w, geom.h);
        if i >= 0 {
            each(i as usize, &mut st, &mut input, body);
        }
        let mut c = g.begin(full).expect("begin");
        paint_body(&mut c, body, geom.r, shoulder_for(geom.r));
        let at = st.now;
        draw_content(&mut c, &mut input, &mut Vec::new(), &mut st, &mut view, mode, body, at);
        drop(c);
        g.end().expect("end");
        input.end_frame();
        st.cmds.clear();
        if i >= 0 {
            crate::paint_bench::dump(&g, &format!("mov-{name}-{i:03}"));
        }
    }
}

/// La mascota, pose a pose: despierta, parpadeando, y hasta que se duerme.
fn mascot_moving() {
    let (w, h) = (96.0, 34.0);
    let mut g = Gfx::software(DPI, HWND::default()).expect("Direct2D por software");
    let full = whole(w, h);
    g.set_surface(full.right, full.bottom).expect("DIB");
    let body = Rect::new(0.0, 0.0, w, h);
    let m = Mascot::new(0.0, 1, 20.0);
    for i in 0..300 {
        let t = f64::from(i) * 0.1;
        let mut c = g.begin(full).expect("begin");
        paint_body(&mut c, body, 10.0, 0.0);
        let (mut input, mut hits) = (Input::default(), Vec::new());
        crate::mascot::draw_mascot(&mut Ui::new(&mut c, &mut input, &mut hits, t), body, m.pose(t));
        drop(c);
        g.end().expect("end");
        crate::paint_bench::dump(&g, &format!("mov-mascota-{i:03}"));
    }
}

/// Las animaciones que `film` no enseña o enseña poco rato (barra, letra,
/// título, ecualizador, cuentas, cabecera, carátula, vaciar el Shelf,
/// mascota), para comparar dos versiones del código. Solo con `NOTCHI_DUMP`.
#[test]
fn what_moves_alone_frame_by_frame() {
    if std::env::var_os("NOTCHI_DUMP").is_none() {
        return;
    }
    let _l = speaking(Lang::ES);
    let new = || state(true, Style::Classic);
    let none = |_: usize, _: &mut AppState, _: &mut Input, _: Rect| {};
    let music = Mode::Open(PageKind::Music);
    moving("barra", new(), &music, 30, 1.0, &none);
    moving("letra", new(), &Mode::Lyrics, 60, 0.5, &none);
    moving("ecualizador", new(), &Mode::Closed, 32, 0.125, &none);
    // Un título que no cabe: abierto y en el notch cerrado.
    let long = || {
        let mut st = new();
        let title = "Una canción con un título tan largo que no cabe de ninguna manera en su sitio";
        let m = st.media.as_mut().expect("una canción");
        m.title = title.into();
        m.track_key = crate::state::MediaSession::make_track_key(title, &m.artist, "");
        st.settings.scroll_titles = true;
        st.settings.closed.left = notchi_core::closed_layout::Piece::Nothing;
        st.settings.closed.center = notchi_core::closed_layout::Piece::Song;
        st.settings.closed.right = notchi_core::closed_layout::Piece::Nothing;
        st
    };
    moving("titulo", long(), &music, 80, 0.25, &none);
    moving("titulo-cerrado", long(), &Mode::Closed, 80, 0.25, &none);
    // Las cuentas: el Pomodoro, la cuenta atrás y el cronómetro.
    let pomodoro = Mode::Open(PageKind::Pomodoro);
    moving("pomodoro", new(), &pomodoro, 24, 0.5, &none);
    for (name, timer) in [("cuenta", TimerMode::Countdown), ("cronometro", TimerMode::Stopwatch)] {
        let mut st = new();
        st.pomodoro.reset();
        st.timer.mode = timer;
        st.timer.toggle(st.wall);
        moving(name, st, &pomodoro, 24, 0.5, &none);
    }
    // La barra de páginas se despliega con el puntero encima y se recoge.
    moving(
        "cabecera",
        new(),
        &Mode::Open(PageKind::Water),
        45,
        1.0 / 30.0,
        &|i, _, input, body| {
            let over = Point::new(body.center().x, body.y + 133.0);
            input.mouse = (i < 20).then_some(over).into();
        },
    );
    // La carátula encoge al pausar y crece al seguir.
    moving("caratula", new(), &music, 45, 1.0 / 30.0, &|i, st, _, _| {
        let now = st.now;
        if let Some(m) = st.media.as_mut() {
            let pos = m.timeline.position_at(now);
            m.timeline = notchi_core::timeline::Timeline::new(pos, m.timeline.duration_s, now, i >= 20);
        }
    });
    // Vaciar el Shelf: las tarjetas suben y se funden.
    moving("shelf-vaciar", new(), &Mode::Open(PageKind::Shelf), 20, 0.02, &|i, st, _, _| {
        if i == 0 {
            let items = std::mem::take(&mut st.store.shelf.items);
            st.ui.shelf.clearing = Some((st.now, items, 0.0));
        }
    });
    mascot_moving();
    film_rest();
}

fn film_in(es: bool, tag: &str, lang: Lang) {
    if std::env::var_os("NOTCHI_DUMP").is_some() {
        let _l = speaking(lang);
        film(es, tag);
    }
}

// Por separado, para que corran a la vez.
#[test]
fn readme_stills_en() {
    stills(false, "en", Lang::EN);
}
#[test]
fn readme_stills_es() {
    stills(true, "es", Lang::ES);
}
#[test]
fn readme_film_en() {
    film_in(false, "en", Lang::EN);
}
#[test]
fn readme_film_es() {
    film_in(true, "es", Lang::ES);
}
