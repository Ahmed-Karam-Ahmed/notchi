//! Los perfiles hechos (plan de Configuración, decisión 6 y 7.16; D182, D186):
//! Notchi, lo de serie; Ligero, el consumo mínimo; y tres de uso, Solo reloj,
//! Música y Productividad (6.16). Un perfil cambia solo aspecto y consumo;
//! nunca el idioma, las páginas, el agua, el Pomodoro, las tareas ni los datos.

use crate::closed_layout::{ClosedSettings, Piece, Slot, Swap};
use crate::settings::{Settings, Style};
use crate::settings_edit::changed_keys;

names! {
    /// Un perfil hecho, con su nombre en las reglas y en `--do profile=…`. El
    /// orden es también el del número con que viajan las órdenes de fuera
    /// (`command`): solo se añade por el final.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Profile {
        Notchi = "notchi",
        Light = "light",
        /// Solo la hora.
        Clock = "clock",
        Music = "music",
        /// El Pomodoro y las tareas a la vista.
        Productivity = "productivity",
    }
}

impl Profile {
    /// Su nombre en las reglas y en `--do profile=…`.
    pub fn key(self) -> &'static str {
        self.name()
    }

    pub fn title(self) -> &'static str {
        match self {
            Profile::Notchi => "Notchi",
            Profile::Light => crate::t!("Light", ctx = "profile"),
            Profile::Clock => crate::t!("Clock only"),
            Profile::Music => crate::t!("Music"),
            Profile::Productivity => crate::t!("Productivity"),
        }
    }

    /// Lo que hace, en una línea.
    pub fn about(self) -> &'static str {
        match self {
            Profile::Notchi => crate::t!("The default look: style, closed notch and mascot as they come"),
            Profile::Light => {
                crate::t!("The least usage: Classic, no equalizer, mascot, devices or keyboard HUDs")
            }
            Profile::Clock => crate::t!("Just the time on the closed notch, without the mascot"),
            Profile::Music => crate::t!("The song and the equalizer while something plays, and a notice for each song"),
            Profile::Productivity => crate::t!("Today's tasks and the Pomodoro, when there are any, without the mascot"),
        }
    }

    /// Los ajustes con este perfil. El contenido es una propuesta, pendiente
    /// de que el propietario la confirme (D182).
    pub fn apply(self, s: &Settings) -> Settings {
        let mut out = s.clone();
        match self {
            Profile::Notchi => {
                let d = Settings::default();
                out.choose_style(d.style);
                out.follow_rusty_skin = d.follow_rusty_skin;
                // Un estilo de Notchi lo apagó (D481); las demás partes son
                // cosa del usuario.
                out.rusty.material = d.rusty.material;
                out.skin = d.skin;
                out.closed = d.closed;
                out.mascot = d.mascot;
                out.devices.enabled = d.devices.enabled;
                out.huds.caps_lock = d.huds.caps_lock;
                out.huds.language = d.huds.language;
                out.notices.headphones = d.notices.headphones;
                out.alerts.song = d.alerts.song;
            }
            Profile::Light => {
                out.choose_style(Style::Classic);
                out.follow_rusty_skin = false;
                // Ni hilo que mida el PC.
                out.closed = without_media(s.closed).without_resources();
                out.mascot = false;
                out.devices.enabled = false;
                // El gancho de teclado y los vigilantes Bluetooth.
                out.huds.caps_lock = false;
                out.huds.language = false;
                out.notices.headphones = false;
                out.alerts.song = false;
            }
            Profile::Clock => {
                out.closed = three(s.closed, Piece::Nothing, Piece::Nothing);
                out.mascot = false;
                out.alerts.song = false;
            }
            Profile::Music => {
                out.closed = three(s.closed, Piece::Battery, Piece::Equalizer);
                out.closed.cover = true;
                out.closed.while_music = Swap {
                    piece: Piece::Song,
                    slot: Slot::Center,
                };
                out.alerts.song = true;
            }
            Profile::Productivity => {
                out.closed = three(s.closed, Piece::Tasks, Piece::Pomodoro);
                out.mascot = false;
                out.alerts.song = false;
            }
        }
        out
    }

    /// Si los ajustes de ahora son los de este perfil.
    #[inline(never)]
    pub fn in_use(self, s: &Settings) -> bool {
        changed_keys(s, &self.apply(s)).is_empty()
    }
}

/// El notch cerrado con la hora en el centro, estas dos piezas a los lados y
/// sin cambios mientras pasa algo. El ancho se queda.
fn three(c: ClosedSettings, left: Piece, right: Piece) -> ClosedSettings {
    ClosedSettings {
        left,
        center: Piece::Time,
        right,
        cover: false,
        while_pomodoro: Swap::default(),
        while_music: Swap::default(),
        while_video: Swap::default(),
        ..c
    }
}

/// El notch cerrado sin nada que mire lo que suena: ni ecualizador, ni
/// canción, ni carátula, ni miniatura del vídeo.
fn without_media(c: ClosedSettings) -> ClosedSettings {
    let off = |p: Piece| match p {
        Piece::VideoThumb => Piece::Nothing,
        p if p.watches_media() => Piece::Nothing,
        p => p,
    };
    ClosedSettings {
        left: off(c.left),
        center: off(c.center),
        right: off(c.right),
        cover: false,
        while_music: Swap::default(),
        while_video: Swap::default(),
        ..c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closed_layout::{Piece, Slot, Swap};
    use crate::resources::Kind;
    use crate::settings::{needs, Style};

    /// Unos ajustes con mucho encendido y cosas propias del usuario.
    fn busy() -> Settings {
        let mut s = Settings::default();
        s.choose_style(Style::Liquid);
        s.follow_rusty_skin = true;
        s.devices.enabled = true;
        s.alerts.song = true;
        s.closed.left = Piece::Song;
        s.closed.right = Piece::Resource(Kind::Cpu);
        s.closed.while_pomodoro.piece = Piece::Resource(Kind::Memory);
        s.closed.while_music = Swap {
            piece: Piece::Equalizer,
            slot: Slot::Right,
        };
        s.language = "es-ES".into();
        s.language_chosen = true;
        s.pages.water = false;
        s.water.goal_ml = 3000;
        s.pomodoro.focus_min = 50;
        s.scale = 1.3;
        s
    }

    #[test]
    fn light_turns_off_what_spends() {
        let s = Profile::Light.apply(&busy());
        assert_eq!(s.style, Style::Classic);
        assert!(!s.follow_rusty_skin && !s.mascot);
        assert!(!s.closed.watches_media(), "ni ecualizador ni canción");
        assert_eq!(s.closed.while_video.piece, Piece::Nothing);
        assert!(!s.closed.cover, "ni la carátula");
        assert!(!s.closed.measures(), "ni recursos del PC");
        let n = needs(&s);
        assert!(!n.keys && !n.bluetooth && !n.devices, "{n:?}");
        assert!(!s.alerts.song);
        // La hora y la batería no gastan: se quedan.
        assert_eq!(Profile::Light.apply(&Settings::default()).closed.left, Piece::Battery);
        assert_eq!(s.closed.center, Piece::Time);
    }

    #[test]
    fn the_default_profile_goes_back_to_rusty_files_only_as_an_addon() {
        for addon in [true, false] {
            let _addon = crate::addon::scoped(addon);
            let mut s = busy();
            s.follow_rusty_skin = !addon;
            s.rusty.font = false;
            let s = Profile::Notchi.apply(&s);
            assert_eq!(s.follow_rusty_skin, addon);
            assert!(!s.rusty.font, "las partes son cosa del usuario");
        }
    }

    #[test]
    fn the_default_profile_brings_back_the_material_of_rusty_files() {
        // Elegir un estilo de Notchi apaga solo el material (D481): lo de serie
        // es tenerlo, así que el perfil lo devuelve, y hasta entonces no está
        // en uso.
        let _addon = crate::addon::scoped(true);
        let d = Settings::default();
        let mut s = d.clone();
        s.choose_own_style(d.style);
        assert!(!s.follows_rusty_material() && !Profile::Notchi.in_use(&s));
        let back = Profile::Notchi.apply(&s);
        assert!(back.follows_rusty_material() && Profile::Notchi.in_use(&back));
        assert_eq!(back, d);
    }

    #[test]
    fn a_profile_only_touches_its_own_keys() {
        let allowed = [
            "style",
            "follow_rusty_skin",
            "rusty.material",
            "skin.",
            "closed.",
            "mascot",
            "devices.enabled",
            "huds.caps_lock",
            "huds.language",
            "notices.headphones",
            "alerts.song",
        ];
        for p in Profile::ALL {
            let mut before = busy();
            before.rusty.material = false;
            let after = p.apply(&before);
            for k in changed_keys(&before, &after) {
                assert!(
                    allowed.iter().any(|a| k == *a || (a.ends_with('.') && k.starts_with(a))),
                    "{p:?} cambia {k}"
                );
            }
            assert_eq!((after.water.goal_ml, after.pomodoro.focus_min), (3000, 50));
        }
    }

    #[test]
    fn in_use_says_which_one_and_none_after_a_change() {
        let d = Settings::default();
        let all = |s: &Settings| Profile::ALL.into_iter().filter(|p| p.in_use(s)).collect::<Vec<_>>();
        assert_eq!(all(&d), [Profile::Notchi], "uno solo en uso");
        let light = Profile::Light.apply(&d);
        assert!(Profile::Light.in_use(&light) && !Profile::Notchi.in_use(&light));
        // Ida y vuelta: Notchi devuelve lo de serie.
        assert_eq!(Profile::Notchi.apply(&light), d);
        // Lo que no es del perfil no cuenta; lo suyo, sí.
        let mut other = light.clone();
        other.scale = 1.4;
        assert!(Profile::Light.in_use(&other));
        other.mascot = true;
        assert!(!Profile::Light.in_use(&other));
        assert!(Profile::ALL.iter().all(|p| !p.in_use(&busy())));
    }

    #[test]
    fn the_three_of_use_do_what_they_say() {
        let base = busy();
        let clock = Profile::Clock.apply(&base);
        assert_eq!(
            (clock.closed.left, clock.closed.center, clock.closed.right),
            (Piece::Nothing, Piece::Time, Piece::Nothing)
        );
        assert!(!clock.closed.watches_media() && !clock.mascot);
        assert_eq!(clock.style, base.style, "el estilo es del usuario");
        let music = Profile::Music.apply(&Settings::default());
        assert!(music.closed.watches_media() && music.alerts.song);
        let work = Profile::Productivity.apply(&base);
        assert!(work.closed.left == Piece::Tasks && work.closed.right == Piece::Pomodoro && !work.closed.watches_media());
        for p in Profile::ALL {
            assert!(p.in_use(&p.apply(&base)), "{p:?}");
            assert_eq!(Profile::from_name(p.key()), Some(p));
        }
        assert_eq!(Profile::from_name("Light"), None);
    }

    #[test]
    fn they_have_a_name_and_say_what_they_do() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        assert_eq!(
            Profile::ALL.map(|p| p.title()),
            ["Notchi", "Ligero", "Solo reloj", "Música", "Productividad"]
        );
        assert!(Profile::ALL.iter().all(|p| !p.about().is_empty()));
    }
}
