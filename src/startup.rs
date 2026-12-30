//! GPUI 0.2.2 maps X11 windows before it builds the root view, even with show=false.
//! Set the server-side background while the renderer is being created. The normal
//! GPUI frame (including its transparent corners) replaces it on presentation.
use crate::{config::ThemePalette, webview_manager::MAIN_WINDOW_TITLE};
use std::{sync::mpsc, thread, time::Duration};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt, EventMask},
        Event,
    },
};

fn canvas_pixel(palette: &ThemePalette) -> u32 {
    // GPUI uses RGBA, X11 TrueColor uses ARGB (or the low 24 bits for RGB).
    u32::from(palette.canvas_bg).rotate_right(8)
}

pub(super) fn open<T>(palette: &ThemePalette, open_window: impl FnOnce() -> T) -> T {
    if std::env::var_os("ZED_HEADLESS").is_some()
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty())
        || std::env::var_os("DISPLAY").is_none()
    {
        return open_window();
    }
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return open_window();
    };
    let root = conn.setup().roots[screen].root;
    let events = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
    if !conn
        .change_window_attributes(root, &events)
        .is_ok_and(|r| r.check().is_ok())
    {
        return open_window();
    }

    let pixel = canvas_pixel(palette);
    thread::scope(|scope| {
        let (done, stop) = mpsc::channel::<()>();
        // Scope the connection to open_window: never clear an already-presented frame.
        let _ = thread::Builder::new()
            .name("pdf-startup".into())
            .spawn_scoped(scope, move || {
                let _ = prepare(&conn, pixel, stop);
            });
        let window = open_window();
        drop(done);
        window
    })
}

fn prepare(conn: &impl Connection, pixel: u32, stop: mpsc::Receiver<()>) -> anyhow::Result<()> {
    let pid_atom = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
    let mut pending = Vec::new();
    loop {
        while let Some(event) = conn.poll_for_event()? {
            match event {
                Event::CreateNotify(e) if !e.override_redirect => pending.push(e.window),
                Event::DestroyNotify(e) => pending.retain(|&id| id != e.window),
                _ => {}
            }
        }
        // GPUI writes the PID and title in separate requests after CreateWindow.
        for &id in &pending {
            let Ok(pid) = conn
                .get_property(false, id, pid_atom, AtomEnum::CARDINAL, 0, 1)?
                .reply()
            else {
                continue;
            };
            if pid.value32().and_then(|mut it| it.next()) != Some(std::process::id()) {
                continue;
            }
            let title = conn
                .get_property(false, id, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 64)?
                .reply()?;
            if title.value != MAIN_WINDOW_TITLE.as_bytes() {
                continue;
            }
            let attrs = ChangeWindowAttributesAux::new().background_pixel(pixel);
            conn.change_window_attributes(id, &attrs)?.check()?;
            // Also cover a fast map that beat the attribute request.
            conn.clear_area(false, id, 0, 0, 0, 0)?.check()?;
            return Ok(());
        }
        if stop.recv_timeout(Duration::from_millis(3)) != Err(mpsc::RecvTimeoutError::Timeout) {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppSettings, ThemeId};

    #[test]
    fn initial_x11_pixels_match_light_and_dark_canvases() {
        let mut settings = AppSettings::default();
        for (theme, expected) in [(ThemeId::Cyan, 0xfff1f4f8), (ThemeId::Black, 0xff0f2027)] {
            settings.theme = theme;
            assert_eq!(
                canvas_pixel(&ThemePalette::from_settings(&settings)),
                expected
            );
        }
    }
}
