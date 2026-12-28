//! Las novedades de cada versión (D200): la única lista, qué toca al arrancar
//! y qué versiones se enseñan. Puro: la app mira si ahora interrumpiría, lo
//! apunta en `settings.json` y pinta la ventana, que es la de la bienvenida
//! con otro contenido.
//!
//! Son un recorrido ([`Tour`], D490): una pantalla por función nueva, sin
//! tope. **En cada versión que se publica** se escribe aquí su [`Release`], la
//! primera de la lista: sus funciones contadas para quien usa Notchi, cada una
//! con su muestra siempre que se pueda ([`Scene`]), y los arreglos en una sola
//! línea, en la última pantalla; o [`What::Quiet`] si solo lleva arreglos
//! menores. Un arreglo nunca es una pantalla. Añadir una novedad no toca la
//! ventana, salvo que pida un dibujo que no haya. Sin ella,
//! `the_version_being_built_has_its_news` falla y no se publica. Solo las tres
//! últimas con novedades llevan sus textos: la que sale de la cuenta pasa a
//! [`What::Older`].

use crate::addon::pack_version;
use crate::closed_formats::Format;
use crate::closed_layout::Piece;
use crate::i18n::Text;
use crate::settings::Settings;
use crate::settings_schema::{entry, Section, Value};

/// La versión que se está compilando: la misma en todo el workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Cuántas versiones con novedades se guardan en el exe.
pub const KEPT_RELEASES: usize = 3;
/// La lista completa: solo se abre si el usuario pulsa su botón.
pub const FULL_LIST_URL: &str = "https://github.com/NiAlCa/notchi/releases";

/// Lo que trae una versión.
#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: &'static str,
    pub what: What,
}

#[derive(Debug, PartialEq)]
pub enum What {
    /// Aquí no se habla de arreglos (orden del propietario, D534): están en
    /// GitHub.
    /// `tip`: un consejo de uso, en nota discreta bajo la última pantalla.
    News { items: &'static [Item], tip: Option<Text> },
    /// Declarada sin novedades: no abre nada.
    Quiet,
    /// Las trajo, pero ya no se cuentan aquí: están en GitHub.
    Older,
}

#[derive(Debug, PartialEq)]
pub struct Item {
    pub title: Text,
    pub text: Text,
    /// Sin ella, solo si no hay forma de enseñarla.
    pub scene: Option<Scene>,
    /// Lo que nace apagado, o puede estarlo al actualizar: el ajuste que lo enciende (`settings_schema`). La
    /// pantalla dice en qué sección está, sin botón ([`Item::off_in`]).
    pub off: Option<&'static str>,
    /// Solo le sirve a quien usa Notchi como complemento de Rusty Files: a los
    /// demás ni se les enseña ni les cuenta.
    pub addon: bool,
}

/// La muestra de una novedad, que dibuja la app con el código del notch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// Hasta tres notch cerrados, con estas piezas: izquierda, centro y
    /// derecha.
    Closed(&'static [[Piece; 3]]),
    /// Hasta tres notch cerrados con dos recursos, cada uno en un formato.
    Formats(&'static [Format]),
    /// Una página del notch (de `settings::PAGE_KEYS`) con datos de ejemplo:
    /// Pomodoro, a mitad de un ciclo por fases.
    Page(&'static str),
    /// La página de un contador propio.
    Counter,
    /// El aviso de unos auriculares.
    Headphones,
    /// Una canción de título largo, con emoji.
    LongTitle,
    /// El HUD de volumen, hasta tres veces: cada una, en uno de los formatos
    /// de `Thing::HudLevel`.
    Levels(&'static [usize]),
    /// El notch con los colores claros y oscuros de Rusty Files.
    RustyLook,
}

/// La lista, la versión más reciente primero.
pub static RELEASES: &[Release] = &[
    // El orden es del propietario (D490). No llevan pantalla los arreglos
    // (Iniciar con Windows, el cristal en las capturas) ni el notch en varias
    // pantallas, que es experimental (D355).
    Release {
        version: "0.3.0",
        what: What::News {
            items: &[
                Item {
                    title: Text::new("Desktops"),
                    text: Text::new("A new page with your Windows virtual desktops: which one you are on and what's open in each. It comes turned off."),
                    scene: Some(Scene::Page("desktops")),
                    off: Some("set.desk.page"),
                    addon: false,
                },
                Item {
                    title: Text::new("System resources"),
                    text: Text::new("A new page with processor, memory, graphics, network, disk and more, in five views. It comes turned off and, by default, only measures while you look."),
                    scene: Some(Scene::Page("resources")),
                    off: Some("set.res.page"),
                    addon: false,
                },
                Item {
                    title: Text::new("A notch to your taste"),
                    text: Text::new("Choose what it shows when closed: on the left, in the middle and on the right. And make your own skin, with its background, colours, border and shape."),
                    scene: Some(Scene::Closed(&[
                        [Piece::Time, Piece::Nothing, Piece::Equalizer],
                        [Piece::Tasks, Piece::Nothing, Piece::Battery],
                        [Piece::Water, Piece::Nothing, Piece::Pomodoro],
                    ])),
                    off: None,
                    addon: false,
                },
                Item {
                    title: Text::new("Notchi speaks your language"),
                    text: Text::new("69 languages, right-to-left ones included. Dates and times follow your Windows region, or any format you choose."),
                    scene: Some(Scene::Closed(&[
                        [Piece::Date, Piece::Nothing, Piece::Time],
                        [Piece::Time, Piece::Nothing, Piece::Tasks],
                    ])),
                    off: None,
                    addon: false,
                },
                Item {
                    title: Text::new("Rules: when this happens, do that"),
                    text: Text::new("For example, connecting your headphones opens the music, or Notchi saves power when unplugged. It comes with six examples, turned off."),
                    scene: Some(Scene::Headphones),
                    off: Some("set.rules.list"),
                    addon: false,
                },
                Item {
                    title: Text::new("It can look like Rusty Files"),
                    text: Text::new("With the Rusty Files style, Notchi follows its theme, colours, material, accent, font and language. It needs Rusty Files 1.3.4 or later."),
                    scene: Some(Scene::RustyLook),
                    off: Some("set.style.rusty"),
                    addon: true,
                },
                Item {
                    title: Text::new("A timer with its own phases"),
                    text: Text::new("Build your cycle phase by phase, each with its time, colour and sound. There's also a countdown and a stopwatch, and they carry on after a restart."),
                    scene: Some(Scene::Page("pomodoro")),
                    off: None,
                    addon: false,
                },
                Item {
                    title: Text::new("Tasks and counters your way"),
                    text: Text::new("Repeat a task on certain days, with several alerts and tags. And count coffees, breaks or steps, each with its goal and reminders."),
                    scene: Some(Scene::Counter),
                    off: None,
                    addon: false,
                },
                Item {
                    title: Text::new("Song titles you can read whole"),
                    text: Text::new("Turn on Scroll long titles and a title that doesn't fit moves once so you can read it. And emoji now come in colour."),
                    scene: Some(Scene::LongTitle),
                    off: Some("set.music.scroll"),
                    addon: false,
                },
                Item {
                    title: Text::new("The song's cover on the closed notch"),
                    text: Text::new("While a song plays, its cover takes the battery's place. Pause it and the battery comes back after a while."),
                    scene: Some(Scene::Closed(&[[Piece::Cover, Piece::Time, Piece::Equalizer]])),
                    off: Some("set.closed.cover"),
                    addon: false,
                },
                Item {
                    title: Text::new("Click the song to go to its app"),
                    text: Text::new("Click the cover or the title and its app comes to the front. If it plays in another browser tab, Notchi goes to that tab too."),
                    scene: Some(Scene::Page("music")),
                    off: Some("set.music.open"),
                    addon: false,
                },
                Item {
                    title: Text::new("Each piece, your way"),
                    text: Text::new("On the closed notch, each piece can show its name, an icon or just the figure. And the song, its artist too."),
                    scene: Some(Scene::Formats(&[Format::Full, Format::Icon, Format::Number])),
                    off: None,
                    addon: false,
                },
                Item {
                    title: Text::new("Figures and dates, your way"),
                    text: Text::new("Volume, music times, notices and every page: choose how each figure or date is written, from real examples."),
                    scene: Some(Scene::Levels(&[0, 1, 3])),
                    off: None,
                    addon: false,
                },
            ],
            tip: Some(Text::new("Remember: point at the page dots; the gear opens Settings.")),
        },
    },
    // El suelo: se publicó antes de que hubiera esta ventana.
    Release {
        version: "0.2.0",
        what: What::Quiet,
    },
];

/// Lo que enseña la ventana.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    /// Las versiones con novedades, la más reciente primero.
    pub releases: Vec<&'static Release>,
    /// Hubo otras antes que ya no se cuentan aquí.
    pub older: bool,
    /// Entre ellas está la que trajo la bienvenida (`welcome::SINCE`).
    pub welcome: bool,
}

/// Una pantalla del recorrido.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub item: &'static Item,
    pub version: &'static str,
    /// Con la última de cada versión va su consejo.
    pub tip: Option<Text>,
}

/// El recorrido por unas novedades (D490): una pantalla por función, de la
/// versión más reciente a la más antigua.
#[derive(Clone, Debug, PartialEq)]
pub struct Tour {
    screens: Vec<Screen>,
    at: usize,
    older: bool,
}

/// Qué toca al arrancar.
#[derive(Clone, Debug, PartialEq)]
pub enum AtStart {
    Nothing,
    /// Solo apuntar la versión: nada que enseñar.
    Record,
    /// Abrir la ventana, en cuanto no interrumpa.
    Open(Sheet),
}

/// Lo que pasa alrededor cuando las novedades quieren salir.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Around {
    pub settings_open: bool,
    pub locked: bool,
    pub fullscreen: bool,
    /// Windows pide no molestar.
    pub windows_quiet: bool,
    /// El No molestar de Notchi: pausa, horario o concentración.
    pub quiet: bool,
}

impl Sheet {
    pub fn is_empty(&self) -> bool {
        self.releases.is_empty()
    }

    /// Si al cerrarla toca la bienvenida (D320): pasa por la versión que la
    /// trajo y sigue sin hacer. Solo cuenta para la que sale sola.
    pub fn leads_to_welcome(&self, s: &Settings) -> bool {
        self.welcome && !s.welcome_done
    }
}

impl Item {
    /// La sección de Configuración donde se enciende, si nace apagada y sigue
    /// así. Los ejemplos de las reglas se encienden uno a uno: siempre.
    pub fn off_in(&self, s: &Settings) -> Option<Section> {
        let e = entry(self.off?)?;
        let on = match e.id {
            "set.style.rusty" => s.follow_rusty_skin,
            "set.closed.cover" => s.closed.cover || s.closed.cover_piece(),
            _ => e.value(s) == Some(Value::Bool(true)),
        };
        (!on).then(|| e.home())
    }
}

impl Tour {
    /// `addon`: si Notchi corre como complemento de Rusty Files.
    pub fn new(sheet: &Sheet, addon: bool) -> Tour {
        let mut screens = Vec::new();
        for r in &sheet.releases {
            let What::News { items, tip } = &r.what else { continue };
            let from = screens.len();
            screens.extend(items.iter().filter(|i| addon || !i.addon).map(|item| Screen {
                item,
                version: r.version,
                tip: None,
            }));
            if let Some(last) = screens[from..].last_mut() {
                last.tip = *tip;
            }
        }
        Tour {
            screens,
            at: 0,
            older: sheet.older,
        }
    }

    pub fn screen(&self) -> Option<&Screen> {
        self.screens.get(self.at)
    }

    /// Por cuál va, desde 1, y cuántas son.
    pub fn place(&self) -> (usize, usize) {
        (self.at + 1, self.screens.len())
    }

    pub fn is_first(&self) -> bool {
        self.at == 0
    }

    pub fn is_last(&self) -> bool {
        self.at + 1 >= self.screens.len()
    }

    /// Si aquí se dice que lo de versiones anteriores está en GitHub.
    pub fn tells_older(&self) -> bool {
        self.older && self.is_last()
    }

    /// A la siguiente, o a la anterior; en los extremos no se mueve.
    pub fn go(&mut self, on: bool) {
        self.at = match on {
            true if !self.is_last() => self.at + 1,
            true => self.at,
            false => self.at.saturating_sub(1),
        };
    }
}

impl Around {
    /// Si pueden salir ya.
    pub fn free(self) -> bool {
        self == Around::default()
    }
}

/// `seen`: la última versión vista (`news_seen`; vacía, ninguna). `on`: el
/// ajuste. `writable`: si `settings.json` se deja escribir.
#[inline(never)]
pub fn at_start(list: &'static [Release], seen: &str, running: &str, on: bool, writable: bool) -> AtStart {
    // Una versión anterior a la vista no baja la marca: al volver a la nueva
    // no se repite. Sin poder escribirla saldría en cada arranque.
    if !writable || pack_version(running) <= pack_version(seen) {
        return AtStart::Nothing;
    }
    let sheet = since(list, seen, running);
    if on && !sheet.is_empty() {
        AtStart::Open(sheet)
    } else {
        AtStart::Record
    }
}

/// Lo nuevo desde `seen` (sin ella) hasta `running` (con ella).
#[inline(never)] // dentro de quien la llama ocupaba 5 KB
pub fn since(list: &'static [Release], seen: &str, running: &str) -> Sheet {
    let (from, to) = (pack_version(seen), pack_version(running));
    let new = |version: &str| (from + 1..=to).contains(&pack_version(version));
    let mut sheet = Sheet {
        welcome: new(crate::welcome::SINCE),
        ..Sheet::default()
    };
    for r in list.iter().filter(|r| new(r.version)) {
        match r.what {
            What::News { .. } => sheet.releases.push(r),
            What::Older => sheet.older = true,
            What::Quiet => {}
        }
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PAGE_KEYS;
    use crate::settings_schema::{blocks, page_section, Block};

    static ITEMS: &[Item] = &[];
    const NEWS: What = What::News { items: ITEMS, tip: None };

    /// Una lista de prueba: la de verdad cambia en cada versión.
    static LIST: &[Release] = &[
        Release {
            version: "0.10.0",
            what: What::Quiet,
        },
        Release {
            version: "0.9.0",
            what: NEWS,
        },
        Release {
            version: "0.5.0",
            what: What::Quiet,
        },
        Release {
            version: "0.4.0",
            what: NEWS,
        },
        Release {
            version: "0.3.0",
            what: NEWS,
        },
        Release {
            version: "0.2.5",
            what: What::Older,
        },
        Release {
            version: "0.2.0",
            what: What::Quiet,
        },
    ];

    fn start(seen: &str, running: &str) -> AtStart {
        at_start(LIST, seen, running, true, true)
    }

    fn opened(a: AtStart) -> (Vec<&'static str>, bool) {
        match a {
            AtStart::Open(s) => (s.releases.iter().map(|r| r.version).collect(), s.older),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_new_install_has_nothing_to_catch_up_with() {
        // Nace con la versión de ahora apuntada: sale la bienvenida.
        let mut s = Settings::default();
        crate::welcome::start(&mut s, true, 0);
        assert_eq!(s.news_seen, VERSION);
        assert_eq!(at_start(RELEASES, &s.news_seen, VERSION, true, true), AtStart::Nothing);
        assert_eq!(start("0.9.0", "0.9.0"), AtStart::Nothing, "la misma versión");
    }

    #[test]
    fn a_normal_update_opens_with_its_news() {
        assert_eq!(opened(start("0.3.0", "0.4.0")), (vec!["0.4.0"], false));
        // Con sufijo vale lo mismo: Rusty Files no los distingue.
        assert_eq!(opened(start("0.3.0", "0.4.0-beta.1")), (vec!["0.4.0"], false));
    }

    #[test]
    fn who_comes_from_before_the_mark_counts_as_updated() {
        // De la 0.2.0 o anterior no hay dato; uno escrito a mano que no se
        // entiende vale lo mismo.
        for seen in ["", "patata"] {
            assert_eq!(opened(start(seen, "0.3.0")), (vec!["0.3.0"], true), "{seen}");
        }
        assert_eq!(opened(start("0.2.5", "0.3.0")), (vec!["0.3.0"], false));
    }

    #[test]
    fn skipping_versions_shows_them_all_the_latest_first() {
        assert_eq!(opened(start("0.3.0", "0.9.0")), (vec!["0.9.0", "0.4.0"], false));
        // La última, solo con arreglos: salen las de en medio.
        assert_eq!(opened(start("0.3.0", "0.10.0")), (vec!["0.9.0", "0.4.0"], false));
        assert_eq!(opened(start("0.2.0", "0.10.0")), (vec!["0.9.0", "0.4.0", "0.3.0"], true));
        // Lo que esta lista ya sabe de una versión más nueva que la que corre
        // no se cuenta todavía.
        assert_eq!(opened(start("0.2.5", "0.4.0")), (vec!["0.4.0", "0.3.0"], false));
    }

    #[test]
    fn an_older_version_does_nothing_and_does_not_lower_the_mark() {
        assert_eq!(start("0.9.0", "0.4.0"), AtStart::Nothing);
        assert_eq!(start("0.10.0", "0.9.0"), AtStart::Nothing, "0.10 es mayor que 0.9");
        assert_eq!(at_start(LIST, "0.9.0", "0.4.0", false, true), AtStart::Nothing);
    }

    #[test]
    fn a_version_without_news_only_leaves_its_mark() {
        assert_eq!(start("0.9.0", "0.10.0"), AtStart::Record);
        assert_eq!(start("0.4.0", "0.5.0"), AtStart::Record);
        // Ni la que ya no se cuenta ni la que falta en la lista abren nada.
        assert_eq!(start("0.2.0", "0.2.5"), AtStart::Record);
        assert_eq!(start("0.10.0", "0.11.0"), AtStart::Record);
    }

    #[test]
    fn turned_off_it_opens_nothing_but_remembers() {
        assert_eq!(at_start(LIST, "0.3.0", "0.9.0", false, true), AtStart::Record);
        assert_eq!(at_start(LIST, "", "0.9.0", false, true), AtStart::Record);
    }

    #[test]
    fn without_writing_it_never_opens() {
        // Saldría en cada arranque.
        for on in [true, false] {
            assert_eq!(at_start(LIST, "", "0.9.0", on, false), AtStart::Nothing);
            assert_eq!(at_start(LIST, "0.4.0", "0.5.0", on, false), AtStart::Nothing);
        }
    }

    #[test]
    fn they_wait_for_whatever_is_going_on() {
        assert!(Around::default().free());
        for busy in [
            Around {
                settings_open: true,
                ..Default::default()
            },
            Around {
                locked: true,
                ..Default::default()
            },
            Around {
                fullscreen: true,
                ..Default::default()
            },
            Around {
                windows_quiet: true,
                ..Default::default()
            },
            Around {
                quiet: true,
                ..Default::default()
            },
        ] {
            assert!(!busy.free(), "{busy:?}");
        }
    }

    #[test]
    fn the_version_being_built_has_its_news() {
        assert!(
            RELEASES.iter().any(|r| r.version == VERSION),
            "Falta la versión {VERSION} en RELEASES (core/src/news.rs). Escriba sus novedades, una por función, \
             contadas para quien usa Notchi, o declárela `What::Quiet` si solo lleva arreglos menores. \
             Los pasos, en docs/publicar-rustyfiles.md."
        );
    }

    #[test]
    fn the_list_goes_from_the_newest_to_the_oldest_without_repeating() {
        for r in RELEASES {
            assert!(pack_version(r.version) > 0, "{}", r.version);
            assert_eq!(r.version.split('.').count(), 3, "{}: sin sufijos", r.version);
        }
        for w in RELEASES.windows(2) {
            assert!(
                pack_version(w[0].version) > pack_version(w[1].version),
                "{} tras {}",
                w[1].version,
                w[0].version
            );
        }
    }

    #[test]
    fn only_the_last_releases_with_news_keep_their_texts() {
        let with_news = RELEASES.iter().filter(|r| matches!(r.what, What::News { .. })).count();
        assert!(
            with_news <= KEPT_RELEASES,
            "Hay {with_news}: la más antigua pasa a `What::Older` y sus textos se quitan."
        );
        // Lo que ya no se cuenta es lo más antiguo.
        let older = RELEASES.iter().position(|r| r.what == What::Older);
        let last = RELEASES.iter().rposition(|r| matches!(r.what, What::News { .. }));
        assert!(older.is_none() || last < older);
    }

    #[test]
    fn each_release_says_a_little_and_says_it_short() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        for r in RELEASES {
            let What::News { items, tip } = &r.what else {
                continue;
            };
            // Sin tope (D490); y siempre alguna para quien no usa Rusty Files.
            assert!(items.iter().any(|i| !i.addon), "{}", r.version);
            for i in *items {
                assert!(i.title.chars().count() <= 40, "{}", &*i.title);
                assert!(!i.title.ends_with('.'), "{}", &*i.title);
                assert!(i.text.chars().count() <= 180, "{}", &*i.text);
                assert!(i.text.ends_with('.'), "{}", &*i.text);
            }
            // Ni una palabra de arreglos (D534).
            let texts = items.iter().flat_map(|i| [&*i.title, &*i.text]).chain(tip.as_deref());
            for t in texts.map(str::to_lowercase) {
                let words = ["fix", "bug", "error", "crash", "no longer", "used to"];
                assert!(!words.iter().any(|w| t.contains(w)), "{t}");
            }
            if let Some(tip) = tip {
                assert!(tip.chars().count() <= 100 && !tip.contains('\n'), "{}", &**tip);
                assert!(tip.ends_with('.'), "{}", &**tip);
            }
        }
    }

    #[test]
    fn the_0_3_0_tells_where_the_page_dots_lead() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let r = RELEASES.iter().find(|r| r.version == "0.3.0").unwrap();
        let What::News { tip, .. } = &r.what else {
            panic!("la 0.3.0 trae novedades");
        };
        assert_eq!(
            tip.map(Text::get),
            Some("Remember: point at the page dots; the gear opens Settings.")
        );
    }

    #[test]
    fn what_is_new_is_shown_and_not_only_told() {
        // Una novedad sin muestra se apunta aquí, con su porqué.
        const ONLY_TEXT: &[&str] = &[];
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        for r in RELEASES {
            let What::News { items, .. } = &r.what else { continue };
            for i in *items {
                match i.scene {
                    None => assert!(ONLY_TEXT.contains(&i.title.get()), "{} va sin muestra", i.title.get()),
                    Some(Scene::Page(p)) => assert!(PAGE_KEYS.contains(&p), "{p}"),
                    Some(Scene::Closed(all)) => assert!((1..=3).contains(&all.len())),
                    Some(Scene::Formats(all)) => assert!((1..=3).contains(&all.len())),
                    Some(Scene::Levels(all)) => {
                        assert!((1..=3).contains(&all.len()));
                        let most = crate::shown_as::options(crate::shown_as::Thing::HudLevel);
                        assert!(all.iter().all(|i| *i < most));
                    }
                    Some(_) => {}
                }
            }
        }
    }

    #[test]
    fn what_comes_turned_off_is_turned_on_from_a_row_that_is_painted() {
        let rows: Vec<&str> = crate::settings_schema::Section::ALL
            .iter()
            .flat_map(|s| blocks(*s))
            .flat_map(|b| match b {
                Block::Card(ids) | Block::Special(_, ids) => ids.to_vec(),
                Block::Header(_) | Block::Note(..) => Vec::new(),
            })
            .collect();
        for r in RELEASES {
            let What::News { items, .. } = &r.what else { continue };
            for i in *items {
                let Some(id) = i.off else { continue };
                assert!(entry(id).is_some(), "{id} no existe");
                assert!(rows.contains(&id), "{id} no se pinta en ninguna sección");
            }
        }
    }

    /// Si a la ventana que sale al pasar de `seen` a `running` la sigue la
    /// bienvenida, con ella hecha o sin hacer.
    fn followed(seen: &str, running: &str, done: bool) -> bool {
        let s = Settings {
            welcome_done: done,
            ..Default::default()
        };
        match start(seen, running) {
            AtStart::Open(sheet) => sheet.leads_to_welcome(&s),
            _ => false,
        }
    }

    #[test]
    fn who_comes_from_before_the_welcome_gets_it_after_the_news_once() {
        // D320: la bienvenida llegó en la 0.3.0. Le sale a quien llega a ella
        // y a quien pasa por encima; en las siguientes, no.
        for seen in ["", "0.2.0", "0.2.5"] {
            assert!(followed(seen, "0.3.0", false), "{seen}");
            assert!(followed(seen, "0.9.0", false), "{seen}, saltando versiones");
        }
        assert!(!followed("0.3.0", "0.4.0", false), "ya le salió");
        // También cuando la 0.3.0 ya no cuente sus novedades en el exe.
        static LATER: &[Release] = &[
            Release {
                version: "0.9.0",
                what: NEWS,
            },
            Release {
                version: "0.3.0",
                what: What::Older,
            },
        ];
        let s = Settings::legacy();
        assert!(since(LATER, "0.2.0", "0.9.0").leads_to_welcome(&s));
        assert!(!since(LATER, "0.3.0", "0.9.0").leads_to_welcome(&s));
    }

    #[test]
    fn who_already_did_the_welcome_does_not_get_it_again() {
        for seen in ["", "0.2.0"] {
            assert!(!followed(seen, "0.3.0", true), "{seen}");
        }
        // Una instalación nueva ni siquiera ve estas novedades.
        assert!(!followed("0.3.0", "0.3.0", false));
        // Un archivo de la 0.2.0, que no tenía la clave: sin hacer.
        let mut old: Settings = serde_json::from_str(r#"{"settings_version":13}"#).unwrap();
        crate::welcome::start(&mut old, false, 0);
        let AtStart::Open(sheet) = start(&old.news_seen, "0.3.0") else {
            panic!("la 0.3.0 trae novedades")
        };
        assert!(sheet.leads_to_welcome(&old));
        old.welcome_done = true;
        assert!(!sheet.leads_to_welcome(&old));
    }

    #[test]
    fn about_shows_what_this_version_already_has() {
        assert_eq!(since(LIST, "", "0.2.0"), Sheet::default(), "sin ninguna, la fila no sale");
        let all = since(LIST, "", "0.4.0");
        assert_eq!(all.releases.iter().map(|r| r.version).collect::<Vec<_>>(), ["0.4.0", "0.3.0"]);
        assert!(all.older);
    }

    const fn item(title: &'static str, addon: bool) -> Item {
        Item {
            title: Text::new(title),
            text: Text::new(title),
            scene: None,
            off: None,
            addon,
        }
    }

    /// Los títulos del recorrido, pasando de uno a otro con Continuar.
    fn walk(mut t: Tour) -> Vec<&'static str> {
        let mut out = Vec::new();
        loop {
            let (n, total) = t.place();
            out.push(t.screen().unwrap().item.title.get());
            assert_eq!(n, out.len());
            if t.is_last() {
                assert_eq!(n, total);
                return out;
            }
            t.go(true);
        }
    }

    #[test]
    fn there_is_one_screen_per_feature_in_the_order_of_the_owner() {
        // D490: "cada funcionalidad debería de tener un pantalla en las
        // novedades y saltas a la siguiente dándole a continuar".
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let sheet = since(RELEASES, "0.2.0", "0.3.0");
        let all = [
            "Desktops",
            "System resources",
            "A notch to your taste",
            "Notchi speaks your language",
            "Rules: when this happens, do that",
            "It can look like Rusty Files",
            "A timer with its own phases",
            "Tasks and counters your way",
            "Song titles you can read whole",
            "The song's cover on the closed notch",
            "Click the song to go to its app",
            "Each piece, your way",
            "Figures and dates, your way",
        ];
        assert_eq!(walk(Tour::new(&sheet, true)), all);
        // Suelto, la de Rusty Files ni sale ni cuenta.
        let alone: Vec<&str> = all.into_iter().filter(|t| !t.contains("Rusty")).collect();
        assert_eq!(walk(Tour::new(&sheet, false)), alone);
        assert_eq!(Tour::new(&sheet, false).place(), (1, 12));
    }

    #[test]
    fn the_tour_goes_back_and_forth_and_stops_at_both_ends() {
        let mut t = Tour::new(&since(RELEASES, "0.2.0", "0.3.0"), true);
        assert!(t.is_first() && !t.is_last());
        t.go(false);
        assert_eq!(t.place(), (1, 13));
        t.go(true);
        t.go(true);
        t.go(false);
        assert_eq!(t.place(), (2, 13));
        for _ in 0..20 {
            t.go(true);
        }
        assert!(t.is_last() && !t.is_first());
        assert_eq!(t.place(), (13, 13));
    }

    #[test]
    fn the_tip_goes_with_the_last_screen_of_its_version() {
        static TWO: &[Release] = &[
            Release {
                version: "0.9.0",
                // La última es de Rusty Files: suelto, le toca a la de antes.
                what: What::News {
                    items: &[item("a", false), item("b", true)],
                    tip: Some(Text::new("f")),
                },
            },
            Release {
                version: "0.8.0",
                what: What::News {
                    items: &[item("c", false), item("d", false)],
                    tip: Some(Text::new("t")),
                },
            },
            Release {
                version: "0.7.0",
                what: What::Older,
            },
        ];
        let sheet = since(TWO, "", "0.9.0");
        let told = |addon: bool| {
            let mut t = Tour::new(&sheet, addon);
            let mut out = Vec::new();
            for _ in 0..t.place().1 {
                let s = *t.screen().unwrap();
                out.push((s.version, s.tip.is_some(), t.tells_older()));
                t.go(true);
            }
            out
        };
        let last = [("0.8.0", false, false), ("0.8.0", true, true)];
        assert_eq!(told(false), [&[("0.9.0", true, false)][..], &last].concat());
        let two = [("0.9.0", false, false), ("0.9.0", true, false)];
        assert_eq!(told(true), [&two[..], &last].concat());
    }

    #[test]
    fn a_page_that_comes_turned_off_is_never_turned_on_by_the_news() {
        // El texto lo dice, y dónde se enciende.
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let s = Settings::default();
        let on = s.pages.flags();
        for r in RELEASES {
            let What::News { items, .. } = &r.what else { continue };
            for i in *items {
                let Some(Scene::Page(p)) = i.scene else { continue };
                let at = PAGE_KEYS.iter().position(|k| *k == p).unwrap();
                assert_eq!(i.text.contains("comes turned off"), !on[at], "{p}");
                assert_eq!(i.off_in(&s), (!on[at]).then(|| page_section(p)), "{p}");
            }
        }
    }

    #[test]
    fn who_updates_is_told_where_to_turn_on_what_comes_turned_off() {
        // Las novedades no llevan botones propios (D490): es lo único que lleva
        // a encenderlo.
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let tour = Tour::new(&since(RELEASES, "0.2.0", "0.3.0"), true);
        let told = |s: &Settings| -> Vec<_> {
            let all = tour.screens.iter().map(|x| x.item);
            all.filter_map(|i| Some((i.title.get(), i.off_in(s)?))).collect()
        };
        let mut s = Settings::legacy();
        assert_eq!(
            told(&s),
            [
                ("Desktops", Section::Desktops),
                ("System resources", Section::Resources),
                ("Rules: when this happens, do that", Section::Rules),
                ("It can look like Rusty Files", Section::Appearance),
                ("Song titles you can read whole", Section::Music),
            ]
        );
        // Encendido, ya no hace falta.
        s.pages.desktops = true;
        s.pages.resources = true;
        s.follow_rusty_skin = true;
        s.scroll_titles = true;
        assert_eq!(told(&s), [("Rules: when this happens, do that", Section::Rules)]);
        // La carátula nace encendida y no lleva la frase, salvo a quien quitó
        // la miniatura del vídeo: a ese la v27 se la deja apagada (D461).
        s.closed = crate::closed_layout::ClosedSettings::migrated(false, true, false).with_cover();
        assert!(!s.closed.cover);
        let cover = ("The song's cover on the closed notch", Section::ClosedNotch);
        assert_eq!(told(&s).last(), Some(&cover));
        // Puesta como pieza ya se ve.
        s.closed.while_music.piece = Piece::Cover;
        assert_eq!(told(&s).len(), 1);
    }
}
