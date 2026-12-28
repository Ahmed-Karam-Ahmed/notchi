//! Los tests de `rules` (plan de Configuración, focos 5 y 6 de la fase 10).

use super::*;
use crate::i18n::{scoped, Lang};
use serde_json::json;

const TARGET: &str = r"C:\Windows\System32\where.exe";

fn rule(when: Trigger, then: &[&str]) -> Rule {
    Rule {
        on: true,
        when,
        cond: Cond::default(),
        then: then.iter().map(|s| Step::from_name(s).unwrap_or_else(|| panic!("{s}"))).collect(),
    }
}

fn ctx() -> Context {
    // Un miércoles a las diez, con el cargador.
    Context {
        minute: 600,
        weekday: 3,
        on_battery: false,
        profile: Some(Profile::Notchi),
    }
}

fn file(rules: serde_json::Value) -> Vec<u8> {
    json!({ "notchi": "rules", "version": 1, "rules": rules }).to_string().into_bytes()
}

// --- Nombres ---------------------------------------------------------------

#[test]
fn trigger_names_round_trip() {
    for (t, ..) in TRIGGERS {
        assert_eq!(Trigger::from_name(&t.to_string()), Some(*t), "{t}");
    }
    for t in [
        Trigger::At(0),
        Trigger::At(1439),
        Trigger::Every(1),
        Trigger::Every(720),
        Trigger::BatteryBelow(5),
    ] {
        assert_eq!(Trigger::from_name(&t.to_string()), Some(t), "{t}");
    }
    assert_eq!(Trigger::At(570).to_string(), "time=09:30");
}

#[test]
fn odd_triggers_are_not_triggers() {
    for s in [
        "",
        "nope",
        "time=",
        "time=24:00",
        "time=9:60",
        "time=-1:00",
        "time=0930",
        "time=+9:30",
        "every=0",
        "every=-5",
        "every=721",
        "every=99999999999",
        "battery.below=0",
        "battery.below=100",
        "START",
        "start ",
        "time=09:30:00",
    ] {
        assert_eq!(Trigger::from_name(s), None, "{s:?}");
    }
}

#[test]
fn step_names_round_trip() {
    for (s, _) in STEPS {
        // Los que llevan texto nacen vacíos en el editor: ahí no valen.
        if !matches!(s, Step::Notice(_) | Step::Open(_)) {
            assert_eq!(Step::from_name(&s.to_string()).as_ref(), Some(s), "{s}");
        }
    }
    for n in [
        "water.add=50",
        "water.add=1000",
        "dnd=on",
        "dnd=off",
        "profile=light",
        "skin=liquid",
        "on=music",
        "off=mascot",
        "notice=Estira la espalda = 5 min",
        "sound=mail",
        "page=water",
        "open=https://example.com/a?b=c",
    ] {
        assert_eq!(Step::from_name(n).unwrap_or_else(|| panic!("{n}")).to_string(), n);
    }
    let open = format!("open={TARGET}");
    assert_eq!(Step::from_name(&open), Some(Step::Open(TARGET.into())));
}

#[test]
fn odd_steps_are_not_steps() {
    let long = format!("notice={}", "x".repeat(NOTICE_MAX + 1));
    for s in [
        "",
        "nothing",
        "settings.open",
        "todo.new",
        "Minimal",
        "NextMonitor",
        "water.add=-5",
        "water.add=0",
        "water.add=49",
        "water.add=1001",
        "water.add=1e3",
        "water.add=+250",
        "dnd=maybe",
        "profile=root",
        "skin=",
        "on=lyrics",
        "on=clipboard",
        "off=clipboard",
        "on=capture",
        "notice=",
        "notice=   ",
        "notice=a\nb",
        "notice=a\u{202e}b",
        long.as_str(),
        "sound=general",
        "sound=off",
        "sound=C:\\x.wav",
        "open=",
        "page=apps",
        "launch=calc",
    ] {
        assert_eq!(Step::from_name(s), None, "{s:?}");
    }
}

// --- Rutas y enlaces -------------------------------------------------------

#[test]
fn only_plain_local_paths_and_web_links_can_be_opened() {
    for s in [
        TARGET,
        r"D:\Mis cosas\música.m3u",
        r"c:\a",
        r"C:\carpeta\",
        "https://example.com",
        "HTTP://example.com:8080/a%20b?c=d#e",
    ] {
        assert!(openable(s), "{s}");
    }
    for s in [
        "",
        " ",
        "calc",
        "calc.exe",
        r"\\servidor\recurso\a.exe",
        "//servidor/a.exe",
        r"\\?\C:\a.exe",
        r"\\.\pipe\a",
        r"C:a.exe",
        r"C:\",
        r"C:\a\..\b.exe",
        r"C:\a\.\b.exe",
        r"C:/a/b.exe",
        r"C:\a\\b.exe",
        r#"C:\a.exe" -x"#,
        r"C:\a.exe|b",
        r"C:\a?.exe",
        r"C:\a*.exe",
        r"C:\a.txt:oculto",
        r"C:\a.exe ",
        r"C:\a.exe.",
        r" C:\a.exe",
        "C:\\a\n.exe",
        "C:\\a\u{202e}fdp.exe",
        "C:\\a\u{200b}.exe",
        // Otros que no se ven o que cambian el de al lado.
        "C:\\a\u{3164}.exe",
        "C:\\a\u{034f}.exe",
        "C:\\a\u{fe00}.exe",
        "C:\\a\u{fe0f}.exe",
        r"%WINDIR%\a.exe",
        "file:///C:/a.exe",
        "javascript:alert(1)",
        "ms-settings:",
        "shell:startup",
        "ftp://example.com/a",
        "https://",
        "https:///a",
        "https://usuario@example.com",
        "https://example.com/ a",
        "https://exámple.com",
        "https://example.com/\"a",
        r"https://example.com\a",
        // Lo que se lee no es lo que se abre, o Windows lo abre como
        // administrador.
        r"C:\a.lnk",
        r"C:\a.URL",
        r"C:\a.pif",
        r"C:\Windows\System32\services.msc",
        r"C:\a.msi",
        r"C:\a.reg",
        r"C:\a.cpl",
        r"C:\a.appref-ms",
        r"C:\a.settingcontent-ms",
        r"C:\a.lnk\",
        r"C:\a.msu",
        r"C:\a.appinstaller",
        r"C:\a.msixbundle",
        r"C:\a.appx",
        r"C:\a.AppxBundle",
        r"C:\a.scr",
        r"C:\a.evtx",
        r"C:\a.blg",
        r"C:\a.perfmoncfg",
        r"C:\a.resmoncfg",
        r"C:\a.vhd",
        r"C:\a.vhdx",
    ] {
        assert!(!openable(s), "{s:?}");
    }
    assert!(!openable(&format!(r"C:\{}", "a".repeat(OPEN_MAX))));
}

// --- El si -----------------------------------------------------------------

#[test]
fn hours_may_cross_midnight() {
    let at = |from, to, minute| {
        Cond {
            hours: Some((from, to)),
            ..Cond::default()
        }
        .holds(&Context { minute, ..ctx() })
    };
    assert!(at(540, 1080, 540) && at(540, 1080, 1079) && !at(540, 1080, 1080) && !at(540, 1080, 0));
    assert!(at(1320, 420, 1320) && at(1320, 420, 0) && at(1320, 420, 419) && !at(1320, 420, 420) && !at(1320, 420, 800));
    assert!(at(600, 600, 3), "la misma hora dos veces es todo el día");
}

#[test]
fn days_power_and_profile() {
    let c = Cond {
        days: 0b011_1110,
        power: Some(false),
        profile: Some(Profile::Light),
        ..Cond::default()
    };
    let now = Context {
        profile: Some(Profile::Light),
        on_battery: true,
        ..ctx()
    };
    assert!(c.holds(&now));
    assert!(!c.holds(&Context { weekday: 0, ..now }), "domingo");
    assert!(!c.holds(&Context { on_battery: false, ..now }));
    assert!(!c.holds(&Context { profile: None, ..now }));
    assert!(Cond::default().holds(&now), "sin nada, siempre");
}

// --- Las de tiempo ---------------------------------------------------------

#[test]
fn time_rules_run_once_a_minute_and_survive_a_late_timer() {
    assert_eq!(minutes_due(None, 1000), Vec::<i64>::new(), "al arrancar no se recupera nada");
    assert_eq!(minutes_due(Some(1000), 1000), Vec::<i64>::new());
    assert_eq!(minutes_due(Some(1000), 1001), [1001]);
    assert_eq!(minutes_due(Some(1000), 1003), [1001, 1002, 1003], "el temporizador se retrasó");
    assert_eq!(minutes_due(Some(1000), 1500), [1500], "volvió de suspensión: lo pasado, pasado");
    assert_eq!(minutes_due(Some(1000), 940), Vec::<i64>::new(), "el reloj fue hacia atrás");
}

#[test]
fn time_triggers_match_their_minute() {
    assert!(Trigger::At(570).matches(Event::Minute(570)) && !Trigger::At(570).matches(Event::Minute(571)));
    let every = Trigger::Every(30);
    assert!(every.matches(Event::Minute(0)) && every.matches(Event::Minute(90)) && !every.matches(Event::Minute(91)));
    assert_eq!((0..1440).filter(|m| Trigger::Every(1).matches(Event::Minute(*m))).count(), 1440);
}

#[test]
fn low_battery_fires_when_it_crosses_the_level_going_down() {
    let t = Trigger::BatteryBelow(20);
    let ev = |before, now| Event::Battery { before, now };
    assert!(t.matches(ev(20, 19)) && t.matches(ev(35, 5)));
    assert!(!t.matches(ev(19, 18)) && !t.matches(ev(19, 21)) && !t.matches(ev(21, 20)));
}

// --- Saltos ----------------------------------------------------------------

/// Corre el motor hasta que no queda nada; `effects` dice qué eventos trae
/// cada cosa que hace una regla. Devuelve lo que se hizo.
fn run(e: &mut Engine, first: Event, now: f64, effects: &dyn Fn(&Step) -> Vec<Event>) -> (Vec<String>, usize) {
    let (mut did, mut cut) = (Vec::new(), 0);
    e.offer(first, now);
    while let Some(r) = e.next(&ctx()) {
        for s in e.steps(r.rule) {
            e.did(&s, r.hop, now);
            did.push(s.to_string());
            for ev in effects(&s) {
                if e.offer(ev, now) == Offer::Cut {
                    cut += 1;
                }
            }
        }
        assert!(did.len() < 10_000, "no acaba nunca");
    }
    (did, cut)
}

#[test]
fn two_rules_that_fire_each_other_stop_at_the_third_hop() {
    let mut e = Engine::default();
    e.set(vec![
        rule(Trigger::MusicStart, &["media.play_pause"]),
        rule(Trigger::MusicStop, &["media.play_pause"]),
    ]);
    let playing = std::cell::Cell::new(true);
    let effects = |_: &Step| {
        playing.set(!playing.get());
        vec![Event::Is(if playing.get() { Trigger::MusicStart } else { Trigger::MusicStop })]
    };
    let (did, cut) = run(&mut e, Event::Is(Trigger::MusicStart), 0.0, &effects);
    assert_eq!((did.len(), cut), (3, 1));
    // Pasado el rato, lo que haga el usuario vuelve a contar desde cero.
    assert_eq!(e.offer(Event::Is(Trigger::MusicStart), 1.0), Offer::Cut);
    assert_eq!(e.offer(Event::Is(Trigger::MusicStart), 100.0), Offer::Queued);
}

#[test]
fn a_slow_answer_still_counts_as_the_same_chain() {
    let mut e = Engine::default();
    e.set(vec![
        rule(Trigger::MusicStop, &["media.play_pause"]),
        rule(Trigger::MusicStart, &["media.play_pause"]),
    ]);
    // El reproductor contesta 2 s después de cada orden.
    let mut ran = 0;
    for i in 0..10 {
        let ev = if i % 2 == 0 { Trigger::MusicStop } else { Trigger::MusicStart };
        e.offer(Event::Is(ev), i as f64 * 2.0);
        let Some(r) = e.next(&ctx()) else { break };
        for s in e.steps(r.rule) {
            e.did(&s, r.hop, i as f64 * 2.0);
        }
        ran += 1;
    }
    assert_eq!(ran, HOPS as usize);
}

#[test]
fn twenty_rules_for_one_event_do_not_multiply() {
    let mut e = Engine::default();
    e.set(vec![rule(Trigger::Drank, &["water.add=50", "notice=Bien"]); 20]);
    let effects = |s: &Step| match s {
        Step::Water(_) => vec![Event::Is(Trigger::Drank)],
        _ => vec![],
    };
    let (did, cut) = run(&mut e, Event::Is(Trigger::Drank), 0.0, &effects);
    assert_eq!(did.len(), 20 * 2 * HOPS as usize, "tres saltos de veinte, no veinte al cubo");
    assert!(cut > 0);
}

#[test]
fn what_no_rule_caused_starts_from_zero() {
    let mut e = Engine::default();
    e.set(vec![
        rule(Trigger::Drank, &["water.add=50"]),
        rule(Trigger::Locked, &["pomodoro.toggle"]),
    ]);
    for hop in 1..=HOPS {
        e.did(&Step::Water(50), hop, 0.0);
    }
    assert_eq!(e.offer(Event::Is(Trigger::Drank), 0.5), Offer::Cut);
    assert_eq!(
        e.offer(Event::Is(Trigger::Locked), 0.5),
        Offer::Queued,
        "nadie bloquea el PC desde una regla"
    );
}

#[test]
fn a_rule_every_minute_runs_once_a_minute() {
    let mut e = Engine::default();
    e.set(vec![rule(Trigger::Every(1), &["notice=Hola"])]);
    let mut n = 0;
    for m in 0..60u16 {
        n += run(&mut e, Event::Minute(m), m as f64 * 60.0, &|_| vec![]).0.len();
    }
    assert_eq!(n, 60);
}

#[test]
fn events_nobody_listens_to_cost_nothing() {
    let mut e = Engine::default();
    assert_eq!(e.offer(Event::Is(Trigger::Copied), 0.0), Offer::Ignored);
    e.set(vec![rule(Trigger::Locked, &["pomodoro.toggle"])]);
    assert_eq!(e.offer(Event::Is(Trigger::Copied), 0.0), Offer::Ignored);
    assert!(e.next(&ctx()).is_none());
}

#[test]
fn a_condition_that_does_not_hold_stops_the_rule() {
    let mut e = Engine::default();
    let mut r = rule(Trigger::Locked, &["pomodoro.toggle"]);
    r.cond.power = Some(false);
    e.set(vec![r]);
    e.offer(Event::Is(Trigger::Locked), 0.0);
    assert!(e.next(&ctx()).is_none());
}

#[test]
fn openings_have_a_limit_per_minute() {
    let mut e = Engine::default();
    let n = (0..50).filter(|i| e.may_open(*i as f64)).count();
    assert_eq!(n, OPENS_PER_MIN);
    assert!(e.may_open(70.0));
}

// --- Lo que abre algo entra apagado ---------------------------------------

#[test]
fn a_rule_that_opens_something_waits_for_the_users_yes() {
    let r = rule(Trigger::Locked, &["pomodoro.toggle", &format!("open={TARGET}")]);
    assert!(r.opens() && !r.live(&[]), "encendida en el archivo, pero nadie la ha visto");
    let ok = vec![r.text()];
    assert!(r.live(&ok));
    // Cambiar cualquier cosa a mano la vuelve a apagar.
    let mut other = r.clone();
    other.then[1] = Step::Open(r"C:\Windows\System32\cmd.exe".into());
    assert!(!other.live(&ok));
    let mut other = r.clone();
    other.when = Trigger::Start;
    assert!(!other.live(&ok));
    let mut off = r.clone();
    off.on = false;
    assert!(!off.live(&ok));
    // Una que no abre nada no necesita permiso.
    assert!(rule(Trigger::Locked, &["pomodoro.toggle"]).live(&[]));
}

#[test]
fn the_text_of_a_rule_does_not_depend_on_its_switch() {
    let mut r = rule(Trigger::Locked, &[&format!("open={TARGET}")]);
    let t = r.text();
    r.on = false;
    assert_eq!(r.text(), t);
}

#[test]
fn old_approvals_are_forgotten() {
    let a = rule(Trigger::Locked, &[&format!("open={TARGET}")]);
    let mut b = a.clone();
    b.when = Trigger::Unlocked;
    let ok = vec![a.text(), b.text(), "basura".to_string()];
    assert_eq!(prune_approvals(ok, &[b.clone()]), [b.text()]);
}

// --- El archivo ------------------------------------------------------------

#[test]
fn the_file_round_trips() {
    let mut r = rule(Trigger::At(570), &["notice=Buenos días", "page=todo", &format!("open={TARGET}")]);
    r.cond = Cond {
        hours: Some((1320, 420)),
        days: 0b011_1110,
        power: Some(true),
        profile: Some(Profile::Music),
    };
    let rules = vec![r, rule(Trigger::BatteryBelow(20), &["profile=light"])];
    let l = read(write(&rules).as_bytes()).unwrap();
    assert_eq!((l.rules, l.skipped), (rules, 0));
    assert_eq!(read(write(&[]).as_bytes()).unwrap().rules, []);
}

#[test]
fn a_hostile_file_changes_nothing() {
    assert_eq!(read(&vec![b' '; FILE_MAX + 1]), Err(FileError::TooBig));
    assert_eq!(read(b"\xff\xfe"), Err(FileError::Broken));
    assert_eq!(read(b"{"), Err(FileError::Broken));
    assert_eq!(read(b""), Err(FileError::Broken));
    assert_eq!(read(br#"{"notchi":"skin","version":1,"rules":[]}"#), Err(FileError::Foreign));
    assert_eq!(read(br#"{"rules":[]}"#), Err(FileError::Foreign));
    assert_eq!(read(br#"{"notchi":"rules","version":1,"rules":{}}"#), Err(FileError::Foreign));
    assert_eq!(read(br#"{"notchi":"rules","version":2,"rules":[]}"#), Err(FileError::Newer));
    // Anidado hasta el fondo: serde corta antes que la pila.
    let deep = format!(r#"{{"notchi":"rules","rules":{}{}}}"#, "[".repeat(20_000), "]".repeat(20_000));
    assert_eq!(read(deep.as_bytes()), Err(FileError::Broken));
}

#[test]
fn rules_nobody_understands_are_left_out_and_counted() {
    let good = json!({ "on": true, "when": "locked", "then": ["pomodoro.toggle"] });
    let l = read(&file(json!([
        good,
        7,
        { "on": true, "when": "nope", "then": ["pomodoro.toggle"] },
        { "on": true, "when": "locked", "then": [] },
        { "on": true, "when": "locked", "then": "pomodoro.toggle" },
        { "on": true, "when": "locked", "then": ["settings.open"] },
        { "on": true, "when": "locked", "then": ["pomodoro.toggle", "open=calc.exe"] },
        { "on": true, "when": "locked", "then": ["water.add=50", "water.add=50", "water.add=50", "water.add=50", "water.add=50", "water.add=50"] },
        { "on": true, "when": "locked", "if": { "days": "todos" }, "then": ["pomodoro.toggle"] },
        { "on": true, "when": "locked", "if": { "from": "9", "to": "10:00" }, "then": ["pomodoro.toggle"] },
        { "on": true, "when": "locked", "if": { "profile": "root" }, "then": ["pomodoro.toggle"] },
        { "on": true, "when": "locked", "if": { "luna": "llena" }, "then": ["pomodoro.toggle"] }
    ])))
    .unwrap();
    assert_eq!(
        (l.rules.len(), l.skipped),
        (1, 11),
        "una condición que no se entiende no se ignora: apagaría un límite"
    );
}

#[test]
fn a_rule_is_off_unless_the_file_says_true() {
    let l = read(&file(json!([
        { "when": "locked", "then": ["pomodoro.toggle"] },
        { "on": "true", "when": "locked", "then": ["pomodoro.toggle"] }
    ])))
    .unwrap();
    assert!(l.rules.iter().all(|r| !r.on) && l.rules.len() == 2);
}

#[test]
fn there_is_a_limit_of_rules() {
    let many: Vec<_> = (0..RULES_MAX + 7)
        .map(|_| json!({ "on": true, "when": "locked", "then": ["pomodoro.toggle"] }))
        .collect();
    let l = read(&file(json!(many))).unwrap();
    assert_eq!((l.rules.len(), l.skipped), (RULES_MAX, 7));
}

#[test]
fn a_full_list_of_long_rules_fits_in_the_file() {
    let mut r = rule(Trigger::Locked, &["pomodoro.toggle"]);
    r.then = vec![Step::Open(format!(r"C:\{}", "a".repeat(OPEN_MAX - 3))); STEPS_MAX];
    assert!(r.then.iter().all(Step::valid));
    // La ventana no deja guardar lo que luego no se podría leer.
    let rules = vec![r; RULES_MAX];
    assert!(!fits(&rules) && fits(&rules[..10]));
}

// --- Ejemplos, servicios y textos -----------------------------------------

#[test]
fn the_examples_are_all_off_and_harmless() {
    let ex = examples();
    assert_eq!(ex.len(), 6);
    assert!(ex.iter().all(|r| !r.on && !r.opens() && r.valid()));
    assert_eq!(read(write(&ex).as_bytes()).unwrap().rules, ex);
}

#[test]
fn each_trigger_asks_for_its_service_only_while_on() {
    let n = |t: &str, s: &str| needs(&[rule(Trigger::from_name(t).unwrap(), &[s])], &[]);
    let quiet = "minimal.toggle";
    assert_eq!(needs(&[], &[]), Needs::default());
    assert!(n("music.start", quiet).services.media && n("locked", "media.next").services.media);
    assert!(n("locked", "volume.up").services.audio);
    assert!(n("headphones.on", quiet).services.bluetooth);
    assert!(n("net.lost", quiet).services.network);
    assert!(n("device.low", quiet).services.devices);
    assert!(n("copied", quiet).services.clipboard);
    assert!(n("fullscreen.on", quiet).fullscreen);
    for t in [
        "start",
        "time=09:00",
        "every=5",
        "charger.on",
        "battery.below=20",
        "locked",
        "focus.end",
        "task.due",
        "water.goal",
        "shelf.drop",
    ] {
        assert_eq!(n(t, quiet), Needs::default(), "{t} no enciende nada");
    }
    let mut off = rule(Trigger::MusicStart, &[quiet]);
    off.on = false;
    assert_eq!(needs(&[off], &[]), Needs::default());
    // Una que espera el sí del usuario tampoco gasta.
    assert_eq!(needs(&[rule(Trigger::Copied, &[&format!("open={TARGET}")])], &[]), Needs::default());
}

#[test]
fn the_battery_saver_also_rules_over_the_rules() {
    let r = needs(&[rule(Trigger::DeviceLow, &["minimal.toggle"])], &[]);
    let mut s = Settings::default();
    s.notices.headphones = false;
    let now = |s: &Settings, battery| all_needs(s, battery, &r);
    assert!(now(&s, true).devices && now(&s, true).bluetooth);
    s.battery_saver.devices = true;
    assert!(now(&s, false).devices, "enchufado no se ahorra");
    assert!(!now(&s, true).devices && !now(&s, true).bluetooth);
    assert_eq!(
        all_needs(&s, false, &Needs::default()),
        crate::settings::needs(&s),
        "sin reglas, lo de siempre"
    );
}

#[test]
fn rules_never_get_what_takes_the_keyboard() {
    for (s, _) in STEPS {
        if let Step::Do(a) = s {
            assert!(a.allowed_from(Source::Rule), "{a}");
        }
    }
}

#[test]
fn every_text_is_there_and_shows_the_whole_target() {
    let _es = scoped(Lang::ES);
    for (t, _, label) in TRIGGERS {
        assert!(!t.label().is_empty() && !label.get().is_empty());
    }
    for (_, label) in STEPS {
        assert!(!label.get().is_empty());
    }
    assert!(Step::Open(TARGET.into()).label().contains(TARGET));
    assert_eq!(
        Trigger::BatteryBelow(20).label(),
        format!("Batería por debajo del {}", crate::i18n::percent(20))
    );
    let c = Cond {
        hours: Some((540, 1080)),
        days: 0b011_1110,
        power: Some(false),
        profile: Some(Profile::Light),
    };
    assert_eq!(c.label().matches(" · ").count(), 3, "{}", c.label());
    assert!(Cond::default().label().is_empty());
}

#[test]
fn a_switch_changes_only_its_setting() {
    let base = Settings::default();
    for i in 0..SWITCHES.len() as u8 {
        let mut s = base.clone();
        let on = switch(&s, i);
        set_switch(&mut s, i, !on);
        assert_eq!(switch(&s, i), !on);
        let changed = crate::settings_edit::changed_keys(&base, &s);
        assert_eq!(changed.len(), 1, "{}: {changed:?}", SWITCHES[i as usize].0);
    }
}

#[test]
fn a_rule_that_opens_runs_only_with_the_users_yes_and_the_switch_on() {
    let opens = Rule {
        on: true,
        then: vec![Step::Open(r"C:\Windows\System32\where.exe".into())],
        ..Rule::new()
    };
    let list = [examples()[0].clone(), opens.clone()];
    let on = |all, ok: &[String]| runnable(&list, all, ok)[1].on;
    let yes = [opens.text()];
    assert!(!on(true, &[]), "llegó en el archivo");
    assert!(on(true, &yes));
    assert!(!on(false, &yes), "con las reglas apagadas no corre ninguna");
}
