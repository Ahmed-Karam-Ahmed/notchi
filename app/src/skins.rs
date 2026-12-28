//! Mis skins (D180): los `.notchiskin` de la carpeta `skins` de los datos
//! (`%APPDATA%\Notchi\skins`). Se leen al abrir la Configuración y tras
//! cada cambio, nunca en reposo. Los nombres de archivo los pone Notchi
//! (`<número>.notchiskin`): uno con otro nombre, un enlace o una carpeta no
//! se lee, y ninguna ruta sale de un archivo.

use notchi_core::skin::{self, SavedSkin, SkinError, FILE_MAX, MAX_SKINS};
use std::io::Read;
use std::path::{Path, PathBuf};

/// La carpeta de las skins.
pub fn dir() -> PathBuf {
    crate::paths::data_dir().join("skins")
}

/// Hasta [`FILE_MAX`] bytes de `path`; uno mayor da `TooBig` sin leerse.
pub fn read_capped(path: &Path) -> Result<Vec<u8>, SkinError> {
    let f = std::fs::File::open(path).map_err(|_| SkinError::Broken)?;
    if f.metadata().map_or(u64::MAX, |m| m.len()) > FILE_MAX as u64 {
        return Err(SkinError::TooBig);
    }
    let mut buf = Vec::new();
    f.take(FILE_MAX as u64 + 1).read_to_end(&mut buf).map_err(|_| SkinError::Broken)?;
    if buf.len() > FILE_MAX {
        return Err(SkinError::TooBig);
    }
    Ok(buf)
}

/// Los números de los archivos de la carpeta que son de Notchi (rotos
/// incluidos: uno nuevo no pisa ninguno).
pub fn ids() -> Vec<u32> {
    let Ok(rd) = std::fs::read_dir(dir()) else {
        return Vec::new();
    };
    let mut ids: Vec<u32> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| skin::id_of(e.file_name().to_str()?))
        .collect();
    ids.sort_unstable();
    ids
}

/// Las skins guardadas, por número, hasta [`MAX_SKINS`]; las rotas o
/// ajenas no salen.
pub fn list() -> Vec<SavedSkin> {
    let d = dir();
    ids()
        .into_iter()
        .take(MAX_SKINS)
        .filter_map(|id| SavedSkin::read(&read_capped(&d.join(skin::file_name(id))).ok()?, id).ok())
        .collect()
}

/// Guarda `k` en su archivo.
pub fn write(k: &SavedSkin) -> std::io::Result<()> {
    std::fs::create_dir_all(dir())?;
    notchi_core::store::write_bytes_atomic(&dir().join(skin::file_name(k.id)), &k.to_file())
}

/// Borra el archivo de la skin `id`.
pub fn delete(id: u32) -> std::io::Result<()> {
    std::fs::remove_file(dir().join(skin::file_name(id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_file_is_refused_before_reading_it() {
        let d = std::env::temp_dir().join(format!("notchi-skins-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let big = d.join("big.notchiskin");
        std::fs::write(&big, vec![b' '; FILE_MAX + 1]).unwrap();
        assert_eq!(read_capped(&big), Err(SkinError::TooBig));
        let ok = d.join("ok.notchiskin");
        std::fs::write(&ok, b"{}").unwrap();
        assert_eq!(read_capped(&ok), Ok(b"{}".to_vec()));
        assert_eq!(read_capped(&d.join("missing")), Err(SkinError::Broken));
        let _ = std::fs::remove_dir_all(&d);
    }
}
