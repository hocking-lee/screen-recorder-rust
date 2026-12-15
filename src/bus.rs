use crate::{STOP, options::Args, pump, stopped};
use anyhow::{Context, Result, ensure};
use gtk::{
    gio,
    glib::{Variant, VariantDict},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::Ordering,
};
pub const REC: &str = "com.deepin.ScreenRecorder";
pub const SHOT: &str = "com.deepin.Screenshot";
const XML: &str = r#"<node>
<interface name="com.deepin.ScreenRecorder">
<method name="stopRecord"/><method name="stopApp"/>
<method name="getRecorderNormalIcon"><arg type="s" direction="out"/></method>
<property name="IsRecording" type="b" access="read"/>
<signal name="RecorderState"><arg type="b"/></signal>
<signal name="RecordingModeChanged"><arg type="b"/></signal>
</interface>
<interface name="com.deepin.Screenshot">
<method name="StartScreenshot"/><method name="NoNotifyScreenshot"/>
<method name="OcrScreenshot"/><method name="ScrollScreenshot"/>
<method name="TopWindowScreenshot"/><method name="FullscreenScreenshot"/>
<method name="DelayScreenshot"><arg direction="in" type="x"/></method>
<method name="SavePathScreenshot"><arg direction="in" type="s"/></method>
<method name="StartScreenshotFor3rd"><arg direction="in" type="s"/></method>
<method name="FullScreenRecord"><arg direction="in" type="s"/></method>
<method name="CustomScreenshot"><arg direction="in" type="a{sv}"/></method>
<signal name="Done"><arg type="s"/></signal>
<signal name="CustomDone"><arg type="s"/></signal>
</interface></node>"#;
pub fn session() -> Result<gio::DBusConnection> {
    Ok(gio::bus_get_sync(
        gio::BusType::Session,
        gio::Cancellable::NONE,
    )?)
}
pub fn call(
    c: &gio::DBusConnection,
    name: &str,
    path: &str,
    interface: &str,
    method: &str,
    params: Option<&Variant>,
) -> Result<Variant> {
    Ok(c.call_sync(
        Some(name),
        path,
        interface,
        method,
        params,
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    )?)
}
fn path(name: &str) -> String {
    format!("/{}", name.replace('.', "/"))
}
fn request(c: &gio::DBusConnection, name: &str) -> Result<bool> {
    let v = call(
        c,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(name, 4u32).to_variant()),
    )?;
    Ok(v.child_get::<u32>(0) == 1)
}
fn parse(method: &str, p: &Variant) -> Args {
    let mut a = Args::default();
    match method {
        "DelayScreenshot" => a.delay = p.child_get::<i64>(0).clamp(0, u32::MAX as i64) as u32,
        "NoNotifyScreenshot" => a.no_notification = true,
        "TopWindowScreenshot" => a.top_window = true,
        "FullscreenScreenshot" => a.fullscreen = true,
        "OcrScreenshot" => a.ocr = true,
        "ScrollScreenshot" => a.scroll = true,
        "FullScreenRecord" => a.record_full = Some(p.child_get::<String>(0).into()),
        "CustomScreenshot" => {
            let opts = VariantDict::new(Some(&p.child_value(0)));
            a.custom = true;
            a.hide_toolbar = opts.lookup("showToolBar").ok().flatten() == Some(false);
            a.no_notification = opts.lookup("showNotification").ok().flatten() == Some(false);
        }
        "StartScreenshotFor3rd" | "SavePathScreenshot" => {
            a.save_path = Some(p.child_get::<String>(0).into());
            a.no_notification = method == "StartScreenshotFor3rd";
        }
        _ => {}
    }
    a
}
#[derive(Default)]
pub struct Service {
    conn: Option<gio::DBusConnection>,
    recording: Rc<Cell<bool>>,
    pending: Rc<RefCell<Option<Args>>>,
}
impl Service {
    pub fn start(a: &Args) -> Result<Option<Self>> {
        let c = match session() {
            Ok(c) => c,
            Err(e) if a.dbus || a.stop => return Err(e),
            Err(_) => return Ok(Some(Self::default())),
        };
        if a.stop || !request(&c, REC)? {
            call(&c, REC, &path(REC), REC, "stopApp", None)?;
            return Ok(None);
        }
        ensure!(request(&c, SHOT)?, "截图服务已在运行");
        let s = Self {
            conn: Some(c.clone()),
            ..Default::default()
        };
        let xml = gio::DBusNodeInfo::for_xml(XML)?;
        let active = s.recording.clone();
        c.register_object(&path(REC), &xml.lookup_interface(REC).unwrap())
            .property(move |_, _, _, _, _| active.get().to_variant())
            .method_call(|_, _, _, _, m, _, inv| {
                if m == "getRecorderNormalIcon" {
                    inv.return_value(Some(&("media-record-symbolic",).to_variant()));
                } else {
                    STOP.store(true, Ordering::Relaxed);
                    inv.return_value(None);
                }
            })
            .build()?;
        let pending = s.pending.clone();
        let waiting = Rc::new(Cell::new(a.dbus));
        c.register_object(&path(SHOT), &xml.lookup_interface(SHOT).unwrap())
            .method_call(move |_, _, _, _, m, p, inv| {
                if waiting.replace(false) {
                    pending.replace(Some(parse(m, &p)));
                    inv.return_value(None);
                } else {
                    inv.return_dbus_error("com.deepin.Screenshot.Busy", "正在截图或录屏");
                }
            })
            .build()?;
        Ok(Some(s))
    }
    pub fn wait(&self) -> Option<Args> {
        while !stopped() {
            pump(20);
            if let Some(a) = self.pending.take() {
                return Some(a);
            }
        }
        None
    }
    // A pinned image has its own lifetime. Leave the shortcut available for
    // another capture without closing the existing image.
    pub fn release_for_pin(&self) -> Result<()> {
        if let Some(c) = &self.conn {
            for name in [SHOT, REC] {
                call(
                    c,
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                    "ReleaseName",
                    Some(&(name,).to_variant()),
                )?;
            }
        }
        Ok(())
    }
    fn signal(&self, name: &str, m: &str, value: Variant) {
        if let Some(c) = &self.conn {
            let _ = c.emit_signal(None, &path(name), name, m, Some(&value));
            let _ = c.flush_sync(gio::Cancellable::NONE);
        }
    }
    pub fn done(&self, p: &str, custom: bool) {
        self.signal(
            SHOT,
            if custom { "CustomDone" } else { "Done" },
            (p,).to_variant(),
        );
    }
    pub fn recording(&self, on: bool) {
        self.recording.set(on);
        for m in ["RecordingModeChanged", "RecorderState"] {
            self.signal(REC, m, (on,).to_variant());
        }
    }
    pub fn tray(&self) -> Result<()> {
        let c = self.conn.as_ref().context("没有会话总线")?;
        let info = gio::DBusNodeInfo::for_xml(
            r#"<node><interface name="org.kde.StatusNotifierItem">
        <property name="Category" type="s" access="read"/><property name="Id" type="s" access="read"/>
        <property name="Title" type="s" access="read"/><property name="Status" type="s" access="read"/>
        <property name="IconName" type="s" access="read"/><property name="ItemIsMenu" type="b" access="read"/>
        <method name="Activate"><arg direction="in" type="i"/><arg direction="in" type="i"/></method>
        </interface></node>"#,
        )?;
        c.register_object(
            "/StatusNotifierItem",
            &info.lookup_interface("org.kde.StatusNotifierItem").unwrap(),
        )
        .property(|_, _, _, _, k| {
            match k {
                "Category" => "ApplicationStatus",
                "Id" => "deepin-screen-recorder",
                "Title" => "点击停止录屏",
                "Status" => "Active",
                "ItemIsMenu" => return false.to_variant(),
                _ => "media-record",
            }
            .to_variant()
        })
        .method_call(|_, _, _, _, _, _, inv| {
            STOP.store(true, Ordering::Relaxed);
            inv.return_value(None);
        })
        .build()?;
        call(
            c,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
            "RegisterStatusNotifierItem",
            Some(&("/StatusNotifierItem",).to_variant()),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_screenshot_options() {
        let dict = VariantDict::new(None);
        dict.insert("showToolBar", false);
        dict.insert("showNotification", false);
        let a = parse("CustomScreenshot", &(dict,).to_variant());
        assert!(a.custom && a.hide_toolbar && a.no_notification);
        let a = parse("CustomScreenshot", &(VariantDict::new(None),).to_variant());
        assert!(a.custom && !a.hide_toolbar && !a.no_notification);
    }
    #[test]
    fn delay_does_not_wrap() {
        assert_eq!(parse("DelayScreenshot", &(-5i64,).to_variant()).delay, 0);
    }
}
