//! Archivos de referencia de las pruebas de equivalencia (D600).
//! `NOTCHI_BLESS=1 cargo test -p notchi-core` los reescribe con lo que sale
//! ahora; sin ella, se comparan byte a byte.

use std::path::Path;

/// Compara `got` con `core/tests/<name>`, o lo reescribe con `NOTCHI_BLESS=1`.
pub fn check(name: &str, got: &[u8]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name);
    if std::env::var_os("NOTCHI_BLESS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}; se genera con NOTCHI_BLESS=1"));
    if want == got {
        return;
    }
    // La primera línea que difiere, para no volcar el archivo entero.
    let (w, g) = (String::from_utf8_lossy(&want), String::from_utf8_lossy(got));
    let line = w
        .split('\n')
        .zip(g.split('\n'))
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| w.split('\n').count().min(g.split('\n').count()));
    panic!(
        "{name} cambia en la línea {}:\n  referencia: {:?}\n  ahora:      {:?}\n({} bytes frente a {})",
        line + 1,
        w.split('\n').nth(line),
        g.split('\n').nth(line),
        want.len(),
        got.len()
    );
}
