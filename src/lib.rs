mod annotations;
pub mod app_view;
pub mod assets;
pub mod config;
pub mod document;
pub mod local_llm;
mod gestures;
mod ofd_engine;
pub mod pdf_engine;
pub mod webview_manager;

use app_view::{init_keybindings, AuroraApp, QuitAction};
use assets::AuroraAssets;
use gpui::{
    point, px, size, App, AppContext, Application, Bounds, Focusable, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowKind, WindowOptions,
};
use gpui_component::Root;

/// Launches the native GPUI + Wry AuroraPDF desktop application.
pub fn run() {
    // wry/WebKitGTK 要求在创建任何 WebView 前初始化 GTK（仅限 Linux）。
    #[cfg(target_os = "linux")]
    if let Err(err) = gtk::init() {
        eprintln!("GTK 初始化失败：{err}");
        std::process::exit(1);
    }

    Application::new()
        .with_assets(AuroraAssets)
        .run(|cx: &mut App| {
            // GPUI 不是 GTK 主循环，需手动泵送 GTK 事件，否则 WebKitGTK 无法工作。
            #[cfg(target_os = "linux")]
            cx.spawn(async move |cx| {
                loop {
                    crate::webview_manager::pump_linux_docked_webviews();
                    while gtk::events_pending() {
                        gtk::main_iteration_do(false);
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                }
            })
            .detach();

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
                // X11 的 WM_CLASS 与 Wayland 的 app_id，需与 desktop 文件的
                // StartupWMClass 保持一致，否则任务栏无法正确关联图标。
                app_id: Some("aurora-pdf".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some("AuroraPDF".into()),
                    // Linux/Windows 使用自绘标题栏与窗口按钮；macOS 保留原生交通灯。
                    appears_transparent: !cfg!(target_os = "macos"),
                    traffic_light_position: if cfg!(target_os = "macos") {
                        Some(point(px(14.0), px(19.0)))
                    } else {
                        None
                    },
                }),
                #[cfg(target_os = "linux")]
                window_decorations: Some(WindowDecorations::Client),
                window_background: if cfg!(target_os = "macos") {
                    WindowBackgroundAppearance::Opaque
                } else {
                    WindowBackgroundAppearance::Transparent
                },
                focus: true,
                show: true,
                kind: WindowKind::Normal,
                ..Default::default()
            };

            let main_window = cx
                .open_window(options, |window, cx| {
                    // Linux 上 GPUI 不会自动写 X11 `_NET_WM_NAME`；显式设置窗口
                    // 标题，供 WebKitGTK 子 WebView 定位父窗口。
                    #[cfg(target_os = "linux")]
                    window.set_window_title(crate::webview_manager::MAIN_WINDOW_TITLE);
                    let app_view = cx.new(|cx| AuroraApp::new(window, cx));
                    let weak_app = app_view.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        weak_app
                            .update(cx, |app, cx| app.should_close_window(cx))
                            .unwrap_or(true)
                    });
                    app_view.read(cx).focus_handle(cx).focus(window);
                    cx.new(|cx| Root::new(app_view, window, cx))
                })
                .expect("failed to open AuroraPDF main window");

            cx.on_action(move |_: &QuitAction, cx| {
                let _ = main_window.update(cx, |root, window, cx| {
                    if let Ok(app) = root.view().clone().downcast::<AuroraApp>() {
                        if app.update(cx, |app, cx| app.should_close_window(cx)) {
                            window.remove_window();
                        }
                    }
                });
            });

            #[cfg(target_os = "macos")]
            cx.set_menus(vec![gpui::Menu {
                name: "AuroraPDF".into(),
                items: vec![gpui::MenuItem::action("退出 AuroraPDF", QuitAction)],
            }]);

            cx.activate(true);
        });
}
