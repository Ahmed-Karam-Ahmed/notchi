//! Los controles de la ventana de Configuración (spec de ajustes, 5.2; D107),
//! con la forma de los de Rusty Files y Windows 11 (D145) y sobre el mismo
//! `Ui` que el notch: interruptor, deslizador, lista desplegable, contador
//! (− y +), botón, fila y tarjeta.
//!
//! `Ctl` es lo que sobrevive entre fotogramas: el control con el foco del
//! teclado (su orden de dibujo), la tecla que le toca, las animaciones y la
//! lista desplegada. Cada control enfocable pide su turno con `focus`; el
//! anillo azul y la lista se pintan al final (`finish`), encima de todo.

use crate::activities::Lead;
use crate::gfx::TextStyle;
use crate::icons::Icon;
use crate::ui::{wid_n, CursorKind, FieldLook, Ui, WidgetId};
use notchi_core::geom::{Color, Point, Rect};
use notchi_core::settings_layout::{menu_scroll_to, menu_scrolled, menu_visible, step_value, CARD_R};
use notchi_core::settings_schema::Section;
use notchi_core::settings_search::jump;
use notchi_core::settings_theme::SettingsColors;
use std::collections::HashMap;

/// Lo que dura el deslizamiento de un interruptor o de un segmento (s).
const SLIDE_S: f32 = 0.15;
/// Mantener pulsado − o +: espera antes de repetir y ritmo de repetición (s).
const HOLD_DELAY: f64 = 0.45;
const HOLD_EVERY: f64 = 0.08;
/// Alto de cada opción de una lista desplegada.
const MENU_ITEM_H: f32 = 32.0;
/// Ancho de los dos botones, − y +, del contador.
const STEPPER_BTN_W: f32 = 88.0;
/// Radio de los botones y las listas (Fluent).
const BTN_R: f32 = 4.0;
/// Alto de los botones, las listas y el contador.
const BTN_H: f32 = 32.0;
/// Lo que dice el interruptor a su izquierda (la tabla lo usa también para
/// escribir su valor en otras filas).
use notchi_core::settings_schema::{OFF, ON};
/// Lo que espera "Restablecer toda la configuración" la segunda pulsación (s).
pub const ARM_S: f64 = 3.0;
/// Ancho que reserva el texto del interruptor en las filas de ancho fijo.
pub const SWITCH_LABEL_W: f32 = 84.0;
/// Lo más que puede ocupar: el armenio, con una letra ancha.
const SWITCH_LABEL_MAX: f32 = 104.0;

/// Una tecla para el control con el foco (D107): Espacio o Enter lo
/// activan; las flechas lo mueven (deslizador, segmentos, listas, contador).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtlKey {
    Activate,
    Prev,
    Next,
}

/// La línea de abajo del panel tras restablecer, importar o exportar: lo
/// hecho y, si se puede, "Deshacer" (los ajustes de antes y las claves que
/// cambió la acción; D166).
pub struct Notice {
    pub text: String,
    pub undo: Option<(notchi_core::settings::Settings, Vec<&'static str>)>,
}

/// Lo que la ventana pide a la app y no puede hacer ella: un diálogo de
/// archivo, que bombea mensajes y corre fuera del préstamo de la app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRequest {
    Export,
    Import,
    /// Mis skins (D180): exportar la de este número e importar una (con
    /// diálogo); guardar la de ahora encima de la de este número o como
    /// nueva, duplicar y eliminar (sin diálogo, la app escribe el archivo).
    ExportSkin(u32),
    ImportSkin,
    SaveSkin(Option<u32>),
    DuplicateSkin(u32),
    DeleteSkin(u32),
    /// Quitar todo del Estante y borrar el historial del portapapeles (D181),
    /// tras la segunda pulsación: lo hace la app, sin diálogo.
    ClearShelf,
    ClearClipboard,
    /// "Examinar…" en el editor de reglas (D186): la ruta de la cosa de este
    /// número.
    PickTarget(u8),
}

/// Lo que se pulsó en la bienvenida o en el aspecto nuevo (D182).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideAct {
    /// "Volver a ver la bienvenida": desde el primer paso.
    Start,
    Back,
    Next,
    /// Terminar, Saltar y Ahora no: cierran la ventana.
    Close,
    /// "Abrir Configuración", en el último paso.
    Settings,
    /// Poner el aspecto nuevo.
    Apply,
    /// Las novedades, desde Acerca de (D200).
    News,
    /// La lista completa, en GitHub.
    FullList,
}

impl FileRequest {
    /// Si abre un diálogo de Windows (corre fuera del préstamo de la app).
    pub fn has_dialog(self) -> bool {
        matches!(
            self,
            FileRequest::Export | FileRequest::Import | FileRequest::ExportSkin(_) | FileRequest::ImportSkin | FileRequest::PickTarget(_)
        )
    }
}

/// Una lista desplegada: la de qué control, dónde está su botón, sus
/// opciones y la elegida.
struct Popup {
    id: WidgetId,
    anchor: Rect,
    labels: Vec<String>,
    /// Lo que lleva delante cada opción; vacío, ninguna.
    pics: Vec<Option<Lead>>,
    selected: usize,
}

#[derive(Default)]
pub struct Ctl {
    /// El control con el foco del teclado, por su orden en el fotograma.
    focus: Option<usize>,
    /// Quién es el que tiene el foco: si aparecen o desaparecen controles
    /// antes que él, el foco lo sigue en vez de quedarse en su turno.
    focus_id: Option<WidgetId>,
    /// Sin control con el foco, por dónde iba el tabulador: el turno que
    /// vendría después de un campo de texto o de un control que ya no está.
    gap: Option<usize>,
    /// Cuántos controles enfocables tuvo el último fotograma.
    pub count: usize,
    /// La tecla pendiente para el control con el foco.
    pub key: Option<CtlKey>,
    /// Dónde quedó el control con el foco (para desplazar el panel hasta él).
    pub focus_rect: Option<Rect>,
    counter: usize,
    ring: Option<(Rect, f32)>,
    /// Posición animada (0 a 1, o el índice del segmento) de cada control.
    anim: HashMap<WidgetId, f32>,
    dt: f32,
    last_now: Option<f64>,
    /// La lista abierta este fotograma y la que se pinta al final.
    open: Option<WidgetId>,
    popup: Option<Popup>,
    /// Los dibujos de las opciones de la lista que se va a pintar; se los lleva.
    pub pics: Vec<Option<Lead>>,
    /// La opción elegida en la lista, que su control recoge en el siguiente.
    picked: Option<(WidgetId, usize)>,
    /// El − o + que se mantiene pulsado y cuándo vuelve a contar.
    hold: Option<(WidgetId, f64)>,
    size: (f32, f32),
    colors: Option<&'static SettingsColors>,
    /// Unos ajustes provisionales de este fotograma (un deslizador del
    /// cristal arrastrándose): la app dibuja el notch con ellos sin guardar
    /// (D133).
    pub preview: Option<notchi_core::settings::Settings>,
    /// Lo que se dibuja mientras está puesto no coge el foco (una fila
    /// atenuada por su dependencia).
    pub disabled: bool,
    /// Un enlace pulsado en este fotograma: la sección adonde ir y, si
    /// hay, la fila que hay que enseñar.
    pub goto: Option<(Section, Option<&'static str>)>,
    /// La fila que tiene que quedar a la vista tras un enlace, y dónde se
    /// pintó en este fotograma.
    pub reveal: Option<&'static str>,
    pub reveal_rect: Option<Rect>,
    /// Lo último hecho, con su "Deshacer"; dura hasta otra acción o hasta
    /// cerrar la ventana.
    pub notice: Option<Notice>,
    /// Un diálogo de archivo pedido en este fotograma.
    pub request: Option<FileRequest>,
    /// La skin guardada de la que sale la de ahora (D180): "Guardar" la
    /// sobrescribe. None, ninguna (se guarda como nueva).
    pub skin_from: Option<u32>,
    /// La primera opción a la vista de la lista abierta (las largas se
    /// desplazan, D171).
    menu_scroll: usize,
    /// Las muescas de rueda de este fotograma con la lista abierta: son
    /// suyas, no del panel de debajo.
    pub menu_wheel: f32,
    /// Una letra escrita con una lista enfocada o abierta: salta a la
    /// opción que empieza por ella.
    pub typed: Option<char>,
    /// El botón que espera su segunda pulsación y desde cuándo.
    pub armed: Option<(WidgetId, f64)>,
    /// Hay que volver a pintar dentro de `ARM_S` (el botón armado se
    /// desarma solo).
    pub wake: bool,
    /// Lo escrito en el filtro de "Todos los ajustes".
    pub all_filter: String,
    /// Se pinta la bienvenida: sin los › que llevan a otra sección.
    pub guiding: bool,
    /// El botón de la bienvenida pulsado en este fotograma.
    pub guide: Option<GuideAct>,
    /// El editor de reglas (D186).
    pub rules: super::sections::rules::RulesUi,
    /// La fase elegida en la lista del Pomodoro (D189).
    pub phase: usize,
    /// El contador elegido en la lista (D194).
    pub which: usize,
    /// Las regiones de Windows, si ya se pidieron (D195).
    pub regions: super::sections::formats::RegionsUi,
}

impl Ctl {
    /// Al empezar cada fotograma: los colores, la hora y el tamaño de la ventana.
    pub fn begin(&mut self, colors: &'static SettingsColors, now: f64, size: (f32, f32)) {
        self.colors = Some(colors);
        self.dt = self.last_now.map_or(0.0, |t| (now - t).clamp(0.0, 0.1) as f32);
        self.last_now = Some(now);
        self.size = size;
        self.counter = 0;
        self.ring = None;
        self.focus_rect = None;
        self.popup = None;
        self.preview = None;
        self.disabled = false;
        self.reveal_rect = None;
        if self.armed.is_some_and(|(_, t)| now - t >= ARM_S) {
            self.armed = None;
        }
    }

    /// La hora del fotograma.
    pub fn now(&self) -> f64 {
        self.last_now.unwrap_or(0.0)
    }

    /// El alto de la ventana (dp).
    pub fn view_h(&self) -> f32 {
        self.size.1
    }

    /// Si el foco del teclado cae en uno de los `n` controles siguientes: una
    /// fila fuera de la vista se pinta igual para que se vea su anillo.
    pub fn would_focus(&self, n: usize) -> bool {
        !self.disabled && self.focus.is_some_and(|f| f >= self.counter && f < self.counter + n)
    }

    /// Una fila que no se pinta (fuera de la vista) guarda el turno de sus
    /// `n` controles: el orden del tabulador no cambia al desplazar.
    pub fn skip_focus(&mut self, n: usize) {
        if !self.disabled {
            self.counter += n;
        }
    }

    pub fn c(&self) -> &'static SettingsColors {
        self.colors.unwrap_or(&notchi_core::settings_theme::LIGHT)
    }

    /// Tab o Mayús+Tab: el foco pasa al siguiente control (o al anterior).
    pub fn move_focus(&mut self, back: bool) {
        use notchi_core::settings_layout::{next_focus, resume_focus};
        self.focus = match (self.focus, self.gap) {
            (None, Some(gap)) => resume_focus(gap, self.count, back),
            (at, _) => next_focus(at, self.count, back),
        };
        self.focus_id = None;
        self.gap = None;
        self.open = None;
    }

    /// Si un control tiene el foco del teclado.
    pub fn has_focus(&self) -> bool {
        self.focus.is_some()
    }

    /// Nadie tiene el foco y el tabulador empieza de nuevo.
    pub fn clear_focus(&mut self) {
        self.focus = None;
        self.focus_id = None;
        self.gap = None;
    }

    /// Un campo de texto del panel. No entra en el orden del tabulador (las
    /// teclas son suyas), pero mientras se escribe en él guarda su sitio:
    /// Tab sigue por el control de después y no por el primero.
    #[allow(clippy::too_many_arguments)]
    pub fn text_field(&mut self, ui: &mut Ui, id: WidgetId, r: Rect, buf: &mut String, placeholder: &str, max: usize, look: &FieldLook) {
        ui.text_field_with(id, r, buf, placeholder, max, look);
        if ui.input.focused == Some(id) {
            self.gap = Some(self.counter);
        }
    }

    /// Si hay una lista abierta (Escape la cierra antes que la ventana).
    pub fn menu_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close_menu(&mut self) {
        self.open = None;
    }

    /// Si `id` tiene la lista abierta o el foco del teclado.
    pub fn attends(&self, id: WidgetId) -> bool {
        self.open == Some(id) || self.focus_id == Some(id)
    }

    /// La lista que se acaba de abrir tiene ahora `n` opciones: se pinta en el
    /// fotograma siguiente, con la elegida a la vista.
    pub fn menu_grew(&mut self, selected: usize, n: usize) {
        self.popup = None;
        self.menu_scroll = menu_scroll_to(0, selected, n);
    }

    /// El turno de un control enfocable: si tiene el foco, deja su anillo
    /// para el final y devuelve la tecla que le toca.
    fn focus(&mut self, id: WidgetId, r: Rect, radius: f32) -> (bool, Option<CtlKey>) {
        if self.disabled {
            return (false, None);
        }
        let i = self.counter;
        self.counter += 1;
        let mine = match self.focus_id {
            Some(f) => f == id,
            None => self.focus == Some(i),
        };
        if !mine {
            return (false, None);
        }
        self.focus = Some(i);
        self.focus_id = Some(id);
        self.ring = Some((r, radius));
        self.focus_rect = Some(r);
        (true, self.key.take())
    }

    /// Lleva la animación de `id` hacia `target` y devuelve dónde está.
    fn slide(&mut self, ui: &mut Ui, id: WidgetId, target: f32, span: f32) -> f32 {
        let pos = self.anim.entry(id).or_insert(target);
        let step = self.dt * span.max(1.0) / SLIDE_S;
        if (*pos - target).abs() <= step {
            *pos = target;
        } else {
            *pos += step * (target - *pos).signum();
            ui.request_anim();
        }
        *pos
    }

    /// El anillo de foco de Fluent, una raya del color del texto. Se pinta
    /// antes de lo que tapa el panel (el aviso de abajo), para no quedar
    /// encima de ello, y al final para lo demás.
    pub fn draw_ring(&mut self, ui: &mut Ui) {
        if let Some((r, radius)) = self.ring.take() {
            ui.c.stroke_rrect(r.inset(-3.0, -3.0), radius + 3.0, self.c().text, 2.0);
        }
    }

    /// Al terminar el fotograma: el anillo del foco y la lista desplegada,
    /// encima de todo lo demás.
    pub fn finish(&mut self, ui: &mut Ui) {
        self.count = self.counter;
        self.key = None;
        self.typed = None;
        // Al acabar el fotograma y no en cada contador: el de encima olvidaba
        // la pulsación del de debajo, que al soltar contaba otra vez (D267).
        if !ui.input.down {
            self.hold = None;
        }
        // El que tenía el foco ya no está (la skin eliminada, un "Usar" que
        // ya es "En uso"): el foco no salta a otro, que Espacio activaría;
        // Tab sigue por donde estaba.
        if self.focus.is_some() && self.focus_rect.is_none() {
            self.gap = self.focus.take();
            self.focus_id = None;
        }
        self.draw_ring(ui);
        if let Some(p) = self.popup.take() {
            self.draw_popup(ui, p);
        }
    }

    fn draw_popup(&mut self, ui: &mut Ui, p: Popup) {
        let c = self.c();
        // Fuera de la lista, un clic la cierra sin tocar lo de debajo.
        let all = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        if ui.interact(wid_n("set.menu.out", p.id), all, CursorKind::Arrow).clicked {
            self.open = None;
            ui.request_repaint();
            return;
        }
        let n = p.labels.len();
        let vis = menu_visible(n);
        self.menu_scroll = menu_scrolled(self.menu_scroll, std::mem::take(&mut self.menu_wheel), n);
        let first = self.menu_scroll;
        let w = p.anchor.w.max(160.0);
        let h = vis as f32 * MENU_ITEM_H + 8.0;
        let x = (p.anchor.right() - w).clamp(8.0, (self.size.0 - w - 8.0).max(8.0));
        // Debajo del botón si cabe; si no, encima.
        let below = p.anchor.bottom() + 4.0;
        let y = if below + h <= self.size.1 - 8.0 {
            below
        } else {
            (p.anchor.y - 4.0 - h).max(8.0)
        };
        let menu = Rect::new(x, y, w, h);
        ui.c.fill_rrect(menu.offset(0.0, 4.0).inset(-2.0, -2.0), 10.0, Color::rgba(0.0, 0.0, 0.0, 0.18));
        ui.c.fill_rrect(menu, 8.0, c.segment);
        ui.c.stroke_rrect(menu, 8.0, c.border, 1.0);
        if vis < n {
            // La barra fina de Fluent: dónde está la parte a la vista.
            let track = menu.inset(0.0, 6.0);
            let bar_h = (track.h * vis as f32 / n as f32).max(16.0);
            let bar_y = track.y + (track.h - bar_h) * first as f32 / (n - vis) as f32;
            ui.c.fill_rrect(Rect::new(menu.right() - 5.0, bar_y, 2.0, bar_h), 1.0, c.text2);
        }
        for (row, (i, label)) in p.labels.iter().enumerate().skip(first).take(vis).enumerate() {
            let r = Rect::new(menu.x + 4.0, menu.y + 4.0 + row as f32 * MENU_ITEM_H, menu.w - 8.0, MENU_ITEM_H);
            let resp = ui.interact(wid_n("set.menu.item", p.id ^ i as u64), r, CursorKind::Hand);
            if resp.hovered || i == p.selected {
                ui.c.fill_rrect(r, BTN_R, c.hover);
            }
            // La elegida, con la raya de énfasis de Fluent.
            if i == p.selected {
                ui.c.fill_rrect(Rect::new(r.x, r.center().y - 8.0, 3.0, 16.0), 1.5, c.selected);
            }
            let pic = pic_of(ui, &p.pics, i, r.x + 14.0, r.center().y, c);
            ui.c.text(
                label,
                Rect::new(r.x + 14.0 + pic, r.y, r.w - 20.0 - pic, r.h),
                &TextStyle::new(14.0).color(c.text),
            );
            if resp.clicked {
                self.picked = Some((p.id, i));
                self.open = None;
                ui.request_repaint();
            }
        }
    }
}

/// Lo que ocupa el dibujo de una opción, con su hueco.
pub const PIC_W: f32 = 22.0;

/// El dibujo de la opción `i`, si lleva, desde `x` y centrado en `y`; lo que
/// ocupa.
fn pic_of(ui: &mut Ui, pics: &[Option<Lead>], i: usize, x: f32, y: f32, c: &SettingsColors) -> f32 {
    let Some(Some(lead)) = pics.get(i) else { return 0.0 };
    lead.draw(ui, Rect::new(x, y - 7.5, 15.0, 15.0), Some(c.text));
    PIC_W
}

/// Un grupo de tarjetas: cada fila es su tarjeta, con el fondo y el borde
/// de las de Rusty Files (D145). `_r` es la caja del grupo.
pub fn card(ui: &mut Ui, _r: Rect, rows: &[Rect], c: &SettingsColors) {
    for row in rows {
        card_box(ui, *row, c);
    }
}

/// Una tarjeta suelta: fondo y borde de 1 dp.
pub fn card_box(ui: &mut Ui, r: Rect, c: &SettingsColors) {
    let radius = notchi_core::settings_layout::CARD_R;
    ui.c.fill_rrect(r, radius, c.card);
    ui.c.stroke_rrect(r.inset(0.5, 0.5), radius - 0.5, c.border, 1.0);
}

/// Una fila: icono monocromo (opcional, del color del texto, D145),
/// título y una línea de explicación debajo (dos si no cabe en una, D201).
/// Devuelve el hueco de la
/// derecha, de `ctl_w` de ancho, donde va su control; el texto ocupa el
/// resto.
#[inline(never)] // D178: una sola copia en el exe
pub fn row(ui: &mut Ui, r: Rect, icon: Option<Icon>, title: &str, subtitle: Option<&str>, ctl_w: f32, c: &SettingsColors) -> Rect {
    let mut x = r.x + 18.0;
    if let Some(ico) = icon {
        ui.c.icon(ico, Rect::new(x, r.center().y - 9.0, 18.0, 18.0), c.text);
        x += 18.0 + 16.0;
    }
    let right_w = ctl_w.min(r.w * 0.6);
    let text_w = (r.right() - right_w - 36.0 - x).max(40.0);
    let title_st = TextStyle::new(14.0).color(c.text);
    match subtitle {
        Some(sub) => {
            let st = TextStyle::new(12.0).color(c.text2);
            // (título, explicación): dónde empieza cada uno, y el alto de esta.
            let (ty, sy, sh, st) = if ui.c.fits(sub, &st, text_w) {
                (12.0, 33.0, 18.0, st)
            } else {
                (5.0, 26.0, 34.0, st.wrap())
            };
            // En la ventana más estrecha y con una letra ancha no hay sitio
            // para dos líneas de título: algo más pequeño.
            let mut title_st = title_st;
            if !ui.c.fits(title, &title_st, text_w) {
                title_st.size = 12.5;
            }
            ui.c.text(title, Rect::new(x, r.y + ty, text_w, 20.0), &title_st);
            ui.c.text(sub, Rect::new(x, r.y + sy, text_w, sh), &st);
        }
        None => {
            let st = if ui.c.fits(title, &title_st, text_w) {
                title_st
            } else {
                title_st.wrap()
            };
            ui.c.text(title, Rect::new(x, r.y, text_w, r.h), &st);
        }
    }
    Rect::new(r.right() - right_w - 18.0, r.y, right_w, r.h)
}

/// Lo que ocupa de verdad un control: es lo que reserva su fila, para que la
/// explicación de su izquierda tenga todo el resto.
pub fn switch_w(ui: &mut Ui) -> f32 {
    let st = TextStyle::new(14.0);
    let mut label = |t: &str| ui.c.measure(t, &st, SWITCH_LABEL_MAX).0;
    40.0 + 12.0 + label(&ON).max(label(&OFF)).ceil()
}

/// La lista mide lo que su opción más larga, para no bailar al cambiar.
#[inline(never)] // D178: una sola copia en el exe
pub fn dropdown_w(ui: &mut Ui, labels: &[&str], max: f32) -> f32 {
    let st = TextStyle::new(14.0);
    let widest = labels.iter().map(|l| ui.c.measure(l, &st, max).0).fold(0.0, f32::max);
    // max/min, no clamp: con menos sitio que el mínimo, clamp entra en pánico.
    (widest + 46.0).min(max).max(96.0)
}

#[inline(never)] // D178: una sola copia en el exe
pub fn stepper_w(ui: &mut Ui, label: &str, max: f32) -> f32 {
    let st = TextStyle::new(14.0).tabular();
    (STEPPER_BTN_W + 12.0 + ui.c.measure(label, &st, max).0.ceil()).min(max)
}

#[inline(never)]
pub fn button_w(ui: &mut Ui, label: &str) -> f32 {
    (ui.c.measure(label, &TextStyle::new(14.0), 400.0).0 + 24.0).max(80.0)
}

/// Ancho que reserva a la derecha una fila de enlace (su valor y ›).
pub const LINK_VALUE_W: f32 = 200.0;

/// Una fila de enlace: entera se pulsa (o Espacio con el foco) y lleva a
/// otra sección. A la derecha, el valor de la fila de destino y ›.
/// Devuelve si se pulsó.
#[allow(clippy::too_many_arguments)]
pub fn link_row(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, r: Rect, icon: Option<Icon>, title: &str, subtitle: &str, value: &str) -> bool {
    let c = ctl.c();
    let resp = ui.interact(id, r, CursorKind::Hand);
    let (_, key) = ctl.focus(id, r, CARD_R);
    if resp.hovered {
        ui.c.fill_rrect(r, CARD_R, c.hover);
    }
    // Un valor corto ("Sí", "10 MB") deja el resto al título.
    let value_w = ui.c.measure(value, &TextStyle::new(14.0), LINK_VALUE_W).0.ceil();
    let slot = row(ui, r, icon, title, Some(subtitle), (value_w + 28.0).min(LINK_VALUE_W), c);
    ui.c.icon(
        Icon::ChevronRight,
        Rect::new(slot.right() - 14.0, slot.center().y - 7.0, 14.0, 14.0),
        c.text2,
    );
    let st = TextStyle::new(14.0).color(c.text2).end();
    // Uno largo (las páginas en su orden) se parte en líneas.
    let value_w = slot.w - 26.0;
    let mut st = if ui.c.fits(value, &st, value_w) { st } else { st.wrap() };
    // Con todas las páginas, en algunos idiomas son más líneas de las que caben:
    // letra más pequeña y, si ni así, los primeros de la lista y "…". Enteros
    // están donde lleva la fila.
    let mut cut = String::new();
    if ui.c.measure(value, &st, value_w).1 > slot.h {
        st.size = 11.0;
        let mut kept = value;
        while ui.c.measure(if cut.is_empty() { value } else { &cut }, &st, value_w).1 > slot.h {
            let Some(end) = kept.rfind(", ") else { break };
            kept = &kept[..end];
            cut = format!("{kept}, …");
        }
    }
    let value = if cut.is_empty() { value } else { &cut };
    ui.c.text(value, Rect::new(slot.x, slot.y, value_w, slot.h), &st);
    resp.clicked || key == Some(CtlKey::Activate)
}

/// El interruptor de Fluent (40 × 20), pegado a la derecha de `slot`, con
/// "Activado" o "Desactivado" a su izquierda, como en Rusty Files. Devuelve
/// el valor nuevo al pulsarlo; la bola se desliza en 150 ms.
pub fn toggle_switch(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, on: bool) -> Option<bool> {
    let c = ctl.c();
    let r = Rect::new(slot.right() - 40.0, slot.center().y - 10.0, 40.0, 20.0);
    let label = Rect::new(r.x - 12.0 - SWITCH_LABEL_MAX, slot.y, SWITCH_LABEL_MAX, slot.h);
    // El texto también lo cambia, como en Windows; solo lo que ocupa, que a su
    // izquierda puede haber otro botón.
    let w = switch_w(ui);
    let resp = ui.interact(id, Rect::new(r.right() - w, r.y - 6.0, w, r.h + 12.0), CursorKind::Hand);
    let (_, key) = ctl.focus(id, r, r.h / 2.0);
    let flipped = resp.clicked || key == Some(CtlKey::Activate);
    let target = if on != flipped { 1.0 } else { 0.0 };
    let t = ctl.slide(ui, id, target, 1.0);
    let shown_on = on != flipped;
    ui.c.text(if shown_on { &ON } else { &OFF }, label, &TextStyle::new(14.0).color(c.text2).end());
    if t > 0.0 {
        ui.c.fill_rrect(r, r.h / 2.0, c.on.with_alpha(t));
    }
    if t < 1.0 {
        let hover = if resp.hovered { c.hover } else { Color::rgba(0.0, 0.0, 0.0, 0.0) };
        ui.c.fill_rrect(r, r.h / 2.0, hover);
        ui.c.stroke_rrect(r.inset(0.5, 0.5), r.h / 2.0 - 0.5, c.off.with_alpha(1.0 - t), 1.0);
    }
    let d = if resp.hovered { 14.0 } else { 12.0 };
    let kx = r.x + 4.0 + d / 2.0 + t * (r.w - 8.0 - d);
    let knob = Color::lerp(c.off, c.accent_text, t);
    ui.c.fill_circle(Point::new(kx, r.center().y), d / 2.0, knob);
    flipped.then_some(!on)
}

/// Un deslizador de `min` a `max` en pasos de `step` (`range`). Mientras se arrastra
/// enseña el valor bajo el ratón; lo devuelve al soltar (o con las flechas).
pub fn slider(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, value: f32, range: (f32, f32, f32)) -> Option<f32> {
    slider_live(ui, ctl, id, slot, value, range).done
}

/// Lo que da un deslizador en un fotograma: el valor provisional mientras se
/// arrastra (para la vista en directo del cristal, D133) y el que se entrega
/// al soltar o con las flechas, si cambió.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderOut {
    pub held: Option<f32>,
    pub done: Option<f32>,
}

/// `held`: bajo el ratón pulsado; `released`: donde se soltó; `keyed`: con
/// las flechas. Soltar acaba la vista previa; lo que no cambia `value` no se
/// entrega.
fn drag_outcome(held: Option<f32>, released: Option<f32>, keyed: Option<f32>, value: f32) -> SliderOut {
    SliderOut {
        held: held.filter(|_| released.is_none()),
        done: released.or(keyed).filter(|v| (v - value).abs() > f32::EPSILON),
    }
}

/// Como [`slider`], y además el valor mientras se arrastra.
pub fn slider_live(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, value: f32, range: (f32, f32, f32)) -> SliderOut {
    let (min, max, step) = range;
    let c = ctl.c();
    let track = Rect::new(slot.x + 12.0, slot.center().y - 2.0, slot.w - 24.0, 4.0);
    let hit = Rect::new(slot.x, slot.center().y - 14.0, slot.w, 28.0);
    let resp = ui.interact(id, hit, CursorKind::Hand);
    let (_, key) = ctl.focus(id, hit, 14.0);
    let snap = |v: f32| (((v - min) / step).round() * step + min).clamp(min, max);
    let at = |x: f32| snap(min + ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0) * (max - min));
    let held = if resp.pressed {
        ui.input.mouse.get().map(|m| at(m.x))
    } else {
        None
    };
    let released = ui.input.released.filter(|(rid, _)| *rid == id).map(|(_, p)| at(p.x));
    let keyed = match key {
        Some(CtlKey::Prev) => Some(snap(value - step)),
        Some(CtlKey::Next) => Some(snap(value + step)),
        _ => None,
    };
    let shown = held.or(released).or(keyed).unwrap_or(value);
    let f = if max > min { (shown - min) / (max - min) } else { 0.0 };
    // El deslizador de Fluent: pista de 4 dp y bola de 20 dp con el centro
    // de énfasis, que crece bajo el puntero.
    ui.c.fill_rrect(track, 2.0, c.off.with_alpha(0.55));
    ui.c.fill_rrect(Rect::new(track.x, track.y, track.w * f, track.h), 2.0, c.selected);
    let knob = Point::new(track.x + track.w * f, track.center().y);
    ui.c.fill_circle(knob, 10.0, c.segment);
    ui.c.stroke_circle(knob, 10.0, c.border, 1.0);
    let inner = if resp.pressed {
        5.0
    } else if resp.hovered {
        7.0
    } else {
        6.0
    };
    ui.c.fill_circle(knob, inner, c.selected);
    if held.is_some() {
        ui.request_anim();
    }
    drag_outcome(held, released, keyed, value)
}

/// Las opciones de una fila. En Rusty Files son una lista desplegable
/// (D145): el antiguo control segmentado de iOS se dibuja como `dropdown`,
/// con el ancho de la opción más larga para que no baile al cambiar.
pub fn segmented(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, labels: &[&str], selected: usize) -> Option<usize> {
    dropdown(ui, ctl, id, slot, labels, selected)
}

/// La lista desplegable de Rusty Files: un botón con el valor elegido y la
/// doble flecha; al pulsarlo abre las opciones encima de todo. Devuelve la
/// opción elegida.
pub fn dropdown(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, labels: &[&str], selected: usize) -> Option<usize> {
    let w = dropdown_w(ui, labels, slot.w.max(96.0));
    dropdown_in(ui, ctl, id, slot, w, labels, selected)
}

/// La lista con el ancho dado: una de cientos de opciones no se mide entera
/// en cada fotograma.
#[inline(never)]
pub fn dropdown_in(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, w: f32, labels: &[&str], selected: usize) -> Option<usize> {
    let c = ctl.c();
    let st = TextStyle::new(14.0).color(c.text);
    let label = labels.get(selected).copied().unwrap_or("");
    let r = Rect::new(slot.right() - w, slot.center().y - BTN_H / 2.0, w, BTN_H);
    let resp = ui.interact(id, r, CursorKind::Hand);
    let (focused, key) = ctl.focus(id, r, BTN_R);
    button_face(ui, r, resp.hovered || ctl.open == Some(id), resp.pressed, c);
    let pics = std::mem::take(&mut ctl.pics);
    let pic = pic_of(ui, &pics, selected, r.x + 12.0, r.center().y, c);
    ui.c.text(label, Rect::new(r.x + 12.0 + pic, r.y, w - 40.0 - pic, r.h), &st);
    // La doble flecha (arriba y abajo).
    let (ax, ay) = (r.right() - 16.0, r.center().y);
    for dir in [-1.0f32, 1.0] {
        let tip = Point::new(ax, ay + dir * 6.5);
        let a = Point::new(ax - 3.5, ay + dir * 3.0);
        let b = Point::new(ax + 3.5, ay + dir * 3.0);
        ui.c.line(a, tip, c.text2, 1.4);
        ui.c.line(tip, b, c.text2, 1.4);
    }
    let focused = focused || ctl.open == Some(id);
    if resp.clicked || key == Some(CtlKey::Activate) {
        ctl.open = if ctl.open == Some(id) { None } else { Some(id) };
        ctl.menu_scroll = menu_scroll_to(0, selected, labels.len());
        ui.request_repaint();
    }
    let n = labels.len();
    let mut out = match key {
        Some(CtlKey::Prev) if selected > 0 => Some(selected - 1),
        Some(CtlKey::Next) if selected + 1 < n => Some(selected + 1),
        _ => None,
    };
    // Una letra salta a la siguiente opción que empieza por ella.
    if focused {
        if let Some(i) = ctl.typed.take().and_then(|c| jump(labels, selected, c)) {
            out = Some(i);
        }
    }
    if let Some(i) = out {
        ctl.menu_scroll = menu_scroll_to(ctl.menu_scroll, i, n);
    }
    if ctl.open == Some(id) {
        ctl.popup = Some(Popup {
            id,
            anchor: r,
            labels: labels.iter().map(|s| s.to_string()).collect(),
            pics,
            selected,
        });
    }
    if let Some((pid, i)) = ctl.picked {
        if pid == id {
            ctl.picked = None;
            if i != selected {
                out = Some(i);
            }
        }
    }
    out
}

/// Un número (`label`, ya escrito con su unidad) y el contador − + de iOS,
/// de `min` a `max` en pasos de `step` (`range`). Mantener pulsado un botón
/// repite. Devuelve el valor nuevo, siempre dentro del rango.
pub fn stepper(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, value: u32, range: (u32, u32, u32), label: &str) -> Option<u32> {
    let c = ctl.c();
    let r = Rect::new(slot.right() - STEPPER_BTN_W, slot.center().y - BTN_H / 2.0, STEPPER_BTN_W, BTN_H);
    let (_, key) = ctl.focus(id, r, BTN_R);
    button_face(ui, r, false, false, c);
    let half = r.w / 2.0;
    ui.c.line(
        Point::new(r.x + half, r.y + 6.0),
        Point::new(r.x + half, r.bottom() - 6.0),
        c.border,
        1.0,
    );
    let mut out = match key {
        Some(CtlKey::Prev) => Some(step_value(value, false, range)),
        Some(CtlKey::Next) | Some(CtlKey::Activate) => Some(step_value(value, true, range)),
        _ => None,
    };
    for (i, (icon, up)) in [(Icon::Minus, false), (Icon::Plus, true)].into_iter().enumerate() {
        let br = Rect::new(r.x + i as f32 * half, r.y, half, r.h);
        let bid = wid_n("set.step", id ^ i as u64);
        let resp = ui.interact(bid, br, CursorKind::Hand);
        let next = step_value(value, up, range);
        let can = next != value;
        let now = ui.now;
        let held_here = ctl.hold.filter(|(h, _)| *h == bid);
        let due = held_here.is_some_and(|(_, at)| now >= at);
        let just = resp.pressed && ui.input.just_pressed;
        if can && stepper_fires(just, resp.pressed, resp.clicked, held_here.is_some(), due) {
            out = Some(next);
            if resp.pressed {
                ctl.hold = Some((bid, now + if just { HOLD_DELAY } else { HOLD_EVERY }));
            }
        }
        if resp.pressed && can {
            ui.c.fill_rrect(br.inset(2.0, 2.0), BTN_R, c.hover);
            ui.request_anim();
        } else if resp.hovered && can {
            ui.c.fill_rrect(br.inset(2.0, 2.0), BTN_R, c.hover);
        }
        let color = if can { c.text } else { c.text2.with_alpha(0.35) };
        ui.c.icon(icon, Rect::from_center(br.center(), 14.0, 14.0), color);
    }
    let st = TextStyle::new(14.0).color(c.text2).tabular().end();
    ui.c.text(label, Rect::new(slot.x, slot.y, r.x - slot.x - 12.0, slot.h), &st);
    out.filter(|v| *v != value)
}

/// Una opción con dibujo (las miniaturas de los estilos): se elige con un
/// clic, o con Espacio o Enter si tiene el foco; la elegida lleva el anillo
/// azul. Quien llama dibuja dentro de `r`. Devuelve si se eligió ahora.
pub fn choice_tile(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, r: Rect, selected: bool) -> bool {
    let c = ctl.c();
    let resp = ui.interact(id, r, CursorKind::Hand);
    let (_, key) = ctl.focus(id, r, 10.0);
    if selected {
        ui.c.stroke_rrect(r.inset(-3.5, -3.5), 11.0, c.selected, 2.0);
    } else if resp.hovered {
        ui.c.stroke_rrect(r.inset(-3.5, -3.5), 11.0, c.off.with_alpha(0.4), 1.0);
    }
    (resp.clicked || key == Some(CtlKey::Activate)) && !selected
}

/// Un botón de Fluent (fondo, borde y 4 dp de radio), como los de Rusty
/// Files ("Abrir", "Restablecer").
pub fn link_button(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, label: &str) -> bool {
    let c = ctl.c();
    let st = TextStyle::new(14.0).color(c.text);
    let w = button_w(ui, label).min(slot.w);
    let r = Rect::new(slot.right() - w, slot.center().y - BTN_H / 2.0, w, BTN_H);
    let resp = ui.interact(id, r, CursorKind::Hand);
    let (_, key) = ctl.focus(id, r, BTN_R);
    button_face(ui, r, resp.hovered, resp.pressed, c);
    ui.c.text(label, r, &st.center());
    resp.clicked || key == Some(CtlKey::Activate)
}

/// La cara de un botón de Fluent: fondo, un poco más claro bajo el puntero,
/// y borde de 1 dp.
fn button_face(ui: &mut Ui, r: Rect, hovered: bool, pressed: bool, c: &SettingsColors) {
    ui.c.fill_rrect(r, BTN_R, c.hover);
    if hovered || pressed {
        ui.c.fill_rrect(r, BTN_R, c.hover);
    }
    ui.c.stroke_rrect(r.inset(0.5, 0.5), BTN_R - 0.5, c.border, 1.0);
}

/// Un valor de solo lectura a la derecha de la fila (la versión).
#[inline(never)] // D178: una sola copia en el exe
pub fn value_text(ui: &mut Ui, slot: Rect, text: &str, c: &SettingsColors) {
    ui.c.text(text, slot, &TextStyle::new(14.0).color(c.text2).end());
}

/// Si un botón del contador cuenta en este fotograma: al pulsarlo, al
/// repetir mientras se mantiene, o al soltar un toque tan rápido (touchpad)
/// que el fotograma de la pulsación no llegó a verlo.
fn stepper_fires(just_pressed: bool, pressed: bool, clicked: bool, fired_on_press: bool, repeat_due: bool) -> bool {
    if pressed {
        just_pressed || repeat_due
    } else {
        clicked && !fired_on_press
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_tap_still_counts_once() {
        // Pulsación vista: cuenta al pulsar, no otra vez al soltar.
        assert!(stepper_fires(true, true, false, false, false));
        assert!(!stepper_fires(false, false, true, true, false));
        // Toque de touchpad: el botón subió antes del fotograma; queda el clic.
        assert!(stepper_fires(false, false, true, false, false));
        // Mantenido: solo cuando toca repetir.
        assert!(!stepper_fires(false, true, false, true, false));
        assert!(stepper_fires(false, true, false, true, true));
    }

    /// Un clic en el + de `which` con tres contadores en la sección, fotograma
    /// a fotograma como los pinta la ventana. `seen`: si dio tiempo a pintar
    /// el botón abajo.
    fn click_a_stepper(which: usize, seen: bool) -> u32 {
        let ids: Vec<WidgetId> = (0..3).map(|i| wid_n("prueba.contador", i)).collect();
        let slot = |i: usize| Rect::new(0.0, 40.0 * i as f32, 300.0, 32.0);
        let plus = wid_n("set.step", ids[which] ^ 1);
        let at = Point::new(300.0 - STEPPER_BTN_W / 4.0, slot(which).center().y);
        let mut ctl = Ctl::default();
        let mut value = 25;
        for (n, (down, just, clicked)) in [
            (true, true, false),
            (true, false, false),
            (false, false, true),
            (false, false, false),
        ]
        .into_iter()
        .enumerate()
        {
            if !seen && down {
                continue;
            }
            let input = crate::ui::Input {
                mouse: Some(at).into(),
                down,
                just_pressed: just,
                pressed_id: down.then_some(plus),
                clicked: clicked.then_some((plus, crate::ui::MouseButton::Left)),
                ..Default::default()
            };
            crate::paint_bench::paint_with(300, 120, input, |ui| {
                ctl.begin(&notchi_core::settings_theme::LIGHT, n as f64 * 0.025, (300.0, 120.0));
                for (i, id) in ids.iter().enumerate() {
                    if let Some(v) = stepper(ui, &mut ctl, *id, slot(i), value, (1, 120, 5), "25 min") {
                        assert_eq!(i, which);
                        value = v;
                    }
                }
                ctl.finish(ui);
            });
        }
        value
    }

    #[test]
    fn one_click_counts_once_in_every_stepper_of_a_section() {
        // El contador de encima olvidaba la pulsación del de debajo al soltar,
        // y el clic contaba otra vez: de 25 a 35.
        for which in 0..3 {
            assert_eq!(click_a_stepper(which, true), 30, "contador {which}");
            assert_eq!(click_a_stepper(which, false), 30, "contador {which}, toque rápido");
        }
    }

    /// Los controles de Configuración en una hoja, con `touch` en cada uno.
    fn sheet(ctl: &mut Ctl, (scale, dark): (f32, bool), touch: crate::paint_bench::Touch) -> crate::gfx::Gfx {
        use notchi_core::settings_theme::{DARK, LIGHT};
        let c = if dark { &DARK } else { &LIGHT };
        let (w, h) = (440.0, 520.0);
        let input = crate::ui::Input::default();
        crate::paint_bench::paint_window_at(scale, (w, h), input, |ui| {
            ui.c.fill_rect(Rect::new(0.0, 0.0, w, h), c.window);
            ctl.begin(c, 0.0, (w, h));
            let slot = |i: usize| Rect::new(20.0, 10.0 + 40.0 * i as f32, 400.0, 36.0);
            // Los que van pegados a la derecha de su hueco se señalan ahí.
            let end = |r: Rect| Point::new(r.right() - 10.0, r.center().y);
            for (i, on) in [false, true].into_iter().enumerate() {
                let (id, r) = (wid_n("hoja.interruptor", i as u64), slot(i));
                touch.aim(ui, id, end(r));
                toggle_switch(ui, ctl, id, r, on);
            }
            let (id, r) = (wid_n("hoja.deslizador", 0), slot(2));
            touch.aim(ui, id, r.center());
            slider(ui, ctl, id, r, 0.3, (0.0, 1.0, 0.05));
            let (id, r) = (wid_n("hoja.lista", 0), slot(3));
            touch.aim(ui, id, end(r));
            dropdown(ui, ctl, id, r, &["Oscuro", "Claro", "Automático"], 1);
            // El + y el − de dos contadores; el segundo, en su mínimo.
            for (i, value) in [25, 1].into_iter().enumerate() {
                let (id, r) = (wid_n("hoja.contador", i as u64 * 2), slot(4 + i));
                let x = r.right() - STEPPER_BTN_W * if i == 0 { 0.25 } else { 0.75 };
                touch.aim(ui, wid_n("set.step", id ^ (1 - i as u64)), Point::new(x, r.center().y));
                stepper(ui, ctl, id, r, value, (1, 120, 5), &format!("{value} min"));
            }
            let (id, r) = (wid_n("hoja.boton", 0), slot(6));
            touch.aim(ui, id, end(r));
            link_button(ui, ctl, id, r, "Restablecer");
            let (id, r) = (wid_n("hoja.enlace", 0), Rect::new(20.0, 296.0, 400.0, 64.0));
            card_box(ui, r, c);
            touch.aim(ui, id, r.center());
            link_row(
                ui,
                ctl,
                id,
                r,
                Some(Icon::Bell),
                "Avisos",
                "En Notificaciones y sonidos",
                "Activado",
            );
            for (i, chosen) in [false, true].into_iter().enumerate() {
                let (id, r) = (
                    wid_n("hoja.opcion", i as u64),
                    Rect::new(24.0 + 100.0 * i as f32, 376.0, 84.0, 50.0),
                );
                touch.aim(ui, id, r.center());
                ui.c.fill_rrect(r, 8.0, c.segment);
                choice_tile(ui, ctl, id, r, chosen);
            }
            let look = crate::settings_window::sections::field_look(ctl);
            for (i, text) in ["", "Café"].into_iter().enumerate() {
                let (id, r) = (
                    wid_n("hoja.campo", i as u64),
                    Rect::new(20.0 + 205.0 * i as f32, 440.0, 195.0, 30.0),
                );
                touch.aim(ui, id, r.center());
                ctl.text_field(ui, id, r, &mut text.to_string(), "Nombre", 20, &look);
            }
            let (id, r) = (wid_n("hoja.campo", 2), Rect::new(20.0, 480.0, 195.0, 30.0));
            touch.aim(ui, id, r.center());
            ui.input.focus_field(id, "Café", 20);
            // Sin pulsar: el arrastre movería el cursor.
            (ui.input.down, ui.input.pressed_id) = (false, None);
            ctl.text_field(ui, id, r, &mut "Café".to_string(), "Nombre", 20, &look);
            ui.blur();
            ctl.finish(ui);
        })
        .1
    }

    /// Quietos, con el puntero encima, pulsados y con el foco del teclado:
    /// solo con `NOTCHI_DUMP`.
    #[test]
    fn every_dump_of_the_controls_of_the_settings() {
        use crate::paint_bench::{dump, dumping, Touch};
        if !dumping() {
            return;
        }
        for (scale, dark) in [(1.0, false), (1.0, true), (1.5, false), (1.5, true)] {
            let what = format!("{}-{}", if dark { "oscuro" } else { "claro" }, scale * 100.0);
            for (touch, name) in Touch::ALL {
                let g = sheet(&mut Ctl::default(), (scale, dark), touch);
                dump(&g, &format!("controles-ajustes-{name}-{what}"));
            }
            let mut ctl = Ctl::default();
            sheet(&mut ctl, (scale, dark), Touch::Rest);
            for i in 0..ctl.count {
                // Tras el campo con el foco, el tabulador seguiría por su sitio.
                ctl.gap = None;
                ctl.move_focus(false);
                let g = sheet(&mut ctl, (scale, dark), Touch::Rest);
                dump(&g, &format!("controles-ajustes-foco{i}-{what}"));
            }
        }
    }

    #[test]
    fn slider_reports_while_held() {
        let out = drag_outcome(Some(0.5), None, None, 1.0);
        assert_eq!(out.held, Some(0.5));
        assert_eq!(out.done, None);
    }

    #[test]
    fn preview_ends_when_the_drag_ends() {
        // Al soltar: el valor se entrega y la vista previa se acaba.
        let out = drag_outcome(Some(0.7), Some(0.7), None, 1.0);
        assert_eq!(out.held, None);
        assert_eq!(out.done, Some(0.7));
        // Soltado donde estaba: ni se entrega ni queda vista previa.
        let out = drag_outcome(None, Some(1.0), None, 1.0);
        assert_eq!((out.held, out.done), (None, None));
        // Con las flechas: se entrega sin vista previa.
        let out = drag_outcome(None, None, Some(1.05), 1.0);
        assert_eq!((out.held, out.done), (None, Some(1.05)));
    }

    #[test]
    fn a_dimmed_row_never_takes_the_focus() {
        // Tres controles; el del medio, atenuado: el tabulador lo salta.
        let mut ctl = Ctl::default();
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        ctl.focus = Some(1);
        assert!(!ctl.focus(7, r, 4.0).0);
        ctl.disabled = true;
        assert!(!ctl.focus(7, r, 4.0).0, "atenuado: ni cuenta ni coge el foco");
        ctl.disabled = false;
        assert!(ctl.focus(7, r, 4.0).0, "el siguiente de verdad es el segundo");
        assert_eq!(ctl.counter, 2);
    }

    /// Un fotograma con estos controles, en orden; `text`, el turno ante el
    /// que hay un campo de texto con el cursor.
    fn frame(ctl: &mut Ctl, ids: &[WidgetId], text: Option<usize>) {
        crate::paint_bench::paint(200, 200, |ui| {
            ctl.begin(&notchi_core::settings_theme::LIGHT, 0.0, (200.0, 200.0));
            let r = Rect::new(10.0, 10.0, 20.0, 10.0);
            for i in 0..=ids.len() {
                if text == Some(i) {
                    ui.input.focus_field(99, "", 9);
                    ctl.text_field(ui, 99, r, &mut String::new(), "", 9, &FieldLook::NOTCH);
                }
                if let Some(id) = ids.get(i) {
                    ctl.focus(*id, r, 4.0);
                }
            }
            ctl.finish(ui);
        });
    }

    #[test]
    fn tab_from_a_text_field_goes_to_the_next_control() {
        for (back, expected) in [(false, 3), (true, 2)] {
            let mut ctl = Ctl::default();
            frame(&mut ctl, &[1, 2, 3, 4], Some(2));
            assert_eq!((ctl.focus, ctl.gap), (None, Some(2)));
            ctl.move_focus(back);
            frame(&mut ctl, &[1, 2, 3, 4], None);
            assert_eq!(ctl.focus_id, Some(expected));
        }
    }

    #[test]
    fn the_focus_follows_its_control_when_others_appear() {
        // Importar una skin añade cuatro botones antes de "Importar…".
        let mut ctl = Ctl::default();
        frame(&mut ctl, &[1, 2, 3], None);
        ctl.move_focus(true);
        frame(&mut ctl, &[1, 2, 3], None);
        assert_eq!((ctl.focus, ctl.focus_id), (Some(2), Some(3)));
        frame(&mut ctl, &[1, 2, 10, 11, 3], None);
        assert_eq!((ctl.focus, ctl.focus_id), (Some(4), Some(3)));
    }

    #[test]
    fn a_control_that_goes_away_leaves_its_place_and_no_focus() {
        let mut ctl = Ctl::default();
        frame(&mut ctl, &[1, 2, 3], None);
        ctl.move_focus(false);
        ctl.move_focus(false);
        frame(&mut ctl, &[1, 2, 3], None);
        assert_eq!(ctl.focus_id, Some(2));
        // Se elimina: Espacio no activa el que ocupa su sitio.
        frame(&mut ctl, &[1, 3], None);
        assert_eq!((ctl.focus, ctl.gap), (None, Some(1)));
        ctl.move_focus(false);
        frame(&mut ctl, &[1, 3], None);
        assert_eq!(ctl.focus_id, Some(3));
    }
}
