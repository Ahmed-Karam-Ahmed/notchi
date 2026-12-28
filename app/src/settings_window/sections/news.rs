//! Las novedades de la versión (D200, D490), en la ventana de la bienvenida: una
//! pantalla por función, con su muestra en grande colgando del borde de arriba
//! de la tarjeta como el notch del de la pantalla. En la última de cada versión,
//! su consejo, si lo lleva. Las muestras las
//! pinta el código del notch con un estado de ejemplo que se hace al pintar y
//! se suelta al acabar: no hay imágenes en el exe ni nada que quede en
//! memoria. Están quietas, y lo que se pulsa en ellas se descarta.

use super::{Panel, TOP};
use crate::activities::{self, Shown};
use crate::app::{draw_mode, geom_for_mode, paint_body};
use crate::gfx::{TextStyle, Weight};
use crate::island::shoulder_for;
use crate::pages::{desktops, resources, PageKind};
use crate::settings_window::controls::Ctl;
use crate::state::{AppState, HudKind, MediaSession, Mode, PeekKind, View};
use crate::ui::{Input, Ui};
use notchi_core::closed_formats::{Format, SAMPLE_SONG};
use notchi_core::closed_layout::{wanted_width, Piece, Width};
use notchi_core::counter::{Counter, Entry};
use notchi_core::datetime::LocalDateTime;
use notchi_core::geom::{Color, Point, Rect};
use notchi_core::news::{Scene, Screen, Tour};
use notchi_core::pomodoro::{set_by_phase, Pomodoro};
use notchi_core::resources::Kind;
use notchi_core::rusty_look::{resolve, Parts, RustyLook};
use notchi_core::settings::Settings;
use notchi_core::settings_layout::{CARD_GAP, CARD_R, PAD};
use notchi_core::shown_as::Thing;
use notchi_core::store::Store;
use notchi_core::t;
use notchi_core::timeline::Timeline;

/// El alto del notch cerrado, con su esquina (dp).
const CLOSED: (f32, f32) = (30.0, 14.0);
/// El alto de la muestra: el que deje el texto, entre una página que aún se
/// distingue y lo que ocupa a lo ancho de la tarjeta. El mismo en todas las
/// pantallas que quepan, para que el texto no salte al pasar.
const SCENE_H: (f32, f32) = (72.0, 212.0);
/// Lo menos para un notch cerrado, que se distingue con menos alto que una
/// página: la última pantalla lleva además el consejo.
const CLOSED_SCENE_H: f32 = 48.0;
/// Lo más que se agranda lo que se enseña.
const GROWN: f32 = 2.6;
/// Lo que queda bajo la muestra y bajo el texto, y el margen de los lados.
const UNDER_SCENE: f32 = 16.0;
const UNDER_TEXT: f32 = 16.0;
const SIDE: f32 = 16.0;
/// A cada lado de una muestra, para las orejas del notch.
const EARS: f32 = 40.0;
const UNDER_TITLE: f32 = 4.0;
/// El contador del ejemplo.
const COFFEE: u32 = 1;

/// La pantalla por la que va `tour`. `bottom` es el pie de lo que se ve: la
/// muestra ocupa lo que deja el texto, para no tener que bajar.
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &Settings, tour: &Tour, bottom: f32) {
    let Some(screen) = tour.screen() else { return };
    let older = tour.tells_older().then(|| t!("What came in older versions is on GitHub."));
    // Una nota pequeña; puede ocupar varias líneas.
    let small = TextStyle::new(12.0).color(ctl.c().text2).wrap().top();
    let w = p.w - 2.0 * (PAD + SIDE);
    let tip_h = screen.tip.map_or(0.0, |t| ui.c.measure(&t, &small, w).1);
    let mut under = older.map_or(0.0, |t| ui.c.measure(t, &small, p.w - 2.0 * PAD - 4.0).1 + CARD_GAP);
    under += screen.tip.map_or(0.0, |_| tip_h + 12.0);
    card(ui, ctl, p, s, screen, bottom - TOP - PAD - under);
    let x = p.x + PAD + SIDE;
    if let Some(tip) = screen.tip {
        ui.c.text(&tip, Rect::new(x, p.y, w, tip_h + 2.0), &small);
        p.y += tip_h + 12.0;
        p.after_card = false;
    }
    if let Some(older) = older {
        p.note(ui, ctl, older);
    }
}

pub(super) fn version_label(version: &str) -> String {
    notchi_core::tf!("Version {version}", version = version)
}

/// La tarjeta: su muestra, su título y su texto, sin ningún botón (D490).
/// `room`, el alto que hay para ella.
fn card(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &Settings, screen: &Screen, room: f32) {
    let c = ctl.c();
    let item = screen.item;
    let title = TextStyle::new(20.0).weight(Weight::Semibold).color(c.text).wrap().top();
    let text = TextStyle::new(14.0).color(c.text2).wrap().top();
    let text_w = p.w - 2.0 * PAD - 2.0 * SIDE;
    let title_h = ui.c.measure(&item.title, &title, text_w).1;
    let text_h = ui.c.measure(&item.text, &text, text_w).1;
    // Lo que nace apagado dice dónde se enciende: hacerlo es cosa del usuario.
    let off = item
        .off_in(s)
        .map(|at| notchi_core::tf!("Turn it on in Settings > {section}.", section = at.title()));
    let off_h = off.as_ref().map_or(0.0, |t| UNDER_TITLE + ui.c.measure(t, &text, text_w).1);
    let rest = UNDER_SCENE + title_h + UNDER_TITLE + text_h + off_h + UNDER_TEXT;
    let least = match item.scene {
        Some(Scene::Closed([_]) | Scene::LongTitle) => CLOSED_SCENE_H,
        _ => SCENE_H.0,
    };
    let scene_h = item.scene.map_or(0.0, |_| (room - rest).clamp(least, SCENE_H.1).floor());
    let r = p.free_card(ui, ctl, scene_h + rest);
    if let Some(scene) = item.scene {
        // El fondo hace de pantalla.
        let area = Rect { h: scene_h, ..r };
        ui.c.clip(area);
        ui.c.fill_rrect(Rect { h: scene_h + CARD_R, ..r }, CARD_R, c.hover);
        ui.c.unclip();
        draw_scene(ui, scene, area, c.border);
    }
    let (x, y) = (r.x + SIDE, r.y + scene_h + UNDER_SCENE);
    ui.c.text(&item.title, Rect::new(x, y, text_w, title_h + 2.0), &title);
    let under = y + title_h + UNDER_TITLE;
    ui.c.text(&item.text, Rect::new(x, under, text_w, text_h + 2.0), &text);
    if let Some(off) = off {
        let y = under + text_h + UNDER_TITLE;
        ui.c.text(&off, Rect::new(x, y, text_w, off_h - UNDER_TITLE + 2.0), &text);
    }
}

/// La muestra, en `area`: lo alto de la tarjeta hace de borde de la pantalla.
/// Con más de un notch, uno debajo de otro, cada uno colgando de su raya
/// (`line`). Con su entrada y sus zonas propias, que se tiran: ahí no se pulsa
/// nada.
pub(in crate::settings_window) fn draw_scene(ui: &mut Ui, scene: Scene, area: Rect, line: Color) {
    let (mut input, mut hits) = (Input::default(), Vec::new());
    let ui = &mut Ui::new(ui.c, &mut input, &mut hits, ui.now);
    let n = match scene {
        Scene::Closed(all) => all.len(),
        Scene::Formats(all) => all.len(),
        Scene::Levels(all) => all.len(),
        Scene::RustyLook => 2,
        _ => 1,
    };
    for i in 0..n {
        let h = (area.h / n as f32).floor();
        let strip = Rect::new(area.x, area.y + h * i as f32, area.w, h);
        if i > 0 {
            ui.c.fill_rect(Rect { h: 1.0, ..strip }, line);
        }
        // La silueta del notch sube más allá de su borde (en la pantalla, eso
        // queda fuera): aquí se corta en el suyo.
        ui.c.clip(strip);
        match scene {
            Scene::Closed(all) => closed(ui, strip, &all[i], Format::Full),
            Scene::Formats(all) => closed(ui, strip, &FIGURES, all[i]),
            Scene::LongTitle => closed(ui, strip, &[Piece::Nothing, Piece::Song, Piece::Equalizer], Format::Full),
            Scene::RustyLook => {
                let theme: &[u8] = if i == 0 { br#"{"theme":"light"}"# } else { br#"{"theme":"dark"}"# };
                let s = Settings {
                    follow_rusty_skin: true,
                    ..Settings::default()
                };
                let skin = resolve(&s, Parts::default(), None, RustyLook::parse(theme).ok().as_ref()).skin;
                let own = ui.c.wear(skin.look, skin.accents);
                closed(ui, strip, &[Piece::Battery, Piece::Time, Piece::Equalizer], Format::Full);
                ui.c.wear(own.0, own.1);
            }
            Scene::Levels(all) => open(ui, scene, strip, all[i]),
            _ => open(ui, scene, strip, 0),
        }
        ui.c.unclip();
    }
}

/// Un notch de `w`×`h` colgado del borde de arriba de `strip`, tan grande como
/// quepa sin pasar de [`GROWN`] veces su tamaño.
fn hang(ui: &mut Ui, strip: Rect, (w, h): (f32, f32), paint: &mut dyn FnMut(&mut Ui, Rect)) {
    let k = ((strip.w - 2.0 * EARS) / w).min(strip.h / h).min(GROWN);
    let top = Point::new(strip.center().x.round(), strip.y);
    let own = ui.c.save_transform();
    ui.c.scale_about(top, k);
    paint(ui, Rect::new(top.x - w / 2.0, top.y, w, h));
    ui.c.restore_transform(own);
}

/// Una página, un aviso o el HUD (con su nivel en el formato `how`), con datos
/// de ejemplo.
fn open(ui: &mut Ui, scene: Scene, strip: Rect, how: usize) {
    let mut st = sample_state();
    let mode = match scene {
        Scene::Headphones => Mode::Peek(PeekKind::Headphones {
            name: t!("Headphones").into(),
            battery: Some(80),
        }),
        Scene::Levels(_) => {
            st.settings.shown_as.set(Thing::HudLevel, how);
            Mode::Hud(HudKind::Volume { level: 62, muted: false })
        }
        Scene::Page(key) => {
            let Some(page) = PageKind::from_key(key) else { return };
            match page {
                PageKind::Pomodoro => phases(&mut st),
                PageKind::Desktops => desks(&mut st),
                PageKind::Music => song(&mut st),
                PageKind::Resources => {
                    let cpu = |ago: f64| 38.0 + 16.0 * (ago * 0.21).sin() + 9.0 * (ago * 0.83).cos();
                    resources::sample(&mut st, &resources::minute(cpu));
                }
                _ => {}
            }
            Mode::Open(page)
        }
        Scene::Counter => {
            coffee(&mut st);
            Mode::Open(PageKind::Counter(COFFEE))
        }
        _ => return,
    };
    let mut view = View::on(&st, Default::default());
    if let Mode::Open(page) = mode {
        view.page = page;
    }
    let g = geom_for_mode(&mode, &st, &view, false);
    hang(ui, strip, (g.w, g.h), &mut |ui, body| {
        paint_body(ui.c, body, g.r, shoulder_for(g.r));
        draw_mode(ui, &mut st, &mut view, &mode, body);
    });
}

/// Las piezas de la muestra de los formatos.
const FIGURES: [Piece; 3] = [Piece::Resource(Kind::Cpu), Piece::Time, Piece::Resource(Kind::Memory)];

/// Un notch cerrado con estas piezas, escritas en el formato `f`.
fn closed(ui: &mut Ui, strip: Rect, pieces: &[Piece; 3], f: Format) {
    let mut s = Settings::default();
    for p in pieces {
        s.closed.formats.set(*p, f);
    }
    let local = now();
    let mut shown = pieces.map(|p| match p {
        // Lo que la función nueva enseña mejor: un título con emoji.
        Piece::Song => Some(Shown::Text(format!("🌙 {} 🎧✨", SAMPLE_SONG.get()).into())),
        p => activities::sample_shown(p, &s, &local),
    });
    let needs = activities::closed_needs(ui, pieces, &mut shown, &local, &s, Width::default());
    let w = wanted_width(Width::default(), &needs);
    let (h, r) = CLOSED;
    // Con sitio debajo: es una pantalla, no una caja a su medida.
    let strip = Rect { h: strip.h - 8.0, ..strip };
    hang(ui, strip, (w, h), &mut |ui, body| {
        paint_body(ui.c, body, r, shoulder_for(r));
        activities::draw_closed_slots(ui, body, pieces, &shown, &needs, &s, None);
    });
}

/// Hoy por la tarde: la hora de las muestras no cambia mientras se leen.
fn now() -> LocalDateTime {
    LocalDateTime {
        hour: 16,
        minute: 20,
        second: 0,
        ..crate::clock::local_now()
    }
}

/// Un Notchi de serie sin nada dentro.
fn sample_state() -> AppState {
    let mut st = AppState::new(Settings::default(), Store::default());
    st.power.has_battery = true;
    st.power.percent = Some(72);
    st.local = now();
    st
}

/// Una canción a mitad, en pausa: con el ecualizador quieto, como la muestra.
fn song(st: &mut AppState) {
    st.media = Some(MediaSession {
        title: SAMPLE_SONG.get().into(),
        artist: "Notchi".into(),
        timeline: Timeline {
            position_s: 72.0,
            duration_s: 204.0,
            ..Timeline::default()
        },
        can_prev: true,
        can_next: true,
        can_play_pause: true,
        can_seek: true,
        app_id: String::new(),
        app_name: String::new(),
        album: String::new(),
        art: None,
        art_color: None,
        reported_video: false,
        untitled: false,
        video_pending: false,
        cover_pending: false,
        art_known: true,
        track_key: String::new(),
    });
}

/// Tres escritorios con lo que suele haber en cada uno.
fn desks(st: &mut AppState) {
    let list: [(&str, &[&str]); 3] = [
        (t!("Work"), &[t!("Thesis"), t!("Team meeting")]),
        ("", &[t!("Music")]),
        ("", &[t!("Send the invoice")]),
    ];
    desktops::set(st, Some(desktops::sample(0, &list)));
}

/// "Tesis · 3 de 6", a mitad.
fn phases(st: &mut AppState) {
    let mut cfg = st.settings.pomodoro.clone();
    cfg.focus_name = t!("Thesis").into();
    cfg.long_every = 3;
    set_by_phase(&mut cfg, true);
    let mut p = Pomodoro::new(cfg);
    p.at = 2; // la segunda concentración
    p.start(st.wall - 8.0 * 60.0);
    st.pomodoro = p;
}

/// Un contador con su página y unos cuantos apuntados hoy.
fn coffee(st: &mut AppState) {
    st.settings.counters.push(Counter {
        id: COFFEE,
        name: t!("Coffee").into(),
        icon: 1,
        color: "#D9A066".into(),
        goal: 4,
        own_page: true,
        ..Counter::default()
    });
    for hour in [8, 11, 15] {
        let at = LocalDateTime { hour, ..st.local };
        st.store.counts.push(Entry { at, n: 1, of: COFFEE });
    }
}
