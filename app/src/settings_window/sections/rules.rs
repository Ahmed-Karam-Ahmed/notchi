//! Las reglas en Configuración (D186): la lista, el editor en su sitio y la
//! confirmación de las que abren algo. La ventana solo cambia una copia de la
//! lista; guardarla y ponerla en marcha es de la app (`App::edit_rules`).

use super::kit::{Line, Press};
use super::special::{armed_button, armed_w, buttons, buttons_w, inert_button};
use super::{field_look, Env, Panel};
use crate::app::RulesEdit;
use crate::gfx::TextStyle;
use crate::rules::Problem;
use crate::settings_window::controls::{button_w, link_button, switch_w, toggle_switch, Ctl, FileRequest, Notice};
use crate::ui::{wid, wid_in, wid_n, Ui, WidgetId};
use notchi_core::actions::Action;
use notchi_core::geom::Rect;
use notchi_core::i18n::{minutes, percent};
use notchi_core::notify::SOUNDS;
use notchi_core::pomodoro::ListEdit;
use notchi_core::profiles::Profile;
use notchi_core::rules::{
    is_link, power_label, Cond, FileError, Rule, Step, Trigger, NOTICE_MAX, OPEN_MAX, RULES_MAX, SKINS, STEPS, STEPS_MAX, SWITCHES,
    TRIGGERS, WATER_RANGE,
};
use notchi_core::settings::{Settings, PAGE_KEYS};
use notchi_core::settings_edit::style_name;
use notchi_core::settings_layout::{RowKind, PAD};
use notchi_core::settings_schema::page_title;
use notchi_core::water::fmt_amount;
use notchi_core::{t, tf};

/// Lo más ancho de las listas del editor.
pub(super) const LIST_W: f32 = 340.0;
const DAY_W: f32 = 42.0;
const DAY_GAP: f32 = 6.0;
const BTN_GAP: f32 = 12.0;

/// Lo que se está haciendo con las reglas; vive en `Ctl` entre fotogramas.
#[derive(Default)]
pub struct RulesUi {
    draft: Option<Draft>,
    /// La regla que abre algo y espera el sí del usuario.
    ask: Option<usize>,
    /// La lista cambiada en este fotograma, para la app.
    pub out: Option<RulesEdit>,
    /// El borrador del que salió, por si no se puede guardar.
    sent: Option<Draft>,
}

/// La regla que se edita y su puesto en la lista (`None`, una nueva).
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    at: Option<usize>,
    rule: Rule,
}

impl RulesUi {
    /// La app guardó lo último de `out`, o no pudo: entonces vuelve el
    /// borrador, en el puesto que la regla sigue teniendo.
    pub fn settled(&mut self, saved: bool) {
        if let Some(d) = self.sent.take().filter(|_| !saved) {
            self.draft = Some(d);
            self.ask = None;
        }
    }

    /// La ruta elegida en el diálogo de "Examinar…" para la cosa `i`.
    pub fn set_path(&mut self, i: usize, path: String) {
        if let Some(Step::Open(t)) = self.draft.as_mut().and_then(|d| d.rule.then.get_mut(i)) {
            *t = path;
        }
    }

    #[cfg(test)]
    pub fn edit(&mut self, at: Option<usize>, rule: Rule) {
        self.draft = Some(Draft { at, rule });
    }

    #[cfg(test)]
    pub fn ask(&mut self, at: usize) {
        self.ask = Some(at);
    }
}

pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &Settings, env: &Env) {
    let list = &env.live.rules.rules;
    if let Some(mut d) = ctl.rules.draft.take() {
        let at = d.at;
        let open = editor(ui, ctl, p, list, &mut d);
        if ctl.rules.out.is_some() {
            ctl.rules.sent = Some(Draft { at, rule: d.rule.clone() });
        }
        if open {
            ctl.rules.draft = Some(d);
        } else {
            changed_view(ui, ctl);
        }
        return;
    }
    if let Some((i, r)) = ctl.rules.ask.and_then(|i| list.get(i).map(|r| (i, r))) {
        return ask(ui, ctl, p, list, i, r);
    }
    ctl.rules.ask = None;
    overview(ui, ctl, p, s, env);
}

/// Otra cosa en el mismo sitio: el foco vuelve a empezar.
fn changed_view(ui: &mut Ui, ctl: &mut Ctl) {
    ctl.clear_focus();
    ctl.close_menu();
    ui.request_repaint();
}

///
/// `dyn` y sin meterla en línea: se llama desde ocho sitios (D178).
#[inline(never)]
fn send(ctl: &mut Ctl, list: &[Rule], approve: Option<String>, change: &mut dyn FnMut(&mut Vec<Rule>)) {
    let mut rules = list.to_vec();
    change(&mut rules);
    ctl.rules.out = Some(RulesEdit { rules, approve });
}

/// Una tarjeta con estos textos enteros, uno debajo de otro (el primero, el
/// título), y `right` libre a la derecha.
pub(super) fn text_card(ui: &mut Ui, ctl: &Ctl, p: &mut Panel, lines: &[&str], right: f32) -> Rect {
    let c = ctl.c();
    let w = p.w - 2.0 * PAD - 36.0 - right;
    let styles: Vec<TextStyle> = (0..lines.len())
        .map(|i| match i {
            0 => TextStyle::new(14.0).color(c.text).wrap().top(),
            _ => TextStyle::new(12.0).color(c.text2).wrap().top(),
        })
        .collect();
    let heights: Vec<f32> = lines.iter().zip(&styles).map(|(l, st)| ui.c.measure(l, st, w).1.ceil()).collect();
    let h = heights.iter().sum::<f32>() + 3.0 * lines.len().saturating_sub(1) as f32;
    let r = p.free_card(ui, ctl, h.max(32.0) + 24.0);
    let mut y = r.y + (r.h - h) / 2.0;
    for ((l, st), h) in lines.iter().zip(&styles).zip(heights) {
        ui.c.text(l, Rect::new(r.x + 18.0, y, w, h + 1.0), st);
        y += h + 3.0;
    }
    // Varias tarjetas seguidas van juntas, como las filas de un grupo.
    p.y = r.bottom() + 4.0;
    r
}

// --- La lista --------------------------------------------------------------

fn problem_text(p: Problem) -> String {
    match p {
        Problem::File(FileError::Newer) => t!("The rules file is from a newer Notchi, so no rule runs.").to_string(),
        Problem::File(_) => t!("The rules file couldn't be read, so no rule runs.").to_string(),
        Problem::Skipped(n) => tf!("Rules left out because Notchi doesn't understand them: {n}", n = n),
    }
}

fn overview(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &Settings, env: &Env) {
    let view = &env.live.rules;
    let list = &view.rules;
    if let Some(problem) = view.problem {
        p.note(ui, ctl, &problem_text(problem));
        p.note(ui, ctl, t!("If you change a rule, a copy of the old file stays next to it."));
    }
    if list.is_empty() {
        p.note(ui, ctl, t!("There are no rules yet."));
    }
    let edit_w = button_w(ui, t!("Edit"));
    let toggle_w = switch_w(ui);
    for (i, r) in list.iter().enumerate() {
        let cond = r.cond.label();
        let title = if cond.is_empty() {
            r.when.label()
        } else {
            format!("{} · {cond}", r.when.label())
        };
        let mut info = Vec::new();
        if r.waits(&s.rules_ok) {
            info.push(t!("It opens something: Notchi asks before turning it on").to_string());
        } else if let Some(at) = view.ran.get(i).copied().flatten() {
            let f = notchi_core::locale::current();
            info.push(tf!("Last run: {time}", time = f.short_time_of(at.minute_of_day() as u16)));
        }
        if !r.when.cost().is_empty() {
            info.push(r.when.cost().to_string());
        }
        let (then, info) = (r.then_label(), info.join(" · "));
        let mut lines = vec![title.as_str(), then.as_str()];
        if !info.is_empty() {
            lines.push(&info);
        }
        let b = text_card(ui, ctl, p, &lines, edit_w + BTN_GAP + toggle_w + BTN_GAP);
        let slot = Rect::new(b.x, b.y, b.w - 18.0, b.h);
        let on = r.live(&s.rules_ok);
        if let Some(v) = toggle_switch(ui, ctl, wid_n("set.rule.on", i as u64), slot, on) {
            if v && r.waits(&s.rules_ok) {
                ctl.rules.ask = Some(i);
                changed_view(ui, ctl);
            } else {
                send(ctl, list, None, &mut |l| l[i].on = v);
            }
        }
        let edit = Rect::new(slot.right() - toggle_w - BTN_GAP - edit_w, b.y, edit_w, b.h);
        if link_button(ui, ctl, wid_n("set.rule.edit", i as u64), edit, t!("Edit")) {
            ctl.rules.draft = Some(Draft {
                at: Some(i),
                rule: r.clone(),
            });
            changed_view(ui, ctl);
        }
    }
    let r = p.card(ui, ctl, &[RowKind::Plain])[0];
    let press = if list.len() >= RULES_MAX { Press::Never } else { Press::Once };
    let mut line = Line::new(r, wid("set.rule.new"), t!("When something happens, do this"), None, ctl.c());
    if line.button(ui, ctl, t!("New rule"), press) {
        ctl.rules.draft = Some(Draft {
            at: None,
            rule: Rule::new(),
        });
        changed_view(ui, ctl);
    }
}

/// El segundo seguro (decisión 11): la regla entera, con las rutas sin
/// acortar, y la segunda pulsación que la enciende.
fn ask(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, list: &[Rule], i: usize, r: &Rule) {
    p.note(ui, ctl, t!("This rule opens something on your PC. Read it before turning it on."));
    let (when, cond) = (r.when.label(), r.cond.label());
    let mut then: Vec<String> = Vec::new();
    for s in &r.then {
        then.push(s.label());
    }
    let mut lines = vec![when.as_str()];
    if !cond.is_empty() {
        lines.push(&cond);
    }
    text_card(ui, ctl, p, &lines, 0.0);
    for t in &then {
        text_card(ui, ctl, p, &[t], 0.0);
    }
    if r.then.iter().any(|s| matches!(s, Step::Open(t) if !is_link(t))) {
        p.y += 8.0;
        p.note(
            ui,
            ctl,
            t!("Notchi doesn't open a program that needs administrator rights, or a downloaded one until you unblock it in its Properties."),
        );
    }
    let hit = foot(ui, ctl, p, &[("set.rule.yes", t!("Turn it on")), ("set.rule.no", t!("Cancel"))]);
    if hit.is_some() {
        if hit == Some(0) {
            send(ctl, list, Some(r.text()), &mut |l| l[i].on = true);
        }
        ctl.rules.ask = None;
        changed_view(ui, ctl);
    }
}

/// Los botones del pie, a la derecha; devuelve el pulsado.
#[inline(never)]
fn foot(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, list: &[(&'static str, &str)]) -> Option<usize> {
    let slot = Rect::new(p.x + PAD, p.y + 8.0, p.w - 2.0 * PAD, 32.0);
    let ids: Vec<_> = list.iter().map(|(id, l)| (wid(id), *l)).collect();
    p.y += 32.0 + 8.0 + 20.0;
    p.after_card = false;
    buttons(ui, ctl, slot, &ids)
}

// --- El editor -------------------------------------------------------------

/// Una fila con una lista desplegable. Devuelve lo elegido.
#[inline(never)]
pub(super) fn pick(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, id: WidgetId, title: &str, labels: &[&str], at: usize) -> Option<usize> {
    Line::next(ui, ctl, p, id, title).list(ui, ctl, labels, LIST_W, at)
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn count(
    ui: &mut Ui,
    ctl: &mut Ctl,
    p: &mut Panel,
    id: WidgetId,
    title: &str,
    value: u32,
    range: (u32, u32, u32),
    label: &str,
) -> Option<u32> {
    Line::next(ui, ctl, p, id, title).count(ui, ctl, value, range, label, LIST_W)
}

fn clock_label(m: u16) -> String {
    notchi_core::locale::current().short_time_of(m)
}

/// Dibuja el editor; `false` cuando se guarda o se cancela.
fn editor(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, list: &[Rule], d: &mut Draft) -> bool {
    p.note(ui, ctl, if d.at.is_some() { t!("Edit rule") } else { t!("New rule") });
    when_rows(ui, ctl, p, &mut d.rule.when);
    p.y += 12.0;
    cond_rows(ui, ctl, p, &mut d.rule.cond);
    p.y += 12.0;
    then_rows(ui, ctl, p, &mut d.rule.then);
    let ok = d.rule.valid();
    if !ok {
        p.after_card = false;
        p.y += 8.0;
        let why = if d.rule.then.iter().any(|s| matches!(s, Step::Open(_)) && !s.valid()) {
            t!("Write a full path, like C:\\Folder\\Program.exe, or a web address that starts with https://. Shortcuts and addresses of other PCs don't work.")
        } else {
            t!("Write the text of the notice.")
        };
        p.note(ui, ctl, why);
    }
    if let Some(i) = d.at.filter(|i| *i < list.len()) {
        if !this_rule(ui, ctl, p, list, d, i) {
            return false;
        }
    }
    let slot = Rect::new(p.x + PAD, p.y + 8.0, p.w - 2.0 * PAD, 32.0);
    let (save, cancel) = (t!("Save"), t!("Cancel"));
    let cancel_w = button_w(ui, cancel);
    let left = Rect::new(slot.x, slot.y, slot.w - cancel_w - BTN_GAP, slot.h);
    p.y += 32.0 + 8.0 + 20.0;
    p.after_card = false;
    if !ok {
        inert_button(ui, ctl, wid("set.rule.save"), left, save);
    } else if link_button(ui, ctl, wid("set.rule.save"), left, save) {
        store(ctl, list, d);
        return false;
    }
    !link_button(ui, ctl, wid("set.rule.cancel"), slot, cancel)
}

/// Guarda el borrador. Una que abre algo se guarda apagada y se pregunta:
/// solo la enciende la segunda pulsación, con la ruta entera a la vista.
fn store(ctl: &mut Ctl, list: &[Rule], d: &Draft) {
    let mut rule = d.rule.clone();
    for s in &mut rule.then {
        if let Step::Notice(t) = s {
            *t = t.trim().to_string();
        }
    }
    let same = d.at.and_then(|i| list.get(i)).is_some_and(|r| r.text() == rule.text());
    let at = d.at.filter(|i| *i < list.len()).unwrap_or(list.len());
    if rule.opens() && !same {
        if rule.on {
            ctl.rules.ask = Some(at);
        }
        rule.on = false;
    }
    send(ctl, list, None, &mut |l| match l.get_mut(at) {
        Some(r) => *r = rule.clone(),
        None => l.push(rule.clone()),
    });
}

/// La tarjeta para mover, copiar (`copy`, su rótulo) y eliminar la fila `i`
/// de `n`; `id`, el de los cuatro botones.
#[inline(never)]
pub(super) fn move_card(
    ui: &mut Ui,
    ctl: &mut Ctl,
    p: &mut Panel,
    id: &str,
    (i, n, max): (usize, usize, usize),
    copy: &str,
) -> Option<ListEdit> {
    p.y += 8.0;
    p.after_card = false;
    let r = p.card(ui, ctl, &[RowKind::Plain])[0];
    let mut list = Vec::new();
    if i > 0 {
        list.push((ListEdit::Up, t!("Move up")));
    }
    if i + 1 < n {
        list.push((ListEdit::Down, t!("Move down")));
    }
    if n < max {
        list.push((ListEdit::Add, copy));
    }
    let ids: Vec<_> = list.iter().map(|(m, l)| (wid_n(id, *m as u64), *l)).collect();
    let (w, del_w) = (buttons_w(ui, &ids), armed_w(ui, t!("Delete")));
    let inner = Rect::new(r.x + 18.0, r.y, r.w - 36.0, r.h);
    let hit = buttons(ui, ctl, Rect::new(inner.x, r.y, w, r.h), &ids).map(|k| list[k].0);
    let slot = Rect::new(inner.right() - del_w, r.y, del_w, r.h);
    let gone = armed_button(ui, ctl, wid_n(id, ListEdit::Delete as u64), slot, t!("Delete"));
    hit.or(gone.then_some(ListEdit::Delete))
}

/// Mover, duplicar y eliminar la que se edita. `false` si se cierra.
fn this_rule(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, list: &[Rule], d: &mut Draft, i: usize) -> bool {
    let hit = move_card(ui, ctl, p, "set.rule.do", (i, list.len(), RULES_MAX), t!("Duplicate"));
    match hit {
        Some(ListEdit::Up) => {
            send(ctl, list, None, &mut |l| l.swap(i, i - 1));
            d.at = Some(i - 1);
        }
        Some(ListEdit::Down) => {
            send(ctl, list, None, &mut |l| l.swap(i, i + 1));
            d.at = Some(i + 1);
        }
        // La copia nace apagada: dos iguales encendidas harían lo mismo dos
        // veces.
        Some(ListEdit::Add) => send(ctl, list, None, &mut |l| {
            let copy = Rule { on: false, ..l[i].clone() };
            l.insert(i + 1, copy);
        }),
        Some(ListEdit::Delete) => send(ctl, list, None, &mut |l| {
            l.remove(i);
        }),
        None => {}
    }
    !matches!(hit, Some(ListEdit::Add | ListEdit::Delete))
}

fn when_rows(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, when: &mut Trigger) {
    let labels: Vec<&str> = TRIGGERS.iter().map(|(.., l)| l.get()).collect();
    if let Some(i) = pick(ui, ctl, p, wid("set.rule.when"), t!("When"), &labels, when.index()) {
        *when = TRIGGERS[i].0;
    }
    match *when {
        Trigger::At(m) => {
            let v = count(ui, ctl, p, wid("set.rule.at"), t!("Time"), m as u32, (0, 1435, 5), &clock_label(m));
            *when = Trigger::At(v.unwrap_or(m as u32) as u16);
        }
        Trigger::Every(n) => {
            let label = minutes(n as u64);
            let v = count(ui, ctl, p, wid("set.rule.every"), t!("Every"), n as u32, (5, 720, 5), &label);
            *when = Trigger::Every(v.unwrap_or(n as u32) as u16);
        }
        Trigger::BatteryBelow(b) => {
            let v = count(ui, ctl, p, wid("set.rule.below"), t!("Below"), b as u32, (5, 95, 5), &percent(b));
            *when = Trigger::BatteryBelow(v.unwrap_or(b as u32) as u8);
        }
        _ => {}
    }
    if !when.cost().is_empty() {
        p.after_card = false;
        p.y += 4.0;
        p.note(ui, ctl, when.cost());
        p.y -= 12.0;
    }
}

fn cond_rows(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, cond: &mut Cond) {
    // Entre dos horas.
    let mut line = Line::next(ui, ctl, p, wid("set.rule.hours"), t!("Only between two times"));
    if let Some(on) = line.switch(ui, ctl, cond.hours.is_some()) {
        cond.hours = on.then_some((540, 1080));
    }
    if let Some((a, b)) = &mut cond.hours {
        for (id, title, m) in [("set.rule.from", t!("From"), a), ("set.rule.to", t!("Until"), b)] {
            if let Some(v) = count(ui, ctl, p, wid(id), title, *m as u32, (0, 1425, 15), &clock_label(*m)) {
                *m = v as u16;
            }
        }
    }
    let line = Line::next(ui, ctl, p, wid("set.rule.day"), t!("Only on these days"));
    day_row(ui, ctl, line, &mut cond.days);
    // Enchufado o con batería, y el perfil.
    let power = |x: Option<bool>| x.map_or(t!("Always"), power_label);
    let all = [None, Some(true), Some(false)];
    Line::next(ui, ctl, p, wid("set.rule.power"), t!("Only when the PC is")).choose(ui, ctl, &all, power, &mut cond.power);
    let title = |x: Option<Profile>| x.map_or(t!("Always"), Profile::title);
    let all: Vec<_> = std::iter::once(None).chain(Profile::ALL.map(Some)).collect();
    Line::next(ui, ctl, p, wid("set.rule.profile"), t!("Only with the profile")).choose(ui, ctl, &all, title, &mut cond.profile);
}

/// Los días: ninguno marcado, todos. Los de las reglas y los de los
/// recordatorios (D194).
#[inline(never)]
pub(super) fn day_row(ui: &mut Ui, ctl: &mut Ctl, mut line: Line, days: &mut u8) {
    let f = notchi_core::locale::current();
    let w = 7.0 * DAY_W + 6.0 * DAY_GAP;
    let slot = line.place(ui, w);
    for (i, day) in f.week_order().into_iter().enumerate() {
        let b = Rect::new(slot.right() - w + i as f32 * (DAY_W + DAY_GAP), slot.y, DAY_W, slot.h);
        if link_button(ui, ctl, wid_in(line.id, "", day as u64), b, f.days_short[day as usize].as_str()) {
            *days ^= 1 << day;
        }
        if *days >> day & 1 == 1 {
            ui.c.stroke_rrect(
                Rect::new(b.x + 1.0, b.center().y - 15.0, DAY_W - 2.0, 30.0),
                3.0,
                line.c.selected,
                2.0,
            );
        }
    }
}

fn then_rows(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, then: &mut Vec<Step>) {
    let labels: Vec<&str> = STEPS.iter().map(|(_, l)| l.get()).collect();
    let (mut gone, many) = (None, then.len() > 1);
    let remove = t!("Remove");
    for (i, step) in then.iter_mut().enumerate() {
        let title = if i == 0 { t!("Do this") } else { t!("And then") };
        let id = |n: u64| wid_n("set.rule.step", (i as u64) << 8 | n);
        if let Some(k) = pick(ui, ctl, p, id(0), title, &labels, step.index()) {
            *step = STEPS[k].0.clone();
        }
        value_row(ui, ctl, p, step, i, &id);
        if many {
            let slot = Rect::new(p.x + PAD, p.y + 4.0, p.w - 2.0 * PAD, 32.0);
            if link_button(ui, ctl, id(9), slot, remove) {
                gone = Some(i);
            }
            p.y += 32.0 + 16.0;
        }
    }
    if let Some(i) = gone {
        then.remove(i);
        ui.request_repaint();
    }
    if then.len() < STEPS_MAX {
        let slot = Rect::new(p.x + PAD, p.y + 4.0, p.w - 2.0 * PAD, 32.0);
        if link_button(ui, ctl, wid("set.rule.more"), slot, t!("Do something else too")) {
            then.push(Step::Sound(notchi_core::notify::Sound::Reminder));
            ui.request_repaint();
        }
        p.y += 32.0 + 8.0;
    }
}

/// El valor de una cosa que lo lleva: la página, el texto, la ruta…
fn value_row(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, step: &mut Step, i: usize, id: &dyn Fn(u64) -> WidgetId) {
    let on_off = |on: bool| if on { t!("Turn on") } else { t!("Turn off") };
    match step {
        Step::Do(Action::Page(n)) => {
            let labels: Vec<&str> = PAGE_KEYS.iter().map(|k| page_title(k)).collect();
            if let Some(k) = pick(ui, ctl, p, id(1), t!("Page"), &labels, *n as usize) {
                *n = k as u8;
            }
        }
        Step::Do(_) => {}
        Step::Water(ml) => {
            let (range, label) = ((WATER_RANGE.0, WATER_RANGE.1, 50), fmt_amount(*ml));
            if let Some(v) = count(ui, ctl, p, id(1), t!("Amount"), *ml, range, &label) {
                *ml = v;
            }
        }
        Step::Alerts(on) => {
            Line::next(ui, ctl, p, id(1), t!("Do not disturb")).choose(ui, ctl, &[true, false], on_off, on);
        }
        Step::Profile(x) => {
            Line::next(ui, ctl, p, id(1), t!("Profile")).choose(ui, ctl, &Profile::ALL, Profile::title, x);
        }
        Step::Skin(x) => {
            Line::next(ui, ctl, p, id(1), t!("Style")).choose(ui, ctl, &SKINS.map(|(_, s)| s), style_name, x);
        }
        Step::Switch(n, on) => {
            let labels: Vec<&str> = SWITCHES.iter().map(|(_, l, _)| l.get()).collect();
            if let Some(k) = pick(ui, ctl, p, id(1), t!("What"), &labels, *n as usize) {
                *n = k as u8;
            }
            Line::next(ui, ctl, p, id(2), t!("Do")).choose(ui, ctl, &[true, false], on_off, on);
        }
        Step::Sound(x) => {
            if Line::next(ui, ctl, p, id(1), t!("Sound")).choose(ui, ctl, SOUNDS, |x| x.label(), x) {
                crate::services::sound::play(*x);
            }
        }
        Step::Notice(text) => {
            let r = p.one(ui, ctl);
            let field = Rect::new(r.x + 18.0, r.center().y - 15.0, r.w - 36.0, 30.0);
            let look = field_look(ctl);
            ctl.text_field(ui, id(1), field, text, t!("Text of the notice"), NOTICE_MAX, &look);
        }
        Step::Open(target) => {
            let r = p.one(ui, ctl);
            let browse = t!("Browse…");
            let w = button_w(ui, browse);
            let slot = Rect::new(r.right() - 18.0 - w, r.y, w, r.h);
            let field = Rect::new(r.x + 18.0, r.center().y - 15.0, slot.x - r.x - 18.0 - BTN_GAP, 30.0);
            let look = field_look(ctl);
            ctl.text_field(ui, id(1), field, target, t!("Path or web address"), OPEN_MAX, &look);
            if link_button(ui, ctl, id(2), slot, browse) {
                ctl.request = Some(FileRequest::PickTarget(i as u8));
            }
        }
    }
}

// --- Órdenes desde fuera ---------------------------------------------------

/// Cómo se usan `--do` y `--list-actions`, con la lista entera y Copiar.
pub(super) fn commands(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel) {
    let list = notchi_core::command::commands();
    let r = p.card(ui, ctl, &[RowKind::TwoLine])[0];
    let sub = Some(t!("Copy the list to a script or a shortcut"));
    let mut line = Line::new(r, wid("set.commands.copy"), "notchi.exe --do <…>", sub, ctl.c());
    if line.button(ui, ctl, t!("Copy"), Press::Once) {
        let lines: Vec<String> = list.iter().map(|c| format!("notchi.exe --do {c}")).collect();
        ui.input.copy_out = Some(lines.join("\r\n"));
        ctl.notice = Some(Notice {
            text: t!("List copied.").to_string(),
            undo: None,
        });
    }
    let st = TextStyle::new(12.0).color(ctl.c().text2);
    let half = list.len().div_ceil(2);
    let box_ = p.free_card(ui, ctl, half as f32 * 18.0 + 24.0);
    for (i, c) in list.iter().enumerate() {
        let (col, line) = (i / half, i % half);
        let x = box_.x + 18.0 + col as f32 * (box_.w - 36.0) / 2.0;
        ui.c.text(
            c,
            Rect::new(x, box_.y + 12.0 + line as f32 * 18.0, (box_.w - 36.0) / 2.0 - 8.0, 18.0),
            &st,
        );
    }
    p.note(
        ui,
        ctl,
        t!("Only what is in this list can be asked from outside. Opening programs, notices and sounds are left to your rules."),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_that_could_not_be_saved_comes_back_in_its_place() {
        let draft = Draft {
            at: Some(2),
            rule: Rule {
                then: vec![Step::Notice("lo que costó escribir".into())],
                ..Rule::new()
            },
        };
        // Guardar cierra el editor y puede dejar la pregunta esperando.
        let sent = |saved| {
            let mut r = RulesUi {
                ask: Some(2),
                sent: Some(draft.clone()),
                ..Default::default()
            };
            r.settled(saved);
            (r.draft.clone(), r.ask)
        };
        assert_eq!(sent(false), (Some(draft.clone()), None));
        assert_eq!(sent(true), (None, Some(2)));
        // Subirla la deja abierta en su puesto nuevo; si no se guardó, en el
        // de antes: Guardar no puede pisar otra.
        let moved = Draft {
            at: Some(1),
            ..draft.clone()
        };
        let mut r = RulesUi {
            draft: Some(moved),
            sent: Some(draft.clone()),
            ..Default::default()
        };
        r.settled(false);
        assert_eq!(r.draft, Some(draft));
        // Sin nada enviado no se toca lo que se está escribiendo.
        r.settled(false);
        assert_eq!(r.draft.as_ref().map(|d| d.at), Some(Some(2)));
    }
}
