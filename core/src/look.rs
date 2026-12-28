//! Cómo pinta el notch: su fondo, su tinta y su borde.
//!
//! Las páginas dibujan en un solo vocabulario, el del notch clásico: fondo
//! negro, contenido blanco a cierta opacidad y unos pocos acentos
//! (`geom::palette`). Un [`Look`] traduce ese vocabulario a sus propios
//! colores al pintar. [`CLASSIC`] pinta exactamente lo que se le pide;
//! [`SMOKE`] y [`LIGHT`] son los estilos ahumado y claro (D112). Una skin
//! propia (`core::skin`, D180) construye su `Look` desde uno de estos.

use crate::geom::{palette, Color};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// El relleno del notch: lo que el clásico pinta de negro.
    pub ground: Color,
    /// El contenido: lo que el clásico pinta de blanco.
    pub ink: Color,
    /// Línea fina alrededor del notch.
    pub border: Color,
    /// Fondo claro con contenido oscuro.
    pub light: bool,
    /// El grosor del borde (dp); 0 lo quita (D180). De serie, 1.
    pub border_w: f32,
    /// Cuánto se atenúa el texto secundario sobre lo de hoy (D180): el alfa
    /// `a` de un texto gris pasa a `1 − (1 − a) · dim`. De serie, 1.
    pub dim: f32,
}

pub const CLASSIC: Look = Look {
    ground: Color::black(1.0),
    ink: Color::white(1.0),
    border: palette::BORDER,
    light: false,
    border_w: 1.0,
    dim: 1.0,
};

/// Cristal ahumado (D112): negro translúcido con un filo de luz; se intuye
/// lo de detrás sin desenfocarlo. El borde va en el vocabulario del clásico
/// (blanco a cierta opacidad).
pub const SMOKE: Look = Look {
    ground: Color::black(0.70),
    ink: Color::white(1.0),
    border: Color::white(0.22),
    light: false,
    border_w: 1.0,
    dim: 1.0,
};

/// Claro (D112): blanco casi opaco con la tinta oscura.
pub const LIGHT: Look = Look {
    ground: Color::rgba(0.965, 0.965, 0.972, 0.96),
    ink: Color::rgba(0.11, 0.11, 0.118, 1.0),
    border: Color::white(0.12),
    light: true,
    border_w: 1.0,
    dim: 1.0,
};

/// El cristal claro (D133): sobre lo claro, el Esmerilado y el Líquido se
/// vuelven blanquecinos y pintan con la tinta oscura del Claro. El fondo no
/// se usa con el cristal en marcha (lo pinta el sombreador).
pub const GLASS_LIGHT: Look = Look {
    ground: LIGHT.ground,
    ink: LIGHT.ink,
    border: LIGHT.border,
    light: true,
    border_w: 1.0,
    dim: 1.0,
};

/// El `Look` de cada estilo. El cristal (esmerilado y líquido) pinta su
/// propio fondo y usa la tinta del ahumado.
pub fn look_for(style: crate::settings::Style) -> &'static Look {
    use crate::settings::Style;
    match style {
        Style::Classic => &CLASSIC,
        Style::Light => &LIGHT,
        Style::Smoke | Style::Frost | Style::Liquid => &SMOKE,
    }
}

impl Look {
    /// El color con el que pintar una forma que la página pidió en `c`.
    pub fn paint(&self, c: Color) -> Color {
        self.map(c)
    }

    /// El color con el que pintar texto (e iconos) que la página pidió en `c`.
    /// Con un atenuado propio (D180), el texto gris translúcido (lo
    /// secundario) se aclara o se oscurece; el de serie no se toca.
    pub fn paint_text(&self, c: Color) -> Color {
        if self.dim != 1.0 && c.r == c.g && c.g == c.b && c.r >= 1.0 && c.a < 1.0 {
            let a = (1.0 - (1.0 - c.a) * self.dim).clamp(0.05, 1.0);
            return self.map(c.with_alpha(a));
        }
        self.map(c)
    }

    fn map(&self, c: Color) -> Color {
        if self.ground == CLASSIC.ground && self.ink == CLASSIC.ink {
            return c;
        }
        if c.r == c.g && c.g == c.b {
            let base = match c.r {
                v if v <= 0.0 => self.ground,
                v if v >= 1.0 => self.ink,
                v => Color::lerp(self.ground, self.ink, v),
            };
            // El alfa se multiplica: un fondo translúcido (ahumado) sigue
            // siéndolo (D112).
            return base.with_alpha(base.a * c.a);
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_paints_what_it_is_given() {
        for c in [
            Color::white(0.62),
            Color::black(1.0),
            palette::GREEN,
            Color::rgba(0.16, 0.16, 0.16, 1.0),
            Color::hex(0x123456),
        ] {
            assert_eq!(CLASSIC.paint(c), c);
            assert_eq!(CLASSIC.paint_text(c), c);
        }
    }

    #[test]
    fn a_light_look_turns_greys_into_ink_on_its_ground() {
        let light = Look {
            ground: Color::hex(0xFFF1DE),
            ink: Color::hex(0x2B1B10),
            border: Color::black(0.1),
            light: true,
            border_w: 1.0,
            dim: 1.0,
        };
        assert_eq!(light.paint(Color::black(1.0)), light.ground);
        assert_eq!(light.paint(Color::white(1.0)), light.ink);
        assert_eq!(light.paint(palette::TEXT_DIM), light.ink.with_alpha(0.62));
        assert_eq!(light.paint(palette::GREEN), palette::GREEN);
    }

    #[test]
    fn smoke_keeps_the_ground_translucent() {
        let g = SMOKE.paint(palette::ISLAND);
        assert!(g.a > 0.6 && g.a < 0.9, "{g:?}");
        assert_eq!(SMOKE.paint(Color::black(0.5)).a, g.a * 0.5, "el alfa se multiplica");
        assert_eq!(SMOKE.paint_text(palette::TEXT), palette::TEXT);
    }

    #[test]
    fn light_turns_ink_dark() {
        let ink = LIGHT.paint_text(Color::white(1.0));
        assert!(ink.luminance() < 0.15, "{ink:?}");
        assert!(LIGHT.paint(palette::ISLAND).luminance() > 0.85);
        assert!(LIGHT.light && !SMOKE.light);
    }

    #[test]
    fn inks_read_on_any_background() {
        use crate::settings_theme::contrast;
        // El fondo del notch sobre negro y sobre blanco detrás.
        for look in [&SMOKE, &LIGHT] {
            for behind in [Color::black(1.0), Color::white(1.0)] {
                let ground = look.paint(palette::ISLAND);
                let bg = Color::lerp(behind, ground.with_alpha(1.0), ground.a).with_alpha(1.0);
                let ink = look.paint_text(Color::white(1.0));
                assert!(contrast(ink, bg) >= 4.5, "{look:?} sobre {behind:?}: {}", contrast(ink, bg));
            }
        }
    }

    #[test]
    fn each_style_has_its_look() {
        use crate::settings::Style;
        assert_eq!(look_for(Style::Classic), &CLASSIC);
        assert_eq!(look_for(Style::Smoke), &SMOKE);
        assert_eq!(look_for(Style::Light), &LIGHT);
        // El cristal pinta su propio fondo; su tinta es la del ahumado.
        assert_eq!(look_for(Style::Liquid), &SMOKE);
        assert_eq!(look_for(Style::Frost), &SMOKE);
    }

    #[test]
    fn the_five_looks_keep_todays_values() {
        // Se añade, no se altera (plan de Configuración, sección 2; D180):
        // los valores escritos a mano son los de antes de la fase 7.
        let today = |ground, ink, border, light| Look {
            ground,
            ink,
            border,
            light,
            border_w: 1.0,
            dim: 1.0,
        };
        assert_eq!(CLASSIC, today(Color::black(1.0), Color::white(1.0), Color::white(0.07), false));
        assert_eq!(SMOKE, today(Color::black(0.70), Color::white(1.0), Color::white(0.22), false));
        let light_ground = Color::rgba(0.965, 0.965, 0.972, 0.96);
        let light_ink = Color::rgba(0.11, 0.11, 0.118, 1.0);
        assert_eq!(LIGHT, today(light_ground, light_ink, Color::white(0.12), true));
        assert_eq!(GLASS_LIGHT, today(light_ground, light_ink, Color::white(0.12), true));
    }

    #[test]
    fn dim_only_touches_translucent_grey_text() {
        let soft = Look { dim: 0.5, ..CLASSIC };
        // 0,62 → 1 − 0,38 · 0,5 = 0,81: lo secundario se lee más.
        assert!((soft.paint_text(palette::TEXT_DIM).a - 0.81).abs() < 1e-5);
        assert_eq!(soft.paint_text(Color::white(1.0)), Color::white(1.0), "lo principal no cambia");
        assert_eq!(soft.paint_text(palette::GREEN), palette::GREEN, "los acentos no cambian");
        assert_eq!(soft.paint(palette::TEXT_DIM), palette::TEXT_DIM, "las formas no cambian");
        let hard = Look { dim: 1.5, ..CLASSIC };
        assert!((hard.paint_text(palette::TEXT_DIM).a - 0.43).abs() < 1e-5);
        assert!(hard.paint_text(palette::DISABLED).a >= 0.05, "nunca desaparece");
        // De serie, nada cambia ni por un bit.
        for look in [&CLASSIC, &SMOKE, &LIGHT] {
            assert_eq!(look.paint_text(palette::TEXT_DIM), look.map(palette::TEXT_DIM));
        }
    }

    #[test]
    fn glass_light_has_dark_ink() {
        assert!(GLASS_LIGHT.light);
        assert_eq!(GLASS_LIGHT.ink, LIGHT.ink);
    }
}
