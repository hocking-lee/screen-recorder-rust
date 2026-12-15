use crate::{
    STOP,
    geometry::Rect,
    options::Settings,
    screen::{self, X11},
};
use anyhow::Result;
use gtk::prelude::*;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        shape::{self, SK, SO},
        xproto::*,
    },
};

pub struct Indicator {
    x: X11,
    area: Rect,
    ring: Option<Window>,
    last_buttons: u16,
    clicked: Option<Instant>,
    keys: Vec<(u8, u32)>,
    hint: Option<(gtk::Window, Instant, String)>,
}
// Draw only outside the captured rectangle. The empty input region leaves
// applications under the border usable even without a compositor.
fn outline(x: &X11, area: Rect) -> Result<()> {
    if area == x.bounds()? {
        return Ok(());
    }
    let id = x.conn.generate_id()?;
    let w = u16::try_from(area.w + 4)?;
    let h = u16::try_from(area.h + 4)?;
    x.conn
        .create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            id,
            x.root,
            (area.x - 2).try_into()?,
            (area.y - 2).try_into()?,
            w,
            h,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(0x008cff),
        )?
        .check()?;
    let inside = Rectangle {
        x: 2,
        y: 2,
        width: w - 4,
        height: h - 4,
    };
    shape::rectangles(
        &x.conn,
        SO::SUBTRACT,
        SK::BOUNDING,
        ClipOrdering::UNSORTED,
        id,
        0,
        0,
        &[inside],
    )?
    .check()?;
    shape::rectangles(
        &x.conn,
        SO::SET,
        SK::INPUT,
        ClipOrdering::UNSORTED,
        id,
        0,
        0,
        &[],
    )?
    .check()?;
    x.conn.map_window(id)?.check()?;
    Ok(())
}
impl Indicator {
    pub fn start(area: Rect, cfg: &Settings) -> Result<Self> {
        let x = X11::connect()?;
        if let Err(err) = outline(&x, area) {
            eprintln!("录制边框不可用 {err}");
        }
        let lo = x.conn.setup().min_keycode;
        let map = x
            .conn
            .get_keyboard_mapping(lo, x.conn.setup().max_keycode - lo + 1)?
            .reply()?;
        let keys: Vec<_> = map
            .keysyms
            .chunks(map.keysyms_per_keycode as usize)
            .enumerate()
            .map(|(i, c)| (lo + i as u8, c[0]))
            .collect();
        if let Some(&(code, _)) = keys.iter().find(|(_, k)| *k == b'r' as u32) {
            for lock in [
                ModMask::default(),
                ModMask::LOCK,
                ModMask::M2,
                ModMask::M2 | ModMask::LOCK,
            ] {
                let _ = x
                    .conn
                    .grab_key(
                        false,
                        x.root,
                        ModMask::CONTROL | ModMask::M1 | lock,
                        code,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )?
                    .check();
            }
        }
        let ring = if cfg.mouse & 2 != 0 {
            let id = x.conn.generate_id()?;
            x.conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                id,
                x.root,
                0,
                0,
                44,
                44,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new()
                    .override_redirect(1)
                    .background_pixel(0xff6347),
            )?;
            let mut pixels = vec![];
            for y in 0i16..44 {
                for x in 0i16..44 {
                    if (18 * 18..=21 * 21).contains(&((x - 22).pow(2) + (y - 22).pow(2))) {
                        pixels.push(Rectangle {
                            x,
                            y,
                            width: 1,
                            height: 1,
                        });
                    }
                }
            }
            shape::rectangles(
                &x.conn,
                SO::SET,
                SK::BOUNDING,
                ClipOrdering::UNSORTED,
                id,
                0,
                0,
                &pixels,
            )?
            .check()?;
            shape::rectangles(
                &x.conn,
                SO::SET,
                SK::INPUT,
                ClipOrdering::UNSORTED,
                id,
                0,
                0,
                &[],
            )?
            .check()?;
            Some(id)
        } else {
            None
        };
        Ok(Self {
            x,
            area,
            ring,
            last_buttons: 0,
            clicked: None,
            keys: if cfg.keys { keys } else { vec![] },
            hint: None,
        })
    }
    pub fn update(&mut self) -> Result<()> {
        let x = &self.x;
        while let Some(e) = x.conn.poll_for_event()? {
            if matches!(e, Event::KeyPress(_)) {
                STOP.store(true, Ordering::Relaxed);
            }
        }
        if self.ring.is_none() && self.keys.is_empty() {
            return Ok(());
        }
        let p = x.conn.query_pointer(x.root)?.reply()?;
        let mask = u16::from(p.mask);
        if let Some(id) = self.ring {
            let buttons = mask & 0x700;
            if buttons & !self.last_buttons != 0
                && self.area.contains((p.root_x.into(), p.root_y.into()))
            {
                x.conn.configure_window(
                    id,
                    &ConfigureWindowAux::new()
                        .x(p.root_x as i32 - 22)
                        .y(p.root_y as i32 - 22)
                        .stack_mode(StackMode::ABOVE),
                )?;
                x.conn.map_window(id)?;
                self.clicked = Some(Instant::now());
            }
            self.last_buttons = buttons;
            if self
                .clicked
                .is_some_and(|t| t.elapsed() > Duration::from_millis(330))
            {
                x.conn.unmap_window(id)?;
                self.clicked = None;
            }
        }
        if !self.keys.is_empty() {
            // Only show shortcuts and navigation keys. Never display typed text.
            let pressed = x.conn.query_keymap()?.reply()?.keys;
            let label = self
                .keys
                .iter()
                .filter(|(n, _)| pressed[*n as usize / 8] & (1 << (n % 8)) != 0)
                .find_map(|(_, sym)| shortcut(mask, *sym));
            if let Some(label) = label {
                if let Some((_, t, old)) = &mut self.hint
                    && *old == label
                {
                    *t = Instant::now();
                } else {
                    self.clear();
                    let win = gtk::Window::builder()
                        .title("快捷键")
                        .focusable(false)
                        .decorated(false)
                        .child(&gtk::Label::new(Some(&label)))
                        .build();
                    win.add_css_class("hint");
                    win.present();
                    let r = Rect {
                        x: (self.area.x + self.area.w / 2 - 95).max(0),
                        y: (self.area.bottom() - 80).max(0),
                        w: 190,
                        h: 44,
                    };
                    screen::place(&win, r, true)?;
                    self.hint = Some((win, Instant::now(), label));
                }
            } else if self
                .hint
                .as_ref()
                .is_some_and(|(_, t, _)| t.elapsed() > Duration::from_millis(850))
            {
                self.clear();
            }
        }
        self.x.conn.flush()?;
        Ok(())
    }
    fn clear(&mut self) {
        if let Some((win, _, _)) = self.hint.take() {
            win.destroy();
        }
    }
}
impl Drop for Indicator {
    fn drop(&mut self) {
        self.clear();
    }
}
fn shortcut(mask: u16, key: u32) -> Option<String> {
    let tail = match key {
        0xffbe..=0xffc9 => format!("F{}", key - 0xffbe + 1),
        0xff51..=0xff54 => ["←", "↑", "→", "↓"][(key - 0xff51) as usize].to_owned(),
        0xff1b => "Esc".into(),
        0xff0d => "Enter".into(),
        0xff09 => "Tab".into(),
        0x20..=0x7e if mask & 0x4c != 0 => (key as u8 as char).to_ascii_uppercase().to_string(),
        _ => return None,
    };
    let mut parts = vec![];
    for (v, name) in [(4, "Ctrl"), (8, "Alt"), (64, "Super"), (1, "Shift")] {
        if mask & v != 0 {
            parts.push(name)
        }
    }
    parts.push(&tail);
    Some(parts.join(" + "))
}
#[cfg(test)]
mod tests {
    #[test]
    fn no_plain_text() {
        assert_eq!(super::shortcut(1, 97), None);
        assert_eq!(super::shortcut(4, 97).as_deref(), Some("Ctrl + A"));
    }
}
