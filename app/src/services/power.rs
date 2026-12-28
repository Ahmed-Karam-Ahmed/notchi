//! Estado de batería y carga (`GetSystemPowerStatus`) y avisos de cambio.

use crate::state::PowerState;
use windows::core::Owned;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, HPOWERNOTIFY, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_SESSION_DISPLAY_STATUS};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_WINDOW_HANDLE, PBT_POWERSETTINGCHANGE};

pub fn query() -> PowerState {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return PowerState::default();
    }
    from_status(s.BatteryFlag, s.BatteryLifePercent, s.ACLineStatus)
}

/// `BatteryFlag`: 128 = sin batería, 255 = desconocido, bit 8 = cargando.
/// `ACLineStatus`: 1 = cargador enchufado (0 sin él, 255 desconocido).
pub fn from_status(flag: u8, percent: u8, ac_line: u8) -> PowerState {
    let has_battery = flag != 128 && flag != 255 && percent <= 100;
    PowerState {
        has_battery,
        percent: has_battery.then_some(percent),
        charging: has_battery && (flag & 8) != 0,
        ac_online: ac_line == 1,
    }
}

/// Pide a Windows que envíe `WM_POWERBROADCAST` a `hwnd` cuando cambie la
/// fuente de energía o el porcentaje de batería.
pub fn register(hwnd: HWND) {
    unsafe {
        for guid in [&GUID_ACDC_POWER_SOURCE, &GUID_BATTERY_PERCENTAGE_REMAINING] {
            if let Err(e) = RegisterPowerSettingNotification(HANDLE(hwnd.0), guid, DEVICE_NOTIFY_WINDOW_HANDLE) {
                crate::pwarn!("RegisterPowerSettingNotification failed: {e}");
            }
        }
    }
}

/// El aviso de que la pantalla de esta sesión se apaga o se enciende: llega a
/// `hwnd` con el mismo `WM_POWERBROADCAST` ([`screen_on`]), y nada más ponerlo,
/// uno con cómo está ahora. Se quita al soltarlo.
pub struct ScreenNotice(#[allow(dead_code)] Owned<HPOWERNOTIFY>); // se guarda para que, al soltarlo, se quite

impl ScreenNotice {
    /// Sin él no se sabe que la pantalla se apaga, y se sigue midiendo.
    pub fn new(hwnd: HWND) -> Option<Self> {
        let added = unsafe { RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_SESSION_DISPLAY_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE) };
        match added {
            Ok(h) => Some(Self(unsafe { Owned::new(h) })),
            Err(e) => {
                crate::pwarn!("power: no screen notice ({e})");
                None
            }
        }
    }
}

/// El `wParam` con el que vuelve por la cola un aviso de la pantalla que llegó
/// con la app prestada: el de Windows trae un puntero, y no puede. Windows no
/// usa este número.
pub const SCREEN_MARK: usize = 0x4e53;

/// Si este `WM_POWERBROADCAST` es de la pantalla, si queda encendida. Atenuada
/// cuenta como encendida: se ve.
pub fn screen_on(wp: WPARAM, lp: LPARAM) -> Option<bool> {
    if wp.0 == SCREEN_MARK {
        return Some(lp.0 != 0);
    }
    if wp.0 != PBT_POWERSETTINGCHANGE as usize {
        return None;
    }
    // SAFETY: con ese `wParam`, Windows pasa un POWERBROADCAST_SETTING que vale
    // mientras dura el mensaje.
    let s = unsafe { (lp.0 as *const POWERBROADCAST_SETTING).as_ref() }?;
    (s.PowerSetting == GUID_SESSION_DISPLAY_STATUS && s.DataLength > 0).then(|| s.Data[0] != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_notice_of_the_screen_says_how_it_is() {
        let told = |s: &POWERBROADCAST_SETTING| screen_on(WPARAM(PBT_POWERSETTINGCHANGE as usize), LPARAM(s as *const _ as isize));
        let mut s = POWERBROADCAST_SETTING {
            PowerSetting: GUID_SESSION_DISPLAY_STATUS,
            DataLength: 4,
            Data: [0],
        };
        assert_eq!(told(&s), Some(false));
        // Encendida y atenuada.
        for on in [1, 2] {
            s.Data = [on];
            assert_eq!(told(&s), Some(true));
        }
        s.PowerSetting = GUID_ACDC_POWER_SOURCE;
        assert_eq!(told(&s), None);
        assert_eq!(screen_on(WPARAM(PBT_POWERSETTINGCHANGE as usize), LPARAM(0)), None);
        assert_eq!(screen_on(WPARAM(SCREEN_MARK), LPARAM(1)), Some(true));
        assert_eq!(screen_on(WPARAM(0), LPARAM(1)), None);
    }

    #[test]
    fn ac_line_is_the_charger_not_the_charge_bit() {
        // Cargador puesto y batería llena: Windows apaga el bit de "cargando"
        // (o lo enciende y apaga con un límite de carga al 80 %), pero el
        // cargador sigue enchufado.
        let full = from_status(1, 100, 1);
        assert!(full.ac_online && !full.charging);
        let charging = from_status(1 | 8, 64, 1);
        assert!(charging.ac_online && charging.charging);
        let battery = from_status(1, 64, 0);
        assert!(!battery.ac_online && !battery.charging);
        // ACLineStatus 255: desconocido, como sin cargador.
        assert!(!from_status(1, 64, 255).ac_online);
    }

    #[test]
    fn battery_flags_decode() {
        assert_eq!(
            from_status(128, 255, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(255, 255, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(1, 70, 0),
            PowerState {
                has_battery: true,
                percent: Some(70),
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(8 | 1, 70, 0),
            PowerState {
                has_battery: true,
                percent: Some(70),
                charging: true,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(0, 101, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
    }
}
