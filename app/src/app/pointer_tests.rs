//! Un movimiento del puntero pide frame solo si saldría distinto: aquí se
//! pinta también cada frame que se ahorra, y tiene que ser el que ya se ve.

use super::elastic::{counters, peeks};
use super::notches::tests::{app, open};
use super::readme_shots::{devices, speaking, state, video};
use super::*;
use crate::pages::planner::{Menu, PlannerUi};
use crate::paint_bench::turned_pair;
use crate::state::HudKind;
use crate::ui::{wid, wid_n};
use notchi_core::settings::Style;

/// Un modo con sus datos, en una pantalla a `scale`, y lo último que se vio.
struct Scene {
    name: String,
    st: AppState,
    view: View,
    mode: Mode,
    scale: f32,
    g: Gfx,
    /// La entrada del notch: el puntero, y lo que miró el último frame.
    input: Input,
    seen: (Vec<u8>, String),
}

/// Los píxeles de un frame, sus zonas de clic y si pide otro.
type Painted = ((Vec<u8>, String), bool);

impl Scene {
    fn size(&self) -> Geom {
        geom_for_mode(&self.mode, &self.st, &self.view, false)
    }

    fn paint(&mut self, input: &mut Input) -> Painted {
        let geom = self.size();
        let (w, h) = ((geom.w * self.scale).ceil() as i32, (geom.h * self.scale).ceil() as i32);
        self.g.set_surface(w, h).expect("DIB");
        self.g.drawn.clear();
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let body = Rect::new(0.0, 0.0, geom.w, geom.h);
        let mut hits = Vec::new();
        let mut c = self.g.begin(full).expect("begin");
        paint_body(&mut c, body, geom.r, 0.0);
        let (st, view) = (&mut self.st, &mut self.view);
        let (repaint, anim, ..) = draw_content(&mut c, input, &mut hits, st, view, &self.mode, body, st.now);
        drop(c);
        self.g.end().expect("end");
        input.end_frame();
        ((self.g.pixels().2, format!("{hits:?}")), repaint || anim)
    }

    /// Los frames que pinta la app con la entrada de ahora, hasta que nada se
    /// mueve.
    fn show(&mut self) {
        let mut moving = false;
        for _ in 0..400 {
            let mut input = std::mem::take(&mut self.input);
            let (seen, more) = self.paint(&mut input);
            if std::mem::replace(&mut moving, more) {
                // Como la app: el frame en que algo acaba no vale.
                input.mouse.forget();
            }
            (self.input, self.seen) = (input, seen);
            self.st.cmds.clear();
            if !more {
                return;
            }
            self.st.now += 1.0 / 60.0;
        }
        panic!("{}: no se queda quieto", self.name);
    }

    /// El frame que habría salido con el puntero en `at`, sin que la app se
    /// entere, es el que ya se ve.
    fn same_with(&mut self, at: Point, why: &str) {
        let mut input = Input {
            mouse: Some(at).into(),
            ..Input::default()
        };
        let (seen, more) = self.paint(&mut input);
        let name = &self.name;
        assert!(!more, "{name} {at:?} {why}: pedía otro frame");
        assert!(seen.1 == self.seen.1, "{name} {at:?} {why}: otras zonas de clic");
        assert!(seen.0 == self.seen.0, "{name} {at:?} {why}: otros píxeles");
        assert!(self.st.cmds.is_empty(), "{name} {at:?} {why}: una orden");
    }
}

fn scenes(lang: notchi_core::i18n::Lang, scale: f32) -> Vec<Scene> {
    let mut out = Vec::new();
    let mut add = |name: &str, mode: Mode, set: &dyn Fn(&mut AppState, &mut View)| {
        let mut st = state(false, Style::Classic);
        st.settings.counters = counters();
        devices(&mut st, false);
        let desks = crate::pages::desktops::sample(1, &[("Uno", &["a", "Informe"]), ("", &["b"; 12]), ("", &[])]);
        crate::pages::desktops::set(&mut st, Some(desks));
        crate::pages::resources::sample(&mut st, &crate::pages::resources::minute(|_| 40.0));
        // Las miniaturas ya se pidieron.
        for i in &st.store.shelf.items {
            st.shelf_thumbs.insert(i.path.clone(), None);
        }
        let mut view = View::new(&st);
        if let Mode::Open(p) = mode {
            view.page = p;
        }
        set(&mut st, &mut view);
        let mut s = Scene {
            name: format!("{name}-{}-{scale}", lang.tag()),
            st,
            view,
            mode,
            scale,
            g: Gfx::software(96.0 * scale, HWND::default()).expect("Direct2D por software"),
            input: Input::default(),
            seen: Default::default(),
        };
        s.show();
        out.push(s);
    };
    for p in PageKind::ALL.into_iter().chain([PageKind::Counter(7)]) {
        add(&p.key(), Mode::Open(p), &|_, _| {});
    }
    add("video", Mode::Open(PageKind::Music), &|st, _| video(st, false));
    add("nada", Mode::Open(PageKind::Music), &|st, _| st.media = None);
    add("letras", Mode::Lyrics, &|_, _| {});
    add("planificador", Mode::Planner, &|_, _| {});
    for menu in [None, Some(Menu::List), Some(Menu::View)] {
        add(&format!("editor-{menu:?}"), Mode::Planner, &|st, _| {
            let today = Date::of(&st.local);
            let task = st.store.todo.tasks[0].clone();
            st.ui.planner = PlannerUi::open_at(today, Some(&task));
            st.ui.planner.menu = menu;
        });
    }
    add("cerrado", Mode::Closed, &|_, _| {});
    for (name, kind) in peeks(state(false, Style::Classic).store.todo.tasks[0].id) {
        add(name, Mode::Peek(kind), &|_, _| {});
    }
    add("volumen", Mode::Hud(HudKind::Volume { level: 60, muted: false }), &|_, _| {});
    out
}

/// Un recorrido que cruza todo el tamaño rebotando en sus bordes, con pasos de
/// 1 a 3 px.
fn walk(size: Geom, scale: f32, steps: usize) -> Vec<Point> {
    let bounce = |v: f32, max: f32| {
        let v = v.rem_euclid(2.0 * max);
        v.min(2.0 * max - v)
    };
    let (w, h) = (size.w * scale - 1.0, size.h * scale - 1.0);
    let mut far = 0.0;
    (0..steps)
        .map(|i| {
            far += 1.0 + (i % 3) as f32;
            let (x, y) = (bounce(far * 0.94, w).round(), bounce(far * 0.34 + 5.0, h).round());
            Point::new(x / scale, y / scale)
        })
        .collect()
}

fn no_frame_is_missed(lang: notchi_core::i18n::Lang, scale: f32) {
    let _l = speaking(lang);
    let (mut saved, mut painted) = (0, 0);
    for mut s in scenes(lang, scale) {
        // Cada paso pinta: menos en lo que se cruza antes o tarda más.
        let steps = match s.mode {
            Mode::Open(_) | Mode::Lyrics => 600,
            Mode::Planner => 500,
            _ => 180,
        };
        for p in walk(s.size(), scale, steps) {
            let shows = s.input.mouse.shows(p, s.st.now);
            s.input.mouse.set(Some(p));
            if shows {
                s.show();
                painted += 1;
            } else {
                s.same_with(p, "al mover");
                saved += 1;
            }
        }
    }
    // Con algo que avanza solo a la vista (música, letra, vídeo) todos pintan.
    assert!(saved > 4 * painted && painted > 100, "{saved} ahorrados, {painted} pintados");
}

#[test]
fn a_skipped_frame_is_the_one_on_screen() {
    no_frame_is_missed(turned_pair()[0], 1.0);
}

#[test]
fn a_skipped_frame_is_the_one_on_screen_at_150() {
    no_frame_is_missed(turned_pair()[0], 1.5);
}

#[test]
fn a_skipped_frame_is_the_one_on_screen_from_right_to_left() {
    no_frame_is_missed(turned_pair()[1], 1.0);
}

#[test]
fn a_skipped_frame_is_the_one_on_screen_from_right_to_left_at_150() {
    no_frame_is_missed(turned_pair()[1], 1.5);
}

/// Lo que cambia solo, sin que nadie pida un frame, lo veía quien movía el
/// ratón: "Copiado", "¿Seguro?", cuánto hace de algo y los minutos.
#[test]
fn what_expires_by_itself_is_still_seen_by_moving() {
    let _l = speaking(notchi_core::i18n::Lang::ES);
    let expire = |st: &mut AppState| {
        st.wall = (st.wall / 60.0).floor() * 60.0 + 5.0;
        // Contando, los frames los pide su temporizador.
        st.pomodoro.set_phase(notchi_core::pomodoro::Phase::Focus);
        (st.ui.shelf.clear_armed_until, st.ui.clipboard.clear_armed_until) = (st.now + 3.0, st.now + 3.0);
        st.ui.clipboard.copied_until = st.now + 1.5;
        for (i, c) in st.clips.items.iter_mut().enumerate() {
            c.at = st.wall as i64 - if i == 0 { 50 } else { 3600 * i as i64 + 5 };
        }
        st.devices = Default::default();
        st.devices.upsert(
            notchi_core::devices::DeviceReading {
                id: notchi_core::devices::DeviceId("x".into()),
                source: notchi_core::devices::Source::Bluetooth,
                name: "Mando".into(),
                kind: notchi_core::devices::DeviceKind::Gamepad,
                battery: Some(notchi_core::devices::Battery {
                    percent: 50,
                    charging: Some(false),
                }),
                asleep: true,
            },
            st.now - 35.0,
        );
    };
    let mut caught = Vec::new();
    for mut s in scenes(notchi_core::i18n::Lang::ES, 1.0) {
        // Con la canción en marcha, los frames los pide ella.
        s.st.media = None;
        expire(&mut s.st);
        s.show();
        let (now, wall, at) = (s.st.now, s.st.wall, Point::new(1.0, 1.0));
        for dt in [0.5, 1.6, 3.1, 9.0, 11.0, 24.0, 26.0, 54.0, 56.0] {
            // Todo a la vez, como el reloj de la app.
            (s.st.now, s.st.wall) = (now + dt, wall + dt);
            if dt > 55.0 {
                s.st.local.minute += 1;
            }
            if s.input.mouse.shows(at, s.st.now) {
                s.input.mouse.set(Some(at));
                caught.push((s.name.clone(), dt));
                let before = s.st.now;
                s.show();
                assert!(s.st.now - before < 1.0);
            } else {
                s.same_with(at, &format!("a los {dt} s"));
            }
        }
        assert!(caught.last().is_some_and(|c| c.0 == s.name && c.1 == 56.0), "{}: el minuto", s.name);
    }
    let times = |page: &str| -> Vec<f64> { caught.iter().filter(|c| c.0.starts_with(page)).map(|c| c.1).collect() };
    assert_eq!(times("clipboard"), [1.6, 3.1, 11.0, 56.0]);
    assert_eq!(times("shelf"), [3.1, 56.0]);
    assert_eq!(times("devices"), [26.0, 56.0]);
    assert_eq!(times("todo-"), [56.0]);
}

/// Pinta los frames que pide el notch hasta que nada se mueve.
pub(super) fn settle(app: &mut App) {
    let period = 1.0 / 60.0;
    let from = app.n.last_frame_t.max(clock::mono());
    for i in 0..400 {
        app.frame(Some(FrameTick {
            vblank: from + f64::from(i) * period,
            period,
            resumed: i == 0,
        }));
        if !app.n.last_motion {
            app.n.clock.set_active(false);
            return;
        }
    }
    panic!("no se queda quieto");
}

/// Mueve el puntero a `p` (px) y dice si pidió un frame; si lo pidió, lo pinta.
fn moved(app: &mut App, (x, y): (i32, i32)) -> bool {
    app.n.clock.set_active(false);
    let lp = LPARAM(((y as isize) << 16) | x as isize);
    app.handle_island(WM_MOUSEMOVE, WPARAM(0), lp, &mut Vec::new());
    let asked = app.n.clock.is_active();
    if asked {
        settle(app);
    }
    asked
}

/// Un notch abierto en la página Agua, quieto, con el puntero ya encima.
fn resting() -> (App, Vec<super::tests::Hidden>) {
    let (mut app, w) = app(1);
    // Por capas, como la de verdad: sin eso no se puede presentar en ella.
    let style = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
    unsafe { SetWindowLongPtrW(w[0].0, GWL_EXSTYLE, style.0 as isize) };
    app.n.view.page = PageKind::Water;
    open(&mut app, &w[0]);
    settle(&mut app);
    let at = center(&app);
    assert!(moved(&mut app, at), "la entrada");
    (app, w)
}

/// El centro del primer botón de la página, en px.
fn center(app: &App) -> (i32, i32) {
    let (hit, s) = (button(app), app.n.gfx.scale());
    let c = hit.rect.center();
    ((c.x * s) as i32, (c.y * s) as i32)
}

fn button(app: &App) -> Hit {
    let id = wid_n("water.sip", 0);
    *app.n.hits.iter().find(|h| h.id == id).expect("el botón de beber")
}

#[test]
fn moving_inside_a_zone_asks_for_nothing_and_crossing_asks_once() {
    let (mut app, _w) = resting();
    let ((x, y), s) = (center(&app), app.n.gfx.scale());
    let half = (button(&app).rect.w * s / 2.0) as i32 - 2;
    let asked = (-half..half).filter(|dx| moved(&mut app, (x + dx, y + dx % 3))).count();
    assert_eq!(asked, 0, "dentro del botón");
    assert_eq!(
        app.n.input.mouse.get().map(|p| (p.x * s).round() as i32),
        Some(x + half - 1),
        "la posición, al día"
    );
    // Toda la fila: un frame por cada cambio de lo que hay debajo.
    let row = (app.n.island.body_rect_at(app.n.cx).x * s) as i32 + 1;
    moved(&mut app, (row, y));
    let under = |app: &App, x: i32| -> Vec<u64> {
        let p = Point::new(x as f32 / s, y as f32 / s);
        app.n.hits.iter().filter(|h| h.rect.contains(p)).map(|h| h.id).collect()
    };
    let end = row + (pages::PAGE_W * s) as i32 - 2;
    let (mut asked, mut crossed) = (0, 0);
    for x in row + 1..end {
        crossed += usize::from(under(&app, x) != under(&app, x - 1));
        asked += usize::from(moved(&mut app, (x, y)));
    }
    assert_eq!(asked, crossed);
    assert!(crossed >= 4, "{crossed}");
}

/// Lo que empieza a moverse al cruzar una zona avanza un refresco, como cuando
/// cada movimiento pintaba: no salta lo que duró el hueco sin frames.
#[test]
fn an_animation_after_skipped_frames_starts_with_one_refresh() {
    let (mut app, _w) = resting();
    let at = center(&app);
    assert!(!moved(&mut app, (at.0 + 1, at.1)));
    // Hace un rato del último frame.
    app.st.ui.header.last_t -= 5.0;
    app.n.last_frame_t -= 5.0;
    let dots = *app.n.hits.iter().find(|h| h.id == wid("hdr.dots")).unwrap();
    app.n.input.mouse.set(Some(dots.rect.center()));
    assert!(app.move_shows(dots.rect.center()));
    let period = 1.0 / 60.0;
    app.frame(Some(FrameTick {
        vblank: clock::mono(),
        period,
        resumed: false,
    }));
    let mut one = notchi_core::spring::Spring::smooth(0.0);
    one.set_target(1.0);
    one.step(period as f32);
    let got = app.st.ui.header.reveal.value;
    assert!(got > 0.0 && (got - one.value).abs() < 0.001, "{got}, no {}", one.value);
}

/// Con una cuenta en marcha a la vista (el aro y la cifra del Pomodoro, la
/// cuenta atrás, el cronómetro) cada movimiento pinta, como cuando todos
/// pintaban; parada, o en otra página, vuelve el ahorro (D606).
#[test]
fn a_running_count_in_view_is_painted_with_every_move() {
    let (mut app, _w) = resting();
    let (x, y) = center(&app);
    assert!(!moved(&mut app, (x + 1, y)), "quieto");
    app.n.view.page = PageKind::Pomodoro;
    assert!(moved(&mut app, (x, y)), "otra página");
    assert!(
        !app.counts_in_view(),
        "parado: {:?}",
        app.st.timer.counting(&app.st.pomodoro, clock::wall())
    );
    moved(&mut app, (x + 1, y));
    assert!(!moved(&mut app, (x, y)) && !moved(&mut app, (x + 1, y)), "parado");
    app.st.pomodoro.start(clock::wall());
    app.frame(None);
    settle(&mut app);
    assert!(app.counts_in_view());
    for dx in 0..6 {
        assert!(moved(&mut app, (x + dx % 2, y)), "contando, movimiento {dx}");
    }
    app.st.pomodoro.pause(clock::wall());
    assert!(moved(&mut app, (x, y)), "el frame que lo ve parado");
    moved(&mut app, (x + 1, y));
    assert!(
        !app.counts_in_view() && !moved(&mut app, (x, y)) && !moved(&mut app, (x + 1, y)),
        "parado otra vez"
    );
}

/// Lo mismo con lo que pide frames ambientales: la barra de la música.
#[test]
fn a_moving_bar_in_view_is_painted_with_every_move() {
    let (mut app, _w) = resting();
    let (x, y) = center(&app);
    video(&mut app.st, false);
    app.n.view.page = PageKind::Music;
    assert!(moved(&mut app, (x, y)), "otra página");
    assert!(app.n.clock.is_active() || moved(&mut app, (x, y)));
    for dx in 0..6 {
        assert!(moved(&mut app, (x + dx % 2, y)), "sonando, movimiento {dx}");
    }
    app.st.media = None;
    assert!(moved(&mut app, (x, y)), "el frame que ya no la tiene");
    assert!(!moved(&mut app, (x + 1, y)), "sin nada que avance");
}

#[test]
fn a_held_button_or_an_unknown_frame_asks_with_every_move() {
    let (mut app, _w) = resting();
    let (x, y) = center(&app);
    assert!(!moved(&mut app, (x + 1, y)));
    // Un botón pulsado, o la pulsación sin acabar.
    app.n.input.down = true;
    assert!(moved(&mut app, (x + 2, y)));
    app.n.input.down = false;
    app.n.input.pressed_id = Some(1);
    assert!(moved(&mut app, (x + 3, y)));
    app.n.input.pressed_id = None;
    assert!(!moved(&mut app, (x, y)));
    // Algo se movía, o el frame no se vio.
    app.n.last_motion = true;
    assert!(moved(&mut app, (x, y)));
    app.n.input.mouse.forget();
    assert!(moved(&mut app, (x + 1, y)));
    assert!(!moved(&mut app, (x, y)));
    // Otra página, otro tamaño u otra escala que aún no se han pintado.
    app.n.view.page = PageKind::Pomodoro;
    assert!(moved(&mut app, (x + 1, y)));
    app.n.view.page = PageKind::Water;
    settle(&mut app);
    let was = app.n.drawn_as;
    for other in [
        DrawnAs { scale: 9.0, ..was },
        DrawnAs { rtl: !was.rtl, ..was },
        DrawnAs {
            surface: Surface::default(),
            ..was
        },
    ] {
        app.n.drawn_as = other;
        assert!(moved(&mut app, (x, y)));
        assert!(!moved(&mut app, (x + 1, y)));
    }
    // Y volver a entrar.
    app.pointer_left();
    settle(&mut app);
    assert!(moved(&mut app, (x, y)));
}

/// La fila de páginas sigue ahí pasado el rebote de abrir, en cada página, con
/// el Pomodoro en marcha y una canción en pausa: se pinta, se despliega con el
/// puntero encima y cambia de página (D613).
#[test]
fn the_page_row_is_still_there_and_works_after_opening() {
    let (mut app, w) = app(1);
    let style = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
    unsafe { SetWindowLongPtrW(w[0].0, GWL_EXSTYLE, style.0 as isize) };
    app.st.settings.pages.resources = true;
    app.st.pomodoro.start(clock::wall());
    for playing in [true, false] {
        let json = format!(r#"{{"media":{{"title":"T","artist":"A","app":"Prueba","duration":200,"playing":{playing},"art":"square"}}}}"#);
        app.on_event(sim::parse(&json).expect("la canción"));
        settle(&mut app);
    }
    let pages = pages::enabled_pages(&app.st.settings, None);
    let s = app.n.gfx.scale();
    let has = |app: &App, id: u64| app.n.hits.iter().find(|h| h.id == id).copied();
    for (i, page) in pages.iter().enumerate() {
        app.collapse();
        settle(&mut app);
        app.n.input.mouse.set(None);
        app.n.view.page = *page;
        open(&mut app, &w[0]);
        settle(&mut app);
        // Un par de segundos más, con lo que venza mientras.
        for _ in 0..120 {
            app.frame(None);
        }
        app.on_timer(TIMER_CLOSED);
        settle(&mut app);
        assert!(app.n.mode == Mode::Open(*page));
        let dots = has(&app, wid("hdr.dots")).unwrap_or_else(|| panic!("{}: sin puntos", page.key()));
        let c = dots.rect.center();
        moved(&mut app, ((c.x * s) as i32, (c.y * s) as i32));
        for k in 0..pages.len() {
            assert!(has(&app, wid_n("hdr.icon", k as u64)).is_some(), "{}: icono {k}", page.key());
        }
        let next = (i + 1) % pages.len();
        let to = has(&app, wid_n("hdr.icon", next as u64)).unwrap().rect.center();
        let lp = LPARAM((((to.y * s) as isize) << 16) | (to.x * s) as isize);
        moved(&mut app, ((to.x * s) as i32, (to.y * s) as i32));
        for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            app.handle_island(msg, WPARAM(0), lp, &mut Vec::new());
            settle(&mut app);
        }
        assert!(app.n.view.page == pages[next], "de {} a {}", page.key(), pages[next].key());
    }
}
