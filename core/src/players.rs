//! Qué reproductor es "lo que suena" cuando hay varios (D530), y lo que el
//! usuario decide de cada uno (D531). Puro: la app dice qué sesiones hay y
//! pone el temporizador de un disparo que se le pide.

use crate::i18n::Text;
use serde::{Deserialize, Serialize};

/// Lo que se quiere de un reproductor. Sin nada dicho, `Auto`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    #[default]
    Auto,
    /// Mientras suene, es el que se ve.
    Preferred,
    /// Para el notch no existe.
    Never,
}

impl Use {
    pub const ALL: [Use; 3] = [Use::Auto, Use::Preferred, Use::Never];

    pub fn label(self) -> &'static str {
        const LABELS: [Text; 3] = [Text::new("Automatic"), Text::new("Preferred"), Text::new("Never")];
        LABELS[self as usize].get()
    }
}

/// Un reproductor: el identificador que da a Windows y su nombre.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Player {
    pub app: String,
    pub name: String,
}

/// Lo que el usuario eligió para un reproductor (`settings.json`, `players`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerRule {
    pub app: String,
    /// Para enseñarlo en Configuración aunque no esté abierto.
    #[serde(default)]
    pub name: String,
    #[serde(rename = "use")]
    pub what: Use,
}

/// Cuántos se guardan, y cuánto mide como mucho cada texto suyo.
pub const RULES_MAX: usize = 32;
const TEXT_MAX: usize = 260;

/// Lo elegido para `app`.
pub fn use_of(rules: &[PlayerRule], app: &str) -> Use {
    rules.iter().find(|r| same_app(&r.app, app)).map_or(Use::Auto, |r| r.what)
}

/// Elige `what` para `p`. Preferido solo hay uno; lo automático no se guarda.
pub fn set_use(rules: &mut Vec<PlayerRule>, p: &Player, what: Use) {
    rules.retain(|r| !same_app(&r.app, &p.app) && !(what == Use::Preferred && r.what == what));
    rules.push(PlayerRule {
        app: p.app.clone(),
        name: p.name.clone(),
        what,
    });
    sanitize(rules);
}

/// Quita lo que no vale de un archivo tocado a mano.
pub fn sanitize(rules: &mut Vec<PlayerRule>) {
    let mut seen: Vec<String> = Vec::new();
    let mut preferred = false;
    rules.retain(|r| {
        let app = r.app.to_lowercase();
        let second = r.what == Use::Preferred && preferred;
        let ok = r.what != Use::Auto && !second && !app.trim().is_empty() && r.app.len() <= TEXT_MAX && !seen.contains(&app);
        if ok {
            preferred |= r.what == Use::Preferred;
            seen.push(app);
        }
        ok && r.name.len() <= TEXT_MAX
    });
    rules.truncate(RULES_MAX);
}

/// Los que se enseñan en Configuración: los vistos desde que arrancó Notchi y
/// los que tienen algo elegido, por nombre.
pub fn listed(seen: &[Player], rules: &[PlayerRule]) -> Vec<Player> {
    let mut all = seen.to_vec();
    for r in rules {
        if !all.iter().any(|p| same_app(&p.app, &r.app)) {
            let name = if r.name.is_empty() { &r.app } else { &r.name };
            all.push(Player {
                app: r.app.clone(),
                name: name.clone(),
            });
        }
    }
    all.sort_by_cached_key(|p| (p.name.to_lowercase(), p.app.to_lowercase()));
    all
}

fn same_app(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Si lo que se informa parece música: con título, artista y duración. Un
/// vídeo suelto de una web ("Home / Twitter") no trae artista, y un directo no
/// trae duración. Solo cuenta para elegir entre varios: lo único que suena se
/// enseña siempre.
pub fn looks_like_music(title: &str, artist: &str, duration_s: f64) -> bool {
    !title.trim().is_empty() && !artist.trim().is_empty() && duration_s > 0.0
}

/// Con dos sonando a la vez, lo que tiene que durar el nuevo para quedarse.
pub const STEADY_S: f64 = 2.0;
/// Lo que tiene que durar algo que no parece música para ocupar el sitio de
/// una canción en pausa.
pub const NOISE_S: f64 = 3.0;
/// Un hueco del que se seguía (entre canciones, o su sesión que se va y
/// vuelve) no cambia nada si es más corto.
pub const GAP_S: f64 = crate::nowplaying::NOTHING_GRACE_S;

/// Lo que se sabe de una sesión para reconocerla en otra lista: su aplicación
/// y, si se ha leído, su título y su artista.
#[derive(Clone, Copy, Debug)]
pub struct Face<'a> {
    pub app: &'a str,
    pub track: Option<(&'a str, &'a str)>,
}

/// Qué sesión de `old` es cada una de `new`. Windows da objetos nuevos para
/// todas en cuanto aparece o se va cualquiera (medido, D530): sin esto, la que
/// se seguía parecería cerrada cada vez.
///
/// Con una sola por aplicación basta la aplicación. Con varias de la misma
/// ([`crowded`]), tiene que coincidir lo que ponen.
pub fn same_sessions(old: &[Face], new: &[Face]) -> Vec<Option<usize>> {
    let mut used = vec![false; old.len()];
    new.iter()
        .map(|n| {
            let alone = !crowded(n.app, old, new);
            let found = (0..old.len()).find(|&i| {
                let o = &old[i];
                !used[i] && o.app == n.app && (alone || (o.track.is_some() && o.track == n.track))
            })?;
            used[found] = true;
            Some(found)
        })
        .collect()
}

/// Si `app` tiene más de una sesión en alguna de las dos listas.
pub fn crowded(app: &str, old: &[Face], new: &[Face]) -> bool {
    [old, new].iter().any(|l| l.iter().filter(|f| f.app == app).count() > 1)
}

/// Una sesión de las que se pueden enseñar (sin las de `Use::Never`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Session<'a> {
    pub id: u64,
    pub app: &'a str,
    pub sounding: bool,
    /// La que Windows da como la actual.
    pub current: bool,
    /// [`looks_like_music`].
    pub music: bool,
    pub preferred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    /// La sesión que se sigue; `None`, ninguna por ahora.
    pub id: Option<u64>,
    /// Cuándo hay que volver a mirar aunque nada cambie.
    pub again_at: Option<f64>,
}

#[derive(Debug)]
struct Followed {
    id: u64,
    app: String,
    music: bool,
    /// Desde cuándo no suena, no parece música o no está.
    quiet: Option<f64>,
    plain: Option<f64>,
    gone: Option<f64>,
}

/// Elige la sesión que se sigue, y recuerda lo justo para no ir y venir.
#[derive(Debug, Default)]
pub struct Chooser {
    followed: Option<Followed>,
    /// Las que suenan: desde cuándo, y desde cuándo son además la actual.
    since: Vec<(u64, f64, Option<f64>)>,
}

impl Chooser {
    /// La que toca en `now` de `all`. Entre las que suenan:
    ///
    /// 1. La preferida, en cuanto suena.
    /// 2. Una que parece música antes que otra que no.
    /// 3. A igualdad, se queda la que se seguía mientras suene, salvo que
    ///    Windows dé otra como actual durante [`STEADY_S`].
    ///
    /// Si la que se seguía calla, pasa enseguida a la que acaba de empezar.
    pub fn pick(&mut self, now: f64, all: &[Session]) -> Pick {
        self.note(now, all);
        let (id, wait) = self.decide(now, all);
        if let Some(s) = id.and_then(|id| all.iter().find(|s| s.id == id)) {
            if self.followed.as_ref().is_none_or(|f| f.id != s.id) {
                self.followed = Some(Followed {
                    id: s.id,
                    app: s.app.to_string(),
                    music: s.music,
                    quiet: (!s.sounding).then_some(now),
                    plain: None,
                    gone: None,
                });
            }
        } else if wait.is_none() {
            self.followed = None;
        }
        Pick { id, again_at: wait }
    }

    /// Apunta desde cuándo suena cada una y cómo está la que se sigue.
    fn note(&mut self, now: f64, all: &[Session]) {
        let was = std::mem::take(&mut self.since);
        for s in all.iter().filter(|s| s.sounding) {
            let (at, current) = was.iter().find(|w| w.0 == s.id).map_or((now, None), |w| (w.1, w.2));
            self.since.push((s.id, at, s.current.then(|| current.unwrap_or(now))));
        }
        let Some(f) = self.followed.as_mut() else { return };
        // Su sesión se fue y volvió: es la misma, con otro número.
        let own = all.iter().find(|s| s.id == f.id);
        let own = own.or_else(|| all.iter().filter(|s| s.app == f.app).max_by_key(|s| s.sounding));
        let Some(s) = own else {
            f.gone.get_or_insert(now);
            return;
        };
        f.id = s.id;
        f.gone = None;
        if s.sounding {
            f.quiet = None;
        } else {
            f.quiet.get_or_insert(now);
        }
        // Al cambiar de canción el artista o la duración faltan un momento.
        if s.music {
            (f.music, f.plain) = (true, None);
        } else if f.music && now - *f.plain.get_or_insert(now) >= GAP_S {
            (f.music, f.plain) = (false, None);
        }
    }

    /// La que toca, y cuándo volver a mirar si está a la espera.
    fn decide(&self, now: f64, all: &[Session]) -> (Option<u64>, Option<f64>) {
        let here = self.followed.as_ref().filter(|f| f.gone.is_none());
        let rival = all
            .iter()
            .filter(|s| s.sounding && here.is_none_or(|f| f.id != s.id))
            .rev()
            .max_by_key(|s| (s.preferred, s.music, s.current));
        let current = all.iter().find(|s| s.current);
        let Some(f) = here else {
            let left = self.followed.as_ref().and_then(|f| f.gone).map(|t| t + GAP_S).filter(|t| *t > now);
            return match (rival, left) {
                (Some(r), None) => (Some(r.id), None),
                (Some(r), _) if r.preferred || r.music => (Some(r.id), None),
                // La que se fue puede volver enseguida.
                (_, Some(at)) => (None, Some(at)),
                (None, None) => {
                    let first = all.iter().find(|s| s.preferred).or(current).or(all.first());
                    (first.map(|s| s.id), None)
                }
            };
        };
        let mine = all.iter().find(|s| s.id == f.id);
        let preferred = mine.is_some_and(|s| s.preferred);
        // Se queda la que hay hasta `at`; entonces, `r`.
        let after = |at: f64, r: &Session| {
            if at <= now {
                (Some(r.id), None)
            } else {
                (Some(f.id), Some(at))
            }
        };
        let stay = (Some(f.id), None);
        let Some(r) = rival else {
            // Nadie suena: la actual de Windows, si no es peor.
            return match current.filter(|c| c.id != f.id && !preferred && (c.music || !f.music)) {
                Some(c) if f.quiet.is_some() => after(f.quiet.unwrap_or(now) + GAP_S, c),
                _ => stay,
            };
        };
        if r.preferred {
            return after(now, r);
        }
        let (at, current_at) = self.since.iter().find(|w| w.0 == r.id).map_or((now, None), |w| (w.1, w.2));
        let Some(quiet) = f.quiet else {
            // Suenan las dos.
            return match (preferred, r.music, f.music, current_at) {
                (true, ..) | (_, false, true, _) => stay,
                (_, true, false, _) => after(now, r),
                (_, true, true, _) if f.plain.is_some() => {
                    let plain = f.plain.unwrap_or(now) + GAP_S;
                    after(current_at.map_or(plain, |c| plain.min(c + STEADY_S)), r)
                }
                (.., Some(c)) => after(c + STEADY_S, r),
                (.., None) => stay,
            };
        };
        let gap = quiet + GAP_S;
        if f.music && !r.music {
            after(gap.max(at + NOISE_S), r)
        } else if at >= quiet - STEADY_S {
            // Acaba de empezar: el usuario se pasó a ella.
            after(now, r)
        } else {
            after(gap, r)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: Session = Session {
        id: 1,
        app: "Spotifast.exe",
        sounding: true,
        current: false,
        music: true,
        preferred: false,
    };
    /// Un vídeo corto de una web: título y nada más.
    const CLIP: Session = Session {
        id: 2,
        app: "308046B0AF4A39CB",
        sounding: true,
        current: true,
        music: false,
        preferred: false,
    };
    /// Otro reproductor con una canción, el que Windows da como actual.
    const OTHER: Session = Session {
        music: true,
        app: "MusicBee.exe",
        ..CLIP
    };

    fn quiet(s: Session) -> Session {
        Session { sounding: false, ..s }
    }

    fn follow(c: &mut Chooser, now: f64, all: &[Session]) -> Option<u64> {
        c.pick(now, all).id
    }

    #[test]
    fn a_web_clip_without_an_artist_is_not_music() {
        assert!(!looks_like_music("Home / Twitter", "", 14.0));
        assert!(!looks_like_music("Una radio", "Un locutor", 0.0));
        assert!(!looks_like_music(" ", "Alguien", 200.0));
        assert!(looks_like_music("Una canción", "Alguien", 200.0));
    }

    /// El registro de la 0.2.0: "Home / Twitter" ganaba a la canción 467 veces.
    #[test]
    fn a_web_clip_never_takes_the_place_of_a_song_that_plays() {
        let mut c = Chooser::default();
        assert_eq!(follow(&mut c, 0.0, &[SONG]), Some(1));
        for i in 0..467 {
            let t = 10.0 + i as f64 * 20.0;
            for (dt, all) in [(0.0, vec![SONG, CLIP]), (15.0, vec![SONG, CLIP]), (16.0, vec![SONG, quiet(CLIP)])] {
                let p = c.pick(t + dt, &all);
                assert_eq!(
                    p,
                    Pick {
                        id: Some(1),
                        again_at: None
                    },
                    "ni gana ni hay que mirar luego"
                );
            }
        }
        // También si el vídeo ya sonaba cuando empezó la canción.
        let mut c = Chooser::default();
        assert_eq!(follow(&mut c, 0.0, &[CLIP]), Some(2), "solo, se enseña");
        assert_eq!(follow(&mut c, 9.0, &[CLIP, SONG]), Some(1));
    }

    /// El otro caso del registro: el reproductor se va y vuelve 94 veces.
    #[test]
    fn a_player_that_comes_and_goes_is_not_let_go() {
        for other in [CLIP, quiet(CLIP), quiet(OTHER)] {
            let mut c = Chooser::default();
            assert_eq!(follow(&mut c, 0.0, &[SONG, other]), Some(1));
            for i in 0..94 {
                let t = 10.0 + i as f64 * 5.0;
                let p = c.pick(t, &[other]);
                let held = Pick {
                    id: None,
                    again_at: Some(t + GAP_S),
                };
                assert_eq!(p, held, "ni la otra ni nada");
                let back = Session { id: 100 + i, ..SONG };
                assert_eq!(follow(&mut c, t + 0.8, &[other, back]), Some(100 + i));
            }
        }
    }

    #[test]
    fn a_player_that_really_closes_gives_way() {
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG, CLIP]);
        assert_eq!(follow(&mut c, 5.0, &[CLIP]), None);
        assert_eq!(follow(&mut c, 5.0 + GAP_S, &[CLIP]), Some(2));
        // A otra canción que suena, sin esperar.
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG]);
        assert_eq!(follow(&mut c, 5.0, &[OTHER]), Some(2));
        // Y sin ninguna más, tampoco se vuelve a mirar para siempre.
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG]);
        assert_eq!(follow(&mut c, 5.0, &[]), None);
        assert_eq!(c.pick(5.0 + GAP_S, &[]), Pick { id: None, again_at: None });
        assert_eq!(c.pick(9.0, &[]), Pick { id: None, again_at: None });
    }

    #[test]
    fn a_gap_between_songs_does_not_show_another_player() {
        let mut c = Chooser::default();
        let muted = Session { current: false, ..OTHER };
        for other in [CLIP, muted] {
            follow(&mut c, 0.0, &[SONG, other]);
            for t in [20.0, 40.0, 60.0] {
                let p = c.pick(t, &[quiet(SONG), other]);
                assert_eq!(p.id, Some(1));
                assert!(p.again_at.is_some_and(|at| at >= t + GAP_S));
                assert_eq!(follow(&mut c, t + 0.6, &[SONG, other]), Some(1));
            }
            assert_eq!(follow(&mut c, 80.0, &[quiet(SONG), other]), Some(1));
            assert_eq!(follow(&mut c, 80.0 + GAP_S, &[quiet(SONG), other]), Some(2), "ya no es un hueco");
            c = Chooser::default();
        }
    }

    #[test]
    fn moving_to_another_player_is_immediate() {
        // Se para uno y se pone el otro.
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG, quiet(OTHER)]);
        follow(&mut c, 30.0, &[quiet(SONG), quiet(OTHER)]);
        assert_eq!(follow(&mut c, 30.2, &[quiet(SONG), OTHER]), Some(2));
        // Se pone el otro y luego se para el primero.
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG]);
        assert_eq!(follow(&mut c, 30.0, &[SONG, OTHER]), Some(1));
        assert_eq!(follow(&mut c, 31.0, &[quiet(SONG), OTHER]), Some(2));
    }

    #[test]
    fn with_two_songs_at_once_the_new_one_has_to_last() {
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG]);
        let p = c.pick(10.0, &[SONG, OTHER]);
        assert_eq!((p.id, p.again_at), (Some(1), Some(10.0 + STEADY_S)));
        assert_eq!(follow(&mut c, 11.0, &[SONG, quiet(OTHER)]), Some(1), "un ruido corto");
        assert_eq!(follow(&mut c, 20.0, &[SONG, OTHER]), Some(1), "la cuenta empieza de nuevo");
        assert_eq!(follow(&mut c, 20.0 + STEADY_S, &[SONG, OTHER]), Some(2));
        assert_eq!(
            c.pick(60.0, &[SONG, OTHER]),
            Pick {
                id: Some(2),
                again_at: None
            }
        );
        // Si Windows no la da como actual, se queda la de antes.
        let mut c = Chooser::default();
        let behind = Session { current: false, ..OTHER };
        follow(&mut c, 0.0, &[SONG]);
        assert_eq!(follow(&mut c, 10.0, &[SONG, behind]), Some(1));
        assert_eq!(follow(&mut c, 90.0, &[SONG, behind]), Some(1));
    }

    #[test]
    fn a_web_clip_over_a_paused_song_has_to_last() {
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG]);
        follow(&mut c, 5.0, &[quiet(SONG)]);
        let p = c.pick(60.0, &[quiet(SONG), CLIP]);
        assert_eq!((p.id, p.again_at), (Some(1), Some(60.0 + NOISE_S)));
        assert_eq!(follow(&mut c, 62.0, &[quiet(SONG), quiet(CLIP)]), Some(1), "se acabó antes");
        assert_eq!(follow(&mut c, 70.0, &[quiet(SONG), CLIP]), Some(1));
        assert_eq!(follow(&mut c, 70.0 + NOISE_S, &[quiet(SONG), CLIP]), Some(2));
        // Pausarlo no lo cambia por la canción: el botón lo reanuda a él.
        assert_eq!(follow(&mut c, 90.0, &[quiet(SONG), quiet(CLIP)]), Some(2));
        assert_eq!(follow(&mut c, 99.0, &[quiet(SONG), quiet(CLIP)]), Some(2));
        // Al volver la canción, enseguida.
        assert_eq!(follow(&mut c, 100.0, &[SONG, quiet(CLIP)]), Some(1));
    }

    #[test]
    fn paused_never_beats_playing() {
        let paused = Session {
            current: true,
            ..quiet(OTHER)
        };
        let mut c = Chooser::default();
        for t in [0.0, 5.0, 50.0] {
            let song = Session { current: false, ..SONG };
            assert_eq!(
                c.pick(t, &[paused, song]),
                Pick {
                    id: Some(1),
                    again_at: None
                }
            );
        }
        // Con las dos en pausa, la actual de Windows si no es peor.
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG]);
        follow(&mut c, 5.0, &[quiet(SONG), paused]);
        assert_eq!(follow(&mut c, 7.0, &[quiet(SONG), paused]), Some(2));
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG]);
        follow(&mut c, 5.0, &[quiet(SONG), quiet(CLIP)]);
        assert_eq!(
            c.pick(9.0, &[quiet(SONG), quiet(CLIP)]),
            Pick {
                id: Some(1),
                again_at: None
            }
        );
    }

    #[test]
    fn a_song_that_loses_its_artist_for_a_moment_is_still_a_song() {
        let bare = Session { music: false, ..SONG };
        let behind = Session { current: false, ..OTHER };
        let mut c = Chooser::default();
        follow(&mut c, 0.0, &[SONG, behind]);
        assert_eq!(follow(&mut c, 30.0, &[bare, behind]), Some(1), "entre dos canciones");
        assert_eq!(follow(&mut c, 30.5, &[SONG, behind]), Some(1));
        let p = c.pick(60.0, &[bare, behind]);
        assert_eq!((p.id, p.again_at), (Some(1), Some(60.0 + GAP_S)));
        assert_eq!(follow(&mut c, 60.0 + GAP_S, &[bare, behind]), Some(2), "ya no lo es");
    }

    #[test]
    fn the_preferred_one_wins_while_it_plays() {
        let fav = Session { preferred: true, ..SONG };
        let mut c = Chooser::default();
        assert_eq!(follow(&mut c, 0.0, &[OTHER]), Some(2));
        assert_eq!(follow(&mut c, 9.0, &[OTHER, quiet(fav)]), Some(2), "en pausa no");
        assert_eq!(follow(&mut c, 10.0, &[OTHER, fav]), Some(1));
        assert_eq!(
            c.pick(60.0, &[OTHER, fav]),
            Pick {
                id: Some(1),
                again_at: None
            }
        );
        // En pausa, la que suena.
        follow(&mut c, 70.0, &[OTHER, quiet(fav)]);
        assert_eq!(follow(&mut c, 70.0 + GAP_S, &[OTHER, quiet(fav)]), Some(2));
        // Al arrancar sin que suene nada, ella.
        let mut c = Chooser::default();
        assert_eq!(follow(&mut c, 0.0, &[quiet(OTHER), quiet(fav)]), Some(1));
    }

    #[test]
    fn the_first_look_is_the_one_of_before() {
        let mut c = Chooser::default();
        assert_eq!(follow(&mut c, 0.0, &[quiet(SONG), quiet(OTHER)]), Some(2), "la actual");
        let mut c = Chooser::default();
        let behind = Session {
            current: false,
            ..quiet(OTHER)
        };
        assert_eq!(follow(&mut c, 0.0, &[quiet(SONG), behind]), Some(1), "la primera");
        assert_eq!(Chooser::default().pick(0.0, &[]), Pick { id: None, again_at: None });
    }

    /// Lo que se pide volver a mirar siempre acaba: nada late en reposo.
    #[test]
    fn waiting_always_ends() {
        let songs = [SONG, quiet(SONG), Session { music: false, ..SONG }];
        let others = [CLIP, quiet(CLIP), OTHER, quiet(OTHER), Session { current: false, ..OTHER }];
        for first in songs {
            for then in songs {
                for other in others {
                    let mut c = Chooser::default();
                    c.pick(0.0, &[first]);
                    let (mut t, mut looks) = (50.0, 0);
                    while let Some(at) = c.pick(t, &[then, other]).again_at {
                        assert!(at > t && at <= t + NOISE_S, "{first:?} {then:?} {other:?}");
                        (t, looks) = (at, looks + 1);
                        assert!(looks < 4, "{first:?} {then:?} {other:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn each_player_has_one_choice_and_only_one_is_preferred() {
        let p = |app: &str, name: &str| Player {
            app: app.into(),
            name: name.into(),
        };
        let mut rules = Vec::new();
        set_use(&mut rules, &p("Spotify.exe", "Spotify"), Use::Preferred);
        set_use(&mut rules, &p("Chrome", "Chrome"), Use::Never);
        assert_eq!(use_of(&rules, "spotify.EXE"), Use::Preferred);
        assert_eq!(use_of(&rules, "Otro"), Use::Auto);
        set_use(&mut rules, &p("MusicBee.exe", "MusicBee"), Use::Preferred);
        assert_eq!(use_of(&rules, "Spotify.exe"), Use::Auto);
        assert_eq!(use_of(&rules, "Chrome"), Use::Never);
        let names = |l: &[Player]| l.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(&listed(&[p("chrome", "Chrome"), p("a", "Zeta")], &rules)),
            ["Chrome", "MusicBee", "Zeta"]
        );
        set_use(&mut rules, &p("Chrome", "Chrome"), Use::Auto);
        set_use(&mut rules, &p("MusicBee.exe", "MusicBee"), Use::Auto);
        assert!(rules.is_empty(), "lo automático no se guarda");
    }

    #[test]
    fn a_file_touched_by_hand_is_cleaned() {
        let r = |app: &str, what: Use| PlayerRule {
            app: app.into(),
            name: String::new(),
            what,
        };
        let mut rules = vec![
            r("a", Use::Never),
            r("A", Use::Preferred),
            r(" ", Use::Never),
            r("b", Use::Preferred),
            r("c", Use::Preferred),
            r("d", Use::Auto),
            r(&"x".repeat(TEXT_MAX + 1), Use::Never),
        ];
        sanitize(&mut rules);
        assert_eq!(rules, [r("a", Use::Never), r("b", Use::Preferred)]);
        rules = (0..100).map(|i| r(&format!("app{i}"), Use::Never)).collect();
        sanitize(&mut rules);
        assert_eq!(rules.len(), RULES_MAX);
        assert_eq!(listed(&[], &rules[..1])[0].name, "app0", "sin nombre, su identificador");
    }

    fn face<'a>(app: &'a str, title: &'a str) -> Face<'a> {
        Face {
            app,
            track: (!title.is_empty()).then_some((title, "x")),
        }
    }

    #[test]
    fn a_session_is_the_same_when_windows_renews_the_list() {
        // Entra un navegador: el reproductor sigue siendo el que era, aunque
        // haya cambiado de canción a la vez.
        let old = [face("music", "Una")];
        assert_eq!(same_sessions(&old, &[face("web", ""), face("music", "Dos")]), [None, Some(0)]);
        assert_eq!(same_sessions(&old, &[face("web", "Una")]), [None]);
        assert_eq!(same_sessions(&[], &old), [None]);
    }

    #[test]
    fn two_sessions_of_one_app_are_told_apart_by_what_they_play() {
        let old = [face("app", "Una")];
        let both = [face("app", "Clip"), face("app", "Una")];
        assert_eq!(same_sessions(&old, &both), [None, Some(0)]);
        // Se va una de las dos.
        assert_eq!(same_sessions(&both, &old), [Some(1)]);
        assert_eq!(same_sessions(&both, &[face("app", "Otra")]), [None]);
        // Sin saber qué ponen no se adivina, y ninguna vale por dos.
        assert_eq!(same_sessions(&[face("app", "")], &[face("app", ""), face("app", "")]), [None, None]);
        assert_eq!(same_sessions(&old, &[face("app", "Una"), face("app", "Una")]), [Some(0), None]);
    }
}
