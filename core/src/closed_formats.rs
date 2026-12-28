//! Cómo se escribe cada pieza del notch cerrado (D535): qué
//! formatos admite, el elegido para cada una (`closed.formats`) y el texto que
//! sale. Puro: la app pone el dibujo del icono o del anillo y mide. Los
//! recursos del PC escriben el suyo en `resources`, que es quien los lee.

use crate::closed_layout::Piece;
use crate::counter::{percent as part_of, Counter, COUNTERS_MAX, WATER};
use crate::i18n::{percent, Text};
use crate::locale::current;
use crate::resources::{Chip, Kind};
use crate::settings::Settings;
use serde::{Serialize, Serializer};
use serde_json::Value;

names! {
    /// Un formato, por su nombre en el archivo. `Full` es siempre el de serie:
    /// lo que la pieza ha enseñado desde el principio.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Format {
        #[default]
        Full = "full",
        /// La cifra con su unidad, sin nombre ni dibujo: "42 %", "0,75 L".
        Figure = "figure",
        /// Solo el número: "42".
        Number = "number",
        /// Su icono y la cifra.
        Icon = "icon",
        /// Su icono y el número.
        IconNumber = "icon_number",
        /// El anillo y la cifra.
        RingFigure = "ring_figure",
        /// El nombre delante: "Ratón 80 %", "Concentración 25 min".
        Named = "named",
        /// Lo que va de lo que hay: "3/5", "9,8 / 16 GB".
        OfTotal = "of_total",
        /// Lo que va, en tanto por ciento.
        Percent = "percent",
        /// La memoria usada: "9,8 GB".
        Used = "used",
        /// El disco libre: "80 GB libres" y "80 GB".
        Free = "free",
        FreeSize = "free_size",
        /// La red: la bajada sin flecha, la subida y las dos.
        NoArrow = "no_arrow",
        Up = "up",
        Both = "both",
        ArtistTitle = "artist_title",
        TitleArtist = "title_artist",
        Artist = "artist",
        /// La hora delante de la fecha, y las dos separadas por un espacio o
        /// por una coma.
        TimeFirst = "time_first",
        Space = "space",
        Comma = "comma",
    }
}

/// Los formatos que admite cada pieza, el de serie primero; vacío, solo tiene
/// uno.
fn all_of(p: Piece) -> &'static [Format] {
    use Format::*;
    match p {
        Piece::DateTime => &[Full, TimeFirst, Space, Comma],
        Piece::Battery => &[Full, RingFigure, Icon, Figure, Number],
        Piece::DeviceBattery => &[Full, RingFigure, Icon, Named, Figure, Number],
        Piece::Water | Piece::Counter(_) => &[Full, RingFigure, Icon, Figure, Number, OfTotal, Percent],
        Piece::Song => &[Full, ArtistTitle, TitleArtist, Artist],
        Piece::Pomodoro => &[Full, Icon, Named, Number],
        Piece::PomodoroSeconds => &[Full, Icon, Named],
        Piece::Tasks => &[Full, Icon, Number, OfTotal],
        Piece::Resource(Kind::Cpu | Kind::Disk) => &[Full, Icon, IconNumber, Figure, Number],
        Piece::Resource(Kind::Memory) => &[Full, Icon, IconNumber, Figure, Number, Used, OfTotal],
        Piece::Resource(Kind::Space) => &[Full, Icon, IconNumber, Figure, Number, Free, FreeSize],
        Piece::Resource(Kind::Network) => &[Full, NoArrow, Up, Both],
        _ => &[],
    }
}

/// Los que se ofrecen para `p`: sin los que ahora dirían lo mismo que otro (el
/// número de un contador sin unidad, el objetivo de uno que no tiene), salvo
/// el elegido.
pub fn offered(p: Piece, s: &Settings) -> Vec<Format> {
    let id = match p {
        Piece::Water => Some(WATER),
        Piece::Counter(id) => Some(id),
        _ => None,
    };
    let c = id.and_then(|id| s.counter(id));
    let chosen = s.closed.formats.get(p);
    let says = |f: Format| match (&c, f) {
        (Some(c), Format::Number) => !c.is_water() && !c.unit.trim().is_empty(),
        (Some(c), Format::OfTotal | Format::Percent) => c.goal > 0,
        _ => true,
    };
    all_of(p).iter().copied().filter(|f| *f == chosen || says(*f)).collect()
}

/// Las piezas con formatos: las de siempre y un contador por cada uno que cabe.
const PLACES: usize = 13 + COUNTERS_MAX;

/// `settings.json` > `closed.formats` (v32): el formato de cada pieza que no
/// lleva el de serie. De tamaño fijo, para que los ajustes del notch cerrado se
/// copien sin pedir memoria.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formats([(Piece, Format); PLACES]);

impl Default for Formats {
    fn default() -> Formats {
        Formats([(Piece::Nothing, Format::Full); PLACES])
    }
}

impl Formats {
    /// Los elegidos, en el orden de las piezas.
    fn chosen(&self) -> impl Iterator<Item = (Piece, Format)> + '_ {
        self.0.iter().copied().filter(|(p, _)| *p != Piece::Nothing)
    }

    #[inline(never)]
    pub fn get(&self, p: Piece) -> Format {
        self.chosen().find(|(q, _)| *q == p).map_or(Format::Full, |(_, f)| f)
    }

    /// Pone el de `p`; uno que esa pieza no admite vale por el de serie.
    #[inline(never)]
    pub fn set(&mut self, p: Piece, f: Format) {
        let mut list: Vec<_> = self.chosen().filter(|(q, _)| *q != p).collect();
        if f != Format::Full && all_of(p).contains(&f) && list.len() < PLACES {
            // Siempre en el mismo orden: dos iguales lo son se eligieran como se
            // eligieran.
            let place = |p: Piece| match p {
                Piece::Counter(id) => (usize::MAX, id),
                p => (p.index(&[]), 0),
            };
            let at = list.iter().take_while(|(q, _)| place(*q) < place(p)).count();
            list.insert(at, (p, f));
        }
        *self = Formats::default();
        self.0[..list.len()].copy_from_slice(&list);
    }

    /// Los de las piezas que pasan `keep`.
    pub fn only(self, keep: impl Fn(Piece) -> bool) -> Formats {
        let mut out = Formats::default();
        for (p, f) in self.chosen().filter(|(p, _)| keep(*p)) {
            out.set(p, f);
        }
        out
    }

    /// Los de los recursos, por su sitio en [`Kind::ALL`].
    pub fn resources(&self) -> [Format; Kind::ALL.len()] {
        Kind::ALL.map(|k| self.get(Piece::Resource(k)))
    }

    /// "CPU: Icono · 42 %, Tareas: 3": lo que se ha cambiado, en una línea.
    #[inline(never)]
    pub fn summary(&self, s: &Settings) -> String {
        let one = |(p, f): (Piece, Format)| format!("{}: {}", Piece::labels(&s.counters)[p.index(&s.counters)], label(p, f, s));
        self.chosen().map(one).collect::<Vec<_>>().join(", ")
    }

    /// Lectura tolerante (D103): una pieza o un formato que no se conoce, o que
    /// no casan, se quedan como de serie sin perder los demás.
    #[inline(never)]
    pub fn from_value(v: Option<&Value>) -> Formats {
        let mut out = Formats::default();
        for (name, f) in v.and_then(Value::as_object).into_iter().flatten() {
            if let Some(f) = Format::read(Some(f)) {
                out.set(Piece::from_name(name), f);
            }
        }
        out
    }
}

impl Serialize for Formats {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.chosen().map(|(p, f)| (p.name(), f)))
    }
}

/// Lo que va delante del texto.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    Icon,
    Ring,
}

/// Lo que enseña una pieza.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub mark: Mark,
    /// Vacío, solo el dibujo.
    pub text: String,
    /// Lo que queda, sin dibujo y de más a menos largo, cuando entero no cabe.
    pub less: Vec<String>,
    /// Lleva un nombre que pudo escribir el usuario o venir de fuera.
    pub own: bool,
}

impl Said {
    fn plain(text: String) -> Said {
        Said { text, ..Said::default() }
    }

    /// Con algo delante que se quita si no cabe.
    fn marked(mark: Mark, text: String) -> Said {
        Said {
            mark,
            less: vec![text.clone()],
            text,
            own: false,
        }
    }

    fn named(name: &str, text: String) -> Said {
        Said {
            mark: Mark::None,
            text: format!("{name} {text}"),
            less: vec![text],
            own: true,
        }
    }

    const RING: Said = Said {
        mark: Mark::Ring,
        text: String::new(),
        less: Vec::new(),
        own: false,
    };
}

fn int(n: usize) -> String {
    current().int(n as u64)
}

/// La batería del PC o la de un dispositivo, que tiene nombre.
#[inline(never)]
pub fn battery(f: Format, level: u8, name: &str) -> Said {
    let figure = percent(level);
    match f {
        Format::RingFigure => Said::marked(Mark::Ring, figure),
        Format::Icon => Said::marked(Mark::Icon, figure),
        Format::Named => Said::named(name, figure),
        Format::Figure => Said::plain(figure),
        Format::Number => Said::plain(int(level.into())),
        _ => Said::RING,
    }
}

/// Un contador con lo de hoy. Sin objetivo, lo que lo compara con él es lo de
/// hoy a secas.
#[inline(never)]
pub fn counter(f: Format, c: &Counter, n: u32) -> Said {
    let amount = c.amount(n);
    let number = int(n as usize);
    let mut said = match f {
        Format::RingFigure => Said::marked(Mark::Ring, amount),
        Format::Icon => Said::marked(Mark::Icon, amount),
        Format::Number if !c.is_water() => Said::plain(number.clone()),
        Format::OfTotal if c.goal > 0 && c.is_water() => Said {
            mark: Mark::None,
            text: crate::tf!("{n} of {total}", n = amount, total = c.amount(c.goal)),
            less: vec![amount],
            own: false,
        },
        Format::OfTotal if c.goal > 0 => Said::plain(format!("{number}/{}", int(c.goal as usize))),
        Format::Percent if c.goal > 0 => Said::plain(percent(part_of(n, c.goal) as u8)),
        Format::Full => Said::RING,
        _ => Said::plain(amount),
    };
    // La unidad la escribió el usuario y puede ser larga: antes de no verse,
    // solo el número.
    let shows_unit = matches!(f, Format::RingFigure | Format::Icon | Format::Figure);
    if shows_unit && !c.is_water() && !c.unit.trim().is_empty() {
        said.less.push(number);
    }
    said
}

/// "3 por hacer": las tareas de hoy que quedan.
pub fn tasks_left(n: usize) -> String {
    crate::tn!("{n} left", "{n} left", n)
}

/// Las tareas de hoy: las hechas y todas.
#[inline(never)]
pub fn tasks(f: Format, done: usize, total: usize) -> Said {
    let left = total.saturating_sub(done);
    match f {
        Format::Icon => Said::marked(Mark::Icon, int(left)),
        Format::Number => Said::plain(int(left)),
        Format::OfTotal => Said::plain(format!("{}/{}", int(done), int(total))),
        _ => Said::plain(tasks_left(left)),
    }
}

/// Una cuenta: lo que marca (`time`), su número de minutos y lo que se cuenta.
#[inline(never)]
pub fn timer(f: Format, time: String, minutes: u32, name: &str) -> Said {
    match f {
        Format::Icon => Said::marked(Mark::Icon, time),
        Format::Named => Said::named(name, time),
        Format::Number => Said::plain(int(minutes as usize)),
        _ => Said::plain(time),
    }
}

/// La canción; sin artista, su título.
#[inline(never)]
pub fn song(f: Format, title: &str, artist: &str) -> String {
    let artist = artist.trim();
    match f {
        _ if artist.is_empty() => title.to_string(),
        Format::ArtistTitle => format!("{artist} – {title}"),
        Format::TitleArtist => format!("{title} – {artist}"),
        Format::Artist => artist.to_string(),
        _ => title.to_string(),
    }
}

/// La fecha y la hora, ya escritas.
#[inline(never)]
pub fn date_time(f: Format, date: &str, time: &str) -> String {
    match f {
        Format::TimeFirst => format!("{time} · {date}"),
        Format::Space => format!("{date} {time}"),
        Format::Comma => format!("{date}, {time}"),
        _ => format!("{date} · {time}"),
    }
}

/// Los datos de ejemplo, los mismos que la vista previa de Configuración.
pub const SAMPLE_SONG: Text = Text::new("Song title");
pub const SAMPLE_ARTIST: Text = Text::new("Artist");
pub const SAMPLE_BATTERY: u8 = 72;
pub const SAMPLE_DEVICE: u8 = 80;
/// Hechas y todas.
pub const SAMPLE_TASKS: (usize, usize) = (2, 5);

/// Lo de hoy en el ejemplo de un contador: tres quintos de su objetivo.
pub fn sample_count(c: &Counter) -> u32 {
    if c.is_water() {
        c.goal / 5 * 3
    } else {
        (c.goal * 3).div_ceil(5)
    }
}

/// `p` en el formato `f` con datos de ejemplo: lo que enseña su lista en
/// Configuración. La fecha es siempre la misma.
#[inline(never)]
pub fn example(p: Piece, f: Format, s: &Settings) -> Said {
    let focus = s.pomodoro.focus_min;
    let name = || crate::pomodoro::phase_name(&s.pomodoro, crate::pomodoro::Phase::Focus);
    let count = |id: u32| {
        s.counter(id).map_or(Said::default(), |c| {
            // Sin objetivo no hay tres quintos de nada.
            let n = if c.goal == 0 { 3 } else { sample_count(&c) };
            counter(f, &c, n)
        })
    };
    match p {
        Piece::Battery => battery(f, SAMPLE_BATTERY, ""),
        Piece::DeviceBattery => battery(f, SAMPLE_DEVICE, crate::t!("Headphones")),
        Piece::Water => count(WATER),
        Piece::Counter(id) => count(id),
        Piece::Tasks => tasks(f, SAMPLE_TASKS.0, SAMPLE_TASKS.1),
        Piece::Pomodoro => timer(f, crate::i18n::minutes(focus.into()), focus, name()),
        Piece::PomodoroSeconds => timer(f, crate::datetime::fmt_countdown(f64::from(focus) * 60.0), focus, name()),
        Piece::Song => Said::plain(song(f, SAMPLE_SONG.get(), SAMPLE_ARTIST.get())),
        Piece::DateTime => {
            let at = crate::datetime::LocalDateTime {
                year: 2026,
                month: 11,
                day: 3,
                hour: 18,
                minute: 55,
                second: 0,
            };
            let l = current();
            let date = l.closed_date(crate::datetime::Date::of(&at), crate::settings::DateFormat::Short);
            Said::plain(date_time(f, &date, &l.clock(&at, false)))
        }
        Piece::Resource(k) => {
            let mut units = s.resource_units();
            units.pieces[k as usize] = f;
            let form = Chip::example(k, units, None).and_then(|c| c.forms.into_iter().next());
            form.map_or(Said::default(), |form| Said {
                mark: if form.icon { Mark::Icon } else { Mark::None },
                text: form.text,
                ..Said::default()
            })
        }
        _ => Said::default(),
    }
}

const RING: Text = Text::ctx("shape", "Ring");

/// Lo que dice el formato en una lista, junto a su dibujo: su ejemplo o, si
/// solo es un anillo, su nombre.
pub fn sample_text(said: &Said) -> &str {
    if said.text.is_empty() {
        RING.get()
    } else {
        &said.text
    }
}

/// El formato escrito donde no se puede dibujar ("Todos los ajustes", el
/// buscador): "Icono · 42 %".
#[inline(never)]
pub fn label(p: Piece, f: Format, s: &Settings) -> String {
    let said = example(p, f, s);
    let text = sample_text(&said);
    match said.mark {
        Mark::Icon => format!("{} · {text}", crate::t!("Icon")),
        Mark::Ring if !said.text.is_empty() => format!("{} · {text}", RING.get()),
        _ => text.to_string(),
    }
}

#[cfg(test)]
#[path = "closed_formats_tests.rs"]
mod tests;
