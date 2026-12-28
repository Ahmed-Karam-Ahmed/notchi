//! Lo que hay en cada sección de la ventana de ajustes (spec de ajustes,
//! 5.3; D108), pintado desde la tabla de `core::settings_schema` (D164): cada
//! sección recorre sus bloques de arriba abajo sobre un `Panel` (rótulos,
//! tarjetas, notas y filas especiales) y cambia una copia de los ajustes;
//! `draw` devuelve la copia si algo cambió. Las filas de una tarjeta se
//! pintan según su control; las especiales, con su código de `sections/`.

use super::controls::{card, card_box, dropdown_in, dropdown_w, link_button, link_row, Ctl, Notice, PIC_W, SWITCH_LABEL_W};
use super::Section;
pub use guide::{draw_footer, draw_guide, FOOTER_H};

mod all_settings;
mod counters;
pub mod formats;
mod glass_controls;
mod guide;
mod kit;
pub(super) mod news;
mod phases;
pub mod rules;
mod special;
mod styles;
use crate::activities::sample_format;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::ui::{wid, wid_n, FieldLook, Ui};
use kit::Line;
use notchi_core::closed_formats;
use notchi_core::closed_layout::Piece;
use notchi_core::counter::COUNTERS_MAX;
use notchi_core::displays::Connected;
use notchi_core::geom::Rect;
use notchi_core::pomodoro::PRESETS_MAX;
use notchi_core::settings::Settings;
use notchi_core::settings_edit::{put_back_counter, reset_section, undo, undo_preset, DELETED_COUNTER, ONE_PRESET};
use notchi_core::settings_layout::{lay_out, CardSpec, RowKind, CARD_GAP, PAD, ROW_GAP};
use notchi_core::settings_schema::{blocks, entry, piece_labels, section_keys, value_text, Block, Control, Entry, Glyph};
use notchi_core::settings_theme::SettingsColors;

/// Lo más que ocupa el control a la derecha de cada fila; las filas de la
/// tabla reservan solo lo que mide (`switch_w`, `dropdown_w`, `stepper_w`).
const SWITCH_W: f32 = 40.0 + 12.0 + SWITCH_LABEL_W;
const STEPPER_W: f32 = 240.0;
const SEGMENTED_W: f32 = 280.0;
const SLIDER_W: f32 = 200.0;
const LINK_W: f32 = 200.0;
const FIELD_W: f32 = 200.0;
/// Donde empieza la primera tarjeta, bajo el título de la sección.
const TOP: f32 = 84.0;
/// Alto de la línea de "Deshacer" sobre el pie del panel, y su margen.
pub const NOTICE_H: f32 = 44.0;
pub const NOTICE_GAP: f32 = 12.0;

/// El panel derecho mientras se dibuja: su borde izquierdo, su ancho y por
/// dónde va (ya con el desplazamiento restado).
struct Panel {
    x: f32,
    w: f32,
    y: f32,
    /// Si lo último fue una tarjeta: la nota se pega a ella; tras un
    /// rótulo va en su sitio.
    after_card: bool,
}

/// Dónde va el título de una pantalla.
fn title_rect(area: Rect, scroll: f32) -> Rect {
    Rect::new(area.x + PAD, 26.0 - scroll, area.w - 2.0 * PAD, 40.0)
}

impl Panel {
    /// Pinta el título de la pantalla, con `room` libre a su derecha, y empieza
    /// el panel debajo.
    fn titled(ui: &mut Ui, ctl: &Ctl, area: Rect, scroll: f32, title: &str, room: f32) -> Panel {
        let st = TextStyle::new(28.0).weight(Weight::Semibold).color(ctl.c().text);
        let head = title_rect(area, scroll);
        ui.c.text(title, Rect::new(head.x, head.y, head.w - room, head.h), &st);
        Panel {
            x: area.x,
            w: area.w,
            y: TOP - scroll,
            after_card: false,
        }
    }

    /// El alto de todo lo pintado, con sitio para la línea de "Deshacer".
    fn content_h(&self, ctl: &Ctl, scroll: f32) -> f32 {
        let h = self.y + scroll - CARD_GAP + PAD;
        if ctl.notice.is_some() {
            h + (NOTICE_H + NOTICE_GAP)
        } else {
            h
        }
    }

    /// Una tarjeta con estas filas; devuelve la caja de cada una.
    #[inline(never)] // la usan muchas: una sola copia en el exe
    fn card(&mut self, ui: &mut Ui, ctl: &Ctl, rows: &[RowKind]) -> Vec<Rect> {
        let spec = CardSpec {
            rows: rows.to_vec(),
            footer_lines: 0,
        };
        let (mut rows, boxes, _) = lay_out(&[spec], self.w, self.y);
        let rows: Vec<Rect> = rows.remove(0).into_iter().map(|r| r.offset(self.x, 0.0)).collect();
        let b = boxes[0].offset(self.x, 0.0);
        card(ui, b, &rows, ctl.c());
        self.y = b.bottom() + CARD_GAP;
        self.after_card = true;
        rows
    }

    /// Una fila suelta, pegada a la siguiente.
    #[inline(never)]
    fn one(&mut self, ui: &mut Ui, ctl: &Ctl) -> Rect {
        let r = self.card(ui, ctl, &[RowKind::Plain])[0];
        self.y = r.bottom() + 4.0;
        r
    }

    /// Una tarjeta de alto libre (el dibujo de los monitores, los estilos).
    fn free_card(&mut self, ui: &mut Ui, ctl: &Ctl, h: f32) -> Rect {
        let r = Rect::new(self.x + PAD, self.y, self.w - 2.0 * PAD, h);
        card_box(ui, r, ctl.c());
        self.y = r.bottom() + CARD_GAP;
        self.after_card = true;
        r
    }

    /// El rótulo de un grupo de tarjetas, en seminegrita como los de Rusty
    /// Files.
    #[inline(never)]
    fn header(&mut self, ui: &mut Ui, ctl: &Ctl, text: &str) {
        let st = TextStyle::new(14.0).weight(Weight::Semibold).color(ctl.c().text);
        ui.c.text(text, Rect::new(self.x + PAD + 2.0, self.y, self.w - 2.0 * PAD - 4.0, 20.0), &st);
        self.y += 28.0;
        self.after_card = false;
    }

    /// La nota gris debajo de la tarjeta anterior.
    #[inline(never)]
    fn note(&mut self, ui: &mut Ui, ctl: &Ctl, text: &str) {
        let st = TextStyle::new(12.0).color(ctl.c().text2).wrap().top();
        let w = self.w - 2.0 * PAD - 4.0;
        let h = ui.c.measure(text, &st, w).1;
        if self.after_card {
            self.y -= CARD_GAP - 8.0;
        }
        ui.c.text(text, Rect::new(self.x + PAD + 2.0, self.y, w, h + 2.0), &st);
        self.y += h + CARD_GAP;
        self.after_card = false;
    }
}

/// Lo que la ventana sabe del PC y no está en los ajustes.
pub struct Env<'a> {
    pub displays: &'a [Connected],
    pub devices: &'a [notchi_core::devices::Device],
    /// Mis skins (D180), leídas al abrir la ventana y tras cada cambio.
    pub skins: &'a [notchi_core::skin::SavedSkin],
    /// El énfasis de Windows, para "El de Windows" de los acentos.
    pub windows_accent: Option<u32>,
    /// Las listas de tareas, la batería y el cristal (D181).
    pub live: &'a super::Live,
}

/// Dibuja `section` en el panel `area` (desplazado `scroll`); devuelve los
/// ajustes cambiados, si los hay, y el alto de todo su contenido.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &mut Ui,
    ctl: &mut Ctl,
    area: Rect,
    scroll: f32,
    section: Section,
    settings: &Settings,
    env: &Env,
) -> (Option<Settings>, f32) {
    let mut s = settings.clone();
    let mut p = Panel::titled(ui, ctl, area, scroll, section.title(), 0.0);
    unsaved_card(ui, ctl, &mut p, &env.live.unsaved);
    draw_blocks(ui, ctl, &mut p, &mut s, env, blocks(section));
    // "Restablecer esta sección" (D166): lo de sus filas, a sus valores de
    // serie, con "Deshacer" en la línea de abajo.
    if !section_keys(section).is_empty() {
        let slot = Rect::new(p.x + PAD, p.y, p.w - 2.0 * PAD, 32.0);
        let label = notchi_core::t!("Reset this section");
        if link_button(ui, ctl, wid("set.reset_section"), slot, label) {
            let before = s.clone();
            let keys = reset_section(&mut s, section);
            set_reset_notice(ctl, before, keys);
        }
        p.y += 32.0 + CARD_GAP;
    }
    ((s != *settings).then_some(s), p.content_h(ctl, scroll))
}

/// Lo que no se está guardando (D390), encima de cualquier sección mientras
/// dure: qué archivos, por qué y qué se pierde.
fn unsaved_card(ui: &mut Ui, ctl: &Ctl, p: &mut Panel, files: &[String]) {
    if files.is_empty() {
        return;
    }
    let mut lines = vec![notchi_core::unsaved::title()];
    lines.extend(files.iter().map(String::as_str));
    lines.push(notchi_core::t!("Until this is fixed, what you change is lost when Notchi closes."));
    p.y = rules::text_card(ui, ctl, p, &lines, 0.0).bottom() + CARD_GAP;
}

/// Los bloques de una sección, o de un paso de la bienvenida (D182).
fn draw_blocks(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env, list: &[Block]) {
    for b in list {
        match *b {
            Block::Header(text) => p.header(ui, ctl, &text),
            Block::Note(text, when) => {
                if when.is_none_or(|f| f(s)) {
                    p.note(ui, ctl, &text);
                }
            }
            Block::Card(ids) => paint_card(ui, ctl, p, s, env, ids),
            Block::Special(kind, ids) => {
                let top = p.y;
                special::draw(ui, ctl, p, s, env, kind);
                // Un enlace a algo suyo lleva al bloque, con el alto que tiene
                // (como poco acaba en un hueco entre filas).
                if ctl.reveal.is_some_and(|id| ids.contains(&id)) {
                    ctl.reveal_rect = Some(Rect::new(p.x, top, p.w, (p.y - ROW_GAP - top).max(0.0)));
                }
            }
        }
    }
}

/// La línea de abajo tras restablecer: lo hecho y "Deshacer" si cambió algo.
/// Un restablecer que no cambia nada no tapa el "Deshacer" de antes.
pub fn set_reset_notice(ctl: &mut Ctl, before: Settings, keys: Vec<&'static str>) {
    if keys.is_empty() && ctl.notice.as_ref().is_some_and(|n| n.undo.is_some()) {
        return;
    }
    ctl.notice = Some(reset_notice(before, keys));
}

fn reset_notice(before: Settings, keys: Vec<&'static str>) -> Notice {
    if keys.is_empty() {
        return Notice {
            text: notchi_core::t!("Everything was already at its default.").to_string(),
            undo: None,
        };
    }
    Notice {
        text: notchi_core::tf!("Reset: {n} settings are back to their defaults.", n = keys.len()),
        undo: Some((before, keys)),
    }
}

/// Los resultados del buscador en el panel: una fila por ajuste, como las de
/// enlace; pulsarla (o Enter en el campo, `enter`, la primera) lleva a su
/// fila. Devuelve el alto del contenido.
#[allow(clippy::too_many_arguments)]
pub fn draw_results(ui: &mut Ui, ctl: &mut Ctl, area: Rect, scroll: f32, query: &str, settings: &Settings, env: &Env, enter: bool) -> f32 {
    let mut found = notchi_core::settings_search::search(query, settings, env.live.rusty_look);
    // Una fila que ahora no sale no se encuentra: no habría adonde ir.
    found.retain(|e| special::offered(e, settings, env));
    let title = notchi_core::tf!("Results ({n})", n = found.len());
    let mut p = Panel::titled(ui, ctl, area, scroll, &title, 0.0);
    if found.is_empty() {
        p.note(
            ui,
            ctl,
            &notchi_core::tf!("No setting matches \u{201c}{query}\u{201d}.", query = query.trim()),
        );
    } else {
        let kinds = vec![RowKind::TwoLine; found.len()];
        let rows = p.card(ui, ctl, &kinds);
        for (i, (e, r)) in found.iter().zip(rows).enumerate() {
            let title = e.title.text(settings);
            let sub = notchi_core::tf!("In {section}", section = e.home().title());
            let value = notchi_core::settings_edit::shown_value(e, settings);
            let clicked = link_row(
                ui,
                ctl,
                crate::ui::wid_n("set.search.hit", i as u64),
                r,
                e.icon.map(icon_of),
                &title,
                &sub,
                &value,
            );
            if clicked || (enter && i == 0) {
                ctl.goto = Some((e.home(), Some(e.id)));
            }
        }
    }
    p.content_h(ctl, scroll)
}

/// La línea de "Deshacer" (o el aviso de importar y exportar), quieta sobre
/// el pie del panel. Devuelve los ajustes deshechos si se pulsó "Deshacer".
pub fn draw_notice(ui: &mut Ui, ctl: &mut Ctl, area: Rect, settings: &Settings) -> Option<Settings> {
    let notice = ctl.notice.as_ref()?;
    let c = ctl.c();
    let r = Rect::new(area.x + PAD, area.bottom() - NOTICE_H - NOTICE_GAP, area.w - 2.0 * PAD, NOTICE_H);
    // Lo que queda debajo no responde.
    ui.interact(wid("set.notice.bg"), r, crate::ui::CursorKind::Arrow);
    ui.c.fill_rrect(r, notchi_core::settings_layout::CARD_R, c.segment);
    ui.c.stroke_rrect(r.inset(0.5, 0.5), notchi_core::settings_layout::CARD_R - 0.5, c.border, 1.0);
    let has_undo = notice.undo.is_some();
    let buttons_w = if has_undo { 150.0 } else { 40.0 };
    let st = TextStyle::new(13.0).color(c.text);
    let text = notice.text.clone();
    let text_w = r.w - buttons_w - 24.0;
    // Un aviso largo ocupa dos líneas (D201).
    let st = if ui.c.fits(&text, &st, text_w) { st } else { st.wrap() };
    ui.c.text(&text, Rect::new(r.x + 16.0, r.y, text_w, r.h), &st);
    let close = Rect::new(r.right() - 36.0, r.center().y - 12.0, 24.0, 24.0);
    let resp = ui.interact(wid("set.notice.close"), close, crate::ui::CursorKind::Hand);
    if resp.hovered {
        ui.c.fill_rrect(close, 4.0, c.hover);
    }
    ui.c.icon(Icon::Close, close.inset(5.0, 5.0), c.text2);
    if resp.clicked {
        ctl.notice = None;
        return None;
    }
    if has_undo {
        let slot = Rect::new(close.x - 112.0, r.y, 104.0, r.h);
        if link_button(ui, ctl, wid("set.notice.undo"), slot, notchi_core::t!("Undo")) {
            let mut notice = ctl.notice.take()?;
            let (before, keys) = notice.undo.as_ref()?;
            let mut s = settings.clone();
            let mut full = 0;
            if keys[..] == [ONE_PRESET] {
                if !undo_preset(&mut s, before) {
                    full = PRESETS_MAX;
                }
            } else if keys[..] != [DELETED_COUNTER] {
                undo(&mut s, before, keys);
            } else if let Some(at) = put_back_counter(&mut s, before) {
                ctl.which = at;
            } else if s.counters.len() >= COUNTERS_MAX {
                full = COUNTERS_MAX;
            }
            if full > 0 {
                // No cabe: el aviso dice por qué y sigue ahí.
                notice.text = notchi_core::tf!("There are already {n}: delete one to make room.", n = full);
                ctl.notice = Some(notice);
                return None;
            }
            return Some(s);
        }
    }
    None
}

/// Una tarjeta con las filas de `ids`; con explicación, con enlace o
/// atenuada (con su motivo), la fila lleva dos líneas.
fn paint_card(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env, ids: &[&str]) {
    let mut rows_of: Vec<&Entry> = ids.iter().filter_map(|id| entry(id)).collect();
    rows_of.retain(|e| special::offered(e, s, env));
    if rows_of.is_empty() {
        return;
    }
    let kinds: Vec<RowKind> = rows_of
        .iter()
        .map(|e| {
            let two = e.subtitle.is_some() || !e.enabled(s) || matches!(e.control, Control::Link(_)) || piece_note(e, s, env).is_some();
            if two {
                RowKind::TwoLine
            } else {
                RowKind::Plain
            }
        })
        .collect();
    let rows = p.card(ui, ctl, &kinds);
    for (e, r) in rows_of.into_iter().zip(rows) {
        if ctl.reveal == Some(e.id) {
            ctl.reveal_rect = Some(r);
        }
        paint_entry(ui, ctl, if e.part { under(r) } else { r }, e, s, env, own_sub);
    }
}

/// Lo que se mete una fila que es parte de la de encima: el icono y su hueco.
const PART_X: f32 = 34.0;

/// La fila `r`, metida bajo la de encima.
fn under(r: Rect) -> Rect {
    Rect::new(r.x + PART_X, r.y, r.w - PART_X, r.h)
}

/// Por qué no sale en el notch el recurso elegido en esta fila, si no sale.
#[inline(never)] // D178
fn piece_note(e: &Entry, s: &mut Settings, env: &Env) -> Option<&'static str> {
    let Control::Piece { field, .. } = e.control else { return None };
    let k = field(s).resource()?;
    if env.live.resources_gone.has(k) {
        Some(notchi_core::t!("This PC doesn't have it"))
    } else if s.saver_now(env.live.on_battery).resources {
        Some(notchi_core::t!("Hidden on battery power"))
    } else {
        None
    }
}

/// La explicación de una fila con estos ajustes. Es una función y no un texto
/// ya hecho porque la cifra de un deslizador cambia mientras se arrastra.
type SubText = fn(&Entry, &Settings) -> Option<String>;

/// La suya, la de la tabla.
fn own_sub(e: &Entry, s: &Settings) -> Option<String> {
    e.subtitle.map(|l| l.text(s))
}

/// Una fila de la tabla, con su texto a la izquierda (`sub` da la
/// explicación) y su control a la derecha. Si su dependencia está apagada
/// (plan, 5): a la vista, con el texto atenuado, el motivo debajo y el control
/// tapado, sin responder ni coger el foco.
fn paint_entry(ui: &mut Ui, ctl: &mut Ctl, r: Rect, e: &Entry, s: &mut Settings, env: &Env, sub: SubText) {
    let c = ctl.c();
    if e.enabled(s) {
        paint_control(ui, ctl, r, e, s, env, sub, None, c);
        return;
    }
    let why = e.needs.map(|n| n.why.text(s)).unwrap_or_default();
    let dim = SettingsColors { text: c.text2, ..*c };
    let (was_inert, was_disabled) = (ui.inert, ctl.disabled);
    ui.inert = true;
    ctl.disabled = true;
    let before = s.clone();
    let slot = paint_control(ui, ctl, r, e, s, env, sub, Some(&why), &dim);
    // Lo que no responde no cambia nada.
    *s = before;
    // Sin tapar el borde de arriba y de abajo de la tarjeta.
    ui.c.fill_rect(slot.inset(0.0, 2.0), c.card.with_alpha(0.6));
    ui.inert = was_inert;
    ctl.disabled = was_disabled;
}

/// El texto y el control de una fila; `why` sustituye a la explicación (`sub`) y
/// `c` da el color del texto. Devuelve el hueco del control.
#[allow(clippy::too_many_arguments)]
fn paint_control(
    ui: &mut Ui,
    ctl: &mut Ctl,
    r: Rect,
    e: &Entry,
    s: &mut Settings,
    env: &Env,
    sub: SubText,
    why: Option<&str>,
    c: &SettingsColors,
) -> Rect {
    let title = e.title.text(s);
    let subtitle = why.map(str::to_string).or_else(|| sub(e, s));
    let mut line = Line {
        icon: e.icon.map(icon_of),
        ..Line::new(r, wid(e.id), &title, subtitle.as_deref(), c)
    };
    match e.control {
        Control::Switch { get, set } => {
            if let Some(v) = line.switch(ui, ctl, get(s)) {
                set(s, v);
            }
        }
        Control::Choice { labels, get, set } => {
            if let Some(i) = line.list(ui, ctl, &labels(), SEGMENTED_W, get(s)) {
                set(s, i);
            }
        }
        Control::Piece { swap, field } => {
            let at = field(s).index(&s.counters);
            line.sub = line.sub.or(piece_note(e, s, env));
            if let Some(i) = line.list(ui, ctl, &piece_labels(s, swap), SEGMENTED_W, at) {
                *field(s) = Piece::from_index(i, &s.counters);
            }
        }
        Control::Format { field } => {
            let p = *field(s);
            let all = closed_formats::offered(p, s);
            let chosen = s.closed.formats.get(p);
            let at = all.iter().position(|f| *f == chosen).unwrap_or(0);
            let (pics, texts): (Vec<_>, Vec<_>) = all.iter().map(|f| sample_format(p, *f, s)).unzip();
            let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
            let more = if pics.iter().any(Option::is_some) { PIC_W } else { 0.0 };
            let w = (dropdown_w(ui, &texts, SEGMENTED_W) + more).min(SEGMENTED_W);
            let slot = line.place(ui, w);
            ctl.pics = pics;
            if let Some(i) = dropdown_in(ui, ctl, line.id, slot, w, &texts, at) {
                s.closed.formats.set(p, all[i]);
            }
        }
        Control::Stepper { range, get, set, label } => {
            if let Some(v) = line.count(ui, ctl, get(s), range(s), &label(s), STEPPER_W) {
                set(s, v);
            }
        }
        Control::Slider { range, get, set } => {
            let with = |v: f32| {
                let mut live = s.clone();
                set(&mut live, v);
                sub(e, &live)
            };
            if let Some(v) = line.slider(ui, ctl, get(s), range, &with).done {
                set(s, v);
            }
        }
        Control::Text { max, field, placeholder } => {
            let max = max(s);
            line.text(ui, ctl, FIELD_W, field(s), (placeholder(), max));
        }
        // Un enlace a la fila de su sitio (un ajuste, un sitio): enseña el
        // valor que tiene allí.
        Control::Link(to) => {
            let Some(t) = entry(to) else { return r };
            let sub = notchi_core::tf!("In {section}", section = t.section.title());
            if link_row(ui, ctl, line.id, r, line.icon, &title, &sub, &value_text(t, s)) {
                ctl.goto = Some((t.section, Some(t.id)));
            }
        }
        Control::Color { accent, field } => {
            let shown = special::swatch_color(e.id, s, env);
            special::color_field(ui, ctl, &mut line, wid_n(e.id, 1), accent, field(s), shown);
        }
        Control::Custom(kind) => special::custom_row(ui, ctl, r, e, kind, s, env),
        Control::Special => {}
    }
    line.slot
}

/// El icono de la app de cada `Glyph` de la tabla.
fn icon_of(g: Glyph) -> Icon {
    match g {
        Glyph::Battery => Icon::Battery,
        Glyph::Bell => Icon::Bell,
        Glyph::Bolt => Icon::Bolt,
        Glyph::CapsLock => Icon::CapsLock,
        Glyph::Clipboard => Icon::Clipboard,
        Glyph::Desktops => Icon::Desktops,
        Glyph::Drop => Icon::Drop,
        Glyph::Headphones => Icon::Headphones,
        Glyph::Keyboard => Icon::Keyboard,
        Glyph::ListChecks => Icon::ListChecks,
        Glyph::Music => Icon::Music,
        Glyph::Resources => Icon::Gauge,
        Glyph::Sun => Icon::Sun,
        Glyph::Timer => Icon::Timer,
        Glyph::Tray => Icon::Tray,
        Glyph::Volume => Icon::Volume,
        Glyph::Wifi => Icon::Wifi,
    }
}

/// Los colores de un campo de texto en Ajustes, con su tema (D126).
pub fn field_look(ctl: &Ctl) -> FieldLook {
    let c = ctl.c();
    FieldLook {
        bg: c.hover,
        hover: c.hover,
        focus: c.card,
        border: c.selected,
        text: c.text,
        faint: c.text2,
        selection: c.selected.with_alpha(0.3),
        caret: c.text,
    }
}
