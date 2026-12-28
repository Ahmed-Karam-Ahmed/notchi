//! El aspecto de Rusty Files (`look.json`): leerlo y decidir qué se pinta
//! (D380 a D387; spec
//! `superpowers/specs/2026-12-24-seguir-aspecto-rusty-files-design.md`).
//!
//! Rusty Files escribe en su carpeta de complementos el tema, los colores, el
//! énfasis, la letra, el tamaño del texto, el idioma y el material que usa.
//! [`RustyLook::parse`] lo lee, [`look_path`] dice dónde está y [`resolve`] lo
//! traduce a valores del motor de Notchi: un `Style`, los `GlassPrefs`, los
//! `SkinParams` y los `SettingsColors` de siempre. Es una capa que va encima y
//! vive en memoria: ni cambia ese motor ni escribe en los ajustes, y al dejar
//! de seguir vuelve lo del usuario tal cual.
//!
//! El archivo llega de fuera, así que un campo que falta o no se entiende deja
//! su valor de serie sin estropear los demás. Un Rusty Files que aún no lo
//! escribe se sigue por su `settings.toml` ([`crate::rusty_skin`]): [`paint`]
//! es la puerta de los dos.
//!
//! El material (D480 a D485) es otra parte más de esa capa: elige entre los
//! fondos que Notchi ya sabe pintar y les pone encima, si son de cristal, el
//! color de Rusty Files con su alfa (el velo). El motor del cristal no sabe
//! nada de esto, y con el material apagado el notch es el del usuario entero.

use crate::addon::{read_up_to, Layout};
use crate::geom::{clamp01, palette, Color};
use crate::glass_prefs::GlassPrefs;
use crate::look::{look_for, Look, GLASS_LIGHT, LIGHT, SMOKE};
use crate::rusty_skin::{self, glass_for, parse_hex, toml_text, HyperGlass, Skin};
use crate::settings::{or_bool, Settings, Style};
use crate::settings_theme::{self, contrast, SettingsColors};
use crate::skin::{Accents, SkinParams, CONTRAST_MIN, CONTRAST_MIN_DIM, DIM_RANGE};
use serde_json::Value;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// El nombre del archivo, en la carpeta de complementos.
pub const LOOK_FILE: &str = "look.json";
/// La variable con su ruta, que Rusty Files pone al abrir un complemento.
pub const LOOK_VAR: &str = "RUSTYFILES_LOOK";
/// Lo más que se lee de él: uno de verdad ocupa unos 800 bytes.
pub const LOOK_MAX: usize = 64 * 1024;
/// La versión del formato que se entiende. Un campo nuevo no la sube; un
/// cambio de significado, sí.
pub const VERSION: u64 = 1;
/// El nombre de letra más largo que se acepta, en caracteres.
pub const FONT_MAX: usize = 128;
/// Lo que puede valer `text_percent`.
pub const TEXT_PERCENT: (u8, u8) = (87, 125);

/// Por qué no se aplica nada de un `look.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// Pasa de [`LOOK_MAX`].
    TooBig,
    /// Vacío, a medio escribir, ilegible o de otra cosa: se queda lo que
    /// hubiera.
    NotLook,
    /// De una versión que no se conoce (0, si no es un número): algo cambió de
    /// sentido, y toca seguir con los argumentos.
    Version(u64),
}

/// El tema que se ve en Rusty Files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    /// Negro opaco, siempre sin material.
    Black,
}

impl Theme {
    pub fn is_dark(self) -> bool {
        self != Theme::Light
    }
}

/// El material de las ventanas de Rusty Files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Mica,
    MicaAlt,
    Acrylic,
    Solid,
    /// HyperGlass, el cristal propio de Rusty Files.
    Glass,
}

/// Los colores del archivo que Notchi usa, con su alfa: los translúcidos van
/// encima del material. `content`, `text_tertiary`, `pressed` y `selection`
/// vienen también y no se leen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub window: Color,
    pub sidebar: Color,
    pub card: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub border: Color,
    pub divider: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub hover: Color,
    pub danger: Color,
}

/// Lo que dice un `look.json`, ya acotado.
#[derive(Clone, Debug, PartialEq)]
pub struct RustyLook {
    pub theme: Theme,
    /// La etiqueta de su idioma; `None` si falta o no lo parece.
    pub language: Option<String>,
    /// Opaco. El mismo que `colors.accent`.
    pub accent: Color,
    /// La familia; `None` si viene vacía o no puede ser una.
    pub font: Option<String>,
    pub text_percent: u8,
    pub material: Material,
    /// Los valores de HyperGlass que mueven el cristal de Notchi.
    pub glass: HyperGlass,
    /// El baño que da Rusty Files a su HyperGlass con el color de la ventana
    /// (0 a 100). Con cristal, el alfa de `colors.window` no lo dice: es
    /// siempre el que usa sobre Mica.
    pub surface: Option<u8>,
    pub colors: Colors,
}

/// Lo que se sigue de Rusty Files y se puede apagar por separado (D382): el
/// grupo `rusty` de `settings.json`. Un valor que no se entiende, encendido.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Parts {
    /// El material: el fondo del notch, y lo que dejan ver las ventanas (D481).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub material: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub accent: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub font: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub text_size: bool,
}

impl Default for Parts {
    fn default() -> Self {
        Parts {
            material: true,
            accent: true,
            font: true,
            text_size: true,
        }
    }
}

impl Parts {
    /// Si queda algo que seguir. Con todas apagadas no se sigue a Rusty Files
    /// (D482). Sin `look.json` (`look`), la letra y el tamaño no cuentan: ni se
    /// saben ni sale su interruptor.
    pub fn any(self, look: bool) -> bool {
        self.material || self.accent || (look && (self.font || self.text_size))
    }
}

/// Lo que se pinta: lo de Notchi, con la capa de Rusty Files encima si se
/// sigue. Nada de esto se guarda.
#[derive(Clone, Debug, PartialEq)]
pub struct Painted {
    /// Si la capa está puesta.
    pub followed: bool,
    /// Si además el fondo del notch es el de Rusty Files. Si no, el estilo, el
    /// cristal y la skin son los del usuario.
    pub material_followed: bool,
    /// El lado de las ventanas; `None`, el que diga Windows. Se sigue también
    /// con otro estilo elegido (D149).
    pub dark: Option<bool>,
    /// El estilo del notch y, si es de cristal, sus ajustes.
    pub style: Style,
    pub glass: Option<GlassPrefs>,
    /// El fondo, la tinta, el borde, los acentos y la forma del notch.
    pub skin: SkinParams,
    /// El color de Rusty Files, con su alfa, que va encima del cristal del
    /// notch. Ver [`Painted::frame_veil`].
    pub veil: Option<Color>,
    /// Los colores de Configuración, la bienvenida y las novedades; `None`,
    /// los de su lado.
    pub windows: Option<SettingsColors>,
    /// El material de esas ventanas, y el color con su alfa que va encima si
    /// Windows lo pinta. Sin él, opacas con [`Painted::windows`].
    pub material: Material,
    pub window_veil: Option<Color>,
    /// La familia de letra; `None`, la de Notchi. Puede no estar instalada.
    pub font: Option<String>,
    /// El tamaño del notch: el del usuario, también siguiendo a Rusty Files
    /// (D523).
    pub scale: f32,
    /// Lo que crecen las ventanas con el tamaño del texto de Rusty Files.
    pub zoom: f32,
    /// Si la tinta del archivo no se leía y se cambió por la del estilo.
    pub ink_replaced: bool,
}

impl Painted {
    /// El `Look` de un frame. `dark_ink`: el cristal que se ve es claro y pide
    /// tinta oscura (D133). `glass`: se ve un cristal, no el fondo del `Look`.
    /// Con el tema claro de Rusty Files la tinta oscura es la suya, y sobre un
    /// cristal que se ve oscuro, la clara del ahumado.
    pub fn frame_look(&self, dark_ink: bool, glass: bool) -> Look {
        let own = self.skin.look;
        let light = self.material_followed && own.light;
        match (dark_ink, glass) {
            (true, _) if !light => GLASS_LIGHT,
            (false, true) if light => SMOKE,
            _ => own,
        }
    }

    /// El velo de un frame con cristal (D480). Uno que se ve del otro lado (el
    /// congelado de antes de cambiar de tema) va sin él: la tinta de ese frame
    /// es la suya, y el color no.
    pub fn frame_veil(&self, dark_ink: bool) -> Option<Color> {
        self.veil.filter(|_| self.skin.look.light == dark_ink)
    }
}

/// Lo último que valió del `look.json`. Rusty Files lo reescribe mientras
/// Notchi corre: uno que se ha borrado o que llega a medias no quita lo que
/// había.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LastLook {
    look: Option<RustyLook>,
    /// El de ahora es de una versión que no se conoce.
    unknown: bool,
}

impl LastLook {
    /// Se volvió a leer (`None`, no está). Dice si cambia algo.
    pub fn take(&mut self, read: Option<Result<RustyLook, Unread>>) -> bool {
        let now = match read {
            Some(Ok(l)) => LastLook {
                look: Some(l),
                unknown: false,
            },
            // Sus campos pueden querer decir otra cosa.
            Some(Err(Unread::Version(_))) => LastLook { look: None, unknown: true },
            Some(Err(Unread::TooBig | Unread::NotLook)) | None => return false,
        };
        let changed = now != *self;
        *self = now;
        changed
    }

    pub fn look(&self) -> Option<&RustyLook> {
        self.look.as_ref()
    }

    /// Hay un `look.json`, pero de una versión que no se conoce: valen los
    /// argumentos con que Rusty Files abrió Notchi, y nada más.
    pub fn unknown(&self) -> bool {
        self.unknown
    }
}

/// Un color como lo escribe Rusty Files: `#RRGGBB` o `#RRGGBBAA`.
fn parse_color(text: &str) -> Option<Color> {
    let rgb = parse_hex(text)?;
    let digits = text.trim().trim_start_matches('#');
    let a = match digits.len() {
        8 => u8::from_str_radix(&digits[6..], 16).ok()?,
        _ => 255,
    };
    Some(Color::hex(rgb).with_alpha(f32::from(a) / 255.0))
}

/// `c`, con su alfa, puesto encima de `base`: opaco.
fn flat(c: Color, base: Color) -> Color {
    if c.a >= 1.0 {
        c
    } else {
        Color::lerp(base, c.with_alpha(1.0), c.a).with_alpha(1.0)
    }
}

/// El fondo de la ventana de cada tema, sin material: lo que hay debajo de un
/// color translúcido.
fn base_window(theme: Theme) -> Color {
    match theme {
        Theme::Black => Color::black(1.0),
        t => settings_theme::colors(t.is_dark()).window,
    }
}

impl Colors {
    /// Los de serie de `theme`, para los que falten: los de la Configuración de
    /// Notchi, que son los clásicos de Rusty Files (D145).
    fn of(theme: Theme) -> Colors {
        let c = settings_theme::colors(theme.is_dark());
        let window = base_window(theme);
        Colors {
            window,
            sidebar: window,
            card: c.card,
            text: c.text,
            text_secondary: c.text2,
            border: c.border,
            divider: c.separator,
            accent: c.selected,
            accent_text: c.accent_text,
            hover: c.hover,
            danger: palette::RED,
        }
    }
}

impl RustyLook {
    /// Lee el contenido de un `look.json`, con BOM o sin él. Sin `inline`:
    /// dentro de la app se compilaría para velocidad y ocuparía el doble.
    #[inline(never)]
    pub fn parse(bytes: &[u8]) -> Result<RustyLook, Unread> {
        if bytes.len() > LOOK_MAX {
            return Err(Unread::TooBig);
        }
        let v: Value = toml_text(bytes)
            .and_then(|t| serde_json::from_str(&t).ok())
            .ok_or(Unread::NotLook)?;
        if let Some(n) = v.get("version") {
            match n.as_u64() {
                Some(VERSION) => {}
                other => return Err(Unread::Version(other.unwrap_or(0))),
            }
        }
        const KEYS: [&str; 7] = ["theme", "language", "accent", "font", "text_percent", "material", "colors"];
        if KEYS.iter().all(|k| v.get(k).is_none()) {
            return Err(Unread::NotLook);
        }

        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim);
        let color = |k: &str| v.get("colors").and_then(|c| c.get(k)).and_then(Value::as_str).and_then(parse_color);
        let theme = match text("theme") {
            Some("light") => Theme::Light,
            Some("dark") => Theme::Dark,
            Some("black") => Theme::Black,
            // Uno que no se conoce: lo dice su texto, oscuro o claro.
            _ if color("text").is_some_and(|c| c.luminance() < 0.5) => Theme::Light,
            _ => Theme::Dark,
        };
        let material = match text("material") {
            _ if theme == Theme::Black => Material::Solid,
            Some("mica") => Material::Mica,
            Some("mica_alt") => Material::MicaAlt,
            Some("acrylic") => Material::Acrylic,
            Some("glass") => Material::Glass,
            _ => Material::Solid,
        };
        // En bucle y no campo a campo: ocupa mucho menos en el exe.
        let mut colors = Colors::of(theme);
        for (k, c) in [
            ("window", &mut colors.window),
            ("sidebar", &mut colors.sidebar),
            ("card", &mut colors.card),
            ("text", &mut colors.text),
            ("text_secondary", &mut colors.text_secondary),
            ("border", &mut colors.border),
            ("divider", &mut colors.divider),
            ("accent", &mut colors.accent),
            ("accent_text", &mut colors.accent_text),
            ("hover", &mut colors.hover),
            ("danger", &mut colors.danger),
        ] {
            *c = color(k).unwrap_or(*c);
        }
        let accent = text("accent").and_then(parse_color).unwrap_or(colors.accent).with_alpha(1.0);
        colors.accent = accent;
        let mut glass = HyperGlass::default();
        let mut surface = None;
        for (k, n) in [
            ("frost", &mut glass.frost),
            ("tint", &mut glass.tint),
            ("refraction", &mut glass.refraction),
            ("saturation", &mut glass.saturation),
            ("surface", &mut surface),
        ] {
            let given = v.get("glass").and_then(|g| g.get(k)).and_then(Value::as_f64);
            *n = given.map(|n| n.clamp(0.0, 100.0).round() as u8);
        }
        let (min, max) = TEXT_PERCENT;
        Ok(RustyLook {
            theme,
            language: text("language").filter(|t| language_ok(t)).map(str::to_string),
            accent,
            font: text("font").filter(|f| font_ok(f)).map(str::to_string),
            text_percent: v
                .get("text_percent")
                .and_then(Value::as_f64)
                .map_or(100, |n| n.clamp(f64::from(min), f64::from(max)).round() as u8),
            material,
            glass,
            surface,
            colors,
        })
    }

    /// Lee un `look.json` abierto, sin pasar de [`LOOK_MAX`]. Un error al
    /// leerlo cuenta como un archivo a medias.
    pub fn read(r: impl std::io::Read) -> Result<RustyLook, Unread> {
        RustyLook::parse(&read_up_to(r, LOOK_MAX).ok_or(Unread::NotLook)?)
    }
}

/// Si parece la etiqueta de un idioma. `system` no debería venir: no lo es.
fn language_ok(t: &str) -> bool {
    (2..=35).contains(&t.len())
        && t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !t.eq_ignore_ascii_case("system")
}

/// Si puede ser el nombre de una letra. Uno demasiado largo no se corta: el
/// trozo sería el nombre de otra.
fn font_ok(f: &str) -> bool {
    !f.is_empty() && f.chars().count() <= FONT_MAX && !f.chars().any(char::is_control)
}

/// Dónde está el `look.json`: donde diga `var` (el valor de [`LOOK_VAR`]) si
/// es una ruta local completa a un `look.json`; si no, en la carpeta que
/// contiene a la del complemento, instalado o portátil. Suelto, en ningún
/// sitio, aunque herede la variable. Nunca en la red: abrir una ruta así
/// mandaría las credenciales de Windows a otro equipo, y uno que no contesta
/// pararía la interfaz. `here` dice si la unidad de una letra es de este PC:
/// una de red también lleva letra.
pub fn look_path(layout: &Layout, var: Option<&OsStr>, here: fn(char) -> bool) -> Option<PathBuf> {
    let root = match layout {
        Layout::Standalone => return None,
        Layout::Addon { root, .. } | Layout::Launcher { root, .. } => root,
    };
    if let Some(p) = var.map(Path::new).filter(|p| is_look_file(p) && drive(p).is_some_and(here)) {
        return Some(p.to_path_buf());
    }
    Some(root.parent()?.join(LOOK_FILE)).filter(|p| drive(p).is_some_and(here))
}

/// La letra de una ruta completa de una unidad (`C:\…`, también `\\?\C:\…`).
fn drive(p: &Path) -> Option<char> {
    let t = p.to_string_lossy();
    let t = t.strip_prefix(r"\\?\").unwrap_or(&t);
    match t.as_bytes() {
        [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic() => Some(char::from(*d)),
        _ => None,
    }
}

fn is_look_file(p: &Path) -> bool {
    let t = p.to_string_lossy();
    t.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case(LOOK_FILE))
}

/// Qué se pinta con los ajustes `s` y lo leído de Rusty Files. Es la única
/// puerta: nadie más mira el `look.json`. `windows_accent` es el énfasis de
/// Windows, por si la skin propia lo usa.
pub fn resolve(s: &Settings, parts: Parts, windows_accent: Option<u32>, look: Option<&RustyLook>) -> Painted {
    let own = Painted {
        followed: false,
        material_followed: false,
        dark: look.map(|l| l.theme.is_dark()),
        style: s.style,
        glass: s.glass_prefs(s.style).copied(),
        skin: s.skin.params(s.style, windows_accent),
        veil: None,
        windows: None,
        material: Material::Solid,
        window_veil: None,
        font: None,
        scale: s.scale,
        zoom: 1.0,
        ink_replaced: false,
    };
    let Some(l) = look.filter(|_| s.follow_rusty_skin && parts.any(true)) else {
        return own;
    };

    let base = if parts.material { material_of(l, &own) } else { own };
    let notch = base.skin.look;
    // Su rojo y su énfasis, si se leen o si al menos se leen como los de
    // Notchi: sobre un cristal con algo blanco detrás no llega ninguno.
    let shows = |c: Color, ours: Color| worst(c, notch.ground) >= worst(ours, notch.ground).min(CONTRAST_MIN_DIM);
    let accent = Some(l.accent).filter(|c| parts.accent && shows(*c, palette::BLUE));
    let zoom = if parts.text_size { f32::from(l.text_percent) / 100.0 } else { 1.0 };
    // El rojo va con el fondo: sobre el del usuario, el de siempre.
    let red = Some(l.colors.danger).filter(|c| parts.material && shows(*c, palette::RED));
    let windows = window_colors(l, parts);
    Painted {
        followed: true,
        skin: SkinParams {
            accents: Accents {
                blue: if parts.accent { accent } else { base.skin.accents.blue },
                on_blue: accent.map(|_| over_accent(l)),
                red,
                ..base.skin.accents
            },
            ..base.skin
        },
        window_veil: window_veil(l, &windows).filter(|_| parts.material),
        windows: Some(windows),
        font: l.font.clone().filter(|_| parts.font),
        zoom,
        ..base
    }
}

/// El fondo del notch con el material de Rusty Files, sobre lo del usuario
/// (`own`): uno de los que Notchi ya pinta y, si es de cristal, sus valores y
/// el velo (D480).
fn material_of(l: &RustyLook, own: &Painted) -> Painted {
    let dark = l.theme.is_dark();
    let style = match l.material {
        Material::Glass => Style::Liquid,
        // Con el color de la ventana opaco no se vería nada de detrás: no se
        // copia la pantalla para taparla.
        Material::Acrylic if l.colors.window.a < OPAQUE => Style::Frost,
        _ if dark => Style::Classic,
        _ => Style::Light,
    };
    let (look, veil, ink_replaced) = notch_look(l, style);
    let stock = SkinParams::of(style);
    Painted {
        material_followed: true,
        style,
        glass: style.is_glass().then(|| glass_for(style, dark, l.glass)),
        skin: SkinParams {
            look,
            // Con su énfasis apagado, el azul es el del usuario.
            accents: Accents {
                blue: own.skin.accents.blue,
                ..stock.accents
            },
            ..stock
        },
        veil,
        material: l.material,
        ink_replaced,
        ..own.clone()
    }
}

/// Desde qué alfa el color de la ventana tapa lo de detrás.
const OPAQUE: f32 = 0.95;

/// Lo que va encima del cristal del notch: el color de la ventana con el alfa
/// que trae (acrílico) o con el baño de HyperGlass.
fn veil_of(l: &RustyLook, style: Style) -> Option<Color> {
    let c = l.colors.window;
    let c = match style {
        Style::Liquid => c.with_alpha(wash(l.theme.is_dark(), l.surface)),
        Style::Frost => c,
        _ => return None,
    };
    Some(c).filter(|c| c.a > 0.0)
}

/// La fuerza del baño de HyperGlass para su valor (0 a 100): nada en 0, la de
/// serie en 50 y la que lleva sobre Mica en 100. Los puntos son los de Rusty
/// Files (MIT), que los cuenta en `docs/addons.md` y en su código.
fn wash(dark: bool, surface: Option<u8>) -> f32 {
    let (mid, top) = if dark { (0.18, 0.40) } else { (0.20, 0.30) };
    let v = f32::from(surface.unwrap_or(50).min(100)) / 50.0;
    if v <= 1.0 {
        mid * v
    } else {
        mid + (top - mid) * (v - 1.0)
    }
}

/// Qué se pinta: con el `look.json` ([`resolve`]) o, si no lo hay, con la skin
/// de un Rusty Files que aún no lo escribe. Sin ninguno, lo de Notchi.
pub fn paint(s: &Settings, windows_accent: Option<u32>, look: Option<&RustyLook>, old: Option<&Skin>) -> Painted {
    let parts = s.rusty;
    let own = resolve(s, parts, windows_accent, look);
    let Some(k) = old.filter(|_| look.is_none() && s.follow_rusty_skin && parts.any(false)) else {
        return own;
    };
    let base = settings_theme::colors(k.dark);
    let mut p = Painted {
        followed: true,
        dark: Some(k.dark),
        windows: parts.accent.then(|| rusty_skin::settings_colors(base, k.accent)),
        ..own
    };
    // Su `settings.toml` dice el fondo, pero no el color de la ventana: sin
    // velo, y las ventanas opacas.
    if parts.material {
        p.material_followed = true;
        (p.style, p.glass) = (k.style, Some(k.glass));
        let blue = p.skin.accents.blue;
        p.skin = SkinParams::of(k.style);
        p.skin.accents.blue = blue;
    }
    if parts.accent {
        p.skin.accents.blue = Some(Color::hex(k.notch_accent));
    }
    p
}

/// Si `text` llega a `min` de contraste sobre `ground`, con lo de detrás negro
/// y blanco si es translúcido.
fn reads(text: Color, ground: Color, min: f32) -> bool {
    worst(text, ground) >= min
}

/// El contraste de `text` sobre `ground` con lo que peor le va detrás.
fn worst(text: Color, ground: Color) -> f32 {
    let over = |behind| contrast(text, flat(ground, behind));
    over(Color::black(1.0)).min(over(Color::white(1.0)))
}

/// Un gris que el `Look` no confunde con los del clásico, que cambiaría por el
/// fondo o la tinta: el azul se mueve una milésima (como `palette::ON_ACCENT`).
fn unmapped(c: Color) -> Color {
    if c.r == c.g && c.g == c.b {
        let b = if c.b > 0.5 { c.b - 0.002 } else { c.b + 0.002 };
        Color { b, ..c }
    } else {
        c
    }
}

/// Lo más oscuro y lo más claro que puede quedar detrás del texto con el
/// cristal de Notchi oscuro o claro: el motor tiñe hasta que la tinta de
/// siempre llega a [`crate::glass::TEXT_CONTRAST`], así que no pasa de ahí.
fn glass_extremes(light: bool) -> [Color; 2] {
    if light {
        [Color::hex(0x888888), Color::white(1.0)]
    } else {
        [Color::black(1.0), Color::hex(0x727272)]
    }
}

/// Cómo pinta el notch, el velo de su cristal y si hubo que cambiar la tinta
/// porque no se leía. Con cristal, el fondo es el que se ve si el cristal no
/// puede ir: ahumado, o casi opaco en claro (D386).
fn notch_look(l: &RustyLook, style: Style) -> (Look, Option<Color>, bool) {
    let stock = if style.is_glass() && !l.theme.is_dark() {
        &LIGHT
    } else {
        look_for(style)
    };
    let window = match l.theme {
        Theme::Black => Color::black(1.0),
        t => flat(l.colors.window, base_window(t)),
    };
    let ground = window.with_alpha(if style.is_glass() { stock.ground.a } else { 1.0 });
    let mut look = Look {
        ground,
        ink: flat(l.colors.text, window),
        border: unmapped(l.colors.border),
        ..*stock
    };
    // Con cristal, también sobre el peor que deje el motor, con el velo encima.
    // Un velo que estropea la tinta no se pone (el cristal ya la hace leer); si
    // ni así se lee la del archivo, la del estilo.
    let mut veil = veil_of(l, style);
    let glass = style.is_glass().then(|| glass_extremes(stock.light));
    let on_glass = |t: Color, veil: Option<Color>, min: f32| {
        glass.is_none_or(|g| g.iter().all(|g| contrast(t, veil.map_or(*g, |v| flat(v, *g))) >= min))
    };
    let mut replaced = !reads(look.ink, look.ground, CONTRAST_MIN);
    if !replaced && !on_glass(look.ink, veil, CONTRAST_MIN) {
        replaced = !on_glass(look.ink, None, CONTRAST_MIN);
        veil = veil.filter(|_| replaced);
    }
    if replaced {
        look.ink = stock.ink;
        if !reads(look.ink, look.ground, CONTRAST_MIN) {
            look.ground = stock.ground.with_alpha(ground.a);
        }
        veil = veil.filter(|v| on_glass(look.ink, Some(*v), CONTRAST_MIN));
    } else {
        let dim = dim_for(flat(l.colors.text_secondary, window), look.ink, window);
        // Si lo secundario quedara demasiado apagado, el atenuado de siempre.
        for d in [dim, dim.min(1.0), DIM_RANGE.0] {
            look.dim = d;
            let t = look.paint_text(palette::TEXT_DIM);
            if reads(t, look.ground, CONTRAST_MIN_DIM) && on_glass(t, veil, CONTRAST_MIN_DIM) {
                break;
            }
        }
    }
    look.light = look.ink.luminance() < 0.5;
    (look, veil, replaced)
}

/// El atenuado (`Look::dim`) con el que lo secundario del notch queda como
/// `secondary`, que está entre el fondo y la tinta.
fn dim_for(secondary: Color, ink: Color, ground: Color) -> f32 {
    let span = ink.luminance() - ground.luminance();
    if span.abs() < 0.01 {
        return 1.0;
    }
    let a = clamp01((secondary.luminance() - ground.luminance()) / span);
    ((1.0 - a) / (1.0 - palette::TEXT_DIM.a)).clamp(DIM_RANGE.0, DIM_RANGE.1)
}

/// Lo que va encima del énfasis: lo del archivo si se lee; si no, blanco o
/// negro, el que se lea mejor.
fn over_accent(l: &RustyLook) -> Color {
    let given = flat(l.colors.accent_text, l.accent);
    let (white, black) = (Color::white(1.0), Color::black(1.0));
    if contrast(given, l.accent) >= CONTRAST_MIN {
        given
    } else if contrast(white, l.accent) >= contrast(black, l.accent) {
        white
    } else {
        black
    }
}

/// Los colores de las ventanas, con las superficies opacas. Si el texto no se
/// lee, vuelve el de Notchi; si ni así, también sus superficies.
fn window_colors(l: &RustyLook, parts: Parts) -> SettingsColors {
    let base = settings_theme::colors(l.theme.is_dark());
    let under = base_window(l.theme);
    let c = &l.colors;
    let window = if l.theme == Theme::Black { under } else { flat(c.window, under) };
    let card = flat(c.card, window);
    let mut w = SettingsColors {
        window,
        sidebar: flat(c.sidebar, under),
        card,
        segment: card,
        border: c.border,
        separator: c.divider,
        text: c.text,
        text2: c.text_secondary,
        hover: c.hover,
        ..*base
    };
    let on_all = |t: Color, w: &SettingsColors, min: f32| [w.window, w.sidebar, w.card].iter().all(|bg| contrast(t, *bg) >= min);
    if !on_all(w.text, &w, CONTRAST_MIN) {
        (w.text, w.text2) = (base.text, base.text2);
    }
    if !on_all(w.text, &w, CONTRAST_MIN) {
        w = SettingsColors {
            window: under,
            sidebar: under,
            ..*base
        };
    }
    if !on_all(w.text2, &w, CONTRAST_MIN_DIM) {
        w.text2 = w.text;
    }
    w.off = w.text2;
    if parts.accent {
        (w.selected, w.on, w.accent_text) = (l.accent, l.accent, over_accent(l));
    }
    w
}

/// Lo más que sube el alfa del color de las ventanas para que se lea el texto.
const VEIL_EXTRA: f32 = 0.20;

/// El color de las ventanas con el alfa del archivo, para cuando Windows pinta
/// el material detrás (D485). Si el texto que va directamente encima no se
/// leería sobre lo más oscuro y lo más claro que deja, el alfa sube lo justo,
/// hasta [`VEIL_EXTRA`] más (D502). `None` si ni así, si no hay material o si no
/// dejaría ver nada. Mica y el acrílico de Windows ya vienen teñidos del lado
/// de la ventana: no llegan a blanco ni a negro. Lo de Mica es una suposición;
/// lo del acrílico, que es también lo que hay con HyperGlass, está medido
/// (`docs/test-reports/2026-12-25-rusty-look-real.md`).
fn window_veil(l: &RustyLook, w: &SettingsColors) -> Option<Color> {
    let c = l.colors.window;
    let ours = w.window == flat(c, base_window(l.theme));
    if l.material == Material::Solid || c.a >= OPAQUE || !ours {
        return None;
    }
    let mica = matches!(l.material, Material::Mica | Material::MicaAlt);
    let behind = match (l.theme.is_dark(), mica) {
        (true, true) => [Color::black(1.0), Color::hex(0x505050)],
        (true, false) => [Color::black(1.0), Color::hex(0x959595)],
        (false, true) => [Color::hex(0xC8C8C8), Color::white(1.0)],
        (false, false) => [Color::hex(0x868686), Color::white(1.0)],
    };
    let reads = |c: &Color| {
        let all = |t: Color, min: f32| behind.iter().all(|b| contrast(t, flat(*c, *b)) >= min);
        all(w.text, CONTRAST_MIN) && all(w.text2, CONTRAST_MIN_DIM)
    };
    (0..=20)
        .map(|n| c.with_alpha(c.a + VEIL_EXTRA * n as f32 / 20.0))
        .take_while(|c| c.a < OPAQUE)
        .find(reads)
}

#[cfg(test)]
#[path = "rusty_look_tests.rs"]
mod tests;
