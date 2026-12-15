use crate::geometry::{Point, Rect};
use anyhow::{Context, Result, ensure};
use gtk::{
    gdk,
    gdk_pixbuf::{Colorspace, Pixbuf},
    glib,
    prelude::*,
};
use x11rb::{
    connection::Connection,
    protocol::{xfixes, xproto::*, xtest},
    rust_connection::RustConnection,
};

pub fn wayland() -> bool {
    gdk::Display::default().is_some_and(|d| d.type_().name().contains("Wayland"))
}
pub struct Screen {
    pub image: Pixbuf,
    pub windows: Vec<Rect>,
    pub pointer: Point,
    pub cursor: Option<(Point, Pixbuf)>,
}
impl Screen {
    pub fn bounds(&self) -> Rect {
        Rect::full(self.image.width(), self.image.height())
    }
    pub fn capture() -> Result<Self> {
        if wayland() {
            let image = crate::portal::screenshot()?;
            return Ok(Self {
                image,
                windows: vec![],
                pointer: (0, 0),
                cursor: None,
            });
        }
        let x = X11::connect()?;
        let bounds = x.bounds()?;
        let image = x.capture(bounds)?;
        let p = x.conn.query_pointer(x.root)?.reply()?;
        Ok(Self {
            image,
            windows: x.windows(bounds)?,
            pointer: (p.root_x.into(), p.root_y.into()),
            cursor: x.cursor().ok(),
        })
    }
}
pub struct X11 {
    pub conn: RustConnection,
    pub root: Window,
}
impl X11 {
    pub fn connect() -> Result<Self> {
        let (conn, i) = x11rb::connect(None).context("无法连接 X11")?;
        let root = conn.setup().roots[i].root;
        Ok(Self { conn, root })
    }
    pub fn bounds(&self) -> Result<Rect> {
        let g = self.conn.get_geometry(self.root)?.reply()?;
        Ok(Rect::full(g.width.into(), g.height.into()))
    }
    pub fn capture(&self, r: Rect) -> Result<Pixbuf> {
        let im = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                r.x.try_into()?,
                r.y.try_into()?,
                r.w.try_into()?,
                r.h.try_into()?,
                u32::MAX,
            )?
            .reply()?;
        let fmt = self
            .conn
            .setup()
            .pixmap_formats
            .iter()
            .find(|f| f.depth == im.depth)
            .context("无法读取 X11 像素格式")?;
        ensure!(
            fmt.bits_per_pixel == 32
                && im.depth == 24
                && self.conn.setup().image_byte_order == ImageOrder::LSB_FIRST,
            "不支持此 X11 像素格式，需 24 位 TrueColor"
        );
        let mut data = im.data;
        for p in data.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Ok(Pixbuf::from_mut_slice(
            data,
            Colorspace::Rgb,
            true,
            8,
            r.w,
            r.h,
            r.w * 4,
        ))
    }
    fn cursor(&self) -> Result<(Point, Pixbuf)> {
        xfixes::query_version(&self.conn, 4, 0)?.reply()?;
        let c = xfixes::get_cursor_image(&self.conn)?.reply()?;
        let mut rgba = Vec::with_capacity(c.cursor_image.len() * 4);
        for val in c.cursor_image {
            let [a, r, g, b] = val.to_be_bytes();
            let un = |n: u8| ((n as u32 * 255) / a.max(1) as u32).min(255) as u8;
            rgba.extend([un(r), un(g), un(b), a]);
        }
        let w = c.width as i32;
        Ok((
            (c.x as i32 - c.xhot as i32, c.y as i32 - c.yhot as i32),
            Pixbuf::from_mut_slice(rgba, Colorspace::Rgb, true, 8, w, c.height as i32, w * 4),
        ))
    }
    fn atom(&self, s: &str) -> Result<Atom> {
        Ok(self.conn.intern_atom(false, s.as_bytes())?.reply()?.atom)
    }
    fn values(&self, w: Window, k: &str) -> Vec<u32> {
        self.atom(k)
            .ok()
            .and_then(|atom| {
                self.conn
                    .get_property(false, w, atom, AtomEnum::ANY, 0, 65536)
                    .ok()?
                    .reply()
                    .ok()
            })
            .and_then(|p| Some(p.value32()?.collect()))
            .unwrap_or_default()
    }
    fn windows(&self, bounds: Rect) -> Result<Vec<Rect>> {
        let mut ids = self.values(self.root, "_NET_CLIENT_LIST_STACKING");
        if ids.is_empty() {
            ids = self.conn.query_tree(self.root)?.reply()?.children;
        }
        let ignore = [
            self.atom("_NET_WM_WINDOW_TYPE_DESKTOP")?,
            self.atom("_NET_WM_WINDOW_TYPE_DOCK")?,
        ];
        let mut out = vec![];
        for id in ids.into_iter().rev() {
            let Ok(a) = self.conn.get_window_attributes(id)?.reply() else {
                continue;
            };
            if a.map_state != MapState::VIEWABLE
                || a.class == WindowClass::INPUT_ONLY
                || self
                    .values(id, "_NET_WM_WINDOW_TYPE")
                    .iter()
                    .any(|t| ignore.contains(t))
            {
                continue;
            }
            let Ok(g) = self.conn.get_geometry(id)?.reply() else {
                continue;
            };
            let Ok(p) = self
                .conn
                .translate_coordinates(id, self.root, 0, 0)?
                .reply()
            else {
                continue;
            };
            let mut r = Rect {
                x: p.dst_x.into(),
                y: p.dst_y.into(),
                w: g.width.into(),
                h: g.height.into(),
            };
            if let [l, t_right, t, b] = self.values(id, "_NET_FRAME_EXTENTS").as_slice()
                && [l, t_right, t, b].iter().all(|v| **v < 4096)
            {
                r.x -= *l as i32;
                r.y -= *t as i32;
                r.w += (l + t_right) as i32;
                r.h += (t + b) as i32;
            }
            if let Some(r) = r.clip(bounds).filter(|v| v.w > 4 && v.h > 4) {
                out.push(r);
            }
        }
        Ok(out)
    }
    pub fn wheel(&self, r: Rect, down: bool) -> Result<()> {
        xtest::fake_input(
            &self.conn,
            MOTION_NOTIFY_EVENT,
            0,
            0,
            self.root,
            (r.x + r.w / 2) as i16,
            (r.y + r.h / 2) as i16,
            0,
        )?;
        for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            xtest::fake_input(
                &self.conn,
                event,
                if down { 5 } else { 4 },
                0,
                self.root,
                0,
                0,
                0,
            )?;
        }
        self.conn.flush()?;
        Ok(())
    }
}

unsafe extern "C" {
    fn gdk_x11_surface_get_xid(surface: *mut gdk::ffi::GdkSurface) -> std::ffi::c_ulong;
}
pub fn place(win: &gtk::Window, r: Rect, pass: bool) -> Result<()> {
    use glib::translate::ToGlibPtr;
    let surface = win.surface().context("窗口尚未显示")?;
    if pass {
        surface.set_input_region(Some(&gtk::cairo::Region::create()));
    }
    if wayland() {
        return Ok(());
    }
    // SAFETY: the referenced surface is alive and belongs to the X11 backend.
    ensure!(
        surface.display().type_().name().contains("X11"),
        "需要 X11 窗口"
    );
    surface.display().sync();
    let id = unsafe { gdk_x11_surface_get_xid(surface.to_glib_none().0) } as u32;
    let x = X11::connect()?;
    x.conn
        .configure_window(
            id,
            &ConfigureWindowAux::new()
                .x(r.x)
                .y(r.y)
                .width(r.w as u32)
                .height(r.h as u32)
                .stack_mode(StackMode::ABOVE),
        )?
        .check()?;
    let state = x.atom("_NET_WM_STATE")?;
    let data = [1, x.atom("_NET_WM_STATE_ABOVE")?, 0, 1, 0];
    x.conn.send_event(
        false,
        x.root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ClientMessageEvent::new(32, id, state, data),
    )?;
    x.conn.flush()?;
    Ok(())
}
