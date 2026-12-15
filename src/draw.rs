use crate::{
    geometry::{Point, Rect},
    options::Settings,
    screen::Screen,
};
use anyhow::{Context as _, Result};
use gtk::{
    cairo::{Context, Format, ImageSurface, LineCap, LineJoin},
    gdk,
    gdk_pixbuf::{InterpType, Pixbuf},
    prelude::*,
};
use std::f64::consts::TAU;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Rectangle,
    Oval,
    Line,
    Arrow,
    Pen,
    Text,
    Blur,
    Mosaic,
}
pub const COLORS: [&str; 8] = [
    "#ffffff", "#22242b", "#ff9326", "#ff404f", "#ffda32", "#27ca76", "#008cff", "#a657ff",
];
#[derive(Clone)]
pub struct Mark {
    pub tool: Tool,
    pub points: Vec<Point>,
    pub size: i32,
    pub color: usize,
    pub text: String,
    pub oval: bool,
}
impl Mark {
    pub fn new(tool: Tool, p: Point, s: &Settings, oval: bool) -> Self {
        Self {
            tool,
            points: vec![p, p],
            size: s.size,
            color: s.color,
            text: String::new(),
            oval,
        }
    }
    pub fn bounds(&self) -> Rect {
        let (mut x, mut y) = self.points[0];
        let (mut u, mut v) = (x, y);
        for &(a, b) in &self.points {
            x = x.min(a);
            y = y.min(b);
            u = u.max(a);
            v = v.max(b);
        }
        if self.tool == Tool::Text {
            let n = self.font_size() as i32;
            u = x + n * self
                .text
                .lines()
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(0) as i32;
            v = y + n / 3 + (self.text.lines().count().saturating_sub(1) as i32) * n * 5 / 4;
            y -= n;
        }
        Rect {
            x,
            y,
            w: (u - x).max(1),
            h: (v - y).max(1),
        }
    }
    fn font_size(&self) -> f64 {
        (14 + self.size * 2) as f64
    }
    pub fn shift(&mut self, dx: i32, dy: i32) {
        for p in &mut self.points {
            p.0 += dx;
            p.1 += dy;
        }
    }
    pub fn reshape(&mut self, dest: Rect) {
        let old = self.bounds();
        for p in &mut self.points {
            p.0 = dest.x + ((p.0 - old.x) as f64 * dest.w as f64 / old.w as f64).round() as i32;
            p.1 = dest.y + ((p.1 - old.y) as f64 * dest.h as f64 / old.h as f64).round() as i32;
        }
    }
    pub fn paint(&self, c: &Context, bg: &Pixbuf) -> Result<()> {
        let r = self.bounds();
        let (x, y) = self.points[0];
        let (a, b) = *self.points.last().unwrap();
        c.save()?;
        c.set_line_width(self.size as f64);
        c.set_line_cap(LineCap::Round);
        c.set_line_join(LineJoin::Round);
        c.hex(COLORS[self.color]);
        c.move_to(x as f64, y as f64);
        match self.tool {
            Tool::Rectangle => rect(c, r),
            Tool::Oval => ellipse(c, r)?,
            Tool::Line | Tool::Arrow => {
                c.line_to(a as f64, b as f64);
                if self.tool == Tool::Arrow {
                    let t = ((b - y) as f64).atan2((a - x) as f64);
                    let len = (self.size * 3 + 8) as f64;
                    for angle in [t - 0.45, t + 0.45] {
                        c.move_to(a as f64, b as f64);
                        c.line_to(a as f64 - angle.cos() * len, b as f64 - angle.sin() * len);
                    }
                }
            }
            Tool::Pen => {
                for &(x, y) in &self.points[1..] {
                    c.line_to(x as f64, y as f64);
                }
            }
            Tool::Text => {
                text(c, &self.text, self.font_size(), x, y);
            }
            Tool::Blur | Tool::Mosaic => {
                if let Some(crop) = r.clip(Rect::full(bg.width(), bg.height())) {
                    let p = bg.new_subpixbuf(crop.x, crop.y, crop.w, crop.h);
                    let scale = self.size * 2 + 4;
                    let smooth = self.tool == Tool::Blur;
                    let small = p
                        .scale_simple(
                            (crop.w / scale).max(1),
                            (crop.h / scale).max(1),
                            InterpType::Bilinear,
                        )
                        .context("无法缩放图像")?;
                    let result = small
                        .scale_simple(
                            crop.w,
                            crop.h,
                            if smooth {
                                InterpType::Bilinear
                            } else {
                                InterpType::Nearest
                            },
                        )
                        .context("无法缩放图像")?;
                    if self.oval {
                        ellipse(c, r)?
                    } else {
                        rect(c, r)
                    }
                    c.clip();
                    c.set_source_pixbuf(&result, crop.x as f64, crop.y as f64);
                    c.paint()?;
                }
            }
            Tool::Select => {}
        }
        c.stroke()?;
        c.restore()?;
        Ok(())
    }
}
#[link(name = "pangocairo-1.0")]
unsafe extern "C" {
    fn pango_cairo_create_layout(
        cr: *mut gtk::cairo::ffi::cairo_t,
    ) -> *mut gtk::pango::ffi::PangoLayout;
    fn pango_cairo_show_layout(
        cr: *mut gtk::cairo::ffi::cairo_t,
        layout: *mut gtk::pango::ffi::PangoLayout,
    );
}
fn text(c: &Context, content: &str, size: f64, x: i32, y: i32) {
    use gtk::{
        glib::translate::{ToGlibPtr, from_glib_full},
        pango,
    };
    // SAFETY: Cairo provides a live context. The returned layout transfers
    // ownership to the caller and is borrowed during the draw call.
    let layout: pango::Layout =
        unsafe { from_glib_full(pango_cairo_create_layout(c.to_raw_none())) };
    let mut font = pango::FontDescription::from_string("Sans");
    font.set_absolute_size(size * pango::SCALE as f64);
    layout.set_font_description(Some(&font));
    layout.set_text(content);
    c.move_to(
        x as f64,
        y as f64 - layout.baseline() as f64 / pango::SCALE as f64,
    );
    unsafe { pango_cairo_show_layout(c.to_raw_none(), layout.to_glib_none().0) };
}
pub trait SetColor {
    fn hex(&self, s: &str);
}
impl SetColor for Context {
    fn hex(&self, s: &str) {
        if let Ok(color) = gdk::RGBA::parse(s) {
            self.set_source_color(&color);
        }
    }
}
pub fn rect(c: &Context, r: Rect) {
    c.rectangle(r.x as f64, r.y as f64, r.w as f64, r.h as f64);
}
fn ellipse(c: &Context, r: Rect) -> Result<()> {
    c.new_sub_path();
    c.save()?;
    let w = r.w as f64 / 2.;
    let h = r.h as f64 / 2.;
    c.translate(r.x as f64 + w, r.y as f64 + h);
    c.scale(w, h);
    c.arc(0., 0., 1., 0., TAU);
    c.restore()?;
    Ok(())
}
pub fn layer(c: &Context, s: &Screen, marks: &[Mark], cursor: bool) -> Result<()> {
    if cursor && let Some(((x, y), im)) = &s.cursor {
        c.set_source_pixbuf(im, *x as f64, *y as f64);
        c.paint()?;
    }
    for m in marks {
        m.paint(c, &s.image)?;
    }
    Ok(())
}
pub fn render(s: &Screen, r: Rect, marks: &[Mark], cfg: &Settings) -> Result<Pixbuf> {
    if marks.is_empty() && !cfg.shot_cursor && cfg.frame == 0 {
        return Ok(s.image.new_subpixbuf(r.x, r.y, r.w, r.h));
    }
    let (pad, top) = match cfg.frame {
        1 => (24, 24),
        2 => (8, 8),
        3 => (12, 36),
        _ => (0, 0),
    };
    let w = r.w + pad * 2;
    let h = r.h + top + pad;
    let surf = ImageSurface::create(Format::ARgb32, w, h)?;
    let c = Context::new(&surf)?;
    match cfg.frame {
        1 => {
            for i in (1..=20).rev() {
                c.set_source_rgba(0., 0., 0., 0.025);
                c.rectangle(
                    (pad - i) as f64,
                    (top - i + 4) as f64,
                    (r.w + i * 2) as f64,
                    (r.h + i * 2) as f64,
                );
                c.fill()?;
            }
        }
        2 => {
            c.hex("#ffffff");
            c.paint()?;
        }
        3 => {
            c.hex("#252832");
            c.paint()?;
            for (i, col) in ["#ff605c", "#ffbd44", "#00ca4e"].iter().enumerate() {
                c.hex(col);
                c.arc(19. + i as f64 * 17., 18., 5., 0., TAU);
                c.fill()?;
            }
        }
        _ => {}
    }
    c.translate((pad - r.x) as f64, (top - r.y) as f64);
    rect(&c, r);
    c.clip();
    c.set_source_pixbuf(&s.image, 0., 0.);
    c.paint()?;
    layer(&c, s, marks, cfg.shot_cursor)?;
    #[allow(deprecated)]
    gdk::pixbuf_get_from_surface(&surf, 0, 0, w, h).context("无法合成截图")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_arrow_direction_on_resize() {
        let mut m = Mark {
            tool: Tool::Arrow,
            points: vec![(100, 80), (50, 40)],
            size: 2,
            color: 0,
            text: String::new(),
            oval: false,
        };
        m.reshape(Rect {
            x: 40,
            y: 20,
            w: 120,
            h: 100,
        });
        assert_eq!(m.points, [(160, 120), (40, 20)]);
    }
}
