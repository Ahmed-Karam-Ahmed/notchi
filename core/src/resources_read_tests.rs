use super::*;
use crate::resources::{CpuTimes, Room};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;
use Kind::{Cpu, Disk, Gpu, Memory, Space};

/// Lectores de mentira: qué se abrió, qué se leyó y cuántos siguen abiertos.
#[derive(Default)]
struct Bench {
    opened: Mutex<Vec<Kind>>,
    reads: Mutex<Vec<Kind>>,
    live: AtomicUsize,
}

struct Live(Arc<Bench>);

impl Drop for Live {
    fn drop(&mut self) {
        self.0.live.fetch_sub(1, SeqCst);
    }
}

impl Bench {
    /// `answer(k, n)`: lo que contesta `k` a su lectura número `n`; `None`, no
    /// se deja abrir.
    fn open(self: &Arc<Self>, answer: impl Fn(Kind, u64) -> Option<Read> + Send + Sync + 'static) -> Open {
        let (bench, answer) = (self.clone(), Arc::new(answer));
        Arc::new(move |k, _: &Picks| {
            bench.opened.lock().unwrap().push(k);
            answer(k, 0)?;
            bench.live.fetch_add(1, SeqCst);
            let (live, answer, mut n) = (Live(bench.clone()), answer.clone(), 0);
            Some(Box::new(move |_| {
                n += 1;
                live.0.reads.lock().unwrap().push(k);
                answer(k, n).unwrap()
            }))
        })
    }

    fn times(&self, k: Kind) -> usize {
        self.reads.lock().unwrap().iter().filter(|r| **r == k).count()
    }
}

/// Un PC al 50 %, siempre igual.
fn steady(k: Kind, n: u64) -> Option<Read> {
    Some(match k {
        Cpu => Read::Cpu(Some(CpuTimes {
            idle: n * 50,
            total: n * 100,
        })),
        Memory => Read::Memory(Some(Room { free: 1, total: 2 })),
        _ => missing(k, 0.0),
    })
}

// ------------------------------------------------------------- las vueltas

fn one_round(r: &mut Readers, kinds: &[Kind], at: f64) -> (Raw, bool) {
    let needs = Needs {
        kinds: Kinds::of(kinds),
        every_s: 1,
        history: Kinds::NONE,
    };
    r.round(&needs, at)
}

#[test]
fn one_that_fails_does_not_take_the_others_with_it() {
    let bench = Arc::<Bench>::default();
    let open = bench.open(|k, n| if k == Gpu { None } else { steady(k, n) });
    let mut r = Readers::new(open, [0.0; 8]);
    // La gráfica no se abre; el disco se abre y no contesta.
    let kinds = [Cpu, Gpu, Disk, Memory];
    let (raw, quick) = one_round(&mut r, &kinds, 10.0);
    assert!(quick);
    let answered = |raw: &Raw| raw.reads.iter().filter(|r| r.answered()).map(Read::kind).collect::<Vec<_>>();
    assert_eq!((raw.reads.len(), answered(&raw)), (4, vec![Cpu, Memory]));
    for i in 0..500 {
        let (raw, quick) = one_round(&mut r, &kinds, 11.0 + f64::from(i));
        assert!(!quick && answered(&raw) == [Cpu, Memory]);
    }
    let opened = |k| bench.opened.lock().unwrap().iter().filter(|o| **o == k).count();
    assert_eq!((opened(Gpu), opened(Disk), opened(Cpu)), (1, 1, 1), "sin reintentos");
    assert_eq!(bench.live.load(SeqCst), 2);
    // Pasado su rato, una vez más; y se recuerda con otro hilo.
    one_round(&mut r, &kinds, 611.0);
    assert_eq!(opened(Gpu), 2);
    let mut other = Readers::new(r.open.clone(), r.retry);
    one_round(&mut other, &[Gpu], 700.0);
    assert_eq!(opened(Gpu), 2);
}

#[test]
fn one_that_stops_answering_is_closed_and_tried_again_in_a_minute() {
    let bench = Arc::<Bench>::default();
    let open = bench.open(|k, n| if n > 2 { Some(missing(k, 0.0)) } else { steady(k, n) });
    let mut r = Readers::new(open, [0.0; 8]);
    let live = |r: &mut Readers, at| {
        one_round(r, &[Cpu], at);
        bench.live.load(SeqCst)
    };
    let got: Vec<_> = (1..=6).map(|i| live(&mut r, f64::from(i))).collect();
    assert_eq!(got, [1, 1, 1, 1, 1, 0]);
    assert_eq!((live(&mut r, 65.0), live(&mut r, 66.0)), (0, 1));
}

#[test]
fn space_goes_at_its_own_pace_and_a_long_gap_asks_for_two_rounds() {
    let bench = Arc::<Bench>::default();
    let open = bench.open(|k, n| match k {
        Space => Some(Read::Space('C', Some(Room { free: 1, total: 2 }))),
        _ => steady(k, n),
    });
    let mut r = Readers::new(open, [0.0; 8]);
    let quick: Vec<_> = (0..120).map(|i| one_round(&mut r, &[Cpu, Space], f64::from(i)).1).collect();
    assert!(quick[0] && !quick[1..].contains(&true));
    assert_eq!((bench.times(Cpu), bench.times(Space)), (120, 2));
    // El PC ha dormido una hora.
    assert!(one_round(&mut r, &[Cpu], 4000.0).1);
    assert!(!one_round(&mut r, &[Cpu], 4000.3).1);
}

#[test]
fn choosing_another_one_opens_only_that_again_and_at_once() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let open: Open = {
        let seen = seen.clone();
        Arc::new(move |k, p: &Picks| {
            seen.lock().unwrap().push((k, p.gpu.clone(), p.disk.clone()));
            // Una gráfica que no se deja abrir hasta que se elige otra.
            (k != Gpu || !p.gpu.is_empty()).then(|| Box::new(move |_| steady(k, 1).unwrap()) as Reader)
        })
    };
    let mut r = Readers::new(open, [0.0; 8]);
    let kinds = [Memory, Gpu, Disk];
    one_round(&mut r, &kinds, 10.0);
    assert_eq!(seen.lock().unwrap().len(), 3);
    assert!(!r.unread(Kinds::of(&kinds)));
    let picks = Arc::new(Picks {
        gpu: "B".into(),
        ..Picks::default()
    });
    r.choose(&picks);
    assert!(r.unread(Kinds::of(&[Gpu])) && !r.unread(Kinds::of(&[Memory])));
    // Sin esperar los diez minutos de una que no se abre.
    one_round(&mut r, &kinds, 11.0);
    r.choose(&picks);
    one_round(&mut r, &kinds, 12.0);
    assert_eq!(seen.lock().unwrap()[3..], [(Gpu, "B".to_string(), String::new())]);
}

#[test]
fn the_chosen_one_is_found_by_its_name() {
    let all = [("Ethernet".to_string(), 7), ("Wi-Fi".to_string(), 9)];
    assert_eq!(
        (picked(&all, "Wi-Fi"), picked(&all, ""), picked(&all, "USB")),
        (Some(9), None, None)
    );
}

// ------------------------------------------------ los nombres de la gráfica

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn an_engine_by_its_name() {
    let of = |s: &str| engine(&wide(s));
    let name = "pid_1234_luid_0x00000001_0x0000C8F5_phys_0_eng_3_engtype_VideoDecode";
    assert_eq!(of(name), Some((0x1_0000_C8F5, 0, 3)));
    assert_eq!(of("pid_4_luid_0x00000000_0x0000c8f5_phys_1_eng_12_engtype_"), Some((0xC8F5, 1, 12)));
    for bad in [
        "",
        "_Total",
        "pid_4_luid_0x_0x1_phys_0_eng_0",
        "pid_4_luid_0x1_0x1_phys_0_engtype_3D",
        "pid_4_luid_0x1FFFFFFFF_0x1_phys_0_eng_1",
    ] {
        assert_eq!(of(bad), None, "{bad}");
    }
    assert_eq!(luid(&wide("luid_0x00000000_0x0000C8F5_phys_0")).map(|l| l.0), Some(0xC8F5));
}

#[test]
fn the_busiest_engine_and_the_memory_of_its_card() {
    let memory = [(1, 100), (2, 900), (2, 50)];
    let of = |engines: &[(Engine, f64)]| {
        let g = busiest(engines, &memory);
        (g.load.unwrap(), g.memory)
    };
    assert_eq!(of(&[((1, 0, 0), 30.0), ((2, 0, 0), 12.0), ((1, 0, 1), 5.0)]), (30.0, Some(100)));
    assert_eq!(
        of(&[((1, 0, 0), 0.0), ((2, 0, 0), 0.0)]),
        (0.0, Some(950)),
        "paradas: la que más tiene"
    );
    assert_eq!(of(&[((3, 0, 0), 180.0)]), (100.0, None), "sin memoria, y nunca más de 100");
    // Sin ningún motor no hay dato: un 0 % sería inventado.
    assert_eq!(busiest(&[], &memory), GpuLoad::default());
}
