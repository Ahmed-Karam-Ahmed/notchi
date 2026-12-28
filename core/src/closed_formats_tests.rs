use super::*;
use crate::closed_layout::ClosedSettings;
use serde_json::json;

const EVERY: [Piece; 13] = [
    Piece::DateTime,
    Piece::Battery,
    Piece::Song,
    Piece::Pomodoro,
    Piece::PomodoroSeconds,
    Piece::Water,
    Piece::Tasks,
    Piece::DeviceBattery,
    Piece::Resource(Kind::Cpu),
    Piece::Resource(Kind::Memory),
    Piece::Resource(Kind::Network),
    Piece::Resource(Kind::Disk),
    Piece::Resource(Kind::Space),
];

fn coffee() -> Counter {
    Counter {
        id: 7,
        unit: "tazas".into(),
        goal: 5,
        ..Counter::default()
    }
}

fn with(p: Piece, f: Format) -> Settings {
    let mut s = Settings::default();
    s.counters = vec![coffee()];
    s.closed.formats.set(p, f);
    s
}

#[test]
fn every_piece_with_formats_starts_with_the_usual_one() {
    let mine: Vec<Piece> = Piece::ALL.iter().map(|p| p.0).filter(|p| !all_of(*p).is_empty()).collect();
    assert_eq!(mine.len(), EVERY.len());
    assert!(EVERY.iter().all(|p| mine.contains(p)));
    for p in EVERY {
        assert_eq!(all_of(p)[0], Format::Full, "{p:?}");
        assert!(all_of(p).len() > 1, "{p:?}");
        assert_eq!(Formats::default().get(p), Format::Full);
    }
}

#[test]
fn only_what_is_not_usual_is_saved_and_the_order_does_not_matter() {
    let (cpu, coffee) = (Piece::Resource(Kind::Cpu), Piece::Counter(7));
    let mut a = Formats::default();
    assert_eq!(serde_json::to_value(a).unwrap(), json!({}));
    a.set(coffee, Format::OfTotal);
    a.set(cpu, Format::Icon);
    a.set(Piece::Tasks, Format::Number);
    let mut b = Formats::default();
    b.set(Piece::Tasks, Format::Icon);
    b.set(Piece::Tasks, Format::Number);
    b.set(cpu, Format::Icon);
    b.set(coffee, Format::OfTotal);
    assert_eq!(a, b);
    let v = serde_json::to_value(a).unwrap();
    assert_eq!(v, json!({"tasks": "number", "cpu": "icon", "counter=7": "of_total"}));
    assert_eq!(Formats::from_value(Some(&v)), a);
    a.set(cpu, Format::Full);
    assert_eq!(a.get(cpu), Format::Full);
    assert!(serde_json::to_value(a).unwrap().get("cpu").is_none());
}

#[test]
fn what_is_not_known_or_does_not_match_is_the_usual_one() {
    let v = json!({"cpu": "hologram", "gpu": "icon", "time": "icon", "song": "ring_figure", "memory": 3, "disk": "number"});
    let f = Formats::from_value(Some(&v));
    assert_eq!(serde_json::to_value(f).unwrap(), json!({"disk": "number"}));
    for v in [json!(null), json!([]), json!("x")] {
        assert_eq!(Formats::from_value(Some(&v)), Formats::default());
    }
    assert_eq!(Formats::from_value(None), Formats::default());
}

#[test]
fn every_piece_and_every_counter_fit() {
    let mut f = Formats::default();
    let counters = (1..=COUNTERS_MAX as u32).map(Piece::Counter);
    for p in EVERY.into_iter().chain(counters.clone()) {
        f.set(p, all_of(p)[1]);
    }
    for p in EVERY.into_iter().chain(counters) {
        assert_eq!(f.get(p), all_of(p)[1], "{p:?}");
    }
    let kept = f.only(|p| !matches!(p, Piece::Counter(id) if id != 3));
    assert_eq!(kept.chosen().count(), EVERY.len() + 1);
}

#[test]
fn a_battery_in_each_format() {
    let of = |f| battery(f, 80, "Ratón");
    let pct = percent(80);
    assert_eq!(of(Format::Full), Said::RING);
    assert_eq!(of(Format::Figure), Said::plain(pct.clone()));
    assert_eq!(of(Format::Number).text, "80");
    assert_eq!((of(Format::Icon).mark, of(Format::Icon).text), (Mark::Icon, pct.clone()));
    assert_eq!(of(Format::RingFigure).mark, Mark::Ring);
    let named = of(Format::Named);
    assert_eq!((named.text, named.less), (format!("Ratón {pct}"), vec![pct]));
}

#[test]
fn a_counter_in_each_format() {
    let c = coffee();
    let text = |f| counter(f, &c, 3).text;
    assert_eq!(text(Format::Figure), "3 tazas");
    assert_eq!(text(Format::Number), "3");
    assert_eq!(text(Format::OfTotal), "3/5");
    assert_eq!(text(Format::Percent), percent(60));
    // La unidad la escribe el usuario: si no cabe, el número solo.
    assert_eq!(counter(Format::Icon, &c, 3).less, ["3 tazas", "3"]);
    assert_eq!(counter(Format::Figure, &c, 3).less, ["3"]);
    // Sin objetivo no hay de qué.
    let free = Counter { goal: 0, ..coffee() };
    for f in [Format::OfTotal, Format::Percent] {
        assert_eq!(counter(f, &free, 3).text, "3 tazas");
    }
    // Pasado de largo no llega a más de 100.
    assert_eq!(counter(Format::Percent, &c, 50).text, percent(100));
    let s = Settings::default();
    let water = s.counter(WATER).unwrap();
    let w = counter(Format::OfTotal, &water, 750);
    assert_eq!(w.text, format!("0,75 L de {}", water.amount(water.goal)));
    assert_eq!(w.less, ["0,75 L"]);
}

#[test]
fn tasks_timers_songs_and_dates() {
    assert_eq!(tasks(Format::Full, 2, 5), Said::plain("3 por hacer".into()));
    assert_eq!(tasks(Format::Number, 2, 5).text, "3");
    assert_eq!(tasks(Format::OfTotal, 2, 5).text, "2/5");
    let time = |f| timer(f, "25 min".into(), 25, "Concentración");
    assert_eq!(time(Format::Full), Said::plain("25 min".into()));
    assert_eq!(time(Format::Number).text, "25");
    assert_eq!(time(Format::Named).text, "Concentración 25 min");
    assert_eq!(time(Format::Named).less, ["25 min"]);
    assert_eq!(time(Format::Icon).mark, Mark::Icon);
    for (f, want) in [
        (Format::Full, "Título"),
        (Format::ArtistTitle, "Artista – Título"),
        (Format::TitleArtist, "Título – Artista"),
        (Format::Artist, "Artista"),
    ] {
        assert_eq!(song(f, "Título", "Artista"), want);
        assert_eq!(song(f, "Título", " "), "Título", "sin artista, el título");
    }
    for (f, want) in [
        (Format::Full, "mar 3 nov · 18:55"),
        (Format::TimeFirst, "18:55 · mar 3 nov"),
        (Format::Space, "mar 3 nov 18:55"),
        (Format::Comma, "mar 3 nov, 18:55"),
    ] {
        assert_eq!(date_time(f, "mar 3 nov", "18:55"), want);
    }
}

#[test]
fn a_list_never_says_the_same_twice() {
    for p in EVERY.into_iter().chain([Piece::Counter(7)]) {
        let s = with(p, Format::Full);
        let all = offered(p, &s);
        let said: Vec<String> = all.iter().map(|f| label(p, *f, &s)).collect();
        for (i, a) in said.iter().enumerate() {
            assert!(!a.is_empty() && !said[i + 1..].contains(a), "{p:?}: {said:?}");
        }
    }
}

#[test]
fn a_counter_offers_only_what_says_something() {
    let mut s = with(Piece::Counter(7), Format::Full);
    assert_eq!(offered(Piece::Counter(7), &s).len(), 7);
    (s.counters[0].unit, s.counters[0].goal) = (String::new(), 0);
    let few = offered(Piece::Counter(7), &s);
    assert_eq!(few, [Format::Full, Format::RingFigure, Format::Icon, Format::Figure]);
    // El elegido sigue en la lista, aunque ya no diga nada distinto.
    s.closed.formats.set(Piece::Counter(7), Format::Percent);
    assert!(offered(Piece::Counter(7), &s).contains(&Format::Percent));
    assert!(!offered(Piece::Water, &s).contains(&Format::Number));
    assert!(offered(Piece::Time, &s).is_empty() && offered(Piece::Nothing, &s).is_empty());
}

#[test]
fn a_label_says_the_drawing_it_cannot_show() {
    let cpu = Piece::Resource(Kind::Cpu);
    let s = Settings::default();
    let pct = percent(42);
    assert_eq!(label(cpu, Format::Full, &s), format!("CPU {pct}"));
    assert_eq!(label(cpu, Format::Icon, &s), format!("Icono · {pct}"));
    assert_eq!(label(cpu, Format::IconNumber, &s), "Icono · 42");
    assert_eq!(label(Piece::Battery, Format::Full, &s), "Anillo");
    assert_eq!(label(Piece::Battery, Format::RingFigure, &s), format!("Anillo · {}", percent(72)));
}

#[test]
fn the_closed_notch_keeps_its_formats() {
    let mut c = ClosedSettings::default();
    c.formats.set(Piece::Tasks, Format::Number);
    let v = serde_json::to_value(c).unwrap();
    assert_eq!(v["formats"], json!({"tasks": "number"}));
    assert_eq!(ClosedSettings::from_value(&v), c);
    // Quitar piezas mientras dura el ahorro no los toca.
    assert_eq!(c.without_resources().formats, c.formats);
}
