//! Immediate-mode widgets on top of [`Canvas`].
//!
//! Pages call `ui.button(id, rect)` etc. while drawing; every interactive
//! region is recorded as a [`Hit`]. Mouse presses/releases from the window are
//! resolved against the previous frame's hits, so a click shows up as
//! `clicked == true` on the next frame (the app always repaints after input).

use crate::gfx::{Align, Canvas, TextStyle, Weight};
use crate::icons::Icon;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::memo::Memo;
use notchi_core::mirror::{Area, Flip};
use notchi_core::textedit::{cluster_starts, index_at_x, scroll_to_read, selection_spans, Motion, TextEdit};
use windows::Foundation::Numerics::Matrix3x2;

pub type WidgetId = u64;

/// Stable widget id from a string (FNV-1a). Out of line: every widget of
/// every page had its own copy of the loop (D178).
#[inline(never)]
pub fn wid(s: &str) -> WidgetId {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Widget id for the `n`-th item of a list.
#[inline(never)]
pub fn wid_n(s: &str, n: u64) -> WidgetId {
    wid(s) ^ n.wrapping_mul(0x9E3779B97F4A7C15)
}

/// Widget id for the part `s` of the `n`-th item under `parent`: the same as
/// `wid_n` of "{parent}{s}" without building that string each frame (O43).
pub fn wid_in(parent: WidgetId, s: &str, n: u64) -> WidgetId {
    let mut h = parent;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ n.wrapping_mul(0x9E3779B97F4A7C15)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
}

/// Una tecla para el campo de texto enfocado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyInput {
    Char(char),
    /// Ctrl+V: el texto del portapapeles (la app lo lee).
    Paste(String),
    Backspace,
    Delete,
    Enter,
    Escape,
    Up,
    Down,
    /// Flechas, Inicio y Fin; el `bool` es "con Mayús" (extiende la selección).
    Move(Motion, bool),
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+C.
    Copy,
    /// Ctrl+X.
    Cut,
}

/// El campo que tiene el teclado: su texto con cursor y selección, y cuánto
/// se ha desplazado el texto para que el cursor se vea.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldEdit {
    pub id: WidgetId,
    pub edit: TextEdit,
    pub scroll: f32,
    /// Las paradas del cursor y los grupos de DirectWrite del texto: se
    /// miden cuando el texto cambia, no dos veces por frame (O39).
    pub measures: Memo<String, Measures>,
}

/// Los colores de un campo de texto.
pub struct FieldLook {
    pub bg: Color,
    pub hover: Color,
    pub focus: Color,
    pub border: Color,
    pub text: Color,
    pub faint: Color,
    pub selection: Color,
    pub caret: Color,
}

impl FieldLook {
    /// El del notch: claro sobre negro.
    pub const NOTCH: FieldLook = FieldLook {
        bg: palette::SURFACE,
        hover: Color::white(0.1),
        focus: Color::white(0.13),
        border: Color::white(0.28),
        text: palette::TEXT,
        faint: palette::TEXT_FAINT,
        selection: Color::white(0.22),
        caret: Color::white(0.9),
    };
}

/// El texto de un campo, medido (`Canvas::char_stops`, `text_clusters`).
#[derive(Clone, Debug, PartialEq)]
pub struct Measures {
    /// Dónde puede ir el cursor: la x de cada frontera de carácter.
    stops: Vec<f32>,
    /// Dónde se ve cada carácter: su principio y su ancho.
    boxes: Vec<(f32, f32)>,
    /// El largo de cada grupo de letras.
    clusters: Vec<u16>,
    /// Se escribe de derecha a izquierda.
    rtl: bool,
}

impl Measures {
    #[inline(never)] // D178
    fn new(c: &mut Canvas, s: &str, st: &TextStyle) -> Measures {
        let (stops, boxes, rtl) = c.char_stops(s, st);
        Measures {
            stops,
            boxes,
            clusters: c.text_clusters(s, st),
            rtl,
        }
    }

    fn width(&self) -> f32 {
        self.stops.iter().copied().fold(0.0, f32::max)
    }
}

/// Lo que hay que deshacer con [`Ui::unturn`].
pub struct Turned {
    prev: Matrix3x2,
    x: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    Text,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub id: WidgetId,
    pub rect: Rect,
    pub cursor: CursorKind,
}

pub use pointer::Pointer;

mod pointer {
    use notchi_core::geom::{Point, Rect};
    use notchi_core::mirror::Flip;
    use std::cell::Cell;

    /// Lo que un frame hizo con el puntero, en su orden.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// Lo que sigue se dibuja vuelto alrededor de esta `x`.
        Turn(f32),
        /// Se preguntó si está dentro de esta caja, y qué se contestó.
        Asked(Rect, bool),
    }

    /// Dónde está el puntero, y qué miró de él el último frame: así un
    /// movimiento pide otro solo si saldría distinto ([`Pointer::shows`]).
    ///
    /// La posición es privada de este módulo. Al dibujar solo se llega a ella
    /// preguntando por una caja ([`Pointer::inside`]), que se apunta, o
    /// leyéndola ([`Pointer::get`]), que deja dicho que ese frame depende de
    /// cada punto: no hay lista de sitios que mantener.
    #[derive(Debug, Default)]
    pub struct Pointer {
        /// En la ventana (dp); `None` fuera del notch.
        at: Option<Point>,
        /// El mismo punto en lo que se está dibujando, que puede ir del revés.
        here: Option<Point>,
        /// Se vacía en cada frame sin soltar su memoria.
        steps: Vec<Step>,
        /// Alguien leyó la posición, o la cambió, a mitad del frame.
        raw: Cell<bool>,
        /// Entre [`Pointer::open`] y [`Pointer::close`].
        drawing: bool,
        /// En este frame se llegó a dibujar algo.
        drew: bool,
        /// Lo apuntado es de un frame entero.
        ready: bool,
        /// Hasta cuándo vale lo dibujado aunque nada cambie (`Ui::until`).
        until: f64,
    }

    impl From<Option<Point>> for Pointer {
        fn from(at: Option<Point>) -> Self {
            Pointer {
                at,
                here: at,
                ..Default::default()
            }
        }
    }

    fn turned(p: Point, x: f32) -> Point {
        Flip::NONE.about(x).point(p)
    }

    impl Pointer {
        pub fn set(&mut self, at: Option<Point>) {
            if self.drawing {
                self.raw.set(true);
            }
            (self.at, self.here) = (at, at);
        }

        /// El punto, en lo que se está dibujando (fuera de un frame, en la
        /// ventana). Dibujando, desde aquí cada movimiento pide frame: para
        /// saber si está sobre algo, `Ui::hovered`.
        pub fn get(&self) -> Option<Point> {
            if self.drawing {
                self.raw.set(true);
            }
            self.here
        }

        /// Empieza un frame; si ya había empezado, sigue.
        pub fn open(&mut self) {
            if !self.drawing {
                self.steps.clear();
                self.raw.set(false);
                self.here = self.at;
                self.until = f64::INFINITY;
                (self.drawing, self.drew, self.ready) = (true, false, false);
            }
        }

        pub(super) fn draw(&mut self) {
            self.open();
            self.drew = true;
        }

        /// Acaba el frame. Uno que no llegó a dibujar no deja nada que valga.
        pub(super) fn close(&mut self) {
            self.ready = self.drawing && self.drew;
            self.drawing = false;
            self.here = self.at;
        }

        /// Lo dibujado no se vio: el próximo movimiento pide frame.
        pub fn forget(&mut self) {
            self.ready = false;
        }

        pub(super) fn inside(&mut self, r: Rect) -> bool {
            let inside = self.here.is_some_and(|p| r.contains(p));
            self.steps.push(Step::Asked(r, inside));
            inside
        }

        pub(super) fn turn(&mut self, x: f32) {
            self.steps.push(Step::Turn(x));
            self.here = self.here.map(|p| turned(p, x));
        }

        pub(super) fn until(&mut self, t: f64) {
            self.until = self.until.min(t);
        }

        /// Si con el puntero en `p` (de la ventana) un frame saldría distinto
        /// del último, o no se sabe. Repite las cuentas de aquel frame: si
        /// todas las preguntas se contestan igual, el dibujo hace lo mismo.
        pub fn shows(&self, mut p: Point, now: f64) -> bool {
            !self.ready
                || self.raw.get()
                || now >= self.until
                || self.steps.iter().any(|s| match *s {
                    Step::Turn(x) => {
                        p = turned(p, x);
                        false
                    }
                    Step::Asked(r, inside) => r.contains(p) != inside,
                })
        }
    }
}

/// Input state owned by the app and shared with widgets.
#[derive(Debug, Default)]
pub struct Input {
    /// Cursor position in canvas DIPs (None when outside the island).
    pub mouse: Pointer,
    /// Left button is held.
    pub down: bool,
    /// Widget under the cursor when the button went down.
    pub pressed_id: Option<WidgetId>,
    /// The left button went down since the last frame (valid for one frame).
    pub just_pressed: bool,
    pub press_pos: Option<Point>,
    /// Click resolved on mouse-up (valid for exactly one frame).
    pub clicked: Option<(WidgetId, MouseButton)>,
    /// Widget that was held when the left button came up, and where it came
    /// up, even off the widget (a slider drag; valid for exactly one frame).
    pub released: Option<(WidgetId, Point)>,
    /// Mouse-wheel notches this frame (+ = away from user).
    pub wheel: f32,
    /// Keys typed while a text field has focus.
    pub keys: Vec<KeyInput>,
    /// Widget that owns keyboard focus.
    pub focused: Option<WidgetId>,
    /// El campo de texto enfocado, con su cursor y su selección.
    pub edit: Option<FieldEdit>,
    /// Mayús estaba pulsada en la última pulsación del ratón.
    pub shift: bool,
    /// Ctrl estaba pulsado en la última pulsación del ratón.
    pub ctrl: bool,
    /// Texto que un campo copió o cortó; la app lo lleva al portapapeles
    /// tras el frame.
    pub copy_out: Option<String>,
    /// El cursor del campo enfocado (dp de la ventana), para colocar la
    /// ventana de composición del IME; la app lo recoge tras el frame.
    pub caret_rect: Option<Rect>,
}

impl Input {
    /// Called after each frame: one-shot inputs are consumed.
    pub fn end_frame(&mut self) {
        self.clicked = None;
        self.released = None;
        self.just_pressed = false;
        self.wheel = 0.0;
        self.keys.clear();
        self.mouse.close();
    }

    /// Da el teclado al campo `id` sin pulsarlo (Ctrl+F en Configuración),
    /// con el cursor al final de `text`.
    pub fn focus_field(&mut self, id: WidgetId, text: &str, max_chars: usize) {
        let mut edit = TextEdit::new(text, max_chars);
        edit.move_caret(Motion::End, false);
        self.focused = Some(id);
        self.edit = Some(FieldEdit {
            id,
            edit,
            scroll: 0.0,
            measures: Memo::default(),
        });
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Resp {
    pub hovered: bool,
    /// Held down on this widget.
    pub pressed: bool,
    pub clicked: bool,
    /// While pressed: distance moved since the press (DIPs).
    pub drag: Option<(f32, f32)>,
}

/// What a seekable [`Ui::progress_bar`] did this frame (fractions 0..=1).
#[derive(Clone, Copy, Debug, Default)]
pub struct Scrub {
    /// Held down: where the pointer is along the bar.
    pub held: Option<f32>,
    /// Let go: where to seek.
    pub released: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TextInputResp {
    pub focused: bool,
    pub submitted: bool,
    pub cancelled: bool,
    pub changed: bool,
}

/// The button system: two heights and three looks.
#[allow(dead_code)] // solo en los tests de la píldora
pub const PILL_SMALL: f32 = 28.0;
#[allow(dead_code)] // solo en los tests de la píldora
pub const PILL_REGULAR: f32 = 34.0;

/// Lo que queda libre entre un rótulo y cada borde de su píldora (dp).
const PILL_EDGE: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PillStyle {
    /// Secondary utility (Clear, Undo, …): neutral fill, dim label that brightens on hover.
    Utility,
    /// A page action: neutral fill, full-white label.
    Neutral,
    /// The page's one primary action: accent at 0.20 fill, accent label.
    Primary(Color),
    /// A utility capsule whose label is in an accent colour (e.g. "Undo").
    UtilityAccent(Color),
    /// Una acción que ahora no se puede hacer: fondo neutro quieto y la
    /// etiqueta atenuada (anterior o siguiente sin otra canción).
    Disabled,
}

pub struct Ui<'a, 'g> {
    pub c: &'a mut Canvas<'g>,
    pub input: &'a mut Input,
    pub hits: &'a mut Vec<Hit>,
    /// Monotonic seconds.
    pub now: f64,
    repaint: bool,
    animating: bool,
    live: bool,
    live_fps: Option<f64>,
    wants_focus: Option<bool>,
    /// Lo que se dibuja mientras está puesto no responde: no deja zona ni
    /// se entera del puntero (las filas atenuadas de Configuración).
    pub inert: bool,
    /// De donde se dibuja a la ventana: las zonas y el cursor de texto se
    /// apuntan en la ventana.
    flip: Flip,
}

impl<'a, 'g> Ui<'a, 'g> {
    pub fn new(c: &'a mut Canvas<'g>, input: &'a mut Input, hits: &'a mut Vec<Hit>, now: f64) -> Self {
        input.mouse.draw();
        Self {
            c,
            input,
            hits,
            now,
            repaint: false,
            animating: false,
            live: false,
            live_fps: None,
            wants_focus: None,
            inert: false,
            flip: Flip::NONE,
        }
    }

    /// Lo que se dibuje en `r` hasta [`Ui::unturn`] es `s`: del revés o del
    /// derecho según el idioma (plan de internacionalización, 4.6). Es el
    /// único punto de reflejo: el dibujo, el ratón y las zonas van juntos, y
    /// quien dibuja sigue calculando de izquierda a derecha. Con un idioma de
    /// izquierda a derecha no hace nada.
    pub fn facing(&mut self, s: Area, r: Rect) -> Option<Turned> {
        let rtl = notchi_core::i18n::lang().rtl();
        #[cfg(test)]
        if rtl && !s.mirrors(rtl) {
            self.c.stays_upright(r);
        }
        self.turn(r, s.mirrors(rtl))
    }

    fn turn(&mut self, r: Rect, mirrored: bool) -> Option<Turned> {
        if self.c.mirrored() == mirrored {
            return None;
        }
        let x = r.center().x;
        let prev = self.c.turn(x);
        self.turn_input(x);
        Some(Turned { prev, x })
    }

    pub fn unturn(&mut self, t: Option<Turned>) {
        if let Some(t) = t {
            self.c.unturn(t.prev);
            self.turn_input(t.x);
        }
    }

    #[inline(never)]
    fn turn_input(&mut self, x: f32) {
        self.flip = self.flip.about(x);
        let i = &mut *self.input;
        let released = i.released.as_mut().map(|(_, p)| p);
        i.mouse.turn(x);
        for p in i.press_pos.iter_mut().chain(released) {
            *p = Flip::NONE.about(x).point(*p);
        }
    }

    /// Un punto de lo que se dibuja, en la ventana (como las zonas de `hits`).
    pub fn on_window(&self, p: Point) -> Point {
        self.flip.point(p)
    }

    /// Ask for one more frame (e.g. after a state change).
    pub fn request_repaint(&mut self) {
        self.repaint = true;
    }

    /// Ask for continuous frames while something moves (e.g. a lyric scroll).
    pub fn request_anim(&mut self) {
        self.animating = true;
    }

    /// Ask for slow ambient frames (~30 fps) while something drifts steadily,
    /// e.g. a progress bar while music plays. Paused when the screen is off.
    pub fn request_live(&mut self) {
        self.live = true;
        self.moves_alone();
    }

    /// Frames ambientales a `fps` como mucho (O7, O8): lo que se mueve
    /// despacio pide solo lo que necesita. Manda el mayor de lo pedido en el
    /// frame; sin ninguno, el ritmo de siempre (`ambient_fps`).
    pub fn request_live_fps(&mut self, fps: f64) {
        self.live = true;
        self.moves_alone();
        self.live_fps = Some(self.live_fps.map_or(fps, |f| f.max(fps)));
    }

    /// Un título en una línea que, si no cabe, se desplaza una vez: lleva
    /// `seconds` a la vista (D248). `None`, o ya pasado, quieto con "…" y sin
    /// pedir frames.
    #[inline(never)] // D178
    pub fn title(&mut self, s: &str, r: Rect, st: &TextStyle, seconds: Option<f64>) {
        use notchi_core::marquee::{step, Step, WAIT_FPS};
        let step = seconds.map_or(Step::Start(false), |t| {
            let w = self.c.measure(s, st, 10_000.0).0;
            step(t, if notchi_core::fit::fits(w, r.w) { 0.0 } else { w - r.w })
        });
        match step {
            Step::Start(waits) => {
                if waits {
                    self.request_live_fps(WAIT_FPS);
                }
                self.c.text(s, r, st);
            }
            Step::End(x) => {
                self.request_live_fps(WAIT_FPS);
                self.c.text_from(s, r, st, x);
            }
            Step::Moving(x) => {
                self.request_anim();
                self.c.text_from(s, r, st, x);
            }
        }
    }

    /// Lo que se dibuja cambia solo en `t` (de [`Ui::now`]) y nadie pide ese
    /// frame: quien mueve el puntero lo ve entonces, como si cada movimiento
    /// pintara. No despierta nada. Uno que ya pasó no cuenta.
    pub fn until(&mut self, t: f64) {
        if t >= self.now {
            self.input.mouse.until(t);
        }
    }

    /// Lo que se dibuja avanza solo (una barra, una letra, un ecualizador):
    /// mientras se vea, cada movimiento del puntero pinta, como si nadie se
    /// saltara ninguno (D606). No se cambia el ritmo de nada visible para
    /// ahorrar.
    pub fn moves_alone(&mut self) {
        // Ya, y no a la hora del frame: la de un frame puede ir por delante.
        self.input.mouse.until(f64::NEG_INFINITY);
    }

    /// Se dibuja cuántos minutos hace de algo de hace `age` segundos:
    /// [`Ui::until`] el minuto siguiente.
    pub fn counts_minutes(&mut self, age: f64) {
        self.until(self.now + 60.0 - age.rem_euclid(60.0));
    }

    pub fn live_requested(&self) -> bool {
        self.live
    }

    /// El ritmo que pidió `request_live_fps`, si alguien lo pidió.
    pub fn live_fps(&self) -> Option<f64> {
        self.live_fps
    }

    pub fn repaint_requested(&self) -> bool {
        self.repaint
    }

    pub fn anim_requested(&self) -> bool {
        self.animating
    }

    /// `Some(true)` = a text field wants keyboard focus, `Some(false)` = release it.
    pub fn focus_request(&self) -> Option<bool> {
        self.wants_focus
    }

    /// Si el puntero está sobre `r`. Moverlo solo pide un frame si alguna de
    /// estas respuestas cambia.
    pub fn hovered(&mut self, r: Rect) -> bool {
        self.input.mouse.inside(r)
    }

    /// Register an interactive region and get its state.
    pub fn interact(&mut self, id: WidgetId, r: Rect, cursor: CursorKind) -> Resp {
        if self.inert {
            return Resp::default();
        }
        // La zona de los puntos de página no se ve: no pisa nada.
        #[cfg(test)]
        if id != wid("hdr.dots") {
            self.c.saw("un control", r);
        }
        self.hits.push(Hit {
            id,
            rect: self.flip.rect(r),
            cursor,
        });
        let hovered = self.hovered(r);
        let pressed = self.input.down && self.input.pressed_id == Some(id);
        let clicked = self.input.clicked == Some((id, MouseButton::Left));
        let rclicked = self.input.clicked == Some((id, MouseButton::Right));
        if clicked || rclicked {
            self.repaint = true;
        }
        let drag = if pressed {
            match (self.input.press_pos, self.input.mouse.get()) {
                (Some(a), Some(b)) => Some((b.x - a.x, b.y - a.y)),
                _ => None,
            }
        } else {
            None
        };
        Resp {
            hovered,
            pressed,
            clicked,
            drag,
        }
    }

    /// Un interruptor: pista redondeada en `accent` si está activado, círculo
    /// blanco al lado que toca (sobre el azul, el color que diga el énfasis). Devuelve `true` al hacer clic (quien llama
    /// cambia el valor).
    #[inline(never)] // D178
    pub fn switch(&mut self, id: WidgetId, r: Rect, on: bool, accent: Color) -> bool {
        let resp = self.button(id, r);
        let track = if on {
            accent
        } else if resp.hovered {
            palette::SURFACE_HOVER
        } else {
            palette::TRACK
        };
        self.c.fill_rrect(r, r.h / 2.0, track);
        let d = r.h - 4.0;
        let x = if on { r.right() - 2.0 - d } else { r.x + 2.0 };
        let knob = if on && accent == palette::BLUE {
            palette::ON_BLUE
        } else {
            palette::ON_ACCENT
        };
        self.c.fill_rrect(Rect::new(x, r.y + 2.0, d, d), d / 2.0, knob);
        resp.clicked
    }

    /// Invisible clickable area.
    pub fn button(&mut self, id: WidgetId, r: Rect) -> Resp {
        self.interact(id, r, CursorKind::Hand)
    }

    /// Round icon button with hover/pressed background.
    pub fn icon_button(&mut self, id: WidgetId, r: Rect, icon: Icon, color: Color, icon_size: f32) -> Resp {
        let resp = self.button(id, r);
        let bg = if resp.pressed {
            palette::SURFACE_PRESSED
        } else if resp.hovered {
            palette::SURFACE_HOVER
        } else {
            Color::white(0.0)
        };
        if bg.a > 0.0 {
            self.c.fill_rrect(r, r.h.min(r.w) / 2.0, bg);
        }
        let ir = Rect::from_center(r.center(), icon_size, icon_size);
        let col = if resp.pressed { color.mul_alpha(0.8) } else { color };
        self.c.icon(icon, ir, col);
        resp
    }

    /// Filled capsule button with an optional leading icon.
    #[inline(never)] // D178
    #[allow(dead_code)] // la app pinta sus píldoras con las de más abajo; esta, solo en tests
    pub fn pill_button(&mut self, id: WidgetId, r: Rect, label: &str, icon: Option<Icon>, fill: Color, text: Color) -> Resp {
        let resp = self.button(id, r);
        let f = if resp.pressed {
            Color::lerp(fill, Color::white(1.0), 0.18)
        } else if resp.hovered {
            Color::lerp(fill, Color::white(1.0), 0.1)
        } else {
            fill
        };
        self.c.fill_rrect(r, r.h / 2.0, f);
        let st = TextStyle::new(12.5).weight(Weight::Semibold).color(text).center();
        match icon {
            Some(i) => {
                let (tw, _) = self.c.measure(label, &st, r.w);
                let total = 14.0 + if label.is_empty() { 0.0 } else { 5.0 + tw };
                let x = r.x + (r.w - total) / 2.0;
                self.c.icon(i, Rect::new(x, r.center().y - 7.0, 14.0, 14.0), text);
                if !label.is_empty() {
                    self.c.text(label, Rect::new(x + 19.0, r.y, tw + 2.0, r.h), &st.align(Align::Start));
                }
            }
            None => self.c.text(label, r, &st),
        }
        resp
    }

    /// Width a [`Ui::pill`] needs for `label` (and an optional icon).
    #[inline(never)] // D178
    pub fn pill_width(&mut self, label: &str, icon: bool, small: bool) -> f32 {
        let (size, isz, pad) = if small {
            (crate::gfx::ts::FOOTNOTE, 13.0, 12.0)
        } else {
            (crate::gfx::ts::BODY, 14.0, 16.0)
        };
        let tw = if label.is_empty() {
            0.0
        } else {
            self.c.measure(label, &TextStyle::new(size).weight(Weight::Semibold), 400.0).0
        };
        let iw = if icon {
            isz + if label.is_empty() { 0.0 } else { 6.0 }
        } else {
            0.0
        };
        (2.0 * pad + iw + tw).ceil()
    }

    /// Lo menos que mide una píldora pequeña sin apretar su rótulo (D201).
    pub fn pill_min(&mut self, label: &str) -> f32 {
        self.pill_width(label, false, true) - 2.0 * (12.0 - PILL_EDGE)
    }

    /// El ancho de una píldora pequeña que suele medir `usual`: ese si su
    /// rótulo cabe; si no, el que pide, con su aire (D201).
    pub fn pill_fit(&mut self, label: &str, usual: f32) -> f32 {
        if self.pill_min(label) > usual {
            self.pill_width(label, false, true)
        } else {
            usual
        }
    }

    /// Dos píldoras seguidas que se reparten el sitio según sus rótulos. Si ni
    /// encogidos caben, la primera crece hacia la izquierda, `more` dp como
    /// mucho: el texto de ese lado les cede sitio.
    pub fn pill_pair(&mut self, [a, b]: [Rect; 2], labels: [&str; 2], more: f32) -> [Rect; 2] {
        let need = labels.map(|l| self.pill_min(l));
        let edges = 2.0 * PILL_EDGE;
        let least = |i: usize| {
            let k = notchi_core::fit::least(crate::gfx::ts::FOOTNOTE, labels[i]);
            ((need[i] - edges) * k + edges + 1.0).ceil()
        };
        let least = [least(0), least(1)];
        let grow = (least[0] + least[1] - a.w - b.w).max(0.0).min(more);
        let a = Rect::new(a.x - grow, a.y, a.w + grow, a.h);
        // Sin sitio para los dos enteros, a cada uno lo que mide encogido.
        let ask = if need[0] + need[1] <= a.w + b.w { need } else { least };
        let [w, _] = notchi_core::fit::share([a.w, b.w], ask);
        let more = w - a.w;
        [Rect { w, ..a }, Rect::new(b.x + more, b.y, b.w - more, b.h)]
    }

    /// A capsule button from the button system. Height decides the size:
    /// `PILL_SMALL` (28) = 12 pt label / 13 icon, `PILL_REGULAR` (34) = 13 / 14.
    pub fn pill(&mut self, id: WidgetId, r: Rect, label: &str, icon: Option<Icon>, style: PillStyle) -> Resp {
        self.pill_with(id, r, label, icon, style, false)
    }

    /// [`Ui::pill`]; con `user`, lo que dice lo escribió el usuario: si no cabe
    /// se corta con "…" en vez de encogerse (D201).
    pub fn pill_with(&mut self, id: WidgetId, r: Rect, label: &str, icon: Option<Icon>, style: PillStyle, user: bool) -> Resp {
        let resp = self.button(id, r);
        let small = r.h <= 30.0;
        let (fill, text) = match style {
            PillStyle::Utility => {
                let f = if resp.pressed {
                    Color::white(0.22)
                } else if resp.hovered {
                    Color::white(0.15)
                } else {
                    palette::SURFACE
                };
                (
                    f,
                    if resp.hovered || resp.pressed {
                        palette::TEXT
                    } else {
                        palette::TEXT_DIM
                    },
                )
            }
            PillStyle::Neutral => {
                let f = if resp.pressed {
                    Color::white(0.22)
                } else if resp.hovered {
                    Color::white(0.15)
                } else {
                    palette::SURFACE
                };
                (f, palette::TEXT)
            }
            PillStyle::Primary(c) => {
                let a = if resp.pressed {
                    0.36
                } else if resp.hovered {
                    0.28
                } else {
                    0.20
                };
                (c.with_alpha(a), c)
            }
            PillStyle::UtilityAccent(c) => {
                let f = if resp.pressed {
                    Color::white(0.22)
                } else if resp.hovered {
                    Color::white(0.15)
                } else {
                    palette::SURFACE
                };
                (f, c)
            }
            PillStyle::Disabled => (palette::SURFACE, palette::DISABLED),
        };
        self.c.fill_rrect(r, r.h / 2.0, fill);
        let (size, isz) = if small {
            (crate::gfx::ts::FOOTNOTE, 13.0)
        } else {
            (crate::gfx::ts::BODY, 14.0)
        };
        let st = TextStyle::new(size).weight(Weight::Semibold).color(text).user_if(user);
        let tw = if label.is_empty() { 0.0 } else { self.c.measure(label, &st, r.w).0 };
        let iw = if icon.is_some() {
            isz + if label.is_empty() { 0.0 } else { 6.0 }
        } else {
            0.0
        };
        // Un rótulo más ancho que la píldora no se sale: ocupa lo que hay
        // entre sus curvas y ahí se encoge (D201).
        // Con una letra ancha de Rusty Files (D384), "+10" ocupa casi toda la
        // suya: dos o tres cifras no llegan a las curvas.
        let foreign = self.c.foreign_font();
        let edge = if foreign && label.chars().count() <= 3 { 1.0 } else { PILL_EDGE };
        let room = r.w - iw - 2.0 * edge;
        let x = r.x + (r.w - iw - tw.min(room)) / 2.0;
        let (tw, st) = if tw > room { (room, st.center()) } else { (tw + 2.0, st) };
        if let Some(i) = icon {
            self.c.icon(i, Rect::new(x, r.center().y - isz / 2.0, isz, isz), text);
        }
        if !label.is_empty() {
            self.c.text(label, Rect::new(x + iw, r.y, tw, r.h), &st);
        }
        resp
    }

    /// Mouse-wheel notches over `r` (consumed so only one widget scrolls).
    #[inline(never)] // D178
    pub fn wheel_in(&mut self, r: Rect) -> f32 {
        if self.hovered(r) && self.input.wheel != 0.0 {
            let w = self.input.wheel;
            self.input.wheel = 0.0;
            w
        } else {
            0.0
        }
    }

    /// Campo de texto de una línea (D54). Una pulsación lo enfoca y pone el
    /// cursor donde cae el ratón (con Mayús, extiende la selección);
    /// arrastrar selecciona. Con el foco atiende las teclas de `input.keys`:
    /// Enter avisa (`submitted`) y conserva el foco, Escape lo suelta
    /// (`cancelled`). Copiar y cortar dejan el texto en `input.copy_out`.
    pub fn text_field(&mut self, id: WidgetId, r: Rect, buf: &mut String, placeholder: &str, max_chars: usize) -> TextInputResp {
        self.text_field_with(id, r, buf, placeholder, max_chars, &FieldLook::NOTCH)
    }

    /// [`Ui::text_field`] con otros colores (la ventana de Ajustes, D126).
    pub fn text_field_with(
        &mut self,
        id: WidgetId,
        r: Rect,
        buf: &mut String,
        placeholder: &str,
        max_chars: usize,
        look: &FieldLook,
    ) -> TextInputResp {
        // Lo de dentro se mide de izquierda a derecha también en una página
        // del revés: solo cambia el lado al que se pega.
        let start = if self.c.mirrored() { Align::End } else { Align::Start };
        let turned = self.turn(r, false);
        let out = self.field(id, r, buf, (placeholder, start), max_chars, look);
        self.unturn(turned);
        out
    }

    fn field(
        &mut self,
        id: WidgetId,
        r: Rect,
        buf: &mut String,
        (placeholder, start): (&str, Align),
        max_chars: usize,
        look: &FieldLook,
    ) -> TextInputResp {
        let resp = self.interact(id, r, CursorKind::Text);
        let mut out = TextInputResp::default();
        let st = TextStyle::new(crate::gfx::ts::BODY).color(look.text).align(start);
        let inner = r.inset(10.0, 0.0);
        // Dónde empieza por la izquierda un texto de este ancho.
        let left = |width: f32| match start {
            Align::End => inner.x + (inner.w - width).max(0.0),
            _ => inner.x,
        };
        let had_focus = self.input.focused == Some(id) && self.input.edit.as_ref().is_some_and(|e| e.id == id);
        let press = field_press(resp.pressed, resp.clicked, self.input.just_pressed);
        if press && !had_focus {
            self.input.focused = Some(id);
            self.input.edit = Some(FieldEdit {
                id,
                edit: TextEdit::new(buf, max_chars.max(buf.chars().count())),
                scroll: 0.0,
                measures: Memo::default(),
            });
            self.wants_focus = Some(true);
        }
        let mut cancelled = false;
        if let Some(fe) = self.input.edit.as_mut().filter(|e| e.id == id && self.input.focused == Some(id)) {
            // El límite pudo cambiar con el campo abierto, y un texto de cuando
            // era mayor no se corta (D187).
            fe.edit.set_max(max_chars.max(buf.chars().count()));
            if fe.edit.text() != *buf {
                fe.edit.set_text(buf);
            }
            // Dónde puede ir el cursor: fuera de los emoji compuestos y en cada
            // letra de un texto de derecha a izquierda (D71, D76).
            let text = fe.edit.text();
            let c = &mut *self.c;
            let m = fe.measures.get(text.clone(), || Measures::new(c, &text, &st));
            let rtl = m.rtl;
            fe.edit.set_stops(cluster_starts(&text, &m.clusters));
            // El ratón: la pulsación pone el cursor donde se pulsó, el
            // arrastre selecciona hasta donde está.
            let at = if press {
                self.input.press_pos
            } else if resp.pressed {
                self.input.mouse.get()
            } else {
                None
            };
            // Uno largo se veía por su principio: si es árabe, el de la derecha.
            if press && !had_focus && rtl {
                fe.scroll = (m.width() - inner.w).max(0.0);
            }
            if let Some(at) = at {
                let idx = index_at_x(&m.stops, at.x - left(m.width()) + fe.scroll);
                if press {
                    fe.edit.place(idx, self.input.shift && had_focus);
                } else {
                    fe.edit.drag_to(idx);
                }
            }
            let keys = std::mem::take(&mut self.input.keys);
            let mut changed = false;
            // Un emoji compuesto llega letra a letra: las seguidas entran
            // juntas, y si no caben se cortan entre letras enteras.
            let mut run = String::new();
            for (i, k) in keys.iter().enumerate() {
                if fe.edit.needs_stops() && matches!(k, KeyInput::Backspace | KeyInput::Delete | KeyInput::Move(..)) {
                    // Lo cambió una tecla anterior de este mismo frame.
                    let stops = letter_starts(self.c, &fe.edit.text(), &st);
                    fe.edit.set_stops(stops);
                }
                match k {
                    KeyInput::Char(c) => run.push(*c),
                    KeyInput::Paste(s) => run.push_str(s),
                    KeyInput::Backspace => changed |= fe.edit.backspace(),
                    KeyInput::Delete => changed |= fe.edit.delete(),
                    KeyInput::Move(m, extend) => fe.edit.move_caret(m.reading(rtl), *extend),
                    KeyInput::SelectAll => fe.edit.select_all(),
                    KeyInput::Copy => {
                        let s = fe.edit.selected_text();
                        if !s.is_empty() {
                            self.input.copy_out = Some(s);
                        }
                    }
                    KeyInput::Cut => {
                        if let Some(s) = fe.edit.cut() {
                            self.input.copy_out = Some(s);
                            changed = true;
                        }
                    }
                    KeyInput::Enter => out.submitted = true,
                    KeyInput::Escape => cancelled = true,
                    KeyInput::Up | KeyInput::Down => {}
                }
                let more = matches!((k, keys.get(i + 1)), (KeyInput::Char(_), Some(KeyInput::Char(_))));
                if !more && matches!(k, KeyInput::Char(_) | KeyInput::Paste(_)) {
                    changed |= fe.edit.paste(&run, |s| letter_starts(self.c, s, &st));
                    run.clear();
                }
            }
            if changed {
                *buf = fe.edit.text();
                out.changed = true;
            }
            if !keys.is_empty() {
                self.repaint = true;
            }
        }
        if cancelled {
            out.cancelled = true;
            self.input.focused = None;
            self.input.edit = None;
            self.wants_focus = Some(false);
        }
        let focused = self.input.focused == Some(id) && self.input.edit.as_ref().is_some_and(|e| e.id == id);
        out.focused = focused;

        // Dibujo.
        let bg = if focused {
            look.focus
        } else if resp.hovered {
            look.hover
        } else {
            look.bg
        };
        self.c.fill_rrect(r, 9.0, bg);
        if focused {
            self.c.stroke_rrect(r, 9.0, look.border, 1.0);
        }
        let Some(fe) = self.input.edit.as_mut().filter(|_| focused) else {
            if buf.is_empty() {
                self.c.text(placeholder, inner, &st.color(look.faint));
            } else {
                // Uno que no cabe, pegado al lado por el que empieza, como con
                // el foco: al pulsarlo no se mueve.
                let rtl = notchi_core::bidi::is_rtl(buf, true, false);
                let side = if rtl { Align::End } else { Align::Start };
                let long = side != start && self.c.measure(buf, &st, 100_000.0).0 > inner.w;
                self.c.text(buf, inner, &st.user().align(if long { side } else { start }));
            }
            return out;
        };
        let text = fe.edit.text();
        let c = &mut *self.c;
        let m = fe.measures.get(text.clone(), || Measures::new(c, &text, &st));
        let content_w = m.width();
        let caret_x = m.stops[fe.edit.caret().min(m.stops.len() - 1)];
        fe.scroll = scroll_to_read(caret_x, fe.scroll, inner.w, content_w, m.rtl);
        let x0 = left(content_w) - fe.scroll;
        self.c.clip(inner);
        if let Some((a, b)) = fe.edit.selection() {
            for (x, w) in selection_spans(&m.boxes, a, b) {
                self.c.fill_rect(Rect::new(x0 + x, r.center().y - 9.0, w, 18.0), look.selection);
            }
        }
        if text.is_empty() {
            self.c.text(placeholder, inner, &st.color(look.faint));
        } else {
            // La holgura, al final del texto: así su principio no se mueve.
            let (x, side) = if m.rtl { (x0 - 4.0, Align::End) } else { (x0, Align::Start) };
            self.c.text(&text, Rect::new(x, r.y, content_w + 4.0, r.h), &st.user().align(side));
        }
        // Pegado al borde derecho no se sale del campo.
        let x = (x0 + caret_x + 0.5).min(inner.right() - 1.0);
        let cy = r.center().y;
        self.c.line(Point::new(x, cy - 8.0), Point::new(x, cy + 8.0), look.caret, 1.5);
        self.c.unclip();
        self.input.caret_rect = Some(self.flip.rect(Rect::new(x, cy - 8.0, 1.5, 16.0)));
        out
    }

    /// Horizontal progress bar. When `seekable` it can be clicked or dragged:
    /// while held it shows (and reports) the fraction under the pointer, and
    /// the release reports where to seek, even if the pointer slid off the bar.
    pub fn progress_bar(&mut self, id: WidgetId, r: Rect, progress: f32, fill: Color, seekable: bool) -> Scrub {
        let hit = Rect::new(r.x, r.y - 6.0, r.w, r.h + 12.0);
        let resp = if seekable { self.button(id, hit) } else { Resp::default() };
        let frac = |x: f32| if r.w > 0.0 { ((x - r.x) / r.w).clamp(0.0, 1.0) } else { 0.0 };
        let held = if resp.pressed {
            self.input.mouse.get().map(|m| frac(m.x))
        } else {
            None
        };
        let released = self
            .input
            .released
            .filter(|(rid, _)| seekable && *rid == id)
            .map(|(_, p)| frac(p.x));
        let thick = if (resp.hovered || held.is_some()) && seekable {
            r.h + 2.0
        } else {
            r.h
        };
        let bar = Rect::new(r.x, r.center().y - thick / 2.0, r.w, thick);
        self.c.fill_rrect(bar, thick / 2.0, palette::TRACK);
        let p = held.or(released).unwrap_or(progress).clamp(0.0, 1.0);
        if p > 0.0 {
            self.c
                .fill_rrect(Rect::new(bar.x, bar.y, (bar.w * p).max(thick), bar.h), thick / 2.0, fill);
        }
        if released.is_some() {
            self.repaint = true;
        }
        Scrub { held, released }
    }

    /// Release keyboard focus (e.g. after submitting).
    pub fn blur(&mut self) {
        if self.input.focused.is_some() {
            self.input.focused = None;
            self.input.edit = None;
            self.wants_focus = Some(false);
        }
    }
}

/// Dónde empieza cada letra entera de `s`, para borrar y cortar por ellas.
#[inline(never)] // D178
fn letter_starts(c: &mut Canvas, s: &str, st: &TextStyle) -> Vec<bool> {
    cluster_starts(s, &c.text_clusters(s, st))
}

/// Si un campo de texto se pulsó este frame: con el botón aún abajo, o con
/// un toque tan rápido (touchpad, lápiz) que el botón subió antes del frame
/// y solo queda el clic.
fn field_press(pressed: bool, clicked: bool, just_pressed: bool) -> bool {
    just_pressed && (pressed || clicked)
}

/// La tecla de un campo de texto enfocado (en el notch y en Ajustes).
pub fn map_key(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<KeyInput> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let k = match vk {
        VK_BACK => KeyInput::Backspace,
        VK_DELETE => KeyInput::Delete,
        VK_RETURN => KeyInput::Enter,
        VK_ESCAPE => KeyInput::Escape,
        VK_UP => KeyInput::Up,
        VK_DOWN => KeyInput::Down,
        VK_LEFT => KeyInput::Move(Motion::Left, shift),
        VK_RIGHT => KeyInput::Move(Motion::Right, shift),
        VK_HOME => KeyInput::Move(Motion::Home, shift),
        VK_END => KeyInput::Move(Motion::End, shift),
        VIRTUAL_KEY(0x41) if ctrl => KeyInput::SelectAll,
        VIRTUAL_KEY(0x43) if ctrl => KeyInput::Copy,
        VIRTUAL_KEY(0x58) if ctrl => KeyInput::Cut,
        _ => return None,
    };
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_id_is_the_id_of_the_joined_name() {
        assert_eq!(wid_in(wid("todo"), ".title", 7), wid_n("todo.title", 7));
        assert_ne!(wid_in(wid("todo"), ".title", 7), wid_in(wid("todo"), ".check", 7));
    }

    /// Un campo de `max` letras con `text`, el cursor al final, tras estas
    /// teclas en un mismo frame.
    fn typed(text: &str, max: usize, keys: Vec<KeyInput>) -> String {
        let mut input = Input::default();
        input.focus_field(7, text, max);
        input.keys = keys;
        let mut buf = text.to_string();
        crate::paint_bench::paint_with(200, 40, input, |ui| {
            ui.text_field(7, Rect::new(0.0, 0.0, 200.0, 26.0), &mut buf, "", max);
        });
        buf
    }

    #[test]
    fn several_keys_in_a_frame_keep_whole_letters() {
        use KeyInput::*;
        let heart = "\u{2764}\u{FE0F}";
        let two = format!("a{heart}{heart}");
        assert_eq!(typed(&two, 200, vec![Backspace, Backspace]), "a");
        assert_eq!(typed(&two, 200, vec![Char('b'), Backspace, Backspace]), format!("a{heart}"));
        let left = || Move(Motion::Left, false);
        assert_eq!(typed(&two, 200, vec![Backspace, left(), Char('b')]), format!("ab{heart}"));
        // Un emoji compuesto llega letra a letra: entero o nada.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let chars = |s: &str| s.chars().map(Char).collect::<Vec<_>>();
        assert_eq!(typed("abc", 6, chars(family)), "abc");
        assert_eq!(typed("a", 6, chars(family)), format!("a{family}"));
        assert_eq!(typed("abc", 6, chars("defgh")), "abcdef");
    }

    /// Pinta `f` en una página de 200×40 del revés.
    fn turned(input: Input, f: impl FnOnce(&mut Ui)) -> crate::gfx::Gfx {
        let page = Rect::new(0.0, 0.0, 200.0, 40.0);
        crate::paint_bench::paint_with(200, 40, input, |ui| {
            let t = ui.turn(page, true);
            assert!(ui.turn(page, true).is_none(), "ya lo está");
            f(ui);
            ui.unturn(t);
        })
        .1
    }

    fn mouse(x: f32) -> Input {
        Input {
            mouse: Some(Point::new(x, 10.0)).into(),
            ..Input::default()
        }
    }

    /// Los controles del notch en una hoja, quietos, con el puntero encima y
    /// pulsados: solo con `NOTCHI_DUMP`.
    #[test]
    fn every_dump_of_the_controls_of_the_notch() {
        use crate::paint_bench::{dump, dumping, paint_at, Touch};
        if !dumping() {
            return;
        }
        let page = Rect::new(0.0, 0.0, 420.0, 300.0);
        let sheet = |scale: f32, touch: Touch| {
            let (w, h) = ((page.w * scale) as i32, (page.h * scale) as i32);
            paint_at(96.0 * scale, w, h, Input::default(), |ui| {
                ui.c.fill_rect(page, Color::black(1.0));
                let mut id = 0;
                // Apunta al siguiente control, que se pinta en `r`.
                let mut next = |ui: &mut Ui, r: Rect| {
                    id += 1;
                    touch.aim(ui, id, r.center());
                    id
                };
                let styles = [
                    PillStyle::Utility,
                    PillStyle::Neutral,
                    PillStyle::Primary(palette::BLUE),
                    PillStyle::UtilityAccent(palette::BLUE),
                    PillStyle::Disabled,
                ];
                for (i, style) in styles.into_iter().enumerate() {
                    let x = 10.0 + 80.0 * i as f32;
                    let r = Rect::new(x, 10.0, 72.0, PILL_SMALL);
                    let n = next(ui, r);
                    ui.pill(n, r, "Vaciar", None, style);
                    let r = Rect::new(x, 46.0, 72.0, PILL_REGULAR);
                    let n = next(ui, r);
                    ui.pill(n, r, "Hoy", Some(Icon::Check), style);
                }
                for (i, icon) in [None, Some(Icon::Play)].into_iter().enumerate() {
                    let r = Rect::new(10.0 + 120.0 * i as f32, 90.0, 110.0, 30.0);
                    let n = next(ui, r);
                    ui.pill_button(n, r, "Empezar", icon, palette::BLUE, palette::TEXT);
                }
                for (i, icon) in [Icon::Prev, Icon::Play, Icon::Next].into_iter().enumerate() {
                    let r = Rect::new(260.0 + 40.0 * i as f32, 90.0, 32.0, 32.0);
                    let n = next(ui, r);
                    ui.icon_button(n, r, icon, palette::TEXT, 18.0);
                }
                for (i, (on, accent)) in [(false, palette::BLUE), (true, palette::BLUE), (true, palette::BREAK)]
                    .into_iter()
                    .enumerate()
                {
                    let r = Rect::new(10.0 + 60.0 * i as f32, 135.0, 40.0, 22.0);
                    let n = next(ui, r);
                    ui.switch(n, r, on, accent);
                }
                for (i, seekable) in [true, false].into_iter().enumerate() {
                    let r = Rect::new(210.0, 138.0 + 14.0 * i as f32, 200.0, 4.0);
                    let n = next(ui, r);
                    ui.progress_bar(n, r, 0.3, palette::BLUE, seekable);
                }
                for (i, text) in ["", "Comprar pan"].into_iter().enumerate() {
                    let r = Rect::new(10.0 + 205.0 * i as f32, 175.0, 195.0, 28.0);
                    let n = next(ui, r);
                    ui.text_field(n, r, &mut text.to_string(), "Nueva tarea", 40);
                }
                // Con el foco: vacío, con el cursor al final, y todo elegido.
                for (i, (text, keys)) in [("", vec![]), ("Comprar pan", vec![]), ("Comprar pan", vec![KeyInput::SelectAll])]
                    .into_iter()
                    .enumerate()
                {
                    let r = Rect::new(10.0 + 135.0 * i as f32, 215.0, 130.0, 28.0);
                    let n = next(ui, r);
                    ui.input.focus_field(n, text, 40);
                    ui.input.keys = keys;
                    // Sin pulsar: el arrastre movería la selección.
                    (ui.input.down, ui.input.pressed_id) = (false, None);
                    ui.text_field(n, r, &mut text.to_string(), "Nueva tarea", 40);
                    ui.blur();
                }
            })
            .1
        };
        for scale in [1.0, 1.5] {
            for (touch, name) in Touch::ALL {
                dump(&sheet(scale, touch), &format!("controles-notch-{name}-{}", scale * 100.0));
            }
        }
    }

    /// Un frame de `f` con el puntero en `at`, y la entrada como queda.
    fn after(input: &mut Input, at: Option<Point>, f: impl FnOnce(&mut Ui)) {
        let mut g = crate::gfx::Gfx::software(96.0, Default::default()).unwrap();
        g.set_surface(200, 40).unwrap();
        let full = windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 40,
        };
        input.mouse.set(at);
        let (mut c, mut hits) = (g.begin(full).unwrap(), Vec::new());
        f(&mut Ui::new(&mut c, input, &mut hits, 10.0));
        drop(c);
        g.end().unwrap();
        input.end_frame();
    }

    #[test]
    fn a_move_shows_only_when_an_answer_changes() {
        let p = |x: f32| Point::new(x, 10.0);
        let r = Rect::new(20.0, 0.0, 60.0, 20.0);
        let mut i = Input::default();
        assert!(i.mouse.shows(p(1.0), 10.0), "sin ningún frame no se sabe");
        // Sin puntero, entrar en la caja; con él fuera, igual.
        for at in [None, Some(p(5.0))] {
            after(&mut i, at, |ui| {
                ui.button(1, r);
            });
            for (x, shows) in [(19.9, false), (20.0, true), (79.9, true), (80.0, false)] {
                assert_eq!(i.mouse.shows(p(x), 10.0), shows, "{x}");
            }
        }
        after(&mut i, Some(p(30.0)), |ui| {
            ui.wheel_in(r);
        });
        assert!(!i.mouse.shows(p(79.0), 10.0) && i.mouse.shows(p(80.0), 10.0));
        // Lo que no responde no pregunta.
        after(&mut i, None, |ui| {
            ui.inert = true;
            ui.button(1, r);
        });
        assert!(!i.mouse.shows(p(30.0), 10.0));
    }

    #[test]
    fn a_move_over_what_is_mirrored_is_asked_where_it_is_seen() {
        let r = Rect::new(20.0, 0.0, 20.0, 20.0);
        let mut i = Input::default();
        after(&mut i, None, |ui| {
            let page = ui.turn(Rect::new(0.0, 0.0, 200.0, 40.0), true);
            ui.button(1, r);
            // Un bloque del derecho dentro, de 20 a 80: se ve de 120 a 180.
            let block = ui.turn(Rect::new(20.0, 0.0, 60.0, 20.0), false);
            ui.button(2, r);
            ui.unturn(block);
            ui.unturn(page);
            ui.button(3, Rect::new(0.0, 0.0, 10.0, 20.0));
        });
        let at: Vec<i32> = (0..200)
            .filter(|x| i.mouse.shows(Point::new(*x as f32 + 0.5, 10.0), 10.0))
            .collect();
        let want: Vec<i32> = (0..10).chain(120..140).chain(160..180).collect();
        assert_eq!(at, want);
    }

    #[test]
    fn reading_the_position_or_a_lost_frame_shows_every_move() {
        let p = |x: f32| Point::new(x, 10.0);
        let mut i = Input::default();
        after(&mut i, Some(p(5.0)), |ui| assert!(ui.input.mouse.get().is_some()));
        assert!(i.mouse.shows(p(5.0), 10.0));
        // Fuera del frame, leerla no cambia nada; el frame siguiente empieza de cero.
        after(&mut i, Some(p(5.0)), |_| {});
        assert!(i.mouse.get().is_some() && !i.mouse.shows(p(6.0), 10.0));
        i.mouse.forget();
        assert!(i.mouse.shows(p(6.0), 10.0));
        // Un frame que no llegó a dibujar.
        after(&mut i, Some(p(5.0)), |_| {});
        i.mouse.open();
        i.end_frame();
        assert!(i.mouse.shows(p(6.0), 10.0));
    }

    /// Lo que avanza solo (barra, letra, ecualizador, título que se desplaza,
    /// mascota) pide frames ambientales: con él a la vista cada movimiento
    /// pinta, como cuando todos pintaban (D606).
    #[test]
    fn what_moves_alone_shows_with_every_move() {
        let p = |x: f32| Point::new(x, 10.0);
        let alone: [fn(&mut Ui); 3] = [|ui| ui.request_live(), |ui| ui.request_live_fps(8.0), |ui| ui.moves_alone()];
        for f in alone {
            let mut i = Input::default();
            after(&mut i, Some(p(5.0)), f);
            assert!(i.mouse.shows(p(5.0), 10.0) && i.mouse.shows(p(6.0), 10.5));
            // Ya no se ve: vuelve a pintar solo lo que cambia.
            after(&mut i, Some(p(5.0)), |_| {});
            assert!(!i.mouse.shows(p(6.0), 10.5));
        }
    }

    #[test]
    fn what_expires_shows_with_the_next_move() {
        let p = Point::new(5.0, 10.0);
        let mut i = Input::default();
        // Los de `after` son a las 10. Lo que ya venció no cuenta.
        after(&mut i, Some(p), |ui| {
            [40.0, 12.0, 3.0, 0.0].map(|t| ui.until(t)).into_iter().collect()
        });
        assert!(!i.mouse.shows(p, 11.9) && i.mouse.shows(p, 12.0));
        after(&mut i, Some(p), |ui| ui.counts_minutes(3645.0));
        assert!(!i.mouse.shows(p, 24.9) && i.mouse.shows(p, 25.0));
        after(&mut i, Some(p), |_| {});
        assert!(!i.mouse.shows(p, 1e9));
    }

    #[test]
    fn a_mirrored_control_is_pressed_where_it_is_seen() {
        let r = Rect::new(20.0, 0.0, 60.0, 20.0);
        let seen = Rect::new(120.0, 0.0, 60.0, 20.0);
        for (x, over) in [(125.0, true), (175.0, true), (30.0, false), (185.0, false)] {
            let g = turned(mouse(x), |ui| assert_eq!(ui.interact(7, r, CursorKind::Hand).hovered, over, "{x}"));
            assert_eq!(g.zones[0].rect, seen);
            assert_eq!(g.things().next(), Some(("un control", seen)), "la zona, donde el dibujo");
        }
        // Lo de dentro que no se refleja, del derecho en el sitio del bloque.
        let block = Rect::new(20.0, 0.0, 60.0, 20.0);
        let g = turned(mouse(125.0), |ui| {
            let t = ui.turn(block, false);
            assert!(ui.interact(1, Rect::new(20.0, 0.0, 20.0, 20.0), CursorKind::Hand).hovered);
            assert!(!ui.interact(2, Rect::new(60.0, 0.0, 20.0, 20.0), CursorKind::Hand).hovered);
            ui.unturn(t);
            assert_eq!(ui.input.mouse.get().map(|p| p.x), Some(75.0));
        });
        let xs: Vec<f32> = g.zones.iter().map(|h| h.rect.x).collect();
        assert_eq!(xs, [120.0, 160.0]);
    }

    #[test]
    fn a_mirrored_slider_grows_to_the_left() {
        let bar = Rect::new(20.0, 8.0, 100.0, 4.0);
        let mut input = mouse(155.0);
        (input.down, input.pressed_id) = (true, Some(7));
        turned(input, |ui| {
            let held = ui.progress_bar(7, bar, 0.0, palette::BLUE, true).held.unwrap();
            assert!((held - 0.25).abs() < 0.01, "{held}");
        });
        let mut input = Input::default();
        input.released = Some((7, Point::new(105.0, 10.0)));
        turned(input, |ui| {
            let at = ui.progress_bar(7, bar, 0.0, palette::BLUE, true).released.unwrap();
            assert!((at - 0.75).abs() < 0.01, "{at}");
        });
    }

    #[test]
    fn only_what_points_somewhere_is_drawn_mirrored() {
        let r = Rect::new(20.0, 10.0, 20.0, 20.0);
        type Draw<'a> = &'a dyn Fn(&mut Canvas);
        // Las filas de la caja de 20×20 en x, a lo largo de y.
        let square = |g: &crate::gfx::Gfx, x: usize| -> Vec<Vec<i32>> {
            let (w, _, px) = g.pixels();
            (10..30)
                .map(|y| (x..x + 20).map(|x| px[(y * w as usize + x) * 4 + 3] as i32).collect())
                .collect()
        };
        let apart = |a: &[Vec<i32>], b: &[Vec<i32>]| -> i32 {
            let sum = a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).sum::<i32>();
            sum / 400
        };
        let looks = |f: Draw| {
            let (_, g) = crate::paint_bench::paint(200, 40, |ui| f(ui.c));
            let flat = square(&g, 20);
            let there = square(&turned(Input::default(), |ui| f(ui.c)), 160);
            let back: Vec<Vec<i32>> = flat.iter().map(|l| l.iter().rev().copied().collect()).collect();
            assert!(apart(&flat, &back) > 8, "no sirve de prueba: es simétrico");
            (apart(&there, &flat) < 3, apart(&there, &back) < 3)
        };
        for icon in [Icon::ChevronLeft, Icon::Volume, Icon::ListChecks] {
            assert_eq!(looks(&|c| c.icon(icon, r, palette::TEXT)), (false, true), "{icon:?}");
        }
        for icon in [Icon::Next, Icon::Prev, Icon::Play, Icon::Check, Icon::Music, Icon::Reset] {
            assert_eq!(looks(&|c| c.icon(icon, r, palette::TEXT)), (true, false), "{icon:?}");
        }
        assert_eq!(
            looks(&|c| c.ring(r.center(), 8.0, 3.0, 0.3, Color::white(0.0), palette::BLUE)),
            (true, false),
            "un anillo"
        );
    }

    /// Dónde queda el cursor (en la ventana) y el texto de un campo de 0 a
    /// 100 con `text`, tras `keys`, en una página del revés o no.
    fn caret(text: &str, back: bool, input: Input) -> (f32, String) {
        let mut input = input;
        let keys = std::mem::take(&mut input.keys);
        input.focus_field(7, text, 200);
        input.keys = keys;
        let mut buf = text.to_string();
        let mut x = 0.0;
        let field = Rect::new(0.0, 0.0, 200.0, 26.0);
        crate::paint_bench::paint_with(200, 40, input, |ui| {
            let t = ui.turn(field, back);
            ui.text_field(7, field, &mut buf, "", 200);
            ui.unturn(t);
            x = ui.input.caret_rect.unwrap().x;
        });
        (x, buf)
    }

    #[test]
    fn a_field_starts_at_the_side_of_the_language_and_each_text_reads_its_way() {
        let keys = |k: &[KeyInput]| Input {
            keys: k.to_vec(),
            ..Input::default()
        };
        let home = || keys(&[KeyInput::Move(Motion::Home, false)]);
        let end = || keys(&[]);
        let near = |a: f32, b: f32| (a - b).abs() < 2.0;
        // Vacío: a la izquierda, o a la derecha en una página del revés.
        assert!(near(caret("", false, end()).0, 10.0) && near(caret("", true, end()).0, 189.0));
        // Hebreo: el cursor del final, a la izquierda del texto.
        for back in [false, true] {
            let (first, last) = (caret("שלום", back, home()).0, caret("שלום", back, end()).0);
            assert!(last < first - 15.0, "{first} {last}");
            assert!(
                near(if back { first } else { last }, if back { 189.0 } else { 10.0 }),
                "{first} {last}"
            );
            let (first, last) = (caret("hola", back, home()).0, caret("hola", back, end()).0);
            assert!(first < last - 15.0, "{first} {last}");
            assert!(
                near(if back { last } else { first }, if back { 189.0 } else { 10.0 }),
                "{first} {last}"
            );
        }
        // Las flechas van a donde apuntan, escriba lo que escriba la página.
        for back in [false, true] {
            use KeyInput::*;
            let step = |m| keys(&[Move(Motion::Home, false), Move(m, false), Char('x')]);
            assert_eq!(caret("שלום", back, step(Motion::Left)).1, "שxלום");
            assert_eq!(caret("hola", back, step(Motion::Right)).1, "hxola");
        }
        // Y el clic cae en la letra que se ve.
        for back in [false, true] {
            for text in ["שלום", "hola"] {
                let (first, last) = (caret(text, back, home()).0, caret(text, back, end()).0);
                for (x, want) in [(first, 0), (last, 4), (first + (last - first) * 0.02, 0)] {
                    let mut input = mouse(x);
                    input.down = true;
                    input.press_pos = input.mouse.get();
                    input.pressed_id = Some(7);
                    input.just_pressed = true;
                    input.keys = vec![KeyInput::Char('_')];
                    let got = caret(text, back, input).1;
                    let at = got.chars().position(|c| c == '_').unwrap();
                    assert_eq!(at, want, "{text} {back} {x}: {got}");
                }
            }
        }
    }

    #[test]
    fn a_click_on_a_long_text_focuses_it_without_moving_it() {
        // Más largo que el campo: sin el foco se ve por donde empieza, y al
        // pulsarlo sigue ahí, con el cursor en la letra pulsada.
        let hebrew = "שלום לכל מי שקורא את השורה הארוכה הזאת עד הסוף";
        let field = Rect::new(0.0, 0.0, 200.0, 26.0);
        let show = |text: &str, back: bool, input: Input| {
            let mut buf = text.to_string();
            let mut caret = None;
            let (drawn, _) = crate::paint_bench::paint_with(200, 40, input, |ui| {
                let t = ui.turn(field, back);
                ui.text_field(7, field, &mut buf, "", 200);
                ui.unturn(t);
                caret = ui.input.caret_rect;
            });
            (drawn[0].ink, caret, buf)
        };
        for (text, rtl) in [(hebrew, true), ("Half the hills hold little light when it rains", false)] {
            for back in [false, true] {
                let still = show(text, back, Input::default()).0;
                let press = |x: f32| {
                    let mut input = mouse(x);
                    input.press_pos = input.mouse.get();
                    (input.down, input.just_pressed, input.pressed_id) = (true, true, Some(7));
                    input
                };
                let start = if rtl { 188.0 } else { 11.0 };
                let (ink, _, _) = show(text, back, press(start));
                let edge = |r: Rect| if rtl { r.right() } else { r.x };
                assert!((edge(ink) - edge(still)).abs() < 1.0, "{back} {text}: {still:?} {ink:?}");
                let mut typing = press(start);
                typing.keys = vec![KeyInput::Char('_')];
                assert_eq!(show(text, back, typing).2, format!("_{text}"), "{back}");
                // En medio, el cursor queda bajo el ratón.
                let at = show(text, back, press(100.0)).1.unwrap().x;
                assert!((at - 100.0).abs() < 8.0, "{back} {text}: {at}");
            }
        }
    }

    #[test]
    fn a_quick_tap_still_presses_a_field() {
        // Botón aún abajo en el frame de la pulsación.
        assert!(field_press(true, false, true));
        // Un toque de touchpad: el botón ya subió antes del frame; queda el clic.
        assert!(field_press(false, true, true));
        // Arrastrar (botón abajo, pulsación de un frame anterior) no es pulsar.
        assert!(!field_press(true, false, false));
        // Un clic que no empezó aquí.
        assert!(!field_press(false, false, true));
    }
}
