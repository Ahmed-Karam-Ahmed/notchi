//! Que todo quepa y esté traducido (plan de internacionalización, fase 3;
//! D201, D202): pinta cada modo del notch sin ventana, en los idiomas de
//! verdad y en los de pega, y mira sus textos con `paint_bench::problems`.
//! Las secciones de Configuración y la bienvenida, en los tests de
//! `settings_window`.

use super::readme_shots::{devices, speaking, state, video};
use super::*;
use crate::fonts_used::{Fonts, NO_GLYPH};
use crate::gfx::{Drawn, TextStyle};
use crate::paint_bench::{dump, langs, problems, report, turned_pair, unmirrored, Boxes};
use crate::state::HudKind;
use crate::ui::wid_n;
use notchi_core::closed_layout::{Piece, Width};
use notchi_core::counter::{Counter, WATER};
use notchi_core::devices::DeviceKind;
use notchi_core::i18n::Lang;
use notchi_core::resources::{Chip, Kind};
use notchi_core::settings::Style;
use notchi_core::unsaved::Cause;

/// Pinta `mode` dos veces (la primera mide) y devuelve los textos de la
/// segunda y el tamaño del cuerpo.
fn scene(st: &mut AppState, view: &mut View, mode: &Mode, input: &mut Input, name: &str) -> (Vec<Drawn>, Geom) {
    let (g, geom) = frame(st, view, mode, input, name);
    (g.drawn, geom)
}

fn frame(st: &mut AppState, view: &mut View, mode: &Mode, input: &mut Input, name: &str) -> (Gfx, Geom) {
    frame_at(1.0, st, view, mode, input, name)
}

/// [`frame`] en una pantalla a `scale`.
fn frame_at(scale: f32, st: &mut AppState, view: &mut View, mode: &Mode, input: &mut Input, name: &str) -> (Gfx, Geom) {
    let mut g = Gfx::software(96.0 * scale, HWND::default()).expect("Direct2D por software");
    let mut geom = geom_for_mode(mode, st, view, false);
    for _ in 0..2 {
        geom = geom_for_mode(mode, st, view, false);
        let (w, h) = ((geom.w * scale).ceil() as i32, (geom.h * scale).ceil() as i32);
        g.set_surface(w, h).expect("DIB");
        g.drawn.clear();
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let body = Rect::new(0.0, 0.0, geom.w, geom.h);
        let mut c = g.begin(full).expect("begin");
        paint_body(&mut c, body, geom.r, 0.0);
        let mut hits = Vec::new();
        draw_content(&mut c, input, &mut hits, st, view, mode, body, st.now);
        drop(c);
        g.end().expect("end");
        g.zones = hits;
    }
    dump(&g, name);
    (g, geom)
}

/// Un contador de cada clase: con lo de serie, sin objetivo y con recordatorio.
pub(super) fn counters() -> Vec<Counter> {
    let mut plain = Counter {
        id: 7,
        ..Default::default()
    };
    plain.steps = [1, 2, 3];
    plain.own_page = true;
    let mut goal = Counter {
        id: 8,
        goal: 4,
        ..Default::default()
    };
    goal.own_page = true;
    goal.remind.on = true;
    vec![plain, goal]
}

pub(super) fn peeks(task: u64) -> Vec<(&'static str, PeekKind)> {
    let name = || "Ωμέγα".to_string();
    vec![
        ("water", PeekKind::Counter(WATER)),
        ("counter", PeekKind::Counter(8)),
        ("task", PeekKind::Task(task)),
        ("autostart", PeekKind::AskAutostart),
        ("welcome", PeekKind::Welcome),
        ("look", PeekKind::NewLook),
        ("autostart-refused", PeekKind::AutostartRefused),
        ("unsaved-disk", PeekKind::Unsaved(Cause::DiskFull)),
        ("unsaved-protected", PeekKind::Unsaved(Cause::Protected)),
        ("unsaved-folder", PeekKind::Unsaved(Cause::NoFolder)),
        ("unsaved-newer", PeekKind::Unsaved(Cause::Newer)),
        ("unsaved-blocked", PeekKind::Unsaved(Cause::Blocked)),
        (
            "charging",
            PeekKind::Charger {
                charging: true,
                percent: Some(100),
            },
        ),
        (
            "unplugged",
            PeekKind::Charger {
                charging: false,
                percent: Some(100),
            },
        ),
        (
            "headphones",
            PeekKind::Headphones {
                name: name(),
                battery: Some(100),
            },
        ),
        ("offline", PeekKind::Network { online: false, name: None }),
        ("online", PeekKind::Network { online: true, name: None }),
        (
            "low",
            PeekKind::LowBattery {
                name: name(),
                kind: DeviceKind::Mouse,
                percent: 12,
            },
        ),
        (
            "song",
            PeekKind::Song {
                title: name(),
                artist: String::new(),
            },
        ),
        ("pc-low", PeekKind::PcBattery { low: true, percent: 10 }),
        ("pc-full", PeekKind::PcBattery { low: false, percent: 100 }),
    ]
}

type Tour = fn(Lang, &mut dyn FnMut(String, Gfx, Geom));

thread_local! {
    /// El formato con el que se pinta cada cosa en las visitas de abajo; en la
    /// que no tenga tantos, el último. 0, los de siempre.
    static FORMAT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Cada cosa en el formato `i` de los suyos (o en el último que tenga).
fn shown_as(i: usize) -> notchi_core::shown_as::ShownAs {
    use notchi_core::shown_as::{options, ShownAs, Thing};
    let mut s = ShownAs::default();
    Thing::ALL.into_iter().for_each(|t| s.set(t, i.min(options(t) - 1)));
    s
}

/// Un recurso con cifras inventadas; `full`, con la más larga y su aviso.
fn chip(k: Kind, full: bool) -> Chip {
    chip_as(k, full, &Settings::default())
}

/// [`chip`], en el formato que diga `s`.
fn chip_as(k: Kind, full: bool, s: &Settings) -> Chip {
    let mut c = Chip::example(k, s.resource_units(), s.resources.limits()).unwrap();
    if full {
        for f in &mut c.forms {
            f.text = match f.tight {
                true => notchi_core::i18n::percent(100),
                false => f.widest.iter().max_by_key(|t| t.chars().count()).unwrap().clone(),
            };
        }
        c.number = notchi_core::locale::current().int(100);
        c.high = c.warns;
    }
    c
}

fn check(tour: Tour, lang: Lang) -> Vec<String> {
    let mut bad = Vec::new();
    tour(lang, &mut |name, g, geom| {
        bad.extend(problems(&name, &g.drawn, Some(Rect::new(0.0, 0.0, geom.w, geom.h))));
    });
    bad
}

/// Los modos del notch con datos, y los mismos vacíos.
fn tour(lang: Lang, seen: &mut dyn FnMut(String, Gfx, Geom)) {
    tour_at(1.0, lang, seen);
}

/// Cómo se llama la imagen de `name` en `lang`, en una pantalla a `scale`.
fn picture(scale: f32, name: &str, lang: Lang) -> String {
    let at = if scale == 1.0 {
        String::new()
    } else {
        format!("-{}", scale * 100.0)
    };
    let how = match FORMAT.get() {
        0 => String::new(),
        i => format!("-formato{i}"),
    };
    format!("elastic-{name}-{}{at}{how}", lang.tag())
}

/// [`tour`] en una pantalla a `scale`.
fn tour_at(scale: f32, lang: Lang, seen: &mut dyn FnMut(String, Gfx, Geom)) {
    let _l = speaking(lang);
    let how = shown_as(FORMAT.get());
    let mut look = |st: &mut AppState, view: &mut View, mode: Mode, name: String| {
        // El notch cerrado no lleva estos formatos.
        if FORMAT.get() > 0 && mode == Mode::Closed {
            return;
        }
        st.settings.shown_as = how.clone();
        let (g, geom) = frame_at(scale, st, view, &mode, &mut Input::default(), &picture(scale, &name, lang));
        seen(name, g, geom);
    };
    for full in [true, false] {
        let mut st = if full {
            state(lang == Lang::ES, Style::Classic)
        } else {
            let mut s = Settings::default();
            s.pages.devices = true;
            AppState::new(s, Default::default())
        };
        let mut view = View::new(&st);
        let what = if full { "llena" } else { "vacía" };
        st.settings.counters = counters();
        if full {
            devices(&mut st, false);
        }
        for p in PageKind::ALL.into_iter().chain([PageKind::Counter(7), PageKind::Counter(8)]) {
            view.page = p;
            look(&mut st, &mut view, Mode::Open(p), format!("{}-{what}", p.key()));
        }
        view.page = PageKind::Todo;
        look(&mut st, &mut view, Mode::Planner, format!("planner-{what}"));
        view.page = PageKind::Music;
        look(&mut st, &mut view, Mode::Lyrics, format!("lyrics-{what}"));
        st.lyrics = Default::default();
        look(&mut st, &mut view, Mode::Lyrics, format!("lyrics-no-song-{what}"));
        look(&mut st, &mut view, Mode::Closed, format!("closed-{what}"));
    }
    let mut st = state(false, Style::Classic);
    let mut view = View::new(&st);
    st.settings.counters = counters();
    video(&mut st, false);
    view.page = PageKind::Music;
    look(&mut st, &mut view, Mode::Open(PageKind::Music), "video".into());
    // El planificador: el editor de una tarea, sus menús y sus paneles.
    use crate::pages::planner::{Menu, Panel, PlannerUi};
    use notchi_core::todo::{Priority, Repeat};
    let today = notchi_core::datetime::Date::of(&st.local);
    let id = st.store.todo.tasks[0].id;
    for custom in [false, true] {
        let t = &mut st.store.todo.tasks[0];
        (t.date, t.time) = (Some(today), Some(9 * 60 + 30));
        t.priority = Priority::Medium;
        t.repeat = if custom { Repeat::Custom } else { Repeat::Weekdays };
        t.tags = vec!["ω".into()];
        st.store_rev += 1;
        let task = st.store.todo.task(id).cloned();
        let menus = [Menu::List, Menu::Repeat, Menu::Alerts, Menu::Priority, Menu::View].map(|m| (Some(m), None));
        let panels = [Panel::Repeat, Panel::Lead(10, 0), Panel::Lead(2, 1), Panel::Lead(3, 2)].map(|p| (None, Some(p)));
        for (menu, panel) in [(None, None)].into_iter().chain(menus).chain(panels) {
            st.ui.planner = PlannerUi::open_at(today, task.as_ref());
            (st.ui.planner.menu, st.ui.planner.panel) = (menu, panel);
            look(&mut st, &mut view, Mode::Planner, format!("editor-{custom}-{menu:?}-{panel:?}"));
        }
        st.ui.planner = PlannerUi::open_at(today, task.as_ref());
        st.ui.planner.list_edit = Some(st.store.todo.lists[0].id);
        look(&mut st, &mut view, Mode::Planner, format!("editor-{custom}-list"));
    }
    st.ui.planner = PlannerUi::default();
    st.ui.planner.filter.priority = Priority::Medium;
    look(&mut st, &mut view, Mode::Planner, "planner-filter".into());
    // El Estante y el portapapeles, eligiendo y a punto de vaciar.
    let later = st.now + 1e9;
    (st.ui.shelf.clear_armed_until, st.ui.clipboard.clear_armed_until) = (later, later);
    st.ui.clipboard.copied_until = later;
    look(&mut st, &mut view, Mode::Open(PageKind::Shelf), "shelf-armed".into());
    look(&mut st, &mut view, Mode::Open(PageKind::Clipboard), "clipboard-armed".into());
    // Los escritorios: cada estado, con un nombre largo y sin él.
    use crate::pages::desktops::{sample, set};
    let many: Vec<&str> = vec!["ω"; 40];
    for (name, board) in [
        ("none", sample(0, &[])),
        ("one", sample(0, &[("", &["Ωμέγα", "ω"])])),
        ("empty", sample(0, &[("", &[])])),
        ("three", sample(1, &[("Ωμέγα", &["ω", "Ωμέγα"]), ("", &many), ("", &[])])),
        ("rest", sample(63, &vec![("", &[] as &[&str]); 64])),
    ] {
        set(&mut st, Some(board));
        look(&mut st, &mut view, Mode::Open(PageKind::Desktops), format!("desktops-{name}"));
    }
    let mut guessed = std::sync::Arc::unwrap_or_clone(sample(0, &[("", &["ω"]), ("", &["ω"])]));
    guessed.ordered = false;
    for d in &mut guessed.desktops {
        d.label = notchi_core::desktops::Label::Unnamed;
    }
    set(&mut st, Some(guessed.into()));
    look(&mut st, &mut view, Mode::Open(PageKind::Desktops), "desktops-guessed".into());
    st.ui.shelf.selection.on = true;
    look(&mut st, &mut view, Mode::Open(PageKind::Shelf), "shelf-selecting".into());
    // Con algo arrastrado encima: su zona de soltar.
    use notchi_core::shelf::DropVerdict;
    for v in [DropVerdict::Keep(12), DropVerdict::Room(3), DropVerdict::Full, DropVerdict::Nothing] {
        view.drop_zone = Some(v);
        look(&mut st, &mut view, Mode::Open(PageKind::Shelf), format!("shelf-drop-{v:?}"));
    }
    view.drop_zone = None;
    // La cuenta atrás y el cronómetro, parados.
    use notchi_core::timer::Mode as Timer;
    for m in [Timer::Countdown, Timer::Stopwatch] {
        st.timer.mode = m;
        look(&mut st, &mut view, Mode::Open(PageKind::Pomodoro), format!("timer-{m:?}"));
    }
    st.timer.mode = Timer::Pomodoro;
    // El Pomodoro parado, en descanso y con los otros modos.
    use notchi_core::pomodoro::Phase;
    view.page = PageKind::Pomodoro;
    for phase in [Phase::Focus, Phase::ShortBreak, Phase::LongBreak] {
        st.pomodoro.set_phase(phase);
        look(&mut st, &mut view, Mode::Open(PageKind::Pomodoro), format!("pomodoro-{phase:?}"));
    }
    if FORMAT.get() > 0 {
        // La hora a la que acaba solo se dice en marcha.
        st.pomodoro.start(st.wall);
        look(&mut st, &mut view, Mode::Open(PageKind::Pomodoro), "pomodoro-running".into());
        st.pomodoro.set_phase(Phase::Focus);
        // Y la cifra del volumen de una canción, con su barra a la vista. Con
        // un vídeo, la barra tapa "siguiente" o, del revés, "anterior".
        let mut song = state(false, Style::Classic);
        song.volume.known = true;
        song.volume.level = 1.0;
        song.ui.music.volume_reveal.snap(1.0);
        view.page = PageKind::Music;
        look(&mut song, &mut view, Mode::Open(PageKind::Music), "volume-slider".into());
        view.page = PageKind::Pomodoro;
    }
    for (name, kind) in peeks(st.store.todo.tasks[0].id) {
        look(&mut st, &mut view, Mode::Peek(kind), format!("peek-{name}"));
    }
    let huds = [
        ("volume", HudKind::Volume { level: 100, muted: false }),
        ("mute", HudKind::Volume { level: 60, muted: true }),
        ("brightness", HudKind::Brightness(100)),
        ("caps-on", HudKind::CapsLock(true)),
        ("caps-off", HudKind::CapsLock(false)),
        (
            "language",
            HudKind::Language {
                short: "ΩΜΓ".into(),
                layout: "Ωμέγα".into(),
            },
        ),
    ];
    for (name, kind) in huds {
        look(&mut st, &mut view, Mode::Hud(kind), format!("hud-{name}"));
    }
    // El notch cerrado con cada pieza en cada ranura, sin nada que las cambie.
    st.media = None;
    for p in [Piece::Date, Piece::DateTime, Piece::Tasks, Piece::Pomodoro] {
        for side in 0..3 {
            let c = &mut st.settings.closed;
            (c.left, c.center, c.right) = (Piece::Nothing, Piece::Nothing, Piece::Nothing);
            *[&mut c.left, &mut c.center, &mut c.right][side] = p;
            look(&mut st, &mut view, Mode::Closed, format!("closed-{p:?}-{side}"));
        }
    }
    // Los recursos del PC, con su cifra más larga y su aviso.
    st.chips = Kind::PIECES.map(|k| (k, Some(Rc::new(chip(k, true))))).into_iter().collect();
    st.power.ac_online = true;
    for k in Kind::PIECES {
        for width in Width::ALL {
            let c = &mut st.settings.closed;
            c.width = width;
            for slots in [
                [Piece::Resource(k), Piece::Nothing, Piece::Resource(Kind::Memory)],
                [Piece::Nothing, Piece::Resource(k), Piece::Nothing],
            ] {
                let c = &mut st.settings.closed;
                [c.left, c.center, c.right] = slots;
                look(&mut st, &mut view, Mode::Closed, format!("closed-{width:?}-{slots:?}"));
            }
        }
    }
    // Y con otra al lado, en los cuatro anchos: cada texto, entero o fuera.
    for width in Width::ALL {
        for p in [Piece::Date, Piece::DateTime, Piece::TimeSeconds, Piece::Tasks, Piece::Pomodoro] {
            for slots in [
                [p, Piece::Nothing, Piece::Nothing],
                [Piece::Nothing, p, Piece::Nothing],
                [p, Piece::Time, Piece::Nothing],
                [Piece::Equalizer, p, Piece::Battery],
                [p, Piece::Time, Piece::Date],
            ] {
                let c = &mut st.settings.closed;
                c.width = width;
                [c.left, c.center, c.right] = slots;
                look(&mut st, &mut view, Mode::Closed, format!("closed-{width:?}-{slots:?}"));
            }
        }
    }
}

/// Recursos del sistema: cada vista y cada estado, con todo alto y con la cifra
/// más larga.
fn resources(lang: Lang, seen: &mut dyn FnMut(String, Gfx, Geom)) {
    resources_at(1.0, lang, seen);
}

/// [`resources`] en una pantalla a `scale`.
fn resources_at(scale: f32, lang: Lang, seen: &mut dyn FnMut(String, Gfx, Geom)) {
    use notchi_core::resource_prefs::ResourcePrefs;
    use notchi_core::resources::{Kind, View as Look};
    let _l = speaking(lang);
    let mut st = state(false, Style::Classic);
    let mut view = View::new(&st);
    view.page = PageKind::Resources;
    st.settings.shown_as = shown_as(FORMAT.get());
    let mut look = |st: &mut AppState, view: &mut View, mode: Mode, name: String| {
        let (g, geom) = frame_at(scale, st, view, &mode, &mut Input::default(), &picture(scale, &name, lang));
        seen(name, g, geom);
    };
    let busy = crate::pages::resources::minute(|_| 100.0);
    let rest = [Kind::Disk, Kind::Space, Kind::Battery, Kind::Uptime];
    let one: Vec<[Kind; 1]> = Kind::ALL.iter().map(|k| [*k]).collect();
    let several = [&[][..], &Kind::ALL[..4], &rest, &[Kind::Uptime, Kind::Network, Kind::Cpu]];
    let singles = one.iter().map(|k| (Look::Mixed, &k[..]));
    // Uno solo tiene más sitio, menos en la Mixta, que lo pinta de otra forma
    // (la misma en que Gráficas pinta una o dos, y con menos ancho).
    let all = Look::ALL.iter().flat_map(|v| several.map(|show| (*v, show)));
    for (look_as, show) in all.chain(singles) {
        st.settings.resources = ResourcePrefs {
            view: look_as.name().to_string(),
            warn_memory: 50,
            warn_space: 50,
            ..ResourcePrefs::default()
        };
        st.settings.resources.show.set(show);
        for (what, photos) in [("full", &busy[..]), ("first", &[])] {
            crate::pages::resources::sample(&mut st, photos);
            look(
                &mut st,
                &mut view,
                Mode::Open(PageKind::Resources),
                format!("resources-{look_as:?}-{show:?}-{what}"),
            );
        }
    }
}

#[test]
fn every_text_of_the_notch_fits_and_is_translated() {
    report(
        langs()
            .into_iter()
            .flat_map(|l| check(tour, l).into_iter().map(move |b| format!("{l:?} {b}"))),
    );
}

fn most_formats() -> usize {
    use notchi_core::shown_as::{options, Thing};
    Thing::ALL.into_iter().map(options).max().unwrap()
}

/// Con cada formato de lo que se puede elegir cómo se escribe: en el idioma de
/// pega más largo, en los que escriben más ancho y en uno del revés.
#[test]
fn every_format_fits_and_is_translated() {
    let real = ["es-ES", "en-US", "de-DE", "fr-FR", "ru-RU", "el", "ta", "ar", "ja-JP"].map(|t| Lang::from_tag(t).unwrap());
    let pseudo = notchi_core::pseudo::ALL.map(Lang::pseudo);
    let mut found = Vec::new();
    for i in 1..most_formats() {
        FORMAT.set(i);
        for lang in real.into_iter().chain(pseudo) {
            for tour in [tour as Tour, resources] {
                found.extend(check(tour, lang).into_iter().map(|b| format!("formato {i} {lang:?} {b}")));
            }
        }
    }
    FORMAT.set(0);
    report(found.into_iter());
}

#[test]
fn every_text_of_the_resources_fits_and_is_translated() {
    report(
        langs()
            .into_iter()
            .flat_map(|l| check(resources, l).into_iter().map(move |b| format!("{l:?} {b}"))),
    );
}

/// El notch entero (cerrado, cada página, el planificador, los avisos y el HUD)
/// en las pantallas a otra escala: solo deja las imágenes. Al 100 % ya las
/// dejan los dos de arriba, en todos los idiomas.
#[test]
fn every_dump_of_the_notch_at_other_scales() {
    if !crate::paint_bench::dumping() {
        return;
    }
    for scale in [1.25, 1.5, 1.75] {
        for lang in [Lang::ES, turned_pair()[1]] {
            tour_at(scale, lang, &mut |_, _, _| {});
            resources_at(scale, lang, &mut |_, _, _| {});
        }
    }
}

/// Lo que se ve del notch cerrado con esas piezas a los lados, en `width`.
fn sides(st: &mut AppState, width: Width, left: Kind, right: Kind) -> (Gfx, f32) {
    st.power.ac_online = true;
    st.media = None;
    let c = &mut st.settings.closed;
    c.width = width;
    [c.left, c.center, c.right] = [Piece::Resource(left), Piece::Nothing, Piece::Resource(right)];
    let mut view = View::new(st);
    let (g, geom) = frame(st, &mut view, &Mode::Closed, &mut Input::default(), "closed-resources");
    (g, geom.w)
}

#[test]
fn a_resource_never_changes_the_width_of_the_notch_and_stays_at_its_edge() {
    use Kind::*;
    for lang in turned_pair() {
        let _l = speaking(lang);
        for width in Width::ALL {
            let mut st = state(false, Style::Classic);
            let mut at = Vec::new();
            let looks: [fn(Kind) -> Chip; 3] = [
                |k| {
                    let r = Settings::default().resources;
                    Chip::blank(k, r.units(), r.limits()).unwrap()
                },
                |k| chip(k, false),
                |k| chip(k, true),
            ];
            for of in looks {
                st.chips = [Cpu, Network].map(|k| (k, Some(Rc::new(of(k))))).into_iter().collect();
                let (g, w) = sides(&mut st, width, Cpu, Network);
                let Some(cpu) = g.drawn.first() else { panic!("{width:?}: no sale") };
                let net = g.drawn.last().unwrap();
                // El triángulo va por fuera del texto: solo él lo aparta. En
                // la forma mínima, la de Compacto, es más pequeño.
                let mark = match (of(Cpu).high, width) {
                    (false, _) => 0.0,
                    (true, Width::Compact) => 12.0,
                    (true, _) => 15.0,
                };
                at.push((w, cpu.rect.x - mark));
                assert!(g.drawn.len() == 1 || net.rect.right() > w - 24.0, "{width:?}: {net:?} en {w}");
            }
            assert!(at.windows(2).all(|p| p[0] == p[1]), "{width:?} {}: {at:?}", lang.tag());
        }
    }
}

#[test]
fn two_resources_fit_in_the_narrowest_notch() {
    // En los tres idiomas de siempre y con la letra de Rusty Files más ancha.
    for font in [None, Some("Verdana")] {
        crate::gpu::TEST_FONT.set(font);
        for tag in ["en-US", "es-ES", "fr-FR"] {
            let _l = speaking(Lang::from_tag(tag).unwrap());
            for (left, right) in [(Kind::Cpu, Kind::Memory), (Kind::Disk, Kind::Space)] {
                for full in [false, true] {
                    let mut st = state(false, Style::Classic);
                    st.chips = [left, right].map(|k| (k, Some(Rc::new(chip(k, full))))).into_iter().collect();
                    let (g, w) = sides(&mut st, Width::Compact, left, right);
                    let texts: Vec<_> = g.drawn.iter().map(|d| d.text.as_str()).collect();
                    assert_eq!((texts.len(), w), (2, 120.0), "{tag} {font:?} {full}: {texts:?}");
                    assert!(
                        problems("dos", &g.drawn, Some(Rect::new(0.0, 0.0, w, 30.0))).is_empty(),
                        "{texts:?}"
                    );
                }
            }
        }
    }
    crate::gpu::TEST_FONT.set(None);
}

#[test]
fn an_old_figure_and_a_missing_resource() {
    let mut st = state(false, Style::Classic);
    let mut old = chip(Kind::Cpu, false);
    old.until = Some(crate::services::resources::now() - 1.0);
    st.chips = vec![(Kind::Cpu, Some(Rc::new(old))), (Kind::Disk, None)];
    let (g, w) = sides(&mut st, Width::Auto, Kind::Cpu, Kind::Disk);
    let texts: Vec<_> = g.drawn.iter().map(|d| d.text.as_str()).collect();
    assert_eq!(texts, ["CPU —"], "la de hace más de 90 s no se enseña");
    // El que este PC no da no ocupa sitio.
    let (_, alone) = {
        st.settings.closed.right = Piece::Nothing;
        let mut view = View::new(&st);
        let (g, geom) = frame(&mut st, &mut view, &Mode::Closed, &mut Input::default(), "closed-alone");
        (g, geom.w)
    };
    assert_eq!(w, alone);
}

/// Las piezas con más de un formato.
fn written() -> Vec<Piece> {
    let own = [Piece::Counter(7), Piece::Counter(8)];
    let resources = Kind::PIECES.map(Piece::Resource);
    let all = [
        Piece::DateTime,
        Piece::Battery,
        Piece::DeviceBattery,
        Piece::Song,
        Piece::Pomodoro,
        Piece::PomodoroSeconds,
        Piece::Water,
        Piece::Tasks,
    ];
    all.into_iter().chain(own).chain(resources).collect()
}

/// El notch cerrado con cada pieza en cada uno de sus formatos (D535),
/// a la izquierda y en el centro; los recursos, con su cifra más larga.
fn formats_in(widths: &[Width], lang: Lang, seen: &mut dyn FnMut(String, Gfx, Geom)) {
    let _l = speaking(lang);
    let mut st = state(lang == Lang::ES, Style::Classic);
    devices(&mut st, lang == Lang::ES);
    st.settings.counters = counters();
    st.settings.counters[0].unit = "ωμ".into();
    st.settings.closed.cover = false;
    st.power.ac_online = true;
    let mut view = View::new(&st);
    for p in written() {
        for f in notchi_core::closed_formats::offered(p, &st.settings) {
            st.settings.closed.formats.set(p, f);
            if let Some(k) = p.resource() {
                st.chips = vec![(k, Some(Rc::new(chip_as(k, true, &st.settings))))];
            }
            for width in widths {
                for center in [false, true] {
                    let c = &mut st.settings.closed;
                    c.width = *width;
                    [c.left, c.center, c.right] = [Piece::Nothing; 3];
                    *(if center { &mut c.center } else { &mut c.left }) = p;
                    let name = format!("format-{p:?}-{f:?}-{width:?}-{center}");
                    let (g, geom) = frame(&mut st, &mut view, &Mode::Closed, &mut Input::default(), &picture(1.0, &name, lang));
                    seen(name, g, geom);
                }
            }
        }
        st.settings.closed.formats.set(p, Default::default());
    }
}

#[test]
fn every_format_of_a_piece_fits_and_is_translated() {
    let tours: [Tour; 2] = [
        |l, seen| formats_in(&[Width::Auto], l, seen),
        |l, seen| formats_in(&Width::ALL, l, seen),
    ];
    let found = langs().into_iter().flat_map(|l| {
        // En los cuatro anchos, los de siempre; en los demás, en Automático.
        let all = l == Lang::ES || l == Lang::EN;
        let bad = check(tours[usize::from(all)], l);
        bad.into_iter().map(move |b| format!("{l:?} {b}"))
    });
    report(found);
}

/// Solo, en Automático, cada formato se ve entero, no el que toma su sitio
/// cuando no cabe: si no, elegirlo no haría nada.
#[test]
fn alone_every_format_is_the_chosen_one() {
    let mut short = Vec::new();
    for lang in [Lang::ES, Lang::EN] {
        let _l = speaking(lang);
        let mut s = Settings {
            counters: counters(),
            ..Settings::default()
        };
        s.counters[0].unit = "ωμ".into();
        s.closed.width = Width::Auto;
        for p in written() {
            for f in notchi_core::closed_formats::offered(p, &s) {
                s.closed.formats.set(p, f);
                for slot in 0..3 {
                    let mut pieces = [Piece::Nothing; 3];
                    pieces[slot] = p;
                    let mut shown = [None, None, None];
                    shown[slot] = match p.resource() {
                        Some(k) => Some(activities::Shown::Figure(Rc::new(chip_as(k, true, &s)), 0)),
                        None => activities::sample_shown(p, &s, &crate::clock::local_now()),
                    };
                    crate::paint_bench::paint(400, 40, |ui| {
                        let local = crate::clock::local_now();
                        activities::closed_needs(ui, &pieces, &mut shown, &local, &s, Width::Auto);
                    });
                    let form = match shown[slot] {
                        Some(activities::Shown::Figure(_, n) | activities::Shown::Said(_, n)) => n,
                        _ => 0,
                    };
                    if form != 0 {
                        short.push(format!("{} {p:?} {f:?} en {slot}: forma {form}", lang.tag()));
                    }
                }
            }
            s.closed.formats.set(p, Default::default());
        }
    }
    report(short.into_iter());
}

/// Con el artista delante, a un lado queda sitio para ver también el título.
#[test]
fn the_song_with_its_artist_shows_both_at_a_side() {
    let _l = speaking(Lang::ES);
    let mut st = state(true, Style::Classic);
    let c = &mut st.settings.closed;
    c.cover = false;
    [c.left, c.center, c.right] = [Piece::Song, Piece::Time, Piece::Nothing];
    c.formats.set(Piece::Song, notchi_core::closed_formats::Format::ArtistTitle);
    let mut view = View::new(&st);
    let (drawn, _) = scene(&mut st, &mut view, &Mode::Closed, &mut Input::default(), "format-song");
    let song = drawn.iter().find(|d| d.text.contains(" – ")).expect("la canción");
    assert!(!song.cut, "{song:?}");
}

/// Otra lectura no mueve el notch, tampoco con otro formato.
#[test]
fn in_every_format_a_figure_never_changes_the_width() {
    let mut st = state(false, Style::Classic);
    st.media = None;
    st.power.ac_online = true;
    let c = &mut st.settings.closed;
    (c.width, c.center, c.right) = (Width::Auto, Piece::Nothing, Piece::Nothing);
    for k in Kind::PIECES {
        let p = Piece::Resource(k);
        st.settings.closed.left = p;
        for f in notchi_core::closed_formats::offered(p, &st.settings) {
            st.settings.closed.formats.set(p, f);
            let wide = [false, true].map(|full| {
                st.chips = vec![(k, Some(Rc::new(chip_as(k, full, &st.settings))))];
                let mut view = View::new(&st);
                scene(&mut st, &mut view, &Mode::Closed, &mut Input::default(), "format-width").1.w
            });
            assert_eq!(wide[0], wide[1], "{p:?} {f:?}");
        }
        st.settings.closed.formats.set(p, Default::default());
    }
}

/// La letra de Rusty Files puede ser cualquiera (D384): con una de las más
/// anchas ningún rótulo acaba en "…" en español ni en inglés. En un idioma más
/// largo puede cortarse alguno: su letra la elige el usuario.
#[test]
fn a_wide_font_cuts_nothing() {
    crate::gpu::TEST_FONT.set(Some("Verdana"));
    let found: Vec<_> = ["en-US", "es-ES"]
        .iter()
        .filter_map(|t| Lang::from_tag(t))
        .flat_map(|l| {
            [tour, resources]
                .map(|t: Tour| check(t, l))
                .concat()
                .into_iter()
                .map(move |b| format!("{l:?} {b}"))
        })
        .collect();
    crate::gpu::TEST_FONT.set(None);
    report(found.into_iter().filter(|b| b.contains(" cortado ")));
}

/// Con la letra de siempre, un rótulo corto deja los bordes de todos (D201);
/// solo con una ajena ocupa casi toda la píldora (D401).
#[test]
fn a_short_pill_spreads_only_with_a_foreign_font() {
    let width = |font: Option<&'static str>| {
        crate::gpu::TEST_FONT.set(font);
        let (drawn, _g) = crate::paint_bench::paint(60, 40, |ui| {
            let r = Rect::new(4.0, 4.0, 24.0, 28.0);
            ui.pill(wid_n("test.pill", 0), r, "WWW", None, crate::ui::PillStyle::Neutral);
        });
        crate::gpu::TEST_FONT.set(None);
        drawn[0].rect.w
    };
    assert_eq!(width(None), 16.0);
    assert_eq!(width(Some("segoe ui")), 16.0, "la de la interfaz, aunque la diga Rusty Files");
    assert_eq!(width(Some("Verdana")), 22.0);
}

#[test]
fn every_surface_of_the_notch_is_the_mirror_of_the_other() {
    // Los textos, los controles, los iconos y las zonas de clic, uno a uno.
    // Con los formatos de siempre y con cada uno de los que se pueden elegir.
    let [straight, turned] = turned_pair().map(|l| {
        let mut all = Vec::new();
        for i in 0..most_formats() {
            FORMAT.set(i);
            for tour in [tour as Tour, resources] {
                tour(l, &mut |name, g, geom| all.push((name, Boxes::of(&g), geom.w)));
            }
        }
        FORMAT.set(0);
        all
    });
    assert_eq!(straight.len(), turned.len());
    let mut bad = Vec::new();
    for ((name, a, w), (_, b, _)) in straight.iter().zip(&turned) {
        // La letra se pega a su lado, no al de la página: tiene su test.
        if name != "lyrics-llena" {
            bad.extend(unmirrored(name, a, b, *w));
        }
        // Lo que se queda del derecho, contado: el notch cerrado, entero; en
        // Música, la fila de los mandos y la de la barra; en lo demás, nada.
        let music = ["music-llena", "lyrics-llena", "lyrics-no-song-llena", "video", "volume-slider"].contains(&name.as_str());
        let kept = if name.starts_with("closed") { 1 } else { 2 * music as usize };
        if b.upright.len() != kept {
            bad.push(format!("{name}: del derecho, {:?}", b.upright));
        }
        // Los rótulos empiezan por la derecha; los números sueltos, no.
        for d in b.texts.iter().filter(|d| !d.user) {
            let arabic = d.text.contains(|c| ('\u{621}'..='\u{64a}').contains(&c));
            if d.rtl != arabic {
                bad.push(format!("{name}: el sentido de {}", d.text));
            }
        }
    }
    report(bad.into_iter());
}

/// Dónde está la zona del control `id`.
fn zone(g: &Gfx, id: &str) -> Option<Rect> {
    g.zones.iter().find(|h| h.id == crate::ui::wid(id)).map(|h| h.rect)
}

/// Pulsar la carátula o los textos va a lo que suena (D526), con una canción,
/// con un vídeo y en modo Letras, y no tapa ningún botón. Apagado, no hay nada
/// que pulsar.
#[test]
fn clicking_the_song_goes_to_its_app() {
    let click = |st: &mut AppState, id: &str| {
        let mut view = View::new(st);
        let mut input = Input {
            clicked: Some((crate::ui::wid(id), MouseButton::Left)),
            ..Default::default()
        };
        st.cmds.clear();
        let mode = if st.settings.lyrics_mode {
            Mode::Lyrics
        } else {
            Mode::Open(PageKind::Music)
        };
        let (g, _) = frame(st, &mut view, &mode, &mut input, "song-click");
        // `frame` pinta dos veces: con el clic puesto, la orden sale dos.
        st.cmds.dedup();
        (g, std::mem::take(&mut st.cmds))
    };
    for (name, lyrics, wide) in [("canción", false, false), ("letras", true, false), ("vídeo", false, true)] {
        let mut st = state(false, Style::Classic);
        st.settings.lyrics_mode = lyrics;
        if wide {
            video(&mut st, false);
        }
        let (g, cmds) = click(&mut st, "music.card");
        assert_eq!(cmds, [Command::ShowMediaWindow], "{name}");
        let card: Vec<Rect> = g
            .zones
            .iter()
            .filter(|h| h.id == crate::ui::wid("music.card"))
            .map(|h| h.rect)
            .collect();
        assert_eq!(card.len(), 2, "{name}: la carátula y los textos");
        for id in [
            "music.bar",
            "music.prev",
            "music.play",
            "music.next",
            "music.lyrics",
            "music.volume",
            "music.open",
        ] {
            let Some(z) = zone(&g, id) else { continue };
            let apart = |c: &Rect| z.right() <= c.x || c.right() <= z.x || z.bottom() <= c.y || c.bottom() <= z.y;
            assert!(card.iter().all(apart), "{name}: {id} bajo la tarjeta");
        }
        st.settings.song_opens_app = false;
        let (g, cmds) = click(&mut st, "music.card");
        assert!(cmds.is_empty() && zone(&g, "music.card").is_none(), "{name}, apagado");
    }
}

#[test]
fn the_playback_controls_keep_their_order_from_right_to_left() {
    let [_, arabic] = turned_pair();
    let _l = speaking(arabic);
    let mut st = state(false, Style::Classic);
    let mut view = View::new(&st);
    let (g, _) = frame(&mut st, &mut view, &Mode::Open(PageKind::Music), &mut Input::default(), "rtl-music");
    let x = |id: &str| zone(&g, id).unwrap_or_else(|| panic!("{id}")).center().x;
    assert!(x("music.prev") < x("music.play") && x("music.play") < x("music.next"));
    assert_eq!(x("music.play"), 210.0);
    // El altavoz pasa a la izquierda, y las letras, a la derecha.
    assert!(x("music.volume") < 100.0 && x("music.lyrics") > 320.0);
    // El tiempo transcurrido, a la izquierda de la barra.
    let time = |minus: bool| {
        let d = g.drawn.iter().find(|d| d.text.contains(':') && d.text.starts_with('-') == minus);
        d.unwrap().rect.center().x
    };
    assert!(time(false) < x("music.bar") && x("music.bar") < time(true));
}

#[test]
fn the_volume_of_a_video_hides_the_button_it_covers() {
    let [straight, turned] = turned_pair();
    for (lang, volume_x, gone, stays) in [
        (straight, 367.0, "music.next", "music.prev"),
        (turned, 420.0 - 367.0, "music.prev", "music.next"),
    ] {
        let _l = speaking(lang);
        let mut st = state(false, Style::Classic);
        let mut view = View::new(&st);
        video(&mut st, false);
        let mut input = Input::default();
        input.mouse.set(Some(Point::new(volume_x, 110.0)));
        // Unos fotogramas para que el deslizador se despliegue.
        for _ in 0..20 {
            frame(&mut st, &mut view, &Mode::Open(PageKind::Music), &mut input, "volume");
            st.now += 0.05;
        }
        let (g, _) = frame(
            &mut st,
            &mut view,
            &Mode::Open(PageKind::Music),
            &mut input,
            &format!("volume-{}", lang.tag()),
        );
        assert!(zone(&g, gone).is_none() && zone(&g, stays).is_some(), "{}", lang.tag());
        let slider = zone(&g, "music.volume.slider").expect("el deslizador");
        for id in ["music.back", "music.play", "music.forward", stays] {
            let b = zone(&g, id).unwrap();
            assert!(b.right() <= slider.x + 0.5 || slider.right() <= b.x + 0.5, "{id}");
        }
    }
}

#[test]
fn a_song_is_read_from_its_side_in_any_language() {
    // En árabe con Notchi en inglés, y en inglés con Notchi en árabe.
    for (lang, ui_rtl) in [(Lang::EN, false), (turned_pair()[1], true)] {
        let _l = speaking(lang);
        for (text, rtl) in [
            ("Hello\nit is me", false),
            ("نسّم علينا الهوى\nHello", true),
            // Un tarareo al principio no la cambia de lado.
            ("Oh oh\nنسّم علينا الهوى\nمن مفرق الوادي", true),
        ] {
            for synced in [false, true] {
                let mut st = state(false, Style::Classic);
                let mut view = View::new(&st);
                let mut lyrics = notchi_core::lrc::Lyrics::plain(text);
                lyrics.synced = synced;
                for (i, l) in lyrics.lines.iter_mut().enumerate() {
                    l.time_s = i as f64 * 1000.0;
                }
                (st.lyrics.status, st.lyrics.lyrics) = (LyricsStatus::Found, Some(lyrics));
                let (g, geom) = frame(
                    &mut st,
                    &mut view,
                    &Mode::Lyrics,
                    &mut Input::default(),
                    &format!("song-{ui_rtl}-{rtl}-{synced}"),
                );
                let lines: Vec<&Drawn> = g.drawn.iter().filter(|d| text.lines().any(|l| l == d.text)).collect();
                assert_eq!(lines.len(), text.lines().count(), "{text}");
                // La columna de la letra ocupa la mitad contraria a la canción.
                let (a, b) = (lines[0].rect.x, lines[0].rect.right());
                assert_eq!((a + b) / 2.0 < geom.w / 2.0, ui_rtl);
                // Y la línea se pulsa en su columna.
                if synced {
                    let row = |i| g.zones.iter().find(|h| h.id == wid_n("lyrics.row", i)).unwrap().rect;
                    for r in [row(0), row(1)] {
                        assert!(r.x < a + 12.0 && r.right() > b - 12.0, "{r:?}");
                    }
                }
                for d in lines {
                    let (left, right) = (d.ink.x - a, b - d.ink.right());
                    assert_eq!(right < left, rtl, "{}: {left} {right}", d.text);
                    assert!(left.min(right) < 6.0, "{}: {left} {right}", d.text);
                }
            }
        }
    }
}

#[test]
fn a_long_name_is_cut_where_its_reading_ends() {
    // Los puntos suspensivos no pasan de media altura: por ese extremo no hay
    // tinta arriba, y por el otro empieza el nombre.
    let arabic = "كلمات طويلة كثيرة لا تكفيها المساحة";
    for (lang, name, rtl) in [
        (Lang::EN, arabic, true),
        (Lang::EN, "Half the hills hold little light", false),
        (turned_pair()[1], arabic, true),
        (turned_pair()[1], "Half the hills hold little light", false),
    ] {
        let _l = notchi_core::i18n::scoped(lang);
        let (d, g) = crate::paint_bench::paint_window(140, 30, |ui| {
            let st = TextStyle::body().color(palette::TEXT).user();
            ui.c.text(name, Rect::new(10.0, 0.0, 120.0, 30.0), &st);
        });
        assert!(d[0].cut && d[0].rtl == rtl, "{name}");
        let (w, _, px) = g.pixels();
        let inked = |x: usize, rows: std::ops::Range<usize>| rows.into_iter().any(|y| px[(y * w as usize + x) * 4 + 3] > 60);
        let cols: Vec<usize> = (0..w as usize).filter(|x| inked(*x, 0..30)).collect();
        let (first, last) = (cols[0], cols[cols.len() - 1]);
        let high = |mut xs: std::ops::Range<usize>| xs.any(|x| inked(x, 0..16));
        let (left, right) = (high(first..first + 8), high(last - 7..last + 1));
        assert_eq!((left, right), (!rtl, rtl), "{} {name}", lang.tag());
        dump(&g, &format!("corte-{rtl}-{}", lang.tag()));
    }
}

/// Dónde se dibuja cada letra de `s`, de izquierda a derecha.
fn order(s: &str) -> Vec<(char, f32)> {
    let mut boxes = Vec::new();
    crate::paint_bench::paint(10, 10, |ui| boxes = ui.c.char_stops(s, &TextStyle::body()).1);
    s.chars().zip(boxes).map(|(c, (x, _))| (c, x)).collect()
}

#[test]
fn a_mixed_name_inside_a_sentence_keeps_its_own_order() {
    let _l = notchi_core::i18n::scoped(turned_pair()[1]);
    let x = |s: &str, c: char| order(s).into_iter().find(|(d, _)| *d == c).unwrap().1;
    // "Best of" va antes (a la izquierda) que el nombre árabe, y lo de fuera,
    // a la izquierda de todo: la frase empieza por la derecha.
    let s = notchi_core::i18n::format("{name} (عمل)", &[("name", &"Best of فيروز")]);
    assert!(x(&s, 'B') < x(&s, 'f') && x(&s, 'f') < x(&s, 'ز'), "{:?}", order(&s));
    assert!(x(&s, '(') < x(&s, 'B'), "{:?}", order(&s));
    // Un porcentaje, como suelto.
    let s = notchi_core::i18n::format("{name} (عمل)", &[("name", &"72 %")]);
    assert!(x(&s, '7') < x(&s, '%'), "{:?}", order(&s));
    // Lo que no se ve no ocupa.
    let width = |s: &str| {
        let mut w = 0.0;
        crate::paint_bench::paint(10, 10, |ui| w = ui.c.measure(s, &TextStyle::body(), 1000.0).0);
        w
    };
    assert!((width("\u{200f}\u{202a}C++\u{202c}\u{200f}") - width("C++")).abs() < 0.1);
}

#[test]
fn a_change_goes_from_right_to_left() {
    // "100 % → 72 %": el valor de antes a la derecha y la flecha hacia el
    // nuevo, aunque no haya ni una letra árabe.
    let change = || notchi_core::i18n::format("{before} → {after}", &[("before", &"100 %"), ("after", &"72 %")]);
    let x = |s: &str, c: char| order(s).into_iter().find(|(d, _)| *d == c).unwrap().1;
    {
        let _l = notchi_core::i18n::scoped(turned_pair()[1]);
        let s = change();
        assert!(x(&s, '7') < x(&s, '←') && x(&s, '←') < x(&s, '1'), "{:?}", order(&s));
        let (d, _) = crate::paint_bench::paint_window(200, 30, |ui| {
            ui.c.text(&s, Rect::new(0.0, 0.0, 200.0, 30.0), &TextStyle::body());
        });
        assert!(d[0].rtl);
    }
    let s = change();
    assert!(x(&s, '1') < x(&s, '→') && x(&s, '→') < x(&s, '7'));
}

#[test]
fn the_angle_of_a_sentence_is_turned_by_directwrite() {
    // "›" sí lo voltea Unicode dentro de un texto árabe: es el "‹" de siempre.
    let seen = |s: &str| {
        let (_, g) = crate::paint_bench::paint(40, 30, |ui| {
            let st = TextStyle::new(20.0).color(palette::TEXT).center().user();
            ui.c.text(s, Rect::new(0.0, 0.0, 40.0, 30.0), &st);
        });
        g.pixels().2.iter().map(|b| *b as i64).collect::<Vec<_>>()
    };
    let apart = |a: &str, b: &str| -> i64 { seen(a).iter().zip(seen(b)).map(|(a, b)| (a - b).abs()).sum() };
    let turned = "\u{200f}›";
    assert!(
        apart(turned, "‹") * 4 < apart(turned, "›"),
        "{} {}",
        apart(turned, "‹"),
        apart(turned, "›")
    );
}

#[test]
fn a_task_is_dragged_to_the_day_under_the_pointer() {
    use crate::commands::TodoCmd;
    use crate::pages::planner::PlannerUi;
    let mut dates = Vec::new();
    for lang in turned_pair() {
        let _l = speaking(lang);
        let mut st = state(false, Style::Classic);
        let mut view = View::new(&st);
        let today = notchi_core::datetime::Date::of(&st.local);
        let id = st.store.todo.tasks[0].id;
        let t = &mut st.store.todo.tasks[0];
        (t.title, t.date, t.time, t.tags) = ("Arrastrada".into(), None, None, vec![]);
        st.store_rev += 1;
        st.ui.planner = PlannerUi::open_at(today, None);
        let mut input = Input::default();
        let (g, geom) = frame(&mut st, &mut view, &Mode::Planner, &mut input, &format!("drag-0-{}", lang.tag()));
        // Se pulsa donde se ve el título.
        let title = |g: &Gfx| {
            let all: Vec<Rect> = g.drawn.iter().filter(|d| d.text == "Arrastrada").map(|d| d.ink).collect();
            all[all.len() - 1]
        };
        let from = title(&g).center();
        let row = g.zones.iter().rev().find(|h| h.rect.contains(from)).expect("la fila");
        (input.down, input.pressed_id) = (true, Some(row.id));
        input.press_pos = Some(from);
        input.mouse.set(Some(Point::new(from.x + 9.0, from.y)));
        frame(&mut st, &mut view, &Mode::Planner, &mut input, "drag-1");
        assert!(st.ui.planner.drag.is_some(), "{}", lang.tag());
        // Hasta un punto del calendario: el mismo de la página, reflejado.
        let l = notchi_core::planner_layout::layout(geom.w, geom.h);
        let cell = l.cell_rect(9);
        let to = if lang.rtl() {
            cell.mirrored(Rect::new(0.0, 0.0, geom.w, 1.0))
        } else {
            cell
        }
        .center();
        input.mouse.set(Some(to));
        let (g, _) = frame(&mut st, &mut view, &Mode::Planner, &mut input, &format!("drag-2-{}", lang.tag()));
        // La fila fantasma, con el puntero encima.
        assert!(title(&g).inset(-60.0, -8.0).contains(to), "{}: {:?} {to:?}", lang.tag(), title(&g));
        input.down = false;
        input.pressed_id = None;
        input.released = Some((row.id, to));
        st.cmds.clear();
        frame(&mut st, &mut view, &Mode::Planner, &mut input, "drag-3");
        assert!(st.ui.planner.drag.is_none());
        let set = st.cmds.iter().find_map(|c| match c {
            Command::Todo(TodoCmd::SetDate(i, d)) if *i == id => *d,
            _ => None,
        });
        dates.push(set.unwrap_or_else(|| panic!("{}: sin fecha", lang.tag())));
    }
    assert_eq!(dates[0], dates[1]);
}

#[test]
fn a_date_beside_the_clock_takes_the_form_that_fits() {
    let _l = speaking(Lang::EN);
    let mut st = state(false, Style::Classic);
    let mut view = View::new(&st);
    let mut texts = |width: Width, slots: [Piece; 3]| {
        let c = &mut st.settings.closed;
        c.width = width;
        [c.left, c.center, c.right] = slots;
        let (drawn, _) = scene(&mut st, &mut view, &Mode::Closed, &mut Input::default(), "date-form");
        assert!(drawn.iter().all(|d| !d.cut), "{drawn:?}");
        drawn.into_iter().map(|d| d.text).collect::<Vec<_>>()
    };
    let beside = [Piece::Date, Piece::Time, Piece::Nothing];
    let auto = texts(Width::Auto, beside);
    assert_eq!(auto.len(), 2, "{auto:?}");
    let normal = texts(Width::Normal, beside);
    assert!(normal.len() == 2 && normal[0] == "12/22", "en 150 dp, en números: {normal:?}");
    let compact = texts(Width::Compact, beside);
    assert_eq!(compact, auto[1..], "en 120 dp, la hora sola");
    // Sola en el centro, la fecha con la hora también cede.
    for width in Width::ALL {
        let alone = texts(width, [Piece::Nothing, Piece::DateTime, Piece::Nothing]);
        assert_eq!(alone.len(), 1, "{width:?}: {alone:?}");
    }
}

#[test]
fn the_menu_of_the_tray_is_translated() {
    use crate::tray::{menu_items, MenuItem};
    fn labels(items: &[MenuItem], out: &mut Vec<String>) {
        for i in items {
            match i {
                MenuItem::Item { label, .. } => out.push(label.to_string()),
                MenuItem::Sub { label, items } => {
                    out.push(label.to_string());
                    labels(items, out);
                }
                MenuItem::Separator => {}
            }
        }
    }
    let _l = notchi_core::i18n::scoped(Lang::pseudo(notchi_core::pseudo::Pseudo::Long));
    let mut out = Vec::new();
    labels(&menu_items(&Settings::default(), None, true), &mut out);
    assert!(out.len() > 10);
    out.retain(|t| crate::paint_bench::untranslated(t));
    assert!(out.is_empty(), "{out:?}");
}

/// Una frase por escritura del plan, con letras de las que más suben y más
/// bajan en ella: tildes sobre mayúsculas, signos apilados, vocales debajo.
/// En medio, las letras de Windows 11 con las que se pinta, además de la de la
/// interfaz.
const SCRIPTS: [(&str, &[&str], &str); 16] = [
    ("latín", &["Segoe UI"], "ÁÑÇ gjpqy"),
    ("vietnamita", &["Segoe UI"], "Ặ Ữ ệ ợ"),
    ("griego", &["Segoe UI"], "Ά Ϋ ψ"),
    ("cirílico", &["Segoe UI"], "Й Ё щ ф"),
    ("hindi", &["Nirmala UI"], "सेटिंग्स में पूछें, र्ष पृष्ठ"),
    ("bengalí", &["Nirmala UI"], "সেটিংস খুলুন, পৃষ্ঠা র্থ"),
    ("tamil", &["Nirmala UI"], "அமைப்புகளைத் திற ஸ்ரீ"),
    ("telugu", &["Nirmala UI"], "సెట్టింగ్‌లను తెరువు క్ష"),
    ("tailandés", &["Leelawadee UI"], "ตั้งค่าที่นี่ ปู้ ฏุ ญู"),
    ("jemer", &["Leelawadee UI"], "បើកការកំណត់ ស្ត្រី"),
    ("árabe", &["Segoe UI"], "يُرجى فتح الإعدادات ثمّ"),
    ("persa", &["Segoe UI"], "پیچیدگی تنظیمات"),
    ("hebreo", &["Segoe UI"], "הגדרות לְךָ ץ"),
    ("japonés", &["Yu Gothic UI"], "日本語 ガ"),
    ("chino", &["Microsoft YaHei UI", "Microsoft JhengHei UI", "Yu Gothic UI"], "设置 齉"),
    ("coreano", &["Malgun Gothic"], "한국어 뷁"),
];

/// La primera Leelawadee UI con la que el tailandés cabe entre dos líneas. La
/// 5.05, la de Windows 11 24H2 sin actualizar (26100.1), baja 0,44 em donde
/// esta baja 0,25: con ella las colas entran 0,8 dp en la línea de abajo
/// (`docs/ROADMAP.md`, A428).
const THAI_FONT: (&str, f32) = ("Leelawadee UI", 6.0);

/// Por qué lo medido en `script` no vale para Windows 11 al día, si `used`, las
/// letras con las que lo pinta este Windows, no son las suyas.
fn strange(script: &str, fonts: &[&str], base: &[&str], used: &Fonts) -> Option<String> {
    let other = |f: &&String| !fonts.contains(&f.as_str()) && !base.contains(&f.as_str());
    if let Some(f) = used.keys().find(other) {
        return Some(format!("se pinta con {f} y no con {}", fonts.join(", ")));
    }
    let (font, least) = THAI_FONT;
    let old = used.get(font).filter(|v| script == "tailandés" && **v < least)?;
    Some(format!("{font} es la {old:.2}, anterior a la {least:.2}"))
}

/// Las de [`SCRIPTS`] que este PC pinta con las letras de Windows 11 al día, y
/// por qué no las demás. Se mira la letra que Windows usa, no las que tiene, y
/// su versión: con otra, lo medido es lo de esa letra (D248).
fn scripts(g: &mut Gfx) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for (script, fonts, text) in SCRIPTS {
        let mut used = g.fonts_used(text, &TextStyle::body().user());
        used.extend(g.fonts_used(text, &TextStyle::headline().user()));
        match strange(script, fonts, &crate::gpu::STOCK_FONTS, &used) {
            Some(why) => eprintln!("{script}: no se ha comprobado, {why}"),
            None => {
                // Solo se lee si el test falla: dice con qué se midió.
                eprintln!("{script}: {used:?}");
                out.push((script, text));
            }
        }
    }
    assert!(out.iter().any(|s| s.0 == "latín"), "Segoe UI está en todos los Windows");
    out
}

#[test]
fn a_script_is_measured_only_with_the_font_of_windows_11() {
    let names = |g: &mut Gfx| scripts(g).into_iter().map(|s| s.0).collect::<Vec<_>>();
    let _l = speaking(Lang::EN);
    let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
    let mut usual = names(&mut g);
    // Con la suya instalada, pero otra de reserva.
    crate::gpu::TEST_FALLBACK.set(Some((0xe00, 0xe7f, "Tahoma")));
    let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
    let without = names(&mut g);
    crate::gpu::TEST_FALLBACK.set(None);
    usual.retain(|s| *s != "tailandés");
    assert_eq!(without, usual);
    // La misma, de antes y de ahora: la de la CI y la de Windows 11 al día.
    let with = |script: &str, v: f32| {
        let used = Fonts::from([("Leelawadee UI".into(), v), ("Segoe UI".into(), 5.67)]);
        strange(script, &["Leelawadee UI"], &["Segoe UI"], &used)
    };
    assert!(with("tailandés", 5.05).is_some_and(|why| why.contains("5.05")));
    assert_eq!(with("tailandés", 6.0), None);
    assert_eq!(with("jemer", 5.05), None, "el jemer cabe con las dos");
    let blank = Fonts::from([(NO_GLYPH.into(), 0.0)]);
    assert!(strange("jemer", &["Leelawadee UI"], &[], &blank).is_some());
}

#[test]
fn no_script_steps_on_the_line_below() {
    // Con cada escritura en el sitio de los textos de verdad: la tinta que se
    // sale de su caja por abajo no llega a la del texto que tiene debajo ni
    // al borde del notch. Los textos del usuario pueden venir en cualquiera
    // con Notchi en otro idioma.
    let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
    let scripts = scripts(&mut g);
    let _l = speaking(Lang::EN);
    let mut st = state(false, Style::Classic);
    let mut view = View::new(&st);
    devices(&mut st, false);
    st.settings.counters = counters();
    for c in &mut st.settings.counters {
        c.unit = "cups".into();
    }
    let pages = PageKind::ALL.into_iter().chain([PageKind::Counter(7), PageKind::Counter(8)]);
    let modes = pages.map(Mode::Open).chain([Mode::Planner, Mode::Lyrics]);
    // La de agua, en letras latinas, va más baja; si su unidad se traduce a
    // otras, sube como las demás (el test de `pages/water.rs`).
    let of_water = |d: &Drawn| d.style.size == 22.0 && (d.text.ends_with(" L") || d.text.ends_with(" ml"));
    let peeks = peeks(st.store.todo.tasks[0].id).into_iter().map(|p| Mode::Peek(p.1));
    let mut bad = Vec::new();
    for mode in modes.chain(peeks) {
        let (drawn, geom) = scene(&mut st, &mut view, &mode, &mut Input::default(), "scripts");
        // Los números se escriben igual de altos en todas.
        let words: Vec<&Drawn> = drawn
            .iter()
            .filter(|d| !d.style.wrap && d.text.contains(char::is_alphabetic))
            .collect();
        for a in &words {
            let below = words.iter().filter(|b| {
                let beside = b.rect.x >= a.rect.right() || a.rect.x >= b.rect.right();
                !beside && b.rect.center().y > a.rect.center().y + 1.0
            });
            for &(script, text) in &scripts {
                let text = if of_water(a) { a.text.as_str() } else { text };
                let mut out = |d: &Drawn, text: &str| g.ink_outside(text, &d.style.user(), 400.0, d.rect.h);
                let bottom = a.rect.bottom() + out(a, text).1;
                let mut check = |edge: f32, what: &str| {
                    if bottom > edge + 0.5 {
                        bad.push(format!("{script} {:.1} sobre {what}: {}", bottom - edge, a.text));
                    }
                };
                for b in below.clone() {
                    check(b.rect.y - out(b, text).0, &b.text);
                    // Una canción en una escritura y su artista en otra.
                    if a.user && b.user {
                        for &(other, text) in &scripts {
                            check(b.rect.y - out(b, text).0, other);
                        }
                    }
                }
                check(geom.h, "el borde");
            }
        }
    }
    report(bad.into_iter());
}

#[test]
fn the_title_and_the_artist_keep_their_distance() {
    // De la tinta de uno a la del otro, en la página y en el aviso de canción
    // nueva: 2 dp o más con los dos en la misma escritura (D248).
    let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
    let scripts = scripts(&mut g);
    let mut st = state(true, Style::Classic);
    let mut view = View::new(&st);
    let _l = speaking(Lang::ES);
    let song = st.media.clone().expect("una canción");
    let peek = PeekKind::Song {
        title: song.title.clone(),
        artist: song.artist.clone(),
    };
    for (what, mode) in [
        ("página", Mode::Open(PageKind::Music)),
        ("letra", Mode::Lyrics),
        ("aviso", Mode::Peek(peek)),
    ] {
        let (drawn, _) = scene(&mut st, &mut view, &mode, &mut Input::default(), "gap");
        let find = |t: &str| drawn.iter().find(|d| d.text.starts_with(t)).expect(t);
        let (title, artist) = (find(&song.title), find(&song.artist));
        let mut gap = |a: &str, b: &str| {
            let below = g.ink_outside(a, &title.style, 400.0, title.rect.h).1;
            let above = g.ink_outside(b, &artist.style, 400.0, artist.rect.h).0;
            artist.rect.y - above - title.rect.bottom() - below
        };
        for &(a, ta) in &scripts {
            let same = gap(ta, ta);
            assert!(same >= 2.0, "{what}, {a}: {same:.2}");
            for &(b, tb) in &scripts {
                let other = gap(ta, tb);
                assert!(other >= 1.5, "{what}, {a} sobre {b}: {other:.2}");
            }
        }
        let usual = gap("Canción gjpqy", "Ésta y aquélla");
        assert!((2.0..6.0).contains(&usual), "{what}: {usual:.2}");
    }
}

/// Pinta `mode` en el momento `t` y devuelve los textos y qué frames pide:
/// los de un movimiento y los pocos de una espera.
fn moment(g: &mut Gfx, st: &mut AppState, view: &mut View, mode: &Mode, t: f64) -> (Vec<Drawn>, bool, bool) {
    st.now = t;
    let geom = geom_for_mode(mode, st, view, false);
    let (w, h) = (geom.w.ceil() as i32, geom.h.ceil() as i32);
    g.set_surface(w, h).expect("DIB");
    let full = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let body = Rect::new(0.0, 0.0, geom.w, geom.h);
    let mut c = g.begin(full).expect("begin");
    let (_, anim, _, live, _) = draw_content(&mut c, &mut Input::default(), &mut Vec::new(), st, view, mode, body, t);
    drop(c);
    g.end().expect("end");
    (std::mem::take(&mut g.drawn), anim, live)
}

const LONG: &str = "Concierto para piano y orquesta n.º 2 en do menor, op. 18, grabado en directo";
const LONG_AR: &str = "كونشرتو البيانو والأوركسترا رقم اثنين في سلم دو الصغير تسجيل حي من القاهرة";

/// El notch con una canción en pausa, para que nada más pida frames.
fn long_song(g: &mut Gfx, title: &str) -> AppState {
    let mut st = state(true, Style::Classic);
    let mut view = View::new(&st);
    let m = st.media.as_mut().expect("una canción");
    m.title = title.into();
    m.artist = LONG.into();
    m.track_key = crate::state::MediaSession::make_track_key(title, LONG, "");
    m.timeline = notchi_core::timeline::Timeline::new(10.0, 200.0, 0.0, false);
    st.settings.closed.left = Piece::Nothing;
    st.settings.closed.center = Piece::Song;
    st.settings.closed.right = Piece::Nothing;
    // La carátula acaba de encogerse antes de medir.
    for i in 0..40 {
        moment(g, &mut st, &mut view, &Mode::Open(PageKind::Music), 1.0 + f64::from(i) / 20.0);
    }
    st
}

#[test]
fn a_long_title_scrolls_once_and_then_asks_for_no_frame() {
    let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
    let _l = speaking(Lang::ES);
    for mode in [Mode::Open(PageKind::Music), Mode::Lyrics, Mode::Closed] {
        let mut st = long_song(&mut g, LONG);
        let mut view = View::new(&st);
        let of = |d: &[Drawn]| d.iter().find(|d| d.text == LONG).expect("el título").clone();
        // De serie, quieto con "…".
        let mut rest = None;
        for t in [100.0, 101.5, 103.0, 130.0] {
            let (d, anim, live) = moment(&mut g, &mut st, &mut view, &mode, t);
            assert!(of(&d).cut && !anim && !live, "{mode:?} a los {t}");
            rest = Some(of(&d).rect);
        }
        let rest = rest.expect("pintado");
        // Encendido: una pasada, y ni un frame más.
        st.settings.scroll_titles = true;
        let (mut far, mut moving, mut last) = (0.0f32, 0, 0.0);
        for i in 0..400 {
            let t = 200.0 + f64::from(i) / 20.0;
            let (d, anim, live) = moment(&mut g, &mut st, &mut view, &mode, t);
            if anim || live {
                last = t - 200.0;
            }
            moving += usize::from(anim);
            far = far.max(rest.x - of(&d).rect.x);
            if !anim && !live {
                assert!(of(&d).cut && of(&d).rect == rest, "{mode:?} a los {t}: {:?}", of(&d));
            }
        }
        assert!(far > 40.0 && moving > 30, "{mode:?}: {far} dp en {moving} frames");
        assert!((3.0..15.0).contains(&last), "{mode:?}: el último frame, a los {last} s");
        assert!(!clock_active(false, false, false), "sin nada pedido, el reloj se para");
        // Otra canción, otra pasada; con el movimiento reducido, ninguna.
        st.media.as_mut().expect("una canción").track_key = "otra".into();
        assert!(moment(&mut g, &mut st, &mut view, &mode, 300.0).2, "{mode:?}");
        assert!(moment(&mut g, &mut st, &mut view, &mode, 302.0).1, "{mode:?}");
        st.calm = true;
        let (d, anim, live) = moment(&mut g, &mut st, &mut view, &mode, 302.1);
        assert!(of(&d).cut && !anim && !live, "{mode:?}");
        // Uno que cabe no se mueve nunca.
        let mut short = long_song(&mut g, "Nada");
        let mut short_view = View::new(&short);
        short.settings.scroll_titles = true;
        short.media.as_mut().expect("una canción").artist = "Nadie".into();
        for t in [200.0, 200.5, 202.0] {
            let (_, anim, live) = moment(&mut g, &mut short, &mut short_view, &mode, t);
            assert!(!anim && !live, "{mode:?} a los {t}");
        }
    }
}

#[test]
fn a_long_title_scrolls_from_the_side_it_is_read_from() {
    let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
    // El sitio del título, y dónde queda su principio cuando ya corre.
    for (lang, title, left) in [
        (Lang::ES, LONG, true),
        (Lang::ES, LONG_AR, false),
        (Lang::pseudo(notchi_core::pseudo::Pseudo::Arabic), LONG, true),
        (Lang::pseudo(notchi_core::pseudo::Pseudo::Arabic), LONG_AR, false),
    ] {
        let _l = speaking(lang);
        let mut st = long_song(&mut g, title);
        let mut view = View::new(&st);
        let page = Mode::Open(PageKind::Music);
        let of = |d: &[Drawn]| d.iter().find(|d| d.text == title).expect("el título").clone();
        let rest = of(&moment(&mut g, &mut st, &mut view, &page, 100.0).0).rect;
        st.settings.scroll_titles = true;
        moment(&mut g, &mut st, &mut view, &page, 200.0);
        let run = of(&moment(&mut g, &mut st, &mut view, &page, 202.2).0);
        let gone = if left {
            rest.x - run.rect.x
        } else {
            run.rect.right() - rest.right()
        };
        assert!((30.0..42.0).contains(&gone), "{} {title}: {gone} dp", lang.tag());
        // Lo que se ve no se sale de su sitio.
        assert!(run.ink.x >= rest.x - 0.5 && run.ink.right() <= rest.right() + 0.5, "{run:?}");
    }
}

/// `s` del usuario pintado con `color`: sus píxeles y cuántos no son grises.
fn painted(s: &str, color: Color, user: bool) -> (Vec<u8>, usize) {
    let st = TextStyle::headline().color(color).user_if(user);
    let (_, g) = crate::paint_bench::paint(80, 24, |ui| ui.c.text(s, Rect::new(2.0, 0.0, 76.0, 24.0), &st));
    let px = g.pixels().2;
    let gray = |p: &&[u8]| p[0].abs_diff(p[2]).max(p[1].abs_diff(p[2])) <= 24;
    let colored = px.chunks(4).filter(|p| !gray(p)).count();
    (px, colored)
}

#[test]
fn emoji_flags_and_korean_are_seen() {
    let white = Color::white(1.0);
    let seen = |s: &str| painted(s, white, true);
    let hole = seen("\u{10ffff}").0;
    let of = |px: &[u8]| px.chunks(4).map(|p| p[3] as u32).sum::<u32>();
    // Con su color, enteros: una familia, un tono de piel o una bandera de
    // varias piezas no son sus piezas en fila.
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}";
    let rainbow = "\u{1f3f3}\u{fe0f}\u{200d}\u{1f308}";
    for s in ["😀", family, "\u{2764}\u{fe0f}", "👍🏽", rainbow, "🎵"] {
        let (px, colored) = seen(s);
        assert!(px != hole && colored > 40, "{s}: {colored} píxeles con color");
        let loose: String = s.chars().filter(|c| !matches!(c, '\u{200d}' | '\u{fe0f}')).collect();
        if loose.chars().count() > 1 {
            let apart = loose.chars().map(|c| c.to_string()).collect::<Vec<_>>().join("\u{200b}");
            assert!(of(&px) < of(&seen(&apart).0), "{s}: suelto");
        }
        // Lo que se atenúa o se funde, también un emoji.
        let dim = painted(s, Color::white(0.4), true).0;
        assert!(of(&dim) < of(&px) / 2 + of(&px) / 10, "{s}: {} y {}", of(&dim), of(&px));
        // Un rótulo de la interfaz no cambia de color.
        assert_eq!(painted(s, white, false).1, 0, "{s}");
    }
    // Windows no dibuja las banderas de los países: enseña sus dos letras.
    let spain = seen("🇪🇸").0;
    assert!(spain != hole && spain != seen("🇫🇷").0);
    // Coreano: sílabas hechas y sueltas en sus letras, que se ven igual.
    for (whole, parts) in [("한", "\u{1112}\u{1161}\u{11ab}"), ("각", "\u{1100}\u{1161}\u{11a8}")] {
        assert!(seen(whole).0 != hole, "{whole}");
        assert!(
            of(&seen(parts).0).abs_diff(of(&seen(whole).0)) < of(&seen(whole).0) / 4,
            "{whole} en letras"
        );
    }
    assert!(seen("뷁").0 != hole && seen("뷁").0 != seen("한").0);
}

#[test]
fn the_text_format_gets_the_locale_of_the_language() {
    // Decide qué forma de cada carácter chino se pinta: con el de otro
    // idioma, un japonés vería trazos chinos.
    let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
    for lang in langs() {
        let _l = notchi_core::i18n::scoped(lang);
        let (_, _, name) = g.ink_outside("直", &TextStyle::body(), 100.0, 20.0);
        assert!(name.eq_ignore_ascii_case(lang.locale()), "{name} en {}", lang.tag());
    }
}

#[test]
fn a_field_moves_and_deletes_by_whole_groups_of_letters() {
    use notchi_core::textedit::{cluster_starts, Motion, TextEdit};
    // Cada texto, partido en los grupos que se ven como uno.
    let texts: [&[&str]; 8] = [
        &["ที่", "นี่"],
        &["हि", "न्दी"],
        &["👨\u{200d}👩\u{200d}👧", "👍🏽", "❤\u{fe0f}"],
        &["e\u{301}", "n\u{303}"],
        &["日", "本", "한", "국"],
        &["\u{1112}\u{1161}\u{11ab}", "\u{1100}\u{116e}\u{11a8}"],
        &["\u{1f1ea}\u{1f1f8}", "\u{1f1eb}\u{1f1f7}"],
        &[
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
            "1\u{fe0f}\u{20e3}",
        ],
    ];
    let st = TextStyle::body();
    for parts in texts {
        let whole = parts.concat();
        crate::paint_bench::paint(200, 40, |ui| {
            let mut e = TextEdit::new(&whole, 200);
            for i in (0..parts.len()).rev() {
                let text = e.text();
                e.set_stops(cluster_starts(&text, &ui.c.text_clusters(&text, &st)));
                e.move_caret(Motion::Left, false);
                assert_eq!(e.caret(), parts[..i].concat().chars().count(), "{text}");
                e.move_caret(Motion::Right, false);
                assert!(e.backspace());
                assert_eq!(e.text(), parts[..i].concat());
            }
        });
    }
}
