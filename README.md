# 截图录屏 · Rust

基于 [deepin-screen-recorder 6.6.15](https://github.com/linuxdeepin/deepin-screen-recorder/tree/6.6.15) 的功能和接口重新实现。Rust 负责选区、编辑、滚动拼接、录制控制和桌面集成，使用 GTK 4、Cairo、Pango、X11、FFmpeg 和 GStreamer。无需安装原版程序。当前重点验证了 X11，尚未达到全平台逐项一致。具体范围见[兼容性记录](COMPATIBILITY.md)。

## 构建与运行

需要 Rust 2024 edition、Cargo、pkg-config、带 X11 后端的 GTK 4.12 或更高版本、PangoCairo、GStreamer 1.0 开发文件。Cargo 依赖由 `Cargo.lock` 锁定。

```sh
cargo build --locked
cargo run --locked
cargo run --locked -- --record
```

在图形桌面会话内运行。按住左键拖选，或单击高亮窗口。拖动选区内部移动，拖动边角缩放。确认截图后默认弹出保存窗口，也可以按 Ctrl+C 仅复制。录屏模式按回车后有 3 秒倒计时。**停止录屏**可使用 Ctrl+Alt+R、单击支持 StatusNotifierItem 的托盘图标、再次启动程序，或执行 `deepin-screen-recorder --stop`。

按需安装运行组件。

| 用途 | 依赖 |
| --- | --- |
| X11 默认录屏 | FFmpeg，需 x11grab、libx264、libvpx-vp9、AAC、Opus 等对应设备和编码器 |
| 录音 | pactl 和 PulseAudio 或 PipeWire 的 PulseAudio 兼容服务 |
| GStreamer 录屏 | ximagesrc、x264enc、vp9enc、h264parse、相应封装器及音频插件。GIF 转换还需要 FFmpeg |
| Wayland | 支持 Screenshot 和 ScreenCast 的桌面门户、PipeWire、GStreamer 的 pipewiresrc |
| 通知、识别文字、AI | notify-send、Deepin OCR 或 Tesseract 的 chi_sim 和 eng 语言包、Deepin AI 助手 |
| 摄像头 | 可访问的 V4L2 设备 `/dev/video0` |

`make install` 默认构建 release 并安装到 `~/.local`，包括 `deepin-screenshot` 兼容命令、桌面菜单和 D-Bus 激活文件。确保 `~/.local/bin` 在 PATH 中。安装会使用原版的命令名和服务名，已有原版时可先通过 `cargo run` 试用。两者不要同时运行。可以用 `make install PROFILE=dev PREFIX=/usr DESTDIR=/path/to/stage` 检查安装布局。

## 命令示例

```sh
deepin-screen-recorder -d 5
deepin-screen-recorder -f -n -s "$HOME/full.png"
deepin-screen-recorder -w -s "$HOME/window.jpg"
deepin-screen-recorder --area 120,80,640,480 --clipboard
deepin-screen-recorder --record --area 0,0,1280,720 --fps 24 --duration 15 --audio none -s "$HOME/demo.mp4"
deepin-screen-recorder --rf "$HOME/full.mkv" --audio both --cursor --clicks
deepin-screen-recorder --record -g
deepin-screen-recorder --scroll
deepin-screen-recorder --ocr
```

- `-s` 接受目录或带扩展名的文件。单独使用时仍进入选区界面。显式文件已存在时拒绝覆盖。图片格式为 PNG、JPG/JPEG、BMP，视频格式为 MP4、MKV、WebM、GIF。文件封装完成后才交付目标文件。
- `--area` 使用物理像素，格式为 `X,Y,W,H`。视频宽高为奇数时在右边或底部补齐到偶数。录屏帧率可选 5、10、20、24、30。
- `--audio` 接受 `none`、`mic`、`system`、`both`。首次运行默认请求麦克风和系统音频，缺失的默认来源会跳过。显式请求缺失的来源会报错。GIF 没有音轨。
- `--keys` 显示组合键、功能键和导航键。为避免把输入的正文带进视频，普通字符不单独显示。`--camera` 将摄像头叠加在画面右下角。
- `--shot`、`--record`、`--ocr`、`--scroll` 也接受原版长别名 `--screenShot`、`--screenRecord`、`--screenOcr`、`--screenScroll`。`--rf` 对应 `--recordFullScreen`。
- 界面选项读写 `$XDG_CONFIG_HOME/deepin/deepin-screen-recorder/deepin-screen-recorder.conf`，默认在 `~/.config` 下。与原版共用部分设置。可通过单独设置 `XDG_CONFIG_HOME` 隔离试用。

## 编辑与快捷键

| 操作 | 按键 |
| --- | --- |
| 确认、取消、设置、快捷键帮助 | Enter、Esc、F3、F1 |
| 移动、扩大、缩小选区 | 方向键、Ctrl+方向键、Ctrl+Shift+方向键 |
| 截图和录屏之间切换 | Tab |
| 矩形、椭圆、直线、箭头、画笔、模糊、文字 | R、O、L、X、P、B、T |
| 限制形状比例或线段方向 | 按住 Shift 拖动 |
| 改变画笔、字号或模糊强度 | 鼠标滚轮 |
| 撤销、清空、删除所选图形 | Ctrl+Z、Ctrl+Shift+Z、Delete |
| 保存、仅复制 | Ctrl+S、Ctrl+C |
| 滚动截图、识别文字、贴图、AI 菜单 | Alt+I、Alt+O、Alt+P、A |
| 显示快捷键、摄像头 | 录屏模式 K、C |

再次选择同一个绘图工具可回到选择状态。文字输入用 Shift+Enter 换行，Enter 提交，双击文字重新编辑。再按 Enter 保存。贴图可拖动，滚轮缩放，双击、右键或 Esc 关闭。

滚动截图应圈选连续内容，尽量排除固定页头和侧栏。可手动缓慢滚动，或点击“自动滚动”。指定 `--area` 的滚动截图会自动向下滚动。自动滚动会移动指针并发送滚轮事件。拼接上限为 32000 像素高或约 256 MiB 的像素数据，先达到者为准。

AI 菜单只有点击具体操作后才向 `com.deepin.copilot` 传递图片路径。OCR 优先交给 `com.deepin.Ocr`，不可用时尝试本机 Tesseract。X11 下，剪贴板管理器未接管时，有一个独立进程保留剪贴板内容直到内容被替换。

## 验证

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
tests/desktop.sh
tests/i3.sh
tests/audio.sh
```

桌面测试需要 Bash、Xvfb、xauth、xdotool、ImageMagick 7、D-Bus、FFmpeg、ffprobe 和 GStreamer 插件。音频测试另需 PipeWire、pipewire-pulse、WirePlumber 和 pactl。脚本自行启动虚拟显示和独立会话总线，音频测试使用合成音源和虚拟设备。

i3 测试另需 i3-wm、xfce4-terminal 和 xprop。脚本在独立的 i3 会话中检查单屏和模拟双屏下的跨屏选区、贴图、录屏倒计时及退出后的焦点和全屏状态。可运行 `GDK_SCALE=2 tests/i3.sh` 检查两倍缩放。
