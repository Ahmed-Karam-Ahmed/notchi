use super::*;
use crate::glass_prefs::GlassMode;
use crate::look::{CLASSIC, LIGHT, SMOKE};
use crate::settings::{SCALE_MAX, SCALE_MIN};
use crate::settings_theme;

// Escritos a mano desde el formato documentado: ninguno sale de un Rusty Files
// de verdad (spec, 1.3).
const DARK_GLASS: &[u8] = include_bytes!("../tests/look/dark-glass.json");
const LIGHT_MICA: &[u8] = include_bytes!("../tests/look/light-mica.json");
const BLACK: &[u8] = include_bytes!("../tests/look/black.json");
const THEME_FOLDER: &[u8] = include_bytes!("../tests/look/theme-folder.json");
const ACRYLIC_125: &[u8] = include_bytes!("../tests/look/acrylic-125.json");
const FUTURE_FIELD: &[u8] = include_bytes!("../tests/look/future-field.json");
const VERSION_2: &[u8] = include_bytes!("../tests/look/version-2.json");
/// El que escribió la 1.3.4 en el PC del propietario (A193), tal cual.
const RUSTY_134: &[u8] = include_bytes!("../tests/look/rusty-1.3.4.json");
const BROKEN: &[u8] = include_bytes!("../tests/look/broken.json");

const GOOD: [(&str, &[u8]); 6] = [
    ("dark-glass", DARK_GLASS),
    ("light-mica", LIGHT_MICA),
    ("black", BLACK),
    ("theme-folder", THEME_FOLDER),
    ("acrylic-125", ACRYLIC_125),
    ("future-field", FUTURE_FIELD),
];

fn look(bytes: &[u8]) -> RustyLook {
    RustyLook::parse(bytes).unwrap()
}

/// `dark-glass.json` con un campo cambiado (`None` lo quita).
fn with(key: &str, value: Option<serde_json::Value>) -> Vec<u8> {
    let mut v: serde_json::Value = serde_json::from_slice(DARK_GLASS).unwrap();
    let (o, key) = match key.strip_prefix("colors.") {
        Some(k) => (v["colors"].as_object_mut().unwrap(), k),
        None => (v.as_object_mut().unwrap(), key),
    };
    match value {
        Some(x) => o.insert(key.to_string(), x),
        None => o.remove(key),
    };
    serde_json::to_vec(&v).unwrap()
}

fn following() -> Settings {
    Settings {
        follow_rusty_skin: true,
        ..Settings::default()
    }
}

fn painted(l: &RustyLook) -> Painted {
    resolve(&following(), Parts::default(), None, Some(l))
}

fn near(a: Color, b: Color) -> bool {
    [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
        .iter()
        .all(|(x, y)| (x - y).abs() < 0.004)
}

// ------------------------------------------------------------------ leer

#[test]
fn the_dark_glass_example_reads_whole() {
    let l = look(DARK_GLASS);
    assert_eq!(l.theme, Theme::Dark);
    assert_eq!(l.language.as_deref(), Some("es-ES"));
    assert_eq!(l.accent, Color::hex(0x60CDFF));
    assert_eq!(l.font.as_deref(), Some("Segoe UI Variable"));
    assert_eq!(l.text_percent, 100);
    assert_eq!(l.material, Material::Glass);
    assert_eq!(
        l.glass,
        HyperGlass {
            frost: Some(80),
            tint: Some(30),
            refraction: Some(67),
            saturation: Some(62),
        }
    );
    assert_eq!(l.surface, Some(45));
    // `#RRGGBBAA`: el alfa va al final.
    assert_eq!(l.colors.window, Color::hex(0x202020).with_alpha(0x73 as f32 / 255.0));
    assert_eq!(l.colors.text, Color::hex(0xFFFFFF));
    assert_eq!(l.colors.text_secondary, Color::white(0xC5 as f32 / 255.0));
    assert_eq!(l.colors.danger, Color::hex(0xFF99A4));
}

#[test]
fn every_example_gives_its_theme_material_font_and_size() {
    let of = |b| {
        let l = look(b);
        (l.theme, l.material, l.font.unwrap(), l.text_percent, l.language.unwrap())
    };
    let row = |t, m, f: &str, p, l: &str| (t, m, f.to_string(), p, l.to_string());
    assert_eq!(of(LIGHT_MICA), row(Theme::Light, Material::Mica, "Segoe UI", 100, "de"));
    assert_eq!(of(BLACK), row(Theme::Black, Material::Solid, "Segoe UI Variable", 93, "en"));
    assert_eq!(of(THEME_FOLDER), row(Theme::Dark, Material::MicaAlt, "Bahnschrift", 87, "tr"));
    assert_eq!(of(ACRYLIC_125), row(Theme::Light, Material::Acrylic, "Verdana", 125, "pt-BR"));
    assert_eq!(look(LIGHT_MICA).glass, HyperGlass::default(), "`glass` en `null`");
}

#[test]
fn a_bom_does_not_matter() {
    let mut b = b"\xEF\xBB\xBF".to_vec();
    b.extend_from_slice(DARK_GLASS);
    assert_eq!(RustyLook::parse(&b), RustyLook::parse(DARK_GLASS));
}

#[test]
fn a_new_field_is_ignored_and_a_new_version_is_not_applied() {
    assert_eq!(look(FUTURE_FIELD).text_percent, 112);
    assert_eq!(RustyLook::parse(VERSION_2), Err(Unread::Version(2)));
    // Una versión que no se entiende tampoco se aplica; si falta, es la 1.
    for v in [
        serde_json::json!("1"),
        serde_json::json!(0),
        serde_json::json!(-1),
        serde_json::json!(null),
    ] {
        assert_eq!(RustyLook::parse(&with("version", Some(v.clone()))), Err(Unread::Version(0)), "{v}");
    }
    assert_eq!(RustyLook::parse(&with("version", None)), RustyLook::parse(DARK_GLASS));
}

#[test]
fn half_written_or_foreign_files_are_not_a_look() {
    assert_eq!(RustyLook::parse(BROKEN), Err(Unread::NotLook));
    // Cortado en cualquier byte: nunca un aspecto a medias, nunca pánico.
    let whole = DARK_GLASS.trim_ascii_end();
    for n in 0..whole.len() {
        assert_eq!(RustyLook::parse(&whole[..n]), Err(Unread::NotLook), "cortado en {n}");
    }
    let deep = "[".repeat(50_000);
    for b in [
        &b""[..],
        b"{}",
        b"[]",
        b"null",
        b"3",
        b"{\"name\":\"otro\"}",
        b"\xC3\x28",
        b"\x00\x00",
        b"\xFF\xFE\x7B",
        deep.as_bytes(),
    ] {
        assert_eq!(RustyLook::parse(b), Err(Unread::NotLook));
    }
}

#[test]
fn more_than_64_kib_is_not_read() {
    let mut b = DARK_GLASS.to_vec();
    b.resize(LOOK_MAX, b' ');
    assert!(RustyLook::parse(&b).is_ok(), "justo en el tope");
    assert_eq!(RustyLook::read(&b[..]), RustyLook::parse(DARK_GLASS));
    b.push(b' ');
    assert_eq!(RustyLook::parse(&b), Err(Unread::TooBig));
    // Uno sin fin no se lee hasta el final.
    assert_eq!(RustyLook::read(std::io::repeat(b' ')), Err(Unread::TooBig));
}

#[test]
fn a_bad_field_does_not_spoil_the_others() {
    use serde_json::json;
    let good = look(DARK_GLASS);
    let junk = [
        json!(null),
        json!(true),
        json!(-3.5),
        json!([1]),
        json!({"a": 1}),
        json!(""),
        json!("¿qué?"),
    ];
    let keys = ["theme", "language", "accent", "font", "text_percent", "material", "glass", "colors"];
    for key in keys {
        for v in junk.iter().cloned().map(Some).chain([None]) {
            let l = look(&with(key, v.clone()));
            let why = format!("{key} = {v:?}");
            // Oscuro también sin `theme`: lo dice su texto claro.
            assert_eq!(l.theme, Theme::Dark, "{why}");
            assert_eq!(l.accent, good.accent, "{why}: queda el de `colors`, el del archivo o el de Fluent");
            if key != "language" {
                assert_eq!(l.language, good.language, "{why}");
            }
            if key != "font" {
                assert_eq!(l.font, good.font, "{why}");
            }
            if key != "text_percent" {
                assert_eq!(l.text_percent, good.text_percent, "{why}");
            }
            if key != "material" {
                assert_eq!(l.material, good.material, "{why}");
            }
            if key != "glass" {
                assert_eq!(l.glass, good.glass, "{why}");
            }
            if key != "colors" {
                assert_eq!(l.colors, good.colors, "{why}");
            }
        }
    }
    // Y lo que queda en su lugar.
    assert_eq!(look(&with("language", Some(json!("system")))).language, None);
    assert_eq!(look(&with("language", Some(json!("../../x")))).language, None);
    assert_eq!(look(&with("font", Some(json!("")))).font, None);
    assert_eq!(look(&with("text_percent", Some(json!("125")))).text_percent, 100);
    assert_eq!(look(&with("material", Some(json!("plasma")))).material, Material::Solid);
    assert_eq!(look(&with("glass", Some(json!(7)))).glass, HyperGlass::default());
    assert_eq!(look(&with("colors", None)).colors.window, settings_theme::DARK.window);
}

#[test]
fn a_file_without_a_theme_goes_by_its_text() {
    let mut v: serde_json::Value = serde_json::from_slice(LIGHT_MICA).unwrap();
    v["theme"] = "sepia".into();
    assert_eq!(look(&serde_json::to_vec(&v).unwrap()).theme, Theme::Light);
    assert_eq!(look(br##"{"accent":"#FF0000"}"##).theme, Theme::Dark, "sin nada, oscuro");
}

#[test]
fn colours_that_are_not_colours_keep_the_themes() {
    use serde_json::json;
    for bad in [
        json!("rojo"),
        json!("#12345"),
        json!("#GGGGGG"),
        json!("#ñandú"),
        json!(0xFF0000),
        json!(null),
        json!("#1234567890"),
    ] {
        let l = look(&with("colors.card", Some(bad.clone())));
        assert_eq!(l.colors.card, settings_theme::DARK.card, "{bad}");
        assert_eq!(l.colors.danger, Color::hex(0xFF99A4), "{bad}");
        // El énfasis de arriba manda; si no vale, el de `colors`.
        let l = look(&with("accent", Some(bad.clone())));
        assert_eq!(l.accent, Color::hex(0x60CDFF), "{bad}");
    }
    let l = look(&with("accent", Some(json!("#11223380"))));
    assert_eq!((l.accent, l.colors.accent), (Color::hex(0x112233), Color::hex(0x112233)), "opaco");
}

#[test]
fn sizes_and_fonts_stay_in_bounds() {
    use serde_json::json;
    let pct = |v| look(&with("text_percent", Some(v))).text_percent;
    assert_eq!(pct(json!(0)), 87);
    assert_eq!(pct(json!(-50)), 87);
    assert_eq!(pct(json!(9999)), 125);
    assert_eq!(pct(json!(1e300)), 125);
    assert_eq!(pct(json!(112.0)), 112);
    assert_eq!(pct(json!(110)), 110, "uno intermedio vale");
    let font = |v: String| look(&with("font", Some(json!(v)))).font;
    assert_eq!(font("  Cascadia Code ".into()).as_deref(), Some("Cascadia Code"));
    assert_eq!(font("ñ".repeat(FONT_MAX)), Some("ñ".repeat(FONT_MAX)));
    assert_eq!(font("a".repeat(FONT_MAX + 1)), None, "cortada sería otra letra");
    assert_eq!(font("Segoe\u{0}UI".into()), None);
    let g = look(&with("glass", Some(json!({"frost": 900, "tint": -4, "refraction": "x"})))).glass;
    assert_eq!((g.frost, g.tint, g.refraction, g.saturation), (Some(100), Some(0), None, None));
}

#[test]
fn black_is_always_solid() {
    let mut v: serde_json::Value = serde_json::from_slice(BLACK).unwrap();
    v["material"] = "glass".into();
    assert_eq!(look(&serde_json::to_vec(&v).unwrap()).material, Material::Solid);
}

/// Con un `look.json` de verdad (A193): lo que dice el formato documentado,
/// campo a campo, sin la tolerancia de `parse`. Solo lee. Se lanza a mano:
/// `cargo test -p notchi-core --lib a_real_look_json -- --ignored`.
#[test]
#[ignore = "necesita un Rusty Files que escriba look.json (RUSTYFILES_LOOK o %LOCALAPPDATA%)"]
fn a_real_look_json_is_as_documented() {
    let path = std::env::var_os("RUSTYFILES_LOOK").map(PathBuf::from).unwrap_or_else(|| {
        let base = std::env::var_os("LOCALAPPDATA").expect("sin LOCALAPPDATA");
        Path::new(&base).join("rustyfiles-addons").join(LOOK_FILE)
    });
    let bytes = std::fs::read(&path).expect("no hay look.json");
    let l = RustyLook::parse(&bytes).expect("Notchi no lo entiende");
    let v: serde_json::Value = serde_json::from_slice(&bytes).expect("lleva BOM o no es JSON");
    let text = |k: &str| v[k].as_str().unwrap_or_else(|| panic!("{k} no es un texto"));
    assert_eq!(v["version"], 1);
    assert!(["light", "dark", "black"].contains(&text("theme")));
    assert!(["mica", "mica_alt", "acrylic", "solid", "glass"].contains(&text("material")));
    assert!([87, 93, 100, 112, 125].contains(&v["text_percent"].as_u64().unwrap()));
    assert!(l.language.is_some() && text("language") != "system");
    let glass = v["glass"].as_object();
    assert_eq!(glass.is_some(), text("material") == "glass");
    for k in ["frost", "tint", "refraction", "saturation", "surface"] {
        assert!(glass.is_none_or(|g| g[k].as_u64().is_some_and(|n| n <= 100)), "glass.{k}");
    }
    assert_eq!(v["accent"], v["colors"]["accent"]);
    let names = [
        "window",
        "sidebar",
        "content",
        "card",
        "text",
        "text_secondary",
        "text_tertiary",
        "border",
        "divider",
        "accent",
        "accent_text",
        "hover",
        "pressed",
        "selection",
        "danger",
    ];
    for k in names {
        let c = v["colors"][k].as_str().unwrap_or_else(|| panic!("falta colors.{k}"));
        assert!(
            c.starts_with('#') && matches!(c.len(), 7 | 9) && parse_color(c).is_some(),
            "colors.{k} = {c}"
        );
    }
    assert!(!painted(&l).ink_replaced, "el texto de Rusty Files se lee sobre su fondo");
}

// ----------------------------------------------------------------- dónde

fn addon(root: &str) -> Layout {
    Layout::Addon {
        root: PathBuf::from(root),
        version: "0.3.0".into(),
    }
}

fn path(layout: &Layout, var: Option<&str>) -> Option<PathBuf> {
    look_path(layout, var.map(std::ffi::OsStr::new), |drive| !drive.eq_ignore_ascii_case(&'Z'))
}

const ROOT: &str = r"C:\u\AppData\Local\rustyfiles-addons\notchi";
const HERE: &str = r"C:\u\AppData\Local\rustyfiles-addons\look.json";

#[test]
fn the_variable_says_where_the_file_is() {
    for var in [
        r"D:\Rusty Files\data\addons\look.json",
        r"d:/rusty/addons/look.json",
        r"C:\ñ\LOOK.JSON",
        r"\\?\C:\u\look.json",
    ] {
        assert_eq!(path(&addon(ROOT), Some(var)), Some(PathBuf::from(var)), "{var}");
    }
}

#[test]
fn without_the_variable_it_is_next_to_the_addons_folder() {
    assert_eq!(path(&addon(ROOT), None), Some(PathBuf::from(HERE)));
    let portable = path(&addon(r"E:\Rusty\data\addons\notchi"), None);
    assert_eq!(portable, Some(PathBuf::from(r"E:\Rusty\data\addons\look.json")));
    // El lanzador, que es quien arranca con Windows, igual.
    let launcher = Layout::Launcher {
        root: PathBuf::from(ROOT),
        target: None,
    };
    assert_eq!(path(&launcher, None), Some(PathBuf::from(HERE)));
}

#[test]
fn a_variable_that_is_not_a_local_look_json_does_not_count() {
    for var in [
        "",
        "look.json",
        r"addons\look.json",
        r"\addons\look.json",
        "C:look.json",
        r"\\servidor\x\look.json",
        "//servidor/x/look.json",
        r"\/servidor\x\look.json",
        r"\\?\UNC\servidor\x\look.json",
        r"\\.\C:\x\look.json",
        r"\??\C:\x\look.json",
        r"C:\x\otro.json",
        r"C:\x\look.json\",
        r"C:\x\look.json:otro",
        r"C:\x\mylook.json",
        "https://x/look.json",
    ] {
        assert_eq!(path(&addon(ROOT), Some(var)), Some(PathBuf::from(HERE)), "{var:?}");
    }
}

#[test]
fn a_network_drive_with_a_letter_is_a_network_folder() {
    // `Z:` es de otro equipo en estos tests: leerla pararía la interfaz.
    for var in [r"Z:\rusty\look.json", "z:/rusty/look.json", r"\\?\Z:\rusty\look.json"] {
        assert_eq!(path(&addon(ROOT), Some(var)), Some(PathBuf::from(HERE)), "{var}");
        assert_eq!(path(&addon(r"Z:\Rusty\data\addons\notchi"), Some(var)), None, "{var}");
    }
}

#[test]
fn a_network_folder_is_never_opened_and_standalone_has_no_look() {
    assert_eq!(path(&addon(r"\\servidor\perfil\rustyfiles-addons\notchi"), None), None);
    assert_eq!(path(&addon("notchi"), None), None);
    assert_eq!(path(&Layout::Standalone, None), None);
    assert_eq!(path(&Layout::Standalone, Some(HERE)), None, "aunque herede la variable");
}

// ------------------------------------------------------------- qué se pinta

#[test]
fn following_paints_what_rusty_files_says() {
    let p = painted(&look(LIGHT_MICA));
    assert!(p.followed && p.dark == Some(false));
    assert_eq!((p.style, p.material, p.glass), (Style::Light, Material::Mica, None));
    assert_eq!(p.font.as_deref(), Some("Segoe UI"));
    assert_eq!((p.scale, p.zoom), (1.0, 1.0));
    assert_eq!(p.skin.accents.blue, Some(Color::hex(0x005FB8)));
    assert_eq!(p.skin.accents.on_blue, Some(Color::hex(0xFFFFFF)));
    assert_eq!(p.skin.accents.red, Some(Color::hex(0xC42B1C)));
    // La forma del notch y los acentos de las páginas son los de Notchi.
    assert_eq!((p.skin.corners, p.skin.shoulders), (1.0, SkinParams::of(Style::Light).shoulders));
    assert_eq!((p.skin.accents.focus, p.skin.accents.water), (None, None));
}

#[test]
fn each_material_picks_a_style_of_notchis_own_engine() {
    let of = |b| {
        let p = painted(&look(b));
        (p.style, p.glass.map(|g| g.mode))
    };
    assert_eq!(of(DARK_GLASS), (Style::Liquid, Some(GlassMode::Dark)));
    assert_eq!(of(ACRYLIC_125), (Style::Frost, Some(GlassMode::Light)));
    assert_eq!(of(LIGHT_MICA), (Style::Light, None));
    assert_eq!(of(THEME_FOLDER), (Style::Classic, None));
    assert_eq!(of(BLACK), (Style::Classic, None));
    // El cristal, con los valores de Rusty Files por el mismo camino de D157.
    let l = look(DARK_GLASS);
    assert_eq!(painted(&l).glass, Some(crate::rusty_skin::glass_for(Style::Liquid, true, l.glass)));
}

#[test]
fn not_following_is_notchi_as_it_was() {
    let mut s = Settings {
        style: Style::Frost,
        scale: 1.3,
        ..Settings::default()
    };
    s.skin.accent = "windows".into();
    s.skin.ink = "#FFEEDD".into();
    s.frost_glass.blur = 2.0;
    let l = look(ACRYLIC_125);
    for (follow, look) in [(false, Some(&l)), (false, None), (true, None)] {
        s.follow_rusty_skin = follow;
        let p = resolve(&s, Parts::default(), Some(0x123456), look);
        assert!(!p.followed);
        assert_eq!((p.style, p.glass, p.scale, p.zoom), (Style::Frost, Some(s.frost_glass), 1.3, 1.0));
        assert_eq!(p.skin, s.skin.params(Style::Frost, Some(0x123456)));
        assert_eq!(
            (p.font, p.skin.accents.on_blue, p.skin.accents.red, p.windows),
            (None, None, None, None)
        );
        assert_eq!(p.material, Material::Solid);
        // El lado de las ventanas se sigue siempre (D149).
        assert_eq!(p.dark, look.map(|_| false));
    }
}

#[test]
fn the_users_settings_are_never_touched() {
    let mut s = following();
    s.style = Style::Liquid;
    s.skin.ground = "#112233".into();
    let before = serde_json::to_string(&s).unwrap();
    for (name, b) in GOOD {
        let p = resolve(&s, Parts::default(), None, Some(&look(b)));
        assert!(p.followed, "{name}");
        assert_eq!(serde_json::to_string(&s).unwrap(), before, "{name}");
    }
    // Dejar de seguir devuelve lo de antes tal cual.
    s.follow_rusty_skin = false;
    let p = resolve(&s, Parts::default(), None, Some(&look(BLACK)));
    assert_eq!((p.style, p.skin), (Style::Liquid, s.skin.params(Style::Liquid, None)));
}

#[test]
fn each_part_goes_back_to_notchi_on_its_own() {
    let l = look(ACRYLIC_125);
    let mut s = following();
    s.skin.accent = "#FF8800".into();
    let all = resolve(&s, Parts::default(), None, Some(&l));
    let off = |parts| resolve(&s, parts, None, Some(&l));
    let on = Parts::default();

    let p = off(Parts { accent: false, ..on });
    assert_eq!(p.skin.accents.blue, Some(Color::hex(0xFF8800)), "el que eligió el usuario");
    assert_eq!(p.skin.accents.on_blue, None);
    let w = p.windows.unwrap();
    let base = settings_theme::LIGHT;
    assert_eq!((w.selected, w.on, w.accent_text), (base.selected, base.on, base.accent_text));
    assert_eq!((p.skin.look, p.font.clone(), p.scale), (all.skin.look, all.font.clone(), all.scale));

    let p = off(Parts { font: false, ..on });
    assert_eq!(p, Painted { font: None, ..all.clone() });

    let p = off(Parts { text_size: false, ..on });
    assert_eq!(p, Painted { zoom: 1.0, ..all.clone() });
}

#[test]
fn the_text_size_grows_the_windows_and_never_the_notch() {
    // D523: el notch mide lo que diga "Tamaño del notch", con o sin esa parte.
    for (own, b, zoom) in [
        (1.0, ACRYLIC_125, 1.25),
        (1.2, ACRYLIC_125, 1.25),
        (SCALE_MAX, ACRYLIC_125, 1.25),
        (SCALE_MIN, THEME_FOLDER, 0.87),
        (1.0, DARK_GLASS, 1.0),
    ] {
        let s = Settings { scale: own, ..following() };
        for (text_size, zoom) in [(true, zoom), (false, 1.0)] {
            let parts = Parts {
                text_size,
                ..Parts::default()
            };
            let p = resolve(&s, parts, None, Some(&look(b)));
            assert_eq!((p.scale, p.zoom), (own, zoom));
            // La letra sí llega a los dos.
            assert_eq!(p.font, look(b).font);
        }
    }
}

// --------------------------------------------------------------- colores

#[test]
fn translucent_colours_are_flattened_on_the_themes_base() {
    let p = painted(&look(LIGHT_MICA));
    let w = p.windows.unwrap();
    // Una ventana transparente deja la base del tema.
    assert!(near(w.window, Color::hex(0xF3F3F3)), "{:?}", w.window);
    // Blanco al 70 % sobre #F3F3F3.
    assert!(near(w.card, Color::hex(0xFBFBFB)), "{:?}", w.card);
    assert_eq!((w.window.a, w.sidebar.a, w.card.a, w.segment.a), (1.0, 1.0, 1.0, 1.0));
    assert_eq!(p.skin.look.ground, w.window);
    assert_eq!(p.skin.look.ink.a, 1.0);
    assert!(p.skin.look.light);
}

#[test]
fn a_theme_with_its_own_colours_reaches_the_notch_and_the_windows() {
    let p = painted(&look(THEME_FOLDER));
    assert_eq!(p.skin.look.ground, Color::hex(0x2E3440));
    assert_eq!(p.skin.look.ink, Color::hex(0xECEFF4));
    assert!(!p.skin.look.light && !p.ink_replaced);
    let w = p.windows.unwrap();
    assert_eq!(
        (w.window, w.sidebar, w.card),
        (Color::hex(0x2E3440), Color::hex(0x292E39), Color::hex(0x3B4252))
    );
    assert_eq!((w.text, w.segment), (Color::hex(0xECEFF4), w.card));
    assert_eq!((w.border, w.separator), (Color::hex(0x4C566A), Color::hex(0x434C5E)));
    assert_eq!(
        (w.selected, w.on, w.accent_text),
        (Color::hex(0x88C0D0), Color::hex(0x88C0D0), Color::hex(0x2E3440))
    );
    assert_eq!(w.off, w.text2);
}

#[test]
fn black_is_pure_black() {
    let mut v: serde_json::Value = serde_json::from_slice(BLACK).unwrap();
    v["colors"]["window"] = "#101010".into();
    let p = painted(&look(&serde_json::to_vec(&v).unwrap()));
    assert_eq!(p.skin.look.ground, CLASSIC.ground);
    assert_eq!(p.dark, Some(true));
}

#[test]
fn with_glass_the_ground_is_smoked_in_rusty_files_colours() {
    // Es lo que se pinta si el cristal no puede ir (D386).
    let g = painted(&look(DARK_GLASS)).skin.look.ground;
    assert!(near(g, Color::hex(0x202020).with_alpha(SMOKE.ground.a)), "{g:?}");
    let g = painted(&look(ACRYLIC_125)).skin.look.ground;
    assert!(near(g, Color::hex(0xF3F3F3).with_alpha(LIGHT.ground.a)), "{g:?}");
}

#[test]
fn the_border_is_painted_as_it_comes() {
    // Un negro o un blanco pasarían por la paleta del clásico y saldrían del
    // color del fondo o de la tinta.
    for (name, b) in GOOD {
        let (l, p) = (look(b), painted(&look(b)));
        let c = p.skin.look.paint(p.skin.look.border);
        assert!(near(c, l.colors.border), "{name}: {c:?}");
    }
}

#[test]
fn secondary_text_is_as_dim_as_theirs() {
    // Blanco al 77 % (`C5`) sobre #202020.
    let p = painted(&look(FUTURE_FIELD));
    let c = p.skin.look.paint_text(palette::TEXT_DIM);
    assert!((c.a - 0xC5 as f32 / 255.0).abs() < 0.01, "{c:?}");
}

/// La tinta a 4,5:1 y lo secundario a 3:1, con negro y con blanco detrás.
fn notch_reads(look: &Look) -> bool {
    [Color::black(1.0), Color::white(1.0)].into_iter().all(|behind| {
        let bg = Color::lerp(behind, look.ground.with_alpha(1.0), look.ground.a).with_alpha(1.0);
        contrast(look.ink, bg) >= 4.5 && contrast(look.paint_text(palette::TEXT_DIM), bg) >= 3.0
    })
}

#[test]
fn everything_reads_in_every_example() {
    for (name, b) in GOOD {
        let p = painted(&look(b));
        assert!(!p.ink_replaced, "{name}");
        assert!(notch_reads(&p.skin.look), "{name}: el notch");
        let w = p.windows.unwrap();
        assert!(
            contrast(w.text, w.window) >= 4.5 && contrast(w.text, w.card) >= 4.5,
            "{name}: el texto"
        );
        assert!(contrast(w.text2, w.card) >= 3.0, "{name}: lo secundario");
        assert!(contrast(w.accent_text, w.on) >= 4.5, "{name}: sobre el énfasis");
        assert!(
            worst(p.skin.accents.blue.unwrap(), p.skin.look.ground) >= 3.0_f32.min(worst(palette::BLUE, p.skin.look.ground)),
            "{name}: el énfasis, que en el notch también es texto"
        );
        assert!(
            contrast(p.skin.accents.on_blue.unwrap(), p.skin.accents.blue.unwrap()) >= 4.5,
            "{name}: el notch, sobre el énfasis"
        );
    }
}

#[test]
fn an_unreadable_theme_never_reaches_the_screen() {
    use serde_json::json;
    // La tinta, del color del fondo: vuelve la del estilo.
    let l = look(&with("colors.text", Some(json!("#252525"))));
    let p = painted(&l);
    assert!(p.ink_replaced);
    assert_eq!(p.skin.look.ink, SMOKE.ink);
    assert!(
        near(p.skin.look.ground.with_alpha(1.0), Color::hex(0x202020)),
        "el fondo se conserva"
    );
    assert_eq!(p.windows.unwrap().text, settings_theme::DARK.text);
    // Cualquier fondo, tinta y énfasis, con cada tema y material: se lee.
    let tones = [
        "#000000",
        "#202020",
        "#777777",
        "#FF8800",
        "#F3F3F3",
        "#FFFFFF",
        "#FFFFFF00",
        "#00000080",
    ];
    for theme in ["light", "dark", "black"] {
        for material in ["solid", "acrylic", "glass"] {
            for (i, window) in tones.iter().enumerate() {
                for text in tones {
                    let other = tones[(i + 3) % tones.len()];
                    let v = json!({
                        "theme": theme, "material": material, "accent": other,
                        "colors": {"window": window, "sidebar": other, "card": other, "text": text,
                                   "text_secondary": text, "accent_text": text}
                    });
                    let p = painted(&look(v.to_string().as_bytes()));
                    assert!(notch_reads(&p.skin.look), "{v}: {:?}", p.skin.look);
                    let w = p.windows.unwrap();
                    for bg in [w.window, w.sidebar, w.card] {
                        assert!(contrast(w.text, bg) >= 4.5, "{v}: {w:?}");
                        assert!(contrast(w.text2, bg) >= 3.0, "{v}: {w:?}");
                    }
                    assert!(contrast(w.accent_text, w.on) >= 4.5, "{v}");
                }
            }
        }
    }
}

#[test]
fn a_danger_colour_that_does_not_show_stays_notchis() {
    assert_eq!(
        painted(&look(&with("colors.danger", Some("#301010".into())))).skin.accents.red,
        None
    );
}

#[test]
fn an_accent_that_does_not_show_stays_notchis_in_the_notch() {
    // En el notch el énfasis es también texto e iconos.
    let p = painted(&look(&with("accent", Some("#252525".into()))));
    assert_eq!((p.skin.accents.blue, p.skin.accents.on_blue), (None, None));
    // En las ventanas es un relleno, y lo de encima se lee.
    assert_eq!(p.windows.unwrap().selected, Color::hex(0x252525));
    // Los dos de `tools/verify.py --only-look`, sobre este cristal oscuro: el
    // primero no se lee y el segundo sí.
    for (accent, seen) in [("#C239B3", None), ("#FFB900", Some(Color::hex(0xFFB900)))] {
        let p = painted(&look(&with("accent", Some(accent.into()))));
        assert_eq!(p.skin.accents.blue, seen, "{accent}");
    }
    // Sobre un fondo claro, el que no llega es otro.
    let mut v: serde_json::Value = serde_json::from_slice(LIGHT_MICA).unwrap();
    v["accent"] = "#FFF100".into();
    let p = painted(&look(&serde_json::to_vec(&v).unwrap()));
    assert_eq!((p.skin.accents.blue, p.skin.accents.on_blue), (None, None));
}

// --------------------------------------------------------------- material (R5)

/// Un `look.json` con lo que escribe Rusty Files de serie: el color de la
/// ventana traslúcido, sea cual sea el material.
fn stock_look(theme: &str, material: &str, surface: Option<u8>) -> RustyLook {
    let light = theme == "light";
    let v = serde_json::json!({
        "version": 1, "theme": theme, "material": material, "accent": if light { "#005FB8" } else { "#60CDFF" },
        "glass": {"frost": 52, "tint": 50, "refraction": 67, "saturation": 62, "surface": surface},
        "colors": {
            "window": if light { "#F3F3F34D" } else { "#20202066" },
            "card": if light { "#FBFBFB" } else { "#2C2C2C" },
            "text": if light { "#1B1B1B" } else { "#FFFFFF" },
            "text_secondary": if light { "#5F5F5F" } else { "#C5C5C5" },
        }
    });
    look(v.to_string().as_bytes())
}

fn without_material() -> Parts {
    Parts {
        material: false,
        ..Parts::default()
    }
}

#[test]
fn an_acrylic_look_lays_its_window_colour_over_our_frosted_glass() {
    for (theme, tone, a) in [("dark", 0x202020, 0x66), ("light", 0xF3F3F3, 0x4D)] {
        let p = painted(&stock_look(theme, "acrylic", None));
        assert_eq!(p.style, Style::Frost, "{theme}");
        let veil = p.veil.expect(theme);
        assert!(near(veil, Color::hex(tone).with_alpha(a as f32 / 255.0)), "{theme}: {veil:?}");
        assert!(p.veil == p.frame_veil(theme == "light"), "{theme}");
        // Un cristal congelado del otro lado no se vela: no sería ni uno ni otro.
        assert_eq!(p.frame_veil(theme != "light"), None, "{theme}");
    }
}

#[test]
fn the_wash_of_hyperglass_goes_with_its_surface() {
    let veil = |theme, surface| painted(&stock_look(theme, "glass", surface)).veil;
    for theme in ["dark", "light"] {
        assert_eq!(veil(theme, Some(0)), None, "{theme}: sin baño no hay nada que pintar");
        let a = |n| veil(theme, Some(n)).unwrap().a;
        assert!(a(10) < a(50) && a(50) < a(100) && a(100) < 0.5, "{theme}");
        assert_eq!(veil(theme, None), veil(theme, Some(50)), "sin el campo, el de serie");
    }
    let c = veil("dark", Some(50)).unwrap();
    assert!(near(c.with_alpha(1.0), Color::hex(0x202020)));
}

#[test]
fn without_glass_there_is_no_veil() {
    for m in ["solid", "mica", "mica_alt", "holographic"] {
        for theme in ["dark", "light"] {
            let p = painted(&stock_look(theme, m, None));
            assert_eq!((p.veil, p.frame_veil(true), p.frame_veil(false)), (None, None, None), "{theme} {m}");
            assert!(p.glass.is_none() && p.skin.look.ground.a == 1.0, "{theme} {m}");
        }
    }
    assert_eq!(painted(&look(BLACK)).veil, None);
}

#[test]
fn an_acrylic_window_a_theme_paints_opaque_costs_no_glass() {
    // Un tema de carpeta con su fondo opaco: en Rusty Files no se ve lo de
    // detrás, y aquí tampoco se copia la pantalla para taparla.
    let mut l = stock_look("dark", "acrylic", None);
    l.colors.window = Color::hex(0x2E3440);
    let p = painted(&l);
    assert_eq!((p.style, p.glass, p.veil), (Style::Classic, None, None));
    assert_eq!(p.skin.look.ground, Color::hex(0x2E3440));
    // HyperGlass no usa ese alfa, sino su baño.
    l.material = Material::Glass;
    assert!(painted(&l).style == Style::Liquid && painted(&l).veil.unwrap().a < 0.5);
}

#[test]
fn the_worst_glass_is_the_one_our_engine_allows() {
    // El motor tiñe hasta que la tinta de siempre llega a este contraste.
    let target = crate::glass::TEXT_CONTRAST;
    for (light, ink) in [(false, SMOKE.ink), (true, LIGHT.ink)] {
        let worst = glass_extremes(light).map(|g| contrast(ink, g)).into_iter().fold(f32::MAX, f32::min);
        assert!((worst - target).abs() < 0.12, "{light}: {worst}");
    }
}

/// Lo más claro y lo más oscuro que deja detrás de la tinta un cristal de
/// Notchi, con el velo encima.
fn glass_grounds(p: &Painted) -> [Color; 2] {
    glass_extremes(p.skin.look.light).map(|g| p.veil.map_or(g, |v| flat(v, g)))
}

#[test]
fn the_ink_reads_over_the_worst_glass_with_its_veil() {
    use serde_json::json;
    for theme in ["dark", "light"] {
        for m in ["acrylic", "glass"] {
            let p = painted(&stock_look(theme, m, Some(50)));
            assert!(!p.ink_replaced && p.veil.is_some(), "{theme} {m}: lo de serie se conserva");
            for window in ["#00000080", "#FFFFFF80", "#777777B0", "#FF880066", "#F3F3F3E0", "#2020209A"] {
                for text in ["#FFFFFF", "#000000", "#BBBBBB", "#777777", "#FF8800"] {
                    let v = json!({"theme": theme, "material": m, "glass": {"surface": 100},
                                   "colors": {"window": window, "text": text, "text_secondary": text}});
                    let p = painted(&look(v.to_string().as_bytes()));
                    if !p.style.is_glass() {
                        continue;
                    }
                    for g in glass_grounds(&p) {
                        let (ink, dim) = (p.skin.look.ink, p.skin.look.paint_text(palette::TEXT_DIM));
                        assert!(contrast(ink, g) >= 4.5, "{v}: {ink:?} sobre {g:?}");
                        // Con la tinta de siempre, lo secundario queda como en
                        // un cristal de Notchi.
                        let min = if p.ink_replaced { 2.6 } else { 3.0 };
                        assert!(contrast(dim, g) >= min, "{v}: {dim:?} sobre {g:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn with_the_material_off_the_notch_is_the_users_whole() {
    let mut s = Settings {
        style: Style::Frost,
        follow_rusty_skin: true,
        rusty: without_material(),
        ..Settings::default()
    };
    s.frost_glass.blur = 2.0;
    s.skin.border = "#112233".into();
    s.skin.corners = 0.5;
    s.skin.focus = "#FF00FF".into();
    for (name, b) in GOOD {
        let l = look(b);
        let p = resolve(&s, s.rusty, None, Some(&l));
        let own = s.skin.params(Style::Frost, None);
        assert!(p.followed && !p.material_followed, "{name}");
        assert_eq!((p.style, p.glass), (Style::Frost, Some(s.frost_glass)), "{name}");
        assert_eq!(
            (p.skin.look, p.skin.corners, p.skin.shoulders),
            (own.look, own.corners, own.shoulders)
        );
        assert_eq!((p.veil, p.window_veil, p.ink_replaced), (None, None, false), "{name}");
        assert_eq!((p.skin.accents.focus, p.skin.accents.red), (own.accents.focus, None), "{name}");
        // El resto se sigue: la letra, el tamaño y los colores de las ventanas.
        let all = resolve(&s, Parts::default(), None, Some(&l));
        assert_eq!((&p.font, p.scale, p.windows), (&all.font, all.scale, all.windows), "{name}");
        // Las ventanas, sin material: opacas, como hasta ahora.
        assert_eq!(p.material, Material::Solid, "{name}");
        // Y la tinta de cada cristal, la de siempre.
        assert_eq!(p.frame_look(true, true), crate::look::GLASS_LIGHT, "{name}");
        assert_eq!(p.frame_look(false, true), own.look, "{name}");
    }
}

#[test]
fn the_accent_of_rusty_files_still_has_to_show_on_our_own_background() {
    let mut s = following();
    s.style = Style::Light;
    s.rusty.material = false;
    let l = look(&with("accent", Some("#FFF100".into())));
    assert_eq!(resolve(&s, s.rusty, None, Some(&l)).skin.accents.blue, None);
    s.style = Style::Classic;
    assert_eq!(resolve(&s, s.rusty, None, Some(&l)).skin.accents.blue, Some(Color::hex(0xFFF100)));
}

#[test]
fn with_every_part_off_nothing_of_rusty_files_is_left() {
    let none = Parts {
        material: false,
        accent: false,
        font: false,
        text_size: false,
    };
    assert!(!none.any(true));
    let s = following();
    let l = look(ACRYLIC_125);
    let own = Settings::default();
    assert_eq!(resolve(&s, none, None, Some(&l)), resolve(&own, none, None, Some(&l)));
    let mut old = s;
    old.rusty = none;
    assert_eq!(
        paint(&old, None, None, Some(&old_skin(true, "glass"))),
        resolve(&own, none, None, None)
    );
}

#[test]
fn an_older_rusty_files_gives_up_its_material_too() {
    let mut s = following();
    s.style = Style::Smoke;
    s.rusty.material = false;
    let k = old_skin(false, "glass");
    let p = paint(&s, None, None, Some(&k));
    assert!(p.followed && !p.material_followed && p.dark == Some(false));
    assert_eq!((p.style, p.glass), (Style::Smoke, None));
    assert_eq!(p.skin.look, SMOKE);
    assert_eq!(p.skin.accents.blue, Some(Color::hex(k.notch_accent)), "el énfasis tiene el suyo");
}

#[test]
fn windows_let_their_material_through_only_if_the_text_reads() {
    for theme in ["dark", "light"] {
        for m in ["mica", "mica_alt", "acrylic", "glass"] {
            let l = stock_look(theme, m, Some(50));
            let p = painted(&l);
            assert_eq!(p.material, l.material, "{theme} {m}");
            let veil = p.window_veil.unwrap_or_else(|| panic!("{theme} {m}"));
            assert_eq!(veil.with_alpha(1.0), l.colors.window.with_alpha(1.0), "{theme} {m}");
            // Solo el acrílico en claro necesita algo más de velo (D502).
            if (theme, m.starts_with("mica")) == ("light", false) {
                assert!(veil.a > l.colors.window.a && veil.a < l.colors.window.a + 0.15, "{m}: {}", veil.a);
            } else {
                assert_eq!(veil, l.colors.window, "{theme} {m}");
            }
            assert_eq!(p.windows.unwrap().window.a, 1.0, "si Windows no lo pinta, opaco");
        }
        assert_eq!(painted(&stock_look(theme, "solid", None)).window_veil, None, "{theme}");
    }
    // Un color opaco no deja ver nada: el material no se pide.
    assert_eq!(painted(&look(THEME_FOLDER)).window_veil, None);
    assert_eq!(painted(&look(BLACK)).window_veil, None);
    // Un texto que se lee sobre su color, pero no sobre lo que deja pasar.
    let mut l = stock_look("dark", "mica", None);
    (l.colors.text, l.colors.card) = (Color::hex(0x8A8A8A), Color::hex(0x202020));
    let p = painted(&l);
    assert_eq!(p.windows.unwrap().text, l.colors.text);
    assert_eq!(p.window_veil, None);
}

/// Lo que deja el acrílico de Windows con la ventana delante, sin velo, con
/// negro, blanco y amarillo detrás: medido en pantalla en la barra de título
/// (`test-reports/2026-12-25-rusty-look-real.md`).
const ACRYLIC_DARK: [u32; 3] = [0x363636, 0x929292, 0x989800];
const ACRYLIC_LIGHT: [u32; 3] = [0x878787, 0xE3E3E3, 0xF3F300];

#[test]
fn the_text_reads_over_whatever_windows_acrylic_lets_through() {
    let seen = |l: &RustyLook, name: &str| {
        let p = painted(l);
        let (w, veil) = (p.windows.unwrap(), p.window_veil?);
        for b in if l.theme.is_dark() { ACRYLIC_DARK } else { ACRYLIC_LIGHT } {
            let bg = flat(veil, Color::hex(b));
            let (text, dim) = (contrast(w.text, bg), contrast(w.text2, bg));
            assert!(
                text >= CONTRAST_MIN && dim >= CONTRAST_MIN_DIM,
                "{name} sobre {b:06X}: {text:.2} y {dim:.2}"
            );
        }
        Some(veil)
    };
    for m in ["acrylic", "glass"] {
        for theme in ["dark", "light"] {
            assert!(
                seen(&stock_look(theme, m, Some(50)), theme).is_some(),
                "{theme} {m}: el material sigue"
            );
        }
    }
    // El de verdad se queda con su velo tal cual.
    let real = look(RUSTY_134);
    assert_eq!(seen(&real, "1.3.4"), Some(real.colors.window));
    // Con menos color, que antes pasaba, sube; casi sin él, la ventana va lisa.
    let mut thin = stock_look("dark", "acrylic", None);
    thin.colors.window.a = 0.2;
    assert!(seen(&thin, "fino").is_some_and(|v| v.a > 0.2));
    thin.colors.window.a = 0.05;
    assert_eq!(seen(&thin, "casi nada"), None);
}

#[test]
fn the_look_rusty_files_134_writes_is_read_whole() {
    let l = look(RUSTY_134);
    assert_eq!((l.theme, l.material, l.text_percent), (Theme::Dark, Material::Acrylic, 100));
    assert_eq!(
        (l.language.as_deref(), l.font.as_deref()),
        (Some("es-ES"), Some("Segoe UI Variable Text"))
    );
    assert_eq!((l.glass, l.surface), (HyperGlass::default(), None), "`glass: null`, sin cristal");
    assert!(near(l.colors.window, Color::hex(0x202020).with_alpha(0.4)));
    let p = painted(&l);
    assert!(p.style == Style::Frost && p.material_followed && !p.ink_replaced);
    assert_eq!(p.skin.accents.blue, Some(Color::hex(0x4CC2FF)));
}

// ------------------------------------------------- lo último y lo de antes

#[test]
fn a_look_that_goes_away_or_arrives_broken_leaves_the_last_one() {
    let mut last = LastLook::default();
    assert!(!last.take(None) && last.look().is_none() && !last.unknown(), "sin archivo");
    assert!(!last.take(Some(Err(Unread::NotLook))), "a medias, sin nada antes");
    assert!(last.take(Some(Ok(look(DARK_GLASS)))));
    assert!(!last.take(Some(Ok(look(DARK_GLASS)))), "lo mismo no es un cambio");
    for gone in [None, Some(Err(Unread::NotLook)), Some(Err(Unread::TooBig))] {
        assert!(!last.take(gone));
        assert_eq!(last.look(), Some(&look(DARK_GLASS)));
    }
    assert!(last.take(Some(Ok(look(LIGHT_MICA)))));
    assert_eq!(last.look(), Some(&look(LIGHT_MICA)));
}

#[test]
fn an_unknown_version_drops_the_look_until_one_it_knows() {
    let mut last = LastLook::default();
    last.take(Some(Ok(look(DARK_GLASS))));
    assert!(last.take(Some(RustyLook::parse(VERSION_2))));
    assert!(last.look().is_none() && last.unknown());
    assert!(!last.take(Some(RustyLook::parse(VERSION_2))));
    assert!(!last.take(None) && last.unknown(), "borrado, sigue sin conocerse");
    assert!(last.take(Some(Ok(look(BLACK)))));
    assert!(!last.unknown());
}

fn old_skin(dark: bool, backdrop: &str) -> crate::rusty_skin::Skin {
    let accents = crate::rusty_skin::Accents {
        own: Some(0xF7630C),
        ..Default::default()
    };
    crate::rusty_skin::Skin::new(dark, backdrop, HyperGlass::default(), accents)
}

#[test]
fn a_rusty_files_without_the_file_is_followed_as_before() {
    let s = following();
    for (dark, backdrop) in [(true, "mica"), (false, "mica"), (true, "glass"), (false, "acrylic")] {
        let k = old_skin(dark, backdrop);
        let p = paint(&s, None, None, Some(&k));
        assert!(p.followed);
        assert_eq!((p.dark, p.style), (Some(dark), k.style));
        assert_eq!(p.glass, Some(k.glass));
        assert_eq!(p.skin.look, *look_for(k.style));
        assert_eq!(p.skin.accents.blue, Some(Color::hex(k.notch_accent)));
        assert_eq!(p.windows.unwrap().selected, Color::hex(k.accent));
        // Ni letra ni tamaño: su `settings.toml` no los da.
        assert_eq!((p.font, p.scale, p.zoom), (None, s.scale, 1.0));
        // Sin su énfasis, el de la skin propia.
        let mut no_accent = s.clone();
        no_accent.rusty.accent = false;
        let p = paint(&no_accent, None, None, Some(&k));
        assert_eq!((p.skin.accents.blue, p.windows), (None, None));
    }
}

#[test]
fn the_file_wins_and_not_following_leaves_everything() {
    let s = following();
    let (l, k) = (look(LIGHT_MICA), old_skin(true, "glass"));
    let all = Parts::default();
    assert_eq!(paint(&s, None, Some(&l), Some(&k)), resolve(&s, all, None, Some(&l)));
    assert_eq!(paint(&s, None, None, None), resolve(&s, all, None, None));
    // Las partes son las de los ajustes (D382).
    let mut some = s.clone();
    some.rusty.accent = false;
    some.rusty.text_size = false;
    assert_eq!(paint(&some, None, Some(&l), None), resolve(&s, some.rusty, None, Some(&l)));
    let own = Settings::default();
    assert_eq!(paint(&own, None, None, Some(&k)), resolve(&own, all, None, None));
}

#[test]
fn the_ink_of_a_followed_glass_reads_on_both_sides() {
    // Claro: su tinta oscura si el cristal se ve claro o no hay cristal; sobre
    // uno oscuro no se leería.
    let l = look(&with("material", Some("glass".into())));
    let mut light = l.clone();
    light.theme = Theme::Light;
    light.colors = Colors::of(Theme::Light);
    let p = painted(&light);
    assert!(p.style.is_glass() && p.skin.look.light);
    assert_eq!(p.frame_look(true, true), p.skin.look);
    assert_eq!(p.frame_look(false, false), p.skin.look);
    assert_eq!(p.frame_look(false, true), crate::look::SMOKE);
    // Oscuro y sin seguir a nadie, como siempre.
    let own = resolve(&Settings::default(), Parts::default(), None, None);
    for p in [painted(&l), own] {
        assert_eq!(p.frame_look(true, true), crate::look::GLASS_LIGHT);
        assert_eq!(p.frame_look(false, true), p.skin.look);
        assert_eq!(p.frame_look(false, false), p.skin.look);
    }
}

#[test]
fn only_what_sits_on_the_accent_takes_its_ink() {
    let p = painted(&look(DARK_GLASS));
    let a = p.skin.accents;
    assert_eq!(a.apply(palette::ON_BLUE), a.on_blue.unwrap());
    assert_eq!(
        a.apply(palette::ON_ACCENT),
        palette::ON_ACCENT,
        "sobre el agua o apagado, el blanco de siempre"
    );
    assert_eq!(a.apply(palette::RED.with_alpha(0.28)), a.red.unwrap().with_alpha(0.28));
    // Sin Rusty Files son el mismo blanco en pantalla.
    let byte = |c: Color| (c.b * 255.0).round() as u8;
    assert_eq!(byte(palette::ON_BLUE), byte(palette::ON_ACCENT));
}
