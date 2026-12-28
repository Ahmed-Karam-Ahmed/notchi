//! Eventos de prueba (D90): con `STABAR_SIMULATE=1` al arrancar, la ventana
//! auxiliar acepta un `WM_COPYDATA` con `dwData == COPYDATA_TAG` y un JSON
//! que se convierte en el mismo `AppEvent` que mandaría el servicio real.
//! Sirve para lo que este PC no puede dar: cargador, auriculares, red,
//! brillo y volver de suspensión. Sin la variable, el mensaje se ignora.

use crate::events::AppEvent;
use crate::gfx::{Image, ImageData};
use crate::state::{MediaSession, PowerState};
use notchi_core::desktops::{Board, Cloak, DesktopId, Place, Reading, Seen};
use notchi_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};
use notchi_core::resources::Photo;
use notchi_core::timeline::Timeline;
use serde_json::Value;

/// "STAB": la etiqueta del `COPYDATASTRUCT` de una simulación.
pub const COPYDATA_TAG: usize = 0x5354_4142;

/// El evento que describe `json`, o `None` si no es ninguno conocido.
pub fn parse(json: &str) -> Option<AppEvent> {
    let v: Value = serde_json::from_str(json).ok()?;
    let byte = |v: &Value| v.as_u64().filter(|n| *n <= 100).map(|n| n as u8);
    if let Some(p) = v.get("power") {
        let charging = p.get("charging")?.as_bool()?;
        return Some(AppEvent::Power(PowerState {
            has_battery: true,
            charging,
            percent: p.get("percent").and_then(byte),
            ac_online: p.get("ac").and_then(Value::as_bool).unwrap_or(charging),
        }));
    }
    if let Some(b) = v.get("bluetooth") {
        return Some(AppEvent::Bluetooth {
            name: b.get("name")?.as_str()?.to_string(),
            connected: b.get("connected").and_then(Value::as_bool).unwrap_or(true),
            battery: b.get("battery").and_then(byte),
            audio: b.get("audio").and_then(Value::as_bool).unwrap_or(true),
        });
    }
    if let Some(d) = v.get("device") {
        return device(d, byte).map(AppEvent::Device);
    }
    if let Some(m) = v.get("media") {
        return if m.is_null() { Some(AppEvent::Media(None)) } else { media(m) };
    }
    if let Some(d) = v.get("device_gone") {
        return Some(AppEvent::DeviceGone {
            id: DeviceId(d.get("id")?.as_str()?.to_string()),
            source: source(d.get("source")?.as_str()?)?,
        });
    }
    if let Some(n) = v.get("network") {
        return Some(AppEvent::Network {
            online: n.get("online")?.as_bool()?,
            wifi: n.get("wifi").and_then(Value::as_str).map(str::to_string),
        });
    }
    if let Some(r) = v.get("resources") {
        return Some(AppEvent::SimResources(Photo::from_value(r)));
    }
    if let Some(b) = v.get("brightness") {
        return byte(b).map(AppEvent::Brightness);
    }
    if v.get("ask_autostart").is_some() {
        return Some(AppEvent::SimAskAutostart);
    }
    if v.get("welcome").is_some() {
        return Some(AppEvent::SimWelcome);
    }
    if let Some(n) = v.get("news") {
        let version = |k: &str| n.get(k).and_then(Value::as_str).map(str::to_string);
        return Some(AppEvent::SimNews {
            from: version("from").unwrap_or_default(),
            to: version("to")?,
        });
    }
    if let Some(d) = v.get("displays") {
        let names = |a: &Vec<Value>| a.iter().map(|n| n.as_str().map(str::to_string)).collect::<Option<Vec<_>>>();
        return match d {
            Value::Null => Some(AppEvent::SimDisplays(None)),
            d => Some(AppEvent::SimDisplays(Some(names(d.as_array()?)?))),
        };
    }
    if let Some(d) = v.get("desktops") {
        return match d {
            Value::Null => Some(AppEvent::SimDesktops(None)),
            d => desktops(d).map(|b| AppEvent::SimDesktops(Some(b.into()))),
        };
    }
    if let Some(patch) = v.get("new_look") {
        return Some(AppEvent::SimNewLook(patch.clone()));
    }
    if v.get("resume").is_some() {
        return Some(AppEvent::Resumed);
    }
    if let Some(s) = v.get("settings") {
        return Some(AppEvent::SimSettings(s.clone()));
    }
    None
}

/// `{"list":["nombre\ntítulo|programa\n-título"],"current","unlisted"}`: un
/// texto por escritorio, con su nombre y una línea por ventana; con `-`,
/// minimizada. Con `unlisted`, como si el registro no estuviera: los escritorios
/// salen de sus ventanas.
fn desktops(d: &Value) -> Option<Board> {
    let list = d["list"].as_array()?;
    let current = d["current"].as_u64().unwrap_or(0) as usize;
    let mut r = Reading::default();
    for (i, desk) in list.iter().enumerate() {
        let id = DesktopId([i as u8 + 1; 16]);
        r.listed.push(id);
        let (name, windows) = desk.as_str()?.split_once('\n').unwrap_or((desk.as_str()?, ""));
        r.names.push((id, name.into()));
        for w in windows.lines() {
            let (title, app) = w.rsplit_once('|').unwrap_or((w, ""));
            let shown = title.strip_prefix('-');
            r.windows.push(Seen {
                hwnd: r.windows.len() as isize + 1,
                app: app.into(),
                title: shown.unwrap_or(title).into(),
                place: Place::On(id),
                here: Some(i == current),
                minimized: shown.is_some(),
                cloak: if i == current { Cloak::No } else { Cloak::Shell },
                ..Seen::default()
            });
        }
    }
    r.current = r.listed.get(current).copied();
    if d["unlisted"] == true {
        (r.listed, r.current) = (Vec::new(), None);
    }
    Some(Board::new(r))
}

/// `{"title","artist","album","app","duration","position","playing","video","art"}`;
/// `art` es `"wide"` (miniatura de vídeo), `"square"` (carátula) o `"pending"`
/// (aún no se sabe).
fn media(m: &Value) -> Option<AppEvent> {
    let text = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let secs = |k: &str| m.get(k).and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
    let on = |k: &str| m.get(k).and_then(Value::as_bool).unwrap_or(false);
    let title = m.get("title")?.as_str()?.to_string();
    let artist = text("artist");
    let art = match m.get("art").and_then(Value::as_str) {
        Some("wide") => Some(test_art(110, 62)),
        Some("square") => Some(test_art(62, 62)),
        _ => None,
    };
    let timeline = Timeline::new(secs("position"), secs("duration"), crate::clock::mono(), on("playing"));
    Some(AppEvent::Media(Some(MediaSession {
        app_id: text("app"),
        app_name: text("app"),
        track_key: MediaSession::make_track_key(&title, &artist, ""),
        title,
        artist,
        album: text("album"),
        art_color: art.as_ref().map(|a| a.accent_color().for_island_accent()),
        art,
        can_prev: true,
        can_next: true,
        can_play_pause: true,
        can_seek: timeline.has_duration(),
        timeline,
        reported_video: on("video"),
        untitled: false,
        video_pending: false,
        // Detrás no viene ningún servicio que lo diga.
        art_known: m.get("art").and_then(Value::as_str) != Some("pending"),
    })))
}

/// Una imagen de prueba: cielo azul arriba y campo verde abajo.
fn test_art(w: u32, h: u32) -> Image {
    let row = |y: u32| if y < h * 3 / 5 { [220, 150, 60, 255] } else { [70, 160, 50, 255] };
    let pixels = (0..h).flat_map(|y| row(y).repeat(w as usize)).collect();
    ImageData::new(w, h, pixels)
}

/// Nombre corto del evento para el log (`sim: {kind}`).
fn source(s: &str) -> Option<Source> {
    Some(match s {
        "vendor" => Source::Vendor,
        "hid" => Source::HidStandard,
        "bluetooth" => Source::Bluetooth,
        "gamepad" => Source::Gamepad,
        _ => return None,
    })
}

/// `{"id","source","name","kind","battery","charging","asleep"}`; un
/// porcentaje de más de 100 no vale.
fn device(d: &Value, byte: impl Fn(&Value) -> Option<u8>) -> Option<DeviceReading> {
    let battery = match d.get("battery") {
        Some(b) => Some(Battery {
            percent: byte(b)?,
            charging: d.get("charging").and_then(Value::as_bool),
        }),
        None => None,
    };
    Some(DeviceReading {
        id: DeviceId(d.get("id")?.as_str()?.to_string()),
        source: source(d.get("source")?.as_str()?)?,
        name: d.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
        kind: serde_json::from_value::<DeviceKind>(d.get("kind")?.clone()).ok()?,
        battery,
        asleep: d.get("asleep").and_then(Value::as_bool).unwrap_or(false),
    })
}

pub fn kind(ev: &AppEvent) -> &'static str {
    match ev {
        AppEvent::Power(_) => "power",
        AppEvent::Bluetooth { .. } => "bluetooth",
        AppEvent::Network { .. } => "network",
        AppEvent::Brightness(_) => "brightness",
        AppEvent::Resumed => "resume",
        AppEvent::SimAskAutostart => "ask_autostart",
        AppEvent::SimWelcome => "welcome",
        AppEvent::SimNews { .. } => "news",
        AppEvent::SimDisplays(_) => "displays",
        AppEvent::SimDesktops(_) => "desktops",
        AppEvent::SimNewLook(_) => "new_look",
        AppEvent::SimSettings(_) => "settings",
        AppEvent::Device(_) => "device",
        AppEvent::Media(_) => "media",
        AppEvent::SimResources(_) => "resources",
        AppEvent::DeviceGone { .. } => "device_gone",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchi_core::devices::{DeviceKind, Source};

    #[test]
    fn sim_parses_each_event() {
        match parse(r#"{"power":{"charging":true,"percent":64}}"#) {
            Some(AppEvent::Power(p)) => assert_eq!(
                p,
                PowerState {
                    has_battery: true,
                    charging: true,
                    percent: Some(64),
                    ac_online: true
                }
            ),
            other => panic!("{other:?}"),
        }
        match parse(r#"{"bluetooth":{"name":"Test Buds","battery":80}}"#) {
            Some(AppEvent::Bluetooth {
                name,
                connected,
                battery,
                audio,
            }) => {
                assert_eq!(name, "Test Buds");
                assert!(connected && audio);
                assert_eq!(battery, Some(80));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            parse(r#"{"network":{"online":false}}"#),
            Some(AppEvent::Network { online: false, wifi: None })
        ));
        match parse(r#"{"network":{"online":true,"wifi":"TestNet"}}"#) {
            Some(AppEvent::Network {
                online: true,
                wifi: Some(w),
            }) => assert_eq!(w, "TestNet"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse(r#"{"brightness":70}"#), Some(AppEvent::Brightness(70))));
        assert!(matches!(parse(r#"{"resume":true}"#), Some(AppEvent::Resumed)));
        assert!(matches!(parse(r#"{"ask_autostart":true}"#), Some(AppEvent::SimAskAutostart)));
        assert!(matches!(parse(r#"{"welcome":true}"#), Some(AppEvent::SimWelcome)));
        assert!(matches!(parse(r#"{"displays":null}"#), Some(AppEvent::SimDisplays(None))));
        assert!(matches!(
            parse(r#"{"displays":["a","b"]}"#),
            Some(AppEvent::SimDisplays(Some(only))) if only == ["a", "b"]
        ));
        assert!(matches!(parse(r#"{"displays":[]}"#), Some(AppEvent::SimDisplays(Some(only))) if only.is_empty()));
        assert!(parse(r#"{"displays":[1]}"#).is_none() && parse(r#"{"displays":3}"#).is_none());
        assert!(matches!(
            parse(r#"{"news":{"from":"0.2.0","to":"0.3.0"}}"#),
            Some(AppEvent::SimNews { from, to }) if from == "0.2.0" && to == "0.3.0"
        ));
        assert!(parse(r#"{"news":{"from":"0.2.0"}}"#).is_none());
        assert!(matches!(parse(r#"{"new_look":{"style":"Smoke"}}"#), Some(AppEvent::SimNewLook(v)) if v["style"] == "Smoke"));
        assert!(matches!(parse(r#"{"desktops":null}"#), Some(AppEvent::SimDesktops(None))));
        assert!(parse(r#"{"desktops":{}}"#).is_none() && parse(r#"{"desktops":{"list":[1]}}"#).is_none());
        assert!(parse(r#"{"nada":1}"#).is_none());
        assert!(parse("no es json").is_none());
    }

    #[test]
    fn sim_parses_the_desktops() {
        use notchi_core::desktops::Label;
        let board = |json: &str| match parse(json) {
            Some(AppEvent::SimDesktops(Some(b))) => b,
            other => panic!("{other:?}"),
        };
        let list = r#""list":["Casa\nCorreo|a.exe\n-Notas",""]"#;
        let b = board(&format!(r#"{{"desktops":{{{list},"current":1}}}}"#));
        assert_eq!((b.desktops.len(), b.current, b.ordered), (2, Some(1), true));
        assert!(b.desktops[0].label == Label::Name("Casa".into()) && b.desktops[1].label == Label::Number(2));
        let [mail, notes] = &b.desktops[0].windows[..] else {
            panic!("{b:?}")
        };
        assert_eq!((mail.title.as_str(), mail.app.as_str(), mail.minimized), ("Correo", "a.exe", false));
        assert!(notes.minimized && b.desktops[1].windows.is_empty());
        // Sin el registro solo queda el que tiene ventanas, y sin nombre.
        let b = board(&format!(r#"{{"desktops":{{{list},"unlisted":true}}}}"#));
        assert_eq!((b.desktops.len(), b.current, b.ordered), (1, Some(0), false));
        assert_eq!(board(r#"{"desktops":{"list":[]}}"#).desktops.len(), 0);
    }

    #[test]
    fn parses_device() {
        let j = r#"{"device":{"id":"ctr:x","source":"vendor","name":"Ratón","kind":"mouse","battery":12,"charging":false}}"#;
        match parse(j) {
            Some(AppEvent::Device(r)) => {
                assert_eq!(r.id.0, "ctr:x");
                assert_eq!(r.source, Source::Vendor);
                assert_eq!(r.kind, DeviceKind::Mouse);
                assert_eq!(r.battery.map(|b| (b.percent, b.charging)), Some((12, Some(false))));
                assert!(!r.asleep);
            }
            other => panic!("{other:?}"),
        }
        let asleep = r#"{"device":{"id":"ctr:x","source":"bluetooth","name":"A","kind":"headset","asleep":true}}"#;
        match parse(asleep) {
            Some(AppEvent::Device(r)) => assert!(r.asleep && r.battery.is_none() && r.source == Source::Bluetooth),
            other => panic!("{other:?}"),
        }
        match parse(r#"{"device_gone":{"id":"ctr:x","source":"hid"}}"#) {
            Some(AppEvent::DeviceGone { id, source }) => assert_eq!((id.0.as_str(), source), ("ctr:x", Source::HidStandard)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rejects_device_over_100() {
        let j = r#"{"device":{"id":"ctr:x","source":"vendor","name":"R","kind":"mouse","battery":150}}"#;
        assert!(parse(j).is_none());
        assert!(parse(r#"{"device":{"id":"ctr:x","source":"nope","name":"R","kind":"mouse","battery":1}}"#).is_none());
    }

    #[test]
    fn sim_parses_media() {
        let j = r#"{"media":{"title":"Un vídeo","artist":"Canal","album":"Lista","app":"Edge","duration":100,"position":60,"art":"wide"}}"#;
        match parse(j) {
            Some(AppEvent::Media(Some(m))) => {
                assert_eq!(
                    (m.title.as_str(), m.artist.as_str(), m.app_name.as_str()),
                    ("Un vídeo", "Canal", "Edge")
                );
                assert_eq!(m.album, "Lista");
                assert_eq!((m.timeline.position_s, m.timeline.duration_s), (60.0, 100.0));
                assert!(m.is_video() && m.can_seek && m.can_next && !m.is_playing());
                assert_eq!(m.art.map(|a| (a.width, a.height)), Some((110, 62)));
                assert_eq!(m.track_key, MediaSession::make_track_key("Un vídeo", "Canal", ""));
            }
            other => panic!("{other:?}"),
        }
        // Un directo: sin duración no se puede saltar.
        match parse(r#"{"media":{"title":"Directo","video":true,"playing":true}}"#) {
            Some(AppEvent::Media(Some(m))) => {
                assert!(m.is_video() && m.is_playing() && !m.can_seek && m.art.is_none());
            }
            other => panic!("{other:?}"),
        }
        match parse(r#"{"media":{"title":"Canción","duration":100,"art":"square"}}"#) {
            Some(AppEvent::Media(Some(m))) => assert!(!m.is_video() && m.art.is_some()),
            other => panic!("{other:?}"),
        }
        let none = parse(r#"{"media":null}"#).unwrap();
        assert!(matches!(none, AppEvent::Media(None)));
        assert_eq!(kind(&none), "media");
        assert!(parse(r#"{"media":{"artist":"sin título"}}"#).is_none());
    }

    #[test]
    fn sim_parses_a_photo_of_the_resources() {
        let e = parse(r#"{"resources":{"cpu":42}}"#).unwrap();
        assert_eq!(kind(&e), "resources");
        assert!(matches!(e, AppEvent::SimResources(p) if p.before.len() == 1));
    }

    #[test]
    fn sim_kind_names_the_event() {
        assert_eq!(kind(&parse(r#"{"brightness":70}"#).unwrap()), "brightness");
        assert_eq!(kind(&AppEvent::Resumed), "resume");
        assert_eq!(
            kind(&parse(r#"{"device_gone":{"id":"a","source":"gamepad"}}"#).unwrap()),
            "device_gone"
        );
    }

    #[test]
    fn sim_parses_settings() {
        match parse(r#"{"settings":{"huds":{"volume":false}}}"#) {
            Some(AppEvent::SimSettings(v)) => assert_eq!(v["huds"]["volume"], serde_json::json!(false)),
            other => panic!("{other:?}"),
        }
    }
}
