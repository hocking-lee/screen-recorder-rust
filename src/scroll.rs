use crate::{
    geometry::Rect,
    pump,
    screen::{self, X11},
    stopped,
};
use anyhow::{Context, Result, ensure};
use gtk::{
    gdk,
    gdk_pixbuf::{Colorspace, Pixbuf},
    glib,
    prelude::*,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

// Compare a sparse grid across the common part of consecutive frames.
// Exclude the edges so fixed scroll bars and borders don't dominate.
fn displacement(a: &[u8], b: &[u8], w: usize, h: usize) -> Option<usize> {
    let mut best = (u64::MAX, 0);
    for dy in 0..=h * 4 / 5 {
        let mut diff = 0u64;
        for i in 1..=16 {
            let y = (h - dy) * i / 17;
            for col in 1..=24 {
                let x = w * col / 25;
                let off = (y * w + x) * 4;
                for k in 0..3 {
                    diff += a[off + dy * w * 4 + k].abs_diff(b[off + k]) as u64;
                }
            }
            if diff >= best.0 {
                break;
            }
        }
        if diff < best.0 {
            best = (diff, dy);
        }
    }
    (best.0 < 16 * 24 * 3 * 12).then_some(best.1)
}
pub fn run(r: Rect, interactive: bool) -> Result<Pixbuf> {
    ensure!(!screen::wayland(), "自动滚动截图需要 X11 的 XTest 扩展");
    ensure!(r.w >= 40 && r.h >= 60, "滚动区域太小");
    let x = X11::connect()?;
    let (w, h) = (r.w as usize, r.h as usize);
    let mut prev = x.capture(r)?.read_pixel_bytes();
    let mut joined = prev.to_vec();
    let mut height = h;
    let win = gtk::Window::builder()
        .title("滚动截图")
        .decorated(false)
        .build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    row.add_css_class("tools");
    let info = gtk::Label::new(Some("滚动鼠标滚轮或单击自动滚动"));
    row.append(&info);
    let auto = Rc::new(Cell::new(!interactive));
    let stop = Rc::new(Cell::new(false));
    let cancel = Rc::new(Cell::new(false));
    let play = gtk::Button::with_label("自动滚动");
    let a = auto.clone();
    play.connect_clicked(move |b| {
        a.set(!a.get());
        b.set_label(if a.get() { "暂停" } else { "自动滚动" });
    });
    row.append(&play);
    for (label, flag) in [("完成", stop.clone()), ("取消", cancel.clone())] {
        let b = gtk::Button::with_label(label);
        b.connect_clicked(move |_| flag.set(true));
        row.append(&b);
    }
    let keys = gtk::EventControllerKey::new();
    let done = stop.clone();
    let esc = cancel.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            esc.set(true);
        }
        if key == gdk::Key::Return {
            done.set(true);
        }
        glib::Propagation::Proceed
    });
    win.add_controller(keys);
    win.set_child(Some(&row));
    let b = x.bounds()?;
    if interactive {
        win.present();
        let y = if r.y >= 58 {
            r.y - 58
        } else if r.bottom() + 58 <= b.h {
            r.bottom() + 5
        } else {
            0
        };
        screen::place(
            &win,
            Rect {
                x: r.x.min((b.w - 460).max(0)),
                y,
                w: 460,
                h: 48,
            },
            false,
        )?;
    }
    let mut idle = 0;
    let mut last = Instant::now();
    let max_height = 32000.min(256 * 1024 * 1024 / (w * 4));
    while !stopped() && !stop.get() && !cancel.get() && (!interactive || win.is_visible()) {
        if auto.get() {
            x.wheel(r, true)?;
        }
        pump(210);
        let next = x.capture(r)?.read_pixel_bytes();
        let mut up = false;
        let mut delta = displacement(&prev, &next, w, h);
        if delta.is_none() && !auto.get() {
            delta = displacement(&next, &prev, w, h);
            up = true;
        }
        match delta {
            Some(0) => {
                idle += 1;
                if auto.get() && idle >= 3 {
                    break;
                }
            }
            Some(dy) => {
                if height + dy > max_height {
                    break;
                }
                if up {
                    joined.splice(0..0, next[..dy * w * 4].iter().copied());
                } else {
                    joined.extend_from_slice(&next[(h - dy) * w * 4..]);
                }
                height += dy;
                prev = next;
                idle = 0;
                last = Instant::now();
                info.set_text(&format!("{w} × {height}"));
            }
            None => {
                if !interactive {
                    anyhow::bail!("无法匹配滚动内容，请缩小选区并避开固定栏")
                }
                auto.set(false);
                play.set_label("自动滚动");
                info.set_text("请放慢滚动速度或回滚");
                if last.elapsed() > Duration::from_secs(180) {
                    break;
                }
            }
        }
    }
    win.destroy();
    ensure!(!cancel.get() && !stopped(), "已取消滚动截图");
    ensure!(height > h, "未检测到滚动内容，请检查选区");
    Ok(Pixbuf::from_mut_slice(
        joined,
        Colorspace::Rgb,
        true,
        8,
        r.w,
        height.try_into().context("图像过长")?,
        r.w * 4,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlap() {
        let img: Vec<u8> = (0..120 * 80 * 4)
            .map(|i| (((i as u64 * 982451653) >> 13) % 251) as u8)
            .collect();
        let n = 80 * 4;
        assert_eq!(displacement(&img, &img[n * 21..], 80, 80), Some(21));
        assert_eq!(displacement(&img, &img, 80, 80), Some(0));
        assert_eq!(displacement(&img, &vec![0; 80 * n], 80, 80), None);
    }
}
