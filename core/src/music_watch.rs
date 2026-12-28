//! Cuándo la música empieza, para o cambia de canción, para las reglas
//! (D186). Puro: la app dice lo que oye y pone el temporizador de un disparo
//! que se le pide. Un vídeo no es música, y hasta que llega la carátula (o el
//! servicio de medios dice que no la hay) no se sabe si lo es.

use crate::rules::Trigger;

/// Lo que se oye ahora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard<'a> {
    /// Ni una canción sonando: nada, en pausa o un vídeo.
    Nothing,
    /// Suena algo que aún puede ser un vídeo.
    Unsure,
    /// Música, con lo que distingue a la canción si tiene título.
    Music(Option<&'a str>),
}

/// Qué hacer con la espera de "La música para": entre dos canciones algunos
/// reproductores dicen un momento que no suena nada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Leave,
    Start,
    Cancel,
}

#[derive(Debug, Default)]
pub struct MusicWatch {
    /// Si suena; `None` hasta saber cómo estaba.
    playing: Option<bool>,
    /// Dejó de sonar y se espera a ver si sigue.
    waiting: bool,
    song: Option<String>,
}

impl MusicWatch {
    /// Lo que se oye cambió. Lo primero que se sabe es cómo estaba, no una
    /// novedad.
    #[inline(never)]
    pub fn hear(&mut self, h: Heard) -> (Vec<Trigger>, Wait) {
        let mut out = Vec::new();
        if h == Heard::Nothing {
            let wait = self.playing == Some(true) && !self.waiting;
            self.waiting |= wait;
            self.playing.get_or_insert(false);
            return (out, if wait { Wait::Start } else { Wait::Leave });
        }
        let wait = if std::mem::take(&mut self.waiting) {
            Wait::Cancel
        } else {
            Wait::Leave
        };
        let Heard::Music(song) = h else { return (out, wait) };
        let was = self.playing.replace(true);
        if was == Some(false) {
            out.push(Trigger::MusicStart);
        }
        if let Some(song) = song.filter(|s| self.song.as_deref() != Some(s)) {
            if self.song.replace(song.to_string()).is_some() && was.is_some() {
                out.push(Trigger::Song);
            }
        }
        (out, wait)
    }

    /// Acabó la espera sin que volviera a sonar.
    #[inline(never)]
    pub fn waited(&mut self) -> Option<Trigger> {
        std::mem::take(&mut self.waiting).then(|| {
            self.playing = Some(false);
            Trigger::MusicStop
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Heard::*;
    use Trigger::{MusicStart, MusicStop, Song};

    /// Lo que se dispara al oír esto, uno detrás de otro.
    fn heard(w: &mut MusicWatch, list: &[Heard]) -> Vec<Trigger> {
        list.iter().flat_map(|h| w.hear(*h).0).collect()
    }

    #[test]
    fn what_was_already_playing_is_not_news() {
        let mut w = MusicWatch::default();
        assert_eq!(heard(&mut w, &[Unsure, Music(Some("a")), Music(Some("a"))]), []);
        assert_eq!(heard(&mut w, &[Unsure, Music(Some("b"))]), [Song]);
    }

    #[test]
    fn the_first_song_after_nothing_starts_the_music() {
        let mut w = MusicWatch::default();
        assert_eq!(heard(&mut w, &[Nothing, Unsure]), [], "aún puede ser un vídeo");
        assert_eq!(heard(&mut w, &[Music(Some("a"))]), [MusicStart]);
        // Una sin título también es música.
        let mut w = MusicWatch::default();
        assert_eq!(heard(&mut w, &[Nothing, Music(None), Music(Some("a"))]), [MusicStart]);
    }

    #[test]
    fn a_video_neither_starts_nor_stops_the_music() {
        let mut w = MusicWatch::default();
        // Llega la miniatura y era un vídeo.
        assert_eq!(heard(&mut w, &[Nothing, Unsure, Nothing, Nothing]), []);
        assert_eq!(w.waited(), None);
        // Ya sonaba al arrancar.
        let mut w = MusicWatch::default();
        assert_eq!(heard(&mut w, &[Unsure, Nothing]), []);
        assert_eq!(w.waited(), None);
    }

    #[test]
    fn a_gap_between_songs_is_not_a_stop() {
        let mut w = MusicWatch::default();
        heard(&mut w, &[Nothing, Music(Some("a"))]);
        assert_eq!(w.hear(Nothing), (vec![], Wait::Start));
        // El reproductor sigue informando en pausa: la espera no se alarga.
        assert_eq!(w.hear(Nothing), (vec![], Wait::Leave));
        assert_eq!(w.hear(Unsure), (vec![], Wait::Cancel));
        assert_eq!(w.hear(Music(Some("b"))), (vec![Song], Wait::Leave));
        assert_eq!(w.waited(), None);
    }

    #[test]
    fn it_stops_once_and_starts_again() {
        let mut w = MusicWatch::default();
        heard(&mut w, &[Nothing, Music(Some("a")), Nothing]);
        assert_eq!((w.waited(), w.waited()), (Some(MusicStop), None));
        assert_eq!(
            heard(&mut w, &[Nothing, Music(Some("a"))]),
            [MusicStart],
            "la misma canción sigue siendo la misma"
        );
        // De una canción a un vídeo: la música para.
        assert_eq!(heard(&mut w, &[Unsure, Nothing]), []);
        assert_eq!(w.waited(), Some(MusicStop));
    }
}
