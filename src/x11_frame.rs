//! COSMIC sizes XWayland windows using the previous _GTK_FRAME_EXTENTS.
//! GPUI updates that property when Root renders, after the resize has arrived.
use gpui::{px, App, Decorations, Pixels, Size, Window};

#[derive(Default)]
pub(crate) enum WindowFrame {
    #[default]
    Unknown,
    Floating {
        outer: Size<Pixels>,
        content: Size<Pixels>,
    },
    Maximized {
        restore_content: Size<Pixels>,
    },
}

impl WindowFrame {
    pub(crate) fn sync(&mut self, window: &mut Window, cx: &App) {
        let Decorations::Client { tiling } = window.window_decorations() else {
            return;
        };
        if window.is_fullscreen() {
            return;
        }

        let outer = window.bounds().size;
        if window.is_maximized() {
            if !matches!(self, Self::Floating { .. }) {
                return;
            }
            let screen = window.display(cx).map(|display| display.bounds().size);
            let cosmic = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|names| {
                names
                    .split(':')
                    .any(|name| name.eq_ignore_ascii_case("COSMIC"))
            });
            if let Some(size) = self.maximize(outer, screen, cosmic) {
                window.set_client_inset(px(0.0));
                window.resize(size);
            }
        } else if !tiling.is_tiled() {
            // GPUI reports a minimized maximized window as tiled. Only record
            // actual floating windows, after Root has restored the shadow.
            let content = window.inner_window_bounds().get_bounds().size;
            if self.restore(outer, content) {
                // COSMIC adds the newly restored frame to this content size.
                window.resize(outer);
            }
        }
    }

    fn maximize(
        &mut self,
        size: Size<Pixels>,
        screen: Option<Size<Pixels>>,
        cosmic: bool,
    ) -> Option<Size<Pixels>> {
        let &mut Self::Floating { outer, content } = self else {
            return None;
        };
        // The state change can arrive before the new geometry.
        if size == outer {
            return None;
        }

        // Use the actual floating frame in logical units. A panel or another
        // monitor can make the work area smaller than the X11 screen.
        let corrected = size - (outer - content);
        let overflow = screen.is_some_and(|s| {
            (size.width > s.width && corrected.width == s.width)
                || (size.height > s.height && corrected.height == s.height)
        });
        let fits = screen.is_some_and(|s| size.width == s.width || size.height == s.height);
        if outer == content || (!overflow && (!cosmic || fits)) {
            *self = Self::Unknown;
            return None;
        }
        *self = Self::Maximized {
            restore_content: content,
        };
        Some(corrected)
    }

    fn restore(&mut self, outer: Size<Pixels>, content: Size<Pixels>) -> bool {
        let shrunk =
            matches!(self, Self::Maximized { restore_content } if *restore_content == outer);
        *self = Self::Floating { outer, content };
        shrunk
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn corrects_shadow_once_and_restores_floating_content() {
        let mut frame = WindowFrame::default();
        let outer = size(px(1064.), px(658.));
        let content = size(px(1040.), px(634.));
        let work_area = size(px(1560.), px(952.));
        let oversized = size(px(1584.), px(976.));
        for _ in 0..2 {
            assert!(!frame.restore(outer, content));
            assert_eq!(frame.maximize(outer, Some(work_area), true), None);
            assert_eq!(
                frame.maximize(oversized, Some(work_area), true),
                Some(work_area)
            );
            assert_eq!(frame.maximize(work_area, Some(work_area), true), None);
            assert!(frame.restore(content, content - (outer - content)));
        }
    }

    #[test]
    fn respects_screen_and_work_area_on_other_desktops() {
        let mut frame = WindowFrame::default();
        let screen = size(px(1600.), px(1040.));
        let work_area = size(px(1560.), px(952.));
        let shadow = size(px(24.), px(24.));
        for (reported, cosmic, expected) in [
            (screen, true, None),
            (work_area, false, None),
            (screen + shadow, false, Some(screen)),
            (work_area + shadow, true, Some(work_area)),
        ] {
            frame.restore(size(px(1000.), px(800.)), size(px(976.), px(776.)));
            assert_eq!(frame.maximize(reported, Some(screen), cosmic), expected);
        }
    }
}
