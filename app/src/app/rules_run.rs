//! Las reglas en marcha (D186): traduce lo que la app ya recibe a
//! `notchi_core::rules::Event`, hace las cosas que toca y pide los servicios
//! que necesitan. Lo que se decide (qué corre, en qué salto se corta) está en
//! `rules::Engine`. También hace las órdenes de `--do`, que son las mismas
//! cosas pedidas desde fuera.

use super::*;
use crate::rules::{Problem, RulesFile};
use notchi_core::actions::Source;
use notchi_core::displays::cover_edge;
use notchi_core::i18n::Text;
use notchi_core::music_watch::{Heard, MusicWatch, Wait};
use notchi_core::pomodoro::{Phase, Pomodoro, RunState};
use notchi_core::rules::{
    all_needs, fits, minutes_due, needs, prune_approvals, runnable, set_switch, Context, Engine, Event, Needs, Offer, Rule, Step, Trigger,
    HOPS,
};
use notchi_core::settings::ServiceNeeds;

/// Lo que espera "La música para": entre dos canciones algunos reproductores
/// dicen un momento que no suena nada.
const MUSIC_STOP_MS: u32 = 1_500;

/// Cuando el programa de una regla no se abre por venir de Internet.
pub(super) const DOWNLOADED: Text = Text::new("Downloaded program not opened: unblock it in its Properties.");

/// Las reglas y lo que hace falta recordar entre eventos.
#[derive(Default)]
pub(super) struct Rules {
    list: Vec<Rule>,
    problem: Option<Problem>,
    engine: Engine,
    /// Lo que piden las que corren ahora; vacío con el interruptor apagado.
    pub(super) needs: Needs,
    /// Cuándo corrió cada una por última vez, por su texto. Solo en memoria.
    ran: Vec<(String, LocalDateTime)>,
    /// Hay una regla corriendo: lo que dispare espera en la cola.
    running: bool,
    /// El último minuto (local, desde 1970) por el que se preguntó.
    minute: Option<i64>,
    percent: Option<u8>,
    /// Cuántas pantallas con notch tapa algo a pantalla completa.
    covered: usize,
    music: MusicWatch,
}

#[cfg(test)]
impl Rules {
    pub(super) fn covered(&self) -> usize {
        self.covered
    }

    /// Una regla que apunta 50 ml al empezar la pantalla completa y otra que
    /// apunta 100 al terminar.
    pub(super) fn listen_to_fullscreen(&mut self) {
        let rule = |when, ml| Rule {
            on: true,
            when,
            then: vec![Step::Water(ml)],
            ..Rule::new()
        };
        self.engine
            .set(vec![rule(Trigger::FullscreenOn, 50), rule(Trigger::FullscreenOff, 100)]);
    }
}

/// Lo que enseña la ventana de Configuración.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RulesView {
    pub rules: Vec<Rule>,
    /// La última vez que corrió cada una.
    pub ran: Vec<Option<LocalDateTime>>,
    pub problem: Option<Problem>,
    pub needs: Needs,
}

/// Una lista nueva que llega de la ventana y, si el usuario acaba de dar por
/// buena una que abre algo, su texto.
#[derive(Clone, Debug, PartialEq)]
pub struct RulesEdit {
    pub rules: Vec<Rule>,
    pub approve: Option<String>,
}

/// Minutos locales desde 1970.
fn abs_minute(t: &LocalDateTime) -> i64 {
    Date::of(t).days() * 1440 + t.hour as i64 * 60 + t.minute as i64
}

/// Lo que empieza o acaba al pasar el Pomodoro de una fase y un estado a
/// otros. Pausar y seguir no es empezar.
pub(super) fn pomodoro_news(before: (Phase, bool), after: (Phase, bool)) -> Vec<Trigger> {
    let mut out = Vec::new();
    if before.1 && before != after {
        out.push(if before.0.is_break() {
            Trigger::BreakEnd
        } else {
            Trigger::FocusEnd
        });
    }
    if after.1 && before != after {
        out.push(if after.0.is_break() {
            Trigger::BreakStart
        } else {
            Trigger::FocusStart
        });
    }
    out
}

/// La fase y si está en marcha o en pausa.
pub(super) fn phase_now(p: &Pomodoro) -> (Phase, bool) {
    (p.phase, p.run != RunState::Idle)
}

/// Qué se olvida al dejar de hacer falta: la sesión de música y los
/// dispositivos.
pub(super) fn forgets(before: &ServiceNeeds, after: &ServiceNeeds) -> (bool, bool) {
    (before.media && !after.media, before.devices && !after.devices)
}

impl App {
    /// Los servicios que tienen que estar en marcha ahora: los de los ajustes
    /// y los de las reglas.
    #[inline(never)]
    pub(super) fn needs_now(&self) -> ServiceNeeds {
        all_needs(&self.st.settings, self.on_battery(), &self.rules.needs)
    }

    /// Lee las reglas al arrancar, antes de los servicios.
    pub(super) fn load_rules(&mut self) {
        let RulesFile { rules, problem } = crate::rules::load();
        match problem {
            Some(Problem::File(e)) => pwarn!("rules: the file was not read ({e:?}); no rules run"),
            Some(Problem::Skipped(n)) => pwarn!("rules: {n} not understood, left out"),
            None => {}
        }
        self.rules.list = rules;
        self.rules.problem = problem;
        self.rules.minute = Some(abs_minute(&clock::local_now()));
        self.refresh_rules();
    }

    /// Pasa la lista al motor, con el interruptor general y lo que el
    /// usuario dio por bueno. No toca los servicios (`apply_needs`).
    pub(super) fn refresh_rules(&mut self) {
        let s = &self.st.settings;
        let run = runnable(&self.rules.list, s.rules, &s.rules_ok);
        self.rules.needs = needs(&run, &s.rules_ok);
        let n = run.iter().filter(|r| r.on).count();
        self.rules.engine.set(run);
        pinfo!("rules: {n} on");
    }

    /// Pone en marcha o para lo que cambió desde `before`.
    pub(super) fn apply_needs(&mut self, before: ServiceNeeds) {
        let now = self.needs_now();
        let (media, devices) = forgets(&before, &now);
        // Sin el servicio de medios nadie dirá que la música paró: se olvida
        // la sesión (si no, "sonando" impediría el reposo para siempre).
        if media {
            state::apply_media(&mut self.st, None);
            self.media_seen = false;
            self.rules.music = MusicWatch::default();
            self.disarm(TIMER_MUSIC_STOP);
        }
        if devices {
            self.st.forget_devices();
        }
        if let Some(s) = self.services.as_mut() {
            s.reconcile(&now, &self.sink);
        }
        self.sync_clip_listener();
        self.sync_fullscreen_watch();
    }

    /// Vigila la pantalla completa mientras haga falta: para esconderse o
    /// para una regla.
    pub(super) fn sync_fullscreen_watch(&mut self) {
        let want = self.st.settings.hide_fullscreen || self.rules.needs.fullscreen;
        // En los tests dice qué está tapado `fullscreen::fake`: el vigilante de
        // verdad vería lo que haya a pantalla completa en el PC donde corren.
        if want && self.fullscreen_watch.is_none() && !cfg!(test) {
            // Lo que ya haya llega por el canal.
            return match services::fullscreen::FullscreenWatcher::start(self.helper, self.sink.clone()) {
                Ok(w) => self.fullscreen_watch = Some(w),
                Err(e) => pwarn!("fullscreen: service not started ({e})"),
            };
        }
        if !want {
            if let Some(w) = self.fullscreen_watch.take() {
                w.stop();
            }
            self.rules.covered = 0;
        }
        // Si ya vigilaba por una regla, encender "Ocultar" no trae un aviso
        // nuevo: vale lo último que vio.
        self.hide_where(&services::fullscreen::covers);
    }

    /// La ventana cambió la lista: se guarda y corre ya.
    pub(super) fn edit_rules(&mut self, edit: RulesEdit) {
        let RulesEdit { rules, approve } = edit;
        let failed = |w: &mut Option<crate::settings_window::SettingsWindow>, text: &str| {
            if let Some(w) = w.as_mut() {
                w.rules_saved(false);
                w.set_notice(text.to_string(), None);
            }
        };
        if !fits(&rules) || !rules.iter().all(Rule::valid) {
            return failed(&mut self.settings_win, notchi_core::t!("There is no room for more rules."));
        }
        if let Err(e) = crate::rules::save(&rules, self.rules.problem) {
            pwarn!("rules: save failed ({:?})", e.kind());
            return failed(&mut self.settings_win, notchi_core::t!("The rules couldn't be saved."));
        }
        if let Some(w) = self.settings_win.as_mut() {
            w.rules_saved(true);
        }
        let before = self.needs_now();
        let ok = std::mem::take(&mut self.st.settings.rules_ok);
        let was = ok.clone();
        self.st.settings.rules_ok = prune_approvals(ok.into_iter().chain(approve).collect(), &rules);
        if self.st.settings.rules_ok != was {
            self.save_settings();
        }
        self.rules.ran.retain(|(t, _)| rules.iter().any(|r| r.text() == *t));
        self.rules.list = rules;
        self.rules.problem = None;
        self.refresh_rules();
        self.apply_needs(before);
        self.refresh_settings_window();
    }

    pub(super) fn rules_view(&self) -> RulesView {
        let ran = |r: &Rule| self.rules.ran.iter().find(|(t, _)| *t == r.text()).map(|(_, at)| *at);
        RulesView {
            ran: self.rules.list.iter().map(ran).collect(),
            rules: self.rules.list.clone(),
            problem: self.rules.problem,
            needs: self.rules.needs,
        }
    }

    // ------------------------------------------------------------ eventos

    pub(super) fn trigger(&mut self, t: Trigger) {
        self.rule_event(Event::Is(t));
    }

    /// Ofrece un evento a las reglas y hace lo que toque. Lo que se dispare
    /// mientras tanto espera en la cola del motor.
    pub(super) fn rule_event(&mut self, ev: Event) {
        match self.rules.engine.offer(ev, clock::mono()) {
            Offer::Ignored => return,
            Offer::Cut => {
                pwarn!("rules: a chain of rules was cut after {HOPS} steps");
                return;
            }
            Offer::Queued => {}
        }
        if std::mem::replace(&mut self.rules.running, true) {
            return;
        }
        while let Some(run) = {
            let c = self.rule_context();
            self.rules.engine.next(&c)
        } {
            pinfo!("rules: rule {} runs (step {} of a chain)", run.rule + 1, run.hop);
            if let Some(text) = self.rules.list.get(run.rule).map(Rule::text) {
                let now = clock::local_now();
                match self.rules.ran.iter_mut().find(|(t, _)| *t == text) {
                    Some(r) => r.1 = now,
                    None => self.rules.ran.push((text, now)),
                }
            }
            for step in self.rules.engine.steps(run.rule) {
                self.rules.engine.did(&step, run.hop, clock::mono());
                if !self.do_step(&step, Source::Rule) {
                    pinfo!("rules: {} not done", step.log_name());
                }
            }
        }
        self.rules.running = false;
        self.refresh_settings_window();
    }

    fn rule_context(&self) -> Context {
        let t = clock::local_now();
        Context {
            minute: t.hour as u16 * 60 + t.minute as u16,
            weekday: Date::of(&t).weekday(),
            on_battery: self.on_battery(),
            profile: Profile::ALL.into_iter().find(|p| p.in_use(&self.st.settings)),
        }
    }

    /// Un minuto nuevo (`TIMER_MINUTE`, que ya existe).
    pub(super) fn rule_minute(&mut self) {
        let now = abs_minute(&clock::local_now());
        let last = self.rules.minute.replace(now);
        if !self.rules.engine.watches_time() {
            return;
        }
        for m in minutes_due(last, now) {
            self.rule_event(Event::Minute(m.rem_euclid(1440) as u16));
        }
    }

    /// El % de la batería del PC, si cambió.
    pub(super) fn rule_battery(&mut self, percent: Option<u8>) {
        let before = std::mem::replace(&mut self.rules.percent, percent);
        if let (Some(before), Some(now)) = (before, percent) {
            if before != now {
                self.rule_event(Event::Battery { before, now });
            }
        }
    }

    /// Algo tapa ahora `covered` de las pantallas con notch. Las reglas oyen la
    /// primera que se tapa y la última que queda libre (spec, 4.8).
    pub(super) fn rule_fullscreen(&mut self, covered: usize) {
        let before = std::mem::replace(&mut self.rules.covered, covered);
        // Sin esconderse nadie más pone el temporizador que lo comprueba.
        if covered > before && !self.any_covered() && self.rule_waits_fullscreen_end() {
            self.fullscreen_rechecks = 0;
            self.arm_fullscreen_recheck();
        }
        if let Some(on) = cover_edge(before, covered) {
            self.trigger(if on { Trigger::FullscreenOn } else { Trigger::FullscreenOff });
        }
    }

    /// Hay algo a pantalla completa y una regla espera a que acabe.
    pub(super) fn rule_waits_fullscreen_end(&self) -> bool {
        self.rules.covered > 0 && self.listens(Trigger::FullscreenOff)
    }

    /// Lo que suena cambió (`Media`, su carátula o su línea de tiempo): la
    /// música empieza, para o cambia de canción (`core::music_watch`).
    pub(super) fn rule_music(&mut self) {
        let heard = self.st.media.as_ref().map_or(Heard::Nothing, |m| m.heard());
        let (news, wait) = self.rules.music.hear(heard);
        let listens = self.listens(Trigger::MusicStop) || self.listens(Trigger::MusicStart);
        match wait {
            Wait::Start if listens => self.arm(TIMER_MUSIC_STOP, MUSIC_STOP_MS),
            // Nadie lo oye: ni temporizador.
            Wait::Start => self.rule_music_stopped(),
            Wait::Cancel => self.disarm(TIMER_MUSIC_STOP),
            Wait::Leave => {}
        }
        for t in news {
            self.trigger(t);
        }
    }

    /// Pasó `MUSIC_STOP_MS` sin que volviera a sonar.
    pub(super) fn rule_music_stopped(&mut self) {
        if let Some(t) = self.rules.music.waited() {
            self.trigger(t);
        }
    }

    /// El Pomodoro pasó de `before` a como está ahora.
    pub(super) fn rule_pomodoro(&mut self, before: (Phase, bool)) {
        for t in pomodoro_news(before, phase_now(&self.st.pomodoro)) {
            self.trigger(t);
        }
    }

    pub(super) fn listens(&self, t: Trigger) -> bool {
        self.rules.engine.listens(Event::Is(t))
    }

    // ------------------------------------------------------- lo que hacen

    /// Hace una orden de `--do`; dice si se pudo.
    pub(super) fn remote_step(&mut self, step: &Step) -> bool {
        let done = self.do_step(step, Source::Command);
        pinfo!("command: {} {}", step.log_name(), if done { "done" } else { "not done" });
        done
    }

    /// Hace una cosa de una regla o de una orden; dice si se pudo. Lo que va
    /// por la cola de órdenes se hace ya: con el notch escondido no hay
    /// ningún frame que las recoja. La hace el notch abierto o, si no hay, el
    /// que abriría la bandeja.
    fn do_step(&mut self, step: &Step, source: Source) -> bool {
        let mut done = false;
        self.serving(self.ordered(), &mut |app| {
            done = app.step_here(step, source);
            app.run_commands();
            app.request_frame();
        });
        done
    }

    fn step_here(&mut self, step: &Step, source: Source) -> bool {
        let from = if source == Source::Rule { "rule" } else { "command" };
        match step {
            Step::Do(a) if source == Source::Rule && opens_notch(*a) => self.open_by_rule(*a),
            // Sin cerrar el notch si el usuario lo tiene abierto.
            Step::Do(Action::Minimal) if source == Source::Rule => {
                let on = !self.st.settings.minimal;
                self.change(|s| s.minimal = on)
            }
            Step::Do(a) => self.run_action(*a, source, from),
            Step::Water(ml) => {
                self.count(notchi_core::counter::WATER, *ml);
                true
            }
            Step::Alerts(on) => {
                if self.st.settings.alerts.paused != *on {
                    self.set_paused(*on, from);
                }
                true
            }
            Step::Profile(p) => {
                self.set_look(p.apply(&self.st.settings));
                true
            }
            // Elegir un estilo deja el material de Rusty Files, como en
            // Configuración (D481).
            Step::Skin(style) => {
                let mut new = self.st.settings.clone();
                new.choose_own_style(*style);
                self.set_look(new);
                true
            }
            Step::Switch(i, on) => {
                let mut new = self.st.settings.clone();
                set_switch(&mut new, *i, *on);
                // Sin ninguna página no hay notch que abrir.
                let some_page = new.some_page();
                if some_page {
                    self.apply_settings(new);
                }
                some_page
            }
            Step::Notice(text) => {
                self.offer_system(PeekKind::Rule { text: text.clone() });
                true
            }
            Step::Sound(s) => {
                let quiet = self.quiet_now(true);
                if !quiet {
                    services::sound::play(*s);
                }
                !quiet
            }
            Step::Open(target) => source == Source::Rule && self.open_from_rule(target),
        }
    }

    /// Cambia los ajustes como lo haría la ventana de Configuración.
    fn change(&mut self, f: impl FnOnce(&mut Settings)) -> bool {
        let mut new = self.st.settings.clone();
        f(&mut new);
        self.apply_settings(new);
        true
    }

    /// Una regla abre el notch: como el fin del Pomodoro, un momento y sin
    /// foco, nunca con No molestar ni si el usuario ya lo tiene abierto.
    fn open_by_rule(&mut self, a: Action) -> bool {
        if !rule_may_open_notch(self.any_open(), self.n.hidden(), self.quiet_now(true)) {
            return false;
        }
        self.requeue_peek();
        self.run_action(a, Source::Rule, "rule");
        if self.n.expanded {
            self.auto_opened = self.n.hwnd;
            let ms = self.st.settings.alerts.ms(Notice::PomodoroEnd);
            self.arm(TIMER_AUTO_CLOSE, ms);
        }
        self.n.expanded
    }

    /// Una regla abre un programa, un archivo o un enlace (decisión 11). Aquí
    /// solo llegan las que el usuario dio por buenas (`Rule::live`).
    fn open_from_rule(&mut self, target: &str) -> bool {
        if !self.rules.engine.may_open(clock::mono()) {
            pwarn!("rules: open refused (too many in a minute)");
            return false;
        }
        let sink = self.sink.clone();
        shell::open_from_rule(target, Box::new(move || sink.send(AppEvent::RuleDownloaded)))
    }
}

/// Si una regla puede abrir el notch: el que abrió el usuario no se toca, el
/// escondido por una pantalla completa no sale y No molestar es para todos.
fn rule_may_open_notch(open: bool, hidden: bool, quiet: bool) -> bool {
    !open && !hidden && !quiet
}

/// Las acciones que enseñan el notch abierto.
fn opens_notch(a: Action) -> bool {
    matches!(a, Action::Toggle | Action::NextPage | Action::PrevPage | Action::Page(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_a_focus_session_ends_it_and_pausing_does_not() {
        use Trigger::*;
        let (focus, rest) = (Phase::Focus, Phase::ShortBreak);
        assert_eq!(pomodoro_news((focus, false), (focus, true)), [FocusStart]);
        // Pausar y seguir: sigue en marcha.
        assert_eq!(pomodoro_news((focus, true), (focus, true)), []);
        assert_eq!(pomodoro_news((focus, true), (focus, false)), [FocusEnd]);
        assert_eq!(pomodoro_news((focus, true), (rest, true)), [FocusEnd, BreakStart]);
        assert_eq!(pomodoro_news((focus, true), (rest, false)), [FocusEnd]);
        assert_eq!(pomodoro_news((rest, true), (focus, false)), [BreakEnd]);
        assert_eq!(pomodoro_news((rest, false), (focus, false)), []);
    }

    #[test]
    fn what_a_rule_listens_to_is_not_forgotten() {
        let mut quiet = Settings::default();
        quiet.pages.music = false;
        quiet.closed.right = closed_layout::Piece::Nothing;
        let song = Rule {
            on: true,
            when: Trigger::Song,
            then: vec![Step::Alerts(true)],
            ..Rule::new()
        };
        let with = needs(&[song], &[]);
        let all = |s: &Settings, n: &Needs| all_needs(s, false, n);
        let none = Needs::default();
        let on = Settings::default();
        assert!(forgets(&all(&on, &none), &all(&quiet, &none)).0);
        assert!(!forgets(&all(&on, &none), &all(&quiet, &with)).0, "una regla la oye");
        assert!(forgets(&all(&quiet, &with), &all(&quiet, &none)).0, "se apagó la regla");
        quiet.closed.right = closed_layout::Piece::Equalizer;
        assert!(
            !forgets(&all(&on, &none), &all(&quiet, &none)).0,
            "el ecualizador sigue necesitando los medios"
        );
    }

    #[test]
    fn a_rule_opens_the_notch_only_when_nobody_minds() {
        assert!(rule_may_open_notch(false, false, false));
        for (open, hidden, quiet) in [(true, false, false), (false, true, false), (false, false, true)] {
            assert!(!rule_may_open_notch(open, hidden, quiet), "{open} {hidden} {quiet}");
        }
        // Todo lo que enseña el notch pasa por ahí, y nada más.
        let shows: Vec<String> = notchi_core::actions::CLICK_CHOICES
            .into_iter()
            .chain([Action::NextPage, Action::PrevPage, Action::VolumeUp, Action::LookBack])
            .filter(|a| a.allowed_from(Source::Rule) && opens_notch(*a))
            .map(|a| a.to_string())
            .collect();
        assert_eq!(shows.len(), 3 + notchi_core::settings::PAGE_KEYS.len(), "{shows:?}");
        assert!(["notch.toggle", "page.next", "page.prev", "page=music"]
            .iter()
            .all(|n| shows.iter().any(|s| s == n)));
    }

    #[test]
    fn minutes_are_counted_in_local_time() {
        let t = LocalDateTime {
            year: 1970,
            month: 1,
            day: 2,
            hour: 0,
            minute: 5,
            second: 30,
        };
        assert_eq!(abs_minute(&t), 1445);
    }
}
