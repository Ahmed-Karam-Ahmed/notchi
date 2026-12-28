//! Las skins propias (plan de Configuración, sección 2 y 6.3; D180): el
//! motor de las skins gana parámetros sin cambiar lo que ya pinta.
//!
//! Una [`Skin`] guarda solo lo que el usuario cambió sobre el estilo elegido
//! (`Settings::style`): cada color es "como el estilo" (vacío) o `#RRGGBB`,
//! cada opacidad "como el estilo" o un número, y el atenuado, el borde y la
//! forma valen de serie lo de hoy. [`Skin::params`] da lo que resulta para un
//! estilo ([`SkinParams`]); con la `Skin` de serie es [`SkinParams::of`], cuyo
//! `Look` es el de siempre, así que nada cambia sin que el usuario lo pida.
//!
//! Aquí también está el archivo `.notchiskin` de Mis skins: JSON con su
//! marca, leído campo a campo y acotado, porque llega de fuera.

use crate::geom::{palette, Color};
use crate::glass_prefs::GlassPrefs;
use crate::i18n::Text;
use crate::look::{look_for, Look, SMOKE};
use crate::rusty_skin::parse_hex;
use crate::settings::{Settings, Style};
use serde::ser::{SerializeStruct, Serializer};
use serde::Serialize;
use serde_json::Value;

/// Lo más largo que puede ser el nombre de una skin, en caracteres.
pub const NAME_MAX: usize = 40;
/// El atenuado de lo secundario, sobre el de hoy.
pub const DIM_RANGE: (f32, f32, f32) = (0.5, 1.5, 0.05);
/// El grosor del borde (dp).
pub const BORDER_W_RANGE: (f32, f32, f32) = (0.0, 3.0, 0.5);
/// Las esquinas, sobre el radio de hoy.
pub const CORNERS_RANGE: (f32, f32, f32) = (0.0, 1.5, 0.05);
/// Los hombros que unen el notch al borde (dp); el máximo es el de hoy
/// (`MAX_SHOULDER` de la app), que fija el margen de la ventana.
pub const SHOULDERS_RANGE: (f32, f32, f32) = (0.0, 22.0, 1.0);
/// Lo mínimo que pide el texto sobre su fondo (la misma regla que la
/// Configuración, `settings_theme`).
pub const CONTRAST_MIN: f32 = 4.5;
/// Lo secundario, con un atenuado mayor que el de hoy.
pub const CONTRAST_MIN_DIM: f32 = 3.0;
/// La marca de un `.notchiskin`: `"notchi": "skin"`.
pub const MARK: &str = "skin";
/// La versión del archivo que escribe esta versión de Notchi.
pub const FILE_VERSION: u32 = 1;
/// Un `.notchiskin` de verdad ocupa menos de 1 KB; uno mayor no se lee.
pub const FILE_MAX: usize = 64 * 1024;
/// Las skins que se leen de la carpeta, como mucho.
pub const MAX_SKINS: usize = 100;
/// La extensión de los archivos de skin.
pub const EXTENSION: &str = "notchiskin";
/// El acento "El de Windows".
pub const WINDOWS: &str = "windows";

/// Lo que el usuario cambió sobre el estilo (`settings.json` v12, `skin`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skin {
    /// El nombre con el que se guarda en Mis skins.
    pub name: String,
    /// El fondo (sin cristal): color y opacidad (0–1).
    pub ground: String,
    pub ground_alpha: Option<f32>,
    /// La tinta: el texto y los iconos.
    pub ink: String,
    /// El atenuado de lo secundario (`Look::dim`).
    pub dim: f32,
    /// El borde (sin cristal): color, opacidad (0–1) y grosor (dp).
    pub border: String,
    pub border_alpha: Option<f32>,
    pub border_w: f32,
    /// El acento general (el azul de Notchi) y los de las páginas con color
    /// propio: concentración y descanso del Pomodoro y Agua. Vacío, como el
    /// estilo; `"windows"`, el de Windows; o `#RRGGBB`.
    pub accent: String,
    pub focus: String,
    pub rest: String,
    pub water: String,
    /// Las esquinas, sobre el radio de hoy, y los hombros (dp).
    pub corners: f32,
    pub shoulders: f32,
}

impl Default for Skin {
    /// La de serie: nada cambia.
    fn default() -> Self {
        Skin {
            name: String::new(),
            ground: String::new(),
            ground_alpha: None,
            ink: String::new(),
            dim: 1.0,
            border: String::new(),
            border_alpha: None,
            border_w: 1.0,
            accent: String::new(),
            focus: String::new(),
            rest: String::new(),
            water: String::new(),
            corners: 1.0,
            shoulders: SHOULDERS_RANGE.1,
        }
    }
}

/// Los acentos que se pintan en lugar de los de la paleta: cada uno cambia
/// solo su color exacto (como el énfasis de Rusty Files, D157), y la tinta
/// sobre un acento (`ON_ACCENT`) no se toca, salvo la del azul (`ON_BLUE`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Accents {
    /// En lugar de `palette::BLUE`.
    pub blue: Option<Color>,
    /// En lugar de `palette::FOCUS`, `palette::BREAK` y `palette::WATER`.
    pub focus: Option<Color>,
    pub rest: Option<Color>,
    pub water: Option<Color>,
    /// En lugar de `palette::ON_BLUE` y de `palette::RED`: solo los da Rusty
    /// Files (D400).
    pub on_blue: Option<Color>,
    pub red: Option<Color>,
}

impl Accents {
    /// El color que se pinta en lugar de `c`.
    pub fn apply(&self, c: Color) -> Color {
        let pairs = [
            (palette::BLUE, self.blue),
            (palette::FOCUS, self.focus),
            (palette::BREAK, self.rest),
            (palette::WATER, self.water),
            (palette::ON_BLUE, self.on_blue),
            (palette::RED, self.red),
        ];
        for (from, to) in pairs {
            if let Some(to) = to {
                if c.r == from.r && c.g == from.g && c.b == from.b {
                    return to.with_alpha(c.a);
                }
            }
        }
        c
    }
}

/// Lo que resulta de una skin para un estilo: cómo pinta el notch, sus
/// acentos y su forma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinParams {
    pub look: Look,
    pub accents: Accents,
    /// El radio sobre el de hoy.
    pub corners: f32,
    /// El hombro más grande (dp).
    pub shoulders: f32,
}

impl SkinParams {
    /// Lo de hoy para `style`: su `Look` de siempre, sin acentos propios y
    /// con la forma de siempre.
    pub fn of(style: Style) -> SkinParams {
        SkinParams {
            look: *look_for(style),
            accents: Accents::default(),
            corners: 1.0,
            shoulders: SHOULDERS_RANGE.1,
        }
    }

    /// El radio de un contorno de radio `r` con esta skin.
    pub fn radius(&self, r: f32) -> f32 {
        if self.corners == 1.0 {
            r
        } else {
            r * self.corners
        }
    }

    /// El hombro de un contorno, que hoy sería `stock`, con esta skin.
    pub fn shoulder(&self, stock: f32) -> f32 {
        stock.min(self.shoulders)
    }
}

/// `#RRGGBB` (o `RRGGBB`, `#RGB`) como número; lo demás, nada.
pub fn parse(text: &str) -> Option<u32> {
    parse_hex(text)
}

/// Un color propio que la paleta no confunde con un gris del vocabulario del
/// clásico (que el `Look` cambiaría): como `palette::ON_ACCENT`, el azul se
/// mueve una milésima.
fn unmapped(rgb: u32) -> Color {
    let c = Color::hex(rgb);
    if c.r == c.g && c.g == c.b {
        let b = if c.b > 0.5 { c.b - 0.002 } else { c.b + 0.002 };
        Color { b, ..c }
    } else {
        c
    }
}

/// Un acento: vacío, ninguno; `"windows"`, el de Windows si se sabe.
fn accent_of(text: &str, windows: Option<u32>) -> Option<Color> {
    if text == WINDOWS {
        windows.map(Color::hex)
    } else {
        parse(text).map(Color::hex)
    }
}

impl Skin {
    /// Lo que resulta de esta skin sobre `style`; `windows` es el énfasis de
    /// Windows, si se sabe.
    #[inline(never)]
    pub fn params(&self, style: Style, windows: Option<u32>) -> SkinParams {
        let mut p = SkinParams::of(style);
        let l = &mut p.look;
        if let Some(c) = parse(&self.ground) {
            l.ground = Color::hex(c).with_alpha(l.ground.a);
        }
        if let Some(a) = self.ground_alpha {
            l.ground = l.ground.with_alpha(a);
        }
        if let Some(c) = parse(&self.ink) {
            l.ink = Color::hex(c);
            l.light = l.ink.luminance() < 0.5;
        }
        l.dim = self.dim;
        if let Some(c) = parse(&self.border) {
            l.border = unmapped(c).with_alpha(l.border.a);
        }
        if let Some(a) = self.border_alpha {
            l.border = l.border.with_alpha(a);
        }
        l.border_w = self.border_w;
        p.accents = Accents {
            blue: accent_of(&self.accent, windows),
            focus: accent_of(&self.focus, windows),
            rest: accent_of(&self.rest, windows),
            water: accent_of(&self.water, windows),
            ..Accents::default()
        };
        p.corners = self.corners;
        p.shoulders = self.shoulders;
        p
    }

    /// Si usa el énfasis de Windows (hay que releerlo cuando Windows avisa).
    pub fn uses_windows(&self) -> bool {
        [&self.accent, &self.focus, &self.rest, &self.water].iter().any(|a| *a == WINDOWS)
    }

    /// Lee una skin campo a campo: lo que no se entiende queda de serie.
    pub fn from_value(v: &Value) -> Skin {
        let d = Skin::default();
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string).unwrap_or_default();
        let num = |k: &str, def: f32| v.get(k).and_then(Value::as_f64).map_or(def, |n| n as f32);
        let alpha = |k: &str| v.get(k).and_then(Value::as_f64).map(|n| n as f32);
        Skin {
            name: text("name"),
            ground: text("ground"),
            ground_alpha: alpha("ground_alpha"),
            ink: text("ink"),
            dim: num("dim", d.dim),
            border: text("border"),
            border_alpha: alpha("border_alpha"),
            border_w: num("border_w", d.border_w),
            accent: text("accent"),
            focus: text("focus"),
            rest: text("rest"),
            water: text("water"),
            corners: num("corners", d.corners),
            shoulders: num("shoulders", d.shoulders),
        }
        .sanitized()
    }

    /// Acota lo que esté fuera de rango: un número imposible vuelve al de
    /// serie, un color con letras que no lo son se vacía (se conserva lo que
    /// se está escribiendo, como `#12`) y el nombre pierde los caracteres de
    /// control y se corta.
    pub fn sanitized(mut self) -> Skin {
        let d = Skin::default();
        self.name = clean_name(&self.name);
        for (c, accent) in [
            (&mut self.ground, false),
            (&mut self.ink, false),
            (&mut self.border, false),
            (&mut self.accent, true),
            (&mut self.focus, true),
            (&mut self.rest, true),
            (&mut self.water, true),
        ] {
            if !color_text_ok(c, accent) {
                c.clear();
            }
        }
        let unit = |a: Option<f32>| a.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        self.ground_alpha = unit(self.ground_alpha);
        self.border_alpha = unit(self.border_alpha);
        let fit = |v: f32, r: (f32, f32, f32), def: f32| if v.is_finite() { v.clamp(r.0, r.1) } else { def };
        self.dim = fit(self.dim, DIM_RANGE, d.dim);
        self.border_w = fit(self.border_w, BORDER_W_RANGE, d.border_w);
        self.corners = fit(self.corners, CORNERS_RANGE, d.corners);
        self.shoulders = fit(self.shoulders, SHOULDERS_RANGE, d.shoulders);
        self
    }

    /// El nombre que se enseña: el suyo, o "Mi skin".
    pub fn shown_name(&self) -> &str {
        let n = self.name.trim();
        if n.is_empty() {
            crate::t!("My skin")
        } else {
            n
        }
    }

    /// El contraste de la tinta sobre el fondo de `p` (con cristal, el del
    /// Ahumado), con lo de detrás negro y blanco: el peor de los dos.
    pub fn contrast(p: &SkinParams, style: Style) -> f32 {
        worst_contrast(p, style, Color::white(1.0))
    }

    /// Si el texto se lee: la tinta a 4,5:1 y, con un atenuado mayor que el
    /// de hoy, lo secundario a 3:1. Solo es un aviso (plan, 6.3).
    pub fn readable(p: &SkinParams, style: Style) -> bool {
        Skin::contrast(p, style) >= CONTRAST_MIN && (p.look.dim <= 1.0 || worst_contrast(p, style, palette::TEXT_DIM) >= CONTRAST_MIN_DIM)
    }
}

/// El peor contraste de `text` (en el vocabulario del clásico) con lo de
/// detrás negro y blanco.
fn worst_contrast(p: &SkinParams, style: Style, text: Color) -> f32 {
    let ground = if style.is_glass() { SMOKE.ground } else { p.look.ground };
    let ink = p.look.paint_text(text);
    [Color::black(1.0), Color::white(1.0)]
        .into_iter()
        .map(|behind| {
            let bg = Color::lerp(behind, ground.with_alpha(1.0), ground.a).with_alpha(1.0);
            crate::settings_theme::contrast(ink, bg)
        })
        .fold(f32::MAX, f32::min)
}

/// Un nombre sin caracteres de control, de [`NAME_MAX`] caracteres como mucho.
pub fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect()
}

/// Si un color escrito puede serlo (o estar a medio escribir): `#` y cifras
/// hexadecimales, como mucho 7; en un acento, también `"windows"`.
fn color_text_ok(c: &str, accent: bool) -> bool {
    (accent && c == WINDOWS) || (c.len() <= 7 && c.chars().enumerate().all(|(i, ch)| ch.is_ascii_hexdigit() || (i == 0 && ch == '#')))
}

/// Las muestras de color de las listas del editor, con su nombre.
pub const SWATCHES: [(u32, Text); 13] = [
    (0x000000, Text::ctx("colour", "Black")),
    (0x2B2B2E, Text::ctx("colour", "Graphite")),
    (0x14213D, Text::ctx("colour", "Navy")),
    (0x3B1F4A, Text::ctx("colour", "Plum")),
    (0x1E3B2F, Text::ctx("colour", "Forest")),
    (0xFFFFFF, Text::ctx("colour", "White")),
    (0xFFF4E0, Text::ctx("colour", "Cream")),
    (0xFF7A59, Text::ctx("colour", "Coral")),
    (0x5ED6A0, Text::ctx("colour", "Mint")),
    (0x4AB3FF, Text::ctx("colour", "Sky")),
    (0xA78BFA, Text::ctx("colour", "Lavender")),
    (0xFFC845, Text::ctx("colour", "Sun")),
    (0xFF375F, Text::ctx("colour", "Pink")),
];

/// Las opciones de una lista de color: "Como el estilo", las muestras, "El
/// de Windows" (solo en los acentos) y "Personalizado".
pub fn color_labels(accent: bool) -> Vec<&'static str> {
    let mut l = Vec::with_capacity(SWATCHES.len() + 3);
    l.push(crate::t!("As the style"));
    l.extend(SWATCHES.iter().map(|(_, t)| -> &'static str { t.get() }));
    if accent {
        l.push(crate::t!("Windows accent"));
    }
    l.push(crate::t!("Custom", ctx = "colour"));
    l
}

/// La opción de la lista que corresponde a `text`.
pub fn color_index(text: &str, accent: bool) -> usize {
    let custom = color_labels_len(accent) - 1;
    if text.is_empty() {
        return 0;
    }
    if accent && text == WINDOWS {
        return SWATCHES.len() + 1;
    }
    parse(text)
        .and_then(|c| SWATCHES.iter().position(|(s, _)| *s == c))
        .map_or(custom, |i| i + 1)
}

fn color_labels_len(accent: bool) -> usize {
    SWATCHES.len() + if accent { 3 } else { 2 }
}

/// El color que deja elegir la opción `i`; "Personalizado" conserva uno
/// escrito a mano, o deja `#` para escribirlo.
pub fn color_choose(i: usize, accent: bool, now: &str) -> String {
    match i {
        0 => String::new(),
        i if i <= SWATCHES.len() => format!("#{:06X}", SWATCHES[i - 1].0),
        i if accent && i == SWATCHES.len() + 1 => WINDOWS.to_string(),
        _ if now != WINDOWS && !now.is_empty() && color_index(now, accent) == color_labels_len(accent) - 1 => now.to_string(),
        _ => "#".to_string(),
    }
}

/// Una skin de Mis skins: el estilo de base, sus parámetros y, si es de
/// cristal, sus ajustes del cristal. `id` es el número de su archivo.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedSkin {
    pub id: u32,
    pub style: Style,
    pub skin: Skin,
    pub glass: Option<GlassPrefs>,
}

/// Por qué un `.notchiskin` no se importa. Ninguno cambia nada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkinError {
    /// Más de [`FILE_MAX`] bytes.
    TooBig,
    /// No es texto JSON.
    Broken,
    /// Es JSON, pero no una skin de Notchi (o su estilo no existe).
    Foreign,
    /// De una versión del archivo más nueva que esta.
    Newer(u32),
}

impl SkinError {
    /// Lo que se le dice al usuario.
    pub fn message(&self) -> String {
        match self {
            SkinError::TooBig => crate::t!("Not imported: the file is too big to be a Notchi skin.").to_string(),
            SkinError::Broken => crate::t!("Not imported: the file is damaged or isn't JSON.").to_string(),
            SkinError::Foreign => crate::t!("Not imported: the file isn't a Notchi skin.").to_string(),
            SkinError::Newer(_) => crate::t!("Not imported: the skin is from a newer version of Notchi.").to_string(),
        }
    }
}

impl SavedSkin {
    /// La skin de ahora en `s`, para guardarla con el número `id`.
    pub fn from_settings(id: u32, s: &Settings) -> SavedSkin {
        SavedSkin {
            id,
            style: s.style,
            skin: s.skin.clone(),
            glass: s.glass_prefs(s.style).copied(),
        }
    }

    /// Si es la que lleva `s` (su baldosa sale elegida): con el fondo o el
    /// énfasis de Rusty Files no se ve entera.
    pub fn matches(&self, s: &Settings) -> bool {
        !s.follows_rusty_material()
            && !s.follows_rusty_accent()
            && s.style == self.style
            && s.skin == self.skin
            && s.glass_prefs(s.style).copied() == self.glass
    }

    /// La pone en `s`: el estilo, los parámetros y los ajustes del cristal.
    pub fn apply(&self, s: &mut Settings) {
        let followed = s.follows_rusty();
        s.choose_own_style(self.style);
        if s.follow_rusty_skin {
            // Una skin trae también su acento.
            s.rusty.accent = false;
        }
        s.drop_hidden_parts(followed);
        s.skin = self.skin.clone();
        if let (Some(g), Some(dst)) = (self.glass, s.glass_prefs_mut(self.style)) {
            *dst = g;
        }
    }

    /// El archivo `.notchiskin`.
    pub fn to_file(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&SkinFile(self)).unwrap_or_default()
    }

    /// Lee un `.notchiskin` (de la carpeta o importado): hasta [`FILE_MAX`]
    /// bytes, con la marca, de una versión que esta entiende y con un estilo
    /// que existe; cada valor, acotado.
    pub fn read(bytes: &[u8], id: u32) -> Result<SavedSkin, SkinError> {
        if bytes.len() > FILE_MAX {
            return Err(SkinError::TooBig);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| SkinError::Broken)?;
        let v: Value = crate::store::parse_json(text).map_err(|_| SkinError::Broken)?;
        if v.get(crate::settings_edit::MARK_KEY).and_then(Value::as_str) != Some(MARK) {
            return Err(SkinError::Foreign);
        }
        let version = v.get("version").and_then(Value::as_u64).unwrap_or(1);
        if version > FILE_VERSION as u64 {
            return Err(SkinError::Newer(version.min(u32::MAX as u64) as u32));
        }
        let style = Style::read(v.get("style")).ok_or(SkinError::Foreign)?;
        let skin = Skin::from_value(v.get("skin").filter(|s| s.is_object()).ok_or(SkinError::Foreign)?);
        let glass = style
            .is_glass()
            .then(|| GlassPrefs::from_value(v.get("glass").unwrap_or(&Value::Null), style).clamped(style));
        Ok(SavedSkin { id, style, skin, glass })
    }
}

/// El archivo de una skin: la marca, la versión, el estilo, los parámetros y
/// el cristal.
struct SkinFile<'a>(&'a SavedSkin);

impl Serialize for SkinFile<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let k = self.0;
        let mut st = s.serialize_struct("SkinFile", 5)?;
        st.serialize_field(crate::settings_edit::MARK_KEY, MARK)?;
        st.serialize_field("version", &FILE_VERSION)?;
        st.serialize_field("style", &k.style)?;
        st.serialize_field("skin", &k.skin)?;
        match &k.glass {
            Some(g) => st.serialize_field("glass", g)?,
            None => st.skip_field("glass")?,
        }
        st.end()
    }
}

/// El nombre de archivo de la skin `id`: lo pone Notchi, nunca el usuario.
pub fn file_name(id: u32) -> String {
    format!("{id}.{EXTENSION}")
}

/// El número de un archivo de la carpeta, si es de los que escribe Notchi
/// (`<cifras>.notchiskin`, sin nada más); los demás no se leen.
pub fn id_of(file_name: &str) -> Option<u32> {
    let stem = file_name.strip_suffix(EXTENSION)?.strip_suffix('.')?;
    if stem.is_empty() || stem.len() > 9 || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    stem.parse().ok().filter(|n| *n > 0)
}

/// El número libre para una skin nueva.
pub fn next_id(ids: impl IntoIterator<Item = u32>) -> u32 {
    ids.into_iter().max().unwrap_or(0).saturating_add(1).max(1)
}

/// Los números ya dados mientras Notchi corre: uno eliminado no se vuelve a
/// dar, así "Guardar" nunca pisa una skin nueva con el número de la que se
/// estaba editando (D180).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkinIds {
    high: u32,
}

impl SkinIds {
    /// Apunta los números que hay en la carpeta.
    pub fn seen(&mut self, ids: &[u32]) {
        self.high = ids.iter().copied().fold(self.high, u32::max);
    }

    /// Un número para una skin nueva, mayor que todos los vistos; None si
    /// ya hay [`MAX_SKINS`].
    pub fn fresh(&mut self, ids: &[u32]) -> Option<u32> {
        if ids.len() >= MAX_SKINS {
            return None;
        }
        self.seen(ids);
        let n = next_id([self.high]);
        self.high = n;
        Some(n)
    }
}

/// La guardada de la que sale la de ahora tras eliminar `deleted`.
pub fn after_delete(from: Option<u32>, deleted: u32) -> Option<u32> {
    from.filter(|f| *f != deleted)
}

/// La guardada que sobrescribe "Guardar": la de origen si sigue en la
/// carpeta; si no, ninguna (se guarda como nueva).
pub fn save_target(from: Option<u32>, ids: &[u32]) -> Option<u32> {
    from.filter(|f| ids.contains(f))
}

/// El nombre que propone el diálogo de exportar: el de la skin sin lo que
/// Windows no deja en un nombre de archivo.
pub fn export_name(skin: &Skin) -> String {
    let base: String = skin
        .shown_name()
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let base = base.trim().trim_end_matches('.');
    let base = if base.is_empty() { "skin" } else { base };
    format!("{base}.{EXTENSION}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{CLASSIC, LIGHT};

    const ALL: [Style; 5] = [Style::Classic, Style::Smoke, Style::Frost, Style::Liquid, Style::Light];

    #[test]
    fn the_default_skin_changes_nothing_on_any_style() {
        for style in ALL {
            let p = Skin::default().params(style, Some(0x123456));
            assert_eq!(p, SkinParams::of(style), "{style:?}");
            assert_eq!(p.look, *look_for(style), "{style:?}: el Look de siempre");
            assert_eq!(p.accents, Accents::default());
            assert_eq!(p.radius(14.0), 14.0);
            assert_eq!(p.shoulder(10.0), 10.0);
            assert_eq!(p.shoulder(22.0), 22.0);
        }
    }

    #[test]
    fn each_parameter_changes_only_its_own() {
        let base = SkinParams::of(Style::Smoke);
        let p = Skin {
            ground: "#14213D".into(),
            ..Skin::default()
        }
        .params(Style::Smoke, None);
        assert_eq!(p.look.ground, Color::hex(0x14213D).with_alpha(0.70), "la opacidad, la del estilo");
        assert_eq!(
            Look {
                ground: base.look.ground,
                ..p.look
            },
            base.look
        );
        let p = Skin {
            ground_alpha: Some(0.5),
            ..Skin::default()
        }
        .params(Style::Classic, None);
        assert_eq!(p.look.ground, Color::black(0.5));
        let p = Skin {
            ink: "#1C1C1E".into(),
            ..Skin::default()
        }
        .params(Style::Classic, None);
        assert_eq!(p.look.ink, Color::hex(0x1C1C1E));
        assert!(p.look.light, "tinta oscura: fondo claro");
        let p = Skin {
            border: "#FF7A59".into(),
            border_alpha: Some(0.5),
            border_w: 2.0,
            ..Skin::default()
        }
        .params(Style::Light, None);
        assert_eq!(p.look.border, Color::hex(0xFF7A59).with_alpha(0.5));
        assert_eq!(p.look.border_w, 2.0);
        assert_eq!(
            Look {
                border: LIGHT.border,
                border_w: 1.0,
                ..p.look
            },
            LIGHT
        );
        let p = Skin {
            corners: 0.5,
            shoulders: 4.0,
            ..Skin::default()
        }
        .params(Style::Classic, None);
        assert_eq!(p.look, CLASSIC);
        assert_eq!(p.radius(32.0), 16.0);
        assert_eq!(p.shoulder(22.0), 4.0);
        assert_eq!(p.shoulder(2.0), 2.0);
    }

    #[test]
    fn a_grey_border_is_not_repainted_by_the_look() {
        // Un gris del vocabulario del clásico lo cambiaría el Look del Claro.
        let p = Skin {
            border: "#808080".into(),
            ..Skin::default()
        }
        .params(Style::Light, None);
        let painted = p.look.paint(p.look.border);
        assert!(
            (painted.r - 128.0 / 255.0).abs() < 0.01 && (painted.b - 128.0 / 255.0).abs() < 0.01,
            "{painted:?}"
        );
    }

    #[test]
    fn accents_change_only_their_exact_colour() {
        let p = Skin {
            accent: "#FF375F".into(),
            focus: "#4AB3FF".into(),
            rest: "windows".into(),
            water: "#FFC845".into(),
            ..Skin::default()
        }
        .params(Style::Classic, Some(0x00AA00));
        let a = p.accents;
        assert_eq!(a.apply(palette::BLUE), Color::hex(0xFF375F));
        assert_eq!(
            a.apply(palette::BLUE.with_alpha(0.3)),
            Color::hex(0xFF375F).with_alpha(0.3),
            "el alfa se queda"
        );
        assert_eq!(a.apply(palette::FOCUS), Color::hex(0x4AB3FF));
        assert_eq!(a.apply(palette::BREAK), Color::hex(0x00AA00), "el de Windows");
        assert_eq!(a.apply(palette::WATER), Color::hex(0xFFC845));
        for c in [
            palette::GREEN,
            palette::RED,
            palette::ON_ACCENT,
            palette::TEXT,
            palette::TASK_VIOLET,
        ] {
            assert_eq!(a.apply(c), c, "{c:?} no es un acento de la skin");
        }
        // Sin saber el de Windows, ese acento queda como el estilo.
        let p = Skin {
            accent: "windows".into(),
            ..Skin::default()
        }
        .params(Style::Classic, None);
        assert_eq!(p.accents, Accents::default());
        assert!(Skin {
            water: "windows".into(),
            ..Skin::default()
        }
        .uses_windows());
        assert!(!Skin::default().uses_windows());
    }

    #[test]
    fn extremes_are_bounded() {
        let s = Skin {
            name: format!("a\nb\u{7}{}", "x".repeat(500)),
            ground: "../../evil".into(),
            ground_alpha: Some(-5.0),
            ink: "#GGGGGG".into(),
            dim: 900.0,
            border: "#12".into(),
            border_alpha: Some(f32::NAN),
            border_w: 99.0,
            accent: "red".into(),
            focus: "windows".into(),
            rest: "#ABCDEF0".into(),
            water: "#ABCDEF00".into(),
            corners: 9999.0,
            shoulders: -1.0,
        }
        .sanitized();
        assert_eq!(s.name.chars().count(), NAME_MAX);
        assert!(s.name.starts_with("abx"), "sin saltos ni controles: {}", s.name);
        assert_eq!(s.ground, "");
        assert_eq!(s.ground_alpha, Some(0.0));
        assert_eq!(s.ink, "");
        assert_eq!(s.dim, DIM_RANGE.1);
        assert_eq!(s.border, "#12", "a medio escribir se conserva");
        assert_eq!(s.border_alpha, None);
        assert_eq!(s.border_w, BORDER_W_RANGE.1);
        assert_eq!(s.accent, "");
        assert_eq!(s.focus, "windows");
        assert_eq!(s.rest, "", "más de 7");
        assert_eq!(s.water, "");
        assert_eq!(s.corners, CORNERS_RANGE.1);
        assert_eq!(s.shoulders, 0.0);
        let p = s.params(Style::Classic, None);
        assert_eq!(p.look.ink, CLASSIC.ink, "#12 no es un color: el del estilo");
        assert_eq!(
            Skin {
                dim: f32::INFINITY,
                ..Skin::default()
            }
            .sanitized()
            .dim,
            1.0
        );
        let s = Skin {
            ink: "#ABC".into(),
            ..Skin::default()
        };
        assert_eq!(s.params(Style::Classic, None).look.ink, Color::hex(0xAABBCC));
    }

    #[test]
    fn tolerant_reading_and_round_trip() {
        let s = Skin {
            name: "Atardecer".into(),
            ground: "#3B1F4A".into(),
            ground_alpha: Some(0.8),
            ink: "#FFF4E0".into(),
            dim: 0.8,
            border: "#FF7A59".into(),
            border_alpha: None,
            border_w: 1.5,
            accent: "windows".into(),
            focus: "".into(),
            rest: "#5ED6A0".into(),
            water: "#4AB3FF".into(),
            corners: 1.2,
            shoulders: 12.0,
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(Skin::from_value(&v), s);
        // Lo que no se entiende queda de serie; lo demás se conserva.
        let v = serde_json::json!({"ink": 5, "dim": "mucho", "corners": 0.5, "ground_alpha": "x"});
        let r = Skin::from_value(&v);
        assert_eq!(
            r,
            Skin {
                corners: 0.5,
                ..Skin::default()
            }
        );
        assert_eq!(Skin::from_value(&Value::Null), Skin::default());
    }

    #[test]
    fn contrast_warns_without_forbidding() {
        for style in ALL {
            let p = SkinParams::of(style);
            assert!(Skin::readable(&p, style), "{style:?} de serie se lee");
        }
        let grey_on_grey = Skin {
            ground: "#2B2B2E".into(),
            ink: "#3B3B3E".into(),
            ..Skin::default()
        };
        let p = grey_on_grey.params(Style::Classic, None);
        assert!(Skin::contrast(&p, Style::Classic) < CONTRAST_MIN);
        assert!(!Skin::readable(&p, Style::Classic));
        let faded = Skin {
            dim: 1.5,
            ground: "#FFFFFF".into(),
            ink: "#000000".into(),
            ..Skin::default()
        };
        let p = faded.params(Style::Smoke, None);
        assert!(Skin::contrast(&p, Style::Smoke) >= CONTRAST_MIN);
        assert!(
            !Skin::readable(&p, Style::Smoke),
            "lo secundario se pierde sobre el fondo translúcido"
        );
    }

    #[test]
    fn colour_lists_round_trip() {
        assert_eq!(color_labels(false).len(), SWATCHES.len() + 2);
        assert_eq!(color_labels(true).len(), SWATCHES.len() + 3);
        for accent in [false, true] {
            let custom = color_labels(accent).len() - 1;
            assert_eq!(color_index("", accent), 0);
            for i in 0..custom {
                assert_eq!(color_index(&color_choose(i, accent, ""), accent), i, "{i}");
            }
            assert_eq!(color_choose(custom, accent, ""), "#");
            assert_eq!(color_index("#", accent), custom);
            assert_eq!(color_choose(custom, accent, "#123456"), "#123456", "uno propio se conserva");
            assert_eq!(color_index("#123456", accent), custom);
            assert_eq!(color_index("#ff7a59", accent), 8, "las muestras, sin mirar mayúsculas");
        }
        assert_eq!(color_index("windows", true), SWATCHES.len() + 1);
    }

    fn sample(style: Style) -> SavedSkin {
        let mut s = Settings::default();
        s.choose_style(style);
        s.skin = Skin {
            name: "Mía".into(),
            accent: "#FF375F".into(),
            corners: 0.8,
            ..Skin::default()
        };
        if let Some(g) = s.glass_prefs_mut(style) {
            g.blur *= 0.5;
        }
        SavedSkin::from_settings(3, &s)
    }

    #[test]
    fn a_saved_skin_round_trips_and_applies_whole() {
        let _addon = crate::addon::scoped(true);
        for (style, look) in ALL.into_iter().flat_map(|s| [(s, true), (s, false)]) {
            crate::addon::set_look_known(look);
            let k = sample(style);
            assert_eq!(k.glass.is_some(), style.is_glass());
            let back = SavedSkin::read(&k.to_file(), 3).unwrap();
            assert_eq!(back, k, "{style:?}");
            let mut s = Settings {
                follow_rusty_skin: true,
                ..Settings::default()
            };
            assert!(!k.matches(&s));
            k.apply(&mut s);
            assert!(k.matches(&s), "{style:?}");
            // Ni el fondo ni el énfasis de Rusty Files la tapan; su letra y su
            // tamaño siguen, si se ven (D482).
            assert!(!s.follows_rusty_material() && !s.rusty.accent);
            assert_eq!((s.follow_rusty_skin, s.rusty.font, s.rusty.text_size), (true, look, look));
            assert!(!s.hide_in_capture, "una skin no decide si sale en las capturas (D221)");
            s.hide_in_capture = true;
            k.apply(&mut s);
            assert!(s.hide_in_capture);
        }
        let text = String::from_utf8(sample(Style::Smoke).to_file()).unwrap();
        assert!(text.contains("\"notchi\": \"skin\""), "{text}");
        assert!(!text.contains("glass"), "sin cristal, sin sus ajustes");
    }

    #[test]
    fn hostile_files_change_nothing_and_say_why() {
        let good = String::from_utf8(sample(Style::Frost).to_file()).unwrap();
        assert_eq!(SavedSkin::read(&vec![b' '; FILE_MAX + 1], 1), Err(SkinError::TooBig));
        assert_eq!(SavedSkin::read(b"{roto", 1), Err(SkinError::Broken));
        assert_eq!(SavedSkin::read(&[0xFF, 0xFE, 0x00], 1), Err(SkinError::Broken));
        assert_eq!(SavedSkin::read(b"[1,2]", 1), Err(SkinError::Foreign));
        assert_eq!(SavedSkin::read(b"{\"settings_version\": 12}", 1), Err(SkinError::Foreign));
        let as_settings = good.replace("\"notchi\": \"skin\"", "\"notchi\": \"settings\"");
        assert_eq!(SavedSkin::read(as_settings.as_bytes(), 1), Err(SkinError::Foreign));
        let newer = good.replace("\"version\": 1", "\"version\": 7");
        assert_eq!(SavedSkin::read(newer.as_bytes(), 1), Err(SkinError::Newer(7)));
        let unknown = good.replace("\"style\": \"Frost\"", "\"style\": \"Neon\"");
        assert_eq!(SavedSkin::read(unknown.as_bytes(), 1), Err(SkinError::Foreign));
        let no_skin = r#"{"notchi": "skin", "version": 1, "style": "Classic"}"#;
        assert_eq!(SavedSkin::read(no_skin.as_bytes(), 1), Err(SkinError::Foreign));
        // Valores imposibles: se lee, acotado.
        let wild = r#"{"notchi": "skin", "version": 1, "style": "Liquid",
            "skin": {"name": "C:\\Windows\\..\\x\n", "corners": 1e30, "shoulders": -9, "ink": "<script>",
                     "path": "C:\\evil.exe", "image": "http://x"},
            "glass": {"blur": 1e9, "mode": 42}}"#;
        let k = SavedSkin::read(wild.as_bytes(), 9).unwrap();
        assert_eq!(k.style, Style::Liquid);
        assert_eq!(k.skin.corners, CORNERS_RANGE.1);
        assert_eq!(k.skin.shoulders, 0.0);
        assert_eq!(k.skin.ink, "");
        assert!(!k.skin.name.contains('\n'));
        let g = k.glass.unwrap();
        assert_eq!(g, g.clamped(Style::Liquid), "el cristal, acotado");
        // Con BOM, como lo guarda el Bloc de notas.
        let bom = format!("\u{feff}{good}");
        assert!(SavedSkin::read(bom.as_bytes(), 1).is_ok());
    }

    #[test]
    fn only_numbered_files_are_skins() {
        assert_eq!(id_of("1.notchiskin"), Some(1));
        assert_eq!(id_of("42.notchiskin"), Some(42));
        assert_eq!(file_name(42), "42.notchiskin");
        assert_eq!(id_of(&file_name(7)), Some(7));
        for bad in [
            "0.notchiskin",
            ".notchiskin",
            "notchiskin",
            "..notchiskin",
            "../1.notchiskin",
            "..\\1.notchiskin",
            "C:\\1.notchiskin",
            "CON.notchiskin",
            "1.notchiskin.exe",
            "1.json",
            "-1.notchiskin",
            "1 .notchiskin",
            "1234567890.notchiskin",
            "١.notchiskin",
        ] {
            assert_eq!(id_of(bad), None, "{bad}");
        }
        assert_eq!(next_id([]), 1);
        assert_eq!(next_id([3, 1, 9]), 10);
        assert_eq!(next_id([u32::MAX]), u32::MAX);
    }

    #[test]
    fn a_deleted_skin_number_is_never_given_again() {
        // Usar la de número más alto, eliminarla, importar otra y guardar:
        // ni la importada recibe su número ni "Guardar" la pisa.
        let mut ids = SkinIds::default();
        let mut disk = vec![1, 2, 3];
        ids.seen(&disk);
        let mut from = Some(3);
        disk.retain(|i| *i != 3);
        from = after_delete(from, 3);
        assert_eq!(from, None, "la eliminada ya no es la de origen");
        let imported = ids.fresh(&disk).unwrap();
        assert_eq!(imported, 4, "el 3 no se vuelve a dar");
        disk.push(imported);
        let saved = save_target(from, &disk).or_else(|| ids.fresh(&disk)).unwrap();
        assert_eq!(saved, 5, "sin origen, Guardar hace una nueva");
        disk.push(saved);
        assert_eq!(after_delete(Some(4), 5), Some(4), "eliminar otra no cambia el origen");
        assert_eq!(save_target(Some(4), &disk), Some(4), "con origen, Guardar lo sobrescribe");
        assert_eq!(save_target(Some(9), &disk), None, "un origen que ya no está no se sobrescribe");
        let full: Vec<u32> = (1..=MAX_SKINS as u32).collect();
        assert_eq!(ids.fresh(&full), None, "con 100, ninguna más");
    }

    #[test]
    fn the_export_name_is_a_safe_file_name() {
        let named = |n: &str| Skin {
            name: n.into(),
            ..Skin::default()
        };
        assert_eq!(export_name(&named("Atardecer")), "Atardecer.notchiskin");
        assert_eq!(export_name(&named("a/b\\c:d*?")), "a_b_c_d__.notchiskin");
        assert_eq!(export_name(&named("...")), "skin.notchiskin");
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        assert_eq!(export_name(&named("  ")), "My skin.notchiskin");
    }
}
