//! Las páginas del notch abierto. Cada una dibuja con el `Ui` inmediato y
//! pide efectos con `Command`; nunca llama a servicios.

pub mod clipboard;
pub mod desktops;
pub mod devices;
pub mod header;
mod kit;
pub mod lyrics;
pub mod music;
pub mod planner;
pub mod pomodoro;
pub mod resources;
pub mod shelf;
pub mod todo;
pub mod water;

use crate::icons::Icon;
use crate::state::{AppState, View};
use crate::ui::Ui;
use notchi_core::geom::{Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::music_layout;
use notchi_core::settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PageKind {
    Music,
    Pomodoro,
    /// Los contadores que no tienen página propia: el Agua, de serie, solo
    /// ella (D194).
    Water,
    Shelf,
    Todo,
    /// La batería de los dispositivos inalámbricos (spec de dispositivos, 6.2).
    Devices,
    /// El historial del portapapeles (D142).
    Clipboard,
    /// Los escritorios de Windows y lo que tiene abierto cada uno (D360).
    Desktops,
    /// Cómo va el PC (D373).
    Resources,
    /// La página propia de un contador, por su id (D194): va detrás de la de
    /// los contadores.
    Counter(u32),
}

/// El prefijo de una página de contador en `last_page`.
const COUNTER: &str = "counter=";

/// Las que hay siempre, con su sección en Configuración (y su nombre en el
/// log), su icono y su título; las de los contadores salen de los ajustes.
const PAGES: [(PageKind, &str, Icon, Text); 9] = [
    (PageKind::Music, "music", Icon::Music, Text::new("Music & video")),
    (PageKind::Pomodoro, "pomodoro", Icon::Timer, Text::new("Pomodoro")),
    (PageKind::Water, "water", Icon::Drop, Text::new("Water")),
    (PageKind::Shelf, "shelf", Icon::Tray, Text::new("Shelf")),
    (PageKind::Todo, "todo", Icon::ListChecks, Text::new("Tasks")),
    (PageKind::Devices, "devices", Icon::Battery, Text::new("Devices")),
    (PageKind::Clipboard, "clipboard", Icon::Clipboard, Text::new("Clipboard")),
    (PageKind::Desktops, "desktops", Icon::Desktops, Text::new("Desktops")),
    (PageKind::Resources, "resources", Icon::Gauge, Text::new("System resources")),
];

impl PageKind {
    /// Las de [`PAGES`], en su orden.
    pub const ALL: [PageKind; PAGES.len()] = {
        let mut out = [PageKind::Music; PAGES.len()];
        let mut i = 0;
        while i < out.len() {
            out[i] = PAGES[i].0;
            i += 1;
        }
        out
    };

    /// Su fila en [`PAGES`]; la de un contador es la del Agua.
    fn row(self) -> &'static (PageKind, &'static str, Icon, Text) {
        let page = if let PageKind::Counter(_) = self { PageKind::Water } else { self };
        &PAGES[page.index()]
    }

    /// Su sitio en `ALL`; la de un contador, detrás de todas.
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(Self::ALL.len())
    }

    #[cfg(test)]
    pub fn next(self) -> PageKind {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    #[cfg(test)]
    pub fn prev(self) -> PageKind {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// La siguiente página encendida en el orden del usuario, dando la
    /// vuelta (D105, D128). `without`, la que no sale en ese notch.
    pub fn next_on(self, s: &Settings, without: Option<PageKind>) -> PageKind {
        let pages = enabled_pages(s, without);
        match pages.iter().position(|k| *k == self) {
            Some(i) => pages[(i + 1) % pages.len()],
            None => next_enabled_page(self, s, without),
        }
    }

    /// La anterior página encendida en el orden del usuario, dando la vuelta
    /// (D105, D128).
    pub fn prev_on(self, s: &Settings, without: Option<PageKind>) -> PageKind {
        let pages = enabled_pages(s, without);
        let i = pages.iter().position(|k| *k == self);
        match i {
            Some(i) => pages[(i + pages.len() - 1) % pages.len()],
            None => next_enabled_page(self, s, without),
        }
    }

    #[allow(dead_code)] // solo en tests desde que el Shelf sustituyó al último marcador
    pub fn title(self) -> &'static str {
        self.row().3.get()
    }

    /// Su sección en Configuración y su nombre en el log.
    pub fn key(self) -> &'static str {
        self.row().1
    }

    /// Su icono; el de un contador lo elige el usuario.
    pub fn icon(self, s: &Settings) -> Icon {
        match self {
            PageKind::Counter(id) => s.counters.iter().find(|c| c.id == id).map_or(Icon::Drop, water::icon),
            p => p.row().2,
        }
    }

    /// Lo que se guarda como última página.
    pub fn saved(self) -> String {
        match self {
            PageKind::Counter(id) => format!("{COUNTER}{id}"),
            p => p.key().to_string(),
        }
    }

    pub fn from_key(k: &str) -> Option<PageKind> {
        if let Some(id) = k.strip_prefix(COUNTER) {
            return id.parse().ok().map(PageKind::Counter);
        }
        Self::ALL.iter().copied().find(|p| p.key() == k)
    }
}

/// Alto total de una página abierta en dp (sección 5.5).
pub const PAGE_H: f32 = 140.0;
/// Ancho de una página abierta en dp.
pub const PAGE_W: f32 = 420.0;
/// Ancho del modo Letras en dp.
pub const LYRICS_W: f32 = 520.0;
/// El planificador en dp (spec del planificador, 6.2); se recorta al área
/// de trabajo si no cabe.
pub const PLANNER_W: f32 = 760.0;
pub const PLANNER_H: f32 = 460.0;

/// Dibuja la página y atiende su entrada. Cada una dibuja sobre el cuerpo
/// entero con su disposición en constantes.
pub fn draw(kind: PageKind, ui: &mut Ui, st: &mut AppState, view: &mut View, body: Rect) {
    match kind {
        PageKind::Music => music::draw(ui, st, body, false),
        PageKind::Pomodoro => pomodoro::draw(ui, st, body),
        PageKind::Water | PageKind::Counter(_) => water::draw(ui, st, view, body, kind),
        PageKind::Todo => todo::draw(ui, st, body),
        PageKind::Shelf => shelf::draw(ui, st, view, body),
        PageKind::Devices => devices::draw(ui, st, body),
        PageKind::Clipboard => clipboard::draw(ui, st, body),
        PageKind::Desktops => desktops::draw(ui, st, body),
        PageKind::Resources => resources::draw(ui, st, body),
    }
}

/// El notch abierto: la página entre la cabecera y los puntos; la cabecera
/// se dibuja después para que sus botones queden encima.
pub fn draw_open(ui: &mut Ui, st: &mut AppState, view: &mut View, body: Rect, page: PageKind) {
    draw(page, ui, st, view, body);
    header::draw(ui, st, view, body);
}

/// El modo Letras (520 dp): la página Música estrechada a la izquierda, un
/// separador y la columna de letra a la derecha; la cabecera encima.
pub fn draw_lyrics_mode(ui: &mut Ui, st: &mut AppState, view: &View, body: Rect) {
    music::draw(ui, st, body, true);
    let x = body.x + music_layout::LYRICS_SPLIT_X;
    ui.c.line(
        Point::new(x, body.y + 20.0),
        Point::new(x, body.bottom() - 20.0),
        Color::white(0.12),
        1.0,
    );
    let c = music_layout::LYRICS_COLUMN;
    lyrics::draw(ui, st, Rect::new(body.x + c.x, body.y + c.y, c.w, c.h));
    header::draw(ui, st, view, body);
}

/// Todas las páginas en el orden que eligió el usuario (D128); las de los
/// contadores, detrás de la de los contadores (D194).
pub fn ordered_pages(s: &Settings) -> Vec<PageKind> {
    let mut all = Vec::with_capacity(PageKind::ALL.len());
    for p in s.pages.order.0.iter().filter_map(|i| PageKind::ALL.get(*i as usize)) {
        all.push(*p);
        if *p == PageKind::Water {
            let own = s.counters.iter().filter(|c| c.own_page);
            all.extend(own.map(|c| PageKind::Counter(c.id)));
        }
    }
    all
}

/// Las páginas encendidas en el orden del usuario (D104, D128), menos la que no
/// sale en ese notch (`View::without`).
pub fn enabled_pages(s: &Settings, without: Option<PageKind>) -> Vec<PageKind> {
    ordered_pages(s).into_iter().filter(|k| shown(*k, s, without)).collect()
}

fn shown(k: PageKind, s: &Settings, without: Option<PageKind>) -> bool {
    page_on(k, s) && Some(k) != without
}

fn page_on(k: PageKind, s: &Settings) -> bool {
    let p = &s.pages;
    match k {
        PageKind::Music => p.music,
        PageKind::Pomodoro => p.pomodoro,
        PageKind::Water => !s.shared_counters().is_empty(),
        PageKind::Shelf => p.shelf,
        PageKind::Todo => p.todo,
        PageKind::Devices => p.devices,
        PageKind::Clipboard => p.clipboard,
        PageKind::Desktops => p.desktops,
        PageKind::Resources => p.resources,
        PageKind::Counter(id) => s.counters.iter().any(|c| c.id == id && c.own_page),
    }
}

/// `current` si está encendida; si no, la siguiente encendida en orden
/// circular (al apagar la página en la que está el notch; D104). La de un
/// contador que ya no la tiene deja paso a la de los contadores.
pub fn next_enabled_page(current: PageKind, s: &Settings, without: Option<PageKind>) -> PageKind {
    let order = ordered_pages(s);
    let n = order.len();
    let place = |p: PageKind| order.iter().position(|k| *k == p);
    let start = place(current).or_else(|| place(PageKind::Water)).unwrap_or(0);
    (0..n)
        .map(|i| order[(start + i) % n])
        .find(|k| shown(*k, s, without))
        .unwrap_or(PageKind::Music)
}

/// La página donde está el contador `id`.
pub fn counter_page(id: u32, s: &Settings) -> PageKind {
    match PageKind::Counter(id) {
        p if page_on(p, s) => p,
        _ => PageKind::Water,
    }
}

/// El contador que enseña la página `page`.
pub fn counter_on(page: PageKind, st: &AppState, view: &View) -> u32 {
    if let PageKind::Counter(id) = page {
        return id;
    }
    let shared = st.settings.shared_counters();
    if shared.contains(&view.counter) {
        view.counter
    } else {
        shared.first().copied().unwrap_or(notchi_core::counter::WATER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_titles_in_spanish() {
        let t: Vec<&str> = PageKind::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(
            t,
            vec![
                "Música y vídeo",
                "Pomodoro",
                "Agua",
                "Estante",
                "Tareas",
                "Dispositivos",
                "Portapapeles",
                "Escritorios",
                "Recursos del sistema"
            ]
        );
    }

    #[test]
    fn page_titles_in_english() {
        let _en = notchi_core::i18n::scoped(notchi_core::i18n::Lang::EN);
        let t: Vec<&str> = PageKind::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(
            t,
            [
                "Music & video",
                "Pomodoro",
                "Water",
                "Shelf",
                "Tasks",
                "Devices",
                "Clipboard",
                "Desktops",
                "System resources"
            ]
        );
    }

    #[test]
    fn next_enabled_page_skips_the_off_ones() {
        use notchi_core::settings::PageToggles;
        let with = |pages| Settings {
            pages,
            ..Default::default()
        };
        let no_water = with(PageToggles {
            water: false,
            ..Default::default()
        });
        assert_eq!(next_enabled_page(PageKind::Water, &no_water, None), PageKind::Shelf);
        assert_eq!(next_enabled_page(PageKind::Music, &no_water, None), PageKind::Music);
        let only_music = with(PageToggles {
            music: true,
            pomodoro: false,
            water: false,
            shelf: false,
            todo: false,
            devices: false,
            clipboard: false,
            desktops: false,
            resources: false,
            order: Default::default(),
        });
        assert_eq!(next_enabled_page(PageKind::Todo, &only_music, None), PageKind::Music);
        assert_eq!(
            enabled_pages(&no_water, None),
            vec![
                PageKind::Music,
                PageKind::Pomodoro,
                PageKind::Shelf,
                PageKind::Todo,
                PageKind::Clipboard
            ]
        );
        assert_eq!(PageKind::Pomodoro.next_on(&no_water, None), PageKind::Shelf);
        assert_eq!(PageKind::Shelf.prev_on(&no_water, None), PageKind::Pomodoro);
        assert_eq!(PageKind::Music.prev_on(&no_water, None), PageKind::Clipboard);
    }

    #[test]
    fn the_core_page_keys_follow_the_pages() {
        let keys: Vec<&str> = PageKind::ALL.iter().map(|p| p.key()).collect();
        assert_eq!(keys, notchi_core::settings::PAGE_KEYS);
    }

    #[test]
    fn the_users_order_drives_the_dots_and_the_arrows() {
        use notchi_core::settings::{PageOrder, PageToggles};
        let pages = PageToggles {
            water: false,
            order: PageOrder::from_keys(&["todo", "shelf", "water", "music"]),
            ..Default::default()
        };
        let p = Settings {
            pages,
            ..Default::default()
        };
        assert_eq!(
            enabled_pages(&p, None),
            vec![
                PageKind::Todo,
                PageKind::Shelf,
                PageKind::Music,
                PageKind::Pomodoro,
                PageKind::Clipboard
            ]
        );
        assert_eq!(PageKind::Todo.next_on(&p, None), PageKind::Shelf);
        assert_eq!(PageKind::Shelf.next_on(&p, None), PageKind::Music, "salta el agua, apagada");
        assert_eq!(PageKind::Todo.prev_on(&p, None), PageKind::Clipboard, "da la vuelta");
        assert_eq!(
            next_enabled_page(PageKind::Water, &p, None),
            PageKind::Music,
            "la siguiente tras el agua en su orden"
        );
    }

    fn counter(id: u32, own_page: bool) -> notchi_core::counter::Counter {
        notchi_core::counter::Counter {
            id,
            own_page,
            ..Default::default()
        }
    }

    #[test]
    fn a_counter_with_its_page_goes_behind_the_water() {
        let mut s = Settings::default();
        s.counters = vec![counter(7, true), counter(8, false), counter(9, true)];
        let pages = enabled_pages(&s, None);
        let at = pages.iter().position(|p| *p == PageKind::Water).unwrap();
        assert_eq!(pages[at + 1..at + 3], [PageKind::Counter(7), PageKind::Counter(9)]);
        assert_eq!(PageKind::Water.next_on(&s, None), PageKind::Counter(7));
        assert_eq!(PageKind::Counter(7).prev_on(&s, None), PageKind::Water);
        assert_eq!((counter_page(9, &s), counter_page(8, &s)), (PageKind::Counter(9), PageKind::Water));
        // Sin el Agua queda la de los contadores mientras haya uno en ella.
        s.pages.water = false;
        assert!(enabled_pages(&s, None).contains(&PageKind::Water));
        s.counters.remove(1);
        assert!(!enabled_pages(&s, None).contains(&PageKind::Water));
        assert_eq!(next_enabled_page(PageKind::Water, &s, None), PageKind::Counter(7));
        // Borrado el que se veía, su sitio lo toma la página de al lado.
        assert_eq!(next_enabled_page(PageKind::Counter(8), &s, None), PageKind::Counter(7));
        s.counters.clear();
        assert_eq!(next_enabled_page(PageKind::Counter(7), &s, None), PageKind::Shelf);
    }

    #[test]
    fn the_shared_page_always_shows_one_of_its_counters() {
        let mut s = Settings::default();
        s.counters = vec![counter(7, false), counter(8, true)];
        let mut st = AppState::new(s, Default::default());
        let mut view = View::new(&st);
        assert_eq!(counter_on(PageKind::Water, &st, &view), 0);
        view.counter = 7;
        assert_eq!(counter_on(PageKind::Water, &st, &view), 7);
        assert_eq!(counter_on(PageKind::Counter(8), &st, &view), 8);
        // Uno con su página, borrado o escondido, no: el primero que haya.
        view.counter = 8;
        assert_eq!(counter_on(PageKind::Water, &st, &view), 0);
        st.settings.pages.water = false;
        assert_eq!(counter_on(PageKind::Water, &st, &view), 7);
    }

    #[test]
    fn page_order_wraps() {
        assert_eq!(PageKind::Todo.next(), PageKind::Devices);
        assert_eq!(PageKind::Devices.next(), PageKind::Clipboard);
        assert_eq!(PageKind::Clipboard.next(), PageKind::Desktops);
        assert_eq!(PageKind::Desktops.next(), PageKind::Resources);
        assert_eq!(PageKind::Resources.next(), PageKind::Music);
        assert_eq!(PageKind::Music.prev(), PageKind::Resources);
        assert_eq!(PageKind::ALL.len(), 9);
        assert_eq!(PageKind::Music.next(), PageKind::Pomodoro);
    }

    #[test]
    fn a_page_that_is_not_on_this_display_is_like_an_off_one() {
        let mut s = Settings::default();
        assert!(!enabled_pages(&s, None).contains(&PageKind::Desktops), "de serie, apagada");
        s.pages.desktops = true;
        let here = enabled_pages(&s, None);
        assert_eq!(here.last(), Some(&PageKind::Desktops));
        let hidden = Some(PageKind::Desktops);
        assert_eq!(enabled_pages(&s, hidden), here[..here.len() - 1]);
        assert_eq!(next_enabled_page(PageKind::Desktops, &s, None), PageKind::Desktops);
        assert_eq!(next_enabled_page(PageKind::Desktops, &s, hidden), PageKind::Music);
        assert_eq!(PageKind::Clipboard.next_on(&s, None), PageKind::Desktops);
        assert_eq!(PageKind::Clipboard.next_on(&s, hidden), PageKind::Music);
        assert_eq!(PageKind::Music.prev_on(&s, hidden), PageKind::Clipboard);
        // Sola, no hay otra: la de Música hace de última, como con todas apagadas.
        for off in [
            &mut s.pages.music,
            &mut s.pages.pomodoro,
            &mut s.pages.water,
            &mut s.pages.shelf,
            &mut s.pages.todo,
            &mut s.pages.clipboard,
        ] {
            *off = false;
        }
        assert_eq!(next_enabled_page(PageKind::Desktops, &s, hidden), PageKind::Music);
    }

    #[test]
    fn the_resources_page_is_off_as_it_comes_and_the_last() {
        let mut s = Settings::default();
        assert!(!enabled_pages(&s, None).contains(&PageKind::Resources));
        s.pages.resources = true;
        assert_eq!(enabled_pages(&s, None).last(), Some(&PageKind::Resources));
        assert_eq!(PageKind::Clipboard.next_on(&s, None), PageKind::Resources);
    }

    #[test]
    fn keys_round_trip() {
        for p in PageKind::ALL {
            assert_eq!(PageKind::from_key(p.key()), Some(p));
        }
        let own = PageKind::Counter(1_766_480_000);
        assert_eq!((own.saved().as_str(), own.key()), ("counter=1766480000", "water"));
        assert_eq!(PageKind::from_key(&own.saved()), Some(own));
        for bad in ["nope", "counter=", "counter=x"] {
            assert_eq!(PageKind::from_key(bad), None, "{bad}");
        }
    }
}
