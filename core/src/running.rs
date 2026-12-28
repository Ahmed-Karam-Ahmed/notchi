//! "Qué está en marcha" (Avanzado, plan de Configuración 6.7; D181): cada
//! servicio encendido ahora y los ajustes que lo encienden. Sale de los
//! ajustes, como `settings::needs`, sin medir nada; un test comprueba que las
//! dos cuentas dicen lo mismo. Lo que piden las reglas encendidas (D186) lleva
//! a su interruptor.

use crate::actions::Action;
use crate::closed_layout::Piece;
use crate::i18n::Text;
use crate::rules::{all_needs, Needs};
use crate::settings::{ServiceNeeds, Settings};

/// Un servicio en marcha y las filas de la tabla que lo encienden ahora (la
/// primera es adonde lleva su botón).
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    pub name: Text,
    pub causes: Vec<&'static str>,
}

/// La fila adonde lleva lo que piden las reglas.
const RULES_ROW: &str = "set.rules";

type Cause = (&'static str, fn(&Settings) -> bool);

fn wheel(s: &Settings, f: fn(Action) -> bool) -> bool {
    f(s.actions.wheel.action(true)) || f(s.actions.wheel.action(false))
}

/// Cada servicio de `ServiceNeeds`: su nombre, si está pedido y sus causas.
#[allow(clippy::type_complexity)]
const SERVICES: &[(Text, fn(&ServiceNeeds) -> bool, &[Cause])] = &[
    (
        Text::new("What's playing (media sessions)"),
        |n| n.media,
        &[
            ("set.page.music", |s| s.pages.music),
            ("set.closed.left", |s| s.closed.left.watches_media()),
            ("set.closed.center", |s| s.closed.center.watches_media()),
            ("set.closed.right", |s| s.closed.right.watches_media()),
            ("set.closed.music", |s| s.closed.while_music.piece != Piece::Nothing),
            ("set.right_click", |s| s.actions.right_click.needs_media()),
            ("set.middle_click", |s| s.actions.middle_click.needs_media()),
            ("set.double_click", |s| s.actions.double_click.needs_media()),
            ("set.wheel", |s| wheel(s, Action::needs_media)),
            ("set.n.song", |s| s.alerts.song),
        ],
    ),
    (
        Text::new("Volume"),
        |n| n.audio,
        &[
            ("set.h.volume", |s| s.huds.volume),
            ("set.page.music", |s| s.pages.music),
            ("set.right_click", |s| s.actions.right_click.needs_audio()),
            ("set.middle_click", |s| s.actions.middle_click.needs_audio()),
            ("set.double_click", |s| s.actions.double_click.needs_audio()),
            ("set.wheel", |s| wheel(s, Action::needs_audio)),
        ],
    ),
    (
        Text::new("Lyrics (LRCLIB)"),
        |n| n.lyrics,
        &[("set.lyrics", |s| s.pages.music && s.lyrics_online)],
    ),
    (
        Text::new("Bluetooth"),
        |n| n.bluetooth,
        &[
            ("set.n.headphones", |s| s.notices.headphones),
            ("set.dev.enabled", |s| s.devices.enabled),
        ],
    ),
    (
        Text::new("Internet status"),
        |n| n.network,
        &[("set.n.network", |s| s.notices.network)],
    ),
    (
        Text::new("Screen brightness"),
        |n| n.brightness,
        &[("set.h.brightness", |s| s.huds.brightness)],
    ),
    (
        Text::new("Keyboard (Caps Lock and language)"),
        |n| n.keys,
        &[("set.h.caps", |s| s.huds.caps_lock), ("set.h.language", |s| s.huds.language)],
    ),
    (
        Text::new("Device batteries"),
        |n| n.devices,
        &[("set.dev.enabled", |s| s.devices.enabled)],
    ),
    (
        Text::new("Clipboard"),
        |n| n.clipboard,
        &[("set.page.clipboard", |s| s.pages.clipboard)],
    ),
    (
        Text::new("Follow the Rusty Files skin"),
        |n| n.look,
        &[("set.style.rusty", Settings::follows_rusty)],
    ),
];

/// Lo que está en marcha con estos ajustes (ya con el ahorro con batería si
/// toca, `on_battery`). `glass` dice si el cristal copia la pantalla ahora,
/// que depende también de la skin de Rusty Files y de la pantalla completa;
/// `rules`, lo que piden las reglas que corren.
pub fn running(s: &Settings, on_battery: bool, glass: bool, rules: &Needs) -> Vec<Running> {
    let live = s.live(on_battery);
    let n = all_needs(s, on_battery, rules);
    let by_rules = rules.now(s, on_battery);
    let mut out: Vec<Running> = SERVICES
        .iter()
        .filter(|(_, on, _)| on(&n))
        .map(|(name, on, causes)| {
            let mut causes: Vec<&'static str> = causes.iter().filter(|(_, f)| f(&live)).map(|(id, _)| *id).collect();
            if on(&by_rules) {
                causes.push(RULES_ROW);
            }
            Running { name: *name, causes }
        })
        .collect();
    let on = |rows: &[(bool, &'static str)]| -> Vec<&'static str> { rows.iter().filter(|(on, _)| *on).map(|(_, id)| *id).collect() };
    // Lo que no es un servicio de `SERVICES`, con lo que lo hace correr: sin nada, no corre.
    let watcher = [(live.hide_fullscreen, "set.fullscreen"), (rules.fullscreen, RULES_ROW)];
    let others = [
        (Text::new("Full screen watcher"), on(&watcher)),
        // Su hilo solo vive mientras la página se ve (D361).
        (Text::new("Desktops"), on(&[(live.pages.desktops, "set.page.desktops")])),
        // Su hilo solo vive mientras se ve, o si se sigue midiendo (D375).
        (Text::new("System resources"), measuring(&live)),
        (Text::new("Screen copy for the glass"), on(&[(glass, "set.style")])),
    ];
    let others = others.into_iter().filter(|(_, causes)| !causes.is_empty());
    out.extend(others.map(|(name, causes)| Running { name, causes }));
    out
}

/// Las filas que hacen que se midan los recursos del PC: la página y las piezas.
#[inline(never)] // aquí, optimizada para tamaño (D167)
fn measuring(live: &Settings) -> Vec<&'static str> {
    let c = &live.closed;
    let pieces = [
        ("set.closed.left", c.left),
        ("set.closed.center", c.center),
        ("set.closed.right", c.right),
        ("set.closed.pomodoro", c.while_pomodoro.piece),
        ("set.closed.music", c.while_music.piece),
        ("set.closed.video", c.while_video.piece),
    ];
    let page = live.pages.resources.then_some("set.page.resources");
    let of = |(id, p): (&'static str, Piece)| p.resource().map(|_| id);
    page.into_iter().chain(pieces.into_iter().filter_map(of)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::needs;

    #[test]
    fn what_the_rules_ask_for_leads_to_them() {
        let rules = Needs {
            services: ServiceNeeds {
                media: true,
                network: true,
                ..ServiceNeeds::default()
            },
            fullscreen: true,
        };
        let off = variants().remove(1);
        let r = running(&off, false, false, &rules);
        let of = |en: &'static str| r.iter().find(|x| x.name == Text::new(en)).map(|x| x.causes.clone());
        assert_eq!(of("What's playing (media sessions)"), Some(vec![RULES_ROW]));
        assert_eq!(of("Internet status"), Some(vec![RULES_ROW]));
        assert_eq!(of("Bluetooth"), None);
        // Pedido por los dos: el ajuste primero.
        let mut both = off.clone();
        both.pages.music = true;
        both.hide_fullscreen = true;
        let r = running(&both, false, false, &rules);
        assert_eq!(r[0].causes, ["set.page.music", RULES_ROW]);
        assert!(r.iter().any(|x| x.causes == ["set.fullscreen", RULES_ROW]));
        assert!(entry(RULES_ROW).is_some());
    }

    use crate::actions::Wheel;
    use crate::settings::BatterySaver;
    use crate::settings_schema::entry;

    /// Ajustes variados: los de serie, todo apagado y cada cosa por separado.
    fn variants() -> Vec<Settings> {
        let mut off = Settings::default();
        off.pages.music = false;
        off.pages.clipboard = false;
        off.closed.left = Piece::Nothing;
        off.closed.center = Piece::Time;
        off.closed.right = Piece::Nothing;
        off.closed.while_music.piece = Piece::Nothing;
        off.actions.right_click = Action::Nothing;
        off.actions.middle_click = Action::Nothing;
        off.actions.double_click = Action::Nothing;
        off.actions.wheel = Wheel::Nothing;
        off.alerts.song = false;
        off.huds.volume = false;
        off.huds.brightness = false;
        off.huds.caps_lock = false;
        off.huds.language = false;
        off.notices.headphones = false;
        off.notices.network = false;
        off.devices.enabled = false;
        off.lyrics_online = true;
        let mut v = vec![Settings::default(), off.clone()];
        let tweaks: [fn(&mut Settings); 14] = [
            |s| s.pages.music = true,
            |s| s.closed.right = Piece::Equalizer,
            |s| s.closed.left = Piece::Song,
            |s| s.closed.while_music.piece = Piece::Song,
            |s| s.actions.middle_click = Action::PlayPause,
            |s| s.actions.wheel = Wheel::Volume,
            |s| s.alerts.song = true,
            |s| s.huds.volume = true,
            |s| s.huds.brightness = true,
            |s| s.huds.language = true,
            |s| s.notices.headphones = true,
            |s| s.notices.network = true,
            |s| s.devices.enabled = true,
            |s| s.pages.clipboard = true,
        ];
        for t in tweaks {
            let mut s = off.clone();
            t(&mut s);
            v.push(s);
        }
        v
    }

    #[test]
    fn it_agrees_with_needs() {
        for s in variants() {
            let n = needs(&s);
            let r = running(&s, false, false, &Needs::default());
            for (name, on, _) in SERVICES {
                let shown = r.iter().find(|x| x.name == *name);
                assert_eq!(shown.is_some(), on(&n), "{}", name.get());
                if let Some(x) = shown {
                    assert!(!x.causes.is_empty(), "{} sin causa", name.get());
                }
            }
        }
    }

    #[test]
    fn the_watcher_of_rusty_files_shows_only_while_it_is_followed() {
        let name = Text::new("Follow the Rusty Files skin");
        let shown = |s: &Settings| running(s, false, false, &Needs::default()).into_iter().find(|x| x.name == name);
        let s = Settings {
            follow_rusty_skin: true,
            ..Settings::default()
        };
        assert_eq!(shown(&s), None, "suelto");
        let _as = crate::addon::scoped(true);
        assert_eq!(shown(&s).unwrap().causes, ["set.style.rusty"]);
        let mut off = s.clone();
        off.follow_rusty_skin = false;
        assert_eq!(shown(&off), None, "sin seguirlo");
        // Con el material propio se siguen las demás partes, y sin ninguna no.
        let mut some = s;
        some.rusty.material = false;
        assert!(shown(&some).is_some());
        (some.rusty.accent, some.rusty.font, some.rusty.text_size) = (false, false, false);
        assert_eq!(shown(&some), None);
    }

    #[test]
    fn its_causes_are_rows_of_the_table() {
        for (_, _, causes) in SERVICES {
            for (id, _) in *causes {
                assert!(entry(id).is_some(), "{id}");
            }
        }
        for id in ["set.fullscreen", "set.page.desktops", "set.page.resources", "set.style"] {
            assert!(entry(id).is_some(), "{id}");
        }
    }

    #[test]
    fn the_desktops_show_only_with_their_page() {
        let mut s = Settings::default();
        let shown = |s: &Settings| {
            let list = running(s, false, false, &Needs::default());
            list.iter().any(|x| x.causes == ["set.page.desktops"])
        };
        assert!(!shown(&s));
        s.pages.desktops = true;
        assert!(shown(&s));
    }

    #[test]
    fn the_resources_show_only_with_their_page_or_a_piece() {
        use crate::resources::Kind;
        let mut s = Settings::default();
        let causes = |s: &Settings, on_battery| {
            let list = running(s, on_battery, false, &Needs::default());
            let name = Text::new("System resources");
            list.into_iter().find(|x| x.name == name).map(|x| x.causes)
        };
        s.resources.keep_measuring = true;
        assert_eq!(causes(&s, false), None);
        s.pages.resources = true;
        assert_eq!(causes(&s, false).unwrap(), ["set.page.resources"]);
        let piece = Piece::Resource(Kind::Cpu);
        (s.closed.right, s.closed.while_video.piece) = (piece, piece);
        let all = causes(&s, false).unwrap();
        assert_eq!(all, ["set.page.resources", "set.closed.right", "set.closed.video"]);
        assert!(all.iter().all(|id| entry(id).is_some()));
        // Con batería, sin las piezas.
        assert_eq!(causes(&s, true).unwrap(), ["set.page.resources"]);
    }

    #[test]
    fn the_watcher_glass_and_battery_saver_show() {
        let mut s = Settings::default();
        s.hide_fullscreen = true;
        let r = running(&s, false, true, &Needs::default());
        assert!(r.iter().any(|x| x.causes == ["set.fullscreen"]));
        assert!(r.iter().any(|x| x.causes == ["set.style"]));
        s.hide_fullscreen = false;
        assert!(!running(&s, false, false, &Needs::default())
            .iter()
            .any(|x| x.causes == ["set.fullscreen"]));
        // Con batería y el ahorro de dispositivos, su lectura no está en marcha.
        s.devices.enabled = true;
        s.battery_saver = BatterySaver {
            devices: true,
            ..BatterySaver::default()
        };
        let devices = Text::new("Device batteries");
        assert!(running(&s, false, false, &Needs::default()).iter().any(|x| x.name == devices));
        assert!(!running(&s, true, false, &Needs::default()).iter().any(|x| x.name == devices));
    }
}
