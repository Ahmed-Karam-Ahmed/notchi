//! El muestreador de "Recursos del sistema": un hilo que lee de Windows cómo
//! va el PC, solo mientras alguien lo ve (spec
//! `docs/superpowers/specs/2026-12-24-recursos-del-sistema-design.md`, 6).
//!
//! - **Parado no hay nada**: ni hilo, ni temporizador, ni evento, ni contador
//!   abierto, ni `pdh.dll` o `iphlpapi.dll` cargadas. [`Sampler::set`] lo
//!   arranca, lo cambia y lo para, y nunca espera: si el hilo está en mitad de
//!   una lectura lenta, cierra lo suyo al acabarla.
//! - **Uno para toda la app**, no por notch: `core::resources::needs` junta lo
//!   que se ve en todos y da `None` con pantalla completa, la sesión bloqueada
//!   o la pantalla apagada.
//! - Lo que el PC tiene repetido (dos gráficas, dos discos, dos adaptadores) se
//!   lee del elegido ([`Sampler::choose`]); si ya no está, del que toque. Cuáles
//!   hay lo mira [`parts`], una vez y solo para Configuración (D471).
//! - Todo con API públicas y sin administrador. Lo que este PC no da queda
//!   como "no lo da", sin error, y no se vuelve a abrir en un rato
//!   (`core::resources_read`).
//!
//! Lo usa `app/resources_run.rs`: con cada frame llama a `set` con lo que se ve
//! (repetir lo mismo no cuesta nada) y, con cada `AppEvent::Resources`, saca lo
//! que se pinta de [`Sampler::monitor`] con la hora de [`now`].

use crate::events::{AppEvent, EventSink};
use crate::sys::{lock, text};
use notchi_core::resource_prefs::{apart, Parts, Picks};
use notchi_core::resources::{
    Charge, CpuTimes, DiskTimes, GpuLoad, Kind, Kinds, Limits, Link, Monitor, Needs, Photo, Raw, Read, Room, Round, Shown, Told, Units,
    MAX_GAP_S,
};
use notchi_core::resources_read::{busiest, engine, luid, picked, Engine, Open, Reader, Readers};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use windows::core::{s, w, Owned, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{FILETIME, HANDLE, HMODULE, WAIT_EVENT, WAIT_FAILED};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG, DXGI_ADAPTER_FLAG_REMOTE, DXGI_ADAPTER_FLAG_SOFTWARE,
};
use windows::Win32::NetworkManagement::IpHelper::{MIB_IF_ROW2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE, IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_MORE_DATA,
};
use windows::Win32::System::SystemInformation::{GetSystemWindowsDirectoryW, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    CreateEventW, CreateWaitableTimerExW, GetSystemTimes, SetEvent, SetWaitableTimerEx, WaitForMultipleObjects, INFINITE,
    SYNCHRONIZATION_SYNCHRONIZE, TIMER_MODIFY_STATE,
};
use windows::Win32::System::IO::DeviceIoControl;

/// Cada cuánto se relee la lista de adaptadores de red, y se busca otra vez la
/// gráfica elegida si no aparece.
const LIST_S: f64 = 60.0;
/// El reloj va a saltos de 16 ms: una vuelta que llega así de pronto vale.
const EARLY_S: f64 = 0.03;

/// La hora de las lecturas, en segundos: la de Windows desde que arrancó, que
/// cuenta también lo que el PC pasa suspendido.
pub fn now() -> f64 {
    let real = unsafe { GetTickCount64() as f64 / 1000.0 };
    #[cfg(test)]
    let real = real + fake::LATER.get();
    real
}

/// El reloj de los tests de la app: la caducidad de una cifra son 90 s.
#[cfg(test)]
pub mod fake {
    use std::cell::Cell;

    thread_local! {
        /// Lo que va adelantado, solo en el hilo del test.
        pub static LATER: Cell<f64> = const { Cell::new(0.0) };
    }
}

// ----------------------------------------------------------- el muestreador

/// Lo que se le pide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    pub needs: Needs,
    /// Lo que está a la vista: solo se avisa si cambia algo de esto.
    pub shown: Shown,
    pub units: Units,
    /// Los umbrales; `None`, sin avisos.
    pub warn: Option<Limits>,
}

/// Lo que comparten la interfaz y el hilo. Solo se coge un momento: ninguna
/// lectura se hace con él cogido.
#[derive(Default)]
struct State {
    ask: Option<Ask>,
    /// De qué gráfica, de qué disco y de qué adaptador se lee.
    picks: Arc<Picks>,
    /// El evento con el que se despierta al hilo. Lo hay solo con el hilo en
    /// marcha, y lo cierra él al acabar.
    change: Option<Handle>,
    /// Sigue aquí con el hilo parado: guarda el último minuto y el pico.
    monitor: Monitor,
    /// Hasta cuándo no se vuelve a abrir cada recurso.
    retry: [f64; 8],
}

pub struct Sampler {
    state: Arc<Mutex<State>>,
    open: Open,
    sink: EventSink,
    wanted: Option<Ask>,
    /// Hay una foto puesta: el hilo de verdad no arranca.
    simulated: bool,
    /// Lo que han dicho las fotos, como si fueran del hilo.
    told: Told,
}

impl Sampler {
    /// No arranca nada: eso lo hace [`Sampler::set`].
    pub fn new(sink: EventSink) -> Self {
        Self::with(sink, Arc::new(open))
    }

    fn with(sink: EventSink, open: Open) -> Self {
        Self {
            state: Arc::default(),
            open,
            sink,
            wanted: None,
            simulated: false,
            told: Told::default(),
        }
    }

    /// Qué se mide desde ahora; con `None`, nada, y el hilo acaba. Dice si es
    /// otra cosa que antes.
    pub fn set(&mut self, ask: Option<Ask>) -> bool {
        let other = ask != self.wanted;
        if other {
            self.wanted = ask;
            if !self.simulated {
                self.apply(ask);
            }
        }
        other
    }

    /// De dónde se lee desde ahora lo que hay repetido. Lo leído de lo anterior
    /// se olvida.
    #[inline(never)]
    pub fn choose(&mut self, picks: Picks) {
        let mut s = lock(&self.state);
        let other = s.picks.changed(&picks);
        if other.is_empty() {
            return;
        }
        s.picks = Arc::new(picks);
        s.monitor.forget(other);
        for k in other.iter() {
            s.retry[k as usize] = 0.0;
        }
        if let Some(change) = &s.change {
            let _ = unsafe { SetEvent(*change.0) };
        }
    }

    /// Se está midiendo: hay hilo, y no se le ha dicho que acabe.
    #[cfg(test)]
    pub fn running(&self) -> bool {
        let s = lock(&self.state);
        s.ask.is_some() && s.change.is_some()
    }

    /// Lo pedido la última vez.
    #[cfg(test)]
    pub fn asked(&self) -> Option<Ask> {
        self.wanted
    }

    /// Cuántos hilos hay: cada uno guarda una copia de `state`.
    #[cfg(test)]
    pub fn threads(&self) -> usize {
        Arc::strong_count(&self.state) - 1
    }

    fn apply(&self, ask: Option<Ask>) {
        let mut s = lock(&self.state);
        s.ask = ask;
        if let Some(change) = &s.change {
            let _ = unsafe { SetEvent(*change.0) };
            return;
        }
        let Some(ask) = ask else { return };
        let started = Handle::event().and_then(|change| {
            let timer = Handle::timer()?;
            let (state, open, sink) = (self.state.clone(), self.open.clone(), self.sink.clone());
            // Espera a que se suelte `s`: el evento ya estará puesto.
            std::thread::Builder::new()
                .name("notchi-resources".into())
                .spawn(move || run(&state, open, &sink, &timer))?;
            Ok(change)
        });
        match started {
            Ok(change) => {
                s.change = Some(change);
                crate::pinfo!("resources: measuring {}", ask.needs.kinds.iter().count());
            }
            Err(e) => {
                s.ask = None;
                crate::pwarn!("resources: not started ({e})");
            }
        }
    }

    /// Lo que este PC no da ([`Monitor::gone`]).
    #[inline(never)]
    pub fn gone(&self) -> Kinds {
        self.monitor(|m| m.gone())
    }

    /// Lo que se sabe del PC, para pintarlo.
    pub fn monitor<R>(&self, f: impl FnOnce(&mut Monitor) -> R) -> R {
        f(&mut lock(&self.state).monitor)
    }

    /// Mira una vez qué hay en este PC (D471) y lo dice con
    /// `AppEvent::ResourceParts`: en un hilo aparte, que acaba al decirlo.
    #[inline(never)]
    pub fn look_around(&self, look: fn() -> Parts) {
        let sink = self.sink.clone();
        let started = std::thread::Builder::new().name("notchi-res-parts".into()).spawn(move || {
            super::background_thread();
            sink.send(AppEvent::ResourceParts(look()));
        });
        if let Err(e) = started {
            crate::pwarn!("resources: parts not read ({e})");
        }
    }

    /// Enseña `photo`, y avisa de ella solo si avisaría el hilo. Desde la
    /// primera, el de verdad no arranca.
    pub fn simulate(&mut self, photo: Photo) {
        if !self.simulated {
            self.simulated = true;
            self.apply(None);
        }
        let (needs, warn) = self.wanted.map_or((Needs::default(), None), |a| (a.needs, a.warn));
        let (shown, units) = self.wanted.map(|a| (a.shown, a.units)).unwrap_or_default();
        let at = now() - photo.ago;
        let mut told = std::mem::take(&mut self.told);
        let new = self.monitor(|m| {
            m.take(
                Raw {
                    at: at - 1.0,
                    reads: photo.before,
                },
                &Needs::default(),
                warn,
            );
            m.take(Raw { at, reads: photo.now }, &needs, warn);
            told.news(m, shown, units, at)
        });
        self.told = told;
        if new {
            self.sink.send(AppEvent::Resources);
        }
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.apply(None);
    }
}

/// El hilo: duerme hasta la vuelta que toca o hasta que cambia lo pedido.
fn run(state: &Mutex<State>, open: Open, sink: &EventSink, timer: &Handle) {
    super::background_thread();
    let mut readers = Readers::new(open, lock(state).retry);
    let mut last: Option<Round> = None;
    let mut told = Told::default();
    loop {
        let asked = {
            let s = lock(state);
            s.ask.zip(s.change.as_ref().map(|c| *c.0)).map(|(a, c)| (a, c, s.picks.clone()))
        };
        let Some((ask, change, picks)) = asked else {
            // Primero se cierra todo, que puede tardar; después, si nadie ha
            // vuelto a pedir nada mientras, se acaba. Así nunca hay dos hilos.
            readers.keep(Kinds::NONE);
            (last, told) = (None, Told::default());
            let mut s = lock(state);
            s.retry = readers.retry;
            if s.ask.is_none() {
                s.change = None;
                crate::pinfo!("resources: stopped");
                return;
            }
            continue;
        };
        readers.keep(ask.needs.kinds);
        readers.choose(&picks);
        let at = now();
        let left = ask.needs.next_round(last, readers.unread(ask.needs.kinds)) - at;
        if left > EARLY_S {
            if wait(change, *timer.0, left) == WAIT_FAILED {
                crate::pwarn!("resources: cannot wait; stopping");
                lock(state).ask = None;
            }
            continue;
        }
        let (raw, quick) = readers.round(&ask.needs, at);
        last = Some(Round { at, quick });
        let mut s = lock(state);
        // Lo que se pide ahora, que puede haber cambiado durante la lectura.
        let Some(ask) = s.ask else { continue };
        if !Arc::ptr_eq(&s.picks, &picks) {
            // Leído de lo que ya no está elegido.
            continue;
        }
        s.monitor.take(raw, &ask.needs, ask.warn);
        let new = told.news(&s.monitor, ask.shown, ask.units, at);
        drop(s);
        if new {
            sink.send(AppEvent::Resources);
        }
    }
}

/// Duerme `secs` segundos, o hasta `change`. Windows puede juntar el despertar
/// con otros: hasta un 10 % más tarde.
fn wait(change: HANDLE, timer: HANDLE, secs: f64) -> WAIT_EVENT {
    let ms = (secs * 1000.0).ceil();
    // En tics de 100 ns; negativo, desde ahora.
    let due = -(ms as i64 * 10_000);
    unsafe {
        let armed = SetWaitableTimerEx(timer, &due, 0, None, None, None, (ms / 10.0) as u32).is_ok();
        WaitForMultipleObjects(&[change, timer], false, if armed { INFINITE } else { ms as u32 })
    }
}

// ------------------------------------------------------------- los lectores

/// Los lectores de verdad.
fn open(k: Kind, picks: &Picks) -> Option<Reader> {
    Some(match k {
        Kind::Cpu => Box::new(|_| Read::Cpu(cpu())),
        Kind::Memory => Box::new(|_| Read::Memory(memory())),
        Kind::Gpu => {
            let mut gpu = Gpu::open(&picks.gpu)?;
            Box::new(move |at| Read::Gpu(gpu.read(at)))
        }
        Kind::Network => {
            let mut net = Net::open(&picks.net)?;
            Box::new(move |at| Read::Network(net.read(at)))
        }
        Kind::Disk => {
            let drive = drive(picks);
            let disk = Disk::open(drive, drive == windows_drive())?;
            Box::new(move |_| Read::Disk(disk.read()))
        }
        Kind::Space => {
            let drive = drive(picks);
            Box::new(move |_| Read::Space(drive, space(drive)))
        }
        Kind::Battery => Box::new(|_| Read::Battery(battery())),
        Kind::Uptime => Box::new(|at| Read::Uptime(at as u64)),
    })
}

fn cpu() -> Option<CpuTimes> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some(CpuTimes {
        idle: ticks(idle),
        // El núcleo ya lleva lo parado.
        total: ticks(kernel) + ticks(user),
    })
}

fn memory() -> Option<Room> {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some(Room {
        free: m.ullAvailPhys,
        total: m.ullTotalPhys,
    })
}

fn battery() -> Option<Charge> {
    let p = super::power::query();
    Some(Charge {
        percent: p.percent?,
        charging: p.charging,
    })
}

/// La letra del disco de Windows.
fn windows_drive() -> char {
    let mut buf = [0u16; 260];
    unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) };
    let letter = u8::try_from(buf[0]).ok().filter(|c| c.is_ascii_alphabetic());
    letter.map_or('C', |c| c.to_ascii_uppercase().into())
}

fn root(drive: char) -> HSTRING {
    HSTRING::from(format!("{drive}:\\"))
}

/// Un disco del PC: ni de red, que puede tardar segundos, ni de quitar y poner.
/// No lo despierta.
#[inline(never)]
fn is_fixed(drive: char) -> bool {
    const DRIVE_FIXED: u32 = 3;
    unsafe { GetDriveTypeW(&root(drive)) == DRIVE_FIXED }
}

/// El disco elegido, si sigue ahí; si no, el de Windows.
#[inline(never)]
fn drive(picks: &Picks) -> char {
    picks.drive().filter(|d| is_fixed(*d)).unwrap_or_else(windows_drive)
}

/// Lo libre y lo que cabe en un disco fijo.
fn space(drive: char) -> Option<Room> {
    if !is_fixed(drive) {
        return None;
    }
    let root = root(drive);
    let mut room = Room::default();
    unsafe {
        GetDiskFreeSpaceExW(&root, Some(&mut room.free), Some(&mut room.total), None).ok()?;
    }
    Some(room)
}

/// El disco físico donde está `drive`: su ruta, y él abierto.
fn physical(drive: char) -> Option<(String, Handle)> {
    let volume = Handle::device(&format!("\\\\.\\{drive}:"))?;
    // Falla si el volumen ocupa varios discos: no hay uno que enseñar.
    let n: STORAGE_DEVICE_NUMBER = volume.ask(IOCTL_STORAGE_GET_DEVICE_NUMBER)?;
    let path = format!("\\\\.\\PhysicalDrive{}", n.DeviceNumber);
    Handle::device(&path).map(|h| (path, h))
}

/// La actividad de un disco físico. Se abre con acceso 0, que no pide
/// administrador y basta para leerla (sonda del 2026-12-24).
struct Disk {
    path: String,
    /// `None`, se abre y se cierra en cada lectura: con algo abierto, Windows
    /// puede negarse a expulsar un disco USB (D476).
    kept: Option<Handle>,
}

impl Disk {
    fn open(drive: char, keep: bool) -> Option<Self> {
        let (path, h) = physical(drive)?;
        Some(Self {
            path,
            kept: keep.then_some(h),
        })
    }

    fn with<R>(&self, f: impl FnOnce(&Handle) -> R) -> Option<R> {
        match &self.kept {
            Some(h) => Some(f(h)),
            None => Handle::device(&self.path).map(|h| f(&h)),
        }
    }

    /// Los contadores son de Windows y no dependen de Notchi: no se apagan.
    /// `IOCTL_DISK_PERFORMANCE_OFF` los apaga para todo el PC, y pedirlos otra
    /// vez no los enciende (A186).
    fn read(&self) -> Option<DiskTimes> {
        let p: DISK_PERFORMANCE = self.with(|h| h.ask(IOCTL_DISK_PERFORMANCE))??;
        let n = |v: i64| u64::try_from(v).ok();
        Some(DiskTimes {
            bytes: n(p.BytesRead)?.checked_add(n(p.BytesWritten)?)?,
            idle: n(p.IdleTime)?,
            clock: n(p.QueryTime)?,
        })
    }
}

type GetIfTable2 = unsafe extern "system" fn(*mut *mut MIB_IF_TABLE2) -> u32;
type GetIfEntry2 = unsafe extern "system" fn(*mut MIB_IF_ROW2) -> u32;
type FreeMibTable = unsafe extern "system" fn(*const c_void);

/// Los adaptadores de red físicos. Las VPN y los virtuales no: su tráfico ya
/// pasa por uno físico.
struct Net {
    table: GetIfTable2,
    entry: GetIfEntry2,
    free: FreeMibTable,
    luids: Vec<u64>,
    listed: Option<f64>,
    /// El elegido, por su nombre; vacío, todos.
    only: String,
    _lib: Library,
}

impl Net {
    fn open(only: &str) -> Option<Self> {
        let lib = Library::load(w!("iphlpapi.dll"))?;
        // SAFETY: son las firmas de `netioapi.h`.
        unsafe {
            Some(Self {
                table: lib.get(s!("GetIfTable2"))?,
                entry: lib.get(s!("GetIfEntry2"))?,
                free: lib.get(s!("FreeMibTable"))?,
                luids: Vec::new(),
                listed: None,
                only: only.to_string(),
                _lib: lib,
            })
        }
    }

    fn read(&mut self, at: f64) -> Option<Vec<Link>> {
        if self.listed.is_none_or(|l| !(0.0..LIST_S).contains(&(at - l))) {
            self.list(at)?;
        }
        if let Some(links) = self.links() {
            return Some(links);
        }
        // Se ha ido uno: otra lista, y a la segunda ya no se insiste.
        self.list(at)?;
        self.links()
    }

    /// Apunta todos los físicos, también los desconectados: así, el que se
    /// conecta cuenta desde la vuelta siguiente. Con uno elegido, solo ese.
    fn list(&mut self, at: f64) -> Option<()> {
        self.listed = None;
        let all = self.all()?;
        self.luids = match picked(&all, &self.only) {
            Some(one) => vec![one],
            None => all.into_iter().map(|(_, luid)| luid).collect(),
        };
        self.listed = Some(at);
        Some(())
    }

    /// Los físicos, con el nombre que les da Windows ("Ethernet").
    #[inline(never)]
    fn all(&self) -> Option<Vec<(String, u64)>> {
        let mut out = Vec::new();
        let mut table = std::ptr::null_mut();
        // SAFETY: si devuelve 0, `table` tiene `NumEntries` filas y se suelta
        // con `FreeMibTable`.
        unsafe {
            if (self.table)(&mut table) != 0 || table.is_null() {
                return None;
            }
            let rows = std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>();
            for i in 0..(*table).NumEntries as usize {
                let row = &*rows.add(i);
                if is_physical(row.InterfaceAndOperStatusFlags._bitfield) {
                    out.push((text(&row.Alias), row.InterfaceLuid.Value));
                }
            }
            (self.free)(table.cast());
        }
        Some(out)
    }

    /// Los conectados; `None` si alguno ya no está.
    fn links(&self) -> Option<Vec<Link>> {
        let mut out = Vec::with_capacity(self.luids.len());
        for id in &self.luids {
            let mut row = MIB_IF_ROW2::default();
            row.InterfaceLuid.Value = *id;
            if unsafe { (self.entry)(&mut row) } != 0 {
                return None;
            }
            if row.OperStatus == IfOperStatusUp {
                out.push(Link {
                    id: *id,
                    down: row.InOctets,
                    up: row.OutOctets,
                });
            }
        }
        Some(out)
    }
}

/// `InterfaceAndOperStatusFlags`: bit 0, es un aparato; bit 1, un filtro
/// puesto encima de otro, que repite sus bytes.
fn is_physical(flags: u8) -> bool {
    flags & 3 == 1
}

/// Las gráficas del PC, con su LUID: ni la de programa de Windows ni la de un
/// escritorio remoto.
#[inline(never)]
fn gpus() -> Vec<(String, u64)> {
    let mut found = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return found;
        };
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let Ok(d) = adapter.GetDesc1() else { continue };
            let flags = DXGI_ADAPTER_FLAG(d.Flags as i32);
            if !flags.contains(DXGI_ADAPTER_FLAG_SOFTWARE) && !flags.contains(DXGI_ADAPTER_FLAG_REMOTE) {
                let id = u64::from(d.AdapterLuid.HighPart as u32) << 32 | u64::from(d.AdapterLuid.LowPart);
                found.push((text(&d.Description), id));
            }
        }
    }
    apart(&mut found);
    found
}

/// Lo que este PC tiene para elegir y lo que no da, para Configuración. No deja
/// nada abierto; tarda lo que tarda en abrirse el contador de la gráfica, así
/// que va en un hilo ([`Sampler::look_around`]).
pub fn parts() -> Parts {
    let nets = Net::open("").and_then(|n| n.all()).unwrap_or_default();
    let there = unsafe { GetLogicalDrives() };
    let mut parts = Parts::found(gpus(), nets, windows_drive(), there, is_fixed, |d| physical(d).is_some());
    if battery().is_none() {
        parts.gone = parts.gone.and(Kinds::of(&[Kind::Battery]));
    }
    if Gpu::open("").is_none() {
        parts.gone = parts.gone.and(Kinds::of(&[Kind::Gpu]));
    }
    parts
}

type PdhOpenQuery = unsafe extern "system" fn(PCWSTR, usize, *mut isize) -> u32;
type PdhAddCounter = unsafe extern "system" fn(isize, PCWSTR, usize, *mut isize) -> u32;
type PdhQuery = unsafe extern "system" fn(isize) -> u32;
type PdhArray = unsafe extern "system" fn(isize, u32, *mut u32, *mut u32, *mut PDH_FMT_COUNTERVALUE_ITEM_W) -> u32;

/// La gráfica, por los contadores de rendimiento (D376): una entrada por
/// programa y motor. Es lo más caro: casi 2 ms por lectura y unos 7 MB mientras
/// está abierta (sonda del 2026-12-24), así que solo si se enseña.
struct Gpu {
    collect: PdhQuery,
    array: PdhArray,
    close: PdhQuery,
    query: isize,
    usage: isize,
    /// Sin él se enseña solo el uso.
    memory: Option<isize>,
    /// La elegida y su LUID; vacía, todas. Si no aparece, también todas.
    only: String,
    luid: Option<u64>,
    /// Cuándo se buscó, o se vio por última vez.
    found: f64,
    last: Option<f64>,
    /// Se reutiliza: son decenas de KB por lectura. De `u64`, por la
    /// alineación.
    buf: Vec<u64>,
    /// La última: se suelta después de cerrar la consulta.
    _lib: Library,
}

impl Gpu {
    #[inline(never)]
    fn open(only: &str) -> Option<Self> {
        let lib = Library::load(w!("pdh.dll"))?;
        // SAFETY: son las firmas de `pdh.h`.
        unsafe {
            let open: PdhOpenQuery = lib.get(s!("PdhOpenQueryW"))?;
            let add: PdhAddCounter = lib.get(s!("PdhAddEnglishCounterW"))?;
            let (collect, array) = (lib.get(s!("PdhCollectQueryData"))?, lib.get(s!("PdhGetFormattedCounterArrayW"))?);
            let close = lib.get(s!("PdhCloseQuery"))?;
            let mut query = 0;
            if open(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            // Desde aquí, soltarlo cierra la consulta.
            let mut gpu = Self {
                collect,
                array,
                close,
                query,
                usage: 0,
                memory: None,
                only: only.to_string(),
                luid: None,
                found: f64::MIN,
                last: None,
                buf: Vec::new(),
                _lib: lib,
            };
            if add(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut gpu.usage) != 0 {
                return None;
            }
            let mut memory = 0;
            let ok = add(query, w!("\\GPU Adapter Memory(*)\\Dedicated Usage"), 0, &mut memory) == 0;
            gpu.memory = ok.then_some(memory);
            Some(gpu)
        }
    }

    fn read(&mut self, at: f64) -> Option<GpuLoad> {
        if unsafe { (self.collect)(self.query) } != 0 {
            return None;
        }
        // El uso es una resta: la primera vez, o tras un rato sin medir, no hay.
        let fresh = self.last.is_some_and(|l| (0.0..=MAX_GAP_S).contains(&(at - l)));
        self.last = Some(at);
        if !fresh {
            return Some(GpuLoad::default());
        }
        // Al reiniciarse su controlador, la misma gráfica tiene otro LUID.
        if !self.only.is_empty() && at - self.found >= LIST_S {
            (self.luid, self.found) = (picked(&gpus(), &self.only), at);
        }
        let luid_of = self.luid;
        let mine = |id: u64| luid_of.is_none_or(|l| l == id);
        let mut engines: Vec<(Engine, f64)> = Vec::new();
        self.each(self.usage, PDH_FMT_DOUBLE.0, &mut |name, item| {
            // SAFETY: se pidió como `double`.
            let load = unsafe { item.FmtValue.Anonymous.doubleValue };
            if let Some(e) = engine(name).filter(|e| mine(e.0)) {
                match engines.iter_mut().find(|(k, _)| *k == e) {
                    Some((_, sum)) => *sum += load,
                    None => engines.push((e, load)),
                }
            }
        })?;
        if !engines.is_empty() {
            self.found = at;
        }
        let mut memory: Vec<(u64, u64)> = Vec::new();
        if let Some(counter) = self.memory {
            // Si falla, sale el uso solo.
            let _ = self.each(counter, PDH_FMT_LARGE.0, &mut |name, item| {
                // SAFETY: se pidió como `large`.
                let bytes = unsafe { item.FmtValue.Anonymous.largeValue };
                if let Some((luid, _)) = luid(name).filter(|l| mine(l.0)) {
                    memory.push((luid, u64::try_from(bytes).unwrap_or(0)));
                }
            });
        }
        Some(busiest(&engines, &memory))
    }

    /// Las entradas de un contador que tienen valor.
    fn each(&mut self, counter: isize, format: u32, f: &mut dyn FnMut(&[u16], &PDH_FMT_COUNTERVALUE_ITEM_W)) -> Option<()> {
        let array = self.array;
        let mut count = 0;
        // SAFETY: `size` es lo que mide `buf`, en bytes.
        let mut fill = |buf: &mut Vec<u64>| unsafe {
            let mut size = (buf.len() * 8) as u32;
            let to = if size == 0 { std::ptr::null_mut() } else { buf.as_mut_ptr().cast() };
            (array(counter, format, &mut size, &mut count, to), size)
        };
        let mut done = fill(&mut self.buf);
        // Entre preguntar cuánto ocupa y leerlo puede abrirse otro programa.
        for _ in 0..3 {
            if done.0 != PDH_MORE_DATA {
                break;
            }
            // El tamaño solo es de fiar preguntado con el búfer vacío.
            self.buf.clear();
            let (_, size) = fill(&mut self.buf);
            self.buf.resize(size as usize / 8 * 5 / 4 + 1, 0);
            done = fill(&mut self.buf);
        }
        if done.0 != 0 {
            return None;
        }
        // SAFETY: con 0, el búfer empieza por `count` entradas, y sus nombres
        // acaban en 0 dentro de él.
        let items = unsafe { std::slice::from_raw_parts(self.buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize) };
        for item in items {
            if matches!(item.FmtValue.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) && !item.szName.is_null() {
                f(unsafe { item.szName.as_wide() }, item);
            }
        }
        Some(())
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe { (self.close)(self.query) };
    }
}

// ------------------------------------------------- lo que hay que devolver

/// Un identificador de Windows que se cierra al soltarlo.
struct Handle(Owned<HANDLE>);

// SAFETY: un evento, un temporizador o un archivo valen en cualquier hilo.
unsafe impl Send for Handle {}

impl Handle {
    fn event() -> windows::core::Result<Self> {
        unsafe { CreateEventW(None, false, false, None).map(|h| Self(Owned::new(h))) }
    }

    fn timer() -> windows::core::Result<Self> {
        let access = TIMER_MODIFY_STATE.0 | SYNCHRONIZATION_SYNCHRONIZE.0;
        unsafe { CreateWaitableTimerExW(None, None, 0, access).map(|h| Self(Owned::new(h))) }
    }

    /// Un disco o un volumen, sin permiso de lectura ni de escritura.
    fn device(path: &str) -> Option<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = unsafe {
            CreateFileW(
                &HSTRING::from(path),
                0,
                share,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        h.ok().map(|h| Self(unsafe { Owned::new(h) }))
    }

    /// Una pregunta sin datos de entrada, que contesta con un `T` entero.
    fn ask<T: Default>(&self, code: u32) -> Option<T> {
        let (mut out, mut got) = (T::default(), 0);
        let size = size_of::<T>() as u32;
        unsafe { DeviceIoControl(*self.0, code, None, 0, Some((&raw mut out).cast()), size, Some(&mut got), None) }.ok()?;
        (got >= size).then_some(out)
    }
}

/// Una biblioteca de System32, cargada mientras se usa.
struct Library(Owned<HMODULE>);

impl Library {
    fn load(name: PCWSTR) -> Option<Self> {
        let lib = unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) };
        lib.ok().map(|l| Self(unsafe { Owned::new(l) }))
    }

    /// # Safety
    /// `F` tiene que ser el puntero a función de la firma de `name`, y no
    /// llamarse después de soltar la biblioteca.
    unsafe fn get<F: Copy>(&self, name: PCSTR) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        GetProcAddress(*self.0, name).map(|f| std::mem::transmute_copy(&f))
    }
}

#[cfg(test)]
#[path = "resources_tests.rs"]
mod tests;
