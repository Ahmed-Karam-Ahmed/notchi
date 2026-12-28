//! El idioma de la interfaz y sus textos (D147, D168, D171; plan
//! `superpowers/plans/2026-12-22-internacionalizacion.md`, 4.1 y 4.2).
//!
//! El código lleva el inglés: `t!("Clear all")`. Cada idioma es un catálogo
//! (`locales/<etiqueta>.json`) que `core/build.rs` mete comprimido en el exe;
//! la clave de un texto es el FNV-1a de 32 bits de su contexto, un byte 0x04
//! y su inglés ([`key`]), calculada al compilar. Un idioma se descomprime la
//! primera vez que se usa y se queda en memoria, así que [`t!`] devuelve
//! `&'static str`. Si a un idioma le falta un texto, sale el de su idioma
//! padre (`es-419` → `es-ES`) y, al final, el inglés del código: nunca un
//! texto vacío.
//!
//! El idioma activo es uno para todo el proceso (de serie, el español: el de
//! los textos antes de D147 y el que esperan los tests); los tests lo
//! cambian solo en su hilo con [`scoped`], porque corren en paralelo.

use crate::catalog;
use crate::plural::{self, PluralRule};
use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// Una fila de la tabla de idiomas (`locales/_langs.json`).
pub(crate) struct LangInfo {
    tag: &'static str,
    native: &'static str,
    english: &'static str,
    rtl: bool,
    dwrite: &'static str,
    nls: &'static str,
    plural: PluralRule,
    parent: Option<u8>,
    blob: Option<Blob>,
}

/// El bloque comprimido de un idioma y lo que mide descomprimido.
struct Blob {
    data: &'static [u8],
    raw_len: usize,
}

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

/// Las filas de los idiomas de pega, en el orden de `Pseudo`.
#[cfg(any(test, feature = "pseudo"))]
static PSEUDO: [LangInfo; 6] = {
    const fn row(tag: &'static str, dwrite: &'static str) -> LangInfo {
        LangInfo {
            tag,
            native: tag,
            english: tag,
            rtl: false,
            dwrite,
            nls: "en-US",
            plural: LANGS[0].plural,
            parent: None,
            blob: None,
        }
    }
    [
        row("qps-ploc", "en-us"),
        row("qps-plth", "th-th"),
        row("qps-plhi", "hi-in"),
        row("qps-plja", "ja-jp"),
        LangInfo {
            rtl: true,
            ..row("qps-plar", "ar-sa")
        },
        row("qps-plar-x-ltr", "ar-sa"),
    ]
};

/// Un idioma de la interfaz: uno de los que lleva el exe. El inglés no tiene
/// catálogo (es el texto del código).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lang(u8);

impl std::fmt::Debug for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.tag())
    }
}

impl Lang {
    pub const EN: Lang = Lang(0);
    /// El español, el idioma de serie antes de leer los ajustes.
    pub const ES: Lang = Lang(ES_ES);

    fn info(self) -> &'static LangInfo {
        #[cfg(any(test, feature = "pseudo"))]
        if let Some(i) = (self.0 as usize).checked_sub(LANG_COUNT) {
            return &PSEUDO[i];
        }
        &LANGS[self.0 as usize]
    }

    /// Un idioma de pega, solo en los tests: no sale en [`Lang::all`].
    #[cfg(any(test, feature = "pseudo"))]
    pub fn pseudo(p: crate::pseudo::Pseudo) -> Lang {
        Lang((LANG_COUNT + p as usize) as u8)
    }

    #[cfg(any(test, feature = "pseudo"))]
    pub fn as_pseudo(self) -> Option<crate::pseudo::Pseudo> {
        use crate::pseudo::{Pseudo, ALL};
        let i = (self.0 as usize).checked_sub(LANG_COUNT)?;
        Some(ALL.get(i).copied().unwrap_or(Pseudo::ArabicUnturned))
    }

    /// Todos los idiomas del exe, el inglés primero y luego por etiqueta.
    pub fn all() -> impl Iterator<Item = Lang> {
        (0..LANG_COUNT as u8).map(Lang)
    }

    /// Su posición en la tabla (para guardarlo en un atómico).
    pub fn index(self) -> u8 {
        self.0
    }

    pub fn from_index(i: u8) -> Option<Lang> {
        ((i as usize) < LANG_COUNT).then_some(Lang(i))
    }

    /// La etiqueta BCP 47, la que se guarda en `settings.json` (`"es-ES"`).
    pub fn tag(self) -> &'static str {
        self.info().tag
    }

    /// El nombre del idioma en su propio idioma, para la lista de Configuración.
    pub fn native_name(self) -> &'static str {
        self.info().native
    }

    /// El nombre en inglés: el orden de la lista de Configuración.
    pub fn english_name(self) -> &'static str {
        self.info().english
    }

    /// Si se escribe de derecha a izquierda.
    pub fn rtl(self) -> bool {
        self.info().rtl
    }

    /// El locale del formato de texto de DirectWrite (`"es-es"`).
    pub fn locale(self) -> &'static str {
        self.info().dwrite
    }

    /// El locale de NLS de serie de este idioma (`"es-ES"`), para formatear
    /// cuando el del usuario no habla el idioma de la interfaz (D147).
    pub fn nls(self) -> &'static str {
        self.info().nls
    }

    pub fn plural(self) -> PluralRule {
        self.info().plural
    }

    pub fn parent(self) -> Option<Lang> {
        self.info().parent.map(Lang)
    }

    /// El idioma del exe para una etiqueta BCP 47 o un código de Rusty Files
    /// (`"es-ES"`, `"es-419"`, `"zh-TW"`, `"de-AT"`, `"iw"`), o `None` si
    /// Notchi no lo tiene. Ver [`match_tag`].
    pub fn from_tag(tag: &str) -> Option<Lang> {
        let tags: Vec<(&str, bool)> = LANGS.iter().map(|l| (l.tag, l.parent.is_some())).collect();
        match_tag(&tags, tag).map(|i| Lang(i as u8))
    }
}

/// Cuál de `tags` (etiqueta y si es una variante con padre) toca a `tag`:
/// la misma etiqueta; si no, el chino por su escritura (`zh-TW`, `zh-HK` y
/// `zh-MO` → `zh-Hant`; el resto → `zh-Hans`); si no, el mismo idioma y
/// escritura (`sr-Latn-RS` → `sr-Latn`), o idioma y región; el español de
/// fuera de España, `es-419` si está; si no, el idioma solo, primero uno que
/// no sea variante (`de-AT` → `de-DE`, `es` → `es-ES`). Entiende los alias
/// viejos (`iw` → `he`, `tl` → `fil`, `no` y `nn` → `nb`, `in` → `id`), el
/// dari (`prs`), que es persa, y el guion bajo (`es_MX`). El portugués de
/// fuera de Brasil es `pt-PT`. Un idioma en otra escritura que la de Notchi
/// (`uz-Cyrl-UZ`, `pa-Arab-PK`) no toca ninguno: quien lo lee así puede no
/// leer el otro, y decide el siguiente de su lista.
pub fn match_tag(tags: &[(&str, bool)], tag: &str) -> Option<usize> {
    let tag = tag.trim().replace('_', "-");
    let pos = |want: &str| tags.iter().position(|(t, _)| t.eq_ignore_ascii_case(want));
    if tag.is_empty() {
        return None;
    }
    if let Some(i) = pos(&tag) {
        return Some(i);
    }
    let mut parts = tag.split('-').map(str::to_ascii_lowercase);
    let primary = parts.next()?;
    let primary = match primary.as_str() {
        "iw" => "he".to_string(),
        "tl" => "fil".to_string(),
        "no" | "nn" => "nb".to_string(),
        "in" => "id".to_string(),
        "prs" => "fa".to_string(),
        _ => primary,
    };
    // Una letra suelta abre las extensiones (`ar-SA-u-nu-latn`): no cuentan.
    let rest: Vec<String> = parts.take_while(|p| p.len() > 1).collect();
    let script = rest.iter().find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_alphabetic()));
    let region = rest
        .iter()
        .find(|p| (p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic())) || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit())));
    if primary == "zh" {
        let hant = match script {
            Some(s) => s == "hant",
            None => matches!(region.map(String::as_str), Some("tw" | "hk" | "mo")),
        };
        return pos(if hant { "zh-Hant" } else { "zh-Hans" });
    }
    if let Some(s) = script {
        if let Some(i) = pos(&format!("{primary}-{s}")) {
            return Some(i);
        }
        if !s.eq_ignore_ascii_case(script_of(&primary)) {
            return None;
        }
    }
    if let Some(i) = region.and_then(|r| pos(&format!("{primary}-{r}"))) {
        return Some(i);
    }
    if primary == "es" && region.is_some_and(|r| r != "es") {
        if let Some(i) = pos("es-419") {
            return Some(i);
        }
    }
    if primary == "pt" && region.is_some_and(|r| r != "br") {
        if let Some(i) = pos("pt-PT") {
            return Some(i);
        }
    }
    if let Some(i) = pos(&primary) {
        return Some(i);
    }
    let same = |t: &str| t.split('-').next().is_some_and(|p| p.eq_ignore_ascii_case(&primary));
    tags.iter()
        .position(|(t, variant)| same(t) && !variant)
        .or_else(|| tags.iter().position(|(t, _)| same(t)))
}

/// La escritura (ISO 15924) en que Notchi escribe un idioma cuya etiqueta no
/// la dice. El chino no pasa por aquí.
fn script_of(primary: &str) -> &'static str {
    match primary {
        "be" | "bg" | "kk" | "mk" | "ru" | "sr" | "uk" => "Cyrl",
        "ar" | "fa" | "ur" => "Arab",
        "hi" | "mr" => "Deva",
        "bn" => "Beng",
        "el" => "Grek",
        "gu" => "Gujr",
        "he" => "Hebr",
        "hy" => "Armn",
        "ja" => "Jpan",
        "ka" => "Geor",
        "km" => "Khmr",
        "kn" => "Knda",
        "ko" => "Kore",
        "ml" => "Mlym",
        "pa" => "Guru",
        "ta" => "Taml",
        "te" => "Telu",
        "th" => "Thai",
        _ => "Latn",
    }
}

/// El primero de la lista de idiomas de Windows (en su orden de preferencia)
/// que Notchi tiene; si no tiene ninguno, el inglés. Un Windows en euskera
/// con el español de segundo sale en español.
pub fn negotiate(preferred: &[&str]) -> Lang {
    preferred.iter().find_map(|t| Lang::from_tag(t)).unwrap_or(Lang::EN)
}

/// El idioma de todo el proceso, por su posición en la tabla.
static ACTIVE: AtomicU8 = AtomicU8::new(ES_ES);

thread_local! {
    /// El de un hilo en concreto, solo para los tests ([`scoped`]).
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// El idioma activo.
pub fn lang() -> Lang {
    OVERRIDE
        .with(Cell::get)
        .unwrap_or_else(|| Lang::from_index(ACTIVE.load(Ordering::Relaxed)).unwrap_or(Lang::ES))
}

/// Cambia el idioma de todo el proceso.
pub fn set_lang(l: Lang) {
    ACTIVE.store(l.0, Ordering::Relaxed);
}

/// Cambia el idioma solo en este hilo mientras viva lo que devuelve.
pub fn scoped(l: Lang) -> Scoped {
    Scoped::new(&OVERRIDE, l)
}

/// Devuelve el hilo a su idioma de antes al soltarse.
pub type Scoped = crate::scoped::Scoped<Lang>;

// ------------------------------------------------------------- las claves

const FNV_OFFSET: u32 = 0x811C_9DC5;

const fn fnv(mut h: u32, bytes: &[u8]) -> u32 {
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u32;
        h = h.wrapping_mul(0x0100_0193);
        i += 1;
    }
    h
}

/// La clave de un texto: FNV-1a de 32 bits de su contexto (vacío si no
/// tiene), un byte 0x04 y su inglés. La misma la calculan el test de
/// `locales/_source.json` y `tools/i18n_migrate.py`.
pub const fn key(ctx: &str, text: &str) -> u32 {
    fnv(fnv(fnv(FNV_OFFSET, ctx.as_bytes()), &[4]), text.as_bytes())
}

/// La clave de un plural: la del contexto y sus dos formas inglesas,
/// separadas por un byte 0.
pub const fn key_plural(ctx: &str, one: &str, other: &str) -> u32 {
    fnv(fnv(key(ctx, one), &[0]), other.as_bytes())
}

// ------------------------------------------------------------- los bloques

// El catálogo generado y quien lo lee, del mismo formato. Hoy no puede fallar:
// `build.rs` compila este mismo `catalog.rs`. Se queda por si algún día el
// catálogo llega hecho de otro sitio; se mira al compilar y no ocupa en el exe.
const _: () = assert!(CATALOG_FORMAT == catalog::FORMAT);

/// Un idioma ya leído: dónde acaba cada entrada y los textos (`catalog`).
type Block = (&'static [u32], &'static str);

/// Cada idioma, descomprimido la primera vez que se usa. `None` si su bloque
/// no se pudo leer (cae al inglés).
static BLOCKS: [OnceLock<Option<Block>>; LANG_COUNT] = [const { OnceLock::new() }; LANG_COUNT];

fn load(blob: &Blob) -> Option<(Vec<u32>, String)> {
    catalog::split(crate::lz::decompress(blob.data, blob.raw_len)?, KEYS.len())
}

fn block(l: usize) -> Option<Block> {
    *BLOCKS.get(l)?.get_or_init(|| {
        let (ends, body) = load(LANGS[l].blob.as_ref()?)?;
        // Se queda para siempre: así los textos son `&'static str` y cambiar
        // de idioma no invalida ninguno ya entregado (de 26 a 68 KB por
        // idioma usado, según su escritura).
        Some((Box::leak(ends.into_boxed_slice()), Box::leak(body.into_boxed_str())))
    })
}

fn entry_of(l: usize, i: usize) -> Option<&'static str> {
    let (ends, body) = block(l)?;
    catalog::entry(ends, body, i)
}

/// Si el catálogo de `l` se puede leer (el inglés, siempre). La app lo
/// pregunta al elegir idioma para anotar en el log si cae al inglés.
pub fn readable(l: Lang) -> bool {
    l == Lang::EN || block(l.0 as usize).is_some()
}

/// Busca la entrada `i` desde el idioma `start`, subiendo por sus padres;
/// el idioma 0 (el inglés) corta: su texto es el del código. Devuelve el
/// idioma donde la encontró.
fn find<'a>(
    start: usize,
    i: usize,
    parent: impl Fn(usize) -> Option<usize>,
    entry: impl Fn(usize, usize) -> Option<&'a str>,
) -> Option<(usize, &'a str)> {
    let mut at = Some(start);
    // Como mucho unos pocos saltos: un ciclo en la tabla no cuelga la app.
    for _ in 0..8 {
        let l = at?;
        if l == 0 {
            return None;
        }
        if let Some(s) = entry(l, i) {
            return Some((l, s));
        }
        at = parent(l);
    }
    None
}

fn lookup(l: Lang, key: u32) -> Option<(Lang, &'static str)> {
    #[cfg(any(test, feature = "pseudo"))]
    if l.as_pseudo().is_some() {
        return None;
    }
    if l == Lang::EN {
        return None;
    }
    let i = KEYS.binary_search(&key).ok()?;
    find(l.0 as usize, i, |x| LANGS[x].parent.map(usize::from), entry_of).map(|(x, s)| (Lang(x as u8), s))
}

/// El texto de la clave `key` en el idioma activo; `en` si no lo tiene. Fuera
/// de línea: la piden cientos de sitios (D178).
#[inline(never)]
pub fn tr(key: u32, en: &'static str) -> &'static str {
    #[cfg(any(test, feature = "pseudo"))]
    if let Some(p) = lang().as_pseudo() {
        return crate::pseudo::text(p, en);
    }
    lookup(lang(), key).map_or(en, |(_, s)| s)
}

/// La forma de plural de `n` del texto `key` en el idioma activo; si no lo
/// tiene, la inglesa (`one` para el 1).
pub fn tr_plural(key: u32, one: &'static str, other: &'static str, n: u64) -> &'static str {
    #[cfg(any(test, feature = "pseudo"))]
    if let Some(p) = lang().as_pseudo() {
        return crate::pseudo::text(p, if n == 1 { one } else { other });
    }
    match lookup(lang(), key) {
        Some((l, e)) => catalog::plural_form(e, plural::category(l.plural(), n).index()),
        None if n == 1 => one,
        None => other,
    }
}

/// La forma corta de `text`, un texto del catálogo en el idioma activo, si su
/// traducción la trae (D204): para cuando ni encogido cabe. Recorre el
/// idioma entero: solo se pide al crear el layout de un rótulo que se corta.
pub fn short(text: &str) -> Option<&'static str> {
    #[cfg(any(test, feature = "pseudo"))]
    if lang().as_pseudo().is_some() {
        return crate::pseudo::short_of(text);
    }
    let mut at = Some(lang());
    while let Some(l) = at.filter(|l| *l != Lang::EN) {
        let found = short_in(&KEYS, text, |i| entry_of(l.0 as usize, i));
        if found.is_some() {
            return found;
        }
        at = l.parent();
    }
    None
}

/// La corta va como una entrada más, con la clave `catalog::short_key` de la
/// normal: un idioma sin cortas no gasta nada.
fn short_in<'a>(keys: &[u32], text: &str, entry: impl Fn(usize) -> Option<&'a str>) -> Option<&'a str> {
    let same = |i: &usize| entry(*i) == Some(text);
    let short = |i: usize| entry(keys.binary_search(&catalog::short_key(keys[i])).ok()?);
    (0..keys.len()).filter(same).find_map(short)
}

/// Sustituye los marcadores con nombre de `template` (`{n}`) por sus
/// valores. `{{` y `}}` son llaves; un marcador sin valor se queda como está.
pub fn format(template: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let rtl = lang().rtl();
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    // Lo escrito en la plantilla: en un idioma de derecha a izquierda, con las
    // flechas hacia el otro lado (D219).
    let mut arrows = false;
    let mut say = |out: &mut String, piece: &str| {
        if rtl {
            arrows |= crate::bidi::turn_arrows(out, piece);
        } else {
            out.push_str(piece);
        }
    };
    while let Some(i) = rest.find(['{', '}']) {
        say(&mut out, &rest[..i]);
        let r = &rest[i..];
        if r.starts_with("{{") || r.starts_with("}}") {
            out.push_str(&r[..1]);
            rest = &r[2..];
            continue;
        }
        if let Some(end) = r.strip_prefix('{').and_then(|x| x.find('}')) {
            let name = &r[1..=end];
            if let Some((_, v)) = args.iter().find(|(n, _)| *n == name) {
                let from = out.len();
                let _ = write!(out, "{v}");
                if rtl {
                    crate::bidi::isolate(&mut out, from);
                }
                rest = &r[end + 2..];
                continue;
            }
        }
        out.push_str(&r[..1]);
        rest = &r[1..];
    }
    say(&mut out, rest);
    if arrows {
        crate::bidi::read_rtl(&mut out);
    }
    out
}

/// Un texto que se puede guardar en una constante:
/// `const EMPTY: Text = Text::new("Nothing");`. Se escribe con `{}` y se
/// presta como `&str` (`&EMPTY`) en el idioma activo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    key: u32,
    en: &'static str,
}

impl Text {
    pub const fn new(en: &'static str) -> Text {
        Text { key: key("", en), en }
    }

    /// Con contexto, cuando el mismo inglés dice dos cosas (`"Done"` de una
    /// tarea y de un editor).
    pub const fn ctx(ctx: &'static str, en: &'static str) -> Text {
        Text { key: key(ctx, en), en }
    }

    /// El del idioma activo.
    pub fn get(self) -> &'static str {
        tr(self.key, self.en)
    }

    /// El de un idioma en concreto (el buscador mira en varios).
    pub fn get_in(self, l: Lang) -> &'static str {
        lookup(l, self.key).map_or(self.en, |(_, s)| s)
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.get()
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.get())
    }
}

// ------------------------------------------------------------- qué idioma

/// Qué idioma toca (spec de D147, 3): el elegido; si no, el de Rusty Files
/// si fija uno; si no, el de Windows.
pub fn resolve(chosen: Option<Lang>, rusty_files: Option<Lang>, windows: Lang) -> Lang {
    chosen.or(rusty_files).unwrap_or(windows)
}

/// El idioma que pone Rusty Files, si pone alguno (D403). `look` es el de su
/// `look.json`, que es siempre uno concreto, y solo cuenta si se sigue su
/// aspecto y Notchi lo tiene; `fixed`, el que tiene elegido en sus ajustes. Un
/// inglés que nadie eligió puede ser que Rusty Files no tenga el de Windows:
/// entonces decide Windows, que da inglés igual si de verdad lo es.
pub fn from_rusty(follows: bool, look: Option<&str>, fixed: Option<Lang>) -> Option<Lang> {
    let Some(tag) = look.filter(|_| follows) else {
        return fixed;
    };
    Lang::from_tag(tag).filter(|l| *l != Lang::EN || fixed.is_some())
}

/// El idioma fijo que tiene Rusty Files en su `settings.toml`, si tiene uno:
/// la línea `language = "es-ES"` de arriba del todo (antes de cualquier
/// `[tabla]`). `"system"`, una línea que falta o un archivo raro dan `None`;
/// un idioma que Notchi no tiene, el inglés (como complemento, el de su
/// anfitrión o el inglés, no el de Windows).
#[cfg(test)]
pub fn rusty_files_lang(settings_toml: &str) -> Option<Lang> {
    crate::addon::fixed(crate::addon::rusty_files_value(settings_toml, "language")).map(|c| Lang::from_tag(c).unwrap_or(Lang::EN))
}

/// El idioma elegido en los ajustes (`language_chosen`, `language`), si lo
/// hay y Notchi lo tiene; una etiqueta desconocida (de una versión más
/// nueva) cuenta como "Sistema".
pub fn chosen(chosen: bool, tag: &str) -> Option<Lang> {
    if chosen {
        Lang::from_tag(tag)
    } else {
        None
    }
}

/// Los idiomas de la lista "Idioma" de Configuración, tras "Sistema":
/// ordenados por su nombre en inglés.
pub fn menu() -> Vec<Lang> {
    let mut v: Vec<Lang> = Lang::all().collect();
    v.sort_by_key(|l| l.english_name());
    v
}

/// Qué posición de la lista "Idioma" tiene lo guardado: 0 es "Sistema".
pub fn choice_index(chosen_flag: bool, tag: &str) -> usize {
    chosen(chosen_flag, tag)
        .and_then(|l| menu().iter().position(|m| *m == l))
        .map_or(0, |i| i + 1)
}

/// Lo que se guarda al elegir la opción `i` de la lista "Idioma":
/// (`language_chosen`, `language`). "Sistema" deja la etiqueta que hubiera.
pub fn from_choice(i: usize, current: &str) -> (bool, String) {
    match i.checked_sub(1).and_then(|j| menu().get(j).copied()) {
        Some(l) => (true, l.tag().to_string()),
        None => (false, current.to_string()),
    }
}

// ------------------------------------------------------------- números

/// Un número con decimales con los formatos de ahora (`core::locale`, D173):
/// coma en español (`1,5`), punto en inglés (`1.5`), o lo que diga Windows.
pub fn decimal(value: f64, decimals: usize) -> String {
    crate::locale::current().decimal(value, decimals)
}

/// `text` para siempre, para las listas de opciones, que son de textos fijos.
/// Cada texto distinto se guarda una vez: solo para los que salen de unas
/// pocas opciones, no para lo que escribe el usuario.
pub fn kept(text: String) -> &'static str {
    static KEPT: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut all = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter().find(|k| **k == text) {
        Some(k) => k,
        None => {
            let k: &'static str = Box::leak(text.into_boxed_str());
            all.push(k);
            k
        }
    }
}

/// Unos minutos: `"25 min"` (la abreviatura, del catálogo; D173), `"0:25"` o
/// `"25m"` (Medidas > Duraciones, D195).
pub fn minutes(n: u64) -> String {
    use crate::locale::Durations;
    let f = crate::locale::current();
    match f.durations {
        Durations::Words => crate::tf!("{n} min", n = f.int(n)),
        Durations::Clock => f.digits(&format!("{}:{:02}", n / 60, n % 60)),
        Durations::Letter => format!("{}m", f.int(n)),
    }
}

/// Un porcentaje con los formatos de ahora: `"50 %"` en español, con
/// espacio (D111), `"50%"` en inglés, o como lo escriba la región.
pub fn percent(n: impl Into<i64>) -> String {
    // Sin genéricos en el cuerpo: una copia por tipo de número costaba ~800
    // bytes de exe cada una (D173).
    crate::locale::current().percent(n.into())
}

// ------------------------------------------------------------- las macros

/// `t!("Clear all")` o `t!("Light", ctx = "theme")`: el texto
/// (`&'static str`) en el idioma activo. La clave se calcula al compilar.
#[macro_export]
macro_rules! t {
    ($en:literal $(,)?) => {
        $crate::i18n::tr(
            {
                const K: u32 = $crate::i18n::key("", $en);
                K
            },
            $en,
        )
    };
    ($en:literal, ctx = $ctx:literal $(,)?) => {
        $crate::i18n::tr(
            {
                const K: u32 = $crate::i18n::key($ctx, $en);
                K
            },
            $en,
        )
    };
}

/// `tf!("{n} of {total}", n = a, total = b)`: el texto del idioma activo con
/// sus marcadores con nombre sustituidos, para que cada idioma los ponga en
/// su orden. `tf!("seen {m} min ago", m)` es `m = m`. Admite `ctx = "…"`
/// detrás del texto, como [`t!`].
#[macro_export]
macro_rules! tf {
    (@arg $name:ident) => {
        $name
    };
    (@arg $name:ident = $val:expr) => {
        $val
    };
    ($en:literal, ctx = $ctx:literal $(, $name:ident $(= $val:expr)?)* $(,)?) => {
        $crate::i18n::format(
            $crate::t!($en, ctx = $ctx),
            &[$((stringify!($name), &$crate::tf!(@arg $name $(= $val)?) as &dyn ::core::fmt::Display)),*],
        )
    };
    ($en:literal $(, $name:ident $(= $val:expr)?)* $(,)?) => {
        $crate::i18n::format(
            $crate::t!($en),
            &[$((stringify!($name), &$crate::tf!(@arg $name $(= $val)?) as &dyn ::core::fmt::Display)),*],
        )
    };
}

/// `tn!("{n} item", "{n} items", n)`: la forma de plural de `n` en el idioma
/// activo (las categorías de CLDR de cada idioma, `core::plural`), con `{n}`
/// y los demás marcadores sustituidos.
#[macro_export]
macro_rules! tn {
    ($one:literal, $other:literal, $n:expr $(, $name:ident $(= $val:expr)?)* $(,)?) => {{
        let n = ($n) as u64;
        $crate::i18n::format(
            $crate::i18n::tr_plural(
                {
                    const K: u32 = $crate::i18n::key_plural("", $one, $other);
                    K
                },
                $one,
                $other,
                n,
            ),
            &[("n", &n as &dyn ::core::fmt::Display) $(, (stringify!($name), &$crate::tf!(@arg $name $(= $val)?) as &dyn ::core::fmt::Display))*],
        )
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_form_is_found_by_the_text_it_replaces() {
        let (a, b, c) = (key("", "Reminders"), key("", "Back"), key("ctx", "Reminders"));
        let mut keys = vec![a, b, c, catalog::short_key(c)];
        keys.sort();
        let entry = |i: usize| match keys[i] {
            k if k == a || k == c => Some("Recordatorios"),
            k if k == b => Some("Atrás"),
            _ => Some("Avisos"),
        };
        // La primera "Recordatorios" no tiene corta; la otra, sí.
        assert_eq!(short_in(&keys, "Recordatorios", entry), Some("Avisos"));
        assert_eq!(short_in(&keys, "Atrás", entry), None);
        assert_eq!(short_in(&keys, "Avisos", entry), None);
        // El inglés no tiene catálogo.
        let _l = scoped(Lang::EN);
        assert_eq!(short("Reminders"), None);
    }

    #[test]
    fn keys_are_fnv1a_of_the_context_and_the_english() {
        // Los mismos valores que da `tools/i18n_migrate.py`.
        assert_eq!(key("", "Clear all"), 0x6983_c84f);
        assert_eq!(key("theme", "Light"), 0xc22e_d626);
        assert_eq!(key_plural("", "{n} item", "{n} items"), 0x22c2_0c64);
        const K: u32 = key("", "Clear all");
        assert_eq!(Text::new("Clear all").key, K);
    }

    #[test]
    fn the_table_starts_with_english_and_has_spanish() {
        assert_eq!(Lang::EN.tag(), "en");
        assert_eq!(Lang::ES.tag(), "es-ES");
        assert_eq!(Lang::ES.native_name(), "Español");
        assert_eq!(Lang::ES.locale(), "es-es");
        assert_eq!(Lang::EN.locale(), "en-us");
        assert_eq!(Lang::EN.nls(), "en-US");
        assert!(!Lang::ES.rtl());
        assert_eq!(format!("{:?}", Lang::ES), "es-ES");
        assert_eq!(Lang::from_index(Lang::ES.index()), Some(Lang::ES));
        assert_eq!(Lang::from_index(200), None);
    }

    /// Las claves de texto que no da `entry`. Las de las formas cortas (D204),
    /// que solo tiene el idioma que las usa, no cuentan.
    fn lacking<'a>(keys: &[u32], entry: impl Fn(usize) -> Option<&'a str>) -> Vec<u32> {
        let short = |k: u32| keys.iter().any(|x| catalog::short_key(*x) == k);
        (0..keys.len())
            .filter(|i| entry(*i).is_none() && !short(keys[*i]))
            .map(|i| keys[i])
            .collect()
    }

    #[test]
    fn a_short_form_in_one_language_is_not_asked_of_the_rest() {
        let (a, b) = (key("", "Reminders"), key("", "Back"));
        let mut keys = vec![a, b, catalog::short_key(a)];
        keys.sort();
        let has = |mine: &[u32]| lacking(&keys, |i| mine.contains(&keys[i]).then_some("x"));
        assert!(has(&[a, b]).is_empty(), "sin corta");
        assert!(has(&[a, b, catalog::short_key(a)]).is_empty(), "con ella");
        assert_eq!(has(&[a]), [b], "un texto normal, sí");
    }

    #[test]
    fn every_language_in_the_exe_decompresses_and_never_gives_a_blank() {
        for l in Lang::all().skip(1) {
            assert!(readable(l), "{l:?} no se descomprime");
            for i in 0..KEYS.len() {
                assert!(
                    entry_of(l.0 as usize, i).is_none_or(|s| !s.trim().is_empty()),
                    "{l:?} {:08x}",
                    KEYS[i]
                );
            }
        }
        assert!(readable(Lang::EN));
        // A los automáticos les pueden faltar textos (D229; quién es cada
        // cual, en `tests/catalog.rs`); al español, el de serie, ninguno.
        assert!(lacking(&KEYS, |i| entry_of(Lang::ES.0 as usize, i)).is_empty());
    }

    /// Lo que cuesta poner un idioma por primera vez:
    /// `cargo test -p notchi-core --release -- --ignored --nocapture how_long`.
    #[test]
    #[ignore = "mide, no comprueba"]
    fn how_long_a_language_takes_to_load() {
        let mut all: Vec<(f64, &str)> = Vec::new();
        for info in LANGS.iter().skip(1) {
            let blob = info.blob.as_ref().unwrap();
            // La mejor de muchas: lo demás que haga el PC no cuenta.
            let best = (0..300).map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(load(blob).is_some());
                start.elapsed().as_secs_f64() * 1e6
            });
            all.push((best.fold(f64::MAX, f64::min), info.tag));
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mean = all.iter().map(|x| x.0).sum::<f64>() / all.len() as f64;
        println!("media {mean:.1} µs; de {:.1?} a {:.1?}", all[0], all[all.len() - 1]);
    }

    #[test]
    fn a_missing_text_falls_to_the_parent_and_then_to_english() {
        // Tres idiomas de pega: 0 el inglés, 1 el padre, 2 una variante a
        // medio traducir; la entrada 0 la tienen los dos, la 1 solo el padre,
        // la 2 ninguno.
        let entry = |l: usize, i: usize| -> Option<&'static str> {
            match (l, i) {
                (1, 0) => Some("padre 0"),
                (1, 1) => Some("padre 1"),
                (2, 0) => Some("variante 0"),
                _ => None,
            }
        };
        let parent = |l: usize| (l == 2).then_some(1);
        assert_eq!(find(2, 0, parent, entry), Some((2, "variante 0")));
        assert_eq!(find(2, 1, parent, entry), Some((1, "padre 1")));
        assert_eq!(find(2, 2, parent, entry), None, "al inglés del código");
        // Un ciclo en la tabla no cuelga.
        assert_eq!(find(2, 2, |l| Some(3 - l), entry), None);
        // Y por la API: una clave que ningún catálogo tiene da el inglés.
        let _es = scoped(Lang::ES);
        assert_eq!(tr(key("", "zzz no existe"), "zzz no existe"), "zzz no existe");
    }

    #[test]
    fn named_placeholders_are_replaced_in_any_order() {
        let (a, b) = (1, 2);
        assert_eq!(format("{n} of {total}", &[("n", &a), ("total", &b)]), "1 of 2");
        assert_eq!(format("{total}: {n}", &[("n", &a), ("total", &b)]), "2: 1");
        assert_eq!(format("{{n}} {n}", &[("n", &a)]), "{n} 1");
        assert_eq!(format("{x} {", &[("n", &a)]), "{x} {", "sin valor, como está");
        assert_eq!(format("«{q}»", &[("q", &"ñ")]), "«ñ»");
        assert_eq!(format("", &[]), "");
    }

    #[test]
    fn the_macros_translate_in_spanish_and_give_the_code_in_english() {
        assert_eq!(lang(), Lang::ES, "de serie, español");
        assert_eq!(t!("Clear all"), "Borrar todo");
        let n = 3;
        assert_eq!(tf!("Results ({n})", n), "Resultados (3)");
        assert_eq!(tn!("{n} item", "{n} items", 1), "1 elemento");
        assert_eq!(tn!("{n} item", "{n} items", 4), "4 elementos");
        assert_eq!(tn!("{n} item", "{n} items", 0), "0 elementos");
        {
            let _en = scoped(Lang::EN);
            assert_eq!(t!("Clear all"), "Clear all");
            assert_eq!(tf!("Results ({n})", n = n + 1), "Results (4)");
            assert_eq!(tn!("{n} item", "{n} items", 1), "1 item");
            assert_eq!(tn!("{n} item", "{n} items", 2), "2 items");
            std::thread::spawn(|| assert_eq!(lang(), Lang::ES, "otro hilo no lo ve"))
                .join()
                .unwrap();
        }
        assert_eq!(t!("Clear all"), "Borrar todo");
    }

    #[test]
    fn a_text_constant_follows_the_language() {
        const CLEAR: Text = Text::new("Clear all");
        fn takes(s: &str) -> String {
            s.to_string()
        }
        assert_eq!(takes(&CLEAR), "Borrar todo");
        assert_eq!(format!("{CLEAR}!"), "Borrar todo!");
        assert_eq!(CLEAR.get_in(Lang::EN), "Clear all");
        let _en = scoped(Lang::EN);
        assert_eq!(takes(&CLEAR), "Clear all");
        assert_eq!(CLEAR.get_in(Lang::ES), "Borrar todo");
    }

    #[test]
    fn tags_match_exactly_then_by_script_region_and_language() {
        let tags = [
            ("en", false),
            ("de-DE", false),
            ("en-GB", true),
            ("es-419", true),
            ("es-ES", false),
            ("fil-PH", false),
            ("he-IL", false),
            ("nb-NO", false),
            ("pt-BR", false),
            ("pt-PT", true),
            ("sr-Cyrl", false),
            ("sr-Latn", false),
            ("zh-Hans", false),
            ("zh-Hant", false),
        ];
        let m = |t: &str| match_tag(&tags, t).map(|i| tags[i].0);
        assert_eq!(m("es-ES"), Some("es-ES"));
        assert_eq!(m("ES-es"), Some("es-ES"), "sin mirar mayúsculas");
        assert_eq!(m(" es_ES "), Some("es-ES"));
        assert_eq!(m("es"), Some("es-ES"), "el idioma solo: el que no es variante");
        assert_eq!(m("es-MX"), Some("es-419"));
        assert_eq!(m("es-419"), Some("es-419"));
        assert_eq!(m("de-AT"), Some("de-DE"));
        assert_eq!(m("de"), Some("de-DE"));
        assert_eq!(m("en-US"), Some("en"));
        assert_eq!(m("en-GB"), Some("en-GB"));
        assert_eq!(m("en-AU"), Some("en"));
        assert_eq!(m("pt"), Some("pt-BR"));
        // Fuera de Brasil se escribe el portugués de Portugal.
        for tag in ["pt-AO", "pt-MZ", "pt-CV", "pt-GW", "pt-Latn-AO", "pt_TL"] {
            assert_eq!(m(tag), Some("pt-PT"), "{tag}");
        }
        assert_eq!(m("pt-Latn-BR"), Some("pt-BR"));
        assert_eq!(m("zh-TW"), Some("zh-Hant"));
        assert_eq!(m("zh-HK"), Some("zh-Hant"));
        assert_eq!(m("zh-Hant-HK"), Some("zh-Hant"));
        assert_eq!(m("zh-CN"), Some("zh-Hans"));
        assert_eq!(m("zh-SG"), Some("zh-Hans"));
        assert_eq!(m("zh"), Some("zh-Hans"));
        assert_eq!(m("sr-Latn-RS"), Some("sr-Latn"));
        assert_eq!(m("sr-RS"), Some("sr-Cyrl"));
        assert_eq!(m("iw"), Some("he-IL"));
        assert_eq!(m("tl"), Some("fil-PH"));
        assert_eq!(m("no"), Some("nb-NO"));
        assert_eq!(m("nn-NO"), Some("nb-NO"));
        assert_eq!(m("eu-ES"), None);
        assert_eq!(m(""), None);
        assert_eq!(m("eses"), None);
    }

    #[test]
    fn a_language_in_letters_notchi_does_not_write_is_not_that_language() {
        let m = |t: &str| Lang::from_tag(t).map(Lang::tag);
        for tag in [
            "uz-Cyrl-UZ",
            "uz-Arab-AF",
            "az-Cyrl-AZ",
            "bs-Cyrl-BA",
            "pa-Arab-PK",
            "ms-Arab-BN",
            "kk-Arab-CN",
            "kk-Latn-KZ",
            "hi-Latn-IN",
            "ru-Latn",
            "sr-Arab",
            "ja-Latn-JP",
        ] {
            assert_eq!(m(tag), None, "{tag}");
        }
        // Con la suya escrita, el mismo que sin ella, en todos.
        for l in Lang::all() {
            let primary = l.tag().split('-').next().unwrap();
            if primary != "zh" && primary != "sr" {
                let tag = format!("{primary}-{}", script_of(primary));
                assert_eq!(m(&tag), m(primary), "{tag}");
                assert!(m(&tag).is_some(), "{tag}");
            }
        }
        // Lo que va tras una letra suelta no es la escritura: aquí, las cifras.
        assert_eq!(m("ar-SA-u-nu-latn"), Some("ar"));
    }

    #[test]
    fn the_first_language_notchi_has_wins() {
        assert_eq!(negotiate(&["cy-GB", "es-ES", "en-US"]), Lang::ES);
        // El español de fuera de España, el de Latinoamérica.
        assert_eq!(negotiate(&["es-MX"]).tag(), "es-419");
        assert_eq!(negotiate(&["en-GB", "es-ES"]).tag(), "en-GB");
        assert_eq!(negotiate(&["en-US", "es-ES"]), Lang::EN);
        assert_eq!(negotiate(&["xx-YY"]), Lang::EN);
        assert_eq!(negotiate(&[]), Lang::EN);
        assert_eq!(Lang::from_tag("Es"), Some(Lang::ES), "el valor viejo de settings.json");
        // El francés de Canadá cae en el de Francia, que es el que hay.
        let fr = Lang::from_tag("fr-FR").expect("el francés va en el exe");
        assert_eq!(fr.tag(), "fr-FR");
        assert_eq!(negotiate(&["fr-CA", "en-US"]), fr);
        assert_eq!(negotiate(&["cy-GB", "fr-BE", "es-ES"]), fr);
    }

    /// Los códigos que Rusty Files puede dar en `language` y en `--lang`
    /// (`Lang::code` y sus `locales/`, 2026-12-23).
    #[rustfmt::skip]
    const RUSTY_FILES: [&str; 49] = [
        "en", "tr", "af", "ar", "be-BY", "bg", "ca", "cs-CZ", "da", "de-DE", "el", "en-GB", "es-419", "es-ES", "fa-IR",
        "fi-FI", "fil-PH", "fr-FR", "he-IL", "hi-IN", "hr-HR", "hu-HU", "hy-AM", "id-ID", "it-IT", "ja-JP", "ka", "km-KH",
        "ko-KR", "lt-LT", "lv-LV", "ms-MY", "nb-NO", "nl-NL", "pl-PL", "pt-BR", "pt-PT", "ro-RO", "ru-RU", "sk-SK", "sq-AL",
        "sr-Cyrl", "sv-SE", "ta", "th-TH", "uk-UA", "vi", "zh-Hans", "zh-Hant",
    ];

    #[test]
    fn notchi_speaks_every_language_of_rusty_files() {
        // Como complemento nunca cae a otro idioma que el de su anfitrión.
        for code in RUSTY_FILES {
            let l = Lang::from_tag(code).unwrap_or_else(|| panic!("falta {code}"));
            assert_eq!(l.tag(), code);
            assert_eq!(rusty_files_lang(&format!("language = \"{code}\"\n")), Some(l));
        }
    }

    #[test]
    fn real_windows_lists_give_a_language_their_user_reads() {
        // Como las da Windows: el idioma de la pantalla y los de reserva.
        for (list, want) in [
            (&["es-ES"][..], "es-ES"),
            (&["es-MX", "en-US"], "es-419"),
            (&["ca-ES", "es-ES"], "ca"),
            (&["ca-ES-valencia", "es-ES"], "ca"),
            (&["eu-ES", "es-ES", "fr-FR"], "eu-ES"),
            (&["gl-ES", "es-ES"], "gl-ES"),
            (&["pt-PT", "en-US"], "pt-PT"),
            (&["fr-CA", "en-US"], "fr-FR"),
            (&["zh-CN"], "zh-Hans"),
            (&["zh-Hans-CN", "en-US"], "zh-Hans"),
            (&["zh-Hans-HK"], "zh-Hans"),
            (&["zh-TW", "en-US"], "zh-Hant"),
            (&["zh-Hant-HK"], "zh-Hant"),
            (&["sr-Latn-RS", "en-US"], "sr-Latn"),
            (&["sr-Cyrl-RS", "sr-Latn-RS"], "sr-Cyrl"),
            (&["sr-Cyrl-BA", "sr-Latn-RS"], "sr-Cyrl"),
            (&["bs-Latn-BA", "hr-HR"], "bs-BA"),
            (&["uz-Latn-UZ", "ru-RU"], "uz-Latn"),
            (&["az-Latn-AZ", "tr-TR"], "az-Latn"),
            (&["nn-NO", "nb-NO"], "nb-NO"),
            (&["fil-PH", "en-US"], "fil-PH"),
            (&["ar-SA", "en-US"], "ar"),
            (&["bn-IN", "en-US"], "bn-BD"),
            (&["ur-PK", "en-US"], "ur-PK"),
            // El que Notchi no tiene deja paso al siguiente, no al inglés.
            (&["lb-LU", "fr-FR", "de-DE"], "fr-FR"),
            (&["tt-RU", "ru-RU"], "ru-RU"),
            (&["ku-Arab-IQ", "ar-IQ", "en-US"], "ar"),
            (&["quz-PE", "es-PE", "en-US"], "es-419"),
            (&["cy-GB", "en-GB"], "en-GB"),
            (&["am-ET", "en-US"], "en"),
            // El dari es persa; el panyabí de Pakistán se escribe en árabe, y
            // quien lo lee no lee el de la India.
            (&["prs-AF", "en-US"], "fa-IR"),
            (&["pa-IN", "hi-IN"], "pa-IN"),
            (&["pa-Arab-PK", "ur-PK", "en-US"], "ur-PK"),
            // Lo mismo con cualquier idioma en otras letras.
            (&["uz-Cyrl-UZ", "ru-RU"], "ru-RU"),
            (&["az-Cyrl-AZ", "az-Latn-AZ"], "az-Latn"),
            (&["bs-Cyrl-BA", "sr-Cyrl-BA"], "sr-Cyrl"),
            (&["pt-AO", "en-US"], "pt-PT"),
            (&["pt-BR", "en-US"], "pt-BR"),
        ] {
            assert_eq!(negotiate(list).tag(), want, "{list:?}");
        }
    }

    #[test]
    fn the_installer_texts_do_not_take_room_in_the_exe() {
        // Están en los catálogos para traducirlos; la app no los enseña.
        let t = crate::first_run::ALSO_DELETE_DATA;
        assert_eq!(t.key, key("installer", t.en));
        assert!(!KEYS.contains(&t.key));
    }

    #[test]
    fn french_has_its_plurals_and_numbers() {
        // Sin pedir textos de su catálogo, al que le pueden faltar (D229).
        let fr = Lang::from_tag("fr-FR").unwrap();
        assert!(readable(fr));
        let _fr = scoped(fr);
        // En francés el 0 y el 1 van en singular; el millón exacto, con «de».
        let entry = ["", "{n} élément", "", "", "{n} d’éléments", "{n} éléments"].join(&catalog::PLURAL_SEP.to_string());
        let say = |n: u64| format(catalog::plural_form(&entry, plural::category(fr.plural(), n).index()), &[("n", &n)]);
        assert_eq!(say(0), "0 élément");
        assert_eq!(say(1), "1 élément");
        assert_eq!(say(2), "2 éléments");
        assert_eq!(say(1_000_000), "1000000 d’éléments");
        assert_eq!(decimal(1.5, 1), "1,5");
        assert_eq!(percent(50), "50\u{a0}%");
    }

    #[test]
    fn the_values_go_where_each_template_says() {
        let say = |template: &str| format(template, &[("n", &3), ("total", &8)]);
        assert_eq!(say("{n} of {total} today"), "3 of 8 today");
        // Con los trozos pegados salía "3 / 8 今日" y "3 पैकी 8 आज".
        assert_eq!(say("今日 {n}/{total}"), "今日 3/8");
        assert_eq!(say("आज {total} पैकी {n}"), "आज 8 पैकी 3");
    }

    #[test]
    fn a_damaged_block_leaves_its_language_without_texts() {
        let texts: Vec<String> = KEYS.iter().map(|k| format!("texto {k:08x}")).collect();
        let raw = catalog::pack(&texts).unwrap();
        let blob = |data: Vec<u8>, raw_len: usize| Blob {
            data: Vec::leak(data),
            raw_len,
        };
        let good = crate::lz::compress(&raw);
        let (ends, body) = load(&blob(good.clone(), raw.len())).expect("el bueno se lee");
        assert_eq!(catalog::entry(&ends, &body, 0), Some(texts[0].as_str()));
        // Lo que no se descomprime: cortado, con bytes de más o de otro tamaño.
        assert!(load(&blob(good[..good.len() - 1].to_vec(), raw.len())).is_none());
        assert!(load(&blob([&good[..], &[0]].concat(), raw.len())).is_none());
        assert!(load(&blob(good, raw.len() - 1)).is_none());
        assert!(load(&blob(Vec::new(), raw.len())).is_none());
        // Y lo que sí, pero no es un catálogo: con una entrada menos, sin el
        // último final o con bytes que no son UTF-8.
        let packed = |raw: Vec<u8>| load(&blob(crate::lz::compress(&raw), raw.len()));
        assert!(packed(catalog::pack(&texts[1..]).unwrap()).is_none());
        assert!(packed(raw[..raw.len() - 1].to_vec()).is_none());
        let mut broken = raw;
        broken[0] = 0xff;
        assert!(packed(broken).is_none());
    }

    #[test]
    fn the_chosen_one_wins_then_rusty_files_then_windows() {
        assert_eq!(resolve(Some(Lang::EN), Some(Lang::ES), Lang::ES), Lang::EN);
        assert_eq!(resolve(None, Some(Lang::ES), Lang::EN), Lang::ES);
        assert_eq!(resolve(None, None, Lang::ES), Lang::ES);
        assert_eq!(resolve(None, None, Lang::EN), Lang::EN);
        assert_eq!(chosen(true, "es-ES"), Some(Lang::ES));
        assert_eq!(chosen(false, "es-ES"), None);
        assert_eq!(chosen(true, "xx-YY"), None, "una etiqueta desconocida es Sistema");
    }

    #[test]
    fn following_rusty_files_never_loses_a_language_that_windows_has() {
        // Lo que da "Sistema": con qué se sigue, el idioma del `look.json`, el
        // fijo de Rusty Files y la lista de Windows.
        let of = |follows, look, fixed: Option<&str>, windows: &[&str]| {
            let rusty = from_rusty(follows, look, fixed.and_then(Lang::from_tag));
            resolve(None, rusty, negotiate(windows))
        };
        let lang = |tag: &str| Lang::from_tag(tag).unwrap();
        let galician = ["gl-ES", "es-ES"];
        // Rusty Files no tiene el gallego y acaba en inglés: gana Windows.
        assert_eq!(of(true, Some("en"), None, &galician), lang("gl-ES"));
        assert_eq!(of(true, Some("en-US"), None, &["eu-ES"]), lang("eu-ES"));
        // El inglés elegido a propósito, o el de Windows, sí.
        assert_eq!(of(true, Some("en"), Some("en-US"), &galician), lang("en-US"));
        assert_eq!(of(true, Some("en"), None, &["en-US"]), lang("en-US"));
        assert_eq!(of(true, Some("en"), None, &["en-GB"]), lang("en-GB"));
        // Otro que Notchi tiene, el de Rusty Files; uno que no, el de Windows.
        assert_eq!(of(true, Some("tr"), None, &galician), lang("tr-TR"));
        assert_eq!(of(true, Some("tlh"), None, &galician), lang("gl-ES"));
        // Sin seguirlo, o sin archivo, como antes: solo cuenta el fijo.
        for (follows, look) in [(false, Some("tr")), (false, Some("en")), (true, None), (false, None)] {
            assert_eq!(of(follows, look, None, &galician), lang("gl-ES"));
            assert_eq!(of(follows, look, Some("de"), &galician), lang("de-DE"));
        }
    }

    #[test]
    fn rusty_files_settings_give_a_language_only_when_it_is_fixed() {
        assert_eq!(rusty_files_lang("theme = \"dark\"\nlanguage = \"es-ES\"\n"), Some(Lang::ES));
        assert_eq!(rusty_files_lang("language = \"es-419\"").unwrap().tag(), "es-419");
        // Uno que Notchi no tiene: el inglés, no el de Windows.
        assert_eq!(rusty_files_lang("language = \"xx-YY\"\r\n"), Some(Lang::EN));
        assert_eq!(rusty_files_lang("language = \"system\""), None);
        assert_eq!(rusty_files_lang("language = \"\""), None);
        assert_eq!(rusty_files_lang("languages = 3\n"), None);
        assert_eq!(rusty_files_lang(""), None);
        // Uno dentro de una tabla no es el idioma de la app.
        assert_eq!(rusty_files_lang("[viewer]\nlanguage = \"es\"\n"), None);
    }

    #[test]
    fn the_language_list_round_trips_and_is_sorted_by_english_name() {
        let menu = menu();
        assert_eq!(menu.len(), LANG_COUNT);
        let names: Vec<&str> = menu.iter().map(|l| l.english_name()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        assert_eq!(choice_index(false, "es-ES"), 0);
        assert_eq!(choice_index(true, "xx-YY"), 0);
        for (i, l) in menu.iter().enumerate() {
            let (chosen_flag, tag) = from_choice(i + 1, "es-ES");
            assert_eq!((chosen_flag, tag.as_str()), (true, l.tag()));
            assert_eq!(choice_index(chosen_flag, &tag), i + 1);
        }
        assert_eq!(
            from_choice(0, "xx-YY"),
            (false, "xx-YY".to_string()),
            "Sistema conserva la etiqueta"
        );
    }

    #[test]
    fn decimals_and_percents_follow_the_language() {
        assert_eq!(decimal(1.5, 1), "1,5");
        assert_eq!(percent(50), "50 %");
        let _en = scoped(Lang::EN);
        assert_eq!(decimal(1.5, 1), "1.5");
        assert_eq!(decimal(2.0, 0), "2");
        assert_eq!(percent(50), "50%");
    }

    #[test]
    fn minutes_are_written_three_ways() {
        use crate::locale::{Durations, Formats, Overrides};
        for (durations, short, long) in [
            (Durations::Words, "25 min", "90 min"),
            (Durations::Clock, "0:25", "1:30"),
            (Durations::Letter, "25m", "90m"),
        ] {
            let _f = crate::locale::scoped(Formats::es_es().with_overrides(&Overrides {
                durations,
                ..Default::default()
            }));
            assert_eq!((minutes(25), minutes(90)), (short.into(), long.into()));
        }
    }
}
