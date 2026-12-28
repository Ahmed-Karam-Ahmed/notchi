//! Cuándo se lee la carátula de lo que suena y cuándo se da por perdida
//! (D460), sin llamadas a Windows: quien lee (`services::media`) pregunta aquí
//! y cuenta cómo le fue. Un reproductor puede dar la carátula después que el
//! título, dar primero la de la canción anterior, o dar una que aún no se
//! puede leer, y no siempre avisa cuando se arregla.
//!
//! Nada sondea: cada lectura la causa un aviso del reproductor o uno de los
//! [`RETRY_S`] repasos de la pista, que solo corren mientras suena. Las horas
//! son segundos monotónicos.

/// Sin carátula pasado este rato, la pista no la tiene (hasta que llegue). En
/// las 82 canciones de Brave con carátula propia tardó 0,33 s de media, y
/// ninguna llegó a los 2.
pub const NO_ART_AFTER_S: f64 = 2.0;
/// Lo que se espera sin que cambie antes de enseñarla: un navegador da primero
/// su icono, y la de verdad 0,1 s después de media (D615).
pub const SETTLE_S: f64 = 0.5;
/// Una carátula que se retira y no vuelve en este rato, se quita.
const WITHDRAWN_S: f64 = 1.5;
/// Lo que se espera antes de cada repaso de una pista.
pub const RETRY_S: [f64; 3] = [0.4, 1.2, 3.0];
/// Las lecturas por avisos de una pista que se hacen en el acto.
const FREE_READS: u32 = 3;
/// Desde entonces, una cada tanto: el doble cada vez que no trae nada nuevo.
const SPACING_S: f64 = 2.0;
const SPACING_MAX_S: f64 = 60.0;
/// La carátula más grande que se lee: 2048 × 2048 a 32 bits sin comprimir.
/// Comprimidas, las de verdad no pasan de unos pocos MB.
pub const MAX_BYTES: u64 = 16 << 20;
/// Los píxeles que se descodifican como mucho, por poco que pese el archivo:
/// lo hace el hilo que lleva los botones de la música.
const MAX_PIXELS: u64 = 4096 * 4096;

/// Por qué se mira la carátula.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// El reproductor avisó de datos nuevos.
    Event,
    /// Toca un repaso ([`Due::read`]).
    Retry,
    /// Cambió otra cosa: solo cuenta si aún no se había mirado.
    Refresh,
}

/// Lo que toca hacer ahora.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Due {
    /// Volver a pedir los datos de la pista y leer su carátula.
    pub read: bool,
    /// Decir que no tiene carátula.
    pub none: bool,
    /// Enseñar la última descodificada ([`ArtReads::decoded`]).
    pub show: bool,
}

/// Las lecturas de la carátula de la pista que suena.
#[derive(Debug, Default)]
pub struct ArtReads {
    /// La pista: su app y su clave.
    id: String,
    /// La huella de la que se enseña.
    shown: Option<u64>,
    /// La de la última que no se pudo descodificar.
    broken: Option<u64>,
    /// La que enseñaba la pista anterior: si la nueva trae la misma, puede ser
    /// la de antes y no la suya.
    before: Option<u64>,
    /// Lo que se enseña puede no ser de esta pista: el reproductor la quitó, o
    /// dio otra que no se entiende.
    doubt: bool,
    /// La última lectura se quedó corta.
    short: bool,
    /// Ya se miró si tiene, y la última vez no tenía.
    looked: bool,
    missing: bool,
    playing: bool,
    reads: u32,
    last_read: f64,
    /// Lecturas seguidas que no trajeron nada nuevo, o que fallaron.
    same: u32,
    /// Repasos gastados, y cuándo toca el siguiente.
    tries: usize,
    retry_at: Option<f64>,
    /// Un aviso que llegó demasiado seguido: se lee entonces, una vez.
    owed_at: Option<f64>,
    none_at: Option<f64>,
    /// Desde entonces, aunque siga cambiando, se enseña lo que haya.
    cap: f64,
    /// Cuándo se enseña la última descodificada, si aún no se ha enseñado.
    show_at: Option<f64>,
    /// Ya se enseñó una de esta pista: las siguientes no esperan.
    given: bool,
}

impl ArtReads {
    /// Suena la pista `track` de la app `app`. Una nueva empieza de cero.
    pub fn track(&mut self, app: &str, track: &str, now: f64) {
        let id = format!("{app}\u{1}{track}");
        if self.id == id {
            return;
        }
        *self = ArtReads {
            id,
            before: self.shown.or(self.before),
            none_at: Some(now + NO_ART_AFTER_S),
            cap: now + NO_ART_AFTER_S,
            ..Default::default()
        };
    }

    /// Ya no suena nada: se olvida todo menos lo último que se enseñó.
    pub fn stop(&mut self) {
        *self = ArtReads {
            before: self.shown.or(self.before),
            ..Default::default()
        };
    }

    /// Si suena o está en pausa: los repasos solo corren sonando, y el que se
    /// queda a medias no se gasta.
    pub fn playing(&mut self, playing: bool, now: f64) {
        self.playing = playing;
        if playing {
            self.arm(now, 0);
        } else if self.retry_at.take().is_some() {
            self.tries = self.tries.saturating_sub(1);
        }
    }

    /// Todavía no se ha mirado si la pista tiene carátula.
    pub fn unread(&self) -> bool {
        !self.looked
    }

    /// Ya se sabía que el reproductor no da miniatura.
    pub fn known_missing(&self) -> bool {
        self.missing
    }

    /// Hay miniatura: si se lee ahora. Un aviso que llega demasiado seguido se
    /// deja para luego, para que cuente siempre lo último que dijo.
    pub fn wants(&mut self, ask: Ask, now: f64) -> bool {
        if self.missing && ask == Ask::Event {
            // Por fin la hay: tiene sus propios repasos.
            self.tries = 0;
        }
        self.missing = false;
        let read = match ask {
            Ask::Refresh => self.unread(),
            Ask::Retry => true,
            Ask::Event => {
                let next = self.last_read + (SPACING_S * f64::from(1u32 << self.same.min(6))).min(SPACING_MAX_S);
                let early = self.reads >= FREE_READS && now < next;
                if early {
                    self.owed_at = Some(next);
                }
                !early
            }
        };
        if read {
            self.looked = true;
            self.reads = self.reads.saturating_add(1);
            self.last_read = now;
            self.owed_at = None;
            self.retry_at = None;
        }
        read
    }

    /// El reproductor no da miniatura.
    pub fn missing(&mut self, ask: Ask, now: f64) {
        self.looked = true;
        self.missing = true;
        self.owed_at = None;
        if ask != Ask::Refresh {
            self.distrust(now);
        }
        self.arm(now, 0);
    }

    /// No se pudo leer, o vino vacía.
    pub fn failed(&mut self, now: f64) {
        self.same = self.same.saturating_add(1);
        self.arm(now, 0);
    }

    /// No contestó a tiempo. Cuenta por dos: cada espera para el hilo que
    /// también lleva los botones.
    pub fn timed_out(&mut self, now: f64) {
        self.same = self.same.saturating_add(1);
        self.arm(now, 1);
    }

    /// Se leyeron `bytes` con esa huella; `whole`, enteros. True si hay que
    /// descodificarlos: ni se enseñan ya ni fallaron antes.
    pub fn is_new(&mut self, hash: u64, whole: bool, now: f64) -> bool {
        self.short = !whole;
        let new = self.shown != Some(hash) && self.broken != Some(hash);
        if new {
            self.same = 0;
            return true;
        }
        self.same = self.same.saturating_add(1);
        if self.shown == Some(hash) {
            self.doubt = false;
        }
        self.arm(now, 0);
        false
    }

    /// Se descodificó: se enseña cuando lo diga [`Due::show`]. La primera de la
    /// pista se deja asentar; la que enseñaba la anterior espera al tope, por
    /// si llega la suya.
    pub fn decoded(&mut self, hash: u64, now: f64) {
        self.shown = Some(hash);
        let own = self.shown != self.before;
        self.show_at = Some(match (self.given, own) {
            (true, _) => now,
            (false, true) if now < self.cap => self.cap.min(now + SETTLE_S),
            (false, true) => now + SETTLE_S,
            (false, false) => self.cap.max(now),
        });
        self.broken = None;
        self.doubt = false;
        self.none_at = None;
        self.arm(now, 0);
    }

    /// No se entiende: puede estar a medias, o ser un formato sin códec.
    pub fn undecodable(&mut self, hash: u64, now: f64) {
        self.broken = Some(hash);
        self.distrust(now);
        self.arm(now, 0);
    }

    /// Cuándo hay algo que hacer, si lo hay.
    pub fn deadline(&self) -> Option<f64> {
        [self.retry_at, self.owed_at, self.none_at, self.show_at]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    }

    /// Lo que toca en `now`; lo que se devuelve ya no vuelve a tocar.
    pub fn due(&mut self, now: f64) -> Due {
        let take = |at: &mut Option<f64>| at.take_if(|t| *t <= now).is_some();
        let (retry, owed, none) = (take(&mut self.retry_at), take(&mut self.owed_at), take(&mut self.none_at));
        let show = take(&mut self.show_at);
        let none = none && (self.shown.is_none() || self.doubt);
        if none {
            self.shown = None;
            self.doubt = false;
            self.show_at = None;
        }
        let show = show && !none;
        self.given |= show && self.shown != self.before;
        Due {
            read: retry || owed,
            none,
            show,
        }
    }

    /// Los repasos gastados, para el log.
    pub fn tries(&self) -> usize {
        self.tries
    }

    /// Lo que se enseña deja de ser de fiar: se retira si no se aclara.
    fn distrust(&mut self, now: f64) {
        if self.shown.is_some() && !self.doubt {
            self.doubt = true;
            self.none_at = Some(now + WITHDRAWN_S);
        }
    }

    /// Prepara el repaso siguiente si hace falta y quedan; `extra`, los que se
    /// gastan además.
    fn arm(&mut self, now: f64, extra: usize) {
        self.tries += extra;
        let settled = self.shown.is_some() && !self.doubt && !self.short && self.shown != self.before;
        if settled {
            self.retry_at = None;
        } else if self.looked && self.playing && self.retry_at.is_none() {
            if let Some(wait) = RETRY_S.get(self.tries) {
                self.tries += 1;
                self.retry_at = Some(now + wait);
            }
        }
    }
}

/// Si una imagen de `w`×`h` es demasiado grande para ser una carátula.
pub fn too_many_pixels(w: u32, h: u32) -> bool {
    u64::from(w) * u64::from(h) > MAX_PIXELS
}

/// Por qué no se leyó un flujo entero.
#[derive(Debug, PartialEq)]
pub enum ReadErr<E> {
    /// Pasa de [`MAX_BYTES`].
    TooLarge(u64),
    Os(E),
}

/// Lee un flujo que dice medir `size` (0 si no lo sabe) pidiendo trozos de
/// 1 MiB como mucho a `next`, que puede dar menos de lo pedido y nada al acabar. Devuelve lo
/// leído, que es menos de `size` si el flujo se acabó antes.
pub fn read_all<E>(size: u64, mut next: impl FnMut(u32) -> Result<Vec<u8>, E>) -> Result<Vec<u8>, ReadErr<E>> {
    /// Sin saber cuánto mide; y sabiéndolo.
    const BLIND: u64 = 64 << 10;
    const CHUNK: u64 = 1 << 20;
    if size > MAX_BYTES {
        return Err(ReadErr::TooLarge(size));
    }
    let mut out: Vec<u8> = Vec::with_capacity(size as usize);
    loop {
        let have = out.len() as u64;
        let ask = if size > 0 { (size - have).min(CHUNK) } else { BLIND };
        if ask == 0 {
            return Ok(out);
        }
        let got = next(ask as u32).map_err(ReadErr::Os)?;
        if got.is_empty() {
            return Ok(out);
        }
        out.extend_from_slice(&got);
        // Más de lo pedido no cabe en lo que dijo medir.
        if size > 0 {
            out.truncate(size as usize);
        } else if out.len() as u64 > MAX_BYTES {
            return Err(ReadErr::TooLarge(out.len() as u64));
        }
    }
}

/// El formato de una imagen por sus primeros bytes, para el log: si no se
/// descodifica, dice qué códec falta.
pub fn format_name(b: &[u8]) -> &'static str {
    let at = |i: usize, sig: &[u8]| b.get(i..i + sig.len()) == Some(sig);
    match () {
        _ if at(0, b"\x89PNG") => "png",
        _ if at(0, &[0xFF, 0xD8, 0xFF]) => "jpeg",
        _ if at(0, b"GIF8") => "gif",
        _ if at(0, b"BM") => "bmp",
        _ if at(0, b"RIFF") && at(8, b"WEBP") => "webp",
        _ if at(4, b"ftypavif") => "avif",
        _ if at(4, b"ftyphei") || at(4, b"ftypmif1") => "heif",
        _ if at(0, b"II*\0") || at(0, b"MM\0*") => "tiff",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una pista que suena desde 0, con lo que enseñaba la anterior.
    fn track(before: Option<u64>) -> ArtReads {
        let mut a = ArtReads {
            shown: before,
            ..Default::default()
        };
        a.track("app", "pista", 0.0);
        a.playing(true, 0.0);
        a
    }

    /// Lee en `now` una carátula buena.
    fn good(a: &mut ArtReads, ask: Ask, hash: u64, now: f64) {
        assert!(a.wants(ask, now));
        if a.is_new(hash, true, now) {
            a.decoded(hash, now);
        }
    }

    /// Cuándo hay algo que hacer, sin contar enseñar la que ya se leyó.
    fn next_read(a: &ArtReads) -> Option<f64> {
        [a.retry_at, a.owed_at, a.none_at].into_iter().flatten().reduce(f64::min)
    }

    /// Vence todo lo pendiente sin que cambie nada: cuándo se releyó.
    fn run(a: &mut ArtReads, mut each: impl FnMut(&mut ArtReads, f64)) -> Vec<f64> {
        let mut at = Vec::new();
        while let Some(t) = a.deadline() {
            assert!(at.len() < 50, "no para nunca");
            if a.due(t).read {
                at.push((t * 10.0).round() / 10.0);
                each(a, t);
            }
        }
        at
    }

    #[test]
    fn a_good_cover_leaves_nothing_running() {
        let mut a = track(None);
        assert!(a.unread());
        good(&mut a, Ask::Refresh, 1, 0.1);
        assert_eq!(next_read(&a), None);
        assert!(!a.wants(Ask::Refresh, 0.2), "otro cambio no la vuelve a leer");
    }

    #[test]
    fn a_failed_read_is_tried_again_and_then_given_up() {
        // Antes: un fallo y la pista se quedaba sin carátula para siempre.
        let mut a = track(None);
        assert!(a.wants(Ask::Event, 0.0));
        a.failed(0.0);
        let at = run(&mut a, |a, t| {
            assert!(a.wants(Ask::Retry, t));
            a.failed(t);
        });
        assert_eq!(at, [0.4, 1.6, 4.6]);
        assert_eq!(a.deadline(), None, "agotada, nada queda en marcha");
    }

    #[test]
    fn a_cover_that_is_ready_later_is_shown() {
        let mut a = track(None);
        assert!(a.wants(Ask::Event, 0.0));
        a.failed(0.0);
        assert!(a.due(0.4).read);
        good(&mut a, Ask::Retry, 1, 0.4);
        assert_eq!(next_read(&a), None);
    }

    #[test]
    fn a_track_without_cover_is_looked_at_a_few_times() {
        let mut a = track(None);
        a.missing(Ask::Event, 0.0);
        let mut said = 0;
        let mut at = Vec::new();
        while let Some(t) = a.deadline() {
            let d = a.due(t);
            said += usize::from(d.none);
            if d.read {
                at.push(t);
                a.missing(Ask::Retry, t);
            }
        }
        assert_eq!((said, at.len()), (1, RETRY_S.len()));
        // Si la da más tarde, se lee, y con sus propios repasos.
        assert!(a.wants(Ask::Event, 60.0));
        a.failed(60.0);
        assert!(a.deadline().is_some());
    }

    #[test]
    fn retries_run_only_while_it_plays() {
        let mut a = track(None);
        assert!(a.wants(Ask::Event, 0.0));
        a.failed(0.0);
        a.playing(false, 0.1);
        a.due(2.0);
        assert_eq!(a.deadline(), None, "en pausa, nada");
        a.failed(2.0);
        assert_eq!(a.deadline(), None);
        for t in 0..20 {
            a.playing(true, 10.0 + f64::from(t));
            a.playing(false, 10.5 + f64::from(t));
        }
        a.playing(true, 40.0);
        assert_eq!(a.deadline(), Some(40.4), "la pausa no gasta repasos");
    }

    #[test]
    fn a_timeout_costs_two_tries() {
        let mut a = track(None);
        assert!(a.wants(Ask::Event, 0.0));
        a.timed_out(0.0);
        let n = run(&mut a, |a, t| {
            assert!(a.wants(Ask::Retry, t));
            a.timed_out(t);
        });
        assert_eq!(n.len(), 1, "cada espera para el hilo dos segundos");
    }

    #[test]
    fn the_last_cover_of_a_chatty_player_always_counts() {
        // Antes: tras tres lecturas ya no se miraba más.
        let mut a = track(None);
        for i in 0..3 {
            good(&mut a, Ask::Event, 1, f64::from(i) * 0.1);
        }
        assert!(!a.wants(Ask::Event, 0.3), "demasiado seguido");
        let t = next_read(&a).expect("se deja para luego");
        assert!(a.due(t).read);
        good(&mut a, Ask::Retry, 2, t);
        assert_eq!((a.shown, next_read(&a)), (Some(2), None));
    }

    #[test]
    fn a_player_that_repeats_itself_is_read_less_and_less() {
        let mut a = track(None);
        let mut reads = 0;
        for i in 0..6000 {
            let now = f64::from(i) * 0.1;
            let due = a.due(now).read;
            if due || a.wants(Ask::Event, now) {
                if due {
                    assert!(a.wants(Ask::Retry, now));
                }
                reads += 1;
                if a.is_new(1, true, now) {
                    a.decoded(1, now);
                }
            }
        }
        assert!(reads <= 20, "{reads} lecturas en diez minutos de avisos");
    }

    #[test]
    fn a_player_that_never_can_be_read_does_not_keep_the_thread_busy() {
        let mut a = track(None);
        let mut reads = 0;
        for i in 0..6000 {
            let now = f64::from(i) * 0.1;
            let ask = if a.due(now).read { Ask::Retry } else { Ask::Event };
            if a.wants(ask, now) {
                reads += 1;
                a.timed_out(now);
            }
        }
        assert!(reads <= 20, "{reads} lecturas en diez minutos de avisos");
    }

    #[test]
    fn the_previous_cover_is_checked_again() {
        // El título nuevo con la carátula de antes, y sin otro aviso.
        let mut a = track(Some(7));
        good(&mut a, Ask::Event, 7, 0.0);
        assert!(a.due(0.4).read);
        good(&mut a, Ask::Retry, 8, 0.4);
        assert_eq!((a.shown, next_read(&a)), (Some(8), None));
        // Dos canciones del mismo disco: se queda, tras unos pocos repasos.
        let mut a = track(Some(7));
        good(&mut a, Ask::Event, 7, 0.0);
        let n = run(&mut a, |a, t| good(a, Ask::Retry, 7, t));
        assert_eq!((n.len(), a.shown), (RETRY_S.len(), Some(7)));
    }

    /// Cuándo se enseña algo, y qué, si no llega nada más.
    fn shows(a: &mut ArtReads) -> Vec<(f64, Option<u64>)> {
        let mut out = Vec::new();
        while let Some(t) = a.deadline() {
            let d = a.due(t);
            assert!(!(d.show && d.none));
            if d.show || d.none {
                out.push(((t * 100.0).round() / 100.0, a.shown));
            }
            if d.read {
                a.wants(Ask::Retry, t);
                a.failed(t);
            }
        }
        out
    }

    #[test]
    fn the_browser_icon_is_never_shown() {
        // El icono del navegador, y enseguida la suya.
        let mut a = track(Some(7));
        good(&mut a, Ask::Refresh, 99, 0.05);
        good(&mut a, Ask::Event, 1, 0.15);
        assert_eq!(shows(&mut a), [(0.65, Some(1))]);
        // Otra más grande de la misma canción ya no espera.
        good(&mut a, Ask::Event, 2, 3.0);
        assert_eq!(shows(&mut a), [(3.0, Some(2))]);
    }

    #[test]
    fn the_last_cover_waits_for_its_own_until_the_cap() {
        let mut a = track(Some(7));
        good(&mut a, Ask::Event, 7, 0.05);
        assert!(!a.due(0.6).show);
        good(&mut a, Ask::Retry, 8, 0.7);
        assert_eq!(shows(&mut a), [(1.2, Some(8))]);
        // Dos canciones del mismo disco: es esa, al llegar al tope.
        let mut a = track(Some(7));
        good(&mut a, Ask::Event, 7, 0.05);
        assert_eq!(shows(&mut a), [(2.0, Some(7))]);
        // Y si la suya llega después, también se asienta.
        good(&mut a, Ask::Retry, 8, 9.0);
        assert_eq!(shows(&mut a), [(9.5, Some(8))]);
    }

    #[test]
    fn covers_that_keep_changing_are_shown_at_the_cap() {
        let mut a = track(None);
        good(&mut a, Ask::Event, 1, 0.9);
        good(&mut a, Ask::Event, 2, 1.3);
        good(&mut a, Ask::Event, 3, 1.7);
        assert_eq!(shows(&mut a), [(2.0, Some(3))]);
    }

    #[test]
    fn a_track_that_never_gets_a_cover_says_so_once() {
        let mut a = track(Some(7));
        a.wants(Ask::Event, 0.0);
        a.failed(0.0);
        assert_eq!(shows(&mut a), [(2.0, None)]);
    }

    #[test]
    fn another_track_drops_what_was_about_to_show() {
        let mut a = track(None);
        good(&mut a, Ask::Event, 1, 0.1);
        a.track("app", "otra", 0.3);
        assert_eq!(shows(&mut a), [(2.3, None)]);
    }

    #[test]
    fn a_track_without_cover_in_between_does_not_hide_an_old_one() {
        let mut a = track(Some(7));
        a.track("app", "otra", 1.0);
        a.playing(true, 1.0);
        good(&mut a, Ask::Event, 7, 1.0);
        assert!(a.deadline().is_some(), "sigue siendo sospechosa");
    }

    #[test]
    fn a_withdrawn_cover_is_dropped_only_if_it_stays_away() {
        let mut a = track(None);
        good(&mut a, Ask::Event, 1, 0.0);
        a.missing(Ask::Event, 10.0);
        good(&mut a, Ask::Event, 1, 10.5);
        assert!(!a.due(20.0).none, "volvió a tiempo");
        a.missing(Ask::Event, 30.0);
        a.missing(Ask::Event, 31.0);
        assert!(!a.due(31.4).none);
        assert!(a.due(31.5).none, "el plazo se arma una vez");
        assert!(a.is_new(1, true, 40.0), "si vuelve más tarde, se enseña otra vez");
    }

    #[test]
    fn half_a_cover_is_replaced_by_the_whole_one() {
        // Un PNG a medias se descodifica: se enseña, pero se repasa.
        let mut a = track(None);
        assert!(a.wants(Ask::Event, 0.0));
        assert!(a.is_new(1, false, 0.0));
        a.decoded(1, 0.0);
        assert!(a.due(0.4).read);
        good(&mut a, Ask::Retry, 2, 0.4);
        assert_eq!((a.shown, next_read(&a)), (Some(2), None));
    }

    #[test]
    fn a_cover_that_cannot_be_decoded_is_not_decoded_twice() {
        let mut a = track(None);
        assert!(a.wants(Ask::Event, 0.0));
        assert!(a.is_new(5, true, 0.0));
        a.undecodable(5, 0.0);
        let mut decodes = 0;
        let mut none = false;
        while let Some(t) = a.deadline() {
            let d = a.due(t);
            none |= d.none;
            if d.read && a.wants(Ask::Retry, t) {
                decodes += u32::from(a.is_new(5, true, t));
            }
        }
        assert_eq!((decodes, none), (0, true));
    }

    #[test]
    fn the_same_song_in_another_app_starts_again() {
        let mut a = track(None);
        good(&mut a, Ask::Event, 1, 0.0);
        a.track("otra", "pista", 1.0);
        assert!(a.unread());
    }

    #[test]
    fn a_stream_is_read_to_the_end() {
        let data: Vec<u8> = (0..200u8).collect();
        // Da menos de lo pedido cada vez; dice su tamaño, o no lo sabe.
        for size in [200u64, 0] {
            let mut left = data.clone();
            let got = read_all::<()>(size, |n| {
                let n = (n as usize).min(7).min(left.len());
                Ok(left.drain(..n).collect())
            });
            assert_eq!(got.as_deref(), Ok(&data[..]), "{size}");
        }
        // Se acaba antes de lo que dijo.
        let mut once = Some(vec![1, 2, 3]);
        assert_eq!(read_all::<()>(10, |_| Ok(once.take().unwrap_or_default())), Ok(vec![1, 2, 3]));
        assert_eq!(read_all::<()>(0, |_| Ok(Vec::new())), Ok(Vec::new()));
        assert_eq!(read_all(5, |_| Err("no")), Err(ReadErr::Os("no")));
    }

    #[test]
    fn a_big_cover_is_asked_for_in_pieces() {
        // De un tirón, el búfer de Windows, el trozo y lo leído eran tres
        // copias de la imagen entera a la vez.
        let mut asked = Vec::new();
        let got = read_all::<()>(MAX_BYTES, |n| {
            asked.push(n);
            Ok(vec![7; n as usize])
        });
        let got = got.unwrap();
        assert_eq!(got.len() as u64, MAX_BYTES);
        assert!(got.capacity() as u64 <= MAX_BYTES, "sin crecer a saltos");
        assert!(asked.iter().all(|n| *n <= 1 << 20), "{asked:?}");
        // El último, solo lo que falta.
        let mut asked = Vec::new();
        let _ = read_all::<()>((1 << 20) + 5, |n| {
            asked.push(n);
            Ok(vec![7; n as usize])
        });
        assert_eq!(asked, [1 << 20, 5]);
    }

    #[test]
    fn an_image_with_too_many_pixels_is_not_a_cover() {
        for (w, h) in [(1, 1), (3000, 3000), (3840, 2160), (4096, 4096)] {
            assert!(!too_many_pixels(w, h), "{w}x{h}");
        }
        for (w, h) in [(4097, 4096), (30_000, 30_000), (u32::MAX, u32::MAX)] {
            assert!(too_many_pixels(w, h), "{w}x{h}");
        }
    }

    #[test]
    fn an_endless_stream_stops() {
        assert_eq!(
            read_all::<()>(MAX_BYTES + 1, |_| panic!("ni se pide")),
            Err(ReadErr::TooLarge(MAX_BYTES + 1))
        );
        assert!(matches!(read_all::<()>(0, |n| Ok(vec![0; n as usize])), Err(ReadErr::TooLarge(_))));
    }

    #[test]
    fn formats_by_their_first_bytes() {
        for (b, name) in [
            (&b"\x89PNG\r\n\x1a\n"[..], "png"),
            (&[0xFF, 0xD8, 0xFF, 0xE0], "jpeg"),
            (b"RIFF\0\0\0\0WEBPVP8L", "webp"),
            (b"RIFF\0\0\0\0WAVE", "unknown"),
            (b"\0\0\0\x18ftypheic", "heif"),
            (b"BM", "bmp"),
            (b"", "unknown"),
        ] {
            assert_eq!(format_name(b), name);
        }
    }
}
