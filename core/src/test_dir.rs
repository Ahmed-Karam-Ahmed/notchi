//! Carpetas de las pruebas, dentro de la temporal: cada una borra la suya.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Una carpeta vacía y propia. Se borra al salir de la prueba, también si
/// falla: por eso no se borra a mano al final. Hay que guardarla en una
/// variable mientras se usa.
pub struct TestDir(PathBuf);

impl TestDir {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("notchi-core-test-{name}-{}-{n}", std::process::id()));
        // Un número de proceso se repite: puede haber una de otro día.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

mod tests {
    use super::*;

    #[test]
    fn a_test_folder_goes_away_when_the_test_ends() {
        let dir = TestDir::new("propia");
        let other = TestDir::new("propia");
        assert_ne!(*dir, *other, "dos con el mismo nombre no se pisan");
        std::fs::create_dir(dir.join("dentro")).unwrap();
        std::fs::write(dir.join("dentro").join("a.json"), "{}").unwrap();
        let path = dir.to_path_buf();
        assert!(path.is_dir());
        drop(dir);
        assert!(!path.exists() && other.is_dir());
    }

    #[test]
    fn a_test_folder_goes_away_when_the_test_fails() {
        let path = std::sync::Mutex::new(PathBuf::new());
        let failed = std::panic::catch_unwind(|| {
            let dir = TestDir::new("falla");
            std::fs::write(dir.join("a.json"), "{}").unwrap();
            *path.lock().unwrap() = dir.to_path_buf();
            // Como un `assert!` que falla, sin ensuciar la salida.
            std::panic::resume_unwind(Box::new("falla"));
        });
        assert!(failed.is_err());
        let path = path.into_inner().unwrap_or_else(|p| p.into_inner());
        assert!(path.file_name().is_some() && !path.exists());
    }

    #[test]
    fn every_test_of_core_uses_one() {
        // Una carpeta hecha a mano se queda si la prueba falla o se olvida.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut left = vec![root.join("src"), root.join("tests")];
        let mut seen = 0;
        while let Some(dir) = left.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    left.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("test_dir.rs") {
                    seen += 1;
                    let text = std::fs::read_to_string(&p).unwrap();
                    assert!(!text.contains("temp_dir()"), "{}: usa `TestDir`", p.display());
                }
            }
        }
        assert!(seen > 50, "no ha mirado los archivos de `core`");
    }
}
