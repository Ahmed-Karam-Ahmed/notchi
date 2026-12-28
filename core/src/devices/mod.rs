//! La batería de los dispositivos inalámbricos (spec
//! `2026-11-18-baterias-dispositivos-design.md`): los tipos que comparten los
//! servicios y la UI, el libro que une las lecturas de un mismo dispositivo,
//! el aviso de batería baja, el ritmo de consulta y los protocolos.
//! Todo es lógica pura: los bytes llegan de `app`.

use serde::{Deserialize, Serialize};

pub mod alert;
pub mod book;
pub mod hidpp;
pub mod schedule;
pub mod table;

pub use book::DeviceBook;

/// Cuándo contestó algo de hace `ago_s` segundos, como se haya elegido
/// (`Thing::LastSeen`): "visto hace un momento", "visto hace 12 min" o "visto
/// hace 2 h" ("seen just now", "seen 12 min ago", "seen 2 h ago"); lo mismo con
/// sus minutos y según "Duraciones"; la hora (o el día), o nada.
pub fn seen_text(ago_s: f64, now: &crate::datetime::LocalDateTime, how: usize) -> String {
    let s = ago_s.max(0.0);
    match how {
        2 => crate::shown_as::moment(now, s),
        3 => String::new(),
        _ if s < 60.0 => crate::t!("seen just now").into(),
        1 => crate::tf!("seen {time} ago", time = crate::resources::uptime_text(s as u64)),
        _ if s < 3600.0 => crate::tf!("seen {m} min ago", m = (s / 60.0) as u64),
        _ => crate::tf!("seen {h} h ago", h = (s / 3600.0) as u64),
    }
}

/// Lo que es el dispositivo, para su icono y su nombre de reserva.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Gamepad,
    Other,
}

/// De dónde sale una lectura. El orden de las variantes es la prioridad: si
/// un mismo dispositivo llega por varios caminos, manda la primera (spec 5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// El protocolo del fabricante (tabla, HID++).
    Vendor,
    /// El uso HID estándar de batería.
    HidStandard,
    Bluetooth,
    /// `Windows.Gaming.Input` o XInput.
    Gamepad,
}

/// Un porcentaje (0..=100) y, si el dispositivo lo dice, si está cargando.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: Option<bool>,
}

/// Identidad estable entre arranques (la guardan los ajustes para ocultar):
/// `ctr:{guid}[#ranura]` si hay contenedor PnP; si no, `hid:VVVV:PPPP[#n]`
/// o `xbox:{NonRoamableId}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub String);

impl DeviceId {
    pub fn container(guid: &str, slot: Option<u8>) -> Self {
        match slot {
            Some(s) => DeviceId(format!("ctr:{guid}#{s}")),
            None => DeviceId(format!("ctr:{guid}")),
        }
    }

    pub fn hid(vid: u16, pid: u16, n: Option<u8>) -> Self {
        match n {
            Some(n) => DeviceId(format!("hid:{vid:04X}:{pid:04X}#{n}")),
            None => DeviceId(format!("hid:{vid:04X}:{pid:04X}")),
        }
    }

    pub fn xbox(non_roamable: &str) -> Self {
        DeviceId(format!("xbox:{non_roamable}"))
    }
}

/// Una lectura de una fuente.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceReading {
    pub id: DeviceId,
    pub source: Source,
    pub name: String,
    pub kind: DeviceKind,
    /// `None` con `asleep`: no contestó y se conserva el último valor.
    pub battery: Option<Battery>,
    pub asleep: bool,
}

/// Lo que se enseña de un dispositivo, unidas sus fuentes.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub battery: Option<Battery>,
    pub asleep: bool,
    /// Segundos monótonos de la última lectura con batería.
    pub seen_s: f64,
    /// La fuente que manda (para la lista de Ajustes).
    pub source: Source,
}
