//! La bienvenida y el aviso de aspecto nuevo (plan de Configuración, regla 6,
//! 6.17 y decisión 14; D182): cuándo salen, qué pasos hay y qué cambia. Puro:
//! la app mira si Windows está ocupado, enseña los avisos y pinta los pasos
//! con los mismos bloques que las secciones de Configuración.

use crate::addon::STARTUP_ARG;
use crate::i18n::Text;
use crate::settings::Settings;
use crate::settings_edit::{at, changed_keys, copy_keys, json};
use crate::settings_schema::{Block, Special, KEPT};

/// La versión del aspecto de serie. Sube cuando `Settings::default()` cambia
/// de aspecto; a quien venía de antes se le ofrece una vez. 0: el de siempre.
pub const LOOK_VERSION: u32 = 0;

/// La primera versión que trae la bienvenida: a quien viene de una anterior
/// le sale una vez, al cerrar las novedades (D320).
pub const SINCE: &str = "0.3.0";

/// Si Notchi lo abrió el usuario: ni Windows al arrancar, ni con una orden
/// (`--settings`, `--do`), ni en el relevo de otra versión. `--theme` y
/// `--lang` los pone el botón Abrir de Rusty Files, que es un clic suyo.
pub fn by_user(args: &[String], takeover: bool) -> bool {
    let order = |a: &String| {
        let name = a.split('=').next().unwrap_or_default();
        name == STARTUP_ARG || name == "--settings" || name == "--do"
    };
    !takeover && !args.iter().any(order)
}

/// Qué hace la bienvenida al arrancar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    Nothing,
    /// "Bienvenido a Notchi" en el notch, con Configurar.
    Notice,
    /// La ventana, sin tomar el foco.
    Window,
}

/// `first_run`: no había `settings.json`. `busy`: hay algo a pantalla
/// completa o Windows pide no molestar.
pub fn opening(first_run: bool, by_user: bool, busy: bool) -> Opening {
    match (first_run, by_user && !busy) {
        (false, _) => Opening::Nothing,
        (true, true) => Opening::Window,
        (true, false) => Opening::Notice,
    }
}

/// Lo que se apunta al arrancar: una instalación nueva tiene la bienvenida
/// pendiente y nace con el aspecto y las novedades de ahora (D200); con un
/// `settings.json` ya escrito no cambia nada: `welcome_done` dice si se hizo
/// (D320), no si se abre al arrancar, que es cosa de `opening`.
pub fn start(s: &mut Settings, first_run: bool, look: u32) {
    if first_run {
        s.welcome_done = false;
        s.look_offered = look;
        s.news_seen = crate::news::VERSION.to_string();
    }
}

/// Las claves que cambiaría el aspecto nuevo (`new`, los valores de serie):
/// las que el usuario tiene como venían de siempre.
pub fn look_changes(s: &Settings, new: &Settings) -> Vec<&'static str> {
    let old = Settings::legacy();
    let (now, was) = (json(s), json(&old));
    changed_keys(&old, new)
        .into_iter()
        .filter(|k| !KEPT.contains(k) && at(&now, k) == at(&was, k))
        .collect()
}

/// Si hay que ofrecer el aspecto de la versión `look`: es más nuevo que el
/// último ofrecido y cambiaría algo.
pub fn look_due(s: &Settings, look: u32, new: &Settings) -> bool {
    s.look_offered < look && !look_changes(s, new).is_empty()
}

/// Pone el aspecto nuevo; devuelve lo que cambió, para deshacerlo.
pub fn apply_look(s: &mut Settings, new: &Settings) -> Vec<&'static str> {
    let keys = look_changes(s, new);
    copy_keys(s, new, &keys);
    keys
}

/// Los pasos de la bienvenida (6.17, D185). Todos se pueden saltar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Hello,
    Look,
    Pages,
    Permissions,
    Done,
}

impl Step {
    pub const ALL: [Step; 5] = [Step::Hello, Step::Look, Step::Pages, Step::Permissions, Step::Done];

    fn next(self) -> Option<Step> {
        Step::ALL.get(self as usize + 1).copied()
    }

    fn back(self) -> Option<Step> {
        (self as usize).checked_sub(1).map(|i| Step::ALL[i])
    }

    /// El siguiente (`on`) o el anterior; sin él, este mismo: las flechas no
    /// sacan de la bienvenida (D524).
    pub fn go(self, on: bool) -> Step {
        if on { self.next() } else { self.back() }.unwrap_or(self)
    }

    pub fn is_last(self) -> bool {
        self.next().is_none()
    }

    /// Lo que queda dicho al pasar de este paso con Siguiente: el de los
    /// permisos hace la pregunta "¿Iniciar Notchi con Windows?" (D510).
    pub fn passed(self, s: &mut Settings) {
        if self == Step::Permissions {
            s.autostart_asked = true;
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::Hello => crate::t!("Welcome to Notchi"),
            Step::Look => crate::t!("What it looks like"),
            Step::Pages => crate::t!("The pages of the notch"),
            Step::Permissions => crate::t!("Your permission"),
            Step::Done => crate::t!("All set"),
        }
    }

    /// Lo que enseña: los mismos bloques que las secciones, así cada fila
    /// cambia lo mismo que en su sitio.
    pub fn blocks(self) -> &'static [Block] {
        match self {
            Step::Hello => HELLO,
            Step::Look => LOOK,
            Step::Pages => PAGES,
            Step::Permissions => PERMISSIONS,
            Step::Done => DONE,
        }
    }
}

static HELLO: &[Block] = &[
    Block::Note(
        Text::new("Notchi lives at the top of your screen: hover over it to open it. These steps are optional: close this window whenever you like. Every change shows on the notch right away."),
        None,
    ),
    Block::Card(&["set.language"]),
    Block::Card(&["set.time_format", "set.date_format"]),
    Block::Card(&["set.first_day", "set.workdays"]),
    Block::Card(&["set.units"]),
];

/// Las opciones de Apariencia, con el cristal justo bajo los estilos. Fuera,
/// lo que no es ajustar el aspecto: el nombre de la skin y Mis skins
/// (archivos) (D185). Con los estilos, si el notch sale en las capturas, que
/// vale para todos (D222).
static LOOK: &[Block] = &[
    Block::Note(
        Text::new("Choose a style and adjust it below. You can also do it later, in Settings > Appearance."),
        None,
    ),
    Block::Special(
        Special::Styles,
        &[
            "set.style",
            "set.style.rusty",
            "set.rusty.material",
            "set.rusty.accent",
            "set.rusty.font",
            "set.rusty.text_size",
        ],
    ),
    Block::Note(
        Text::new(
            "Frosted and Liquid copy the screen behind the notch: they use more memory and graphics power. The others hardly use any.",
        ),
        None,
    ),
    Block::Special(Special::Capture, &["set.link.capture"]),
    Block::Special(Special::Glass, &["set.glass"]),
    Block::Special(Special::CoverChoice, &["set.closed.cover"]),
    Block::Header(Text::new("Edit the skin")),
    Block::Card(&[
        "set.skin.ground",
        "set.skin.ground_alpha",
        "set.skin.ink",
        "set.skin.dim",
        "set.skin.border",
        "set.skin.border_alpha",
        "set.skin.border_w",
    ]),
    Block::Header(Text::new("Accents")),
    Block::Card(&["set.skin.accent", "set.skin.focus", "set.skin.rest", "set.skin.water"]),
    Block::Header(Text::new("Shape")),
    Block::Card(&["set.skin.corners", "set.skin.shoulders"]),
];

static PAGES: &[Block] = &[
    Block::Note(
        Text::new("Turn on the ones you want, and order them with the arrows. The rest of each page's options are in Settings."),
        None,
    ),
    Block::Special(Special::PageList, &[]),
];

/// Los ajustes que la bienvenida enseña bajo una página encendida: solo los
/// que hacen falta, porque sin ellos la página sale vacía (Dispositivos no
/// pregunta nada de serie) o porque Notchi no los puede suponer (cuánta agua
/// bebe cada uno). Las demás páginas funcionan tal cual (D185).
pub fn page_needs(page: &str) -> &'static [&'static str] {
    match page {
        "water" => &["set.water.goal"],
        "devices" => &["set.dev.enabled"],
        _ => &[],
    }
}

static PERMISSIONS: &[Block] = &[
    Block::Card(&["set.autostart"]),
    Block::Card(&["set.lyrics"]),
    Block::Note(
        Text::new("The only thing Notchi sends over the internet: the song's title, artist, album and length, to LRCLIB."),
        None,
    ),
    Block::Card(&["set.al.sound", "set.al.windows"]),
];

static DONE: &[Block] = &[
    Block::Note(
        Text::new("To open Settings, right-click the Notchi icon next to the clock, or click the gear in the open notch."),
        None,
    ),
    Block::Note(
        Text::new("To undo it all: Settings > Privacy and data > Reset all settings. To see these steps again: Settings > General."),
        None,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closed_layout::Piece;
    use crate::settings::Style;
    use crate::settings_schema::{entry, Control};

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_the_user_opens_the_window() {
        // Límite 2: el arranque con Windows, `--settings`, `--do` y el relevo
        // de otra versión no la abren solos: queda el aviso.
        assert!(by_user(&args(&[]), false));
        assert!(
            by_user(&args(&["--theme", "dark", "--lang", "es-ES"]), false),
            "el botón de Rusty Files"
        );
        for a in ["--startup", "--settings", "--settings=water", "--do", "--do=play"] {
            assert!(!by_user(&args(&[a]), false), "{a}");
            assert!(!by_user(&args(&["--lang", "es-ES", a]), false), "{a} detrás de otros");
        }
        assert!(!by_user(&args(&[]), true), "relevo");
        assert_eq!(opening(true, true, false), Opening::Window);
        assert_eq!(opening(true, false, false), Opening::Notice);
    }

    #[test]
    fn it_never_interrupts() {
        // Límite 3: a pantalla completa o con Windows en silencio, el aviso.
        assert_eq!(opening(true, true, true), Opening::Notice);
        assert_eq!(opening(true, false, true), Opening::Notice);
    }

    #[test]
    fn it_opens_by_itself_only_once() {
        // Límite 1: solo sin `settings.json`; el segundo arranque no la abre
        // aunque en el primero no llegara a abrirse (se apagó el PC).
        for by_user in [true, false] {
            for busy in [true, false] {
                assert_eq!(opening(false, by_user, busy), Opening::Nothing);
            }
        }
        let mut s = Settings::default();
        start(&mut s, true, 3);
        assert!(!s.welcome_done, "está pendiente hasta que se abra");
        assert_eq!(s.look_offered, 3, "nace con el aspecto nuevo");
        start(&mut s, false, 3);
        assert!(!s.welcome_done, "sin abrirla no está hecha");
        s.welcome_done = true;
        start(&mut s, false, 3);
        assert!(s.welcome_done, "hecha, hecha se queda");
        // Quien viene de antes: sin hacer, y el aspecto sigue por ofrecer.
        // Al arrancar no se le abre: le sale tras las novedades (D320).
        let mut old: Settings = serde_json::from_str(r#"{"settings_version":13}"#).unwrap();
        start(&mut old, false, 3);
        assert!(!old.welcome_done);
        assert_eq!(old.look_offered, 0);
    }

    #[test]
    fn going_through_it_keeps_every_setting_there_was() {
        // D320: quien actualiza la recorre con sus ajustes puestos. Pasar los
        // pasos sin tocar nada solo da por hecha la pregunta de Windows.
        let old = r#"{"settings_version":13,"scale":1.3,"style":"Smoke","autostart":false,"mascot":false,
            "language":"fr-FR","language_chosen":true,"lyrics_online":false}"#;
        let before: Settings = serde_json::from_str(old).unwrap();
        let mut s = before.clone();
        start(&mut s, false, LOOK_VERSION);
        assert!(changed_keys(&before, &s).is_empty(), "arrancar no cambia nada");
        for step in Step::ALL {
            step.passed(&mut s);
        }
        assert_eq!(changed_keys(&before, &s), ["autostart_asked"]);
    }

    #[test]
    fn a_half_done_welcome_keeps_what_was_chosen() {
        // Cerrarla en el paso 3, con el estilo elegido en el 2: queda lo
        // elegido, el resto de serie, y no vuelve a salir sola.
        let mut s = Settings::default();
        start(&mut s, true, LOOK_VERSION);
        s.choose_style(Style::Smoke);
        s.welcome_done = true;
        let json = crate::settings_edit::to_pretty(&s).unwrap();
        let mut back: Settings = serde_json::from_slice(&json).unwrap();
        start(&mut back, false, LOOK_VERSION);
        let want = Settings {
            style: Style::Smoke,
            welcome_done: true,
            look_offered: LOOK_VERSION,
            news_seen: crate::news::VERSION.into(),
            ..Settings::default()
        };
        assert_eq!(back, want);
        assert_eq!(opening(false, true, false), Opening::Nothing);
    }

    #[test]
    fn the_start_question_counts_as_answered_only_past_its_step() {
        let mut s = Settings::default();
        for step in [Step::Hello, Step::Look, Step::Pages] {
            step.passed(&mut s);
            assert!(!s.autostart_asked, "{step:?}");
        }
        Step::Permissions.passed(&mut s);
        assert!(s.autostart_asked);
    }

    #[test]
    fn five_steps_in_order_each_with_something_to_show() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        assert_eq!(Step::ALL, [Step::Hello, Step::Look, Step::Pages, Step::Permissions, Step::Done]);
        assert_eq!(Step::Hello.next(), Some(Step::Look));
        assert_eq!(Step::Pages.next(), Some(Step::Permissions));
        assert_eq!(Step::Done.next(), None);
        assert_eq!(Step::Hello.back(), None);
        assert_eq!(Step::Done.back(), Some(Step::Permissions));
        // Las flechas no salen de la bienvenida por ningún lado (D524).
        assert_eq!((Step::Hello.go(true), Step::Done.go(true)), (Step::Look, Step::Done));
        assert_eq!((Step::Done.go(false), Step::Hello.go(false)), (Step::Permissions, Step::Hello));
        assert_eq!(Step::ALL.map(Step::is_last), [false, false, false, false, true]);
        let mut ids = Vec::new();
        for step in Step::ALL {
            assert!(!step.title().is_empty());
            assert!(!step.blocks().is_empty(), "{step:?}");
            for b in step.blocks() {
                if let Block::Card(cards) = b {
                    for id in *cards {
                        let e = entry(id).unwrap_or_else(|| panic!("{id} no existe"));
                        assert!(!matches!(e.control, Control::Special | Control::Link(_)), "{id}");
                        ids.push(*id);
                    }
                }
            }
        }
        for id in ["set.language", "set.autostart", "set.lyrics"] {
            assert!(ids.contains(&id), "{id}");
        }
    }

    /// Las entradas de la tabla que enseñan unos bloques.
    fn ids_of(list: &[Block]) -> Vec<&'static str> {
        list.iter()
            .flat_map(|b| match b {
                Block::Card(ids) | Block::Special(_, ids) => ids.to_vec(),
                Block::Header(_) | Block::Note(..) => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn hello_has_the_language_and_the_formats() {
        // D185: junto al idioma, los formatos que ya hay en Idioma y región.
        assert_eq!(
            ids_of(Step::Hello.blocks()),
            [
                "set.language",
                "set.time_format",
                "set.date_format",
                "set.first_day",
                "set.workdays",
                "set.units"
            ]
        );
    }

    #[test]
    fn the_look_can_be_set_from_the_start() {
        // D185: bajo los estilos, las opciones de Apariencia; una nueva entra
        // aquí o se apunta entre las que no.
        let look = Step::Look.blocks();
        let mut here = ids_of(look);
        // La pregunta de la carátula es de Notch cerrado (D461).
        here.retain(|id| *id != "set.closed.cover");
        here.extend(["set.skin.name", "set.skin.mine"]);
        here.sort_unstable();
        let mut there = ids_of(crate::settings_schema::blocks(crate::settings_schema::Section::Appearance));
        there.sort_unstable();
        assert_eq!(here, there);
        // Lo primero, que se puede dejar para más tarde; luego, los estilos.
        assert!(matches!(look[0], Block::Note(_, None)));
        assert!(matches!(look[1], Block::Special(Special::Styles, _)));
        // Y la carátula o la batería (D461), con lo que se ve sin tocar la skin.
        let at = |f: fn(&Block) -> bool| look.iter().position(f).unwrap();
        let cover = at(|b| matches!(b, Block::Special(Special::CoverChoice, ["set.closed.cover"])));
        assert!(cover < at(|b| matches!(b, Block::Header(_))));
    }

    #[test]
    fn the_welcome_leaves_profiles_and_the_closed_notch_to_settings() {
        for step in Step::ALL {
            for b in step.blocks() {
                assert!(
                    !matches!(b, Block::Special(Special::Profiles | Special::ClosedPreview, _)),
                    "{step:?}"
                );
            }
        }
        assert!(Step::Pages
            .blocks()
            .iter()
            .any(|b| matches!(b, Block::Special(Special::PageList, _))));
    }

    #[test]
    fn a_page_brings_only_the_settings_it_needs() {
        use crate::settings::PAGE_KEYS;
        use crate::settings_schema::page_section;
        assert_eq!(page_needs("water"), ["set.water.goal"]);
        assert_eq!(page_needs("devices"), ["set.dev.enabled"]);
        for page in PAGE_KEYS {
            for id in page_needs(page) {
                let e = entry(id).unwrap_or_else(|| panic!("{id} no existe"));
                assert_eq!(e.section, page_section(page), "{id}");
                assert!(!matches!(e.control, Control::Special | Control::Link(_)), "{id}");
            }
        }
    }

    /// Un aspecto de serie nuevo, de prueba.
    fn new_look() -> Settings {
        let mut s = Settings::legacy();
        s.style = Style::Smoke;
        s.closed.center = Piece::DateTime;
        s.reduce_motion = crate::settings::ReduceMotion::System;
        s
    }

    #[test]
    fn a_new_look_is_offered_once_and_only_to_who_came_before() {
        let new = new_look();
        let mut s = Settings::legacy();
        assert!(look_due(&s, 1, &new));
        s.look_offered = 1;
        assert!(!look_due(&s, 1, &new), "ya se ofreció");
        assert!(look_due(&s, 2, &new), "otro más nuevo, sí");
        // Una instalación nueva nace con él.
        let mut fresh = new.clone();
        start(&mut fresh, true, 1);
        assert!(!look_due(&fresh, 1, &new));
        // Sin nada que cambiar no se ofrece; hoy, a nadie.
        assert!(!look_due(&Settings::legacy(), 1, &Settings::legacy()));
        assert!(!look_due(&Settings::legacy(), LOOK_VERSION, &Settings::default()));
    }

    #[test]
    fn a_new_look_never_touches_what_the_user_set() {
        let new = new_look();
        let mut s = Settings::legacy();
        s.style = Style::Light;
        s.scale = 1.3;
        s.pomodoro.focus_min = 50;
        let before = s.clone();
        let mut keys = look_changes(&s, &new);
        keys.sort_unstable();
        assert_eq!(keys, ["closed.center", "reduce_motion"], "el estilo lo puso él");
        let done = apply_look(&mut s, &new);
        assert_eq!(s.style, Style::Light);
        assert_eq!((s.scale, s.pomodoro.focus_min), (1.3, 50));
        assert_eq!(s.closed.center, Piece::DateTime);
        crate::settings_edit::undo(&mut s, &before, &done);
        assert_eq!(s, before, "y se deshace");
        // Lo que lleva la app nunca es aspecto.
        let mut odd = Settings::legacy();
        odd.welcome_done = true;
        odd.autostart = false;
        assert!(look_changes(&Settings::legacy(), &odd).is_empty());
    }
}
