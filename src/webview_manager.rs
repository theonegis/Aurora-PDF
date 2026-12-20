use crate::config::{app_data_dir, ProviderId};
use crate::document::copy_image_to_clipboard;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use gpui::{
    div, prelude::*, px, rgb, App, Bounds, ContentMask, Context, Element, ElementId,
    GlobalElementId, Hitbox, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    MouseDownEvent, ParentElement, Pixels, Render, Rgba, SharedString, Size, Style, Styled, Task,
    Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use gpui::{
    div, prelude::*, px, rgb, App, Bounds, Context, Element, ElementId, GlobalElementId, Hitbox,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Render,
    Rgba, SharedString, Size, Style, Styled, Task, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    path::PathBuf,
    rc::Rc,
};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::rc::Weak;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use wry::WebViewBuilderExtDarwin;
#[cfg(target_os = "linux")]
use wry::WebViewBuilderExtUnix;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    BackgroundThrottlingPolicy, NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView,
    WebViewBuilder,
};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use wry::{
    BackgroundThrottlingPolicy, NewWindowResponse, PageLoadEvent, WebContext, WebView,
    WebViewBuilder,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const CLOUD_PROVIDERS: [(&str, &str, &str); 4] = [
    ("doubao", "豆包", "https://www.doubao.com/chat"),
    ("deepseek", "DeepSeek", "https://chat.deepseek.com"),
    ("chatgpt", "ChatGPT", "https://chatgpt.com"),
    ("gemini", "Gemini", "https://gemini.google.com"),
];

#[cfg(target_os = "macos")]
const DESKTOP_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

#[cfg(not(target_os = "macos"))]
const DESKTOP_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSessionInfo {
    pub id: ProviderId,
    pub id_str: String,
    pub label: String,
    pub url: String,
    pub profile_path: String,
    pub has_session_data: bool,
    pub active_loaded: bool,
}

/// Looks up the default URL for a supported cloud LLM provider.
pub fn provider_url(provider_id: &str) -> Option<&'static str> {
    CLOUD_PROVIDERS
        .iter()
        .find(|(id, _, _)| *id == provider_id)
        .map(|(_, _, url)| *url)
}

/// Derives a deterministic 16-byte WKWebsiteDataStore identifier for macOS 14+ credential isolation.
pub fn provider_store_identifier(provider_id: &str) -> [u8; 16] {
    let mut hasher = Sha256::new();
    hasher.update(format!("aurora-pdf-profile:{provider_id}").as_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

pub fn provider_profile_dir(provider_id: &str) -> Result<PathBuf, String> {
    let dir = app_data_dir().join("profiles").join(provider_id);
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建凭证目录：{e}"))?;
    Ok(dir)
}

/// Locate a GPUI X11 toplevel by PID + `_NET_WM_NAME` (set via
/// `Window::set_window_title`). Falls back to the first window owned by this
/// process when the window manager does not expose names.
#[cfg(target_os = "linux")]
fn find_x11_window_id(title: &str) -> Option<u64> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{self, ConnectionExt as _};

    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| {
        conn.intern_atom(false, name)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.atom)
    };
    let pid_atom = atom(b"_NET_WM_PID")?;
    let list_atom = atom(b"_NET_CLIENT_LIST")?;
    let name_atom = atom(b"_NET_WM_NAME")?;
    let utf8_atom = atom(b"UTF8_STRING")?;
    let pid = std::process::id();

    let mut fallback = None;
    let check_window = |window: u32, fallback: &mut Option<u64>| -> Option<u64> {
        let prop = conn
            .get_property(false, window, pid_atom, xproto::AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok())?;
        if prop.value32().and_then(|mut v| v.next()) != Some(pid) {
            return None;
        }
        if fallback.is_none() {
            *fallback = Some(window as u64);
        }
        if let Some(name) = conn
            .get_property(false, window, name_atom, utf8_atom, 0, 1024)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
        {
            if String::from_utf8_lossy(&name.value) == title {
                return Some(window as u64);
            }
        }
        None
    };

    if let Some(reply) = conn
        .get_property(false, root, list_atom, xproto::AtomEnum::WINDOW, 0, 4096)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
    {
        if let Some(windows) = reply.value32() {
            for window in windows {
                if let Some(found) = check_window(window, &mut fallback) {
                    return Some(found);
                }
            }
        }
    }

    // 登录窗刚创建时可能尚未进入 `_NET_CLIENT_LIST`，再扫描两层窗口树。
    if let Some(tree) = conn.query_tree(root).ok().and_then(|c| c.reply().ok()) {
        for parent in tree.children {
            if let Some(found) = check_window(parent, &mut fallback) {
                return Some(found);
            }
            if let Some(sub) = conn.query_tree(parent).ok().and_then(|c| c.reply().ok()) {
                for child in sub.children {
                    if let Some(found) = check_window(child, &mut fallback) {
                        return Some(found);
                    }
                }
            }
        }
    }

    if title == MAIN_WINDOW_TITLE {
        fallback
    } else {
        None
    }
}

/// Title of the main GPUI window, also used to locate its X11 toplevel.
pub(crate) const MAIN_WINDOW_TITLE: &str = "AuroraPDF";

/// Title used both for the GPUI sign-in window and for locating its X11 toplevel.
pub(crate) fn login_window_title(provider: ProviderId) -> String {
    format!("{} 登录与凭证管理 · AuroraPDF", provider.label())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn logical_rect_from_bounds(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        position: LogicalPosition::new(f32::from(bounds.origin.x) as f64, f32::from(bounds.origin.y) as f64).into(),
        size: LogicalSize::new(
            f32::from(bounds.size.width).max(20.0) as f64,
            f32::from(bounds.size.height).max(20.0) as f64,
        )
        .into(),
    }
}

/// 登录窗使用的浅色背景默认值。
const LOGIN_WEBVIEW_BG: (u8, u8, u8, u8) = (0xf4, 0xfa, 0xfa, 0xff);

fn rgba_to_bytes(color: Rgba) -> (u8, u8, u8, u8) {
    (
        (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

#[cfg(target_os = "linux")]
mod x11_dock {
    use super::*;
    use gtk::cairo::{RectangleInt, Region};
    use gtk::gdk;
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::*;
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{self, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, MapState};
    use x11rb::protocol::Event;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    extern "C" {
        fn gdk_x11_window_get_xid(window: *mut std::ffi::c_void) -> std::ffi::c_ulong;
    }

    thread_local! {
        static ACTIVE_DOCKS: RefCell<Vec<Weak<RefCell<X11DockState>>>> = const { RefCell::new(Vec::new()) };
    }

    pub fn pump_all() {
        let live: Vec<Rc<RefCell<X11DockState>>> = ACTIVE_DOCKS.with(|list| {
            let mut list = list.borrow_mut();
            let mut out = Vec::with_capacity(list.len());
            list.retain(|weak| {
                if let Some(rc) = weak.upgrade() {
                    out.push(rc);
                    true
                } else {
                    false
                }
            });
            out
        });
        for dock in live {
            dock.borrow_mut().poll_parent_events();
        }
    }

    pub(super) struct X11DockState {
        parent_xid: u32,
        child_xid: u32,
        gtk_window: gtk::Window,
        css_provider: gtk::CssProvider,
        conn: RustConnection,
        root: u32,
        wm_state_atom: u32,
        wm_state_hidden_atom: u32,
        gtk_frame_extents_atom: u32,
        compton_shadow_atom: u32,
        /// 相对父窗口客户区左上角的物理像素坐标与尺寸。
        last_rel_phys_rect: Option<(i32, i32, i32, i32)>,
        /// 上一次下发给 GTK 顶层窗口的逻辑屏幕坐标。
        last_screen_rect: Option<(i32, i32, i32, i32)>,
        /// 右下角圆角半径（GTK 逻辑像素），用于非最大化时贴合主窗体圆角。
        corner_radius_logical: i32,
        /// 已应用的 X11 Shape 掩码参数 `(w, h, corner_radius)`。
        last_shape: Option<(i32, i32, i32)>,
        last_bg: (u8, u8, u8, u8),
        desired_visible: bool,
        parent_visible: bool,
        closed: bool,
    }

    impl X11DockState {
        fn register(dock: &Rc<RefCell<Self>>) {
            ACTIVE_DOCKS.with(|list| {
                list.borrow_mut().push(Rc::downgrade(dock));
            });
        }

        fn apply_no_shadow_hints(&self) {
            if self.child_xid == 0 {
                return;
            }
            // 配合 32 位 RGBA visual + undecorated，声明零外边距的 _GTK_FRAME_EXTENTS
            // 与 _COMPTON_SHADOW=0，使 Mutter / KWin / Picom 不再绘制浮窗投影。
            if self.gtk_frame_extents_atom != 0 {
                let _ = self.conn.change_property32(
                    xproto::PropMode::REPLACE,
                    self.child_xid,
                    self.gtk_frame_extents_atom,
                    xproto::AtomEnum::CARDINAL,
                    &[0, 0, 0, 0],
                );
            }
            if self.compton_shadow_atom != 0 {
                let _ = self.conn.change_property32(
                    xproto::PropMode::REPLACE,
                    self.child_xid,
                    self.compton_shadow_atom,
                    xproto::AtomEnum::CARDINAL,
                    &[0],
                );
            }
            let _ = self.conn.flush();
        }

        fn apply_corner_shape(&mut self, w: i32, h: i32) {
            let r = self.corner_radius_logical.max(0).min(w / 2).min(h / 2);
            let key = (w, h, r);
            if self.last_shape == Some(key) {
                return;
            }
            if let Some(gdk_win) = self.gtk_window.window() {
                if r > 0 {
                    let region = build_bottom_right_rounded_region(w, h, r);
                    gdk_win.shape_combine_region(Some(&region), 0, 0);
                } else {
                    gdk_win.shape_combine_region(None, 0, 0);
                }
                self.last_shape = Some(key);
            }
        }

        pub fn set_appearance(
            &mut self,
            bg: (u8, u8, u8, u8),
            bottom_right_radius: Pixels,
            scale_factor: f32,
        ) -> bool {
            let bg_changed = self.last_bg != bg;
            if bg_changed {
                self.last_bg = bg;
                let css = format!(
                    "window, window.background {{ background-color: rgb({}, {}, {}); border: none; box-shadow: none; outline: none; margin: 0; padding: 0; }}",
                    bg.0, bg.1, bg.2
                );
                let _ = self.css_provider.load_from_data(css.as_bytes());
            }
            let gtk_scale = self.gtk_window.scale_factor().max(1) as f32;
            let r_logical = ((f32::from(bottom_right_radius) * scale_factor) / gtk_scale)
                .round()
                .max(0.0) as i32;
            if self.corner_radius_logical != r_logical {
                self.corner_radius_logical = r_logical;
                if let Some((_, _, w, h)) = self.last_screen_rect {
                    self.apply_corner_shape(w, h);
                }
            }
            bg_changed
        }

        fn apply_visibility(&mut self) {
            if self.closed {
                return;
            }
            let should_show = self.desired_visible && self.parent_visible;
            if should_show {
                if let Some(rect) = self.compute_gtk_screen_rect() {
                    self.move_resize_gtk(rect, !self.gtk_window.is_visible());
                } else if !self.gtk_window.is_visible() {
                    self.apply_no_shadow_hints();
                    self.gtk_window.show_all();
                    self.apply_no_shadow_hints();
                }
            } else if self.gtk_window.is_visible() {
                self.gtk_window.hide();
            }
        }

        fn compute_gtk_screen_rect(&self) -> Option<(i32, i32, i32, i32)> {
            let (rel_x, rel_y, w, h) = self.last_rel_phys_rect?;
            let reply = self
                .conn
                .translate_coordinates(self.parent_xid, self.root, 0, 0)
                .ok()?
                .reply()
                .ok()?;
            let gtk_scale = self.gtk_window.scale_factor().max(1);
            let gtk_x = (reply.dst_x as i32 + rel_x) / gtk_scale;
            let gtk_y = (reply.dst_y as i32 + rel_y) / gtk_scale;
            let gtk_w = (w / gtk_scale).max(20);
            let gtk_h = (h / gtk_scale).max(20);
            Some((gtk_x, gtk_y, gtk_w, gtk_h))
        }

        fn move_resize_gtk(&mut self, rect: (i32, i32, i32, i32), map_now: bool) {
            let (x, y, w, h) = rect;
            let changed = self.last_screen_rect != Some(rect);
            if map_now {
                self.apply_no_shadow_hints();
                self.gtk_window.move_(x, y);
                self.gtk_window.resize(w, h);
                self.apply_corner_shape(w, h);
                self.gtk_window.show_all();
                // 映射到 X11 后再次强制对齐与写入无阴影属性，避免窗口管理器覆盖。
                self.apply_no_shadow_hints();
                self.gtk_window.move_(x, y);
                if let Some(gdk_win) = self.gtk_window.window() {
                    gdk_win.move_resize(x, y, w, h);
                }
                self.apply_corner_shape(w, h);
                self.last_screen_rect = Some(rect);
            } else if changed {
                self.gtk_window.move_(x, y);
                self.gtk_window.resize(w, h);
                if let Some(gdk_win) = self.gtk_window.window() {
                    gdk_win.move_resize(x, y, w, h);
                }
                self.apply_corner_shape(w, h);
                self.last_screen_rect = Some(rect);
            }
        }

        pub fn set_visible(&mut self, visible: bool) {
            if self.desired_visible == visible && (!visible || self.gtk_window.is_visible() == (visible && self.parent_visible)) {
                return;
            }
            self.desired_visible = visible;
            self.apply_visibility();
        }

        pub fn sync_bounds(&mut self, bounds: Bounds<Pixels>, scale_factor: f32) {
            let rel_x = (f32::from(bounds.origin.x) * scale_factor).round() as i32;
            let rel_y = (f32::from(bounds.origin.y) * scale_factor).round() as i32;
            let w = (f32::from(bounds.size.width) * scale_factor)
                .round()
                .max(20.0) as i32;
            let h = (f32::from(bounds.size.height) * scale_factor)
                .round()
                .max(20.0) as i32;
            self.last_rel_phys_rect = Some((rel_x, rel_y, w, h));

            if self.desired_visible && self.parent_visible && !self.closed {
                if let Some(rect) = self.compute_gtk_screen_rect() {
                    let map_now = !self.gtk_window.is_visible();
                    self.move_resize_gtk(rect, map_now);
                }
            }
        }

        pub fn poll_parent_events(&mut self) {
            if self.closed {
                return;
            }
            let mut needs_reposition = false;
            let mut visibility_changed = false;

            while let Ok(Some(ev)) = self.conn.poll_for_event() {
                match ev {
                    Event::ConfigureNotify(e) if e.window == self.parent_xid => {
                        needs_reposition = true;
                    }
                    Event::UnmapNotify(e) if e.window == self.parent_xid => {
                        if self.parent_visible {
                            self.parent_visible = false;
                            visibility_changed = true;
                        }
                    }
                    Event::MapNotify(e) if e.window == self.parent_xid => {
                        let visible = !is_window_hidden(
                            &self.conn,
                            self.parent_xid,
                            self.wm_state_atom,
                            self.wm_state_hidden_atom,
                        );
                        if self.parent_visible != visible {
                            self.parent_visible = visible;
                            visibility_changed = true;
                        }
                        needs_reposition = true;
                    }
                    Event::PropertyNotify(e)
                        if e.window == self.parent_xid && e.atom == self.wm_state_atom =>
                    {
                        let visible = is_parent_viewable(
                            &self.conn,
                            self.parent_xid,
                            self.wm_state_atom,
                            self.wm_state_hidden_atom,
                        );
                        if self.parent_visible != visible {
                            self.parent_visible = visible;
                            visibility_changed = true;
                            if visible {
                                needs_reposition = true;
                            }
                        }
                    }
                    Event::DestroyNotify(e) if e.window == self.parent_xid => {
                        self.closed = true;
                        self.desired_visible = false;
                        self.gtk_window.close();
                        return;
                    }
                    _ => {}
                }
            }

            if visibility_changed {
                self.apply_visibility();
            } else if needs_reposition && self.desired_visible && self.parent_visible {
                if let Some(rect) = self.compute_gtk_screen_rect() {
                    self.move_resize_gtk(rect, false);
                }
            }
        }

        pub fn close(&mut self) {
            if !self.closed {
                self.closed = true;
                self.desired_visible = false;
                self.gtk_window.close();
            }
        }
    }

    fn build_bottom_right_rounded_region(w: i32, h: i32, r: i32) -> Region {
        let region = Region::create_rectangle(&RectangleInt::new(0, 0, w, h));
        let r = r.min(w / 2).min(h / 2);
        if r <= 0 {
            return region;
        }
        let r_f = r as f64;
        for dy in 0..r {
            let y_f = dy as f64 + 0.5;
            let dx_inside = (r_f * r_f - y_f * y_f).max(0.0).sqrt().round() as i32;
            let cut_w = (r - dx_inside).max(0);
            if cut_w > 0 {
                let y = h - r + dy;
                let x = w - cut_w;
                let _ = region.subtract_rectangle(&RectangleInt::new(x, y, cut_w, 1));
            }
        }
        region
    }

    fn intern_atom(conn: &RustConnection, name: &[u8]) -> u32 {
        conn.intern_atom(false, name)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
            .unwrap_or(0)
    }

    fn is_window_hidden(
        conn: &RustConnection,
        window: u32,
        wm_state_atom: u32,
        wm_state_hidden_atom: u32,
    ) -> bool {
        if wm_state_atom == 0 || wm_state_hidden_atom == 0 {
            return false;
        }
        conn.get_property(false, window, wm_state_atom, xproto::AtomEnum::ATOM, 0, 64)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| {
                r.value32()
                    .map(|mut atoms| atoms.any(|a| a == wm_state_hidden_atom))
            })
            .unwrap_or(false)
    }

    fn is_parent_viewable(
        conn: &RustConnection,
        parent_xid: u32,
        wm_state_atom: u32,
        wm_state_hidden_atom: u32,
    ) -> bool {
        let viewable = conn
            .get_window_attributes(parent_xid)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.map_state == MapState::VIEWABLE)
            .unwrap_or(true);
        viewable && !is_window_hidden(conn, parent_xid, wm_state_atom, wm_state_hidden_atom)
    }

    /// 在独立顶层无边框 GTK 窗口中创建 WebView（X11 根窗口直属子窗口）。
    ///
    /// 这样 GPUI 对父窗口提交 Vulkan 帧（`vkQueuePresentKHR`）与 WebKitGTK 的
    /// 合成缓冲区在 XComposite / XWayland 中完全隔离，彻底消除鼠标进出或重绘时的闪屏；
    /// 同时设置 32 位 RGBA visual + `_GTK_FRAME_EXTENTS = [0, 0, 0, 0]` 抑制合成器阴影，
    /// 让视觉上与主窗体融为一体。
    pub(super) fn build_docked_webview(
        provider: ProviderId,
        parent_title: &str,
        initial_bounds: Bounds<Pixels>,
        initial_bg: (u8, u8, u8, u8),
        scale_factor: f32,
        web_context: &mut WebContext,
        page_ready: Option<Arc<AtomicBool>>,
    ) -> Result<(WebView, Rc<RefCell<X11DockState>>), String> {
        let raw_url = provider_url(provider.as_str())
            .ok_or_else(|| format!("未知的模型平台：{}", provider.as_str()))?;

        let display = gdk::Display::default().ok_or_else(|| {
            "无法获取 GTK 显示连接；请以 X11 模式启动：env -u WAYLAND_DISPLAY GDK_BACKEND=x11 aurora-pdf".to_string()
        })?;
        if display.type_().name() != "GdkX11Display" {
            return Err(
                "当前 GTK 运行在非 X11 后端；请以 X11 模式启动：env -u WAYLAND_DISPLAY GDK_BACKEND=x11 aurora-pdf"
                    .to_string(),
            );
        }

        let parent_xid = find_x11_window_id(parent_title).ok_or_else(|| {
            format!(
                "无法定位 X11 窗口（{parent_title}）；请以 X11 模式启动：env -u WAYLAND_DISPLAY GDK_BACKEND=x11 aurora-pdf"
            )
        })? as u32;

        let gtk_window = gtk::Window::new(gtk::WindowType::Toplevel);
        // Mutter 仅对 32 位 RGBA visual 的无边框窗口识别 `_GTK_FRAME_EXTENTS` 以关闭阴影。
        if let Some(screen) = gtk::prelude::WidgetExt::screen(&gtk_window) {
            if let Some(visual) = screen.rgba_visual() {
                gtk_window.set_visual(Some(&visual));
            }
        }
        gtk_window.set_decorated(false);
        gtk_window.set_skip_taskbar_hint(true);
        gtk_window.set_skip_pager_hint(true);
        gtk_window.set_type_hint(gdk::WindowTypeHint::Utility);
        gtk_window.set_position(gtk::WindowPosition::None);
        gtk_window.set_accept_focus(true);
        gtk_window.set_focus_on_map(false);
        gtk_window.set_resizable(true);
        gtk_window.set_app_paintable(false);

        let css_provider = gtk::CssProvider::new();
        let css_text = format!(
            "window, window.background {{ background-color: rgb({}, {}, {}); border: none; box-shadow: none; outline: none; margin: 0; padding: 0; }}",
            initial_bg.0, initial_bg.1, initial_bg.2
        );
        let _ = css_provider.load_from_data(css_text.as_bytes());
        gtk_window
            .style_context()
            .add_provider(&css_provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

        let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
        gtk_window.add(&vbox);

        let init_w = (f32::from(initial_bounds.size.width) * scale_factor)
            .round()
            .max(20.0) as i32;
        let init_h = (f32::from(initial_bounds.size.height) * scale_factor)
            .round()
            .max(20.0) as i32;
        let gtk_scale = gtk_window.scale_factor().max(1);
        gtk_window.set_default_size((init_w / gtk_scale).max(20), (init_h / gtk_scale).max(20));

        let mut builder = WebViewBuilder::new_with_web_context(web_context)
            .with_url(raw_url)
            .with_user_agent(DESKTOP_USER_AGENT)
            .with_background_throttling(BackgroundThrottlingPolicy::Disabled)
            .with_background_color(initial_bg)
            .with_clipboard(true)
            .with_visible(true)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Allow);

        if let Some(page_ready) = page_ready {
            builder = builder.with_on_page_load_handler(move |event, _| {
                if matches!(event, PageLoadEvent::Finished) {
                    page_ready.store(true, Ordering::Release);
                }
            });
        }

        let wv = builder
            .build_gtk(&vbox)
            .map_err(|e| format!("创建 {} WebView 失败：{e}", provider.label()))?;

        // 仅 realize GTK 顶层窗口以获取其 XID，保持隐藏直到页面就绪并由宿主要求显示。
        gtk_window.realize();
        let (conn, screen) = x11rb::connect(None)
            .map_err(|e| format!("连接 X11 失败：{e}"))?;
        let root = conn.setup().roots[screen].root;
        let wm_state_atom = intern_atom(&conn, b"_NET_WM_STATE");
        let wm_state_hidden_atom = intern_atom(&conn, b"_NET_WM_STATE_HIDDEN");
        let gtk_frame_extents_atom = intern_atom(&conn, b"_GTK_FRAME_EXTENTS");
        let compton_shadow_atom = intern_atom(&conn, b"_COMPTON_SHADOW");

        let mut child_xid = 0u32;
        if let Some(gdk_win) = gtk_window.window() {
            let gdk_ptr: *mut gdk::ffi::GdkWindow = gdk_win.to_glib_none().0;
            child_xid = unsafe { gdk_x11_window_get_xid(gdk_ptr as *mut std::ffi::c_void) } as u32;
            if child_xid != 0 {
                let _ = conn.change_property32(
                    xproto::PropMode::REPLACE,
                    child_xid,
                    xproto::AtomEnum::WM_TRANSIENT_FOR,
                    xproto::AtomEnum::WINDOW,
                    &[parent_xid],
                );
            }
        }

        let aux = ChangeWindowAttributesAux::new()
            .event_mask(EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE);
        let _ = conn.change_window_attributes(parent_xid, &aux);
        let _ = conn.flush();

        let parent_visible = is_parent_viewable(&conn, parent_xid, wm_state_atom, wm_state_hidden_atom);

        let rel_x = (f32::from(initial_bounds.origin.x) * scale_factor).round() as i32;
        let rel_y = (f32::from(initial_bounds.origin.y) * scale_factor).round() as i32;

        let dock = Rc::new(RefCell::new(X11DockState {
            parent_xid,
            child_xid,
            gtk_window,
            css_provider,
            conn,
            root,
            wm_state_atom,
            wm_state_hidden_atom,
            gtk_frame_extents_atom,
            compton_shadow_atom,
            last_rel_phys_rect: Some((rel_x, rel_y, init_w, init_h)),
            last_screen_rect: None,
            corner_radius_logical: 0,
            last_shape: None,
            last_bg: initial_bg,
            desired_visible: false,
            parent_visible,
            closed: false,
        }));
        dock.borrow().apply_no_shadow_hints();
        X11DockState::register(&dock);

        Ok((wv, dock))
    }
}

#[cfg(target_os = "windows")]
mod win32_dock {
    use super::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle, Win32WindowHandle};
    use std::num::NonZeroIsize;
    use std::ptr;
    use std::sync::Once;

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const SW_HIDE: i32 = 0;
    const SW_SHOWNA: i32 = 8;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_ASYNCWINDOWPOS: u32 = 0x4000;
    const RGN_OR: i32 = 2;
    const WM_ERASEBKGND: u32 = 0x0014;

    #[repr(C)]
    struct WinPoint {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: isize,
    }

    #[link(name = "user32")]
    #[allow(non_snake_case)]
    extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            hwnd_parent: isize,
            menu: isize,
            instance: isize,
            param: *const std::ffi::c_void,
        ) -> isize;
        fn DestroyWindow(hwnd: isize) -> i32;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn ClientToScreen(hwnd: isize, point: *mut WinPoint) -> i32;
        fn SetWindowRgn(hwnd: isize, hrgn: isize, redraw: i32) -> i32;
    }

    #[link(name = "kernel32")]
    #[allow(non_snake_case)]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> isize;
    }

    #[link(name = "gdi32")]
    #[allow(non_snake_case)]
    extern "system" {
        fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
        fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> isize;
        fn CombineRgn(dest: isize, src1: isize, src2: isize, mode: i32) -> i32;
        fn DeleteObject(ho: isize) -> i32;
    }

    unsafe extern "system" fn host_wnd_proc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        if msg == WM_ERASEBKGND {
            return 1;
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn host_class_name() -> Vec<u16> {
        "AuroraWebViewHost\0".encode_utf16().collect()
    }

    fn ensure_host_class(h_instance: isize) {
        static REGISTER_ONCE: Once = Once::new();
        REGISTER_ONCE.call_once(|| {
            let class_name = host_class_name();
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(host_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: 0,
                h_cursor: 0,
                hbr_background: 0,
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: 0,
            };
            unsafe {
                RegisterClassExW(&wc);
            }
        });
    }

    struct Win32HostHandle(isize);

    impl HasWindowHandle for Win32HostHandle {
        fn window_handle(
            &self,
        ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
            let hwnd = NonZeroIsize::new(self.0)
                .ok_or(raw_window_handle::HandleError::Unavailable)?;
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
            Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
        }
    }

    pub(super) struct Win32DockState {
        parent_hwnd: isize,
        host_hwnd: isize,
        last_screen_rect: Option<(i32, i32, i32, i32)>,
        last_shape: Option<(i32, i32, i32)>,
        corner_radius_phys: i32,
        last_bg: (u8, u8, u8, u8),
        desired_visible: bool,
        closed: bool,
    }

    impl Win32DockState {
        fn parent_viewable(&self) -> bool {
            unsafe { IsWindowVisible(self.parent_hwnd) != 0 && IsIconic(self.parent_hwnd) == 0 }
        }

        fn apply_corner_shape(&mut self, w: i32, h: i32) {
            let r = self.corner_radius_phys.max(0).min(w / 2).min(h / 2);
            let key = (w, h, r);
            if self.last_shape == Some(key) {
                return;
            }
            unsafe {
                if r > 0 {
                    let r1 = CreateRectRgn(0, 0, w, h - r);
                    let r2 = CreateRectRgn(0, 0, w - r, h);
                    let r3 = CreateRoundRectRgn(0, 0, w + 1, h + 1, 2 * r, 2 * r);
                    if r1 != 0 && r2 != 0 && r3 != 0 {
                        CombineRgn(r1, r1, r2, RGN_OR);
                        CombineRgn(r1, r1, r3, RGN_OR);
                        DeleteObject(r2);
                        DeleteObject(r3);
                        if SetWindowRgn(self.host_hwnd, r1, 1) == 0 {
                            DeleteObject(r1);
                        }
                    } else {
                        if r1 != 0 {
                            DeleteObject(r1);
                        }
                        if r2 != 0 {
                            DeleteObject(r2);
                        }
                        if r3 != 0 {
                            DeleteObject(r3);
                        }
                    }
                } else {
                    SetWindowRgn(self.host_hwnd, 0, 1);
                }
            }
            self.last_shape = Some(key);
        }

        pub fn set_appearance(
            &mut self,
            bg: (u8, u8, u8, u8),
            bottom_right_radius: Pixels,
            scale_factor: f32,
        ) -> bool {
            let bg_changed = self.last_bg != bg;
            if bg_changed {
                self.last_bg = bg;
            }
            let r_phys = (f32::from(bottom_right_radius) * scale_factor)
                .round()
                .max(0.0) as i32;
            if self.corner_radius_phys != r_phys {
                self.corner_radius_phys = r_phys;
                if let Some((_, _, w, h)) = self.last_screen_rect {
                    self.apply_corner_shape(w, h);
                }
            }
            bg_changed
        }

        pub fn sync_bounds(&mut self, bounds: Bounds<Pixels>, scale_factor: f32) {
            if self.closed {
                return;
            }
            let rel_x = (f32::from(bounds.origin.x) * scale_factor).round() as i32;
            let rel_y = (f32::from(bounds.origin.y) * scale_factor).round() as i32;
            let w = (f32::from(bounds.size.width) * scale_factor)
                .round()
                .max(20.0) as i32;
            let h = (f32::from(bounds.size.height) * scale_factor)
                .round()
                .max(20.0) as i32;
            let mut origin = WinPoint { x: rel_x, y: rel_y };
            unsafe {
                ClientToScreen(self.parent_hwnd, &mut origin);
            }
            let rect = (origin.x, origin.y, w, h);
            if self.last_screen_rect != Some(rect) {
                unsafe {
                    SetWindowPos(
                        self.host_hwnd,
                        0,
                        origin.x,
                        origin.y,
                        w,
                        h,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    );
                }
                self.apply_corner_shape(w, h);
                self.last_screen_rect = Some(rect);
            }
        }

        pub fn set_visible(&mut self, visible: bool) {
            if self.closed {
                return;
            }
            self.desired_visible = visible;
            let show = visible && self.parent_viewable();
            unsafe {
                ShowWindow(self.host_hwnd, if show { SW_SHOWNA } else { SW_HIDE });
            }
        }

        pub fn close(&mut self) {
            if !self.closed {
                self.closed = true;
                self.desired_visible = false;
                unsafe {
                    DestroyWindow(self.host_hwnd);
                }
            }
        }
    }

    impl Drop for Win32DockState {
        fn drop(&mut self) {
            self.close();
        }
    }

    /// 在独立的无边框属主 `WS_POPUP` 宿主窗口中承载 WebView2。
    ///
    /// GPUI 在 Windows 上默认使用 `DirectComposition`（`CreateTargetForHwnd(hwnd, true)`）
    /// 并将不透明背景置于子 HWND 之上；通过独立属主窗口隔离，可彻底避免被 GPUI
    /// 合成图层遮挡以及回退模式缺少 `WS_CLIPCHILDREN` 引发的重绘冲突。
    pub(super) fn build_docked_webview(
        provider: ProviderId,
        window: &Window,
        initial_bounds: Bounds<Pixels>,
        initial_bg: (u8, u8, u8, u8),
        web_context: &mut WebContext,
        page_ready: Option<Arc<AtomicBool>>,
    ) -> Result<(WebView, Rc<RefCell<Win32DockState>>), String> {
        let raw_url = provider_url(provider.as_str())
            .ok_or_else(|| format!("未知的模型平台：{}", provider.as_str()))?;

        let parent_hwnd = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => return Err("无法获取 Windows 宿主窗口句柄".to_string()),
        };

        let h_instance = unsafe { GetModuleHandleW(ptr::null()) };
        ensure_host_class(h_instance);

        let scale_factor = window.scale_factor();
        let init_w = (f32::from(initial_bounds.size.width) * scale_factor)
            .round()
            .max(20.0) as i32;
        let init_h = (f32::from(initial_bounds.size.height) * scale_factor)
            .round()
            .max(20.0) as i32;
        let rel_x = (f32::from(initial_bounds.origin.x) * scale_factor).round() as i32;
        let rel_y = (f32::from(initial_bounds.origin.y) * scale_factor).round() as i32;
        let mut origin = WinPoint { x: rel_x, y: rel_y };
        unsafe {
            ClientToScreen(parent_hwnd, &mut origin);
        }

        let class_name = host_class_name();
        let host_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                ptr::null(),
                WS_POPUP | WS_CLIPCHILDREN,
                origin.x,
                origin.y,
                init_w,
                init_h,
                parent_hwnd,
                0,
                h_instance,
                ptr::null(),
            )
        };
        if host_hwnd == 0 {
            return Err(format!("创建 {} Windows 宿主窗口失败", provider.label()));
        }

        let mut builder = WebViewBuilder::new_with_web_context(web_context)
            .with_url(raw_url)
            .with_user_agent(DESKTOP_USER_AGENT)
            .with_background_throttling(BackgroundThrottlingPolicy::Disabled)
            .with_background_color(initial_bg)
            .with_clipboard(true)
            .with_visible(true)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Allow);

        if let Some(page_ready) = page_ready {
            builder = builder.with_on_page_load_handler(move |event, _| {
                if matches!(event, PageLoadEvent::Finished) {
                    page_ready.store(true, Ordering::Release);
                }
            });
        }

        let host_handle = Win32HostHandle(host_hwnd);
        let wv = match builder.build(&host_handle) {
            Ok(wv) => wv,
            Err(err) => {
                unsafe {
                    DestroyWindow(host_hwnd);
                }
                return Err(format!("创建 {} WebView 失败：{err}", provider.label()));
            }
        };

        let dock = Rc::new(RefCell::new(Win32DockState {
            parent_hwnd,
            host_hwnd,
            last_screen_rect: Some((origin.x, origin.y, init_w, init_h)),
            last_shape: None,
            corner_radius_phys: 0,
            last_bg: initial_bg,
            desired_visible: false,
            closed: false,
        }));

        Ok((wv, dock))
    }
}

#[cfg(target_os = "linux")]
pub fn pump_linux_docked_webviews() {
    x11_dock::pump_all();
}

/// 统一封装各平台的 WebView 句柄：Linux X11 使用独立停靠的 GTK 顶层窗口，
/// Windows 使用独立属主 `WS_POPUP` 窗口，macOS 沿用 `build_as_child` 子视图。
/// 注意字段顺序：`webview` 必须在 `dock` 之前，确保释放时先卸载子类再销毁宿主窗口。
pub struct ManagedWebView {
    pub webview: WebView,
    #[cfg(target_os = "linux")]
    dock: Rc<RefCell<x11_dock::X11DockState>>,
    #[cfg(target_os = "windows")]
    dock: Rc<RefCell<win32_dock::Win32DockState>>,
}

impl ManagedWebView {
    pub fn reload(&self) -> Result<(), wry::Error> {
        self.webview.reload()
    }

    pub fn clear_all_browsing_data(&self) -> Result<(), wry::Error> {
        self.webview.clear_all_browsing_data()
    }

    pub fn evaluate_script(&self, script: &str) -> Result<(), wry::Error> {
        self.webview.evaluate_script(script)
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), wry::Error> {
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            self.dock.borrow_mut().set_visible(visible);
            Ok(())
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            self.webview.set_visible(visible)
        }
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub fn sync_dock(
        &self,
        visible: bool,
        bounds: Bounds<Pixels>,
        background_color: Rgba,
        bottom_right_radius: Pixels,
        window: &Window,
    ) {
        let bg = rgba_to_bytes(background_color);
        let mut dock = self.dock.borrow_mut();
        let bg_changed = dock.set_appearance(bg, bottom_right_radius, window.scale_factor());
        dock.sync_bounds(bounds, window.scale_factor());
        dock.set_visible(visible);
        drop(dock);
        if bg_changed {
            let _ = self.webview.set_background_color(bg);
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    pub fn focus_parent(&self) -> Result<(), wry::Error> {
        self.webview.focus_parent()
    }
}

#[cfg(target_os = "linux")]
impl Drop for ManagedWebView {
    fn drop(&mut self) {
        self.dock.borrow_mut().close();
    }
}

fn build_managed_webview(
    provider: ProviderId,
    window: &Window,
    parent_title: &str,
    bounds: Bounds<Pixels>,
    initial_bg: (u8, u8, u8, u8),
    web_context: &mut WebContext,
    page_ready: Option<Arc<AtomicBool>>,
) -> Result<ManagedWebView, String> {
    #[cfg(target_os = "linux")]
    {
        let (webview, dock) = x11_dock::build_docked_webview(
            provider,
            parent_title,
            bounds,
            initial_bg,
            window.scale_factor(),
            web_context,
            page_ready,
        )?;
        Ok(ManagedWebView { webview, dock })
    }
    #[cfg(target_os = "windows")]
    {
        let _ = parent_title;
        let (webview, dock) = win32_dock::build_docked_webview(
            provider,
            window,
            bounds,
            initial_bg,
            web_context,
            page_ready,
        )?;
        Ok(ManagedWebView { webview, dock })
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = parent_title;
        let raw_url = provider_url(provider.as_str())
            .ok_or_else(|| format!("未知的模型平台：{}", provider.as_str()))?;
        let rect = logical_rect_from_bounds(bounds);
        let start_visible = page_ready.is_none();

        #[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(unused_mut))]
        let mut builder = WebViewBuilder::new_with_web_context(web_context)
            .with_url(raw_url)
            .with_user_agent(DESKTOP_USER_AGENT)
            .with_background_throttling(BackgroundThrottlingPolicy::Disabled)
            .with_background_color(initial_bg)
            .with_clipboard(true)
            .with_bounds(rect)
            .with_visible(start_visible)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Allow);

        if let Some(page_ready) = page_ready {
            builder = builder.with_on_page_load_handler(move |event, _| {
                if matches!(event, PageLoadEvent::Finished) {
                    page_ready.store(true, Ordering::Release);
                }
            });
        }

        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            builder = builder.with_data_store_identifier(provider_store_identifier(provider.as_str()));
        }

        let webview = builder
            .build_as_child(window)
            .map_err(|e| format!("创建 {} WebView 失败：{e}", provider.label()))?;
        Ok(ManagedWebView { webview })
    }
}

/// Manages embedded child Wry WebViews for cloud AI providers inside the main GPUI window.
pub struct WryProviderManager {
    webviews: HashMap<ProviderId, Rc<ManagedWebView>>,
    contexts: HashMap<ProviderId, WebContext>,
    /// 页面加载完成信号：Linux/Windows 下 WebView 窗口初始隐藏，页面就绪后才展示。
    page_ready: HashMap<ProviderId, Arc<AtomicBool>>,
    /// 避免在等待首屏加载期间重复生成轮询任务。
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    ready_watch_tasks: HashMap<ProviderId, Task<()>>,
    /// WebView 创建时间，用于页面就绪信号的超时兜底。
    created_at: HashMap<ProviderId, Instant>,
    login_windows: HashMap<ProviderId, WindowHandle<ProviderLoginWindowView>>,
    active_visible_provider: Option<ProviderId>,
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    last_bounds: HashMap<ProviderId, (i32, i32, i32, i32)>,
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    last_bg: HashMap<ProviderId, (u8, u8, u8, u8)>,
    pub last_error: Option<String>,
}

impl Default for WryProviderManager {
    fn default() -> Self {
        Self {
            webviews: HashMap::new(),
            contexts: HashMap::new(),
            page_ready: HashMap::new(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            ready_watch_tasks: HashMap::new(),
            created_at: HashMap::new(),
            login_windows: HashMap::new(),
            active_visible_provider: None,
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            last_bounds: HashMap::new(),
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            last_bg: HashMap::new(),
            last_error: None,
        }
    }
}

impl WryProviderManager {
    pub fn ensure_provider_webview(
        &mut self,
        provider: ProviderId,
        window: &Window,
        bounds: Bounds<Pixels>,
        initial_bg: (u8, u8, u8, u8),
    ) -> Result<Rc<ManagedWebView>, String> {
        if let Some(existing) = self.webviews.get(&provider) {
            return Ok(existing.clone());
        }
        let dir = provider_profile_dir(provider.as_str())?;
        let ctx = self
            .contexts
            .entry(provider)
            .or_insert_with(|| WebContext::new(Some(dir)));
        let page_ready = Arc::new(AtomicBool::new(false));
        let wv = Rc::new(build_managed_webview(
            provider,
            window,
            MAIN_WINDOW_TITLE,
            bounds,
            initial_bg,
            ctx,
            Some(page_ready.clone()),
        )?);
        self.webviews.insert(provider, wv.clone());
        self.page_ready.insert(provider, page_ready);
        self.created_at.insert(provider, Instant::now());
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        self.last_bg.insert(provider, initial_bg);
        Ok(wv)
    }

    /// Synchronizes WebView bounds and visibility with the GPUI right-hand dock slot.
    pub fn sync_bounds(
        &mut self,
        active_provider: ProviderId,
        visible: bool,
        bounds: Bounds<Pixels>,
        background_color: Rgba,
        bottom_right_radius: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        let initial_bg = rgba_to_bytes(background_color);
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        let _ = bottom_right_radius;
        let should_show = visible
            && active_provider.is_cloud()
            && f32::from(bounds.size.width) > 20.0
            && f32::from(bounds.size.height) > 20.0;

        // 只在"谁可见"这个状态真正变化时切换 visible，避免无谓重绘与映射切换。
        if self.active_visible_provider.is_some()
            && (!should_show || self.active_visible_provider != Some(active_provider))
        {
            if let Some(prev) = self.active_visible_provider {
                if let Some(wv) = self.webviews.get(&prev) {
                    let _ = wv.set_visible(false);
                }
            }
            self.active_visible_provider = None;
        }

        if !should_show {
            return;
        }

        match self.ensure_provider_webview(active_provider, window, bounds, initial_bg) {
            Ok(wv) => {
                self.last_error = None;

                #[cfg(any(target_os = "linux", target_os = "windows"))]
                {
                    let page_loaded = self
                        .page_ready
                        .get(&active_provider)
                        .map(|flag| flag.load(Ordering::Acquire))
                        .unwrap_or(false);
                    let timed_out = self
                        .created_at
                        .get(&active_provider)
                        .map(|t| t.elapsed() >= Duration::from_secs(10))
                        .unwrap_or(false);
                    let ready = page_loaded || timed_out;

                    if !ready {
                        if let Some(flag) = self.page_ready.get(&active_provider).cloned() {
                            self.ready_watch_tasks.entry(active_provider).or_insert_with(|| {
                                let created = self
                                    .created_at
                                    .get(&active_provider)
                                    .copied()
                                    .unwrap_or_else(Instant::now);
                                window.spawn(cx, async move |window_cx| {
                                    loop {
                                        if flag.load(Ordering::Acquire)
                                            || created.elapsed() >= Duration::from_secs(10)
                                        {
                                            let _ = window_cx.update(|window, _| {
                                                window.refresh();
                                            });
                                            break;
                                        }
                                        window_cx
                                            .background_executor()
                                            .timer(Duration::from_millis(50))
                                            .await;
                                    }
                                })
                            });
                        }
                        return;
                    }

                    self.ready_watch_tasks.remove(&active_provider);
                    wv.sync_dock(true, bounds, background_color, bottom_right_radius, window);
                    self.active_visible_provider = Some(active_provider);
                    return;
                }

                #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                {
                    let _ = cx;
                    if self.last_bg.get(&active_provider).copied() != Some(initial_bg) {
                        let _ = wv.webview.set_background_color(initial_bg);
                        self.last_bg.insert(active_provider, initial_bg);
                    }
                    let rect = logical_rect_from_bounds(bounds);
                    let key = (
                        f32::from(bounds.origin.x).round() as i32,
                        f32::from(bounds.origin.y).round() as i32,
                        f32::from(bounds.size.width).round() as i32,
                        f32::from(bounds.size.height).round() as i32,
                    );
                    if self.active_visible_provider != Some(active_provider) {
                        let _ = wv.webview.set_visible(true);
                        if let Err(err) = wv.webview.set_bounds(rect) {
                            self.last_error = Some(format!("定位 WebView 失败：{err}"));
                        } else {
                            self.last_bounds.insert(active_provider, key);
                        }
                        self.active_visible_provider = Some(active_provider);
                    } else if self.last_bounds.get(&active_provider).copied() != Some(key) {
                        if let Err(err) = wv.webview.set_bounds(rect) {
                            self.last_error = Some(format!("调整 WebView 坐标失败：{err}"));
                        } else {
                            self.last_bounds.insert(active_provider, key);
                        }
                    }
                }
            }
            Err(err) => {
                self.last_error = Some(err);
                self.active_visible_provider = None;
            }
        }
    }

    pub fn hide_all(&mut self) {
        for wv in self.webviews.values() {
            let _ = wv.set_visible(false);
        }
        self.active_visible_provider = None;
    }

    pub fn active_visible_webview(&self) -> Option<Rc<ManagedWebView>> {
        self.active_visible_provider
            .and_then(|p| self.webviews.get(&p).cloned())
    }

    pub fn reload_provider(&self, provider: ProviderId) -> Result<(), String> {
        if let Some(wv) = self.webviews.get(&provider) {
            wv.reload()
                .map_err(|e| format!("刷新 {} 页面失败：{e}", provider.label()))?;
        }
        Ok(())
    }

    pub fn clear_session(&mut self, provider: ProviderId) -> Result<(), String> {
        if let Some(wv) = self.webviews.get(&provider) {
            wv.clear_all_browsing_data()
                .map_err(|e| format!("清理 {} 浏览器数据失败：{e}", provider.label()))?;
            let _ = wv.reload();
        }
        let dir = provider_profile_dir(provider.as_str())?;
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
            let _ = fs::create_dir_all(&dir);
        }
        Ok(())
    }

    pub fn get_sessions(&self) -> Vec<ProviderSessionInfo> {
        ProviderId::CLOUD
            .into_iter()
            .map(|provider| {
                let id_str = provider.as_str().to_string();
                let dir = provider_profile_dir(&id_str).unwrap_or_default();
                let has_data = fs::read_dir(&dir)
                    .map(|mut it| it.next().is_some())
                    .unwrap_or(false);
                let active_loaded = self.webviews.contains_key(&provider);
                ProviderSessionInfo {
                    id: provider,
                    id_str,
                    label: provider.label().to_string(),
                    url: provider.url().to_string(),
                    profile_path: dir.to_string_lossy().into_owned(),
                    has_session_data: has_data || active_loaded,
                    active_loaded,
                }
            })
            .collect()
    }

    pub fn send_prompt(
        &self,
        provider: ProviderId,
        prompt: &str,
        image_data_url: Option<&str>,
    ) -> Result<(), String> {
        let wv = self
            .webviews
            .get(&provider)
            .ok_or_else(|| format!("{} 网页尚未打开，请先切换至该模型标签。", provider.label()))?;

        if let Some(img) = image_data_url {
            let _ = copy_image_to_clipboard(img.to_string());
        }

        let script = build_provider_injection_script(provider.as_str(), prompt, image_data_url);
        wv.evaluate_script(&script)
            .map_err(|e| format!("向 {} 注入提问脚本失败：{e}", provider.label()))?;
        Ok(())
    }

    /// Opens or focuses a dedicated 980x740 sign-in window sharing the provider's persistent profile store.
    pub fn open_login_window(&mut self, provider: ProviderId, cx: &mut App) -> Result<(), String> {
        if !provider.is_cloud() {
            return Ok(());
        }
        if let Some(existing) = self.login_windows.get(&provider).cloned() {
            if existing
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
            {
                return Ok(());
            }
        }

        let bounds = WindowBounds::Windowed(Bounds::centered(
            None,
            gpui::size(px(980.0), px(740.0)),
            cx,
        ));
        let title: SharedString = login_window_title(provider).into();
        let main_wv_ref = self.webviews.get(&provider).cloned();

        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    kind: WindowKind::Normal,
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(title),
                        appears_transparent: false,
                        traffic_light_position: None,
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    // GPUI does not set the X11 `_NET_WM_NAME` on Linux; our
                    // WebKitGTK child-webview parent lookup relies on it.
                    #[cfg(target_os = "linux")]
                    window.set_window_title(&login_window_title(provider));
                    cx.new(|_| ProviderLoginWindowView {
                        provider,
                        webview: None,
                        web_context: None,
                        error: None,
                        main_provider_webview: main_wv_ref,
                        page_ready: Arc::new(AtomicBool::new(false)),
                        load_task: None,
                        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                        last_bounds: None,
                    })
                },
            )
            .map_err(|e| format!("无法打开登录窗口：{e}"))?;

        self.login_windows.insert(provider, handle);
        Ok(())
    }
}

/// Custom GPUI Element that positions and shows/hides the native child Wry WebView inside the AI dock.
pub struct WryWebViewSlot {
    pub manager: Rc<RefCell<WryProviderManager>>,
    pub active_provider: ProviderId,
    pub visible: bool,
    pub background_color: Rgba,
    pub bottom_right_radius: Pixels,
}

impl IntoElement for WryWebViewSlot {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for WryWebViewSlot {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.flex_grow = 0.0;
        style.flex_shrink = 1.0;
        style.size = Size::full();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.manager.borrow_mut().sync_bounds(
            self.active_provider,
            self.visible,
            bounds,
            self.background_color,
            self.bottom_right_radius,
            window,
            cx,
        );
        if self.visible && self.active_provider.is_cloud() {
            Some(window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal))
        } else {
            None
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let bounds = hitbox.as_ref().map(|h| h.bounds).unwrap_or(bounds);
            if let Some(webview) = self.manager.borrow().active_visible_webview() {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    window.on_mouse_event(move |event: &MouseDownEvent, _, _, _| {
                        if !bounds.contains(&event.position) {
                            let _ = webview.focus_parent();
                        }
                    });
                });
            }
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            let _ = (bounds, hitbox, window);
        }
    }
}

/// Separate sign-in window sharing the exact same persistent profile store as the main panel.
pub struct ProviderLoginWindowView {
    provider: ProviderId,
    webview: Option<Rc<ManagedWebView>>,
    web_context: Option<WebContext>,
    error: Option<String>,
    main_provider_webview: Option<Rc<ManagedWebView>>,
    /// 页面加载完成信号，由 wry 的 on_page_load 回调置位。
    page_ready: Arc<AtomicBool>,
    /// 持有异步创建 WebView 的任务，避免阻塞渲染线程。
    load_task: Option<Task<()>>,
    /// 上一次应用的窗口尺寸，避免每帧 set_bounds 触发底层反复布局而闪烁。
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    last_bounds: Option<(i32, i32, i32, i32)>,
}

impl Drop for ProviderLoginWindowView {
    fn drop(&mut self) {
        if let Some(main_wv) = &self.main_provider_webview {
            let _ = main_wv.reload();
        }
    }
}

impl Render for ProviderLoginWindowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().clone();
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0xf4fafa))
            .child(
                div()
                    .h(px(40.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .bg(rgb(0xe7f1f2))
                    .border_b_1()
                    .border_color(rgb(0xc8e1e4))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0x16383e))
                            .child(format!("{} 登录与凭证同步", self.provider.label()))
                            .child(
                                div()
                                    .text_color(rgb(0x466167))
                                    .child(self.provider.url()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("login-reload-btn")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(0xffffff))
                                    .border_1()
                                    .border_color(rgb(0xc8e1e4))
                                    .text_xs()
                                    .text_color(rgb(0x16383e))
                                    .cursor_pointer()
                                    .child("↻ 刷新")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        if let Some(wv) = &this.webview {
                                            let _ = wv.reload();
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .id("login-done-btn")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(0x348e9b))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .child("完成登录并同步")
                                    .on_click(cx.listener(|this, _, window, _| {
                                        if let Some(main_wv) = &this.main_provider_webview {
                                            let _ = main_wv.reload();
                                        }
                                        window.remove_window();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .size_full()
                    .relative()
                    .when(self.webview.is_none() && self.error.is_none(), |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .bg(rgb(0xf4fafa))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(0x466167))
                                        .child("正在准备安全登录…"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0x8aa6aa))
                                        .child("首次打开需要初始化浏览器内核，请稍候"),
                                ),
                        )
                    })
                    .when_some(self.error.clone(), |el, err| {
                        el.child(
                            div()
                                .p_4()
                                .text_sm()
                                .text_color(rgb(0xdb5d6b))
                                .child(err),
                        )
                    })
                    .child(LoginWebViewElement { view }),
            )
    }
}

struct LoginWebViewElement {
    view: gpui::Entity<ProviderLoginWindowView>,
}

impl IntoElement for LoginWebViewElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for LoginWebViewElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size = Size::full();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if f32::from(bounds.size.width) <= 20.0 || f32::from(bounds.size.height) <= 20.0 {
            return;
        }

        let existing = self.view.read(cx).webview.clone();
        if let Some(wv) = existing {
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            {
                let bg = Rgba {
                    r: 0xf4 as f32 / 255.0,
                    g: 0xfa as f32 / 255.0,
                    b: 0xfa as f32 / 255.0,
                    a: 1.0,
                };
                wv.sync_dock(true, bounds, bg, px(0.0), window);
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            {
                let rect = logical_rect_from_bounds(bounds);
                let key = (
                    f32::from(bounds.origin.x).round() as i32,
                    f32::from(bounds.origin.y).round() as i32,
                    f32::from(bounds.size.width).round() as i32,
                    f32::from(bounds.size.height).round() as i32,
                );
                let changed = self.view.read(cx).last_bounds != Some(key);
                if changed {
                    self.view.update(cx, |this, _| this.last_bounds = Some(key));
                    let _ = wv.webview.set_bounds(rect);
                }
            }
            return;
        }

        // 决定是否需要启动异步创建：无 WebView、无错误、且当前无进行中的任务。
        let should_start = self.view.update(cx, |this, cx| {
            if this.webview.is_some() || this.error.is_some() || this.load_task.is_some() {
                return false;
            }
            // 占位标记，避免同一帧内重复启动。
            this.load_task = Some(Task::ready(()));
            cx.notify();
            true
        });
        if !should_start {
            return;
        }

        let view = self.view.clone();
        let load_task = window.spawn(cx, async move |window_cx| {
            // 让当前渲染周期先完成，使"正在准备登录"占位 UI 先呈现给用户。
            window_cx.background_executor().timer(Duration::from_millis(32)).await;

            // build_managed_webview 必须在应用线程上执行；通过 update 拿回 &mut Window。
            let Ok(created) = window_cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    let provider = this.provider;
                    let page_ready = this.page_ready.clone();
                    let title = login_window_title(provider);

                    let dir = match provider_profile_dir(provider.as_str()) {
                        Ok(dir) => dir,
                        Err(err) => {
                            this.error = Some(err);
                            this.load_task = None;
                            cx.notify();
                            return None;
                        }
                    };
                    let ctx = this
                        .web_context
                        .get_or_insert_with(|| WebContext::new(Some(dir)));
                    match build_managed_webview(
                        provider,
                        window,
                        &title,
                        bounds,
                        LOGIN_WEBVIEW_BG,
                        ctx,
                        Some(page_ready.clone()),
                    ) {
                        Ok(wv) => Some((Rc::new(wv), page_ready)),
                        Err(err) => {
                            this.error = Some(err);
                            this.load_task = None;
                            cx.notify();
                            None
                        }
                    }
                })
            }) else {
                return;
            };

            let Some((wv, page_ready)) = created else {
                return;
            };

            // 页面加载完成（或超时兜底）后再显示，避免露出未绘制的空白窗口。
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            loop {
                if page_ready.load(Ordering::Acquire) {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    break;
                }
                window_cx
                    .background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
            }

            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            {
                let _ = wv.set_visible(true);
            }
            let _ = window_cx.update(|_, cx| {
                view.update(cx, |this, cx| {
                    this.webview = Some(wv);
                    this.load_task = None;
                    cx.notify();
                });
            });
        });
        // 用真实任务替换占位 Task，持有任务句柄直到完成。
        self.view.update(cx, |this, _| {
            this.load_task = Some(load_task);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Builds a self-contained JS DOM-injection script tailored to Doubao, DeepSeek, ChatGPT, and Gemini.
pub fn build_provider_injection_script(
    provider_id: &str,
    prompt: &str,
    image_data_url: Option<&str>,
) -> String {
    let prompt_json = serde_json::to_string(prompt).unwrap_or_else(|_| "\"\"".to_string());
    let image_json = match image_data_url {
        Some(url) => serde_json::to_string(url).unwrap_or_else(|_| "null".to_string()),
        None => "null".to_string(),
    };
    let provider_json = serde_json::to_string(provider_id).unwrap_or_else(|_| "\"\"".to_string());

    format!(
        r#"(async function() {{
  const provider = {provider_json};
  const promptText = {prompt_json};
  const imageDataUrl = {image_json};

  const editorSelectorsByProvider = {{
    doubao: ['textarea[data-testid="chat_input_input"]', 'textarea', 'div[contenteditable="true"]'],
    deepseek: ['textarea#chat-input', 'textarea', 'div[contenteditable="true"]'],
    chatgpt: ['#prompt-textarea', 'textarea[name="prompt-textarea"]', 'div[contenteditable="true"]'],
    gemini: ['rich-textarea div[contenteditable="true"]', '.ql-editor[contenteditable="true"]', 'div[contenteditable="true"]', 'textarea']
  }};

  const sendSelectorsByProvider = {{
    doubao: ['button[data-testid="chat_input_send_button"]', 'button[type="submit"]'],
    deepseek: ['div[role="button"][aria-disabled="false"]', 'button[data-testid="send-button"]', 'button[type="submit"]'],
    chatgpt: ['button[data-testid="send-button"]', 'button[aria-label*="Send"]', 'button[type="submit"]'],
    gemini: ['button[aria-label*="Send"]', 'button.send-button', 'button[type="submit"]']
  }};

  const findVisible = (list) => {{
    for (const sel of list) {{
      const nodes = document.querySelectorAll(sel);
      for (const el of nodes) {{
        const rect = el.getBoundingClientRect();
        if (rect.width > 10 && rect.height > 10) return el;
      }}
    }}
    return null;
  }};

  const editor = findVisible(editorSelectorsByProvider[provider] || ['textarea', 'div[contenteditable="true"]']);
  if (!editor) {{
    try {{ await navigator.clipboard.writeText(promptText); }} catch (_) {{}}
    return;
  }}

  editor.focus();

  if (imageDataUrl) {{
    try {{
      const res = await fetch(imageDataUrl);
      const blob = await res.blob();
      const file = new File([blob], 'aurora-pdf-capture.png', {{ type: blob.type || 'image/png' }});
      const dt = new DataTransfer();
      dt.items.add(file);
      const pasteEvent = new ClipboardEvent('paste', {{ bubbles: true, cancelable: true, clipboardData: dt }});
      editor.dispatchEvent(pasteEvent);
      const dropEvent = new DragEvent('drop', {{ bubbles: true, cancelable: true, dataTransfer: dt }});
      editor.dispatchEvent(dropEvent);
    }} catch (_) {{}}
  }}

  if (editor.tagName === 'TEXTAREA' || editor.tagName === 'INPUT') {{
    const proto = editor.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
    if (setter) setter.call(editor, promptText);
    else editor.value = promptText;
    editor.dispatchEvent(new Event('input', {{ bubbles: true }}));
    editor.dispatchEvent(new Event('change', {{ bubbles: true }}));
  }} else {{
    try {{
      const sel = window.getSelection();
      const range = document.createRange();
      range.selectNodeContents(editor);
      sel.removeAllRanges();
      sel.addRange(range);
      document.execCommand('insertText', false, promptText);
    }} catch (_) {{
      editor.textContent = promptText;
    }}
    editor.dispatchEvent(new InputEvent('input', {{ bubbles: true, data: promptText, inputType: 'insertText' }}));
  }}

  const delay = imageDataUrl ? 650 : 200;
  setTimeout(() => {{
    const sendBtn = findVisible(sendSelectorsByProvider[provider] || ['button[type="submit"]']);
    if (sendBtn && !sendBtn.disabled && sendBtn.getAttribute('aria-disabled') !== 'true') {{
      sendBtn.click();
    }} else {{
      editor.dispatchEvent(new KeyboardEvent('keydown', {{ key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }}));
    }}
  }}, delay);
}})();"#,
        provider_json = provider_json,
        prompt_json = prompt_json,
        image_json = image_json,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_store_identifier_is_deterministic_and_unique() {
        let a = provider_store_identifier("doubao");
        let a2 = provider_store_identifier("doubao");
        let b = provider_store_identifier("deepseek");
        assert_eq!(a, a2);
        assert_ne!(a, b);
    }

    #[test]
    fn generates_safe_injection_scripts_for_all_providers() {
        for (id, _, _) in CLOUD_PROVIDERS {
            let script = build_provider_injection_script(
                id,
                "帮我理解 \"linearizability\" 的含义\n第一行",
                Some("data:image/png;base64,iVBORw0KGgo="),
            );
            assert!(script.contains(id));
            assert!(script.contains("ClipboardEvent"));
            assert!(script.contains("linearizability"));
        }
    }
}
