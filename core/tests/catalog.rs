//! Los catálogos de idiomas contra el código (internacionalización, fase 1;
//! D171).
//!
//! - `locales/_source.json` es la lista de textos que hay que traducir, y la
//!   saca este test del código: cada `t!`, `tf!`, `tn!`, `Text::new`,
//!   `Text::ctx` y los textos de las macros de la tabla de Configuración, con
//!   su clave, su inglés, su contexto y dónde sale. Si el archivo guardado no
//!   coincide, el test falla: nadie añade un texto sin que aparezca para
//!   traducir. `NOTCHI_WRITE_SOURCE=1 cargo test -p notchi-core --test
//!   catalog` lo reescribe.
//! - Cada `locales/<etiqueta>.json`: ninguna clave que no esté en el código,
//!   los mismos marcadores (`{n}`), las formas de plural que pide su idioma y
//!   sin espacios de más. Y todas las claves del código, si está revisado
//!   (`"reviewed": true` en `locales/_langs.json`): a los demás les pueden
//!   faltar, y salen en inglés (D229); las cuenta `tools/check_locales.py`,
//!   que con `--release` no deja publicar así. A una variante no le falta lo
//!   que tiene su padre.

use notchi_core::catalog::short_fits;
use notchi_core::i18n::{key, key_plural, Lang};
use notchi_core::plural::PluralRule;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Un texto del código.
#[derive(Debug, Clone, PartialEq)]
enum Source {
    Plain { en: String, ctx: String },
    Plural { one: String, other: String, ctx: String },
}

impl Source {
    fn key(&self) -> u32 {
        match self {
            Source::Plain { en, ctx } => key(ctx, en),
            Source::Plural { one, other, ctx } => key_plural(ctx, one, other),
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// El código sin su módulo de tests (`#[cfg(test)]` seguido de `mod`).
fn without_tests(src: &str) -> &str {
    let mut from = 0;
    while let Some(i) = src[from..].find("#[cfg(test)]") {
        let at = from + i;
        if src[at + 12..].trim_start().starts_with("mod ") {
            return &src[..at];
        }
        from = at + 12;
    }
    src
}

/// El valor de un literal de texto de Rust (`"…"` o `r#"…"#`), o `None` si
/// el argumento no es un literal.
fn literal(arg: &str) -> Option<String> {
    let arg = arg.trim();
    if let Some(rest) = arg.strip_prefix('r') {
        let hashes = rest.len() - rest.trim_start_matches('#').len();
        let inner = rest.get(hashes..rest.len().checked_sub(hashes)?)?;
        return inner.strip_prefix('"')?.strip_suffix('"').map(str::to_string);
    }
    let inner = arg.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut it = inner.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            'u' => {
                it.next(); // {
                let hex: String = it.by_ref().take_while(|c| *c != '}').collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            '\n' => {
                while it.peek().is_some_and(|c| c.is_whitespace()) {
                    it.next();
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Desde `i` (dentro de un literal que empieza ahí), la posición tras él.
fn skip_string(b: &[u8], i: usize) -> usize {
    if b[i] == b'r' {
        let mut j = i + 1;
        let mut hashes = 0;
        while b[j] == b'#' {
            hashes += 1;
            j += 1;
        }
        let mut k = j + 1;
        while k < b.len() {
            if b[k] == b'"' && (0..hashes).all(|h| b.get(k + 1 + h) == Some(&b'#')) {
                return k + 1 + hashes;
            }
            k += 1;
        }
        return b.len();
    }
    let mut k = i + 1;
    while k < b.len() && b[k] != b'"' {
        if b[k] == b'\\' {
            k += 1;
        }
        k += 1;
    }
    k + 1
}

/// Los argumentos de la llamada cuyo `(` está en `open` (texto de cada uno).
fn args_at(src: &str, open: usize) -> Vec<String> {
    let b = src.as_bytes();
    let (mut depth, mut i, mut start) = (0usize, open + 1, open + 1);
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if b[i..].starts_with(b"//") {
            i = b[i..].iter().position(|x| *x == b'\n').map_or(b.len(), |n| i + n);
            continue;
        }
        if c == b'"' || (c == b'r' && matches!(b.get(i + 1), Some(b'"' | b'#')) && !b[i - 1].is_ascii_alphanumeric()) {
            i = skip_string(b, i);
            continue;
        }
        if c == b'\'' {
            // Un carácter ('(' o '\'') o una vida ('a): se salta lo justo.
            if b.get(i + 1) == Some(&b'\\') {
                i += b[i + 2..].iter().position(|x| *x == b'\'').map_or(2, |n| n + 3);
            } else if b.get(i + 2) == Some(&b'\'') {
                i += 3;
            } else {
                i += 1;
            }
            continue;
        }
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => {
                out.push(src[start..i].trim().to_string());
                break;
            }
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push(src[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.retain(|a| !a.is_empty());
    out
}

/// En qué argumento va el inglés de cada macro de la tabla de Configuración.
const TABLE_MACROS: [(&str, usize); 20] = [
    ("switch!", 2),
    ("notice!", 1),
    ("notice_sound!", 1),
    ("notice_ms!", 1),
    ("stepper!", 2),
    ("page_switch!", 2),
    ("custom!", 2),
    ("special!", 2),
    ("link!", 2),
    ("internal!", 2),
    ("choice!", 2),
    ("slider!", 2),
    ("percent_slider!", 2),
    ("skin_color!", 1),
    ("skin_alpha!", 1),
    ("text!", 2),
    ("click!", 1),
    ("pick!", 1),
    ("limit!", 2),
    ("shown!", 2),
];

/// El `ctx = "…"` de los argumentos de `t!` o `tf!`, si lo hay.
fn ctx_of(args: &[String]) -> String {
    args.iter()
        .find_map(|a| {
            a.strip_prefix("ctx")
                .map(str::trim_start)
                .and_then(|a| a.strip_prefix('='))
                .and_then(literal)
        })
        .unwrap_or_default()
}

/// Los textos de un archivo.
fn texts_in(src: &str) -> Vec<Source> {
    let src = without_tests(src);
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        // Comentarios y literales: no son llamadas.
        if b[i..].starts_with(b"//") {
            i = b[i..].iter().position(|x| *x == b'\n').map_or(b.len(), |n| i + n);
            continue;
        }
        if b[i] == b'"' || (b[i] == b'r' && matches!(b.get(i + 1), Some(b'"' | b'#')) && (i == 0 || !b[i - 1].is_ascii_alphanumeric())) {
            i = skip_string(b, i);
            continue;
        }
        if b[i] == b'\'' {
            // Un carácter ('"' o '\'') o una vida ('a): se salta lo justo.
            if b.get(i + 1) == Some(&b'\\') {
                i += b[i + 2..].iter().position(|x| *x == b'\'').map_or(2, |n| n + 3);
            } else if b.get(i + 2) == Some(&b'\'') {
                i += 3;
            } else {
                i += 1;
            }
            continue;
        }
        let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        let rest = &b[i..];
        let mut found = None;
        if boundary {
            for name in ["t!(", "tf!(", "tn!(", "Text::new(", "Text::ctx("] {
                if rest.starts_with(name.as_bytes()) {
                    found = Some((name, None));
                }
            }
            for (name, at) in TABLE_MACROS {
                if rest.starts_with(name.as_bytes()) && rest.get(name.len()) == Some(&b'(') {
                    found = Some((name, Some(at)));
                }
            }
        }
        let Some((name, table_at)) = found else {
            i += 1;
            continue;
        };
        let open = i + b[i..].iter().position(|x| *x == b'(').unwrap();
        let args = args_at(src, open);
        let lit = |n: usize| args.get(n).and_then(|a| literal(a));
        let text = match (name, table_at) {
            (_, Some(at)) => lit(at).map(|en| Source::Plain { en, ctx: String::new() }),
            ("t!(" | "tf!(", _) => lit(0).map(|en| Source::Plain { en, ctx: ctx_of(&args) }),
            ("Text::new(", _) => lit(0).map(|en| Source::Plain { en, ctx: String::new() }),
            ("Text::ctx(", _) => match (lit(0), lit(1)) {
                (Some(ctx), Some(en)) => Some(Source::Plain { en, ctx }),
                _ => None,
            },
            ("tn!(", _) => match (lit(0), lit(1)) {
                (Some(one), Some(other)) => Some(Source::Plural {
                    one,
                    other,
                    ctx: String::new(),
                }),
                _ => None,
            },
            _ => None,
        };
        out.extend(text);
        i = open + 1;
    }
    out
}

/// Todos los textos del código, por clave, con los archivos donde salen.
fn sources() -> BTreeMap<u32, (Source, BTreeSet<String>)> {
    let root = root();
    let mut files = Vec::new();
    for dir in ["app/src", "core/src"] {
        rust_files(&root.join(dir), &mut files);
    }
    let mut out: BTreeMap<u32, (Source, BTreeSet<String>)> = BTreeMap::new();
    for f in files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let src = std::fs::read_to_string(&f).unwrap();
        for s in texts_in(&src) {
            let k = s.key();
            let e = out.entry(k).or_insert_with(|| (s.clone(), BTreeSet::new()));
            assert_eq!(e.0, s, "dos textos con la misma clave {k:08x}");
            e.1.insert(rel.clone());
        }
    }
    out
}

fn source_json(src: &BTreeMap<u32, (Source, BTreeSet<String>)>) -> String {
    let mut map = Map::new();
    for (k, (s, files)) in src {
        let mut o = match s {
            Source::Plain { en, ctx } => {
                let mut o = json!({ "en": en });
                if !ctx.is_empty() {
                    o["ctx"] = json!(ctx);
                }
                o
            }
            Source::Plural { one, other, ctx } => {
                let mut o = json!({ "one": one, "other": other });
                if !ctx.is_empty() {
                    o["ctx"] = json!(ctx);
                }
                o
            }
        };
        o["files"] = json!(files);
        map.insert(format!("{k:08x}"), o);
    }
    serde_json::to_string_pretty(&Value::Object(map)).unwrap() + "\n"
}

/// Los marcadores con nombre de un texto (`{n}`, sin `{{`).
fn placeholders(s: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        let r = &rest[i..];
        if r.starts_with("{{") {
            rest = &r[2..];
            continue;
        }
        match r.find('}') {
            Some(end) => {
                out.insert(r[1..end].to_string());
                rest = &r[end + 1..];
            }
            None => break,
        }
    }
    out
}

/// Los problemas de espacios de una traducción frente a su inglés.
fn spacing(en: &str, tr: &str) -> Option<&'static str> {
    if tr.trim() != tr && en.trim() == en {
        return Some("espacios al principio o al final");
    }
    if tr.contains("  ") && !en.contains("  ") {
        return Some("dos espacios seguidos");
    }
    None
}

/// Las flechas de un texto, en su orden.
fn arrows(s: &str) -> String {
    s.chars().filter(|c| ('←'..='⇿').contains(c)).collect()
}

/// Solo `tf!` vuelve las flechas: un texto fijo con una no lo haría.
#[test]
fn an_arrow_only_goes_in_a_sentence_with_values() {
    for (k, (s, _)) in sources() {
        if let Source::Plain { en, .. } = &s {
            assert!(arrows(en).is_empty() || !placeholders(en).is_empty(), "{k:08x}: {en}");
        }
    }
}

fn catalogs() -> Vec<(String, Map<String, Value>)> {
    let dir = root().join("locales");
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(tag) = name.strip_suffix(".json").filter(|t| !t.starts_with('_')) {
            let v: Map<String, Value> = serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap();
            out.push((tag.to_string(), v));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn the_source_list_matches_the_code() {
    let src = sources();
    assert!(src.len() > 300, "el recorrido no encuentra los textos ({})", src.len());
    let want = source_json(&src);
    let path = root().join("locales").join("_source.json");
    if std::env::var_os("NOTCHI_WRITE_SOURCE").is_some() {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        have == want,
        "locales/_source.json no coincide con el código: NOTCHI_WRITE_SOURCE=1 cargo test -p notchi-core --test catalog, y traduzca lo nuevo"
    );
}

/// Los catálogos con `"reviewed": true` en su fila de `_langs.json`.
fn reviewed(rows: &Value) -> BTreeSet<String> {
    let rows = rows.as_array().unwrap().iter();
    rows.filter(|r| r["reviewed"] == json!(true))
        .map(|r| r["tag"].as_str().unwrap().to_string())
        .collect()
}

fn rows() -> Value {
    serde_json::from_str(&std::fs::read_to_string(root().join("locales").join("_langs.json")).unwrap()).unwrap()
}

/// La ficha de Rusty Files dice cuántos idiomas habla Notchi (D256).
#[test]
fn the_rusty_files_entry_counts_the_languages() {
    let script = std::fs::read_to_string(root().join("tools").join("package_addon.ps1")).unwrap();
    let said = format!("In {} languages", Lang::all().count());
    assert!(script.contains(&said), "package_addon.ps1 no dice «{said}»");
}

/// El estado de cada catálogo en la tabla de `STATUS.md`.
fn states(status: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in status.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if let ["", tag, _, state, ..] = cells[..] {
            if let Some(tag) = tag.strip_prefix('`').and_then(|t| t.strip_suffix('`')) {
                out.insert(tag.to_string(), state.to_string());
            }
        }
    }
    out
}

/// `STATUS.md` es para las personas; quien manda es `_langs.json`.
#[test]
fn the_status_page_says_the_same_as_the_table() {
    let states = states(&std::fs::read_to_string(root().join("locales").join("STATUS.md")).unwrap());
    let tags: BTreeSet<String> = catalogs().into_iter().map(|(tag, _)| tag).collect();
    assert_eq!(states.keys().cloned().collect::<BTreeSet<_>>(), tags, "una fila por catálogo");
    let reviewed = reviewed(&rows());
    assert!(reviewed.contains("es-ES"), "el español está revisado");
    for (tag, state) in states {
        let want = if reviewed.contains(&tag) {
            "revisado"
        } else {
            "automática, sin revisar"
        };
        assert!(state.starts_with(want), "{tag}: «{state}», y según _langs.json: {want}");
    }
}

type Sources = BTreeMap<u32, (Source, BTreeSet<String>)>;

/// Los problemas de un catálogo; `may_lack`, a qué claves no hace falta que
/// llegue.
fn problems(tag: &str, cat: &Map<String, Value>, src: &Sources, rule: PluralRule, may_lack: impl Fn(&str) -> bool) -> Vec<String> {
    let mut bad = Vec::new();
    for k in cat.keys() {
        let known = u32::from_str_radix(k, 16).ok().is_some_and(|k| src.contains_key(&k));
        if !known {
            bad.push(format!("{tag}: {k} no está en el código (sobra)"));
        }
    }
    for (k, (s, _)) in src {
        let id = format!("{k:08x}");
        let Some(v) = cat.get(&id) else {
            if !may_lack(&id) {
                bad.push(format!("{tag}: falta {id} ({s:?})"));
            }
            continue;
        };
        // Un texto puede llevar su forma corta (D204): `{"text", "short"}`.
        let plain = v.as_str().or_else(|| v.get("text").and_then(Value::as_str));
        match (s, v) {
            (Source::Plain { en, .. }, _) if plain.is_some() => {
                let tr = plain.unwrap_or_default();
                if placeholders(en) != placeholders(tr) {
                    bad.push(format!("{tag}: {id} cambia los marcadores: «{en}» → «{tr}»"));
                }
                // En los idiomas de derecha a izquierda las vuelve el código
                // (`i18n::format`, D219): se dejan como en inglés.
                if arrows(en) != arrows(tr) {
                    bad.push(format!("{tag}: {id} cambia las flechas: «{tr}»"));
                }
                if let Some(p) = spacing(en, tr) {
                    bad.push(format!("{tag}: {id} {p}: «{tr}»"));
                }
                if v.is_object() && !v["short"].as_str().is_some_and(|s| short_fits(tr, s)) {
                    bad.push(format!("{tag}: {id} lleva una forma corta que no vale: {}", v["short"]));
                }
            }
            (Source::Plural { other, .. }, Value::Object(forms)) => {
                let want: BTreeSet<&str> = rule.categories().iter().map(|c| c.name()).collect();
                let have: BTreeSet<&str> = forms.keys().map(String::as_str).collect();
                if want != have {
                    bad.push(format!("{tag}: {id} lleva las formas {have:?} y su idioma pide {want:?}"));
                }
                for (name, f) in forms {
                    let f = f.as_str().unwrap_or_default();
                    let (ph, all) = (placeholders(f), placeholders(other));
                    // Una forma puede callarse el número ("un élément"),
                    // pero `other` lo lleva y ninguna inventa otro.
                    if !ph.is_subset(&all) || (name == "other" && ph != all) {
                        bad.push(format!("{tag}: {id}.{name} cambia los marcadores: «{f}»"));
                    }
                    if let Some(p) = spacing(other, f) {
                        bad.push(format!("{tag}: {id}.{name} {p}: «{f}»"));
                    }
                }
            }
            _ => bad.push(format!("{tag}: {id} no es del tipo del código (texto o plural)")),
        }
    }
    bad
}

#[test]
fn every_catalog_matches_the_code() {
    let src = sources();
    let reviewed = reviewed(&rows());
    let all: BTreeMap<String, Map<String, Value>> = catalogs().into_iter().collect();
    let mut bad = Vec::new();
    for (tag, cat) in &all {
        let lang = Lang::from_tag(tag)
            .filter(|l| l.tag() == tag)
            .unwrap_or_else(|| panic!("{tag}.json no está en el exe"));
        // Lo que tiene su padre, que un plural solo da con la misma regla.
        let inherits = |id: &str| {
            lang.parent().is_some_and(|p| {
                let plural = matches!(src.get(&u32::from_str_radix(id, 16).unwrap()), Some((Source::Plural { .. }, _)));
                (p == Lang::EN || all[p.tag()].contains_key(id)) && (!plural || p.plural() == lang.plural())
            })
        };
        bad.extend(problems(tag, cat, &src, lang.plural(), |id| {
            !reviewed.contains(tag) || inherits(id)
        }));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn only_a_catalog_without_review_may_lack_texts() {
    let rows = json!([{ "tag": "es-ES", "reviewed": true }, { "tag": "de-DE" }, { "tag": "ja-JP", "reviewed": false }]);
    assert_eq!(reviewed(&rows), BTreeSet::from(["es-ES".to_string()]));
    let src: Sources = texts_in(r#"t!("Clear all"); tf!("Results ({n})", n);"#)
        .into_iter()
        .map(|s| (s.key(), (s, BTreeSet::new())))
        .collect();
    let id = |en: &str| format!("{:08x}", key("", en));
    let cat = |entries: &[(&str, &str)]| -> Map<String, Value> { entries.iter().map(|(en, t)| (id(en), json!(t))).collect() };
    let half = cat(&[("Results ({n})", "Ergebnisse ({n})")]);
    let check = |c: &Map<String, Value>, may_lack| problems("de-DE", c, &src, PluralRule::One, |_| may_lack);
    assert_eq!(check(&half, true), Vec::<String>::new());
    assert_eq!(check(&half, false).len(), 1, "revisado: falta uno");
    // Lo que sí lleva se mira igual, y lo que sobra, también.
    assert_eq!(check(&cat(&[("Results ({n})", "Ergebnisse")]), true).len(), 1);
    assert_eq!(check(&cat(&[("Gone", "Weg")]), true).len(), 1);
    // Y la forma corta (D204), que nadie rellena.
    for (short, bad) in [("Leer", 0), ("{n}", 1), (" Leer", 1), ("Alles leeren", 1)] {
        let mut c = Map::new();
        c.insert(id("Clear all"), json!({ "text": "Alles leeren", "short": short }));
        assert_eq!(check(&c, true).len(), bad, "{short:?}");
    }
}

#[test]
fn the_scanner_reads_every_kind_of_call() {
    let src = r##"
        // t!("comentario")
        let a = crate::t!("Clear all");
        let b = t!("Light", ctx = "theme");
        let c = tf!("{n} of {total}", n, total = 2);
        let d = tn!("{n} item", "{n} items", n);
        const E: Text = Text::new("Back");
        const F: Text = Text::ctx("task", "Done");
        switch!("set.x", General, "Start with Windows", autostart);
        page_switch!($id, $section, "Show the page on the notch", $page);
        let g = t!(r"raw");
        let h = t!("it's \u{201c}quoted\u{201d}");
        let i = '(';
        let j = "t!(\"inside a string\")";
        #[cfg(test)]
        mod tests { fn x() { t!("test only"); } }
    "##;
    let got = texts_in(src);
    let plain = |en: &str, ctx: &str| Source::Plain {
        en: en.into(),
        ctx: ctx.into(),
    };
    assert_eq!(
        got,
        vec![
            plain("Clear all", ""),
            plain("Light", "theme"),
            plain("{n} of {total}", ""),
            Source::Plural {
                one: "{n} item".into(),
                other: "{n} items".into(),
                ctx: String::new()
            },
            plain("Back", ""),
            plain("Done", "task"),
            plain("Start with Windows", ""),
            plain("Show the page on the notch", ""),
            plain("raw", ""),
            plain("it's \u{201c}quoted\u{201d}", ""),
        ]
    );
    assert_eq!(
        placeholders("{n} of {total} {{x}}"),
        ["n", "total"].iter().map(|s| s.to_string()).collect()
    );
    assert_eq!(spacing("a", " a"), Some("espacios al principio o al final"));
    assert_eq!(spacing("a b", "a  b"), Some("dos espacios seguidos"));
    assert_eq!(spacing("a", "a"), None);
}
