use super::*;
use crate::events::SendHwnd;
use notchi_core::resources::History;
use notchi_core::resources_read::{missing, ORDER};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use Kind::{Battery, Cpu, Gpu, Memory, Network, Space, Uptime};

const LONG: Duration = Duration::from_secs(20);

fn ask(kinds: &[Kind], every_s: u32) -> Ask {
    Ask {
        needs: Needs {
            kinds: Kinds::of(kinds),
            every_s,
            history: Kinds::NONE,
        },
        shown: Shown {
            pieces: Kinds::of(kinds),
            ..Shown::default()
        },
        units: Units::default(),
        warn: None,
    }
}

fn sink() -> (EventSink, Receiver<AppEvent>) {
    let (tx, rx) = channel();
    (EventSink::new(tx, SendHwnd(0)), rx)
}

/// Lectores de mentira: qué se abrió, qué se leyó y cuántos siguen abiertos.
#[derive(Default)]
struct Bench {
    opened: Mutex<Vec<Kind>>,
    reads: Mutex<Vec<(Kind, Instant)>>,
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
                live.0.reads.lock().unwrap().push((k, Instant::now()));
                answer(k, n).unwrap()
            }))
        })
    }

    fn times(&self, k: Kind) -> Vec<Instant> {
        let reads = self.reads.lock().unwrap();
        reads.iter().filter(|r| r.0 == k).map(|r| r.1).collect()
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

fn until(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < LONG, "no llega: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// El hilo guarda una copia de `state`: con una sola, ya no hay hilo.
fn alone(s: &Sampler) -> bool {
    Arc::strong_count(&s.state) == 1
}

fn figure(s: &Sampler, k: Kind) -> Option<String> {
    s.monitor(|m| m.piece(k, Units::default(), now()).map(|p| p.text))
}

// ----------------------------------------------------------------- el hilo

#[test]
fn nothing_exists_until_it_is_asked_and_nothing_is_left() {
    let (bench, (sink, rx)) = (Arc::<Bench>::default(), sink());
    let mut s = Sampler::with(sink, bench.open(steady));
    s.set(None);
    assert!(alone(&s) && lock(&s.state).change.is_none() && bench.opened.lock().unwrap().is_empty());
    s.set(Some(ask(&[Cpu, Memory], 30)));
    assert!(!alone(&s) && lock(&s.state).change.is_some());
    until("las cifras", || figure(&s, Cpu).is_some_and(|f| f.contains("50")));
    assert_eq!(bench.live.load(SeqCst), 2);
    s.set(None);
    until("que acabe el hilo", || alone(&s));
    assert!(lock(&s.state).change.is_none());
    assert_eq!(bench.live.load(SeqCst), 0, "los contadores, cerrados");
    // Lo medido sigue ahí para pintarlo si se vuelve enseguida.
    assert!(figure(&s, Memory).unwrap().contains("50"));
    assert!(matches!(rx.try_recv(), Ok(AppEvent::Resources)));
}

#[test]
fn letting_it_go_stops_the_thread() {
    let (bench, (sink, _rx)) = (Arc::<Bench>::default(), sink());
    let mut s = Sampler::with(sink, bench.open(steady));
    s.set(Some(ask(&[Cpu], 30)));
    let state = s.state.clone();
    drop(s);
    until("que acabe el hilo", || Arc::strong_count(&state) == 1);
    assert!(lock(&state).change.is_none() && bench.live.load(SeqCst) == 0);
}

#[test]
fn the_second_round_does_not_wait_for_its_turn() {
    let (bench, (sink, _rx)) = (Arc::<Bench>::default(), sink());
    let mut s = Sampler::with(sink, bench.open(steady));
    // Cada 30 s: sin la vuelta rápida, no llegaría.
    s.set(Some(ask(&[Cpu], 30)));
    until("la segunda", || bench.times(Cpu).len() == 2);
    // Uno que se añade tampoco espera; y el que ya estaba conserva su cifra.
    s.set(Some(ask(&[Cpu, Memory], 30)));
    until("el nuevo", || !bench.times(Memory).is_empty());
    until("su cifra", || figure(&s, Memory).unwrap().contains("50"));
    assert!(figure(&s, Cpu).unwrap().contains("50"));
    let t = bench.times(Cpu);
    assert!(t.windows(2).all(|w| w[1] - w[0] >= Duration::from_millis(100)), "{t:?}");
}

#[test]
fn asking_for_the_same_does_not_wake_it() {
    let (bench, (sink, _rx)) = (Arc::<Bench>::default(), sink());
    let mut s = Sampler::with(sink, bench.open(steady));
    s.set(Some(ask(&[Memory], 30)));
    until("la primera", || bench.times(Memory).len() == 1);
    for _ in 0..50 {
        s.set(Some(ask(&[Memory], 30)));
        // Otro ritmo sí lo despierta, pero no lo adelanta.
        s.set(Some(ask(&[Memory], 29)));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(bench.times(Memory).len(), 1);
    assert_eq!(bench.opened.lock().unwrap().len(), 1);
}

#[test]
fn what_is_no_longer_asked_is_closed() {
    let (bench, (sink, _rx)) = (Arc::<Bench>::default(), sink());
    let mut s = Sampler::with(sink, bench.open(steady));
    s.set(Some(ask(&[Cpu, Memory], 30)));
    until("los dos", || bench.live.load(SeqCst) == 2);
    s.set(Some(ask(&[Memory], 30)));
    until("uno solo", || bench.live.load(SeqCst) == 1);
}

#[test]
fn it_only_speaks_when_something_seen_changes() {
    let (bench, (sink, rx)) = (Arc::<Bench>::default(), sink());
    let mut s = Sampler::with(sink, bench.open(steady));
    let mut a = ask(&[Cpu], 1);
    s.set(Some(a));
    until("cuatro lecturas", || bench.times(Cpu).len() >= 4);
    // "—" y "50 %": dos avisos, aunque se haya leído más veces.
    assert_eq!(rx.try_iter().count(), 2);
    // Midiendo para la gráfica con la página cerrada: ninguno.
    a.needs.history = Kinds::of(&[Cpu]);
    a.shown = Shown::default();
    s.set(None);
    until("que acabe", || alone(&s));
    s.set(Some(a));
    let n = bench.times(Cpu).len();
    until("tres más", || bench.times(Cpu).len() >= n + 3);
    assert_eq!(rx.try_iter().count(), 0);
    assert!(!s.monitor(|m| History::is_empty(m.history(Cpu))));
    // Con ella a la vista, uno por lectura.
    a.shown.page = Kinds::of(&[Cpu]);
    a.shown.graphs = a.shown.page;
    s.set(Some(a));
    let n = bench.times(Cpu).len();
    until("otras tres", || bench.times(Cpu).len() >= n + 3);
    assert!(rx.try_iter().count() >= 2);
}

#[test]
fn a_slow_reading_does_not_stop_the_interface_nor_make_a_second_thread() {
    let (go, gate) = channel::<()>();
    let gate = Mutex::new(gate);
    let (bench, (sink, rx)) = (Arc::<Bench>::default(), sink());
    let open = bench.open(move |k, n| {
        if n == 1 {
            let _ = gate.lock().unwrap().recv();
        }
        steady(k, n)
    });
    let mut s = Sampler::with(sink, open);
    s.set(Some(ask(&[Memory], 30)));
    until("la lectura lenta", || !bench.times(Memory).is_empty());
    let t = Instant::now();
    for _ in 0..100 {
        s.set(None);
        s.set(Some(ask(&[Memory], 30)));
        s.monitor(|_| ());
    }
    s.set(None);
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    assert_eq!(Arc::strong_count(&s.state), 2, "un hilo");
    go.send(()).unwrap();
    until("que acabe", || alone(&s));
    // Lo leído cuando ya no se quería no se cuenta.
    assert_eq!(rx.try_iter().count(), 0);
    assert_eq!(bench.live.load(SeqCst), 0);
}

#[test]
fn asking_again_while_it_closes_keeps_the_same_thread() {
    /// Un lector que tarda en cerrarse: avisa y espera permiso.
    struct Slow(std::sync::mpsc::Sender<()>, Arc<Mutex<Receiver<()>>>);
    impl Drop for Slow {
        fn drop(&mut self) {
            let _ = self.0.send(());
            let _ = self.1.lock().unwrap().recv();
        }
    }
    let ((closing, closes), (go, gate)) = (channel(), channel());
    let (closing, gate) = (Mutex::new(closing), Arc::new(Mutex::new(gate)));
    let open: Open = Arc::new(move |k, _: &Picks| {
        let slow = Slow(closing.lock().unwrap().clone(), gate.clone());
        Some(Box::new(move |_| {
            let _ = &slow;
            steady(k, 1).unwrap()
        }))
    });
    let (sink, rx) = sink();
    let mut s = Sampler::with(sink, open);
    s.set(Some(ask(&[Memory], 30)));
    rx.recv_timeout(LONG).unwrap();
    s.set(None);
    closes.recv_timeout(LONG).unwrap();
    s.set(Some(ask(&[Memory], 30)));
    go.send(()).unwrap();
    // El mismo hilo vuelve a abrir y a leer.
    rx.recv_timeout(LONG).expect("se paró con algo pedido");
    assert_eq!(Arc::strong_count(&s.state), 2);
    drop(go);
}

#[test]
fn choosing_another_disk_forgets_the_old_one_and_reads_the_new() {
    let (sink, _rx) = sink();
    // Un disco que lleva mil veces más bytes que el otro.
    let open: Open = Arc::new(move |k, p: &Picks| {
        let (mut n, by) = (0, if p.disk == "D" { 1 } else { 1000 });
        Some(Box::new(move |_| {
            n += 1;
            match k {
                Kind::Disk => Read::Disk(Some(DiskTimes {
                    bytes: n * by,
                    idle: n * 50,
                    clock: n * 100,
                })),
                _ => steady(k, n).unwrap(),
            }
        }))
    });
    let mut s = Sampler::with(sink, open);
    let picks = Picks {
        disk: "D".into(),
        ..Picks::default()
    };
    let kinds = [Kind::Disk, Memory];
    s.set(Some(ask(&kinds, 30)));
    until("la cifra", || figure(&s, Kind::Disk).is_some_and(|f| f.contains("50")));
    s.choose(picks.clone());
    assert!(figure(&s, Kind::Disk).unwrap().contains('—'), "la de antes, olvidada");
    assert!(figure(&s, Memory).unwrap().contains("50"), "lo demás sigue");
    // Sin esperar a los 30 s: se abre el nuevo y se lee dos veces.
    until("la nueva", || figure(&s, Kind::Disk).is_some_and(|f| f.contains("50")));
    // Elegir lo mismo no lo toca.
    s.choose(picks);
    assert!(figure(&s, Kind::Disk).unwrap().contains("50"));
    assert_eq!(s.threads(), 1);
    s.set(None);
    until("que acabe el hilo", || alone(&s));
}

#[test]
fn looking_around_is_one_message_and_nothing_stays() {
    let (sink, rx) = sink();
    let s = Sampler::with(sink, Arc::<Bench>::default().open(steady));
    s.look_around(Parts::example);
    let got = rx.recv_timeout(LONG).unwrap();
    assert!(matches!(got, AppEvent::ResourceParts(p) if p == Parts::example()));
    assert!(alone(&s) && lock(&s.state).change.is_none(), "el muestreador no arranca");
}

#[test]
fn a_photo_takes_the_place_of_the_thread() {
    let (bench, (sink, rx)) = (Arc::<Bench>::default(), sink());
    let mut s = Sampler::with(sink, bench.open(steady));
    let photo = |json: &str| match crate::sim::parse(json) {
        Some(AppEvent::SimResources(p)) => p,
        other => panic!("{other:?}"),
    };
    s.set(Some(ask(&[Cpu], 30)));
    s.simulate(photo(r#"{"resources":{"cpu":42,"network":{"down":2097152}}}"#));
    until("que acabe el hilo", || alone(&s));
    assert!(figure(&s, Cpu).unwrap().contains("42"));
    assert!(figure(&s, Network).unwrap().contains("2,0"));
    assert_eq!(figure(&s, Gpu), None, "no está en la foto");
    assert!(matches!(rx.try_recv(), Ok(AppEvent::Resources)));
    // Ni al pedir otra cosa.
    s.set(None);
    s.set(Some(ask(&[Cpu, Memory], 1)));
    assert!(alone(&s));
}

#[test]
fn a_photo_speaks_like_the_thread_only_if_something_seen_changes() {
    let (sink, rx) = sink();
    let mut s = Sampler::with(sink, Arc::<Bench>::default().open(steady));
    let shot = |s: &mut Sampler, cpu: u32, down: u32| {
        s.simulate(Photo::from_value(&serde_json::json!({ "cpu": cpu, "network": { "down": down } })));
        rx.try_iter().filter(|e| matches!(e, AppEvent::Resources)).count()
    };
    assert_eq!(shot(&mut s, 7, 0), 0, "nadie mira");
    s.set(Some(ask(&[Cpu], 30)));
    assert_eq!(shot(&mut s, 42, 0), 1);
    assert_eq!(shot(&mut s, 42, 9_000_000), 0, "la red no está a la vista");
    assert_eq!(shot(&mut s, 80, 0), 1);
    // Con una gráfica a la vista, cada una.
    let mut a = ask(&[Cpu], 30);
    (a.shown.page, a.shown.graphs) = (a.shown.pieces, a.shown.pieces);
    s.set(Some(a));
    assert_eq!((shot(&mut s, 80, 0), shot(&mut s, 80, 0)), (1, 1));
}

// ------------------------------------------------------ lo que dice Windows

#[test]
fn only_real_adapters_and_the_size_windows_expects() {
    assert!(is_physical(0b0000_0001) && is_physical(0b0000_0101));
    assert!(!is_physical(0) && !is_physical(0b11) && !is_physical(0b10));
    assert_eq!(size_of::<MIB_IF_ROW2>(), 1352);
    assert_eq!(std::mem::offset_of!(MIB_IF_TABLE2, Table), 8);
}

/// Los que no están "a comprobar", leídos de verdad.
const SURE: [Kind; 6] = [Cpu, Memory, Network, Space, Battery, Uptime];

#[test]
fn windows_answers_what_every_pc_has() {
    let mut r = Readers::new(Arc::new(open), [0.0; 8]);
    let mut m = Monitor::default();
    let a = ask(&SURE, 1);
    let first = now();
    m.take(r.round(&a.needs, first).0, &a.needs, None);
    std::thread::sleep(Duration::from_millis(300));
    m.take(r.round(&a.needs, now()).0, &a.needs, None);
    for row in m.rows(&[Cpu, Memory, Space, Network, Uptime], Units::default(), now()) {
        assert_ne!(row.figure, "—", "{:?}", row.kind);
    }
    assert!(!m.gone().has(Cpu) && !m.gone().has(Memory) && !m.gone().has(Network) && !m.gone().has(Space));
    assert!(now() >= first + 0.25);
}

#[test]
fn a_choice_that_is_not_in_this_pc_reads_what_it_would_without_it() {
    let odd = Picks {
        gpu: "No existe".into(),
        disk: "Q".into(),
        net: "No existe".into(),
    };
    let fixed = is_fixed('Q');
    assert!(fixed || drive(&odd) == windows_drive());
    let links = |only: &str| Net::open(only).unwrap().read(now()).unwrap().len();
    assert_eq!(links(&odd.net), links(""));
    // Y cada uno de los que hay, solo él.
    for (name, luid) in Net::open("").unwrap().all().unwrap() {
        let mut one = Net::open(&name).unwrap();
        assert!(one.read(now()).is_some_and(|l| l.len() <= 1), "un adaptador como mucho");
        assert_eq!(one.luids.len(), 1);
        // Dos con el mismo nombre no puede haber: Windows no deja.
        assert_eq!(one.luids[0], luid);
    }
}

/// Dice que `what` no se ha podido comprobar aquí. Directo a la salida de
/// errores: `cargo test` se guarda lo que escriben los que pasan.
fn not_run(what: &str, why: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "NO CORRIDA {what}: {why}");
}

/// Lee `k` de verdad cada 300 ms hasta tener cifra, tres segundos como mucho.
fn real_figure(k: Kind, picks: &Picks) -> Result<notchi_core::resources::Row, String> {
    let mut r = Readers::new(Arc::new(open), [0.0; 8]);
    r.choose(&Arc::new(picks.clone()));
    let (mut m, needs) = (Monitor::default(), ask(&[k], 1).needs);
    for _ in 0..10 {
        m.take(r.round(&needs, now()).0, &needs, None);
        if m.gone().has(k) {
            return Err("este PC no lo da".into());
        }
        let row = m.rows(&[k], Units::default(), now()).remove(0);
        if row.figure != "—" {
            return Ok(row);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err("contesta, pero sin ninguna cifra".into())
}

#[test]
fn the_graphics_and_the_disk_are_read_for_real_where_there_are() {
    let mut picks = vec![
        ("la gráfica", Gpu, Picks::default()),
        ("el disco de Windows", Kind::Disk, Picks::default()),
    ];
    let there = unsafe { GetLogicalDrives() };
    for d in ('A'..='Z').filter(|d| there >> (*d as u32 - 65) & 1 == 1 && *d != windows_drive() && is_fixed(*d)) {
        let disk = d.to_string();
        picks.push(("otro disco", Kind::Disk, Picks { disk, ..Picks::default() }));
    }
    for (what, k, picks) in &picks {
        match real_figure(*k, picks) {
            // La cifra es la de este PC: no se escribe en ningún sitio.
            Ok(row) => {
                assert!(
                    row.part.is_some_and(|p| p <= 100) && row.figure.contains(|c: char| c.is_numeric()),
                    "{what}"
                );
                assert!(*k != Kind::Disk || !row.detail.is_empty(), "{what}: su velocidad");
            }
            Err(why) => not_run(&format!("{what} de verdad"), &why),
        }
    }
    if picks.len() == 2 {
        not_run("otro disco de verdad", "solo hay uno");
    }
}

// --------------------------------------- en un proceso aparte, sin nadie más

fn handles() -> u32 {
    let mut n = 0;
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) }.unwrap();
    n
}

fn loaded(dll: PCWSTR) -> bool {
    unsafe { GetModuleHandleW(dll) }.is_ok()
}

/// Lanza el test `name` solo: los identificadores se cuentan por proceso, y
/// aquí hay otros tests abriendo y cerrando los suyos.
fn alone_in_a_process(name: &str) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("services::resources::tests::{name}"),
            "--ignored",
            "--test-threads=1",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

fn cycles(times: usize, open: Open, kinds: &[Kind]) {
    let (sink, rx) = sink();
    let mut s = Sampler::with(sink, open);
    let mut cycle = || {
        s.set(Some(ask(kinds, 30)));
        rx.recv_timeout(LONG).unwrap();
        s.set(None);
        until("que acabe el hilo", || alone(&s));
        while rx.try_recv().is_ok() {}
    };
    // El primero deja lo que Windows guarda por proceso.
    cycle();
    let before = handles();
    for _ in 0..times {
        cycle();
    }
    until("los identificadores de antes", || handles() <= before);
}

#[test]
fn a_hundred_starts_leave_no_handles() {
    alone_in_a_process("child_a_hundred_starts");
}

#[test]
#[ignore = "lo lanza a_hundred_starts_leave_no_handles en su proceso"]
fn child_a_hundred_starts() {
    cycles(100, Arc::<Bench>::default().open(steady), &[Cpu, Memory]);
}

#[test]
fn real_readers_leave_no_handles_nor_libraries() {
    alone_in_a_process("child_real_readers");
}

#[test]
#[ignore = "lo lanza real_readers_leave_no_handles_nor_libraries en su proceso"]
fn child_real_readers() {
    let libraries = || (loaded(w!("iphlpapi.dll")), loaded(w!("pdh.dll")));
    assert_eq!(libraries(), (false, false), "nadie las carga antes");
    cycles(20, Arc::new(open), &SURE);
    assert_eq!(libraries(), (false, false));
    // Tampoco lo que mira Configuración, ni con lo elegido que no existe.
    parts();
    let before = handles();
    for _ in 0..5 {
        let p = parts();
        assert!(p.windows.is_some() && !p.disks.contains(&p.windows.unwrap().to_string()));
    }
    until("los identificadores de antes", || handles() <= before);
    assert_eq!(libraries(), (false, false));
}

#[test]
fn a_disk_that_is_not_the_one_of_windows_is_not_held() {
    alone_in_a_process("child_a_disk_not_held");
}

#[test]
#[ignore = "lo lanza a_disk_that_is_not_the_one_of_windows_is_not_held en su proceso"]
fn child_a_disk_not_held() {
    // El de Windows, leído como si fuera otro: siempre lo hay. Soltar uno no
    // puede dejar sin contadores al siguiente.
    let first = Disk::open(windows_drive(), false).and_then(|d| d.read());
    let before = handles();
    let Some(disk) = Disk::open(windows_drive(), false) else {
        return not_run("un disco sin retener", "no se abre");
    };
    assert_eq!(handles(), before, "abierto, un USB no se deja expulsar");
    let read = disk.read();
    assert_eq!((handles(), read.is_some()), (before, first.is_some()));
    if let Some((a, b)) = read.zip({
        std::thread::sleep(Duration::from_millis(200));
        disk.read()
    }) {
        assert!(
            b.clock > a.clock && b.bytes >= a.bytes && b.idle >= a.idle,
            "cuenta entre una y otra"
        );
    }
    drop(disk);
    assert_eq!(handles(), before);
    // El de Windows no se quita: se queda abierto, que cuesta menos.
    let kept = Disk::open(windows_drive(), true);
    assert_eq!(handles(), before + 1);
    drop(kept);
    assert_eq!(handles(), before);
}

// -------------------------------------------------------------- la medida

fn private_kb() -> i64 {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast::<PROCESS_MEMORY_COUNTERS>(), size) }.unwrap();
    m.PrivateUsage as i64 / 1024
}

/// Lo que cuesta cada recurso con el código de verdad, incluidos los que están
/// a comprobar (la gráfica y el disco). Con turno y sin elevar, 1 minuto:
/// `cargo test -p notchi --release -- --ignored --exact --nocapture services::resources::tests::measure_real_cost`
#[test]
#[ignore = "es una medida: 1 minuto, con el PC tranquilo"]
fn measure_real_cost() {
    println!("| Recurso | ¿Se lee? | Abrir (ms) | Mediana (ms) | Máximo (ms) | Cerrar (ms) | Privada (KB) | Identificadores |");
    println!("| --- | --- | --- | --- | --- | --- | --- | --- |");
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    for k in ORDER {
        let (memory, before, t) = (private_kb(), handles(), Instant::now());
        let Some(mut reader) = open(k, &Picks::default()) else {
            println!("| {k:?} | **no se abre** | {:.3} | | | | | |", ms(t));
            continue;
        };
        let opened = ms(t);
        let (mut times, mut ok) = (Vec::new(), 0);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(300));
            let t = Instant::now();
            ok += u32::from(reader(now()).answered());
            times.push(ms(t));
        }
        let (more, open_now, t) = (private_kb() - memory, i64::from(handles()) - i64::from(before), Instant::now());
        drop(reader);
        let closed = ms(t);
        times.sort_by(f64::total_cmp);
        println!(
            "| {k:?} | {ok} de 20 | {opened:.3} | {:.3} | {:.3} | {closed:.3} | {more:+} | {open_now:+} |",
            times[10], times[19]
        );
    }
    let (sink, rx) = sink();
    let mut s = Sampler::new(sink);
    let (memory, before) = (private_kb(), handles());
    s.set(Some(ask(&Kind::ALL, 1)));
    std::thread::sleep(Duration::from_secs(10));
    println!(
        "\nEl hilo, 10 s con todo cada segundo: {} avisos a la interfaz;",
        rx.try_iter().count()
    );
    println!(
        "privada {:+} KB, identificadores {:+};",
        private_kb() - memory,
        i64::from(handles()) - i64::from(before)
    );
    s.set(None);
    until("que acabe el hilo", || alone(&s));
    std::thread::sleep(Duration::from_millis(500));
    println!(
        "parado, privada {:+} KB, identificadores {:+}, pdh.dll cargada: {}, iphlpapi.dll cargada: {}.",
        private_kb() - memory,
        i64::from(handles()) - i64::from(before),
        loaded(w!("pdh.dll")),
        loaded(w!("iphlpapi.dll"))
    );
}
