use super::*;
use crate::displays::CHOSEN_MAX;

const A: DesktopId = DesktopId([0xA0; 16]);
const B: DesktopId = DesktopId([0xB0; 16]);
const C: DesktopId = DesktopId([0xC0; 16]);
const D: DesktopId = DesktopId([0xD0; 16]);
/// Un escritorio que Windows no tiene en la lista.
const STRAY: DesktopId = DesktopId([0xEE; 16]);
/// El de este PC el 2026-12-23, como está en el registro.
const REAL: [u8; 16] = [
    0xA9, 0x6E, 0x7A, 0x16, 0xFF, 0x23, 0xF2, 0x46, 0xA4, 0xAE, 0x7E, 0xBB, 0x2D, 0x2A, 0x1A, 0xDE,
];

const ALL: Means = Means { misses: 0 };
const NONE: Means = Means { misses: MISSES };

fn bytes(ids: &[DesktopId]) -> Vec<u8> {
    ids.iter().flat_map(|d| d.0).collect()
}

/// Una ventana normal en `on`, a la vista si es el escritorio de ahora.
fn win(hwnd: isize, on: DesktopId, here: bool) -> Seen {
    Seen {
        hwnd,
        pid: 100 + hwnd as u32,
        app: format!("app{hwnd}"),
        title: format!("Ventana {hwnd}"),
        place: Place::On(on),
        here: Some(here),
        minimized: false,
        cloak: if here { Cloak::No } else { Cloak::Shell },
    }
}

fn reading(listed: &[DesktopId], current: Option<DesktopId>, windows: Vec<Seen>) -> Reading {
    Reading {
        listed: listed.to_vec(),
        current,
        names: Vec::new(),
        windows,
    }
}

fn hwnds(b: &Board) -> Vec<Vec<isize>> {
    b.desktops.iter().map(|d| d.windows.iter().map(|w| w.hwnd).collect()).collect()
}

/// Tres escritorios y se está en el primero: con dos ventanas, con una
/// minimizada y otra no, y vacío.
fn three() -> Board {
    let mut minimized = win(3, B, false);
    minimized.minimized = true;
    Board::new(reading(
        &[A, B, C],
        Some(A),
        vec![win(1, A, true), minimized, win(4, B, false), win(2, A, true)],
    ))
}

// --- Leer la lista ---

#[test]
fn the_list_is_read_in_chunks_of_sixteen_bytes() {
    assert_eq!(parse_ids(&[]), []);
    assert_eq!(parse_ids(&bytes(&[B])), [B]);
    assert_eq!(parse_ids(&bytes(&[B, A, C])), [B, A, C], "en el orden de Windows");
}

#[test]
fn a_broken_list_gives_what_can_be_read() {
    let mut odd = bytes(&[A, B]);
    odd.extend([1, 2, 3]);
    assert_eq!(parse_ids(&odd), [A, B], "lo que sobra de un trozo se ignora");
    assert_eq!(parse_ids(&[7; 15]), []);
    assert_eq!(parse_ids(&bytes(&[A, B, A])), [A, B], "sin repetidos");
    assert_eq!(parse_ids(&bytes(&[DesktopId([0; 16]), A])), [A], "un id a cero no es un escritorio");
}

#[test]
fn the_list_has_a_ceiling() {
    let many: Vec<DesktopId> = (1..=200u8).map(|i| DesktopId([i; 16])).collect();
    assert_eq!(parse_ids(&bytes(&many)), many[..MAX_DESKTOPS]);
}

#[test]
fn the_current_one_is_a_single_id() {
    assert_eq!(parse_current(&bytes(&[B])), Some(B));
    assert_eq!(parse_current(&[]), None);
    assert_eq!(parse_current(&[1; 15]), None);
    assert_eq!(parse_current(&[0; 16]), None);
}

#[test]
fn the_name_is_looked_up_by_the_key_windows_writes() {
    assert_eq!(DesktopId(REAL).key(), "{167A6EA9-23FF-46F2-A4AE-7EBB2D2A1ADE}");
}

// --- El nombre ---

#[test]
fn a_desktop_without_a_name_takes_its_place() {
    let mut r = reading(&[A, B, C], Some(A), vec![]);
    r.names = vec![(B, "  Casa ".into()), (C, "   ".into())];
    let b = Board::new(r);
    assert_eq!(b.desktops[0].label, Label::Number(1));
    assert_eq!(b.desktops[1].label, Label::Name("Casa".into()));
    assert_eq!(b.desktops[2].label, Label::Number(3), "un nombre en blanco no es un nombre");
}

#[test]
fn leftovers_under_desktops_are_not_desktops() {
    // En este PC, la subclave `Desktops` tiene cuatro entradas para uno.
    let mut r = reading(&[A], Some(A), vec![]);
    r.names = vec![(STRAY, "Viejo".into()), (D, "Otro".into()), (A, "Trabajo".into())];
    let b = Board::new(r);
    assert_eq!(b.desktops.len(), 1);
    assert_eq!(b.desktops[0].label, Label::Name("Trabajo".into()));
}

#[test]
fn long_names_and_titles_are_cut_and_stay_on_one_line() {
    let mut r = reading(&[A], Some(A), vec![win(1, A, true)]);
    r.names = vec![(A, "ñ".repeat(5_000))];
    r.windows[0].title = format!("uno\r\ndos\t{}", "語".repeat(5_000));
    let b = Board::new(r);
    let Label::Name(name) = &b.desktops[0].label else {
        panic!("sin nombre")
    };
    assert_eq!(name.chars().count(), MAX_TEXT);
    let title = &b.desktops[0].windows[0].title;
    assert_eq!(title.chars().count(), MAX_TEXT);
    assert!(!title.contains(char::is_control), "{title:?}");
}

// --- El actual ---

#[test]
fn the_registry_says_which_one_is_current() {
    assert_eq!(Board::new(reading(&[A, B], Some(B), vec![])).current, Some(1));
    let b = Board::new(reading(&[A, B], Some(B), vec![win(1, B, true), win(2, A, false)]));
    assert_eq!(b.current, Some(1));
}

#[test]
fn the_windows_in_sight_win_over_the_registry() {
    // El registro no se movió al cambiar.
    let b = Board::new(reading(&[A, B], Some(A), vec![win(1, B, true), win(2, A, false)]));
    assert_eq!(b.current, Some(1));
    // A medio cambio hay de los dos: el registro desempata.
    let b = Board::new(reading(&[A, B], Some(B), vec![win(1, A, true), win(2, B, true)]));
    assert_eq!(b.current, Some(1));
}

#[test]
fn a_minimized_window_also_says_where_we_are() {
    let mut w = win(1, B, true);
    w.minimized = true;
    assert_eq!(Board::new(reading(&[A, B], Some(A), vec![w])).current, Some(1));
}

#[test]
fn a_current_one_outside_the_list_is_nobody() {
    assert_eq!(Board::new(reading(&[A, B], Some(STRAY), vec![])).current, None);
    assert_eq!(Board::new(reading(&[A, B], None, vec![])).current, None);
    assert_eq!(Board::new(reading(&[A, B], Some(STRAY), vec![win(1, A, true)])).current, Some(0));
    // Una ventana de fuera de la lista tampoco dice nada.
    assert_eq!(Board::new(reading(&[A, B], Some(B), vec![win(1, STRAY, true)])).current, Some(1));
}

// --- Repartir las ventanas ---

#[test]
fn each_window_goes_to_its_desktop_front_to_back() {
    assert_eq!(hwnds(&three()), [vec![1, 2], vec![3, 4], vec![]]);
    assert!(three().desktops[1].windows[0].minimized, "las minimizadas salen");
}

#[test]
fn a_window_on_every_desktop_shows_only_in_the_current_one() {
    // No se sabe con qué id la da Windows: ninguno, o uno que no está en la lista.
    let mut nowhere = win(1, A, true);
    nowhere.place = Place::Nowhere;
    let b = Board::new(reading(&[A, B], Some(B), vec![nowhere, win(2, STRAY, true)]));
    assert_eq!(hwnds(&b), [vec![], vec![1, 2]]);
}

#[test]
fn a_window_of_an_unknown_desktop_is_not_invented_a_place() {
    let mut nowhere = win(1, A, false);
    nowhere.place = Place::Nowhere;
    let b = Board::new(reading(&[A, B], Some(B), vec![nowhere, win(2, STRAY, false)]));
    assert_eq!(hwnds(&b), [vec![0isize; 0], vec![]]);
}

#[test]
fn what_an_app_hides_does_not_show() {
    let mut hidden = win(1, A, true);
    hidden.cloak = Cloak::App;
    let mut elsewhere = win(2, B, false);
    elsewhere.cloak = Cloak::App;
    assert_eq!(
        hwnds(&Board::new(reading(&[A, B], Some(A), vec![hidden, elsewhere]))),
        [vec![0isize; 0], vec![]]
    );
}

#[test]
fn a_store_app_left_in_the_background_does_not_show() {
    // Configuración, cerrada: Windows la esconde, dice que está en el
    // escritorio de ahora y da un id a cero, o ninguno (visto el 2026-12-23).
    let asleep = |hwnd, place| Seen {
        place,
        here: Some(true),
        cloak: Cloak::Shell,
        ..win(hwnd, A, true)
    };
    let zero = Place::On(DesktopId([0; 16]));
    let windows = vec![asleep(1, zero), asleep(2, Place::Nowhere), asleep(3, Place::On(B)), win(4, A, true)];
    let b = Board::new(reading(&[A, B], Some(A), windows.clone()));
    assert_eq!((hwnds(&b), b.current), (vec![vec![4], vec![]], Some(0)));
    assert_eq!(
        hwnds(&Board::new(reading(&[], None, windows))),
        [vec![4]],
        "ni cuenta como escritorio"
    );
}

#[test]
fn an_id_of_zeros_is_no_desktop() {
    let mut w = win(1, A, true);
    w.place = Place::On(DesktopId([0; 16]));
    let b = Board::new(reading(&[], None, vec![w.clone(), win(2, A, true)]));
    assert_eq!(hwnds(&b), [vec![1, 2]], "a la vista: con el actual");
    assert!(Board::new(reading(&[], None, vec![w])).desktops.is_empty());
}

#[test]
fn without_the_api_only_the_windows_in_sight_show() {
    // Sin `IVirtualDesktopManager`: ni escritorio ni si está en el de ahora.
    let blind = |hwnd, cloak| Seen {
        place: Place::Unknown,
        here: None,
        cloak,
        ..win(hwnd, A, true)
    };
    let b = Board::new(reading(&[A, B], Some(B), vec![blind(1, Cloak::No), blind(2, Cloak::Shell)]));
    assert_eq!(b.current, Some(1), "manda el registro");
    assert_eq!(hwnds(&b), [vec![], vec![1]]);
    // Sin saber cuál es el actual, no van a ninguno.
    let b = Board::new(reading(&[A, B], None, vec![blind(1, Cloak::No)]));
    assert_eq!(hwnds(&b), [vec![0isize; 0], vec![]]);
}

#[test]
fn without_the_registry_the_desktops_come_from_the_windows() {
    let b = Board::new(reading(&[], None, vec![win(1, B, false), win(2, A, true), win(3, B, false)]));
    assert_eq!(b.desktops.iter().map(|d| d.id).collect::<Vec<_>>(), [B, A]);
    assert_eq!(hwnds(&b), [vec![1, 3], vec![2]]);
    assert_eq!(b.current, Some(1));
    assert!(b.desktops.iter().all(|d| d.label == Label::Unnamed), "su puesto no se sabe");
    assert!(!b.ordered);
}

#[test]
fn a_reading_has_a_ceiling() {
    let windows = (0..5_000).map(|i| win(i, A, true)).collect();
    assert_eq!(Board::new(reading(&[A], Some(A), windows)).desktops[0].windows.len(), MAX_WINDOWS);
}

#[test]
fn titles_do_not_reach_the_log() {
    let mut r = reading(&[A], Some(A), vec![win(1, A, true)]);
    r.names = vec![(A, "Secreto".into())];
    r.windows[0].title = "Secreto".into();
    let seen = format!("{r:?}");
    let shown = format!("{:?}", Board::new(r));
    assert!(!seen.contains("Secreto") && !shown.contains("Secreto"), "{seen} {shown}");
}

// --- Qué enseña la página ---

#[test]
fn the_page_has_a_clear_state_for_each_case() {
    let one = Board::new(reading(&[A], Some(A), vec![win(1, A, true)]));
    let empty = Board::new(reading(&[A], Some(A), vec![]));
    let nothing = Board::new(reading(&[], None, vec![]));
    assert_eq!(page(None, true), Page::Loading);
    assert_eq!(page(Some(&nothing), true), Page::Unavailable);
    assert_eq!(page(Some(&one), true), Page::Windows, "uno solo: sus ventanas, con título");
    assert_eq!(page(Some(&one), false), Page::Desktops, "sin títulos, una fila de iconos");
    assert_eq!(page(Some(&empty), true), Page::Desktops, "la fila dice que no hay ventanas");
    assert_eq!(page(Some(&three()), true), Page::Desktops);
}

#[test]
fn the_line_on_top_says_the_most_useful_thing() {
    let one = Board::new(reading(&[A], Some(A), vec![]));
    let nothing = Board::new(reading(&[], None, vec![]));
    let two = Board::new(reading(&[A, B], Some(A), vec![]));
    let b = three();
    assert_eq!(top(None, ALL, false, None), Top::Nothing);
    assert_eq!(top(Some(&nothing), ALL, false, None), Top::Unavailable);
    assert_eq!(top(Some(&one), ALL, false, None), Top::One);
    assert_eq!(top(Some(&one), NONE, false, None), Top::One, "no hay adonde cambiar: no se queja");
    assert_eq!(top(Some(&b), ALL, false, None), Top::Count(3));
    assert_eq!(top(Some(&b), NONE, false, None), Top::CannotSwitch);
    assert_eq!(top(Some(&b), NONE, true, None), Top::Title);
    assert_eq!(
        top(Some(&b), ALL, true, Some(Miss::Desktop)),
        Top::Failed(Miss::Desktop),
        "el puntero sigue encima de lo que se pulsó"
    );
    assert_eq!(top(Some(&two), ALL, false, None), Top::Count(2), "también vacíos");
}

#[test]
fn the_keys_need_the_order_of_windows() {
    let guessed = Board::new(reading(&[], None, vec![win(1, A, true), win(2, B, false)]));
    assert_eq!(top(Some(&guessed), ALL, false, None), Top::CannotSwitch);
    assert_eq!(guessed.go(Click::Desktop(1), ALL), Go::Stay);
}

#[test]
fn the_wheel_goes_row_by_row_and_opens_on_the_current_one() {
    assert_eq!([0, 1, 2].map(|c| first_row(Some(c), 3)), [0, 0, 0]);
    assert_eq!(
        [0, 1, 2, 5, 9].map(|c| first_row(Some(c), 10)),
        [0, 0, 1, 4, 7],
        "a la vista, y con otro debajo"
    );
    assert_eq!((first_row(None, 10), first_row(Some(4), 0)), (0, 0));
    assert_eq!((scrolled(0, -1.0, 5), scrolled(2, -1.0, 5), scrolled(1, 1.0, 5)), (1, 2, 0));
    assert_eq!((scrolled(0, 1.0, 5), scrolled(0, -1.0, 3), scrolled(9, -1.0, 4)), (0, 0, 1));
    assert_eq!(scrolled(4, 0.0, 5), 2, "si se quitan filas, no queda vacía");
}

#[test]
fn the_rows_are_desktops_or_windows() {
    let one = Board::new(reading(&[A], Some(A), (0..7).map(|i| win(i, A, true)).collect()));
    assert_eq!((one.rows(Page::Windows), one.rows(Page::Desktops)), (7, 1));
    assert_eq!((three().rows(Page::Desktops), three().rows(Page::Loading)), (3, 0));
}

// --- Qué cabe en una fila ---

const M: Measures = Measures {
    icon: 16.0,
    gap: 4.0,
    text_gap: 4.0,
    item_gap: 10.0,
    min_title: 50.0,
    more: 24.0,
};

#[test]
fn icons_fit_or_the_rest_is_counted() {
    let shown = |n| {
        let f = fit_row(200.0, n, &[], &M);
        assert!(f.slots.iter().all(|s| s.title_w == 0.0));
        (f.slots.len(), f.more)
    };
    // 10 iconos ocupan 196; con "+N" (24 y su hueco) caben 8.
    assert_eq!([0, 1, 2, 3, 10].map(shown), [(0, 0), (1, 0), (2, 0), (3, 0), (10, 0)]);
    assert_eq!([11, 200].map(shown), [(8, 3), (8, 192)]);
    let f = fit_row(200.0, 200, &[], &M);
    assert_eq!((f.slots[0].x, f.slots[1].x, f.slots[7].x), (0.0, 20.0, 140.0));
    assert!(f.more_x + M.more <= 200.0 && f.more_x >= f.slots[7].x + M.icon, "{}", f.more_x);
}

#[test]
fn a_tiny_row_only_counts() {
    let f = fit_row(30.0, 5, &[], &M);
    assert_eq!((f.slots.len(), f.more, f.more_x), (0, 5, 0.0));
    let f = fit_row(0.0, 1, &[], &M);
    assert_eq!((f.slots.len(), f.more), (0, 1));
}

#[test]
fn titles_show_when_there_is_room_for_all() {
    // Caben enteros: cada uno con lo suyo.
    let f = fit_row(200.0, 2, &[30.0, 60.0], &M);
    assert_eq!(f.slots.iter().map(|s| s.title_w).collect::<Vec<_>>(), [30.0, 60.0]);
    assert_eq!(f.slots.iter().map(|s| s.x).collect::<Vec<_>>(), [0.0, 60.0]);
    // No caben enteros: el corto no pierde nada, los largos se reparten el resto.
    let f = fit_row(280.0, 3, &[20.0, 400.0, 300.0], &M);
    assert_eq!(f.slots.iter().map(|s| s.title_w).collect::<Vec<_>>(), [20.0, 90.0, 90.0]);
    let last = f.slots[2];
    assert!(
        (last.x + M.icon + M.text_gap + last.title_w - 280.0).abs() < 0.01,
        "llega al borde y no se pasa"
    );
    // Con menos de lo que se lee, ninguno: solo iconos.
    let f = fit_row(200.0, 3, &[400.0, 400.0, 400.0], &M);
    assert_eq!((f.slots.len(), f.more), (3, 0));
    assert!(f.slots.iter().all(|s| s.title_w == 0.0));
}

#[test]
fn a_row_never_goes_out_of_its_width() {
    for n in 0..=40 {
        for w in (0..=400).step_by(7) {
            let need: Vec<f32> = (0..n).map(|i| 15.0 + (i * 37 % 120) as f32).collect();
            for need in [&need[..], &[]] {
                let f = fit_row(w as f32, n, need, &M);
                assert_eq!(f.slots.len() + f.more, n);
                let mut from = 0.0f32;
                for s in &f.slots {
                    let end = s.x + M.icon + if s.title_w > 0.0 { M.text_gap + s.title_w } else { 0.0 };
                    assert!(s.x >= from - 0.01 && end <= w as f32 + 0.01, "{n} en {w}: {f:?}");
                    from = end;
                }
            }
        }
    }
}

// --- Qué hace cada clic ---

#[test]
fn a_window_of_this_desktop_comes_to_the_front() {
    // No se cambia de escritorio: se puede siempre, y no hay viaje.
    for means in [ALL, NONE] {
        let go = three().start(Click::Window(0, 1), means, 0.0);
        assert_eq!(go, (Go::Front { hwnd: 2, pid: 102 }, None));
    }
}

#[test]
fn another_desktop_is_reached_with_the_keys() {
    let b = three();
    for click in [Click::Desktop(1), Click::Window(1, 1), Click::Window(1, 0), Click::Desktop(2)] {
        assert_eq!(b.go(click, ALL), Go::Step(Side::Right), "{click:?}");
        assert_eq!(b.go(click, NONE), Go::Stay, "{click:?} donde no se puede");
    }
    let last = Board::new(reading(&[A, B, C], Some(C), vec![]));
    assert_eq!(last.go(Click::Desktop(0), ALL), Go::Step(Side::Left));
}

#[test]
fn the_current_desktop_and_an_old_row_do_nothing() {
    let b = three();
    for click in [
        Click::Desktop(0),
        Click::Desktop(9),
        Click::Window(0, 9),
        Click::Window(1, 9),
        Click::Window(9, 0),
    ] {
        assert_eq!(b.start(click, ALL, 0.0), (Go::Stay, None), "{click:?}");
    }
}

#[test]
fn without_knowing_where_we_are_there_are_no_keys() {
    let b = Board::new(reading(&[A, B], None, vec![]));
    assert_eq!(b.go(Click::Desktop(1), ALL), Go::Stay);
}

// --- Las teclas ---

fn keys(list: &[(u16, bool)]) -> Vec<Key> {
    list.iter().map(|&(vk, up)| Key { vk, up }).collect()
}

const WIN: u16 = 0x5B;
const CTRL: u16 = 0x11;

#[test]
fn a_step_is_win_ctrl_and_an_arrow_and_lets_them_all_go() {
    for (side, arrow) in [(Side::Left, 0x25), (Side::Right, 0x27)] {
        let mut sent: Vec<Key> = Vec::new();
        assert_eq!(side.press(&mut |k| (sent.extend(k), k.len()).1), Ok(()));
        let all = [
            (WIN, false),
            (CTRL, false),
            (arrow, false),
            (arrow, true),
            (CTRL, true),
            (WIN, true),
        ];
        assert_eq!(sent, keys(&all), "de una vez: nadie se cuela en medio");
    }
}

#[test]
fn whatever_windows_takes_no_key_stays_down() {
    // Windows puede aceptar solo las primeras, y volver a cortarse al soltar.
    for taken in 0..6 {
        for each in [1, 2, 6] {
            let (mut down, mut calls) = (Vec::new(), 0);
            let r = Side::Right.press(&mut |k| {
                calls += 1;
                let n = if calls == 1 { taken } else { each.min(k.len()) };
                for key in &k[..n] {
                    if key.up {
                        down.retain(|vk| *vk != key.vk);
                    } else {
                        down.push(key.vk);
                    }
                }
                n
            });
            assert_eq!((r, down), (Err(0), vec![]), "aceptó {taken}, y al soltar de {each} en {each}");
        }
    }
}

#[test]
fn if_windows_does_not_let_them_go_it_stops_and_says_so() {
    let mut calls = 0;
    let r = Side::Left.press(&mut |_| {
        calls += 1;
        if calls == 1 {
            2
        } else {
            0
        }
    });
    assert_eq!(r, Err(2));
    assert!(calls < 10, "sin bucle: {calls}");
}

// --- Después del clic ---

fn at(current: DesktopId) -> Board {
    Board::new(reading(&[A, B, C, D], Some(current), vec![]))
}

fn trip(from: DesktopId, to: usize) -> Trip {
    at(from).start(Click::Desktop(to), ALL, 0.0).1.unwrap()
}

#[test]
fn it_goes_one_step_at_a_time_and_only_when_windows_says_so() {
    let mut t = trip(A, 2);
    assert_eq!(t.check(&at(A), 0.2), Next::Wait, "sin confirmar no hay otro paso");
    assert_eq!(t.check(&at(B), 0.9), Next::Do(Go::Step(Side::Right)));
    assert_eq!(t.check(&at(B), 1.5), Next::Wait, "el plazo es de cada paso");
    assert_eq!(t.check(&at(C), 1.6), Next::Done);
    let mut back = trip(D, 1);
    assert_eq!(back.check(&at(C), 0.1), Next::Do(Go::Step(Side::Left)));
}

#[test]
fn a_second_without_moving_and_it_gives_up() {
    let mut t = trip(A, 2);
    assert_eq!(t.due(), CONFIRM_S);
    assert_eq!(t.check(&at(A), CONFIRM_S - 0.01), Next::Wait);
    assert_eq!(t.check(&at(A), CONFIRM_S), Next::Ignored);
    let mut t = trip(A, 2);
    t.check(&at(B), 0.5);
    assert_eq!(t.due(), 0.5 + CONFIRM_S);
    assert_eq!(t.check(&at(B), 1.5), Next::Ignored);
}

#[test]
fn a_trip_has_an_end_in_steps_and_in_time() {
    let ids: Vec<DesktopId> = (1..=MAX_DESKTOPS as u8).map(|i| DesktopId([i; 16])).collect();
    let on = |i: usize| Board::new(reading(&ids, Some(ids[i]), vec![]));
    let far = Click::Desktop(ids.len() - 1);
    // Deprisa, un paso por escritorio y ninguno más.
    let mut t = on(0).start(far, ALL, 0.0).1.unwrap();
    let steps = (1..ids.len()).filter(|&i| t.check(&on(i), i as f64 * 0.01) != Next::Done).count();
    assert_eq!(steps, ids.len() - 2);
    // Despacio, se deja a los TRIP_S aunque vaya avanzando.
    let mut t = on(0).start(far, ALL, 0.0).1.unwrap();
    let end = (1..ids.len()).find(|&i| t.check(&on(i), i as f64 * 0.9) == Next::Failed);
    assert_eq!(end, Some((TRIP_S / 0.9).ceil() as usize));
}

#[test]
fn a_step_to_the_wrong_side_stops() {
    // Puede pasar en un Windows de derecha a izquierda, o si el usuario cambia
    // a la vez: no se insiste.
    assert_eq!(trip(B, 3).check(&at(A), 0.1), Next::Failed);
}

#[test]
fn after_arriving_the_window_comes_to_the_front() {
    let there = |current: DesktopId| Board::new(reading(&[A, B], Some(current), vec![win(7, B, current == B)]));
    let mut t = there(A).start(Click::Window(1, 0), ALL, 0.0).1.unwrap();
    assert_eq!(t.check(&there(A), 0.1), Next::Wait);
    assert_eq!(t.check(&there(B), 0.3), Next::Do(Go::Front { hwnd: 7, pid: 107 }));
    assert_eq!(t.check(&there(B), 0.3), Next::Done);
}

#[test]
fn a_desktop_closed_on_the_way_or_a_lost_list_is_a_failure() {
    assert_eq!(trip(A, 3).check(&Board::new(reading(&[A, B], Some(A), vec![])), 0.1), Next::Failed);
    // El registro deja de leerse a medio camino: sin orden no se da otro paso.
    let guessed = Board::new(reading(&[], None, vec![win(1, B, true), win(2, C, false)]));
    assert_eq!(trip(A, 2).check(&guessed, 0.1), Next::Failed);
}

#[test]
fn keys_that_nobody_answers_are_not_offered_again() {
    let mut m = Means::default();
    assert!(m.keys(), "de partida se ofrecen, con cualquier shell");
    m.ignored();
    assert!(m.keys(), "una vez puede ser casualidad");
    m.ignored();
    assert!(!m.keys(), "dos seguidas, no: pueden caer en el programa de delante");
    // En cuanto se ve que se puede, vuelven; y las dos tienen que ser seguidas.
    m.worked();
    m.ignored();
    m.worked();
    m.ignored();
    assert!(m.keys());
}

// --- En qué pantallas sale (B-5) ---

/// Un notch: en la principal, elegido, tapado.
fn notch(primary: bool, chosen: bool, covered: bool) -> Notch {
    Notch { primary, chosen, covered }
}

fn shown(show: Show, notches: &[Notch]) -> Vec<usize> {
    (0..notches.len()).filter(|&i| page_on(show, notches, i)).collect()
}

#[test]
fn the_page_shows_where_it_was_asked() {
    let n = [notch(false, true, false), notch(true, false, false), notch(false, true, false)];
    assert_eq!(shown(Show::All, &n), [0, 1, 2]);
    assert_eq!(shown(Show::Main, &n), [1]);
    assert_eq!(shown(Show::Chosen, &n), [0, 2]);
}

#[test]
fn if_none_of_the_chosen_has_a_notch_it_shows_somewhere() {
    let main = [notch(false, false, false), notch(true, false, false)];
    assert_eq!(shown(Show::Chosen, &main), [1], "en la principal");
    let no_main = [notch(false, false, true), notch(false, false, false)];
    assert_eq!(shown(Show::Chosen, &no_main), [1], "en el primero a la vista");
    assert_eq!(shown(Show::Main, &no_main), [1]);
    let covered = [notch(false, false, true), notch(false, false, true)];
    assert_eq!(shown(Show::Main, &covered), [0], "todos tapados: el primero");
    assert_eq!(shown(Show::Main, &[]), [0usize; 0]);
}

#[test]
fn opening_the_page_goes_to_a_notch_that_has_it() {
    let n = [notch(true, false, false), notch(false, true, true), notch(false, true, false)];
    assert_eq!(open_on(Some(0), Show::All, &n), Some(0));
    assert_eq!(
        open_on(Some(0), Show::Chosen, &n),
        Some(2),
        "ahí no sale: el primero a la vista que la tenga"
    );
    assert_eq!(open_on(Some(1), Show::All, &n), Some(0), "tapado");
    assert_eq!(open_on(None, Show::Main, &n), Some(0));
    assert_eq!(open_on(Some(0), Show::All, &[notch(true, false, true)]), None);
}

// --- Los ajustes ---

fn prefs(text: &str) -> DesktopPrefs {
    DesktopPrefs::from_value(&serde_json::from_str(text).unwrap())
}

#[test]
fn the_settings_say_where_and_with_titles() {
    let p = DesktopPrefs::default();
    assert!(p.titles && p.show == Show::All && p.chosen.is_empty());
    let p = prefs(r#"{"titles": false, "show": "chosen", "chosen": [{"id": "x", "name": "DELL"}]}"#);
    assert!(!p.titles && p.show == Show::Chosen);
    assert_eq!((p.chosen.len(), p.chosen[0].name.as_str()), (1, "DELL"));
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(prefs(&text), p, "va y vuelve");
    assert!(text.contains(r#""show":"chosen""#), "{text}");
    assert_eq!(prefs(r#"{"show": "main"}"#).show, Show::Main);
    // Y casa las elegidas con las que tienen notch.
    let on = [("y", "LG"), ("x", "DELL")].map(|(id, name)| DisplayRef {
        id: id.into(),
        name: name.into(),
    });
    assert_eq!(p.chosen_among(&[&on[0], &on[1]]), [false, true]);
}

#[test]
fn a_broken_setting_does_not_take_the_others_down() {
    assert_eq!(prefs("7"), DesktopPrefs::default());
    let p = prefs(r#"{"titles": "sí", "show": "Nope", "chosen": [3, {}, {"name": "LG"}]}"#);
    assert!(p.titles && p.show == Show::All);
    assert_eq!(p.chosen.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["LG"]);
    let many = format!(r#"{{"chosen": [{}]}}"#, vec![r#"{"name": "a"}"#; 40].join(","));
    assert_eq!(prefs(&many).chosen.len(), CHOSEN_MAX);
}

#[test]
fn a_display_is_picked_and_dropped_but_never_the_last_one() {
    let display = |id: &str, primary| Connected {
        id: id.into(),
        name: id.into(),
        primary,
        ..Default::default()
    };
    let all = [display("a", false), display("b", true), display("c", false)];
    let mut p = DesktopPrefs::default();
    assert_eq!(p.picked(&all), [1], "sin elegir ninguna, la principal");
    p.pick(1, false, &all);
    assert!(p.chosen.is_empty(), "la última no se quita");
    // Al poner otra, la que ya salía se queda.
    p.pick(2, true, &all);
    assert_eq!(p.picked(&all), [1, 2]);
    p.pick(1, false, &all);
    assert_eq!(p.picked(&all), [2]);
    p.pick(0, true, &all);
    // Una elegida que no está conectada no se pierde.
    let two = [display("a", false), display("b", true)];
    assert_eq!(p.picked(&two), [0]);
    p.pick(1, true, &two);
    assert_eq!(p.picked(&all), [2, 0, 1]);
    p.pick(0, false, &two);
    assert_eq!(p.picked(&all), [2, 1]);
    p.pick(7, true, &two);
    assert_eq!(p.chosen.len(), 2);
    assert!(DesktopPrefs::default().picked(&[]).is_empty());
}
