use crate::{
    bus::Service,
    geometry::Rect,
    indicator::Indicator,
    options::{Args, Settings},
    output,
    portal::Stream,
    pump, screen, stopped,
};
use anyhow::{Context, Result, bail, ensure};
use gstreamer::{self as gst, prelude::*};
use gtk::prelude::*;
use std::{
    io::Write,
    os::fd::AsRawFd,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn pulse(name: &str) -> Option<String> {
    let out = Command::new("pactl").arg(name).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !s.is_empty() && !s.starts_with('@')).then_some(s)
}
fn sources(cfg: &Settings, strict: bool) -> Result<Vec<String>> {
    let mut out = vec![];
    for (bit, cmd, label) in [
        (1, "get-default-source", "麦克风"),
        (2, "get-default-sink", "系统音频"),
    ] {
        if cfg.audio & bit == 0 {
            continue;
        }
        let name = pulse(cmd).filter(|name| bit == 2 || !name.ends_with(".monitor"));
        if let Some(n) = name {
            out.push(if bit == 2 { format!("{n}.monitor") } else { n });
        } else if strict {
            bail!("没有可用的{label}设备")
        } else {
            eprintln!("未检测到{label}，已跳过");
        }
    }
    Ok(out)
}
fn countdown(r: Rect) -> Result<bool> {
    let label = gtk::Label::new(None);
    let win = gtk::Window::builder()
        .title("录屏倒计时")
        .default_width(116)
        .default_height(116)
        .decorated(false)
        .child(&label)
        .build();
    win.add_css_class("countdown");
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(|k, v, _, _| {
        if v == gtk::gdk::Key::Escape {
            k.widget().unwrap().set_visible(false);
        }
        gtk::glib::Propagation::Proceed
    });
    win.add_controller(keys);
    screen::present(
        &win,
        Rect {
            x: r.x + r.w / 2 - 58,
            y: r.y + r.h / 2 - 58,
            w: 116,
            h: 116,
        },
        screen::Role::Tool,
    )?;
    for n in (1..=3).rev() {
        label.set_text(&n.to_string());
        for _ in 0..20 {
            pump(50);
            if stopped() || !win.is_visible() {
                win.destroy();
                return Ok(false);
            }
        }
    }
    win.destroy();
    pump(120);
    Ok(!stopped())
}
struct Video<'a> {
    r: Rect,
    cfg: &'a Settings,
    fmt: &'a str,
    audio: Vec<String>,
    stream: Option<Stream>,
    duration: Option<u32>,
}
impl Video<'_> {
    fn ffmpeg(&self, path: &Path, indicator: &mut Option<Indicator>) -> Result<()> {
        let r = self.r;
        let mut cmd = Command::new("ffmpeg");
        // Raw X11 frames already have a known size and rate. Probing a long
        // sequence here would delay opening both audio streams by up to seconds.
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-probesize",
            "32",
            "-fpsprobesize",
            "0",
            "-f",
            "x11grab",
            "-draw_mouse",
            &(self.cfg.mouse & 1).to_string(),
            "-framerate",
            &self.cfg.fps.to_string(),
            "-video_size",
            &format!("{}x{}", r.w, r.h),
            "-i",
            &format!("{}+{},{}", std::env::var("DISPLAY")?, r.x, r.y),
        ]);
        for dev in &self.audio {
            cmd.args(["-f", "pulse", "-i", dev]);
        }
        let mut filters = String::new();
        if self.cfg.camera {
            let id = self.audio.len() + 1;
            cmd.args(["-f", "v4l2", "-i", "/dev/video0"]);
            filters.push_str(&format!("[{id}:v]scale={}:-2[cam];[0:v][cam]overlay=main_w-overlay_w-12:main_h-overlay_h-12,",camera_width(r)));
        } else {
            filters.push_str("[0:v]");
        }
        filters.push_str(&format!(
            "fps={}:start_time=0,pad=ceil(iw/2)*2:ceil(ih/2)*2",
            self.cfg.fps
        ));
        if self.fmt == "gif" {
            filters.push_str(
                ",split[a][b];[a]palettegen=stats_mode=single[pal];[b][pal]paletteuse=new=1",
            );
        }
        filters.push_str("[v]");
        if self.audio.len() == 2 {
            filters.push_str(";[1:a][2:a]amix=inputs=2:duration=longest[audio]");
        }
        cmd.args(["-filter_complex", &filters, "-map", "[v]"]);
        if !self.audio.is_empty() {
            cmd.args([
                "-map",
                if self.audio.len() == 2 {
                    "[audio]"
                } else {
                    "1:a"
                },
                "-c:a",
                if self.fmt == "webm" { "libopus" } else { "aac" },
            ]);
        }
        match self.fmt {
            "gif" => {
                cmd.args(["-loop", "0"]);
            }
            "webm" => {
                cmd.args([
                    "-c:v",
                    "libvpx-vp9",
                    "-deadline",
                    "realtime",
                    "-cpu-used",
                    "6",
                    "-row-mt",
                    "1",
                    "-pix_fmt",
                    "yuv420p",
                ]);
            }
            _ => {
                cmd.args([
                    "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
                ]);
                if self.fmt == "mp4" {
                    cmd.args(["-movflags", "+faststart"]);
                }
            }
        }
        if let Some(n) = self.duration {
            cmd.args(["-t", &n.to_string()]);
        }
        let err = tempfile::tempfile()?;
        let mut child = cmd
            .arg(path)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(err.try_clone()?)
            .spawn()
            .context("无法启动 ffmpeg")?;
        let start = Instant::now();
        let mut ending = None;
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    use std::io::{Read, Seek};
                    let mut log = err;
                    log.rewind()?;
                    let mut msg = String::new();
                    log.take(8192).read_to_string(&mut msg)?;
                    bail!("ffmpeg 录制失败 {status} {msg}")
                }
                break;
            }
            update(indicator);
            if ending.is_none()
                && (stopped()
                    || self
                        .duration
                        .is_some_and(|n| start.elapsed() > Duration::from_secs(n as u64 + 10)))
            {
                if let Some(mut input) = child.stdin.take() {
                    let _ = input.write_all(b"q\n");
                }
                ending = Some(Instant::now());
            }
            if ending.is_some_and(|t| t.elapsed() > Duration::from_secs(20)) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("等待 ffmpeg 写入文件超时")
            }
            pump(20);
            if stopped() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        Ok(())
    }

    fn gst(&self, path: &Path, indicator: &mut Option<Indicator>) -> Result<()> {
        gst::init()?;
        let r = self.r;
        let fps = self.cfg.fps;
        let mut pipeline = if let Some(s) = &self.stream {
            let mut src = format!(
                "pipewiresrc fd={} path={} do-timestamp=true ! videoconvert ! videorate ! video/x-raw,framerate={fps}/1",
                s.fd.as_raw_fd(),
                s.node
            );
            if r.w > 0 {
                src += &format!(
                    " ! videocrop left={} top={} right=-1 bottom=-1 ! video/x-raw,width={},height={}",
                    r.x, r.y, r.w, r.h
                );
            }
            src
        } else {
            format!(
                "ximagesrc use-damage=false show-pointer={} startx={} starty={} endx={} endy={} ! video/x-raw,framerate={fps}/1",
                self.cfg.mouse & 1 != 0,
                r.x,
                r.y,
                r.right() - 1,
                r.bottom() - 1
            )
        };
        if self.cfg.camera {
            ensure!(r.w > 0, "Wayland 摄像头叠加需要指定区域");
            let width = camera_width(r);
            pipeline += &format!(
                " ! queue ! comp.sink_0 v4l2src device=/dev/video0 ! videoconvert ! videoscale ! video/x-raw,width={width},height={} ! queue ! comp.sink_1 compositor name=comp sink_1::xpos={} sink_1::ypos={}",
                width * 3 / 4,
                r.w - width - 12,
                r.h - width * 3 / 4 - 12
            );
        }
        pipeline += " ! videoconvert";
        if r.w % 2 != 0 || r.h % 2 != 0 {
            pipeline += &format!(" ! videobox right=-{} bottom=-{}", r.w % 2, r.h % 2);
        }
        pipeline += " ! video/x-raw,format=I420 ! queue ! ";
        pipeline += if self.fmt == "webm" {
            "vp9enc deadline=1 cpu-used=6 ! queue ! mux. webmmux"
        } else if self.fmt == "mp4" {
            "x264enc speed-preset=veryfast tune=zerolatency ! h264parse ! queue ! mux. mp4mux"
        } else {
            "x264enc speed-preset=veryfast tune=zerolatency ! h264parse ! queue ! mux. matroskamux"
        };
        pipeline += " name=mux ! filesink name=output";
        if !self.audio.is_empty() {
            for i in 0..self.audio.len() {
                pipeline += &format!(
                    " pulsesrc name=audio{i} ! audioconvert ! audioresample ! queue ! mix."
                );
            }
            pipeline += " audiomixer name=mix ! audioconvert ! audioresample ! ";
            pipeline += if self.fmt == "webm" {
                "opusenc ! queue ! mux."
            } else {
                "avenc_aac ! queue ! mux."
            };
        }
        let p = gst::parse::launch(&pipeline)?
            .downcast::<gst::Pipeline>()
            .ok()
            .context("无法创建 GStreamer 管线")?;
        let tmp = tempfile::Builder::new()
            .suffix(".mkv")
            .tempfile_in(path.parent().unwrap())?;
        let target = if self.fmt == "gif" { tmp.path() } else { path };
        p.by_name("output")
            .context("缺少 filesink")?
            .set_property("location", target.to_str().context("文件名不是 UTF-8")?);
        for (i, dev) in self.audio.iter().enumerate() {
            p.by_name(&format!("audio{i}"))
                .context("缺少音频源")?
                .set_property("device", dev);
        }
        let bus = p.bus().context("缺少 GStreamer 总线")?;
        let result = (|| -> Result<()> {
            p.set_state(gst::State::Playing)?;
            let start = Instant::now();
            let mut end = None;
            loop {
                if let Some(msg) =
                    bus.pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos])
                {
                    if let gst::MessageView::Error(e) = msg.view() {
                        bail!("GStreamer 录制失败 {} {:?}", e.error(), e.debug())
                    }
                    return Ok(());
                }
                update(indicator);
                if end.is_none()
                    && (stopped()
                        || self
                            .duration
                            .is_some_and(|n| start.elapsed().as_secs() >= n as u64))
                {
                    ensure!(p.send_event(gst::event::Eos::new()), "无法结束录制");
                    end = Some(Instant::now());
                }
                ensure!(
                    !end.is_some_and(|t| t.elapsed().as_secs() > 20),
                    "封装文件超时"
                );
                pump(16);
                if stopped() {
                    std::thread::sleep(Duration::from_millis(16));
                }
            }
        })();
        p.set_state(gst::State::Null)?;
        result?;
        if self.fmt == "gif" {
            let status = Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(target)
                .args(["-vf", "split[a][b];[a]palettegen[p];[b][p]paletteuse"])
                .arg(path)
                .status()?;
            ensure!(status.success(), "GIF 转换失败")
        }
        Ok(())
    }
}
fn camera_width(r: Rect) -> i32 {
    (r.w / 8).clamp(16, 180) * 2
}
fn update(indicator: &mut Option<Indicator>) {
    if let Some(i) = indicator
        && let Err(e) = i.update()
    {
        eprintln!("录屏指示器不可用 {e}");
        *indicator = None;
    }
}
pub fn run(
    r: Rect,
    cfg: &Settings,
    a: &Args,
    path: &Path,
    svc: &Service,
    interactive: bool,
) -> Result<bool> {
    let fmt = output::extension(path);
    if cfg.camera {
        ensure!(
            Path::new("/dev/video0").exists(),
            "未找到摄像头 /dev/video0"
        );
    }
    if !screen::wayland() {
        ensure!(r.w >= 2 && r.h >= 2, "录制区域太小");
    }
    let audio = if fmt == "gif" {
        vec![]
    } else {
        sources(cfg, a.audio.is_some())?
    };
    let stream = if screen::wayland() {
        ensure!(
            !cfg.keys && cfg.mouse & 2 == 0,
            "Wayland 不支持全局按键及点击提示"
        );
        Some(Stream::open(cfg.mouse & 1 != 0)?)
    } else {
        None
    };
    let video = Video {
        r,
        cfg,
        fmt: &fmt,
        audio,
        stream,
        duration: a.duration,
    };
    if (interactive || a.record_full.is_some()) && !countdown(r)? {
        return Ok(false);
    }
    let tmp = tempfile::Builder::new()
        .suffix(&format!(".{fmt}"))
        .tempfile_in(path.parent().unwrap())?;
    let mut indicator = if screen::wayland() {
        None
    } else {
        Some(Indicator::start(r, cfg)?)
    };
    let _ = svc.tray();
    if !a.no_notification {
        output::notify("正在录屏", "单击托盘图标或再次启动截图录屏以停止");
    }
    svc.recording(true);
    let result = if a.gstreamer
        || video.stream.is_some()
        || (fmt != "gif" && gtk::glib::find_program_in_path("ffmpeg").is_none())
    {
        video.gst(tmp.path(), &mut indicator)
    } else {
        video.ffmpeg(tmp.path(), &mut indicator)
    };
    svc.recording(false);
    result?;
    ensure!(tmp.as_file().metadata()?.len() > 0, "未录制到画面");
    if a.record_full.is_some() || a.save_path.is_some() {
        tmp.persist_noclobber(path)?;
    } else {
        tmp.persist(path)?;
    }
    Ok(true)
}
