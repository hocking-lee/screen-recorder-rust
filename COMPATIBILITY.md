# 兼容性与验证记录

按 Arch Linux 软件源中 6.6.15-1 对应的 [上游 6.6.15 标签](https://github.com/linuxdeepin/deepin-screen-recorder/tree/6.6.15) 核对，标签引用为 `444f0ec2df212ce39424c4c71e1be900c7f57281`。核对材料包括[启动参数](https://github.com/linuxdeepin/deepin-screen-recorder/blob/6.6.15/src/main.cpp)、[窗口与快捷键](https://github.com/linuxdeepin/deepin-screen-recorder/blob/6.6.15/src/main_window.cpp)、[配置](https://github.com/linuxdeepin/deepin-screen-recorder/blob/6.6.15/src/utils/configsettings.cpp)和[截图服务接口](https://github.com/linuxdeepin/deepin-screen-recorder/blob/6.6.15/src/dbusservice/dbusscreenshotservice.h)。本次在 Arch Linux 上验证 Rust 实现，未在 Deepin 真机上与原版并排验收。

## 已测范围

| 功能 | 验证方法和结果 |
| --- | --- |
| 全屏、选区和保存 | 在 1024 × 700 的 Xvfb 中读取 PNG、JPG、BMP 文件。验证指定区域 199 × 143，以及越界时不生成文件 |
| 窗口识别、贴图 | Mousepad 窗口截取为 800 × 600。贴图打开时可以再次启动截图，获取 320 × 240 的贴图窗口 |
| 标注和设置 | 用 xdotool 拖选、画矩形，核对导出尺寸和边线像素。另测多行文字输入提交、F3 面板、Tab 切换、倒计时、Esc 退出 |
| 剪贴板、D-Bus | 自定义截图隐藏工具栏，收到 CustomDone 路径。截图进程退出后，独立 GTK 客户端从剪贴板读取 300 × 200 的图片 |
| 滚动截图 | 对合成行数据检查重叠位移。在 Mousepad 文档中实测自动滚动，555 × 385 的选区得到 555 × 2118 的长图 |
| 视频 | FFmpeg 在 320 × 240、10 fps 生成 MP4、MKV、GIF、WebM，经 ffprobe 读取并由 FFmpeg 解码。GStreamer 另测 MP4、MKV、WebM 和 GIF 转换。319 × 239 的区域补齐到 320 × 240 |
| 停止与边框 | 实测 D-Bus 状态查询、stopRecord、重复启动和 Ctrl+Alt+R。验证选区外有蓝框，黑色测试画面的解码帧中没有蓝框 |
| 音频 | 私有 PipeWire 会话、虚拟输出及重映射输入、600 Hz 合成音。验证麦克风、系统和双源混音输出中的 AAC 音轨、非静音及音视频时长。GStreamer 另测双源混音 |
| 安装入口 | 通过临时 DESTDIR 检查 dev 构建安装布局，运行兼容命令 `deepin-screenshot -v`，校验 desktop 文件 |

单元测试和可重复运行的集成脚本见 [README](README.md)。上表也包括现场单独运行的用例。虚拟音源的两路来自同一测试信号，未覆盖真实设备回声和长时间音画同步。

## 桌面接口

| 总线名和对象 | 方法与信号 |
| --- | --- |
| `com.deepin.Screenshot`、`/com/deepin/Screenshot` | StartScreenshot、DelayScreenshot、NoNotifyScreenshot、TopWindowScreenshot、FullscreenScreenshot、FullScreenRecord、OcrScreenshot、ScrollScreenshot、CustomScreenshot、SavePathScreenshot、StartScreenshotFor3rd。发送 Done 或 CustomDone |
| `com.deepin.ScreenRecorder`、`/com/deepin/ScreenRecorder` | stopRecord、stopApp、getRecorderNormalIcon、只读属性 IsRecording、信号 RecorderState 和 RecordingModeChanged |

`--dbus` 等待一次调用，截图或录制结束后退出。自定义截图识别 `showToolBar` 和 `showNotification`。临时保存使用当前用户缓存目录下的 `deepin-screen-recorder/customsave`。D-Bus 激活文件只注册截图服务，录屏状态在程序运行期间可查询。

## 与原版的差异及待验证项

- 界面使用 GTK 4 和自行绘制的图标，当前提供中文。原版 DTK 主题、完整翻译、平板模式、DDE Dock 插件、系统帮助和通知操作按钮未移植。托盘使用 StatusNotifierItem，尚未在真实托盘宿主中验收。
- X11 选区使用覆盖层，在 i3 下无需配置浮动规则。已在 24 位 TrueColor 的 Xvfb 中测试 i3 单屏和模拟双屏布局，实机多屏、其他色深、混合缩放和屏幕热插拔尚未验证。按键提示仅显示快捷键和导航键。鼠标与组合键提示使用轮询，可能漏掉极短的输入。
- Wayland 使用标准 Screenshot、ScreenCast 门户和 PipeWire。当前机器没有 Wayland 合成器、支持屏幕共享的门户后端及 pipewiresrc，未实测。无法用该路径直接枚举最上层窗口、注入滚轮或监听全局按键和鼠标点击。未实现 TreeLand 私有协议。门户录屏选取单个输出，多屏时截图选区与共享输出的坐标可能不一致。
- 滚动拼接支持垂直内容。大面积重复、固定页头、动态内容、来回滚动可能导致误匹配。缺少原版自动纠偏和实时长图预览。标注工具具备基本编辑能力，旋转、全部边框模板和各工具独立偏好仍有差异。
- 摄像头为右下角固定叠加，缺少原版拖动和预览控制。当前机器没有摄像头，未做真机录制。Deepin OCR、Tesseract 和 Deepin AI 服务未安装，相关外部服务调用没有端到端验证。
- 文件路径、快捷键、保存偏好只对齐了常用行为。显式指定已存在的文件时拒绝覆盖。命令可以组合全屏、延时、路径等参数。部分原版只处理第一个匹配项的组合在此会同时生效。
