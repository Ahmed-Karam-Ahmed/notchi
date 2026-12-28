//! La página Escritorios en la app (D360 a D365): en qué notches sale, cuándo se
//! miran los escritorios de Windows y qué hace un clic. La lectura es de
//! `services::desktops`; el dibujo, de `pages::desktops`; pedírselo a Windows, de
//! `shell`; y cada paso lo decide `core::desktops`.

use super::*;
use crate::pages::desktops as page;
use crate::services::desktops::DesktopsService;
use notchi_core::desktops::{open_on, page_on, Board, Click, DesktopId, Go, Miss, Next, Notch as Spot, Trip};
use notchi_core::displays::Show;
use std::sync::Arc;

/// Lo que se queda a la vista el aviso de que algo no salió.
const FAILED_S: f64 = 3.0;

/// Lo que hay en marcha mientras la página se ve: fuera de ella, nada.
#[derive(Default)]
pub(super) struct Watch {
    seen: bool,
    service: Option<DesktopsService>,
    /// Solo en pruebas: esto en lugar de los de verdad.
    sim: Option<Arc<Board>>,
    /// El cambio de escritorio que pidió un clic, hasta que acaba.
    trip: Option<Trip>,
    /// El último escritorio actual que se vio, también con el notch ya cerrado.
    last: Option<DesktopId>,
}

fn shows_desktops(m: &Mode) -> bool {
    matches!(m, Mode::Open(PageKind::Desktops))
}

impl App {
    /// Los notches en el orden de sus pantallas y, de cada uno, lo que hace falta
    /// para saber si la página sale en él.
    fn desktop_spots(&self) -> (Vec<HWND>, Vec<Spot>) {
        let all = self.in_order();
        // Las elegidas solo cuentan con "Las que yo elija", pero son tan pocas que
        // no se mira antes.
        let on: Vec<_> = all.iter().map(|n| &n.view.on).collect();
        let chosen = self.st.settings.desktops.chosen_among(&on);
        let spot = |(n, chosen): (&&Notch, bool)| Spot {
            primary: n.primary,
            chosen,
            covered: n.hidden(),
        };
        let spots = all.iter().zip(chosen).map(spot).collect();
        (all.iter().map(|n| n.hwnd).collect(), spots)
    }

    /// Decide en qué notches no sale la página ("Mostrar en"), y saca de ella al
    /// que estuviera. Al abrir uno, al cambiar los ajustes y al cambiar los
    /// notches o la principal; con un solo notch, o en todos, no mira nada. Si es
    /// la única página encendida sale en todos: sin ella no habría qué enseñar.
    pub(super) fn place_desktops(&mut self) {
        let s = &self.st.settings;
        let show = s.desktops.show;
        let mut without: Vec<HWND> = Vec::new();
        if s.pages.desktops && show != Show::All && !self.others.is_empty() && !pages::enabled_pages(s, Some(PageKind::Desktops)).is_empty()
        {
            let spots;
            (without, spots) = self.desktop_spots();
            let mut i = 0..;
            without.retain(|_| i.next().is_some_and(|i| !page_on(show, &spots, i)));
        }
        self.for_each_notch(&mut |app| {
            let hidden = without.contains(&app.n.hwnd).then_some(PageKind::Desktops);
            app.n.view.without = hidden;
            if hidden == Some(app.n.view.page) {
                // Sin `set_page`: la última página es de todos los notches, y en
                // los demás sigue siendo esa.
                let to = pages::next_enabled_page(PageKind::Desktops, &app.st.settings, hidden);
                app.n.view.page = to;
                pdebug!("page: {}", to.key());
                app.request_frame();
            }
        });
    }

    /// Qué notch abre la página `i`: este o, si la de escritorios no sale en él,
    /// el primero a la vista que la tenga.
    pub(super) fn notch_for_page(&mut self, i: usize) -> HWND {
        let here = self.n.hwnd;
        if PageKind::ALL.get(i) != Some(&PageKind::Desktops) {
            return here;
        }
        self.place_desktops();
        if self.n.view.without.is_none() && !self.n.hidden() {
            return here;
        }
        let (all, spots) = self.desktop_spots();
        let this = all.iter().position(|h| *h == here);
        open_on(this, self.st.settings.desktops.show, &spots).map_or(here, |i| all[i])
    }

    /// Arranca el hilo cuando la página empieza a verse y lo suelta cuando deja
    /// de verse; la foto se olvida al terminar de irse la página. Con cada frame,
    /// que no despierta nada: si no cambió, son dos comparaciones.
    pub(super) fn watch_desktops(&mut self) {
        let sees = |n: &Notch| !n.planner_open && !n.hidden() && n.view.page == PageKind::Desktops;
        // Un viaje que ya empezó acaba aunque se cierre el notch: dura poco.
        let seen = !self.locked && (self.desktops.trip.is_some() || self.open_notch().is_some_and(sees));
        if seen != self.desktops.seen {
            self.desktops.seen = seen;
            self.start_desktops();
        }
        if !seen && self.st.desktops.is_some() {
            let drawn = |n: &Notch| !n.hidden() && (shows_desktops(&n.mode) || n.outgoing.as_ref().is_some_and(|o| shows_desktops(&o.0)));
            if !self.notches().any(drawn) {
                page::set(&mut self.st, None);
            }
        }
    }

    /// Lo que toca según se vea o no; con una foto de prueba no se lee nada.
    fn start_desktops(&mut self) {
        // Primero se suelta el de antes: nunca hay dos.
        self.desktops.service = None;
        if !self.desktops.seen {
            self.desktops.trip = None;
            return;
        }
        match self.desktops.sim.clone() {
            Some(b) => self.show_desktops(b),
            None => self.desktops.service = DesktopsService::start(self.sink.clone()),
        }
    }

    /// Una foto del hilo. Las que ya venían cuando se soltó no cuentan.
    pub(super) fn desktops_news(&mut self, b: Arc<Board>) {
        if self.desktops.service.is_some() {
            self.show_desktops(b);
        }
    }

    pub(super) fn simulate_desktops(&mut self, b: Option<Arc<Board>>) {
        self.desktops.sim = b;
        self.start_desktops();
    }

    /// Pone la foto y pide los iconos que falten; se sueltan con la GPU, como las
    /// miniaturas del Estante.
    fn show_desktops(&mut self, b: Arc<Board>) {
        // Cambió, tarde o por otro camino: aquí se puede.
        if let Some(now) = b.current.map(|i| b.desktops[i].id) {
            if self.desktops.last.replace(now).is_some_and(|was| was != now) {
                self.st.ui.desktops.failed = None;
                self.st.desktop_means.worked();
            }
        }
        page::set(&mut self.st, Some(b));
        let scale = self.open_notch().unwrap_or(&self.n).gfx.scale();
        for app in page::icons_wanted(&self.st) {
            self.st.app_icons.insert(app.clone(), None);
            shelf_worker::request_thumb(app, page::icon_px(scale), true, self.sink.clone());
        }
        self.follow_trip();
        self.request_seen(Seen::Open);
    }

    /// Un clic en la página: la única puerta por la que se cambia de escritorio.
    /// Mientras dura un viaje, los demás no cuentan; ni con "No se pudo cambiar" a
    /// la vista, que el último paso aún puede llegar tarde y serían dos.
    pub(super) fn go_to_desktop(&mut self, click: Click) {
        let busy = self.desktops.trip.is_some() || self.st.ui.desktops.failed == Some(Miss::Desktop);
        let Some(b) = self.st.desktops.clone().filter(|_| !busy) else {
            return;
        };
        let (go, trip) = b.start(click, self.st.desktop_means, clock::mono());
        self.st.ui.desktops.failed = None;
        self.disarm(TIMER_DESKTOPS);
        self.desktops.trip = trip;
        if let Err(miss) = self.go(go) {
            return self.end_trip(Some(miss));
        }
        if let (Some(s), true) = (&self.desktops.service, self.desktops.trip.is_some()) {
            s.travel(true);
        }
        self.follow_trip();
    }

    /// Se lo pide a Windows, o dice qué no salió.
    fn go(&self, go: Go) -> std::result::Result<(), Miss> {
        // Con los escritorios de prueba no se toca nada de verdad.
        if self.desktops.sim.is_some() {
            pinfo!(
                "desktops: {} (simulated)",
                if matches!(go, Go::Step(_)) { "step" } else { "window" }
            );
            return Ok(());
        }
        let (done, miss) = match go {
            Go::Stay => return Ok(()),
            Go::Front { hwnd, pid } => (crate::shell::show_window(hwnd, pid), Miss::Window),
            Go::Step(side) => (crate::shell::step_desktop(side), Miss::Desktop),
        };
        done.then_some(()).ok_or(miss)
    }

    /// Con cada foto y al vencer el plazo: el paso siguiente, o el final.
    fn follow_trip(&mut self) {
        while let (Some(trip), Some(b)) = (&mut self.desktops.trip, &self.st.desktops) {
            let now = clock::mono();
            match trip.check(b, now) {
                Next::Wait => {
                    let ms = ((trip.due() - now) * 1000.0).ceil().max(1.0) as u32;
                    return self.arm(TIMER_DESKTOPS, ms);
                }
                Next::Do(go) => {
                    self.st.desktop_means.worked();
                    if let Err(miss) = self.go(go) {
                        return self.end_trip(Some(miss));
                    }
                }
                Next::Done => {
                    self.st.desktop_means.worked();
                    return self.end_trip(None);
                }
                Next::Failed => return self.end_trip(Some(Miss::Desktop)),
                Next::Ignored => {
                    self.st.desktop_means.ignored();
                    return self.end_trip(Some(Miss::Desktop));
                }
            }
        }
    }

    fn end_trip(&mut self, miss: Option<Miss>) {
        self.desktops.trip = None;
        if let Some(s) = &self.desktops.service {
            s.travel(false);
        }
        self.disarm(TIMER_DESKTOPS);
        match miss {
            None => pinfo!("desktops: switched"),
            Some(Miss::Desktop) => pinfo!("desktops: not switched"),
            Some(Miss::Window) => pinfo!("desktops: window not shown"),
        }
        self.st.ui.desktops.failed = miss;
        if miss.is_some() {
            self.arm(TIMER_DESKTOPS, (FAILED_S * 1000.0) as u32);
        }
        // Si la página ya no se ve, hasta aquí llegó la lectura.
        self.watch_desktops();
        self.request_seen(Seen::Open);
    }

    /// `TIMER_DESKTOPS`: el paso no se confirmó, o el aviso ya se leyó.
    pub(super) fn desktops_due(&mut self) {
        self.st.ui.desktops.failed = None;
        self.follow_trip();
    }
}

#[cfg(test)]
mod tests {
    use super::super::notches::tests::{app, on, open};
    use super::*;
    use crate::pages::desktops::sample;
    use crate::shell::fake;
    use notchi_core::desktops::{Key, CONFIRM_S};
    use notchi_core::i18n::{scoped, Lang};
    use notchi_core::settings::PageToggles;

    /// Los notches donde no sale, por puesto.
    fn without(app: &App) -> Vec<usize> {
        let mut out: Vec<usize> = app.notches().filter(|n| n.view.without.is_some()).map(|n| n.order).collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn the_page_is_only_where_it_was_asked() {
        let (mut app, w) = app(3);
        app.st.settings.pages.desktops = true;
        app.place_desktops();
        assert_eq!(without(&app), [0; 0], "de serie, en todos");
        app.for_each_notch(&mut |app| app.n.view.page = PageKind::Desktops);
        app.st.store.last_page = "desktops".into();
        app.st.settings.desktops.show = Show::Main;
        app.place_desktops();
        assert_eq!(without(&app), [1, 2]);
        let pages: Vec<PageKind> = app.notches().map(|n| n.view.page).collect();
        assert_eq!(pages, [PageKind::Desktops, PageKind::Music, PageKind::Music]);
        assert_eq!(app.st.store.last_page, "desktops", "en la principal sigue siendo la última");
        // Un notch que cambia de principal cambia también de página.
        app.for_each_notch(&mut |app| app.n.primary = app.n.order == 2);
        app.place_desktops();
        assert_eq!(without(&app), [0, 1]);
        app.st.settings.desktops.show = Show::Chosen;
        app.st.settings.desktops.chosen = vec![on(1).to_ref()];
        app.place_desktops();
        assert_eq!(without(&app), [0, 2]);
        // Ninguna de las elegidas tiene notch: el de la principal.
        app.st.settings.desktops.chosen = vec![on(9).to_ref()];
        app.place_desktops();
        assert_eq!(without(&app), [0, 1]);
        // Es la única encendida: sale en todos, y no la música apagada.
        let was = app.st.settings.pages.clone();
        app.st.settings.pages = PageToggles {
            music: false,
            pomodoro: false,
            water: false,
            shelf: false,
            todo: false,
            devices: false,
            clipboard: false,
            ..was.clone()
        };
        app.for_each_notch(&mut |app| app.n.view.page = PageKind::Desktops);
        app.place_desktops();
        assert_eq!(without(&app), [0; 0]);
        assert!(app.notches().all(|n| n.view.page == PageKind::Desktops));
        app.st.settings.pages = was;
        // Apagada, o con un solo notch, no hay nada que quitar.
        app.st.settings.pages.desktops = false;
        app.place_desktops();
        assert_eq!(without(&app), [0; 0]);
        drop(w);
    }

    #[test]
    fn opening_one_looks_again_at_where_it_shows() {
        // Tapado el primero, la página pasa al siguiente a la vista; se mira al
        // abrir, no al taparse.
        let (mut app, w) = app(2);
        app.st.settings.pages.desktops = true;
        app.st.settings.desktops.show = Show::Main;
        app.for_each_notch(&mut |app| app.n.primary = false);
        app.place_desktops();
        assert_eq!(without(&app), [1]);
        app.serving(w[0].0, &mut |app| app.n.away = true);
        open(&mut app, &w[1]);
        assert_eq!(without(&app), [0]);
    }

    #[test]
    fn asking_for_the_page_opens_a_notch_that_has_it() {
        let (mut app, w) = app(2);
        app.st.settings.pages.desktops = true;
        app.st.settings.desktops.show = Show::Main;
        let i = PageKind::Desktops.index();
        app.serve(w[1].0);
        assert_eq!(app.notch_for_page(i), w[0].0);
        assert_eq!(app.notch_for_page(0), w[1].0, "las demás, donde se pidieron");
        // Ir a ella donde no sale no cambia nada.
        app.n.view.page = PageKind::Todo;
        app.go_to(i);
        assert_eq!(app.n.view.page, PageKind::Todo);
        assert!(app.run_action(Action::Page(i as u8), Source::Gesture, "test"));
        let open = app.open_notch().unwrap();
        assert_eq!((open.hwnd, open.view.page), (w[0].0, PageKind::Desktops));
        // Tapado el que la tiene, este no la enseña.
        app.close_open();
        app.serving(w[0].0, &mut |app| app.n.away = true);
        assert_eq!(app.notch_for_page(i), w[1].0);
    }

    #[test]
    fn nothing_runs_unless_the_page_is_in_sight() {
        let (mut app, w) = app(1);
        app.st.settings.pages.desktops = true;
        let running = |app: &App| app.desktops.service.is_some();
        app.n.view.page = PageKind::Desktops;
        app.watch_desktops();
        assert!(!running(&app), "cerrado");
        open(&mut app, &w[0]);
        app.watch_desktops();
        assert!(running(&app));
        app.n.planner_open = true;
        app.watch_desktops();
        assert!(!running(&app), "con el planificador encima");
        app.n.planner_open = false;
        app.watch_desktops();
        assert!(running(&app));
        // Bloquear la sesión lo para con el notch aún abierto; al desbloquear, sigue.
        for (event, runs) in [(WTS_SESSION_LOCK, false), (WTS_SESSION_UNLOCK, true)] {
            app.handle_helper(WM_WTSSESSION_CHANGE, WPARAM(event), LPARAM(1), &mut Vec::new());
            assert!(app.any_open() && running(&app) == runs, "sesión {event}");
        }
        app.set_page(PageKind::Music);
        app.watch_desktops();
        assert!(!running(&app), "en otra página");
        app.set_page(PageKind::Desktops);
        app.watch_desktops();
        app.collapse();
        assert!(!running(&app), "al cerrar, sin esperar a otro frame");
    }

    /// Tres escritorios, con la página abierta y "leyéndose" (sin hilo de verdad),
    /// y la app en el primero.
    fn on_the_page() -> (App, Vec<super::super::tests::Hidden>) {
        fake::SENT.take();
        let (mut app, w) = app(1);
        app.st.settings.pages.desktops = true;
        app.n.view.page = PageKind::Desktops;
        open(&mut app, &w[0]);
        app.desktops.seen = true;
        app.show_desktops(three(0));
        (app, w)
    }

    fn three(current: usize) -> Arc<Board> {
        sample(current, &[("Casa", &["a"]), ("", &[]), ("Estudio", &["b", "c"])])
    }

    /// Los pasos que se habrían mandado desde la última vez: -1 o 1 cada uno.
    fn steps() -> Vec<i32> {
        let sent = fake::SENT.take();
        let up = |vk| sent.iter().filter(|k| k.vk == vk && k.up).count();
        for vk in [0x5B, 0x11, 0x25, 0x27] {
            let down = sent.iter().filter(|k| k.vk == vk && !k.up).count();
            assert_eq!(down, up(vk), "la tecla {vk:#x} queda pulsada");
        }
        let arrow = |k: &Key| match (k.vk, k.up) {
            (0x25, false) => Some(-1),
            (0x27, false) => Some(1),
            _ => None,
        };
        sent.iter().filter_map(arrow).collect()
    }

    #[test]
    fn a_click_on_a_desktop_goes_there_step_by_step() {
        let (mut app, _w) = on_the_page();
        app.go_to_desktop(Click::Desktop(2));
        assert_eq!(steps(), [1]);
        assert_eq!(app.st.desktops.as_ref().unwrap().current, Some(0), "la marca espera a Windows");
        // Con uno en marcha, otro clic no cuenta.
        app.go_to_desktop(Click::Desktop(1));
        assert_eq!(steps(), [0; 0]);
        app.show_desktops(three(1));
        assert_eq!(steps(), [1]);
        app.show_desktops(three(1));
        assert_eq!(steps(), [0; 0], "uno por confirmación");
        app.show_desktops(three(2));
        assert!(steps().is_empty() && app.desktops.trip.is_none() && app.st.ui.desktops.failed.is_none());
        app.go_to_desktop(Click::Desktop(0));
        assert_eq!(steps(), [-1]);
    }

    #[test]
    fn a_click_that_leads_nowhere_sends_nothing() {
        let (mut app, _w) = on_the_page();
        for click in [Click::Desktop(0), Click::Desktop(9), Click::Window(0, 0), Click::Window(2, 9)] {
            app.go_to_desktop(click);
            assert!(steps().is_empty() && app.desktops.trip.is_none(), "{click:?}");
        }
    }

    /// Un clic en el tercero, que nadie atiende, hasta que se rinde.
    fn nobody_answers(app: &mut App) {
        app.go_to_desktop(Click::Desktop(2));
        assert_eq!(steps(), [1]);
        app.desktops_due();
        assert!(app.desktops.trip.is_some(), "aún no ha pasado el plazo");
        std::thread::sleep(std::time::Duration::from_secs_f64(CONFIRM_S + 0.05));
        app.desktops_due();
        assert!(app.desktops.trip.is_none() && app.st.ui.desktops.failed == Some(Miss::Desktop));
    }

    #[test]
    fn after_a_step_nobody_answers_that_trip_sends_no_more() {
        // Con la tecla de Windows apagada o cambiada, el paso le llega al programa
        // de delante como Ctrl+flecha: uno, y ni uno más hasta otro clic.
        let (mut app, _w) = on_the_page();
        nobody_answers(&mut app);
        app.show_desktops(three(0));
        app.desktops_due();
        app.desktops_due();
        app.show_desktops(three(0));
        assert_eq!(steps(), [0; 0]);
        assert!(app.st.ui.desktops.failed.is_none(), "y el aviso caduca solo");
    }

    #[test]
    fn it_stops_offering_it_at_the_second_miss_in_a_row() {
        let (mut app, _w) = on_the_page();
        nobody_answers(&mut app);
        assert!(app.st.desktop_means.keys(), "una vez puede ser casualidad");
        app.desktops_due();
        nobody_answers(&mut app);
        assert!(!app.st.desktop_means.keys());
        app.desktops_due();
        app.go_to_desktop(Click::Desktop(2));
        assert_eq!(steps(), [0; 0], "ni una tecla más");
        // El usuario cambia por su cuenta con el notch cerrado: al volver a
        // abrir la página se ve, y se ofrece otra vez.
        app.collapse();
        page::set(&mut app.st, None);
        app.show_desktops(three(1));
        assert!(app.st.desktop_means.keys());
    }

    #[test]
    fn while_a_late_step_can_land_there_is_no_other() {
        let (mut app, _w) = on_the_page();
        nobody_answers(&mut app);
        // Ni cerrando el notch y volviendo a abrirlo.
        page::set(&mut app.st, None);
        app.show_desktops(three(0));
        for click in [Click::Desktop(2), Click::Window(2, 0), Click::Window(0, 0)] {
            app.go_to_desktop(click);
        }
        assert!(steps().is_empty() && app.desktops.trip.is_none(), "hasta que caduque el aviso");
        // Llega tarde: sí se podía, y ya se puede pulsar.
        app.show_desktops(three(1));
        assert!(app.st.ui.desktops.failed.is_none() && app.st.desktop_means.keys());
        app.go_to_desktop(Click::Desktop(2));
        assert_eq!(steps(), [1]);
    }

    #[test]
    fn a_window_that_does_not_come_to_the_front_is_said() {
        let (mut app, _w) = on_the_page();
        fake::SHOWN.set(Some(false));
        app.go_to_desktop(Click::Window(0, 0));
        assert_eq!(app.st.ui.desktops.failed, Some(Miss::Window));
        // Ahí no hay ningún paso en el aire: se puede volver a pulsar.
        fake::SHOWN.set(Some(true));
        app.go_to_desktop(Click::Window(0, 0));
        assert_eq!(app.st.ui.desktops.failed, None);
        // Tras un viaje: se llegó, pero sin la ventana.
        fake::SHOWN.set(Some(false));
        app.go_to_desktop(Click::Window(2, 1));
        app.show_desktops(three(1));
        app.show_desktops(three(2));
        fake::SHOWN.set(None);
        assert_eq!(steps(), [1, 1]);
        assert_eq!(app.st.ui.desktops.failed, Some(Miss::Window));
        assert!(app.desktops.trip.is_none() && app.st.desktop_means.keys());
        app.desktops_due();
        assert_eq!(app.st.ui.desktops.failed, None);
    }

    #[test]
    fn the_arrow_goes_by_the_place_in_the_list_in_any_language() {
        // Con la página reflejada también: el siguiente de la lista de Windows
        // es la flecha derecha. Si un Windows en árabe las cruza, sin probar.
        for tag in ["ar", "he-IL", "es-ES"] {
            let _lang = scoped(Lang::from_tag(tag).unwrap());
            let (mut app, _w) = on_the_page();
            app.go_to_desktop(Click::Desktop(1));
            assert_eq!(steps(), [1], "{tag}");
            app.show_desktops(three(1));
            app.go_to_desktop(Click::Desktop(0));
            assert_eq!(steps(), [-1], "{tag}");
        }
    }

    #[test]
    fn with_a_modifier_down_nothing_is_sent() {
        let (mut app, _w) = on_the_page();
        fake::HELD.set(true);
        app.go_to_desktop(Click::Desktop(2));
        assert!(steps().is_empty() && app.st.ui.desktops.failed == Some(Miss::Desktop));
        assert_eq!(app.st.desktop_means, Default::default(), "no dice nada del shell");
        // También a medio camino.
        fake::HELD.set(false);
        app.desktops_due();
        app.go_to_desktop(Click::Desktop(2));
        assert_eq!(steps(), [1]);
        fake::HELD.set(true);
        app.show_desktops(three(1));
        fake::HELD.set(false);
        assert!(steps().is_empty() && app.desktops.trip.is_none() && app.st.ui.desktops.failed == Some(Miss::Desktop));
    }

    #[test]
    fn a_trip_ends_though_the_notch_closes_and_the_reading_with_it() {
        let (mut app, _w) = on_the_page();
        fake::SHOWN.set(Some(true));
        app.go_to_desktop(Click::Window(2, 1));
        app.collapse();
        assert!(app.desktops.seen && app.desktops.trip.is_some(), "el gesto se cumple");
        app.show_desktops(three(1));
        app.show_desktops(three(2));
        assert_eq!(steps(), [1, 1]);
        assert!(app.desktops.trip.is_none() && !app.desktops.seen, "y se deja de leer");
        fake::SHOWN.set(None);
        // Bloquear la sesión lo corta.
        let (mut app, _w) = on_the_page();
        app.go_to_desktop(Click::Desktop(2));
        app.locked = true;
        app.watch_desktops();
        assert!(app.desktops.trip.is_none() && !app.desktops.seen);
    }

    #[test]
    fn invented_desktops_never_send_a_key() {
        let (mut app, _w) = on_the_page();
        app.simulate_desktops(Some(three(0)));
        app.go_to_desktop(Click::Desktop(1));
        assert!(steps().is_empty() && app.desktops.trip.is_some());
        app.simulate_desktops(Some(three(1)));
        assert!(app.desktops.trip.is_none() && app.st.ui.desktops.failed.is_none());
    }

    #[test]
    fn only_a_click_on_the_page_switches_desktops() {
        // Ni una regla, ni un gesto, ni una orden de fuera: solo la página pide
        // el cambio, solo una puerta lo atiende y solo un sitio manda teclas.
        let code = super::super::tests::all_code();
        let uses = |what: &str| -> Vec<String> {
            let of = |(f, c): &(String, String)| std::iter::repeat_n(f.clone(), c.matches(what).count());
            code.iter().flat_map(of).collect()
        };
        assert_eq!(uses("SendInput("), ["shell.rs"]);
        assert_eq!(uses("step_desktop("), ["app/desktops_run.rs", "shell.rs"]);
        assert_eq!(uses("show_window("), ["app/desktops_run.rs", "shell.rs"]);
        assert_eq!(uses(".go_to_desktop("), ["app.rs"]);
        assert_eq!(uses("Command::Desktops"), ["app.rs", "pages/desktops.rs"]);
        // Y al log, solo textos fijos.
        let (_, run) = code.iter().find(|(f, _)| f == "app/desktops_run.rs").unwrap();
        for l in run.lines().filter(|l| l.contains("pinfo!") || l.contains("pwarn!")) {
            assert!(!l.contains("title") && !l.contains("{:?}") && !l.contains("label"), "{l}");
        }
    }

    #[test]
    fn an_icon_does_not_replace_the_thumbnail_of_the_shelf() {
        // La misma ruta, en el Estante y abierta: cada una espera su tamaño.
        let (mut app, _w) = app(1);
        let image = |px: u32| Some(crate::gfx::ImageData::new(px, px, vec![255; (px * px * 4) as usize]));
        let path = || r"C:\x\a.exe".to_string();
        app.st.shelf_thumbs.insert(path(), image(64));
        app.st.app_icons.insert(path(), None);
        app.on_event(AppEvent::ShelfThumb {
            path: path(),
            icon: true,
            image: image(20),
        });
        let widths = |app: &App| [&app.st.shelf_thumbs, &app.st.app_icons].map(|m| m[&path()].as_ref().map(|i| i.width));
        assert_eq!(widths(&app), [Some(64), Some(20)]);
        app.on_event(AppEvent::ShelfThumb {
            path: path(),
            icon: false,
            image: image(48),
        });
        assert_eq!(widths(&app), [Some(48), Some(20)]);
    }

    #[test]
    fn the_photo_lasts_until_the_page_has_gone() {
        let (mut app, w) = app(1);
        app.st.settings.pages.desktops = true;
        app.n.view.page = PageKind::Desktops;
        // Una foto que llega sin nadie mirando no se guarda.
        app.desktops_news(sample(0, &[("", &["a"])]));
        assert!(app.st.desktops.is_none());
        app.simulate_desktops(Some(sample(0, &[("Casa", &["a"])])));
        assert!(app.st.desktops.is_none() && app.desktops.service.is_none());
        open(&mut app, &w[0]);
        app.watch_desktops();
        assert!(
            app.st.desktops.is_some() && app.desktops.service.is_none(),
            "con la de prueba no se lee"
        );
        app.n.mode = Mode::Open(PageKind::Desktops);
        app.collapse();
        assert!(app.st.desktops.is_some(), "aún se está yendo");
        app.n.mode = Mode::Closed;
        app.watch_desktops();
        assert!(app.st.desktops.is_none());
    }
}
