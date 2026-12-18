//! Platform pinch-to-zoom (trackpad two-finger magnify) gesture monitoring.

/// A trackpad magnify (pinch-to-zoom) event translated into top-left window coordinates.
#[derive(Debug, Clone, Copy)]
pub struct PinchMagnifyEvent {
    pub magnification: f64,
    pub window_x: f32,
    pub window_y: f32,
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

    pub struct PinchGestureMonitor {
        monitor: Option<Retained<AnyObject>>,
    }

    impl PinchGestureMonitor {
        pub fn install() -> (Self, smol::channel::Receiver<PinchMagnifyEvent>) {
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

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::PinchMagnifyEvent;

    pub struct PinchGestureMonitor;

    impl PinchGestureMonitor {
        pub fn install() -> (Self, smol::channel::Receiver<PinchMagnifyEvent>) {
            let (_tx, rx) = smol::channel::unbounded();
            (Self, rx)
        }
    }
}

pub use imp::PinchGestureMonitor;
