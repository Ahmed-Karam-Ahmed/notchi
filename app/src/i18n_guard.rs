//! Que no quede español en el código (D147, D171): desde que el inglés es el
//! texto del código y el español va a `locales/es-ES.json`, cualquier literal
//! con letras propias del español fuera de los comentarios y de los tests es
//! un texto sin pasar al catálogo, también dentro de `t!`. Recorre `app/src`
//! y `core/src`. El banco de pintado (`elastic_tests.rs`) mira lo que se
//! pinta; esto, además, lo que ningún test llega a pintar (D203).

use std::path::{Path, PathBuf};

/// Literales que no son texto de la interfaz: palabras que se buscan en lo
/// que da Windows, no que se enseñan.
const ALLOWED: &[(&str, &str)] = &[
    ("app/src/services/bluetooth.rs", "ratón"),
    // El teclado de muestra del HUD, en la lista de lo que no se traduce.
    ("app/src/paint_bench.rs", "Español"),
    // Palabras que se buscan en los títulos de las letras de LRCLIB.
    ("core/src/lrclib.rs", "subtítulos"),
    ("core/src/lrclib.rs", "traducción"),
    ("core/src/lrclib.rs", "lời bài hát"),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.to_str().is_some_and(|x| x.ends_with(".rs") && !x.ends_with("_tests.rs")) {
            // Los `*_tests.rs` son módulos de tests en su propio archivo.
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

/// Los literales de texto que quedan fuera de los comentarios, con su línea.
fn literals(src: &str) -> Vec<(usize, String)> {
    let b: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                if b[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == '\'' && b.get(i + 2) == Some(&'\'') {
            // Un carácter suelto como '(' o '"'.
            i += 3;
        } else if c == '\'' && b.get(i + 1) == Some(&'\\') {
            while i < b.len() && !(b[i] == '\'' && i > 0 && b[i - 1] != '\\') {
                i += 1;
            }
            i += 1;
        } else if c == 'r' && (b.get(i + 1) == Some(&'"') || b.get(i + 1) == Some(&'#')) && (i == 0 || !b[i - 1].is_alphanumeric()) {
            // r"..." o r#"..."#.
            let mut j = i + 1;
            let mut hashes = 0;
            while b.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if b.get(j) != Some(&'"') {
                i += 1;
                continue;
            }
            let start = j + 1;
            let mut k = start;
            loop {
                if k >= b.len() {
                    break;
                }
                if b[k] == '"' && (0..hashes).all(|h| b.get(k + 1 + h) == Some(&'#')) {
                    break;
                }
                k += 1;
            }
            let s: String = b[start..k.min(b.len())].iter().collect();
            line += s.matches('\n').count();
            out.push((line, s));
            i = k + 1 + hashes;
        } else if c == '"' {
            let mut k = i + 1;
            while k < b.len() && b[k] != '"' {
                if b[k] == '\\' {
                    k += 1;
                }
                k += 1;
            }
            let s: String = b[i + 1..k.min(b.len())].iter().collect();
            line += s.matches('\n').count();
            out.push((line, s));
            i = k + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn looks_spanish(s: &str) -> bool {
    s.chars().any(|c| "áéíóúñÁÉÍÓÚÑ¿¡".contains(c))
}

#[test]
fn no_spanish_text_is_left_in_the_code() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for (name, dir) in [
        ("app/src", manifest.join("src")),
        ("core/src", manifest.join("..").join("core").join("src")),
    ] {
        let mut found = Vec::new();
        rust_files(&dir, &mut found);
        files.extend(found.into_iter().map(|f| (name, dir.clone(), f)));
    }
    let mut bad = Vec::new();
    for (name, dir, f) in &files {
        let rel = format!("{name}/{}", f.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"));
        if rel == "app/src/i18n_guard.rs" {
            continue;
        }
        let src = std::fs::read_to_string(f).unwrap();
        for (line, s) in literals(without_tests(&src)) {
            let allowed = ALLOWED.iter().any(|(file, word)| rel == *file && s == *word);
            if looks_spanish(&s) && !allowed {
                bad.push(format!("{rel}:{line}: \"{s}\""));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "texto en español en el código (escríbalo en inglés con t!, tf!, tn! o Text::new y su traducción en locales/es-ES.json):\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_guard_sees_inside_calls_but_not_comments_or_tests() {
    let src = "// \"comentario más\"\nlet a = t!(\"Sí\");\nlet b = Text::new(\n    \"Back\",\n);\nlet c = tf!(\"{n} more\", n = f(1));\nlet d = \"sólo\";\nlet e = '(';\nlet f = \"ok\";\n#[cfg(test)]\nmod tests {\n    const X: &str = \"Atrás\";\n}";
    let found: Vec<(usize, String)> = literals(without_tests(src)).into_iter().filter(|(_, s)| looks_spanish(s)).collect();
    assert_eq!(found, vec![(2, "Sí".to_string()), (7, "sólo".to_string())]);
    // Un `#[cfg(test)]` suelto (un campo) no corta el archivo.
    let field = "#[cfg(test)]\nfield: u8,\nlet x = \"más\";";
    assert_eq!(without_tests(field), field);
}
