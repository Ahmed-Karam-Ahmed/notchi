use super::super::notches::tests::{app, open};
use super::*;
use crate::services::power::SCREEN_MARK;
use crate::settings_window::hidden_window;
use notchi_core::resources::{Kind, View};
use serde_json::json;

/// Una app con la página encendida y puesta en todos sus notches. Las lecturas
/// son las de este PC, y no se mira ninguna cifra.
fn with_page(count: usize) -> (App, Vec<super::super::tests::Hidden>) {
    let (mut app, w) = app(count);
    app.st.settings.pages.resources = true;
    app.for_each_notch(&mut |app| app.n.view.page = PageKind::Resources);
    (app, w)
}

/// Una app cerrada con esas piezas a la izquierda y a la derecha, sin la página.
fn with_pieces(count: usize, left: Kind, right: Kind) -> (App, Vec<super::super::tests::Hidden>) {
    let (mut app, w) = app(count);
    let c = &mut app.st.settings.closed;
    (c.left, c.center, c.right) = (Piece::Resource(left), Piece::Nothing, Piece::Resource(right));
    (app, w)
}

/// Frames del notch de `w` hasta que se queda quieto, y si después se mide.
fn painted(app: &mut App, w: &super::super::tests::Hidden) -> bool {
    let period = 1.0 / 60.0;
    app.serving(w.0, &mut |app| {
        let from = app.n.last_frame_t.max(clock::mono());
        for i in 0..240 {
            app.frame(Some(FrameTick {
                vblank: from + f64::from(i) * period,
                period,
                resumed: i == 0,
            }));
            if i > 0 && !app.n.last_motion {
                return;
            }
        }
        panic!("no se queda quieto");
    });
    app.resources.sampler.running()
}

fn photo(cpu: u32) -> AppEvent {
    let memory = json!({ "used": 61, "total": 100 });
    AppEvent::SimResources(Photo::from_value(&json!({ "cpu": cpu, "memory": memory })))
}

/// La cifra de `k` como la pintaría ahora el notch cerrado.
fn figure(app: &App, k: Kind) -> String {
    match crate::activities::figure_now(k, &app.st) {
        Some(crate::activities::Shown::Figure(c, _)) => c.forms[0].text.clone(),
        _ => String::new(),
    }
}

/// Adelanta el reloj de las lecturas, y al acabar lo deja en hora.
struct Later;

impl Later {
    fn pass(&self, secs: f64) {
        crate::services::resources::fake::LATER.with(|l| l.set(l.get() + secs));
    }
}

impl Drop for Later {
    fn drop(&mut self) {
        crate::services::resources::fake::LATER.set(0.0);
    }
}

/// Mira qué hay que medir y dice si se mide.
fn measures(app: &mut App) -> bool {
    app.watch_resources();
    let runs = app.resources.sampler.running();
    assert!(!runs || app.resources.notice.is_some());
    runs
}

#[test]
fn off_as_it_comes_nothing_exists() {
    let (mut app, w) = app(1);
    assert!(!app.st.settings.pages.resources, "apagada de serie");
    app.n.view.page = PageKind::Resources;
    open(&mut app, &w[0]);
    assert!(!measures(&mut app) && app.resources.notice.is_none());
    // "Seguir midiendo" tampoco enciende nada por su cuenta.
    app.st.settings.resources.keep_measuring = true;
    assert!(!measures(&mut app) && app.resources.notice.is_none());
}

#[test]
fn a_piece_measures_only_what_it_shows_and_only_while_it_shows_it() {
    let (mut app, w) = with_pieces(1, Kind::Cpu, Kind::Memory);
    assert!(!measures(&mut app), "sin pintarse aún, nada");
    assert!(painted(&mut app, &w[0]), "sin ninguna lectura sale su hueco, y se mide");
    let asked = app.resources.sampler.asked().unwrap().needs;
    assert_eq!((asked.kinds, asked.every_s), (Kinds::of(&[Kind::Cpu, Kind::Memory]), 5));
    assert!(asked.history.is_empty(), "sin gráfica, sin historial");
    app.st.settings.resources.closed_every_s = 60;
    assert!(measures(&mut app) && app.resources.sampler.asked().unwrap().needs.every_s == 60);
    // Abierto por otra página no se ven.
    open(&mut app, &w[0]);
    assert!(!painted(&mut app, &w[0]) && app.resources.notice.is_none(), "abierto");
    app.collapse();
    assert!(painted(&mut app, &w[0]), "cerrado");
    // Con la mascota en su sitio o en minimal, tampoco.
    app.st.mascot = Some(Mascot::new(clock::mono(), 1, 60.0));
    assert!(!painted(&mut app, &w[0]), "en reposo");
    app.st.mascot = None;
    assert!(painted(&mut app, &w[0]));
    app.st.settings.minimal = true;
    assert!(!painted(&mut app, &w[0]), "en minimal");
    app.st.settings.minimal = false;
    assert!(painted(&mut app, &w[0]));
    // Quitada, no queda nada.
    app.st.settings.closed = Default::default();
    assert!(!painted(&mut app, &w[0]) && app.resources.notice.is_none());
    assert!(app.resources.sampler.asked().is_none());
}

#[test]
fn what_hides_the_notch_stops_the_pieces() {
    let (mut app, w) = with_pieces(1, Kind::Cpu, Kind::Network);
    assert!(painted(&mut app, &w[0]));
    for (event, runs) in [(WTS_SESSION_LOCK, false), (WTS_SESSION_UNLOCK, true)] {
        app.handle_helper(WM_WTSSESSION_CHANGE, WPARAM(event), LPARAM(1), &mut Vec::new());
        assert_eq!(app.resources.sampler.running(), runs, "sesión {event}");
    }
    // Lo primero que dice, con una pieza a la vista, no cuenta (D445).
    app.screen_changed(false);
    assert!(app.resources.sampler.running());
    app.screen_changed(false);
    assert!(!app.resources.sampler.running(), "pantalla apagada");
    app.screen_changed(true);
    assert!(app.resources.sampler.running());
    app.n.fullscreen = true;
    app.hide_notch();
    assert!(
        !app.resources.sampler.running() && app.resources.notice.is_none(),
        "pantalla completa"
    );
    app.n.fullscreen = false;
    assert!(painted(&mut app, &w[0]));
}

#[test]
fn on_battery_the_pieces_leave_and_come_back() {
    let (mut app, w) = with_pieces(1, Kind::Cpu, Kind::Memory);
    app.st.settings.closed.center = Piece::Time;
    assert!(painted(&mut app, &w[0]));
    (app.st.power.has_battery, app.st.power.ac_online) = (true, false);
    assert!(!painted(&mut app, &w[0]) && app.resources.notice.is_none());
    app.st.settings.battery_saver.resources = false;
    assert!(painted(&mut app, &w[0]), "si el usuario lo quiere así, siguen");
}

#[test]
fn the_pieces_of_every_notch_share_one_thread() {
    let (mut app, w) = with_pieces(3, Kind::Cpu, Kind::Disk);
    for w in &w[..3] {
        assert!(painted(&mut app, w));
    }
    assert_eq!(app.resources.sampler.threads(), 1);
    // Con uno tapado siguen los demás; con todos, nadie.
    for (i, left) in [(0, true), (1, true), (2, false)] {
        app.serving(w[i].0, &mut |app| {
            app.n.fullscreen = true;
            app.hide_notch();
        });
        assert_eq!(app.resources.sampler.running(), left, "{i}");
    }
}

#[test]
fn a_reading_neither_moves_the_notch_nor_wakes_the_gpu() {
    let (mut app, w) = with_pieces(1, Kind::Cpu, Kind::Memory);
    app.on_event(photo(9));
    painted(&mut app, &w[0]);
    app.on_event(AppEvent::Resources);
    let text = |app: &App, i: usize| app.st.chips[i].1.as_ref().unwrap().forms[0].text.clone();
    let is = |name: &str, n| format!("{name} {}", notchi_core::i18n::percent(n));
    assert_eq!((text(&app, 0), text(&app, 1)), (is("CPU", 9), is("RAM", 61)));
    // Quieto, la GPU empieza a despedirse.
    painted(&mut app, &w[0]);
    app.gpu.uses(app.n.hwnd);
    app.gpu.rests(app.n.hwnd);
    assert!(app.gpu.leaving());
    let wide = app.n.island.current().w;
    for cpu in [100, 9, 55, 100] {
        app.on_event(photo(cpu));
        app.on_event(AppEvent::Resources);
        app.frame(None);
        assert_eq!(text(&app, 0), is("CPU", cpu as u8));
        assert_eq!(app.n.island.current().w, wide, "el notch no baila");
        assert!(!app.n.last_motion && !app.n.clock.is_active(), "un frame suelto, no un reloj");
        assert!(app.gpu.leaving(), "el plazo para soltar la GPU no se toca (A182)");
    }
}

#[test]
fn a_figure_that_does_not_change_stays_while_it_is_measured() {
    let (mut app, w) = with_pieces(1, Kind::Cpu, Kind::Memory);
    let clock = Later;
    app.on_event(photo(9));
    painted(&mut app, &w[0]);
    let nine = format!("CPU {}", notchi_core::i18n::percent(9));
    assert_eq!(figure(&app, Kind::Cpu), nine);
    // Tres minutos de lecturas iguales: el muestreador no avisa de ninguna, y el
    // notch se pinta por otra cosa.
    for i in 1..=9 {
        clock.pass(20.0);
        app.on_event(photo(9));
        app.frame(None);
        assert_eq!(figure(&app, Kind::Cpu), nine, "a los {} s", i * 20);
    }
    // Si de verdad deja de leer, caduca; y si vuelve, vuelve.
    clock.pass(80.0);
    app.frame(None);
    assert_eq!(figure(&app, Kind::Cpu), nine);
    clock.pass(20.0);
    app.frame(None);
    assert_eq!(figure(&app, Kind::Cpu), "CPU —");
    app.on_event(photo(9));
    app.on_event(AppEvent::Resources);
    assert_eq!(figure(&app, Kind::Cpu), nine);
}

#[test]
fn the_seconds_on_the_closed_notch_let_the_gpu_go() {
    // La otra mitad de A182: un frame por segundo tampoco toca el plazo.
    let (mut app, w) = app(1);
    app.st.settings.closed.center = Piece::TimeSeconds;
    assert!(!painted(&mut app, &w[0]), "y no mide nada");
    assert!(app.n.view.closed_seen.contains(&Piece::TimeSeconds));
    app.gpu.uses(app.n.hwnd);
    app.gpu.rests(app.n.hwnd);
    for _ in 0..3 {
        app.frame(None);
        assert!(!app.n.last_motion && app.gpu.leaving());
    }
}

#[test]
fn it_measures_only_while_the_page_is_in_sight() {
    let (mut app, w) = with_page(1);
    assert!(!measures(&mut app) && app.resources.notice.is_none(), "encendida y cerrada");
    open(&mut app, &w[0]);
    assert!(measures(&mut app));
    app.n.planner_open = true;
    assert!(!measures(&mut app) && app.resources.notice.is_none(), "con el planificador encima");
    app.n.planner_open = false;
    assert!(measures(&mut app));
    for (event, runs) in [(WTS_SESSION_LOCK, false), (WTS_SESSION_UNLOCK, true)] {
        app.handle_helper(WM_WTSSESSION_CHANGE, WPARAM(event), LPARAM(1), &mut Vec::new());
        // Sin esperar a otro frame: bloqueada no se pinta ninguno.
        assert!(app.any_open() && app.resources.sampler.running() == runs, "sesión {event}");
    }
    app.set_page(PageKind::Music);
    assert!(!measures(&mut app), "en otra página");
    app.set_page(PageKind::Resources);
    assert!(measures(&mut app));
    app.collapse();
    assert!(!app.resources.sampler.running() && app.resources.notice.is_none(), "al cerrar");
}

#[test]
fn a_full_screen_app_stops_it() {
    let (mut app, w) = with_page(1);
    open(&mut app, &w[0]);
    assert!(measures(&mut app));
    app.n.fullscreen = true;
    app.hide_notch();
    assert!(!app.resources.sampler.running() && app.resources.notice.is_none());
    // Con "Seguir midiendo" también para, y sigue al volver.
    app.st.settings.resources.keep_measuring = true;
    assert!(!measures(&mut app));
    app.n.fullscreen = false;
    assert!(measures(&mut app));
    app.n.fullscreen = true;
    app.hide_notch();
    assert!(!app.resources.sampler.running(), "sin esperar a otro frame");
}

#[test]
fn several_notches_share_one_thread() {
    let (mut app, w) = with_page(3);
    app.st.settings.resources.keep_measuring = true;
    assert!(measures(&mut app));
    open(&mut app, &w[1]);
    assert!(measures(&mut app));
    app.for_each_notch(&mut |app| app.watch_resources());
    assert_eq!(app.resources.sampler.threads(), 1);
}

#[test]
fn the_screen_going_off_stops_it() {
    let (mut app, w) = with_page(1);
    open(&mut app, &w[0]);
    assert!(measures(&mut app));
    let screen = |app: &mut App, on: bool| {
        app.handle_helper(WM_POWERBROADCAST, WPARAM(SCREEN_MARK), LPARAM(on as isize), &mut Vec::new());
        app.resources.sampler.running()
    };
    assert!(
        screen(&mut app, false),
        "lo primero que dice, con la página recién abierta, no cuenta"
    );
    assert!(!screen(&mut app, false));
    assert!(app.resources.notice.is_some(), "el aviso sigue, para saber cuándo vuelve");
    assert!(!measures(&mut app));
    assert!(screen(&mut app, true));
    // Cerrada con la pantalla apagada no queda nada, y al volver a abrir mide.
    assert!(!screen(&mut app, false));
    app.collapse();
    assert!(app.resources.notice.is_none());
    open(&mut app, &w[0]);
    assert!(measures(&mut app));
}

#[test]
fn a_dark_screen_is_remembered_while_something_covers_the_piece() {
    let (mut app, w) = with_pieces(1, Kind::Cpu, Kind::Memory);
    assert!(painted(&mut app, &w[0]));
    app.screen_changed(true);
    app.screen_changed(false);
    assert!(!app.resources.sampler.running());
    let cover = |app: &mut App, on: bool| {
        app.st.mascot = on.then(|| Mascot::new(clock::mono(), 1, 60.0));
        painted(app, &w[0])
    };
    for _ in 0..2 {
        // Algo la tapa y se va: el aviso se pone otra vez, y Windows repite que
        // la pantalla está apagada.
        assert!(!cover(&mut app, true) && app.resources.notice.is_none());
        assert!(
            !cover(&mut app, false) && app.resources.notice.is_some(),
            "sin medir mientras tanto"
        );
        app.screen_changed(false);
        assert!(!app.resources.sampler.running(), "nadie la ve en toda la noche");
    }
    app.screen_changed(true);
    assert!(app.resources.sampler.running());
    // Y si se encendió mientras estaba tapada, lo dice al ponerlo.
    app.screen_changed(false);
    cover(&mut app, true);
    cover(&mut app, false);
    app.screen_changed(true);
    assert!(app.resources.sampler.running());
}

#[test]
fn keep_measuring_goes_on_with_the_page_closed() {
    let (mut app, _w) = with_page(1);
    app.st.settings.resources.keep_measuring = true;
    assert!(measures(&mut app));
    app.screen_changed(false);
    assert!(
        !app.resources.sampler.running(),
        "cerrada, lo primero que dice la pantalla sí cuenta"
    );
    app.screen_changed(true);
    assert!(app.resources.sampler.running());
    app.st.settings.pages.resources = false;
    assert!(!measures(&mut app) && app.resources.notice.is_none());
}

#[test]
fn on_battery_keep_measuring_stops_unless_told_not_to() {
    let (mut app, w) = with_page(1);
    app.st.settings.resources.keep_measuring = true;
    assert!(measures(&mut app));
    let plug = |app: &mut App, on: bool| {
        let mut p = app.st.power;
        (p.has_battery, p.ac_online) = (true, on);
        app.on_event(AppEvent::Power(p));
        // Sin esperar a un frame: con el notch cerrado puede no haber otro.
        app.resources.sampler.running()
    };
    assert!(!plug(&mut app, false) && app.resources.notice.is_none());
    // La página se abre a mano: con batería se mide igual, mientras se ve.
    open(&mut app, &w[0]);
    assert!(measures(&mut app));
    app.collapse();
    assert!(!app.resources.sampler.running());
    assert!(plug(&mut app, true), "enchufado, sigue");
    app.st.settings.battery_saver.resources = false;
    assert!(plug(&mut app, false), "si el usuario lo quiere así, también con batería");
}

#[test]
fn changing_the_settings_does_not_watch_the_full_screen_of_this_pc() {
    // Con el vigilante de verdad, el segundo cambio escondía el notch si en el
    // PC había algo a pantalla completa, y dejaba de medir.
    let (mut app, w) = with_page(1);
    open(&mut app, &w[0]);
    choose(&mut app, View::Bars);
    choose(&mut app, View::Graphs);
    assert!(app.st.settings.hide_fullscreen && app.fullscreen_watch.is_none());
    assert!(measures(&mut app));
}

#[test]
fn a_photo_is_shown_and_forgotten_with_the_page() {
    let (mut app, w) = with_page(1);
    let photo = json!({ "cpu": 42, "memory": { "used": 6, "total": 10 }, "network": { "down": 0, "up": 0 } });
    app.on_event(AppEvent::SimResources(Photo::from_value(&photo)));
    assert!(app.st.resources.rows.is_empty(), "sin nadie mirando no se escribe nada");
    open(&mut app, &w[0]);
    assert!(!measures(&mut app), "con una foto, el hilo no arranca");
    let kinds: Vec<Kind> = app.st.resources.rows.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [Kind::Cpu, Kind::Memory, Kind::Network],
        "la gráfica, que no está, no ocupa sitio"
    );
    // Otra foto llega con su aviso, y la gráfica la apunta.
    app.on_event(AppEvent::SimResources(Photo::from_value(&photo)));
    app.on_event(AppEvent::Resources);
    assert_eq!(app.st.resources.rows[0].part, Some(42));
    assert_eq!(drawn(&app), [true, false, false], "solo la del primero");
    app.collapse();
    assert!(!app.st.resources.rows.is_empty(), "aún se está yendo");
    app.st.settings.pages.resources = false;
    app.watch_resources();
    assert!(app.st.resources.rows.is_empty() && app.st.resources.graphs.is_empty());
    let kept = app
        .resources
        .sampler
        .monitor(|m| Kind::ALL.iter().any(|k| !m.history(*k).is_empty()));
    assert!(!kept, "apagada no guarda nada");
}

#[test]
fn what_this_pc_has_is_looked_up_once_and_only_with_settings_open() {
    static LOOKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    fn look() -> Parts {
        LOOKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Parts::example()
    }
    let looks = || LOOKS.load(std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel();
    let (mut app, _w) = app(1);
    app.resources = Watch::new(EventSink::new(tx, crate::events::SendHwnd(0)));
    app.resources.look = look;
    assert!(app.resources.parts().gpus.is_empty() && looks() == 0, "cerrada, nada");
    let next = || rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
    app.settings_win = Some(hidden_window());
    for _ in 0..3 {
        app.want_resource_parts();
    }
    app.on_event(next());
    app.want_resource_parts();
    assert_eq!((app.resources.parts(), looks()), (Parts::example(), 1), "una vez");
    assert!(!app.resources.sampler.running() && app.resources.notice.is_none(), "sin medir nada");
    // Al cerrarla se olvida, también lo que llegue después.
    app.close_settings();
    assert_eq!(app.resources.parts(), Parts::default());
    app.settings_win = Some(hidden_window());
    app.want_resource_parts();
    app.close_settings();
    app.on_event(next());
    assert_eq!((app.resources.parts(), looks()), (Parts::default(), 2));
    assert!(!app.resources.asking, "se vuelve a mirar al abrirla otra vez");
}

#[test]
fn the_settings_window_only_asks_where_it_matters() {
    use notchi_core::settings_schema::Section;
    let mut win = hidden_window();
    for s in Section::ALL {
        win.show_section(s);
        assert_eq!(win.wants_parts(), matches!(s, Section::Resources | Section::Advanced), "{s:?}");
    }
}

#[test]
fn choosing_another_graphics_card_reaches_the_sampler() {
    let (mut app, w) = with_pieces(1, Kind::Space, Kind::Memory);
    app.on_event(AppEvent::SimResources(Photo::from_value(
        &json!({ "memory": { "used": 6, "total": 10 }, "space": { "used": 5, "total": 10 } }),
    )));
    painted(&mut app, &w[0]);
    let gone = |app: &App, k: Kind| {
        app.resources
            .sampler
            .monitor(|m| m.piece(k, Default::default(), now()).unwrap().text.contains('—'))
    };
    assert!(!gone(&app, Kind::Space) && !gone(&app, Kind::Memory));
    let mut new = app.st.settings.clone();
    new.resources.disk = "D".into();
    app.apply_settings(new);
    app.watch_resources();
    assert!(gone(&app, Kind::Space) && !gone(&app, Kind::Memory), "lo del otro disco se olvida");
}

#[test]
fn a_change_in_the_settings_is_seen_at_once() {
    let (mut app, w) = with_page(1);
    let photo = json!({ "cpu": 42, "memory": { "used": 6, "total": 10 } });
    app.on_event(AppEvent::SimResources(Photo::from_value(&photo)));
    open(&mut app, &w[0]);
    app.watch_resources();
    let mut new = app.st.settings.clone();
    new.resources.shift(1, -1);
    app.apply_settings(new);
    assert_eq!(app.st.resources.rows[0].kind, Kind::Memory, "sin esperar a otra lectura");
}

/// Elige la vista, como en Configuración.
fn choose(app: &mut App, view: View) {
    let mut new = app.st.settings.clone();
    new.resources.view = view.name().to_string();
    app.apply_settings(new);
}

/// De cuáles se guarda el último minuto.
/// Qué filas tienen puntos en su gráfica.
fn drawn(app: &App) -> Vec<bool> {
    app.st.resources.graphs.iter().map(|g| !g.dots.is_empty()).collect()
}

fn kept(app: &App) -> Vec<Kind> {
    let has = |m: &mut notchi_core::resources::Monitor| Kind::ALL.into_iter().filter(|k| !m.history(*k).is_empty()).collect();
    app.resources.sampler.monitor(has)
}

#[test]
fn a_view_without_graphs_keeps_no_history() {
    let (mut app, w) = with_page(1);
    let photo = json!({ "cpu": 42, "memory": { "used": 6, "total": 10 }, "network": { "down": 9, "up": 9 } });
    let read = |app: &mut App| {
        app.on_event(AppEvent::SimResources(Photo::from_value(&photo)));
        app.on_event(AppEvent::Resources);
    };
    read(&mut app);
    open(&mut app, &w[0]);
    app.watch_resources();
    read(&mut app);
    assert_eq!(kept(&app), [Kind::Cpu], "Mixta, el primero");
    // Con la página abierta, y la lista y su orden siguen.
    choose(&mut app, View::Bars);
    assert!(kept(&app).is_empty() && drawn(&app) == [false; 3]);
    read(&mut app);
    assert!(kept(&app).is_empty() && app.st.resources.rows.len() == 3);
    // Gráficas apunta todas, y al volver a Mixta solo se queda la primera.
    choose(&mut app, View::Graphs);
    read(&mut app);
    assert_eq!(
        (kept(&app), drawn(&app)),
        (vec![Kind::Cpu, Kind::Memory, Kind::Network], vec![true; 3])
    );
    choose(&mut app, View::Mixed);
    assert_eq!((kept(&app), drawn(&app)), (vec![Kind::Cpu], vec![true, false, false]));
    choose(&mut app, View::Bars);
    // De vuelta, empieza de cero.
    choose(&mut app, View::Mixed);
    assert!(kept(&app).is_empty());
    read(&mut app);
    assert_eq!(kept(&app), [Kind::Cpu]);
    // Y con la página cerrada, igual: nada espera a que se abra otra vez.
    app.collapse();
    app.watch_resources();
    assert_eq!(kept(&app), [Kind::Cpu], "cerrar no la borra");
    choose(&mut app, View::Bars);
    assert!(kept(&app).is_empty());
}

#[test]
fn changing_the_view_leaves_nothing_running() {
    let (mut app, w) = with_page(1);
    open(&mut app, &w[0]);
    assert!(measures(&mut app));
    for view in View::ALL {
        choose(&mut app, view);
        assert!(measures(&mut app) && app.resources.sampler.threads() == 1, "{view:?}");
    }
    // "Seguir midiendo" es para tener llena la gráfica: sin gráfica no mide.
    choose(&mut app, View::Mixed);
    app.st.settings.resources.keep_measuring = true;
    app.collapse();
    assert!(measures(&mut app));
    choose(&mut app, View::Bars);
    assert!(!app.resources.sampler.running() && app.resources.notice.is_none());
}
