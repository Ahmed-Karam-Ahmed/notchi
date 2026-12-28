//! Abrir archivos y carpetas del Shelf con su programa (spec del Shelf 6.3,
//! D84) o mostrarlos en su carpeta (D181), y traer al frente la ventana de lo
//! que suena (D159, al final). También lo que pide la página Escritorios: poner
//! delante una ventana y dar un paso a otro escritorio (D364).
//!
//! `ShellExecuteW` nunca corre en el hilo de UI: un controlador del Shell
//! puede montar ahí un bucle modal que se trague los mensajes del notch, y
//! una ruta UNC puede bloquear muchos segundos mientras la red agota el
//! plazo. Cada llamada va en un hilo `notchi-shell` corto (un STA). Solo se
//! abren rutas absolutas (`C:\…` o `\\servidor\recurso\…`); nada de
//! `ms-settings:`, `http:` ni nombres relativos que se buscarían en `PATH`,
//! salvo la lista de versiones de Notchi, que es una dirección fija (D200).
//! El log no lleva rutas.

use crate::sys::{self, ComInit};
#[cfg(not(test))]
use notchi_core::desktops::Key;
use notchi_core::desktops::Side;
use notchi_core::nowplaying::{find_player, pick_window, Player, WindowInfo};
use notchi_core::rules::is_link;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{w, Owned, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{
    CreateProcessW, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
};
#[cfg(not(test))]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY};
use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, IsUserAnAdmin, SHOpenFolderAndSelectItems, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetLastActivePopup, GetWindow, GetWindowLongPtrW, GetWindowTextW, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindowAsync, ASFW_ANY, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};

/// Llamadas al Shell a la vez. Las que se quedan colgadas en un recurso de
/// red que no responde ocupan una cada una; pasado esto, se rechazan las
/// nuevas en vez de amontonar hilos.
const MAX_IN_FLIGHT: usize = 8;
/// La ruta más larga que se acepta (el límite de las rutas extendidas).
const MAX_PATH_CHARS: usize = 32_767;

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Si `path` es una ruta absoluta que se puede dar al Shell: una unidad con
/// su separador (`C:\`) o una UNC con servidor y recurso.
fn openable(path: &str) -> bool {
    if path.is_empty() || path.chars().count() > MAX_PATH_CHARS {
        return false;
    }
    let b = path.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        return true;
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        let mut parts = rest.split('\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        return !server.is_empty() && !share.is_empty() && !server.starts_with('?') && !server.starts_with('.');
    }
    false
}

/// Abre un archivo o una carpeta con su programa, sin esperar.
pub fn open(path: &str) {
    // Una app de la carpeta "Aplicaciones" (`shell:AppsFolder\id`, D131) no
    // es una ruta, pero el Shell la abre igual; nada más fuera de las rutas.
    let shell_app = notchi_core::shell_app::is_shell_app(path);
    if !openable(path) && !shell_app {
        crate::pwarn!("shell: open refused (not an absolute path)");
        return;
    }
    run(path, if shell_app { Call::App } else { Call::Open });
}

/// Abre lo que dice una regla (D186): una ruta absoluta o un enlace de los
/// que valida `core::rules`, tal cual, sin argumentos, sin permiso para
/// ponerse delante y nunca como administrador. Si Notchi corre elevado no
/// abre nada: el programa heredaría sus permisos. Dice si lo intenta.
///
/// `downloaded` corre en el hilo del Shell si el programa no se abre por
/// estar marcado como bajado de Internet.
pub fn open_from_rule(target: &str, downloaded: Box<dyn FnOnce() + Send>) -> bool {
    // SAFETY: sin argumentos.
    let admin = unsafe { IsUserAnAdmin() }.as_bool();
    if admin || !notchi_core::rules::openable(target) {
        crate::pwarn!(
            "rules: open refused ({})",
            if admin { "Notchi runs as administrator" } else { "bad path" }
        );
        return false;
    }
    run(target, Call::Rule(downloaded))
}

/// Abre en el navegador la lista completa de cambios, en GitHub (D200): solo
/// cuando el usuario pulsa su botón, y siempre la misma dirección.
pub fn open_full_list() {
    run(notchi_core::news::FULL_LIST_URL, Call::App);
}

/// Lo que se pide al Shell.
enum Call {
    Open,
    /// Una app de "Aplicaciones" o la lista de versiones: no es una ruta.
    App,
    Reveal,
    /// Lo que se hace si no se abre por estar bajado de Internet.
    Rule(Box<dyn FnOnce() + Send>),
}

/// Abre la carpeta de un archivo o carpeta con él elegido, en el Explorador,
/// sin esperar (D181). Solo rutas absolutas, como `open`.
pub fn reveal(path: &str) {
    if !openable(path) {
        crate::pwarn!("shell: reveal refused (not an absolute path)");
        return;
    }
    run(path, Call::Reveal);
}

/// La llamada al Shell en su hilo corto. Dice si salió.
fn run(path: &str, call: Call) -> bool {
    if IN_FLIGHT.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open refused ({MAX_IN_FLIGHT} calls still running)");
        return false;
    }
    let target = path.to_string();
    let spawned = std::thread::Builder::new().name("notchi-shell".into()).spawn(move || {
        unsafe {
            let _com = ComInit::sta();
            let link = matches!(call, Call::Rule(_)) && is_link(&target);
            if !matches!(call, Call::App) && !link && std::fs::metadata(&target).is_err() {
                crate::pwarn!("shell: open refused (not found)");
            } else if let Call::Rule(downloaded) = call {
                match open_quietly(&target, link) {
                    Ok(true) => crate::pinfo!("rules: opened {}", if link { "a link" } else { "a program or a file" }),
                    Ok(false) => {
                        crate::pwarn!("rules: open refused (marked as downloaded)");
                        downloaded();
                    }
                    Err(e) => crate::pwarn!("rules: open failed ({e})"),
                }
            } else {
                // El clic fue en el notch, que nunca se activa: sin esto, lo
                // que se abre podría quedar detrás de la ventana de delante.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                if matches!(call, Call::Reveal) {
                    // Sin línea de órdenes que montar: el Shell recibe el
                    // elemento ya resuelto.
                    let item = ILCreateFromPathW(&HSTRING::from(target.as_str()));
                    if item.is_null() {
                        crate::pwarn!("shelf: reveal failed (no item)");
                    } else {
                        if let Err(e) = SHOpenFolderAndSelectItems(item, None, 0) {
                            crate::pwarn!("shelf: reveal failed ({e})");
                        }
                        ILFree(Some(item.cast_const()));
                    }
                } else {
                    let r = ShellExecuteW(None, w!("open"), &HSTRING::from(target.as_str()), None, None, SW_SHOWNORMAL);
                    if (r.0 as isize) <= 32 {
                        crate::pwarn!("shelf: open failed ({})", r.0 as isize);
                    }
                }
            }
        }
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open thread failed to start: {e}");
        return false;
    }
    true
}

/// Por dónde se abre lo que pide una regla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// `CreateProcess`, que falla si el programa pide ser administrador en
    /// vez de elevarlo (el Shell eleva algunos de Windows sin preguntar).
    Process,
    /// El Shell, con el programa de ese archivo.
    Shell,
    /// No se abre: es un programa o un guion marcado como bajado de Internet.
    /// Con `CreateProcess`, Windows no lo revisaría; con el Shell, saldría su
    /// pregunta, o la de administrador, sin que el usuario haya hecho nada.
    Downloaded,
}

fn way(target: &str) -> Way {
    if is_link(target) || Path::new(target).is_dir() {
        return Way::Shell;
    }
    let program = has_ext(target, &["exe", "com"]);
    let script = has_ext(target, &["bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta"]);
    if (program || script) && std::fs::metadata(format!("{target}:Zone.Identifier")).is_ok() {
        Way::Downloaded
    } else if program {
        Way::Process
    } else {
        Way::Shell
    }
}

/// Abre `target` sin activar su ventana y desde su propia carpeta. `false`
/// si no se abre por estar marcado como bajado de Internet.
unsafe fn open_quietly(target: &str, link: bool) -> windows::core::Result<bool> {
    let way = way(target);
    if way == Way::Downloaded {
        return Ok(false);
    }
    let folder = Path::new(target).parent().filter(|_| !link).map(|p| HSTRING::from(p.as_os_str()));
    let dir = folder.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr()));
    let name = HSTRING::from(target);
    if way == Way::Process {
        let mut line: Vec<u16> = format!("\"{target}\"").encode_utf16().chain(Some(0)).collect();
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESHOWWINDOW,
            wShowWindow: SW_SHOWNOACTIVATE.0 as u16,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessW(
            &name,
            PWSTR(line.as_mut_ptr()),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            dir,
            &si,
            &mut pi,
        )?;
        drop([pi.hThread, pi.hProcess].map(|h| Owned::new(h)));
        return Ok(true);
    }
    let r = ShellExecuteW(None, w!("open"), &name, None, dir, SW_SHOWNOACTIVATE);
    if (r.0 as isize) <= 32 {
        return Err(windows::core::Error::from_win32());
    }
    Ok(true)
}

fn has_ext(path: &str, list: &[&str]) -> bool {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
    list.iter().any(|x| ext.eq_ignore_ascii_case(x))
}

/// `System.AppUserModel.ID`: la app a la que pertenece una ventana.
const PKEY_APP_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

/// Trae al frente la ventana de la app `app_id` que reproduce `media_title`
/// (D159). Recorre las ventanas solo aquí, al pulsar, y en el hilo de UI:
/// Windows deja cambiar la ventana de delante a quien recibió el clic. Con
/// `tabs`, si suena en una pestaña que no se ve, sigue en `browser_tab` (D527).
/// Al log no va ningún título.
pub fn show_media_window(app_id: &str, media_title: &str, tabs: bool) {
    let (mut windows, aside): (Vec<_>, Vec<_>) = desktop_windows().into_iter().partition(|w| !w.aside);
    // Detrás, las que no se ven aquí (otro escritorio, una app suspendida) y
    // las fijadas encima (imagen en imagen): solo si no hay otra mejor.
    windows.extend(aside);
    let infos: Vec<WindowInfo> = windows.iter().map(|w| w.info.clone()).collect();
    let player = if tabs {
        find_player(&infos, app_id, media_title)
    } else {
        pick_window(&infos, app_id, media_title).map_or(Player::Missing, Player::Window)
    };
    let i = match player {
        Player::Window(i) => i,
        Player::Tab(own) => {
            let own = own.iter().map(|&i| windows[i].hwnd).collect();
            return crate::browser_tab::show(own, media_title.to_string());
        }
        Player::Missing => return crate::pinfo!("shell: media window not found"),
    };
    if bring(windows[i].hwnd) {
        crate::pinfo!("shell: media window shown");
    } else {
        crate::pwarn!("shell: Windows did not let the media window come to the front");
    }
}

/// Pone delante la ventana `root` de otro programa, y la restaura si está
/// minimizada. Solo tras un clic del usuario. Dice si Windows deja.
pub(crate) fn bring(root: HWND) -> bool {
    unsafe {
        if IsIconic(root).as_bool() {
            // Sin esperar: la ventana de otro programa puede estar colgada.
            let _ = ShowWindowAsync(root, SW_RESTORE);
        }
        // Con un diálogo abierto, la que atiende es la del diálogo.
        let popup = GetLastActivePopup(root);
        let target = if IsWindowVisible(popup).as_bool() { popup } else { root };
        SetForegroundWindow(target).as_bool()
    }
}

/// La ventana que se pulsó en la página Escritorios, si sigue siendo del mismo
/// proceso: Windows reutiliza los números. Dice si quedó delante.
pub fn show_window(hwnd: isize, pid: u32) -> bool {
    #[cfg(test)]
    if let Some(shown) = fake::SHOWN.get() {
        return shown;
    }
    let hwnd = HWND(hwnd as _);
    let now = sys::window_thread(hwnd).1;
    if now == 0 || now != pid {
        crate::pinfo!("desktops: that window is gone");
        return false;
    }
    let shown = bring(hwnd);
    if !shown {
        crate::pwarn!("desktops: Windows did not let the window come to the front");
    }
    shown
}

/// Un paso al escritorio de al lado con Win+Ctrl+flecha, la única forma que ha
/// funcionado (sonda del 2026-12-24). Solo tras un clic del usuario, y nunca con
/// una tecla modificadora pulsada: sería otro atajo. Dice si se dio.
pub fn step_desktop(side: Side) -> bool {
    if modifier_down() {
        crate::pinfo!("desktops: not switched, a modifier key is down");
        return false;
    }
    let sent = side.press(&mut send_keys);
    if let Err(down) = sent {
        crate::pwarn!("desktops: Windows did not take the keys ({down} still down)");
    }
    sent.is_ok()
}

/// Si el usuario tiene pulsada Mayús, Control, Alt o Windows en este momento.
#[cfg(not(test))]
fn modifier_down() -> bool {
    let down = |vk: &VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0.into()) } < 0;
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter().any(down)
}

/// Cuántas acepta Windows.
#[cfg(not(test))]
fn send_keys(keys: &[Key]) -> usize {
    let input = |k: &Key| {
        let vk = VIRTUAL_KEY(k.vk);
        // Las flechas y la de Windows son del teclado extendido; Control, no.
        let extended = if vk == VK_CONTROL {
            KEYBD_EVENT_FLAGS(0)
        } else {
            KEYEVENTF_EXTENDEDKEY
        };
        let up = if k.up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        let ki = KEYBDINPUT {
            wVk: vk,
            wScan: unsafe { MapVirtualKeyW(k.vk.into(), MAPVK_VK_TO_VSC) } as u16,
            dwFlags: extended | up,
            ..Default::default()
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki },
        }
    };
    let inputs: Vec<INPUT> = keys.iter().map(input).collect();
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) as usize }
}

/// En los tests no sale ni una tecla: se apunta lo que se habría mandado.
#[cfg(test)]
pub(crate) mod fake {
    use notchi_core::desktops::Key;
    use std::cell::{Cell, RefCell};

    thread_local! {
        pub static HELD: Cell<bool> = const { Cell::new(false) };
        /// Lo que contesta `show_window`; `None`, lo que diga Windows.
        pub static SHOWN: Cell<Option<bool>> = const { Cell::new(None) };
        pub static SENT: RefCell<Vec<Key>> = const { RefCell::new(Vec::new()) };
    }

    pub fn modifier_down() -> bool {
        HELD.get()
    }

    pub fn send_keys(keys: &[Key]) -> usize {
        SENT.with_borrow_mut(|s| s.extend(keys));
        keys.len()
    }
}
#[cfg(test)]
use fake::{modifier_down, send_keys};

pub(crate) struct DesktopWindow {
    pub(crate) hwnd: HWND,
    pub(crate) pid: u32,
    pub(crate) info: WindowInfo,
    /// De dónde sale su icono: su programa, o `shell:AppsFolder\id` si viene en
    /// un paquete. Vacío si Windows no lo dice.
    pub(crate) app: String,
    /// `DWMWA_CLOAKED`: quién la esconde, 0 si nadie.
    pub(crate) cloaked: u32,
    aside: bool,
}

/// Las ventanas de otros programas que saldrían en la barra de tareas, de
/// arriba abajo.
pub(crate) fn desktop_windows() -> Vec<DesktopWindow> {
    // El almacén de propiedades de una ventana es un objeto COM: sin un
    // apartamento propio usaría el de otro hilo, que puede cerrarse a medias.
    let _com = ComInit::sta();
    sys::windows().into_iter().filter_map(|w| unsafe { describe(w) }).collect()
}

unsafe fn describe(hwnd: HWND) -> Option<DesktopWindow> {
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
    if !IsWindowVisible(hwnd).as_bool() || owned || style & WS_EX_TOOLWINDOW.0 != 0 {
        return None;
    }
    let pid = sys::window_thread(hwnd).1;
    if pid == GetCurrentProcessId() {
        return None;
    }
    // Entre procesos no manda mensajes: no se queda esperando a una ventana
    // colgada.
    let mut title = [0u16; 512];
    let n = GetWindowTextW(hwnd, &mut title).max(0) as usize;
    if n == 0 {
        return None;
    }
    let (path, package_id) = process_image(pid).unwrap_or_default();
    let exe_stem = stem(&path).unwrap_or_default();
    let app_id = window_app_id(hwnd);
    let app = icon_source(&path, &exe_stem, package_id.as_deref(), app_id.as_deref());
    let cloaked = sys::cloaked(hwnd);
    Some(DesktopWindow {
        hwnd,
        pid,
        info: WindowInfo {
            title: String::from_utf16_lossy(&title[..n]),
            exe_stem,
            app_id: app_id.or(package_id).unwrap_or_default(),
        },
        app,
        cloaked,
        aside: cloaked != 0 || style & WS_EX_TOPMOST.0 != 0,
    })
}

/// El programa del proceso `pid`, sin carpeta ni extensión, y su
/// identificador de app si viene en un paquete (Spotify de la Store).
pub(crate) fn process_identity(pid: u32) -> Option<(String, Option<String>)> {
    let (path, id) = process_image(pid)?;
    Some((stem(&path)?, id))
}

fn stem(path: &str) -> Option<String> {
    Some(std::path::Path::new(path).file_stem()?.to_string_lossy().into_owned())
}

/// Lo que se pide al trabajador de miniaturas para el icono de una ventana. Las
/// de la Store viven en `ApplicationFrameHost`, y su programa no tiene icono: el
/// bueno es el de la app.
fn icon_source(path: &str, stem: &str, package: Option<&str>, window: Option<&str>) -> String {
    let framed = stem.eq_ignore_ascii_case("ApplicationFrameHost");
    match package.or(window.filter(|_| framed)) {
        Some(id) => format!("{}{id}", notchi_core::shell_app::APPS_FOLDER),
        None => path.to_string(),
    }
}

/// La ruta del programa del proceso `pid` y su identificador de app, si viene en
/// un paquete.
fn process_image(pid: u32) -> Option<(String, Option<String>)> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let mut id = [0u16; 256];
    let mut id_len = id.len() as u32;
    let packaged = unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let read = QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let packaged = GetApplicationUserModelId(*process, &mut id_len, PWSTR(id.as_mut_ptr())).is_ok();
        read.ok()?;
        packaged
    };
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    // `id_len` cuenta el nulo final.
    let id = packaged.then(|| String::from_utf16_lossy(&id[..id_len.saturating_sub(1) as usize]));
    Some((path, id))
}

/// El identificador de app que lleva puesto la ventana (las de la Store, que
/// viven todas en `ApplicationFrameHost`, y algunas de escritorio).
unsafe fn window_app_id(hwnd: HWND) -> Option<String> {
    let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
    let id = store.GetValue(&PKEY_APP_ID).ok()?.to_string();
    (!id.is_empty()).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    #[test]
    fn a_window_of_this_process_is_never_offered() {
        // Recorre el escritorio de verdad (puede no haber ninguna ventana):
        // las que da son de otros programas, con título y con su exe.
        let (me, _) = process_identity(std::process::id()).expect("el exe de los tests");
        assert!(!me.is_empty() && !me.ends_with(".exe"));
        for w in desktop_windows() {
            assert!(!w.info.title.is_empty());
            assert_ne!(w.info.exe_stem, me);
            assert_ne!(w.pid, std::process::id());
        }
    }

    #[test]
    fn the_icon_of_a_store_app_is_not_the_one_of_its_frame() {
        let exe = r"C:\Windows\System32\ApplicationFrameHost.exe";
        let id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        let app = format!(r"shell:AppsFolder\{id}");
        assert_eq!(icon_source(exe, "ApplicationFrameHost", None, Some(id)), app);
        assert_eq!(icon_source(r"C:\x\Spotify.exe", "Spotify", Some(id), None), app, "la de un paquete");
        // La de un programa normal lleva a veces un id propio que no es una app.
        assert_eq!(icon_source(r"C:\x\a.exe", "a", None, Some("Chrome")), r"C:\x\a.exe");
        assert_eq!(icon_source("", "", None, None), "", "un proceso que no se deja mirar");
    }

    #[test]
    fn a_rule_opens_each_thing_by_the_way_that_never_elevates() {
        let d = std::env::temp_dir().join(format!("notchi-way-{}", std::process::id()));
        std::fs::create_dir_all(d.join("carpeta.exe")).unwrap();
        let path = |n: &str| d.join(n).to_str().unwrap().to_string();
        let file = |n: &str, downloaded: bool| {
            std::fs::write(d.join(n), b"x").unwrap();
            if downloaded {
                std::fs::write(path(&format!("{n}:Zone.Identifier")), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
            }
            path(n)
        };
        assert_eq!(way(&file("a.exe", false)), Way::Process);
        assert_eq!(way(&file("b.COM", false)), Way::Process);
        // El Shell elevaría el programa que lo pida y preguntaría por él.
        assert_eq!(way(&file("setup.exe", true)), Way::Downloaded);
        for script in ["a.bat", "a.CMD", "a.vbs", "a.js", "a.wsf", "a.hta"] {
            assert_eq!(way(&file(script, true)), Way::Downloaded, "{script}");
        }
        assert_eq!(way(&file("b.bat", false)), Way::Shell);
        // Un documento bajado se abre con su programa, como siempre.
        assert_eq!(way(&file("a.pdf", true)), Way::Shell);
        assert_eq!(way(&path("carpeta.exe")), Way::Shell, "una carpeta");
        assert_eq!(way("https://example.com/setup.exe"), Way::Shell);
        // Desaparecido por el camino: falla, no pasa por el Shell.
        assert_eq!(way(&path("no.exe")), Way::Process);
        // Al desbloquearlo en sus Propiedades, sí.
        std::fs::remove_file(path("setup.exe:Zone.Identifier")).unwrap();
        assert_eq!(way(&path("setup.exe")), Way::Process);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_window_that_is_gone_or_changed_hands_is_not_shown() {
        // Un número que Windows ya dio a otro: no se toca nada.
        let front = unsafe { GetForegroundWindow() };
        assert!(!show_window(1, 1));
        assert!(!show_window(front.0 as isize, u32::MAX));
        assert_eq!(unsafe { GetForegroundWindow() }, front);
    }

    #[test]
    fn openable_only_absolute_paths() {
        assert!(openable(r"C:\a.txt"));
        assert!(openable(r"c:/Users/x"));
        assert!(openable(r"\\srv\share\a"));
        assert!(!openable("a.txt"));
        assert!(!openable(r"C:a.txt"));
        assert!(!openable("ms-settings:"));
        assert!(!openable("http://x"));
        assert!(!openable(r"\\srv"));
        assert!(!openable(""));
        assert!(!openable(&format!("C:\\{}", "a".repeat(40_000))));
    }
}
