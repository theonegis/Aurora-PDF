#[cfg(windows)]
mod windows_chrome {
    use std::{cell::Cell, ptr};

    use tauri::{Window, WindowEvent};
    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn},
        UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsZoomed},
    };

    pub fn install(window: &Window) -> tauri::Result<()> {
        // Tauri runs window event handlers on the window thread.
        let handle = window.hwnd()?.0 as isize;
        let scale = Cell::new(window.scale_factor()?);
        let applied_shape = Cell::new(None);

        update_shape(handle as HWND, scale.get(), &applied_shape);
        window.on_window_event(move |event| {
            match event {
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => scale.set(*scale_factor),
                WindowEvent::Resized(_) => {}
                _ => return,
            }
            update_shape(handle as HWND, scale.get(), &applied_shape);
        });
        Ok(())
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Shape {
        Rounded {
            width: i32,
            height: i32,
            diameter: i32,
        },
        Maximized,
    }

    fn update_shape(window: HWND, scale: f64, applied: &Cell<Option<Shape>>) {
        // The handle belongs to the live main window on this thread.
        unsafe {
            if IsIconic(window) != 0 {
                return;
            }

            let shape = if IsZoomed(window) != 0 {
                Shape::Maximized
            } else {
                let mut rect = RECT::default();
                if GetWindowRect(window, &mut rect) == 0 {
                    return;
                }
                Shape::Rounded {
                    width: rect.right - rect.left,
                    height: rect.bottom - rect.top,
                    diameter: (16.0 * scale).round() as i32,
                }
            };
            if applied.get() == Some(shape) {
                return;
            }

            let region = match shape {
                Shape::Maximized => ptr::null_mut(),
                Shape::Rounded {
                    width,
                    height,
                    diameter,
                } => {
                    let region = CreateRoundRectRgn(0, 0, width, height, diameter, diameter);
                    if region.is_null() {
                        return;
                    }
                    region
                }
            };
            // SetWindowRgn sends window position messages. Cache the shape before applying it.
            let previous = applied.replace(Some(shape));
            if SetWindowRgn(window, region, 1) == 0 {
                applied.set(previous);
                if !region.is_null() {
                    DeleteObject(region);
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_chrome {
    use objc2_app_kit::{NSWindow, NSWindowButton, NSWindowStyleMask};
    use tauri::{Window, WindowEvent};

    const TOP_CHROME_HEIGHT: f64 = 44.0;
    const TRAFFIC_LIGHT_X: f64 = 14.0;
    const TRAFFIC_LIGHT_SPACING: f64 = 20.0;

    /// Installs AppKit titlebar synchronization so traffic lights stay aligned with the 44px toolbar.
    pub fn install(window: &Window) -> tauri::Result<()> {
        sync(window);
        let tracked = window.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::Resized(_)
            | WindowEvent::Moved(_)
            | WindowEvent::Focused(_)
            | WindowEvent::ScaleFactorChanged { .. } => {
                let win = tracked.clone();
                let _ = tracked.run_on_main_thread(move || {
                    sync(&win);
                });
            }
            _ => {}
        });
        Ok(())
    }

    /// Resizes the macOS titlebar container and centers traffic light buttons inside TOP_CHROME_HEIGHT.
    pub fn sync(window: &Window) {
        let Ok(ptr) = window.ns_window() else {
            return;
        };
        if ptr.is_null() {
            return;
        }
        unsafe {
            let ns_window = &*(ptr as *const NSWindow);
            if ns_window
                .styleMask()
                .contains(NSWindowStyleMask::FullScreen)
            {
                return;
            }
            let Some(close) = ns_window.standardWindowButton(NSWindowButton::CloseButton) else {
                return;
            };
            let Some(miniaturize) =
                ns_window.standardWindowButton(NSWindowButton::MiniaturizeButton)
            else {
                return;
            };
            let Some(zoom) = ns_window.standardWindowButton(NSWindowButton::ZoomButton) else {
                return;
            };
            let Some(title_bar_view) = close.superview() else {
                return;
            };
            let Some(title_bar_container_view) = title_bar_view.superview() else {
                return;
            };

            let window_frame = ns_window.frame();
            let mut container_rect = title_bar_container_view.frame();
            container_rect.size.height = TOP_CHROME_HEIGHT;
            container_rect.origin.y = window_frame.size.height - TOP_CHROME_HEIGHT;
            title_bar_container_view.setFrame(container_rect);

            let mut bar_rect = title_bar_view.frame();
            bar_rect.origin.y = 0.0;
            bar_rect.size.height = TOP_CHROME_HEIGHT;
            title_bar_view.setFrame(bar_rect);

            let close_rect = close.frame();
            let mini_rect = miniaturize.frame();
            let raw_spacing = mini_rect.origin.x - close_rect.origin.x;
            let space_between = if raw_spacing > 1.0 {
                raw_spacing
            } else {
                TRAFFIC_LIGHT_SPACING
            };

            for (i, button) in [close, miniaturize, zoom].into_iter().enumerate() {
                let mut rect = button.frame();
                rect.origin.x = TRAFFIC_LIGHT_X + (i as f64 * space_between);
                rect.origin.y = (TOP_CHROME_HEIGHT - rect.size.height) / 2.0;
                button.setFrameOrigin(rect.origin);
            }
        }
    }
}

#[cfg(windows)]
pub use windows_chrome::install;

#[cfg(target_os = "macos")]
pub use macos_chrome::{install, sync};
