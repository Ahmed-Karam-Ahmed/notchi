//! Mensajes de los hilos de servicio al hilo de UI.
//!
//! Los servicios tienen un [`EventSink`]. `send` encola en un canal mpsc y
//! envía `WM_APP_EVENT` a la ventana auxiliar; el hilo de UI drena el canal.

use crate::gfx::Image;
use crate::state::{MediaSession, PowerState};
use notchi_core::lrc::Lyrics;
use notchi_core::timeline::Timeline;
use std::sync::mpsc::Sender;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_EVENT: u32 = WM_APP + 1;
pub const WM_APP_FRAME: u32 = WM_APP + 2;
pub const WM_APP_TRAY: u32 = WM_APP + 3;
pub const WM_APP_APPBAR: u32 = WM_APP + 4;
/// El dispositivo de la GPU, que es de todos los notches, está listo (se crea en
/// otro hilo, O30) o se perdió: cada notch mira si le toca (`Gfx::gpu_news`).
pub const WM_APP_GPU_READY: u32 = WM_APP + 5;
/// Una segunda instancia manda una orden a la ventana auxiliar (`wParam`:
/// `notchi_core::addon::Remote`, `lParam`: su versión; D141). Devuelve 1 si
/// esta instancia va a salir.
pub const WM_APP_REMOTE: u32 = WM_APP + 6;
/// Una ventana entró o salió de pantalla completa, según el gancho del shell
/// (`services::shell_hook`, a la ventana auxiliar; D184).
pub const WM_APP_SHELL_FULLSCREEN: u32 = WM_APP + 7;
/// Cambió algo de las pantallas: la auxiliar se lo manda a sí misma, una vez
/// por cambio aunque Windows avise con varios mensajes.
pub const WM_APP_SCREENS: u32 = WM_APP + 8;
/// El teclado cambió de manos: el notch mira si se lo queda (D290).
pub const WM_APP_SETTLE_FOCUS: u32 = WM_APP + 9;

/// Un HWND que puede cruzar hilos (solo para PostMessage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendHwnd(pub isize);
unsafe impl Send for SendHwnd {}
unsafe impl Sync for SendHwnd {}

impl SendHwnd {
    pub fn new(h: HWND) -> Self {
        Self(h.0 as isize)
    }
    pub fn hwnd(self) -> HWND {
        HWND(self.0 as *mut core::ffi::c_void)
    }
}

#[derive(Clone)]
pub struct EventSink {
    tx: Sender<AppEvent>,
    hwnd: SendHwnd,
}

impl EventSink {
    pub fn new(tx: Sender<AppEvent>, hwnd: SendHwnd) -> Self {
        Self { tx, hwnd }
    }

    pub fn send(&self, ev: AppEvent) {
        if self.tx.send(ev).is_ok() {
            unsafe {
                let _ = PostMessageW(self.hwnd.hwnd(), WM_APP_EVENT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    Power(PowerState),
    /// Start with Windows está activado (`on`) o no, leído de la clave Run;
    /// `refused`: se pidió un cambio y no quedó hecho (D450).
    Autostart {
        on: bool,
        refused: bool,
    },
    /// La sesión multimedia cambió (None: nada suena). Cada informe trae los
    /// metadatos completos; la carátula llega aparte.
    Media(Option<MediaSession>),
    /// Solo cambió la posición o el estado de reproducción.
    MediaTimeline {
        track_key: String,
        timeline: Timeline,
    },
    /// La carátula de `track_key` (None si no la hay o no se pudo decodificar).
    MediaArt {
        track_key: String,
        art: Option<Image>,
    },
    /// Resultado de la búsqueda de letra de `track_key`.
    Lyrics {
        track_key: String,
        result: LyricsResult,
    },
    /// Volumen maestro (0..=1) y silencio. `user` es false en el primer
    /// informe de un dispositivo (al arrancar o al cambiar el de por defecto):
    /// ese no saca el HUD (D92).
    Volume {
        level: f32,
        muted: bool,
        user: bool,
    },
    /// Lo que el trabajador del Shelf sabe de estas rutas (D84).
    ShelfStat(Vec<(String, notchi_core::shelf::PathInfo)>),
    /// La miniatura de una ruta del Shelf, o el icono de una app abierta para
    /// Escritorios (`icon`); None si no hay.
    ShelfThumb {
        path: String,
        icon: bool,
        image: Option<Image>,
    },
    /// Los escritorios de Windows y sus ventanas (`services::desktops`): solo
    /// con su página a la vista (D361).
    Desktops(std::sync::Arc<notchi_core::desktops::Board>),
    /// Una lectura de batería de un dispositivo, nueva o cambiada (spec de
    /// dispositivos, 5.1).
    Device(notchi_core::devices::DeviceReading),
    /// Esa fuente ya no ve el dispositivo.
    DeviceGone {
        id: notchi_core::devices::DeviceId,
        source: notchi_core::devices::Source,
    },
    /// Un aparato Bluetooth se conectó o se desconectó;
    /// `audio` si es de sonido. La app solo avisa de los de audio conectados.
    Bluetooth {
        name: String,
        connected: bool,
        battery: Option<u8>,
        audio: bool,
    },
    /// Hay Internet (`online`) y, si es por Wi-Fi, el nombre de la red.
    Network {
        online: bool,
        wifi: Option<String>,
    },
    /// El brillo de la pantalla (0..=100).
    Brightness(u8),
    /// Bloq Mayús tras una pulsación.
    CapsLock(bool),
    /// La distribución de teclado: nombre corto ("SPA") y el suyo ("Spanish").
    Language {
        short: String,
        layout: String,
    },
    /// Cambió qué pantallas con notch están tapadas por algo a pantalla
    /// completa: cuáles, lo dice `services::fullscreen::covers` (D350).
    Fullscreen,
    /// Otra ventana pasó a primer plano, y queda algún notch sin tapar.
    Foreground,
    /// Un archivo dejó de poder guardarse, cambió de causa o se guarda otra vez
    /// (`Saver::problem`, D390).
    Saves,
    /// El PC volvió de suspensión.
    Resumed,
    /// Solo en pruebas (`STABAR_SIMULATE`): la pregunta de arranque con
    /// Windows de un complemento (D510), sin mirar la clave Run.
    SimAskAutostart,
    /// Una regla no abrió su programa: está marcado como bajado de Internet
    /// (D186).
    RuleDownloaded,
    /// Solo en pruebas: el aviso de la bienvenida (D182).
    SimWelcome,
    /// Solo en pruebas: las novedades, como si se viniera de `from` a `to`
    /// (D200).
    SimNews {
        from: String,
        to: String,
    },
    /// Solo en pruebas: un aspecto de serie nuevo, el de siempre con este
    /// parche (D182).
    SimNewLook(serde_json::Value),
    /// Solo en pruebas: de las pantallas conectadas, cuentan solo estas (por id
    /// o por nombre); `None`, todas (D341).
    SimDisplays(Option<Vec<String>>),
    /// Solo en pruebas: la página Escritorios enseña esto y no lee los de
    /// verdad; `None`, vuelve a leerlos (D361).
    SimDesktops(Option<std::sync::Arc<notchi_core::desktops::Board>>),
    /// Una lectura de los recursos del sistema cambió algo de lo que se ve
    /// (`services::resources`): lo que hay que pintar lo tiene el muestreador.
    Resources,
    /// Solo en pruebas (D90): una foto de los recursos en vez de los de este
    /// PC, para `Sampler::simulate`.
    SimResources(notchi_core::resources::Photo),
    /// Lo que este PC tiene para elegir en "Recursos del sistema": se pide con
    /// Configuración abierta por ahí (D471).
    ResourceParts(notchi_core::resource_prefs::Parts),
    /// Suena una app que no se había visto: sale en Configuración > Música y
    /// vídeo (`services::media::seen_players`).
    PlayerSeen,
    /// Rusty Files pudo reescribir su `look.json` (`services::look_watch`).
    RustyLook,
    /// La copia de la pantalla del cristal tiene píxeles nuevos (o se paró)
    /// (D113).
    Backdrop,
    /// Solo pruebas (D90): un trozo de ajustes que se mezcla sobre los de
    /// ahora y pasa por `App::apply_settings`, como lo que cambia la ventana.
    SimSettings(serde_json::Value),
}

/// Lo que el servicio de letras encontró.
#[derive(Clone, Debug)]
pub enum LyricsResult {
    Found { lyrics: Lyrics, source: String },
    Instrumental,
    NotFound,
    Error(String),
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_message_has_its_own_number() {
        // Dos ramas añadieron el 8 a la vez, y el compilador no dice nada.
        let mut numbers: Vec<&str> = include_str!("events.rs")
            .lines()
            .filter_map(|l| l.strip_prefix("pub const WM_APP_")?.split_once("= WM_APP + "))
            .map(|x| x.1)
            .collect();
        let all = numbers.len();
        assert!(all >= 9, "{all}");
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers.len(), all);
    }
}
