//! De qué canción toca avisar (D615), una sola vez. Cuándo se sabe ya qué suena
//! (su carátula, o que no tiene) lo dice `album_art::ArtReads`: hasta entonces
//! los datos llegan por partes, y no se sabe ni si es un vídeo.

/// Qué hacer con el aviso de canción nueva.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Nothing,
    Announce,
    /// Ya se avisó de ella y ahora se sabe su artista: el aviso, si sigue a la
    /// vista, se corrige sin volver a salir.
    Completes,
}

/// La última canción de la que se avisó, o de la que no hay que avisar.
#[derive(Debug, Default)]
pub struct SongNotice {
    told: Option<(String, String)>,
}

impl SongNotice {
    /// Se oye esta canción. `ready`: suena, y ya se sabe todo de ella.
    pub fn hear(&mut self, title: &str, artist: &str, ready: bool) -> News {
        if let Some((t, told)) = &mut self.told {
            // La misma, aunque a uno de los dos informes le falte el artista.
            if t == title && (told == artist || told.is_empty() || artist.is_empty()) {
                if told.is_empty() && !artist.is_empty() {
                    *told = artist.to_string();
                    return News::Completes;
                }
                return News::Nothing;
            }
        }
        if !ready {
            return News::Nothing;
        }
        self.skip(title, artist);
        News::Announce
    }

    /// De esta no hay que avisar: ya sonaba al arrancar, o el aviso está
    /// apagado.
    pub fn skip(&mut self, title: &str, artist: &str) {
        self.told = Some((title.to_string(), artist.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::News::*;
    use super::*;

    #[test]
    fn a_song_is_announced_once_when_it_is_ready() {
        let mut n = SongNotice::default();
        assert_eq!(n.hear("A", "X", false), Nothing);
        assert_eq!(n.hear("A", "X", true), Announce);
        // Otra carátula, la pausa y la vuelta.
        for ready in [true, false, true] {
            assert_eq!(n.hear("A", "X", ready), Nothing);
        }
        // Volver a ella después de otra sí es una canción nueva.
        assert_eq!(n.hear("B", "X", true), Announce);
        assert_eq!(n.hear("A", "X", true), Announce);
    }

    #[test]
    fn a_song_that_was_skipped_over_is_not_announced() {
        let mut n = SongNotice::default();
        // Un título provisional, y dos canciones seguidas.
        for (title, artist) in [("Pestaña", ""), ("A", "X"), ("B", "X")] {
            assert_eq!(n.hear(title, artist, false), Nothing);
        }
        assert_eq!(n.hear("B", "X", true), Announce);
    }

    #[test]
    fn a_late_artist_completes_the_notice() {
        let mut n = SongNotice::default();
        assert_eq!(n.hear("A", "", true), Announce);
        assert_eq!(n.hear("A", "X", false), Completes);
        // Perderlo un momento no lo repite.
        assert_eq!(n.hear("A", "", true), Nothing);
        assert_eq!(n.hear("A", "X", true), Nothing);
        assert_eq!(n.hear("A", "Y", true), Announce, "otra con el mismo título");
    }

    #[test]
    fn what_already_played_is_not_new() {
        let mut n = SongNotice::default();
        n.skip("A", "");
        assert_eq!(n.hear("A", "X", true), Completes);
        assert_eq!(n.hear("B", "X", true), Announce);
    }
}
