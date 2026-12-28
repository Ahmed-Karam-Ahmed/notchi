//! Lo que cuestan el planificador y la página Tareas con el máximo de tareas
//! abiertas (D187, D188): tiempo de cada frame y memoria. No es una prueba de
//! que algo valga, así que solo corre a mano, desde `tools/measure_planner.py`.

use crate::pages::planner::{Menu, PlannerUi, PlannerView};
use crate::pages::{PLANNER_H, PLANNER_W};
use crate::state::AppState;
use crate::ui::Ui;
use notchi_core::datetime::{Date, LocalDateTime};
use notchi_core::geom::Rect;
use notchi_core::settings::Settings;
use notchi_core::store::Store;
use notchi_core::todo::{Priority, Repeat, Task, TaskOrder};
use std::time::{Duration, Instant};

/// Lo que hay pedido ahora en el montón del proceso, en KB: más exacto que la
/// memoria privada, que no baja al soltar.
fn heap_kb() -> i64 {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapSummary, HEAP_SUMMARY};
    let mut s = HEAP_SUMMARY {
        cb: std::mem::size_of::<HEAP_SUMMARY>() as u32,
        ..Default::default()
    };
    // SAFETY: el montón del proceso vive siempre y la estructura, lo que dura
    // la llamada.
    unsafe {
        let heap = GetProcessHeap().expect("montón");
        HeapSummary(heap, 0, &mut s).expect("HeapSummary");
    }
    (s.cbAllocated / 1024) as i64
}

/// `n` tareas abiertas: una de cada cinco se repite, una de cada cuatro no
/// tiene día y las demás caen en el mes de antes y el de después.
fn many(n: u64, now: LocalDateTime) -> AppState {
    let today = Date::of(&now);
    let tasks = (0..n).map(|i| Task {
        id: i + 1,
        title: format!("Tarea número {i} con un título corriente"),
        date: (i % 4 != 0).then(|| today.add_days((i * 7 % 60) as i64 - 30)),
        time: (i % 3 == 0).then_some((i % 1440) as u16),
        list: 1,
        repeat: match i % 20 {
            1 => Repeat::Daily,
            2 => Repeat::Weekdays,
            3 => Repeat::Weekly,
            5 => Repeat::Monthly,
            _ => Repeat::Never,
        },
        priority: Priority::ALL[(i % 4) as usize],
        tags: vec![format!("etiqueta {}", i % 30)],
        created: now,
        ..Task::default()
    });
    let mut store = Store::default();
    store.todo.tasks = tasks.collect();
    let mut st = AppState::new(Settings::default(), store.migrated());
    st.local = now;
    st
}

/// El primer frame y la mediana de los 40 siguientes, dentro de `draw`.
fn time(st: &mut AppState, (w, h): (f32, f32), draw: fn(&mut Ui, &mut AppState, Rect)) -> (Duration, Duration) {
    let mut all: Vec<Duration> = (0..41)
        .map(|_| {
            let mut took = Duration::ZERO;
            crate::paint_bench::paint_with(w as i32, h as i32, Default::default(), |ui| {
                let start = Instant::now();
                draw(ui, st, Rect::new(0.0, 0.0, w, h));
                took = start.elapsed();
            });
            took
        })
        .collect();
    let first = all.remove(0);
    all.sort();
    (first, all[all.len() / 2])
}

#[test]
#[ignore = "mide, no comprueba: tools/measure_planner.py"]
fn cost_with_many_tasks() {
    let now = LocalDateTime {
        year: 2026,
        month: 12,
        day: 23,
        hour: 10,
        minute: 0,
        second: 0,
    };
    let today = Date::of(&now);
    let planner = (PLANNER_W, PLANNER_H);
    let n = std::env::var("NOTCHI_TASKS").ok().and_then(|n| n.parse().ok()).unwrap_or(10_000);
    // Lo que se crea una vez (letras, Direct2D) no cuenta como de las listas.
    let mut warm = many(10, now);
    for draw in [crate::pages::planner::draw, crate::pages::todo::draw] {
        time(&mut warm, planner, draw);
    }
    let mut st = many(n, now);
    let row = |name: &str, (first, next): (Duration, Duration), was: i64| {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        println!("| {name} | {:.2} | {:.2} | {} |", ms(first), ms(next), heap_kb() - was);
    };
    type Open = fn(&mut AppState, Date);
    let views: [(&str, Open); 7] = [
        ("Mes, hoy", |_, _| {}),
        ("Mes, un día futuro", |st, today| {
            st.ui.planner.selected = today.add_days(5);
        }),
        ("Mes, por prioridad", |st, _| st.settings.todo.order = TaskOrder::Priority),
        ("Próximos 7 días", |st, _| st.ui.planner.view = PlannerView::Week),
        ("Próximos 7 días, por etiqueta", |st, _| {
            st.settings.todo.order = TaskOrder::Tag;
            st.ui.planner.view = PlannerView::Week;
        }),
        ("Menú del filtro abierto", |st, _| st.ui.planner.menu = Some(Menu::View)),
        ("Editor", |st, _| {
            st.ui.planner.editing = Some(9_999.min(st.store.todo.tasks.len() as u64))
        }),
    ];
    for (name, open) in views {
        st.settings.todo.order = TaskOrder::Time;
        st.ui.planner = PlannerUi::open_at(today, None);
        open(&mut st, today);
        let was = heap_kb();
        let took = time(&mut st, planner, crate::pages::planner::draw);
        row(name, took, was);
    }
    st.ui.planner = PlannerUi::default();
    st.settings.todo.order = TaskOrder::Time;
    let was = heap_kb();
    let took = time(&mut st, (560.0, 150.0), crate::pages::todo::draw);
    row("Página Tareas", took, was);
}
