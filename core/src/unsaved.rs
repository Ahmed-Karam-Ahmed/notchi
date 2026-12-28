//! Lo que no se está guardando (A80, D390): por qué falla cada archivo, cuándo
//! toca decirlo en el notch (una vez por causa) y las líneas de Configuración,
//! que están mientras dure. Puro: la app dice cómo fue cada guardado.

use crate::store::LoadOutcome;
use std::io::{self, ErrorKind};

/// Los archivos de los que se avisa, con su sitio en [`Unsaved`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Settings,
    Data,
}

const FILES: [(File, &str); 2] = [(File::Settings, "settings.json"), (File::Data, "data.json")];

/// Por qué no se guarda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// No queda sitio en el disco, o en lo que le toca al usuario.
    DiskFull,
    /// De solo lectura, o Windows no deja escribir en él.
    Protected,
    /// Su carpeta o su unidad no están.
    NoFolder,
    /// Lo escribió una versión más nueva: no se toca en toda la sesión.
    Newer,
    /// Otro fallo, o no se pudo leer al arrancar y no se toca.
    Blocked,
}

impl Cause {
    /// La de un guardado que falló.
    pub fn of(e: &io::Error) -> Cause {
        match e.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Cause::DiskFull,
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Cause::Protected,
            ErrorKind::NotFound => Cause::NoFolder,
            _ => Cause::Blocked,
        }
    }

    /// La que ya se sabe al leer el archivo: no se escribirá en él hasta el
    /// próximo arranque. `newer`: se entiende, pero es de una versión más nueva.
    pub fn at_start(read: &LoadOutcome, newer: bool) -> Option<Cause> {
        match read {
            LoadOutcome::Newer(_) => Some(Cause::Newer),
            _ if newer => Some(Cause::Newer),
            LoadOutcome::Unreadable(_) => Some(Cause::Blocked),
            _ => None,
        }
    }

    /// Lo que lee el usuario.
    pub fn text(self) -> &'static str {
        match self {
            Cause::DiskFull => crate::t!("The disk is full"),
            Cause::Protected => crate::t!("The file is read-only or protected"),
            Cause::NoFolder => crate::t!("Its folder is missing"),
            Cause::Newer => crate::t!("The file is from a newer Notchi"),
            Cause::Blocked => crate::t!("The file can't be opened"),
        }
    }

    /// Su nombre en el log.
    pub fn name(self) -> &'static str {
        match self {
            Cause::DiskFull => "disk full",
            Cause::Protected => "protected",
            Cause::NoFolder => "no folder",
            Cause::Newer => "newer version",
            Cause::Blocked => "blocked",
        }
    }
}

/// El título, en el notch y en Configuración.
pub fn title() -> &'static str {
    crate::t!("Changes aren't being saved")
}

/// Cómo está cada archivo y qué se ha dicho ya.
#[derive(Debug, Default)]
pub struct Unsaved {
    now: [Option<Cause>; FILES.len()],
    told: Vec<Cause>,
}

impl Unsaved {
    /// Cómo fue lo último de `file`: `None`, se guardó. Dice si ha cambiado.
    pub fn set(&mut self, file: File, cause: Option<Cause>) -> bool {
        std::mem::replace(&mut self.now[file as usize], cause) != cause
    }

    /// Si a algún archivo le pasa eso ahora.
    pub fn has(&self, cause: Cause) -> bool {
        self.now.contains(&Some(cause))
    }

    /// Lo que toca decir en el notch: una causa de ahora que aún no se ha
    /// dicho desde que arrancó Notchi. Arreglada antes de salir, no sale.
    pub fn due(&self) -> Option<Cause> {
        self.now.iter().flatten().copied().find(|c| !self.told.contains(c))
    }

    /// Ya se ve: no se repite aunque siga fallando, o vuelva a fallar.
    pub fn told(&mut self, cause: Cause) {
        if !self.told.contains(&cause) {
            self.told.push(cause);
        }
    }

    /// Lo tapó algo que el usuario no pidió: vuelve a salir.
    pub fn again(&mut self, cause: Cause) {
        self.told.retain(|c| *c != cause);
    }

    /// Lo que dice Configuración: una línea por archivo que falla, con su
    /// nombre y nunca su ruta.
    pub fn lines(&self) -> Vec<String> {
        FILES
            .iter()
            .filter_map(|(f, name)| Some(format!("{name} · {}", self.now[*f as usize]?.text())))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn each_windows_error_has_its_cause() {
        let of = |code: i32| Cause::of(&io::Error::from_raw_os_error(code));
        // ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL y ERROR_DISK_QUOTA_EXCEEDED.
        for full in [112, 39, 1295] {
            assert_eq!(of(full), Cause::DiskFull, "{full}");
        }
        // ERROR_ACCESS_DENIED (también un archivo de solo lectura) y
        // ERROR_WRITE_PROTECT (la pestaña de una tarjeta).
        for protected in [5, 19] {
            assert_eq!(of(protected), Cause::Protected, "{protected}");
        }
        // ERROR_FILE_NOT_FOUND y ERROR_PATH_NOT_FOUND.
        for missing in [2, 3] {
            assert_eq!(of(missing), Cause::NoFolder, "{missing}");
        }
        // ERROR_SHARING_VIOLATION y lo que no se conoce.
        for other in [32, 1117] {
            assert_eq!(of(other), Cause::Blocked, "{other}");
        }
    }

    #[test]
    fn what_was_read_at_the_start_says_if_it_will_be_written() {
        let at = |out: LoadOutcome, newer| Cause::at_start(&out, newer);
        assert_eq!(at(LoadOutcome::Loaded, false), None);
        assert_eq!(at(LoadOutcome::Missing, false), None);
        assert_eq!(at(LoadOutcome::Recovered("r".into()), false), None, "se puede escribir encima");
        assert_eq!(at(LoadOutcome::Loaded, true), Some(Cause::Newer));
        assert_eq!(at(LoadOutcome::Newer("n".into()), false), Some(Cause::Newer), "ni se entiende");
        assert_eq!(at(LoadOutcome::Unreadable("u".into()), false), Some(Cause::Blocked));
    }

    #[test]
    fn each_cause_is_told_once() {
        let mut u = Unsaved::default();
        assert_eq!(u.due(), None);
        assert!(u.set(File::Data, Some(Cause::Protected)));
        assert_eq!(u.due(), Some(Cause::Protected));
        u.told(Cause::Protected);
        // El mismo fallo en cada guardado, el del otro archivo por lo mismo, y
        // uno que va y viene: ni una vez más.
        assert!(!u.set(File::Data, Some(Cause::Protected)), "no hay nada nuevo");
        assert_eq!(u.due(), None);
        assert!(u.set(File::Settings, Some(Cause::Protected)));
        assert_eq!(u.due(), None);
        assert!(u.set(File::Data, None));
        assert!(u.set(File::Data, Some(Cause::Protected)));
        assert_eq!(u.due(), None);
        // Otra causa es otra noticia.
        assert!(u.set(File::Data, Some(Cause::DiskFull)));
        assert_eq!(u.due(), Some(Cause::DiskFull));
        u.told(Cause::DiskFull);
        assert_eq!(u.due(), None);
    }

    #[test]
    fn what_is_fixed_before_it_shows_is_not_told() {
        let mut u = Unsaved::default();
        u.set(File::Settings, Some(Cause::DiskFull));
        assert!(u.has(Cause::DiskFull));
        u.set(File::Settings, None);
        assert_eq!((u.due(), u.has(Cause::DiskFull)), (None, false));
        // Y si vuelve, sí: nadie lo ha visto.
        u.set(File::Settings, Some(Cause::DiskFull));
        assert_eq!(u.due(), Some(Cause::DiskFull));
    }

    #[test]
    fn a_covered_notice_comes_back() {
        let mut u = Unsaved::default();
        u.set(File::Data, Some(Cause::Newer));
        u.told(Cause::Newer);
        u.again(Cause::Newer);
        assert_eq!(u.due(), Some(Cause::Newer));
    }

    #[test]
    fn settings_says_each_file_while_it_fails() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let mut u = Unsaved::default();
        assert!(u.lines().is_empty());
        u.set(File::Data, Some(Cause::Newer));
        u.set(File::Settings, Some(Cause::DiskFull));
        u.told(Cause::Newer);
        let both = ["settings.json · The disk is full", "data.json · The file is from a newer Notchi"];
        assert_eq!(u.lines(), both, "también lo ya dicho en el notch");
        u.set(File::Settings, None);
        assert_eq!(u.lines(), both[1..]);
    }
}
