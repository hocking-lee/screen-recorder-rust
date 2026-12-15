use crate::{
    draw::{self, Mark, SetColor, Tool},
    geometry::{Point, Rect},
    options::{IMAGES, Mode, RATES, Settings, VIDEOS},
    pump,
    screen::{self, Screen},
    stopped,
};
use anyhow::Result;
use gtk::{
    Orientation::{Horizontal, Vertical},
    cairo::Context,
    gdk, glib,
    prelude::*,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    None,
    Settings,
    Help,
    Ai,
    Context,
}
enum Drag {
    Idle,
    New,
    Move,
    Resize(Point),
    Paint,
    Shift(usize),
}
struct State {
    screen: Screen,
    cfg: Settings,
    mode: Mode,
    r: Rect,
    selected: bool,
    tool: Tool,
    marks: Vec<Mark>,
    active: Option<usize>,
    oval: bool,
    pointer: Point,
    origin: Point,
    initial: Rect,
    drag: Drag,
    panel: Panel,
    done: bool,
    cancelled: bool,
    refresh: bool,
    edit: bool,
}
pub struct Selection {
    pub mode: Mode,
    pub rect: Rect,
    pub cfg: Settings,
    pub image: Option<gtk::gdk_pixbuf::Pixbuf>,
}
type Shared = Rc<RefCell<State>>;
impl State {
    fn select_tool(&mut self, t: Tool) {
        self.tool = if self.tool == t { Tool::Select } else { t };
        self.panel = Panel::None;
        self.active = None;
        self.refresh = true;
    }
    fn panel(&mut self, p: Panel) {
        self.panel = if self.panel == p { Panel::None } else { p };
        self.refresh = true;
    }
    fn finish(&mut self, m: Mode) {
        self.mode = m;
        self.done = true;
    }
    fn switch_mode(&mut self) {
        self.mode = if self.mode == Mode::Record {
            Mode::Shot
        } else {
            Mode::Record
        };
        self.tool = Tool::Select;
        self.active = None;
        self.panel = Panel::None;
        self.refresh = true;
    }
    fn change_size(&mut self, by: i32) {
        self.cfg.size = (self.cfg.size + by).clamp(2, 24);
        if let Some(i) = self.active {
            self.marks[i].size = self.cfg.size;
        }
        self.refresh = true;
    }
    fn undo(&mut self, all: bool) {
        if all {
            self.marks.clear()
        } else {
            self.marks.pop();
        }
        self.active = None;
        self.refresh = true;
    }
    fn under(&self, p: Point) -> Rect {
        self.screen
            .windows
            .iter()
            .find(|r| r.contains(p))
            .copied()
            .unwrap_or(self.screen.bounds())
    }
    fn press(&mut self, p: Point, double: bool) {
        self.pointer = p;
        self.origin = p;
        self.initial = self.r;
        self.panel = Panel::None;
        self.refresh = true;
        if double
            && matches!(self.tool, Tool::Select | Tool::Text)
            && self.mode == Mode::Shot
            && let Some(i) = self
                .marks
                .iter()
                .rposition(|m| m.tool == Tool::Text && m.bounds().contains(p))
        {
            self.active = Some(i);
            self.origin = self.marks[i].points[0];
            self.edit = true;
            return;
        }
        if double && self.selected && self.r.contains(p) && self.tool == Tool::Select {
            self.done = true;
            return;
        }
        self.active = None;
        if self.selected {
            let edges = self.r.edges(p);
            if self.tool != Tool::Select && self.r.contains(p) {
                let m = Mark::new(self.tool, p, &self.cfg, self.oval);
                self.marks.push(m);
                self.active = Some(self.marks.len() - 1);
                if self.tool == Tool::Text {
                    self.edit = true;
                } else {
                    self.drag = Drag::Paint;
                }
                return;
            }
            if edges != (0, 0) {
                self.drag = Drag::Resize(edges);
                return;
            }
            if self.r.contains(p) {
                if self.mode != Mode::Record
                    && let Some(i) = self
                        .marks
                        .iter()
                        .rposition(|m| m.bounds().contains(p) || m.bounds().edges(p) != (0, 0))
                {
                    self.active = Some(i);
                    self.drag = Drag::Shift(i);
                } else {
                    self.drag = Drag::Move;
                }
                return;
            }
        }
        self.drag = Drag::New;
        self.selected = false;
        self.r = self.under(p);
        self.marks.clear();
        self.tool = Tool::Select;
    }
    fn motion(&mut self, p: Point, shift: bool) {
        let b = self.screen.bounds();
        let p = (p.0.clamp(0, b.w), p.1.clamp(0, b.h));
        let dx = p.0 - self.origin.0;
        let dy = p.1 - self.origin.1;
        let prev = self.pointer;
        self.pointer = p;
        match self.drag {
            Drag::Idle => {
                if !self.selected {
                    self.r = self.under(p)
                }
            }
            Drag::New => {
                if dx.abs() > 2 || dy.abs() > 2 {
                    let r = Rect::between(self.origin, p);
                    if r.w > 0 && r.h > 0 {
                        self.r = r;
                        self.selected = true;
                    }
                }
            }
            Drag::Move => {
                let old = self.r;
                self.r = self.initial.moved(dx, dy, b);
                for m in &mut self.marks {
                    m.shift(self.r.x - old.x, self.r.y - old.y);
                }
            }
            Drag::Resize(e) => self.r = self.initial.resized(e, dx, dy, b),
            Drag::Shift(i) => self.marks[i].shift(p.0 - prev.0, p.1 - prev.1),
            Drag::Paint => {
                let mut to = (
                    p.0.clamp(self.r.x, self.r.right()),
                    p.1.clamp(self.r.y, self.r.bottom()),
                );
                if shift {
                    if matches!(self.tool, Tool::Rectangle | Tool::Oval) {
                        let n = dx.abs().min(dy.abs());
                        to = (
                            self.origin.0 + n * dx.signum(),
                            self.origin.1 + n * dy.signum(),
                        );
                    } else if dx.abs() > dy.abs() {
                        to.1 = self.origin.1
                    } else {
                        to.0 = self.origin.0
                    }
                }
                if let Some(m) = self.marks.last_mut() {
                    if m.tool == Tool::Pen {
                        m.points.push(to)
                    } else {
                        m.points[1] = to
                    }
                }
            }
        }
    }
    fn release(&mut self, p: Point, shift: bool) {
        if matches!(self.drag, Drag::Idle) {
            return;
        }
        self.motion(p, shift);
        self.selected = true;
        self.drag = Drag::Idle;
        self.refresh = true;
    }
    fn key(&mut self, k: gdk::Key, m: gdk::ModifierType) {
        use gdk::Key as K;
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let alt = m.contains(gdk::ModifierType::ALT_MASK);
        let k = k.to_lower();
        if k == K::Escape {
            if self.panel != Panel::None {
                self.panel = Panel::None;
                self.refresh = true;
            } else {
                self.cancelled = true;
            }
            return;
        }
        if !matches!(self.drag, Drag::Idle) {
            return;
        }
        if k == K::Return || k == K::KP_Enter {
            self.done = true;
            return;
        }
        if k == K::F1 || ctrl && (k == K::question || k == K::slash) {
            self.panel(Panel::Help);
            return;
        }
        if !self.selected {
            return;
        }
        if k == K::F3 {
            self.panel(Panel::Settings);
            return;
        }
        if ctrl && k == K::s {
            self.done = true;
            return;
        }
        if k == K::Tab {
            self.switch_mode();
            return;
        }
        let dir = match k {
            K::Left => (-1, 0),
            K::Right => (1, 0),
            K::Up => (0, -1),
            K::Down => (0, 1),
            K::w if !ctrl && !alt => (0, -1),
            K::s if !ctrl && !alt => (0, 1),
            K::a if !ctrl && !alt && self.mode == Mode::Record => (-1, 0),
            K::d if !ctrl && !alt => (1, 0),
            _ => (0, 0),
        };
        if dir != (0, 0) {
            let (dx, dy) = dir;
            let b = self.screen.bounds();
            if let Some(i) = self.active {
                let mark = &mut self.marks[i];
                if ctrl {
                    let sign = if shift { -1 } else { 1 };
                    let old = mark.bounds();
                    if old.clip(b) == Some(old) {
                        mark.reshape(old.resized(dir, sign * dx, sign * dy, b));
                    }
                } else {
                    mark.shift(dx, dy);
                }
            } else if ctrl {
                let sign = if shift { -1 } else { 1 };
                self.r = self.r.resized(dir, sign * dx, sign * dy, b);
            } else {
                let old = self.r;
                self.r = self.r.moved(dx, dy, b);
                for m in &mut self.marks {
                    m.shift(self.r.x - old.x, self.r.y - old.y);
                }
            }
            self.refresh = true;
            return;
        }
        if self.mode == Mode::Record {
            match k {
                K::k => self.cfg.keys = !self.cfg.keys,
                K::c => self.cfg.camera = !self.cfg.camera,
                _ => {}
            }
            self.refresh = true;
            return;
        }
        if ctrl {
            match k {
                K::z => self.undo(shift),
                K::c => self.finish(Mode::Copy),
                _ => {}
            }
            return;
        }
        if alt {
            match k {
                K::p => self.finish(Mode::Pin),
                K::i => self.finish(Mode::Scroll),
                K::o => self.finish(Mode::Ocr),
                _ => {}
            }
            return;
        }
        match k {
            K::r => self.select_tool(Tool::Rectangle),
            K::o => self.select_tool(Tool::Oval),
            K::l => self.select_tool(Tool::Line),
            K::x => self.select_tool(Tool::Arrow),
            K::p => self.select_tool(Tool::Pen),
            K::t => self.select_tool(Tool::Text),
            K::b => self.select_tool(Tool::Blur),
            K::a => self.panel(Panel::Ai),
            K::Delete | K::BackSpace => {
                if let Some(i) = self.active.take() {
                    self.marks.remove(i);
                    self.refresh = true;
                }
            }
            _ => {}
        }
    }
    fn paint(&self, c: &Context) -> Result<()> {
        let r = self.r;
        let b = self.screen.bounds();
        c.set_source_pixbuf(&self.screen.image, 0., 0.);
        c.paint()?;
        c.save()?;
        draw::rect(c, b);
        draw::rect(c, r);
        c.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
        c.set_source_rgba(0.02, 0.04, 0.08, 0.48);
        c.fill()?;
        c.restore()?;
        if self.mode != Mode::Record {
            c.save()?;
            draw::rect(c, r);
            c.clip();
            draw::layer(c, &self.screen, &self.marks, self.cfg.shot_cursor)?;
            if let Some(i) = self.active {
                c.hex("#ffffff");
                c.set_line_width(1.);
                c.set_dash(&[4., 3.], 0.);
                draw::rect(c, self.marks[i].bounds());
                c.stroke()?;
            }
            c.restore()?;
        }
        c.hex("#008cff");
        c.set_line_width(2.);
        draw::rect(c, r);
        c.stroke()?;
        if self.selected {
            for x in [r.x, r.x + r.w / 2, r.right()] {
                for y in [r.y, r.y + r.h / 2, r.bottom()] {
                    if x == r.x + r.w / 2 && y == r.y + r.h / 2 {
                        continue;
                    }
                    c.arc(x as f64, y as f64, 4., 0., std::f64::consts::TAU);
                    c.hex("#ffffff");
                    c.fill_preserve()?;
                    c.hex("#008cff");
                    c.stroke()?;
                }
            }
        }
        let label = |x: i32, y: i32, t: &str| -> Result<()> {
            c.set_font_size(14.);
            let w = c.text_extents(t)?.x_advance() + 18.;
            c.set_source_rgba(0.05, 0.06, 0.09, 0.88);
            c.rectangle(x as f64, y as f64, w, 26.);
            c.fill()?;
            c.move_to((x + 9) as f64, (y + 18) as f64);
            c.hex("#ffffff");
            c.show_text(t)?;
            Ok(())
        };
        label(
            r.x.min((b.w - 135).max(0)),
            if r.y >= 32 { r.y - 31 } else { r.y + 6 },
            &format!("{} × {}", r.w, r.h),
        )?;
        if !self.selected || matches!(self.drag, Drag::New | Drag::Resize(_)) {
            let (x, y) = self.pointer;
            let (a, d) = (
                if x + 162 > b.w { x - 160 } else { x + 22 },
                if y + 154 > b.h { y - 150 } else { y + 22 },
            );
            c.save()?;
            c.rectangle(a as f64, d as f64, 135., 99.);
            c.clip();
            c.hex("#22242b");
            c.paint()?;
            c.translate((a + 63) as f64, (d + 45) as f64);
            c.scale(9., 9.);
            c.set_source_pixbuf(&self.screen.image, -(x as f64), -(y as f64));
            c.source().set_filter(gtk::cairo::Filter::Nearest);
            c.paint()?;
            c.restore()?;
            c.hex("#008cff");
            c.set_line_width(1.);
            c.rectangle((a + 63) as f64, (d + 45) as f64, 9., 9.);
            c.stroke()?;
            if b.contains((x, y)) {
                let im = &self.screen.image;
                let offset = (y * im.rowstride() + x * im.n_channels()) as usize;
                let bytes = im.read_pixel_bytes();
                let rgb = &bytes[offset..offset + 3];
                label(
                    a,
                    d + 99,
                    &format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
                )?;
            }
        }
        Ok(())
    }
}
fn finish_text(s: &mut State, view: &gtk::TextView, cancel: bool) {
    let buf = view.buffer();
    if let Some(i) = s.active {
        if !cancel {
            s.marks[i].text = buf
                .text(&buf.start_iter(), &buf.end_iter(), false)
                .to_string();
        }
        if s.marks[i].text.is_empty() {
            s.marks.remove(i);
            s.active = None;
        }
    }
    s.edit = false;
    s.refresh = true;
    view.set_visible(false);
    buf.set_text("");
}
fn button(
    row: &gtk::Box,
    state: &Shared,
    label: &str,
    tip: &str,
    on: bool,
    f: impl Fn(&mut State) + 'static,
) {
    let b = gtk::Button::with_label(label);
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    if let Some(icon) = crate::icons::icon(label) {
        b.set_child(Some(&icon));
    }
    b.set_tooltip_text(Some(tip));
    b.set_focusable(false);
    if on {
        b.add_css_class("selected");
    }
    let s = state.clone();
    b.connect_clicked(move |_| {
        let mut s = s.borrow_mut();
        f(&mut s);
        s.refresh = true;
    });
    row.append(&b);
}
fn sep(row: &gtk::Box) {
    row.append(&gtk::Separator::new(Vertical));
}
fn line(parent: &gtk::Box, title: &str) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 3);
    row.set_halign(gtk::Align::Center);
    if !title.is_empty() {
        let l = gtk::Label::new(Some(title));
        l.add_css_class("caption");
        row.append(&l);
    }
    parent.append(&row);
    row
}
fn options(parent: &gtk::Box, shared: &Shared, s: &State) {
    let cfg = &s.cfg;
    let video = s.mode == Mode::Record;
    let row = line(parent, "格式");
    let formats: &[&str] = if video { &VIDEOS } else { &IMAGES };
    for (i, fmt) in formats.iter().enumerate() {
        button(
            &row,
            shared,
            &fmt.to_uppercase(),
            fmt,
            if video { cfg.video } else { cfg.image } == i,
            move |s| {
                if video {
                    s.cfg.video = i
                } else {
                    s.cfg.image = i
                }
            },
        );
    }
    if video {
        let row = line(parent, "帧率");
        for n in RATES {
            button(
                &row,
                shared,
                &format!("{n} fps"),
                "每秒帧数",
                cfg.fps == n,
                move |s| s.cfg.fps = n,
            );
        }
        let row = line(parent, "声音");
        for (v, k) in [(1, "麦克风"), (2, "系统音频")] {
            button(&row, shared, k, k, cfg.audio & v != 0, move |s| {
                s.cfg.audio ^= v
            });
        }
        let row = line(parent, "鼠标");
        for (v, k) in [(1, "显示光标"), (2, "显示鼠标点击")] {
            button(&row, shared, k, k, cfg.mouse & v != 0, move |s| {
                s.cfg.mouse ^= v
            });
        }
    } else {
        sep(&row);
        button(
            &row,
            shared,
            "显示光标",
            "截图时包含光标",
            cfg.shot_cursor,
            |s| s.cfg.shot_cursor = !s.cfg.shot_cursor,
        );
        let row = line(parent, "边框效果");
        for (i, k) in ["无边框", "投影", "外边框", "样机"].iter().enumerate() {
            button(&row, shared, k, k, cfg.frame == i, move |s| s.cfg.frame = i);
        }
    }
    let row = line(parent, "保存到");
    let dest: &[&str] = if video {
        &["视频", "桌面", "指定位置", "每次询问"]
    } else {
        &["剪贴板", "桌面", "图片", "指定位置", "每次询问"]
    };
    for (i, k) in dest.iter().enumerate() {
        button(
            &row,
            shared,
            k,
            k,
            if video { cfg.video_dest } else { cfg.shot_dest } == i,
            move |s| {
                if video {
                    s.cfg.video_dest = i;
                    if i == 2 {
                        s.cfg.video_dir.clear();
                    }
                } else {
                    s.cfg.shot_dest = i;
                    if i == 3 {
                        s.cfg.shot_dir.clear();
                    }
                }
            },
        );
    }
}
fn rebuild(bar: &gtk::Box, shared: &Shared, s: &State) {
    while let Some(w) = bar.first_child() {
        bar.remove(&w);
    }
    let video = s.mode == Mode::Record;
    let row = line(bar, "");
    if video {
        button(
            &row,
            shared,
            "按键 K",
            "显示快捷键组合",
            s.cfg.keys,
            |s| s.cfg.keys = !s.cfg.keys,
        );
        button(
            &row,
            shared,
            "摄像头 C",
            "开启摄像头",
            s.cfg.camera,
            |s| s.cfg.camera = !s.cfg.camera,
        );
    } else {
        for (t, k, tip) in [
            (Tool::Rectangle, "▭", "矩形 R"),
            (Tool::Oval, "◯", "椭圆 O"),
            (Tool::Line, "╱", "直线 L"),
            (Tool::Arrow, "↗", "箭头 X"),
            (Tool::Pen, "✎", "画笔 P"),
            (Tool::Blur, "▦", "模糊 B"),
            (Tool::Text, "T", "文字 T"),
        ] {
            button(
                &row,
                shared,
                k,
                tip,
                s.tool == t || (t == Tool::Blur && s.tool == Tool::Mosaic),
                move |s| s.select_tool(t),
            );
        }
        sep(&row);
        button(&row, shared, "↶", "撤销 Ctrl+Z", false, |s| {
            s.undo(false)
        });
        button(
            &row,
            shared,
            "滚动",
            "滚动截图 Alt+I",
            s.mode == Mode::Scroll,
            |s| s.finish(Mode::Scroll),
        );
        button(
            &row,
            shared,
            "OCR",
            "识别文字 Alt+O",
            s.mode == Mode::Ocr,
            |s| s.finish(Mode::Ocr),
        );
        button(&row, shared, "贴图", "贴图 Alt+P", false, |s| {
            s.finish(Mode::Pin)
        });
        button(
            &row,
            shared,
            "AI",
            "AI 截图 A",
            s.panel == Panel::Ai,
            |s| s.panel(Panel::Ai),
        );
    }
    sep(&row);
    button(
        &row,
        shared,
        if video { "截图" } else { "录屏" },
        "切换模式 Tab",
        false,
        State::switch_mode,
    );
    button(
        &row,
        shared,
        "⚙",
        "设置 F3",
        s.panel == Panel::Settings,
        |s| s.panel(Panel::Settings),
    );
    if !video {
        button(
            &row,
            shared,
            "⧉",
            "复制到剪贴板 Ctrl+C",
            false,
            |s| s.finish(Mode::Copy),
        );
    }
    button(&row, shared, "×", "关闭 Esc", false, |s| {
        s.cancelled = true
    });
    button(
        &row,
        shared,
        if video { "● 开始" } else { "✓" },
        "确认 Enter",
        true,
        |s| s.done = true,
    );
    match s.panel {
        Panel::Settings => options(bar, shared, s),
        Panel::Ai => {
            let row = line(bar, "发送给 Deepin AI");
            for (i, k) in ["解释", "总结", "翻译", "问问 AI"].iter().enumerate() {
                button(&row, shared, k, k, false, move |s| {
                    s.finish(Mode::Ai(i as i32 + 1))
                });
            }
        }
        Panel::Help => {
            bar.append(&gtk::Label::new(Some("方向键移动选区   Ctrl + 方向键扩大   Ctrl + Shift + 方向键缩小\nR 矩形    O 椭圆    L 直线    X 箭头    P 画笔    B 模糊    T 文字\nCtrl+Z 撤销    Ctrl+Shift+Z 全部撤销    Delete 删除所选标注\nAlt+I 滚动    Alt+P 贴图    Alt+O 识别    F3 设置    Tab 切换模式\nEnter 确认    Esc 取消    Ctrl+Alt+R 停止录屏")));
        }
        Panel::Context => {
            let row = line(bar, "");
            button(&row, shared, "撤销", "Ctrl+Z", false, |s| s.undo(false));
            button(&row, shared, "保存", "Ctrl+S", false, |s| s.done = true);
            button(&row, shared, "退出", "Esc", false, |s| s.cancelled = true);
        }
        Panel::None if s.tool != Tool::Select => {
            let row = line(bar, "");
            if matches!(s.tool, Tool::Blur | Tool::Mosaic) {
                for (t, k) in [(Tool::Blur, "模糊"), (Tool::Mosaic, "马赛克")] {
                    button(&row, shared, k, k, s.tool == t, move |s| s.tool = t);
                }
                button(&row, shared, "椭圆", "椭圆区域", s.oval, |s| {
                    s.oval = !s.oval
                });
            } else {
                for (i, color) in draw::COLORS.iter().enumerate() {
                    button(&row, shared, "", color, i == s.cfg.color, move |s| {
                        s.cfg.color = i;
                        if let Some(n) = s.active {
                            s.marks[n].color = i;
                        }
                    });
                    let l = gtk::Label::new(None);
                    l.set_markup(&format!("<span foreground=\"{color}\">●</span>"));
                    row.last_child()
                        .unwrap()
                        .downcast::<gtk::Button>()
                        .unwrap()
                        .set_child(Some(&l));
                }
            }
            sep(&row);
            button(&row, shared, "−", "减小", false, |s| s.change_size(-2));
            row.append(&gtk::Label::new(Some(&format!("{}", s.cfg.size))));
            button(&row, shared, "+", "增大", false, |s| s.change_size(2));
        }
        _ => {}
    }
}
pub fn style() {
    let p = gtk::CssProvider::new();
    p.load_from_string("
    .capture { background: #111318; }
    .tools { background: rgba(31,34,42,0.98); color: white; border-radius: 12px; padding: 5px;
             border: 1px solid rgba(255,255,255,.2); box-shadow: 0 5px 14px rgba(0,0,0,.28); }
    .tools button {color: white; background: transparent; border: none; box-shadow: none;
        min-height: 32px; min-width: 29px; padding: 1px 4px; border-radius: 7px; font-size: 15px; font-weight: 500;}
    .tools button:hover {background: #535965;}
    .tools button.selected {background: #087bea;}
    .tools separator { background: #535965; margin: 6px 2px; }
    .tools .caption { color: #bec5d3; padding: 0 8px; }
    .countdown {background: rgba(25,28,36,.91); color: white; font-size: 54px; font-weight: bold;}
    .hint {background: #222733; color: white; font-size: 15px; padding: 8px;}");
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().unwrap(),
        &p,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
fn point(x: f64, y: f64, scale: i32) -> Point {
    (
        (x * scale as f64).round() as i32,
        (y * scale as f64).round() as i32,
    )
}
pub fn run(screen: Screen, cfg: Settings, mode: Mode, hide: bool) -> Result<Option<Selection>> {
    let bounds = screen.bounds();
    let pointer = screen.pointer;
    let shared = Rc::new(RefCell::new(State {
        screen,
        cfg,
        mode,
        r: bounds,
        selected: false,
        tool: Tool::Select,
        marks: vec![],
        active: None,
        oval: false,
        pointer,
        origin: pointer,
        initial: bounds,
        drag: Drag::Idle,
        panel: Panel::None,
        done: false,
        cancelled: false,
        refresh: true,
        edit: false,
    }));
    let initial = shared.borrow().under(pointer);
    shared.borrow_mut().r = initial;
    let win = gtk::Window::builder()
        .title("截图录屏")
        .decorated(false)
        .build();
    win.add_css_class("capture");
    let scale = win.scale_factor();
    let (w, h) = (bounds.w / scale, bounds.h / scale);
    win.set_default_size(w, h);
    let overlay = gtk::Overlay::new();
    let canvas = gtk::DrawingArea::new();
    canvas.set_cursor_from_name(Some("crosshair"));
    overlay.set_child(Some(&canvas));
    let bar = gtk::Box::new(Vertical, 4);
    bar.add_css_class("tools");
    let holder = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .child(&bar)
        .build();
    holder.set_visible(false);
    overlay.add_overlay(&holder);
    let entry = gtk::TextView::builder()
        .tooltip_text("Enter 确认，Shift+Enter 换行，Esc 取消")
        .width_request(220)
        .left_margin(6)
        .right_margin(6)
        .top_margin(6)
        .bottom_margin(6)
        .wrap_mode(gtk::WrapMode::WordChar)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .visible(false)
        .build();
    overlay.add_overlay(&entry);
    win.set_child(Some(&overlay));
    let s = shared.clone();
    canvas.set_draw_func(move |_, c, _, _| {
        c.scale(1. / scale as f64, 1. / scale as f64);
        if let Err(e) = s.borrow().paint(c) {
            eprintln!("{e}");
        }
    });
    let s = shared.clone();
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(move |ev, x, y| {
        let mut s = s.borrow_mut();
        let p = point(x, y, scale);
        s.motion(
            p,
            ev.current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK),
        );
        let area = ev.widget().unwrap();
        let cursor = if !s.selected || s.tool != Tool::Select {
            "crosshair"
        } else {
            match s.r.edges(p) {
                (-1, -1) | (1, 1) => "nwse-resize",
                (-1, 1) | (1, -1) => "nesw-resize",
                (0, 0) if s.r.contains(p) => "move",
                (0, 0) => "crosshair",
                (0, _) => "ns-resize",
                _ => "ew-resize",
            }
        };
        area.set_cursor_from_name(Some(cursor));
        area.queue_draw();
    });
    canvas.add_controller(motion);
    let click = gtk::GestureClick::new();
    click.set_button(0);
    let s = shared.clone();
    let text = entry.clone();
    click.connect_pressed(move |ev, n, x, y| {
        if text.is_visible() {
            finish_text(&mut s.borrow_mut(), &text, false);
            return;
        }
        let mut s = s.borrow_mut();
        match ev.current_button() {
            1 => s.press(point(x, y, scale), n == 2),
            3 if s.selected => s.panel(Panel::Context),
            3 => s.cancelled = true,
            _ => {}
        }
    });
    let s = shared.clone();
    click.connect_released(move |ev, _, x, y| {
        if ev.current_button() == 1 {
            let mut s = s.borrow_mut();
            s.release(
                point(x, y, scale),
                ev.current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK),
            );
            if hide || matches!(s.mode, Mode::Ocr | Mode::Scroll) {
                s.done = true;
            }
        }
    });
    canvas.add_controller(click);
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let s = shared.clone();
    wheel.connect_scroll(move |_, _, dy| {
        let mut s = s.borrow_mut();
        if s.tool != Tool::Select {
            s.change_size(if dy < 0. { 2 } else { -2 });
        }
        glib::Propagation::Stop
    });
    canvas.add_controller(wheel);
    let s = shared.clone();
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let text = entry.clone();
    keys.connect_key_pressed(move |_, k, _, m| {
        if text.is_visible() {
            if k == gdk::Key::Escape
                || matches!(k, gdk::Key::Return | gdk::Key::KP_Enter)
                    && !m.contains(gdk::ModifierType::SHIFT_MASK)
            {
                finish_text(&mut s.borrow_mut(), &text, k == gdk::Key::Escape);
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }
        s.borrow_mut().key(k, m);
        glib::Propagation::Stop
    });
    win.add_controller(keys);
    screen::present(&win, bounds, screen::Role::Selection)?;
    while win.is_visible() && !stopped() {
        pump(10);
        let mut s = shared.borrow_mut();
        if s.done || s.cancelled {
            break;
        }
        if s.refresh {
            s.refresh = false;
            canvas.queue_draw();
            if s.edit && !entry.is_visible() {
                if let Some(i) = s.active {
                    entry.buffer().set_text(&s.marks[i].text);
                }
                entry.set_margin_start((s.origin.0 / scale).min((w - 230).max(0)));
                entry.set_margin_top((s.origin.1 / scale - 24).max(0));
                entry.set_visible(true);
                entry.grab_focus();
            }
            let show = !hide
                && (s.selected || s.panel == Panel::Help)
                && matches!(s.drag, Drag::Idle)
                && !s.edit;
            holder.set_visible(show);
            if show {
                rebuild(&bar, &shared, &s);
                // On narrow outputs the toolbar scrolls inside the holder.
                let (min_width, natural_width, ..) = bar.measure(Horizontal, -1);
                let bw = (natural_width + 2).min((w - 16).max(1));
                let bh = (bar.measure(Vertical, bw.max(min_width)).1 + 2).min((h - 16).max(1));
                holder.set_size_request(bw, bh);
                let left = (s.r.right() / scale - bw).clamp(8, (w - bw - 8).max(8));
                let mut top = s.r.bottom() / scale + 10;
                if top + bh + 8 > h {
                    top = s.r.y / scale - bh - 10;
                    if top < 8 {
                        top = (s.r.bottom() / scale - bh - 12).max(8);
                    }
                }
                holder.set_margin_start(left);
                holder.set_margin_top(top);
            }
        }
    }
    win.destroy();
    pump(65);
    let s = shared.borrow();
    if !s.done || s.cancelled || stopped() {
        return Ok(None);
    }
    let image = if matches!(s.mode, Mode::Record | Mode::Scroll) {
        None
    } else {
        Some(draw::render(&s.screen, s.r, &s.marks, &s.cfg)?)
    };
    Ok(Some(Selection {
        mode: s.mode,
        rect: s.r,
        cfg: s.cfg.clone(),
        image,
    }))
}
