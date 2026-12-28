//! Icono del área de notificación y su menú (también con clic derecho sobre el notch).

use crate::events::WM_APP_TRAY;
use notchi_core::profiles::Profile;
use notchi_core::settings::Settings;
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Tray {
    hwnd: HWND,
}

impl Tray {
    pub fn add(hwnd: HWND) -> Result<Tray> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            // Pedir el tamaño de icono pequeño para que Windows elija los
            // fotogramas de 16-24 px del .ico; LoadIconW da el de 32 y lo encoge.
            let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            let icon = LoadImageW(hinst, PCWSTR(1 as _), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .or_else(|_| LoadIconW(hinst, PCWSTR(1 as _)))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_APP_TRAY,
                hIcon: icon,
                ..Default::default()
            };
            let tip: Vec<u16> = format!("Notchi {}", env!("CARGO_PKG_VERSION")).encode_utf16().collect();
            nid.szTip[..tip.len()].copy_from_slice(&tip);
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                return Err(windows::core::Error::from_win32());
            }
        }
        Ok(Tray { hwnd })
    }

    pub fn remove(self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCmd {
    /// Abrir la ventana de ajustes (D106).
    Settings,
    /// Start with Windows: ponerlo a este valor.
    Autostart(bool),
    /// La mascota en reposo (D102).
    Mascot(bool),
    /// El notch cerrado como una raya de 150×6 (D102).
    Minimal(bool),
    /// Pausar los avisos (No molestar hasta quitarlo; D179).
    PauseAlerts(bool),
    /// Un perfil hecho (D182).
    Profile(Profile),
    /// Volver a lo de antes del perfil elegido aquí.
    UndoProfile,
    Exit,
}

#[derive(Debug, PartialEq)]
pub enum MenuItem {
    Item { label: &'static str, cmd: MenuCmd, checked: bool },
    Sub { label: &'static str, items: Vec<MenuItem> },
    Separator,
}

fn item(label: &'static str, cmd: MenuCmd, checked: bool) -> MenuItem {
    MenuItem::Item { label, cmd, checked }
}

/// El menú (en el idioma activo, D147): Ajustes…, Arrancar con Windows (marcado según `autostart`, lo
/// que dice la clave Run o, hasta leerla, los ajustes), Mascota, Minimalista
/// y Salir (D102, D111). "Perfil" lleva los hechos, con el de ahora marcado,
/// y "Volver a lo de antes" si se acaba de elegir uno aquí (`undo`; D182).
pub fn menu_items(s: &Settings, autostart: Option<bool>, undo: bool) -> Vec<MenuItem> {
    let on = autostart.unwrap_or(s.autostart);
    let mut profiles: Vec<MenuItem> = Profile::ALL
        .iter()
        .map(|p| item(p.title(), MenuCmd::Profile(*p), p.in_use(s)))
        .collect();
    if undo {
        profiles.push(MenuItem::Separator);
        profiles.push(item(notchi_core::t!("Back to how it was"), MenuCmd::UndoProfile, false));
    }
    vec![
        item(notchi_core::t!("Settings\u{2026}"), MenuCmd::Settings, false),
        MenuItem::Separator,
        item(notchi_core::t!("Start with Windows"), MenuCmd::Autostart(!on), on),
        item(notchi_core::t!("Mascot"), MenuCmd::Mascot(!s.mascot), s.mascot),
        item(notchi_core::t!("Minimal"), MenuCmd::Minimal(!s.minimal), s.minimal),
        item(
            notchi_core::t!("Pause notifications"),
            MenuCmd::PauseAlerts(!s.alerts.paused),
            s.alerts.paused,
        ),
        MenuItem::Sub {
            label: notchi_core::t!("Profile"),
            items: profiles,
        },
        MenuItem::Separator,
        item(notchi_core::t!("Quit"), MenuCmd::Exit, false),
    ]
}

fn build(menu: HMENU, items: &[MenuItem], cmds: &mut Vec<MenuCmd>) {
    for it in items {
        unsafe {
            match it {
                MenuItem::Item { label, cmd, checked } => {
                    cmds.push(*cmd);
                    let id = cmds.len();
                    let w: Vec<u16> = label.encode_utf16().chain(Some(0)).collect();
                    let flags = MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
                }
                MenuItem::Sub { label, items } => {
                    let Ok(sub) = CreatePopupMenu() else { continue };
                    build(sub, items, cmds);
                    let w: Vec<u16> = label.encode_utf16().chain(Some(0)).collect();
                    // `DestroyMenu` del menú se lleva sus submenús.
                    let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, PCWSTR(w.as_ptr()));
                }
                MenuItem::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
        }
    }
}

/// Muestra el menú en `pt` (píxeles de pantalla); devuelve el comando elegido.
pub fn show_menu(owner: HWND, pt: POINT, items: &[MenuItem]) -> Option<MenuCmd> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let mut cmds = Vec::new();
        build(menu, items, &mut cmds);
        // Necesario para que el menú se cierre al hacer clic fuera; después
        // la app anterior recupera el foco.
        let mut keyboard = crate::focus::Keyboard::new(owner);
        keyboard.take("the menu");
        let mut flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY;
        if notchi_core::i18n::lang().rtl() {
            flags |= TPM_LAYOUTRTL;
        }
        let chosen = TrackPopupMenu(menu, flags, pt.x, pt.y, 0, owner, None);
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let idx = chosen.0 as usize;
        let cmd = if idx == 0 { None } else { cmds.get(idx - 1).copied() };
        keyboard.give_back();
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_starts_with_settings() {
        let items = menu_items(&Settings::default(), None, false);
        assert_eq!(items[0], item("Configuración\u{2026}", MenuCmd::Settings, false));
        assert_eq!(items[1], MenuItem::Separator);
        assert_eq!(items.len(), 9);
    }

    #[test]
    fn menu_has_autostart_mascot_minimal_pause_then_exit() {
        let s = Settings::default();
        let items = &menu_items(&s, None, false)[2..];
        assert_eq!(items.len(), 7);
        assert_eq!(
            items[0],
            item("Iniciar con Windows", MenuCmd::Autostart(false), true),
            "on by default, so clicking turns it off"
        );
        assert_eq!(items[1], item("Mascota", MenuCmd::Mascot(false), true));
        assert_eq!(items[2], item("Minimalista", MenuCmd::Minimal(true), false));
        assert_eq!(items[3], item("Pausar los avisos", MenuCmd::PauseAlerts(true), false));
        assert!(matches!(&items[4], MenuItem::Sub { label, .. } if *label == "Perfil"));
        assert_eq!(items[5], MenuItem::Separator);
        assert_eq!(items[6], item("Salir", MenuCmd::Exit, false));
        // En pausa sale marcado, y pulsarlo la quita.
        let mut paused = Settings::default();
        paused.alerts.paused = true;
        assert_eq!(
            menu_items(&paused, None, false)[5],
            item("Pausar los avisos", MenuCmd::PauseAlerts(false), true)
        );
    }

    #[test]
    fn the_menu_speaks_english_too() {
        let _en = notchi_core::i18n::scoped(notchi_core::i18n::Lang::EN);
        let labels: Vec<&str> = menu_items(&Settings::default(), None, false)
            .into_iter()
            .filter_map(|i| match i {
                MenuItem::Item { label, .. } | MenuItem::Sub { label, .. } => Some(label),
                MenuItem::Separator => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Settings\u{2026}",
                "Start with Windows",
                "Mascot",
                "Minimal",
                "Pause notifications",
                "Profile",
                "Quit"
            ]
        );
    }

    #[test]
    fn the_profiles_are_one_click_away_and_can_be_undone() {
        // D182: los hechos, con el de ahora marcado; tras elegir uno aquí,
        // también cómo volver.
        let sub = |s: &Settings, undo: bool| {
            menu_items(s, None, undo)
                .into_iter()
                .find_map(|i| match i {
                    MenuItem::Sub { items, .. } => Some(items),
                    _ => None,
                })
                .unwrap()
        };
        let s = Settings::default();
        assert_eq!(
            sub(&s, false),
            [
                item("Notchi", MenuCmd::Profile(Profile::Notchi), true),
                item("Ligero", MenuCmd::Profile(Profile::Light), false),
                item("Solo reloj", MenuCmd::Profile(Profile::Clock), false),
                item("Música", MenuCmd::Profile(Profile::Music), false),
                item("Productividad", MenuCmd::Profile(Profile::Productivity), false),
            ]
        );
        let light = Profile::Light.apply(&s);
        let items = sub(&light, true);
        assert_eq!(items[1], item("Ligero", MenuCmd::Profile(Profile::Light), true));
        assert_eq!(items[6], item("Volver a lo de antes", MenuCmd::UndoProfile, false));
    }

    #[test]
    fn the_run_key_wins_over_the_settings() {
        let s = Settings::default();
        let items = menu_items(&s, Some(false), false);
        assert_eq!(items[2], item("Iniciar con Windows", MenuCmd::Autostart(true), false));
    }
}
