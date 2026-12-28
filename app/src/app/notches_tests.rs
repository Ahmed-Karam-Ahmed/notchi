use super::super::tests::Hidden;
use super::*;
use notchi_core::displays::{Displays, Show};
use windows::Win32::Foundation::BOOL;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};

pub(in crate::app) fn on(i: usize) -> Connected {
    Connected {
        id: format!("id{i}"),
        name: format!("D{i}"),
        primary: i == 0,
        ..Default::default()
    }
}

/// El asa de la segunda pantalla de mentira.
const SECOND: isize = 77;

thread_local! {
    /// Hay una segunda pantalla de mentira: el PC puede tener solo una.
    static WITH_SECOND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Con [`WITH_SECOND`], la principal de verdad y la de mentira.
pub(super) fn plug_the_second(all: &mut window::Displays) {
    if WITH_SECOND.get() {
        let Some(i) = all.on.iter().position(|d| d.primary) else { return };
        let (main, mut info) = (all.on[i].clone(), all.info[i]);
        info.handle = SECOND;
        *all = window::Displays {
            on: vec![main, on(1)],
            info: vec![all.info[i], info],
        };
    }
}

/// Una app sin arrancar, con `count` notches en ventanas que no se enseñan; el
/// primero, en la principal, es el de `App::front`.
pub(in crate::app) fn app(count: usize) -> (App, Vec<Hidden>) {
    let windows: Vec<Hidden> = (0..=count).map(|_| Hidden::new()).collect();
    let (helper, island) = (windows[count].0, windows[0].0);
    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, SendHwnd::new(helper));
    let (s, store) = (Settings::default(), Store::default());
    let mut app = App::new(island, helper, sink, rx, s, store, false, false, false).expect("app");
    app.n.view.on = on(0).to_ref();
    app.n.primary = true;
    for (i, w) in windows[1..count].iter().enumerate() {
        let mut m = window::some_display().0;
        m.handle = i as isize + 2;
        let mut n = Notch::new(w.0, &app.gpu, (m, &on(i + 1)), &app.st, app.painted.scale).expect("notch");
        n.order = i + 1;
        app.others.push(n);
    }
    (app, windows)
}

pub(in crate::app) fn open(app: &mut App, w: &Hidden) {
    app.serving(w.0, &mut |app| app.expand());
}

pub(in crate::app) fn is_open(app: &App, w: &Hidden) -> bool {
    app.open_notch().is_some_and(|n| n.hwnd == w.0)
}

#[test]
fn serving_one_does_not_change_the_others() {
    let (mut app, w) = app(3);
    assert!(app.serve(w[2].0));
    assert_eq!(app.n.hwnd, w[2].0);
    app.n.hovering = true;
    app.n.view.page = PageKind::Todo;
    assert!(app.serve(w[1].0));
    assert!(!app.n.hovering && app.n.view.page != PageKind::Todo);
    // Una ventana que no es de ninguno no cambia a quién se atiende.
    assert!(!app.serve(HWND(5 as _)));
    assert_eq!(app.n.hwnd, w[1].0);
    let touched: Vec<HWND> = app.notches().filter(|n| n.hovering).map(|n| n.hwnd).collect();
    assert_eq!(touched, [w[2].0]);
    assert_eq!(app.notches().count(), 3);
}

#[test]
fn for_each_goes_back_to_the_one_it_was() {
    let (mut app, w) = app(3);
    app.serve(w[1].0);
    let mut seen = Vec::new();
    app.for_each_notch(&mut |app| seen.push(app.n.hwnd));
    assert_eq!(app.n.hwnd, w[1].0);
    assert_eq!(seen[0], w[1].0);
    assert!(seen.len() == 3 && w[..3].iter().all(|w| seen.contains(&w.0)), "cada uno, una vez");
    let mut one = None;
    app.serving(w[2].0, &mut |app| one = Some(app.n.hwnd));
    assert_eq!((one, app.n.hwnd), (Some(w[2].0), w[1].0));
}

#[test]
fn every_message_of_a_notch_starts_by_serving_it() {
    // El compilador no avisa si se atiende al que no es.
    let code = include_str!("../app.rs").replace("\r\n", "\n");
    let body = |name: &str| {
        let from = code.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("falta {name}"));
        let end = if name.ends_with("_wndproc") { "\n}\n" } else { "\n    }\n" };
        code[from..from + code[from..].find(end).unwrap()].to_string()
    };
    assert!(body("island_wndproc").contains("app.serve(hwnd).then("));
    for name in ["drag_enter", "drag_leave", "drop_in"] {
        assert!(body(name).contains("self.serve(on)"), "{name}");
    }
    assert!(body("frame_lost").contains("self.serving(hwnd,"));
    assert!(body("helper_wndproc").contains("app.serve(app.front())"));
    assert!(body("settings_wndproc").contains("app.serve(app.front())"));
}

#[test]
fn one_open_at_a_time() {
    let (mut app, w) = app(2);
    open(&mut app, &w[0]);
    assert!(is_open(&app, &w[0]));
    open(&mut app, &w[1]);
    assert!(is_open(&app, &w[1]));
    assert_eq!(app.notches().filter(|n| n.expanded).count(), 1);
    // La bandeja cierra el que esté abierto, sea cual sea.
    assert!(app.close_open() && !app.any_open() && !app.close_open());
}

#[test]
fn the_pointer_leaves_alone_a_notch_where_the_user_writes() {
    let (mut app, w) = app(2);
    open(&mut app, &w[0]);
    app.serve(w[1].0);
    assert!(app.may_open(Reach::Pointer), "sin nada empezado, basta pasar");
    app.serving(w[0].0, &mut |app| app.n.planner_open = true);
    assert!(!app.may_open(Reach::Pointer) && app.may_open(Reach::Click));
    // Tampoco un arrastre de archivos.
    assert!(!app.drag_enter(w[1].0, &["C:\\a.txt".into()]));
    assert!(is_open(&app, &w[0]));
    // Con un clic, el otro se cierra y lo escrito sigue ahí: es de todos.
    app.st.ui.todo.add_buf = "a medias".into();
    open(&mut app, &w[1]);
    assert!(is_open(&app, &w[1]) && app.notches().all(|n| !n.planner_open));
    assert_eq!(app.st.ui.todo.add_buf, "a medias");
}

#[test]
fn what_belongs_to_no_notch_goes_to_the_one_on_the_main_display() {
    let (mut app, w) = app(2);
    assert_eq!(app.front(), w[0].0);
    app.for_each_notch(&mut |app| app.n.primary = !app.n.primary);
    assert_eq!(app.front(), w[1].0);
    // Uno que se va a quitar, no.
    app.serving(w[1].0, &mut |app| app.n.order = SPARE);
    assert_eq!(app.front(), w[0].0);
}

#[test]
fn a_display_that_comes_back_in_time_places_its_notch_again() {
    let (mut app, w) = app(2);
    app.serve(w[1].0);
    app.layout_surface();
    let (m, placed) = (app.n.monitor, app.n.surface);
    app.go_away();
    assert!(app.n.hidden());
    // Un frame que ya estaba pedido, con el notch escondido.
    app.layout_surface();
    app.put_on(m, &on(1), 1);
    assert!(!app.n.hidden() && app.n.surface != placed);
    app.layout_surface();
    assert!(app.n.surface == placed && app.n.mask.is_none());
}

#[test]
fn a_new_notch_is_born_out_of_the_captures() {
    window::register_quiet_classes();
    let (mut app, _w) = app(1);
    let born = |app: &mut App, order: usize| {
        app.add_notch(window::some_display().0, &on(order), order);
        let made = app.others.last().expect("notch").hwnd;
        let mut affinity = 0u32;
        unsafe { GetWindowDisplayAffinity(made, &mut affinity) }.unwrap();
        affinity
    };
    assert_eq!(born(&mut app, 1), WDA_NONE.0);
    app.st.settings.hide_in_capture = true;
    assert_eq!(born(&mut app, 2), WDA_EXCLUDEFROMCAPTURE.0);
    for n in std::mem::take(&mut app.others) {
        run_deferred(Deferred::Gone(n));
    }
}

#[test]
fn a_removed_notch_leaves_nothing_behind() {
    let (mut app, w) = app(3);
    app.gpu.uses(w[1].0);
    open(&mut app, &w[1]);
    app.remove_notch(w[1].0);
    assert_eq!(app.notches().count(), 2);
    assert!(!app.any_open());
    // Nadie más usaba la GPU: empieza su adiós.
    assert!(app.gpu.leaving());
    // La ventana se destruye al soltar la app.
    assert!(matches!(&app.pending_deferred[..], [Deferred::Gone(n)] if n.hwnd == w[1].0 && !n.expanded));
    // Lo que llegue para él se ignora.
    assert!(!app.serve(w[1].0));
    app.frame_lost(w[1].0);
}

#[test]
fn a_notch_without_its_visual_window_leaves_only_its_part_of_the_gpu() {
    let (mut app, w) = app(2);
    let _ = app.gpu.device();
    app.gpu.uses(w[0].0);
    app.gpu.uses(w[1].0);
    let leave = |app: &mut App, w: &Hidden| {
        app.serving(w.0, &mut |app| {
            app.n.gfx.lose_visual();
            app.leave_unused_gpu();
        });
    };
    // El otro la sigue usando.
    leave(&mut app, &w[1]);
    assert!(!app.gpu.leaving());
    // Cuando el último se queda sin la suya, empieza el adiós.
    leave(&mut app, &w[0]);
    assert!(app.gpu.leaving());
}

#[test]
fn the_clock_of_the_closed_ones_is_for_whoever_needs_it() {
    let (mut app, w) = app(2);
    app.schedule_closed_tick();
    assert!(app.closed_due.is_none());
    // Solo el que no se atiende enseña los segundos.
    app.serving(w[1].0, &mut |app| app.n.view.closed_seen[0] = closed_layout::Piece::TimeSeconds);
    app.schedule_closed_tick();
    assert!(app.closed_due.is_some());
    // Escondido, no despierta a nadie.
    app.serving(w[1].0, &mut |app| app.n.fullscreen = true);
    app.schedule_closed_tick();
    assert!(app.closed_due.is_none());
}

#[test]
fn without_displays_nothing_is_removed() {
    let (mut app, _w) = app(2);
    app.sim_displays = Some(vec!["una que no hay".into()]);
    let plan = app.place_notches();
    assert!(plan.create.is_empty() && plan.destroy.is_empty() && plan.want.is_empty());
    assert!(app.notches().count() == 2 && app.notches().all(|n| !n.away));
}

#[test]
fn the_last_notch_moves_instead_of_going() {
    // El de una pantalla que ya no está, y es el único: se muda, como hoy.
    let (mut app, w) = app(1);
    let real = window::displays().on;
    let Some(main) = real.iter().find(|d| d.primary) else { return };
    let plan = app.place_notches();
    assert!(plan.create.is_empty() && plan.destroy.is_empty());
    assert_eq!((app.n.hwnd, &app.n.view.on.id), (w[0].0, &main.id));
    assert!(app.front() == w[0].0 && app.n.primary && !app.n.away);
}

#[test]
fn a_second_notch_is_planned_only_when_asked() {
    let (mut app, _w) = app(1);
    app.place_notches();
    let real = window::displays().on.len();
    app.st.settings.displays.show = Show::All;
    let plan = app.place_notches();
    assert_eq!(plan.create.len(), real.saturating_sub(1));
    assert!(plan.destroy.is_empty());
    // De vuelta a una sola, no hay nada pendiente.
    app.st.settings.displays.show = Show::Main;
    let plan = app.place_notches();
    assert!(plan.create.is_empty() && plan.destroy.is_empty());
}

/// Las ventanas de este hilo, en orden: las de los notches y las de la prueba.
fn windows_now() -> Vec<isize> {
    unsafe extern "system" fn each(w: HWND, out: LPARAM) -> BOOL {
        (*(out.0 as *mut Vec<isize>)).push(w.0 as isize);
        true.into()
    }
    let mut out: Vec<isize> = Vec::new();
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_unstable();
    out
}

/// Si `id` estaba puesto. Lo quita.
fn was_armed(app: &App, id: usize) -> bool {
    unsafe { KillTimer(app.timer_window(id), id) }.is_ok()
}

/// Suelta lo que espera a que nadie use la app, como el bucle de mensajes.
fn let_go(app: &mut App) {
    std::mem::take(&mut app.pending_deferred).into_iter().for_each(run_deferred);
}

/// Con la opción apagada, que es lo de serie, dos pantallas conectadas no
/// cambian nada: un notch, y ni una ventana ni un temporizador de más (D355).
/// El hilo de cada notch es el de su reloj, que nace con él.
#[test]
fn with_the_option_off_a_second_display_changes_nothing() {
    use services::fullscreen::fake::watched;
    window::register_quiet_classes();
    let (mut app, w) = app(1);
    app.refresh_displays();
    let (alone, seen) = (windows_now(), watched());
    for off in [Displays::default(), one_on_the_main(), {
        // Una lista escrita a mano que no se usa, y los avisos en todas.
        let chosen = vec![window::displays().on[0].to_ref(), on(1).to_ref()];
        Displays {
            chosen,
            alerts: AlertsOn::All,
            ..Displays::default()
        }
    }] {
        assert!(!off.several());
        app.st.settings.displays = off;
        WITH_SECOND.set(true);
        app.refresh_displays();
        assert!(!was_armed(&app, TIMER_DISPLAYS), "nada que crear ni quitar");
        app.settle_displays();
        assert!(
            app.others.is_empty() && app.others.capacity() == 0,
            "la lista de los demás, sin estrenar"
        );
        assert_eq!((app.n.hwnd, app.n.order, app.n.away), (w[0].0, 0, false));
        assert_eq!((windows_now(), watched()), (alone.clone(), seen.clone()));
        assert!(app.closed_due.is_none() && app.pending_deferred.is_empty());
        WITH_SECOND.set(false);
    }
}

fn one_on_the_main() -> Displays {
    let mut d = Displays::default();
    let real = window::displays().on;
    d.only(real.iter().find(|d| d.primary).unwrap_or(&real[0]).to_ref());
    d
}

/// La fila de Configuración, en marcha: encenderla saca el segundo notch y
/// apagarla lo quita, sin reiniciar y sin dejar nada, las veces que sea.
#[test]
fn the_option_adds_and_removes_the_second_notch_at_once() {
    use services::fullscreen::fake::watched;
    window::register_quiet_classes();
    let (mut app, w) = app(1);
    // Sin el vigilante de verdad: pondría ganchos en el PC.
    app.st.settings.hide_fullscreen = false;
    WITH_SECOND.set(true);
    app.refresh_displays();
    let (before, alone, seen) = (app.st.settings.clone(), windows_now(), watched());
    for round in 0..3 {
        let turn = |app: &mut App, on: bool| {
            let mut new = app.st.settings.clone();
            let plugged = app.displays().on;
            new.displays.set_several(on, &plugged);
            app.apply_settings(new);
            assert!(was_armed(app, TIMER_DISPLAYS), "vuelta {round}: se crea o se quita");
            app.settle_displays();
            let_go(app);
        };
        turn(&mut app, true);
        assert_eq!(app.notches().count(), 2, "vuelta {round}");
        assert_eq!(watched().len(), 2);
        assert!(windows_now().len() > alone.len());
        // Lo que tuviera a medias el segundo se cierra con él.
        let second = app.others[0].hwnd;
        app.serving(second, &mut |app| app.expand());
        assert!(app.any_open());
        turn(&mut app, false);
        assert_eq!((app.notches().count(), app.n.hwnd), (1, w[0].0), "vuelta {round}");
        assert!(!app.any_open() && app.pending_deferred.is_empty());
        assert_eq!((windows_now(), watched()), (alone.clone(), seen.clone()), "vuelta {round}");
        assert!(!was_armed(&app, TIMER_DISPLAYS));
        assert_eq!(app.st.settings, before, "los ajustes, como estaban");
    }
}

/// "Mostrar en" de Escritorios (D362) solo cuenta con la opción encendida (D355):
/// con ella se cumple en el segundo notch desde que nace, y al apagarla el que
/// queda enseña la página, se hubiera elegido lo que se hubiera elegido.
#[test]
fn where_the_desktops_show_follows_the_option() {
    window::register_quiet_classes();
    let (mut app, _w) = app(1);
    app.st.settings.hide_fullscreen = false;
    app.st.settings.pages.desktops = true;
    WITH_SECOND.set(true);
    app.refresh_displays();
    let plugged = app.displays().on;
    let here = plugged.iter().position(|d| d.id == app.n.view.on.id).unwrap();
    let other = plugged[1 - here].to_ref();
    let turn = |app: &mut App, on: bool| {
        let mut new = app.st.settings.clone();
        new.displays.set_several(on, &plugged);
        app.apply_settings(new);
        app.settle_displays();
        let_go(app);
    };
    // Con la otra sola elegida, y también con la principal.
    for (show, chosen) in [(Show::Chosen, vec![other]), (Show::Main, vec![])] {
        app.st.settings.desktops.show = show;
        app.st.settings.desktops.chosen = chosen;
        app.place_desktops();
        assert!(app.n.view.without.is_none(), "{show:?}: con un notch, siempre");
        turn(&mut app, true);
        assert_eq!(app.notches().count(), 2);
        let has: Vec<bool> = app.in_order().iter().map(|n| n.view.without.is_none()).collect();
        assert_eq!(has.iter().filter(|h| **h).count(), 1, "{show:?}: {has:?}");
        if show == Show::Chosen {
            assert!(app.n.view.without.is_some(), "en este no");
        }
        turn(&mut app, false);
        assert!(
            app.notches().count() == 1 && app.n.view.without.is_none(),
            "{show:?}: vuelve a salir"
        );
    }
}

#[test]
fn the_watcher_knows_every_display_with_a_notch() {
    use services::fullscreen::fake::{watched, COVERED};
    window::register_quiet_classes();
    let (mut app, _w) = app(1);
    app.place_notches();
    let first = app.n.monitor.handle;
    assert_eq!(watched(), [first]);
    let mut both = vec![first, SECOND];
    both.sort_unstable();
    WITH_SECOND.set(true);
    // Uno que nace en una pantalla tapada sale escondido.
    COVERED.set(both.clone());
    app.place_notches();
    assert!(app.n.fullscreen);
    app.st.settings.displays.show = Show::All;
    app.settle_displays();
    assert_eq!(watched(), both);
    assert!(app.notches().count() == 2 && app.notches().all(|n| n.fullscreen && !n.shown));
    COVERED.take();
    app.watch_displays();
    assert!(app.notches().all(|n| !n.fullscreen));
    app.st.settings.displays.show = Show::Main;
    app.settle_displays();
    assert_eq!(watched(), [first], "la que se quedó sin notch ya no se vigila");
    for d in std::mem::take(&mut app.pending_deferred) {
        run_deferred(d);
    }
}

#[test]
fn the_fixed_display_of_the_alerts_is_found_again() {
    let (mut app, _w) = app(1);
    let real = window::displays().on;
    let Some(main) = real.iter().find(|d| d.primary) else { return };
    let mut alerts_on = |id: &str, name: &str| {
        app.st.settings.displays.alerts_on = Some(DisplayRef {
            id: id.into(),
            name: name.into(),
        });
        app.place_notches();
        let kept = app.st.settings.displays.alerts_on.clone().unwrap().id;
        (app.alerts_display.clone(), kept)
    };
    assert_eq!(alerts_on("no está", "tampoco"), (None, "no está".into()));
    // Escrita a mano solo con su nombre: se apunta su id.
    assert_eq!(alerts_on("", &main.name), (Some(main.id.clone()), main.id.clone()));
}

#[test]
fn only_who_shows_it_is_asked_for_a_frame() {
    let (mut app, w) = app(3);
    let asked = |app: &mut App, what: &mut dyn FnMut(&mut App)| {
        app.notches().for_each(|n| n.clock.set_active(false));
        what(app);
        w[..3]
            .iter()
            .map(|w| app.notches().any(|n| n.hwnd == w.0 && n.clock.is_active()))
            .collect::<Vec<_>>()
    };
    assert_eq!(asked(&mut app, &mut |app| app.request_seen(Seen::All)), [true; 3]);
    assert_eq!(asked(&mut app, &mut |app| app.request_seen(Seen::Nobody)), [false; 3]);
    // Sin ninguno abierto, el de la principal o los que enseñan un aviso.
    assert_eq!(asked(&mut app, &mut |app| app.request_seen(Seen::Open)), [true, false, false]);
    app.serving(w[1].0, &mut |app| app.n.alert = true);
    assert_eq!(asked(&mut app, &mut |app| app.request_seen(Seen::Open)), [false, true, false]);
    app.serving(w[1].0, &mut |app| (app.n.alert, app.n.fullscreen) = (false, true));
    assert_eq!(asked(&mut app, &mut |app| app.request_seen(Seen::InSight)), [true, false, true]);
    app.serving(w[1].0, &mut |app| app.n.fullscreen = false);
    open(&mut app, &w[2]);
    assert_eq!(asked(&mut app, &mut |app| app.request_seen(Seen::Open)), [false, false, true]);
    // El agua que apunta una regla se ve en todos.
    let water = notchi_core::counter::WATER;
    assert_eq!(asked(&mut app, &mut |app| app.count(water, 250)), [true; 3]);
}

/// Pintar un notch no despierta el reloj de los demás: con la mascota en los
/// dos, cada frame de uno daría otro del otro, sin parar (A150).
#[test]
fn painting_one_does_not_ask_the_others() {
    let (mut app, w) = app(2);
    let painted = |app: &mut App, one: &Hidden, other: &Hidden| {
        app.notches().for_each(|n| n.clock.set_active(false));
        app.serving(one.0, &mut |app| app.frame(None));
        app.notches().find(|n| n.hwnd == other.0).unwrap().clock.is_active()
    };
    for mascot in [false, true] {
        app.st.mascot = mascot.then(|| Mascot::new(clock::mono() - 5.0, 1, SLEEP_AFTER_S));
        for _ in 0..3 {
            assert!(!painted(&mut app, &w[0], &w[1]), "el primero al segundo, mascota: {mascot}");
            assert!(!painted(&mut app, &w[1], &w[0]), "el segundo al primero, mascota: {mascot}");
        }
    }
}

#[test]
fn the_first_is_the_main_one_and_serving_moves_only_the_box() {
    assert_eq!(first_of(&[1, 0], &[on(0), on(1)]), 0, "la principal, aunque se eligiera después");
    assert_eq!(first_of(&[2, 1], &[on(0), on(1), on(2)]), 2);
    // `serve_in` cambia las cajas, no lo que hay dentro.
    let (mut n, mut others) = (Box::new(1), vec![Box::new(2), Box::new(3)]);
    let at: *const i32 = &*others[1];
    assert!(serve_in(&mut n, &mut others, |x| *x == 3));
    assert!(std::ptr::eq(at, &*n) && *others[1] == 1);
    assert!(!serve_in(&mut n, &mut others, |x| *x == 9) && *n == 3);
}
