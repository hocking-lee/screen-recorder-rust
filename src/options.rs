use crate::geometry::Rect;
use clap::Parser;
use gtk::glib::{self, KeyFile, KeyFileFlags, UserDirectory};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Shot,
    Record,
    Ocr,
    Scroll,
    Pin,
    Copy,
    Ai(i32),
}
#[derive(Debug, Default, Parser)]
#[command(
    version,
    about = "截图录屏 · 选择区域、标注、滚动截图和录制视频",
    disable_version_flag = true
)]
pub struct Args {
    /// 显示版本
    #[arg(short='v',long,action=clap::ArgAction::Version)]
    version: Option<bool>,
    /// 延时秒数
    #[arg(short, long, default_value_t = 0)]
    pub delay: u32,
    /// 全屏
    #[arg(short, long, conflicts_with_all=["top_window","area"])]
    pub fullscreen: bool,
    /// 最上层窗口
    #[arg(short = 'w', long, conflicts_with = "area")]
    pub top_window: bool,
    /// 保存到目录或文件
    #[arg(short, long)]
    pub save_path: Option<PathBuf>,
    /// 不发送桌面通知
    #[arg(short, long)]
    pub no_notification: bool,
    /// 使用 GStreamer 录屏
    #[arg(short, long)]
    pub gstreamer: bool,
    /// 等待 D-Bus 调用
    #[arg(short = 'u', long)]
    pub dbus: bool,
    /// 全屏录制到指定文件
    #[arg(long = "recordFullScreen", visible_alias = "rf", value_name = "FILE")]
    pub record_full: Option<PathBuf>,
    #[arg(long, visible_alias = "screenRecord", group = "mode")]
    pub record: bool,
    #[arg(long, visible_alias = "screenShot", group = "mode")]
    pub shot: bool,
    #[arg(long, visible_alias = "screenOcr", group = "mode")]
    pub ocr: bool,
    #[arg(long, visible_alias = "screenScroll", group = "mode")]
    pub scroll: bool,
    /// 直接截取指定区域（物理像素）
    #[arg(long, value_name = "X,Y,W,H")]
    pub area: Option<Rect>,
    /// 指定录制时长（秒）
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
    pub duration: Option<u32>,
    #[arg(long,value_parser=["5","10","20","24","30"])]
    pub fps: Option<String>,
    #[arg(long,value_parser=["none","mic","system","both"])]
    pub audio: Option<String>,
    #[arg(long)]
    pub cursor: bool,
    #[arg(long)]
    pub clicks: bool,
    #[arg(long)]
    pub keys: bool,
    #[arg(long)]
    pub camera: bool,
    #[arg(long)]
    pub clipboard: bool,
    #[arg(long)]
    pub stop: bool,
    #[arg(skip)]
    pub custom: bool,
    #[arg(skip)]
    pub hide_toolbar: bool,
}
impl Args {
    pub fn mode(&self) -> Mode {
        if self.record || self.record_full.is_some() {
            Mode::Record
        } else if self.ocr {
            Mode::Ocr
        } else if self.scroll {
            Mode::Scroll
        } else {
            Mode::Shot
        }
    }
}

pub const IMAGES: [&str; 3] = ["png", "jpg", "bmp"];
pub const VIDEOS: [&str; 4] = ["gif", "mp4", "mkv", "webm"];
pub const RATES: [u32; 5] = [5, 10, 20, 24, 30];

#[derive(Clone, Debug)]
pub struct Settings {
    pub image: usize,
    pub video: usize,
    pub fps: u32,
    pub audio: i32,
    pub mouse: i32,
    pub shot_cursor: bool,
    pub keys: bool,
    pub camera: bool,
    pub frame: usize,
    pub color: usize,
    pub size: i32,
    pub shot_dest: usize,
    pub video_dest: usize,
    pub shot_dir: PathBuf,
    pub video_dir: PathBuf,
}
fn config_path() -> PathBuf {
    glib::user_config_dir().join("deepin/deepin-screen-recorder/deepin-screen-recorder.conf")
}
fn read_file() -> KeyFile {
    let f = KeyFile::new();
    let _ = f.load_from_file(config_path(), KeyFileFlags::KEEP_COMMENTS);
    f
}
impl Settings {
    pub fn load() -> Self {
        let f = read_file();
        let num = |g, k, d| f.integer(g, k).unwrap_or(d);
        let dir = |g| PathBuf::from(f.string(g, "save_dir").unwrap_or_default().as_str());
        let rate = num("recorder", "frame_rate", 24) as u32;
        Self {
            image: num("shot", "format", 0).clamp(0, 2) as usize,
            video: num("recorder", "format", 1).clamp(0, 3) as usize,
            fps: if RATES.contains(&rate) { rate } else { 24 },
            audio: num("recorder", "audio", 3) & 3,
            mouse: num("recorder", "cursor", 0) & 3,
            shot_cursor: num("shot", "save_cursor", 0) != 0,
            keys: false,
            camera: false,
            frame: num("shot", "border_index", 0).clamp(0, 3) as usize,
            color: num("pen", "color_index", 3).clamp(0, 7) as usize,
            size: (num("pen", "line_width", 0).clamp(0, 11) + 1) * 2,
            shot_dest: if num("shot", "save_ways", 0) == 0 {
                4
            } else {
                num("shot", "save_op", 0).clamp(0, 3) as usize
            },
            video_dest: num("recorder", "save_op", 0).clamp(0, 3) as usize,
            shot_dir: dir("shot"),
            video_dir: dir("recorder"),
        }
    }
    pub fn apply(&mut self, a: &Args) {
        if let Some(r) = &a.fps {
            self.fps = r.parse().unwrap_or(24);
        }
        if let Some(s) = &a.audio {
            self.audio = match s.as_str() {
                "mic" => 1,
                "system" => 2,
                "both" => 3,
                _ => 0,
            };
        }
        self.shot_cursor |= a.cursor;
        self.mouse |= a.cursor as i32 | ((a.clicks as i32) << 1);
        self.keys |= a.keys;
        self.camera |= a.camera;
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let f = read_file();
        for (group, values) in [
            (
                "shot",
                vec![
                    ("format", self.image as i32),
                    ("save_cursor", self.shot_cursor as i32),
                    ("border_index", self.frame as i32),
                    ("save_ways", (self.shot_dest != 4) as i32),
                    ("save_op", (self.shot_dest % 4) as i32),
                ],
            ),
            (
                "recorder",
                vec![
                    ("format", self.video as i32),
                    ("frame_rate", self.fps as i32),
                    ("audio", self.audio),
                    ("cursor", self.mouse),
                    ("save_op", self.video_dest as i32),
                ],
            ),
            (
                "pen",
                vec![
                    ("color_index", self.color as i32),
                    ("line_width", self.size / 2 - 1),
                ],
            ),
        ] {
            for (k, v) in values {
                f.set_integer(group, k, v);
            }
        }
        for (g, d) in [("shot", &self.shot_dir), ("recorder", &self.video_dir)] {
            if !d.as_os_str().is_empty() {
                f.set_string(g, "save_dir", &d.to_string_lossy());
            }
        }
        let p = config_path();
        std::fs::create_dir_all(p.parent().unwrap())?;
        f.save_to_file(p)?;
        Ok(())
    }
    pub fn directory(&self, record: bool) -> PathBuf {
        let user = |kind, fallback: &str| {
            glib::user_special_dir(kind).unwrap_or_else(|| glib::home_dir().join(fallback))
        };
        match (
            record,
            if record {
                self.video_dest
            } else {
                self.shot_dest
            },
        ) {
            (_, 1) => user(UserDirectory::Desktop, "Desktop"),
            (false, 3) if !self.shot_dir.as_os_str().is_empty() => self.shot_dir.clone(),
            (true, 2) if !self.video_dir.as_os_str().is_empty() => self.video_dir.clone(),
            (true, _) => user(UserDirectory::Videos, "Videos").join("Screen Recordings"),
            _ => user(UserDirectory::Pictures, "Pictures").join("Screenshots"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_flags() {
        for (flag, mode) in [
            ("--shot", Mode::Shot),
            ("--screenShot", Mode::Shot),
            ("--record", Mode::Record),
            ("--screenRecord", Mode::Record),
            ("--ocr", Mode::Ocr),
            ("--screenOcr", Mode::Ocr),
            ("--scroll", Mode::Scroll),
            ("--screenScroll", Mode::Scroll),
        ] {
            let args =
                Args::try_parse_from(["deepin-screen-recorder", flag, "-n", "-d", "5"]).unwrap();
            assert_eq!(args.mode(), mode);
            assert_eq!(args.delay, 5);
            assert!(args.no_notification);
        }
        for flag in ["--rf", "--recordFullScreen"] {
            let args = Args::try_parse_from(["dsr", flag, "video.mp4"]).unwrap();
            assert_eq!(args.mode(), Mode::Record);
            assert_eq!(args.record_full, Some(PathBuf::from("video.mp4")));
        }
    }
    #[test]
    fn invalid_flags() {
        for flags in [
            ["-w", "-f"],
            ["--ocr", "--scroll"],
            ["--fps", "17"],
            ["--duration", "0"],
            ["--area", "0,0,1,-2"],
        ] {
            assert!(Args::try_parse_from(["dsr", flags[0], flags[1]]).is_err());
        }
    }
}
