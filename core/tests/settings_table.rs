//! La tabla de Configuración volcada a texto (D600): cada fila de `ENTRIES`
//! (con lo que escribe cada uno de sus valores) y cada sección, contra
//! `tests/settings/ref`.

mod common;

use notchi_core::actions::Action;
use notchi_core::addon;
use notchi_core::closed_formats;
use notchi_core::i18n::{self, Lang};
use notchi_core::notify::Sound;
use notchi_core::settings::Settings;
use notchi_core::settings_edit::{at, changed_keys, json};
use notchi_core::settings_schema::{blocks, entries, piece_labels, section_keys, value_text, Block, Control, Entry, Section};
use notchi_core::skin::color_labels;
use std::fmt::Write;

/// Lo que cambia en los ajustes al pasar de `before` a `after`.
fn written(before: &Settings, after: &Settings) -> String {
    let now = json(after);
    let parts: Vec<String> = changed_keys(before, after)
        .into_iter()
        .map(|k| format!(" {k}={}", at(&now, k).map_or("-".into(), |v| v.to_string())))
        .collect();
    parts.concat()
}

fn control(out: &mut String, e: &Entry, s: &Settings) {
    let mut set = |name: String, change: &dyn Fn(&mut Settings)| {
        let mut t = s.clone();
        change(&mut t);
        writeln!(out, "  set {name}:{}", written(s, &t)).unwrap();
    };
    let kind = match e.control {
        Control::Switch { get, set: put } => {
            set((!get(s)).to_string(), &|t| put(t, !get(s)));
            "switch".to_string()
        }
        Control::Choice { labels, set: put, .. } => {
            let labels = labels();
            for i in 0..labels.len() {
                set(i.to_string(), &|t| put(t, i));
            }
            format!("choice {labels:?}")
        }
        Control::Piece { swap, field } => {
            let labels = piece_labels(s, swap);
            format!("piece swap={swap} {labels:?} field={:?}", field(&mut s.clone()))
        }
        Control::Format { field } => {
            let p = *field(&mut s.clone());
            let all = closed_formats::offered(p, s);
            let labels: Vec<String> = all.iter().map(|f| closed_formats::label(p, *f, s)).collect();
            for f in all {
                set(f.name().to_string(), &|t| t.closed.formats.set(p, f));
            }
            format!("format {labels:?}")
        }
        Control::Stepper {
            range, set: put, label, ..
        } => {
            let (min, max, step) = range(s);
            for v in [min, max] {
                set(v.to_string(), &|t| put(t, v));
            }
            format!("stepper {min}..{max} step {step} label {:?}", label(s))
        }
        Control::Slider { range, set: put, .. } => {
            for v in [range.0, range.1] {
                set(v.to_string(), &|t| put(t, v));
            }
            format!("slider {}..{} step {}", range.0, range.1, range.2)
        }
        Control::Text { max, field, placeholder } => {
            set("x".into(), &|t| *field(t) = "x".into());
            format!("text max {} placeholder {:?}", max(s), placeholder())
        }
        Control::Color { accent, field } => {
            set("#123456".into(), &|t| *field(t) = "#123456".into());
            format!("color accent={accent} {:?}", color_labels(accent))
        }
        Control::Custom(row) => format!("custom {row:?}"),
        Control::Link(to) => format!("link {to}"),
        Control::Special => "special".to_string(),
    };
    writeln!(out, "  control: {kind}").unwrap();
}

#[test]
fn entries_table() {
    let _alone = addon::scoped(false);
    let _english = i18n::scoped(Lang::EN);
    let s = Settings::default();
    let stock = json(&s);
    let mut out = String::new();
    for e in entries() {
        writeln!(out, "{}", e.id).unwrap();
        writeln!(out, "  keys: {:?}", e.keys).unwrap();
        writeln!(out, "  section: {} layer: {:?}", e.section.key(), e.layer).unwrap();
        writeln!(out, "  title: {:?}", e.title.text(&s)).unwrap();
        if let Some(t) = &e.subtitle {
            writeln!(out, "  subtitle: {:?}", t.text(&s)).unwrap();
        }
        if let Some(g) = e.icon {
            writeln!(out, "  icon: {g:?}").unwrap();
        }
        if let Some(w) = e.words {
            writeln!(out, "  words: {:?}", w.get()).unwrap();
        }
        if let Some(n) = e.needs {
            writeln!(out, "  needs: {} why {:?}", (n.on)(&s), n.why.text(&s)).unwrap();
        }
        for k in e.keys {
            writeln!(out, "  json {k}={}", at(&stock, k).map_or("-".into(), |v| v.to_string())).unwrap();
        }
        if let Some(v) = e.default_value() {
            writeln!(out, "  default: {v:?} shown {:?}", value_text(e, &s)).unwrap();
        }
        control(&mut out, e, &s);
    }
    common::check("settings/ref/entries.txt", out.as_bytes());
}

#[test]
fn sections_table() {
    let _alone = addon::scoped(false);
    let _english = i18n::scoped(Lang::EN);
    let s = Settings::default();
    let shown = Section::visible();
    let mut out = String::new();
    for section in Section::ALL {
        writeln!(out, "{}", section.key()).unwrap();
        writeln!(out, "  title: {:?} group: {:?}", section.title(), section.group().title()).unwrap();
        writeln!(out, "  visible: {}", shown.contains(&section)).unwrap();
        writeln!(out, "  reset: {:?}", section_keys(section)).unwrap();
        for block in blocks(section) {
            match block {
                Block::Header(t) => writeln!(out, "  header {:?}", t.get()),
                Block::Card(ids) => writeln!(out, "  card {ids:?}"),
                Block::Note(t, when) => writeln!(out, "  note {:?} when {:?}", t.get(), when.map(|f| f(&s))),
                Block::Special(kind, ids) => writeln!(out, "  special {kind:?} {ids:?}"),
            }
            .unwrap();
        }
    }
    common::check("settings/ref/sections.txt", out.as_bytes());
}

/// Qué opción enseña cada lista con un valor que no ofrece (D600). Las demás
/// no pueden tenerlo: ofrecen todos los de su enum, y cada uno es el suyo.
#[test]
fn a_choice_with_an_unknown_value_shows_the_same_option() {
    type Change = fn(&mut Settings);
    let unknown: [(&str, Change, usize); 11] = [
        ("set.right_click", |s| s.actions.right_click = Action::LookBack, 0),
        ("set.middle_click", |s| s.actions.middle_click = Action::LookBack, 0),
        ("set.double_click", |s| s.actions.double_click = Action::LookBack, 0),
        ("set.workdays", |s| s.workdays = 0b10, 5),
        ("set.al.sound", |s| s.alerts.sound = Sound::Off, 0),
        ("set.al.sound", |s| s.alerts.sound = Sound::General, 0),
        ("set.mascot.after", |s| s.mascot_after_s = 100, 2),
        ("set.mascot.after", |s| s.mascot_after_s = 0, 2),
        ("set.res.view", |s| s.resources.view = "nope".into(), 0),
        ("set.res.every", |s| s.resources.every_s = 7, 0),
        ("set.res.closed_every", |s| s.resources.closed_every_s = 7, 0),
    ];
    let _english = i18n::scoped(Lang::EN);
    for e in entries() {
        let Control::Choice { labels, get, set } = e.control else {
            continue;
        };
        for i in 0..labels().len() {
            let mut s = Settings::default();
            set(&mut s, i);
            assert_eq!(get(&s), i, "{}: la opción {i} no es la suya", e.id);
        }
        for (_, change, shown) in unknown.iter().filter(|(id, ..)| *id == e.id) {
            let mut s = Settings::default();
            change(&mut s);
            assert_eq!(get(&s), *shown, "{}", e.id);
        }
    }
    assert!(unknown.iter().all(|(id, ..)| entries().iter().any(|e| e.id == *id)));
}
