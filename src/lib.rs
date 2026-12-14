pub mod app_view;
pub mod assets;
pub mod config;
pub mod document;
pub mod local_llm;
pub mod pdf_engine;
pub mod webview_manager;

use app_view::{init_keybindings, AuroraApp};
use assets::AuroraAssets;
use gpui::{
    point, px, size, App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds,
    WindowKind, WindowOptions,
};
use gpui_component::Root;

/// Launches the native GPUI + Wry AuroraPDF desktop application.
pub fn run() {
    Application::new()
        .with_assets(AuroraAssets)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            init_keybindings(cx);

            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.0), px(580.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("AuroraPDF".into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: if cfg!(target_os = "macos") {
                        Some(point(px(14.0), px(15.0)))
                    } else {
                        None
                    },
                }),
                focus: true,
                show: true,
                kind: WindowKind::Normal,
                ..Default::default()
            };

            cx.open_window(options, |window, cx| {
                let app_view = cx.new(|cx| AuroraApp::new(window, cx));
                cx.new(|cx| Root::new(app_view, window, cx))
            })
            .expect("failed to open AuroraPDF main window");

            cx.activate(true);
        });
}
