use super::*;
use crate::bidi::plain;
use crate::i18n::{scoped, Lang};
use crate::locale::{DigitSet, Formats, Overrides};
use Kind::*;

const GB: u64 = 1 << 30;
const MB: f64 = 1_048_576.0;
const WARN: Option<Limits> = Some(Limits {
    load: 90,
    memory: 85,
    space: 90,
});

fn raw(at: f64, reads: Vec<Read>) -> Raw {
    Raw { at, reads }
}

/// Lo que se saca de dos lecturas de un solo recurso separadas `dt` segundos.
fn rate_of(dt: f64, a: Read, b: Read) -> Reading {
    let (a, b) = (raw(100.0, vec![a]), raw(100.0 + dt, vec![b]));
    let mut out = rates(Some(&a), &b);
    assert_eq!(out.len(), 1);
    out.remove(0).1
}

fn cpu(idle: u64, total: u64) -> Read {
    Read::Cpu(Some(CpuTimes { idle, total }))
}

fn net(links: &[(u64, u64, u64)]) -> Read {
    let links = links.iter().map(|&(id, down, up)| Link { id, down, up });
    Read::Network(Some(links.collect()))
}

fn disk(bytes: u64, idle: u64, clock: u64) -> Read {
    Read::Disk(Some(DiskTimes { bytes, idle, clock }))
}

fn gpu(load: f64) -> Read {
    Read::Gpu(Some(GpuLoad {
        load: Some(load),
        memory: None,
    }))
}

fn space(free: u64, total: u64) -> Read {
    Read::Space('C', Some(Room { free, total }))
}

fn asked(kinds: &[Kind], history: &[Kind]) -> Needs {
    Needs {
        kinds: Kinds::of(kinds),
        every_s: 1,
        history: Kinds::of(history),
    }
}

/// Un monitor con una lectura ya hecha de cada cosa de `reads`.
fn after(reads: Vec<Read>) -> Monitor {
    let mut m = Monitor::default();
    m.take(raw(0.0, reads), &asked(&Kind::ALL, &[]), WARN);
    m
}

// ------------------------------------------------------------ qué recursos

#[test]
fn the_names_go_and_come_back() {
    for (n, k) in Kind::ALL.into_iter().enumerate() {
        assert_eq!(k as usize, n, "el orden es el de la lista");
        assert_eq!(Kind::from_name(k.name()), Some(k));
    }
    assert_eq!(Kind::from_name("Cpu"), None);
    for v in View::ALL {
        assert_eq!(View::from_name(v.name()), Some(v));
    }
    assert_eq!((View::default(), View::from_name("pie")), (View::Mixed, None));
}

#[test]
fn the_list_keeps_what_it_does_not_know_and_counts_the_rest_once() {
    let read = |s: &str| Show::from_value(&serde_json::from_str(s).unwrap());
    let s = read(r#"["disk","npu","cpu","disk",7,"npu","cpu"]"#);
    assert_eq!(s.kinds(), [Disk, Cpu]);
    assert_eq!(serde_json::to_string(&s).unwrap(), r#"["disk","npu","cpu"]"#);
    // Al cambiarla, lo desconocido sigue ahí, detrás.
    let mut t = s.clone();
    t.set(&[Cpu, Space, Cpu]);
    assert_eq!(t.kinds(), [Cpu, Space]);
    assert_eq!(serde_json::to_string(&t).unwrap(), r#"["cpu","space","npu"]"#);
    // Ninguno es una elección; lo que no es una lista, lo de serie.
    assert!(read("[]").kinds().is_empty());
    for bad in ["null", "7", r#"{"cpu":true}"#, r#""cpu""#] {
        assert_eq!(read(bad), Show::default(), "{bad}");
    }
    assert_eq!(Show::default().kinds(), [Cpu, Memory, Gpu, Network]);
}

#[test]
fn a_hostile_list_does_not_grow() {
    let names: Vec<String> = (0..5_000)
        .map(|i| format!("x{i}"))
        .chain(["y".repeat(9_000), "cpu".into()])
        .collect();
    let s = Show::from_value(&serde_json::json!(names));
    assert_eq!(s.kinds(), [Cpu]);
    assert!(serde_json::to_string(&s).unwrap().len() < 1_000);
}

#[test]
fn a_set_of_kinds() {
    let s = Kinds::of(&[Space, Cpu, Space]);
    assert!(s.has(Cpu) && s.has(Space) && !s.has(Disk));
    assert_eq!(s.iter().collect::<Vec<_>>(), [Cpu, Space]);
    assert!(Kinds::default().is_empty() && !s.is_empty());
    assert_eq!(Kinds::of(&[Cpu]).and(Kinds::of(&[Space])), s);
    assert_eq!(Kinds::of(&Kind::ALL).iter().count(), 8);
}

// -------------------------------------------------- de dos lecturas, un ritmo

#[test]
fn the_processor_is_what_was_not_idle() {
    assert_eq!(rate_of(1.0, cpu(1_000, 2_000), cpu(1_580, 3_000)), Reading::Is(Value::Cpu(42.0)));
    assert_eq!(rate_of(1.0, cpu(0, 0), cpu(500, 500)), Reading::Is(Value::Cpu(0.0)));
    // Más parado que tiempo ha pasado: no baja de cero.
    assert_eq!(rate_of(1.0, cpu(0, 0), cpu(600, 500)), Reading::Is(Value::Cpu(0.0)));
    // Ningún tiempo, o un contador que retrocede.
    assert_eq!(rate_of(1.0, cpu(5, 9), cpu(5, 9)), Reading::Waiting);
    assert_eq!(rate_of(1.0, cpu(500, 900), cpu(5, 9)), Reading::Waiting);
    assert_eq!(rate_of(1.0, cpu(500, 900), cpu(5, 1_900)), Reading::Waiting);
}

#[test]
fn without_two_good_readings_there_is_no_rate() {
    let (a, b) = (cpu(0, 0), cpu(1, 2));
    assert_eq!(rates(None, &raw(5.0, vec![b.clone()])), [(Cpu, Reading::Waiting)]);
    for dt in [0.0, 0.01, -3.0, f64::NAN, 3_600.0 * 8.0] {
        assert_eq!(
            rate_of(dt, a.clone(), b.clone()),
            Reading::Waiting,
            "{dt}: el mismo instante o la vuelta de una suspensión"
        );
    }
    // Los 300 ms de la segunda lectura y los 30 s de las piezas, sí.
    for dt in [0.3, 30.0, 33.0] {
        assert_eq!(rate_of(dt, a.clone(), b.clone()), Reading::Is(Value::Cpu(50.0)), "{dt}");
    }
    // La de antes no lo leía.
    let before = raw(0.0, vec![space(1, 2)]);
    assert_eq!(rates(Some(&before), &raw(1.0, vec![b])), [(Cpu, Reading::Waiting)]);
    // Lo que no es una resta vale desde la primera, y tras una suspensión.
    let room = Room { free: 1, total: 2 };
    let both = raw(0.0, vec![Read::Memory(Some(room)), Read::Uptime(9)]);
    assert_eq!(
        rates(None, &both),
        [(Memory, Reading::Is(Value::Memory(room))), (Uptime, Reading::Is(Value::Uptime(9)))]
    );
}

#[test]
fn the_network_goes_adapter_by_adapter() {
    let flow = |down: f64, up: f64| Reading::Is(Value::Network { down, up });
    assert_eq!(
        rate_of(2.0, net(&[(1, 100, 10), (2, 0, 0)]), net(&[(1, 2_100, 50), (2, 1_000, 0)])),
        flow(1_500.0, 20.0)
    );
    // Uno que se enchufa trae su cuenta de antes: no es tráfico de ahora.
    assert_eq!(
        rate_of(1.0, net(&[(1, 0, 0)]), net(&[(1, 500, 5), (2, 9_000_000_000, 7)])),
        flow(500.0, 5.0)
    );
    // Uno que se quita, o se reinicia, no resta a los demás.
    assert_eq!(
        rate_of(1.0, net(&[(1, 0, 0), (2, 9_000, 9)]), net(&[(1, 500, 5)])),
        flow(500.0, 5.0)
    );
    assert_eq!(
        rate_of(1.0, net(&[(1, 0, 0), (2, 9_000, 9)]), net(&[(1, 500, 5), (2, 3, 99)])),
        flow(500.0, 5.0)
    );
    // Solo ese: todavía no se sabe.
    assert_eq!(rate_of(1.0, net(&[(1, 9_000, 9)]), net(&[(1, 3, 99)])), Reading::Waiting);
    // Ninguno conectado: cero, no "no se sabe".
    assert_eq!(rate_of(1.0, net(&[(1, 9_000, 9)]), net(&[])), flow(0.0, 0.0));
}

#[test]
fn the_disk_is_busy_when_it_is_not_idle() {
    let is = |busy: f64, bytes: f64| Reading::Is(Value::Disk { busy, bytes });
    assert_eq!(rate_of(2.0, disk(0, 0, 0), disk(4_000, 950, 1_000)), is(5.0, 2_000.0));
    assert_eq!(rate_of(1.0, disk(0, 0, 0), disk(0, 1_200, 1_000)), is(0.0, 0.0));
    assert_eq!(rate_of(1.0, disk(9, 9, 9), disk(9, 9, 9)), Reading::Waiting);
    assert_eq!(rate_of(1.0, disk(9_000, 0, 0), disk(5, 500, 1_000)), Reading::Waiting);
}

#[test]
fn what_does_not_answer_is_gone() {
    for r in [
        Read::Cpu(None),
        Read::Memory(None),
        Read::Gpu(None),
        Read::Network(None),
        Read::Disk(None),
        Read::Space('C', None),
        Read::Battery(None),
        // Un disco sin nada dentro contesta que mide cero.
        space(0, 0),
        Read::Memory(Some(Room::default())),
    ] {
        assert_eq!(rates(None, &raw(0.0, vec![r.clone()])), [(r.kind(), Reading::Gone)], "{r:?}");
    }
    // La gráfica contesta, pero su primera cifra llega con la segunda lectura.
    let first = Read::Gpu(Some(GpuLoad {
        load: None,
        memory: Some(5),
    }));
    assert_eq!(rates(None, &raw(0.0, vec![first])), [(Gpu, Reading::Waiting)]);
}

// ------------------------------------------------------------- las cifras

#[test]
fn the_figure_only_moves_two_points_at_a_time() {
    let mut s = Steady::default();
    assert_eq!(s.show(41.4), 41);
    for v in [42.0, 41.0, 41.6, 42.4, 40.0, 41.9] {
        assert_eq!(s.show(v), 41, "{v}");
    }
    assert_eq!((s.show(43.0), s.show(42.0), s.show(41.0)), (43, 43, 41));
    // Los dos extremos se alcanzan siempre, y nada se sale de ellos.
    assert_eq!((s.show(99.0), s.show(99.6), s.show(140.0)), (99, 100, 100));
    assert_eq!((s.show(1.0), s.show(0.2), s.show(-7.0)), (1, 0, 0));
    assert_eq!(s.show(f64::NAN), 0);
}

#[test]
fn the_alarm_counts_time_and_not_readings() {
    let mut a = Alarm::default();
    // Veinte lecturas en dos segundos no bastan.
    for i in 0..20 {
        assert!(!a.check(true, f64::from(i) * 0.1, 10.0));
    }
    assert!(!a.check(true, 9.9, 10.0) && a.check(true, 10.0, 10.0) && a.check(true, 11.0, 10.0));
    // Un respiro empieza de cero.
    assert!(!a.check(false, 12.0, 10.0) && !a.check(true, 13.0, 10.0) && !a.check(true, 22.0, 10.0));
    assert!(a.check(true, 23.0, 10.0));
    // Con piezas cada 30 s basta la segunda.
    let mut slow = Alarm::default();
    assert!(!slow.check(true, 0.0, 10.0) && slow.check(true, 30.0, 10.0));
    // Lo que no se midió no cuenta, ni un reloj que vuelve atrás.
    assert!(!slow.check(true, 9_000.0, 10.0) && !slow.check(true, 5.0, 10.0));
    // Sin espera, al momento.
    assert!(Alarm::default().check(true, 0.0, 0.0));
}

#[test]
fn a_drip_does_not_fill_the_network_bar() {
    let mut p = Peak::default();
    assert_eq!(p.top(), MB);
    p.see(0.0, 2_000.0);
    assert_eq!(p.top(), MB);
    p.see(1.0, 30.0 * MB);
    p.see(2.0, 3.0 * MB);
    assert_eq!(p.top(), 30.0 * MB);
    p.see(3.0, f64::NAN);
    assert_eq!(p.top(), 30.0 * MB);
}

#[test]
fn the_network_peak_is_the_one_of_the_last_minute() {
    let mut p = Peak::default();
    for (at, speed, top) in [
        (0.0, 9.0, 9.0),
        (20.0, 5.0, 9.0),
        (40.0, 7.0, 9.0),
        (60.0, 2.0, 9.0),
        // La de 9 ya no sale; la de 5 no llegó a contar.
        (61.0, 2.0, 7.0),
        (100.5, 3.0, 3.0),
        // Tras un rato sin medir, lo de ahora; y el reloj no vuelve atrás.
        (900.0, 2.0, 2.0),
        (5.0, 4.0, 4.0),
    ] {
        p.see(at, speed * MB);
        assert_eq!(p.top(), top * MB, "{at}");
    }
    // No crece, tampoco si cada una es más lenta y van muy seguidas.
    for i in 0..5_000u32 {
        p.see(10.0 + f64::from(i) * 0.01, f64::from(9_000 - i) * MB);
    }
    assert!(p.seen.len() <= 64 && p.top() == 9_000.0 * MB);
}

#[test]
fn what_never_answered_is_not_there_and_what_stops_waits_three() {
    let mut p = Presence::default();
    assert!(!p.gone(), "antes de la primera lectura no se sabe");
    p.answer(false);
    assert!(p.gone());
    p.answer(true);
    for _ in 0..3 {
        p.answer(false);
        assert!(!p.gone());
    }
    p.answer(false);
    assert!(p.gone());
    p.answer(false);
    assert!(p.gone());
    p.answer(true);
    assert!(!p.gone(), "si vuelve, sale otra vez");
}

// ------------------------------------------------------------ el historial

fn dots(h: &History, now: f64) -> Vec<(i32, f32, bool)> {
    h.dots(now).map(|d| ((d.age * 10.0).round() as i32, d.value, d.joined)).collect()
}

#[test]
fn a_minute_of_history_and_no_more() {
    let mut h = History::default();
    assert_eq!((h.bytes(), h.is_empty()), (0, true), "nada hasta el primer punto");
    for i in 0..500 {
        h.push(f64::from(i), i as f32, 1);
    }
    assert_eq!(h.bytes(), 512, "64 puntos de 8 bytes, y no crece");
    let all = dots(&h, 499.0);
    assert_eq!((all.len(), all[0], all[60]), (61, (600, 439.0, false), (0, 499.0, true)));
    assert!(all[1..].iter().all(|d| d.2));
    // Al rato, los viejos ya no salen aunque nadie haya medido.
    let late = dots(&h, 549.0);
    assert_eq!(
        (late.len(), late[0].2, late[1].2),
        (11, false, true),
        "la línea empieza en el primero que se ve"
    );
    assert!(dots(&h, 900.0).is_empty());
    // Lecturas muy seguidas tampoco lo hacen crecer.
    for i in 0..500 {
        h.push(1_000.0 + f64::from(i) * 0.1, 0.0, 1);
    }
    assert_eq!((dots(&h, 1_049.9).len(), h.bytes()), (64, 512));
}

#[test]
fn what_was_not_measured_breaks_the_line() {
    let mut h = History::default();
    for at in [0.0, 1.0, 2.0, 20.0, 21.0] {
        h.push(at, 5.0, 1);
    }
    let joined = |h: &History, now| dots(h, now).iter().map(|d| d.2).collect::<Vec<_>>();
    assert_eq!(joined(&h, 21.0), [false, true, true, false, true]);
    // Una lectura perdida no es un hueco; ni pasar de cada 5 s a cada segundo.
    let mut h = History::default();
    for (at, every) in [(0.0, 5), (5.0, 5), (9.0, 1), (11.0, 1)] {
        h.push(at, 5.0, every);
    }
    assert_eq!(joined(&h, 11.0), [false, true, true, true]);
    // El mismo instante no añade; tras más de un minuto, o con el reloj hacia
    // atrás, se empieza de nuevo.
    h.push(11.0, 9.0, 1);
    assert_eq!(h.dots(11.0).count(), 4);
    h.push(80.0, 1.0, 1);
    assert_eq!(dots(&h, 80.0), [(0, 1.0, false)]);
    h.push(3.0, 2.0, 1);
    assert_eq!(dots(&h, 3.0), [(0, 2.0, false)]);
}

// ------------------------------------------------------------ qué se mide

const PAGE: Page = Page {
    on: true,
    view: View::Mixed,
    show: &[Cpu, Memory, Gpu, Network],
    every_s: 1,
    closed_every_s: 5,
    keep_measuring: false,
};
const CLOSED: Seen = Seen {
    page: false,
    pieces: Kinds::NONE,
    hidden: false,
};
const OPEN: Seen = Seen { page: true, ..CLOSED };

fn pieces(kinds: &[Kind]) -> Seen {
    Seen {
        pieces: Kinds::of(kinds),
        ..CLOSED
    }
}

fn ask(seen: &[Seen], page: &Page) -> Option<Needs> {
    needs(seen, false, page, Kinds::NONE)
}

#[test]
fn nothing_in_sight_measures_nothing() {
    assert_eq!(ask(&[], &PAGE), None);
    assert_eq!(ask(&[CLOSED, CLOSED], &PAGE), None);
    // Abierta, pero sin nada elegido; o apagada en Configuración.
    assert_eq!(ask(&[OPEN], &Page { show: &[], ..PAGE }), None);
    assert_eq!(ask(&[OPEN], &Page { on: false, ..PAGE }), None);
}

#[test]
fn only_what_is_seen_is_read() {
    let n = ask(&[pieces(&[Cpu])], &PAGE).unwrap();
    assert_eq!(
        n,
        Needs {
            kinds: Kinds::of(&[Cpu]),
            every_s: 5,
            history: Kinds::NONE
        }
    );
    let n = ask(&[OPEN], &PAGE).unwrap();
    assert_eq!(
        n,
        Needs {
            kinds: Kinds::of(PAGE.show),
            every_s: 1,
            history: Kinds::of(&[Cpu])
        }
    );
    // Lo que no es una pieza no se cuela por ahí: la gráfica, tampoco (D411).
    assert_eq!(ask(&[pieces(&[Battery, Uptime, Gpu])], &PAGE), None);
}

#[test]
fn three_notches_ask_for_everything_at_the_fastest_pace() {
    let seen = [pieces(&[Space]), OPEN, pieces(&[Disk, Cpu])];
    let n = ask(&seen, &PAGE).unwrap();
    assert_eq!((n.kinds, n.every_s), (Kinds::of(&[Cpu, Memory, Gpu, Network, Disk, Space]), 1));
    let slow = Page {
        every_s: 5,
        closed_every_s: 2,
        ..PAGE
    };
    assert_eq!(ask(&seen, &slow).unwrap().every_s, 2);
}

#[test]
fn a_piece_this_pc_does_not_give_is_asked_for_slowly() {
    // Sigue pidiéndose, por si vuelve, sin despertar a nadie cada 5 s.
    let of = |kinds: &[Kind], gone: &[Kind]| needs(&[pieces(kinds)], false, &PAGE, Kinds::of(gone)).unwrap();
    assert_eq!((of(&[Disk], &[Disk]).kinds, of(&[Disk], &[Disk]).every_s), (Kinds::of(&[Disk]), 60));
    // Con otra que sí está, al ritmo de esa.
    assert_eq!(
        (of(&[Disk, Cpu], &[Disk]).kinds, of(&[Disk, Cpu], &[Disk]).every_s),
        (Kinds::of(&[Cpu, Disk]), 5)
    );
    assert_eq!(of(&[Disk, Space], &[Disk]).every_s, 60);
    // Que falte otra que no se ha puesto no cambia nada.
    assert_eq!(of(&[Cpu], &[Disk]).every_s, 5);
}

#[test]
fn each_view_keeps_the_history_it_draws() {
    let all = [Uptime, Disk, Space, Battery];
    let of = |view, show: &[Kind], gone: &[Kind]| history_of(view, show, Kinds::of(gone));
    assert_eq!(of(View::Mixed, PAGE.show, &[]), Kinds::of(&[Cpu]));
    assert_eq!(of(View::Mixed, PAGE.show, &[Cpu]), Kinds::of(&[Memory]), "el primero que existe");
    assert_eq!(of(View::Mixed, &all, &[]), Kinds::NONE, "el tiempo encendido no tiene gráfica");
    assert_eq!(of(View::Graphs, &all, &[Battery]), Kinds::of(&[Disk, Space]));
    for v in [View::Bars, View::Figures, View::Rings] {
        assert_eq!(of(v, PAGE.show, &[]), Kinds::NONE, "{v:?}");
    }
}

#[test]
fn measuring_with_the_page_closed_is_only_for_the_graph() {
    let keep = Page {
        keep_measuring: true,
        ..PAGE
    };
    let n = ask(&[CLOSED], &keep).unwrap();
    assert_eq!(
        n,
        Needs {
            kinds: Kinds::of(&[Cpu]),
            every_s: 5,
            history: Kinds::of(&[Cpu])
        }
    );
    assert_eq!(ask(&[CLOSED], &Page { view: View::Bars, ..keep }), None);
    assert_eq!(ask(&[CLOSED], &Page { on: false, ..keep }), None);
    // Con la página abierta manda su ritmo, aunque el de las piezas sea otro.
    assert_eq!(ask(&[OPEN], &keep).unwrap().every_s, 1);
}

#[test]
fn full_screen_the_lock_and_a_dark_screen_stop_it() {
    let keep = Page {
        keep_measuring: true,
        ..PAGE
    };
    let hidden = Seen { hidden: true, ..OPEN };
    assert_eq!(ask(&[hidden, hidden], &keep), None);
    assert_eq!(needs(&[OPEN, pieces(&[Cpu])], true, &keep, Kinds::NONE), None);
    // Uno escondido no pide nada; el de otra pantalla, lo suyo.
    let n = ask(&[hidden, pieces(&[Disk])], &PAGE).unwrap();
    assert_eq!((n.kinds, n.every_s), (Kinds::of(&[Disk]), 5));
}

#[test]
fn the_space_is_read_once_a_minute() {
    assert_eq!(
        ask(&[pieces(&[Space])], &PAGE).unwrap().every_s,
        60,
        "ella sola no despierta a nadie más"
    );
    let n = ask(&[pieces(&[Space, Cpu])], &PAGE).unwrap();
    assert!(n.due(Space, None, 0.0) && n.due(Cpu, None, 0.0), "la primera, al momento");
    assert!(!n.due(Space, Some(0.0), 55.0) && n.due(Space, Some(0.0), 60.0));
    assert!(n.due(Cpu, Some(0.0), 5.0));
    // El temporizador puede adelantarse un poco: no se salta la vuelta.
    assert!(n.due(Space, Some(0.0), 59.8) && n.due(Cpu, Some(0.0), 4.9));
    assert!(!n.due(Disk, None, 0.0), "lo que nadie pide, no");
}

// --------------------------------------------------------------- las filas

fn figures(m: &Monitor, show: &[Kind], units: Units) -> Vec<(String, String)> {
    let rows = m.rows(show, units, 1.0);
    rows.iter().map(|r| (plain(&r.figure), plain(&r.detail))).collect()
}

/// Todos los recursos, con dos lecturas a un segundo.
fn busy() -> Monitor {
    let room = |used: f64, total: u64| Room {
        free: total - (used * GB as f64) as u64,
        total,
    };
    let reads = |n: u64| {
        vec![
            cpu(n * 580, n * 1_000),
            Read::Memory(Some(room(9.8, 16 * GB))),
            Read::Gpu(Some(GpuLoad {
                load: Some(18.0),
                memory: Some((2.1 * GB as f64) as u64),
            })),
            net(&[(1, n * 1_258_291, n * 81_920)]),
            disk(n * 12_582_912, n * 950, n * 1_000),
            space(120 * GB, 750 * GB),
            Read::Battery(Some(Charge {
                percent: 73,
                charging: true,
            })),
            Read::Uptime(3 * 3_600 + 12 * 60 + 40),
        ]
    };
    let mut m = after(reads(0));
    m.take(raw(1.0, reads(1)), &asked(&Kind::ALL, &[]), WARN);
    m
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn every_row_in_spanish() {
    let want = pairs(&[
        ("42 %", ""),
        ("61 %", "9,8 de 16 GB"),
        ("18 %", "2,1 GB"),
        ("↓ 1,2 MB/s", "↑ 80 KB/s"),
        ("5 %", "12 MB/s"),
        ("84 %", "120 GB libres"),
        ("73 %", "Cargando"),
        ("3 h 12 min", ""),
    ]);
    let m = busy();
    assert_eq!(figures(&m, &Kind::ALL, Units::default()), want);
    let rows = m.rows(&[Uptime, Network, Cpu], Units::default(), 1.0);
    assert_eq!(
        rows.iter().map(|r| r.kind).collect::<Vec<_>>(),
        [Uptime, Network, Cpu],
        "en su orden"
    );
    assert_eq!(rows.iter().map(|r| r.part).collect::<Vec<_>>(), [None, Some(100), Some(42)]);
}

#[test]
fn every_row_in_english_and_in_arabic() {
    let m = busy();
    {
        let _l = scoped(Lang::EN);
        let want = pairs(&[
            ("42%", ""),
            ("61%", "9.8 of 16 GB"),
            ("18%", "2.1 GB"),
            ("↓ 1.2 MB/s", "↑ 80 KB/s"),
            ("5%", "12 MB/s"),
            ("84%", "120 GB free"),
            ("73%", "Charging"),
            ("3 h 12 min", ""),
        ]);
        assert_eq!(figures(&m, &Kind::ALL, Units::default()), want);
    }
    let ar = Lang::from_tag("ar").unwrap();
    let _l = scoped(ar);
    let _f = crate::locale::scoped(Formats::fallback(ar).with_overrides(&Overrides {
        digits: Some(DigitSet::ArabicIndic),
        ..Default::default()
    }));
    let got = figures(&m, &[Cpu, Memory, Network, Space], Units::default());
    assert_eq!(
        got,
        pairs(&[
            ("٤٢%", ""),
            ("٦١%", "٩.٨ من ١٦ GB"),
            ("↓ ١.٢ MB/s", "↑ ٨٠ KB/s"),
            ("٨٤%", "١٢٠ GB متاحة"),
        ])
    );
    // Lo latino va aislado dentro de la frase árabe.
    assert!(m.rows(&[Space], Units::default(), 1.0)[0].detail.contains('\u{202a}'));
}

#[test]
fn the_three_ways_to_write_a_size() {
    let of = |size| {
        let u = Units { size, ..Units::default() };
        (
            plain(&size_text(1_500.0 * MB, u)),
            plain(&size_text(20.0 * GB as f64, u)),
            plain(&speed_text(1_300_000.0, u)),
        )
    };
    let three = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(of(FileSize::Windows), three("1,5 GB", "20 GB", "1,2 MB/s"));
    assert_eq!(of(FileSize::Binary), three("1,5 GiB", "20 GiB", "1,2 MiB/s"));
    assert_eq!(of(FileSize::Decimal), three("1,6 GB", "21 GB", "1,3 MB/s"));
    // Nunca cuatro cifras hasta el último escalón, ni bytes sueltos.
    let u = Units::default();
    let sizes = [
        (0.0, "0 KB"),
        (300.0, "0 KB"),
        (999.0 * 1024.0, "999 KB"),
        (1_000.0 * 1024.0, "1,0 MB"),
    ];
    for (n, want) in sizes {
        assert_eq!(size_text(n, u), want);
    }
    assert_eq!(size_text(1_862.0 * GB as f64, u), "1862 GB");
}

#[test]
fn the_network_in_bits() {
    let bits = Units {
        bits: true,
        ..Units::default()
    };
    let m = busy();
    assert_eq!(
        figures(&m, &[Network, Disk], bits),
        pairs(&[("↓ 10 Mb/s", "↑ 655 kb/s"), ("5 %", "12 MB/s")])
    );
    assert_eq!(speed_text(0.0, bits), "0 kb/s");
    assert_eq!(speed_text(312_500_000.0, bits), "2,5 Gb/s");
    let _l = scoped(Lang::from_tag("ru-RU").unwrap());
    assert_eq!(speed_text(1_250_000.0, bits), "10 Мбит/с");
}

#[test]
fn how_long_it_has_been_on() {
    let day = 86_400;
    for (s, want) in [
        (0, "0 min"),
        (59, "0 min"),
        (3_599, "59 min"),
        (3_600, "1 h 0 min"),
        (5 * day + 3 * 3_600, "5 d 3 h"),
    ] {
        assert_eq!(uptime_text(s), want);
    }
    let with = |durations| {
        crate::locale::scoped(Formats::es_es().with_overrides(&Overrides {
            durations,
            ..Default::default()
        }))
    };
    {
        let _f = with(Durations::Clock);
        assert_eq!((uptime_text(11_520), uptime_text(day + 60)), ("3:12".into(), "24:01".into()));
    }
    let _f = with(Durations::Letter);
    assert_eq!(
        (uptime_text(11_520), uptime_text(day), uptime_text(60)),
        ("3h 12m".into(), "1d 0h".into(), "1m".into())
    );
}

#[test]
fn before_the_first_figure_there_is_a_dash() {
    let m = Monitor::default();
    let rows = m.rows(&Kind::ALL, Units::default(), 0.0);
    assert_eq!(rows.len(), 8);
    for r in rows {
        assert_eq!((r.figure.as_str(), r.detail.as_str(), r.high), ("—", "", false), "{:?}", r.kind);
        assert_eq!(r.part, (r.kind != Uptime).then_some(0));
    }
    // Una cifra de hace un rato no se enseña como la de ahora.
    let m = busy();
    assert_eq!(m.rows(&[Cpu], Units::default(), 60.0)[0].figure, "42 %");
    assert_eq!(m.rows(&[Cpu], Units::default(), 600.0)[0].figure, "—");
}

#[test]
fn what_is_not_in_this_pc_takes_no_room() {
    let one = asked(&Kind::ALL, &[]);
    let mut m = after(vec![space(1, 2), Read::Gpu(None), Read::Battery(None)]);
    let kinds = |m: &Monitor| {
        m.rows(&[Gpu, Space, Battery], Units::default(), 1.0)
            .iter()
            .map(|r| r.kind)
            .collect::<Vec<_>>()
    };
    assert_eq!((kinds(&m), m.gone()), (vec![Space], Kinds::of(&[Gpu, Battery])));
    assert_eq!(m.piece(Gpu, Units::default(), 0.0), None);
    // El que deja de contestar: tres rayas y fuera.
    for i in 1..=3 {
        m.take(raw(f64::from(i), vec![Read::Space('C', None)]), &one, WARN);
        assert_eq!(m.rows(&[Space], Units::default(), f64::from(i))[0].figure, "—");
    }
    m.take(raw(4.0, vec![Read::Space('C', None)]), &one, WARN);
    assert!(kinds(&m).is_empty());
}

#[test]
fn the_warning_waits_ten_seconds_only_for_what_jumps() {
    let all = asked(&Kind::ALL, &[]);
    let hot = || vec![gpu(95.0), Read::Memory(Some(Room { free: 10, total: 100 })), space(5, 100)];
    let high = |m: &Monitor, now| {
        m.rows(&[Gpu, Memory, Space], Units::default(), now)
            .iter()
            .map(|r| r.high)
            .collect::<Vec<_>>()
    };
    let mut m = after(hot());
    assert_eq!(high(&m, 0.0), [false, true, true]);
    for i in 1..=10 {
        m.take(raw(f64::from(i), hot()), &all, WARN);
    }
    assert_eq!(high(&m, 10.0), [true, true, true]);
    // La pieza lo lleva igual; apagado, nadie.
    assert!(m.piece(Memory, Units::default(), 10.0).unwrap().high);
    m.take(raw(11.0, hot()), &all, None);
    assert_eq!(high(&m, 11.0), [false, false, false]);
    // Ni la red ni la batería avisan.
    let mut m = after(vec![
        net(&[(1, 0, 0)]),
        Read::Battery(Some(Charge {
            percent: 100,
            charging: false,
        })),
    ]);
    m.take(raw(1.0, vec![net(&[(1, 9 * GB, 0)])]), &all, WARN);
    assert!(m.rows(&[Network, Battery], Units::default(), 1.0).iter().all(|r| !r.high));
}

#[test]
fn a_graphics_card_without_engines_says_no_figure_and_not_zero() {
    let line = asked(&[Gpu], &[Gpu]);
    let none = || Read::Gpu(Some(crate::resources_read::busiest(&[], &[])));
    let mut m = after(vec![none()]);
    m.take(raw(1.0, vec![none()]), &line, WARN);
    let row = &m.rows(&[Gpu], Units::default(), 1.0)[0];
    assert_eq!((row.figure.as_str(), row.part), ("—", Some(0)));
    assert!(m.history(Gpu).is_empty(), "ni un punto en la gráfica");
    assert!(!m.gone().has(Gpu), "sigue en su sitio, por si vuelve");
    // Y con uno que no hace nada, sí es un 0 %.
    m.take(raw(2.0, vec![gpu(0.0)]), &line, WARN);
    assert_eq!(m.rows(&[Gpu], Units::default(), 2.0)[0].figure, "0 %");
}

#[test]
fn a_fast_download_does_not_flatten_the_network_for_ever() {
    let line = asked(&[Network], &[Network]);
    let mut m = Monitor::default();
    let mut bytes = 0;
    let mut read = |m: &mut Monitor, at: u32, speed: f64| {
        bytes += speed as u64;
        m.take(raw(f64::from(at), vec![net(&[(1, bytes, 0)])]), &line, WARN);
        let part = m.rows(&[Network], Units::default(), f64::from(at))[0].part.unwrap();
        (m.top(Network), part)
    };
    read(&mut m, 0, 0.0);
    assert_eq!(read(&mut m, 1, 100.0 * MB), (100.0 * MB as f32, 100));
    for at in 2..=61 {
        assert_eq!(read(&mut m, at, 2.0 * MB), (100.0 * MB as f32, 2), "{at}: aún sale en la gráfica");
    }
    assert_eq!(read(&mut m, 62, 2.0 * MB), (2.0 * MB as f32, 100), "ya no");
}

#[test]
fn a_calm_reading_gives_the_same_rows() {
    let all = asked(&Kind::ALL, &[]);
    let mut m = after(vec![gpu(41.0)]);
    let before = m.rows(&[Gpu], Units::default(), 0.0);
    m.take(raw(1.0, vec![gpu(42.3)]), &all, WARN);
    assert_eq!(m.rows(&[Gpu], Units::default(), 1.0), before, "nada que repintar");
    // La batería no: su cifra es la misma que la de su pieza.
    let charge = |percent| vec![Read::Battery(Some(Charge { percent, charging: false }))];
    m.take(raw(2.0, charge(73)), &all, WARN);
    m.take(raw(3.0, charge(72)), &all, WARN);
    assert_eq!(m.rows(&[Battery], Units::default(), 3.0)[0].figure, "72 %");
}

#[test]
fn the_history_follows_the_view() {
    let graph = asked(&[Cpu, Network], &[Cpu, Network]);
    let reads = |n: u64| vec![cpu(n * 500, n * 1_000), net(&[(1, n * 4_000_000, n * 2_000_000)])];
    let mut m = Monitor::default();
    m.take(raw(0.0, reads(0)), &graph, WARN);
    assert!(m.history(Cpu).is_empty(), "sin cifra no hay punto");
    for i in 1..=3u32 {
        m.take(raw(f64::from(i), reads(u64::from(i))), &graph, WARN);
    }
    let values = |h: &History| h.dots(3.0).map(|d| d.value).collect::<Vec<_>>();
    assert_eq!(values(m.history(Cpu)), [50.0; 3]);
    assert_eq!((values(m.history(Network)), values(m.history_up())), (vec![4e6; 3], vec![2e6; 3]));
    assert_eq!((m.top(Cpu), m.top(Network)), (100.0, 4e6));
    // La página se cierra y queda una pieza: los puntos se quedan.
    m.take(raw(4.0, reads(4)), &asked(&[Cpu], &[]), WARN);
    assert_eq!(m.history(Cpu).dots(4.0).count(), 3);
    // Otra vista: lo que no usa se suelta entero.
    m.keep_history(Kinds::of(&[Cpu]));
    assert_eq!((m.history(Network).bytes(), m.history_up().bytes()), (0, 0));
    assert_eq!(m.history(Cpu).dots(4.0).count(), 3);
    m.keep_history(Kinds::NONE);
    assert_eq!(m.history(Cpu).bytes(), 0);
    // El espacio se lee una vez por minuto, pero su línea avanza con las demás.
    let line = asked(&[Space], &[Space]);
    m.take(raw(5.0, vec![space(1, 4)]), &line, WARN);
    m.take(raw(6.0, vec![]), &line, WARN);
    assert_eq!(m.history(Space).dots(6.0).map(|d| d.value).collect::<Vec<_>>(), [75.0, 75.0]);
}

// -------------------------------------------------------- el notch cerrado

#[test]
fn the_five_short_figures() {
    let m = busy();
    let text = |k| m.piece(k, Units::default(), 1.0).map(|p| plain(&p.text));
    let got: Vec<_> = Kind::PIECES.into_iter().map(|k| text(k).unwrap()).collect();
    assert_eq!(got, ["CPU 42 %", "RAM 61 %", "↓ 1,2 MB/s", "Disco 5 %", "C: 84 %"]);
    // La gráfica no puede serlo (D411), y la batería ya tiene la suya.
    assert_eq!((text(Gpu), text(Battery), text(Uptime)), (None, None, None));
    let _l = scoped(Lang::EN);
    assert_eq!((text(Cpu).unwrap(), text(Disk).unwrap()), ("CPU 42%".into(), "Disk 5%".into()));
    let _l = scoped(Lang::from_tag("ar").unwrap());
    assert_eq!(text(Disk).unwrap(), "القرص 5%");
}

/// Los textos más largos de la pieza de `k`, entera.
fn widest(m: &Monitor, k: Kind, u: Units) -> Vec<String> {
    m.chip(k, u, WARN, 0.0).map_or(Vec::new(), |c| c.forms[0].widest.clone())
}

#[test]
fn a_piece_has_its_place_before_the_first_reading() {
    let m = Monitor::default();
    let u = Units::default();
    for k in Kind::PIECES {
        let p = m.piece(k, u, 0.0).unwrap();
        assert!(p.text.ends_with('—'), "{k:?}: {}", p.text);
        assert!(!widest(&m, k, u).is_empty());
    }
    assert_eq!(m.piece(Cpu, u, 0.0).unwrap().text, "CPU —");
    assert_eq!(widest(&m, Cpu, u), ["CPU 100 %"]);
    assert_eq!(widest(&m, Space, u), ["C: 100 %"]);
    assert_eq!(widest(&m, Network, u), ["↓ 888 KB/s", "↓ 888 MB/s", "↓ 888 GB/s"]);
    assert_eq!(widest(&m, Network, Units { bits: true, ..u })[1], "↓ 888 Mb/s");
    assert!(widest(&m, Battery, u).is_empty());
    // Ninguna cifra tiene más letras que lo reservado.
    for n in [0.0, 999.4, 9.94 * MB, 9.96 * MB, 999.0 * MB, 999.6 * MB, 90.0 * GB as f64] {
        assert!(speed_text(n, u).chars().count() <= "888 MB/s".chars().count(), "{n}");
    }
}

fn forms(c: &Chip) -> Vec<&str> {
    c.forms.iter().map(|f| f.text.as_str()).collect()
}

#[test]
fn a_chip_carries_all_it_needs_to_be_drawn() {
    let u = Units::default();
    let chip = |m: &Monitor, k, now| m.chip(k, u, WARN, now).unwrap();
    let m = busy();
    let c = chip(&m, Cpu, 1.0);
    assert_eq!((forms(&c), c.number.as_str()), (vec!["CPU 42 %", "42 %", "42 %"], "42"));
    assert!(c.forms.iter().map(|f| f.tight).eq([false, false, true]));
    assert_eq!(c.forms[0].widest, ["CPU 100 %"]);
    assert_eq!((c.high, c.warns), (false, true));
    // La red no tiene nombre que quitar, ni umbral.
    let n = chip(&m, Network, 1.0);
    assert_eq!((forms(&n), n.warns, n.forms[0].widest.len()), (vec!["↓ 1,2 MB/s"], false, 3));
    // Sin avisos no se guarda sitio para el triángulo.
    assert!(!m.chip(Cpu, u, None, 1.0).unwrap().warns);
    assert_eq!((m.chip(Gpu, u, WARN, 1.0), m.chip(Battery, u, WARN, 1.0)), (None, None));
    // Una cifra de hace más de 90 s no se enseña, aunque nadie la haya cambiado.
    assert!(c.until.is_some_and(|t| t == 1.0 + MAX_GAP_S));
    let old = chip(&m, Cpu, 100.0);
    assert_eq!((forms(&old), old.until), (vec!["CPU —", "—", "—"], None));
    // Antes de medir nada, su sitio.
    let blank = Chip::blank(Memory, u, WARN).unwrap();
    assert_eq!(
        (forms(&blank)[0], &blank.forms[0].widest[..]),
        ("RAM —", &["RAM 100 %".to_string()][..])
    );
    // Lo que este PC no da no tiene.
    let mut m = after(vec![space(1, 2)]);
    m.take(raw(5.0, vec![Read::Space('C', None)]), &asked(&[Space], &[]), WARN);
    for t in 6..10 {
        m.take(raw(f64::from(t), vec![Read::Space('C', None)]), &asked(&[Space], &[]), WARN);
    }
    assert_eq!(m.chip(Space, u, WARN, 9.0), None);
}

#[test]
fn the_sampler_only_speaks_when_what_is_seen_changes_or_had_expired() {
    let shown = Shown {
        pieces: Kinds::of(&[Memory]),
        ..Shown::default()
    };
    let (mut m, mut told) = (Monitor::default(), Told::default());
    let mut read = |shown: Shown, at: f64, free: u64| {
        let room = Read::Memory(Some(Room { free, total: 100 }));
        m.take(raw(at, vec![room]), &asked(&[Memory], &[]), WARN);
        told.news(&m, shown, Units::default(), at)
    };
    // Las horas son las de Windows: la primera puede ser muy tarde.
    assert!(!read(Shown::default(), 5_000.0, 39), "nadie mira");
    assert!(read(shown, 5_005.0, 39));
    for i in 1..=40 {
        assert!(!read(shown, 5_005.0 + 5.0 * f64::from(i), 39), "la misma cifra");
    }
    assert!(read(shown, 5_210.0, 20));
    // El PC ha dormido: la misma cifra, pero la interfaz ya la dio por caducada.
    assert!(read(shown, 9_000.0, 20) && !read(shown, 9_005.0, 20));
    read(Shown::default(), 9_010.0, 20);
    assert!(!read(Shown::default(), 19_000.0, 20), "y sin nadie, tampoco entonces");
    let graph = Shown {
        page: Kinds::of(&[Memory]),
        graphs: Kinds::of(&[Memory]),
        ..Shown::default()
    };
    assert!(read(graph, 19_001.0, 20) && read(graph, 19_002.0, 20), "una gráfica avanza siempre");
}

/// Todas las piezas en el formato `f`.
fn written(f: Format) -> Units {
    Units {
        pieces: [f; 8],
        ..Units::default()
    }
}

#[test]
fn each_format_and_what_takes_over_when_it_does_not_fit() {
    let m = busy();
    let of = |k, f| m.chip(k, written(f), WARN, 1.0).unwrap();
    let look = |k, f| {
        let c = of(k, f);
        let text = |x: &Form| format!("{}{}", if x.icon { "*" } else { "" }, plain(&x.text));
        c.forms.iter().map(text).collect::<Vec<_>>()
    };
    for (k, f, want) in [
        (Cpu, Format::Full, &["CPU 42 %", "42 %", "42 %"][..]),
        (Cpu, Format::Icon, &["*42 %", "42 %", "42 %"]),
        (Cpu, Format::IconNumber, &["*42", "42", "42"]),
        (Cpu, Format::Figure, &["42 %", "42 %"]),
        (Cpu, Format::Number, &["42", "42"]),
        (Memory, Format::Used, &["9,8 GB"]),
        (Memory, Format::OfTotal, &["9,8 / 16 GB", "9,8 GB"]),
        (Space, Format::Free, &["120 GB libres", "120 GB"]),
        (Space, Format::FreeSize, &["120 GB"]),
        (Network, Format::NoArrow, &["1,2 MB/s"]),
        (Network, Format::Up, &["↑ 80 KB/s"]),
        (Network, Format::Both, &["↓ 1,2 MB/s ↑ 80 KB/s", "↓ 1,2 MB/s"]),
    ] {
        assert_eq!(look(k, f), want, "{k:?} {f:?}");
        // Lo que avisa del sitio y de la cifra vieja no depende del formato.
        let c = of(k, f);
        assert_eq!((c.high, c.warns, c.until), {
            let full = of(k, Format::Full);
            (full.high, full.warns, full.until)
        });
        let old = m.chip(k, written(f), WARN, 500.0).unwrap();
        assert!(old.forms.iter().all(|x| x.text.ends_with('—')), "{k:?} {f:?}: {old:?}");
        assert!(old.forms.iter().all(|x| !x.widest.is_empty()));
        // Una letra más estrecha que otra aparte, nada pasa de lo reservado.
        let len = |t: &str| t.chars().count();
        for x in of(k, f).forms {
            let most = x.widest.iter().map(|t| len(t)).max().unwrap();
            assert!(len(&x.text) <= most, "{k:?} {f:?}: {x:?}");
        }
    }
}

#[test]
fn the_sampler_compares_what_the_format_shows() {
    let shown = Shown {
        pieces: Kinds::of(&[Memory, Network]),
        ..Shown::default()
    };
    let read = |free, up| {
        let mut m = after(vec![net(&[(1, 0, 0)])]);
        let room = Read::Memory(Some(Room { free, total: 16 * GB }));
        m.take(raw(1.0, vec![room, net(&[(1, 0, up)])]), &asked(&[Memory, Network], &[]), WARN);
        m
    };
    let (a, b) = (read(8 * GB, 0), read(8 * GB - GB / 16, 0));
    let same = |f, a: &Monitor, b: &Monitor| a.look(shown, written(f), 1.0) == b.look(shown, written(f), 1.0);
    assert!(same(Format::Full, &a, &b) && !same(Format::Used, &a, &b), "el 50 % en las dos");
    let up = read(8 * GB, 5_000_000);
    assert!(same(Format::Full, &a, &up), "la subida no se ve");
    assert!(!same(Format::Up, &a, &up) && !same(Format::Both, &a, &up));
}

#[test]
fn a_figure_never_changes_the_room_it_keeps() {
    // Con lo que sea que se lea, lo reservado es lo mismo: el notch no baila.
    let mut m = Monitor::default();
    let kept = |m: &Monitor| {
        let of = |f: Format| {
            let u = written(f);
            Kind::PIECES.map(|k| {
                m.chip(k, u, WARN, 0.0)
                    .unwrap()
                    .forms
                    .into_iter()
                    .map(|f| f.widest)
                    .collect::<Vec<_>>()
            })
        };
        [Format::Full, Format::Icon, Format::Number, Format::Both].map(of)
    };
    let before = kept(&m);
    for (i, load) in [0u64, 9, 10, 99, 100].into_iter().enumerate() {
        let t = i as f64 * 5.0;
        let (i, load) = (i as u64, load * 100);
        let clock = (i + 1) * 10_000;
        m.take(
            raw(
                t,
                vec![
                    cpu(clock - load, clock),
                    net(&[(1, i * i * 1_000_000_000, 0)]),
                    space(10_000 - load, 10_000),
                ],
            ),
            &asked(&[Cpu, Network, Space], &[]),
            WARN,
        );
        assert_eq!(kept(&m), before, "{load}");
    }
}

#[test]
fn the_example_does_not_measure_anything() {
    for k in Kind::PIECES {
        let c = Chip::example(k, Units::default(), WARN).unwrap();
        assert!(!c.forms[0].text.ends_with('—') && !c.high, "{c:?}");
    }
    let text = |k| Chip::example(k, Units::default(), WARN).unwrap().forms[0].text.clone();
    assert_eq!((text(Cpu), text(Space)), ("CPU 42 %".into(), "C: 84 %".into()));
}

// ---------------------------------------------- lo que usa el muestreador

#[test]
fn only_what_is_on_the_screen_asks_for_a_frame() {
    let keep = Page {
        keep_measuring: true,
        ..PAGE
    };
    let at = |seen: &[Seen], away| shown(seen, away, &keep, Kinds::NONE);
    // Medir con la página cerrada no enseña nada: la interfaz no se entera.
    assert_eq!(at(&[CLOSED], false), Shown::default());
    let s = at(&[pieces(&[Disk, Battery]), OPEN, pieces(&[Cpu])], false);
    assert_eq!((s.page, s.pieces), (Kinds::of(PAGE.show), Kinds::of(&[Cpu, Disk])));
    assert_eq!(s.graphs, Kinds::of(&[Cpu]));
    let bars = Page { view: View::Bars, ..PAGE };
    assert_eq!(shown(&[OPEN], false, &bars, Kinds::NONE).graphs, Kinds::NONE);
    // Escondido, bloqueado o apagada en Configuración, nada.
    assert_eq!(at(&[OPEN], true), Shown::default());
    assert_eq!(at(&[Seen { hidden: true, ..OPEN }], false), Shown::default());
    assert_eq!(shown(&[OPEN], false, &Page { on: false, ..PAGE }, Kinds::NONE), Shown::default());
}

#[test]
fn a_look_changes_only_with_what_is_seen() {
    let u = Units::default();
    let memory = |free| vec![Read::Memory(Some(Room { free, total: 16 * GB }))];
    let (mut m, mut more) = (after(memory(8 * GB)), after(memory(8 * GB)));
    more.take(raw(1.0, memory(8 * GB - GB / 8)), &asked(&[Memory], &[]), WARN);
    let page = Shown {
        page: Kinds::of(&[Memory]),
        ..Shown::default()
    };
    let piece = Shown {
        pieces: Kinds::of(&[Memory]),
        ..Shown::default()
    };
    // El detalle, "8,1 de 16 GB", sale en la página y no en la pieza.
    assert_ne!(m.look(page, u, 1.0), more.look(page, u, 1.0));
    assert_eq!(m.look(piece, u, 1.0), more.look(piece, u, 1.0));
    assert_eq!(m.look(Shown::default(), u, 1.0), Look::default());
    // Dejar de existir también se ve.
    let before = m.look(piece, u, 1.0);
    for i in 1..=4 {
        m.take(raw(f64::from(i), vec![Read::Memory(None)]), &asked(&[Memory], &[]), WARN);
    }
    assert_ne!(m.look(piece, u, 4.0), before);
}

#[test]
fn the_second_round_comes_soon_and_the_rest_at_their_pace() {
    let n = asked(&[Cpu], &[]);
    let last = |quick| Some(Round { at: 100.0, quick });
    assert!(n.next_round(None, true) <= 0.0, "la primera, ya");
    assert_eq!(n.next_round(last(true), false), 100.3);
    assert_eq!(n.next_round(last(false), false), 101.0);
    // Uno que se añade no espera a su turno, pero tampoco va pegado a la
    // vuelta anterior: con menos de 0,1 s no saldría ninguna cifra.
    let soon = n.next_round(last(false), true) - 100.0;
    assert!((0.1..0.3).contains(&soon), "{soon}");
    let slow = Needs { every_s: 30, ..n };
    assert_eq!(slow.next_round(last(true), false), 100.3);
    assert_eq!(slow.next_round(last(false), false), 130.0);
}

#[test]
fn what_answers_and_what_needs_two_readings() {
    assert!(cpu(1, 2).answered() && Read::Uptime(3).answered() && gpu(1.0).answered());
    assert!(!Read::Cpu(None).answered() && !Read::Space('C', None).answered() && !Read::Battery(None).answered());
    let two: Vec<_> = Kind::ALL.into_iter().filter(|k| k.needs_two()).collect();
    assert_eq!(two, [Cpu, Gpu, Network, Disk]);
}

#[test]
fn a_photo_says_what_is_there_and_how_it_goes() {
    let photo = |json: &str| Photo::from_value(&serde_json::from_str(json).unwrap());
    let p = photo(
        r#"{"ago":12,"cpu":42.5,"memory":{"used":3,"total":4},"gpu":{"load":18,"memory":7},
        "network":{"down":5000,"up":6000},"disk":{"busy":5,"bytes":9000},"space":{"drive":"D","used":1,"total":4},
        "battery":{"percent":73,"charging":true},"uptime":60}"#,
    );
    assert_eq!((p.ago, p.now.len()), (12.0, 8));
    let got: Vec<_> = rates(Some(&raw(1.0, p.before)), &raw(2.0, p.now))
        .into_iter()
        .map(|r| r.1)
        .collect();
    let charge = Charge {
        percent: 73,
        charging: true,
    };
    let want = [
        Value::Cpu(42.5),
        Value::Memory(Room { free: 1, total: 4 }),
        Value::Gpu {
            load: 18.0,
            memory: Some(7),
        },
        Value::Network { down: 5e3, up: 6e3 },
        Value::Disk { busy: 5.0, bytes: 9e3 },
        Value::Space('D', Room { free: 3, total: 4 }),
        Value::Battery(charge),
        Value::Uptime(60),
    ];
    assert_eq!(got, want.map(Reading::Is));
    // Lo que no está, o está mal, es que este PC no lo tiene.
    let p = photo(r#"{"cpu":1,"gpu":null,"memory":7,"battery":{}}"#);
    let there: Vec<_> = p.now.iter().filter(|r| r.answered()).map(Read::kind).collect();
    assert_eq!((there, p.before.len()), (vec![Cpu], 1));
}

#[test]
fn a_row_goes_as_chosen() {
    let row = |kind, rows| {
        let u = Units { rows, ..Units::default() };
        let r = Monitor::example(Kinds::NONE).rows(&[kind], u, EXAMPLE_AT).remove(0);
        (r.title(), r.figure, r.detail, r.sized)
    };
    let of = |kind, rows| {
        let (_, figure, detail, sized) = row(kind, rows);
        format!("{figure} · {detail} · {sized}")
    };
    let look = RowLook::default;
    let memory = [0, 1, 2].map(|memory| of(Memory, RowLook { memory, ..look() }));
    let space = [0, 1, 2].map(|space| of(Kind::Space, RowLook { space, ..look() }));
    assert_eq!(
        memory,
        ["63 % · 10 de 16 GB · false", "10 GB · 63 % · true", "63 % · 6,0 GB libres · false"]
    );
    assert_eq!(
        space,
        [
            "78 % · 110 GB libres · false",
            "78 % · 390 de 500 GB · false",
            "390 GB · 78 % · true"
        ]
    );
    let net = [0, 1, 2].map(|network| row(Network, RowLook { network, ..look() }));
    assert_eq!((&net[1].1, &net[1].2[..]), (&net[0].1, ""), "la bajada, igual; la subida, fuera");
    assert_eq!((&net[2].1, &net[2].2[..]), (&net[0].2, ""), "y al revés");
    let bar = |network| {
        let rows = RowLook { network, ..look() };
        let u = Units { rows, ..Units::default() };
        Monitor::example(Kinds::NONE)
            .rows(&[Network], u, EXAMPLE_AT)
            .remove(0)
            .part
            .unwrap()
    };
    assert!(bar(2) < bar(0), "la barra, la de lo que se enseña");
    for k in Kind::ALL {
        assert_eq!(row(k, RowLook { bare: true, ..look() }).2, "", "{k:?}");
        assert_eq!(row(k, look()).0, k.label());
    }
    assert_eq!([Cpu, Memory, Gpu].map(|k| k.title(true)), ["CPU", "RAM", "GPU"]);
}

#[test]
fn a_figure_can_be_split_from_its_unit() {
    let row = |figure: &str| Row {
        kind: Kind::Network,
        short: false,
        figure: figure.to_string(),
        sized: true,
        detail: String::new(),
        part: Some(0),
        high: false,
    };
    for (figure, number, rest) in [
        ("↓ 1,2 MB/s", "1,2", "↓ MB/s"),
        ("↓ 888 KB/s", "888", "↓ KB/s"),
        ("↓ ١٫٢ م.ب/ث", "١٫٢", "↓ م.ب/ث"),
        ("↓ MB 7/s", "7", "↓ MB/s"),
        // Sin flecha, sin el hueco de delante: va centrada.
        ("10 GB", "10", "GB"),
        ("—", "—", ""),
    ] {
        assert_eq!(row(figure).number(), (number, rest.to_string()), "{figure}");
    }
}
