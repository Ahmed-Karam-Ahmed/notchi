//! "Fase a fase" (D189): la lista de fases del Pomodoro. Se elige una y sus
//! valores se cambian debajo, al momento, como el resto de Configuración.

use super::kit::{strs, Line};
use super::rules::{count, move_card, pick};
use super::special::color_field;
use super::Panel;
use crate::settings_window::controls::Ctl;
use crate::ui::{wid, wid_n, Ui};
use notchi_core::i18n::minutes;
use notchi_core::limits::Limit;
use notchi_core::notify::{sound_at, sound_index, sound_labels};
use notchi_core::pomodoro::{edit_list, phase_rows, phase_swatch, Phase, PHASES_MAX, PHASE_MIN_MAX};
use notchi_core::settings::Settings;
use notchi_core::t;

const NAME_W: f32 = 240.0;

#[inline(never)]
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    if !s.pomodoro.by_phase || s.pomodoro.phases.is_empty() {
        return;
    }
    let name_max = s.limits.get(Limit::PhaseName);
    let n = s.pomodoro.phases.len();
    let names = phase_rows(&s.pomodoro);
    ctl.phase = ctl.phase.min(n - 1);
    if let Some(i) = pick(ui, ctl, p, wid("set.phase"), t!("Phase"), &strs(&names), ctl.phase) {
        ctl.phase = i;
    }
    // Cada fase, con sus propios controles: el nombre a medio escribir no
    // pasa a otra.
    let i = ctl.phase;
    let id = |k: u64| wid_n("set.phase.row", (i as u64) << 8 | k);
    let shown = phase_swatch(s, i);
    let c = &mut s.pomodoro;
    let x = &mut c.phases[i];
    Line::next(ui, ctl, p, id(0), t!("Type")).choose(ui, ctl, &Phase::ALL, Phase::label, &mut x.kind);
    let place = (x.kind.label(), name_max);
    Line::next(ui, ctl, p, id(1), t!("Name")).text(ui, ctl, NAME_W, &mut x.name, place);
    if let Some(v) = count(
        ui,
        ctl,
        p,
        id(2),
        t!("Duration"),
        x.min,
        (1, PHASE_MIN_MAX, 5),
        &minutes(x.min as u64),
    ) {
        x.min = v;
    }
    let mut line = Line::next(ui, ctl, p, id(3), t!("Color"));
    color_field(ui, ctl, &mut line, id(4), false, &mut x.color, shown);
    let sounds = sound_labels(false);
    if let Some(k) = pick(ui, ctl, p, id(5), t!("Sound when it ends"), &sounds, sound_index(x.sound)) {
        x.sound = sound_at(k);
        crate::services::sound::play(x.sound);
    }
    for (key, title, on) in [
        ("set.phase.auto", t!("Starts on its own"), &mut x.auto),
        ("set.phase.open", t!("Open the notch when it ends"), &mut x.open),
    ] {
        *on = Line::next(ui, ctl, p, wid(key), title).switch(ui, ctl, *on).unwrap_or(*on);
    }
    let hit = move_card(ui, ctl, p, "set.phase.do", (i, n, PHASES_MAX), t!("Add a phase"));
    if let Some(m) = hit {
        ctl.phase = edit_list(c, i, m);
        ctl.clear_focus();
        ui.request_repaint();
    }
}
