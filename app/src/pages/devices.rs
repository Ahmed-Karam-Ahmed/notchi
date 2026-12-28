//! La página Dispositivos (spec de dispositivos, 6.2): una fila por
//! dispositivo con su icono, su nombre, su batería y si carga o desde cuándo
//! no contesta. De menos a más batería.

use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::Ui;
use notchi_core::datetime::LocalDateTime;
use notchi_core::devices::{seen_text, Device};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::shown_as::{ShownAs, Thing};

const EMPTY: Text = Text::new("No devices with a battery connected");
const OFF: Text = Text::new("Turn on battery reading in Settings > Devices");
const CHARGING: Text = Text::new("charging");

/// Primera fila (y del centro), alto de fila y filas por columna.
const ROW_Y: f32 = 52.0;
const ROW_H: f32 = 24.0;
const ROWS: usize = 3;
/// Márgenes de la página.
const LEFT: f32 = 30.0;
const RIGHT: f32 = 22.0;

pub fn draw(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let s = &st.settings.devices;
    let note = |ui: &mut Ui, text: &str| {
        let r = Rect::new(area.x + LEFT, area.y + ROW_Y - 10.0, area.w - LEFT - RIGHT, 20.0);
        ui.c.text(text, r, &TextStyle::new(12.0).color(palette::TEXT_DIM).center());
    };
    if !s.enabled {
        note(ui, &OFF);
        return;
    }
    let list = st.devices.visible(&s.hidden);
    if list.is_empty() {
        note(ui, &EMPTY);
        return;
    }
    let threshold = s.low_threshold;
    let two_cols = list.len() > ROWS;
    let col_w = if two_cols {
        (area.w - LEFT - RIGHT) / 2.0
    } else {
        area.w - LEFT - RIGHT
    };
    for (i, d) in list.iter().take(ROWS * 2).enumerate() {
        let (col, row) = (i / ROWS, i % ROWS);
        let x = area.x + LEFT + col as f32 * col_w;
        let cy = area.y + ROW_Y + row as f32 * ROW_H;
        draw_row(
            ui,
            d,
            Rect::new(x, cy - ROW_H / 2.0, col_w - 8.0, ROW_H),
            threshold,
            (st.now, &st.local),
            &st.settings.shown_as,
            !two_cols,
        );
    }
}

fn draw_row(ui: &mut Ui, d: &Device, r: Rect, threshold: u8, (now, local): (f64, &LocalDateTime), how: &ShownAs, wide: bool) {
    let dim = if d.asleep { 0.45 } else { 1.0 };
    let (charging, pct, fill) = crate::activities::device_level(d, threshold);
    let cy = r.y + r.h / 2.0;
    let icon = crate::activities::device_icon(d.kind);
    ui.c.icon(
        icon,
        Rect::from_center(Point::new(r.x + 8.0, cy), 16.0, 16.0),
        Color::white(0.9 * dim),
    );
    let pct_w = 38.0;
    // Con el anillo y la cifra, o uno de los dos (`Thing::DeviceBattery`).
    let how_much = how.get(Thing::DeviceBattery);
    let pct_w = if how_much == 1 { 0.0 } else { pct_w };
    let ring_c = Point::new(r.right() - pct_w - 10.0, cy);
    let edge = if how_much == 2 && !charging {
        r.right() - pct_w
    } else {
        ring_c.x - 12.0
    };
    // El estado ocupa lo que mide; el nombre, todo lo demás.
    let status = if !wide {
        String::new()
    } else if charging {
        CHARGING.to_string()
    } else if d.asleep {
        let (ago, seen) = (now - d.seen_s, how.get(Thing::LastSeen));
        if seen < 2 {
            ui.counts_minutes(ago);
        }
        seen_text(ago, local, seen)
    } else {
        String::new()
    };
    let status_st = TextStyle::new(11.5).color(palette::TEXT_DIM).end();
    let status_w = if status.is_empty() {
        0.0
    } else {
        ui.c.measure(&status, &status_st, 200.0).0.ceil() + 8.0
    };
    let name_w = (edge - status_w - (r.x + 24.0)).max(20.0);
    let name_st = TextStyle::new(13.0).weight(Weight::Semibold).color(Color::white(0.96 * dim)).user();
    ui.c.text(&d.name, Rect::new(r.x + 24.0, cy - 9.0, name_w, 18.0), &name_st);
    let sr = Rect::new(edge - status_w, cy - 8.0, status_w, 16.0);
    ui.c.text(&status, sr, &status_st);
    let fill = fill.with_alpha(dim);
    let p = pct.unwrap_or(0) as f32 / 100.0;
    if how_much != 2 {
        ui.c.ring(ring_c, 8.0, 2.5, p, fill.with_alpha(0.28 * dim), fill);
    }
    if charging {
        ui.c.icon(Icon::Bolt, Rect::from_center(ring_c, 9.0, 9.0), Color::white(0.95));
    }
    if how_much == 1 {
        return;
    }
    // Sin el anillo, el rojo de la poca batería lo lleva la cifra.
    let low = how_much == 2 && fill == palette::RED.with_alpha(dim);
    let text = pct.map(notchi_core::i18n::percent).unwrap_or_else(|| "—".into());
    let st = TextStyle::new(13.0)
        .weight(Weight::Semibold)
        .end()
        .tabular()
        .color(if low { fill } else { Color::white(0.96 * dim) });
    ui.c.text(&text, Rect::new(r.right() - pct_w, cy - 9.0, pct_w, 18.0), &st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_text_buckets() {
        let ago_text = |ago| seen_text(ago, &crate::clock::BENCH, 0);
        assert_eq!(ago_text(30.0), "visto hace un momento");
        assert_eq!(ago_text(720.0), "visto hace 12 min");
        assert_eq!(ago_text(7200.0), "visto hace 2 h");
    }

    #[test]
    fn the_state_of_a_device_is_never_cut() {
        // "visto hace un momento" no cabía en su hueco fijo.
        use notchi_core::devices::{Battery, DeviceId, DeviceKind, Source};
        use notchi_core::i18n::{scoped, Lang};
        let device = |asleep, charging| Device {
            id: DeviceId("hid:0:0".into()),
            name: "Teclado".into(),
            kind: DeviceKind::Keyboard,
            battery: Some(Battery {
                percent: 50,
                charging: Some(charging),
            }),
            asleep,
            seen_s: 0.0,
            source: Source::Vendor,
        };
        for tag in ["es-ES", "en-US", "fr-FR"] {
            let _l = scoped(Lang::from_tag(tag).unwrap());
            for now in [0.0, 59.0 * 60.0, 23.0 * 3600.0] {
                for seen in 0..4 {
                    let mut how = ShownAs::default();
                    how.set(Thing::LastSeen, seen);
                    let at = (now, &crate::clock::BENCH);
                    let (drawn, _) = crate::paint_bench::paint(420, 140, |ui| {
                        draw_row(ui, &device(true, false), Rect::new(30.0, 40.0, 360.0, ROW_H), 20, at, &how, true);
                        draw_row(ui, &device(false, true), Rect::new(30.0, 70.0, 360.0, ROW_H), 20, at, &how, true);
                    });
                    let says = seen_text(now, at.1, seen);
                    assert!(says.is_empty() || drawn.iter().any(|d| d.text == says));
                    assert!(drawn.iter().any(|d| d.text == CHARGING.to_string()));
                    assert!(drawn.iter().all(|d| !d.cut), "{tag}: {drawn:?}");
                }
            }
        }
    }
}
