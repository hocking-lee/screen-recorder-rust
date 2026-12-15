mod bus;
mod draw;
mod editor;
mod geometry;
mod icons;
mod indicator;
mod options;
mod output;
mod portal;
mod record;
mod screen;
mod scroll;
use gtk::glib;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
static STOP: AtomicBool = AtomicBool::new(false);
fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}
fn pump(ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(ms);
    let ctx = glib::MainContext::default();
    loop {
        while ctx.pending() {
            ctx.iteration(false);
        }
        if stopped() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}
use anyhow::{Context, Result, ensure};
use clap::Parser;
use options::{Args, Mode, Settings};
use output::Destination;

fn capture(a: &Args, svc: &bus::Service) -> Result<()> {
    let mut cfg = Settings::load();
    cfg.apply(a);
    for _ in 0..a.delay {
        pump(1000);
        if stopped() {
            return Ok(());
        }
    }
    let mode = a.mode();
    let interactive = !a.fullscreen && !a.top_window && a.area.is_none() && a.record_full.is_none();
    let sel = if mode == Mode::Record && !interactive && !a.top_window {
        let rect = if screen::wayland() {
            a.area.unwrap_or_default()
        } else {
            let b = screen::X11::connect()?.bounds()?;
            let r = a.area.unwrap_or(b);
            ensure!(r.clip(b) == Some(r), "录制区域超出屏幕");
            r
        };
        editor::Selection {
            cfg,
            mode,
            rect,
            image: None,
        }
    } else {
        let screen = screen::Screen::capture()?;
        if interactive {
            let Some(s) = editor::run(screen, cfg, mode, a.hide_toolbar)? else {
                return Ok(());
            };
            s
        } else {
            let b = screen.bounds();
            let rect = if a.top_window {
                *screen.windows.first().context("没有可截取的顶层窗口")?
            } else {
                a.area.unwrap_or(b)
            };
            ensure!(rect.clip(b) == Some(rect), "截图区域超出屏幕");
            let image = if matches!(mode, Mode::Record | Mode::Scroll) {
                None
            } else {
                Some(draw::render(&screen, rect, &[], &cfg)?)
            };
            editor::Selection {
                cfg,
                mode,
                rect,
                image,
            }
        }
    };
    let editor::Selection {
        mode,
        rect,
        mut cfg,
        image,
    } = sel;
    if mode == Mode::Record {
        let dest = output::destination(a, mode, &mut cfg)?;
        if interactive {
            cfg.save()?;
        }
        if let Destination::File(p) = dest {
            if !record::run(rect, &cfg, a, &p, svc, interactive)? {
                return Ok(());
            }
            println!("{}", p.display());
            if !a.no_notification {
                output::notify("录制完毕", &p.to_string_lossy());
            }
        }
        return Ok(());
    }
    let im = if mode == Mode::Scroll {
        scroll::run(rect, interactive)?
    } else {
        image.context("未生成截图")?
    };
    match mode {
        Mode::Pin => {
            svc.release_for_pin()?;
            return output::pin(&im, rect);
        }
        Mode::Ai(_) | Mode::Ocr => return output::send_image(&im, mode, rect),
        _ => {}
    }
    let dest = output::destination(a, mode, &mut cfg)?;
    if interactive {
        cfg.save()?;
    }
    let msg = match dest {
        Destination::File(p) => {
            output::save(&p, &im, a.save_path.is_none())?;
            if let Err(e) = output::copy(&im) {
                eprintln!("复制失败 {e}");
            }
            p.to_string_lossy().to_string()
        }
        Destination::Clipboard => {
            output::copy(&im)?;
            "Clipboard".to_owned()
        }
        Destination::Cancel => return Ok(()),
    };
    println!("{msg}");
    svc.done(&msg, a.custom);
    if !a.no_notification {
        output::notify(
            "截图完成",
            if msg == "Clipboard" {
                "文件已复制到剪贴板"
            } else {
                &msg
            },
        );
    }
    Ok(())
}
fn run() -> Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--own-clipboard")
    {
        gtk::init()?;
        return output::own_clipboard();
    }
    let args =
        Args::parse_from(std::env::args_os().map(|a| if a == "-rf" { "--rf".into() } else { a }));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        // SAFETY: this handler only updates a lock-free atomic flag.
        unsafe {
            signal_hook::low_level::register(sig, || STOP.store(true, Ordering::Relaxed))?;
        }
    }
    let Some(svc) = bus::Service::start(&args)? else {
        return Ok(());
    };
    gtk::init().context("需要可用的 X11 或 Wayland 桌面")?;
    editor::style();
    let a = if args.dbus {
        let Some(a) = svc.wait() else { return Ok(()) };
        a
    } else {
        args
    };
    let result = capture(&a, &svc);
    if !a.no_notification
        && let Err(e) = &result
    {
        output::notify("截图录屏", &e.to_string());
    }
    result
}
fn main() {
    if let Err(e) = run() {
        eprintln!("截图录屏失败：{e:#}");
        std::process::exit(1);
    }
}
