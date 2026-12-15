// Small monochrome line icons for the capture toolbar, independent of the
// installed font's coverage of Unicode symbols.
use gtk::{
    DrawingArea,
    cairo::{LineCap, LineJoin},
    prelude::*,
};
use std::f64::consts::TAU;
pub fn icon(label: &str) -> Option<DrawingArea> {
    let glyph = match label {
        "▭" | "◯" | "╱" | "↗" | "✎" | "▦" | "T" | "↶" | "⚙" | "⧉" | "×" | "✓" => {
            label.chars().next()?
        }
        _ => return None,
    };
    let canvas = DrawingArea::builder()
        .content_width(22)
        .content_height(22)
        .build();
    canvas.set_draw_func(move |_, c, w, h| {
        c.translate((w - 22) as f64 / 2., (h - 22) as f64 / 2.);
        c.set_source_rgb(1., 1., 1.);
        c.set_line_width(1.7);
        c.set_line_cap(LineCap::Round);
        c.set_line_join(LineJoin::Round);
        let path = |points: &[(f64, f64)]| {
            c.move_to(points[0].0, points[0].1);
            for &(x, y) in &points[1..] {
                c.line_to(x, y);
            }
        };
        match glyph {
            '▭' => c.rectangle(3., 5., 16., 12.),
            '◯' => c.arc(11., 11., 7.5, 0., TAU),
            '╱' => path(&[(4., 18.), (18., 4.)]),
            '↗' => {
                path(&[(4., 18.), (18., 4.), (18., 12.)]);
                path(&[(18., 4.), (10., 4.)]);
            }
            '✎' => {
                path(&[
                    (3., 19.),
                    (4., 14.),
                    (15., 3.),
                    (19., 7.),
                    (8., 18.),
                    (3., 19.),
                ]);
                path(&[(12., 6.), (16., 10.)]);
            }
            '▦' => {
                for i in 0..3 {
                    for j in 0..3 {
                        c.rectangle(3. + 6. * i as f64, 3. + 6. * j as f64, 4., 4.);
                        c.set_source_rgba(1., 1., 1., if (i + j) % 2 == 0 { 1. } else { 0.42 });
                        let _ = c.fill();
                    }
                }
            }
            'T' => {
                path(&[(4., 7.), (4., 4.), (18., 4.), (18., 7.)]);
                path(&[(11., 4.), (11., 18.)]);
                path(&[(8., 18.), (14., 18.)]);
            }
            '↶' => {
                path(&[(8., 4.), (3., 9.), (8., 14.)]);
                c.move_to(3., 9.);
                c.line_to(14., 9.);
                c.curve_to(20., 9., 21., 18., 14., 18.);
            }
            '⚙' => {
                for i in 0..8 {
                    let a = i as f64 * TAU / 8.;
                    path(&[
                        (11. + a.cos() * 6.5, 11. + a.sin() * 6.5),
                        (11. + a.cos() * 8.5, 11. + a.sin() * 8.5),
                    ]);
                }
                for r in [6.5, 2.4] {
                    c.new_sub_path();
                    c.arc(11., 11., r, 0., TAU);
                }
            }
            '⧉' => {
                c.rectangle(7., 7., 11., 12.);
                path(&[(4., 15.), (3., 15.), (3., 3.), (14., 3.), (14., 4.)]);
            }
            '×' => {
                path(&[(5., 5.), (17., 17.)]);
                path(&[(5., 17.), (17., 5.)]);
            }
            '✓' => {
                c.set_line_width(2.2);
                path(&[(4., 11.), (9., 16.), (18., 6.)]);
            }
            _ => {}
        }
        let _ = c.stroke();
    });
    Some(canvas)
}
