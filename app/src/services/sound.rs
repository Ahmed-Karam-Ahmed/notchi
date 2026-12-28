//! El sonido de los avisos: uno del esquema de sonidos de Windows por su
//! alias (D48, D179), que sigue el volumen de Windows.

use notchi_core::notify::Sound;
use windows::core::{w, PCWSTR};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};

/// Hace sonar `s`. Si el esquema no tiene el "Recordatorio" (el de siempre),
/// suena la notificación genérica, como antes de poder elegir.
pub fn play(s: Sound) {
    let alias = s.alias();
    if alias.is_empty() {
        return;
    }
    let wide: Vec<u16> = alias.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if !PlaySoundW(PCWSTR(wide.as_ptr()), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT).as_bool() && s == Sound::Reminder {
            let _ = PlaySoundW(w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC);
        }
    }
}
