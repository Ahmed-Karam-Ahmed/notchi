//! Banco de pintado sin pantalla (plan de internacionalización, 4.5; nace en
//! su fase 0 como prueba de que se puede): pinta con el `Gfx` por software
//! en un DIB, sin ventana, y devuelve los textos que se dibujaron con su
//! caja. La fase 3 de aquel plan monta encima las comprobaciones "sin
//! traducir", "no cabe" y "sin reflejar".
//!
//! # Todos los volcados, de una vez
//!
//! Para demostrar que un cambio no mueve ni un píxel se vuelca todo antes y
//! después, cada vez en una carpeta vacía que ya exista, y se comparan los
//! archivos uno a uno (también los que falten o sobren en una de las dos):
//!
//! ```text
//! NOTCHI_DUMP=<carpeta> NOTCHI_DUMP_SUM=1 cargo test -p notchi -- --test-threads=1
//! ```
//!
//! - Ningún test que vuelca lleva `#[ignore]`: no hace falta `--ignored`.
//! - `--test-threads=1` y los mismos filtros en las dos pasadas: una imagen que
//!   repite nombre lleva detrás `~2`, `~3`…, por el orden en que se pinta.
//! - `NOTCHI_DUMP_SUM` deja de cada imagen un `.sum` con su tamaño y la huella
//!   de sus píxeles en vez del BMP: enteras son decenas de GB. Para ver una
//!   imagen que ha cambiado se repite su test sin la variable.
//! - Los del cristal necesitan una GPU de verdad: sin ella queda un
//!   `SIN-GPU-<test>.txt` en su lugar.
//! - Solo los volcados propios de este banco: `readme_` (las escenas del
//!   README) y `every_dump_` (controles, Configuración, notch y cristal en lo
//!   que no miran los demás tests).
//!
//! La hora es siempre `clock::BENCH` dentro de [`paint_at`]. Un volcado nuevo
//! que pinte con su propio `Gfx` la fija él (`clock::fixed`) y no usa
//! `clock::mono`.

use crate::gfx::{Drawn, Gfx};
use crate::ui::{Hit, Input, Ui};
use notchi_core::geom::Rect;
use notchi_core::mirror::Area;
use windows::Win32::Foundation::{HWND, RECT};

/// Pinta un frame de `w`×`h` DIP (a 96 ppp) con `f` y devuelve los textos
/// pintados y el `Gfx`, por si se quieren sus píxeles (`Gfx::pixels`).
pub fn paint(w: i32, h: i32, f: impl FnOnce(&mut Ui)) -> (Vec<Drawn>, Gfx) {
    paint_with(w, h, Input::default(), f)
}

/// [`paint`] con esta entrada: un clic, el ratón o la rueda.
pub fn paint_with(w: i32, h: i32, input: Input, f: impl FnOnce(&mut Ui)) -> (Vec<Drawn>, Gfx) {
    paint_at(96.0, w, h, input, f)
}

/// [`paint_with`] a `dpi` puntos por pulgada, con `w`×`h` en píxeles: así
/// agranda Configuración el tamaño de texto de Rusty Files (D384). Lo que mire
/// la hora local ve siempre la misma.
pub fn paint_at(dpi: f32, w: i32, h: i32, mut input: Input, f: impl FnOnce(&mut Ui)) -> (Vec<Drawn>, Gfx) {
    let _hour = crate::clock::fixed();
    let mut g = Gfx::software(dpi, HWND::default()).expect("Direct2D por software");
    g.set_surface(w, h).expect("DIB");
    let mut hits: Vec<Hit> = Vec::new();
    {
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let mut c = g.begin(full).expect("begin");
        let mut ui = Ui::new(&mut c, &mut input, &mut hits, 0.0);
        f(&mut ui);
    }
    g.end().expect("end");
    g.zones = hits;
    (g.drawn.clone(), g)
}

/// [`paint`] de una ventana de Configuración: del revés en un idioma de
/// derecha a izquierda, como `SettingsWindow::paint`.
pub fn paint_window(w: i32, h: i32, f: impl FnOnce(&mut Ui)) -> (Vec<Drawn>, Gfx) {
    paint_window_at(1.0, (w as f32, h as f32), Input::default(), f)
}

/// [`paint_window`] de `size` DIP con el texto a `zoom` y esta entrada.
pub fn paint_window_at(zoom: f32, size: (f32, f32), input: Input, f: impl FnOnce(&mut Ui)) -> (Vec<Drawn>, Gfx) {
    let px = |v: f32| (v * zoom) as i32;
    paint_at(96.0 * zoom, px(size.0), px(size.1), input, |ui| {
        let turned = ui.facing(Area::Settings, Rect::new(0.0, 0.0, size.0, size.1));
        f(ui);
        ui.unturn(turned);
    })
}

/// Cómo está el control de una hoja de controles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Rest,
    Over,
    Held,
}

impl Touch {
    pub const ALL: [(Touch, &'static str); 3] = [(Touch::Rest, "normal"), (Touch::Over, "encima"), (Touch::Held, "pulsado")];

    /// Deja el puntero como toca antes de pintar el control `id`, que se
    /// señala en `at`. Uno a uno: así salen todos los de la hoja.
    pub fn aim(self, ui: &mut Ui, id: crate::ui::WidgetId, at: notchi_core::geom::Point) {
        let i = &mut *ui.input;
        i.mouse.set((self != Touch::Rest).then_some(at));
        i.down = self == Touch::Held;
        i.pressed_id = i.down.then_some(id);
        i.press_pos = i.down.then_some(at);
    }
}

/// Las cajas de un frame: textos, controles, iconos, imágenes y zonas de clic.
#[derive(Default)]
pub struct Boxes {
    pub texts: Vec<Drawn>,
    things: Vec<(String, Rect)>,
    pub upright: Vec<Rect>,
}

impl Boxes {
    pub fn of(g: &Gfx) -> Boxes {
        let things = g.things().map(|(what, r)| (what.to_string(), r));
        let zones = g.zones.iter().map(|h| (format!("la zona {:x}", h.id), h.rect));
        Boxes {
            texts: g.drawn.clone(),
            things: things.chain(zones).collect(),
            upright: g.upright.clone(),
        }
    }
}

/// "Sin reflejar" (plan de internacionalización, 4.5): lo de `turned` que no
/// está en el espejo de lo de `straight`, el mismo frame sin dar la vuelta, en
/// un ancho de `w`. Lo que va del derecho (`Boxes::upright`) tiene que estar en
/// el espejo como bloque, con lo de dentro en su orden.
pub fn unmirrored(what: &str, straight: &Boxes, turned: &Boxes, w: f32) -> Vec<String> {
    let all = Rect::new(0.0, 0.0, w, 1.0);
    let within = |r: Rect, u: &Rect| r.x > u.x - 0.6 && r.right() < u.right() + 0.6 && r.y > u.y - 0.6 && r.bottom() < u.bottom() + 0.6;
    let place = |r: Rect| {
        let m = r.mirrored(all);
        match turned.upright.iter().find(|u| within(m, u)) {
            Some(u) => r.offset(u.x - u.mirrored(all).x, 0.0),
            None => m,
        }
    };
    let far = |a: Rect, b: Rect, by: f32| (a.x - b.x).abs().max((a.right() - b.right()).abs()).max((a.y - b.y).abs()) > by;
    let mut out = Vec::new();
    let mut say = |name: &str, a: Rect, b: Rect| {
        let (a, b) = ((a.x, a.right(), a.y), (b.x, b.right(), b.y));
        out.push(format!("{what} sin reflejar: {name} en {b:.1?}, no en {a:.1?}"));
    };
    for (a, b) in straight.texts.iter().zip(&turned.texts) {
        // La flecha de una frase se vuelve; lo invisible no cuenta (D219).
        let same = a.text == notchi_core::bidi::plain(&b.text).replace('←', "→");
        if !same || far(place(a.rect), b.rect, 0.75) {
            say(&format!("{} / {}", a.text, b.text), place(a.rect), b.rect);
        } else if a.ink.w > 0.0 && b.ink.w > 0.0 && far(place(a.ink), b.ink, 2.5) {
            say(&format!("la tinta de {}", a.text), place(a.ink), b.ink);
        }
    }
    for ((n, a), (m, b)) in straight.things.iter().zip(&turned.things) {
        // Recortado entero: no se ve en ninguno de los dos.
        let hidden = a.w * a.h == 0.0 && b.w * b.h == 0.0;
        if n != m || !hidden && far(place(*a), *b, 0.75) {
            say(&format!("{n} / {m}"), place(*a), *b);
        }
    }
    let (a, b) = (
        (straight.texts.len(), straight.things.len()),
        (turned.texts.len(), turned.things.len()),
    );
    if a != b {
        out.push(format!("{what}: {b:?} cajas, no {a:?}"));
    }
    out
}

/// El idioma de pega de derecha a izquierda y su gemelo sin dar la vuelta.
pub fn turned_pair() -> [notchi_core::i18n::Lang; 2] {
    use notchi_core::pseudo::Pseudo;
    [Pseudo::ArabicUnturned, Pseudo::Arabic].map(notchi_core::i18n::Lang::pseudo)
}

/// Si se están guardando las imágenes (`NOTCHI_DUMP`). Los tests que solo
/// vuelcan no hacen nada sin ella.
pub fn dumping() -> bool {
    std::env::var_os("NOTCHI_DUMP").is_some()
}

/// El nombre con el que se guarda `name`: el suyo la primera vez de este
/// proceso, y con `~2`, `~3`… las demás, para que ninguna imagen pise a otra.
/// Windows no distingue mayúsculas.
fn unrepeated(name: &str) -> String {
    use std::collections::BTreeMap;
    use std::sync::{Mutex, PoisonError};
    static SEEN: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let n = seen.entry(name.to_lowercase()).or_insert(0);
    *n += 1;
    if *n == 1 {
        name.to_string()
    } else {
        format!("{name}~{n}")
    }
}

/// La huella de unos píxeles, en 128 bits: dos cuentas de ocho en ocho bytes.
/// Cada paso se puede deshacer, así que dos imágenes que solo se diferencian en
/// ocho bytes seguidos nunca dan la misma. A mano porque va también en los
/// tests sin optimizar, con imágenes de decenas de MB.
fn sum(px: &[u8]) -> String {
    let (mut a, mut b) = (0x9E37_79B9_7F4A_7C15_u64, 0xC2B2_AE3D_27D4_EB4F_u64);
    for c in px.chunks(8) {
        let mut word = [0; 8];
        word[..c.len()].copy_from_slice(c);
        let v = u64::from_le_bytes(word);
        a = (a ^ v).wrapping_mul(0xFF51_AFD7_ED55_8CCD).rotate_left(29);
        b = (b.rotate_left(31) ^ v).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    }
    format!("{a:016x}{b:016x}")
}

/// Deja dicho en la carpeta de los volcados que `test` no pintó por no haber
/// GPU: la comparación de dos carpetas falla si solo le pasa a una.
pub fn dump_without_gpu(test: &str) {
    eprintln!("{test}: sin GPU no hay cristal que mirar, no se ha pintado ni comprobado nada");
    let Some(dir) = std::env::var_os("NOTCHI_DUMP") else { return };
    let file = std::path::Path::new(&dir).join(format!("SIN-GPU-{test}.txt"));
    std::fs::write(file, "Sin GPU: este test no ha pintado nada.\n").expect("NOTCHI_DUMP");
}

/// Guarda lo pintado en `NOTCHI_DUMP`/`name`.bmp, para mirarlo; sin la
/// variable, nada.
pub fn dump(g: &Gfx, name: &str) {
    let (w, h, px) = g.pixels();
    dump_px(w, h, &px, name);
}

/// Si `name` se guarda: todas, o solo las de `NOTCHI_DUMP_ONLY`, un archivo con
/// un nombre por línea (con o sin extensión). Es para sacar en BMP unas pocas
/// imágenes de un banco que pinta miles.
fn wanted(name: &str) -> bool {
    use std::collections::BTreeSet;
    use std::sync::OnceLock;
    static ONLY: OnceLock<Option<BTreeSet<String>>> = OnceLock::new();
    let only = ONLY.get_or_init(|| {
        let file = std::env::var_os("NOTCHI_DUMP_ONLY")?;
        let text = std::fs::read_to_string(file).expect("NOTCHI_DUMP_ONLY");
        let stem = |l: &str| l.trim().trim_end_matches(".sum").trim_end_matches(".bmp").to_lowercase();
        Some(text.lines().map(stem).filter(|l| !l.is_empty()).collect())
    });
    only.as_ref().is_none_or(|names| names.contains(&name.to_lowercase()))
}

/// Como [`dump`], de unos píxeles BGRA sueltos.
pub fn dump_px(w: i32, h: i32, px: &[u8], name: &str) {
    let Some(dir) = std::env::var_os("NOTCHI_DUMP") else { return };
    // El nombre se cuenta siempre: el `~2` de una imagen no depende de cuáles se guardan.
    let name = unrepeated(name);
    if !wanted(&name) {
        return;
    }
    if std::env::var_os("NOTCHI_DUMP_SUM").is_some() {
        let file = std::path::Path::new(&dir).join(format!("{name}.sum"));
        std::fs::write(file, format!("{w}x{h} {}\n", sum(px))).expect("NOTCHI_DUMP");
        return;
    }
    let mut out = b"BM".to_vec();
    out.extend((54 + px.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend(w.to_le_bytes());
    // El alto en negativo: las filas van de arriba abajo, como en el DIB.
    out.extend((-h).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0; 24]);
    out.extend(px);
    let file = std::path::Path::new(&dir).join(format!("{name}.bmp"));
    std::fs::write(file, out).expect("NOTCHI_DUMP");
}

/// Los idiomas en los que se mira todo: los del exe y los de pega (D202).
pub fn langs() -> Vec<notchi_core::i18n::Lang> {
    use notchi_core::i18n::Lang;
    Lang::all().chain(notchi_core::pseudo::ALL.map(Lang::pseudo)).collect()
}

/// Lo que se escribe igual en todos los idiomas: nombres propios, unidades,
/// letras de un patrón de fecha, el nombre de un idioma en él mismo, los
/// recursos del notch cerrado y la letra de su unidad. Al final, los datos de
/// muestra de los formatos (`core::shown_as`): una canción, un vídeo, un tipo
/// de archivo, dos etiquetas y un teclado.
const SAME: [&str; 32] = [
    "Notchi", "L", "ml", "KB", "MB", "ISO", "HH", "mm", "ddd", "d", "MMM", "yyyy", "English", "CPU", "RAM", "C", "Windows", "GPU", "Alba",
    "Ruiz", "Marea", "Rutas", "Lentas", "Edge", "Spotify", "PDF", "DOCX", "PNG", "web", "wifi", "SPA", "Español",
];

/// Si `text`, escrito con el idioma de pega largo, tiene una palabra con
/// letras sin signo que no es de [`SAME`]: no pasó por el catálogo. Las
/// claves de `settings.json`, las acciones, los comandos y las rutas
/// ("water.add=<50-1000>", "notchi.exe", "--do") no son palabras.
pub fn untranslated(text: &str) -> bool {
    let code = |w: &&str| w.contains(['=', '\\', '_']) || w.starts_with("--") || w.trim_end_matches('.').contains('.');
    // "[formats.region · Por defecto: …": la clave de una fila, primero.
    let key = |k: &str| k.chars().all(|c| c.is_ascii_lowercase() || c == '.');
    let text = match text.split_once(" · ") {
        Some((k, rest)) if key(k.trim_start_matches('[')) => rest,
        _ => text,
    };
    text.split_whitespace()
        .filter(|w| !code(w))
        .flat_map(|w| w.split(|c: char| !c.is_alphabetic()))
        .any(|w| w.contains(|c: char| c.is_ascii_alphabetic()) && !SAME.contains(&w))
}

/// Los rótulos de `drawn` que se ven cortados, sin traducir (en el idioma de
/// pega) o fuera de `area`, cada uno en una línea.
pub fn problems(what: &str, drawn: &[Drawn], area: Option<notchi_core::geom::Rect>) -> Vec<String> {
    let long = notchi_core::i18n::lang().as_pseudo() == Some(notchi_core::pseudo::Pseudo::Long);
    let mut out = Vec::new();
    for d in drawn {
        let mut say = |p: &str| out.push(format!("{what} {p} ({:.0}×{:.0}): {}", d.rect.w, d.rect.h, d.text));
        if d.gone {
            say("sin sitio");
            continue;
        }
        if d.cut && !d.user {
            say("cortado");
        }
        if long && !d.user && untranslated(&d.text) {
            say("sin traducir");
        }
        if area.is_some_and(|a| d.rect.x < a.x - 0.5 || d.rect.right() > a.right() + 0.5) {
            say("fuera");
        }
        if area.is_some_and(|a| d.ink.h > 0.0 && (d.ink.y < a.y - 0.5 || d.ink.bottom() > a.bottom() + 0.5)) {
            say("fuera por arriba o por abajo");
        }
        for (o, x) in &d.over {
            say(&format!("encima de «{o}» o debajo ({:.0},{:.0} {:.1}×{:.1})", x.x, x.y, x.w, x.h));
        }
    }
    out
}

/// Falla con la lista de problemas, sin repetir.
pub fn report(found: impl Iterator<Item = String>) {
    let all: std::collections::BTreeSet<String> = found.collect();
    let list: Vec<&str> = all.iter().map(String::as_str).collect();
    assert!(all.is_empty(), "{} problemas:\n{}", all.len(), list.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Command;
    use crate::pages::PageKind;
    use crate::state::{AppState, View};
    use crate::ui::wid_n;
    use notchi_core::geom::Rect;
    use notchi_core::i18n::{scoped, Lang};
    use notchi_core::settings::Settings;
    use notchi_core::store::Store;

    fn at<'a>(drawn: &'a [Drawn], text: &str) -> Option<&'a Drawn> {
        drawn.iter().find(|d| d.text == text)
    }

    #[test]
    fn a_repeated_picture_gets_its_own_name_and_the_clock_stands_still() {
        assert_eq!(unrepeated("prueba-Nombre"), "prueba-Nombre");
        assert_eq!(unrepeated("prueba-nombre"), "prueba-nombre~2", "para Windows es el mismo");
        assert_eq!(unrepeated("prueba-Nombre"), "prueba-Nombre~3");
        assert_eq!(sum(&[1, 2, 3]), sum(&[1, 2, 3]));
        assert_ne!(sum(&[1, 2, 3]), sum(&[1, 2, 4]));
        let mut seen = None;
        paint(10, 10, |_| seen = Some(crate::clock::local_now()));
        assert_eq!(seen, Some(crate::clock::BENCH));
    }

    #[test]
    fn a_label_shrinks_before_it_is_cut_and_the_users_text_does_not() {
        use crate::gfx::TextStyle;
        let label = "Recordatorio";
        let mut natural = 0.0;
        paint(10, 10, |ui| natural = ui.c.measure(label, &TextStyle::body(), 1000.0).0);
        let at = |room: f32, st: TextStyle| {
            let r = Rect::new(0.0, 0.0, room, 20.0);
            let (d, _) = paint(200, 40, |ui| {
                // Medir antes da el tamaño entero y no cambia lo que se pinta.
                assert_eq!(ui.c.measure(label, &st, 1000.0).0, natural);
                ui.c.text(label, r, &st);
            });
            (d[0].scale, d[0].cut, d[0].user)
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        let st = TextStyle::body();
        assert_eq!(at(natural, st), (1.0, false, false));
        for st in [st, st.center(), st.end()] {
            let (k, cut, _) = at(natural * 0.96, st);
            assert!(near(k, 0.95) && !cut, "{k}");
        }
        let (k, cut, _) = at(natural * 0.86, st);
        assert!(near(k, 0.85) && !cut, "{k}");
        let (k, cut, _) = at(natural * 0.7, st);
        assert!(near(k, 0.85) && cut, "{k}: ni así cabe");
        assert_eq!(at(natural * 0.9, st.user()), (1.0, true, true));
        // Partido en líneas, por el alto.
        let long = "Lo que queda de batería en los dispositivos inalámbricos";
        let st = TextStyle::body().wrap().line_spacing(1.2);
        let (d, _) = paint(200, 60, |ui| ui.c.text(long, Rect::new(0.0, 0.0, 180.0, 29.0), &st));
        assert!(d[0].scale < 1.0 && !d[0].cut, "{d:?}");
    }

    #[test]
    fn a_label_that_does_not_fit_even_shrunk_uses_its_short_form() {
        use crate::gfx::TextStyle;
        use notchi_core::pseudo::{set_short, Pseudo};
        let _l = scoped(Lang::pseudo(Pseudo::Long));
        set_short("Recordatorios", "Avisos");
        set_short("Título de alguien", "No es nuestro");
        let one = |text: &str, w: f32, st: TextStyle| {
            let r = Rect::new(0.0, 0.0, w, 20.0);
            let (d, g) = paint(200, 20, |ui| ui.c.text(text, r, &st));
            (d[0].cut, g.pixels().2)
        };
        let st = TextStyle::body();
        let (cut, short) = one("Recordatorios", 45.0, st);
        assert!(!cut && short == one("Avisos", 45.0, st).1, "la corta, entera");
        // Con sitio, o si basta con encogerlo, la normal.
        for w in [90.0, 78.0] {
            let (cut, normal) = one("Recordatorios", w, st);
            assert!(!cut && normal != one("Avisos", w, st).1, "{w}");
        }
        // Lo del usuario no tiene corta, y un texto sin ella se corta.
        assert!(one("Título de alguien", 45.0, st.user()).0);
        assert!(one("Configuraciones", 45.0, st).0);
    }

    #[test]
    fn the_bench_sees_texts_that_step_on_each_other() {
        use crate::gfx::TextStyle;
        use crate::icons::Icon;
        use notchi_core::geom::Color;
        let st = TextStyle::body();
        let found = |f: &dyn Fn(&mut crate::ui::Ui)| {
            let (d, _) = paint(200, 60, f);
            problems("x", &d, Some(Rect::new(0.0, 0.0, 200.0, 60.0))).len()
        };
        let label = |ui: &mut crate::ui::Ui, x: f32, y: f32| ui.c.text("Rótulo", Rect::new(x, y, 100.0, 20.0), &st);
        let square = Rect::new(20.0, 0.0, 20.0, 20.0);
        assert_eq!(found(&|ui| label(ui, 0.0, 0.0)), 0);
        assert_eq!(found(&|ui| [0.0, 20.0].map(|y| label(ui, 0.0, y)).into_iter().collect()), 0);
        // Las cajas se solapan, las letras no.
        assert_eq!(found(&|ui| [0.0, 60.0].map(|x| label(ui, x, 0.0)).into_iter().collect()), 0);
        assert_eq!(found(&|ui| [0.0, 6.0].map(|y| label(ui, 0.0, y)).into_iter().collect()), 1);
        // Un control o un icono, antes o después; no si el rótulo es suyo.
        let id = crate::ui::wid("x");
        assert_eq!(found(&|ui| (label(ui, 0.0, 0.0), ui.button(id, square)).0), 1);
        assert_eq!(found(&|ui| (ui.button(id, square), label(ui, 0.0, 0.0)).1), 1);
        assert_eq!(
            found(&|ui| (ui.button(id, Rect::new(0.0, 0.0, 90.0, 20.0)), label(ui, 0.0, 0.0)).1),
            0
        );
        assert_eq!(
            found(&|ui| (label(ui, 0.0, 0.0), ui.c.icon(Icon::Bell, square, Color::white(1.0))).1),
            1
        );
        // Un menú tapa lo que tiene debajo.
        let menu = |ui: &mut crate::ui::Ui, a: f32| {
            label(ui, 0.0, 0.0);
            ui.c.fill_rrect(Rect::new(0.0, 0.0, 200.0, 60.0), 4.0, Color::white(a));
            label(ui, 0.0, 4.0);
        };
        assert_eq!((found(&|ui| menu(ui, 1.0)), found(&|ui| menu(ui, 0.5))), (0, 1));
        // Por abajo, sin sitio, y recortado por una lista.
        assert_eq!(found(&|ui| label(ui, 0.0, 48.0)), 1);
        assert_eq!(found(&|ui| ui.c.text("Rótulo", Rect::new(0.0, 0.0, -4.0, 20.0), &st)), 1);
        let clipped = |ui: &mut crate::ui::Ui| {
            ui.c.clip(Rect::new(0.0, 0.0, 200.0, 20.0));
            label(ui, 0.0, 20.0);
            ui.c.unclip();
            label(ui, 0.0, 22.0);
        };
        assert_eq!(found(&clipped), 0);
    }

    #[test]
    fn the_water_page_paints_without_a_window_and_records_its_texts() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut view = View::new(&st);
        let (drawn, g) = paint(420, 140, |ui| {
            crate::pages::water::draw(ui, &mut st, &mut view, Rect::new(0.0, 0.0, 420.0, 140.0), PageKind::Water)
        });
        // El rótulo del interruptor, en su caja fija de la página.
        let reminders = at(&drawn, "Avisos").expect("el rótulo de los avisos");
        assert_eq!(reminders.rect, Rect::new(130.0, 100.0, 56.0, 22.0));
        assert!(at(&drawn, "Beber").is_some(), "{drawn:?}");
        // Las horas del gráfico, que no se traducen.
        for h in ["0", "6", "12", "18"] {
            assert!(at(&drawn, h).is_some(), "la hora {h}");
        }
        // Y se pintó algo de verdad en el DIB.
        let (w, h, px) = g.pixels();
        assert_eq!((w, h), (420, 140));
        assert!(px.chunks(4).any(|p| p[3] > 0), "el frame está vacío");
    }

    #[test]
    fn the_water_page_records_its_texts_in_english_too() {
        let _en = scoped(Lang::EN);
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut view = View::new(&st);
        let (drawn, _) = paint(420, 140, |ui| {
            crate::pages::water::draw(ui, &mut st, &mut view, Rect::new(0.0, 0.0, 420.0, 140.0), PageKind::Water)
        });
        assert_eq!(at(&drawn, "Reminders").map(|d| d.rect), Some(Rect::new(130.0, 100.0, 56.0, 22.0)));
        assert!(at(&drawn, "Drink").is_some(), "{drawn:?}");
        assert!(at(&drawn, "Avisos").is_none());
    }

    #[test]
    fn the_water_page_records_its_texts_in_french_from_the_catalog() {
        let _fr = scoped(Lang::from_tag("fr-FR").expect("el francés va en el exe"));
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut view = View::new(&st);
        let (drawn, _) = paint(420, 140, |ui| {
            crate::pages::water::draw(ui, &mut st, &mut view, Rect::new(0.0, 0.0, 420.0, 140.0), PageKind::Water)
        });
        // La misma caja fija que en español y en inglés: el texto cabe en ella.
        // Lo que diga su catálogo, que puede no tenerlo aún (D229).
        assert_eq!(
            at(&drawn, notchi_core::t!("Reminders", ctx = "short")).map(|d| d.rect),
            Some(Rect::new(130.0, 100.0, 56.0, 22.0))
        );
        assert!(at(&drawn, notchi_core::t!("Drink")).is_some(), "{drawn:?}");
        assert!(at(&drawn, "Avisos").is_none());
    }

    #[test]
    fn the_water_page_shows_a_button_per_sip_size() {
        // Con tres tamaños (D181): un botón con su cantidad cada uno, en la
        // columna de la izquierda, y sin el rótulo de los avisos.
        let mut settings = Settings::default();
        settings.units = notchi_core::settings::Units::Metric;
        settings.water.sip2_ml = 500;
        settings.water.sip3_ml = 100;
        let mut st = AppState::new(settings, Store::default());
        let mut view = View::new(&st);
        let (drawn, _) = paint(420, 140, |ui| {
            crate::pages::water::draw(ui, &mut st, &mut view, Rect::new(0.0, 0.0, 420.0, 140.0), PageKind::Water)
        });
        let pills: Vec<&Drawn> = drawn.iter().filter(|d| d.text.ends_with("ml")).collect();
        assert_eq!(pills.len(), 3, "{drawn:?}");
        assert!(pills.iter().all(|d| d.rect.x >= 48.0 && d.rect.right() <= 226.5), "{pills:?}");
        assert!(at(&drawn, "Beber").is_none() && at(&drawn, "Avisos").is_none());
    }

    /// Donde la hora va de 1 a 12, el gráfico dice cuál es cuál (D247).
    #[test]
    fn the_hours_of_the_chart_follow_the_clock_of_the_region() {
        use notchi_core::locale::{scoped, Formats, Overrides};
        let _f = scoped(Formats::es_es().with_overrides(&Overrides {
            h24: Some(false),
            am_pm: Some(["AM", "PM"]),
            ..Default::default()
        }));
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut view = View::new(&st);
        (st.settings.water.sip2_ml, st.settings.water.sip3_ml) = (500, 100);
        let area = Rect::new(0.0, 0.0, 420.0, 140.0);
        let (drawn, g) = paint(420, 140, |ui| {
            crate::pages::water::draw(ui, &mut st, &mut view, area, PageKind::Water)
        });
        for h in ["12 AM", "6 AM", "12 PM", "6 PM"] {
            assert!(at(&drawn, h).is_some_and(|d| !d.cut && d.scale == 1.0), "{h}: {drawn:?}");
        }
        report(problems("agua", &g.drawn, Some(area)).into_iter());
    }

    /// El Agua sola, con una y con tres cantidades: cada texto en su sitio de
    /// siempre. Quien no tiene contadores no debe notar que los hay (D194).
    #[test]
    fn the_water_alone_stays_as_it_was() {
        use notchi_core::counter::{Entry, WATER};
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut view = View::new(&st);
        st.settings.units = notchi_core::settings::Units::Metric;
        st.local.hour = 10;
        for n in [250, 500, 330] {
            st.store.counts.push(Entry {
                at: st.local,
                n,
                of: WATER,
            });
        }
        let mut check = |sips: (u32, u32), column: &[(&str, [f32; 4])]| {
            (st.settings.water.sip2_ml, st.settings.water.sip3_ml) = sips;
            let (drawn, _) = paint(420, 140, |ui| {
                crate::pages::water::draw(ui, &mut st, &mut view, Rect::new(0.0, 0.0, 420.0, 140.0), PageKind::Water)
            });
            let hours = [("0", 228.9), ("6", 263.9), ("12", 298.9), ("18", 333.9)].map(|(t, x)| (t, [x, 112.0, 20.0, 12.0]));
            let want = [column, &hours].concat();
            assert_eq!(drawn.len(), want.len(), "{drawn:?}");
            for (d, (text, [x, y, w, h])) in drawn.iter().zip(want) {
                // El ancho de un botón es el de su letra: con holgura de 1 dp.
                let r = d.rect;
                let off = [r.x - x, r.y - y, r.w - w, r.h - h];
                assert!(d.text == text && !d.cut && off.iter().all(|v| v.abs() < 1.0), "{text}: {d:?}");
            }
        };
        let amount = ("1,08 L", [48.0, 44.0, 150.0, 26.0]);
        let one = [
            amount,
            ("de 1,5 L · 72 %", [48.0, 70.0, 150.0, 14.0]),
            ("Beber", [79.7, 100.0, 33.7, 22.0]),
            ("Avisos", [130.0, 100.0, 56.0, 22.0]),
        ];
        check((0, 0), &one);
        let three = [
            amount,
            ("de 1,5 L · 72 %", [48.0, 70.0, 124.0, 14.0]),
            ("250 ml", [57.8, 100.0, 39.0, 22.0]),
            ("500 ml", [118.5, 100.0, 39.0, 22.0]),
            ("100 ml", [180.0, 100.0, 37.2, 22.0]),
        ];
        check((500, 100), &three);
    }

    /// Un contador de cafés y dos toques suyos hoy.
    fn coffee(own_page: bool) -> AppState {
        use notchi_core::counter::{Counter, Entry};
        let mut settings = Settings::default();
        settings.counters.push(Counter {
            id: 7,
            name: "Café".into(),
            unit: "tazas".into(),
            icon: 1,
            goal: 4,
            own_page,
            ..Default::default()
        });
        let mut st = AppState::new(settings, Store::default());
        for _ in 0..2 {
            st.store.counts.push(Entry { at: st.local, n: 1, of: 7 });
        }
        st
    }

    /// Lo que pinta la página con un clic en `click`, y las órdenes que deja.
    fn counter_page(st: &mut AppState, view: &mut View, page: PageKind, click: Option<crate::ui::WidgetId>) -> (Vec<String>, Vec<Command>) {
        let input = Input {
            clicked: click.map(|id| (id, crate::ui::MouseButton::Left)),
            ..Default::default()
        };
        let (drawn, g) = paint_with(420, 140, input, |ui| {
            crate::pages::water::draw(ui, st, view, Rect::new(0.0, 0.0, 420.0, 140.0), page)
        });
        dump(&g, &format!("counter-{page:?}-{}", view.counter));
        for d in &drawn {
            assert!(!d.cut && d.rect.x >= 0.0 && d.rect.right() <= 420.0, "{d:?}");
        }
        (drawn.into_iter().map(|d| d.text).collect(), std::mem::take(&mut st.cmds))
    }

    #[test]
    fn a_counter_shares_the_page_of_the_water() {
        let mut st = coffee(false);
        let mut view = View::new(&st);
        // Primero el Agua, con su nombre entre las flechas.
        let (texts, _) = counter_page(&mut st, &mut view, PageKind::Water, None);
        assert!(texts.iter().any(|t| t == "Agua") && texts.iter().any(|t| t == "Beber"), "{texts:?}");
        counter_page(&mut st, &mut view, PageKind::Water, Some(wid_n("counter.go", 1)));
        assert_eq!(view.counter, 7);
        let (texts, _) = counter_page(&mut st, &mut view, PageKind::Water, None);
        for want in ["Café", "2 tazas", "+1", "Avisos"] {
            assert!(texts.iter().any(|t| t == want), "falta {want}: {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("de 4 tazas")), "{texts:?}");
        // Los botones son los suyos.
        let (_, cmds) = counter_page(&mut st, &mut view, PageKind::Water, Some(wid_n("water.sip", 7 << 2)));
        assert_eq!(cmds, [Command::Count(7, 1)]);
        let (_, cmds) = counter_page(&mut st, &mut view, PageKind::Water, Some(wid_n("water.reminders", 7)));
        assert_eq!(cmds, [Command::SetReminders(7, true)]);
        // La última da la vuelta.
        counter_page(&mut st, &mut view, PageKind::Water, Some(wid_n("counter.go", 1)));
        assert_eq!(view.counter, 0);
        // El Agua sola no lleva nombre.
        st.settings.counters.clear();
        let (texts, _) = counter_page(&mut st, &mut view, PageKind::Water, None);
        assert!(texts.iter().all(|t| t != "Agua"), "{texts:?}");
    }

    /// Con varias cantidades, la campana y el interruptor van en la línea del
    /// objetivo: el texto más largo se corta antes de llegar a ella.
    #[test]
    fn a_long_goal_stops_before_the_bell() {
        let mut st = coffee(true);
        let mut view = View::new(&st);
        let c = &mut st.settings.counters[0];
        c.unit = "W".repeat(notchi_core::counter::UNIT_MAX);
        c.goal = notchi_core::counter::GOAL_MAX;
        for steps in [[1, 2, 0], [1, 2, 3]] {
            st.settings.counters[0].steps = steps;
            let (drawn, g) = paint(420, 140, |ui| {
                crate::pages::water::draw(ui, &mut st, &mut view, Rect::new(0.0, 0.0, 420.0, 140.0), PageKind::Counter(7))
            });
            dump(&g, "counter-long-goal");
            let goal = drawn.iter().find(|d| d.text.starts_with("de 1.000.000")).expect("objetivo");
            assert!(goal.cut && goal.rect.right() <= 172.0, "{goal:?}");
        }
        // El del Agua cabe entero en lo que queda, también en onzas.
        st.settings.units = notchi_core::settings::Units::Us;
        st.settings.water.goal_ml = 5000;
        st.settings.water.sip2_ml = 500;
        st.store.counts[0].of = notchi_core::counter::WATER;
        st.store.counts[0].n = 9000;
        for lang in [Lang::ES, Lang::EN, Lang::from_tag("fr-FR").expect("francés")] {
            let _lang = scoped(lang);
            let (drawn, _) = paint(420, 140, |ui| {
                crate::pages::water::draw(ui, &mut st, &mut view, Rect::new(0.0, 0.0, 420.0, 140.0), PageKind::Water)
            });
            let goal = drawn.iter().find(|d| d.rect.y == 70.0).expect("objetivo");
            assert!(!goal.cut && goal.text.contains("100") && goal.rect.w == 124.0, "{goal:?}");
        }
    }

    #[test]
    fn a_counter_with_its_own_page_has_no_arrows() {
        let mut st = coffee(true);
        let mut view = View::new(&st);
        let (texts, _) = counter_page(&mut st, &mut view, PageKind::Counter(7), Some(wid_n("counter.go", 1)));
        assert_eq!(view.counter, 0, "nada que pulsar");
        assert!(texts.iter().any(|t| t == "Café"), "{texts:?}");
        // Sin objetivo: ni porcentaje ni "de".
        st.settings.counters[0].goal = 0;
        let (texts, _) = counter_page(&mut st, &mut view, PageKind::Counter(7), None);
        assert!(
            texts.iter().any(|t| t == "hoy") && !texts.iter().any(|t| t.contains('%')),
            "{texts:?}"
        );
        // La de uno borrado no pinta nada ni cae.
        assert!(counter_page(&mut st, &mut view, PageKind::Counter(9), None).0.is_empty());
    }

    #[test]
    fn the_reminder_of_a_counter_says_its_text_and_counts() {
        let mut st = coffee(false);
        let peek = |st: &mut AppState, click| {
            let input = Input {
                clicked: Some((click, crate::ui::MouseButton::Left)),
                ..Default::default()
            };
            let r = Rect::new(0.0, 0.0, 310.0, 60.0);
            let (drawn, g) = paint_with(310, 60, input, |ui| crate::activities::draw_counter_peek(ui, st, r, 7));
            dump(&g, &format!("counter-peek-{}", st.settings.counters[0].remind.text.len()));
            assert!(drawn.iter().all(|d| !d.cut), "{drawn:?}");
            let texts: Vec<String> = drawn.into_iter().map(|d| d.text).collect();
            (texts, std::mem::take(&mut st.cmds))
        };
        let (texts, cmds) = peek(&mut st, wid_n("peek.drink", 7));
        assert_eq!(texts, ["Café", "2 de 4 tazas hoy", "+1"]);
        assert_eq!(cmds, [Command::Count(7, 1)]);
        st.settings.counters[0].remind.text = "Levántese de la silla y estire las piernas ya".into();
        let (texts, _) = peek(&mut st, wid_n("peek.drink", 7));
        assert_eq!(texts.len(), 2, "el texto largo ocupa las dos líneas: {texts:?}");
    }
}
