use crate::{
    bus,
    geometry::Rect,
    options::{Args, IMAGES, Mode, Settings, VIDEOS},
    pump, screen, stopped,
};
use anyhow::{Context, Result, ensure};
use gtk::{gdk, gdk_pixbuf::Pixbuf, gio, glib, prelude::*};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn notify(title: &str, msg: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "截图录屏", "-i", "camera-photo", "--", title, msg])
        .output();
}
pub fn extension(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn unique(dir: &Path, base: &str, fmt: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.{fmt}"));
    for n in 1.. {
        if !p.exists() {
            break;
        }
        p = dir.join(format!("{base}_{n}.{fmt}"));
    }
    p
}
pub enum Destination {
    File(PathBuf),
    Clipboard,
    Cancel,
}
pub fn destination(a: &Args, mode: Mode, s: &mut Settings) -> Result<Destination> {
    let video = mode == Mode::Record;
    let explicit = a
        .record_full
        .as_ref()
        .or(a.save_path.as_ref())
        .filter(|p| !p.as_os_str().is_empty());
    if !video
        && (a.clipboard
            || mode == Mode::Copy
            || !a.custom && explicit.is_none() && s.shot_dest == 0)
    {
        return Ok(Destination::Clipboard);
    }
    let fmt = if video {
        VIDEOS[s.video]
    } else {
        IMAGES[s.image]
    };
    let stem = match mode {
        Mode::Record => "录屏",
        Mode::Scroll => "截图_滚动截图",
        _ => "截图",
    };
    let stamp = glib::DateTime::now_local()?.format("%Y%m%d%H%M%S")?;
    let mut base = format!("{stem}_{stamp}");
    let mut dir = s.directory(video);
    let mut file = None;
    let ask = if video {
        s.video_dest == 3 || s.video_dest == 2 && s.video_dir.as_os_str().is_empty()
    } else {
        s.shot_dest == 4 || s.shot_dest == 3 && s.shot_dir.as_os_str().is_empty()
    };
    if let Some(p) = explicit {
        if a.record_full.is_some() && !p.is_dir() && p.extension().is_none() {
            if let Some(name) = p.file_name() {
                base = format!("{stem}_{}_{stamp}", name.to_string_lossy());
            }
            if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                dir = parent.to_owned();
            }
        } else if p.is_dir() || p.extension().is_none() {
            dir = p.clone()
        } else {
            file = Some(p.clone())
        }
    } else if a.custom {
        dir = glib::user_cache_dir().join("deepin-screen-recorder/customsave");
    } else if ask {
        let dialog = gtk::FileDialog::builder()
            .title("保存")
            .initial_name(format!("{base}.{fmt}"))
            .build();
        if dir.is_dir() {
            dialog.set_initial_folder(Some(&gio::File::for_path(&dir)));
        }
        let chosen =
            match glib::MainContext::default().block_on(dialog.save_future(None::<&gtk::Window>)) {
                Ok(v) => v,
                Err(e)
                    if e.matches(gtk::DialogError::Dismissed)
                        || e.matches(gtk::DialogError::Cancelled) =>
                {
                    return Ok(Destination::Cancel);
                }
                Err(e) => return Err(e.into()),
            };
        let mut p = chosen.path().context("请选择本地目录")?;
        if p.extension().is_none() {
            p.set_extension(fmt);
        }
        if let Some(parent) = p.parent() {
            if video && s.video_dest == 2 {
                s.video_dir = parent.to_owned();
            }
            if !video && s.shot_dest == 3 {
                s.shot_dir = parent.to_owned();
            }
        }
        file = Some(p);
    }
    let path = std::path::absolute(file.unwrap_or_else(|| unique(&dir, &base, fmt)))?;
    let ext = extension(&path);
    ensure!(
        if video {
            VIDEOS.contains(&ext.as_str())
        } else {
            IMAGES.contains(&ext.as_str()) || ext == "jpeg"
        },
        "不支持的输出格式 .{ext}"
    );
    let parent = path.parent().context("无效路径")?;
    fs::create_dir_all(parent)?;
    ensure!(
        !path.exists() || a.save_path.is_none() && a.record_full.is_none(),
        "文件已存在，未覆盖 {}",
        path.display()
    );
    Ok(Destination::File(path))
}
pub fn save(p: &Path, im: &Pixbuf, replace: bool) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(p.parent().context("无法确定目标目录")?)?;
    let ext = extension(p);
    let fmt = match ext.as_str() {
        "jpg" | "jpeg" => "jpeg",
        _ => &ext,
    };
    let data = im.save_to_bufferv(
        fmt,
        if fmt == "jpeg" {
            &[("quality", "95")]
        } else {
            &[]
        },
    )?;
    tmp.write_all(&data)?;
    if replace {
        tmp.persist(p)?;
    } else {
        tmp.persist_noclobber(p)?;
    }
    Ok(())
}

// X11 clipboard contents are owned by a living client until a manager takes over.
pub fn copy(im: &Pixbuf) -> Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--own-clipboard")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&im.save_to_bufferv("png", &[])?)?;
    let mut ready = [0u8];
    child
        .stdout
        .take()
        .unwrap()
        .read_exact(&mut ready)
        .context("设置剪贴板失败")?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
pub fn own_clipboard() -> Result<()> {
    let im = Pixbuf::from_read(std::io::stdin())?;
    let clip = gdk::Display::default().unwrap().clipboard();
    clip.set_texture(&gdk::Texture::for_pixbuf(&im));
    clip.display().sync();
    std::io::stdout().write_all(b"1")?;
    std::io::stdout().flush()?;
    let event_loop = glib::MainLoop::new(None, false);
    let l = event_loop.clone();
    clip.connect_changed(move |clip| {
        if !clip.is_local() {
            l.quit()
        }
    });
    let l = event_loop.clone();
    clip.store_async(glib::Priority::DEFAULT, gio::Cancellable::NONE, move |r| {
        if r.is_ok() {
            l.quit()
        }
    });
    if clip.is_local() {
        event_loop.run();
    }
    Ok(())
}
pub fn pin(im: &Pixbuf, r: Rect) -> Result<()> {
    let pic = gtk::Picture::for_paintable(&gdk::Texture::for_pixbuf(im));
    let win = gtk::Window::builder()
        .title("贴图")
        .decorated(false)
        .child(&pic)
        .build();
    win.set_default_size(r.w, r.h);
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.connect_pressed(move |g, n, x, y| {
        let Some(win) = g.widget().and_then(|w| w.downcast::<gtk::Window>().ok()) else {
            return;
        };
        if n == 2 || g.current_button() == 3 {
            win.close();
        } else if let (Some(t), Some(d)) = (
            win.surface()
                .and_then(|s| s.downcast::<gdk::Toplevel>().ok()),
            g.current_event_device(),
        ) {
            t.begin_move(&d, 1, x, y, g.current_event_time());
        }
    });
    win.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    let image = im.clone();
    keys.connect_key_pressed(move |k, key, _, m| {
        if key == gdk::Key::Escape {
            k.widget().unwrap().set_visible(false);
        }
        if key == gdk::Key::c && m.contains(gdk::ModifierType::CONTROL_MASK) {
            let _ = copy(&image);
        }
        glib::Propagation::Proceed
    });
    win.add_controller(keys);
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.connect_scroll(move |ev, _, dy| {
        if let Some(w) = ev.widget().and_then(|w| w.downcast::<gtk::Window>().ok()) {
            let scale = if dy < 0. { 1.1 } else { 0.9 };
            let width = ((w.width() as f64 * scale) as i32).clamp(32, 8192);
            w.set_default_size(width, (width as f64 * r.h as f64 / r.w as f64) as i32);
        }
        glib::Propagation::Stop
    });
    win.add_controller(scroll);
    win.present();
    screen::place(&win, r, false)?;
    while win.is_visible() && !stopped() {
        pump(30)
    }
    win.destroy();
    Ok(())
}
pub fn send_image(im: &Pixbuf, m: Mode, r: Rect) -> Result<()> {
    let dir = glib::user_cache_dir().join("deepin-screen-recorder");
    fs::create_dir_all(&dir)?;
    let file = tempfile::Builder::new()
        .prefix("capture-")
        .suffix(".png")
        .tempfile_in(dir)?;
    im.savev(file.path(), "png", &[])?;
    let path = file.path().to_string_lossy();
    match m {
        Mode::Ai(n) => {
            let (method, params) = if n == 4 {
                ("launchChatUploadImage", (&*path,).to_variant())
            } else {
                (
                    "launchAiQuickOCR",
                    (n, "", (r.x + r.w / 2, r.y + r.h / 3), false, &*path).to_variant(),
                )
            };
            bus::call(
                &bus::session()?,
                "com.deepin.copilot",
                "/com/deepin/copilot",
                "com.deepin.copilot",
                method,
                Some(&params),
            )
            .context("无法调用 Deepin AI 助手")?;
        }
        Mode::Ocr => {
            if bus::session()
                .and_then(|c| {
                    bus::call(
                        &c,
                        "com.deepin.Ocr",
                        "/com/deepin/Ocr",
                        "com.deepin.Ocr",
                        "openFile",
                        Some(&(&*path,).to_variant()),
                    )
                })
                .is_err()
            {
                let out = Command::new("tesseract")
                    .arg(file.path())
                    .args(["stdout", "-l", "chi_sim+eng"])
                    .output()
                    .context("未找到 Deepin OCR 或 tesseract")?;
                ensure!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stderr)
                );
                let view = gtk::TextView::builder()
                    .wrap_mode(gtk::WrapMode::WordChar)
                    .left_margin(16)
                    .right_margin(16)
                    .top_margin(16)
                    .build();
                view.buffer()
                    .set_text(&String::from_utf8_lossy(&out.stdout));
                let scroller = gtk::ScrolledWindow::builder().child(&view).build();
                let win = gtk::Window::builder()
                    .title("识别文字")
                    .default_width(520)
                    .default_height(360)
                    .child(&scroller)
                    .build();
                win.present();
                while win.is_visible() && !stopped() {
                    pump(30)
                }
            }
        }
        _ => unreachable!(),
    }
    pump(250);
    Ok(())
}
