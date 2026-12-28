//! Relojes: segundos monotónicos para animación y temporizadores, hora local para mostrar.
//!
//! Lo que se decide por la hora (avisos, franjas, tareas, fechas) la pide a
//! `local_now` y `wall`, los únicos que una instancia de prueba puede tener
//! simulados (`simulate`, D285). `filetime_now` y `unix_now` no: se comparan
//! con horas que ponen Windows, la red y los archivos.

use notchi_core::datetime::LocalDateTime;
use notchi_core::fake_clock::FakeClock;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::SystemInformation::GetLocalTime;

static START: OnceLock<Instant> = OnceLock::new();

/// La hora simulada y cuándo empezó. Vacío en el Notchi de un usuario: leer la
/// hora cuesta entonces mirar que lo está.
static FAKE: OnceLock<(FakeClock, SystemTime)> = OnceLock::new();

/// Lee `STABAR_NOW` una vez, al arrancar y antes de abrir el log, y devuelve
/// qué decir en él. Sin `STABAR_HOME` no se mira.
#[inline(never)]
pub fn simulate() -> Option<String> {
    let isolated = crate::paths::isolated();
    let now = std::env::var("STABAR_NOW").ok().filter(|_| isolated)?;
    Some(match FakeClock::new(isolated, Some(&now)) {
        Some(fake) => {
            let _ = FAKE.set((fake, SystemTime::now()));
            format!("clock: the time is simulated, starting at {now} (STABAR_NOW)")
        }
        None => format!("clock: STABAR_NOW is not a time like 2026-12-15T10:00:00: {now:?}; using the real one"),
    })
}

/// Segundos monotónicos desde el arranque del proceso.
pub fn mono() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Tics de 100 ns desde 1601-01-01 UTC (FILETIME de Windows / DateTime de WinRT).
pub fn filetime_now() -> i64 {
    let unix_100ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64 / 100)
        .unwrap_or(0);
    unix_100ns + 116_444_736_000_000_000
}

/// Segundos (con fracción) desde 1970-01-01 UTC: el reloj de pared, que sigue
/// contando mientras el PC duerme (el Pomodoro lo usa, D44).
pub fn wall() -> f64 {
    if let Some(f) = FAKE.get() {
        return fake_wall(f);
    }
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn local_now() -> LocalDateTime {
    #[cfg(test)]
    if let Some(t) = STOPPED.with(std::cell::Cell::get) {
        return t;
    }
    if let Some(f) = FAKE.get() {
        return fake_local(f);
    }
    let st = unsafe { GetLocalTime() };
    LocalDateTime {
        year: st.wYear as i32,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond as u8,
    }
}

// Aparte y sin copiar en cada sitio que mira la hora: solo corren en pruebas.
#[cold]
#[inline(never)]
fn fake_wall((fake, since): &(FakeClock, SystemTime)) -> f64 {
    fake.wall(since.elapsed().unwrap_or_default())
}

#[cold]
#[inline(never)]
fn fake_local((fake, since): &(FakeClock, SystemTime)) -> LocalDateTime {
    fake.local(since.elapsed().unwrap_or_default())
}

#[cfg(test)]
thread_local! {
    static STOPPED: std::cell::Cell<Option<LocalDateTime>> = const { std::cell::Cell::new(None) };
}

/// Para el reloj de este hilo en la hora que es: lo que se pinta dos veces para
/// compararlo no puede cambiar de minuto entre medias.
#[cfg(test)]
pub fn stop() {
    let t = local_now();
    STOPPED.with(|s| s.set(Some(t)));
}

/// La hora local de los bancos de pintado: dos pasadas dan los mismos bytes.
#[cfg(test)]
pub const BENCH: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 12,
    day: 22,
    hour: 18,
    minute: 9,
    second: 0,
};

/// Mientras vive, la hora local de este hilo es [`BENCH`]; al soltarlo vuelve
/// la que había.
#[cfg(test)]
pub struct Fixed(Option<LocalDateTime>);

#[cfg(test)]
pub fn fixed() -> Fixed {
    Fixed(STOPPED.with(|s| s.replace(Some(BENCH))))
}

#[cfg(test)]
impl Drop for Fixed {
    fn drop(&mut self) {
        STOPPED.with(|s| s.set(self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Con la variable puesta en el sistema, el Notchi de un usuario (sin
    /// `STABAR_HOME`, como estos tests) sigue con la hora de Windows.
    #[test]
    fn a_user_never_gets_a_simulated_time() {
        if crate::paths::isolated() {
            return;
        }
        std::env::set_var("STABAR_NOW", "2001-02-03T04:05:06");
        let said = simulate();
        std::env::remove_var("STABAR_NOW");
        assert_eq!(said, None);
        assert!(FAKE.get().is_none());
        assert!(local_now().year >= 2026 && wall() > 1.7e9);
    }
}
