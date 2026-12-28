//! Letras sincronizadas de LRCLIB, con caché en disco y cortesía hacia el
//! servidor.
//!
//! El hilo `notchi-lyrics` nace con la primera petición de la app
//! ([`LyricsService::request`]) y acaba solo cuando no le queda nada: ni
//! trabajo, ni reintento, ni cliente HTTP que soltar. Entre canciones duerme en
//! una variable de condición. Lo que debe a LRCLIB ([`Manners`]) le sobrevive,
//! y decide acabar con la cola bloqueada: ninguna petición se queda sin hilo.
//! La petición más nueva gana y una búsqueda en curso para otra canción se abandona en
//! su siguiente paso. Cada paso ([`lookup_plan`]) se detiene en la primera
//! respuesta usable: caché fresca, `/api/get` con y sin álbum, `/api/search`
//! y, en navegadores, las lecturas alternativas del título del vídeo. Una
//! respuesta solo plana se guarda y se sigue buscando una sincronizada.
//!
//! Cortesía: un segundo entre peticiones, `429`/`Retry-After` respetado
//! (hasta 15 min), 8 s de plazo por petición; tras un error de red se
//! reintenta a los 30 s y a los 120 s mientras la canción siga siendo la
//! actual, nunca más de dos veces. Ninguna petición sale a otro sitio que
//! `lrclib.net` (`STABAR_LYRICS_API` cambia la base, para pruebas).

use crate::events::{AppEvent, EventSink, LyricsResult};
use crate::services::http::{self, Client, FetchError};
use crate::state::MediaSession;
use notchi_core::lrclib::{self, LrclibRecord, TrackQuery, API_BASE};
use notchi_core::lyrics_cache::{breaker_wait, duration_secs, is_fresh, lyrics_for, prune_victims, retry_delay, usable, CacheEntry};
use notchi_core::lyrics_lookup::{lookup_plan, Step};
use notchi_core::nowplaying;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Quién pregunta, como pide LRCLIB (nombre, versión y un contacto). Sin
/// repositorio público todavía (asunto A3 de la hoja de ruta). Sin tildes a
/// propósito: las cabeceras HTTP deben ir en ASCII.
const USER_AGENT: &str = concat!("Notchi/", env!("CARGO_PKG_VERSION"), " (Windows; sin URL publica aun)");
const SOURCE: &str = "LRCLIB";
/// Mínimo entre dos peticiones.
const MIN_GAP: Duration = Duration::from_secs(1);
/// Espera tras un 429 sin `Retry-After`, y la máxima que se acepta.
const DEFAULT_BACKOFF: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);
/// Una espera más larga que esto no se hace en línea: se devuelve un error con reintento.
const MAX_INLINE_WAIT: Duration = Duration::from_secs(5);
/// Reintentos diferidos por canción (a 30 s y 120 s).
const MAX_RETRIES: u32 = 2;
/// Poda de la caché cada tantas escrituras, y con la primera.
const PRUNE_EVERY_WRITES: u32 = 50;
/// Sin peticiones durante esto, el cliente HTTP (y sus conexiones) se suelta (O34).
const CLIENT_IDLE: Duration = Duration::from_secs(60);
const CACHE_MAX: usize = 2000;
const CACHE_KEEP: usize = 1600;
const MSG_BUSY: &str = "LRCLIB is busy";

// ----------------------------------------------------------------- servicio

pub struct LyricsService {
    shared: Arc<Shared>,
    sink: EventSink,
}

/// Quien hace las peticiones: [`Client`], o uno de mentira en los tests.
trait Net {
    fn get(&self, url: &str) -> Result<http::Response, FetchError>;
}

impl Net for Client {
    fn get(&self, url: &str) -> Result<http::Response, FetchError> {
        Client::get(self, url, http::DEFAULT_TIMEOUT)
    }
}

/// Lo que los tests cambian: la carpeta, la red y los plazos.
struct Setup {
    cache_dir: PathBuf,
    connect: Box<dyn Fn() -> Result<Box<dyn Net>, FetchError> + Send + Sync>,
    min_gap: Duration,
    client_idle: Duration,
}

impl LyricsService {
    /// No arranca nada: el hilo nace con la primera petición.
    pub fn new(sink: EventSink) -> Self {
        Self::with(
            sink,
            Setup {
                cache_dir: crate::paths::lyrics_cache_dir(),
                connect: Box::new(|| Ok(Box::new(Client::new(USER_AGENT)?))),
                min_gap: MIN_GAP,
                client_idle: CLIENT_IDLE,
            },
        )
    }

    fn with(sink: EventSink, setup: Setup) -> Self {
        let shared = Arc::new(Shared {
            q: Mutex::default(),
            cv: Condvar::new(),
            offline: Default::default(),
            setup,
        });
        Self { shared, sink }
    }

    /// Encender o apagar las peticiones a LRCLIB (la caché sigue sirviendo).
    pub fn set_online(&self, on: bool) {
        self.shared.offline.store(!on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Buscar la letra de `session`. La petición más nueva gana; una
    /// búsqueda en curso de otra canción se abandona en su siguiente paso.
    /// `false` si no hay hilo ni se pudo crear.
    pub fn request(&self, session: &MediaSession) -> bool {
        self.ask(Job {
            track_key: session.track_key.clone(),
            query: TrackQuery {
                title: session.title.clone(),
                artist: session.artist.clone(),
                album: session.album.clone(),
                duration_s: duration_secs(session.timeline.duration_s),
            },
            browser: nowplaying::is_browser(&session.app_id),
            attempt: 0,
        })
    }

    fn ask(&self, job: Job) -> bool {
        let mut q = self.shared.lock();
        q.newest_key = job.track_key.clone();
        q.retry = None;
        q.pending = Some(job);
        if !q.running {
            // Con la cola bloqueada: el hilo solo acaba con ella en la mano.
            let (worker, sink) = (Arc::clone(&self.shared), self.sink.clone());
            let spawned = std::thread::Builder::new()
                .name("notchi-lyrics".into())
                .spawn(move || worker_main(worker, sink));
            if let Err(e) = spawned {
                crate::pwarn!("lyrics: no thread to look them up on ({e})");
                q.pending = None;
                return false;
            }
            q.running = true;
        }
        drop(q);
        self.shared.cv.notify_all();
        true
    }
}

impl Drop for LyricsService {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.cv.notify_all();
    }
}

#[derive(Clone)]
struct Job {
    track_key: String,
    query: TrackQuery,
    /// Una pestaña de navegador: el título es el de un vídeo ("Artista - Canción").
    browser: bool,
    /// 0 en una petición nueva, n en el n-ésimo reintento diferido.
    attempt: u32,
}

#[derive(Default)]
struct Queue {
    /// El siguiente trabajo; una petición nueva lo sustituye.
    pending: Option<Job>,
    /// Un reintento diferido de la canción actual, cuando llegue su hora.
    retry: Option<(Instant, Job)>,
    /// Clave de la petición más nueva; lo demás está caducado.
    newest_key: String,
    shutdown: bool,
    /// Hay un hilo que atiende la cola.
    running: bool,
    /// Lo que dejó dicho el último hilo que acabó.
    manners: Manners,
}

/// La cortesía con LRCLIB y la cuenta de la poda: sobreviven al hilo.
#[derive(Clone)]
struct Manners {
    /// Cuándo terminó la última petición a LRCLIB.
    last_request: Option<Instant>,
    /// Sin peticiones antes de esto (el servidor pidió esperar o falla).
    blocked_until: Option<Instant>,
    /// Fallos seguidos del servidor o de la red, sin una respuesta buena en
    /// medio: abren el disyuntor (`breaker_wait`, O4).
    server_fails: u32,
    /// Escrituras en la caché desde la última poda.
    writes: u32,
}

impl Default for Manners {
    fn default() -> Self {
        Self {
            last_request: None,
            blocked_until: None,
            server_fails: 0,
            // La poda va con la primera escritura, no al arrancar (O33): una
            // sesión que solo lee de la caché no recorre la carpeta.
            writes: PRUNE_EVERY_WRITES - 1,
        }
    }
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    /// Con las letras apagadas en los ajustes: solo la caché, sin pedir
    /// nada a LRCLIB (D105).
    offline: std::sync::atomic::AtomicBool,
    setup: Setup,
}

impl Shared {
    /// La cola son datos planos: un fallo en otro hilo no la deja
    /// inconsistente, así que se recupera del envenenamiento.
    fn lock(&self) -> MutexGuard<'_, Queue> {
        crate::sys::lock(&self.q)
    }

    fn wait_for<'a>(&self, g: MutexGuard<'a, Queue>, timeout: Option<Duration>) -> MutexGuard<'a, Queue> {
        match timeout {
            Some(d) => match self.cv.wait_timeout(g, d) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            },
            None => self.cv.wait(g).unwrap_or_else(|p| p.into_inner()),
        }
    }
}

// ----------------------------------------------------------------- hilo

/// Por qué una búsqueda paró sin respuesta.
enum Halt {
    /// La sustituyó una canción más nueva, o se apaga: no decir nada.
    Abandoned,
    /// Mostrar `msg`; reintentar en `retry_at` si la canción sigue siendo la actual.
    Failed { msg: String, retry_at: Option<Instant> },
}

enum Fetched {
    Found(LrclibRecord),
    Missing,
}

fn worker_main(shared: Arc<Shared>, sink: EventSink) {
    crate::services::background_thread();
    // Declarado primero para soltarse el último, tras el cliente HTTP.
    let _com = http::enter_mta();
    let cache_dir = shared.setup.cache_dir.clone();
    if let Err(e) = fs::create_dir_all(&cache_dir) {
        crate::pwarn!("lyrics cache: cannot create {}: {e}", cache_dir.display());
    }
    let api_base = std::env::var("STABAR_LYRICS_API")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| API_BASE.to_string());
    let manners = shared.lock().manners.clone();
    let mut w = Worker {
        shared,
        sink,
        cache_dir,
        api_base,
        client: None,
        manners,
    };
    while let Some(job) = w.next_job() {
        w.process(job);
    }
}

struct Worker {
    shared: Arc<Shared>,
    sink: EventSink,
    cache_dir: PathBuf,
    api_base: String,
    /// Se crea al primer uso y se reutiliza (pool de conexiones).
    client: Option<Box<dyn Net>>,
    manners: Manners,
}

impl Worker {
    /// Duerme hasta que hay trabajo: una petición encolada o un reintento
    /// que ya toca. Con un minuto sin peticiones suelta el cliente HTTP (O34)
    /// y, sin cliente ni reintento, no hay a qué esperar: `None`, como al
    /// apagar, y el hilo acaba.
    fn next_job(&mut self) -> Option<Job> {
        let shared = Arc::clone(&self.shared);
        let mut q = shared.lock();
        loop {
            if q.shutdown {
                return None;
            }
            if let Some(job) = q.pending.take() {
                return Some(job);
            }
            let timeout = match &q.retry {
                Some((at, _)) => {
                    let now = Instant::now();
                    if *at <= now {
                        return q.retry.take().map(|(_, job)| job);
                    }
                    Some(*at - now)
                }
                None => None,
            };
            let idle = self.manners.last_request.map(|t| t.elapsed());
            let left = self.client.as_ref().and_then(|_| client_left(shared.setup.client_idle, idle));
            if left.is_none() {
                if self.client.take().is_some() {
                    crate::pdebug!("lyrics: HTTP client released");
                }
                if q.retry.is_none() {
                    // Desde aquí una petición crea otro hilo, que sigue con
                    // la misma cortesía; este ya no toca nada.
                    q.running = false;
                    q.manners = self.manners.clone();
                    return None;
                }
            }
            let timeout = [timeout, left].into_iter().flatten().min();
            q = shared.wait_for(q, timeout);
        }
    }

    fn is_current(&self, job: &Job) -> bool {
        let q = self.shared.lock();
        !q.shutdown && q.newest_key == job.track_key
    }

    fn deliver(&self, job: &Job, result: LyricsResult) {
        if self.is_current(job) {
            self.sink.send(AppEvent::Lyrics {
                track_key: job.track_key.clone(),
                result,
            });
        }
    }

    fn process(&mut self, job: Job) {
        match self.lookup(&job) {
            Ok(result) => self.deliver(&job, result),
            Err(Halt::Abandoned) => {}
            Err(Halt::Failed { msg, retry_at }) => {
                self.deliver(&job, LyricsResult::Error(msg));
                if let Some(at) = retry_at {
                    self.schedule_retry(job, at);
                }
            }
        }
    }

    fn schedule_retry(&self, job: Job, at: Instant) {
        if job.attempt >= MAX_RETRIES {
            return;
        }
        let mut q = self.shared.lock();
        if q.shutdown || q.newest_key != job.track_key || q.pending.is_some() {
            return;
        }
        crate::pinfo!(
            "lyrics: retry {} in {} s",
            job.attempt + 1,
            at.saturating_duration_since(Instant::now()).as_secs()
        );
        q.retry = Some((
            at,
            Job {
                attempt: job.attempt + 1,
                ..job
            },
        ));
        // El único que espera es este mismo hilo, y ahora no está esperando.
    }

    fn lookup(&mut self, job: &Job) -> Result<LyricsResult, Halt> {
        let q = lrclib::normalize_query(&job.query);
        if q.title.trim().is_empty() {
            // Nada que buscar; contestar para que la UI no se quede en "cargando".
            return Ok(LyricsResult::NotFound);
        }
        let key = lrclib::cache_key(&q);
        let path = self.cache_dir.join(format!("{key}.json"));
        let cached = read_cache(&path);
        if let Some(entry) = &cached {
            if is_fresh(entry, crate::clock::unix_now()) {
                crate::pdebug!("lyrics {key}: from cache");
                return Ok(to_result(entry.record.as_ref(), job));
            }
        }
        if self.shared.offline.load(std::sync::atomic::Ordering::Relaxed) {
            // Sin Internet por los ajustes: lo que haya en la caché, aunque
            // haya caducado, o nada.
            crate::pinfo!("lyrics {key}: offline (settings)");
            return Ok(to_result(cached.as_ref().and_then(|e| e.record.as_ref()), job));
        }
        match self.fetch(job, &q) {
            Ok(Fetched::Found(record)) => {
                crate::pinfo!(
                    "lyrics {key}: {}",
                    if record.instrumental {
                        "instrumental"
                    } else if record.has_synced() {
                        "synced"
                    } else {
                        "plain"
                    }
                );
                self.store(&path, &CacheEntry::new(Some(record.clone()), crate::clock::unix_now()));
                Ok(to_result(Some(&record), job))
            }
            Ok(Fetched::Missing) => {
                crate::pinfo!("lyrics {key}: not on LRCLIB");
                self.store(&path, &CacheEntry::new(None, crate::clock::unix_now()));
                Ok(LyricsResult::NotFound)
            }
            Err(Halt::Failed { msg, retry_at }) => match cached.as_ref().and_then(|e| e.record.as_ref()) {
                // Un acierto caducado vale más que un error.
                Some(record) => Ok(to_result(Some(record), job)),
                None => Err(Halt::Failed { msg, retry_at }),
            },
            Err(Halt::Abandoned) => Err(Halt::Abandoned),
        }
    }

    fn store(&mut self, path: &Path, entry: &CacheEntry) {
        write_cache(path, entry);
        self.manners.writes += 1;
        if self.manners.writes >= PRUNE_EVERY_WRITES {
            self.manners.writes = 0;
            prune_cache(&self.cache_dir);
        }
    }

    /// Recorre los pasos del plan tras la caché. Una respuesta solo plana se
    /// guarda y se sigue buscando una sincronizada; un 5xx se anota y, si al
    /// final no hay nada, se devuelve como error (no se cachea el fallo).
    fn fetch(&mut self, job: &Job, q: &TrackQuery) -> Result<Fetched, Halt> {
        let mut server_failed = None;
        let mut plain: Option<LrclibRecord> = None;
        let guesses = lrclib::title_guesses(q);
        for step in lookup_plan(q, job.browser) {
            let found = match step {
                Step::Cache => continue,
                // `/api/get` necesita artista.
                Step::Get { .. } if q.artist.is_empty() => continue,
                Step::Get { with_album } => {
                    let gq = if with_album {
                        q.clone()
                    } else {
                        TrackQuery {
                            album: String::new(),
                            ..q.clone()
                        }
                    };
                    match self.get(job, &gq, &mut server_failed)? {
                        GetOutcome::Record(r) => Some(r),
                        GetOutcome::Missing => None,
                        // LRCLIB rechazó la forma de la consulta: el get sin álbum también fallaría.
                        GetOutcome::Rejected => None,
                    }
                }
                Step::Search => self.search(job, q, false, &mut server_failed)?,
                Step::SearchTitle => self.search(job, q, true, &mut server_failed)?,
                Step::Guess(n) => match guesses.get(n) {
                    Some(gq) => self.search(job, gq, false, &mut server_failed)?,
                    None => None,
                },
            };
            if let Some(record) = found {
                if complete(&record) {
                    return Ok(Fetched::Found(record));
                }
                plain.get_or_insert(record);
            }
        }
        match plain {
            Some(record) => Ok(Fetched::Found(record)),
            None => server_failed.map_or(Ok(Fetched::Missing), Err),
        }
    }

    fn get(&mut self, job: &Job, q: &TrackQuery, server_failed: &mut Option<Halt>) -> Result<GetOutcome, Halt> {
        let resp = self.call(job, &lrclib::get_url(q))?;
        match resp.status {
            200 => match lrclib::parse_get(&resp.body) {
                Ok(record) if usable(&record) => Ok(GetOutcome::Record(record)),
                Ok(_) => Ok(GetOutcome::Missing),
                Err(e) => Err(self.bad_reply(job, "/api/get", &e)),
            },
            // No existe esa firma: probar la siguiente, más laxa.
            404 => Ok(GetOutcome::Missing),
            400 => Ok(GetOutcome::Rejected),
            // Una firma que LRCLIB no tiene la manda a fuentes externas, que
            // pueden dar 503 cuando están ocupadas; la búsqueda solo lee su
            // propia base y suele funcionar.
            s if s >= 500 => {
                server_failed.get_or_insert(self.http_error(job, s));
                Ok(GetOutcome::Missing)
            }
            s => Err(self.http_error(job, s)),
        }
    }

    /// `/api/search` por título y artista principal (o solo por título,
    /// `title_only`, D119); la mejor coincidencia usable. Un 5xx se anota en
    /// `server_failed` y aquí cuenta como nada.
    fn search(
        &mut self,
        job: &Job,
        q: &TrackQuery,
        title_only: bool,
        server_failed: &mut Option<Halt>,
    ) -> Result<Option<LrclibRecord>, Halt> {
        let search = TrackQuery {
            title: q.title.clone(),
            artist: if title_only {
                String::new()
            } else {
                lrclib::primary_artist(&q.artist)
            },
            album: String::new(),
            duration_s: q.duration_s,
        };
        let resp = self.call(job, &lrclib::search_url(&search))?;
        match resp.status {
            200 => match lrclib::parse_search(&resp.body) {
                Ok(records) => {
                    let best = if title_only {
                        lrclib::best_title_match(&records, q)
                    } else {
                        lrclib::best_match(&records, q)
                    };
                    Ok(best.filter(|r| usable(r)).cloned())
                }
                Err(e) => Err(self.bad_reply(job, "/api/search", &e)),
            },
            400 | 404 => Ok(None),
            s if s >= 500 => {
                let failed = self.http_error(job, s);
                server_failed.get_or_insert(failed);
                Ok(None)
            }
            s => Err(self.http_error(job, s)),
        }
    }

    /// Una petición con su espera de cortesía. Un 429 fija la espera
    /// compartida; si es corta se aguanta y se repite la petición una vez.
    fn call(&mut self, job: &Job, url: &str) -> Result<http::Response, Halt> {
        let url = url.replacen(API_BASE, &self.api_base, 1);
        for _ in 0..2 {
            self.pace(job)?;
            let client = match self.client.take() {
                Some(c) => c,
                None => (self.shared.setup.connect)().map_err(|e| {
                    crate::pwarn!("lyrics: {e}");
                    Halt::Failed {
                        msg: "Lyrics are unavailable".into(),
                        retry_at: Some(Instant::now() + retry_delay(job.attempt)),
                    }
                })?,
            };
            let res = client.get(&url);
            self.client = Some(client);
            self.manners.last_request = Some(Instant::now());
            match res {
                Ok(r) if r.status == 429 => {
                    let wait = r.retry_after_s.map(Duration::from_secs).unwrap_or(DEFAULT_BACKOFF).min(MAX_BACKOFF);
                    crate::pwarn!("lyrics: LRCLIB rate limit, backing off {} s", wait.as_secs());
                    self.manners.blocked_until = Some(Instant::now() + wait);
                    // `pace` aguanta una espera corta o falla con reintento.
                }
                Ok(r) => {
                    if r.status >= 500 {
                        self.server_failed(r.retry_after_s);
                    } else {
                        self.manners.server_fails = 0;
                    }
                    return Ok(r);
                }
                Err(e) => {
                    crate::pwarn!("lyrics: request failed: {e}");
                    self.server_failed(None);
                    let msg = match e {
                        FetchError::Timeout => "LRCLIB didn't answer in time",
                        FetchError::Network(_) => "Can't reach LRCLIB",
                        FetchError::Other(_) => "Lyrics are unavailable",
                    };
                    return Err(Halt::Failed {
                        msg: msg.into(),
                        retry_at: Some(Instant::now() + retry_delay(job.attempt)),
                    });
                }
            }
        }
        Err(self.busy())
    }

    /// Espera el hueco de cortesía o la pausa pedida por el servidor. Aborta
    /// si la canción cambia o el servicio se apaga; falla (con reintento) si
    /// la espera sería larga.
    fn pace(&self, job: &Job) -> Result<(), Halt> {
        let mut until = self.manners.last_request.map(|t| t + self.shared.setup.min_gap);
        if let Some(b) = self.manners.blocked_until {
            until = Some(until.map_or(b, |u| u.max(b)));
        }
        let Some(until) = until else {
            return if self.is_current(job) { Ok(()) } else { Err(Halt::Abandoned) };
        };
        if until.saturating_duration_since(Instant::now()) > MAX_INLINE_WAIT {
            return Err(self.busy());
        }
        let mut q = self.shared.lock();
        loop {
            if q.shutdown || q.newest_key != job.track_key {
                return Err(Halt::Abandoned);
            }
            let now = Instant::now();
            if now >= until {
                return Ok(());
            }
            q = self.shared.wait_for(q, Some(until - now));
        }
    }

    /// Un fallo del servidor o de la red: con el segundo seguido, ninguna
    /// petición (de esta canción ni de las siguientes) hasta que pase el
    /// respiro (O4); los reintentos caen al final de él con `busy`.
    fn server_failed(&mut self, retry_after_s: Option<u64>) {
        self.manners.server_fails += 1;
        if let Some(wait) = breaker_wait(self.manners.server_fails, retry_after_s) {
            let until = Instant::now() + wait;
            self.manners.blocked_until = Some(self.manners.blocked_until.map_or(until, |b| b.max(until)));
            crate::pwarn!("lyrics: LRCLIB keeps failing; no requests for {} s", wait.as_secs());
        }
    }

    fn busy(&self) -> Halt {
        let at = self
            .manners
            .blocked_until
            .unwrap_or_else(Instant::now)
            .max(Instant::now() + MIN_GAP);
        Halt::Failed {
            msg: MSG_BUSY.into(),
            retry_at: Some(at),
        }
    }

    fn http_error(&self, job: &Job, status: u16) -> Halt {
        crate::pwarn!("lyrics: LRCLIB answered HTTP {status}");
        // Un fallo del servidor merece reintento; otros errores de cliente no.
        let retry_at = (status >= 500).then(|| Instant::now() + retry_delay(job.attempt));
        Halt::Failed {
            msg: format!("LRCLIB error {status}"),
            retry_at,
        }
    }

    /// Un 200 que no es JSON de LRCLIB (portal cautivo, proxy, cambio de
    /// API): nunca se cachea como fallo.
    fn bad_reply(&self, job: &Job, endpoint: &str, err: &str) -> Halt {
        crate::pwarn!("lyrics: unreadable {endpoint} reply: {err}");
        Halt::Failed {
            msg: "Unexpected reply from LRCLIB".into(),
            retry_at: Some(Instant::now() + retry_delay(job.attempt)),
        }
    }
}

enum GetOutcome {
    Record(LrclibRecord),
    Missing,
    Rejected,
}

/// Un registro que cierra la búsqueda: letra sincronizada o "instrumental".
fn complete(r: &LrclibRecord) -> bool {
    r.instrumental || r.has_full_synced()
}

fn to_result(record: Option<&LrclibRecord>, job: &Job) -> LyricsResult {
    if record.is_some_and(|r| r.instrumental) {
        return LyricsResult::Instrumental;
    }
    match record.and_then(|r| lyrics_for(r, job.query.duration_s)) {
        Some(lyrics) => LyricsResult::Found {
            lyrics,
            source: SOURCE.into(),
        },
        None => LyricsResult::NotFound,
    }
}

// ------------------------------------------------------------------ caché

fn read_cache(path: &Path) -> Option<CacheEntry> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            crate::pwarn!("lyrics cache: cannot read {}: {e}", path.display());
            // UTF-8 inválido es un archivo dañado; lo demás puede ser pasajero.
            if e.kind() == io::ErrorKind::InvalidData {
                let _ = fs::remove_file(path);
            }
            return None;
        }
    };
    match serde_json::from_str::<CacheEntry>(&text) {
        Ok(entry) if entry.v == CacheEntry::VERSION => Some(entry),
        Ok(_) => None,
        Err(e) => {
            crate::pwarn!("lyrics cache: dropping unreadable {}: {e}", path.display());
            let _ = fs::remove_file(path);
            None
        }
    }
}

/// Cuánto le queda al cliente HTTP sin peticiones antes de soltarse, o
/// `None` si ya toca (también si nunca hizo ninguna).
fn client_left(keep: Duration, idle: Option<Duration>) -> Option<Duration> {
    keep.checked_sub(idle?).filter(|d| !d.is_zero())
}

fn write_cache(path: &Path, entry: &CacheEntry) {
    if let Err(e) = notchi_core::store::write_json_atomic(path, entry) {
        crate::pwarn!("lyrics cache: cannot write {}: {e}", path.display());
    }
}

/// Quita restos de escrituras interrumpidas y acota la carpeta (las entradas
/// más viejas se van primero).
fn prune_cache(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("tmp") => {
                let _ = fs::remove_file(&path);
            }
            Some("json") => {
                let modified = entry.metadata().and_then(|m| m.modified()).ok();
                files.push((modified, path));
            }
            _ => {}
        }
    }
    let victims = prune_victims(files, CACHE_MAX, CACHE_KEEP);
    if !victims.is_empty() {
        crate::pinfo!("lyrics cache: pruning {} old entries", victims.len());
    }
    for path in victims {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_http_client_goes_after_a_quiet_minute() {
        assert_eq!(
            client_left(CLIENT_IDLE, Some(Duration::from_secs(10))),
            Some(Duration::from_secs(50))
        );
        assert_eq!(client_left(CLIENT_IDLE, Some(CLIENT_IDLE)), None);
        assert_eq!(client_left(CLIENT_IDLE, Some(Duration::from_secs(600))), None);
        assert_eq!(client_left(CLIENT_IDLE, None), None, "sin peticiones no hay por qué tenerlo");
    }

    #[test]
    fn user_agent_names_the_product_in_ascii() {
        assert!(
            USER_AGENT.starts_with(concat!("Notchi/", env!("CARGO_PKG_VERSION"), " ")),
            "{USER_AGENT}"
        );
        assert!(USER_AGENT.is_ascii());
    }

    // ------------------------------------------------------- vida del hilo

    use crate::events::SendHwnd;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use std::sync::mpsc::{channel, Receiver};

    /// Más de lo que tarda nada aquí: si se agota, es un fallo.
    const LONG: Duration = Duration::from_secs(20);

    type Answer = Arc<dyn Fn(u32) -> Result<http::Response, FetchError> + Send + Sync>;

    /// Un LRCLIB de mentira: a la petición n (desde 0) contesta `answer(n)`.
    struct FakeNet {
        asked: Arc<Mutex<Vec<Instant>>>,
        answer: Answer,
    }

    impl Net for FakeNet {
        fn get(&self, _url: &str) -> Result<http::Response, FetchError> {
            let n = {
                let mut asked = self.asked.lock().unwrap();
                asked.push(Instant::now());
                asked.len() as u32 - 1
            };
            (self.answer)(n)
        }
    }

    struct Bench {
        s: LyricsService,
        rx: Receiver<AppEvent>,
        asked: Arc<Mutex<Vec<Instant>>>,
        connected: Arc<AtomicU32>,
        dir: PathBuf,
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    impl Bench {
        fn new(
            min_gap: Duration,
            client_idle: Duration,
            answer: impl Fn(u32) -> Result<http::Response, FetchError> + Send + Sync + 'static,
        ) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("notchi-lyrics-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
            let _ = fs::remove_dir_all(&dir);
            let (tx, rx) = channel();
            let (asked, connected) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicU32::new(0)));
            let (a, c, answer) = (asked.clone(), connected.clone(), Arc::new(answer) as Answer);
            let s = LyricsService::with(
                EventSink::new(tx, SendHwnd(0)),
                Setup {
                    cache_dir: dir.clone(),
                    connect: Box::new(move || {
                        c.fetch_add(1, SeqCst);
                        Ok(Box::new(FakeNet {
                            asked: a.clone(),
                            answer: answer.clone(),
                        }))
                    }),
                    min_gap,
                    client_idle,
                },
            );
            Self {
                s,
                rx,
                asked,
                connected,
                dir,
            }
        }

        fn ask(&self, title: &str) {
            assert!(self.s.ask(job(title)));
        }

        fn result(&self) -> (String, LyricsResult) {
            match self.rx.recv_timeout(LONG).expect("la petición se perdió") {
                AppEvent::Lyrics { track_key, result } => (track_key, result),
                e => panic!("{e:?}"),
            }
        }

        fn requests(&self) -> usize {
            self.asked.lock().unwrap().len()
        }

        /// El hilo guarda una copia de `shared`: con una sola, ya no hay hilo.
        fn alone(&self) -> bool {
            Arc::strong_count(&self.s.shared) == 1
        }

        fn until_alone(&self) {
            let t = Instant::now();
            while !self.alone() {
                assert!(t.elapsed() < LONG, "el hilo no acaba");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// Una petición sin nada que buscar: quita el reintento de la canción
        /// anterior, así que el hilo puede acabar.
        fn let_it_end(&self) {
            self.ask("");
            assert!(matches!(self.result().1, LyricsResult::NotFound));
            self.until_alone();
        }
    }

    fn job(title: &str) -> Job {
        Job {
            track_key: format!("key {title}"),
            query: TrackQuery {
                title: title.into(),
                artist: "Artist".into(),
                album: String::new(),
                duration_s: 0,
            },
            browser: false,
            attempt: 0,
        }
    }

    fn reply(status: u16, body: &str) -> Result<http::Response, FetchError> {
        Ok(http::Response {
            status,
            body: body.into(),
            retry_after_s: None,
        })
    }

    fn instrumental() -> Result<http::Response, FetchError> {
        reply(200, r#"{"id":1,"trackName":"a","artistName":"b","instrumental":true}"#)
    }

    const QUICK: Duration = Duration::from_millis(20);

    #[test]
    fn there_is_no_thread_until_the_first_request_and_none_after_the_quiet_time() {
        let b = Bench::new(Duration::ZERO, QUICK, |_| instrumental());
        b.s.set_online(false);
        b.s.set_online(true);
        assert!(b.alone(), "sin peticiones no hay hilo");
        for n in 1..=3 {
            b.ask(&format!("song {n}"));
            assert!(matches!(b.result().1, LyricsResult::Instrumental));
            b.until_alone();
            assert_eq!(b.connected.load(SeqCst), n, "cada hilo, su cliente");
        }
        assert_eq!(b.requests(), 3);
    }

    #[test]
    fn it_stays_while_the_client_is_warm() {
        let b = Bench::new(Duration::ZERO, LONG, |_| instrumental());
        for t in ["one", "two"] {
            b.ask(t);
            b.result();
        }
        assert!(!b.alone());
        assert_eq!(b.connected.load(SeqCst), 1, "el mismo cliente");
    }

    #[test]
    fn it_waits_for_a_pending_retry_without_the_client() {
        let b = Bench::new(Duration::ZERO, QUICK, |_| Err(FetchError::Timeout));
        b.ask("song");
        assert!(matches!(b.result().1, LyricsResult::Error(_)));
        std::thread::sleep(QUICK * 5);
        assert!(!b.alone(), "queda un reintento a los 30 s");
        assert!(b.s.shared.lock().retry.is_some());
        b.let_it_end();
    }

    #[test]
    fn letting_the_service_go_stops_the_thread() {
        let b = Bench::new(Duration::ZERO, LONG, |_| instrumental());
        b.ask("song");
        b.result();
        let shared = Arc::downgrade(&b.s.shared);
        drop(b);
        let t = Instant::now();
        while shared.strong_count() > 0 {
            assert!(t.elapsed() < LONG, "el hilo sigue");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_rate_limit_outlives_the_thread() {
        let b = Bench::new(Duration::ZERO, QUICK, |_| reply(429, ""));
        b.ask("one");
        assert!(matches!(b.result().1, LyricsResult::Error(m) if m == MSG_BUSY));
        b.let_it_end();
        // Otro hilo, otra canción, el mismo respiro: ni una petición más.
        b.ask("two");
        assert!(matches!(b.result().1, LyricsResult::Error(m) if m == MSG_BUSY));
        assert_eq!(b.requests(), 1);
        // Se apunta justo después de contestar: se reintenta al acabar el respiro.
        let t = Instant::now();
        let at = loop {
            if let Some((at, _)) = &b.s.shared.lock().retry {
                break *at;
            }
            assert!(t.elapsed() < LONG, "sin reintento");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(at > Instant::now() + DEFAULT_BACKOFF / 2);
    }

    #[test]
    fn the_failure_count_outlives_the_thread() {
        let b = Bench::new(Duration::ZERO, QUICK, |_| Err(FetchError::Timeout));
        for t in ["one", "two"] {
            b.ask(t);
            assert!(matches!(b.result().1, LyricsResult::Error(m) if m != MSG_BUSY));
            b.let_it_end();
        }
        // El segundo fallo seguido, en otro hilo, abrió el disyuntor (O4).
        b.ask("three");
        assert!(matches!(b.result().1, LyricsResult::Error(m) if m == MSG_BUSY));
        assert_eq!(b.requests(), 2);
    }

    #[test]
    fn the_gap_between_requests_outlives_the_thread() {
        let gap = Duration::from_millis(300);
        let b = Bench::new(gap, Duration::ZERO, |_| instrumental());
        b.ask("one");
        b.result();
        b.until_alone();
        b.ask("two");
        b.result();
        let asked = b.asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert!(asked[1] - asked[0] >= gap, "{:?}", asked[1] - asked[0]);
    }

    #[test]
    fn the_pruning_count_outlives_the_thread() {
        let b = Bench::new(Duration::ZERO, QUICK, |_| instrumental());
        for (title, writes) in [("one", 0), ("two", 1), ("three", 2)] {
            b.ask(title);
            b.result();
            b.until_alone();
            assert_eq!(b.s.shared.lock().manners.writes, writes);
        }
    }

    #[test]
    fn offline_serves_the_cache_without_the_network_and_ends() {
        let b = Bench::new(Duration::ZERO, LONG, |_| instrumental());
        b.ask("song");
        b.result();
        // Otro servicio con la misma carpeta y las letras apagadas (D105).
        let mut off = Bench::new(Duration::ZERO, LONG, |_| panic!("pidió algo"));
        let _ = fs::remove_dir_all(&off.dir);
        Arc::get_mut(&mut off.s.shared).unwrap().setup.cache_dir = b.dir.clone();
        off.s.set_online(false);
        off.ask("song");
        assert!(matches!(off.result().1, LyricsResult::Instrumental));
        off.until_alone();
        off.ask("unknown");
        assert!(matches!(off.result().1, LyricsResult::NotFound));
        off.until_alone();
        assert_eq!(off.connected.load(SeqCst), 0);
    }

    #[test]
    fn a_burst_of_requests_makes_one_thread_and_the_newest_wins() {
        let (go, gate) = channel::<()>();
        let gate = Mutex::new(gate);
        let b = Bench::new(Duration::ZERO, LONG, move |n| {
            if n == 0 {
                let _ = gate.lock().unwrap().recv();
            }
            instrumental()
        });
        b.ask("first");
        let t = Instant::now();
        while b.requests() == 0 {
            assert!(t.elapsed() < LONG);
            std::thread::sleep(Duration::from_millis(1));
        }
        for n in 0..50 {
            b.ask(&format!("song {n}"));
        }
        assert_eq!(Arc::strong_count(&b.s.shared), 2, "un hilo");
        go.send(()).unwrap();
        assert_eq!(b.result().0, "key song 49");
        assert_eq!(b.requests(), 2);
    }

    #[test]
    fn a_request_that_meets_the_end_of_the_thread_is_never_lost() {
        // Sin cliente que guardar, el hilo acaba tras cada respuesta: la
        // siguiente petición cae justo encima, con un retraso distinto.
        let b = Bench::new(Duration::ZERO, Duration::ZERO, |_| instrumental());
        for n in 0..3000u32 {
            let title = if n % 8 == 0 { format!("song {n}") } else { String::new() };
            let mut j = job(&title);
            j.track_key = n.to_string();
            assert!(b.s.ask(j));
            assert_eq!(b.result().0, n.to_string());
            for _ in 0..(n % 64) * 40 {
                std::hint::spin_loop();
            }
        }
        b.until_alone();
    }
}
