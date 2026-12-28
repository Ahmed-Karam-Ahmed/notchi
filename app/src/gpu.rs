//! Lo que comparten los notches para pintar: las factorías (`Kit`) y el
//! dispositivo de la GPU (`GpuShared`, D330). Cada notch tiene encima lo suyo
//! en su `Gfx`: su contexto, su swapchain y su ventana visual. Con un segundo
//! notch se paga su superficie, y no otro dispositivo de unos 30 MB.
//!
//! Cuándo se suelta, a quién se avisa y cuándo se rinde lo decide
//! `core::gpu_share`. Todo es del hilo de la interfaz; solo la creación del
//! dispositivo D3D11 va en `notchi-gpu` (O30).

use crate::events::{SendHwnd, WM_APP_GPU_READY};
use crate::glass::Shader;
use crate::icons::Icon;
use notchi_core::gpu_share::{Goodbye, GpuShare};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;
use windows::core::{w, Error, Interface, Result, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{BOOL, E_FAIL, E_NOTIMPL, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::IDCompositionDevice;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Un icono, en geometrías de Direct2D: cada parte y si va rellena.
pub type IconGeometry = Rc<[(ID2D1PathGeometry, bool)]>;

/// Las factorías y lo que sale de ellas sin depender de la ventana, de su
/// escala ni de la GPU. Uno para todos los notches; Configuración y los bancos
/// de pintado, que pintan por software, tienen el suyo.
pub struct Kit {
    pub d2d: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    /// La familia de letra: la de la interfaz de Windows (Segoe UI Variable o
    /// Segoe UI) o la de Rusty Files, y cuántas veces ha cambiado.
    family: RefCell<Vec<u16>>,
    font_turn: Cell<u32>,
    foreign: Cell<bool>,
    pub round_stroke: ID2D1StrokeStyle,
    pub icons: RefCell<HashMap<Icon, IconGeometry>>,
}

impl Kit {
    pub fn new() -> Result<Rc<Self>> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let round_stroke = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            #[cfg(test)]
            let wanted = TEST_FONT.get();
            #[cfg(not(test))]
            let wanted = None;
            let (family, found) = pick_font_family(&dwrite, wanted);
            Ok(Rc::new(Self {
                d2d,
                dwrite,
                family: RefCell::new(family),
                font_turn: Cell::new(0),
                foreign: Cell::new(is_foreign(wanted, found)),
                round_stroke,
                icons: RefCell::default(),
            }))
        }
    }
}

#[cfg(test)]
thread_local! {
    /// La letra con la que nace cada `Kit` de este hilo, para el banco de los
    /// textos.
    pub static TEST_FONT: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// En los textos de este hilo, los caracteres del primero al último van con
    /// esa letra cuando la de la interfaz no los tiene: hace de un Windows con
    /// otra letra de reserva.
    pub static TEST_FALLBACK: Cell<Option<(u32, u32, &'static str)>> = const { Cell::new(None) };
}

impl Kit {
    /// Cambia la familia de letra; `None`, o una que no está instalada, la de
    /// siempre. Cada `Gfx` rehace sus textos en el frame siguiente. Dice si
    /// se usa la pedida.
    pub fn set_family(&self, name: Option<&str>) -> bool {
        let (family, found) = pick_font_family(&self.dwrite, name);
        self.foreign.set(is_foreign(name, found));
        if *self.family.borrow() != family {
            *self.family.borrow_mut() = family;
            self.font_turn.set(self.font_turn.get() + 1);
        }
        found || name.is_none()
    }

    /// Si la letra no es de las de la interfaz de Windows: puede ser más ancha.
    pub fn foreign_font(&self) -> bool {
        self.foreign.get()
    }

    /// Cambia cuando cambia la familia: lo hecho con la de antes ya no vale.
    pub fn font_turn(&self) -> u32 {
        self.font_turn.get()
    }

    pub fn text_format(&self, size: f32, weight: DWRITE_FONT_WEIGHT, locale: &str) -> Result<IDWriteTextFormat> {
        let family = self.family.borrow();
        unsafe {
            self.dwrite.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                &windows::core::HSTRING::from(locale),
            )
        }
    }
}

/// La letra de la interfaz: Windows 11 trae "Segoe UI Variable"; Windows 10,
/// "Segoe UI".
pub(crate) const STOCK_FONTS: [&str; 3] = ["Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"];

/// Si una letra pedida y encontrada no es de las de la interfaz.
fn is_foreign(name: Option<&str>, found: bool) -> bool {
    found && name.is_some_and(|n| !STOCK_FONTS.iter().any(|s| s.eq_ignore_ascii_case(n)))
}

/// La familia `wanted` si está instalada (`true`); si no, la de la interfaz.
fn pick_font_family(dwrite: &IDWriteFactory, wanted: Option<&str>) -> (Vec<u16>, bool) {
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
    unsafe {
        let mut coll: Option<IDWriteFontCollection> = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_ok() {
            if let Some(coll) = coll {
                for (i, name) in wanted.into_iter().chain(STOCK_FONTS).enumerate() {
                    let w = wide(name);
                    let mut index = 0u32;
                    let mut exists = BOOL(0);
                    if coll.FindFamilyName(PCWSTR(w.as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool() {
                        return (w, wanted.is_some() && i == 0);
                    }
                }
            }
        }
    }
    (wide("Segoe UI"), false)
}

/// `STABAR_RENDERER=software` forces the software renderer (troubleshooting).
fn gpu_wanted() -> bool {
    !std::env::var("STABAR_RENDERER").is_ok_and(|v| v.trim().eq_ignore_ascii_case("software"))
}

/// Microsoft's PCI vendor id and the Basic Render Driver's device id: a
/// "hardware" adapter that is really WARP (VMs and CI runners without a GPU).
const MICROSOFT_VENDOR: u32 = 0x1414;
const BASIC_RENDER_DEVICE: u32 = 0x8C;

/// A Direct3D 11 device that Direct2D can draw with: the GPU, else WARP.
unsafe fn create_d3d_device() -> Result<MadeDevice> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
        D3D_FEATURE_LEVEL_9_3,
        D3D_FEATURE_LEVEL_9_2,
        D3D_FEATURE_LEVEL_9_1,
    ];
    let mut last = None;
    for (driver, warp) in [(D3D_DRIVER_TYPE_HARDWARE, false), (D3D_DRIVER_TYPE_WARP, true)] {
        // Runtimes that don't know 11.1 reject the whole list: retry without it.
        for lv in [&levels[..], &levels[1..]] {
            let (mut dev, mut ctx) = (None, None);
            match D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(lv),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            ) {
                Ok(()) => {
                    if let (Some(d), Some(c)) = (dev, ctx) {
                        return Ok(MadeDevice(d, c, warp));
                    }
                }
                Err(e) => last = Some(e),
            }
        }
    }
    Err(last.unwrap_or_else(|| E_NOTIMPL.into()))
}

/// `DCompositionCreateDevice`, looked up at run time from System32 (it is
/// missing or a stub on some systems, and must never load from the app folder).
unsafe fn dcomp_create_device(dxgi: &IDXGIDevice) -> Result<IDCompositionDevice> {
    type Create = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    let lib = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let Some(f) = GetProcAddress(lib, windows::core::s!("DCompositionCreateDevice")) else {
        return Err(E_NOTIMPL.into());
    };
    let create: Create = std::mem::transmute(f);
    let mut out = std::ptr::null_mut();
    create(dxgi.as_raw(), &IDCompositionDevice::IID, &mut out).ok()?;
    if out.is_null() {
        return Err(E_NOTIMPL.into());
    }
    Ok(IDCompositionDevice::from_raw(out))
}

/// A D3D11 device made on another thread (O30). The device is free-threaded;
/// the immediate context is only handed over, never shared.
struct MadeDevice(ID3D11Device, ID3D11DeviceContext, bool);
unsafe impl Send for MadeDevice {}

/// El dispositivo de la GPU: Direct3D 11, y Direct2D y DirectComposition
/// encima. Vive mientras alguien tenga un `Rc`.
pub struct Device {
    // El orden de los campos es el de soltarlos: Direct3D, el último.
    /// Los sombreadores del cristal, hechos al usarlo por primera vez (D113).
    shader: RefCell<Option<Rc<Shader>>>,
    pub dcomp: IDCompositionDevice,
    pub d2d: ID2D1Device,
    pub dxgi: IDXGIFactory2,
    /// El contexto inmediato, uno para todos: cada notch pone todo su estado
    /// antes de dibujar y acaba su frame antes de que empiece otro.
    pub ctx: ID3D11DeviceContext,
    pub d3d: ID3D11Device,
    /// Cuál es (`GpuShare::current`).
    number: u32,
    pub warp: bool,
    /// The adapter is Microsoft's software rasterizer (WARP, or the Basic
    /// Render Driver a machine without a GPU driver offers as "hardware").
    pub soft_adapter: bool,
    /// Lo que tardó en su hilo.
    pub ms: u128,
}

impl Device {
    /// The rest over a device from [`create_d3d_device`]: what belongs to
    /// this thread.
    unsafe fn new(factory: &ID2D1Factory, made: MadeDevice, number: u32, ms: u128) -> Result<Self> {
        let MadeDevice(d3d, ctx, warp) = made;
        let dxgi: IDXGIDevice = d3d.cast()?;
        let d2d = factory.cast::<ID2D1Factory1>()?.CreateDevice(&dxgi)?;
        let adapter = dxgi.GetAdapter()?;
        let (soft_adapter, name) = match adapter.GetDesc() {
            Ok(d) => (
                warp || (d.VendorId == MICROSOFT_VENDOR && d.DeviceId == BASIC_RENDER_DEVICE),
                String::from_utf16_lossy(&d.Description),
            ),
            Err(_) => (warp, String::new()),
        };
        let device = Self {
            shader: RefCell::default(),
            dcomp: dcomp_create_device(&dxgi)?,
            d2d,
            dxgi: adapter.GetParent()?,
            ctx,
            d3d,
            number,
            warp,
            soft_adapter,
            ms,
        };
        crate::pinfo!(
            "renderer: adapter {}{}",
            name.trim_end_matches('\0'),
            if soft_adapter { " (software rasterizer)" } else { "" }
        );
        Ok(device)
    }

    /// Si Windows no lo ha dado por perdido.
    pub fn alive(&self) -> bool {
        unsafe { self.d3d.GetDeviceRemovedReason() }.is_ok()
    }

    /// Los sombreadores del cristal. Si aquí no se pueden hacer, el error.
    pub fn shader(&self) -> Result<Rc<Shader>> {
        if let Some(s) = self.shader.borrow().as_ref() {
            return Ok(s.clone());
        }
        let made = Rc::new(unsafe { Shader::new(&self.d3d) }?);
        crate::pinfo!("glass: shader ready");
        Ok(self.shader.borrow_mut().insert(made).clone())
    }
}

/// `e` dice que se perdió el dispositivo, y no que algo no se pueda hacer.
pub fn is_loss(e: &Error) -> bool {
    [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG].contains(&e.code())
}

/// El dispositivo que se está creando en `notchi-gpu` y desde cuándo (O30).
type Pending = (Receiver<Result<MadeDevice>>, Instant);

/// La GPU de todos los notches. `App` lo tiene, y cada `Gfx` de un notch.
pub struct GpuShared {
    pub kit: Rc<Kit>,
    /// Quién recibe `WM_APP_GPU_READY`: la auxiliar, que no se va con ninguna
    /// pantalla.
    notify: HWND,
    share: RefCell<GpuShare>,
    device: RefCell<Option<Rc<Device>>>,
    pending: RefCell<Option<Pending>>,
}

impl GpuShared {
    /// Sin crear el dispositivo: llega con el primer notch que lo use (O5).
    pub fn new(notify: HWND) -> Result<Rc<Self>> {
        let allowed = gpu_wanted();
        if !allowed {
            crate::pinfo!("renderer: software (STABAR_RENDERER=software)");
        }
        Ok(Rc::new(Self {
            kit: Kit::new()?,
            notify,
            share: RefCell::new(GpuShare::new(allowed)),
            device: RefCell::default(),
            pending: RefCell::default(),
        }))
    }

    /// Se puede usar la GPU: ni se apagó ni se rindió tras varios fallos.
    pub fn allowed(&self) -> bool {
        self.share.borrow().allowed()
    }

    /// `d` es el de ahora: ni se perdió ni se soltó.
    pub fn is_current(&self, d: &Device) -> bool {
        self.share.borrow().current() == d.number
    }

    /// El dispositivo. Si no lo hay, lo pide y da `None`: lo caro (cargar el
    /// driver, 50-100 ms) va en un hilo corto, que avisa al acabar (O30).
    pub fn device(&self) -> Option<Rc<Device>> {
        if let Some(d) = self.device.borrow().as_ref() {
            return Some(d.clone());
        }
        let polled = self.pending.borrow().as_ref().map(|(rx, _)| rx.try_recv());
        let made = match polled {
            None if self.start() => return None,
            // Sin hilo se hizo aquí, y ya está.
            None => return self.device(),
            Some(Err(TryRecvError::Empty)) => return None,
            Some(Ok(made)) => made,
            Some(Err(TryRecvError::Disconnected)) => Err(E_FAIL.into()),
        };
        let ms = self.pending.take().map_or(0, |(_, t)| t.elapsed().as_millis());
        let number = self.share.borrow().current();
        match made.and_then(|m| unsafe { Device::new(&self.kit.d2d, m, number, ms) }) {
            Ok(d) => Some(self.device.borrow_mut().insert(Rc::new(d)).clone()),
            Err(e) => {
                self.share.borrow_mut().failed(e.code() == E_NOTIMPL);
                // DirectComposition missing (Wine, very old systems) won't come back.
                if self.allowed() {
                    crate::pwarn!("GPU renderer failed to start ({e}); retrying");
                } else {
                    crate::pinfo!("renderer: software (GPU unavailable: {e})");
                }
                None
            }
        }
    }

    /// Crea el dispositivo D3D11 en el hilo `notchi-gpu`. `false`: no hubo
    /// hilo, y se ha creado aquí.
    fn start(&self) -> bool {
        let (tx, rx) = std::sync::mpsc::channel();
        let notify = SendHwnd::new(self.notify);
        let here = tx.clone();
        let spawned = std::thread::Builder::new().name("notchi-gpu".into()).spawn(move || {
            if tx.send(unsafe { create_d3d_device() }).is_ok() {
                tell(notify.hwnd());
            }
        });
        *self.pending.borrow_mut() = Some((rx, Instant::now()));
        if let Err(e) = &spawned {
            crate::pwarn!("renderer: no thread for the GPU device ({e}); making it here");
            let _ = here.send(unsafe { create_d3d_device() });
        }
        spawned.is_ok()
    }

    /// Un notch vio fallar `d` (se actualizó el driver, se reinició la GPU):
    /// se suelta para todos, una vez, y se les avisa.
    pub fn lost(&self, d: &Device, what: &str, e: &Error) {
        // Sin DirectComposition (Wine) no hay que insistir.
        if !self.share.borrow_mut().lost(d.number, e.code() == E_NOTIMPL) {
            return;
        }
        crate::pwarn!("GPU renderer lost at {what} ({e})");
        if !self.allowed() {
            crate::pwarn!("renderer: staying on software after repeated GPU failures");
        }
        self.device.take();
        tell(self.notify);
    }

    /// Un notch presentó un frame con el dispositivo.
    pub fn presented(&self) {
        self.share.borrow_mut().presented();
    }

    /// Este notch pinta algo que se mueve.
    pub fn uses(&self, notch: HWND) -> Option<Goodbye> {
        self.share.borrow_mut().uses(notch.0 as isize)
    }

    /// Este notch está cerrado y quieto, o se va.
    pub fn rests(&self, notch: HWND) -> Option<Goodbye> {
        self.share.borrow_mut().rests(notch.0 as isize)
    }

    /// Nadie lo usa y corre el plazo para soltarlo.
    pub fn leaving(&self) -> bool {
        self.share.borrow().leaving()
    }

    /// Venció el plazo: si hay que soltarlo. Ver `GpuShare::goodbye`.
    pub fn goodbye(&self, quiet: bool) -> bool {
        self.share.borrow_mut().goodbye(quiet)
    }

    /// Lo suelta. Antes, cada notch suelta lo suyo
    /// (`Gfx::release_gpu_for_idle`), o seguiría vivo.
    pub fn release(&self) {
        // Un dispositivo a medio crear se suelta en su hilo al no poder entregarse.
        self.pending.take();
        if self.device.take().is_some() {
            self.share.borrow_mut().dropped();
            crate::pinfo!("renderer: GPU released while idle");
        }
    }

    /// Un PC sin GPU: todo se pinta por software.
    #[cfg(test)]
    pub fn refuse(&self) {
        self.share.borrow_mut().failed(true);
    }

    /// Una GPU pedida que no llega.
    #[cfg(test)]
    pub fn stall(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(tx);
        self.pending.replace(Some((rx, Instant::now())));
    }

    /// El dispositivo ya está creado, o alguien lo espera.
    pub fn touched(&self) -> bool {
        self.device.borrow().is_some() || self.pending.borrow().is_some()
    }
}

/// El dispositivo llegó o se perdió: la ventana auxiliar pide un frame a los
/// notches que lo esperaban o tenían el de antes.
fn tell(notify: HWND) {
    unsafe {
        let _ = PostMessageW(notify, WM_APP_GPU_READY, WPARAM(0), LPARAM(0));
    }
}
