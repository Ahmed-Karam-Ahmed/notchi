//! Los tests de `displays`, por grupos: elección, identidad, desconexión,
//! geometría y lo demás (sección 6 del plan de las varias pantallas).

use super::*;

const fn px(left: i32, top: i32, right: i32, bottom: i32) -> PxRect {
    PxRect { left, top, right, bottom }
}

/// Dos monitores del mismo modelo, como los del propietario, y otro.
const TWIN_A: &str = r"\\?\DISPLAY#MSI40B4#4&aaa&0&UID256#{e6f07b5f}";
const TWIN_B: &str = r"\\?\DISPLAY#MSI40B4#4&bbb&0&UID257#{e6f07b5f}";
const DELL: &str = r"\\?\DISPLAY#DEL4187#4&ccc&0&UID258#{e6f07b5f}";
const DELL_ELSEWHERE: &str = r"\\?\DISPLAY#DEL4187#4&ddd&0&UID259#{e6f07b5f}";

/// La pantalla `id` en la salida `n`, a la derecha de la anterior; la primera
/// es la principal.
fn on(n: usize, id: &str) -> Connected {
    let x = 1920 * (n as i32 - 1);
    Connected {
        id: id.into(),
        name: format!(r"\\.\DISPLAY{n}"),
        primary: n == 1,
        screen: Screen {
            rect: px(x, 0, x + 1920, 1080),
            work: px(x, 0, x + 1920, 1032),
            dpi: 96,
        },
    }
}

fn chosen(ids: &[&str]) -> Vec<DisplayRef> {
    ids.iter()
        .map(|id| DisplayRef {
            id: id.to_string(),
            name: "otro nombre".into(),
        })
        .collect()
}

fn v1(name: &str) -> DisplayRef {
    DisplayRef {
        id: String::new(),
        name: name.into(),
    }
}

fn at(on: &[usize]) -> Option<Resolved> {
    Some(Resolved {
        on: on.to_vec(),
        fallback: false,
    })
}

fn main_as_fallback(i: usize) -> Option<Resolved> {
    Some(Resolved {
        on: vec![i],
        fallback: true,
    })
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn changes<'a>(have: &'a [String], want: &'a [String]) -> Changes<'a> {
    let strs = |l: &'a [String]| l.iter().map(String::as_str).collect::<Vec<_>>();
    diff(&strs(have), &strs(want))
}

/// Los ids de los notches que salen con `connected`.
fn want(show: Show, chosen: &[DisplayRef], connected: &[Connected]) -> Vec<String> {
    let r = resolve(show, chosen, connected).unwrap();
    r.on.iter().map(|&i| connected[i].id.clone()).collect()
}

// ------------------------------------------------------------------ elección

#[test]
fn main_is_one() {
    let all = [on(2, DELL), on(1, TWIN_A)];
    assert_eq!(resolve(Show::Main, &chosen(&[DELL]), &all), at(&[1]), "la principal, no la elegida");
    // Sin principal declarada, la primera: nunca ninguna.
    let mut none = all.clone();
    none[1].primary = false;
    assert_eq!(resolve(Show::Main, &[], &none), at(&[0]));
}

#[test]
fn chosen_keeps_only_the_connected() {
    let all = [on(1, TWIN_A), on(2, DELL)];
    assert_eq!(resolve(Show::Chosen, &chosen(&[DELL, "no está"]), &all), at(&[1]));
    assert_eq!(
        resolve(Show::Chosen, &chosen(&[DELL, TWIN_A]), &all),
        at(&[1, 0]),
        "en el orden elegido"
    );
    assert_eq!(resolve(Show::Chosen, &chosen(&[DELL, DELL]), &all), at(&[1]), "repetida, un notch");
}

#[test]
fn all_takes_the_new_one_and_chosen_does_not() {
    let before = [on(1, TWIN_A)];
    let after = [on(1, TWIN_A), on(2, DELL)];
    let picked = chosen(&[TWIN_A]);
    assert_eq!(resolve(Show::All, &picked, &before), at(&[0]));
    assert_eq!(resolve(Show::All, &picked, &after), at(&[0, 1]));
    assert_eq!(resolve(Show::Chosen, &picked, &after), at(&[0]));
}

#[test]
fn an_empty_choice_is_the_main_display() {
    let all = [on(2, DELL), on(1, TWIN_A)];
    assert_eq!(resolve(Show::Chosen, &[], &all), at(&[1]), "y no es un respaldo");
}

#[test]
fn none_connected_falls_back_without_forgetting() {
    let all = [on(1, TWIN_A), on(2, TWIN_B)];
    let picked = chosen(&[DELL]);
    assert_eq!(resolve(Show::Chosen, &picked, &all), main_as_fallback(0));
    assert_eq!(relink(&picked, &all, &[]), None, "la elección se queda como estaba");
}

#[test]
fn the_main_display_changes() {
    let mut all = [on(1, TWIN_A), on(2, DELL)];
    all[0].primary = false;
    all[1].primary = true;
    assert_eq!(resolve(Show::Main, &[], &all), at(&[1]));
    assert_eq!(resolve(Show::Chosen, &chosen(&[TWIN_A]), &all), at(&[0]), "la elegida no se mueve");
    assert_eq!(resolve(Show::Chosen, &chosen(&["no está"]), &all), main_as_fallback(1));
}

#[test]
fn mirrored_displays_are_one() {
    // En espejo, Windows da una sola pantalla, con el id de una de las dos.
    let mirror = [on(1, TWIN_A)];
    let both = chosen(&[TWIN_A, DELL]);
    assert_eq!(resolve(Show::Chosen, &both, &mirror), at(&[0]));
    assert_eq!(resolve(Show::All, &both, &mirror), at(&[0]));
    // También si son gemelas: las dos elegidas son esa.
    assert_eq!(resolve(Show::Chosen, &chosen(&[TWIN_A, TWIN_B]), &mirror), at(&[0]));
}

#[test]
fn no_displays_for_a_moment_changes_nothing() {
    for show in [Show::Main, Show::Chosen, Show::All] {
        assert_eq!(resolve(show, &chosen(&[DELL]), &[]), None, "{show:?}");
    }
    assert_eq!(relink(&chosen(&[DELL]), &[], &[]), None);
}

// ----------------------------------------------------------------- identidad

#[test]
fn another_port_is_the_same_display() {
    let picked = chosen(&[TWIN_A, DELL]);
    let seen = ids(&[TWIN_A, DELL]);
    let all = [on(1, TWIN_A), on(2, DELL_ELSEWHERE)];
    assert_eq!(resolve(Show::Chosen, &picked, &all), at(&[0, 1]));
    let new = relink(&picked, &all, &seen).expect("se guarda su id nuevo");
    assert_eq!(new[0], picked[0], "la otra no se toca");
    assert_eq!(
        new[1],
        DisplayRef {
            id: DELL_ELSEWHERE.into(),
            name: r"\\.\DISPLAY2".into()
        }
    );
    assert_eq!(relink(&new, &all, &seen), None, "una vez y ya");
}

#[test]
fn two_equal_models_are_not_guessed() {
    // Una elegida y dos conectadas de su modelo, ninguna con su id.
    let all = [on(1, DELL), on(2, TWIN_A), on(3, TWIN_B)];
    let gone = r"\\?\DISPLAY#MSI40B4#4&zzz&0&UID300#{e6f07b5f}";
    assert_eq!(resolve(Show::Chosen, &chosen(&[gone]), &all), main_as_fallback(0));
    assert_eq!(relink(&chosen(&[gone]), &all, &[]), None);
    // Dos elegidas y una conectada: tampoco se sabe cuál es.
    let one = [on(1, DELL), on(2, TWIN_A)];
    let other = r"\\?\DISPLAY#MSI40B4#4&yyy&0&UID301#{e6f07b5f}";
    assert_eq!(resolve(Show::Chosen, &chosen(&[gone, other]), &one), main_as_fallback(0));
    // Pero una que ya casó por su id no estorba a la otra.
    let both = [on(1, TWIN_A), on(2, TWIN_B)];
    assert_eq!(resolve(Show::Chosen, &chosen(&[TWIN_A, gone]), &both), at(&[0, 1]));
}

#[test]
fn a_twin_that_was_already_there_does_not_take_the_choice() {
    // Las dos pantallas de este PC son del mismo modelo. Apagada la elegida,
    // queda una sola de ese modelo sin casar: el notch puede ir a ella, pero
    // guardarla perdería la elección para cuando la otra vuelva.
    let picked = chosen(&[TWIN_B]);
    let left = [on(1, TWIN_A)];
    assert_eq!(resolve(Show::Chosen, &picked, &left), at(&[0]));
    assert_eq!(relink(&picked, &left, &ids(&[TWIN_A, TWIN_B])), None);
    // Al arrancar con ella apagada, igual: lo conectado entonces no es nuevo.
    assert_eq!(relink(&picked, &left, &ids(&[TWIN_A])), None);
    // Vuelve, y el notch con ella.
    let back = [on(1, TWIN_A), on(2, TWIN_B)];
    assert_eq!(resolve(Show::Chosen, &picked, &back), at(&[1]));
}

#[test]
fn shuffled_names_do_not_move_the_notch() {
    // La elegida tiene id: otra que hoy lleve su nombre no es ella.
    let picked = [DisplayRef {
        id: DELL.into(),
        name: r"\\.\DISPLAY2".into(),
    }];
    let all = [on(1, DELL), on(2, TWIN_B)];
    assert_eq!(resolve(Show::Chosen, &picked, &all), at(&[0]));
    let without = [on(1, TWIN_A), on(2, TWIN_B)];
    assert_eq!(resolve(Show::Chosen, &picked, &without), main_as_fallback(0));
    assert_eq!(relink(&picked, &all, &[]), None, "un nombre distinto no es motivo para guardar");
}

#[test]
fn a_v1_name_gets_its_id() {
    let picked = [v1(r"\\.\DISPLAY2")];
    let without = [on(1, TWIN_A)];
    assert_eq!(resolve(Show::Chosen, &picked, &without), main_as_fallback(0));
    assert_eq!(relink(&picked, &without, &[]), None);
    let all = [on(1, TWIN_A), on(2, DELL)];
    assert_eq!(resolve(Show::Chosen, &picked, &all), at(&[1]));
    let new = relink(&picked, &all, &ids(&[TWIN_A, DELL])).expect("el id se completa, aunque ya estuviera");
    assert_eq!(new[0].id, DELL);
    // Si ya estaba elegida por su id, no queda dos veces.
    let twice = [chosen(&[DELL])[0].clone(), v1(r"\\.\DISPLAY2")];
    assert_eq!(relink(&twice, &all, &[]), Some(chosen(&[DELL])));
}

#[test]
fn a_file_from_another_pc_uses_the_main() {
    let foreign = chosen(&[
        r"\\?\DISPLAY#GSM5BBF#5&111&0&UID1#{e6f07b5f}",
        r"\\?\DISPLAY#SAM0F99#5&222&0&UID2#{e6f07b5f}",
    ]);
    let all = [on(2, DELL), on(1, TWIN_A)];
    assert_eq!(resolve(Show::Chosen, &foreign, &all), main_as_fallback(1));
    assert_eq!(relink(&foreign, &all, &[]), None);
    // Un id que no tiene la forma de Windows no casa con otro igual de raro.
    let odd = [Connected {
        id: r"\\.\DISPLAY1".into(),
        ..on(1, "")
    }];
    assert_eq!(resolve(Show::Chosen, &chosen(&["sin almohadillas"]), &odd), main_as_fallback(0));
}

// --------------------------------------------------------------- desconexión

#[test]
fn unplugging_removes_one_and_leaves_the_rest() {
    let have = ids(&[TWIN_A, TWIN_B, DELL]);
    let left = [on(1, TWIN_A), on(3, DELL)];
    let after = want(Show::Chosen, &chosen(&[TWIN_A, TWIN_B, DELL]), &left);
    let c = changes(&have, &after);
    assert_eq!((c.create.len(), c.destroy), (0, vec![TWIN_B]));
}

#[test]
fn plugging_back_brings_it_and_drops_the_fallback() {
    let picked = chosen(&[DELL]);
    let have = want(Show::Chosen, &picked, &[on(1, TWIN_A)]);
    assert_eq!(have, [TWIN_A], "la principal, de respaldo");
    let after = want(Show::Chosen, &picked, &[on(1, TWIN_A), on(2, DELL)]);
    assert_eq!(
        changes(&have, &after),
        Changes {
            create: vec![DELL],
            destroy: vec![TWIN_A]
        }
    );
}

#[test]
fn a_burst_ends_in_one_change() {
    // Conectar una pantalla da varias listas seguidas; solo cuenta la última.
    let picked = chosen(&[TWIN_A, DELL]);
    let have = ids(&[TWIN_A]);
    let burst: [&[Connected]; 4] = [&[], &[on(1, DELL)], &[on(1, TWIN_A)], &[on(1, TWIN_A), on(2, DELL)]];
    let after = want(Show::Chosen, &picked, burst[3]);
    assert_eq!(
        changes(&have, &after),
        Changes {
            create: vec![DELL],
            destroy: vec![]
        }
    );
    // Y si acaba como empezó, no hay nada que hacer, tampoco en otro orden.
    let same = want(Show::Chosen, &picked, burst[2]);
    assert_eq!(changes(&have, &same), Changes::default());
    assert_eq!(diff(&[DELL, TWIN_A], &[TWIN_A, DELL]), Changes::default());
}

// ----------------------------------------------------------- geometría y DPI

const FULL_HD: [PxRect; 2] = [px(0, 0, 1920, 1080), px(0, 0, 1920, 1032)];
const RIGHT: [PxRect; 2] = [px(1920, 0, 3840, 1080), px(1920, 0, 3840, 1032)];
const LEFT: [PxRect; 2] = [px(-2560, -200, 0, 1240), px(-2560, -200, 0, 1200)];
const ABOVE: [PxRect; 2] = [px(300, -1080, 2220, 0), px(300, -1080, 2220, -48)];
const BAR_ON_TOP: [PxRect; 2] = [px(0, 0, 1920, 1080), px(0, 48, 1920, 1080)];
const BAR_ON_THE_LEFT: [PxRect; 2] = [px(0, 0, 1920, 1080), px(62, 0, 1920, 1080)];
const VERTICAL: [PxRect; 2] = [px(1920, -420, 3000, 1500), px(1920, -420, 3000, 1452)];
const LAPTOP: [PxRect; 2] = [px(0, 0, 1366, 768), px(0, 0, 1366, 728)];
const ODD: [PxRect; 2] = [px(0, 0, 3841, 2160), px(0, 0, 3841, 2112)];

/// La ventana de una página, con sitio para el rebote, las orejas y el margen.
const PAGE: (f32, f32) = (614.0, 159.0);

type Edges = (i32, i32, i32, i32);

/// Dónde ponía la ventana del notch el código de `34b05e1`, antes de que
/// `layout_surface` pasara por [`place`]: pantalla, DPI, "Tamaño del notch",
/// rectángulo con una página, tamaño (dp) con el planificador y su rectángulo.
#[rustfmt::skip]
const AS_IT_WAS: [([PxRect; 2], u32, f32, Edges, (f32, f32), Edges); 54] = [
    (FULL_HD, 96, 1.0, (653, 0, 1267, 159), (865.99994, 494.99997), (527, 0, 1393, 495)),
    (FULL_HD, 120, 1.0, (576, 0, 1344, 199), (865.99994, 494.99997), (418, 0, 1502, 619)),
    (FULL_HD, 144, 1.0, (499, 0, 1421, 239), (865.99994, 494.99997), (310, 0, 1610, 743)),
    (FULL_HD, 192, 1.0, (346, 0, 1574, 318), (865.99994, 494.99997), (94, 0, 1826, 990)),
    (FULL_HD, 96, 1.15, (606, 0, 1314, 183), (865.99994, 494.99997), (462, 0, 1458, 570)),
    (FULL_HD, 144, 0.85, (568, 0, 1352, 203), (865.99994, 494.99997), (407, 0, 1513, 632)),
    (RIGHT, 96, 1.0, (2573, 0, 3187, 159), (865.99994, 494.99997), (2447, 0, 3313, 495)),
    (RIGHT, 120, 1.0, (2496, 0, 3264, 199), (865.99994, 494.99997), (2338, 0, 3422, 619)),
    (RIGHT, 144, 1.0, (2419, 0, 3341, 239), (865.99994, 494.99997), (2230, 0, 3530, 743)),
    (RIGHT, 192, 1.0, (2266, 0, 3494, 318), (865.99994, 494.99997), (2014, 0, 3746, 990)),
    (RIGHT, 96, 1.15, (2526, 0, 3234, 183), (865.99994, 494.99997), (2382, 0, 3378, 570)),
    (RIGHT, 144, 0.85, (2488, 0, 3272, 203), (865.99994, 494.99997), (2327, 0, 3433, 632)),
    (LEFT, 96, 1.0, (-1587, -200, -973, -41), (865.99994, 494.99997), (-1713, -200, -847, 295)),
    (LEFT, 120, 1.0, (-1664, -200, -896, -1), (865.99994, 494.99997), (-1822, -200, -738, 419)),
    (LEFT, 144, 1.0, (-1741, -200, -819, 39), (865.99994, 494.99997), (-1930, -200, -630, 543)),
    (LEFT, 192, 1.0, (-1894, -200, -666, 118), (865.99994, 494.99997), (-2146, -200, -414, 790)),
    (LEFT, 96, 1.15, (-1634, -200, -926, -17), (865.99994, 494.99997), (-1778, -200, -782, 370)),
    (LEFT, 144, 0.85, (-1672, -200, -888, 3), (865.99994, 494.99997), (-1833, -200, -727, 432)),
    (ABOVE, 96, 1.0, (953, -1080, 1567, -921), (865.99994, 494.99997), (827, -1080, 1693, -585)),
    (ABOVE, 120, 1.0, (876, -1080, 1644, -881), (865.99994, 494.99997), (718, -1080, 1802, -461)),
    (ABOVE, 144, 1.0, (799, -1080, 1721, -841), (865.99994, 494.99997), (610, -1080, 1910, -337)),
    (ABOVE, 192, 1.0, (646, -1080, 1874, -762), (865.99994, 494.99997), (394, -1080, 2126, -90)),
    (ABOVE, 96, 1.15, (906, -1080, 1614, -897), (865.99994, 494.99997), (762, -1080, 1758, -510)),
    (ABOVE, 144, 0.85, (868, -1080, 1652, -877), (865.99994, 494.99997), (707, -1080, 1813, -448)),
    (BAR_ON_TOP, 96, 1.0, (653, 48, 1267, 207), (865.99994, 494.99997), (527, 48, 1393, 543)),
    (BAR_ON_TOP, 120, 1.0, (576, 48, 1344, 247), (865.99994, 494.99997), (418, 48, 1502, 667)),
    (BAR_ON_TOP, 144, 1.0, (499, 48, 1421, 287), (865.99994, 494.99997), (310, 48, 1610, 791)),
    (BAR_ON_TOP, 192, 1.0, (346, 48, 1574, 366), (865.99994, 494.99997), (94, 48, 1826, 1038)),
    (BAR_ON_TOP, 96, 1.15, (606, 48, 1314, 231), (865.99994, 494.99997), (462, 48, 1458, 618)),
    (BAR_ON_TOP, 144, 0.85, (568, 48, 1352, 251), (865.99994, 494.99997), (407, 48, 1513, 680)),
    (BAR_ON_THE_LEFT, 96, 1.0, (653, 0, 1267, 159), (865.99994, 494.99997), (527, 0, 1393, 495)),
    (BAR_ON_THE_LEFT, 120, 1.0, (576, 0, 1344, 199), (865.99994, 494.99997), (418, 0, 1502, 619)),
    (BAR_ON_THE_LEFT, 144, 1.0, (499, 0, 1421, 239), (865.99994, 494.99997), (310, 0, 1610, 743)),
    (BAR_ON_THE_LEFT, 192, 1.0, (346, 0, 1574, 318), (865.99994, 494.99997), (94, 0, 1826, 990)),
    (BAR_ON_THE_LEFT, 96, 1.15, (606, 0, 1314, 183), (865.99994, 494.99997), (462, 0, 1458, 570)),
    (BAR_ON_THE_LEFT, 144, 0.85, (568, 0, 1352, 203), (865.99994, 494.99997), (407, 0, 1513, 632)),
    (VERTICAL, 96, 1.0, (2153, -420, 2767, -261), (865.99994, 494.99997), (2027, -420, 2893, 75)),
    (VERTICAL, 120, 1.0, (2076, -420, 2844, -221), (865.99994, 494.99997), (1918, -420, 3002, 199)),
    (VERTICAL, 144, 1.0, (1999, -420, 2921, -181), (752.6, 494.99997), (1895, -420, 3025, 323)),
    (VERTICAL, 192, 1.0, (1846, -420, 3074, -102), (698.0, 494.99997), (1762, -420, 3158, 570)),
    (VERTICAL, 96, 1.15, (2106, -420, 2814, -237), (865.99994, 494.99997), (1962, -420, 2958, 150)),
    (VERTICAL, 144, 0.85, (2068, -420, 2852, -217), (865.99994, 494.99997), (1907, -420, 3013, 212)),
    (LAPTOP, 96, 1.0, (376, 0, 990, 159), (865.99994, 494.99997), (250, 0, 1116, 495)),
    (LAPTOP, 120, 1.0, (299, 0, 1067, 199), (865.99994, 494.99997), (141, 0, 1225, 619)),
    (LAPTOP, 144, 1.0, (222, 0, 1144, 239), (865.99994, 485.33334), (33, 0, 1333, 728)),
    (LAPTOP, 192, 1.0, (69, 0, 1297, 318), (713.75, 389.99997), (-31, 0, 1397, 780)),
    (LAPTOP, 96, 1.15, (329, 0, 1037, 183), (865.99994, 494.99997), (185, 0, 1181, 570)),
    (LAPTOP, 144, 0.85, (291, 0, 1075, 203), (865.99994, 494.99997), (130, 0, 1236, 632)),
    (ODD, 96, 1.0, (1613, 0, 2228, 159), (865.99994, 494.99997), (1487, 0, 2354, 495)),
    (ODD, 120, 1.0, (1536, 0, 2305, 199), (865.99994, 494.99997), (1379, 0, 2462, 619)),
    (ODD, 144, 1.0, (1460, 0, 2381, 239), (865.99994, 494.99997), (1271, 0, 2570, 743)),
    (ODD, 192, 1.0, (1306, 0, 2535, 318), (865.99994, 494.99997), (1054, 0, 2787, 990)),
    (ODD, 96, 1.15, (1567, 0, 2274, 183), (865.99994, 494.99997), (1422, 0, 2419, 570)),
    (ODD, 144, 0.85, (1529, 0, 2312, 203), (865.99994, 494.99997), (1368, 0, 2473, 632)),
];

fn screen([rect, work]: [PxRect; 2], dpi: u32) -> Screen {
    Screen { rect, work, dpi }
}

fn edges(r: PxRect) -> Edges {
    (r.left, r.top, r.right, r.bottom)
}

#[test]
fn one_display_is_where_it_was() {
    for (i, (area, dpi, user, page, planner_dip, planner)) in AS_IT_WAS.into_iter().enumerate() {
        let s = screen(area, dpi);
        assert_eq!(edges(place(&s, PAGE, user)), page, "página, fila {i}: {s:?} a {user}");
        assert_eq!(
            edges(place(&s, planner_dip, user)),
            planner,
            "planificador, fila {i}: {s:?} a {user}"
        );
    }
}

#[test]
fn mixed_dpi() {
    // Cada pantalla con el suyo: mismo tamaño en dp, distinto en píxeles.
    for (dpi, w, h) in [(96, 614, 159), (120, 768, 199), (144, 922, 239), (192, 1228, 318)] {
        let r = place(&screen(RIGHT, dpi), PAGE, 1.0);
        assert_eq!((r.right - r.left, r.bottom - r.top), (w, h), "a {dpi}");
        assert_eq!(r.left - 1920, 3840 - r.right, "centrado a {dpi}");
    }
    // "Tamaño del notch" multiplica el de la pantalla.
    assert_eq!(screen(RIGHT, 144).scale(0.85), 144.0 * 0.85 / 96.0);
    assert_eq!(screen(FULL_HD, 96).scale(1.0), 1.0);
}

#[test]
fn negative_coordinates() {
    for area in [LEFT, ABOVE] {
        for dpi in [96, 120, 144, 192] {
            let r = place(&screen(area, dpi), PAGE, 1.0);
            assert_eq!(r.top, area[0].top);
            assert_eq!(r.left - area[0].left, area[0].right - r.right, "centrado al píxel a {dpi}");
        }
    }
}

#[test]
fn a_vertical_display() {
    let s = screen(VERTICAL, 96);
    assert_eq!(edges(place(&s, PAGE, 1.0)), (2153, -420, 2767, -261));
    assert_eq!(s.room(1.0), (1080.0, 1872.0));
}

#[test]
fn a_bar_on_top_pushes_it_down() {
    assert_eq!(screen(BAR_ON_TOP, 96).top(), 48);
    assert_eq!(screen(BAR_ON_THE_LEFT, 96).top(), 0, "una barra a un lado no");
    assert_eq!(place(&screen(BAR_ON_TOP, 96), PAGE, 1.0).top, 48);
    // El alto útil es lo que queda por debajo de ella.
    assert_eq!(screen(BAR_ON_TOP, 96).room(1.0), (1920.0, 1032.0));
}

#[test]
fn a_small_display_shrinks_the_planner() {
    // Lo que la app reparte (`planner_size`) sale de aquí, en dp.
    assert_eq!(screen(LAPTOP, 96).room(1.0), (1366.0, 728.0));
    assert_eq!(screen(LAPTOP, 192).room(1.0), (683.0, 364.0));
    assert_eq!(screen(FULL_HD, 120).room(1.0), (1536.0, 825.6));
}

// ------------------------------------------------------------------- lo demás

/// Una en la principal, otra en la 1 y otra en la 2.
fn three() -> [Spot; 3] {
    [0, 1, 2].map(|display| Spot {
        display,
        primary: display == 0,
        covered: false,
    })
}

#[test]
fn the_cursor_in_a_gap() {
    // Dos pantallas de distinto alto, separadas 80 px, y otra a la izquierda.
    let mut all = [on(1, TWIN_A), on(2, DELL), on(3, TWIN_B)];
    all[1].screen.rect = px(2000, 0, 3280, 720);
    all[2].screen.rect = px(-1920, 0, 0, 1080);
    assert_eq!(at_point(&all, 0, 0), Some(0));
    assert_eq!(at_point(&all, -1, 0), Some(2), "el borde derecho no es suyo");
    assert_eq!(at_point(&all, 2000, 719), Some(1));
    assert_eq!(at_point(&all, 1930, 300), Some(0), "en el hueco, la más cercana");
    assert_eq!(at_point(&all, 1990, 300), Some(1));
    assert_eq!(at_point(&all, 3000, 900), Some(1), "bajo la pequeña");
    assert_eq!(at_point(&all, -100_000, 100_000), Some(2), "muy lejos");
    assert_eq!(at_point(&[], 0, 0), None);
}

#[test]
fn alerts_follow_the_cursor_or_go_everywhere() {
    let n = three();
    assert_eq!(alert_targets(AlertsOn::Cursor, None, Some(2), &n), [2]);
    assert_eq!(alert_targets(AlertsOn::All, None, Some(2), &n), [0, 1, 2]);
    assert_eq!(alert_targets(AlertsOn::Fixed, Some(1), Some(2), &n), [1]);
}

#[test]
fn alerts_skip_a_covered_display() {
    let mut n = three();
    n[2].covered = true;
    assert_eq!(alert_targets(AlertsOn::Cursor, None, Some(2), &n), [0], "a la principal");
    assert_eq!(alert_targets(AlertsOn::Fixed, Some(2), Some(1), &n), [0]);
    assert_eq!(alert_targets(AlertsOn::All, None, Some(2), &n), [0, 1]);
    n[0].covered = true;
    assert_eq!(alert_targets(AlertsOn::Cursor, None, Some(2), &n), [1], "al primero libre");
    assert_eq!(open_target(Some(2), &n), Some(1));
}

#[test]
fn a_display_without_notch_sends_the_alert_to_the_main() {
    // Hay notch en la 2 y en la principal, y el cursor está en la 1. Lo que
    // se contesta es el notch, no la pantalla.
    let all = three();
    let n = [all[2], all[0]];
    assert_eq!(alert_targets(AlertsOn::Cursor, None, Some(1), &n), [1]);
    assert_eq!(alert_targets(AlertsOn::Cursor, None, None, &n), [1]);
    assert_eq!(alert_targets(AlertsOn::Fixed, Some(1), Some(2), &n), [1]);
    assert_eq!(
        alert_targets(AlertsOn::Cursor, None, Some(1), &n[..1]),
        [0],
        "sin principal, el primero"
    );
    assert_eq!(open_target(Some(1), &n), Some(1));
    assert_eq!(open_target(Some(2), &n), Some(0));
}

#[test]
fn everything_covered_waits() {
    let n = three().map(|s| Spot { covered: true, ..s });
    for mode in [AlertsOn::Cursor, AlertsOn::All, AlertsOn::Fixed] {
        assert!(alert_targets(mode, Some(1), Some(0), &n).is_empty(), "{mode:?}");
    }
    assert_eq!(open_target(Some(0), &n), None);
    assert_eq!(open_target(Some(0), &[]), None);
}

#[test]
fn a_fixed_display_that_left_follows_the_cursor() {
    assert_eq!(alert_targets(AlertsOn::Fixed, None, Some(2), &three()), [2]);
}

#[test]
fn typing_is_not_interrupted_by_the_pointer() {
    assert!(may_take_over(By::Pointer, Holds::Nothing));
    assert!(!may_take_over(By::Pointer, Holds::Text));
    assert!(!may_take_over(By::Pointer, Holds::Planner));
}

#[test]
fn a_click_always_takes_over() {
    for held in [Holds::Nothing, Holds::Text, Holds::Planner] {
        assert!(may_take_over(By::Click, held), "{held:?}");
    }
}

#[test]
fn rules_hear_the_first_and_the_last() {
    let heard: Vec<_> = [0, 1, 2, 1, 1, 0, 0, 2, 0].windows(2).map(|w| cover_edge(w[0], w[1])).collect();
    let (on, off) = (Some(true), Some(false));
    assert_eq!(heard, [on, None, None, None, off, None, on, off]);
}

#[test]
fn the_next_free_one_wraps() {
    assert_eq!(next_free(0, &[0], 3), Some(1));
    assert_eq!(next_free(2, &[2], 3), Some(0), "de la última, a la primera");
    assert_eq!(next_free(0, &[0, 1], 3), Some(2), "salta las ocupadas");
    assert_eq!(next_free(1, &[0, 1], 3), Some(2));
}

#[test]
fn no_free_display() {
    assert_eq!(next_free(0, &[0], 1), None);
    assert_eq!(next_free(1, &[0, 1, 2], 3), None);
    assert_eq!(next_free(0, &[], 0), None);
}

// ------------------------------------------------------------------- ajustes

fn read(text: &str) -> Displays {
    Displays::from_value(&serde_json::from_str(text).unwrap())
}

/// Los de un notch en cada una de `ids`.
fn picked(ids: &[&str]) -> Displays {
    Displays {
        show: Show::Chosen,
        chosen: chosen(ids),
        ..Displays::default()
    }
}

#[test]
fn it_goes_and_comes_back_from_the_file() {
    let text = r#"{"show":"main","chosen":[],"alerts":"cursor","alerts_on":null}"#;
    assert_eq!(serde_json::to_string(&Displays::default()).unwrap(), text);
    assert_eq!(read(text), Displays::default());
    for show in [Show::Main, Show::Chosen, Show::All] {
        for alerts in [AlertsOn::Cursor, AlertsOn::All, AlertsOn::Fixed] {
            let d = Displays {
                show,
                chosen: chosen(&[TWIN_B, DELL]),
                alerts,
                alerts_on: Some(v1("fija")),
            };
            assert_eq!(read(&serde_json::to_string(&d).unwrap()), d);
        }
    }
}

#[test]
fn an_unreadable_field_keeps_the_rest() {
    let good = r#""show":"chosen","chosen":[{"id":"A","name":"a"}],"alerts":"fixed","alerts_on":{"id":"B","name":"b"}"#;
    let whole = read(&format!("{{{good}}}"));
    assert_eq!((whole.show, whole.chosen.len(), whole.alerts), (Show::Chosen, 1, AlertsOn::Fixed));
    // La última clave repetida es la que vale.
    let with = |bad: &str| read(&format!("{{{good},{bad}}}"));
    let serie = Displays::default();
    for bad in [r#""show":"dos""#, r#""show":7"#] {
        let want = Displays {
            show: serie.show,
            ..whole.clone()
        };
        assert_eq!(with(bad), want, "{bad}");
    }
    for bad in [r#""chosen":"A""#, r#""chosen":[3,{},{"id":7},null]"#] {
        let want = Displays {
            chosen: vec![],
            ..whole.clone()
        };
        assert_eq!(with(bad), want, "{bad}");
    }
    let want = Displays {
        alerts: serie.alerts,
        ..whole.clone()
    };
    assert_eq!(with(r#""alerts":[]"#), want);
    let want = Displays {
        alerts_on: None,
        ..whole.clone()
    };
    assert_eq!(with(r#""alerts_on":"B""#), want);
    // Una elegida que no se entiende no se lleva a las demás.
    assert_eq!(with(r#""chosen":[1,{"id":"A","name":"a"},{"id":""}]"#), whole);
    for junk in ["7", "null", "[]", r#""main""#] {
        assert_eq!(read(junk), serie, "{junk}");
    }
}

#[test]
fn more_than_16_are_cut() {
    let many: Vec<String> = (0..40).map(|i| format!(r#"{{"id":"P{i}","name":""}}"#)).collect();
    let d = read(&format!(r#"{{"show":"chosen","chosen":[{}]}}"#, many.join(",")));
    assert_eq!(d.chosen.len(), CHOSEN_MAX);
    assert_eq!((d.chosen[0].id.as_str(), d.chosen[15].id.as_str()), ("P0", "P15"));
}

#[test]
fn the_list_survives_going_to_main_and_back() {
    let all = [on(1, TWIN_A), on(2, DELL)];
    let mut d = picked(&[DELL]);
    d.show = Show::Main;
    let mut d = read(&serde_json::to_string(&d).unwrap());
    assert_eq!(want(d.show, &d.chosen, &all), [TWIN_A]);
    d.show = Show::Chosen;
    assert_eq!(want(d.show, &d.chosen, &all), [DELL]);
}

#[test]
fn next_cycles_through_the_connected_ones() {
    let three = [on(1, TWIN_A), on(2, TWIN_B), on(3, DELL)];
    let next = |d: &Displays| d.next(&three).map(|d| (d.show, d.chosen));
    let to = |i: usize| Some((Show::Chosen, vec![three[i].to_ref()]));
    // Desde la principal (o siguiéndola) pasa a la siguiente de la lista.
    assert_eq!(next(&Displays::default()), to(1));
    assert_eq!(next(&picked(&[TWIN_B])), to(2));
    // De la última vuelve a la primera.
    assert_eq!(next(&picked(&[DELL])), to(0));
    // Una que ya no está cuenta como la principal.
    assert_eq!(next(&picked(&["no está"])), to(1));
    // Con una sola (o ninguna) no hay adónde ir.
    assert_eq!(Displays::default().next(&three[..1]), None);
    assert_eq!(Displays::default().next(&[]), None);
}

#[test]
fn next_does_not_move_one_of_several_nor_forgets_the_unplugged() {
    let two = [on(1, TWIN_A), on(2, DELL)];
    assert_eq!(picked(&[TWIN_A, DELL]).next(&two), None);
    let every = Displays {
        show: Show::All,
        ..Displays::default()
    };
    assert_eq!(every.next(&two), None);
    let away = r"\\?\DISPLAY#GSM5BBF#5&111&0&UID1#{e6f07b5f}";
    let moved = picked(&[TWIN_A, away]).next(&two).unwrap();
    assert_eq!(moved.chosen, [two[1].to_ref(), chosen(&[away])[0].clone()]);
    // Los avisos no se tocan.
    let fixed = Displays {
        alerts: AlertsOn::Fixed,
        alerts_on: Some(v1("x")),
        ..Displays::default()
    };
    let moved = fixed.next(&two).unwrap();
    assert_eq!((moved.alerts, moved.alerts_on), (AlertsOn::Fixed, Some(v1("x"))));
}

#[test]
fn the_old_monitor_is_read_as_it_was_written() {
    let old = |text: &str| v22_monitor(&serde_json::from_str(text).unwrap());
    assert_eq!(old(r#""Primary""#), None);
    assert_eq!(old(r#"{"Named":"\\\\.\\DISPLAY2"}"#), Some(v1(r"\\.\DISPLAY2")));
    let device = DisplayRef {
        id: "A".into(),
        name: "a".into(),
    };
    assert_eq!(old(r#"{"Device":{"id":"A","name":"a"}}"#), Some(device));
    for junk in [
        "7",
        "null",
        r#"{"Named":3}"#,
        r#"{"Named":""}"#,
        r#"{"Device":[]}"#,
        r#"{"Otra":{"id":"A"}}"#,
    ] {
        assert_eq!(old(junk), None, "{junk}");
    }
}

/// Unos ajustes con `show` y estas elegidas.
fn set(show: Show, ids: &[&str]) -> Displays {
    Displays {
        show,
        chosen: chosen(ids),
        ..Displays::default()
    }
}

/// Las elegidas, por su id.
fn marked(d: &Displays) -> Vec<&str> {
    d.chosen.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn several_is_off_by_default_and_with_one_display() {
    assert!(!Displays::default().several());
    assert!(!set(Show::Chosen, &["A"]).several());
    assert!(!set(Show::Main, &["A", "B"]).several(), "la lista espera, sin usarse");
    assert!(set(Show::Chosen, &["A", "B"]).several() && set(Show::All, &[]).several());
}

#[test]
fn turning_several_on_and_off_leaves_what_there_was() {
    let two = [on(1, "A"), on(2, "B")];
    for was in [Displays::default(), set(Show::Chosen, &["B"])] {
        let mut d = was.clone();
        d.set_several(true, &two);
        assert_eq!(want(d.show, &d.chosen, &two), ids(&["A", "B"]), "de entrada, en todas");
        d.set_several(false, &two);
        assert_eq!(d, was);
    }
    // Una elegida de antes, sin usar, no vuelve al apagarla.
    let mut d = set(Show::Main, &["B"]);
    d.set_several(true, &two);
    d.set_several(false, &two);
    assert_eq!(d, Displays::default());
}

#[test]
fn turning_several_off_leaves_one_notch_where_there_was_one() {
    let three = [on(1, "A"), on(2, "B"), on(3, "C")];
    let mut d = set(Show::Chosen, &["C", "A"]);
    d.set_several(false, &three);
    assert_eq!(d, Displays::default(), "el de la principal");
    // Sin notch en la principal, no se le pone uno a quien no lo quiso ahí.
    let mut d = set(Show::Chosen, &["C", "B"]);
    d.set_several(false, &three);
    assert_eq!((d.show, marked(&d)), (Show::Chosen, vec!["C"]));
}

#[test]
fn a_list_of_several_comes_back() {
    let three = [on(1, "A"), on(2, "B"), on(3, "C")];
    // Escrita a mano, o de antes de seguir a la principal (A153).
    let mut d = set(Show::Main, &["A", "C"]);
    d.set_several(true, &three);
    assert_eq!((d.show, marked(&d)), (Show::Chosen, vec!["A", "C"]));
    d.follow_main(true, &three);
    assert!(!d.several());
    d.follow_main(false, &three);
    assert_eq!((d.show, marked(&d)), (Show::Chosen, vec!["A", "C"]));
}

#[test]
fn not_following_the_main_one_keeps_the_notch_where_it_is() {
    let two = [on(1, "A"), on(2, "B")];
    let mut d = set(Show::Main, &["B"]);
    d.follow_main(false, &two);
    assert_eq!((d.show, marked(&d)), (Show::Chosen, vec!["A"]));
    // Sin ninguna pantalla que elegir, se queda como está.
    let mut d = Displays::default();
    d.follow_main(false, &[]);
    assert_eq!(d, Displays::default());
    let mut d = set(Show::All, &[]);
    d.follow_main(true, &two);
    assert!(d.show == Show::Main && !d.several());
}

#[test]
fn from_main_a_click_leaves_only_that_one() {
    let two = [on(1, "A"), on(2, "B")];
    let mut d = Displays::default();
    for (i, id) in [(1, "B"), (0, "A")] {
        d.click(i, &two);
        assert_eq!((d.show, marked(&d)), (Show::Chosen, vec![id]));
    }
}

#[test]
fn from_all_a_click_leaves_the_others() {
    let three = [on(1, "A"), on(2, "B"), on(3, "C")];
    let mut d = set(Show::All, &[]);
    d.click(1, &three);
    assert_eq!((d.show, marked(&d)), (Show::Chosen, vec!["A", "C"]));
    // Marcarlas todas otra vez es "todas": también las que se conecten.
    d.click(1, &three);
    assert_eq!(d, set(Show::All, &[]));
    d.click(9, &three);
    assert_eq!(d, set(Show::All, &[]), "una que no hay");
}

#[test]
fn a_click_keeps_the_ones_that_are_not_connected() {
    let two = [on(1, "A"), on(2, "B")];
    let mut d = set(Show::Chosen, &["A", "B", "lejos"]);
    d.click(1, &two);
    assert_eq!(marked(&d), ["A", "lejos"]);
    d.click(1, &two);
    assert_eq!((d.show, marked(&d)), (Show::Chosen, vec!["A", "lejos", "B"]));
}

#[test]
fn the_last_one_cannot_be_removed() {
    let one = [on(1, "A")];
    for d in [set(Show::All, &[]), set(Show::Chosen, &["A", "B"]), set(Show::Chosen, &["B", "C"])] {
        let mut same = d.clone();
        same.click(0, &one);
        assert_eq!(same, d);
    }
    // Con dos, quitar una deja un solo notch: la opción queda apagada.
    let mut d = set(Show::All, &[]);
    d.click(0, &[on(1, "A"), on(2, "B")]);
    assert!(marked(&d) == ["B"] && !d.several());
}

#[test]
fn the_list_has_room_for_sixteen() {
    let many: Vec<String> = (0..CHOSEN_MAX).map(|i| format!("lejos {i}")).collect();
    let mut d = set(Show::Chosen, &many.iter().map(String::as_str).collect::<Vec<_>>());
    let was = d.clone();
    d.click(1, &[on(1, "A"), on(2, "B")]);
    assert_eq!(d, was);
}

#[test]
fn where_the_alerts_show_is_one_list() {
    let two = [on(1, "A"), on(2, "B")];
    let mut d = Displays::default();
    for (i, alerts, fixed) in [
        (3, AlertsOn::Fixed, Some("B")),
        (1, AlertsOn::All, None),
        (2, AlertsOn::Fixed, Some("A")),
        (0, AlertsOn::Cursor, None),
    ] {
        d.set_alerts(i, &two);
        assert_eq!((d.alerts, d.alerts_on.as_ref().map(|r| r.id.as_str())), (alerts, fixed));
        assert_eq!(d.alerts_choice(&two), i);
    }
    assert_eq!(d, Displays::default());
    // La fija, sin conectar: manda el cursor (D350), y así se enseña.
    d.set_alerts(3, &two);
    assert_eq!(d.alerts_choice(&two[..1]), 0);
}
