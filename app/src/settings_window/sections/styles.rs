//! Las baldosas de los estilos en Apariencia (D112) y, como complemento, la
//! de Rusty Files (D157): el bloque especial `Special::Styles` de la tabla.

use super::{paint_card, Env, Panel};
use crate::gfx::{TextStyle, Weight};
use crate::settings_window::controls::{choice_tile, Ctl};
use crate::ui::{wid, wid_n, Ui};
use notchi_core::geom::{Color, Rect};
use notchi_core::i18n::Text;
use notchi_core::settings::{Settings, Style};
use notchi_core::settings_layout::PAD;
use notchi_core::settings_schema::rusty_parts;
use notchi_core::t;

/// Aire sobre las miniaturas y bajo sus nombres.
const STYLE_PAD: f32 = 18.0;
/// Del borde de abajo de una miniatura al de su nombre.
const NAME_H: f32 = 26.0;

/// Los estilos con su nombre, en el orden de las baldosas.
const STYLES: [(Style, Text); 5] = [
    (Style::Classic, Text::new("Classic")),
    (Style::Smoke, Text::new("Smoked")),
    (Style::Frost, Text::new("Frosted")),
    (Style::Liquid, Text::new("Liquid")),
    (Style::Light, Text::new("Light")),
];

/// El nombre de un estilo, como en su baldosa.
pub(super) fn style_name(style: Style) -> &'static str {
    STYLES.iter().find(|(s, _)| *s == style).map_or("", |(_, t)| t.get())
}

/// Las miniaturas de los estilos (D112). Como complemento, la primera es
/// "Rusty Files" (D157): elegirla sigue su aspecto y enseña debajo las partes
/// que se pueden apagar (D382); elegir otra deja solo su material, y las demás
/// partes siguen (D481).
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let c = ctl.c();
    let addon = notchi_core::addon::running();
    let following = s.follows_rusty_material();
    let n = STYLES.len() + usize::from(addon);
    let gap = 12.0;
    let w = ((p.w - 2.0 * PAD - 36.0 - gap * (n - 1) as f32) / n as f32).min(110.0);
    let h = (w * 0.62).round();
    // El alto sale de las miniaturas: en la bienvenida el panel es más ancho
    // y con uno fijo los nombres tocaban el borde.
    let area = p.free_card(ui, ctl, STYLE_PAD + h + NAME_H + STYLE_PAD);
    let x0 = area.x + (area.w - (w * n as f32 + gap * (n - 1) as f32)) / 2.0;
    let tile = |i: usize| Rect::new(x0 + i as f32 * (w + gap), area.y + STYLE_PAD, w, h);
    let name_at = |ui: &mut Ui, r: Rect, name: &str, chosen: bool| {
        let weight = if chosen { Weight::Semibold } else { Weight::Regular };
        let st = TextStyle::new(12.0).weight(weight).color(c.text).center();
        ui.c.text(name, Rect::new(r.x - 6.0, r.bottom() + 8.0, r.w + 12.0, 18.0), &st);
    };
    if addon {
        let r = tile(0);
        if choice_tile(ui, ctl, wid("set.style.rusty"), r, following) {
            s.choose_rusty();
        }
        rusty_preview(ui, r, c.on);
        name_at(ui, r, "Rusty Files", following);
    }
    for (i, (style, name)) in STYLES.iter().enumerate() {
        let r = tile(i + usize::from(addon));
        let chosen = !following && s.style == *style;
        if choice_tile(ui, ctl, wid_n("set.style", i as u64), r, chosen) {
            s.choose_own_style(*style);
        }
        style_preview(ui, r, *style);
        name_at(ui, r, name, chosen);
    }
    if following {
        p.note(
            ui,
            ctl,
            t!("The notch follows Rusty Files' theme, accent colour and backdrop (glass, acrylic or solid). Your own style and glass here are kept for when you pick another one."),
        );
    } else if s.follows_rusty() {
        p.note(
            ui,
            ctl,
            t!("The notch's background is your own style; the rest still follows Rusty Files. Choose Rusty Files to use its background again, or turn everything off below to stop following it."),
        );
    }
    let parts = rusty_parts(s, env.live.rusty_look);
    if !parts.is_empty() {
        paint_card(ui, ctl, p, s, env, parts);
    }
}

/// La miniatura de "Rusty Files": el notch mitad oscuro y mitad claro, como
/// el tema que tenga, con la carátula del color de énfasis (D157).
fn rusty_preview(ui: &mut Ui, r: Rect, accent: Color) {
    ui.c.clip(r);
    ui.c.fill_rrect(r, 10.0, Color::hex(0x3A3D45));
    ui.c.fill_rrect(Rect::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h), 0.0, Color::hex(0xE6E8EC));
    let notch = Rect::new(r.x + r.w * 0.16, r.y, r.w * 0.68, r.h * 0.42);
    let rad = notch.h * 0.45;
    ui.c.fill_rrect(notch, rad, Color::black(1.0));
    let half = Rect::new(notch.x + notch.w * 0.5, notch.y, notch.w * 0.5, notch.h);
    ui.c.clip(half);
    ui.c.fill_rrect(notch, rad, Color::rgba(0.965, 0.965, 0.972, 1.0));
    ui.c.unclip();
    let art = Rect::new(notch.x + notch.h * 0.25, notch.y + notch.h * 0.22, notch.h * 0.56, notch.h * 0.56);
    ui.c.fill_rrect(art, 3.0, accent);
    let tx = art.right() + 5.0;
    ui.c.fill_rrect(Rect::new(tx, art.y + 1.0, notch.w * 0.42, 3.0), 1.5, accent.with_alpha(0.95));
    ui.c.fill_rrect(Rect::new(tx, art.y + 7.0, notch.w * 0.26, 3.0), 1.5, accent.with_alpha(0.6));
    ui.c.unclip();
}

/// La miniatura de un estilo: un fondo de colores como el del boceto y el
/// notch abierto encima, pintado como lo pinta ese estilo (D112).
fn style_preview(ui: &mut Ui, r: Rect, style: Style) {
    ui.c.clip(r);
    ui.c.fill_rrect(r, 10.0, Color::hex(0x4A3F7A));
    ui.c.fill_circle(
        notchi_core::geom::Point::new(r.x + r.w * 0.22, r.y + r.h * 0.55),
        r.h * 0.55,
        Color::hex(0xFF8A3D).with_alpha(0.9),
    );
    ui.c.fill_circle(
        notchi_core::geom::Point::new(r.x + r.w * 0.55, r.y + r.h * 0.95),
        r.h * 0.5,
        Color::hex(0x2FD3C0).with_alpha(0.8),
    );
    ui.c.fill_circle(
        notchi_core::geom::Point::new(r.x + r.w * 0.85, r.y + r.h * 0.4),
        r.h * 0.5,
        Color::hex(0x7B5CFF).with_alpha(0.85),
    );
    let notch = Rect::new(r.x + r.w * 0.16, r.y, r.w * 0.68, r.h * 0.42);
    let rad = notch.h * 0.45;
    let (fill, border, ink) = match style {
        Style::Classic => (Color::black(1.0), None, Color::white(1.0)),
        Style::Smoke => (Color::black(0.70), Some(Color::white(0.3)), Color::white(1.0)),
        Style::Frost => (Color::rgba(0.16, 0.14, 0.26, 0.82), Some(Color::white(0.18)), Color::white(1.0)),
        Style::Liquid => (Color::white(0.16), Some(Color::white(0.7)), Color::white(1.0)),
        Style::Light => (Color::rgba(0.965, 0.965, 0.972, 0.96), None, Color::rgba(0.11, 0.11, 0.118, 1.0)),
    };
    ui.c.fill_rrect(notch, rad, fill);
    if let Some(b) = border {
        ui.c.stroke_rrect(notch.inset(0.5, 0.5), rad, b, 1.0);
    }
    // La carátula y dos rayas de texto.
    let art = Rect::new(notch.x + notch.h * 0.25, notch.y + notch.h * 0.22, notch.h * 0.56, notch.h * 0.56);
    ui.c.fill_rrect(art, 3.0, Color::hex(0xFF8A3D));
    let tx = art.right() + 5.0;
    ui.c.fill_rrect(Rect::new(tx, art.y + 1.0, notch.w * 0.42, 3.0), 1.5, ink.with_alpha(0.95));
    ui.c.fill_rrect(Rect::new(tx, art.y + 7.0, notch.w * 0.26, 3.0), 1.5, ink.with_alpha(0.6));
    ui.c.unclip();
}
