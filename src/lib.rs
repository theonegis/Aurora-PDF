mod annotations;
pub mod app_view;
pub mod assets;
mod caption;
pub mod config;
pub mod document;
pub mod local_llm;
mod gestures;
mod ofd_engine;
pub mod pdf_engine;
pub mod webview_manager;
#[cfg(target_os = "linux")]
mod startup;

use app_view::{init_keybindings, AuroraApp};
#[cfg(target_os = "macos")]
use app_view::QuitAction;
use assets::AuroraAssets;
use gpui::{
    px, size, App, AppContext, Application, Bounds, Focusable, TitlebarOptions,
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

            let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.0), px(580.0))),
                // X11 的 WM_CLASS 与 Wayland 的 app_id，需与 desktop 文件的
                // StartupWMClass 保持一致，否则任务栏无法正确关联图标。
                app_id: Some("aurora-pdf".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some(webview_manager::MAIN_WINDOW_TITLE.into()),
                    appears_transparent: true,
                    traffic_light_position: cfg!(target_os = "macos").then(|| {
                        gpui::point(px(12.0), px((app_view::TOOLBAR_HEIGHT - 14.0) / 2.0))
                    }),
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

            let settings = config::load_settings();
            #[cfg(target_os = "linux")]
            let palette = config::ThemePalette::from_settings(&settings);
            let open = || {
                cx.open_window(options, |window, cx| {
                    // Linux 上 GPUI 不会自动写 X11 `_NET_WM_NAME`；显式设置窗口
                    // 标题，供 WebKitGTK 子 WebView 定位父窗口。
                    #[cfg(target_os = "linux")]
                    window.set_window_title(crate::webview_manager::MAIN_WINDOW_TITLE);
                    let app_view = cx.new(|cx| AuroraApp::with_settings(window, cx, settings));
                    let weak_app = app_view.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        weak_app
                            .update(cx, |app, cx| app.should_close_window(cx))
                            .unwrap_or(true)
                    });
                    app_view.read(cx).focus_handle(cx).focus(window);
                    cx.new(|cx| Root::new(app_view, window, cx))
                })
                .expect("failed to open AuroraPDF main window")
            };
            #[cfg(target_os = "linux")]
            let main_window = startup::open(&palette, open);
            #[cfg(not(target_os = "linux"))]
            let main_window = open();

            // 独立登录窗口不应在阅读器关闭后继续维持应用进程。
            cx.on_window_closed(move |cx| {
                if !cx.windows().contains(&main_window.into()) {
                    cx.quit();
                }
            })
            .detach();

            #[cfg(target_os = "macos")]
            cx.on_action(move |_: &QuitAction, cx| {
                // GPUI 在分发快捷键时暂时取出了当前窗口。等分发结束再访问主窗口。
                cx.defer(move |cx| {
                    if let Err(error) = main_window.update(cx, |root, window, cx| {
                        if let Ok(app) = root.view().clone().downcast::<AuroraApp>() {
                            if app.update(cx, |app, cx| app.should_close_window(cx)) {
                                window.remove_window();
                            } else {
                                window.activate_window();
                            }
                        }
                    }) {
                        eprintln!("退出时无法访问主窗口：{error}");
                    }
                });
            });

            #[cfg(target_os = "macos")]
            install_macos_menus(cx);

            cx.activate(true);
        });
}

#[cfg(target_os = "macos")]
fn install_macos_menus(cx: &mut App) {
    use app_view::{
        CloseDocumentAction, OpenDocumentAction, SaveAnnotationsAction, ToggleCaptureAction,
        ToggleSearchAction,
    };
    use gpui::{Menu, MenuItem};
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSEventModifierFlags as Flags, NSMenuItem};
    use objc2_foundation::{ns_string, NSString};

    let mtm = MainThreadMarker::new().expect("menu setup requires the main thread");
    // 默认键只属于菜单。AppKit 负责应用用户改键，GPUI 不再抢先匹配原组合。
    NSMenuItem::setUsesUserKeyEquivalents(true, mtm);
    cx.set_menus(vec![
        Menu {
            name: "AuroraPDF".into(),
            items: vec![MenuItem::action("退出 AuroraPDF", QuitAction)],
        },
        Menu {
            name: "文件".into(),
            items: vec![
                MenuItem::action("打开…", OpenDocumentAction),
                MenuItem::action("关闭标签页", CloseDocumentAction),
                MenuItem::action("保存批注", SaveAnnotationsAction),
                MenuItem::action("查找", ToggleSearchAction),
                MenuItem::action("切换截图", ToggleCaptureAction),
            ],
        },
        Menu {
            name: "窗口".into(),
            items: vec![],
        },
    ]);

    let app = NSApplication::sharedApplication(mtm);
    let Some(bar) = app.mainMenu() else { return };
    for (index, title, key, modifiers) in [
        (0, "退出 AuroraPDF", "q", Flags::Command),
        (1, "打开…", "o", Flags::Command),
        (1, "关闭标签页", "w", Flags::Command),
        (1, "保存批注", "s", Flags::Command),
        (1, "查找", "f", Flags::Command),
        (1, "切换截图", "a", Flags::Command | Flags::Shift),
    ] {
        if let Some(item) = bar
            .itemAtIndex(index)
            .and_then(|item| item.submenu())
            .and_then(|menu| menu.itemWithTitle(&NSString::from_str(title)))
        {
            item.setKeyEquivalent(&NSString::from_str(key));
            item.setKeyEquivalentModifierMask(modifiers);
        }
    }

    if let Some(menu) = bar
        .itemWithTitle(ns_string!("窗口"))
        .and_then(|item| item.submenu())
    {
        // 交给响应链中的当前窗口，performClose: 会经过窗口的批注检查。
        for (title, action, key, modifiers) in [
            (
                "关闭窗口",
                sel!(performClose:),
                "w",
                Flags::Command | Flags::Shift,
            ),
            ("最小化", sel!(performMiniaturize:), "m", Flags::Command),
            ("缩放", sel!(performZoom:), "", Flags::empty()),
            (
                "切换全屏",
                sel!(toggleFullScreen:),
                "f",
                Flags::Command | Flags::Control,
            ),
        ] {
            let item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(title),
                    Some(action),
                    &NSString::from_str(key),
                )
            };
            item.setKeyEquivalentModifierMask(modifiers);
        }
        app.setWindowsMenu(Some(&menu));
    }
}
