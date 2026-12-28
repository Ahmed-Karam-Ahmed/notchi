use super::notches::tests::app;
use super::pointer_tests::settle;
use super::*;
use notchi_core::closed_layout::{CoverPause, Piece};

/// La batería con o sin cargador, sin mirar la de este PC.
fn power(has_battery: bool, ac_online: bool) -> AppEvent {
    AppEvent::Power(crate::state::PowerState {
        percent: Some(64),
        charging: ac_online,
        has_battery,
        ac_online,
    })
}

fn song(title: &str, playing: bool) -> AppEvent {
    let json =
        format!(r#"{{"media":{{"title":"{title}","artist":"B","app":"Prueba","duration":200,"playing":{playing},"art":"square"}}}}"#);
    sim::parse(&json).expect("la canción")
}

/// Un notch cerrado y quieto en un portátil enchufado.
fn closed() -> (App, Vec<super::tests::Hidden>) {
    let (mut app, w) = app(1);
    let style = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
    unsafe { SetWindowLongPtrW(w[0].0, GWL_EXSTYLE, style.0 as isize) };
    // Sin el aviso del cargador, que taparía el notch.
    app.st.settings.notices.charger = false;
    tell(&mut app, power(true, true));
    assert_eq!(app.n.view.closed_seen[0], Piece::Battery);
    (app, w)
}

/// Le llega `ev` y se pinta lo que cambie.
fn tell(app: &mut App, ev: AppEvent) {
    app.on_event(ev);
    settle(app);
}

/// Como si la pausa fuera de hace `s` segundos.
fn paused_ago(app: &mut App, s: f64) {
    app.st.cover_hold = Default::default();
    let at = clock::mono() - s;
    app.st.cover_hold.hear(at - 1.0, Some(("Prueba", true, false)));
    app.st.cover_hold.hear(at, Some(("Prueba", false, false)));
    settle(app);
}

/// Lo que falta para que suene `TIMER_CLOSED`.
fn left(app: &App) -> Option<f64> {
    app.closed_due.map(|d| d - clock::wall())
}

#[test]
fn a_paused_song_keeps_its_cover_and_wakes_once() {
    let (mut app, _w) = closed();
    tell(&mut app, song("A", true));
    assert_eq!(app.n.view.closed_seen[0], Piece::Cover);
    assert!(left(&app).is_none(), "sonando, nada");
    // La pausa que llega con la canción entera.
    tell(&mut app, song("A", false));
    assert_eq!(app.n.view.closed_seen[0], Piece::Cover);
    assert!(left(&app).is_some_and(|s| (580.0..=600.0).contains(&s)), "{:?}", left(&app));
    // Cada frame no lo toca, ni pinta con cada movimiento del ratón.
    let due = app.closed_due;
    settle(&mut app);
    tell(&mut app, song("Otra", false));
    assert_eq!((app.closed_due, app.n.view.closed_seen[0]), (due, Piece::Cover));
    assert!(!app.counts_in_view());
    crate::paint_bench::dump(&app.n.gfx, "cerrado-cancion-en-pausa");
    // Vuelve a sonar.
    tell(&mut app, song("Otra", true));
    assert!(left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Cover);
    // La pausa que llega sola.
    let (track_key, mut timeline) = app.st.media.as_ref().map(|m| (m.track_key.clone(), m.timeline)).unwrap();
    timeline.playing = false;
    tell(&mut app, AppEvent::MediaTimeline { track_key, timeline });
    assert_eq!(app.n.view.closed_seen[0], Piece::Cover);
    assert!(left(&app).is_some());
    // Pasado el plazo, el temporizador pide el frame y no se arma otra vez.
    paused_ago(&mut app, 601.0);
    app.on_timer(TIMER_CLOSED);
    assert!(app.n.clock.is_active());
    settle(&mut app);
    assert!(left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Battery);
    crate::paint_bench::dump(&app.n.gfx, "cerrado-cancion-en-pausa-pasado-el-plazo");
    // Se cierra el reproductor.
    paused_ago(&mut app, 1.0);
    assert_eq!(app.n.view.closed_seen[0], Piece::Cover);
    tell(&mut app, AppEvent::Media(None));
    assert!(!app.st.cover_hold.held() && left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Battery);
}

#[test]
fn the_charger_changes_when_the_battery_comes_back() {
    let (mut app, _w) = closed();
    tell(&mut app, song("A", true));
    tell(&mut app, song("A", false));
    paused_ago(&mut app, 300.0);
    assert_eq!(app.n.view.closed_seen[0], Piece::Cover);
    tell(&mut app, power(true, false));
    assert_eq!(app.n.view.closed_seen[0], Piece::Battery, "ya pasaron los tres");
    tell(&mut app, power(true, true));
    assert_eq!(app.n.view.closed_seen[0], Piece::Battery, "no va y viene");
    assert!(left(&app).is_none());
    // Antes de los tres, solo cambia el plazo.
    paused_ago(&mut app, 60.0);
    tell(&mut app, power(true, false));
    assert!(left(&app).is_some_and(|s| (100.0..=120.0).contains(&s)), "{:?}", left(&app));
}

#[test]
fn nothing_wakes_when_there_is_nothing_to_bring_back() {
    let (mut app, _w) = closed();
    // Lo que ya estaba en pausa no se queda.
    tell(&mut app, song("A", false));
    assert!(left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Battery);
    tell(&mut app, song("A", true));
    tell(&mut app, song("A", false));
    assert!(left(&app).is_some());
    // Con el notch escondido o la sesión bloqueada.
    app.n.fullscreen = true;
    app.schedule_closed_tick();
    assert!(left(&app).is_none());
    app.n.fullscreen = false;
    app.locked = true;
    app.schedule_closed_tick();
    assert!(left(&app).is_none());
    app.locked = false;
    app.schedule_closed_tick();
    assert!(left(&app).is_some());
    // Con «Nunca», y al momento.
    app.st.settings.closed.cover_pause = CoverPause::Never;
    settle(&mut app);
    assert!(left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Cover);
    app.st.settings.closed.cover_pause = CoverPause::AtOnce;
    settle(&mut app);
    assert!(left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Battery);
    // Un PC sin batería, y la izquierda vacía.
    app.st.settings.closed.cover_pause = CoverPause::Ten;
    tell(&mut app, power(false, true));
    paused_ago(&mut app, 5000.0);
    assert!(left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Cover);
    tell(&mut app, power(true, true));
    app.st.settings.closed.left = Piece::Nothing;
    settle(&mut app);
    assert!(left(&app).is_none() && app.n.view.closed_seen[0] == Piece::Cover);
}
