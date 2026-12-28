//! La página Música (sección 5.6 del diseño): carátula, título y artista,
//! barra de progreso con salto, anterior / pausa / siguiente, botón de
//! letras y volumen maestro al pasar por el altavoz. Dibuja sobre el cuerpo
//! entero (la cabecera va encima) con la disposición de
//! `core::music_layout`; en modo Letras ocupa la columna izquierda.

use crate::commands::{Command, MediaCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, CursorKind, PillStyle, Ui};
use notchi_core::geom::{palette, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::marquee::Pass;
use notchi_core::mirror::Area;
use notchi_core::music_layout::{
    end_time, fmt_times_as, layout, mute_command, playback_rows, share_bar, skip_target, under_volume, video_layout, volume_command,
    Layout, Skip,
};
use notchi_core::nowplaying::{song_line, video_line_as};
use notchi_core::shown_as::{self, Thing};
use notchi_core::spring::Spring;
use notchi_core::timeline::Timeline;

// Textos de la interfaz; el inglés es la clave del catálogo (D171).
const NOTHING_PLAYING: Text = Text::new("Nothing playing");

/// Tamaño del texto de artista y álbum.
pub const ARTIST_SIZE: f32 = 11.5;
/// Radio de la carátula y escala en pausa.
const ART_RADIUS: f32 = 10.0;
const ART_PAUSED_SCALE: f32 = 0.94;
/// El tamaño de la cifra del volumen, y lo que se separa de su barra.
const VOLUME_SIZE: f32 = 10.0;
const VOLUME_GAP: f32 = 4.0;
/// Grosor de la barra de progreso y del deslizador de volumen.
const BAR_THICK: f32 = 4.0;

/// Estado animado de la página, dentro de `PageUiState`.
#[derive(Clone, Debug)]
pub struct MusicUi {
    /// 0 = altavoz solo, 1 = deslizador de volumen desplegado.
    pub(crate) volume_reveal: Spring,
    /// Escala de la carátula (1 sonando, menor en pausa).
    art_scale: Spring,
    pub last_t: f64,
    /// El título y el artista que se desplazan; `App` la empieza de nuevo al
    /// abrir la página.
    pub titles: Pass,
}

impl Default for MusicUi {
    fn default() -> Self {
        Self {
            volume_reveal: Spring::smooth(0.0),
            art_scale: Spring::smooth(1.0),
            last_t: 0.0,
            titles: Pass::default(),
        }
    }
}

/// Dibuja la página sobre `body` y atiende su entrada. `lyrics_mode`: la
/// columna izquierda del modo Letras.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect, lyrics_mode: bool) {
    let now = ui.now;
    // En modo Letras no hay sitio para la miniatura entera ni para ±10 s.
    let video = !lyrics_mode && st.media.as_ref().is_some_and(|m| m.is_video());
    let mut l = if video { video_layout(body) } else { layout(body, lyrics_mode) };
    let mu = &mut st.ui.music;
    let dt = if mu.last_t == 0.0 {
        0.0
    } else {
        (now - mu.last_t).clamp(0.0, 0.1) as f32
    };
    mu.last_t = now;

    let Some(m) = st.media.as_ref() else {
        mu.art_scale.snap(1.0);
        mu.volume_reveal.snap(0.0);
        draw_nothing(ui, body, lyrics_mode);
        return;
    };

    // --- carátula
    mu.art_scale.set_target(if m.is_playing() { 1.0 } else { ART_PAUSED_SCALE });
    mu.art_scale.step(dt);
    if !mu.art_scale.is_settled() {
        ui.request_anim();
    }
    let art_r = Rect::from_center(l.art.center(), l.art.w * mu.art_scale.value, l.art.h * mu.art_scale.value);
    match &m.art {
        Some(img) => ui.c.image(img, art_r, ART_RADIUS),
        None => {
            ui.c.fill_rrect(art_r, ART_RADIUS, palette::SURFACE);
            // Hasta saberse que no tiene, el hueco vacío (D615).
            if m.art_known {
                ui.c.icon(Icon::Music, Rect::from_center(art_r.center(), 26.0, 26.0), palette::TEXT_DIM);
            }
        }
    }

    // --- textos
    let pass = (st.settings.scroll_titles && !st.calm).then(|| mu.titles.seconds(&m.track_key, now));
    ui.title(&m.title, l.title, &TextStyle::headline().color(palette::TEXT).user(), pass);
    // Sin título, el nombre de la app ya está en la primera línea.
    let app = if m.untitled { "" } else { &m.app_name };
    let how = &st.settings.shown_as;
    let artist_line = if video {
        video_line_as(&m.artist, app, how.get(Thing::VideoLine))
    } else {
        song_line(&m.artist, &m.album, app, how.get(Thing::SongLine))
    };
    let artist = TextStyle::new(ARTIST_SIZE).color(palette::TEXT_DIM).user();
    ui.title(&artist_line, l.artist, &artist, pass);

    // --- ir a lo que suena: la carátula y los textos (D526). Sin tocar nada
    // del dibujo: solo el cursor dice que se puede pulsar.
    if st.settings.song_opens_app {
        let texts = Rect::new(l.title.x, l.title.y, l.title.w, l.artist.bottom() - l.title.y);
        // Las dos zonas, siempre: `|` y no `||`, o el clic en una borraría la otra.
        let mut press = |r| ui.interact(wid("music.card"), r, CursorKind::Hand).clicked;
        if press(l.art) | press(texts) {
            st.cmds.push(Command::ShowMediaWindow);
        }
    }

    // La barra, sus tiempos y los mandos no se reflejan (D217).
    let [buttons, bar_row] = playback_rows(&l);

    // --- barra y tiempos (solo con duración conocida)
    if m.timeline.has_duration() {
        let turned = ui.facing(Area::Playback, bar_row);
        let times = TextStyle::caption().tabular().color(palette::TEXT_DIM);
        let how = st.settings.shown_as.get(Thing::SongTime);
        // Con el sitio del más largo, para que la barra no se mueva al sonar.
        let end_w = if how == 2 {
            let most = end_time(m.timeline.duration_s, m.timeline.duration_s, how);
            ui.c.measure(&most, &times, body.w).0.ceil()
        } else {
            0.0
        };
        share_bar(&mut l, how, end_w);
        let bar = Rect::new(l.bar.x, l.bar.center().y - BAR_THICK / 2.0, l.bar.w, BAR_THICK);
        let fill = m.art_color.unwrap_or(palette::BLUE);
        let scrub = ui.progress_bar(wid("music.bar"), bar, m.timeline.progress_at(now), fill, m.can_seek);
        // Mientras se arrastra, los tiempos siguen al pulgar.
        let shown = match scrub.held {
            Some(f) => Timeline::new(f as f64 * m.timeline.duration_s, m.timeline.duration_s, now, false),
            None => m.timeline,
        };
        let (elapsed, remaining) = fmt_times_as(&shown, now, how);
        ui.c.text(&elapsed, l.elapsed, &times);
        ui.c.text(&remaining, l.remaining, &times.end());
        if let Some(f) = scrub.released {
            st.cmds.push(Command::Media(MediaCmd::Seek(f as f64 * m.timeline.duration_s)));
        }
        if m.is_playing() && scrub.held.is_none() {
            // Solo los frames que mueven la barra o cambian el segundo (O7).
            ui.request_live_fps(notchi_core::music_layout::progress_fps(bar.w, m.timeline.duration_s));
        }
        ui.unturn(turned);
    }

    // --- transporte: píldoras como las del Pomodoro (D132); reproducir es la
    // acción principal, en el color de la carátula.
    let skip = |on: bool| if on { PillStyle::Neutral } else { PillStyle::Disabled };
    // Con un vídeo, "siguiente" (o "anterior", con la página del revés) cede
    // su sitio al deslizador del volumen mientras está desplegado: se
    // desvanece y no se puede pulsar.
    let covered = under_volume(&l, ui.c.mirrored()).filter(|_| video && st.volume.known);
    let reveal = mu.volume_reveal.value.clamp(0.0, 1.0);
    let turned = ui.facing(Area::Playback, buttons);
    for (which, id, r, icon, on, cmd) in [
        (Skip::Prev, "music.prev", l.prev, Icon::Prev, m.can_prev, MediaCmd::Prev),
        (Skip::Next, "music.next", l.next, Icon::Next, m.can_next, MediaCmd::Next),
    ] {
        if covered == Some(which) && reveal > 0.02 {
            let color = if on { palette::TEXT } else { palette::DISABLED };
            ui.c.with_alpha(1.0 - reveal, |c| {
                c.fill_rrect(r, r.h / 2.0, palette::SURFACE);
                c.icon(icon, Rect::from_center(r.center(), 13.0, 13.0), color);
            });
        } else if ui.pill(wid(id), r, "", Some(icon), skip(on)).clicked && on {
            st.cmds.push(Command::Media(cmd));
        }
    }
    let play_icon = if m.is_playing() { Icon::Pause } else { Icon::Play };
    let play_style = if m.can_play_pause {
        PillStyle::Primary(m.art_color.unwrap_or(palette::BLUE))
    } else {
        PillStyle::Disabled
    };
    if ui.pill(wid("music.play"), l.play, "", Some(play_icon), play_style).clicked && m.can_play_pause {
        st.cmds.push(Command::Media(MediaCmd::PlayPause));
    }
    if video {
        let how = st.settings.shown_as.get(Thing::Skip);
        let (step, [back, forward]) = (f64::from(shown_as::skip_s(how)), shown_as::skip_labels(how));
        for (id, r, label, delta) in [("music.back", l.back, &back, -step), ("music.forward", l.forward, &forward, step)] {
            let to = skip_target(&m.timeline, now, delta).filter(|_| m.can_seek);
            if ui.pill(wid(id), r, label, None, skip(to.is_some())).clicked {
                st.cmds.extend(to.map(|s| Command::Media(MediaCmd::Seek(s))));
            }
        }
    }
    ui.unturn(turned);

    // --- ir a la ventana del vídeo
    if video
        && ui
            .pill(wid("music.open"), l.open_btn, "", Some(Icon::Open), PillStyle::Utility)
            .clicked
    {
        st.cmds.push(Command::ShowMediaWindow);
    }

    // --- letras
    let lyrics_style = if st.settings.lyrics_mode {
        PillStyle::UtilityAccent(palette::BLUE)
    } else {
        PillStyle::Utility
    };
    if ui
        .pill(wid("music.lyrics"), l.lyrics_btn, "", Some(Icon::Lyrics), lyrics_style)
        .clicked
    {
        st.cmds.push(Command::ToggleLyricsMode);
    }

    // --- volumen
    if l.volume_btn.w > 0.0 {
        draw_volume(ui, st, &l, dt);
    }
}

/// El altavoz y, al pasar por él, el deslizador de volumen a su izquierda.
fn draw_volume(ui: &mut Ui, st: &mut AppState, l: &Layout, dt: f32) {
    let v = st.volume;
    let mu = &mut st.ui.music;
    let dragging = ui.input.down && ui.input.pressed_id == Some(wid("music.volume.slider"));
    let hovered = dragging || ui.hovered(l.volume_btn) || (mu.volume_reveal.value > 0.5 && ui.hovered(l.volume_slider.inset(-8.0, -10.0)));
    mu.volume_reveal.set_target(if hovered { 1.0 } else { 0.0 });
    mu.volume_reveal.step(dt);
    if !mu.volume_reveal.is_settled() {
        ui.request_anim();
    }
    let reveal = mu.volume_reveal.value.clamp(0.0, 1.0);
    let icon = if v.muted || v.level <= 0.001 {
        Icon::VolumeMute
    } else if v.level < 0.5 {
        Icon::VolumeLow
    } else {
        Icon::Volume
    };
    let style = if v.known { PillStyle::Utility } else { PillStyle::Disabled };
    // Pulsar el altavoz silencia o quita el silencio, como el de Windows.
    if ui.pill(wid("music.volume"), l.volume_btn, "", Some(icon), style).clicked {
        if let Some(muted) = mute_command(v.known, v.muted) {
            st.cmds.push(Command::SetMute(muted));
        }
    }
    if reveal > 0.02 && v.known {
        // Con su cifra (`Thing::PageVolume`), que le quita sitio a la barra.
        let how = st.settings.shown_as.get(Thing::PageVolume);
        let figure = TextStyle::new(VOLUME_SIZE).color(palette::TEXT).tabular().end();
        let figure_w = match how {
            0 => 0.0,
            _ => ui.c.measure(&shown_as::page_volume(100, how), &figure, 100.0).0.ceil() + 1.0,
        };
        let (bar, number) = l.volume_slider.split_right(figure_w);
        let slider = Rect::new(
            bar.x,
            l.volume_slider.center().y - BAR_THICK / 2.0,
            if how == 0 { bar.w } else { bar.w - VOLUME_GAP },
            BAR_THICK,
        );
        let prev_alpha = ui.c.alpha();
        ui.c.set_alpha(prev_alpha * reveal);
        if how > 0 {
            let level = (v.level * 100.0).round() as u8;
            ui.c.text(&shown_as::page_volume(level, how), number, &figure);
        }
        // En silencio el nivel se conserva, atenuado, como en Windows.
        let fill = if v.muted { palette::TEXT_FAINT } else { palette::TEXT };
        let scrub = ui.progress_bar(wid("music.volume.slider"), slider, v.level, fill, true);
        ui.c.set_alpha(prev_alpha);
        if let Some(f) = volume_command(scrub.held.or(scrub.released), v.level) {
            st.cmds.push(Command::SetVolume(f));
        }
    }
}

/// Sin reproductor: el icono y "Nothing playing", centrados en el espacio
/// entre la cabecera y los puntos.
fn draw_nothing(ui: &mut Ui, body: Rect, lyrics_mode: bool) {
    let w = if lyrics_mode {
        notchi_core::music_layout::LYRICS_SPLIT_X
    } else {
        body.w
    };
    let area = Rect::new(body.x, body.y + 36.0, w, 90.0);
    let c = area.center();
    ui.c.icon(
        Icon::Music,
        Rect::from_center(Point::new(c.x, c.y - 14.0), 22.0, 22.0),
        palette::TEXT_FAINT,
    );
    ui.c.text(
        &NOTHING_PLAYING,
        Rect::new(area.x, c.y + 2.0, area.w, 24.0),
        &TextStyle::headline().weight(Weight::Regular).color(palette::TEXT_DIM).center(),
    );
}
