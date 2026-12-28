//! Las acciones de Notchi (plan de Configuración, 6.2 y 8; D177): una sola
//! lista para los gestos, las reglas, la bandeja y las órdenes desde fuera,
//! cada una con un nombre de texto estable (`pomodoro.toggle`, `page=music`)
//! que es el que se escribe en los archivos. Puro: la app ejecuta.

use crate::i18n::Text;
use crate::settings::{PageToggles, PAGE_KEYS};
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::fmt;

/// Algo que Notchi sabe hacer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    Nothing,
    /// Abrir o cerrar el notch.
    Toggle,
    Minimal,
    NextDisplay,
    PlayPause,
    NextTrack,
    PrevTrack,
    VolumeUp,
    VolumeDown,
    NextPage,
    PrevPage,
    /// Empezar o pausar el Pomodoro.
    Pomodoro,
    /// Apuntar un trago de agua.
    Drink,
    /// Abrir el planificador para apuntar una tarea (toma el teclado, D63).
    NewTask,
    /// Pausar los avisos o quitar la pausa (D179).
    PauseAlerts,
    /// Abrir la ventana de Configuración.
    Settings,
    /// Volver al aspecto de antes de que lo cambiaran las reglas (D186).
    LookBack,
    /// Abrir el notch en una página: su índice en [`PAGE_KEYS`].
    Page(u8),
}

/// Las acciones sin valor, con su nombre. El orden es también el del número
/// con que viajan las órdenes de fuera (`command`): solo se añade por el final.
pub(crate) const SIMPLE: [(Action, &str); 17] = [
    (Action::Nothing, "nothing"),
    (Action::Toggle, "notch.toggle"),
    (Action::Minimal, "minimal.toggle"),
    (Action::NextDisplay, "display.next"),
    (Action::PlayPause, "media.play_pause"),
    (Action::NextTrack, "media.next"),
    (Action::PrevTrack, "media.prev"),
    (Action::VolumeUp, "volume.up"),
    (Action::VolumeDown, "volume.down"),
    (Action::NextPage, "page.next"),
    (Action::PrevPage, "page.prev"),
    (Action::Pomodoro, "pomodoro.toggle"),
    (Action::Drink, "water.add"),
    (Action::NewTask, "todo.new"),
    (Action::Settings, "settings.open"),
    (Action::PauseAlerts, "alerts.pause"),
    (Action::LookBack, "look.back"),
];

/// Quién pide una acción.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Un gesto del usuario sobre el notch.
    Gesture,
    /// Una orden desde fuera (`--do`, fase 10), que también lanza el usuario.
    Command,
    /// Una regla (fase 10): ocurre sin que nadie la pida en ese momento.
    Rule,
}

impl Action {
    /// La acción de un nombre (`"pomodoro.toggle"`, `"page=water"`); también
    /// los dos valores de `right_click` de la v9 (`"Minimal"`, `"NextMonitor"`).
    pub fn from_name(s: &str) -> Option<Action> {
        if let Some((a, _)) = SIMPLE.iter().find(|(_, n)| *n == s) {
            return Some(*a);
        }
        if let Some(k) = s.strip_prefix("page=") {
            return PAGE_KEYS.iter().position(|p| *p == k).map(|i| Action::Page(i as u8));
        }
        match s {
            "Minimal" => Some(Action::Minimal),
            "NextMonitor" => Some(Action::NextDisplay),
            _ => None,
        }
    }

    /// Abre una ventana o toma el teclado: solo como acto del usuario, nunca
    /// desde una regla (decisión 14 del plan, D63).
    pub fn user_only(self) -> bool {
        matches!(self, Action::Settings | Action::NewTask)
    }

    pub fn allowed_from(self, from: Source) -> bool {
        from != Source::Rule || !self.user_only()
    }

    /// Mira lo que suena: necesita el servicio de medios.
    pub fn needs_media(self) -> bool {
        matches!(self, Action::PlayPause | Action::NextTrack | Action::PrevTrack)
    }

    /// Cambia el volumen: necesita el servicio de audio.
    pub fn needs_audio(self) -> bool {
        matches!(self, Action::VolumeUp | Action::VolumeDown)
    }
}

/// Lo que hace falta saber para decir si algo pedido desde fuera o por una
/// regla se puede hacer ahora.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// Escondido por una pantalla completa: no se abre (D93).
    pub hidden: bool,
    /// Hay algo que suena o está en pausa.
    pub media: bool,
    /// Se sabe el volumen.
    pub volume: bool,
}

impl Action {
    /// Si haría algo ahora. Sin esto, `--do` diría que se hizo lo que se
    /// perdió por el camino, y una tarea nueva tomaría el teclado con el
    /// notch escondido.
    pub fn possible(self, now: Now) -> bool {
        match self {
            Action::Toggle | Action::NextPage | Action::PrevPage | Action::Page(_) | Action::NewTask => !now.hidden,
            a if a.needs_media() => now.media,
            a if a.needs_audio() => now.volume,
            _ => true,
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Action::Page(i) => write!(f, "page={}", PAGE_KEYS.get(i as usize).copied().unwrap_or(PAGE_KEYS[0])),
            a => f.write_str(SIMPLE.iter().find(|s| s.0 == a).unwrap_or(&SIMPLE[0]).1),
        }
    }
}

impl Serialize for Action {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

/// Lo que se puede elegir para un clic (derecho, central, doble), en el
/// orden de la lista y con lo que dice en ella.
const CLICKS: [(Action, Text); 21] = [
    (Action::Nothing, Text::new("Nothing")),
    (Action::Toggle, Text::new("Open or close the notch")),
    (Action::Minimal, Text::new("Minimal")),
    (Action::NextDisplay, Text::new("Next display")),
    (Action::PlayPause, Text::new("Play or pause")),
    (Action::NextTrack, Text::new("Next song")),
    (Action::PrevTrack, Text::new("Previous song")),
    (Action::Pomodoro, Text::new("Start or pause the Pomodoro")),
    (Action::Drink, Text::new("Drink")),
    (Action::NewTask, Text::new("New task")),
    (Action::PauseAlerts, Text::new("Pause notifications")),
    (Action::Settings, Text::new("Open Settings")),
    (Action::Page(0), Text::new("Open Music and video")),
    (Action::Page(1), Text::new("Open Pomodoro")),
    (Action::Page(2), Text::new("Open Water")),
    (Action::Page(3), Text::new("Open Shelf")),
    (Action::Page(4), Text::new("Open Tasks")),
    (Action::Page(5), Text::new("Open Devices")),
    (Action::Page(6), Text::new("Open Clipboard")),
    (Action::Page(7), Text::new("Open Desktops")),
    (Action::Page(8), Text::new("Open System resources")),
];

/// Las acciones de [`CLICKS`].
pub const CLICK_CHOICES: [Action; CLICKS.len()] = {
    let mut out = [Action::Nothing; CLICKS.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = CLICKS[i].0;
        i += 1;
    }
    out
};

pub fn click_labels() -> Vec<&'static str> {
    CLICKS.iter().map(|(_, t)| t.get()).collect()
}

/// Un clic de un archivo: solo lo que ofrece la lista; si no, `d`.
fn click_from(v: &Value, key: &str, d: Action) -> Action {
    v.get(key)
        .and_then(Value::as_str)
        .and_then(Action::from_name)
        .filter(|a| CLICK_CHOICES.contains(a))
        .unwrap_or(d)
}

names! {
    /// Qué hace la rueda sobre el notch cerrado.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Wheel {
        #[default]
        Nothing = "nothing" => Text::new("Nothing"),
        Volume = "volume" => Text::new("Volume"),
        Page = "page" => Text::new("Change page"),
        Track = "track" => Text::new("Change song"),
    }
}

impl Wheel {
    /// La acción de una muesca hacia arriba (`up`, lejos del usuario) o hacia
    /// abajo: arriba sube el volumen y va a lo anterior, como la rueda de las
    /// páginas.
    pub fn action(self, up: bool) -> Action {
        match (self, up) {
            (Wheel::Nothing, _) => Action::Nothing,
            (Wheel::Volume, true) => Action::VolumeUp,
            (Wheel::Volume, false) => Action::VolumeDown,
            (Wheel::Page, true) => Action::PrevPage,
            (Wheel::Page, false) => Action::NextPage,
            (Wheel::Track, true) => Action::PrevTrack,
            (Wheel::Track, false) => Action::NextTrack,
        }
    }
}

pub fn wheel_labels() -> Vec<&'static str> {
    Wheel::LABELS.iter().map(|t| t.get()).collect()
}

/// `settings.json` > `actions` (v10): la acción de cada gesto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Actions {
    pub right_click: Action,
    pub middle_click: Action,
    /// Sobre el notch cerrado.
    pub double_click: Action,
    /// Sobre el notch cerrado.
    pub wheel: Wheel,
}

impl Default for Actions {
    /// Lo de siempre: el clic derecho, minimalista (D135); lo demás, nada.
    fn default() -> Self {
        Actions {
            right_click: Action::Minimal,
            middle_click: Action::Nothing,
            double_click: Action::Nothing,
            wheel: Wheel::Nothing,
        }
    }
}

impl Actions {
    /// Los gestos de un archivo de la v9: su `right_click` (`"NextMonitor"`
    /// o lo de serie, `"Minimal"`) y lo demás como hoy.
    pub fn migrated(v9_next_monitor: bool) -> Actions {
        Actions {
            right_click: if v9_next_monitor { Action::NextDisplay } else { Action::Minimal },
            ..Actions::default()
        }
    }

    /// Lectura tolerante (D103): lo que falta o no se conoce toma el de serie.
    #[inline(never)]
    pub fn from_value(v: &Value) -> Actions {
        let d = Actions::default();
        Actions {
            right_click: click_from(v, "right_click", d.right_click),
            middle_click: click_from(v, "middle_click", d.middle_click),
            double_click: click_from(v, "double_click", d.double_click),
            wheel: Wheel::read(v.get("wheel")).unwrap_or(d.wheel),
        }
    }

    fn all(&self) -> [Action; 5] {
        [
            self.right_click,
            self.middle_click,
            self.double_click,
            self.wheel.action(true),
            self.wheel.action(false),
        ]
    }

    /// Algún gesto mira lo que suena (pausa, canciones).
    pub fn watches_media(&self) -> bool {
        self.all().iter().any(|a| a.needs_media())
    }

    /// Algún gesto cambia el volumen.
    pub fn uses_volume(&self) -> bool {
        self.all().iter().any(|a| a.needs_audio())
    }

    /// Algún gesto abre el notch (o lo cierra).
    #[cfg(test)]
    fn opens(&self) -> bool {
        self.all().iter().any(|a| matches!(a, Action::Toggle | Action::Page(_)))
    }
}

/// El clic sencillo sobre el notch cerrado lo abre siempre: no es un gesto
/// que se elija, para que ningún reparto deje al usuario fuera (foco 4 del
/// plan). Con "Nunca" de cierre, un clic en una parte del notch sin botones
/// lo cierra.
#[cfg(test)]
pub const CLICK_OPENS: bool = true;
#[cfg(test)]
pub const EMPTY_CLICK_CLOSES_IF_NEVER: bool = true;

/// Si con estos gestos el notch se puede abrir (y desde él, con el engranaje,
/// llegar a Configuración; la bandeja la abre siempre).
#[cfg(test)]
pub fn can_open(hover_opens: bool, a: &Actions) -> bool {
    CLICK_OPENS || hover_opens || a.opens()
}

/// Si el notch abierto se puede cerrar: saliendo con el puntero o, con
/// "Nunca", con un clic sin botón o con "Abrir o cerrar el notch".
#[cfg(test)]
pub fn can_close(close_never: bool, a: &Actions) -> bool {
    !close_never || EMPTY_CLICK_CLOSES_IF_NEVER || a.all().contains(&Action::Toggle)
}

/// Qué página sale al abrir el notch (6.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpenPage {
    /// La última que se vio, como siempre.
    #[default]
    Last,
    /// Música si suena algo, el Pomodoro si corre, Tareas si hay una
    /// atrasada; si no, la última.
    Smart,
    /// Siempre la misma: su índice en [`PAGE_KEYS`].
    Page(u8),
}

impl OpenPage {
    /// En el orden de la lista: La última, Inteligente y cada página.
    pub fn from_index(i: usize) -> OpenPage {
        match i {
            0 => OpenPage::Last,
            1 => OpenPage::Smart,
            n if n - 2 < PAGE_KEYS.len() => OpenPage::Page((n - 2) as u8),
            _ => OpenPage::Last,
        }
    }

    pub fn index(self) -> usize {
        match self {
            OpenPage::Last => 0,
            OpenPage::Smart => 1,
            OpenPage::Page(i) => 2 + i as usize,
        }
    }

    /// `"last"`, `"smart"` o la clave de una página; lo demás, La última.
    pub fn from_value(v: &Value) -> OpenPage {
        match v.as_str() {
            Some("smart") => OpenPage::Smart,
            Some(k) => PAGE_KEYS
                .iter()
                .position(|p| *p == k)
                .map_or(OpenPage::Last, |i| OpenPage::Page(i as u8)),
            None => OpenPage::Last,
        }
    }
}

impl Serialize for OpenPage {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match *self {
            OpenPage::Last => "last",
            OpenPage::Smart => "smart",
            OpenPage::Page(i) => PAGE_KEYS.get(i as usize).copied().unwrap_or("last"),
        })
    }
}

/// La lista de "Página al abrir": La última, Inteligente y las páginas por
/// el nombre de su sección.
pub fn open_page_labels() -> Vec<&'static str> {
    let mut l = vec![crate::t!("The last one"), crate::t!("Smart")];
    l.extend(PAGE_KEYS.iter().map(|k| crate::settings_schema::page_title(k)));
    l
}

const MUSIC: usize = 0;
const POMODORO: usize = 1;
const TODO: usize = 4;

/// Lo que pasa al abrir, para "Inteligente".
#[derive(Clone, Copy, Debug, Default)]
pub struct Happening {
    pub playing: bool,
    pub pomodoro: bool,
    pub overdue: bool,
}

/// La página (índice en [`PAGE_KEYS`]) a la que se va al abrir; `None`, a la
/// última, tal como estaba. Una página apagada no se elige. La elegida vale
/// aunque ya fuera la última: en la de los contadores podía verse otro (D194).
pub fn page_on_open(choice: OpenPage, now: Happening, pages: &PageToggles) -> Option<usize> {
    let on = pages.flags();
    let on = |i: usize| on.get(i).copied().unwrap_or(false);
    match choice {
        OpenPage::Page(i) if on(i as usize) => Some(i as usize),
        OpenPage::Smart => [(now.playing, MUSIC), (now.pomodoro, POMODORO), (now.overdue, TODO)]
            .into_iter()
            .find(|(c, i)| *c && on(*i))
            .map(|(_, i)| i),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_done_now_is_said_and_not_tried() {
        let all = Now {
            hidden: false,
            media: true,
            volume: true,
        };
        let every = || SIMPLE.map(|s| s.0).into_iter().chain((0..PAGE_KEYS.len() as u8).map(Action::Page));
        assert!(every().all(|a| a.possible(all)));
        let not = |now: Now| every().filter(|a| !a.possible(now)).map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(
            not(Now { hidden: true, ..all })[..5],
            ["notch.toggle", "page.next", "page.prev", "todo.new", "page=music"]
        );
        assert_eq!(not(Now { hidden: true, ..all }).len(), 4 + PAGE_KEYS.len());
        assert_eq!(not(Now { media: false, ..all }), ["media.play_pause", "media.next", "media.prev"]);
        assert_eq!(not(Now { volume: false, ..all }), ["volume.up", "volume.down"]);
    }

    #[test]
    fn pause_notifications_is_an_action_anyone_can_ask_for() {
        assert_eq!(Action::from_name("alerts.pause"), Some(Action::PauseAlerts));
        assert_eq!(Action::PauseAlerts.to_string(), "alerts.pause");
        assert!(CLICK_CHOICES.contains(&Action::PauseAlerts));
        assert!(
            Action::PauseAlerts.allowed_from(Source::Rule),
            "una regla puede poner No molestar (6.9)"
        );
        assert!(!Action::PauseAlerts.needs_media() && !Action::PauseAlerts.needs_audio());
    }

    #[test]
    fn names_round_trip() {
        for a in SIMPLE
            .map(|s| s.0)
            .into_iter()
            .chain((0..PAGE_KEYS.len()).map(|i| Action::Page(i as u8)))
        {
            assert_eq!(Action::from_name(&a.to_string()), Some(a), "{a}");
        }
        assert_eq!(Action::Pomodoro.to_string(), "pomodoro.toggle");
        assert_eq!(Action::Page(2).to_string(), "page=water");
        let a = Actions {
            right_click: Action::Page(4),
            middle_click: Action::PlayPause,
            double_click: Action::Settings,
            wheel: Wheel::Track,
        };
        let v = serde_json::to_value(a).unwrap();
        assert_eq!(v["right_click"], "page=todo");
        assert_eq!(v["wheel"], "track");
        assert_eq!(Actions::from_value(&v), a);
        for w in Wheel::ALL {
            assert_eq!(Actions::from_value(&serde_json::json!({ "wheel": w })).wheel, w);
        }
        for o in (0..2 + PAGE_KEYS.len()).map(OpenPage::from_index) {
            assert_eq!(OpenPage::from_value(&serde_json::to_value(o).unwrap()), o);
            assert_eq!(OpenPage::from_index(o.index()), o);
        }
        assert_eq!(CLICK_CHOICES.len(), click_labels().len());
        assert_eq!(open_page_labels().len(), 2 + PAGE_KEYS.len());
        assert_eq!(
            (PAGE_KEYS[MUSIC], PAGE_KEYS[POMODORO], PAGE_KEYS[TODO]),
            ("music", "pomodoro", "todo")
        );
    }

    #[test]
    fn unknown_names_fall_back() {
        assert_eq!(Action::from_name("launch.rockets"), None);
        assert_eq!(Action::from_name("page=apps"), None);
        let v = serde_json::json!({
            "right_click": "nope",
            "middle_click": 7,
            "double_click": "volume.up",
            "wheel": "sideways"
        });
        // Una acción que existe pero no se ofrece para un clic, tampoco.
        assert_eq!(Actions::from_value(&v), Actions::default());
        assert_eq!(Actions::from_value(&serde_json::json!("broken")), Actions::default());
        assert_eq!(OpenPage::from_value(&serde_json::json!("apps")), OpenPage::Last);
        assert_eq!(OpenPage::from_value(&serde_json::json!(3)), OpenPage::Last);
        assert_eq!(OpenPage::from_index(99), OpenPage::Last);
    }

    #[test]
    fn v9_right_click_values_still_read() {
        assert_eq!(Actions::migrated(false), Actions::default());
        assert_eq!(Actions::migrated(true).right_click, Action::NextDisplay);
        let v = serde_json::json!({ "right_click": "NextMonitor" });
        assert_eq!(Actions::from_value(&v).right_click, Action::NextDisplay);
    }

    #[test]
    fn user_only_actions_never_from_rules() {
        for a in CLICK_CHOICES.into_iter().chain(SIMPLE.map(|s| s.0)) {
            assert!(a.allowed_from(Source::Gesture) && a.allowed_from(Source::Command), "{a}");
            assert_eq!(
                a.allowed_from(Source::Rule),
                !matches!(a, Action::Settings | Action::NewTask),
                "{a}"
            );
        }
    }

    #[test]
    fn no_gestures_leave_the_user_out() {
        // Cualquier reparto de los cuatro gestos, con el puntero en "Solo clic"
        // y el cierre en "Nunca": el notch se abre, se cierra y Configuración
        // sigue a mano (foco 4 del plan).
        for r in CLICK_CHOICES {
            for m in CLICK_CHOICES {
                for d in [Action::Nothing, Action::Settings, Action::Toggle] {
                    for w in Wheel::ALL {
                        let a = Actions {
                            right_click: r,
                            middle_click: m,
                            double_click: d,
                            wheel: w,
                        };
                        assert!(can_open(false, &a) && can_close(true, &a), "{a:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn page_on_open_cases() {
        let all = PageToggles::default();
        let busy = Happening {
            playing: true,
            pomodoro: true,
            overdue: true,
        };
        assert_eq!(page_on_open(OpenPage::Last, busy, &all), None);
        // También si ya era la última: la de los contadores vuelve al Agua.
        assert_eq!(page_on_open(OpenPage::Page(2), busy, &all), Some(2));
        assert_eq!(page_on_open(OpenPage::Smart, busy, &all), Some(MUSIC));
        let only_tasks = Happening {
            overdue: true,
            ..Happening::default()
        };
        assert_eq!(page_on_open(OpenPage::Smart, only_tasks, &all), Some(TODO));
        assert_eq!(page_on_open(OpenPage::Smart, Happening::default(), &all), None);
        // Sin la página Música, sonando, pasa a la siguiente regla.
        let mut no_music = all;
        no_music.music = false;
        assert_eq!(page_on_open(OpenPage::Smart, busy, &no_music), Some(POMODORO));
        assert_eq!(page_on_open(OpenPage::Page(0), busy, &no_music), None, "apagada: la última");
        // Dispositivos está apagada de serie.
        assert_eq!(page_on_open(OpenPage::Page(5), busy, &all), None);
    }

    #[test]
    fn wheel_maps_to_actions_and_services() {
        assert_eq!(Wheel::Volume.action(true), Action::VolumeUp);
        assert_eq!(Wheel::Page.action(false), Action::NextPage);
        assert_eq!(Wheel::Nothing.action(true), Action::Nothing);
        let mut a = Actions::default();
        assert!(!a.watches_media() && !a.uses_volume());
        a.wheel = Wheel::Volume;
        assert!(a.uses_volume() && !a.watches_media());
        a.wheel = Wheel::Track;
        assert!(a.watches_media());
        a.wheel = Wheel::Nothing;
        a.middle_click = Action::PlayPause;
        assert!(a.watches_media());
    }
}
