use crate::{bus, pump, stopped};
use anyhow::{Context, Result, ensure};
use gtk::{
    gdk_pixbuf::Pixbuf,
    gio,
    glib::{
        self, Variant, VariantDict,
        variant::{Handle, ObjectPath},
    },
    prelude::*,
};
use std::{
    cell::RefCell,
    os::fd::OwnedFd,
    rc::Rc,
    time::{Duration, Instant},
};
const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAST: &str = "org.freedesktop.portal.ScreenCast";

fn request(
    c: &gio::DBusConnection,
    interface: &str,
    method: &str,
    args: Variant,
) -> Result<VariantDict> {
    let replies = Rc::new(RefCell::new(Vec::new()));
    let out = replies.clone();
    let _sub = c.subscribe_to_signal(
        Some(NAME),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        None,
        None,
        gio::DBusSignalFlags::NONE,
        move |s| {
            out.borrow_mut()
                .push((s.object_path.to_string(), s.parameters.clone()));
        },
    );
    let path = bus::call(c, NAME, PATH, interface, method, Some(&args))?.child_get::<ObjectPath>(0);
    let start = Instant::now();
    loop {
        pump(15);
        if let Some((_, reply)) = replies
            .borrow_mut()
            .iter()
            .find(|(p, _)| p == path.as_str())
        {
            ensure!(reply.child_get::<u32>(0) == 0, "屏幕共享已取消或权限被拒绝");
            return Ok(VariantDict::new(Some(&reply.child_value(1))));
        }
        if stopped() || start.elapsed() > Duration::from_secs(180) {
            let _ = bus::call(
                c,
                NAME,
                &path,
                "org.freedesktop.portal.Request",
                "Close",
                None,
            );
            anyhow::bail!("已取消屏幕共享请求")
        }
    }
}
pub fn screenshot() -> Result<Pixbuf> {
    let c = bus::session()?;
    let opts = VariantDict::new(None);
    opts.insert("interactive", false);
    let result = request(
        &c,
        "org.freedesktop.portal.Screenshot",
        "Screenshot",
        ("", opts).to_variant(),
    )?;
    let uri = result
        .lookup::<String>("uri")?
        .context("桌面门户没有返回图像")?;
    let (p, _) = glib::filename_from_uri(&uri)?;
    Ok(Pixbuf::from_file(p)?)
}
pub struct Stream {
    pub fd: OwnedFd,
    pub node: u32,
    session: ObjectPath,
    conn: gio::DBusConnection,
}
impl Stream {
    pub fn open(cursor: bool) -> Result<Self> {
        let c = bus::session()?;
        let opts = VariantDict::new(None);
        opts.insert("session_handle_token", format!("dsr{}", std::process::id()));
        let result = request(&c, CAST, "CreateSession", (opts,).to_variant())?;
        let session = ObjectPath::try_from(
            result
                .lookup::<String>("session_handle")?
                .context("未返回共享会话")?,
        )?;
        let opts = VariantDict::new(None);
        opts.insert("types", 1u32);
        opts.insert("cursor_mode", if cursor { 2u32 } else { 1u32 });
        request(&c, CAST, "SelectSources", (&session, opts).to_variant())?;
        let result = request(
            &c,
            CAST,
            "Start",
            (&session, "", VariantDict::new(None)).to_variant(),
        )?;
        let streams = result
            .lookup_value("streams", None)
            .context("未返回屏幕流")?;
        ensure!(streams.n_children() > 0, "未选择屏幕");
        let node = streams.child_value(0).child_get::<u32>(0);
        let (v, fds) = c.call_with_unix_fd_list_sync(
            Some(NAME),
            PATH,
            CAST,
            "OpenPipeWireRemote",
            Some(&(&session, VariantDict::new(None)).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::UnixFDList::NONE,
            gio::Cancellable::NONE,
        )?;
        let fd = fds
            .context("无法打开 PipeWire")?
            .get(v.child_get::<Handle>(0).0)?;
        Ok(Self {
            fd,
            node,
            session,
            conn: c,
        })
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        let _ = bus::call(
            &self.conn,
            NAME,
            &self.session,
            "org.freedesktop.portal.Session",
            "Close",
            None,
        );
    }
}
