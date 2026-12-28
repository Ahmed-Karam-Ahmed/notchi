//! Ir a la pestaña del navegador donde suena algo (D527). Windows dice qué
//! navegador reproduce, pero no en qué pestaña: se busca por su nombre con UI
//! Automation, la interfaz de accesibilidad de Windows, y se le pide que se
//! seleccione, sin mandar ninguna tecla. Al log no va ningún título.
//!
//! Todo pasa en un hilo que nace con el clic y acaba en menos de [`LIMIT`]: cada
//! pregunta va al proceso del navegador y vuelve, y el hilo de UI no espera a
//! nadie (`docs/OPTIMIZACION.md`, reglas 19 y 32).

use crate::shell::bring;
use crate::sys::ComInit;
use notchi_core::nowplaying::pick_tab;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::{Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::IsIconic;

/// Lo que se busca como mucho. Se tarda de 75 a 250 ms (sonda del 2026-12-26).
const LIMIT: Duration = Duration::from_millis(500);
/// Entre dos intentos con una ventana que se está restaurando.
const RETRY: Duration = Duration::from_millis(30);
/// Hasta dónde se baja: en Opera, la que más, las pestañas están a 14.
const DEPTH: usize = 24;

/// Hay una búsqueda en marcha: otro clic no empieza la segunda.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Busca la pestaña que reproduce `title` en `windows`, las ventanas del
/// navegador de arriba abajo, y trae delante la suya. Si no aparece, la
/// primera, sin cambiar de pestaña. Solo tras un clic del usuario.
pub fn show(windows: Vec<HWND>, title: String) {
    let Some(&first) = windows.first() else { return };
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let windows: Vec<isize> = windows.iter().map(|w| w.0 as isize).collect();
    let spawned = std::thread::Builder::new().name("notchi-tab".into()).spawn(move || {
        find_and_show(&windows, &title);
        BUSY.store(false, Ordering::Release);
    });
    if let Err(e) = spawned {
        BUSY.store(false, Ordering::Release);
        crate::pwarn!("media tab: thread: {e}");
        bring(first);
    }
}

fn find_and_show(windows: &[isize], title: &str) {
    let start = Instant::now();
    let until = start + LIMIT;
    let window = |w: isize| HWND(w as _);
    let _com = ComInit::mta();
    let finder = Finder::new(until).inspect_err(|e| crate::pwarn!("media tab: {e}")).ok();
    let select = |w: isize| finder.as_ref().is_some_and(|f| f.select(window(w), title));
    let found = windows.iter().copied().find(|&w| select(w));
    let target = window(found.unwrap_or(windows[0]));
    let minimized = unsafe { IsIconic(target) }.as_bool();
    let shown = bring(target);
    let mut selected = found.is_some();
    // Edge no enseña sus pestañas minimizado: se miran al volver.
    while !selected && minimized && Instant::now() < until {
        std::thread::sleep(RETRY);
        selected = select(windows[0]);
    }
    let ms = start.elapsed().as_millis();
    crate::pinfo!("media tab: selected={selected} shown={shown} in {ms} ms");
}

struct Finder {
    uia: IUIAutomation2,
    /// Lo que se pide de cada elemento, para no volver a preguntar por él.
    asked: IUIAutomationCacheRequest,
    all: IUIAutomationCondition,
    until: Instant,
}

impl Finder {
    fn new(until: Instant) -> Result<Self> {
        unsafe {
            let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let asked = uia.CreateCacheRequest()?;
            asked.AddProperty(UIA_NamePropertyId)?;
            asked.AddProperty(UIA_ControlTypePropertyId)?;
            let all = uia.cast::<IUIAutomation>()?.ControlViewCondition()?;
            Ok(Self { uia, asked, all, until })
        }
    }

    /// Selecciona en la ventana `w` la pestaña que reproduce `title`. Dice si
    /// la encontró y el navegador la seleccionó.
    fn select(&self, w: HWND, title: &str) -> bool {
        let tab = self.find(w, title).ok().flatten();
        tab.is_some_and(|t| unsafe {
            t.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                .and_then(|item| item.Select())
                .is_ok()
        })
    }

    /// Baja nivel a nivel: las pestañas están arriba, y lo que pesa, la página
    /// (`Document`), no se abre nunca.
    fn find(&self, w: HWND, title: &str) -> Result<Option<IUIAutomationElement>> {
        if !self.in_time() {
            return Ok(None);
        }
        let mut level = vec![unsafe { self.uia.ElementFromHandle(w)? }];
        for _ in 0..DEPTH {
            let (mut next, mut tabs, mut names) = (Vec::new(), Vec::new(), Vec::new());
            for e in &level {
                if !self.in_time() {
                    return Ok(None);
                }
                // Una parte que se va a mitad no estropea las demás.
                let Ok(inside) = (unsafe { e.FindAllBuildCache(TreeScope_Children, &self.all, &self.asked) }) else {
                    continue;
                };
                for i in 0..unsafe { inside.Length()? } {
                    let e = unsafe { inside.GetElement(i)? };
                    let kind = unsafe { e.CachedControlType()? };
                    if kind == UIA_TabItemControlTypeId {
                        names.push(unsafe { e.CachedName()? }.to_string());
                        tabs.push(e);
                    } else if !LEAVES.contains(&kind) {
                        next.push(e);
                    }
                }
            }
            if let Some(i) = pick_tab(&names, title) {
                return Ok(Some(tabs.swap_remove(i)));
            }
            if next.is_empty() {
                break;
            }
            level = next;
        }
        Ok(None)
    }

    /// Si queda tiempo; y que ninguna pregunta espere más que él a un
    /// navegador que no contesta.
    fn in_time(&self) -> bool {
        let left = self.until.saturating_duration_since(Instant::now()).as_millis() as u32;
        left > 0
            && unsafe {
                self.uia
                    .SetConnectionTimeout(left)
                    .and_then(|()| self.uia.SetTransactionTimeout(left))
            }
            .is_ok()
    }
}

/// Donde no puede haber pestañas: la página, y lo que se pulsa o se lee.
const LEAVES: [UIA_CONTROLTYPE_ID; 7] = [
    UIA_DocumentControlTypeId,
    UIA_ButtonControlTypeId,
    UIA_EditControlTypeId,
    UIA_TextControlTypeId,
    UIA_ImageControlTypeId,
    UIA_MenuItemControlTypeId,
    UIA_HyperlinkControlTypeId,
];
