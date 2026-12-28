use super::*;

fn crosses(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

#[test]
fn nothing_leaves_the_page_nor_steps_on_another() {
    // Vale para todas las vistas (spec, 9).
    for view in View::ALL {
        for rows in 0..=8 {
            for first in 0..=9 {
                let all = lay(view, rows, first);
                for (i, p) in all.iter().enumerate() {
                    let r = p.rect;
                    let inside = r.x >= AREA.x && r.y >= AREA.y && r.right() <= AREA.right() && r.bottom() <= AREA.bottom();
                    assert!(inside && p.row < rows, "{view:?} {rows} {first}: {p:?}");
                    for q in &all[..i] {
                        assert!(!crosses(q.rect, r) && q.row != p.row, "{view:?} {rows} {first}: {p:?} {q:?}");
                    }
                }
                assert_eq!(all.is_empty(), rows == 0);
            }
        }
    }
}

#[test]
fn every_row_can_be_reached() {
    for view in View::ALL {
        for rows in 1..=8 {
            let mut seen = vec![false; rows];
            let mut first = 0;
            for _ in 0..rows {
                lay(view, rows, first).iter().for_each(|p| seen[p.row] = true);
                first = scrolled(view, first, -1.0, rows);
            }
            assert!(seen.iter().all(|s| *s), "{view:?} {rows}: {seen:?}");
        }
    }
}

#[test]
fn the_mixed_view_gives_the_first_one_the_big_place() {
    let rects = |n, first| {
        lay(View::Mixed, n, first)
            .iter()
            .map(|p| (p.row, p.rect, p.big))
            .collect::<Vec<_>>()
    };
    assert_eq!(rects(1, 0), [(0, AREA, true)], "solo: todo el ancho");
    let big = (0, Rect::new(40.0, 36.0, 156.0, 84.0), true);
    let small = |row, y| (row, Rect::new(212.0, y, 168.0, 28.0), false);
    // Con dos o tres, la lista va centrada en vertical.
    assert_eq!(rects(2, 0), [big, small(1, 64.0)]);
    assert_eq!(rects(3, 0), [big, small(1, 50.0), small(2, 78.0)]);
    assert_eq!(
        rects(4, 5),
        [big, small(1, 36.0), small(2, 64.0), small(3, 92.0)],
        "caben: no se mueve"
    );
    // Con más, la rueda mueve la lista y el grande se queda.
    assert_eq!(rects(8, 2), [big, small(3, 36.0), small(4, 64.0), small(5, 92.0)]);
}

#[test]
fn the_wheel_moves_the_list_only_if_something_is_left_out() {
    let v = View::Mixed;
    assert_eq!((wheel_zone(v, 0), wheel_zone(v, 4)), (None, None));
    assert_eq!(wheel_zone(v, 5), Some(Rect::new(212.0, 36.0, 168.0, 84.0)));
    assert_eq!(
        (scrolled(v, 0, 1.0, 8), scrolled(v, 0, -1.0, 8), scrolled(v, 4, -1.0, 8)),
        (0, 1, 4)
    );
    // Uno que deja de contestar no deja la lista a medias.
    assert_eq!(scrolled(v, 4, 0.0, 6), 2);
}

#[test]
fn the_newest_is_on_the_right_and_the_gaps_stay_blank() {
    let dot = |age, value, joined| Dot { age, value, joined };
    let r = Rect::new(10.0, 20.0, 60.0, 30.0);
    let c = curve(&[dot(30.0, 50.0, false), dot(20.0, 100.0, true), dot(0.0, 200.0, false)], 100.0, r);
    // Lo que pasa de `top` no se sale.
    assert_eq!(c.line, [Seg::MoveTo(40.0, 35.0), Seg::LineTo(50.0, 20.0), Seg::MoveTo(70.0, 20.0)]);
    assert_eq!(c.fill.iter().filter(|s| **s == Seg::Close).count(), 2, "un trozo por tramo medido");
    assert_eq!(c.fill[..2], [Seg::MoveTo(40.0, 50.0), Seg::LineTo(40.0, 35.0)]);
    assert_eq!(curve(&[], 100.0, r), Curve::default());
}

/// Los sitios de `n` filas en `view`, sin la marca de grande.
fn rects(view: View, n: usize, first: usize) -> Vec<(usize, Rect)> {
    lay(view, n, first).iter().map(|p| (p.row, p.rect)).collect()
}

#[test]
fn the_bars_are_four_rows_across_the_page() {
    let row = |i, y| (i, Rect::new(40.0, y, 340.0, 21.0));
    // Las que no llenan la página van centradas en vertical.
    assert_eq!(rects(View::Bars, 1, 0), [row(0, 67.5)]);
    assert_eq!(rects(View::Bars, 3, 0), [row(0, 46.5), row(1, 67.5), row(2, 88.5)]);
    // Con más de cuatro, la rueda las mueve de una en una, sobre toda la página.
    assert_eq!(rects(View::Bars, 6, 1), [row(1, 36.0), row(2, 57.0), row(3, 78.0), row(4, 99.0)]);
    assert_eq!((wheel_zone(View::Bars, 4), wheel_zone(View::Bars, 5)), (None, Some(AREA)));
    assert_eq!(scrolled(View::Bars, 2, -1.0, 6), 2);
}

#[test]
fn the_figures_are_four_columns() {
    let col = |i, x| (i, Rect::new(x, 36.0, 85.0, 84.0));
    // Menos de cuatro, del mismo tamaño y centradas.
    assert_eq!(rects(View::Figures, 1, 0), [col(0, 167.5)]);
    assert_eq!(rects(View::Figures, 3, 0), [col(0, 82.5), col(1, 167.5), col(2, 252.5)]);
    // La rueda las mueve de una en una.
    assert_eq!(
        rects(View::Figures, 6, 1),
        [col(1, 40.0), col(2, 125.0), col(3, 210.0), col(4, 295.0)]
    );
    assert_eq!(scrolled(View::Figures, 2, -1.0, 6), 2);
}

#[test]
fn the_graphs_share_the_page() {
    let cell = |i, x, y| (i, Rect::new(x, y, 160.0, 40.0));
    let half = |i, x| (i, Rect::new(x, 36.0, 160.0, 84.0));
    // Una o dos, en grande.
    assert_eq!(rects(View::Graphs, 1, 0), [(0, AREA)]);
    assert_eq!(rects(View::Graphs, 2, 0), [half(0, 40.0), half(1, 220.0)]);
    assert!(lay(View::Graphs, 2, 0).iter().all(|p| p.big) && !lay(View::Graphs, 3, 0)[0].big);
    // Con más, de dos en dos; la que sobra, a la izquierda.
    assert_eq!(
        rects(View::Graphs, 3, 0),
        [cell(0, 40.0, 36.0), cell(1, 220.0, 36.0), cell(2, 40.0, 80.0)]
    );
    // La rueda mueve una fila entera.
    assert_eq!(
        rects(View::Graphs, 7, 1),
        [cell(2, 40.0, 36.0), cell(3, 220.0, 36.0), cell(4, 40.0, 80.0), cell(5, 220.0, 80.0)]
    );
    assert_eq!(rects(View::Graphs, 7, 2).len(), 3);
    assert_eq!((scrolled(View::Graphs, 2, -1.0, 7), wheel_zone(View::Graphs, 4)), (2, None));
}
