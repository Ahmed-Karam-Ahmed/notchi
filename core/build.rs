//! Los catálogos de idiomas dentro del exe (internacionalización, fase 1;
//! D168, D171). Lee `locales/_langs.json` (la tabla de idiomas) y cada
//! `locales/<etiqueta>.json` (clave → texto, o clave → formas de plural), y
//! escribe en `OUT_DIR`:
//!
//! - `catalog.rs`, que incluye `i18n`: la tabla de idiomas (`LANGS`, el
//!   inglés primero y luego los que tienen catálogo, por etiqueta) y la de
//!   claves, ordenada, común a todos (`KEYS`);
//! - `<etiqueta>.lz`, el bloque de cada idioma (`catalog.rs`) comprimido con
//!   `lz.rs`.
//!
//! Cada bloque se descomprime y se compara con el original antes de
//! aceptarlo: un idioma que no se puede leer no llega a un exe. Cualquier
//! cosa rara en los archivos para la compilación con su motivo.

// `plural_form` es solo del exe.
#[allow(dead_code)]
#[path = "src/catalog.rs"]
mod catalog;
#[path = "src/lz.rs"]
mod lz;

use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

struct Row {
    tag: String,
    native: String,
    english: String,
    plural: String,
    rtl: bool,
    parent: Option<String>,
    nls: String,
    dwrite: String,
}

fn fail(msg: String) -> ! {
    panic!("catálogos de idiomas: {msg}");
}

fn text(v: &Value, what: &str) -> String {
    v.as_str()
        .map(str::to_string)
        .unwrap_or_else(|| fail(format!("{what}: falta o no es texto")))
}

fn rows(path: &Path) -> Vec<Row> {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    let v: Value = serde_json::from_str(&src).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    let list = v.as_array().unwrap_or_else(|| fail("_langs.json no es una lista".into()));
    let mut seen = BTreeSet::new();
    list.iter()
        .map(|r| {
            let tag = text(&r["tag"], "tag");
            if !seen.insert(tag.clone()) {
                fail(format!("{tag} sale dos veces en _langs.json"));
            }
            let opt = |k: &str| r.get(k).map(|v| text(v, k));
            Row {
                native: text(&r["native"], &format!("{tag}.native")),
                english: text(&r["english"], &format!("{tag}.english")),
                plural: text(&r["plural"], &format!("{tag}.plural")),
                rtl: r.get("rtl").and_then(Value::as_bool).unwrap_or(false),
                parent: opt("parent"),
                nls: opt("nls").unwrap_or_else(|| tag.clone()),
                dwrite: opt("dwrite").unwrap_or_else(|| tag.to_ascii_lowercase()),
                tag,
            }
        })
        .collect()
}

fn check_text(tag: &str, key: &str, s: &str) {
    if s.is_empty() {
        fail(format!("{tag}.json: {key} está vacía (si no está traducida, se quita)"));
    }
    if s.contains(catalog::END) || s.contains(catalog::PLURAL_SEP) {
        fail(format!("{tag}.json: {key} lleva un carácter de control prohibido"));
    }
}

/// Las entradas de un catálogo: clave → texto ya listo para el bloque.
fn catalog_entries(tag: &str, path: &Path) -> BTreeMap<u32, String> {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    let v: Map<String, Value> = serde_json::from_str(&src).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    let mut out = BTreeMap::new();
    for (k, v) in v {
        if k.len() != 8 || !k.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            fail(format!("{tag}.json: la clave {k:?} no son 8 hexadecimales en minúscula"));
        }
        let key = u32::from_str_radix(&k, 16).unwrap_or_else(|_| fail(format!("{tag}.json: clave {k}")));
        let entry = match &v {
            Value::String(s) => {
                check_text(tag, &k, s);
                s.clone()
            }
            // Un texto con su forma corta (D204): dos entradas.
            Value::Object(forms) if forms.contains_key("text") => {
                let normal = text(&v["text"], &format!("{tag}.json: {k}.text"));
                let short = text(&v["short"], &format!("{tag}.json: {k}.short"));
                check_text(tag, &k, &normal);
                check_text(tag, &k, &short);
                if forms.len() != 2 || !catalog::short_fits(&normal, &short) {
                    fail(format!(
                        "{tag}.json: {k}: solo lleva \"text\" y \"short\", más corta, sin marcadores ni espacios de más"
                    ));
                }
                if out.insert(catalog::short_key(key), short).is_some() {
                    fail(format!("{tag}.json: la forma corta de {k} choca con otra clave"));
                }
                normal
            }
            Value::Object(forms) => {
                for name in forms.keys() {
                    if !CATEGORIES.contains(&name.as_str()) {
                        fail(format!("{tag}.json: {k} tiene una forma de plural desconocida: {name}"));
                    }
                }
                if !forms.contains_key("other") {
                    fail(format!("{tag}.json: {k} es un plural sin la forma \"other\""));
                }
                let parts: Vec<String> = CATEGORIES
                    .iter()
                    .map(|c| match forms.get(*c) {
                        Some(f) => {
                            let s = text(f, &format!("{tag}.json: {k}.{c}"));
                            check_text(tag, &k, &s);
                            s
                        }
                        None => String::new(),
                    })
                    .collect();
                parts.join(&catalog::PLURAL_SEP.to_string())
            }
            _ => fail(format!("{tag}.json: {k} no es un texto ni un plural")),
        };
        if out.insert(key, entry).is_some() {
            fail(format!("{tag}.json: {k} choca con una forma corta"));
        }
    }
    out
}

/// Las claves de los textos del instalador (`core/src/first_run.rs`): se
/// traducen con los demás, pero la app no los enseña y no van en el exe.
fn installer_keys(path: &Path) -> BTreeSet<u32> {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    let v: Map<String, Value> = serde_json::from_str(&src).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    v.iter()
        .filter(|(_, e)| e["ctx"] == "installer")
        .filter_map(|(k, _)| u32::from_str_radix(k, 16).ok())
        .collect()
}

fn rust_str(s: &str) -> String {
    format!("{s:?}")
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = manifest.join("..").join("locales");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=../locales");
    println!("cargo:rerun-if-changed=src/lz.rs");
    println!("cargo:rerun-if-changed=src/catalog.rs");

    let all = rows(&dir.join("_langs.json"));
    // Los catálogos que hay en la carpeta; cada uno tiene que tener su fila.
    let mut files = BTreeSet::new();
    for e in std::fs::read_dir(&dir).unwrap_or_else(|e| fail(format!("{}: {e}", dir.display()))) {
        let name = e.unwrap().file_name().to_string_lossy().to_string();
        if let Some(tag) = name.strip_suffix(".json") {
            if !tag.starts_with('_') {
                if !all.iter().any(|r| r.tag == tag) {
                    fail(format!("{name} no tiene fila en _langs.json"));
                }
                if tag == "en" {
                    fail("en.json no debe existir: el inglés es el texto del código".into());
                }
                files.insert(tag.to_string());
            }
        }
    }
    // Una fila sin su archivo es un idioma que desaparecería del exe callando.
    if let Some(r) = all.iter().find(|r| r.tag != "en" && !files.contains(&r.tag)) {
        fail(format!("falta {0}.json: {0} tiene fila en _langs.json", r.tag));
    }
    if !files.contains("es-ES") {
        fail("falta es-ES.json: el español es el idioma de serie".into());
    }
    let en = all
        .iter()
        .find(|r| r.tag == "en")
        .unwrap_or_else(|| fail("falta la fila de en".into()));
    let mut langs: Vec<&Row> = vec![en];
    langs.extend(all.iter().filter(|r| r.tag != "en"));

    let installer = installer_keys(&dir.join("_source.json"));
    let catalogs: Vec<BTreeMap<u32, String>> = langs[1..]
        .iter()
        .map(|r| {
            let mut c = catalog_entries(&r.tag, &dir.join(format!("{}.json", r.tag)));
            c.retain(|k, _| !installer.contains(k));
            c
        })
        .collect();
    let keys: Vec<u32> = catalogs
        .iter()
        .flat_map(|c| c.keys().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut blobs = Vec::new();
    for (r, cat) in langs[1..].iter().zip(&catalogs) {
        let entries: Vec<String> = keys.iter().map(|k| cat.get(k).cloned().unwrap_or_default()).collect();
        let raw = catalog::pack(&entries).unwrap_or_else(|| fail(format!("{}: un texto lleva el final de entrada", r.tag)));
        let comp = lz::compress(&raw);
        // El seguro: lo que se mete en el exe se lee igual que el original.
        if lz::decompress(&comp, raw.len()).as_deref() != Some(&raw[..]) {
            fail(format!("{}: el bloque comprimido no vuelve a dar el original", r.tag));
        }
        let raw_len = raw.len();
        let (ends, body) = catalog::split(raw, keys.len()).unwrap_or_else(|| fail(format!("{}: bloque mal formado", r.tag)));
        for (i, k) in keys.iter().enumerate() {
            if catalog::entry(&ends, &body, i) != cat.get(k).map(String::as_str) {
                fail(format!("{}: la entrada {k:08x} no se lee como se escribió", r.tag));
            }
        }
        std::fs::write(out_dir.join(format!("{}.lz", r.tag)), &comp).unwrap();
        blobs.push(raw_len);
    }

    let index = |tag: &str| langs.iter().position(|r| r.tag == tag);
    let mut code = String::new();
    writeln!(code, "// Generado por core/build.rs a partir de locales/. No se edita a mano.").unwrap();
    writeln!(code, "pub(crate) const CATALOG_FORMAT: u32 = {};", catalog::FORMAT).unwrap();
    writeln!(code, "pub(crate) const LANG_COUNT: usize = {};", langs.len()).unwrap();
    writeln!(code, "pub(crate) const ES_ES: u8 = {};", index("es-ES").unwrap()).unwrap();
    writeln!(code, "pub(crate) static LANGS: [LangInfo; LANG_COUNT] = [").unwrap();
    for (i, r) in langs.iter().enumerate() {
        let parent = match r.parent.as_deref().and_then(index) {
            Some(p) => format!("Some({p})"),
            None => "None".into(),
        };
        let blob = if i == 0 {
            "None".to_string()
        } else {
            let raw = blobs[i - 1];
            format!(
                "Some(Blob {{ data: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{}.lz\")), raw_len: {raw} }})",
                r.tag
            )
        };
        writeln!(
            code,
            "    LangInfo {{ tag: {}, native: {}, english: {}, rtl: {}, dwrite: {}, nls: {}, plural: crate::plural::PluralRule::{}, parent: {parent}, blob: {blob} }},",
            rust_str(&r.tag),
            rust_str(&r.native),
            rust_str(&r.english),
            r.rtl,
            rust_str(&r.dwrite),
            rust_str(&r.nls),
            r.plural,
        )
        .unwrap();
    }
    writeln!(code, "];").unwrap();
    write!(code, "pub(crate) static KEYS: [u32; {}] = [", keys.len()).unwrap();
    for (i, k) in keys.iter().enumerate() {
        if i % 8 == 0 {
            code.push_str("\n    ");
        }
        write!(code, "0x{k:08x}, ").unwrap();
    }
    writeln!(code, "\n];").unwrap();
    std::fs::write(out_dir.join("catalog.rs"), code).unwrap();
}
