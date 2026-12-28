//! Lo que suena, por las sesiones multimedia de Windows (GSMTC, `Windows.Media.Control`).
//!
//! One dedicated MTA worker thread owns the session manager and every session
//! object. WinRT event handlers fire on thread-pool threads and only post a
//! [`Msg`] to that worker; the worker coalesces bursts into at most one refresh
//! per ~100 ms, reads the chosen session and tells the UI thread what changed:
//!
//! * `AppEvent::Media(Some/None)` when the session, track or controls change,
//! * `AppEvent::MediaTimeline` when only position / play state changed,
//! * `AppEvent::MediaArt` once the album art of a track is decoded.
//!
//! UI commands (play/pause, next, seek, …) travel over the same channel, so
//! the UI thread never waits on GSMTC. GSMTC talks to other processes and can
//! hang when a player misbehaves, so every async operation is awaited with a
//! timeout (and cancelled when it expires), and errors from a dead session make
//! the worker pick another one.
//!
//! Which session counts, when there are several, is up to [`players::Chooser`]
//! (D530): here it only gets to know what each one reports.
//!
//! When nothing changes the worker sleeps in a blocking `recv` (zero CPU).

use crate::commands::MediaCmd;
use crate::events::{AppEvent, EventSink};
use crate::gfx::Image;
use crate::state::MediaSession;
use crate::sys::{recv_within, take_text, ComInit};
use notchi_core::album_art::{self, ArtReads, Ask, ReadErr};
use notchi_core::nowplaying::{self, Controls as Caps, NothingGrace, UntitledGrace};
use notchi_core::players::{self, Chooser, Player, PlayerRule, Use};
use notchi_core::timeline::{PendingSeek, Timeline};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::core::{IUnknown, Interface, RuntimeType, HSTRING, PCWSTR};
use windows::Foundation::{
    AsyncOperationCompletedHandler, AsyncStatus, EventRegistrationToken, IAsyncOperation, IReference, TypedEventHandler,
};
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackInfo as PlaybackInfo,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, SessionsChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Media::MediaPlaybackType;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference, IRandomAccessStreamWithContentType, InputStreamOptions};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, REGDB_E_CLASSNOTREG};
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};

/// Wait this long after the first event of a burst before refreshing.
const COALESCE: Duration = Duration::from_millis(50);
/// Never refresh more often than this.
const MIN_INTERVAL: Duration = Duration::from_millis(100);
/// Upper bound for one GSMTC async call.
const OP_TIMEOUT: Duration = Duration::from_secs(2);
/// The same for a session that isn't the followed one: only its title, artist
/// and length are wanted, to compare them.
const LOOK_TIMEOUT: Duration = Duration::from_millis(500);
/// Upper bound for creating the session manager (cold start can be slow).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_RETRY_MIN: Duration = Duration::from_secs(2);
const CONNECT_RETRY_MAX: Duration = Duration::from_secs(300);
/// After a command, re-send the real playback state once this much later, so
/// the UI's optimistic play/pause flip is corrected if the player ignored us.
const RESYNC_AFTER_CMD: Duration = Duration::from_millis(1200);
/// Longer than this (a week) is not a length but a live stream.
const MAX_LENGTH_S: f64 = 7.0 * 86_400.0;
/// While a seek waits for the player to report it, look again this often.
const SEEK_RECHECK: Duration = Duration::from_millis(300);
/// Retries for a media-properties read that timed out (500 ms, 1 s, 2 s).
const PROPS_RETRIES: u32 = 3;
/// The side the album art is decoded to: what Music draws (62 dp) at the
/// notch's scale, set by the UI (O31). 160 px until it says.
static ART_PX: AtomicU32 = AtomicU32::new(160);

/// The UI's scale (px per DIP) changed: the next album art is decoded for it.
pub fn set_art_scale(scale: f32) {
    ART_PX.store(art_px(scale), Ordering::Relaxed);
}

/// Pixels for the 62 dp album art at `scale`, within sane bounds.
fn art_px(scale: f32) -> u32 {
    let px = (notchi_core::music_layout::ART * scale).ceil();
    if px.is_finite() {
        (px as u32).clamp(32, 320)
    } else {
        160
    }
}
const TICKS_PER_S: f64 = 10_000_000.0;
/// Timeline snapshots older than this (or from the future) are not extrapolated.
const MAX_SNAPSHOT_AGE_TICKS: i64 = 3600 * 10_000_000;
/// Position drift (seconds) tolerated before a timeline update is sent.
const POSITION_TOLERANCE_S: f64 = 0.35;
/// Position jumps logged per track (how steady a player's reports are; the
/// lyrics clock smooths them, the log tells how much it had to).
const TIMELINE_LOGS_PER_TRACK: u32 = 12;

/// What the user chose for each player, set by the UI.
static RULES: Mutex<Vec<PlayerRule>> = Mutex::new(Vec::new());
/// The players seen since Notchi started, for Configuración (D531). Only in
/// memory: nothing is written until the user chooses something for one.
static SEEN: Mutex<Vec<Player>> = Mutex::new(Vec::new());
const SEEN_MAX: usize = 32;

fn locked<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the user chose for each player. A running service has to be told
/// ([`MediaService::look_again`]).
pub fn set_players(rules: &[PlayerRule]) {
    *locked(&RULES) = rules.to_vec();
}

pub fn seen_players() -> Vec<Player> {
    locked(&SEEN).clone()
}

/// Whether `app` is one that hadn't been seen.
fn saw_player(app: &str, name: &str) -> bool {
    let mut seen = locked(&SEEN);
    let new = !app.trim().is_empty() && seen.len() < SEEN_MAX && seen.iter().all(|p| p.app != app);
    if new {
        seen.push(Player {
            app: app.to_string(),
            name: name.to_string(),
        });
    }
    new
}

// ------------------------------------------------------------------ service

pub struct MediaService {
    tx: Sender<Msg>,
}

impl MediaService {
    /// Spawn the GSMTC worker. Returns immediately; connecting to the session
    /// manager happens on the worker (and is retried there if it fails).
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        std::thread::Builder::new()
            .name("notchi-media".into())
            .spawn(move || worker_main(sink, worker_tx, rx))
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("media thread: {e}")))?;
        Ok(Self { tx })
    }

    /// Queue a transport command; never blocks.
    pub fn send(&self, cmd: MediaCmd) {
        let _ = self.tx.send(Msg::Cmd(cmd));
    }

    /// The user chose something else for a player ([`set_players`]).
    pub fn look_again(&self) {
        let _ = self.tx.send(Msg::Rules);
    }
}

impl Drop for MediaService {
    fn drop(&mut self) {
        // The worker unsubscribes and exits on its own; it is never joined so
        // the UI thread cannot get stuck behind a hung GSMTC call.
        let _ = self.tx.send(Msg::Quit);
    }
}

#[derive(Clone, Debug)]
enum Msg {
    Cmd(MediaCmd),
    SessionsChanged,
    CurrentChanged,
    /// What the user wants of some player changed.
    Rules,
    /// Session events carry our id for the session they were registered on.
    /// Property / timeline events from a session we neither follow nor
    /// compare are ignored; playback events matter for every session (a player that
    /// starts playing can take over).
    Props(u64),
    Timeline(u64),
    Playback(u64),
    Quit,
}

fn worker_main(sink: EventSink, tx: Sender<Msg>, rx: Receiver<Msg>) {
    // Declared first so it is dropped last, after every WinRT object.
    let com = ComInit::mta();
    if com.0.is_err() {
        crate::pwarn!("media: COM init failed ({:?}); now playing disabled", com.0);
        return;
    }
    let mut w = Worker::new(sink, tx);
    w.run(&rx);
    w.shutdown();
}

// ------------------------------------------------------------------ async helper

#[derive(Debug)]
enum OpErr {
    Timeout,
    Os(windows::core::Error),
}

impl From<windows::core::Error> for OpErr {
    fn from(e: windows::core::Error) -> Self {
        OpErr::Os(e)
    }
}

impl std::fmt::Display for OpErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpErr::Timeout => f.write_str("timed out"),
            OpErr::Os(e) => write!(f, "{e}"),
        }
    }
}

/// Wait for a WinRT async operation on the worker thread, giving up (and
/// cancelling it) after `timeout`. Completion is signalled by the operation's
/// Completed handler; if that cannot be attached, `Status()` is polled with
/// short, growing sleeps instead.
fn wait<T: RuntimeType + 'static>(op: &IAsyncOperation<T>, timeout: Duration) -> Result<T, OpErr> {
    if op.Status()? == AsyncStatus::Started {
        let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
        let on_done = AsyncOperationCompletedHandler::<T>::new(move |_, _| {
            let _ = done_tx.try_send(());
            Ok(())
        });
        if op.SetCompleted(&on_done).is_ok() {
            let _ = done_rx.recv_timeout(timeout);
        } else {
            let deadline = Instant::now() + timeout;
            let mut nap = Duration::from_millis(1);
            while matches!(op.Status(), Ok(AsyncStatus::Started)) && Instant::now() < deadline {
                std::thread::sleep(nap);
                nap = (nap * 2).min(Duration::from_millis(16));
            }
        }
    }
    match op.Status()? {
        AsyncStatus::Completed => Ok(op.GetResults()?),
        AsyncStatus::Error => Err(OpErr::Os(match op.ErrorCode() {
            Ok(hr) => windows::core::Error::from(hr),
            Err(e) => e,
        })),
        AsyncStatus::Canceled => Err(OpErr::Os(windows::core::Error::from(E_ABORT))),
        _ => {
            let _ = op.Cancel();
            Err(OpErr::Timeout)
        }
    }
}

fn run_bool(op: windows::core::Result<IAsyncOperation<bool>>) -> Result<bool, OpErr> {
    wait(&op?, OP_TIMEOUT)
}

/// windows-rs reports a null object as an "empty" error with code S_OK.
fn is_null(e: &windows::core::Error) -> bool {
    e.code().is_ok()
}

fn opt<T>(r: windows::core::Result<T>) -> windows::core::Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if is_null(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

fn handler<S: RuntimeType + 'static, A: RuntimeType + 'static>(tx: &Sender<Msg>, msg: Msg) -> TypedEventHandler<S, A> {
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        let _ = tx.send(msg.clone());
        Ok(())
    })
}

/// COM identity of a session. Windows hands out new objects for every session
/// each time the list changes, so a different one may still be the same
/// session: `players::same_sessions` tells.
fn identity(s: &Session) -> usize {
    s.cast::<IUnknown>()
        .map(|u| u.as_raw() as usize)
        .unwrap_or_else(|_| s.as_raw() as usize)
}

fn playback_status(s: &Session) -> PlaybackStatus {
    s.GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .unwrap_or(PlaybackStatus::Closed)
}

// ------------------------------------------------------------------ subscriptions

/// The session manager plus its two event registrations.
struct ManagerSub {
    mgr: Manager,
    current: Option<EventRegistrationToken>,
    sessions: Option<EventRegistrationToken>,
}

impl ManagerSub {
    fn new(mgr: Manager, tx: &Sender<Msg>) -> windows::core::Result<Self> {
        let h: TypedEventHandler<Manager, CurrentSessionChangedEventArgs> = handler(tx, Msg::CurrentChanged);
        let current = mgr.CurrentSessionChanged(&h)?;
        let h: TypedEventHandler<Manager, SessionsChangedEventArgs> = handler(tx, Msg::SessionsChanged);
        let sessions = match mgr.SessionsChanged(&h) {
            Ok(t) => t,
            Err(e) => {
                let _ = mgr.RemoveCurrentSessionChanged(current);
                return Err(e);
            }
        };
        Ok(Self {
            mgr,
            current: Some(current),
            sessions: Some(sessions),
        })
    }
}

impl Drop for ManagerSub {
    fn drop(&mut self) {
        if let Some(t) = self.current.take() {
            let _ = self.mgr.RemoveCurrentSessionChanged(t);
        }
        if let Some(t) = self.sessions.take() {
            let _ = self.mgr.RemoveSessionsChanged(t);
        }
    }
}

/// A session we know about. Every session reports playback changes (so a
/// player that starts playing can take over); the chosen one also reports
/// media-property and timeline changes, and so do its rivals while they play
/// (the timeline, only while the choice is pending).
struct Tracked {
    sid: u64,
    session: Session,
    identity: usize,
    aumid: String,
    /// A call on it failed; skipped until it reports a playback change or
    /// the session list changes.
    dead: bool,
    /// What it reports looks like music; unknown until it's needed.
    music: Option<bool>,
    /// Title and artist, the last time they were read.
    track: Option<(String, String)>,
    /// It plays too, and could take the followed one's place.
    rival: bool,
    playback: Option<EventRegistrationToken>,
    props: Option<EventRegistrationToken>,
    timeline: Option<EventRegistrationToken>,
}

impl Tracked {
    fn face(&self) -> players::Face<'_> {
        players::Face {
            app: &self.aumid,
            track: self.track.as_ref().map(|(t, a)| (t.as_str(), a.as_str())),
        }
    }

    fn look(&mut self) {
        let (track, music) = read_look(&self.session);
        self.track = track;
        self.music = Some(music);
    }

    /// Hear about its media properties and its timeline, or not.
    fn listen(&mut self, tx: &Sender<Msg>, props: bool, timeline: bool) {
        // Errors are expected when the player is gone; nothing left to undo then.
        if let Some(t) = self.props.take_if(|_| !props) {
            let _ = self.session.RemoveMediaPropertiesChanged(t);
        }
        if let Some(t) = self.timeline.take_if(|_| !timeline) {
            let _ = self.session.RemoveTimelinePropertiesChanged(t);
        }
        if props && self.props.is_none() {
            let h: TypedEventHandler<Session, MediaPropertiesChangedEventArgs> = handler(tx, Msg::Props(self.sid));
            match self.session.MediaPropertiesChanged(&h) {
                Ok(t) => self.props = Some(t),
                Err(e) => crate::pwarn!("media: MediaPropertiesChanged subscribe failed ({e})"),
            }
        }
        if timeline && self.timeline.is_none() {
            let h: TypedEventHandler<Session, TimelinePropertiesChangedEventArgs> = handler(tx, Msg::Timeline(self.sid));
            match self.session.TimelinePropertiesChanged(&h) {
                Ok(t) => self.timeline = Some(t),
                Err(e) => crate::pwarn!("media: TimelinePropertiesChanged subscribe failed ({e})"),
            }
        }
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        if let Some(t) = self.props.take() {
            let _ = self.session.RemoveMediaPropertiesChanged(t);
        }
        if let Some(t) = self.timeline.take() {
            let _ = self.session.RemoveTimelinePropertiesChanged(t);
        }
        if let Some(t) = self.playback.take() {
            let _ = self.session.RemovePlaybackInfoChanged(t);
        }
    }
}

// ------------------------------------------------------------------ data

#[derive(Clone, Debug, Default, PartialEq)]
struct Meta {
    app_id: String,
    app_name: String,
    title: String,
    artist: String,
    album: String,
    reported_video: bool,
    /// `title` is the app's name: the player gives none (D160).
    untitled: bool,
}

impl Meta {
    /// As the UI shows it: an untitled session takes its app's name.
    fn named(&self) -> Meta {
        if !self.title.is_empty() {
            return self.clone();
        }
        Meta {
            title: self.app_name.clone(),
            untitled: true,
            ..self.clone()
        }
    }
}

/// What the UI currently shows (the last thing we sent).
struct Shown {
    meta: Meta,
    caps: Caps,
    timeline: Timeline,
}

impl Shown {
    fn track_key(&self) -> String {
        MediaSession::make_track_key(&self.meta.title, &self.meta.artist, &self.meta.album)
    }
}

/// The player's thumbnail for the current track.
#[derive(Clone, Default)]
enum Thumb {
    #[default]
    None,
    Some(IRandomAccessStreamReference),
    /// Windows could not even say whether there is one.
    Failed(String),
}

/// What reading a thumbnail gave, for the log: never whose it is.
#[derive(Default)]
struct ThumbRead {
    content_type: String,
    /// The size the stream claims (0: unknown).
    size: u64,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Props {
    title: String,
    artist: String,
    album: String,
    thumb: Thumb,
    /// The app says it plays a video (D156).
    video: bool,
}

#[derive(Clone, Copy, Default)]
struct Dirty {
    /// Re-read the session list.
    sessions: bool,
    /// Re-read the chosen session's media properties.
    props: bool,
    /// Look at the album art again (D460).
    art: bool,
    /// Something changed; refresh.
    any: bool,
    /// The followed session reported a new position (O36).
    timeline: bool,
}

impl Dirty {
    /// Only the followed session's position changed: no need to pick a
    /// session again or read anything but its timeline (O36).
    fn timeline_only(&self) -> bool {
        self.timeline && !self.any && !self.sessions && !self.props && !self.art
    }
}

// ------------------------------------------------------------------ worker

struct Worker {
    sink: EventSink,
    tx: Sender<Msg>,
    // Declared before `mgr` so sessions are released first.
    sessions: Vec<Tracked>,
    mgr: Option<ManagerSub>,
    next_sid: u64,
    chosen: Option<u64>,
    /// The followed session came in a new object: read it whole again.
    renewed: bool,
    chooser: Chooser,
    /// When the choice has to be looked at again, if it's pending.
    choose_at: Option<Instant>,

    // Chosen-session cache.
    meta: Option<Meta>,
    thumb: Thumb,
    start_ticks: i64,
    props_retries: u32,

    /// The app already knows whether something plays.
    told: bool,
    shown: Option<Shown>,
    /// When its album art is read, and when to say that it has none.
    art: ArtReads,
    /// Decoded and not shown yet: it may still be the browser's icon or the
    /// last track's (D615).
    cover: Option<Image>,
    names: HashMap<String, String>,

    dirty: Dirty,
    force_timeline: bool,
    /// A seek the player hasn't reported yet: its older reports are held back.
    pending_seek: Option<PendingSeek>,
    /// The controls a player last reported, as logged (session id, controls).
    logged_caps: Option<(String, Caps)>,
    /// Position jumps logged for the shown track so far.
    timeline_logs: u32,
    refresh_at: Option<Instant>,
    /// The player stopped reporting a track: the shown one stays until the
    /// grace runs out (D117), when a refresh decides.
    nothing: NothingGrace,
    /// Something plays without a title: shown with the app's name once the
    /// grace runs out (D160). Shares `nothing_at`.
    untitled: UntitledGrace,
    nothing_at: Option<Instant>,
    last_refresh: Option<Instant>,
    resync_at: Option<Instant>,
    connect_at: Option<Instant>,
    connect_backoff: Duration,
}

impl Worker {
    fn new(sink: EventSink, tx: Sender<Msg>) -> Self {
        Self {
            sink,
            tx,
            sessions: Vec::new(),
            mgr: None,
            next_sid: 1,
            chosen: None,
            renewed: false,
            chooser: Chooser::default(),
            choose_at: None,
            meta: None,
            thumb: Thumb::None,
            start_ticks: 0,
            props_retries: 0,
            shown: None,
            told: false,
            art: ArtReads::default(),
            cover: None,
            names: HashMap::new(),
            dirty: Dirty::default(),
            force_timeline: false,
            pending_seek: None,
            logged_caps: None,
            timeline_logs: 0,
            refresh_at: None,
            untitled: UntitledGrace::default(),
            nothing: NothingGrace::default(),
            nothing_at: None,
            last_refresh: None,
            resync_at: None,
            connect_at: None,
            connect_backoff: CONNECT_RETRY_MIN,
        }
    }

    fn run(&mut self, rx: &Receiver<Msg>) {
        self.connect();
        loop {
            let due = self.next_deadline();
            let now = Instant::now();
            let got = match due {
                // What is due goes before what waits in the queue.
                Some(at) if at <= now => Err(RecvTimeoutError::Timeout),
                at => recv_within(rx, at.map(|at| at - now)),
            };
            match got {
                Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(m) => self.on_msg(m),
                Err(RecvTimeoutError::Timeout) => self.on_timers(),
            }
        }
    }

    fn shutdown(&mut self) {
        self.sessions.clear();
        self.mgr = None;
    }

    fn next_deadline(&self) -> Option<Instant> {
        let art_at = self.art.deadline().map(instant_of);
        [
            self.refresh_at,
            self.resync_at,
            self.connect_at,
            self.nothing_at,
            self.choose_at,
            art_at,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Cmd(c) => self.command(c),
            Msg::SessionsChanged => {
                self.dirty.sessions = true;
                self.poke();
            }
            Msg::CurrentChanged => self.poke(),
            Msg::Rules => {
                let app = self.chosen.and_then(|sid| self.index_of(sid)).map(|i| &self.sessions[i].aumid);
                if app.is_some_and(|a| players::use_of(&locked(&RULES), a) == Use::Never) {
                    // It isn't coming back: don't wait for it.
                    self.chooser = Chooser::default();
                }
                self.poke();
            }
            Msg::Playback(sid) => {
                // A session that reports changes is alive again.
                if let Some(i) = self.index_of(sid) {
                    self.sessions[i].dead = false;
                    if self.chosen != Some(sid) {
                        self.sessions[i].music = None;
                    }
                }
                self.poke();
            }
            Msg::Props(sid) => {
                if self.chosen == Some(sid) {
                    self.dirty.props = true;
                    self.poke();
                } else {
                    self.rival_news(sid);
                }
            }
            Msg::Timeline(sid) => {
                if self.chosen == Some(sid) {
                    self.dirty.timeline = true;
                    self.schedule(COALESCE);
                } else if self.index_of(sid).is_some_and(|i| self.sessions[i].music == Some(false)) {
                    // Its length may have arrived.
                    self.rival_news(sid);
                }
            }
            Msg::Quit => {}
        }
    }

    /// Something changed in a session that could take the followed one's place.
    fn rival_news(&mut self, sid: u64) {
        if let Some(t) = self.sessions.iter_mut().find(|t| t.sid == sid && t.rival) {
            t.music = None;
            self.poke();
        }
    }

    fn on_timers(&mut self) {
        let now = Instant::now();
        if self.connect_at.is_some_and(|t| t <= now) {
            self.connect_at = None;
            self.connect();
        }
        if self.resync_at.is_some_and(|t| t <= now) {
            self.resync_at = None;
            self.force_timeline = true;
            self.poke();
        }
        let art = self.art.due(crate::clock::mono());
        if art.none {
            // The UI holds the last track's cover until it knows.
            self.cover = None;
            self.send_art(None);
        }
        if art.show {
            if let Some(image) = self.cover.take() {
                self.send_art(Some(image));
            }
        }
        if art.read {
            self.dirty.art = true;
            self.dirty.any = true;
            self.schedule(Duration::ZERO);
        }
        if self.nothing_at.is_some_and(|t| t <= now) {
            // The grace ran out: look again; still nothing means nothing.
            self.nothing_at = None;
            self.poke();
        }
        if self.choose_at.is_some_and(|t| t <= now) {
            self.choose_at = None;
            self.dirty.any = true;
            self.schedule(Duration::ZERO);
        }
        if self.refresh_at.is_some_and(|t| t <= Instant::now()) {
            self.refresh_at = None;
            self.refresh();
        }
    }

    fn send_art(&self, art: Option<Image>) {
        if let Some(s) = &self.shown {
            self.sink.send(AppEvent::MediaArt {
                track_key: s.track_key(),
                art,
            });
        }
    }

    fn poke(&mut self) {
        self.dirty.any = true;
        self.schedule(COALESCE);
    }

    /// Ask for a refresh after `delay`, but never sooner than MIN_INTERVAL
    /// after the previous one. An earlier pending refresh is kept.
    fn schedule(&mut self, delay: Duration) {
        let mut at = Instant::now() + delay;
        if let Some(last) = self.last_refresh {
            at = at.max(last + MIN_INTERVAL);
        }
        self.refresh_at = Some(self.refresh_at.map_or(at, |t| t.min(at)));
    }

    // -------------------------------------------------------------- manager

    fn connect(&mut self) {
        let result = Manager::RequestAsync()
            .map_err(OpErr::from)
            .and_then(|op| wait(&op, CONNECT_TIMEOUT))
            .and_then(|mgr| ManagerSub::new(mgr, &self.tx).map_err(OpErr::from));
        match result {
            Ok(m) => {
                crate::pinfo!("media: watching Windows media sessions");
                self.mgr = Some(m);
                self.connect_backoff = CONNECT_RETRY_MIN;
                self.dirty.sessions = true;
                self.poke();
            }
            Err(OpErr::Os(e)) if e.code() == REGDB_E_CLASSNOTREG => {
                crate::pwarn!("media: Windows media sessions are not available on this system ({e})");
                self.show_nothing();
            }
            Err(e) => {
                crate::pwarn!(
                    "media: could not reach Windows media sessions ({e}); retrying in {}s",
                    self.connect_backoff.as_secs()
                );
                self.show_nothing();
                self.connect_at = Some(Instant::now() + self.connect_backoff);
                self.connect_backoff = (self.connect_backoff * 2).min(CONNECT_RETRY_MAX);
            }
        }
    }

    /// The manager itself failed: drop everything and reconnect shortly.
    fn manager_failed(&mut self, e: windows::core::Error) {
        crate::pwarn!("media: session manager failed ({e}); reconnecting");
        self.sessions.clear();
        self.mgr = None;
        self.chosen = None;
        self.reset_chosen_cache();
        self.connect_at = Some(Instant::now() + CONNECT_RETRY_MIN);
    }

    /// Re-read the session list, keeping subscriptions of sessions we already
    /// track. Returns false when the manager failed.
    fn reload_sessions(&mut self) -> bool {
        let Some(mgr) = self.mgr.as_ref().map(|m| m.mgr.clone()) else {
            return false;
        };
        let list = mgr
            .GetSessions()
            .and_then(|v| (0..v.Size()?).map(|i| v.GetAt(i)).collect::<windows::core::Result<Vec<_>>>());
        let list = match list {
            Ok(l) => l,
            Err(e) => {
                self.manager_failed(e);
                return false;
            }
        };
        let mut old = std::mem::take(&mut self.sessions);
        let mut next = Vec::with_capacity(list.len());
        let mut fresh = Vec::new();
        for session in list {
            let id = identity(&session);
            if let Some(pos) = old.iter().position(|t| t.identity == id) {
                // Sessions changed: give a session that failed earlier another chance.
                let mut t = old.swap_remove(pos);
                t.dead = false;
                next.push(t);
                continue;
            }
            fresh.push(Tracked {
                sid: 0,
                identity: id,
                aumid: session.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default(),
                session,
                dead: false,
                music: None,
                track: None,
                rival: false,
                playback: None,
                props: None,
                timeline: None,
            });
        }
        // The same sessions in new objects keep their number: what is followed
        // goes on being followed.
        let known: Vec<_> = old.iter().map(Tracked::face).collect();
        let unclear: Vec<bool> = {
            let faces: Vec<_> = fresh.iter().map(Tracked::face).collect();
            faces.iter().map(|f| players::crowded(f.app, &known, &faces)).collect()
        };
        for (t, _) in fresh.iter_mut().zip(unclear).filter(|(_, u)| *u) {
            t.look();
        }
        let same = players::same_sessions(&known, &fresh.iter().map(Tracked::face).collect::<Vec<_>>());
        let sids: Vec<Option<u64>> = same.iter().map(|m| m.map(|i| old[i].sid)).collect();
        old.retain(|t| !sids.contains(&Some(t.sid)));
        for (mut t, was) in fresh.into_iter().zip(sids) {
            t.sid = was.unwrap_or(self.next_sid);
            let sid = t.sid;
            let h: TypedEventHandler<Session, PlaybackInfoChangedEventArgs> = handler(&self.tx, Msg::Playback(sid));
            match t.session.PlaybackInfoChanged(&h) {
                Ok(tok) => t.playback = Some(tok),
                Err(e) => crate::pwarn!("media: PlaybackInfoChanged subscribe failed ({e})"),
            }
            if was.is_some() {
                // Something may have changed between the two objects.
                self.renewed |= self.chosen == was;
                next.push(t);
                continue;
            }
            self.next_sid += 1;
            let name = self.app_name(&t.aumid);
            crate::pinfo!("media: session appeared: {name} ({})", t.aumid);
            if saw_player(&t.aumid, &name) {
                self.sink.send(AppEvent::PlayerSeen);
            }
            next.push(t);
        }
        for t in &old {
            let name = self.app_name(&t.aumid);
            crate::pinfo!("media: session closed: {name}");
        }
        // Dropping the leftovers removes their event handlers.
        drop(old);
        self.sessions = next;
        true
    }

    fn index_of(&self, sid: u64) -> Option<usize> {
        self.sessions.iter().position(|t| t.sid == sid)
    }

    fn find(&self, s: &Session) -> Option<usize> {
        let id = identity(s);
        if let Some(i) = self.sessions.iter().position(|t| t.identity == id) {
            return Some(i);
        }
        let aumid = s.SourceAppUserModelId().ok()?.to_string();
        if self.sessions.iter().filter(|t| t.aumid == aumid).count() > 1 {
            // Several of one app: the one that plays the same.
            if let (Some(track), _) = read_look(s) {
                if let Some(i) = self
                    .sessions
                    .iter()
                    .position(|t| t.aumid == aumid && t.track.as_ref() == Some(&track))
                {
                    return Some(i);
                }
            }
        }
        self.sessions
            .iter()
            .position(|t| t.aumid == aumid && !t.dead)
            .or_else(|| self.sessions.iter().position(|t| t.aumid == aumid))
    }

    /// Pick the session to show. `None` with `self.mgr == None` means the
    /// manager failed while choosing.
    fn choose(&mut self, allow_reload: bool) -> Option<usize> {
        let mgr = self.mgr.as_ref()?.mgr.clone();
        let current = match opt(mgr.GetCurrentSession()) {
            Ok(c) => c,
            Err(e) => {
                self.manager_failed(e);
                return None;
            }
        };
        let mut cur = current.as_ref().and_then(|c| self.find(c));
        if current.is_some() && cur.is_none() && allow_reload {
            // The list is stale (SessionsChanged not delivered yet).
            if !self.reload_sessions() {
                return None;
            }
            cur = current.as_ref().and_then(|c| self.find(c));
        }
        let uses: Vec<Use> = {
            let rules = locked(&RULES);
            self.sessions.iter().map(|t| players::use_of(&rules, &t.aumid)).collect()
        };
        let counts = |t: &Tracked, u: Use| !t.dead && u != Use::Never;
        let several = self.sessions.iter().zip(&uses).filter(|(t, u)| counts(t, **u)).count() > 1;
        // Between two songs the followed one may say "changing".
        let shown_playing = self.shown.as_ref().is_some_and(|s| s.timeline.playing);
        let mut list = Vec::with_capacity(self.sessions.len());
        for (i, t) in self.sessions.iter_mut().enumerate() {
            t.rival = false;
            if !counts(t, uses[i]) {
                continue;
            }
            let followed = self.chosen == Some(t.sid);
            let sounding = match playback_status(&t.session) {
                PlaybackStatus::Playing => true,
                PlaybackStatus::Changing => followed && shown_playing,
                _ => false,
            };
            let current = cur == Some(i);
            t.rival = several && sounding && !followed;
            // A lone player is shown whatever it reports: nothing to compare.
            if several && (sounding || current || followed) && t.music.is_none() {
                t.look();
            }
            list.push(players::Session {
                id: t.sid,
                app: &t.aumid,
                sounding,
                current,
                music: t.music.unwrap_or(false),
                preferred: uses[i] == Use::Preferred,
            });
        }
        let pick = self.chooser.pick(crate::clock::mono(), &list);
        self.choose_at = pick.again_at.map(instant_of);
        pick.id.and_then(|sid| self.index_of(sid))
    }

    /// Hear about what could change the choice, and about nothing else.
    fn listen(&mut self) {
        let pending = self.choose_at.is_some();
        for t in &mut self.sessions {
            let followed = self.chosen == Some(t.sid);
            t.listen(&self.tx, followed || t.rival, followed || (t.rival && pending));
        }
    }

    /// Make `idx` the followed session. Returns true when it changed.
    fn set_chosen(&mut self, idx: Option<usize>) -> bool {
        let sid = idx.and_then(|i| self.sessions.get(i)).map(|t| t.sid);
        if sid == self.chosen {
            return false;
        }
        self.chosen = sid;
        self.reset_chosen_cache();
        if let Some(i) = idx {
            let aumid = self.sessions[i].aumid.clone();
            let name = self.app_name(&aumid);
            crate::pinfo!("media: following {name}");
        }
        true
    }

    fn reset_chosen_cache(&mut self) {
        self.meta = None;
        self.thumb = Thumb::None;
        self.start_ticks = 0;
        self.props_retries = 0;
        self.untitled.titled();
    }

    fn app_name(&mut self, aumid: &str) -> String {
        if let Some(n) = self.names.get(aumid) {
            return n.clone();
        }
        let name = known_app_name(aumid)
            .map(str::to_string)
            .or_else(|| shell_display_name(aumid))
            .unwrap_or_else(|| fallback_app_name(aumid));
        self.names.insert(aumid.to_string(), name.clone());
        name
    }

    // -------------------------------------------------------------- refresh

    fn refresh(&mut self) {
        self.last_refresh = Some(Instant::now());
        if self.mgr.is_none() {
            // connect() pokes again once the manager is back.
            return;
        }
        let d = std::mem::take(&mut self.dirty);
        let force = std::mem::take(&mut self.force_timeline);
        // Just a new position from the followed session: read its timeline
        // and nothing else (O36). If it fails, the full pass below decides.
        if d.timeline_only() && self.meta.is_some() {
            if let Some(i) = self.chosen.and_then(|sid| self.index_of(sid)) {
                if self.read_and_publish(i, d, false, force).is_ok() {
                    return;
                }
            }
        }
        if d.sessions && !self.reload_sessions() {
            return;
        }
        let mut allow_reload = !d.sessions;
        for _ in 0..3 {
            let idx = self.choose(allow_reload);
            allow_reload = false;
            if self.mgr.is_none() {
                return;
            }
            let renewed = std::mem::take(&mut self.renewed);
            let changed = self.set_chosen(idx) || renewed;
            self.listen();
            let Some(i) = idx else {
                // The first look found nothing: the app can tell what starts
                // from now on from what was already playing (D186).
                if !std::mem::replace(&mut self.told, true) {
                    self.sink.send(AppEvent::Media(None));
                }
                // Some players drop their session for a moment between tracks.
                self.show_nothing_soon();
                return;
            };
            match self.read_and_publish(i, d, changed, force) {
                Ok(()) => return,
                Err(e) => {
                    // The player crashed or disconnected. Windows drops its
                    // session shortly (SessionsChanged); until then skip it.
                    let aumid = self.sessions[i].aumid.clone();
                    let name = self.app_name(&aumid);
                    crate::pinfo!("media: {name} session stopped responding ({e}); picking another");
                    self.sessions[i].dead = true;
                }
            }
        }
        self.set_chosen(None);
        self.listen();
        self.show_nothing();
    }

    /// Read the chosen session and send what changed. An `Err` means the
    /// session is unusable (player crashed / disconnected).
    fn read_and_publish(&mut self, i: usize, d: Dirty, changed: bool, force: bool) -> windows::core::Result<()> {
        let session = self.sessions[i].session.clone();
        let mut fresh_props = false;
        // Only the album art is due: failing to get it again is no reason to
        // give up on the session or to ask once more on its own account.
        let only_art = d.art && !d.props && !changed && self.meta.is_some();
        if d.props || d.art || changed || self.meta.is_none() {
            match read_props(&session, OP_TIMEOUT) {
                Ok(p) => {
                    let app_id = self.sessions[i].aumid.clone();
                    // O35: ni el sitio del navegador (recorrer las ventanas y
                    // volver a leer a los 1,5 s) ni nada más: el nombre solo va
                    // al log (D23).
                    let app_name = self.app_name(&app_id);
                    // A re-read that lost the type doesn't turn a video back
                    // into a song.
                    let was_video = self
                        .meta
                        .as_ref()
                        .is_some_and(|m| m.reported_video && !p.title.is_empty() && m.title == p.title && m.artist == p.artist);
                    self.meta = Some(Meta {
                        app_id,
                        app_name,
                        title: p.title,
                        artist: p.artist,
                        album: p.album,
                        reported_video: p.video || was_video,
                        untitled: false,
                    });
                    self.thumb = p.thumb;
                    self.props_retries = 0;
                    fresh_props = true;
                }
                Err(e) if only_art => {
                    let now = crate::clock::mono();
                    self.art_line(Ask::Retry, None, &format!("no track info ({})", brief(&e)));
                    match e {
                        OpErr::Timeout => self.art.timed_out(now),
                        OpErr::Os(_) => self.art.failed(now),
                    }
                }
                Err(OpErr::Timeout) => {
                    self.retry_props();
                    if self.meta.is_none() {
                        // Don't keep showing another app's track (its buttons
                        // would now control this one).
                        let aumid = &self.sessions[i].aumid;
                        if self.shown.as_ref().is_some_and(|s| &s.meta.app_id != aumid) {
                            self.show_nothing();
                        }
                        return Ok(());
                    }
                }
                Err(OpErr::Os(e)) => return Err(e),
            }
        }

        let info = session.GetPlaybackInfo()?;
        let playing = match info.PlaybackStatus()? {
            PlaybackStatus::Playing => true,
            // Briefly reported between tracks: keep the current state so the
            // UI doesn't flash paused.
            PlaybackStatus::Changing => self.shown.as_ref().is_some_and(|s| s.timeline.playing),
            _ => false,
        };
        let reported = opt(info.PlaybackRate()).ok().flatten().and_then(|r| r.Value().ok());
        let rate = nowplaying::playback_rate(reported, &self.sessions[i].aumid);
        let tl = session.GetTimelineProperties()?;
        let start = tl.StartTime()?.Duration;
        let end = tl.EndTime()?.Duration;
        let pos = tl.Position()?.Duration;
        let updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
        let now = crate::clock::mono();
        let mut timeline = make_timeline(start, end, pos, updated, playing, rate, crate::clock::filetime_now(), now);
        // Before the controls are worked out: a blank length would also turn
        // seeking off and replace the whole card.
        let same_track = self
            .shown
            .as_ref()
            .filter(|s| self.meta.as_ref().is_some_and(|m| m.named() == s.meta));
        if let Some(filled) = same_track
            .map(|s| timeline.or_length_of(&s.timeline, now))
            .filter(|f| *f != timeline)
        {
            if self.timeline_logs < TIMELINE_LOGS_PER_TRACK {
                self.timeline_logs += 1;
                let app = self.meta.as_ref().map_or("", |m| m.app_name.as_str());
                crate::pinfo!(
                    "media: {app} reported no track length at {:.1} s; keeping {:.0} s",
                    filled.position_at(now),
                    filled.duration_s
                );
            }
            timeline = filled;
        }
        self.start_ticks = start;
        // Its rivals are compared with what it reports now.
        if let Some(m) = &self.meta {
            self.sessions[i].track = Some((m.title.clone(), m.artist.clone()));
            let music = players::looks_like_music(&m.title, &m.artist, timeline.duration_s);
            if self.sessions[i].music.replace(music).is_some_and(|was| was != music) && self.sessions.len() > 1 {
                self.poke();
            }
        }
        let reported = read_caps(&info);
        let aumid = &self.sessions[i].aumid;
        if self.logged_caps.as_ref().is_none_or(|(id, c)| id != aumid || *c != reported) {
            let on = |b: bool| if b { "on" } else { "off" };
            crate::pinfo!(
                "media: {} reports Previous {}, Next {}, play/pause {}, seeking {}",
                self.names.get(aumid).map_or(aumid.as_str(), String::as_str),
                on(reported.prev),
                on(reported.next),
                on(reported.play_pause),
                on(reported.seek)
            );
            self.logged_caps = Some((aumid.clone(), reported));
        }
        let caps = nowplaying::notch_controls(reported, timeline.has_duration());

        let ask = match () {
            _ if d.props => Ask::Event,
            _ if d.art => Ask::Retry,
            _ => Ask::Refresh,
        };
        self.publish(caps, timeline, fresh_props, ask, force);
        Ok(())
    }

    fn retry_props(&mut self) {
        if self.props_retries < PROPS_RETRIES {
            let delay = Duration::from_millis(500) * (1 << self.props_retries);
            self.props_retries += 1;
            crate::pwarn!(
                "media: player did not return track info in time; retrying in {} ms",
                delay.as_millis()
            );
            self.dirty.props = true;
            self.dirty.any = true;
            self.schedule(delay);
        } else {
            crate::pwarn!("media: player keeps timing out; waiting for its next change");
        }
    }

    fn publish(&mut self, caps: Caps, timeline: Timeline, fresh_props: bool, ask: Ask, force: bool) {
        let Some(raw) = self.meta.as_ref() else { return };
        let meta = raw.named();
        if meta.untitled {
            // Skipping a track, most players report an empty title first; what
            // keeps playing without one is shown with the app's name.
            let now = crate::clock::mono();
            let shown = self.shown.as_ref().is_some_and(|s| s.meta.untitled && s.meta.app_id == meta.app_id);
            if !self.untitled.untitled(now, timeline.playing, shown) {
                if self.shown.as_ref().is_some_and(|s| s.meta.app_id != meta.app_id) {
                    // The buttons already go to this app: the card can't be
                    // another one's.
                    self.show_nothing();
                } else {
                    self.show_nothing_soon();
                }
                if let Some(at) = self.untitled.deadline() {
                    let at = Instant::now() + Duration::from_secs_f64((at - now).max(0.0));
                    self.nothing_at = Some(self.nothing_at.map_or(at, |t| t.min(at)));
                }
                return;
            }
        } else {
            self.untitled.titled();
        }
        self.nothing.something();
        self.nothing_at = None;
        let key = MediaSession::make_track_key(&meta.title, &meta.artist, &meta.album);
        let now = crate::clock::mono();
        self.art.track(&meta.app_id, &key, now);
        self.art.playing(timeline.playing, now);
        match self.shown.as_mut() {
            Some(s) if s.meta == meta && s.caps == caps => {
                let now = crate::clock::mono();
                if self.pending_seek.is_some_and(|p| p.holds(&timeline, now)) {
                    // After a seek the bar shows where it was dropped; a report
                    // from before the seek would pull it back for a moment.
                    self.schedule(SEEK_RECHECK);
                } else {
                    let settled = self.pending_seek.take();
                    if let Some(p) = settled.filter(|p| p.expired(now)) {
                        crate::pinfo!(
                            "media: {} did not move to {:.1} s (it reports {:.1} s)",
                            meta.app_name,
                            p.target_s(),
                            timeline.position_at(now)
                        );
                    }
                    if s.timeline.playing && timeline.playing && self.timeline_logs < TIMELINE_LOGS_PER_TRACK {
                        let jump = timeline.position_at(now) - s.timeline.position_at(now);
                        if jump.abs() >= 0.05 {
                            self.timeline_logs += 1;
                            crate::pdebug!(
                                "media: {} position report moved {:+.0} ms at {:.1} s",
                                meta.app_name,
                                jump * 1000.0,
                                timeline.position_at(now)
                            );
                        }
                    }
                    // Once a seek settles the UI gets the player's own timeline,
                    // even when it matches the one sent before the seek.
                    if force || settled.is_some() || timeline_differs(&s.timeline, &timeline, now) {
                        s.timeline = timeline;
                        self.sink.send(AppEvent::MediaTimeline {
                            track_key: key.clone(),
                            timeline,
                        });
                    }
                }
            }
            _ => {
                self.pending_seek = None;
                if self.shown.as_ref().is_none_or(|s| s.meta != meta) {
                    crate::pinfo!(
                        "media: {} plays \"{}\" by \"{}\" ({:.0} s)",
                        meta.app_name,
                        if meta.untitled { "(no title)" } else { meta.title.as_str() },
                        meta.artist,
                        timeline.duration_s
                    );
                }
                self.sink.send(AppEvent::Media(Some(MediaSession {
                    app_id: meta.app_id.clone(),
                    app_name: meta.app_name.clone(),
                    title: meta.title.clone(),
                    artist: meta.artist.clone(),
                    album: meta.album.clone(),
                    art: None,
                    art_color: None,
                    timeline,
                    can_prev: caps.prev,
                    can_next: caps.next,
                    can_play_pause: caps.play_pause,
                    can_seek: caps.seek,
                    reported_video: meta.reported_video,
                    untitled: meta.untitled,
                    video_pending: false,
                    art_known: false,
                    track_key: key.clone(),
                })));
                self.told = true;
                self.shown = Some(Shown { meta, caps, timeline });
                self.timeline_logs = 0;
            }
        }
        // An untitled session is shown some time after its properties were read.
        if fresh_props || self.art.unread() {
            self.update_art(ask);
        }
    }

    /// Nothing is playing, as far as the player says now: keep the shown
    /// track for [`nowplaying::NOTHING_GRACE_S`] in case the next one is on
    /// its way, then show nothing (D117).
    fn show_nothing_soon(&mut self) {
        let now = crate::clock::mono();
        if self.nothing.nothing(now, self.shown.is_some()) {
            self.show_nothing();
        } else if let Some(at) = self.nothing.deadline() {
            if self.nothing_at.is_none() {
                self.nothing_at = Some(Instant::now() + Duration::from_secs_f64((at - now).max(0.0)));
            }
        }
    }

    fn show_nothing(&mut self) {
        self.nothing.something();
        self.nothing_at = None;
        if self.shown.take().is_some() {
            self.sink.send(AppEvent::Media(None));
        }
        self.art.stop();
        self.cover = None;
        self.pending_seek = None;
    }

    /// Read the thumbnail and decode it when its bytes are new. [`ArtReads`]
    /// says when: some players publish it after the title, or the previous
    /// track's first, or one that can't be read yet (D460).
    fn update_art(&mut self, ask: Ask) {
        let now = crate::clock::mono();
        let thumb = match self.thumb.clone() {
            Thumb::None => {
                if ask == Ask::Retry || !self.art.known_missing() {
                    self.art_line(ask, None, "the player gives none");
                }
                self.art.missing(ask, now);
                return;
            }
            t if !self.art.wants(ask, now) => {
                drop(t);
                return;
            }
            Thumb::Failed(e) => {
                self.art_line(ask, None, &format!("not available ({e})"));
                self.art.failed(now);
                return;
            }
            Thumb::Some(t) => t,
        };
        let mut read = ThumbRead::default();
        let result = read_thumb(&thumb, &mut read);
        let now = crate::clock::mono();
        if let Err(e) = result {
            self.art_line(ask, Some(&read), &format!("could not be read ({})", brief(&e)));
            match e {
                OpErr::Timeout => self.art.timed_out(now),
                OpErr::Os(_) => self.art.failed(now),
            }
            return;
        }
        if read.bytes.is_empty() {
            self.art_line(ask, Some(&read), "empty");
            self.art.failed(now);
            return;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        read.bytes.hash(&mut h);
        let hash = h.finish();
        if !self.art.is_new(hash, read.bytes.len() as u64 >= read.size, now) {
            crate::pdebug!("media: cover: same as before");
            return;
        }
        match crate::services::imaging::decode_art(&read.bytes, ART_PX.load(Ordering::Relaxed)) {
            Ok(image) => {
                self.art_line(ask, Some(&read), &format!("shown at {}x{}", image.width, image.height));
                self.art.decoded(hash, now);
                self.cover = Some(image);
            }
            Err(e) => {
                self.art_line(ask, Some(&read), &e);
                self.art.undecodable(hash, now);
            }
        }
    }

    /// One line for the log per look at the album art. It names the app, never
    /// the song: it's what a user is asked for when a player shows none.
    fn art_line(&self, ask: Ask, read: Option<&ThumbRead>, outcome: &str) {
        let app = self.meta.as_ref().map_or("", |m| m.app_id.as_str());
        crate::pinfo!("{}", cover_line(app, ask, self.art.tries(), read, outcome));
    }

    // -------------------------------------------------------------- commands

    fn command(&mut self, cmd: MediaCmd) {
        let Some(i) = self.chosen.and_then(|sid| self.index_of(sid)) else {
            return;
        };
        let session = self.sessions[i].session.clone();
        let result = match &cmd {
            MediaCmd::PlayPause => toggle_play_pause(&session),
            MediaCmd::Next => run_bool(session.TrySkipNextAsync()),
            MediaCmd::Prev => run_bool(session.TrySkipPreviousAsync()),
            MediaCmd::Seek(s) => {
                if !s.is_finite() {
                    return;
                }
                let duration = self.shown.as_ref().map_or(0.0, |sh| sh.timeline.duration_s);
                let secs = if duration > 0.0 { s.clamp(0.0, duration) } else { s.max(0.0) };
                let result = self.session_seek(&session, secs);
                self.pending_seek = matches!(result, Ok(true)).then(|| PendingSeek::new(secs, crate::clock::mono()));
                result
            }
        };
        match result {
            Ok(true) => {}
            Ok(false) => crate::pinfo!("media: player declined {cmd:?}"),
            Err(OpErr::Timeout) => crate::pwarn!("media: {cmd:?} timed out"),
            Err(OpErr::Os(e)) => {
                crate::pwarn!("media: {cmd:?} failed ({e})");
                self.dirty.sessions = true;
                self.poke();
            }
        }
        // Players often don't report a refused or partial change; re-send the
        // real state shortly so the UI's optimistic update can't stick.
        self.resync_at = Some(Instant::now() + RESYNC_AFTER_CMD);
    }

    fn session_seek(&self, session: &Session, secs: f64) -> Result<bool, OpErr> {
        let ticks = ((secs * TICKS_PER_S).round() as i64).saturating_add(self.start_ticks);
        run_bool(session.TryChangePlaybackPositionAsync(ticks))
    }
}

fn toggle_play_pause(session: &Session) -> Result<bool, OpErr> {
    if run_bool(session.TryTogglePlayPauseAsync())? {
        return Ok(true);
    }
    // Some players only implement separate play and pause.
    if playback_status(session) == PlaybackStatus::Playing {
        run_bool(session.TryPauseAsync())
    } else {
        run_bool(session.TryPlayAsync())
    }
}

// ------------------------------------------------------------------ reading

fn clean(s: windows::core::Result<HSTRING>) -> String {
    s.map(|h| {
        h.to_string()
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string()
    })
    .unwrap_or_default()
}

/// Title and artist of a session, and whether what it reports looks like
/// music; one that can't say it in time doesn't.
fn read_look(session: &Session) -> (Option<(String, String)>, bool) {
    let length = || {
        session
            .GetTimelineProperties()
            .and_then(|t| Ok(length_s(t.StartTime()?.Duration, t.EndTime()?.Duration)))
    };
    match read_props(session, LOOK_TIMEOUT) {
        Ok(p) => {
            let music = players::looks_like_music(&p.title, &p.artist, length().unwrap_or(0.0));
            (Some((p.title, p.artist)), music)
        }
        Err(_) => (None, false),
    }
}

fn read_props(session: &Session, timeout: Duration) -> Result<Props, OpErr> {
    let op = session.TryGetMediaPropertiesAsync()?;
    let p = match wait(&op, timeout) {
        Ok(p) => p,
        // No properties published (yet): treat as an empty track.
        Err(OpErr::Os(e)) if is_null(&e) => return Ok(Props::default()),
        Err(e) => return Err(e),
    };
    // Either report counts; a missing or failed one is a "no".
    let is_video =
        |t: windows::core::Result<IReference<MediaPlaybackType>>| t.and_then(|t| t.Value()).is_ok_and(|t| t == MediaPlaybackType::Video);
    let video = is_video(p.PlaybackType()) || is_video(session.GetPlaybackInfo().and_then(|i| i.PlaybackType()));
    let mut artist = clean(p.Artist());
    if artist.is_empty() {
        artist = clean(p.AlbumArtist());
    }
    Ok(Props {
        title: clean(p.Title()),
        artist,
        album: clean(p.AlbumTitle()),
        thumb: match opt(p.Thumbnail()) {
            Ok(t) => t.map_or(Thumb::None, Thumb::Some),
            Err(e) => Thumb::Failed(e.code().to_string()),
        },
        video,
    })
}

fn read_caps(info: &PlaybackInfo) -> Caps {
    let Ok(c) = info.Controls() else { return Caps::default() };
    let f = |r: windows::core::Result<bool>| r.unwrap_or(false);
    Caps {
        prev: f(c.IsPreviousEnabled()),
        next: f(c.IsNextEnabled()),
        play_pause: f(c.IsPlayPauseToggleEnabled()) || f(c.IsPlayEnabled()) || f(c.IsPauseEnabled()),
        seek: f(c.IsPlaybackPositionEnabled()),
    }
}

/// Read a thumbnail to the end into `out`, which keeps what is known of it if
/// something fails.
fn read_thumb(r: &IRandomAccessStreamReference, out: &mut ThumbRead) -> Result<(), OpErr> {
    let stream = wait(&r.OpenReadAsync()?, OP_TIMEOUT)?;
    out.content_type = clean(stream.ContentType());
    out.size = stream.Size().unwrap_or(0);
    let result = read_stream(&stream, out.size);
    // The reader only held a reference; close the stream itself.
    let _ = stream.Close();
    out.bytes = result?;
    Ok(())
}

fn read_stream(stream: &IRandomAccessStreamWithContentType, size: u64) -> Result<Vec<u8>, OpErr> {
    let until = Instant::now() + OP_TIMEOUT;
    let reader = DataReader::CreateDataReader(stream)?;
    if size == 0 {
        // Unknown length: take what there is until the stream ends.
        reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
    }
    album_art::read_all(size, |n| -> Result<Vec<u8>, OpErr> {
        let left = until.saturating_duration_since(Instant::now());
        let got = wait(&reader.LoadAsync(n)?.cast::<IAsyncOperation<u32>>()?, left)?;
        let mut part = vec![0; got as usize];
        reader.ReadBytes(&mut part)?;
        Ok(part)
    })
    .map_err(|e| match e {
        ReadErr::Os(e) => e,
        ReadErr::TooLarge(n) => OpErr::Os(windows::core::Error::new(E_FAIL, format!("too large, {n} bytes"))),
    })
}

/// An error for the album art's log lines: only its code, since the message
/// may be the player's own, with a path or a title in it.
fn brief(e: &OpErr) -> String {
    match e {
        OpErr::Timeout => "timed out".into(),
        OpErr::Os(e) => e.code().to_string(),
    }
}

/// The log line for one look at the album art.
fn cover_line(app: &str, ask: Ask, tries: usize, read: Option<&ThumbRead>, outcome: &str) -> String {
    // An app without an identity of its own may report its path.
    let app = app.rsplit(['\\', '/']).next().unwrap_or(app);
    let what = read.map_or(String::new(), |r| {
        let kind = if r.content_type.is_empty() { "no type" } else { &r.content_type };
        let format = album_art::format_name(&r.bytes);
        format!(", {kind}, {format}, {} of {} bytes", r.bytes.len(), r.size)
    });
    format!("media: cover: {app}, {ask:?}, {tries} retries{what}: {outcome}")
}

/// Display name of an installed app from the shell's Apps folder.
fn shell_display_name(aumid: &str) -> Option<String> {
    if aumid.is_empty() {
        return None;
    }
    let path = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>).ok()?;
        let name = take_text(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?);
        name.map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(aumid))
    }
}

// ------------------------------------------------------------------ pure logic

/// The `Instant` of a time of [`crate::clock::mono`].
fn instant_of(mono: f64) -> Instant {
    Instant::now() + Duration::from_secs_f64((mono - crate::clock::mono()).max(0.0))
}

/// The length a timeline reports, 0 if there's none.
fn length_s(start: i64, end: i64) -> f64 {
    let s = end.saturating_sub(start) as f64 / TICKS_PER_S;
    // A live stream may report "forever": no known length.
    if end > start && s <= MAX_LENGTH_S {
        s
    } else {
        0.0
    }
}

/// Convert a GSMTC timeline snapshot (100 ns ticks) into our monotonic clock.
#[allow(clippy::too_many_arguments)]
fn make_timeline(
    start: i64,
    end: i64,
    position: i64,
    last_updated_ft: i64,
    playing: bool,
    rate: f64,
    now_ft: i64,
    now_mono: f64,
) -> Timeline {
    let duration_s = length_s(start, end);
    let mut position_s = position.saturating_sub(start).max(0) as f64 / TICKS_PER_S;
    if duration_s > 0.0 {
        position_s = position_s.min(duration_s);
    }
    let age_ticks = if last_updated_ft > 0 {
        now_ft.saturating_sub(last_updated_ft)
    } else {
        0
    };
    let age_s = if (0..=MAX_SNAPSHOT_AGE_TICKS).contains(&age_ticks) {
        age_ticks as f64 / TICKS_PER_S
    } else {
        0.0
    };
    let rate = notchi_core::timeline::usable_rate(rate);
    Timeline {
        position_s,
        duration_s,
        sampled_at: now_mono - age_s,
        playing,
        rate,
    }
}

/// Whether the UI needs a new timeline (drift-free extrapolations are skipped
/// so chatty players don't wake the UI).
fn timeline_differs(a: &Timeline, b: &Timeline, now: f64) -> bool {
    a.playing != b.playing
        || (a.rate - b.rate).abs() > 0.01
        || (a.duration_s - b.duration_s).abs() > 0.5
        || (a.position_at(now) - b.position_at(now)).abs() > POSITION_TOLERANCE_S
}

/// YouTube Music installed as a browser web app.
const YT_MUSIC_CRX: &str = "cinhimbnkkaeohfgghhklpknlkffjgod";

/// Lower-case AUMID fragments → friendly names (first match wins).
const KNOWN_APPS: &[(&str, &str)] = &[
    (YT_MUSIC_CRX, "YouTube Music"),
    ("youtube-music", "YouTube Music"),
    ("youtubemusic", "YouTube Music"),
    ("ytmdesktop", "YouTube Music"),
    ("spotify", "Spotify"),
    ("zunemusic", "Media Player"),
    ("vlc", "VLC"),
    ("msedge", "Edge"),
    ("microsoftedge", "Edge"),
    ("brave", "Brave"),
    ("opera", "Opera"),
    ("firefox", "Firefox"),
    ("chrome", "Chrome"),
];

fn known_app_name(aumid: &str) -> Option<&'static str> {
    let id = aumid.trim().to_ascii_lowercase();
    // Firefox registers a 16-hex-digit hash of its install path as its AUMID.
    if id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some("Firefox");
    }
    // Other browser web apps ("Chrome._crx_<id>"): let the shell name them.
    if id.contains("_crx_") && !id.contains(YT_MUSIC_CRX) {
        return None;
    }
    KNOWN_APPS.iter().find(|(k, _)| id.contains(k)).map(|(_, v)| *v)
}

/// Best-effort name from the AUMID itself: `C:\…\foo.exe` → "Foo",
/// `Publisher.AppName_8wekyb3d8bbwe!App` → "App Name".
fn fallback_app_name(aumid: &str) -> String {
    let id = aumid.trim();
    if let Some(p) = id.to_ascii_lowercase().find("_crx_") {
        if let Some(browser) = id.get(..p).and_then(known_app_name) {
            return browser.to_string();
        }
    }
    let mut s = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let packaged = s.contains('!');
    if let Some(p) = s.find('!') {
        s = &s[..p];
    }
    // Package family name: Name_<13-char publisher id>.
    if let Some((name, publisher)) = s.rsplit_once('_') {
        if publisher.len() == 13 && publisher.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
            s = name;
        }
    }
    if s.len() >= 4 && s.get(s.len() - 4..).is_some_and(|ext| ext.eq_ignore_ascii_case(".exe")) {
        s = &s[..s.len() - 4];
    }
    // "Publisher.AppName" / reverse-DNS ids → the last segment.
    if let Some(last) = s.rsplit('.').next().filter(|x| !x.is_empty()) {
        s = last;
    }
    let mut name = String::with_capacity(s.len() + 4);
    let mut prev_lower = false;
    for c in s.chars() {
        if packaged && prev_lower && c.is_uppercase() {
            name.push(' ');
        }
        prev_lower = c.is_lowercase();
        name.push(c);
    }
    if !name.chars().any(char::is_uppercase) {
        let mut cs = name.chars();
        if let Some(first) = cs.next() {
            name = first.to_uppercase().chain(cs).collect();
        }
    }
    let name = name.trim().to_string();
    if name.is_empty() {
        notchi_core::t!("Media").to_string()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_report_alone_takes_the_short_path() {
        let only = Dirty {
            timeline: true,
            ..Default::default()
        };
        assert!(only.timeline_only());
        for other in [
            Dirty { any: true, ..only },
            Dirty { props: true, ..only },
            Dirty { sessions: true, ..only },
        ] {
            assert!(!other.timeline_only(), "con algo más, la pasada completa");
        }
        assert!(!Dirty::default().timeline_only());
    }

    #[test]
    fn the_album_art_is_decoded_at_the_size_it_is_drawn() {
        assert_eq!(art_px(1.0), 62);
        assert_eq!(art_px(1.5), 93);
        assert_eq!(art_px(2.5), 155);
        assert_eq!(art_px(0.1), 32);
        assert_eq!(art_px(f32::NAN), 160);
    }

    #[test]
    fn known_players() {
        assert_eq!(known_app_name("Spotify.exe"), Some("Spotify"));
        assert_eq!(known_app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), Some("Spotify"));
        assert_eq!(known_app_name("Chrome"), Some("Chrome"));
        assert_eq!(known_app_name("MSEdge"), Some("Edge"));
        assert_eq!(known_app_name("308046B0AF4A39CB"), Some("Firefox"));
        assert_eq!(known_app_name("firefox.exe"), Some("Firefox"));
        assert_eq!(known_app_name("Brave"), Some("Brave"));
        assert_eq!(known_app_name("Opera"), Some("Opera"));
        assert_eq!(
            known_app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            Some("Media Player")
        );
        assert_eq!(known_app_name("VideoLAN.VLC"), Some("VLC"));
        assert_eq!(known_app_name("com.github.th-ch.youtube-music"), Some("YouTube Music"));
        assert_eq!(
            known_app_name("Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod"),
            Some("YouTube Music")
        );
        assert_eq!(known_app_name("Chrome._crx_abcdefabcdefabcdefabcdefabcdefab"), None);
        assert_eq!(known_app_name("SomePlayer.exe"), None);
    }

    #[test]
    fn fallback_names() {
        assert_eq!(fallback_app_name("foobar2000.exe"), "Foobar2000");
        assert_eq!(fallback_app_name("MusicBee.EXE"), "MusicBee");
        assert_eq!(fallback_app_name(r"C:\Program Files\Tool\player.exe"), "Player");
        assert_eq!(fallback_app_name("Contoso.GrooveBox_1a2b3c4d5e6f7!App"), "Groove Box");
        assert_eq!(fallback_app_name("Chrome._crx_abcdefabcdefabcdefabcdefabcdefab"), "Chrome");
        assert_eq!(fallback_app_name("MSEdge._crx_abcdefabcdefabcdefabcdefabcdefab"), "Edge");
        assert_eq!(fallback_app_name("com.example.tunes"), "Tunes");
        assert_eq!(fallback_app_name(""), "Multimedia");
        {
            let _en = notchi_core::i18n::scoped(notchi_core::i18n::Lang::EN);
            assert_eq!(fallback_app_name(""), "Media");
        }
        assert_eq!(fallback_app_name("über.exe"), "Über");
    }

    #[test]
    fn a_player_is_seen_once() {
        assert!(saw_player("Prueba.exe", "Prueba"));
        assert!(!saw_player("Prueba.exe", "Prueba"));
        assert!(!saw_player(" ", "Sin identificador"));
        assert_eq!(seen_players().iter().filter(|p| p.app == "Prueba.exe").count(), 1);
    }

    #[test]
    fn timeline_from_ticks() {
        let now_ft = 133_000_000_000_000_000;
        // 30 s into a 200 s track, sampled 2 s ago, playing.
        let t = make_timeline(
            0,
            200 * 10_000_000,
            30 * 10_000_000,
            now_ft - 2 * 10_000_000,
            true,
            1.0,
            now_ft,
            50.0,
        );
        assert!((t.duration_s - 200.0).abs() < 1e-9);
        assert!((t.position_s - 30.0).abs() < 1e-9);
        assert!((t.position_at(50.0) - 32.0).abs() < 1e-6);
        assert!(t.playing);
    }

    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};

    const COVER: &[u8] = include_bytes!("test_art/rgba.png");

    fn write(s: &InMemoryRandomAccessStream, bytes: &[u8]) {
        let w = DataWriter::CreateDataWriter(s).unwrap();
        w.WriteBytes(bytes).unwrap();
        wait(&w.StoreAsync().unwrap().cast::<IAsyncOperation<u32>>().unwrap(), OP_TIMEOUT).unwrap();
        w.DetachStream().unwrap();
    }

    fn thumb_of(s: &InMemoryRandomAccessStream) -> IRandomAccessStreamReference {
        RandomAccessStreamReference::CreateFromStream(s).unwrap().cast().unwrap()
    }

    #[test]
    fn a_thumbnail_filled_after_it_was_published_is_read_the_second_time() {
        let _com = ComInit::mta();
        let s = InMemoryRandomAccessStream::new().unwrap();
        let thumb = thumb_of(&s);
        let mut read = ThumbRead::default();
        read_thumb(&thumb, &mut read).unwrap();
        assert!(read.bytes.is_empty());
        // La posición en la que la deja quien la escribe (el final) da igual.
        write(&s, COVER);
        read_thumb(&thumb, &mut read).unwrap();
        assert_eq!((read.bytes.as_slice(), read.size), (COVER, COVER.len() as u64));
        // Y una que el reproductor ya cerró es un error, no una vacía.
        s.Close().unwrap();
        assert!(matches!(read_thumb(&thumb, &mut read), Err(OpErr::Os(_))));
    }

    #[test]
    fn the_cover_line_says_what_failed_and_not_what_plays() {
        let read = ThumbRead {
            content_type: "image/png".into(),
            size: 200,
            bytes: COVER.to_vec(),
        };
        assert_eq!(
            cover_line(r"C:\Users\Ana\Player\player.exe", Ask::Retry, 2, Some(&read), "empty"),
            format!(
                "media: cover: player.exe, Retry, 2 retries, image/png, png, {} of 200 bytes: empty",
                COVER.len()
            )
        );
        assert_eq!(
            cover_line("Spotify.exe", Ask::Event, 0, None, "the player gives none"),
            "media: cover: Spotify.exe, Event, 0 retries: the player gives none"
        );
        // El mensaje de un error lo puede poner el reproductor.
        let e = OpErr::Os(windows::core::Error::new(E_FAIL, r"C:\Users\Ana\Mi canción.png"));
        assert_eq!(brief(&e), "0x80004005");
    }

    #[test]
    fn an_untitled_session_takes_the_app_name() {
        let raw = Meta {
            app_id: "MSEdge".into(),
            app_name: "Edge".into(),
            ..Default::default()
        };
        let named = raw.named();
        assert_eq!((named.title.as_str(), named.untitled), ("Edge", true));
        assert_eq!(named.named(), named, "ya con nombre, no cambia");
        let song = Meta {
            title: "Edge".into(),
            ..raw
        };
        assert_ne!(song.named(), named, "una canción que se llame igual no es lo mismo");
    }

    #[test]
    fn timeline_clamps_bad_ages_and_offsets() {
        let now_ft = 133_000_000_000_000_000;
        // Snapshot from the future: not extrapolated.
        let t = make_timeline(0, 0, 10 * 10_000_000, now_ft + 50 * 10_000_000, true, 1.0, now_ft, 10.0);
        assert_eq!(t.sampled_at, 10.0);
        assert_eq!(t.duration_s, 0.0);
        // Two hours old: not extrapolated.
        let t = make_timeline(0, 600 * 10_000_000, 0, now_ft - 7200 * 10_000_000, true, 1.0, now_ft, 10.0);
        assert_eq!(t.sampled_at, 10.0);
        // Unset update time, non-zero start, bogus rate.
        let t = make_timeline(5 * 10_000_000, 65 * 10_000_000, 15 * 10_000_000, 0, false, f64::NAN, now_ft, 1.0);
        assert!((t.position_s - 10.0).abs() < 1e-9);
        assert!((t.duration_s - 60.0).abs() < 1e-9);
        assert_eq!(t.rate, 1.0);
        // A live stream with an absurd length (browsers): no known length.
        let t = make_timeline(0, i64::MAX, 60 * 10_000_000, 0, true, 1.0, now_ft, 1.0);
        assert_eq!((t.duration_s, t.position_s), (0.0, 60.0));
        // Position past the end is clamped.
        let t = make_timeline(0, 60 * 10_000_000, 90 * 10_000_000, 0, false, 1.0, now_ft, 1.0);
        assert_eq!(t.position_s, 60.0);
    }

    #[test]
    fn timeline_dedup() {
        let a = Timeline::new(10.0, 200.0, 100.0, true);
        // Same extrapolated position, sampled later.
        let b = Timeline::new(15.0, 200.0, 105.0, true);
        assert!(!timeline_differs(&a, &b, 106.0));
        let c = Timeline::new(15.0, 200.0, 100.0, true);
        assert!(timeline_differs(&a, &c, 106.0));
        let d = Timeline { playing: false, ..a };
        assert!(timeline_differs(&a, &d, 100.0));
    }
}
