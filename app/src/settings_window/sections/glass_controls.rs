//! Los ajustes del cristal en Apariencia (D133): con el Esmerilado o el
//! Líquido elegido, debajo de los estilos. Cada cristal tiene los suyos; los
//! deslizadores mueven el notch en directo mientras se arrastran.

use super::kit::Line;
use super::{Panel, SEGMENTED_W, SLIDER_W};
use crate::settings_window::controls::{link_button, row, segmented, Ctl};
use crate::ui::{wid, Ui};
use notchi_core::glass_prefs::{
    shown_percent, BlurQuality, Fluency, GlassMode, GlassPrefs, Range, BLUR, DISPERSION, LENS, RIM, SATURATION, SEE_THROUGH, SHADOW,
};
use notchi_core::i18n::Text;
use notchi_core::settings::{Settings, Style};
use notchi_core::settings_layout::RowKind;
use notchi_core::t;

/// Un deslizador del cristal: su título, su rango y qué campo mueve.
struct Knob {
    key: &'static str,
    title: Text,
    range: Range,
    field: fn(&mut GlassPrefs) -> &mut f32,
}

const KNOBS: [Knob; 7] = [
    Knob {
        key: "set.glass.blur",
        title: Text::new("Blur"),
        range: BLUR,
        field: |p| &mut p.blur,
    },
    Knob {
        key: "set.glass.see_through",
        title: Text::new("Transparency"),
        range: SEE_THROUGH,
        field: |p| &mut p.see_through,
    },
    Knob {
        key: "set.glass.lens",
        title: Text::new("Edge lens"),
        range: LENS,
        field: |p| &mut p.lens,
    },
    Knob {
        key: "set.glass.rim",
        title: Text::new("Edge highlight"),
        range: RIM,
        field: |p| &mut p.rim,
    },
    Knob {
        key: "set.glass.dispersion",
        title: Text::new("Edge rainbow"),
        range: DISPERSION,
        field: |p| &mut p.dispersion,
    },
    Knob {
        key: "set.glass.saturation",
        title: Text::new("Color"),
        range: SATURATION,
        field: |p| &mut p.saturation,
    },
    Knob {
        key: "set.glass.shadow",
        title: Text::new("Shadow"),
        range: SHADOW,
        field: |p| &mut p.shadow,
    },
];

const MODES: [GlassMode; 3] = [GlassMode::Auto, GlassMode::Dark, GlassMode::Light];
const FLUENCIES: [Fluency; 4] = [Fluency::Saver, Fluency::Normal, Fluency::High, Fluency::Max];
const QUALITIES: [BlurQuality; 3] = [BlurQuality::Fast, BlurQuality::Balanced, BlurQuality::Best];

/// Las tarjetas del cristal elegido; nada con otro estilo.
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let style = s.style;
    if !style.is_glass() {
        return;
    }
    let serie = GlassPrefs::defaults(style);
    let Some(mut prefs) = s.glass_prefs(style).copied() else { return };
    let mut preview = None;

    p.header(
        ui,
        ctl,
        if style == Style::Frost {
            t!("Frosted glass")
        } else {
            t!("Liquid glass")
        },
    );
    let mut kinds = vec![RowKind::Plain];
    kinds.extend([RowKind::TwoLine; KNOBS.len()]);
    let rows = p.card(ui, ctl, &kinds);
    let slot = row(ui, rows[0], None, t!("Mode"), None, SEGMENTED_W, ctl.c());
    let at = MODES.iter().position(|m| *m == prefs.mode).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.mode"),
        slot,
        &[t!("Automatic"), t!("Dark"), t!("Light")],
        at,
    ) {
        prefs.mode = MODES[i];
    }
    for (k, r) in KNOBS.iter().zip(&rows[1..]) {
        let value = *(k.field)(&mut prefs);
        let base = *(k.field)(&mut serie.clone());
        let pct = |v: f32| notchi_core::i18n::percent(shown_percent(v, base, k.range));
        let now = pct(value);
        let mut line = Line::new(*r, wid(k.key), &k.title, Some(&now), ctl.c());
        let range = (k.range.min, k.range.max, k.range.step);
        let out = line.slider(ui, ctl, value, range, &|v| Some(pct(v)));
        if let Some(v) = out.done {
            *(k.field)(&mut prefs) = v;
        }
        if let Some(v) = out.held {
            let mut live = prefs;
            *(k.field)(&mut live) = v;
            preview = Some(live);
        }
    }

    p.header(ui, ctl, t!("Glass performance"));
    let rows = p.card(ui, ctl, &[RowKind::Plain, RowKind::Plain, RowKind::TwoLine]);
    let slot = row(ui, rows[0], None, t!("Smoothness"), None, SEGMENTED_W, ctl.c());
    let at = FLUENCIES.iter().position(|f| *f == prefs.fluency).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.fluency"),
        slot,
        &[t!("Saver"), "Normal", t!("High"), t!("Maximum")],
        at,
    ) {
        prefs.fluency = FLUENCIES[i];
    }
    let slot = row(ui, rows[1], None, t!("Blur quality"), None, SEGMENTED_W, ctl.c());
    let at = QUALITIES.iter().position(|q| *q == prefs.blur_quality).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.quality"),
        slot,
        &[t!("Fast", ctx = "blur quality"), t!("Balanced"), t!("Best")],
        at,
    ) {
        prefs.blur_quality = QUALITIES[i];
    }
    let sub = Some(t!("While the mascot sleeps, the glass stays still and uses almost nothing"));
    let mut line = Line::new(rows[2], wid("set.glass.freeze"), t!("Freeze when idle"), sub, ctl.c());
    prefs.freeze_in_rest = line.switch(ui, ctl, prefs.freeze_in_rest).unwrap_or(prefs.freeze_in_rest);
    let rows = p.card(ui, ctl, &[RowKind::Plain]);
    let slot = row(ui, rows[0], None, t!("Default values"), None, SLIDER_W, ctl.c());
    if link_button(ui, ctl, wid("set.glass.reset"), slot, t!("Reset")) {
        prefs = serie;
    }

    if let Some(target) = s.glass_prefs_mut(style) {
        *target = prefs;
    }
    if let Some(live) = preview {
        let mut shown = s.clone();
        if let Some(target) = shown.glass_prefs_mut(style) {
            *target = live;
        }
        ctl.preview = Some(shown);
    }
}
