//! Una vuelta del muestreador de "Recursos del sistema", sin Windows: qué
//! lector se abre, cuál se cierra y cuándo se vuelve a intentar uno que falla
//! (D511), y qué dicen los nombres de los contadores de la gráfica. Los
//! lectores de verdad están en `services::resources` de la app.

use crate::resource_prefs::Picks;
use crate::resources::{GpuLoad, Kind, Kinds, Needs, Raw, Read, MAX_GAP_S, WINDOWS_DRIVE};
use std::sync::Arc;

/// Lo que no se deja abrir, o no contesta ni la primera vez, no se vuelve a
/// probar en este rato: abrir los contadores de la gráfica es caro. Vale
/// también de un arranque del hilo a otro.
const DENIED_S: f64 = 600.0;
/// Lo que contestaba y ha dejado de hacerlo (el controlador de la gráfica se
/// reinició), en este.
const LOST_S: f64 = 60.0;
/// Fallos seguidos antes de cerrarlo: los que tarda en desaparecer.
const MISSES: u8 = 4;
/// Lee un recurso; al soltarlo cierra lo que tenga abierto.
pub type Reader = Box<dyn FnMut(f64) -> Read>;
/// Abre el lector de un recurso, del que se haya elegido si hay varios;
/// `None`, este PC no lo da.
pub type Open = Arc<dyn Fn(Kind, &Picks) -> Option<Reader> + Send + Sync>;

// --------------------------------------------------------------- las vueltas

/// Las lecturas, de la más barata a la más cara: la que tarda no retrasa a las
/// que se dividen por el tiempo.
pub const ORDER: [Kind; 8] = [
    Kind::Cpu,
    Kind::Memory,
    Kind::Network,
    Kind::Battery,
    Kind::Uptime,
    Kind::Disk,
    Kind::Space,
    Kind::Gpu,
];

#[derive(Default)]
struct Slot {
    reader: Option<Reader>,
    last: Option<f64>,
    misses: u8,
    /// Ha contestado alguna vez desde que se pidió.
    worked: bool,
}

/// Un lector por recurso pedido.
pub struct Readers {
    open: Open,
    picks: Arc<Picks>,
    slots: [Slot; 8],
    /// Hasta cuándo no se vuelve a abrir cada uno: pasa de un hilo al siguiente.
    pub retry: [f64; 8],
}

impl Readers {
    pub fn new(open: Open, retry: [f64; 8]) -> Self {
        Self {
            open,
            picks: Arc::default(),
            slots: Default::default(),
            retry,
        }
    }

    /// Lee lo elegido en `picks`: cierra lo que ahora es de otro sitio, y se
    /// abre en la vuelta siguiente aunque antes no se dejara.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn choose(&mut self, picks: &Arc<Picks>) {
        if !Arc::ptr_eq(&self.picks, picks) {
            for k in self.picks.changed(picks).iter() {
                (self.slots[k as usize], self.retry[k as usize]) = (Slot::default(), 0.0);
            }
            self.picks = picks.clone();
        }
    }

    /// Cierra los que no están en `kinds`.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn keep(&mut self, kinds: Kinds) {
        for k in Kind::ALL.into_iter().filter(|k| !kinds.has(*k)) {
            self.slots[k as usize] = Slot::default();
        }
    }

    /// Si alguno de `kinds` no se ha leído todavía.
    pub fn unread(&self, kinds: Kinds) -> bool {
        kinds.iter().any(|k| self.slots[k as usize].last.is_none())
    }

    /// Una vuelta en `at`, y si hace falta otra enseguida para tener cifras.
    /// Se leen todos los pedidos menos el espacio, que va a su ritmo: las
    /// velocidades se restan de la vuelta anterior, y al que faltara en ella
    /// se le iría la cifra.
    #[inline(never)] // aquí, optimizada para tamaño (D167)
    pub fn round(&mut self, needs: &Needs, at: f64) -> (Raw, bool) {
        let (mut reads, mut quick) = (Vec::new(), false);
        for k in ORDER.into_iter().filter(|k| needs.kinds.has(*k)) {
            let slot = &mut self.slots[k as usize];
            if k == Kind::Space && !needs.due(k, slot.last, at) {
                continue;
            }
            let retry = &mut self.retry[k as usize];
            if slot.reader.is_none() && at >= *retry {
                slot.reader = (self.open)(k, &self.picks);
                if slot.reader.is_none() {
                    *retry = at + DENIED_S;
                }
            }
            let read = slot.reader.as_mut().map(|r| r(at));
            let read = read.unwrap_or_else(|| missing(k, at));
            if read.answered() {
                let fresh = slot.last.is_some_and(|l| (0.0..=MAX_GAP_S).contains(&(at - l)));
                quick |= k.needs_two() && !fresh;
                (slot.misses, slot.worked) = (0, true);
            } else if slot.reader.is_some() {
                slot.misses += 1;
                if !slot.worked || slot.misses >= MISSES {
                    slot.reader = None;
                    *retry = at + if slot.worked { LOST_S } else { DENIED_S };
                }
            }
            slot.last = Some(at);
            reads.push(read);
        }
        (Raw { at, reads }, quick)
    }
}

/// "Este PC no lo da."
pub fn missing(k: Kind, at: f64) -> Read {
    match k {
        Kind::Cpu => Read::Cpu(None),
        Kind::Memory => Read::Memory(None),
        Kind::Gpu => Read::Gpu(None),
        Kind::Network => Read::Network(None),
        Kind::Disk => Read::Disk(None),
        Kind::Space => Read::Space(WINDOWS_DRIVE, None),
        Kind::Battery => Read::Battery(None),
        Kind::Uptime => Read::Uptime(at as u64),
    }
}

// ------------------------------------------------ los nombres de la gráfica

/// El id de `name` entre los de este PC; `None`, no se ha elegido o ya no está.
pub fn picked(all: &[(String, u64)], name: &str) -> Option<u64> {
    all.iter().find(|(n, _)| n == name).map(|(_, id)| *id)
}

/// Un motor de una gráfica: su adaptador (el LUID), el físico y su número.
pub type Engine = (u64, u64, u64);

/// De `pid_1234_luid_0x00000000_0x0000C8F5_phys_0_eng_3_engtype_Copy`, el motor.
#[inline(never)] // aquí, optimizada para tamaño (D167)
pub fn engine(name: &[u16]) -> Option<Engine> {
    let (luid, rest) = luid(name)?;
    let (phys, rest) = number(after(rest, "_phys_")?, 10)?;
    let (eng, _) = number(after(rest, "_eng_")?, 10)?;
    Some((luid, phys, eng))
}

/// El LUID del nombre, y lo que sigue.
pub fn luid(name: &[u16]) -> Option<(u64, &[u16])> {
    let (high, rest) = number(after(name, "luid_0x")?, 16)?;
    let (low, rest) = number(after(rest, "_0x")?, 16)?;
    Some((high << 32 | low, rest))
}

/// Lo que va detrás de `key`.
fn after<'a>(s: &'a [u16], key: &str) -> Option<&'a [u16]> {
    let at = s
        .windows(key.len())
        .position(|w| w.iter().copied().eq(key.bytes().map(u16::from)))?;
    Some(&s[at + key.len()..])
}

/// El número con el que empieza, de 32 bits como mucho, y lo que sigue.
fn number(s: &[u16], radix: u32) -> Option<(u64, &[u16])> {
    let digit = |c: &u16| char::from_u32(u32::from(*c)).and_then(|c| c.to_digit(radix));
    let len = s.iter().take_while(|c| digit(c).is_some()).count();
    let n = s[..len]
        .iter()
        .filter_map(digit)
        .try_fold(0u32, |n, d| n.checked_mul(radix)?.checked_add(d));
    n.filter(|_| len > 0).map(|n| (u64::from(n), &s[len..]))
}

/// El motor más ocupado, y la memoria en uso de su gráfica. Si están todas
/// paradas, la de la que más tiene. Sin ningún motor no se sabe: no es un 0.
#[inline(never)] // aquí, optimizada para tamaño (D167)
pub fn busiest(engines: &[(Engine, f64)], memory: &[(u64, u64)]) -> GpuLoad {
    let of = |luid: u64| memory.iter().filter(|m| m.0 == luid).map(|m| m.1).sum::<u64>();
    let top = engines
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| of(a.0 .0).cmp(&of(b.0 .0))));
    GpuLoad {
        load: top.map(|t| t.1.clamp(0.0, 100.0)),
        memory: top.map(|t| t.0 .0).filter(|l| memory.iter().any(|m| m.0 == *l)).map(of),
    }
}

#[cfg(test)]
#[path = "resources_read_tests.rs"]
mod tests;
