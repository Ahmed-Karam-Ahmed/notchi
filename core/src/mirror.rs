//! El reflejo de la interfaz en los idiomas que se escriben de derecha a
//! izquierda (plan de internacionalización, 4.6): qué superficies se dan la
//! vuelta y cómo pasa un punto o una caja de un lado a otro. Las páginas se
//! calculan siempre de izquierda a derecha; la vuelta la da `Ui::facing`.

use crate::geom::{Point, Rect};

/// El paso de las coordenadas de lo que se dibuja a las de la ventana, en
/// horizontal: `x + t`, o `t − x` con lo dibujado del revés.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flip {
    back: bool,
    t: f32,
}

impl Flip {
    pub const NONE: Flip = Flip { back: false, t: 0.0 };

    /// El mismo paso, con lo que se dibuje desde ahora vuelto alrededor de
    /// `x`. Dos veces alrededor del mismo sitio lo deja como estaba.
    pub fn about(self, x: f32) -> Flip {
        Flip {
            back: !self.back,
            t: if self.back { self.t - 2.0 * x } else { self.t + 2.0 * x },
        }
    }

    fn x(self, x: f32) -> f32 {
        if self.back {
            self.t - x
        } else {
            self.t + x
        }
    }

    pub fn point(self, p: Point) -> Point {
        Point::new(self.x(p.x), p.y)
    }

    pub fn rect(self, r: Rect) -> Rect {
        let edge = if self.back { r.right() } else { r.x };
        Rect { x: self.x(edge), ..r }
    }
}

/// Las superficies de Notchi, y dentro de ellas lo que va por su cuenta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// Una página, el planificador, las letras, un aviso o un HUD.
    Notch,
    /// Configuración, la bienvenida y las novedades.
    Settings,
    /// Los mandos de reproducción y la barra de la canción, dentro de Música.
    Playback,
    /// El notch cerrado, también el de muestra en Configuración: sus lados los
    /// eligió el usuario.
    Closed,
    /// La mascota.
    Rest,
}

impl Area {
    #[cfg(test)]
    pub const ALL: [Area; 5] = [Area::Notch, Area::Settings, Area::Playback, Area::Closed, Area::Rest];

    /// Si se dibuja del revés con un idioma de derecha a izquierda (`rtl`).
    pub fn mirrors(self, rtl: bool) -> bool {
        rtl && matches!(self, Area::Notch | Area::Settings)
    }
}

/// Si la flecha del teclado (`right`, la derecha) lleva a lo siguiente: a la
/// izquierda en un idioma de derecha a izquierda.
pub fn forward(right: bool, rtl: bool) -> bool {
    right != rtl
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_lands_at_the_same_distance_from_the_other_side() {
        let body = Rect::new(100.0, 10.0, 420.0, 140.0);
        let r = Rect::new(122.0, 30.0, 62.0, 40.0);
        let m = r.mirrored(body);
        assert_eq!(m, Rect::new(436.0, 30.0, 62.0, 40.0));
        assert_eq!(body.right() - m.right(), r.x - body.x);
        assert_eq!(m.mirrored(body), r);
        // Lo centrado no se mueve.
        let c = Rect::from_center(body.center(), 50.0, 20.0);
        assert_eq!(c.mirrored(body), c);
    }

    #[test]
    fn a_flip_moves_points_and_boxes_alike() {
        let f = Flip::NONE.about(210.0);
        assert_eq!(f.point(Point::new(20.0, 7.0)), Point::new(400.0, 7.0));
        let r = Rect::new(20.0, 5.0, 60.0, 10.0);
        assert_eq!(f.rect(r), r.mirrored(Rect::new(0.0, 0.0, 420.0, 50.0)));
        // Un punto de dentro sigue dentro.
        let p = Point::new(25.0, 6.0);
        assert!(r.contains(p) && f.rect(r).contains(f.point(p)));
        assert_eq!((Flip::NONE.point(p), Flip::NONE.rect(r)), (p, r));
    }

    #[test]
    fn a_block_turned_again_reads_as_it_was_in_its_new_place() {
        // Los mandos de reproducción (de 100 a 160) en una página de 420.
        let page = Flip::NONE.about(210.0);
        let block = page.about(130.0);
        let (a, b) = (Rect::new(100.0, 0.0, 20.0, 9.0), Rect::new(140.0, 0.0, 20.0, 9.0));
        assert_eq!(block.rect(a), Rect::new(260.0, 0.0, 20.0, 9.0));
        assert_eq!(block.rect(b), Rect::new(300.0, 0.0, 20.0, 9.0), "a sigue a la izquierda de b");
        // Y al acabar, la página sigue del revés.
        assert_eq!(block.about(130.0), page);
        assert_eq!(page.about(210.0), Flip::NONE);
    }

    #[test]
    fn only_what_is_read_turns_and_only_in_those_languages() {
        for s in Area::ALL {
            assert!(!s.mirrors(false), "{s:?}");
        }
        let turned: Vec<_> = Area::ALL.into_iter().filter(|s| s.mirrors(true)).collect();
        assert_eq!(turned, [Area::Notch, Area::Settings]);
    }

    #[test]
    fn the_left_arrow_goes_forward_when_reading_that_way() {
        assert!(forward(true, false) && !forward(false, false));
        assert!(!forward(true, true) && forward(false, true));
    }
}
