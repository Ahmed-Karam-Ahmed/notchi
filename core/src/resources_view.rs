//! Dónde va cada cosa en la página "Recursos del sistema": los rectángulos de
//! cada vista, la rueda y la línea de una gráfica, sin Windows (spec
//! `docs/superpowers/specs/2026-12-24-recursos-del-sistema-design.md`, 3). Todo
//! relativo al cuerpo de la página y de izquierda a derecha: del revés lo
//! pone el lienzo (D217).

use crate::geom::Rect;
use crate::resources::{Dot, View};
use crate::svgpath::Seg;

/// Lo que ocupa el contenido: debajo van los puntos de las páginas.
pub const AREA: Rect = Rect::new(40.0, 36.0, 340.0, 84.0);

/// Gráficas: lo que hay entre una y otra.
const GRAPHS_GAP: (f32, f32) = (20.0, 4.0);

/// Mixta: el bloque grande, y lo que queda para la lista de su lado.
const BIG_W: f32 = 156.0;
const LIST_W: f32 = 168.0;

/// El sitio de una fila de `Monitor::rows`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub row: usize,
    pub rect: Rect,
    /// En grande, con su gráfica.
    pub big: bool,
}

/// La rejilla de una vista: lo que no va en grande, de izquierda a derecha y
/// de arriba abajo.
struct Grid {
    /// Dónde va: ahí la rueda la mueve.
    zone: Rect,
    cols: usize,
    rows: usize,
    cell: (f32, f32),
    /// Entre una celda y la siguiente.
    gap: (f32, f32),
}

impl Grid {
    fn fit(&self) -> usize {
        self.cols * self.rows
    }

    /// Cuántas mueve la rueda de una vez: una fila entera o, si solo hay una
    /// fila, una columna.
    fn step(&self) -> usize {
        if self.rows > 1 {
            self.cols
        } else {
            1
        }
    }
}

fn grid(view: View) -> Grid {
    let (zone, cols, rows, cell) = match view {
        View::Mixed => (Rect::new(AREA.right() - LIST_W, AREA.y, LIST_W, AREA.h), 1, 3, (LIST_W, 28.0)),
        View::Bars => (AREA, 1, 4, (AREA.w, 21.0)),
        View::Graphs => (AREA, 2, 2, (160.0, 40.0)),
        View::Figures | View::Rings => (AREA, 4, 1, (AREA.w / 4.0, AREA.h)),
    };
    let gap = if view == View::Graphs { GRAPHS_GAP } else { (0.0, 0.0) };
    Grid {
        zone,
        cols,
        rows,
        cell,
        gap,
    }
}

/// Las que van en grande, delante de la rejilla. En Gráficas, una o dos se
/// reparten la página.
fn bigs(view: View, rows: usize) -> usize {
    match view {
        View::Mixed => rows.min(1),
        View::Graphs if rows <= 2 => rows,
        _ => 0,
    }
}

/// Lo más que se puede mover, en vueltas de la rueda.
fn last_first(view: View, rows: usize) -> usize {
    let g = grid(view);
    (rows - bigs(view, rows)).saturating_sub(g.fit()).div_ceil(g.step())
}

/// Los sitios de `rows` filas con la rueda en `first`; las que no caben no
/// tienen.
pub fn lay(view: View, rows: usize, first: usize) -> Vec<Place> {
    let (g, big) = (grid(view), bigs(view, rows));
    let mut out = Vec::with_capacity(big + g.fit());
    let w = match view {
        _ if rows == 1 => AREA.w,
        View::Mixed => BIG_W,
        _ => g.cell.0,
    };
    out.extend((0..big).map(|row| Place {
        row,
        rect: Rect::new(AREA.x + row as f32 * (w + g.gap.0), AREA.y, w, AREA.h),
        big: true,
    }));
    let start = big + first.min(last_first(view, rows)) * g.step();
    let seen = (rows - start).min(g.fit());
    // Menos de las que caben: centradas.
    let ((w, h), (gx, gy)) = (g.cell, g.gap);
    let x = g.zone.center().x - (seen.min(g.cols) as f32 * (w + gx) - gx) / 2.0;
    let y = g.zone.center().y - (seen.div_ceil(g.cols) as f32 * (h + gy) - gy) / 2.0;
    out.extend((0..seen).map(|i| Place {
        row: start + i,
        rect: Rect::new(x + (i % g.cols) as f32 * (w + gx), y + (i / g.cols) as f32 * (h + gy), w, h),
        big: false,
    }));
    out
}

/// Dónde la rueda mueve la lista. `None` si caben todas: ahí cambia de página,
/// como en el resto.
pub fn wheel_zone(view: View, rows: usize) -> Option<Rect> {
    (last_first(view, rows) > 0).then(|| grid(view).zone)
}

/// Por cuál va la lista tras mover la rueda `wheel` (positivo: hacia arriba).
/// Con 0, la que toca si ahora hay menos filas.
pub fn scrolled(view: View, first: usize, wheel: f32, rows: usize) -> usize {
    let to = match wheel {
        w if w > 0.0 => first.saturating_sub(1),
        w if w < 0.0 => first + 1,
        _ => first,
    };
    to.min(last_first(view, rows))
}

/// La línea de una gráfica y lo que hay debajo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve {
    pub line: Vec<Seg>,
    pub fill: Vec<Seg>,
}

/// El último minuto en `r`: lo más nuevo a la derecha y `top` arriba. Lo que no
/// se midió queda en blanco.
pub fn curve(dots: &[Dot], top: f32, r: Rect) -> Curve {
    let mut out = Curve::default();
    let at = |d: &Dot| {
        let up = (d.value / top.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        (r.right() - (d.age / 60.0).clamp(0.0, 1.0) * r.w, r.bottom() - up * r.h)
    };
    for run in dots.chunk_by(|_, next| next.joined) {
        let (first, last) = (at(&run[0]), at(&run[run.len() - 1]));
        out.fill.push(Seg::MoveTo(first.0, r.bottom()));
        for (i, (x, y)) in run.iter().map(at).enumerate() {
            out.line.push(if i == 0 { Seg::MoveTo(x, y) } else { Seg::LineTo(x, y) });
            out.fill.push(Seg::LineTo(x, y));
        }
        out.fill.extend([Seg::LineTo(last.0, r.bottom()), Seg::Close]);
    }
    out
}

#[cfg(test)]
#[path = "resources_view_tests.rs"]
mod tests;
