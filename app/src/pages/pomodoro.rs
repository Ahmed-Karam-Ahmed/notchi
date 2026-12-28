//! La página Pomodoro (sección 5.6 del diseño): anillo de progreso con el
//! icono de la fase, cuenta atrás, la fase y la sesión del ciclo, reiniciar,
//! y las píldoras Short break / reproducir-pausar / Focus. Dibuja sobre el
//! cuerpo entero (la cabecera va encima). Con la cuenta en marcha, los
//! frames los da `TIMER_POMODORO`, uno por segundo.
//!
//! Tres iconos a la derecha cambian entre el Pomodoro, la cuenta atrás y el
//! cronómetro (D189), que usan los mismos sitios.

use crate::commands::{Command, PomodoroCmd, TimerCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, PillStyle, Ui};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::pomodoro::{Phase, Pomodoro};
use notchi_core::shown_as::{phase_left, phase_line, Thing};
use notchi_core::t;
use notchi_core::timer::Mode;

/// Anillo: centro, radio y grosor.
const RING_C: (f32, f32) = (90.0, 68.0);
const RING_R: f32 = 26.0;
const RING_W: f32 = 5.0;
const PHASE_ICON: f32 = 18.0;
/// Cuenta atrás y fase debajo.
const COUNT: (f32, f32, f32, f32) = (136.0, 46.0, 190.0, 28.0);
const COUNT_SIZE: f32 = 26.0;
const LABEL: (f32, f32, f32, f32) = (136.0, 79.0, 190.0, 14.0);
const LABEL_SIZE: f32 = 11.5;
/// Botón reiniciar y su icono.
const RESET: (f32, f32, f32, f32) = (334.0, 54.0, 28.0, 28.0);
const RESET_ICON: f32 = 15.0;
/// Píldoras.
/// Anchas para un nombre propio ("Descansa la vista"); con uno más largo
/// crecen hacia su borde ([`SIDE_MAX`]).
const SHORT_PILL: (f32, f32, f32, f32) = (70.0, 102.0, 110.0, 22.0);
const PLAY_PILL: (f32, f32, f32, f32) = (188.0, 102.0, 44.0, 22.0);
const FOCUS_PILL: (f32, f32, f32, f32) = (240.0, 102.0, 110.0, 22.0);
/// Lo más que mide cada una: la izquierda, hasta el margen; la derecha, hasta
/// los modos.
const SIDE_MAX: [f32; 2] = [140.0, 126.0];

/// Los tres modos, en columna: el primero y lo que baja cada uno.
const MODE: (f32, f32, f32, f32) = (374.0, 42.0, 24.0, 24.0);
const MODE_STEP: f32 = 27.0;
const MODE_ICON: f32 = 14.0;

/// El color de la fase: el de su fila de la lista o el de su tipo.
fn accent(p: &Pomodoro) -> Color {
    let own = p.listed().and_then(|x| x.own_color());
    own.unwrap_or(p.phase.color())
}

/// Lo que cambia de un modo a otro.
struct View {
    icon: Icon,
    color: Color,
    progress: f32,
    time: String,
    label: String,
    /// El nombre de la fase lo escribió el usuario.
    own: bool,
    running: bool,
}

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let mode = st.timer.mode;
    let v = view(st);

    let c = Point::new(body.x + RING_C.0, body.y + RING_C.1);
    ui.c.ring(c, RING_R, RING_W, v.progress, palette::TRACK, v.color);
    let half = PHASE_ICON / 2.0;
    ui.c.icon(v.icon, Rect::new(c.x - half, c.y - half, PHASE_ICON, PHASE_ICON), v.color);
    let count = TextStyle::new(COUNT_SIZE).weight(Weight::Bold).tabular();
    ui.c.text(&v.time, at(COUNT), &count);
    ui.c.text(
        &v.label,
        at(LABEL),
        &TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM).user_if(v.own),
    );

    let reset = ui
        .icon_button(wid("pomodoro.reset"), at(RESET), Icon::Reset, palette::TEXT_DIM, RESET_ICON)
        .clicked;
    let play = if v.running { Icon::Pause } else { Icon::Play };
    let play = ui
        .pill(wid("pomodoro.play"), at(PLAY_PILL), "", Some(play), PillStyle::Primary(v.color))
        .clicked;
    for (i, (m, icon)) in Mode::ALL.into_iter().zip([Icon::Timer, Icon::Hourglass, Icon::Clock]).enumerate() {
        let r = at((MODE.0, MODE.1 + i as f32 * MODE_STEP, MODE.2, MODE.3));
        let color = if m == mode { v.color } else { palette::TEXT_FAINT };
        if ui.icon_button(wid_n("pomodoro.mode", i as u64), r, icon, color, MODE_ICON).clicked && m != mode {
            st.cmds.push(Command::Timer(TimerCmd::Show(m)));
        }
    }
    match mode {
        Mode::Pomodoro => {
            let mut cmds = sides(ui, &st.pomodoro, at(SHORT_PILL), at(FOCUS_PILL));
            if reset {
                cmds.push(PomodoroCmd::Reset);
            }
            if play {
                cmds.push(PomodoroCmd::Toggle);
            }
            st.cmds.extend(cmds.into_iter().map(Command::Pomodoro));
        }
        _ => {
            let mut push = |hit: bool, c: TimerCmd| {
                if hit {
                    st.cmds.push(Command::Timer(c));
                }
            };
            push(reset, TimerCmd::Reset);
            push(play, TimerCmd::Toggle);
            if mode == Mode::Countdown {
                let mut side = |id: &str, r, icon| ui.pill(wid(id), at(r), "", Some(icon), PillStyle::Neutral).clicked;
                push(side("pomodoro.short", SHORT_PILL, Icon::Minus), TimerCmd::Adjust(false));
                push(side("pomodoro.focus", FOCUS_PILL, Icon::Plus), TimerCmd::Adjust(true));
            }
        }
    }
}

fn view(st: &AppState) -> View {
    let (p, t, wall, how) = (&st.pomodoro, &st.timer, st.wall, &st.settings.shown_as);
    let (icon, color, progress, secs, label, running) = match t.mode {
        Mode::Pomodoro => {
            let icon = if p.phase.is_break() { Icon::Coffee } else { Icon::Timer };
            // El nombre de la fase (el de los ajustes, D126) y en qué
            // concentración del ciclo o fase de la lista va.
            let name = p.now_name();
            let place = p.cycle_position().filter(|_| p.phase == Phase::Focus || p.listed().is_some());
            let label = phase_line(name, place, how.get(Thing::PomodoroLabel));
            (icon, accent(p), p.progress(wall), p.remaining(wall), label, p.is_running())
        }
        Mode::Countdown => {
            let label = if t.is_over() { t!("Time is up") } else { t!("Countdown") };
            let color = palette::BLUE;
            (
                Icon::Hourglass,
                color,
                t.progress(wall),
                t.left(wall),
                label.to_string(),
                t.is_running(),
            )
        }
        Mode::Stopwatch => {
            // El anillo da una vuelta por minuto.
            let e = t.elapsed(wall);
            let turn = (e % 60.0 / 60.0) as f32;
            (Icon::Clock, palette::BLUE, turn, e, t!("Stopwatch").to_string(), t.is_running())
        }
    };
    View {
        icon,
        color,
        progress,
        time: match t.mode {
            // La fracción del segundo de ahora, que a `local` le falta: así la hora
            // del final no baila.
            Mode::Pomodoro => phase_left(secs, &st.local, running, wall.fract(), how.get(Thing::PomodoroCount)),
            mode => mode.fmt_as(secs, how.get(Thing::TimerCount)),
        },
        label,
        own: t.mode == Mode::Pomodoro && p.now_name() != p.phase.label(),
        running,
    }
}

/// Las píldoras de los lados del Pomodoro: descanso y concentración o, con
/// una lista, la fase anterior y la siguiente.
fn sides(ui: &mut Ui, p: &Pomodoro, left: Rect, right: Rect) -> Vec<PomodoroCmd> {
    let mut cmds = Vec::new();
    let listed = p.listed().is_some();
    for (id, r, forward) in [("pomodoro.short", left, false), ("pomodoro.focus", right, true)] {
        let (phase, name) = p.beside(forward);
        let on = !listed && p.phase.is_break() == phase.is_break();
        let style = if on {
            PillStyle::Primary(phase.color())
        } else {
            PillStyle::Neutral
        };
        let w = ui.pill_fit(name, r.w).min(SIDE_MAX[forward as usize]);
        let r = Rect::new(if forward { r.x } else { r.right() - w }, r.y, w, r.h);
        // La píldora de la fase en curso no hace nada: reiniciar es el otro
        // botón.
        if ui.pill_with(wid(id), r, name, None, style, name != phase.label()).clicked && (listed || p.phase != phase) {
            cmds.push(if listed {
                PomodoroCmd::Step(forward)
            } else {
                PomodoroCmd::SetPhase(phase)
            });
        }
    }
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint_bench::{dump, paint_with};
    use crate::ui::{Input, MouseButton, WidgetId};
    use notchi_core::i18n::{scoped, Lang};
    use notchi_core::pomodoro::set_by_phase;
    use notchi_core::settings::Settings;
    use notchi_core::store::Store;

    const BODY: Rect = Rect::new(0.0, 0.0, 420.0, 140.0);

    #[test]
    fn a_name_of_the_user_is_cut_and_ours_shrinks() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut names = |own: bool| {
            let mut cfg = notchi_core::settings::PomodoroSettings::default();
            if own {
                cfg.short_name = "Estiramientos y paseo por el jardín".into();
                cfg.focus_name = "Escritura".into();
            }
            st.pomodoro = Pomodoro::new(cfg);
            let (drawn, _) = paint_with(420, 140, Input::default(), |ui| draw(ui, &mut st, BODY));
            let side = |x: f32| drawn.iter().find(|d| d.rect.y > 95.0 && (d.rect.x > 210.0) == (x > 210.0)).cloned();
            let label = drawn.iter().find(|d| d.text.contains(" · ")).cloned();
            [side(0.0), side(300.0), label].map(|d| d.expect("un texto"))
        };
        let [short, focus, label] = names(true);
        assert!(short.user && short.cut && short.scale == 1.0, "{short:?}");
        assert!(focus.user && label.user, "{focus:?} {label:?}");
        assert!(names(false).iter().all(|d| !d.user && !d.cut));
    }

    /// Pinta la página con un clic en `click` y devuelve sus textos y lo que
    /// pidió.
    fn page(st: &mut AppState, click: Option<WidgetId>, name: &str) -> (Vec<String>, Vec<Command>) {
        let input = Input {
            clicked: click.map(|id| (id, MouseButton::Left)),
            ..Default::default()
        };
        let (drawn, g) = paint_with(420, 140, input, |ui| draw(ui, st, BODY));
        dump(&g, name);
        (drawn.into_iter().map(|d| d.text).collect(), std::mem::take(&mut st.cmds))
    }

    #[test]
    fn the_usual_page_says_what_it_always_said() {
        let _en = scoped(Lang::EN);
        let mut st = AppState::new(Settings::default(), Store::default());
        let (texts, _) = page(&mut st, None, "pomo-usual");
        assert_eq!(texts, ["25:00", "Focus · 1 of 4", "Break", "Focus"]);
        let (_, cmds) = page(&mut st, Some(wid("pomodoro.short")), "pomo-click");
        assert_eq!(cmds, [Command::Pomodoro(PomodoroCmd::SetPhase(Phase::ShortBreak))]);
        let (_, cmds) = page(&mut st, Some(wid("pomodoro.focus")), "pomo-click");
        assert_eq!(cmds, [], "la de ahora no hace nada");
        let (_, cmds) = page(&mut st, Some(wid_n("pomodoro.mode", 1)), "pomo-click");
        assert_eq!(cmds, [Command::Timer(TimerCmd::Show(Mode::Countdown))]);
    }

    #[test]
    fn a_list_shows_its_neighbours() {
        let _en = scoped(Lang::EN);
        let mut s = Settings::default();
        set_by_phase(&mut s.pomodoro, true);
        s.pomodoro.phases[1].name = "Walk the dog around".into();
        s.pomodoro.phases[0].color = "#BF5AF2".into();
        let mut st = AppState::new(s, Store::default());
        let (texts, _) = page(&mut st, None, "pomo-list");
        assert_eq!(texts, ["25:00", "Focus · 1 of 8", "Long break", "Walk the dog around"]);
        let (_, cmds) = page(&mut st, Some(wid("pomodoro.focus")), "pomo-click");
        assert_eq!(cmds, [Command::Pomodoro(PomodoroCmd::Step(true))]);
        assert_eq!(accent(&st.pomodoro), Color::hex(0xBF5AF2));
        st.pomodoro.step(true);
        assert_eq!(accent(&st.pomodoro), palette::BREAK);
        assert_eq!(page(&mut st, None, "pomo-list2").0[1], "Walk the dog around · 2 of 8");
    }

    #[test]
    fn a_long_name_widens_its_pill_towards_the_edge() {
        // A29: con el nombre más largo que se lee, entero a los dos lados.
        let _en = scoped(Lang::EN);
        let mut s = Settings::default();
        set_by_phase(&mut s.pomodoro, true);
        let long = "Stretch the back a bit";
        for p in &mut s.pomodoro.phases {
            p.name = long.into();
        }
        let mut st = AppState::new(s, Store::default());
        let (drawn, g) = paint_with(420, 140, Input::default(), |ui| draw(ui, &mut st, BODY));
        dump(&g, "pomo-long-names");
        let pills: Vec<_> = drawn.iter().filter(|d| d.text == long).collect();
        assert_eq!(pills.len(), 2, "{drawn:?}");
        for d in pills {
            assert!(!d.cut && d.rect.x >= 40.0 && d.rect.right() <= 366.0, "{d:?}");
            assert!(d.rect.right() <= 188.0 || d.rect.x >= 240.0, "sin pisar el del medio: {d:?}");
        }
        assert!(drawn.iter().all(|d| !d.cut), "{drawn:?}");
    }

    #[test]
    fn the_countdown_and_the_stopwatch_use_the_same_places() {
        let _en = scoped(Lang::EN);
        let mut st = AppState::new(Settings::default(), Store::default());
        st.timer.mode = Mode::Countdown;
        assert_eq!(page(&mut st, None, "count").0, ["10:00", "Countdown"]);
        for (id, want) in [
            (wid("pomodoro.short"), TimerCmd::Adjust(false)),
            (wid("pomodoro.focus"), TimerCmd::Adjust(true)),
            (wid("pomodoro.play"), TimerCmd::Toggle),
            (wid("pomodoro.reset"), TimerCmd::Reset),
            (wid_n("pomodoro.mode", 0), TimerCmd::Show(Mode::Pomodoro)),
        ] {
            assert_eq!(page(&mut st, Some(id), "count-click").1, [Command::Timer(want)]);
        }
        st.timer.toggle(0.0);
        st.timer.tick(600.0);
        assert_eq!(page(&mut st, None, "count-over").0, ["00:00", "Time is up"]);
        st.timer.mode = Mode::Stopwatch;
        st.timer.toggle(0.0);
        st.wall = 3725.9;
        assert_eq!(page(&mut st, None, "watch").0, ["1:02:05", "Stopwatch"]);
        assert_eq!(
            page(&mut st, Some(wid("pomodoro.short")), "watch-click").1,
            [],
            "sin botones a los lados"
        );
    }
}
