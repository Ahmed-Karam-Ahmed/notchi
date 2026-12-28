//! Los diálogos de Windows para guardar y abrir un archivo de configuración
//! (exportar e importar, D166) o una skin (`.notchiskin`, D180). Son
//! modales y bombean mensajes: se abren
//! fuera del préstamo de la app (`Deferred::File`). Con `STABAR_SIMULATE=1`,
//! `STABAR_DIALOG_FILE` hace de diálogo y devuelve esa ruta sin abrir nada
//! (pruebas).

use std::path::PathBuf;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
};

/// El nombre que propone el diálogo de guardar.
pub fn default_name() -> &'static str {
    notchi_core::t!("Notchi-settings.json")
}

/// Qué archivo se guarda o se abre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Settings,
    Skin,
    /// Lo que abre una regla (D186): un programa o cualquier archivo.
    Target,
}

impl Kind {
    /// El título del diálogo de guardar y el de abrir.
    fn titles(self) -> (&'static str, &'static str) {
        match self {
            Kind::Settings => (notchi_core::t!("Export settings"), notchi_core::t!("Import settings")),
            Kind::Skin => (notchi_core::t!("Export skin"), notchi_core::t!("Import skin")),
            Kind::Target => ("", notchi_core::t!("Choose what the rule opens")),
        }
    }

    /// El nombre del filtro, el filtro y la extensión.
    fn filter(self) -> (&'static str, windows::core::PCWSTR, windows::core::PCWSTR) {
        match self {
            Kind::Settings => (notchi_core::t!("Notchi settings (*.json)"), w!("*.json"), w!("json")),
            Kind::Skin => (notchi_core::t!("Notchi skin (*.notchiskin)"), w!("*.notchiskin"), w!("notchiskin")),
            Kind::Target => (notchi_core::t!("Programs (*.exe)"), w!("*.exe"), w!("exe")),
        }
    }
}

/// La ruta del diálogo de pruebas, si la hay.
fn simulated(simulate: bool) -> Option<Option<PathBuf>> {
    if !simulate {
        return None;
    }
    std::env::var_os("STABAR_DIALOG_FILE").map(|p| Some(PathBuf::from(p)))
}

/// El diálogo de guardar, que propone `name`; `None` si se cancela o falla.
pub fn save(owner: HWND, simulate: bool, kind: Kind, name: &str) -> Option<PathBuf> {
    if let Some(p) = simulated(simulate) {
        return p;
    }
    // SAFETY: COM ya está iniciado en este hilo (OleInitialize en main); las
    // cadenas viven hasta que el diálogo se cierra.
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        prepare(&d, kind, kind.titles().0)?;
        d.SetFileName(&HSTRING::from(name)).ok()?;
        let opts = d.GetOptions().ok()?;
        d.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT).ok()?;
        d.Show(owner).ok()?;
        path_of(&d.GetResult().ok()?)
    }
}

/// El diálogo de abrir; `None` si se cancela o falla.
pub fn open(owner: HWND, simulate: bool, kind: Kind) -> Option<PathBuf> {
    if let Some(p) = simulated(simulate) {
        return p;
    }
    // SAFETY: como en `save`.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        prepare(&d, kind, kind.titles().1)?;
        let opts = d.GetOptions().ok()?;
        d.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .ok()?;
        d.Show(owner).ok()?;
        path_of(&d.GetResult().ok()?)
    }
}

/// El título, el filtro de su tipo (y "Todos los archivos") y la extensión.
unsafe fn prepare(d: &IFileDialog, kind: Kind, title: &str) -> Option<()> {
    let (name, spec, ext) = kind.filter();
    let name = HSTRING::from(name);
    let all = HSTRING::from(notchi_core::t!("All files (*.*)"));
    let filter = [
        COMDLG_FILTERSPEC {
            pszName: windows::core::PCWSTR(name.as_ptr()),
            pszSpec: spec,
        },
        COMDLG_FILTERSPEC {
            pszName: windows::core::PCWSTR(all.as_ptr()),
            pszSpec: w!("*.*"),
        },
    ];
    d.SetFileTypes(&filter).ok()?;
    d.SetFileTypeIndex(1).ok()?;
    d.SetDefaultExtension(ext).ok()?;
    d.SetTitle(&HSTRING::from(title)).ok()?;
    Some(())
}

/// La ruta de un elemento del diálogo.
unsafe fn path_of(item: &IShellItem) -> Option<PathBuf> {
    crate::sys::take_text(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?).map(PathBuf::from)
}
