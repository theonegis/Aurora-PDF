//! Platform pinch-to-zoom monitoring without modifying third-party crates.
//!
//! - macOS: `NSEvent` local monitor for trackpad magnify.
//! - Linux Wayland: a guest `wayland-client` connection on GPUI's own
//!   `wl_display`, listening for `zwp_pointer_gesture_pinch_v1` (trackpad) and
//!   `wl_touch` (touchscreen two-finger pinch).
//! - Linux X11: XI2 touch events on the application window.
//! - Windows: window-procedure subclass handling `WM_GESTURE` (touchscreen) and
//!   `WM_MOUSEWHEEL` carrying `MK_CONTROL` (precision touchpad pinch).

use std::collections::BTreeMap;

/// A magnify (pinch-to-zoom) event translated into top-left window coordinates.
#[derive(Debug, Clone, Copy)]
pub struct PinchMagnifyEvent {
    pub magnification: f64,
    pub window_x: f32,
    pub window_y: f32,
}

/// Tracks two active touch points and emits incremental log-scale changes.
#[derive(Debug, Default)]
struct TouchPinchState {
    touches: BTreeMap<i32, (f32, f32)>,
    pair: Option<(i32, i32)>,
    last_distance: Option<f64>,
}

impl TouchPinchState {
    fn down(&mut self, id: i32, x: f32, y: f32) {
        self.touches.insert(id, (x, y));
        if self.pair.is_none() && self.touches.len() >= 2 {
            let mut ids = self.touches.keys().copied();
            if let (Some(a), Some(b)) = (ids.next(), ids.next()) {
                self.pair = Some((a, b));
                self.last_distance = self.pair_geometry().map(|(d, _, _)| d);
            }
        }
    }

    fn motion(&mut self, id: i32, x: f32, y: f32) -> Option<(f64, f32, f32)> {
        let point = self.touches.get_mut(&id)?;
        point.0 = x;
        point.1 = y;
        let (distance, cx, cy) = self.pair_geometry()?;
        let previous = self.last_distance.replace(distance);
        let previous = previous?;
        if previous <= 0.0 || distance <= 0.0 {
            return None;
        }
        let magnification = (distance / previous).ln().clamp(-0.5, 0.5);
        if !magnification.is_finite() || magnification.abs() < 1e-4 {
            return None;
        }
        Some((magnification, cx, cy))
    }

    fn up(&mut self, id: i32) {
        self.touches.remove(&id);
        let pair_broken = match self.pair {
            Some((a, b)) => id == a || id == b,
            None => false,
        };
        if pair_broken || self.touches.len() < 2 {
            self.pair = None;
            self.last_distance = None;
            if self.touches.len() >= 2 {
                let mut ids = self.touches.keys().copied();
                if let (Some(a), Some(b)) = (ids.next(), ids.next()) {
                    self.pair = Some((a, b));
                    self.last_distance = self.pair_geometry().map(|(d, _, _)| d);
                }
            }
        }
    }

    fn cancel(&mut self) {
        self.touches.clear();
        self.pair = None;
        self.last_distance = None;
    }

    fn pair_geometry(&self) -> Option<(f64, f32, f32)> {
        let (a, b) = self.pair?;
        let pa = self.touches.get(&a)?;
        let pb = self.touches.get(&b)?;
        let dx = (pb.0 - pa.0) as f64;
        let dy = (pb.1 - pa.1) as f64;
        let distance = (dx * dx + dy * dy).sqrt();
        Some((distance, (pa.0 + pb.0) * 0.5, (pa.1 + pb.1) * 0.5))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::PinchMagnifyEvent;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSEventMask};
    use std::ptr::NonNull;

    pub struct PinchPump;

    impl PinchPump {
        pub fn pump(&self) {}
    }

    pub struct PinchGestureMonitor {
        monitor: Option<Retained<AnyObject>>,
    }

    impl PinchGestureMonitor {
        pub fn install(_window: &gpui::Window) -> (Self, smol::channel::Receiver<PinchMagnifyEvent>) {
            let (tx, rx) = smol::channel::unbounded();
            let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit passes a valid NSEvent pointer to local event monitors on the main thread.
                let event = unsafe { event_ptr.as_ref() };
                let magnification = event.magnification();
                if magnification.is_finite() && magnification.abs() > 1e-6 {
                    if let Some(mtm) = MainThreadMarker::new() {
                        if let Some(window) = event.window(mtm) {
                            let content_height = window
                                .contentView()
                                .map(|view| view.frame().size.height)
                                .unwrap_or_else(|| window.frame().size.height);
                            let loc = event.locationInWindow();
                            let _ = tx.try_send(PinchMagnifyEvent {
                                magnification,
                                window_x: loc.x as f32,
                                window_y: (content_height - loc.y) as f32,
                            });
                        }
                    }
                }
                event_ptr.as_ptr()
            });

            // SAFETY: Installed on the main AppKit thread; removed in Drop via NSEvent::removeMonitor.
            let monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::Magnify,
                    &block,
                )
            };
            (Self { monitor }, rx)
        }

        pub fn pump(&self) -> Option<PinchPump> {
            None
        }
    }

    impl Drop for PinchGestureMonitor {
        fn drop(&mut self) {
            if let Some(monitor) = self.monitor.take() {
                unsafe {
                    NSEvent::removeMonitor(&monitor);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{PinchMagnifyEvent, TouchPinchState};
    use gpui::Window;
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use std::cell::RefCell;
    use std::rc::Rc;
    use x11rb::protocol::xproto;
    use wayland_client::protocol::{
        wl_pointer, wl_registry, wl_seat, wl_surface, wl_touch,
    };
    use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
    use wayland_protocols::wp::pointer_gestures::zv1::client::{
        zwp_pointer_gesture_pinch_v1, zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1,
        zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
    };

    pub struct PinchPump {
        driver: Rc<RefCell<WaylandDriver>>,
    }

    impl PinchPump {
        pub fn pump(&self) {
            self.driver.borrow_mut().pump();
        }
    }

    pub struct PinchGestureMonitor {
        wayland: Option<Rc<RefCell<WaylandDriver>>>,
        _x11_thread: Option<std::thread::JoinHandle<()>>,
    }

    impl PinchGestureMonitor {
        pub fn install(window: &Window) -> (Self, smol::channel::Receiver<PinchMagnifyEvent>) {
            let (tx, rx) = smol::channel::unbounded();
            let use_wayland = std::env::var_os("ZED_HEADLESS").is_none()
                && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
            if use_wayland {
                if let Some(driver) = install_wayland(window, tx.clone()) {
                    let _ = driver.conn.flush();
                    return (
                        Self {
                            wayland: Some(Rc::new(RefCell::new(driver))),
                            _x11_thread: None,
                        },
                        rx,
                    );
                }
            }
            // X11 fallback: wait for a touchscreen pinch through XI2 touch events.
            let thread = if std::env::var_os("DISPLAY").is_some() {
                std::thread::Builder::new()
                    .name("aurora-x11-pinch".into())
                    .spawn(move || {
                        if let Err(err) = run_x11_touch_listener(tx) {
                            eprintln!("AuroraPDF: X11 触摸手势监听不可用：{err}");
                        }
                    })
                    .ok()
            } else {
                None
            };
            (
                Self {
                    wayland: None,
                    _x11_thread: thread,
                },
                rx,
            )
        }

        pub fn pump(&self) -> Option<PinchPump> {
            self.wayland.as_ref().map(|driver| PinchPump {
                driver: driver.clone(),
            })
        }
    }

    struct WaylandDriver {
        conn: Connection,
        queue: EventQueue<WaylandState>,
        state: WaylandState,
    }

    impl WaylandDriver {
        fn pump(&mut self) {
            // Requests created while dispatching are flushed on the next pump.
            let _ = self.conn.flush();
            let _ = self.queue.dispatch_pending(&mut self.state);
            let _ = self.conn.flush();
        }
    }

    struct WaylandState {
        tx: smol::channel::Sender<PinchMagnifyEvent>,
        target_surface: usize,
        _registry: wl_registry::WlRegistry,
        seat: Option<wl_seat::WlSeat>,
        pointer: Option<wl_pointer::WlPointer>,
        touch: Option<wl_touch::WlTouch>,
        pointer_gestures: Option<ZwpPointerGesturesV1>,
        pinch: Option<ZwpPointerGesturePinchV1>,
        pointer_focused: bool,
        pointer_pos: (f32, f32),
        pinch_active: bool,
        pinch_last_scale: Option<f64>,
        touch_pinch: TouchPinchState,
    }

    impl WaylandState {
        fn new(
            tx: smol::channel::Sender<PinchMagnifyEvent>,
            target_surface: usize,
            registry: wl_registry::WlRegistry,
        ) -> Self {
            Self {
                tx,
                target_surface,
                _registry: registry,
                seat: None,
                pointer: None,
                touch: None,
                pointer_gestures: None,
                pinch: None,
                pointer_focused: false,
                pointer_pos: (0.0, 0.0),
                pinch_active: false,
                pinch_last_scale: None,
                touch_pinch: TouchPinchState::default(),
            }
        }

        fn is_target_surface(&self, surface: &wl_surface::WlSurface) -> bool {
            surface.id().as_ptr() as usize == self.target_surface
        }

        fn ensure_pinch(&mut self, qh: &QueueHandle<Self>) {
            if self.pinch.is_some() {
                return;
            }
            let pinch = match (&self.pointer_gestures, &self.pointer) {
                (Some(gestures), Some(pointer)) => Some(gestures.get_pinch_gesture(pointer, qh, ())),
                _ => None,
            };
            self.pinch = pinch;
        }

        fn emit(&self, magnification: f64, x: f32, y: f32) {
            if !magnification.is_finite() || magnification.abs() < 1e-4 {
                return;
            }
            let _ = self.tx.try_send(PinchMagnifyEvent {
                magnification,
                window_x: x,
                window_y: y,
            });
        }
    }

    fn window_wayland_handles(window: &Window) -> Option<(usize, usize)> {
        let window_handle = HasWindowHandle::window_handle(window).ok()?;
        let display_handle = HasDisplayHandle::display_handle(window).ok()?;
        match (window_handle.as_raw(), display_handle.as_raw()) {
            (RawWindowHandle::Wayland(win), RawDisplayHandle::Wayland(display)) => Some((
                win.surface.as_ptr() as usize,
                display.display.as_ptr() as usize,
            )),
            _ => None,
        }
    }

    fn install_wayland(
        window: &Window,
        tx: smol::channel::Sender<PinchMagnifyEvent>,
    ) -> Option<WaylandDriver> {
        let (surface_ptr, display_ptr) = window_wayland_handles(window)?;
        // SAFETY: the raw display belongs to GPUI's live Wayland window; the guest
        // backend neither closes it nor owns its lifetime, and our monitor lives
        // inside the app window lifetime.
        let backend = unsafe {
            wayland_backend::client::Backend::from_foreign_display(display_ptr as *mut _)
        };
        let conn = Connection::from_backend(backend);
        let queue = conn.new_event_queue::<WaylandState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let state = WaylandState::new(tx, surface_ptr, registry);
        Some(WaylandDriver { conn, queue, state })
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
            event: <wl_registry::WlRegistry as Proxy>::Event,
            _data: &(),
            _conn: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = event
            {
                match interface.as_str() {
                    "wl_seat" if state.seat.is_none() => {
                        let seat = registry.bind::<wl_seat::WlSeat, _, _>(
                            name,
                            version.clamp(5, 9),
                            qh,
                            (),
                        );
                        state.seat = Some(seat);
                    }
                    "zwp_pointer_gestures_v1" if state.pointer_gestures.is_none() => {
                        let gestures =
                            registry.bind::<ZwpPointerGesturesV1, _, _>(name, version.min(3), qh, ());
                        state.pointer_gestures = Some(gestures);
                        state.ensure_pinch(qh);
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<wl_seat::WlSeat, ()> for WaylandState {
        fn event(
            state: &mut Self,
            seat: &wl_seat::WlSeat,
            event: <wl_seat::WlSeat as Proxy>::Event,
            _data: &(),
            _conn: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_seat::Event::Capabilities { capabilities } = event {
                if let WEnum::Value(capabilities) = capabilities {
                    if capabilities.contains(wl_seat::Capability::Pointer) && state.pointer.is_none()
                    {
                        let pointer = seat.get_pointer(qh, ());
                        state.pointer = Some(pointer);
                        state.ensure_pinch(qh);
                    }
                    if capabilities.contains(wl_seat::Capability::Touch) && state.touch.is_none() {
                        state.touch = Some(seat.get_touch(qh, ()));
                    }
                }
            }
        }
    }

    impl Dispatch<wl_pointer::WlPointer, ()> for WaylandState {
        fn event(
            state: &mut Self,
            _pointer: &wl_pointer::WlPointer,
            event: <wl_pointer::WlPointer as Proxy>::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
            match event {
                wl_pointer::Event::Enter {
                    surface,
                    surface_x,
                    surface_y,
                    ..
                } => {
                    state.pointer_focused = state.is_target_surface(&surface);
                    if state.pointer_focused {
                        state.pointer_pos = (surface_x as f32, surface_y as f32);
                    }
                }
                wl_pointer::Event::Leave { .. } => {
                    state.pointer_focused = false;
                }
                wl_pointer::Event::Motion {
                    surface_x,
                    surface_y,
                    ..
                } => {
                    if state.pointer_focused {
                        state.pointer_pos = (surface_x as f32, surface_y as f32);
                    }
                }
                _ => {}
            }
        }
    }

    impl Dispatch<wl_touch::WlTouch, ()> for WaylandState {
        fn event(
            state: &mut Self,
            _touch: &wl_touch::WlTouch,
            event: <wl_touch::WlTouch as Proxy>::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
            match event {
                wl_touch::Event::Down {
                    surface,
                    id,
                    x,
                    y,
                    ..
                } => {
                    if state.is_target_surface(&surface) {
                        state.touch_pinch.down(id, x as f32, y as f32);
                    }
                }
                wl_touch::Event::Motion { id, x, y, .. } => {
                    if let Some((magnification, cx, cy)) =
                        state.touch_pinch.motion(id, x as f32, y as f32)
                    {
                        state.emit(magnification, cx, cy);
                    }
                }
                wl_touch::Event::Up { id, .. } => {
                    state.touch_pinch.up(id);
                }
                wl_touch::Event::Cancel => {
                    state.touch_pinch.cancel();
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ZwpPointerGesturesV1, ()> for WaylandState {
        fn event(
            _state: &mut Self,
            _proxy: &ZwpPointerGesturesV1,
            _event: <ZwpPointerGesturesV1 as Proxy>::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ZwpPointerGesturePinchV1, ()> for WaylandState {
        fn event(
            state: &mut Self,
            _pinch: &ZwpPointerGesturePinchV1,
            event: <ZwpPointerGesturePinchV1 as Proxy>::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
            match event {
                zwp_pointer_gesture_pinch_v1::Event::Begin { surface, .. } => {
                    if state.is_target_surface(&surface) {
                        state.pinch_active = true;
                        state.pinch_last_scale = Some(1.0);
                    } else {
                        state.pinch_active = false;
                    }
                }
                zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                    if !state.pinch_active || !scale.is_finite() || scale <= 0.0 {
                        return;
                    }
                    let previous = state.pinch_last_scale.replace(scale).unwrap_or(1.0);
                    if previous <= 0.0 {
                        return;
                    }
                    let magnification = (scale / previous).ln().clamp(-0.5, 0.5);
                    let (x, y) = state.pointer_pos;
                    state.emit(magnification, x, y);
                }
                zwp_pointer_gesture_pinch_v1::Event::End { .. } => {
                    state.pinch_active = false;
                    state.pinch_last_scale = None;
                }
                _ => {}
            }
        }
    }


    #[cfg(test)]
    mod wayland_guest_tests {
        use super::*;

        #[test]
        fn guest_display_connection_creates_seat_pointer_and_pinch() {
            if std::env::var_os("WAYLAND_DISPLAY").is_none() {
                return;
            }
            let Ok(primary) = Connection::connect_to_env() else {
                return;
            };
            let display_ptr = primary.backend().display_ptr();
            // SAFETY: `primary` keeps the display alive for the duration of the test.
            let backend = unsafe {
                wayland_backend::client::Backend::from_foreign_display(display_ptr)
            };
            let conn = Connection::from_backend(backend);
            let mut queue = conn.new_event_queue::<WaylandState>();
            let qh = queue.handle();
            let registry = conn.display().get_registry(&qh, ());
            let (tx, _rx) = smol::channel::unbounded();
            let mut state = WaylandState::new(tx, 0, registry);
            let _ = conn.flush();
            for _ in 0..8 {
                let _ = primary.roundtrip();
                let _ = queue.dispatch_pending(&mut state);
                let _ = conn.flush();
                if state.pointer.is_some() && state.pinch.is_some() {
                    break;
                }
            }
            assert!(state.seat.is_some(), "guest connection should bind wl_seat");
            assert!(
                state.pointer.is_some(),
                "guest connection should create a wl_pointer"
            );
            assert!(
                state.pinch.is_some(),
                "guest connection should create zwp_pointer_gesture_pinch_v1"
            );
        }
    }

    fn run_x11_touch_listener(
        tx: smol::channel::Sender<PinchMagnifyEvent>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xinput::{self, ConnectionExt as _};
        use x11rb::protocol::xproto::{self, ConnectionExt as _};
        use x11rb::protocol::Event;

        let (conn, screen_num) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen_num].root;
        let pid_atom = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
        let client_list_atom = conn
            .intern_atom(false, b"_NET_CLIENT_LIST")?
            .reply()?
            .atom;
        let pid = std::process::id();

        let mut target = None;
        if let Ok(reply) = conn.get_property(
            false,
            root,
            client_list_atom,
            xproto::AtomEnum::WINDOW,
            0,
            4096,
        ) {
            if let Ok(reply) = reply.reply() {
                if let Some(windows) = reply.value32() {
                    for window in windows {
                        if window_pid(&conn, window, pid_atom) == Some(pid) {
                            target = Some(window);
                            break;
                        }
                    }
                }
            }
        }
        if target.is_none() {
            target = find_window_by_pid(&conn, root, pid_atom, pid, 0);
        }
        let Some(window) = target else {
            return Ok(());
        };

        let _ = conn.xinput_xi_query_version(2, 2)?.reply()?;
        let mask = xinput::EventMask {
            deviceid: 0, // XIAllDevices
            mask: vec![
                xinput::XIEventMask::TOUCH_BEGIN
                    | xinput::XIEventMask::TOUCH_UPDATE
                    | xinput::XIEventMask::TOUCH_END,
            ],
        };
        conn.xinput_xi_select_events(window, &[mask])?.check()?;
        conn.flush()?;

        let mut touches = TouchPinchState::default();
        loop {
            let event = conn.wait_for_event()?;
            match event {
                Event::XinputTouchBegin(ev) => {
                    touches.down(
                        ev.detail as i32,
                        (ev.event_x as f64 / 65536.0) as f32,
                        (ev.event_y as f64 / 65536.0) as f32,
                    );
                }
                Event::XinputTouchUpdate(ev) => {
                    let (x, y) = (
                        ev.event_x as f64 / 65536.0,
                        ev.event_y as f64 / 65536.0,
                    );
                    if let Some((magnification, cx, cy)) =
                        touches.motion(ev.detail as i32, x as f32, y as f32)
                    {
                        let _ = tx.try_send(PinchMagnifyEvent {
                            magnification,
                            window_x: cx,
                            window_y: cy,
                        });
                    }
                }
                Event::XinputTouchEnd(ev) => {
                    touches.up(ev.detail as i32);
                }
                _ => {}
            }
        }
    }

    fn window_pid(
        conn: &x11rb::rust_connection::RustConnection,
        window: xproto::Window,
        pid_atom: xproto::Atom,
    ) -> Option<u32> {
        use x11rb::protocol::xproto::ConnectionExt as _;
        let reply = conn
            .get_property(false, window, pid_atom, xproto::AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        let mut values = reply.value32()?;
        values.next()
    }

    fn find_window_by_pid(
        conn: &x11rb::rust_connection::RustConnection,
        parent: xproto::Window,
        pid_atom: xproto::Atom,
        pid: u32,
        depth: usize,
    ) -> Option<xproto::Window> {
        use x11rb::protocol::xproto::ConnectionExt as _;
        if depth > 3 {
            return None;
        }
        let tree = conn.query_tree(parent).ok()?.reply().ok()?;
        for child in tree.children {
            if window_pid(conn, child, pid_atom) == Some(pid) {
                return Some(child);
            }
            if depth < 3 {
                if let Some(found) = find_window_by_pid(conn, child, pid_atom, pid, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::PinchMagnifyEvent;
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::sync::{Mutex, OnceLock};

    const GWLP_WNDPROC: i32 = -4;
    const WM_GESTURE: u32 = 0x0119;
    const WM_GESTURENOTIFY: u32 = 0x011A;
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const GID_ZOOM: u32 = 3;
    const GC_ZOOM: u32 = 1;
    const GF_BEGIN: u32 = 0x0000_0001;
    const GF_END: u32 = 0x0000_0004;
    const MK_CONTROL_KEYSTATE: u16 = 0x0008;
    const VK_CONTROL: i32 = 0x11;

    #[repr(C)]
    struct WinPoint {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct GesturePoint {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    struct GestureInfo {
        cb_size: u32,
        dw_flags: u32,
        dw_id: u32,
        hwnd_target: isize,
        pts_location: GesturePoint,
        dw_instance_id: u32,
        dw_sequence_id: u32,
        ull_arguments: u64,
        cb_extra_args: u32,
    }

    #[repr(C)]
    struct GestureConfig {
        dw_id: u32,
        dw_want: u32,
        dw_block: u32,
    }

    #[allow(non_snake_case)]
    extern "system" {
        #[link_name = "CallWindowProcW"]
        fn call_window_proc_w(
            prev: isize,
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        #[link_name = "DefWindowProcW"]
        fn def_window_proc_w(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        #[link_name = "SetWindowLongPtrW"]
        fn set_window_long_ptr_w(hwnd: isize, index: i32, new_long: isize) -> isize;
        #[link_name = "GetKeyState"]
        fn get_key_state(vkey: i32) -> i16;
        #[link_name = "ScreenToClient"]
        fn screen_to_client(hwnd: isize, point: *mut WinPoint) -> i32;
        #[link_name = "GetGestureInfo"]
        fn get_gesture_info(handle: isize, info: *mut GestureInfo) -> i32;
        #[link_name = "CloseGestureInfoHandle"]
        fn close_gesture_info_handle(handle: isize) -> i32;
        #[link_name = "SetGestureConfig"]
        fn set_gesture_config(
            hwnd: isize,
            reserved: u32,
            cids: u32,
            config: *const GestureConfig,
            size: u32,
        ) -> i32;
        #[link_name = "GetDpiForWindow"]
        fn get_dpi_for_window(hwnd: isize) -> u32;
    }

    struct SubclassState {
        prev_proc: isize,
        tx: smol::channel::Sender<PinchMagnifyEvent>,
    }

    static SUBCLASS_STATE: OnceLock<Mutex<Option<SubclassState>>> = OnceLock::new();
    static GESTURE_STATE: OnceLock<Mutex<GestureTrack>> = OnceLock::new();

    #[derive(Default)]
    struct GestureTrack {
        last_distance: Option<f64>,
    }

    pub struct PinchPump;

    impl PinchPump {
        pub fn pump(&self) {}
    }

    pub struct PinchGestureMonitor {
        hwnd: isize,
    }

    impl PinchGestureMonitor {
        pub fn install(window: &Window) -> (Self, smol::channel::Receiver<PinchMagnifyEvent>) {
            let (tx, rx) = smol::channel::unbounded();
            let hwnd = HasWindowHandle::window_handle(window)
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                    _ => None,
                });
            let Some(hwnd) = hwnd else {
                return (Self { hwnd: 0 }, rx);
            };
            configure_zoom_gesture(hwnd);
            let state = SUBCLASS_STATE.get_or_init(|| Mutex::new(None));
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_some() {
                return (Self { hwnd: 0 }, rx);
            }
            let prev_proc = unsafe {
                set_window_long_ptr_w(hwnd, GWLP_WNDPROC, subclass_wndproc as usize as isize)
            };
            if prev_proc == 0 {
                return (Self { hwnd: 0 }, rx);
            }
            *guard = Some(SubclassState { prev_proc, tx });
            (Self { hwnd }, rx)
        }

        pub fn pump(&self) -> Option<PinchPump> {
            None
        }
    }

    impl Drop for PinchGestureMonitor {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                if let Some(state) = SUBCLASS_STATE.get() {
                    if let Ok(mut guard) = state.lock() {
                        if let Some(prev) = guard.take().map(|s| s.prev_proc) {
                            unsafe {
                                set_window_long_ptr_w(self.hwnd, GWLP_WNDPROC, prev);
                            }
                        }
                    }
                }
                if let Some(track) = GESTURE_STATE.get() {
                    if let Ok(mut guard) = track.lock() {
                        guard.last_distance = None;
                    }
                }
            }
        }
    }

    fn configure_zoom_gesture(hwnd: isize) {
        let config = GestureConfig {
            dw_id: GID_ZOOM,
            dw_want: GC_ZOOM,
            dw_block: 0,
        };
        unsafe {
            set_gesture_config(
                hwnd,
                0,
                1,
                &config,
                std::mem::size_of::<GestureConfig>() as u32,
            );
        }
    }

    fn dpi_scale(hwnd: isize) -> f32 {
        let dpi = unsafe { get_dpi_for_window(hwnd) };
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }

    fn client_logical_pos(hwnd: isize, screen_x: i32, screen_y: i32) -> (f32, f32) {
        let mut point = WinPoint {
            x: screen_x,
            y: screen_y,
        };
        unsafe {
            screen_to_client(hwnd, &mut point);
        }
        let scale = dpi_scale(hwnd);
        (point.x as f32 / scale, point.y as f32 / scale)
    }

    fn send_event(magnification: f64, x: f32, y: f32) {
        if !magnification.is_finite() || magnification.abs() < 1e-4 {
            return;
        }
        let Some(state) = SUBCLASS_STATE.get() else {
            return;
        };
        let tx = match state.lock() {
            Ok(guard) => guard.as_ref().map(|s| s.tx.clone()),
            Err(_) => None,
        };
        if let Some(tx) = tx {
            let _ = tx.try_send(PinchMagnifyEvent {
                magnification,
                window_x: x,
                window_y: y,
            });
        }
    }

    unsafe fn handle_gesture_message(hwnd: isize, lparam: isize) -> Option<isize> {
        let mut info = GestureInfo {
            cb_size: std::mem::size_of::<GestureInfo>() as u32,
            dw_flags: 0,
            dw_id: 0,
            hwnd_target: 0,
            pts_location: GesturePoint { x: 0, y: 0 },
            dw_instance_id: 0,
            dw_sequence_id: 0,
            ull_arguments: 0,
            cb_extra_args: 0,
        };
        if get_gesture_info(lparam, &mut info) == 0 {
            return None;
        }
        if info.dw_id != GID_ZOOM {
            return None;
        }
        let distance = (info.ull_arguments & 0xFFFF_FFFF) as f64;
        let is_begin = info.dw_flags & GF_BEGIN != 0;
        let is_end = info.dw_flags & GF_END != 0;
        let track = GESTURE_STATE.get_or_init(|| Mutex::new(GestureTrack::default()));
        let magnification = {
            let mut guard = track.lock().unwrap_or_else(|e| e.into_inner());
            if is_begin || distance <= 0.0 {
                guard.last_distance = if is_end { None } else { Some(distance) };
                None
            } else {
                let previous = guard.last_distance.replace(distance);
                if is_end {
                    guard.last_distance = None;
                }
                previous
                    .filter(|previous| *previous > 0.0)
                    .map(|previous| (distance / previous).ln().clamp(-0.5, 0.5))
            }
        };
        if let Some(magnification) = magnification {
            let (x, y) = client_logical_pos(
                hwnd,
                info.pts_location.x as i32,
                info.pts_location.y as i32,
            );
            send_event(magnification, x, y);
        }
        close_gesture_info_handle(lparam);
        Some(0)
    }

    unsafe fn handle_wheel_message(hwnd: isize, wparam: usize, lparam: isize) -> Option<isize> {
        let key_state = (wparam & 0xFFFF) as u16;
        if key_state & MK_CONTROL_KEYSTATE == 0 {
            return None;
        }
        // Physical Ctrl+wheel is already handled by gpui's own event path.
        // Only intercept synthetic MK_CONTROL (precision touchpad pinch).
        if (get_key_state(VK_CONTROL) as u16 & 0x8000) != 0 {
            return None;
        }
        let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16;
        if delta == 0 {
            return Some(0);
        }
        let magnification = (delta as f64 * 0.001).clamp(-0.5, 0.5);
        let screen_x = (lparam & 0xFFFF) as u16 as i16 as i32;
        let screen_y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
        let (x, y) = client_logical_pos(hwnd, screen_x, screen_y);
        send_event(magnification, x, y);
        Some(0)
    }

    unsafe extern "system" fn subclass_wndproc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        if msg == WM_GESTURE {
            if let Some(result) = handle_gesture_message(hwnd, lparam) {
                return result;
            }
        } else if msg == WM_GESTURENOTIFY {
            configure_zoom_gesture(hwnd);
            return 0;
        } else if msg == WM_MOUSEWHEEL {
            if let Some(result) = handle_wheel_message(hwnd, wparam, lparam) {
                return result;
            }
        }

        let prev_proc = SUBCLASS_STATE
            .get()
            .and_then(|state| state.lock().ok())
            .and_then(|guard| guard.as_ref().map(|s| s.prev_proc))
            .unwrap_or(0);
        if prev_proc != 0 {
            call_window_proc_w(prev_proc, hwnd, msg, wparam, lparam)
        } else {
            def_window_proc_w(hwnd, msg, wparam, lparam)
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod imp {
    use super::PinchMagnifyEvent;

    pub struct PinchPump;

    impl PinchPump {
        pub fn pump(&self) {}
    }

    pub struct PinchGestureMonitor;

    impl PinchGestureMonitor {
        pub fn install(_window: &gpui::Window) -> (Self, smol::channel::Receiver<PinchMagnifyEvent>) {
            let (_tx, rx) = smol::channel::unbounded();
            (Self, rx)
        }

        pub fn pump(&self) -> Option<PinchPump> {
            None
        }
    }
}

pub use imp::{PinchGestureMonitor, PinchPump};

#[cfg(test)]
mod tests {
    use super::TouchPinchState;

    #[test]
    fn two_finger_spread_produces_positive_magnification() {
        let mut state = TouchPinchState::default();
        state.down(1, 100.0, 100.0);
        state.down(2, 200.0, 100.0);
        assert!(state.motion(1, 100.0, 100.0).is_none());
        // Move second finger from 200 to 220: distance 100 -> 120.
        let (mag, cx, cy) = state.motion(2, 220.0, 100.0).unwrap();
        assert!((mag - 1.2_f64.ln()).abs() < 1e-4);
        assert!((cx - 160.0).abs() < 0.01);
        assert!((cy - 100.0).abs() < 0.01);
        // Pinch back to original distance restores cumulative scale.
        let (mag_back, _, _) = state.motion(2, 200.0, 100.0).unwrap();
        assert!((mag + mag_back).abs() < 1e-4);
    }

    #[test]
    fn lifting_one_finger_resets_pinch_baseline() {
        let mut state = TouchPinchState::default();
        state.down(1, 0.0, 0.0);
        state.down(2, 100.0, 0.0);
        let _ = state.motion(2, 150.0, 0.0).unwrap();
        state.up(2);
        // Re-adding a finger starts a fresh baseline, no jump.
        state.down(3, 400.0, 0.0);
        let (mag, _, _) = state.motion(1, 10.0, 0.0).unwrap();
        assert!((mag - (390.0_f64 / 400.0).ln()).abs() < 1e-4);
    }
}
