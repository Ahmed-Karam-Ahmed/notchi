//! El archivo de las reglas (D186): `rules\rules.json` en los datos de
//! Notchi. Se lee al arrancar y se escribe al cambiar una regla en
//! Configuración; nadie lo vigila. Es entrada hostil: se lee acotado y lo
//! entiende `notchi_core::rules`.

use notchi_core::rules::{self, FileError, Loaded, Rule, FILE_MAX};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Las reglas y lo que pasó al leerlas.
#[derive(Debug, Default, PartialEq)]
pub struct RulesFile {
    pub rules: Vec<Rule>,
    pub problem: Option<Problem>,
}

/// Por qué no están todas las del archivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No se pudo leer: no hay ninguna.
    File(FileError),
    /// Estas no se entendieron.
    Skipped(usize),
}

fn dir() -> PathBuf {
    crate::paths::data_dir().join("rules")
}

pub fn load() -> RulesFile {
    load_from(&dir())
}

/// Guarda las reglas. Si el archivo de antes no se entendió entero
/// (`problem`), queda su copia al lado (`free_copy`); sin copia no se pisa.
pub fn save(rules: &[Rule], problem: Option<Problem>) -> std::io::Result<()> {
    save_to(&dir(), rules, problem)
}

/// Las copias de archivos que no se entendieron; llenas, la última se pisa.
const BAD_MAX: usize = 9;

/// `rules.bad.json`, `rules.bad-2.json`… el primero sin usar.
fn free_copy(dir: &Path) -> PathBuf {
    let name = |n| match n {
        1 => dir.join("rules.bad.json"),
        n => dir.join(format!("rules.bad-{n}.json")),
    };
    (1..BAD_MAX).map(name).find(|p| !p.exists()).unwrap_or_else(|| name(BAD_MAX))
}

fn load_from(dir: &Path) -> RulesFile {
    let read = match std::fs::File::open(dir.join("rules.json")) {
        // Sin archivo, los ejemplos, apagados.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return RulesFile {
                rules: rules::examples(),
                problem: None,
            }
        }
        Err(_) => Err(FileError::Broken),
        Ok(f) => {
            let mut bytes = Vec::new();
            match f.take(FILE_MAX as u64 + 1).read_to_end(&mut bytes) {
                Ok(_) => rules::read(&bytes),
                Err(_) => Err(FileError::Broken),
            }
        }
    };
    match read {
        Ok(Loaded { rules, skipped }) => RulesFile {
            rules,
            problem: (skipped > 0).then_some(Problem::Skipped(skipped)),
        },
        Err(e) => RulesFile {
            rules: Vec::new(),
            problem: Some(Problem::File(e)),
        },
    }
}

fn save_to(dir: &Path, rules: &[Rule], problem: Option<Problem>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file = dir.join("rules.json");
    if problem.is_some() {
        match std::fs::copy(&file, free_copy(dir)) {
            // Lo borraron a mano: no hay nada que guardar.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            r => drop(r?),
        }
    }
    notchi_core::store::write_bytes_atomic(&file, rules::write(rules).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("notchi-rules-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn without_a_file_the_examples_come_out_off_and_nothing_is_written() {
        let d = temp("none");
        let r = load_from(&d);
        assert_eq!((r.rules, r.problem), (rules::examples(), None));
        assert!(!d.join("rules.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_is_saved_comes_back() {
        let d = temp("back");
        let mut list = rules::examples();
        list[0].on = true;
        save_to(&d, &list, None).unwrap();
        assert_eq!(load_from(&d).rules, list);
        assert!(!d.join("rules.bad.json").exists());
        // Vaciar la lista es una elección: los ejemplos no vuelven.
        save_to(&d, &[], None).unwrap();
        assert_eq!(load_from(&d), RulesFile::default());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copies_have_an_end() {
        let d = temp("many");
        for i in 0..BAD_MAX + 3 {
            std::fs::write(d.join("rules.json"), format!("roto {i}")).unwrap();
            save_to(&d, &[], Some(Problem::File(FileError::Broken))).unwrap();
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), BAD_MAX + 1);
        let last = std::fs::read_to_string(d.join(format!("rules.bad-{BAD_MAX}.json"))).unwrap();
        assert_eq!(last, format!("roto {}", BAD_MAX + 2), "la última copia es la más nueva");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_broken_file_removed_by_hand_does_not_stop_saving() {
        let d = temp("gone");
        std::fs::write(d.join("rules.json"), "roto").unwrap();
        let r = load_from(&d);
        std::fs::remove_file(d.join("rules.json")).unwrap();
        save_to(&d, &rules::examples(), r.problem).unwrap();
        assert_eq!(load_from(&d).rules, rules::examples());
        assert!(!d.join("rules.bad.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_is_not_understood_runs_nothing_and_is_kept() {
        let d = temp("bad");
        let file = d.join("rules.json");
        for (bytes, why) in [
            (b"{\"rules\":".to_vec(), FileError::Broken),
            (b"{}".to_vec(), FileError::Foreign),
            (vec![b' '; FILE_MAX + 1], FileError::TooBig),
        ] {
            std::fs::write(&file, &bytes).unwrap();
            let r = load_from(&d);
            assert_eq!((r.rules.len(), r.problem), (0, Some(Problem::File(why))));
            save_to(&d, &rules::examples(), r.problem).unwrap();
        }
        // Cada uno con su copia: el segundo no pisa la del primero.
        let bad = |n: &str| std::fs::read(d.join(n)).unwrap();
        assert_eq!(bad("rules.bad.json"), b"{\"rules\":");
        assert_eq!(bad("rules.bad-2.json"), b"{}");
        assert_eq!(bad("rules.bad-3.json").len(), FILE_MAX + 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
