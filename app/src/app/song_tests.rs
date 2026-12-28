//! El cambio de canción (D615): la carátula de antes se queda hasta la nueva, y
//! el aviso sale con ella. Las secuencias son las del registro de un navegador
//! real, tal como las deja el servicio de medios (`core::album_art`).

use super::notches::tests::app;
use super::*;
use crate::gfx::ImageData;

/// Lo que llega del reproductor, con la carátula por saber.
fn song(title: &str, artist: &str, playing: bool) -> AppEvent {
    let json = format!(
        r#"{{"media":{{"title":"{title}","artist":"{artist}","app":"Navegador","duration":200,"playing":{playing},"art":"pending"}}}}"#
    );
    sim::parse(&json).expect("la canción")
}

fn art(title: &str, artist: &str, size: Option<(u32, u32)>) -> AppEvent {
    AppEvent::MediaArt {
        track_key: crate::state::MediaSession::make_track_key(title, artist, ""),
        art: size.map(|(w, h)| ImageData::new(w, h, vec![90; (w * h * 4) as usize])),
    }
}

/// Un notch cerrado con el aviso encendido, y al arrancar no sonaba nada.
fn listening() -> (App, Vec<super::tests::Hidden>) {
    let (mut app, w) = app(1);
    app.st.settings.alerts.song = true;
    app.st.settings.alerts.follow_windows = false;
    app.on_event(AppEvent::Media(None));
    (app, w)
}

/// La canción del aviso que se ve.
fn said(app: &App) -> Option<(&str, &str)> {
    match &app.peek {
        Some(PeekKind::Song { title, artist }) => Some((title, artist)),
        _ => None,
    }
}

/// El ancho de la carátula que se ve.
fn cover(app: &App) -> Option<u32> {
    app.st.media.as_ref()?.art.as_ref().map(|a| a.width)
}

const SQUARE: Option<(u32, u32)> = Some((62, 62));
const OTHER: Option<(u32, u32)> = Some((60, 60));
const WIDE: Option<(u32, u32)> = Some((110, 62));

#[test]
fn the_last_cover_stays_until_the_song_is_announced_with_its_own() {
    let (mut app, _w) = listening();
    app.on_event(song("A", "X", true));
    assert_eq!((said(&app), cover(&app)), (None, None), "la primera, nada que enseñar");
    app.on_event(art("A", "X", SQUARE));
    assert_eq!((said(&app), cover(&app)), (Some(("A", "X")), Some(62)));
    app.dismiss_peek();
    // La siguiente: la de antes, y después las dos cosas a la vez.
    app.on_event(song("B", "X", true));
    app.on_event(song("B", "X", true));
    assert_eq!((said(&app), cover(&app)), (None, Some(62)));
    app.on_event(art("A", "X", WIDE));
    assert_eq!((said(&app), cover(&app)), (None, Some(62)), "una tardía de la anterior");
    app.on_event(art("B", "X", OTHER));
    assert_eq!((said(&app), cover(&app)), (Some(("B", "X")), Some(60)));
    app.dismiss_peek();
    // Una que no tiene: sale igual, y la de antes se va.
    app.on_event(song("C", "X", true));
    app.on_event(art("C", "X", None));
    assert_eq!((said(&app), cover(&app)), (Some(("C", "X")), None));
}

#[test]
fn a_song_is_announced_once() {
    let (mut app, _w) = listening();
    // Dos seguidas: solo la segunda.
    app.on_event(song("A", "X", true));
    app.on_event(song("B", "X", true));
    app.on_event(art("B", "X", SQUARE));
    assert_eq!(said(&app), Some(("B", "X")));
    let until = app.peek_until;
    // Otra carátula, la pausa y la vuelta: ni otro aviso ni más tiempo.
    app.on_event(art("B", "X", OTHER));
    app.on_event(song("B", "X", false));
    app.on_event(song("B", "X", true));
    assert_eq!(app.peek_until, until);
    app.dismiss_peek();
    // La sesión se va y vuelve con la misma.
    app.on_event(AppEvent::Media(None));
    app.on_event(song("B", "X", true));
    app.on_event(art("B", "X", SQUARE));
    assert_eq!(said(&app), None);
}

#[test]
fn an_artist_that_comes_late_corrects_the_notice_in_place() {
    let (mut app, _w) = listening();
    app.on_event(song("A", "", true));
    app.on_event(art("A", "", None));
    assert_eq!(said(&app), Some(("A", "")));
    let until = app.peek_until;
    app.on_event(song("A", "X", true));
    assert_eq!((said(&app), app.peek_until), (Some(("A", "X")), until));
}

#[test]
fn a_video_is_not_announced_and_the_song_after_it_is() {
    let (mut app, _w) = listening();
    app.on_event(song("A", "X", true));
    app.on_event(art("A", "X", SQUARE));
    app.dismiss_peek();
    app.on_event(song("V", "Canal", true));
    assert_eq!(cover(&app), Some(62));
    app.on_event(art("V", "Canal", WIDE));
    assert_eq!((said(&app), cover(&app)), (None, Some(110)));
    // La siguiente se enseña como un vídeo hasta su carátula.
    app.on_event(song("B", "X", true));
    assert!(app.st.media.as_ref().is_some_and(|m| m.is_video()) && said(&app).is_none());
    app.on_event(art("B", "X", SQUARE));
    assert_eq!((said(&app), cover(&app)), (Some(("B", "X")), Some(62)));
}

#[test]
fn a_song_in_pause_is_announced_when_it_sounds() {
    let (mut app, _w) = listening();
    app.on_event(song("A", "X", false));
    app.on_event(art("A", "X", SQUARE));
    assert_eq!(said(&app), None);
    let (track_key, mut timeline) = app.st.media.as_ref().map(|m| (m.track_key.clone(), m.timeline)).unwrap();
    timeline.playing = true;
    app.on_event(AppEvent::MediaTimeline { track_key, timeline });
    assert_eq!(said(&app), Some(("A", "X")));
}

#[test]
fn what_already_played_is_not_announced() {
    // Lo que sonaba al arrancar.
    let (mut app, _w) = app(1);
    app.st.settings.alerts.song = true;
    app.st.settings.alerts.follow_windows = false;
    app.on_event(song("A", "X", true));
    app.on_event(art("A", "X", SQUARE));
    // Apagado; y al encenderlo no salta con la que suena.
    app.st.settings.alerts.song = false;
    app.on_event(song("B", "X", true));
    app.st.settings.alerts.song = true;
    app.on_event(art("B", "X", SQUARE));
    assert_eq!(said(&app), None);
}
