//! El segundo motor de la copia (D420): una captura propia de Windows
//! (`Windows.Graphics.Capture`) que deja fuera las ventanas del notch solo
//! para ella, con `IDisplayGraphicsCaptureSession::SetWindowExclusionList`. El
//! notch sale en las capturas del usuario y el cristal sigue viendo lo de
//! detrás. Los píxeles son los mismos que da la copia de siempre (`run`, en
//! [`super`]), que queda para quien oculta el notch.
//!
//! Lo que Windows pide y no está documentado
//! (`docs/test-reports/2026-12-24-cristal-liquido.md`): la lista vale para las
//! ventanas que ya se han enseñado, así que la app arranca este motor después
//! de enseñar las dos y lo repite si cambian; y la captura se pide solo hasta
//! donde llega el notch, porque con el monitor entero dwm trabaja el doble.
//!
//! Windows avisa de cada fotograma en un hilo suyo: ahí solo se mira si cambió
//! lo de detrás del notch y se guarda el último. Quien copia, a su ritmo, es
//! el hilo de siempre, `notchi-backdrop`. Sin cambios no llega ninguno.

use super::*;
use notchi_core::capture::{granted, refuse_list, StoredConsent};
use notchi_core::glass_prefs::update_every_ms;
use std::ffi::c_void;
use std::sync::Condvar;
use windows::core::{factory, w, IInspectable, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Foundation::Collections::IIterable;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Security::Authorization::AppCapabilityAccess::AppCapability;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_NOINTERFACE, E_NOTIMPL, REGDB_E_CLASSNOTREG};
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::UI::WindowId;

// El crate `windows` 0.58 es anterior a estas interfaces: se llaman por su tabla.
const DISPLAY_SESSION: GUID = GUID::from_u128(0xbb91f61b_218a_587d_8580_2701a74c0525);
const FRAME3: GUID = GUID::from_u128(0x71616dc8_fea5_5741_a3d8_591acc39a9ee);

/// `IUnknown` (3) e `IInspectable` (3) delante.
#[repr(C)]
struct Vtbl<F> {
    base: [usize; 6],
    call: F,
}
type SetList = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u64) -> HRESULT;
type GetU64 = unsafe extern "system" fn(*mut c_void, *mut u64) -> HRESULT;

/// Llama al primer método propio de la interfaz `id` de `of`.
unsafe fn first_method<F: Copy, T: Interface>(of: &T, id: &GUID, call: impl FnOnce(F, *mut c_void) -> HRESULT) -> Result<()> {
    let mut p = std::ptr::null_mut();
    of.query(id, &mut p).ok()?;
    // El dueño de la referencia, para que se suelte sola.
    let _own = IInspectable::from_raw(p);
    let table = *(p as *const *const Vtbl<F>);
    call((*table).call, p).ok()
}

/// Deja `windows` fuera de esta captura y de ninguna otra. Devuelve la
/// configuración desde la que vale.
unsafe fn exclude(session: &GraphicsCaptureSession, windows: &[isize]) -> Result<u64> {
    let ids: Vec<WindowId> = windows.iter().map(|&w| WindowId { Value: w as u64 }).collect();
    let list: IIterable<WindowId> = ids.try_into()?;
    let mut from = 0;
    first_method::<SetList, _>(session, &DISPLAY_SESSION, |set, p| set(p, list.as_raw(), &mut from))?;
    Ok(from)
}

/// Con qué configuración se compuso el fotograma.
unsafe fn composed_with(f: &Direct3D11CaptureFrame) -> Result<u64> {
    let mut v = 0;
    first_method::<GetU64, _>(f, &FRAME3, |get, p| get(p, &mut v))?;
    Ok(v)
}

/// El último fotograma que cambió lo de detrás del notch, hasta que el hilo de
/// la copia lo toma.
#[derive(Default)]
struct Held {
    frame: Mutex<(Option<Direct3D11CaptureFrame>, bool)>,
    news: Condvar,
    /// Las veces que Windows ha avisado.
    #[cfg(test)]
    calls: AtomicU32,
}

impl Held {
    /// Un aviso de Windows. Lo de antes de `from` se compuso con otra lista, y
    /// lo que no toca `area` no cambia nada: el primero sí se toma siempre.
    fn arrived(&self, pool: &Direct3D11CaptureFramePool, from: u64, area: &RECT) -> Result<()> {
        #[cfg(test)]
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mut held = self.frame.lock().unwrap_or_else(|p| p.into_inner());
        let f = pool.TryGetNextFrame()?;
        if unsafe { composed_with(&f) }.is_ok_and(|i| i < from) {
            return f.Close();
        }
        let touched = !held.1
            || f.DirtyRegions().map_or(true, |all| {
                all.into_iter().any(|r| {
                    let r = RECT {
                        left: r.X,
                        top: r.Y,
                        right: r.X + r.Width,
                        bottom: r.Y + r.Height,
                    };
                    overlaps(&r, area)
                })
            });
        if !touched {
            return f.Close();
        }
        held.1 = true;
        if let Some(old) = held.0.replace(f) {
            let _ = old.Close();
        }
        self.news.notify_one();
        Ok(())
    }

    fn take(&self, wait: Duration) -> Option<Direct3D11CaptureFrame> {
        let mut held = self.frame.lock().unwrap_or_else(|p| p.into_inner());
        if held.0.is_none() {
            held = self.news.wait_timeout(held, wait).unwrap_or_else(|p| p.into_inner()).0;
        }
        held.0.take()
    }
}

/// Un texto del registro.
unsafe fn text(root: HKEY, key: &str, value: PCWSTR) -> Option<String> {
    let mut out = [0u16; 32];
    let mut len = std::mem::size_of_val(&out) as u32;
    RegGetValueW(
        root,
        &HSTRING::from(key),
        value,
        RRF_RT_REG_SZ,
        None,
        Some(out.as_mut_ptr().cast()),
        Some(&mut len),
    )
    .ok()
    .ok()?;
    Some(String::from_utf16_lossy(&out[..len as usize / 2]).trim_end_matches('\0').into())
}

/// Lo que hay guardado del permiso `capability` de Configuración de Windows >
/// Privacidad: del equipo, del usuario y de los programas de escritorio, y la
/// directiva `policy`. Solo se lee.
unsafe fn stored(capability: &str, policy: PCWSTR) -> StoredConsent {
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{capability}");
    let (mut rule, mut len) = (0u32, 4u32);
    let ruled = RegGetValueW(
        HKEY_LOCAL_MACHINE,
        w!(r"Software\Policies\Microsoft\Windows\AppPrivacy"),
        policy,
        RRF_RT_REG_DWORD,
        None,
        Some((&raw mut rule).cast()),
        Some(&mut len),
    );
    StoredConsent {
        values: [
            text(HKEY_LOCAL_MACHINE, &key, w!("Value")),
            text(HKEY_CURRENT_USER, &key, w!("Value")),
            text(HKEY_CURRENT_USER, &format!(r"{key}\NonPackaged"), w!("Value")),
        ],
        policy: ruled.is_ok().then_some(rule),
    }
}

/// Si Windows deja `capability`, sin preguntar nunca: `RequestAccessAsync`
/// puede enseñar un diálogo; `CheckAccess`, no (lo dice Microsoft). A un
/// programa sin paquete le contesta que sí hasta de un permiso que no existe,
/// así que se mira también lo que Windows tiene guardado.
unsafe fn allowed(capability: &str, policy: PCWSTR) -> bool {
    let status = AppCapability::Create(&HSTRING::from(capability)).and_then(|c| c.CheckAccess());
    granted(status.ok().map(|s| s.0), &stored(capability, policy))
}

/// Por qué no arranca la captura.
enum Stop {
    /// Aquí no va a poder: lo que falta es de este Windows.
    Refused(String),
    /// La pantalla, que está girada: otra sí puede.
    Never(String),
    /// Puede que luego sí (un cambio de modo, una reconexión). Con `true`,
    /// Windows la niega: si dura, es que no la va a dar.
    Later(String, bool),
    /// El notch aún no está en su pantalla: se espera lo que haga falta.
    Elsewhere,
}

/// Falta una pieza entera de Windows, no es un mal momento.
fn is_missing(e: &windows::core::Error) -> bool {
    [E_NOINTERFACE, E_NOTIMPL, REGDB_E_CLASSNOTREG].contains(&e.code())
}

fn stop_at(what: &str) -> impl Fn(windows::core::Error) -> Stop + '_ {
    move |e| {
        let why = format!("{what}: {e}");
        if is_missing(&e) {
            Stop::Refused(why)
        } else {
            Stop::Later(why, e.code() == E_ACCESSDENIED)
        }
    }
}

/// El dispositivo de la copia y el adaptador en el que vive.
type Gpu = (ID3D11Device, ID3D11DeviceContext, Option<(u32, i32)>);

/// Una captura en marcha. Al soltarla, Windows la cierra.
struct Session {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    held: Arc<Held>,
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    /// Deja de valer cuando cambian las pantallas, también al pasar a HDR.
    factory: IDXGIFactory1,
    /// Lo del notch dentro del monitor, y la esquina del monitor.
    area: RECT,
    origin: (i32, i32),
    size: (i32, i32),
    name: String,
    hdr: bool,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        if let Some(f) = self.held.take(Duration::ZERO) {
            let _ = f.Close();
        }
    }
}

impl Session {
    /// Con el dispositivo de `gpu`, si sigue valiendo.
    unsafe fn open(monitor: isize, rect: RECT, windows: &[isize], every: u32, gpu: &mut Option<Gpu>) -> std::result::Result<Self, Stop> {
        let found = find_outputs(monitor).map_err(|e| Stop::Later(e, false))?;
        let mut why = String::new();
        let mut got = None;
        for (adapter, output, desc) in &found {
            if !matches!(desc.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED) {
                return Err(Stop::Never("the display is rotated".into()));
            }
            let id = luid(adapter);
            if let Some((dev, ctx, _)) = gpu.as_ref().filter(|g| g.2 == id && g.0.GetDeviceRemovedReason().is_ok()) {
                got = Some((dev.clone(), ctx.clone(), adapter, output, desc));
                break;
            }
            match device_on(adapter) {
                Ok((dev, ctx)) => {
                    // El hilo de Windows toma los fotogramas mientras el de la
                    // copia lee.
                    if let Ok(m) = ctx.cast::<ID3D11Multithread>() {
                        let _ = m.SetMultithreadProtected(true);
                    }
                    *gpu = Some((dev.clone(), ctx.clone(), id));
                    got = Some((dev, ctx, adapter, output, desc));
                    break;
                }
                Err(e) => why = format!("no Direct3D device on the display's adapter: {e}"),
            }
        }
        let Some((dev, ctx, adapter, output, desc)) = got else {
            return Err(Stop::Later(why, false));
        };
        let hdr = is_hdr(output);
        let desktop = desc.DesktopCoordinates;
        let origin = (desktop.left, desktop.top);
        let size = (desktop.right - desktop.left, desktop.bottom - desktop.top);
        let area = local(rect, origin, size.0, size.1);
        if area.right <= area.left || area.bottom <= area.top {
            return Err(Stop::Elsewhere);
        }

        // Con la captura prohibida no hay copia; sin permiso para quitar el
        // marco, Windows lo pinta en toda la pantalla y no avisa del error.
        if !allowed("graphicsCaptureProgrammatic", w!("LetAppsAccessGraphicsCaptureProgrammatic")) {
            return Err(Stop::Refused("screen capture is off in Windows privacy settings".into()));
        }
        if !allowed("graphicsCaptureWithoutBorder", w!("LetAppsAccessGraphicsCaptureWithoutBorder")) {
            return Err(Stop::Refused("Windows would draw its border around the display".into()));
        }
        let at = stop_at("no screen capture of its own");
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(&at)?;
        let item: GraphicsCaptureItem = interop.CreateForMonitor(HMONITOR(monitor as *mut c_void)).map_err(&at)?;
        let dxgi: IDXGIDevice = dev.cast().map_err(&at)?;
        let rt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi).and_then(|d| d.cast()).map_err(&at)?;
        let format = if hdr {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            DirectXPixelFormat::B8G8R8A8UIntNormalized
        };
        let corner = SizeInt32 {
            Width: area.right,
            Height: area.bottom,
        };
        // Tres: uno guardado, otro leyéndose y siempre uno libre para el
        // siguiente. Sin él, el último cambio se perdería.
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&rt, format, 3, corner).map_err(&at)?;
        let session = pool.CreateCaptureSession(&item).map_err(&at)?;
        let held = Arc::new(Held::default());
        // Desde aquí, si algo falla se cierra sola.
        let me = Self {
            session,
            pool,
            held,
            factory: adapter.GetParent().map_err(&at)?,
            dev,
            ctx,
            area,
            origin,
            size,
            name: String::from_utf16_lossy(&desc.DeviceName).trim_end_matches('\0').to_string(),
            hdr,
        };
        // Antes de empezar, para que ningún fotograma lleve el notch.
        let from = exclude(&me.session, windows).map_err(stop_at("Windows can't leave the notch out of only its own copy"))?;
        // Con el marco de Windows alrededor de la pantalla, no.
        me.session
            .SetIsBorderRequired(false)
            .map_err(|e| Stop::Refused(format!("Windows wants its border around the display: {e}")))?;
        // El puntero se vería doblado en el cristal: la copia de siempre no lo
        // lleva.
        me.session
            .SetIsCursorCaptureEnabled(false)
            .map_err(|e| Stop::Refused(format!("Windows wants the pointer in the copy: {e}")))?;
        // Aceptar el cambio no es cumplirlo.
        if me.session.IsBorderRequired().unwrap_or(true) || me.session.IsCursorCaptureEnabled().unwrap_or(true) {
            return Err(Stop::Refused("Windows keeps its border or the pointer in the copy".into()));
        }
        let _ = me.session.SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportOnly);
        me.wake_every(every);
        let held = me.held.clone();
        me.pool
            .FrameArrived(&TypedEventHandler::new(move |pool: &Option<Direct3D11CaptureFramePool>, _| {
                pool.as_ref().map_or(Ok(()), |p| held.arrived(p, from, &area))
            }))
            .map_err(&at)?;
        me.session.StartCapture().map_err(&at)?;
        Ok(me)
    }

    /// Lo mínimo entre dos avisos de Windows, en ms: sin esto, un vídeo en el
    /// monitor despierta a Notchi con cada fotograma aunque copie menos. Un
    /// Windows que no lo sabe avisa a su ritmo.
    fn wake_every(&self, ms: u32) {
        let _ = self.session.SetMinUpdateInterval(TimeSpan {
            Duration: i64::from(ms) * 10_000,
        });
    }

    /// Cambiaron las pantallas o la GPU se reinició: hay que abrir otra.
    unsafe fn stale(&self) -> bool {
        !self.factory.IsCurrent().as_bool() || self.dev.GetDeviceRemovedReason().is_err()
    }
}

/// El bucle de la copia con la lista. Ok(()) cuando se le pide parar; Err(por
/// qué) si no puede seguir.
pub(super) fn run(s: &Shared, sink: &EventSink, monitor: isize) -> std::result::Result<(), String> {
    unsafe {
        let started = Instant::now();
        let mut gpu: Option<Gpu> = None;
        let mut spare: Vec<u8> = Vec::new();
        let mut to_srgb: Option<HalfToSrgb> = None;
        let mut announced = false;
        let mut tries = 0u32;
        let asked = || s.rect_gen.load(Ordering::Relaxed);
        let stopped = || s.stop.load(Ordering::Relaxed);
        let hz = crate::window::refresh_hz(HMONITOR(monitor as *mut c_void));
        s.refresh_hz.store(hz, Ordering::Relaxed);
        let interval = || update_every_ms(s.pace_ms.load(Ordering::Relaxed), hz);
        'session: loop {
            if stopped() {
                return Ok(());
            }
            if s.settle.load(Ordering::Relaxed) {
                // Lo ya copiado no vale para quien pidió mirar otra vez.
                *s.latest.lock().unwrap_or_else(|p| p.into_inner()) = None;
                s.settle.store(false, Ordering::Release);
                if !backoff(s, 0) {
                    return Ok(());
                }
            }
            let generation = asked();
            let rect = *s.rect.lock().unwrap_or_else(|p| p.into_inner());
            let windows = s.windows.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let mut every = interval();
            let me = match Session::open(monitor, rect, &windows, every, &mut gpu) {
                Ok(me) => me,
                Err(Stop::Refused(why)) => {
                    refuse_list();
                    return Err(why);
                }
                Err(Stop::Never(why)) => return Err(why),
                Err(Stop::Elsewhere) => {
                    if !backoff(s, 0) {
                        return Ok(());
                    }
                    continue;
                }
                Err(Stop::Later(why, denied)) => {
                    if !announced && started.elapsed() > NEVER_WORKED {
                        if denied {
                            refuse_list();
                        }
                        return Err(why);
                    }
                    tries += 1;
                    if !backoff(s, tries) {
                        return Ok(());
                    }
                    continue;
                }
            };
            let white = if me.hdr {
                sdr_white(&me.name).unwrap_or(DEFAULT_WHITE)
            } else {
                1.0
            };
            if !me.hdr {
                to_srgb = None;
            } else if to_srgb.as_ref().map(|t| t.white()) != Some(white) {
                to_srgb = Some(HalfToSrgb::new(white));
            }
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let mut staging = None;
            // De una captura nueva se enseña siempre la primera copia, aunque
            // sea igual: quien la pidió la espera.
            let mut last: Option<Arc<Frame>> = None;
            let mut last_wait: Option<Instant> = None;
            loop {
                if stopped() {
                    return Ok(());
                }
                if asked() != generation {
                    continue 'session;
                }
                if interval() != every {
                    // El notch se abrió, se cerró o cambió la fluidez.
                    every = interval();
                    me.wake_every(every);
                }
                if let Some(t) = last_wait {
                    let pace = Duration::from_millis(s.pace_ms.load(Ordering::Relaxed) as u64);
                    let left = pace.saturating_sub(t.elapsed());
                    if !left.is_zero() {
                        std::thread::sleep(left);
                        continue;
                    }
                }
                last_wait = Some(Instant::now());
                let frame = me.held.take(Duration::from_millis(250));
                if me.stale() {
                    if let Some(f) = frame {
                        let _ = f.Close();
                    }
                    tries += 1;
                    if !backoff(s, tries) {
                        return Ok(());
                    }
                    continue 'session;
                }
                let Some(frame) = frame else { continue };
                let read = || -> Result<ID3D11Texture2D> { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface() };
                let copied = read().and_then(|tex| {
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    tex.GetDesc(&mut desc);
                    copy_area(
                        &me.dev,
                        &me.ctx,
                        &tex,
                        desc.Format,
                        to_srgb.as_ref(),
                        &mut staging,
                        me.area,
                        rect,
                        me.origin,
                        w,
                        h,
                        &mut spare,
                    )
                });
                let _ = frame.Close();
                if let Err(e) = copied {
                    crate::pwarn!("glass: copying the screen failed ({e})");
                    continue;
                }
                tries = 0;
                if last.as_ref().is_some_and(|l| l.px == spare) {
                    continue;
                }
                let next = s.generation.load(Ordering::Relaxed) + 1;
                let f = Arc::new(Frame {
                    w,
                    h,
                    px: std::mem::take(&mut spare),
                    left: rect.left,
                    top: rect.top,
                    generation: next,
                });
                *s.latest.lock().unwrap_or_else(|p| p.into_inner()) = Some(f.clone());
                s.generation.store(next, Ordering::Release);
                last = Some(f);
                if !announced {
                    announced = true;
                    *s.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Running;
                    let mode = if me.hdr {
                        format!(", HDR, SDR white {:.0} nits", white * 80.0)
                    } else {
                        String::new()
                    };
                    let (ow, oh) = me.size;
                    crate::pinfo!(
                        "glass: screen copy on ({}, {ow}x{oh}{mode}, window {w}x{h} px), the notch stays in captures",
                        me.name
                    );
                }
                sink.send(AppEvent::Backdrop);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::SendHwnd;

    #[test]
    fn only_a_missing_piece_means_never() {
        use windows::Win32::Foundation::E_INVALIDARG;
        let at = stop_at("prueba");
        for code in [E_NOINTERFACE, E_NOTIMPL, REGDB_E_CLASSNOTREG] {
            assert!(matches!(at(code.into()), Stop::Refused(_)));
        }
        for code in [E_ACCESSDENIED, E_INVALIDARG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_ACCESS_LOST] {
            assert!(
                matches!(at(code.into()), Stop::Later(_, d) if d == (code == E_ACCESSDENIED)),
                "un mal momento no es para siempre"
            );
        }
    }

    #[test]
    fn a_permission_nobody_touched_is_not_stored() {
        let c = unsafe { stored("notchi-no-existe", w!("NotchiNoExiste")) };
        assert_eq!((c.values, c.policy), ([None, None, None], None));
    }

    /// Por qué Windows no deja ahora la copia de siempre, si no la deja.
    fn refused(monitor: isize) -> Option<String> {
        unsafe {
            let mut why = None;
            for (adapter, output, _) in find_outputs(monitor).unwrap() {
                let (dev, _ctx) = device_on(&adapter).unwrap();
                match duplicate(&output, &dev, is_hdr(&output)) {
                    Ok(_) => return None,
                    Err(e) => why = Some(e),
                }
            }
            why
        }
    }

    /// Contra la pantalla de este PC y sin abrir ninguna ventana: los dos
    /// motores a la vez, sobre lo mismo, acaban con los mismos píxeles. Con la
    /// pantalla en marcha cada uno la mira en su momento y pueden no coincidir
    /// (se dice cuánto rato); se comparan cuando los dos llevan un rato sin
    /// copias nuevas. Se quedan en memoria.
    ///
    /// Por escritorio remoto, Windows niega la copia de siempre (0x80070005)
    /// mientras el cliente no enseña el escritorio (minimizado): se espera a
    /// que la deje, y las rondas en que la quita no cuentan. A mano, porque
    /// depende del Windows:
    /// `cargo test -p notchi both_engines -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn both_engines_give_the_same_pixels() {
        use windows::Win32::UI::WindowsAndMessaging::{GetDesktopWindow, GetSystemMetrics, SM_REMOTESESSION};
        const ROUNDS: usize = 12;
        const QUIET: Duration = Duration::from_millis(700);
        let m = crate::window::some_display().0;
        let mid = (m.rect.left + m.rect.right) / 2;
        let rect = RECT {
            left: mid - 307,
            top: m.rect.top,
            right: mid + 307,
            bottom: m.rect.top + 159,
        };
        let remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0;
        eprintln!("escritorio remoto: {remote}");
        // Una ventana que existe y no se ve: la lista la admite.
        let any = unsafe { GetDesktopWindow() };
        let (tx, _rx) = std::sync::mpsc::channel();
        let sink = EventSink::new(tx, SendHwnd::new(Default::default()));
        let begun = Instant::now();
        let (mut done, mut wrong, mut waiting) = (0, 0, false);
        while done < ROUNDS {
            assert!(
                begun.elapsed() < Duration::from_secs(900),
                "en 15 minutos solo {done} rondas de {ROUNDS}"
            );
            if let Some(why) = refused(m.handle) {
                if !waiting {
                    eprintln!("Windows no deja la copia de siempre: {why}. Esperando");
                }
                waiting = true;
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            waiting = false;
            let mut engines = [Vec::new(), vec![any.0 as isize]].map(|w| Backdrop::start(sink.clone(), m.handle, rect, w));
            let pace = if done % 2 == 0 { 1 } else { 50 };
            let mut last: [Option<Arc<Frame>>; 2] = [None, None];
            let (mut copies, mut first) = ([0; 2], [0; 2]);
            let (start, mut news) = (Instant::now(), Instant::now());
            let mut apart = Duration::ZERO;
            let mut before = Instant::now();
            while start.elapsed() < Duration::from_secs(2) || (news.elapsed() < QUIET && start.elapsed() < Duration::from_secs(10)) {
                for (i, b) in engines.iter_mut().enumerate() {
                    // El propio, una ronda a todo ritmo y otra al del notch
                    // cerrado: tampoco así se pierde el último cambio.
                    b.set_pace(if i == 1 { pace } else { 1 });
                    if let Some(f) = b.take_new() {
                        if copies[i] == 0 {
                            first[i] = start.elapsed().as_millis();
                        }
                        copies[i] += 1;
                        last[i] = Some(f);
                        news = Instant::now();
                    }
                }
                if let [Some(a), Some(b)] = &last {
                    if a.px != b.px {
                        apart += before.elapsed();
                    }
                }
                before = Instant::now();
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(engines);
            // Su hilo tarda hasta 250 ms en irse, y Windows no deja copiar dos
            // veces la misma pantalla desde un programa (0x80070057).
            std::thread::sleep(Duration::from_millis(400));
            if refused(m.handle).is_some() {
                eprintln!("no cuenta: Windows ha dejado de dar la copia de siempre");
                continue;
            }
            if news.elapsed() < QUIET {
                eprintln!("no cuenta: la pantalla no para");
                continue;
            }
            done += 1;
            let good = matches!(&last, [Some(a), Some(b)]
                if (a.w, a.h, a.left, a.top) == (b.w, b.h, b.left, b.top) && a.px == b.px);
            wrong += usize::from(!good);
            eprintln!(
                "{done}: {}; el propio cada {pace} ms; copias {copies:?}, la primera a los {first:?} ms; distintas {} ms por el camino",
                if good { "iguales" } else { "DISTINTAS" },
                apart.as_millis()
            );
        }
        assert_eq!(wrong, 0, "de {ROUNDS} rondas");
    }

    /// Cuántas veces despierta Windows a Notchi con la pantalla en marcha, sin
    /// límite y al ritmo del notch cerrado, las dos capturas a la vez sobre lo
    /// mismo. Espera hasta 10 minutos a que algo se mueva en el monitor (un
    /// vídeo). A mano y sin ventanas:
    /// `cargo test -p notchi how_often_windows -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn how_often_windows_wakes_us() {
        let m = crate::window::some_display().0;
        let rect = RECT {
            left: m.rect.left + 900,
            top: m.rect.top,
            right: m.rect.left + 1514,
            bottom: m.rect.top + 159,
        };
        let any = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };
        let hz = crate::window::refresh_hz(HMONITOR(m.handle as *mut c_void));
        let slow = update_every_ms(50, hz);
        let open = |ms| unsafe { Session::open(m.handle, rect, &[any.0 as isize], ms, &mut None) }.unwrap_or_else(|_| panic!("no abre"));
        let both = [1, slow].map(open);
        let counts = || both.each_ref().map(|s| s.held.calls.load(Ordering::Relaxed));
        let begun = Instant::now();
        // La segunda, limitada y sin límite, cambiándola en marcha como al
        // abrir y cerrar el notch.
        for ms in [slow, 1, slow, 1] {
            both[1].wake_every(ms);
            loop {
                assert!(begun.elapsed() < Duration::from_secs(600), "nada se mueve en el monitor");
                let before = counts();
                std::thread::sleep(Duration::from_secs(2));
                let after = counts();
                let rate = [0, 1].map(|i| f64::from(after[i] - before[i]) / 2.0);
                // Un vídeo de 30 fotogramas ya se nota.
                if rate[0] < 28.0 {
                    continue;
                }
                eprintln!("{hz} Hz; avisos por segundo: {} sin límite, {} cada {ms} ms", rate[0], rate[1]);
                if ms == slow {
                    assert!((10.0..=21.5).contains(&rate[1]), "ni más que la copia ni mucho menos");
                } else {
                    assert!(rate[1] >= 0.8 * rate[0], "el cambio en marcha no vale");
                }
                break;
            }
        }
    }

    /// Cuánto tarda la primera copia de cada motor, que es lo que se ve el
    /// Ahumado al aparecer el cristal. A mano, como la de arriba.
    #[test]
    #[ignore]
    fn how_long_the_first_copy_takes() {
        let m = crate::window::some_display().0;
        let any = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };
        let rect = RECT {
            left: m.rect.left + 900,
            top: m.rect.top,
            right: m.rect.left + 1514,
            bottom: m.rect.top + 159,
        };
        let (tx, _rx) = std::sync::mpsc::channel();
        let sink = EventSink::new(tx, SendHwnd::new(Default::default()));
        for _ in 0..6 {
            let took = [Vec::new(), vec![any.0 as isize]].map(|w| {
                let start = Instant::now();
                let mut b = Backdrop::start(sink.clone(), m.handle, rect, w);
                while b.take_new().is_none() && start.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                start.elapsed().as_millis()
            });
            eprintln!("primera copia: siempre {} ms, propia {} ms", took[0], took[1]);
            std::thread::sleep(Duration::from_millis(400));
        }
    }
}
