#[path = "annotation_view.rs"]
mod annotation_view;

use annotation_view::{AnnotationMenu, CloseTarget, NoteEditor};
use crate::annotations::{AnnotationAnchor, AnnotationBook};
use crate::assets::decode_data_url_to_render_image;
use crate::config::{
    default_context_commands, format_prompt_template, load_settings, parse_hex_rgb, rgb_u8,
    save_settings, AppSettings, ContextCommand, EpubLayoutMode, LocalEndpointKind, ProviderId,
    ThemePalette, AUTHOR_INFO, AURORA_THEMES, SYSTEM_FONT_VALUE,
};
use crate::document::{
    copy_image_to_clipboard, load_document_from_path, EpubBlock, EpubChapter, EpubTocItem,
    LoadedDocument,
};
use crate::local_llm::{
    spawn_local_llm_stream, spawn_test_connection, LocalChatMessage as ApiChatMessage,
    LocalChatRequest,
};
use crate::gestures::{PinchGestureMonitor, PinchPump};
use crate::pdf_engine::{
    FixedDocumentHandle, NormRect, PdfOutlineNode, PdfTextSelection,
    THUMB_LOGICAL_WIDTH,
};
use crate::webview_manager::{ProviderSessionInfo, WryProviderManager, WryWebViewSlot};
use gpui::{
    actions, canvas, div, img, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb,
    rgba, uniform_list, AnyElement, AnyView,
    App, Bounds, ClipboardItem, Context, CursorStyle, Decorations, DispatchPhase, Entity,
    FocusHandle, Focusable, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    KeyBinding, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Modifiers,
    ParentElement, Pixels, Point, Render, RenderImage, ScrollHandle, ScrollStrategy,
    ScrollWheelEvent, SharedString, Styled, Subscription, TextLayout, UniformListScrollHandle,
    Window, WindowControlArea,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

actions!(
    aurora_app,
    [
        OpenDocumentAction,
        CloseDocumentAction,
        ToggleSearchAction,
        ToggleCaptureAction,
        SaveAnnotationsAction,
        QuitAction,
        EscapeAction
    ]
);

const CONTEXT_NAME: &str = "AuroraApp";
const MIN_PDF_ZOOM: f32 = 0.5;
const MAX_PDF_ZOOM: f32 = 3.0;
pub(crate) const TOOLBAR_HEIGHT: f32 = 40.0;
const MIN_COMPOSER_HEIGHT: f32 = 108.0;
const MAX_COMPOSER_HEIGHT: f32 = 360.0;
const DEFAULT_COMPOSER_HEIGHT: f32 = 150.0;

#[cfg(target_os = "macos")]
fn drag_window() {
    let mtm = objc2::MainThreadMarker::new().expect("AppKit requires the main thread");
    if let Some(event) = objc2_app_kit::NSApplication::sharedApplication(mtm).currentEvent() {
        if let Some(window) = event.window(mtm) {
            window.performWindowDragWithEvent(&event);
        }
    }
}

const FALLBACK_SYSTEM_FONTS: &[&str] = &[
    "PingFang SC",
    "Songti SC",
    "Kaiti SC",
    "Heiti SC",
    "Microsoft YaHei",
    "SimSun",
    "Noto Serif CJK SC",
    "Noto Sans CJK SC",
    "Georgia",
    "SF Pro Text",
    "Segoe UI",
    "Times New Roman",
];

pub fn init_keybindings(cx: &mut App) {
    cx.bind_keys([
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-o", OpenDocumentAction, Some(CONTEXT_NAME)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-w", CloseDocumentAction, Some(CONTEXT_NAME)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-f", ToggleSearchAction, Some(CONTEXT_NAME)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-shift-a", ToggleCaptureAction, Some(CONTEXT_NAME)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-s", SaveAnnotationsAction, Some(CONTEXT_NAME)),
        KeyBinding::new("escape", EscapeAction, Some(CONTEXT_NAME)),
    ]);
}

fn frame_radius(maximized: bool) -> Pixels {
    if maximized {
        px(0.0)
    } else {
        px(12.0)
    }
}

pub fn sync_gpui_component_theme(palette: &ThemePalette, cx: &mut App) {
    let theme = gpui_component::Theme::global_mut(cx);
    theme.mode = if palette.is_dark {
        gpui_component::ThemeMode::Dark
    } else {
        gpui_component::ThemeMode::Light
    };
    let surface_soft = palette.card_bg.blend(palette.soft_accent);
    let surface_muted = palette
        .card_bg
        .blend(palette.with_alpha(palette.accent, 0.06));
    // Keep the backdrop visible through the header only.
    theme.colors.background = gpui::transparent_black();
    theme.colors.foreground = palette.ink.into();
    theme.colors.primary = palette.accent.into();
    theme.colors.primary_active = palette.accent_deep.into();
    theme.colors.primary_foreground = palette.on_accent.into();
    theme.colors.accent = palette.soft_accent.into();
    theme.colors.accent_foreground = palette.ink.into();
    theme.colors.border = palette.line.into();
    theme.colors.input = palette.line.into();
    theme.colors.ring = palette.accent.into();
    theme.colors.caret = palette.accent.into();
    theme.colors.muted = surface_muted.into();
    theme.colors.muted_foreground = palette.muted.into();
    theme.colors.secondary = surface_muted.into();
    theme.colors.secondary_hover = surface_soft.into();
    theme.colors.secondary_active = surface_soft.into();
    theme.colors.secondary_foreground = palette.ink.into();
    theme.colors.popover = palette.card_bg.into();
    theme.colors.popover_foreground = palette.ink.into();
    theme.colors.list = palette.card_bg.into();
    theme.colors.list_even = surface_muted.into();
    theme.colors.list_head = surface_muted.into();
    theme.colors.list_hover = surface_soft.into();
    theme.colors.list_active = surface_soft.into();
    theme.colors.list_active_border = palette.accent.into();
    theme.colors.selection = palette.with_alpha(palette.accent, 0.28).into();
    theme.colors.scrollbar = gpui::transparent_black();
    theme.colors.scrollbar_thumb = palette.with_alpha(palette.accent, 0.32).into();
    theme.colors.scrollbar_thumb_hover = palette.with_alpha(palette.accent, 0.52).into();
    #[cfg(not(target_os = "macos"))]
    {
        theme.colors.window_border = gpui::transparent_black();
    }
}

/// Tooltip that opens above the cursor so model-bar buttons never get clipped
/// by the native WebView stacked directly below the bar (Linux/Windows/macOS).
struct UpwardTooltip {
    text: SharedString,
}

impl UpwardTooltip {
    fn build(text: impl Into<SharedString>, cx: &mut App) -> AnyView {
        let text = text.into();
        cx.new(|_| Self { text }).into()
    }
}

impl Render for UpwardTooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_component::Theme::global(cx);
        div()
            .relative()
            .px(px(6.0))
            .h(px(1.0))
            .child(
                div()
                    .relative()
                    .top(px(-38.0))
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(6.0))
                    .bg(theme.colors.popover)
                    .text_color(theme.colors.popover_foreground)
                    .border_1()
                    .border_color(theme.colors.border)
                    .shadow_md()
                    .font_family(theme.font_family.clone())
                    .text_size(px(13.0))
                    .whitespace_nowrap()
                    .child(self.text.clone()),
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    Ai,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PdfSideTab {
    Pages,
    Outline,
}

#[derive(Debug, Clone)]
struct LocalUiMessage {
    id: String,
    is_user: bool,
    content: String,
    command_label: Option<String>,
    image_data_url: Option<String>,
    image_render: Option<Arc<RenderImage>>,
    tokens_per_sec: Option<f64>,
    streaming: bool,
    stopped: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
struct SelectionContextMenuState {
    x: f32,
    y: f32,
    selected_text: String,
    page_or_chapter_label: String,
}

#[derive(Debug, Clone)]
struct PdfDragSelection {
    page_number: usize,
    start_norm: (f32, f32),
    current_norm: (f32, f32),
    selection: Option<PdfTextSelection>,
}

#[derive(Debug, Clone)]
struct CropDragState {
    page_number: usize,
    start_norm: (f32, f32),
    current_norm: (f32, f32),
}

impl CropDragState {
    fn norm_rect(&self) -> NormRect {
        let x = self.start_norm.0.min(self.current_norm.0).clamp(0.0, 1.0);
        let y = self.start_norm.1.min(self.current_norm.1).clamp(0.0, 1.0);
        let w = (self.start_norm.0 - self.current_norm.0).abs().min(1.0 - x);
        let h = (self.start_norm.1 - self.current_norm.1).abs().min(1.0 - y);
        NormRect { x, y, w, h }
    }
}

#[derive(Debug, Clone)]
struct CapturedCrop {
    page_number: usize,
    data_url: String,
}

#[derive(Debug, Clone)]
struct EpubTextSelection {
    automatic: bool,
    chapter_idx: usize,
    block_idx: usize,
    start: usize,
    end: usize,
    text: String,
}

enum OpenDocState {
    Fixed {
        id: String,
        file_name: String,
        annotations: AnnotationBook,
        title: String,
        handle: FixedDocumentHandle,
        current_page: usize,
        zoom: f32,
        search_hits: Vec<usize>,
    },
    Epub {
        id: String,
        file_name: String,
        annotations: AnnotationBook,
        title: String,
        author: String,
        chapters: Vec<EpubChapter>,
        toc: Vec<EpubTocItem>,
        current_chapter: usize,
    },
}

impl OpenDocState {
    fn id(&self) -> &str {
        match self {
            OpenDocState::Fixed { id, .. } | OpenDocState::Epub { id, .. } => id,
        }
    }

    fn kind_badge(&self) -> &'static str {
        match self {
            OpenDocState::Fixed { handle, .. } if handle.is_ofd() => "OFD",
            OpenDocState::Fixed { .. } => "PDF",
            OpenDocState::Epub { .. } => "EPUB",
        }
    }

    fn file_name(&self) -> &str {
        match self {
            OpenDocState::Fixed { file_name, .. } | OpenDocState::Epub { file_name, .. } => file_name,
        }
    }

    fn title(&self) -> &str {
        match self {
            OpenDocState::Fixed { title, .. } | OpenDocState::Epub { title, .. } => title,
        }
    }

    fn is_fixed(&self) -> bool {
        matches!(self, OpenDocState::Fixed { .. })
    }

    fn is_ofd(&self) -> bool {
        matches!(self, Self::Fixed { handle, .. } if handle.is_ofd())
    }

    fn default_capture_mode(&self) -> bool {
        match self {
            OpenDocState::Fixed { handle, .. } => !handle.is_ofd() && handle.is_image_only_pdf(),
            OpenDocState::Epub { .. } => false,
        }
    }

    fn annotations(&self) -> &AnnotationBook {
        match self {
            Self::Fixed { annotations, .. } | Self::Epub { annotations, .. } => annotations,
        }
    }

    fn annotations_mut(&mut self) -> &mut AnnotationBook {
        match self {
            Self::Fixed { annotations, .. } | Self::Epub { annotations, .. } => annotations,
        }
    }
}

pub struct AuroraApp {
    focus_handle: FocusHandle,
    settings: AppSettings,
    palette: ThemePalette,
    docs: Vec<OpenDocState>,
    active_doc_id: String,
    sidebar_open: bool,
    pdf_side_tab: PdfSideTab,
    capture_mode: bool,
    search_open: bool,
    search_query: String,
    split_ratio: f32,
    settings_tab: Option<SettingsTab>,
    llm_panel_open: bool,
    annotation_list_open: bool,
    annotation_menu: Option<(AnnotationMenu, Pixels)>,
    note_editor: Option<NoteEditor>,
    annotation_close: Option<CloseTarget>,
    annotation_message: Option<String>,
    note_input: Entity<InputState>,

    // Drag states
    header_press_start: Option<Point<Pixels>>,
    dragging_split: bool,
    split_container_bounds: Bounds<Pixels>,
    dragging_composer: bool,
    composer_drag_start_y: f32,
    composer_drag_start_h: f32,
    composer_height: f32,

    // PDF interaction state
    page_bounds_map: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    pdf_stage_bounds: Rc<RefCell<Bounds<Pixels>>>,
    pdf_bottom_bar_visible: bool,
    pdf_drag_selecting: bool,
    pdf_selection: Option<PdfDragSelection>,
    crop_dragging: bool,
    crop_drag: Option<CropDragState>,
    captured_crop: Option<CapturedCrop>,
    pdf_scroll_handle: ScrollHandle,
    pdf_thumbs_scroll_handle: ScrollHandle,

    // EPUB interaction state
    epub_stage_bounds: Rc<RefCell<Bounds<Pixels>>>,
    epub_block_layouts: Rc<RefCell<HashMap<(usize, usize), (TextLayout, String)>>>,
    epub_drag_selecting: bool,
    epub_anchor_byte: Option<usize>,
    epub_selection: Option<EpubTextSelection>,
    epub_scroll_handle: ScrollHandle,

    // Context menu & AI workspace
    context_menu: Option<SelectionContextMenuState>,
    wry_manager: Rc<RefCell<WryProviderManager>>,
    local_messages: Vec<LocalUiMessage>,
    local_generation: Option<gpui::Task<()>>,
    local_chat_scroll_handle: ScrollHandle,
    copied_msg_id: Option<String>,
    cloud_notice: String,
    status_error: Option<String>,
    loading_doc: bool,

    // Settings UI state
    system_fonts: Vec<String>,
    sessions: Vec<ProviderSessionInfo>,
    detected_models: Vec<String>,
    loading_models: bool,
    ping_result: String,
    ui_font_dropdown_open: bool,
    epub_font_dropdown_open: bool,
    local_model_dropdown_open: bool,
    ui_font_scroll_handle: UniformListScrollHandle,
    epub_font_scroll_handle: UniformListScrollHandle,
    local_model_scroll_handle: ScrollHandle,
    command_list_scroll_handle: ScrollHandle,

    // Input entities
    search_input: Entity<InputState>,
    composer_input: Entity<InputState>,
    custom_hex_input: Entity<InputState>,
    local_base_url_input: Entity<InputState>,
    local_model_input: Entity<InputState>,
    new_cmd_label_input: Entity<InputState>,
    new_cmd_template_input: Entity<InputState>,
    cmd_template_inputs: HashMap<String, Entity<InputState>>,

    _subscriptions: Vec<Subscription>,
    _pinch_monitor: PinchGestureMonitor,
    _pinch_task: gpui::Task<()>,
    _pinch_pump_task: gpui::Task<()>,
    _auth_poll_task: gpui::Task<()>,
}

impl Focusable for AuroraApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AuroraApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_settings(window, cx, load_settings())
    }

    pub(crate) fn with_settings(
        window: &mut Window,
        cx: &mut Context<Self>,
        settings: AppSettings,
    ) -> Self {
        let palette = ThemePalette::from_settings(&settings);
        sync_gpui_component_theme(&palette, cx);

        let mut fonts = cx.text_system().all_font_names();
        if fonts.is_empty() {
            fonts = FALLBACK_SYSTEM_FONTS.iter().map(|s| (*s).to_string()).collect();
        }
        fonts.sort();
        fonts.dedup();

        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索 PDF 关键词…"));
        let note_input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .rows(5)
                .placeholder("写下你的批注…")
        });
        let composer_input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .placeholder("输入问题…")
        });
        let custom_hex_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("#348e9b");
            st.set_value(settings.custom_accent_hex.clone(), window, cx);
            st
        });
        let local_base_url_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("http://127.0.0.1:11434");
            st.set_value(settings.local_base_url.clone(), window, cx);
            st
        });
        let local_model_input = cx.new(|cx| {
            let mut st =
                InputState::new(window, cx).placeholder("或手动输入模型名称（如 qwen2.5-vl:7b）");
            st.set_value(settings.local_model.clone(), window, cx);
            st
        });
        let new_cmd_label_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("新增菜单名称（如：生成复习卡片）"));
        let new_cmd_template_input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .placeholder("指令模板（支持 {{selection}} / {{book_title}} / {{page}}）")
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(&composer_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let q = state.read(cx).value().to_string();
                    this.update_search_query(q, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &custom_hex_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    this.settings.custom_accent_hex = val.clone();
                    if parse_hex_rgb(&val).is_some() {
                        this.settings.use_custom_accent = true;
                        this.apply_settings_change(cx);
                    }
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &local_base_url_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.settings.local_base_url = state.read(cx).value().to_string();
                    save_settings(&this.settings);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &local_model_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.settings.local_model = state.read(cx).value().to_string();
                    save_settings(&this.settings);
                }
            },
        ));

        let wry_manager = Rc::new(RefCell::new(WryProviderManager::default()));
        let weak_app = cx.entity().downgrade();
        wry_manager.borrow_mut().set_on_auth_changed(Arc::new(move |cx| {
            let _ = weak_app.update(cx, |app, cx| {
                app.sessions = app.wry_manager.borrow().get_sessions();
                cx.notify();
            });
        }));
        let sessions = wry_manager.borrow().get_sessions();
        let wry_manager_poll = wry_manager.clone();
        let auth_poll_task = cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(700))
                    .await;
                let updated = cx.update(|cx| {
                    WryProviderManager::poll_auth_updates(&wry_manager_poll, cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        });

        let (pinch_monitor, pinch_rx) = PinchGestureMonitor::install(window);
        let pinch_pump: Option<PinchPump> = pinch_monitor.pump();
        let pinch_pump_task = cx.spawn(async move |_, cx| {
            let Some(pump) = pinch_pump else {
                return;
            };
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
                pump.pump();
            }
        });
        let pinch_task = cx.spawn(async move |this, cx| {
            while let Ok(first) = pinch_rx.recv().await {
                let mut total_mag = first.magnification;
                let mut last_x = first.window_x;
                let mut last_y = first.window_y;
                while let Ok(next) = pinch_rx.try_recv() {
                    total_mag += next.magnification;
                    last_x = next.window_x;
                    last_y = next.window_y;
                }
                let updated = this.update(cx, |app, cx| {
                    app.handle_pdf_pinch_magnify(total_mag, Point::new(px(last_x), px(last_y)), cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        });

        let mut app = Self {
            focus_handle: cx.focus_handle(),
            settings,
            palette,
            docs: Vec::new(),
            active_doc_id: String::new(),
            sidebar_open: true,
            pdf_side_tab: PdfSideTab::Pages,
            capture_mode: false,
            search_open: false,
            search_query: String::new(),
            split_ratio: 0.56,
            settings_tab: None,
            llm_panel_open: false,
            annotation_list_open: false,
            annotation_menu: None,
            note_editor: None,
            annotation_close: None,
            annotation_message: None,
            note_input,
            header_press_start: None,
            dragging_split: false,
            split_container_bounds: Bounds::default(),
            dragging_composer: false,
            composer_drag_start_y: 0.0,
            composer_drag_start_h: DEFAULT_COMPOSER_HEIGHT,
            composer_height: DEFAULT_COMPOSER_HEIGHT,
            page_bounds_map: Rc::new(RefCell::new(HashMap::new())),
            pdf_stage_bounds: Rc::new(RefCell::new(Bounds::default())),
            pdf_bottom_bar_visible: false,
            pdf_drag_selecting: false,
            pdf_selection: None,
            crop_dragging: false,
            crop_drag: None,
            captured_crop: None,
            pdf_scroll_handle: ScrollHandle::new(),
            pdf_thumbs_scroll_handle: ScrollHandle::new(),
            epub_stage_bounds: Rc::new(RefCell::new(Bounds::default())),
            epub_block_layouts: Rc::new(RefCell::new(HashMap::new())),
            epub_drag_selecting: false,
            epub_anchor_byte: None,
            epub_selection: None,
            epub_scroll_handle: ScrollHandle::new(),
            context_menu: None,
            wry_manager,
            local_messages: Vec::new(),
            local_generation: None,
            local_chat_scroll_handle: ScrollHandle::new(),
            copied_msg_id: None,
            cloud_notice: String::new(),
            status_error: None,
            loading_doc: false,
            system_fonts: fonts,
            sessions,
            detected_models: Vec::new(),
            loading_models: false,
            ping_result: String::new(),
            ui_font_dropdown_open: false,
            epub_font_dropdown_open: false,
            local_model_dropdown_open: false,
            ui_font_scroll_handle: UniformListScrollHandle::new(),
            epub_font_scroll_handle: UniformListScrollHandle::new(),
            local_model_scroll_handle: ScrollHandle::new(),
            command_list_scroll_handle: ScrollHandle::new(),
            search_input,
            composer_input,
            custom_hex_input,
            local_base_url_input,
            local_model_input,
            new_cmd_label_input,
            new_cmd_template_input,
            cmd_template_inputs: HashMap::new(),
            _subscriptions: subscriptions,
            _pinch_monitor: pinch_monitor,
            _pinch_task: pinch_task,
            _pinch_pump_task: pinch_pump_task,
            _auth_poll_task: auth_poll_task,
        };
        app.sync_command_template_inputs(window, cx);
        app
    }

    fn apply_settings_change(&mut self, cx: &mut Context<Self>) {
        self.palette = ThemePalette::from_settings(&self.settings);
        sync_gpui_component_theme(&self.palette, cx);
        save_settings(&self.settings);
        cx.notify();
    }

    fn sync_command_template_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut next_map = HashMap::new();
        for cmd in &self.settings.context_commands {
            let cmd_id = cmd.id.clone();
            if let Some(existing) = self.cmd_template_inputs.get(&cmd_id) {
                let cur_val = existing.read(cx).value().to_string();
                if cur_val != cmd.template {
                    existing.update(cx, |s, cx| s.set_value(cmd.template.clone(), window, cx));
                }
                next_map.insert(cmd_id, existing.clone());
            } else {
                let template = cmd.template.clone();
                let entity = cx.new(|cx| {
                    let mut st = InputState::new(window, cx).multi_line(true);
                    st.set_value(template, window, cx);
                    st
                });
                let id_for_sub = cmd_id.clone();
                let sub = cx.subscribe_in(
                    &entity,
                    window,
                    move |this, state, event: &InputEvent, _, cx| {
                        if matches!(event, InputEvent::Change) {
                            let updated = state.read(cx).value().to_string();
                            if let Some(item) = this
                                .settings
                                .context_commands
                                .iter_mut()
                                .find(|c| c.id == id_for_sub)
                            {
                                item.template = updated;
                                save_settings(&this.settings);
                            }
                        }
                    },
                );
                self._subscriptions.push(sub);
                next_map.insert(cmd_id, entity);
            }
        }
        self.cmd_template_inputs = next_map;
    }

    fn active_doc(&self) -> Option<&OpenDocState> {
        self.docs
            .iter()
            .find(|d| d.id() == self.active_doc_id)
            .or_else(|| self.docs.first())
    }

    fn active_doc_mut(&mut self) -> Option<&mut OpenDocState> {
        let target_id = if self.docs.iter().any(|d| d.id() == self.active_doc_id) {
            self.active_doc_id.clone()
        } else {
            self.docs.first()?.id().to_string()
        };
        self.docs.iter_mut().find(|d| d.id() == target_id)
    }

    fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.annotation_overlay_open() {
            return;
        }
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("PDF、OFD 和 EPUB 文档", &["pdf", "ofd", "epub"])
            .set_parent(window);

        cx.spawn(async move |this, cx| {
            let Some(file) = dialog.pick_file().await else {
                return;
            };
            let path = file.path().to_path_buf();
            let _ = this.update(cx, |this, cx| {
                this.loading_doc = true;
                this.status_error = None;
                cx.notify();
            });

            let load_result: Result<OpenDocState, String> = cx
                .background_executor()
                .spawn(async move {
                    let loaded = load_document_from_path(&path)?;
                    match loaded {
                        LoadedDocument::Fixed {
                            format,
                            file_name,
                            fingerprint,
                            title,
                            bytes,
                            ..
                        } => {
                            let handle = FixedDocumentHandle::open(format, bytes)?;
                            Ok(OpenDocState::Fixed {
                                annotations: AnnotationBook::open(&fingerprint),
                                id: fingerprint,
                                file_name,
                                title,
                                handle,
                                current_page: 1,
                                zoom: 1.15,
                                search_hits: Vec::new(),
                            })
                        }
                        LoadedDocument::Epub {
                            file_name,
                            fingerprint,
                            title,
                            author,
                            chapters,
                            toc,
                            ..
                        } => Ok(OpenDocState::Epub {
                            annotations: AnnotationBook::open(&fingerprint),
                            id: fingerprint,
                            file_name,
                            title,
                            author,
                            chapters,
                            toc,
                            current_chapter: 0,
                        }),
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.loading_doc = false;
                match load_result {
                    Ok(doc) => {
                        let id = doc.id().to_string();
                        if !this.docs.iter().any(|open| open.id() == id) {
                            this.docs.push(doc);
                        }
                        if this.annotation_overlay_open() {
                            cx.notify();
                            return;
                        }
                        this.active_doc_id = id;
                        this.annotation_message = None;
                        this.capture_mode = this
                            .active_doc()
                            .map(OpenDocState::default_capture_mode)
                            .unwrap_or(false);
                        this.pdf_bottom_bar_visible = false;
                        this.pdf_selection = None;
                        this.crop_drag = None;
                        this.captured_crop = None;
                        this.epub_selection = None;
                        this.context_menu = None;
                        this.pdf_scroll_handle.set_offset(Point::default());
                        this.epub_scroll_handle.set_offset(Point::default());
                        let q = this.search_query.clone();
                        if !q.is_empty() {
                            this.update_search_query(q, cx);
                        }
                    }
                    Err(err) => {
                        this.status_error = Some(format!("打开文件失败：{err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close_doc_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        self.docs.retain(|d| d.id() != id);
        if self.active_doc_id == id {
            self.active_doc_id = self
                .docs
                .last()
                .map(|d| d.id().to_string())
                .unwrap_or_default();
        }
        if self.docs.is_empty() {
            self.search_open = false;
        }
        self.capture_mode = self
            .active_doc()
            .map(OpenDocState::default_capture_mode)
            .unwrap_or(false);
        self.pdf_bottom_bar_visible = false;
        self.pdf_selection = None;
        self.crop_drag = None;
        self.captured_crop = None;
        self.epub_selection = None;
        self.context_menu = None;
        self.annotation_menu = None;
        self.annotation_message = None;
        cx.notify();
    }

    fn update_search_query(&mut self, q: String, cx: &mut Context<Self>) {
        self.search_query = q.clone();
        if let Some(OpenDocState::Fixed {
            handle,
            search_hits,
            ..
        }) = self.active_doc_mut()
        {
            *search_hits = handle.search_pages(&q);
        }
        cx.notify();
    }

    fn jump_to_pdf_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(OpenDocState::Fixed {
            handle,
            current_page,
            ..
        }) = self.active_doc_mut()
        {
            let clamped = page.clamp(1, handle.num_pages.max(1));
            *current_page = clamped;
            self.pdf_scroll_handle.scroll_to_top_of_item(clamped - 1);
            self.pdf_thumbs_scroll_handle.scroll_to_item(clamped - 1);
            cx.notify();
        }
    }

    fn jump_to_epub_chapter(&mut self, chapter_idx: usize, cx: &mut Context<Self>) {
        if let Some(OpenDocState::Epub {
            chapters,
            current_chapter,
            ..
        }) = self.active_doc_mut()
        {
            if chapters.is_empty() {
                return;
            }
            let clamped = chapter_idx.min(chapters.len() - 1);
            *current_chapter = clamped;
            self.epub_scroll_handle.scroll_to_top_of_item(clamped);
            cx.notify();
        }
    }

    fn select_provider(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        // 防御：被隐藏的云端模型不可选中。
        if !self.settings.is_provider_enabled(provider) {
            return;
        }
        self.settings.active_provider = provider;
        if !provider.is_cloud() {
            self.wry_manager.borrow_mut().hide_all();
        }
        self.apply_settings_change(cx);
    }

    fn right_panel_open(&self) -> bool {
        self.llm_panel_open || self.annotation_list_open
    }

    pub(super) fn set_ai_panel_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let mut changed = false;
        if !hidden && self.annotation_list_open {
            self.annotation_list_open = false;
            changed = true;
        }
        if hidden {
            self.dragging_composer = false;
            self.wry_manager.borrow_mut().hide_all();
            if !self.annotation_list_open {
                self.dragging_split = false;
            }
        }
        let open = !hidden;
        if self.llm_panel_open != open {
            self.llm_panel_open = open;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn toggle_llm_panel(&mut self, cx: &mut Context<Self>) {
        if self.llm_panel_open && !self.annotation_list_open {
            self.set_ai_panel_hidden(true, cx);
        } else {
            self.annotation_list_open = false;
            self.set_ai_panel_hidden(false, cx);
        }
    }

    fn toggle_annotations_panel(&mut self, cx: &mut Context<Self>) {
        if self.annotation_list_open {
            self.annotation_list_open = false;
            self.dragging_split = false;
            cx.notify();
        } else {
            self.annotation_list_open = true;
            self.annotation_menu = None;
            self.context_menu = None;
            self.set_ai_panel_hidden(true, cx);
            cx.notify();
        }
    }

    fn zoom_in_active_doc(&mut self, cx: &mut Context<Self>) {
        match self.active_doc_mut() {
            Some(OpenDocState::Fixed { zoom, .. }) => {
                *zoom = (*zoom + 0.15).min(MAX_PDF_ZOOM);
                cx.notify();
            }
            Some(OpenDocState::Epub { .. }) => {
                self.settings.epub_font_size = (self.settings.epub_font_size + 1.0).min(24.0);
                self.apply_settings_change(cx);
            }
            None => {}
        }
    }

    fn zoom_out_active_doc(&mut self, cx: &mut Context<Self>) {
        match self.active_doc_mut() {
            Some(OpenDocState::Fixed { zoom, .. }) => {
                *zoom = (*zoom - 0.15).max(MIN_PDF_ZOOM);
                cx.notify();
            }
            Some(OpenDocState::Epub { .. }) => {
                self.settings.epub_font_size = (self.settings.epub_font_size - 1.0).max(13.0);
                self.apply_settings_change(cx);
            }
            None => {}
        }
    }

    fn handle_pdf_pinch_magnify(
        &mut self,
        magnification: f64,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.settings_tab.is_some() {
            return;
        }
        let stage_bounds = *self.pdf_stage_bounds.borrow();
        if !is_in_pdf_panel(pos, stage_bounds) {
            return;
        }
        if let Some(OpenDocState::Fixed { zoom, .. }) = self.active_doc_mut() {
            let next_zoom = apply_pdf_pinch_zoom(*zoom, magnification);
            if (next_zoom - *zoom).abs() >= 0.001 {
                *zoom = next_zoom;
                cx.notify();
            }
        }
    }

    /// Handles Ctrl/Cmd+wheel zoom in the capture phase so GPUI's built-in
    /// scroll listener never scrolls at the same time.
    fn handle_zoom_wheel(&mut self, ev: &ScrollWheelEvent, cx: &mut Context<Self>) -> bool {
        if !is_zoom_wheel_modifier(ev.modifiers)
            || self.settings_tab.is_some()
            || self.annotation_overlay_open()
        {
            return false;
        }
        if matches!(self.active_doc(), Some(OpenDocState::Fixed { .. })) {
            let bounds = *self.pdf_stage_bounds.borrow();
            if !is_in_pdf_panel(ev.position, bounds) {
                return false;
            }
            let delta = ev.delta.pixel_delta(px(20.0));
            let dy = f32::from(delta.y);
            if let Some(OpenDocState::Fixed { zoom, .. }) = self.active_doc_mut() {
                let next = apply_pdf_wheel_zoom(*zoom, dy);
                if (next - *zoom).abs() >= 0.0005 {
                    *zoom = next;
                    cx.notify();
                }
            }
            return true;
        }
        if matches!(self.active_doc(), Some(OpenDocState::Epub { .. })) {
            let bounds = *self.epub_stage_bounds.borrow();
            let sidebar_w = if self.sidebar_open { 184.0 } else { 0.0 };
            if !is_in_expanded_panel(ev.position, bounds, sidebar_w, 0.0) {
                return false;
            }
            let delta = ev.delta.pixel_delta(px(20.0));
            let dy = f32::from(delta.y);
            let next = (self.settings.epub_font_size + dy * 0.05)
                .round()
                .clamp(12.0, 28.0);
            if (next - self.settings.epub_font_size).abs() >= 0.5 {
                self.settings.epub_font_size = next;
                self.apply_settings_change(cx);
            }
            return true;
        }
        false
    }

    fn fit_pdf_to_panel(&mut self, cx: &mut Context<Self>) {
        let stage_bounds = *self.pdf_stage_bounds.borrow();
        let stage_w = f32::from(stage_bounds.size.width);
        let stage_h = f32::from(stage_bounds.size.height);
        if let Some(OpenDocState::Fixed {
            handle,
            current_page,
            zoom,
            ..
        }) = self.active_doc_mut()
        {
            let page_size = handle.page_size(*current_page);
            if let Some(fit) =
                compute_fit_zoom(stage_w, stage_h, page_size.width, page_size.height)
            {
                *zoom = fit;
                let target = (*current_page).saturating_sub(1);
                self.pdf_scroll_handle.scroll_to_top_of_item(target);
                cx.notify();
            }
        }
    }

    fn update_pdf_bottom_hover(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let is_fixed = self.active_doc().is_some_and(OpenDocState::is_fixed);
        let next_visible = if !is_fixed
            || self.annotation_overlay_open()
            || self.settings_tab.is_some()
            || self.pdf_drag_selecting
            || self.crop_dragging
            || self.dragging_split
            || self.dragging_composer
        {
            false
        } else {
            let bounds = *self.pdf_stage_bounds.borrow();
            is_in_pdf_bottom_hover_zone(pos, bounds)
        };
        if next_visible != self.pdf_bottom_bar_visible {
            self.pdf_bottom_bar_visible = next_visible;
            cx.notify();
        }
    }

    fn open_settings(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.wry_manager.borrow_mut().hide_all();
        self.settings_tab = Some(tab);
        self.sessions = self.wry_manager.borrow().get_sessions();
        self.sync_command_template_inputs(window, cx);
        if tab == SettingsTab::Ai {
            let mgr = self.wry_manager.clone();
            WryProviderManager::refresh_live_auth_states(&mgr, cx);
            self.refresh_local_models(cx);
        }
        cx.notify();
    }

    fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_tab = None;
        self.ui_font_dropdown_open = false;
        self.epub_font_dropdown_open = false;
        self.local_model_dropdown_open = false;
        cx.notify();
    }

    fn set_cloud_notice(&mut self, notice: String, cx: &mut Context<Self>) {
        self.cloud_notice = notice.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2600))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.cloud_notice == notice {
                    this.cloud_notice.clear();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn dispatch_prompt_to_active_ai(
        &mut self,
        prompt_text: String,
        command_label: Option<String>,
        image_data_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.set_ai_panel_hidden(false, cx);
        let provider = self.settings.active_provider;
        if provider == ProviderId::Local {
            self.send_to_local_model(prompt_text, command_label, image_data_url, cx);
            return;
        }

        let res = self
            .wry_manager
            .borrow()
            .send_prompt(provider, &prompt_text, image_data_url.as_deref());
        match res {
            Ok(()) => {
                self.set_cloud_notice(format!("✓ 已发送至 {}", provider.label()), cx);
            }
            Err(err) => {
                cx.write_to_clipboard(ClipboardItem::new_string(prompt_text));
                let short: String = err.chars().take(26).collect();
                self.set_cloud_notice(format!("提示词已复制到剪贴板 ({short})"), cx);
            }
        }
    }

    fn send_to_local_model(
        &mut self,
        prompt_text: String,
        command_label: Option<String>,
        image_data_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.stop_local_generation(cx);
        let ts = now_millis();
        let user_msg_id = format!("u-{ts}");
        let ai_msg_id = format!("a-{ts}");
        let preview_render = image_data_url
            .as_deref()
            .and_then(decode_data_url_to_render_image);

        let history_for_api: Vec<ApiChatMessage> = self
            .local_messages
            .iter()
            .rev()
            .filter(|m| !m.content.is_empty() || m.image_data_url.is_some())
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|m| ApiChatMessage {
                role: if m.is_user {
                    "user".into()
                } else {
                    "assistant".into()
                },
                content: m.content.clone(),
                image_base64: m.image_data_url.clone(),
            })
            .chain(std::iter::once(ApiChatMessage {
                role: "user".into(),
                content: prompt_text.clone(),
                image_base64: image_data_url.clone(),
            }))
            .collect();

        self.local_messages.push(LocalUiMessage {
            id: user_msg_id,
            is_user: true,
            content: prompt_text,
            command_label,
            image_data_url,
            image_render: preview_render,
            tokens_per_sec: None,
            stopped: false,
            streaming: false,
            error: None,
        });
        self.local_messages.push(LocalUiMessage {
            id: ai_msg_id.clone(),
            is_user: false,
            content: String::new(),
            command_label: None,
            image_data_url: None,
            image_render: None,
            tokens_per_sec: None,
            stopped: false,
            streaming: true,
            error: None,
        });
        self.local_chat_scroll_handle.scroll_to_bottom();
        cx.notify();

        let request = LocalChatRequest {
            request_id: ai_msg_id.clone(),
            kind: self.settings.local_kind.as_str().to_string(),
            base_url: self.settings.local_base_url.clone(),
            model: self.settings.local_model.clone(),
            messages: history_for_api,
            system_prompt: Some(self.settings.local_system_prompt.clone()),
        };

        let rx = spawn_local_llm_stream(request);
        self.local_generation = Some(cx.spawn(async move |this, cx| {
            loop {
                let chunk = rx.recv().await.ok();
                let finished = chunk.as_ref().map_or(true, |chunk| chunk.done);
                if this.update(cx, |this, cx| {
                    let Some(msg) = this.local_messages.last_mut() else { return };
                    if msg.id != ai_msg_id || !msg.streaming {
                        return;
                    }
                    if let Some(chunk) = chunk {
                        msg.content.push_str(&chunk.delta);
                        msg.error = chunk.error;
                        msg.tokens_per_sec = chunk.tokens_per_sec.or(msg.tokens_per_sec);
                    } else {
                        msg.error = Some("模型连接已断开".into());
                    }
                    if finished {
                        msg.streaming = false;
                        this.local_generation = None;
                    }
                    this.local_chat_scroll_handle.scroll_to_bottom();
                    cx.notify();
                }).is_err() || finished {
                    break;
                }
            }
        }));
    }

    fn stop_local_generation(&mut self, cx: &mut Context<Self>) {
        // Cancelling the reader drops its channel and terminates the HTTP stream.
        if self.local_generation.take().is_some() {
            if let Some(msg) = self.local_messages.last_mut() {
                msg.streaming = false;
                msg.stopped = true;
            }
            cx.notify();
        }
    }

    fn submit_local_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.local_generation.is_some() {
            return;
        }
        let text = self.composer_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.composer_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.send_to_local_model(text, None, None, cx);
    }

    fn run_context_command(&mut self, cmd: &ContextCommand, cx: &mut Context<Self>) {
        let Some(menu) = self.context_menu.take() else {
            return;
        };
        let book_title = self
            .active_doc()
            .map(|d| d.title().to_string())
            .unwrap_or_else(|| "当前文档".into());
        let formatted = format_prompt_template(
            &cmd.template,
            &menu.selected_text,
            &book_title,
            &menu.page_or_chapter_label,
        );
        let label = format!("{} {}", cmd.icon, cmd.label);
        self.dispatch_prompt_to_active_ai(formatted, Some(label), None, cx);
    }

    fn send_area_capture(
        &mut self,
        data_url: String,
        custom_prompt: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let title = self
            .active_doc()
            .map(|d| d.title().to_string())
            .unwrap_or_else(|| "文档".into());
        let prompt = custom_prompt.unwrap_or_else(|| {
            format!("请结合《{title}》当前页上下文，帮我详细解释这张截图中的内容、图表或公式含义。")
        });
        self.captured_crop = None;
        self.crop_drag = None;
        self.dispatch_prompt_to_active_ai(prompt, Some("⛶ 区域截图提问".into()), Some(data_url), cx);
    }

    fn copy_area_capture(&mut self, data_url: String, cx: &mut Context<Self>) {
        self.captured_crop = None;
        self.crop_drag = None;
        match copy_image_to_clipboard(data_url) {
            Ok(()) => self.set_cloud_notice("✓ 选区截图已复制到系统剪贴板".into(), cx),
            Err(err) => {
                self.status_error = Some(format!("复制截图失败：{err}"));
                cx.notify();
            }
        }
    }

    fn refresh_local_models(&mut self, cx: &mut Context<Self>) {
        self.loading_models = true;
        let kind = self.settings.local_kind.as_str().to_string();
        let base_url = self.settings.local_base_url.clone();
        cx.notify();

        let rx = spawn_test_connection(kind, base_url);
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.loading_models = false;
                    if let Ok(status) = res {
                        if status.ok {
                            this.detected_models = status.models.clone();
                            if !status.models.is_empty()
                                && !status.models.contains(&this.settings.local_model)
                            {
                                this.settings.local_model = status.models[0].clone();
                                save_settings(&this.settings);
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn test_local_connection_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ping_result = "连接测试中…".into();
        let kind = self.settings.local_kind.as_str().to_string();
        let base_url = self.settings.local_base_url.clone();
        cx.notify();

        let rx = spawn_test_connection(kind, base_url);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update_in(cx, |this, window, cx| {
                    match res {
                        Ok(status) => {
                            if status.ok {
                                this.detected_models = status.models.clone();
                                if !status.models.is_empty()
                                    && !status.models.contains(&this.settings.local_model)
                                {
                                    this.settings.local_model = status.models[0].clone();
                                    this.local_model_input.update(cx, |s, cx| {
                                        s.set_value(this.settings.local_model.clone(), window, cx);
                                    });
                                    save_settings(&this.settings);
                                }
                                this.ping_result = format!(
                                    "✓ {} · 发现 {} 个模型",
                                    status.message,
                                    status.models.len()
                                );
                            } else {
                                this.ping_result = format!("✕ {}", status.message);
                            }
                        }
                        Err(err) => {
                            this.ping_result = format!("✕ {err}");
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn add_context_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = self.new_cmd_label_input.read(cx).value().trim().to_string();
        if label.is_empty() {
            return;
        }
        let raw_tpl = self
            .new_cmd_template_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let template = if raw_tpl.is_empty() {
            format!("{label}：\n\n{{{{selection}}}}")
        } else {
            raw_tpl
        };
        self.settings.context_commands.push(ContextCommand {
            id: format!("cmd-{}", now_millis()),
            icon: "✦".into(),
            label,
            template,
            shortcut: None,
            is_default: false,
        });
        self.new_cmd_label_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.new_cmd_template_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.sync_command_template_inputs(window, cx);
        self.apply_settings_change(cx);
    }

    fn handle_page_norm_pos(&self, page_number: usize, pos: Point<Pixels>) -> Option<(f32, f32)> {
        let bounds = self.page_bounds_map.borrow().get(&page_number).copied()?;
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        if w <= 1.0 || h <= 1.0 {
            return None;
        }
        let nx = ((f32::from(pos.x) - f32::from(bounds.origin.x)) / w).clamp(0.0, 1.0);
        let ny = ((f32::from(pos.y) - f32::from(bounds.origin.y)) / h).clamp(0.0, 1.0);
        Some((nx, ny))
    }

    fn finish_pdf_or_crop_drag(&mut self, cx: &mut Context<Self>) {
        if self.pdf_drag_selecting {
            self.pdf_drag_selecting = false;
            if let Some((page_num, start_norm, current_norm)) = self
                .pdf_selection
                .as_ref()
                .map(|s| (s.page_number, s.start_norm, s.current_norm))
            {
                let next_sel = match self.active_doc() {
                    Some(OpenDocState::Fixed { handle, .. }) => {
                        handle.select_text_between_points(page_num, start_norm, current_norm)
                    }
                    _ => None,
                };
                if let Some(sel_state) = &mut self.pdf_selection {
                    sel_state.selection = next_sel;
                    if sel_state
                        .selection
                        .as_ref()
                        .map(|s| s.text.trim().is_empty())
                        .unwrap_or(true)
                    {
                        self.pdf_selection = None;
                    }
                }
            }
            cx.notify();
        }

        if self.crop_dragging {
            self.crop_dragging = false;
            if let Some(crop) = self.crop_drag.clone() {
                let rect = crop.norm_rect();
                let page_size_px = self
                    .page_bounds_map
                    .borrow()
                    .get(&crop.page_number)
                    .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
                    .unwrap_or((595.0, 842.0));
                if rect.w * page_size_px.0 >= 14.0 && rect.h * page_size_px.1 >= 14.0 {
                    let zoom = match self.active_doc() {
                        Some(OpenDocState::Fixed { zoom, .. }) => *zoom,
                        _ => 1.15,
                    };
                    if let Some(OpenDocState::Fixed { handle, .. }) = self.active_doc_mut() {
                        match handle.crop_region_to_png_data_url(crop.page_number, rect, zoom) {
                            Ok(data_url) => {
                                self.captured_crop = Some(CapturedCrop {
                                    page_number: crop.page_number,
                                    data_url,
                                });
                            }
                            Err(err) => {
                                self.status_error = Some(err);
                            }
                        }
                    }
                } else {
                    self.crop_drag = None;
                }
            }
            cx.notify();
        }

        if self.epub_drag_selecting {
            self.epub_drag_selecting = false;
            self.epub_anchor_byte = None;
            cx.notify();
        }

        if self.dragging_split || self.dragging_composer {
            self.dragging_split = false;
            self.dragging_composer = false;
            cx.notify();
        }
    }

    fn update_drag_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.dragging_split {
            let w = f32::from(self.split_container_bounds.size.width);
            if w > 100.0 {
                let ratio =
                    ((f32::from(pos.x) - f32::from(self.split_container_bounds.origin.x)) / w)
                        .clamp(0.35, 0.72);
                if (ratio - self.split_ratio).abs() > 0.002 {
                    self.split_ratio = ratio;
                    cx.notify();
                }
            }
            return;
        }

        if self.dragging_composer {
            let delta = self.composer_drag_start_y - f32::from(pos.y);
            self.composer_height = (self.composer_drag_start_h + delta)
                .clamp(MIN_COMPOSER_HEIGHT, MAX_COMPOSER_HEIGHT);
            cx.notify();
            return;
        }

        if self.pdf_drag_selecting {
            if let Some((page_num, start)) = self
                .pdf_selection
                .as_ref()
                .map(|s| (s.page_number, s.start_norm))
            {
                if let Some(norm) = self.handle_page_norm_pos(page_num, pos) {
                    let next_sel = match self.active_doc() {
                        Some(OpenDocState::Fixed { handle, .. }) => {
                            handle.select_text_between_points(page_num, start, norm)
                        }
                        _ => None,
                    };
                    if let Some(sel_mut) = &mut self.pdf_selection {
                        sel_mut.current_norm = norm;
                        sel_mut.selection = next_sel;
                    }
                    cx.notify();
                }
            }
            return;
        }

        if self.crop_dragging {
            if let Some(page_num) = self.crop_drag.as_ref().map(|c| c.page_number) {
                if let Some(norm) = self.handle_page_norm_pos(page_num, pos) {
                    if let Some(crop) = &mut self.crop_drag {
                        crop.current_norm = norm;
                    }
                    cx.notify();
                }
            }
            return;
        }

        if self.epub_drag_selecting {
            if let (Some(sel), Some(anchor)) = (&self.epub_selection, self.epub_anchor_byte) {
                let key = (sel.chapter_idx, sel.block_idx);
                if let Some((layout, text)) = self.epub_block_layouts.borrow().get(&key).cloned() {
                    let raw_idx = match layout.index_for_position(pos) {
                        Ok(i) | Err(i) => i,
                    };
                    let idx = clamp_char_boundary(&text, raw_idx);
                    let start = anchor.min(idx);
                    let end = anchor.max(idx);
                    if start < end {
                        let slice = text[start..end].to_string();
                        self.epub_selection = Some(EpubTextSelection {
                            automatic: false,
                            chapter_idx: key.0,
                            block_idx: key.1,
                            start,
                            end,
                            text: slice,
                        });
                        cx.notify();
                    }
                }
            }
        }
    }

    fn render_top_chrome(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.palette;
        let window_radius = frame_radius(window.is_maximized() || window.is_fullscreen());
        let [left, right] = p.header_stops(window.is_window_active());
        let (sheen, edge, stroke) = if p.is_dark {
            (0xffffff0e, 0xffffff1a, 0xffffff1c)
        } else {
            (0xffffff52, 0xffffffb8, 0x00000016)
        };
        let custom_window_controls = cfg!(target_os = "windows")
            || (cfg!(target_os = "linux")
                && matches!(window.window_decorations(), Decorations::Client { .. }));
        let active_doc = self.active_doc();
        let active_doc_id = active_doc.map(|d| d.id().to_string()).unwrap_or_default();
        let has_doc = active_doc.is_some();
        let is_fixed = active_doc.is_some_and(OpenDocState::is_fixed);
        let is_ofd = active_doc.is_some_and(OpenDocState::is_ofd);
        let searchable = is_fixed && !is_ofd;
        let llm_panel_open = self.llm_panel_open && !self.annotation_list_open;
        let annotations_panel_open = self.annotation_list_open;

        div()
            .id("top-chrome-titlebar")
            .h(px(TOOLBAR_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .pl(px(if cfg!(target_os = "macos") && !window.is_fullscreen() {
                88.0
            } else {
                12.0
            }))
            .pr(px(if cfg!(target_os = "windows") { 0.0 } else { 12.0 }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .relative()
            .bg(linear_gradient(
                108.0,
                linear_color_stop(left, 0.0),
                linear_color_stop(right, 1.0),
            ))
            .border_b_1()
            .border_color(rgba(stroke))
            .child(
                div().absolute().inset_0().rounded_t(window_radius)
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(rgba(sheen), 0.0),
                        linear_color_stop(rgba(0xffffff00), 1.0),
                    )),
            )
            .child(
                div().absolute().top_0().left(window_radius).right(window_radius)
                    .h(px(1.0)).bg(rgba(edge)),
            )
            .when(!cfg!(target_os = "macos"), |el| {
                el.rounded_tl(window_radius).rounded_tr(window_radius)
            })
            .when(!cfg!(target_os = "macos"), |el| {
                el.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, _| {
                        if ev.click_count == 2 {
                            this.header_press_start = None;
                            window.zoom_window();
                        } else {
                            this.header_press_start = Some(ev.position);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, _| {
                    if let Some(start) = this.header_press_start {
                        let moved = (ev.position.x - start.x).abs()
                            + (ev.position.y - start.y).abs();
                        if moved > px(4.0) {
                            this.header_press_start = None;
                            window.start_window_move();
                        }
                    }
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| {
                    this.header_press_start = None;
                }))
            })
            .when(cfg!(target_os = "macos"), |bar| {
                bar.on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.click_count == 2 {
                        window.titlebar_double_click();
                    } else if ev.click_count == 1 {
                        #[cfg(target_os = "macos")]
                        drag_window();
                    }
                })
            })
            // Left: Document tabs and file actions
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_w_0()
                    .child(
                        div()
                            .id("doc-tabs-strip")
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .overflow_x_scroll()
                            .children(self.docs.iter().map(|doc| {
                                let doc_id = doc.id().to_string();
                                let doc_id_close = doc_id.clone();
                                let is_active = doc_id == active_doc_id;
                                let ext = doc.kind_badge();
                                let fname = doc.file_name().to_string();
                                let unsaved = doc.annotations().is_dirty();

                                div()
                                    .id(SharedString::from(format!("tab-{doc_id}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .h(px(34.0))
                                    .max_w(px(190.0))
                                    .px(px(9.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(if is_active {
                                        p.line
                                    } else {
                                        gpui::transparent_black().into()
                                    })
                                    .bg(if is_active {
                                        p.card_bg
                                    } else {
                                        gpui::transparent_black().into()
                                    })
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if is_active { p.ink } else { p.muted })
                                    .cursor_pointer()
                                    .hover(|this| {
                                        this.bg(p.with_alpha(p.accent, 0.08)).text_color(p.ink)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_doc_id = doc_id.clone();
                                        this.capture_mode = this
                                            .active_doc()
                                            .map(OpenDocState::default_capture_mode)
                                            .unwrap_or(false);
                                        this.pdf_bottom_bar_visible = false;
                                        this.annotation_message = None;
                                        this.annotation_menu = None;
                                        this.pdf_selection = None;
                                        this.crop_drag = None;
                                        this.captured_crop = None;
                                        this.epub_selection = None;
                                        this.context_menu = None;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .px(px(4.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(p.soft_accent)
                                            .text_color(p.accent)
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::BOLD)
                                            .flex_shrink_0()
                                            .child(ext),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .child(fname),
                                    )
                                    .when(unsaved, |el| {
                                        el.child(div().size(px(5.0)).flex_shrink_0().rounded_full().bg(p.accent))
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("close-{doc_id_close}")))
                                            .flex_shrink_0()
                                            .px(px(2.0))
                                            .group("document-tab-close")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.request_close_tab(&doc_id_close, cx);
                                            }))
                                            .child(
                                                gpui::svg()
                                                    .size(px(11.0))
                                                    .text_color(p.muted)
                                                    .group_hover("document-tab-close", |s| {
                                                        s.text_color(p.ink)
                                                    })
                                                    .path("icons/phosphor-regular/x.svg"),
                                            ),
                                    )
                            })),
                    )
                    .child(
                        self.toolbar_group()
                            .child(self.toolbar_icon_btn(
                                "open-file-btn",
                                if self.loading_doc {
                                    "icons/phosphor-regular/spinner-gap.svg"
                                } else {
                                    "icons/phosphor-regular/folder-open.svg"
                                },
                                if self.loading_doc {
                                    "加载中…"
                                } else {
                                    "打开文件 (⌘O)"
                                },
                                false,
                                self.loading_doc,
                                cx.listener(|this, _, window, cx| {
                                    this.open_file_dialog(window, cx);
                                }),
                            ))
                            .child(self.toolbar_icon_btn(
                                "toolbar-save-annotations",
                                "icons/phosphor-regular/floppy-disk.svg",
                                if cfg!(target_os = "macos") {
                                    "保存批注 (⌘S)"
                                } else {
                                    "保存批注 (Ctrl+S)"
                                },
                                false,
                                !has_doc,
                                cx.listener(|this, _, window, cx| {
                                    this.save_active_annotations(window, cx);
                                }),
                            )),
                    ),
            )
            // Center: Icon-only Button Groups
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    // Group 1: Panel Toggles [目录, LLM, 批注]
                    .child(
                        self.toolbar_group()
                            .child(self.toolbar_icon_btn(
                                "toolbar-toggle-toc",
                                "icons/phosphor-regular/sidebar-simple.svg",
                                "显示/隐藏目录",
                                self.sidebar_open,
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.sidebar_open = !this.sidebar_open;
                                    cx.notify();
                                }),
                            ))
                            .child(self.button_group([
                                self.toolbar_icon_btn(
                                    "toolbar-toggle-llm",
                                    "icons/phosphor-regular/robot.svg",
                                    "显示/隐藏 LLM 面板",
                                    llm_panel_open,
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_llm_panel(cx);
                                    }),
                                ),
                                self.toolbar_icon_btn(
                                    "toolbar-toggle-annotations",
                                    "icons/phosphor-regular/notebook.svg",
                                    "显示/隐藏批注面板",
                                    annotations_panel_open,
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_annotations_panel(cx);
                                    }),
                                ),
                            ])),
                    )
                    .child(div().w(px(1.0)).h(px(20.0)).bg(p.line))
                    // Group 2: Zoom Controls [放大, 适合页面, 缩小]
                    .child(
                        self.toolbar_group()
                            .child(self.toolbar_icon_btn(
                                "pdf-zoom-in",
                                "icons/phosphor-regular/plus.svg",
                                "放大",
                                false,
                                !has_doc,
                                cx.listener(|this, _, _, cx| {
                                    this.zoom_in_active_doc(cx);
                                }),
                            ))
                            .child(self.toolbar_icon_btn(
                                "pdf-zoom-fit",
                                "icons/phosphor-regular/corners-out.svg",
                                "适合页面",
                                false,
                                !is_fixed,
                                cx.listener(|this, _, _, cx| {
                                    this.fit_pdf_to_panel(cx);
                                }),
                            ))
                            .child(self.toolbar_icon_btn(
                                "pdf-zoom-out",
                                "icons/phosphor-regular/minus.svg",
                                "缩小",
                                false,
                                !has_doc,
                                cx.listener(|this, _, _, cx| {
                                    this.zoom_out_active_doc(cx);
                                }),
                            )),
                    )
                    .child(div().w(px(1.0)).h(px(20.0)).bg(p.line))
                    // Group 3: Context Mode [划词, 截图]
                    .child(
                        self.toolbar_group()
                            .child(self.button_group([
                                self.toolbar_icon_btn(
                                    "pdf-mode-select",
                                    "icons/phosphor-regular/cursor-text.svg",
                                    "划词模式",
                                    has_doc && !is_ofd && !self.capture_mode,
                                    !has_doc || is_ofd,
                                    cx.listener(|this, _, _, cx| {
                                        this.capture_mode = false;
                                        this.crop_drag = None;
                                        this.captured_crop = None;
                                        cx.notify();
                                    }),
                                ),
                                self.toolbar_icon_btn(
                                    "pdf-mode-capture",
                                    "icons/phosphor-regular/selection.svg",
                                    "区域截图模式 (⌘⇧A)",
                                    is_fixed && self.capture_mode,
                                    !is_fixed,
                                    cx.listener(|this, _, _, cx| {
                                        this.capture_mode = true;
                                        this.pdf_selection = None;
                                        this.crop_drag = None;
                                        this.captured_crop = None;
                                        cx.notify();
                                    }),
                                ),
                            ])),
                    )
                    // Group 4: Annotation Actions [高亮 ▾, 下划线, 批注]
                    .child(self.render_annotation_toolbar(cx)),
            )
            // Far Right: Search + Settings
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .when(self.search_open && searchable, |el| {
                        el.child(
                            div()
                                .w(px(if window.viewport_size().width < px(1000.0) {
                                    92.0
                                } else {
                                    132.0
                                }))
                                .h(px(28.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(Input::new(&self.search_input).bg(p.card_bg)),
                        )
                    })
                    .child(
                        self.toolbar_group()
                            .child(self.toolbar_icon_btn(
                                "toggle-search-btn",
                                "icons/phosphor-regular/magnifying-glass.svg",
                                "搜索 (⌘F)",
                                searchable && self.search_open,
                                !searchable,
                                cx.listener(|this, _, window, cx| {
                                    this.search_open = !this.search_open;
                                    if this.search_open {
                                        this.search_input.update(cx, |s, cx| s.focus(window, cx));
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(self.toolbar_icon_btn(
                                "open-settings-btn",
                                "icons/phosphor-regular/gear-six.svg",
                                "偏好设置",
                                self.settings_tab.is_some(),
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.open_settings(SettingsTab::Appearance, window, cx);
                                }),
                            )),
                    )
                    .when(custom_window_controls, |el| {
                        el.child(self.render_window_controls(window, cx))
                    }),
            )
    }

    /// Render client-side window controls following each platform's native conventions.
    ///
    /// - Windows: each button is registered as a real `WindowControlArea`, so GPUI's
    ///   native WndProc performs minimize/maximize/close. This keeps Win11 Snap Layout
    ///   hover previews and native hit-testing. We deliberately do NOT attach an
    ///   `on_click` handler there: doing so would either double-trigger the action or,
    ///   if it stops propagation, cancel the native handling.
    /// - Linux: GTK/Adwaita-style circular headerbar buttons with manual handlers,
    ///   since Linux has no native control-area hit testing.
    fn render_window_controls(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.palette;
        let windows_style = cfg!(target_os = "windows");

        // Linux/GTK Adwaita-style headerbar buttons: ~28px circle, 6px gap,
        // with a persistent translucent fill (the system theme draws one too).
        // Windows: ~46px wide, flush square native hit targets, 12px glyphs.
        let btn_w = if windows_style { px(46.0) } else { px(28.0) };
        let btn_h = if windows_style { px(TOOLBAR_HEIGHT) } else { px(28.0) };
        let radius = if windows_style { px(0.0) } else { px(999.0) };
        let icon_size = if windows_style { px(12.0) } else { px(14.0) };
        let gap = if windows_style { px(0.0) } else { px(6.0) };
        // A persistent, theme-derived circular fill, akin to the system GTK
        // headerbar button. soft_accent tracks the app's current light/dark theme.
        let idle_bg = if windows_style {
            p.with_alpha(p.ink, 0.0)
        } else {
            p.soft_accent
        };
        let hover_bg = p.with_alpha(p.ink, if windows_style { 0.08 } else { 0.14 });
        let close_hover = rgb(0xe81123);
        // gpui paints SVG as a monochrome mask tinted by text_color, so icons
        // inherit the app theme instead of hard-coding the GTK theme's green.
        let icon_color = p.ink;
        let hover_icon_color = p.ink;

        // Window glyph paths. On Linux these are the Colloid GTK theme's symbolic
        // icons bundled as app assets; on Windows we keep gpui-component's glyphs
        // since the buttons are real native hit targets there.
        let (maximize_id, maximize_icon, maximize_area) = if window.is_maximized() {
            (
                "win-restore",
                if windows_style {
                    "icons/window-restore.svg"
                } else {
                    "icons/window-controls/window-restore.svg"
                },
                WindowControlArea::Max,
            )
        } else {
            (
                "win-maximize",
                if windows_style {
                    "icons/window-maximize.svg"
                } else {
                    "icons/window-controls/window-maximize.svg"
                },
                WindowControlArea::Max,
            )
        };

        let btn = |id: &'static str,
                   icon_path: &'static str,
                   tooltip: &'static str,
                   area: WindowControlArea,
                   danger: bool,
                   on_click: Option<
                       Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static>,
                   >| {
            let tip: SharedString = tooltip.into();
            let hover_color = if danger { close_hover } else { hover_bg };
            let mut el = div()
                .id(id)
                .w(btn_w)
                .h(btn_h)
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius)
                .bg(idle_bg)
                .cursor_pointer()
                .group("window-control")
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .hover(move |s| s.bg(hover_color));

            if windows_style {
                // On Windows the OS-native hit test owns the button; GPUI maps this
                // area to HTMINBUTTON / HTMAXBUTTON / HTCLOSE and performs the action.
                el = el.window_control_area(area);
            } else if let Some(on_click) = on_click {
                // On Linux client-side decorations must drive the action manually.
                el = el
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(on_click);
            }

            el.child(
                gpui::svg()
                    .path(icon_path)
                    .flex_shrink_0()
                    .size(icon_size)
                    .text_color(icon_color)
                    .group_hover("window-control", move |s| s.text_color(hover_icon_color)),
            )
        };

        // On Linux, stop the header's window-drag handler from seeing button clicks.
        let container = if windows_style {
            div()
        } else {
            div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        container
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(gap)
            .pl(if windows_style { px(0.0) } else { px(6.0) })
            .child(btn(
                "win-minimize",
                if windows_style {
                    "icons/window-minimize.svg"
                } else {
                    "icons/window-controls/window-minimize.svg"
                },
                "最小化",
                WindowControlArea::Min,
                false,
                Some(Box::new(cx.listener(|_, _, window: &mut Window, _| {
                    window.minimize_window()
                }))),
            ))
            .child(btn(
                maximize_id,
                maximize_icon,
                "最大化 / 还原",
                maximize_area,
                false,
                Some(Box::new(cx.listener(|_, _, window: &mut Window, _| {
                    window.zoom_window()
                }))),
            ))
            .child(btn(
                "win-close",
                if windows_style {
                    "icons/window-close.svg"
                } else {
                    "icons/window-controls/window-close.svg"
                },
                "关闭",
                WindowControlArea::Close,
                true,
                Some(Box::new(cx.listener(|this, _, window: &mut Window, cx| {
                    if this.should_close_window(cx) {
                        window.remove_window();
                    }
                }))),
            ))
            .into_any_element()
    }

    /// Join existing buttons while preserving their click, tooltip and disabled behavior.
    fn button_group<I>(&self, buttons: I) -> gpui::Div
    where
        I: IntoIterator<Item = gpui::Stateful<gpui::Div>>,
        I::IntoIter: ExactSizeIterator,
    {
        let p = &self.palette;
        let buttons = buttons.into_iter();
        let count = buttons.len();
        div()
            .flex()
            .flex_shrink_0()
            .rounded(px(8.0))
            .border_1()
            .border_color(p.line)
            .bg(p.card_bg)
            .children(buttons.enumerate().map(|(index, button)| {
                button
                    .rounded(px(0.0))
                    .when(index == 0, |el| el.rounded_l(px(7.0)))
                    .when(index + 1 == count, |el| el.rounded_r(px(7.0)))
                    .when(index > 0, |el| el.border_l_1().border_color(p.line))
            }))
    }

    pub(super) fn toolbar_group(&self) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .h(px(36.0))
            .px(px(2.0))
            .flex_shrink_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    pub(super) fn toolbar_icon_btn(
        &self,
        id: impl Into<gpui::ElementId>,
        icon_path: &'static str,
        tooltip: impl Into<SharedString>,
        active: bool,
        disabled: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let p = &self.palette;
        let tip: SharedString = tooltip.into();
        let bg = if active {
            p.soft_accent
        } else {
            gpui::transparent_black().into()
        };
        let fg = if !active {
            p.soft_ink
        } else if p.is_dark {
            p.ink
        } else {
            p.accent_deep
        };
        let hover_fg = p.ink;

        div()
            .id(id.into())
            .flex()
            .items_center()
            .justify_center()
            .size(px(32.0))
            .rounded(px(9.0))
            .bg(bg)
            .group("toolbar-icon")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .when(disabled, |el| el.opacity(0.42))
            .when(!disabled, |el| {
                let hover_bg = p.with_alpha(p.accent, 0.20);
                let pressed_bg = p.with_alpha(p.accent, 0.28);
                el.cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .active(move |s| s.bg(pressed_bg))
                    .on_click(on_click)
            })
            .child(
                gpui::svg()
                    .flex_shrink_0()
                    .size(px(20.0))
                    .text_color(fg)
                    .when(!disabled, |icon| {
                        icon.group_hover("toolbar-icon", move |s| s.text_color(hover_fg))
                    })
                    .path(icon_path),
            )
    }

    fn render_empty_reader_stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.palette;
        div()
            .flex_1()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(28.0))
            .child(
                div()
                    .w(px(420.0))
                    .max_w_full()
                    .p(px(28.0))
                    .rounded(px(18.0))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.line)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        gpui::svg().path("icons/phosphor-regular/book-open-text.svg")
                            .size(px(52.0)).text_color(p.accent),
                    )
                    .child(
                        div()
                            .text_size(px(26.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.ink)
                            .child("AuroraPDF"),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(p.soft_ink)
                            .text_center()
                            .line_height(relative(1.65))
                            .child("打开 PDF、OFD 或 EPUB 文档开始阅读"),
                    )
                    .child(
                        div()
                            .id("empty-open-btn")
                            .mt(px(6.0))
                            .px(px(18.0))
                            .py(px(9.0))
                            .rounded(px(9.0))
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.accent_deep))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_file_dialog(window, cx);
                            }))
                            .child("打开文件"),
                    ),
            )
    }

    fn render_fixed_viewer(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette.clone();
        let window_radius = frame_radius(window.is_maximized() || window.is_fullscreen());
        let scale_factor = window.scale_factor();
        let sidebar_open = self.sidebar_open;
        let side_tab = self.pdf_side_tab;
        let search_query = self.search_query.clone();
        let capture_mode = self.capture_mode;
        let thumb_top = self.pdf_thumbs_scroll_handle.top_item() + 1;
        let stage_top = self.pdf_scroll_handle.top_item() + 1;

        let Some(OpenDocState::Fixed {
            handle,
            current_page,
            zoom,
            search_hits,
            ..
        }) = self.active_doc_mut()
        else {
            return div().into_any_element();
        };

        let cur_page = *current_page;
        let cur_zoom = *zoom;
        let num_pages = handle.num_pages;
        let hits = search_hits.clone();
        let supports_text = !handle.is_ofd();
        let outline_nodes = flatten_outline(&handle.outline, 0);

        let mut next = None;
        let mut rendered_pages = HashMap::new();
        let mut page_errors = HashMap::new();
        let mut page_sizes = Vec::with_capacity(num_pages);
        let mut nearby = Vec::new();
        for page in 1..=num_pages {
            let size = handle.page_size(page);
            page_sizes.push((page, size.width * cur_zoom, size.height * cur_zoom));
            if page.abs_diff(cur_page) <= 3 || page.abs_diff(stage_top) <= 3 {
                nearby.push(page);
            }
        }
        nearby.sort_by_key(|page| page.abs_diff(cur_page));
        for page in nearby {
            let key = handle.page_key(page, cur_zoom, scale_factor);
            match handle.view_bitmap(key, &mut next) {
                Some(Ok(bitmap)) => {
                    rendered_pages.insert(page, bitmap);
                }
                Some(Err(error)) => {
                    page_errors.insert(page, error);
                }
                None => {}
            }
        }

        let mut rendered_thumbs = HashMap::new();
        if sidebar_open && side_tab == PdfSideTab::Pages {
            for page in 1..=num_pages {
                if page.abs_diff(cur_page) <= 2
                    || (thumb_top.saturating_sub(4)..=thumb_top + 14).contains(&page)
                {
                    let key = handle.thumbnail_key(page);
                    if let Some(Ok(bitmap)) = handle.view_bitmap(key, &mut next) {
                        rendered_thumbs.insert(page, bitmap);
                    }
                }
            }
        }
        if let Some(job) = next {
            let id = self.active_doc_id.clone();
            cx.spawn(async move |this, cx| {
                let (job, result) = cx.background_executor().spawn(async move {
                    let result = job.render();
                    (job, result)
                }).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(OpenDocState::Fixed { handle, .. }) =
                        this.docs.iter_mut().find(|doc| doc.id() == id)
                    {
                        handle.finish_job(&job, result);
                        cx.notify();
                    }
                });
            }).detach();
        }

        let pdf_sel = self.pdf_selection.clone();
        let crop_drag = self.crop_drag.clone();
        let captured_crop = self.captured_crop.clone();
        let pdf_stage_bounds_ref = self.pdf_stage_bounds.clone();
        let pdf_bottom_bar_visible = self.pdf_bottom_bar_visible;
        let mut page_annotations = HashMap::<usize, Vec<_>>::new();
        if let Some(doc) = self.active_doc() {
            for annotation in &doc.annotations().items {
                if let AnnotationAnchor::Pdf { page, rects } = &annotation.anchor {
                    page_annotations.entry(*page).or_default().push((&annotation.kind, rects));
                }
            }
        }

        div()
            .flex_1()
            .min_h_0()
            .size_full()
            .flex()
            .overflow_hidden()
            // Sidebar
            .when(sidebar_open, |el| {
                el.child(
                    div()
                        .w(px(184.0))
                        .flex_shrink_0()
                        .h_full()
                        .bg(p.sidebar_bg)
                        .when(!cfg!(target_os = "macos"), |el| el.rounded_bl(window_radius))
                        .border_r_1()
                        .border_color(p.line)
                        .p(px(10.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .gap(px(2.0))
                                .p(px(2.0))
                                .rounded(px(7.0))
                                .bg(p.with_alpha(p.accent, 0.08))
                                .child(self.side_tab_btn(
                                    "side-tab-pages",
                                    "缩略图",
                                    side_tab == PdfSideTab::Pages,
                                    cx.listener(|this, _, _, cx| {
                                        this.pdf_side_tab = PdfSideTab::Pages;
                                        cx.notify();
                                    }),
                                ))
                                .child(self.side_tab_btn(
                                    "side-tab-outline",
                                    "目录",
                                    side_tab == PdfSideTab::Outline,
                                    cx.listener(|this, _, _, cx| {
                                        this.pdf_side_tab = PdfSideTab::Outline;
                                        cx.notify();
                                    }),
                                )),
                        )
                        .when(supports_text && search_query.trim().chars().count() >= 2, |sb| {
                            sb.child(
                                div()
                                    .p(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(p.with_alpha(p.accent, 0.09))
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(p.ink)
                                            .child(format!("搜索命中：{} 页", hits.len())),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(4.0))
                                            .children(hits.iter().map(|&hit_p| {
                                                let active = hit_p == cur_page;
                                                div()
                                                    .id(SharedString::from(format!("hit-{hit_p}")))
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(if active { p.accent } else { p.card_bg })
                                                    .text_color(if active { p.on_accent } else { p.ink })
                                                    .text_size(px(11.5))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.jump_to_pdf_page(hit_p, cx);
                                                    }))
                                                    .child(format!("P.{hit_p}"))
                                            })),
                                    ),
                            )
                        })
                        .child(if side_tab == PdfSideTab::Pages {
                            div()
                                .id("pdf-thumb-scroll")
                                .track_scroll(&self.pdf_thumbs_scroll_handle)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(10.0))
                                .vertical_scrollbar(&self.pdf_thumbs_scroll_handle)
                                .children(page_sizes.iter().map(|&(page_num, w, h)| {
                                    let active = page_num == cur_page;
                                    let aspect_h = if w > 0.0 {
                                        (THUMB_LOGICAL_WIDTH as f32 * (h / w)).round().max(40.0)
                                    } else {
                                        175.0
                                    };
                                    let thumb_img = rendered_thumbs.get(&page_num).cloned();

                                    div()
                                        .id(SharedString::from(format!("thumb-{page_num}")))
                                        .w_full()
                                        .p(px(7.0))
                                        .rounded(px(9.0))
                                        .border_1()
                                        .border_color(if active {
                                            p.accent
                                        } else {
                                            gpui::transparent_black().into()
                                        })
                                        .bg(if active {
                                            p.card_bg
                                        } else {
                                            gpui::transparent_black().into()
                                        })
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.soft_accent))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.jump_to_pdf_page(page_num, cx);
                                        }))
                                        .child(
                                            div()
                                                .w(px(THUMB_LOGICAL_WIDTH as f32))
                                                .h(px(aspect_h))
                                                .bg(rgb(0xffffff))
                                                .rounded(px(5.0))
                                                .border_1()
                                                .border_color(rgb(0xd4e4e6))
                                                .overflow_hidden()
                                                .when_some(thumb_img, |frame, bmp| {
                                                    frame.child(
                                                        img(bmp.render_image)
                                                            .w(px(THUMB_LOGICAL_WIDTH as f32))
                                                            .h(px(aspect_h)),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(if active {
                                                    FontWeight::BOLD
                                                } else {
                                                    FontWeight::SEMIBOLD
                                                })
                                                .text_color(if active { p.accent } else { p.soft_ink })
                                                .child(format!("第 {page_num} 页")),
                                        )
                                }))
                                .into_any_element()
                        } else {
                            div()
                                .id("pdf-outline-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .when(outline_nodes.is_empty(), |list| {
                                    list.child(
                                        div()
                                            .p(px(8.0))
                                            .text_size(px(12.5))
                                            .text_color(p.muted)
                                            .child("该文档未内置大纲书签，可切换「缩略图」快速跳转。"),
                                    )
                                })
                                .children(outline_nodes.into_iter().enumerate().map(
                                    |(idx, (depth, title, target_page))| {
                                        let active = target_page == Some(cur_page);
                                        div()
                                            .id(SharedString::from(format!("outline-{idx}")))
                                            .w_full()
                                            .py(px(6.0))
                                            .pr(px(8.0))
                                            .pl(px(8.0 + (depth as f32 * 10.0)))
                                            .rounded(px(6.0))
                                            .bg(if active {
                                                p.soft_accent
                                            } else {
                                                gpui::transparent_black().into()
                                            })
                                            .text_size(px(12.5))
                                            .text_color(if active { p.accent } else { p.soft_ink })
                                            .font_weight(if active {
                                                FontWeight::BOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .truncate()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.soft_accent))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(pg) = target_page {
                                                    this.jump_to_pdf_page(pg, cx);
                                                }
                                            }))
                                            .child(title)
                                    },
                                ))
                                .into_any_element()
                        }),
                )
            })
            // Main PDF Scroll Stage
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .h_full()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                *pdf_stage_bounds_ref.borrow_mut() = bounds;
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .when(capture_mode, |el| {
                        el.child(
                            div()
                                .mx_auto()
                                .mt(px(8.0))
                                .px(px(14.0))
                                .py(px(6.0))
                                .rounded_full()
                                .bg(p.accent)
                                .text_color(p.on_accent)
                                .text_size(px(12.5))
                                .font_weight(FontWeight::BOLD)
                                .child("⛶ 图片框选模式已启用：在任意页面按住左键拖拽选区，松开即可截图发给右侧模型（Esc 退出）"),
                        )
                    })
                    .child(
                        div()
                            .id("pdf-scroll-stage")
                            .track_scroll(&self.pdf_scroll_handle)
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_scroll()
                            .p(px(18.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(12.0))
                            .vertical_scrollbar(&self.pdf_scroll_handle)
                            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                                if is_zoom_wheel_modifier(ev.modifiers) {
                                    let delta = ev.delta.pixel_delta(px(20.0));
                                    let dy = f32::from(delta.y);
                                    if let Some(OpenDocState::Fixed { zoom, .. }) =
                                        this.active_doc_mut()
                                    {
                                        *zoom = apply_pdf_wheel_zoom(*zoom, dy);
                                        cx.notify();
                                    }
                                    cx.stop_propagation();
                                    return;
                                }
                                let top_page = this.pdf_scroll_handle.top_item() + 1;
                                if let Some(OpenDocState::Fixed {
                                    handle,
                                    current_page,
                                    ..
                                }) = this.active_doc_mut()
                                {
                                    let clamped = top_page.clamp(1, handle.num_pages.max(1));
                                    if *current_page != clamped {
                                        *current_page = clamped;
                                        cx.notify();
                                    }
                                }
                            }))
                            .children(page_sizes.into_iter().map(|(page_num, box_w, box_h)| {
                                let bmp = rendered_pages.get(&page_num).cloned();
                                let page_bounds_map = self.page_bounds_map.clone();
                                let active_sel = pdf_sel
                                    .as_ref()
                                    .filter(|s| s.page_number == page_num)
                                    .and_then(|s| s.selection.clone());
                                let active_crop_rect = crop_drag
                                    .as_ref()
                                    .filter(|c| c.page_number == page_num)
                                    .map(|c| c.norm_rect());
                                let active_captured = captured_crop
                                    .as_ref()
                                    .filter(|c| c.page_number == page_num)
                                    .cloned();

                                div()
                                    .id(SharedString::from(format!("pdf-page-{page_num}")))
                                    .relative()
                                    .flex_shrink_0()
                                    .w(px(box_w))
                                    .h(px(box_h))
                                    .bg(rgb(0xffffff))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(rgb(0xdbe8ea))
                                    .cursor(if capture_mode {
                                        CursorStyle::Crosshair
                                    } else if supports_text {
                                        CursorStyle::IBeam
                                    } else {
                                        CursorStyle::Arrow
                                    })
                                    .child(
                                        canvas(
                                            move |bounds, _, _| {
                                                page_bounds_map
                                                    .borrow_mut()
                                                    .insert(page_num, bounds);
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .size_full(),
                                    )
                                    .when(bmp.is_none() && !page_errors.contains_key(&page_num), |el| {
                                        el.child(div().p(px(16.0)).text_color(rgb(0x64748b)).child("正在渲染…"))
                                    })
                                    .when_some(page_errors.remove(&page_num), |el, message| {
                                        el.child(div().p(px(16.0)).text_color(rgb(0xb42318)).child(message))
                                    })
                                    .when_some(bmp, |box_el, bitmap| {
                                        box_el.child(
                                            img(bitmap.render_image)
                                                .w(px(box_w))
                                                .h(px(box_h))
                                                .rounded(px(6.0)),
                                        )
                                    })
                                    .when_some(page_annotations.get(&page_num), |el, annotations| {
                                        el.children(annotations.iter().flat_map(|(kind, rects)| {
                                            rects.iter().map(move |&rect| kind.pdf_mark(rect, box_w, box_h))
                                        }))
                                    })
                                    // Text selection highlight rectangles
                                    .when_some(active_sel.clone(), |box_el, sel| {
                                        box_el.children(sel.line_rects.into_iter().map(|r| {
                                            div()
                                                .absolute()
                                                .left(px(r.x * box_w))
                                                .top(px(r.y * box_h))
                                                .w(px((r.w * box_w).max(2.0)))
                                                .h(px((r.h * box_h).max(4.0)))
                                                .rounded(px(2.0))
                                                .bg(p.with_alpha(p.accent, 0.30))
                                        }))
                                    })
                                    // Area capture overlay rectangle + floating action bar
                                    .when(capture_mode, |box_el| {
                                        box_el.when_some(active_crop_rect, |el, rect| {
                                            let cx_px = rect.x * box_w;
                                            let cy_px = rect.y * box_h;
                                            let cw_px = rect.w * box_w;
                                            let ch_px = rect.h * box_h;
                                            if cw_px <= 4.0 || ch_px <= 4.0 {
                                                return el;
                                            }
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .left(px(cx_px))
                                                    .top(px(cy_px))
                                                    .w(px(cw_px))
                                                    .h(px(ch_px))
                                                    .border_2()
                                                    .border_color(p.accent)
                                                    .bg(p.with_alpha(p.accent, 0.14))
                                                    .rounded(px(4.0))
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .top(px(-22.0))
                                                            .left(px(0.0))
                                                            .px(px(7.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(p.accent)
                                                            .text_color(p.on_accent)
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .child(format!(
                                                                "{} × {} px",
                                                                cw_px.round() as i32,
                                                                ch_px.round() as i32
                                                            )),
                                                    ),
                                            )
                                            .when_some(active_captured, |el, cap| {
                                                let bar_top = (cy_px + ch_px + 10.0)
                                                    .min((box_h - 42.0).max(8.0));
                                                let url_send = cap.data_url.clone();
                                                let url_latex = cap.data_url.clone();
                                                let url_copy = cap.data_url.clone();
                                                el.child(
                                                    div()
                                                        .id("crop-floating-actions")
                                                        .absolute()
                                                        .left(px(cx_px.max(8.0)))
                                                        .top(px(bar_top))
                                                        .p(px(4.0))
                                                        .rounded(px(9.0))
                                                        .bg(p.card_bg)
                                                        .border_1()
                                                        .border_color(p.with_alpha(p.accent, 0.30))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("crop-send-ai")
                                                                .px(px(10.0))
                                                                .py(px(6.0))
                                                                .rounded(px(6.0))
                                                                .bg(p.accent)
                                                                .text_color(p.on_accent)
                                                                .text_size(px(12.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.send_area_capture(
                                                                            url_send.clone(),
                                                                            None,
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child("✨ 发送截图给右侧模型"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("crop-send-latex")
                                                                .px(px(10.0))
                                                                .py(px(6.0))
                                                                .rounded(px(6.0))
                                                                .text_color(p.ink)
                                                                .text_size(px(12.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(p.soft_accent))
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.send_area_capture(
                                                                            url_latex.clone(),
                                                                            Some("请精确识别截图中的所有公式与文字，将数学公式转换为标准 LaTeX 并解释含义。".into()),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child("∑ 识别 LaTeX"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("crop-copy-img")
                                                                .px(px(10.0))
                                                                .py(px(6.0))
                                                                .rounded(px(6.0))
                                                                .text_color(p.ink)
                                                                .text_size(px(12.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(p.soft_accent))
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.copy_area_capture(
                                                                            url_copy.clone(),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child("📋 复制截图"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("crop-cancel-btn")
                                                                .px(px(8.0))
                                                                .py(px(6.0))
                                                                .rounded(px(6.0))
                                                                .text_color(p.muted)
                                                                .text_size(px(12.5))
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(p.soft_accent))
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.captured_crop = None;
                                                                        this.crop_drag = None;
                                                                        this.capture_mode = false;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child("✕"),
                                                        ),
                                                )
                                            })
                                        })
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                            this.context_menu = None;
                                            let Some(norm) =
                                                this.handle_page_norm_pos(page_num, ev.position)
                                            else {
                                                return;
                                            };
                                            if let Some(OpenDocState::Fixed { current_page, .. }) =
                                                this.active_doc_mut()
                                            {
                                                *current_page = page_num;
                                            }
                                            if this.capture_mode {
                                                this.captured_crop = None;
                                                this.crop_dragging = true;
                                                this.crop_drag = Some(CropDragState {
                                                    page_number: page_num,
                                                    start_norm: norm,
                                                    current_norm: norm,
                                                });
                                            } else if supports_text {
                                                this.pdf_drag_selecting = true;
                                                this.pdf_selection = Some(PdfDragSelection {
                                                    page_number: page_num,
                                                    start_norm: norm,
                                                    current_norm: norm,
                                                    selection: None,
                                                });
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                            if this.capture_mode {
                                                return;
                                            }
                                            // Only a drag should take precedence over a new right click.
                                            let existing = this.pdf_selection.as_ref().filter(|s| {
                                                s.page_number == page_num && s.start_norm != s.current_norm
                                            }).and_then(|s| s.selection.as_ref());

                                            let selected_text = if let Some(selection) = existing {
                                                selection.text.trim().to_owned()
                                            } else {
                                                let Some(norm) = this.handle_page_norm_pos(page_num, ev.position) else {
                                                    return;
                                                };
                                                let Some(OpenDocState::Fixed { handle, .. }) = this.active_doc() else {
                                                    return;
                                                };
                                                let Some(word) = handle.select_word_at_point(page_num, norm) else {
                                                    this.pdf_selection = None;
                                                    this.context_menu = None;
                                                    cx.notify();
                                                    return;
                                                };
                                                let text = word.text.trim().to_owned();
                                                this.pdf_selection = Some(PdfDragSelection {
                                                    page_number: page_num,
                                                    start_norm: norm,
                                                    current_norm: norm,
                                                    selection: Some(word),
                                                });
                                                text
                                            };

                                            if !selected_text.is_empty() {
                                                cx.stop_propagation();
                                                this.annotation_menu = None;
                                                this.context_menu =
                                                    Some(SelectionContextMenuState {
                                                        x: f32::from(ev.position.x),
                                                        y: f32::from(ev.position.y),
                                                        selected_text,
                                                        page_or_chapter_label: format!(
                                                            "P.{page_num}"
                                                        ),
                                                    });
                                                cx.notify();
                                            }
                                        }),
                                    )
                            })),
                    )
                    .when(pdf_bottom_bar_visible, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom(px(16.0))
                                .left_0()
                                .right_0()
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .id("pdf-bottom-nav-bar")
                                        .occlude()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .h(px(34.0))
                                        .px(px(8.0))
                                        .rounded_full()
                                        .bg(p.with_alpha(p.card_bg, 0.96))
                                        .border_1()
                                        .border_color(p.line)
                                        .shadow_md()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .child(self.toolbar_icon_btn(
                                            "pdf-prev-page",
                                            "icons/chevron-left.svg",
                                            "上一页",
                                            false,
                                            cur_page <= 1,
                                            cx.listener(move |this, _, _, cx| {
                                                this.jump_to_pdf_page(
                                                    cur_page.saturating_sub(1).max(1),
                                                    cx,
                                                );
                                            }),
                                        ))
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.ink)
                                                .child(format!("{cur_page} / {num_pages}")),
                                        )
                                        .child(self.toolbar_icon_btn(
                                            "pdf-next-page",
                                            "icons/chevron-right.svg",
                                            "下一页",
                                            false,
                                            cur_page >= num_pages,
                                            cx.listener(move |this, _, _, cx| {
                                                this.jump_to_pdf_page(
                                                    (cur_page + 1).min(num_pages),
                                                    cx,
                                                );
                                            }),
                                        )),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn side_tab_btn(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let p = &self.palette;
        div()
            .id(id)
            .flex_1()
            .py(px(5.0))
            .rounded(px(5.0))
            .bg(if active {
                p.card_bg
            } else {
                gpui::transparent_black().into()
            })
            .text_center()
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if active { p.ink } else { p.muted })
            .cursor_pointer()
            .on_click(on_click)
            .child(label)
    }

    fn render_epub_viewer(&mut self, maximized: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette.clone();
        let window_radius = frame_radius(maximized);
        let sidebar_open = self.sidebar_open;
        let paper = self.settings.epub_paper;
        let layout_mode = self.settings.epub_layout;
        let font_size = self.settings.epub_font_size;
        let line_height = self.settings.epub_line_height;
        let epub_font = self.settings.epub_font.clone();
        let epub_selection = self.epub_selection.clone();

        let Some(OpenDocState::Epub {
            title,
            author,
            chapters,
            toc,
            current_chapter,
            annotations,
            ..
        }) = self.active_doc()
        else {
            return div().into_any_element();
        };

        let book_title = title.clone();
        let book_author = author.clone();
        let ch_list = chapters.clone();
        let mut block_annotations = HashMap::<(usize, usize), Vec<_>>::new();
        for annotation in &annotations.items {
            if let AnnotationAnchor::Epub { chapter, block, start, end } = annotation.anchor {
                block_annotations.entry((chapter, block)).or_default()
                    .push((start..end, annotation.kind.text_style()));
            }
        }
        let toc_items = if toc.is_empty() {
            ch_list
                .iter()
                .enumerate()
                .map(|(i, c)| EpubTocItem {
                    id: c.id.clone(),
                    label: c.title.clone(),
                    chapter_index: i,
                })
                .collect::<Vec<_>>()
        } else {
            toc.clone()
        };
        let safe_index = (*current_chapter).min(ch_list.len().saturating_sub(1));
        let progress = if ch_list.is_empty() {
            100
        } else {
            (((safe_index + 1) as f32 / ch_list.len() as f32) * 100.0).round() as i32
        };
        let epub_bounds_ref = self.epub_stage_bounds.clone();

        div()
            .flex_1()
            .min_h_0()
            .size_full()
            .flex()
            .overflow_hidden()
            .relative()
            .child(
                canvas(
                    move |bounds, _, _| {
                        *epub_bounds_ref.borrow_mut() = bounds;
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(sidebar_open, |el| {
                el.child(
                    div()
                        .w(px(184.0))
                        .flex_shrink_0()
                        .h_full()
                        .bg(p.sidebar_bg)
                        .when(!cfg!(target_os = "macos"), |el| el.rounded_bl(window_radius))
                        .border_r_1()
                        .border_color(p.line)
                        .p(px(10.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .border_b_1()
                                .border_color(p.line)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.ink)
                                        .truncate()
                                        .child(book_title.clone()),
                                )
                                .when(!book_author.is_empty(), |meta| {
                                    meta.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(p.muted)
                                            .truncate()
                                            .child(book_author.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id("epub-toc-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .children(toc_items.into_iter().map(|item| {
                                    let active = item.chapter_index == safe_index;
                                    let idx = item.chapter_index;
                                    div()
                                        .id(SharedString::from(format!("epub-toc-{idx}")))
                                        .w_full()
                                        .px(px(8.0))
                                        .py(px(6.0))
                                        .rounded(px(6.0))
                                        .bg(if active {
                                            p.soft_accent
                                        } else {
                                            gpui::transparent_black().into()
                                        })
                                        .border_l_2()
                                        .border_color(if active {
                                            p.accent
                                        } else {
                                            gpui::transparent_black().into()
                                        })
                                        .text_size(px(12.5))
                                        .font_weight(if active {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active { p.accent } else { p.soft_ink })
                                        .truncate()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.soft_accent))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.jump_to_epub_chapter(idx, cx);
                                        }))
                                        .child(item.label)
                                })),
                        )
                        .child(
                            div()
                                .p(px(9.0))
                                .rounded(px(8.0))
                                .bg(p.with_alpha(p.accent, 0.08))
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .text_size(px(12.0))
                                        .text_color(p.ink)
                                        .child("章节进度")
                                        .child(
                                            div()
                                                .font_weight(FontWeight::BOLD)
                                                .child(format!("{progress}%")),
                                        ),
                                )
                                .child(
                                    div()
                                        .h(px(4.0))
                                        .w_full()
                                        .rounded_full()
                                        .bg(p.with_alpha(p.accent, 0.16))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative((progress as f32 / 100.0).clamp(0.0, 1.0)))
                                                .bg(p.accent),
                                        ),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .id("epub-scroll-stage")
                    .track_scroll(&self.epub_scroll_handle)
                    .flex_1()
                    .min_h_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.0))
                    .vertical_scrollbar(&self.epub_scroll_handle)
                    .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                        if is_zoom_wheel_modifier(ev.modifiers) {
                            let delta = ev.delta.pixel_delta(px(20.0));
                            let dy = f32::from(delta.y);
                            let next = (this.settings.epub_font_size + dy * 0.05)
                                .round()
                                .clamp(12.0, 28.0);
                            if (next - this.settings.epub_font_size).abs() >= 0.5 {
                                this.settings.epub_font_size = next;
                                this.apply_settings_change(cx);
                            }
                            cx.stop_propagation();
                            return;
                        }
                        let top_ch = this.epub_scroll_handle.top_item();
                        if let Some(OpenDocState::Epub {
                            chapters,
                            current_chapter,
                            ..
                        }) = this.active_doc_mut()
                        {
                            let clamped = top_ch.min(chapters.len().saturating_sub(1));
                            if *current_chapter != clamped {
                                *current_chapter = clamped;
                                cx.notify();
                            }
                        }
                    }))
                    .children(ch_list.iter().enumerate().map(|(ch_idx, chapter)| {
                        let ch_title = if chapter.title.is_empty() {
                            book_title.clone()
                        } else {
                            chapter.title.clone()
                        };
                        let total_ch = ch_list.len();
                        let blocks_len = chapter.blocks.len();
                        let split_mid = (blocks_len + 1) / 2;

                        let render_block = |b_idx: usize, block: &EpubBlock, cx: &mut Context<Self>| -> AnyElement {
                            match block {
                                EpubBlock::Image { render_image, .. } => {
                                    if let Some(ri) = render_image {
                                        return div()
                                            .my(px(8.0))
                                            .flex()
                                            .justify_center()
                                            .child(img(ri.clone()).max_w_full().rounded(px(6.0)))
                                            .into_any_element();
                                    }
                                    return div().into_any_element();
                                }
                                EpubBlock::Heading { text, .. }
                                | EpubBlock::Paragraph { text }
                                | EpubBlock::Quote { text }
                                | EpubBlock::ListItem { text } => {
                                    let (sz, weight, prefix, left_bar) = match block {
                                        EpubBlock::Heading { level, .. } => {
                                            let mult = if *level <= 1 { 1.38 } else { 1.18 };
                                            (font_size * mult, FontWeight::BOLD, "", false)
                                        }
                                        EpubBlock::Quote { .. } => {
                                            (font_size * 0.96, FontWeight::NORMAL, "", true)
                                        }
                                        EpubBlock::ListItem { .. } => {
                                            (font_size, FontWeight::NORMAL, "• ", false)
                                        }
                                        _ => (font_size, FontWeight::NORMAL, "", false),
                                    };
                                    let display_text = if prefix.is_empty() {
                                        text.clone()
                                    } else {
                                        format!("{prefix}{text}")
                                    };

                                    let selection = epub_selection.as_ref()
                                        .filter(|sel| sel.chapter_idx == ch_idx && sel.block_idx == b_idx)
                                        .map(|sel| (sel.start..sel.end, HighlightStyle {
                                            background_color: Some(p.with_alpha(p.accent, 0.30).into()),
                                            ..Default::default()
                                        }));
                                    let styles = block_annotations.get(&(ch_idx, b_idx)).into_iter()
                                        .flatten().cloned().chain(selection);
                                    let highlights = annotation_view::text_runs(&display_text, styles);
                                    let styled = gpui::StyledText::new(display_text.clone())
                                        .with_highlights(highlights);

                                    let text_layout = styled.layout().clone();
                                    let layout_store = self.epub_block_layouts.clone();
                                    layout_store
                                        .borrow_mut()
                                        .insert((ch_idx, b_idx), (text_layout.clone(), display_text.clone()));

                                    let text_for_left = display_text.clone();
                                    let text_for_right = display_text.clone();
                                    let ch_label = ch_title.clone();

                                    div()
                                        .id(SharedString::from(format!("epub-blk-{ch_idx}-{b_idx}")))
                                        .w_full()
                                        .mb(px(10.0))
                                        .when(left_bar, |el| {
                                            el.pl(px(12.0))
                                                .border_l_2()
                                                .border_color(p.accent)
                                        })
                                        .text_size(px(sz))
                                        .font_weight(weight)
                                        .line_height(relative(line_height))
                                        .when(epub_font != SYSTEM_FONT_VALUE && !epub_font.is_empty(), |el| {
                                            el.font_family(SharedString::from(epub_font.clone()))
                                        })
                                        .cursor_text()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                this.context_menu = None;
                                                let raw_idx = match text_layout.index_for_position(ev.position) {
                                                    Ok(i) | Err(i) => i,
                                                };
                                                let byte_idx = clamp_char_boundary(&text_for_left, raw_idx);
                                                this.epub_drag_selecting = true;
                                                this.epub_anchor_byte = Some(byte_idx);
                                                this.epub_selection = Some(EpubTextSelection {
                                                    automatic: false,
                                                    chapter_idx: ch_idx,
                                                    block_idx: b_idx,
                                                    start: byte_idx,
                                                    end: byte_idx,
                                                    text: String::new(),
                                                });
                                                if let Some(OpenDocState::Epub { current_chapter, .. }) =
                                                    this.active_doc_mut()
                                                {
                                                    *current_chapter = ch_idx;
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                let existing = this.epub_selection.as_ref().filter(|s| {
                                                    !s.automatic && s.chapter_idx == ch_idx && s.block_idx == b_idx
                                                        && !s.text.trim().is_empty()
                                                });
                                                let selected = if let Some(selection) = existing {
                                                    selection.text.trim().to_owned()
                                                } else {
                                                    let range = this.epub_block_layouts.borrow()
                                                        .get(&(ch_idx, b_idx))
                                                        .and_then(|(layout, _)| layout.index_for_position(ev.position).ok())
                                                        .and_then(|i| crate::pdf_engine::word_range(&text_for_right, i));
                                                    let Some(range) = range else {
                                                        this.epub_selection = None;
                                                        this.context_menu = None;
                                                        cx.notify();
                                                        return;
                                                    };
                                                    let token = text_for_right[range.clone()].to_owned();
                                                    this.epub_selection = Some(EpubTextSelection {
                                                        automatic: true,
                                                        chapter_idx: ch_idx,
                                                        block_idx: b_idx,
                                                        start: range.start,
                                                        end: range.end,
                                                        text: token.clone(),
                                                    });
                                                    token
                                                };

                                                if !selected.trim().is_empty() {
                                                    cx.stop_propagation();
                                                    this.annotation_menu = None;
                                                    this.context_menu = Some(SelectionContextMenuState {
                                                        x: f32::from(ev.position.x),
                                                        y: f32::from(ev.position.y),
                                                        selected_text: selected,
                                                        page_or_chapter_label: ch_label.clone(),
                                                    });
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                        .child(styled)
                                        .into_any_element()
                                }
                            }
                        };

                        let sheet_body = if layout_mode == EpubLayoutMode::Dual && blocks_len > 1 {
                            let left_blocks = chapter.blocks[..split_mid]
                                .iter()
                                .enumerate()
                                .map(|(i, b)| render_block(i, b, cx))
                                .collect::<Vec<_>>();
                            let right_blocks = chapter.blocks[split_mid..]
                                .iter()
                                .enumerate()
                                .map(|(i, b)| render_block(split_mid + i, b, cx))
                                .collect::<Vec<_>>();
                            div()
                                .w_full()
                                .flex()
                                .gap(px(32.0))
                                .child(div().flex_1().min_w_0().children(left_blocks))
                                .child(div().flex_1().min_w_0().children(right_blocks))
                                .into_any_element()
                        } else {
                            let all_blocks = chapter
                                .blocks
                                .iter()
                                .enumerate()
                                .map(|(i, b)| render_block(i, b, cx))
                                .collect::<Vec<_>>();
                            div()
                                .w_full()
                                .max_w(px(660.0))
                                .mx_auto()
                                .children(all_blocks)
                                .into_any_element()
                        };

                        div()
                            .id(SharedString::from(format!("epub-sheet-{ch_idx}")))
                            .w_full()
                            .max_w(px(820.0))
                            .flex_shrink_0()
                            .rounded(px(10.0))
                            .px(px(30.0))
                            .py(px(24.0))
                            .bg(paper.bg_color())
                            .text_color(paper.text_color())
                            .border_1()
                            .border_color(paper.border_color())
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .pb(px(10.0))
                                    .mb(px(16.0))
                                    .border_b_1()
                                    .border_color(paper.border_color())
                                    .text_size(px(12.0))
                                    .opacity(0.68)
                                    .child(ch_title.clone())
                                    .child(format!(
                                        "第 {} / {} 章 · 字体可在设置中更改",
                                        ch_idx + 1,
                                        total_ch
                                    )),
                            )
                            .child(sheet_body)
                    })),
            )
            .into_any_element()
    }

    /// Effective UI font: an explicit user choice wins; otherwise pick one
    /// installed font that covers both CJK and Latin glyphs. This avoids
    /// mixed-font fallback, which gives Chinese and English different
    /// ascent/descent and therefore visibly misaligned baselines.
    fn effective_ui_font(&self) -> Option<SharedString> {
        if self.settings.ui_font != SYSTEM_FONT_VALUE && !self.settings.ui_font.is_empty() {
            return Some(SharedString::from(self.settings.ui_font.clone()));
        }

        #[cfg(target_os = "macos")]
        let candidates = ["PingFang SC", "PingFang TC", "Hiragino Sans GB"];
        #[cfg(target_os = "windows")]
        let candidates = ["Microsoft YaHei UI", "Microsoft YaHei", "SimHei"];
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let candidates = [
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "WenQuanYi Micro Hei",
            "Droid Sans Fallback",
        ];

        self.system_fonts
            .iter()
            .find(|font| candidates.iter().any(|c| font.eq_ignore_ascii_case(c)))
            .cloned()
            .map(SharedString::from)
    }

    fn render_ai_workspace(&mut self, maximized: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.palette;
        let window_radius = frame_radius(maximized);
        let active_provider = self.settings.active_provider;
        let visible_providers = self.settings.visible_providers();
        let pill_font = self.effective_ui_font();
        let is_cloud = active_provider.is_cloud();
        let show_webview = is_cloud
            && self.settings_tab.is_none()
            && self.annotation_menu.is_none()
            && !self.annotation_overlay_open();
        let wry_error = self.wry_manager.borrow().last_error.clone();

        div()
            .flex_1()
            .min_w(px(300.0))
            .h_full()
            .min_h_0()
            .bg(p.webview_bg)
            .when(!cfg!(target_os = "macos"), |el| el.rounded_br(window_radius))
            .flex()
            .flex_col()
            // Model bar
            .child(
                div()
                    .h(px(44.0))
                    .flex_shrink_0()
                    .px(px(10.0))
                    .bg(p.chrome_bg)
                    .border_b_1()
                    .border_color(p.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("model-pills-strip")
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .overflow_x_scroll()
                            .children(visible_providers.into_iter().map(|provider| {
                                let active = active_provider == provider;
                                div()
                                    .id(SharedString::from(format!("provider-{}", provider.as_str())))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .h(px(30.0))
                                    .flex_shrink_0()
                                    .px(px(7.0))
                                    .rounded(px(7.0))
                                    .border_1()
                                    .border_color(if active {
                                        p.with_alpha(p.accent, 0.28)
                                    } else {
                                        gpui::transparent_black().into()
                                    })
                                    .bg(if active {
                                        p.card_bg
                                    } else {
                                        gpui::transparent_black().into()
                                    })
                                    .text_size(px(12.5))
                                    .line_height(px(20.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active { p.accent } else { p.soft_ink })
                                    .when_some(pill_font.clone(), |el, font| el.font_family(font))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.soft_accent).text_color(p.ink))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_provider(provider, cx);
                                    }))
                                    .child(provider.label())
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_shrink_0()
                            .when(!self.cloud_notice.is_empty(), |el| {
                                el.child(
                                    div()
                                        .max_w(px(190.0))
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded(px(6.0))
                                        .bg(p.soft_accent)
                                        .text_color(p.accent)
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate()
                                        .child(self.cloud_notice.clone()),
                                )
                            })
                            .when(is_cloud, |el| {
                                let active_logged_in = self
                                    .wry_manager
                                    .borrow()
                                    .is_provider_logged_in(active_provider);
                                let login_btn = if active_logged_in {
                                    div()
                                        .id("wv-login-btn")
                                        .size(px(28.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .opacity(0.45)
                                        .cursor_default()
                                        .tooltip(|_window, cx| UpwardTooltip::build("已登录", cx))
                                        .child(
                                            gpui::svg()
                                                .size(px(18.0))
                                                .text_color(p.muted)
                                                .path("icons/phosphor-regular/sign-in.svg"),
                                        )
                                        .into_any_element()
                                } else {
                                    self.wv_mini_btn(
                                        "wv-login-btn",
                                        "icons/phosphor-regular/sign-in.svg",
                                        "登录",
                                        cx.listener(move |this, _, _, cx| {
                                            let mgr = this.wry_manager.clone();
                                            let res = WryProviderManager::open_login_window(
                                                &mgr,
                                                active_provider,
                                                cx,
                                            );
                                            if let Err(err) = res {
                                                this.set_cloud_notice(err, cx);
                                            }
                                        }),
                                    )
                                    .into_any_element()
                                };
                                el.child(login_btn).child(self.wv_mini_btn(
                                    "wv-reload-btn",
                                    "icons/phosphor-regular/arrow-clockwise.svg",
                                    "刷新",
                                    cx.listener(move |this, _, _, cx| {
                                        let _ = this
                                            .wry_manager
                                            .borrow()
                                            .reload_provider(active_provider);
                                        this.set_cloud_notice("已刷新页面".into(), cx);
                                    }),
                                ))
                            })
                            .when(!is_cloud, |el| {
                                el.child(self.wv_mini_btn(
                                    "local-settings-btn",
                                    "icons/phosphor-regular/gear-six.svg",
                                    "模型设置",
                                    cx.listener(|this, _, window, cx| {
                                        this.open_settings(SettingsTab::Ai, window, cx);
                                    }),
                                ))
                                .child(self.wv_mini_btn(
                                    "local-clear-btn",
                                    "icons/phosphor-regular/trash.svg",
                                    "清空对话",
                                    cx.listener(|this, _, _, cx| {
                                        this.stop_local_generation(cx);
                                        this.local_messages.clear();
                                        cx.notify();
                                    }),
                                ))
                            }),
                    ),
            )
            // Body: Cloud Wry Child WebView OR Local LLM Chat UI
            .child(if is_cloud {
                div()
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .relative()
                    .child(WryWebViewSlot {
                        manager: self.wry_manager.clone(),
                        active_provider,
                        visible: show_webview,
                        background_color: p.webview_bg,
                        bottom_right_radius: window_radius,
                    })
                    .when_some(wry_error, |el, err| {
                        el.child(
                            div()
                                .p(px(24.0))
                                .text_size(px(13.5))
                                .text_color(rgb(0xdb5d6b))
                                .child(err),
                        )
                    })
                    .into_any_element()
            } else {
                self.render_local_llm_view(cx).into_any_element()
            })
    }

    fn wv_mini_btn(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let p = &self.palette;
        div()
            .id(id)
            .size(px(28.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.0))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(|s| s.bg(p.soft_accent).text_color(p.ink))
            .on_click(on_click)
            .tooltip(move |_window, cx| UpwardTooltip::build(label, cx))
            .child(gpui::svg().size(px(18.0)).text_color(p.soft_ink).path(icon))
    }

    fn render_local_llm_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.palette;
        let model_name = self.settings.local_model.clone();
        let composer_h = self.composer_height;
        let busy = self.local_generation.is_some();
        let has_input = !self.composer_input.read(cx).value().trim().is_empty();

        div()
            .flex_1()
            .min_h_0()
            .size_full()
            .flex()
            .flex_col()
            // Scrollable Messages Area
            .child(
                div()
                    .id("local-chat-scroll")
                    .track_scroll(&self.local_chat_scroll_handle)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .px(px(14.0))
                    .my(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .vertical_scrollbar(&self.local_chat_scroll_handle)
                    .when(self.local_messages.is_empty(), |el| {
                        el.child(
                            div()
                                .my_auto()
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(gpui::svg().size(px(36.0)).text_color(p.accent)
                                    .path("icons/phosphor-regular/chats-circle.svg"))
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.ink)
                                        .child(model_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(p.soft_ink)
                                        .text_center()
                                        .line_height(relative(1.6))
                                        .child("直接输入问题，或在文档中选中文字后右键提问。"),
                                ),
                        )
                    })
                    .children(self.local_messages.iter().map(|msg| {
                        if msg.is_user {
                            div()
                                .w_full()
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .max_w(relative(0.92))
                                        .px(px(12.0))
                                        .py(px(9.0))
                                        .rounded(px(12.0))
                                        .rounded_br(px(3.0))
                                        .bg(p.soft_accent)
                                        .border_1()
                                        .border_color(p.with_alpha(p.accent, 0.25))
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.0))
                                        .when_some(msg.command_label.clone(), |el, label| {
                                            el.child(
                                                div().flex().child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.0))
                                                        .rounded(px(5.0))
                                                        .bg(p.accent)
                                                        .text_color(p.on_accent)
                                                        .text_size(px(11.0))
                                                        .font_weight(FontWeight::BOLD)
                                                        .child(label),
                                                ),
                                            )
                                        })
                                        .when_some(msg.image_render.clone(), |el, ri| {
                                            el.child(
                                                img(ri)
                                                    .max_w_full()
                                                    .max_h(px(140.0))
                                                    .rounded(px(6.0)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .line_height(relative(1.5))
                                                .text_color(p.ink)
                                                .child(msg.content.clone()),
                                        ),
                                )
                                .into_any_element()
                        } else {
                            let msg_id = msg.id.clone();
                            let reply_text = msg.content.clone();
                            let is_copied = self.copied_msg_id.as_deref() == Some(msg_id.as_str());
                            div()
                                .w_full()
                                .flex_shrink_0()
                                .px(px(13.0))
                                .py(px(11.0))
                                .rounded(px(12.0))
                                .rounded_tl(px(4.0))
                                .bg(p.card_bg)
                                .border_1()
                                .border_color(p.line)
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(p.accent)
                                                .child(model_name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .when(msg.stopped, |meta| {
                                                    meta.child(div().text_size(px(12.0)).text_color(p.muted).child("已停止"))
                                                })
                                                .when_some(msg.tokens_per_sec, |meta, tps| {
                                                    meta.child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(p.muted)
                                                            .child(format!("{tps:.1} tok/s")),
                                                    )
                                                })
                                                .when(!reply_text.is_empty(), |meta| {
                                                    let copy_id = SharedString::from(format!("copy-{msg_id}"));
                                                    let msg_id_c = msg_id.clone();
                                                    let reply_c = reply_text.clone();
                                                    meta.child(
                                                        div()
                                                            .id(copy_id)
                                                            .px(px(7.0))
                                                            .py(px(2.0))
                                                            .rounded(px(5.0))
                                                            .border_1()
                                                            .border_color(p.line)
                                                            .text_size(px(11.5))
                                                            .text_color(p.soft_ink)
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(p.soft_accent))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                                    reply_c.clone(),
                                                                ));
                                                                this.copied_msg_id = Some(msg_id_c.clone());
                                                                cx.notify();
                                                            }))
                                                            .child(if is_copied { "✓ 已复制" } else { "复制" }),
                                                    )
                                                }),
                                        ),
                                )
                                .child(if let Some(err) = &msg.error {
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(rgb(0xdb5d6b))
                                        .child(err.clone())
                                        .into_any_element()
                                } else {
                                    let body = if msg.content.is_empty() && msg.streaming {
                                        "正在思考…".to_string()
                                    } else if msg.streaming {
                                        format!("{} ▍", msg.content)
                                    } else {
                                        msg.content.clone()
                                    };
                                    div()
                                        .text_size(px(13.5))
                                        .line_height(relative(1.65))
                                        .text_color(p.ink)
                                        .child(body)
                                        .into_any_element()
                                })
                                .into_any_element()
                        }
                    })),
            )
            // Draggable Horizontal Composer Resizer
            .child(
                div()
                    .id("composer-resizer")
                    .h(px(8.0))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::ResizeRow)
                    .hover(|s| s.bg(p.with_alpha(p.accent, 0.16)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, _| {
                            this.dragging_composer = true;
                            this.composer_drag_start_y = f32::from(ev.position.y);
                            this.composer_drag_start_h = this.composer_height;
                        }),
                    )
                    .child(
                        div()
                            .w(px(42.0))
                            .h(px(3.0))
                            .rounded_full()
                            .bg(p.with_alpha(p.accent, 0.45)),
                    ),
            )
            .child(
                div()
                    .id("local-composer-wrap")
                    .mx(px(12.0))
                    .mb(px(12.0))
                    .h(px(composer_h - 12.0))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .rounded(px(16.0))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.with_alpha(p.accent, 0.32))
                    .shadow_sm()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                                if ev.keystroke.key == "enter" && !ev.keystroke.modifiers.shift {
                                    cx.stop_propagation();
                                    this.submit_local_composer(window, cx);
                                } else if ev.keystroke.key == "enter" && ev.keystroke.modifiers.shift {
                                    cx.stop_propagation();
                                    this.composer_input.update(cx, |state, cx| {
                                        state.insert("\n", window, cx);
                                    });
                                }
                            }))
                            .child(Input::new(&self.composer_input).appearance(false).h_full()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_between()
                            .pl(px(12.0))
                            .pr(px(8.0))
                            .pb(px(8.0))
                            .gap(px(6.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .child(if busy { "正在生成…" } else { "Enter 发送 · Shift+Enter 换行" }),
                            )
                            .child(
                                div()
                                    .id("local-send-btn")
                                    .size(px(34.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(if busy { p.ink } else { p.accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip(move |window, cx| {
                                        gpui_component::tooltip::Tooltip::new(
                                            if busy { "停止生成" } else { "发送" },
                                        ).build(window, cx)
                                    })
                                    .when(!busy && !has_input, |el| el.opacity(0.42))
                                    .when(busy || has_input, |el| {
                                        el.cursor_pointer()
                                            .hover(|s| s.opacity(0.85))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if busy {
                                                    this.stop_local_generation(cx);
                                                } else {
                                                    this.submit_local_composer(window, cx);
                                                }
                                            }))
                                    })
                                    .child(
                                        gpui::svg()
                                            .size(px(20.0))
                                            .text_color(if busy { p.card_bg } else { p.on_accent })
                                            .path(if busy {
                                                "icons/phosphor-regular/stop.svg"
                                            } else {
                                                "icons/phosphor-regular/arrow-up.svg"
                                            }),
                                    ),
                            ),
                    ),
            )
    }

    fn render_context_menu(
        &self,
        menu: &SelectionContextMenuState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = &self.palette;
        let vp = window.viewport_size();
        let ratio = if self.right_panel_open() {
            self.split_ratio
        } else {
            1.0
        };
        let reader_width = (f32::from(self.split_container_bounds.size.width) * ratio).max(320.0);
        let left = menu.x.min(reader_width - 268.0).max(8.0);
        let top = menu.y.min((f32::from(vp.height) - 290.0).max(48.0)).max(48.0);
        let char_count = menu.selected_text.chars().count();

        div()
            .id("floating-ctx-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(260.0))
            .max_h(px((f32::from(vp.height) - top - 8.0).max(80.0)))
            .overflow_x_hidden()
            .overflow_y_scroll()
            .occlude()
            .p(px(5.0))
            .rounded(px(10.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.with_alpha(p.accent, 0.30))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.render_annotation_actions(cx))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px(px(8.0))
                    .pt(px(4.0))
                    .pb(px(5.0))
                    .mb(px(3.0))
                    .border_b_1()
                    .border_color(p.line)
                    .text_size(px(11.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.accent)
                    .child("发送选中内容至右侧 AI")
                    .child(format!("{char_count} 字")),
            )
            .children(self.settings.context_commands.iter().map(|cmd| {
                let cmd_clone = cmd.clone();
                let label = format!("{} {}", cmd.icon, cmd.label);
                let shortcut = cmd.shortcut.clone();
                div()
                    .id(SharedString::from(format!("ctx-{}", cmd.id)))
                    .w_full()
                    .flex_shrink_0()
                    .px(px(9.0))
                    .py(px(7.0))
                    .rounded(px(7.0))
                    .bg(p.card_bg)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .cursor_pointer()
                    .hover(|s| s.bg(p.accent).text_color(p.on_accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_context_command(&cmd_clone, cx);
                    }))
                    .child(label)
                    .when_some(shortcut, |el, kbd| {
                        el.child(div().text_size(px(11.0)).opacity(0.72).child(kbd))
                    })
            }))
    }

    fn render_settings_modal(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette.clone();
        let active_theme_label = if self.settings.use_custom_accent {
            self.settings.custom_accent_hex.to_uppercase()
        } else {
            AURORA_THEMES
                .iter()
                .find(|t| t.id == self.settings.theme)
                .map(|t| t.label.to_string())
                .unwrap_or_else(|| "极光青".into())
        };

        div()
            .id("modal-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .p(px(20.0))
            .bg(rgba_bg(15, 32, 39, 0.42))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_settings(cx);
                }),
            )
            .child(
                div()
                    .id("settings-modal-card")
                    .w(px(900.0))
                    .max_w_full()
                    .max_h(relative(0.90))
                    .rounded(px(16.0))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.with_alpha(p.accent, 0.25))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // Modal Header
                    .child(
                        div()
                            .px(px(18.0))
                            .py(px(12.0))
                            .border_b_1()
                            .border_color(p.line)
                            .bg(p.with_alpha(p.accent, 0.05))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(img("aurora.svg").size(px(22.0)).rounded(px(6.0)))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.ink)
                                            .child("AuroraPDF 偏好设置"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .p(px(3.0))
                                    .rounded(px(10.0))
                                    .bg(p.with_alpha(p.accent, 0.09))
                                    .border_1()
                                    .border_color(p.line)
                                    .child(self.modal_tab_btn(
                                        "tab-appearance",
                                        "外观与字体",
                                        tab == SettingsTab::Appearance,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_settings(SettingsTab::Appearance, window, cx);
                                        }),
                                    ))
                                    .child(self.modal_tab_btn(
                                        "tab-ai",
                                        "AI 凭证与菜单",
                                        tab == SettingsTab::Ai,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_settings(SettingsTab::Ai, window, cx);
                                        }),
                                    ))
                                    .child(self.modal_tab_btn(
                                        "tab-about",
                                        "软件信息与版权",
                                        tab == SettingsTab::About,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_settings(SettingsTab::About, window, cx);
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .id("modal-close-btn")
                                    .size(px(28.0))
                                    .rounded(px(8.0))
                                    .bg(p.with_alpha(p.accent, 0.10))
                                    .text_color(p.ink)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.soft_accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_settings(cx);
                                    }))
                                    .child("✕"),
                            ),
                    )
                    // Modal Body
                    .child(
                        div()
                            .id("settings-modal-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(18.0))
                            .py(px(16.0))
                            .child(match tab {
                                SettingsTab::Appearance => {
                                    self.render_settings_appearance(&active_theme_label, cx)
                                }
                                SettingsTab::Ai => self.render_settings_ai(window, cx),
                                SettingsTab::About => self.render_settings_about(cx),
                            }),
                    ),
            )
    }

    fn modal_tab_btn(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let p = &self.palette;
        div()
            .id(id)
            .px(px(12.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .bg(if active {
                p.card_bg
            } else {
                gpui::transparent_black().into()
            })
            .text_size(px(13.0))
            .font_weight(FontWeight::BOLD)
            .text_color(if active { p.accent } else { p.soft_ink })
            .cursor_pointer()
            .on_click(on_click)
            .child(label)
    }

    fn cfg_card(&self) -> gpui::Div {
        let p = &self.palette;
        div()
            .flex_1()
            .min_w(px(260.0))
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(p.card_bg.blend(p.with_alpha(p.accent, 0.045)))
            .border_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .gap(px(10.0))
    }

    fn render_settings_appearance(
        &mut self,
        active_theme_label: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &self.palette;
        let ui_font_label = if self.settings.ui_font == SYSTEM_FONT_VALUE {
            "系统默认".to_string()
        } else {
            self.settings.ui_font.clone()
        };
        let epub_font = self.settings.epub_font.clone();
        let epub_font_label = epub_font.clone();
        let ui_scale_pct = (self.settings.ui_scale * 100.0).round() as i32;
        let epub_fs = self.settings.epub_font_size;
        let epub_lh = self.settings.epub_line_height;

        div()
            .flex()
            .gap(px(14.0))
            // Left column: Theme & UI font
            .child(
                self.cfg_card()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("🎨 主题颜色"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .child(active_theme_label.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(4.0))
                            .children(AURORA_THEMES.iter().map(|theme| {
                                let selected =
                                    !self.settings.use_custom_accent && self.settings.theme == theme.id;
                                let (r, g, b) = parse_hex_rgb(theme.color).unwrap_or((52, 142, 155));
                                let swatch_color = rgb_u8(r, g, b);
                                let tid = theme.id;
                                div()
                                    .id(SharedString::from(format!("swatch-{}", theme.label)))
                                    .w(px(40.0))
                                    .py(px(4.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(if selected {
                                        p.with_alpha(p.accent, 0.35)
                                    } else {
                                        gpui::transparent_black().into()
                                    })
                                    .bg(if selected {
                                        p.soft_accent
                                    } else {
                                        gpui::transparent_black().into()
                                    })
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(3.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.settings.theme = tid;
                                        this.settings.use_custom_accent = false;
                                        this.apply_settings_change(cx);
                                    }))
                                    .child(
                                        div()
                                            .size(px(18.0))
                                            .rounded(px(6.0))
                                            .bg(swatch_color)
                                            .border_1()
                                            .border_color(rgb(0xffffff)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(if selected { p.ink } else { p.muted })
                                            .font_weight(if selected {
                                                FontWeight::BOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .child(theme.label),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(9.0))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(p.ink)
                                    .child("自定义主题主色 (Hex)"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .size(px(20.0))
                                            .rounded(px(6.0))
                                            .bg(p.accent)
                                            .border_1()
                                            .border_color(p.line),
                                    )
                                    .child(
                                        div()
                                            .w(px(96.0))
                                            .child(Input::new(&self.custom_hex_input).bg(p.card_bg)),
                                    ),
                            ),
                    )
                    // UI Font selector
                    .child(
                        div()
                            .p(px(9.0))
                            .rounded(px(9.0))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child("软件 UI 字体（系统字体）")
                                    .child(
                                        div()
                                            .text_color(p.muted)
                                            .child(ui_font_label.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .id("ui-font-trigger")
                                    .h(px(32.0))
                                    .px(px(9.0))
                                    .rounded(px(7.0))
                                    .border_1()
                                    .border_color(p.with_alpha(p.accent, 0.25))
                                    .bg(p.card_bg.blend(p.with_alpha(p.accent, 0.04)))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(13.0))
                                    .text_color(p.ink)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui_font_dropdown_open = !this.ui_font_dropdown_open;
                                        this.epub_font_dropdown_open = false;
                                        if this.ui_font_dropdown_open {
                                            let active_ix = if this.settings.ui_font
                                                == SYSTEM_FONT_VALUE
                                            {
                                                0
                                            } else {
                                                this.system_fonts
                                                    .iter()
                                                    .position(|f| f == &this.settings.ui_font)
                                                    .map(|i| i + 1)
                                                    .unwrap_or(0)
                                            };
                                            this.ui_font_scroll_handle
                                                .scroll_to_item(active_ix, ScrollStrategy::Center);
                                        }
                                        cx.notify();
                                    }))
                                    .child(ui_font_label)
                                    .child("▾"),
                            )
                            .when(self.ui_font_dropdown_open, |el| {
                                let item_count = self.system_fonts.len() + 1;
                                let entity = cx.entity().clone();
                                el.child(
                                    div()
                                        .id("ui-font-list-wrap")
                                        .h(px(164.0))
                                        .w_full()
                                        .flex_shrink_0()
                                        .relative()
                                        .overflow_hidden()
                                        .occlude()
                                        .rounded(px(7.0))
                                        .border_1()
                                        .border_color(p.line)
                                        .bg(p.card_bg)
                                        .shadow_sm()
                                        .child(
                                            uniform_list("ui-font-list", item_count, move |range, _window, cx| {
                                                let (card_bg, active_bg, accent, ink, rows) = {
                                                    let app = entity.read(cx);
                                                    let p = &app.palette;
                                                    let active_bg = p.card_bg.blend(p.soft_accent);
                                                    let rows: Vec<_> = range
                                                        .map(|ix| {
                                                            if ix == 0 {
                                                                (
                                                                    ix,
                                                                    SharedString::from("系统默认"),
                                                                    SYSTEM_FONT_VALUE.to_string(),
                                                                    app.settings.ui_font
                                                                        == SYSTEM_FONT_VALUE,
                                                                )
                                                            } else {
                                                                let fname =
                                                                    &app.system_fonts[ix - 1];
                                                                (
                                                                    ix,
                                                                    SharedString::from(fname.clone()),
                                                                    fname.clone(),
                                                                    app.settings.ui_font == *fname,
                                                                )
                                                            }
                                                        })
                                                        .collect();
                                                    (p.card_bg, active_bg, p.accent, p.ink, rows)
                                                };
                                                rows.into_iter()
                                                    .map(|(ix, label, value, active)| {
                                                        let entity_click = entity.clone();
                                                        div()
                                                            .h(px(30.0))
                                                            .w_full()
                                                            .pb(px(2.0))
                                                            .bg(card_bg)
                                                            .child(
                                                                div()
                                                                    .id(("ui-f", ix))
                                                                    .h(px(28.0))
                                                                    .w_full()
                                                                    .px(px(8.0))
                                                                    .rounded(px(5.0))
                                                                    .bg(if active {
                                                                        active_bg
                                                                    } else {
                                                                        card_bg
                                                                    })
                                                                    .flex()
                                                                    .items_center()
                                                                    .overflow_hidden()
                                                                    .whitespace_nowrap()
                                                                    .truncate()
                                                                    .text_size(px(12.5))
                                                                    .text_color(if active {
                                                                        accent
                                                                    } else {
                                                                        ink
                                                                    })
                                                                    .font_weight(if active {
                                                                        FontWeight::BOLD
                                                                    } else {
                                                                        FontWeight::NORMAL
                                                                    })
                                                                    .cursor_pointer()
                                                                    .hover(move |s| s.bg(active_bg))
                                                                    .on_click(move |_, _, cx| {
                                                                        entity_click.update(
                                                                            cx,
                                                                            |this, cx| {
                                                                                this.settings
                                                                                    .ui_font =
                                                                                    value.clone();
                                                                                this.ui_font_dropdown_open =
                                                                                    false;
                                                                                this.apply_settings_change(
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        );
                                                                    })
                                                                    .child(label),
                                                            )
                                                    })
                                                    .collect()
                                            })
                                            .size_full()
                                            .bg(p.card_bg)
                                            .p(px(4.0))
                                            .pr(px(12.0))
                                            .track_scroll(self.ui_font_scroll_handle.clone()),
                                        )
                                        .vertical_scrollbar(&self.ui_font_scroll_handle),
                                )
                            }),
                    )
                    // UI Scale Stepper
                    .child(self.stepper_box(
                        "界面缩放",
                        format!("{ui_scale_pct}%"),
                        "ui-scale-dec",
                        "ui-scale-inc",
                        cx.listener(|this, _, _, cx| {
                            this.settings.ui_scale = (this.settings.ui_scale - 0.05).max(0.85);
                            this.apply_settings_change(cx);
                        }),
                        cx.listener(|this, _, _, cx| {
                            this.settings.ui_scale = (this.settings.ui_scale + 0.05).min(1.25);
                            this.apply_settings_change(cx);
                        }),
                    )),
            )
            // Right column: EPUB font & typography
            .child(
                self.cfg_card()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("📖 EPUB 电子书排版与系统字体"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .child(format!("{}px", epub_fs.round() as i32)),
                            ),
                    )
                    .child(
                        div()
                            .p(px(9.0))
                            .rounded(px(9.0))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child("EPUB 阅读字体（从系统字体选择）"),
                            )
                            .child(
                                div()
                                    .id("epub-font-trigger")
                                    .h(px(32.0))
                                    .px(px(9.0))
                                    .rounded(px(7.0))
                                    .border_1()
                                    .border_color(p.with_alpha(p.accent, 0.25))
                                    .bg(p.card_bg.blend(p.with_alpha(p.accent, 0.04)))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(13.0))
                                    .text_color(p.ink)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.epub_font_dropdown_open =
                                            !this.epub_font_dropdown_open;
                                        this.ui_font_dropdown_open = false;
                                        if this.epub_font_dropdown_open {
                                            let active_ix = if this.settings.epub_font
                                                == "Songti SC"
                                            {
                                                0
                                            } else {
                                                this.system_fonts
                                                    .iter()
                                                    .position(|f| f == &this.settings.epub_font)
                                                    .map(|i| i + 1)
                                                    .unwrap_or(0)
                                            };
                                            this.epub_font_scroll_handle
                                                .scroll_to_item(active_ix, ScrollStrategy::Center);
                                        }
                                        cx.notify();
                                    }))
                                    .child(epub_font_label.clone())
                                    .child("▾"),
                            )
                            .when(self.epub_font_dropdown_open, |el| {
                                let item_count = self.system_fonts.len() + 1;
                                let entity = cx.entity().clone();
                                el.child(
                                    div()
                                        .id("epub-font-list-wrap")
                                        .h(px(164.0))
                                        .w_full()
                                        .flex_shrink_0()
                                        .relative()
                                        .overflow_hidden()
                                        .occlude()
                                        .rounded(px(7.0))
                                        .border_1()
                                        .border_color(p.line)
                                        .bg(p.card_bg)
                                        .shadow_sm()
                                        .child(
                                            uniform_list("epub-font-list", item_count, move |range, _window, cx| {
                                                let (card_bg, active_bg, accent, ink, rows) = {
                                                    let app = entity.read(cx);
                                                    let p = &app.palette;
                                                    let active_bg = p.card_bg.blend(p.soft_accent);
                                                    let rows: Vec<_> = range
                                                        .map(|ix| {
                                                            if ix == 0 {
                                                                (
                                                                    ix,
                                                                    SharedString::from(
                                                                        "默认学术衬线 (Songti SC)",
                                                                    ),
                                                                    "Songti SC".to_string(),
                                                                    app.settings.epub_font
                                                                        == "Songti SC",
                                                                )
                                                            } else {
                                                                let fname =
                                                                    &app.system_fonts[ix - 1];
                                                                (
                                                                    ix,
                                                                    SharedString::from(fname.clone()),
                                                                    fname.clone(),
                                                                    app.settings.epub_font == *fname,
                                                                )
                                                            }
                                                        })
                                                        .collect();
                                                    (p.card_bg, active_bg, p.accent, p.ink, rows)
                                                };
                                                rows.into_iter()
                                                    .map(|(ix, label, value, active)| {
                                                        let entity_click = entity.clone();
                                                        div()
                                                            .h(px(30.0))
                                                            .w_full()
                                                            .pb(px(2.0))
                                                            .bg(card_bg)
                                                            .child(
                                                                div()
                                                                    .id(("epub-f", ix))
                                                                    .h(px(28.0))
                                                                    .w_full()
                                                                    .px(px(8.0))
                                                                    .rounded(px(5.0))
                                                                    .bg(if active {
                                                                        active_bg
                                                                    } else {
                                                                        card_bg
                                                                    })
                                                                    .flex()
                                                                    .items_center()
                                                                    .overflow_hidden()
                                                                    .whitespace_nowrap()
                                                                    .truncate()
                                                                    .text_size(px(12.5))
                                                                    .text_color(if active {
                                                                        accent
                                                                    } else {
                                                                        ink
                                                                    })
                                                                    .font_weight(if active {
                                                                        FontWeight::BOLD
                                                                    } else {
                                                                        FontWeight::NORMAL
                                                                    })
                                                                    .cursor_pointer()
                                                                    .hover(move |s| s.bg(active_bg))
                                                                    .on_click(move |_, _, cx| {
                                                                        entity_click.update(
                                                                            cx,
                                                                            |this, cx| {
                                                                                this.settings
                                                                                    .epub_font =
                                                                                    value.clone();
                                                                                this.epub_font_dropdown_open =
                                                                                    false;
                                                                                this.apply_settings_change(
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        );
                                                                    })
                                                                    .child(label),
                                                            )
                                                    })
                                                    .collect()
                                            })
                                            .size_full()
                                            .bg(p.card_bg)
                                            .p(px(4.0))
                                            .pr(px(12.0))
                                            .track_scroll(self.epub_font_scroll_handle.clone()),
                                        )
                                        .vertical_scrollbar(&self.epub_font_scroll_handle),
                                )
                            }),
                    )
                    .child(self.stepper_box(
                        "正文字号",
                        format!("{} px", epub_fs.round() as i32),
                        "epub-size-dec",
                        "epub-size-inc",
                        cx.listener(|this, _, _, cx| {
                            this.settings.epub_font_size =
                                (this.settings.epub_font_size - 1.0).max(13.0);
                            this.apply_settings_change(cx);
                        }),
                        cx.listener(|this, _, _, cx| {
                            this.settings.epub_font_size =
                                (this.settings.epub_font_size + 1.0).min(24.0);
                            this.apply_settings_change(cx);
                        }),
                    ))
                    .child(self.stepper_box(
                        "行间距",
                        format!("{epub_lh:.2}"),
                        "epub-lh-dec",
                        "epub-lh-inc",
                        cx.listener(|this, _, _, cx| {
                            this.settings.epub_line_height =
                                (this.settings.epub_line_height - 0.05).max(1.45);
                            this.apply_settings_change(cx);
                        }),
                        cx.listener(|this, _, _, cx| {
                            this.settings.epub_line_height =
                                (this.settings.epub_line_height + 0.05).min(2.10);
                            this.apply_settings_change(cx);
                        }),
                    ))
                    .child(
                        div()
                            .px(px(11.0))
                            .py(px(9.0))
                            .rounded(px(9.0))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.with_alpha(p.accent, 0.28))
                            .text_size(px(epub_fs.min(18.0)))
                            .line_height(relative(epub_lh))
                            .when(epub_font != SYSTEM_FONT_VALUE && !epub_font.is_empty(), |el| {
                                el.font_family(SharedString::from(epub_font))
                            })
                            .text_color(p.ink)
                            .child("EPUB 实时排版预览：Linearizability guarantees that every read returns the most recent completed write. 极光阅读，静谧专注。"),
                    ),
            )
            .into_any_element()
    }

    fn font_option_row(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<SharedString>,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let p = &self.palette;
        let active_bg = p.card_bg.blend(p.soft_accent);
        div()
            .id(id.into())
            .w_full()
            .flex_shrink_0()
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(5.0))
            .bg(if active { active_bg } else { p.card_bg })
            .overflow_hidden()
            .whitespace_nowrap()
            .truncate()
            .text_size(px(12.5))
            .text_color(if active { p.accent } else { p.ink })
            .font_weight(if active {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            })
            .cursor_pointer()
            .hover(move |s| s.bg(active_bg))
            .on_click(on_click)
            .child(label.into())
            .into_any_element()
    }

    fn stepper_box(
        &self,
        title: &'static str,
        value_label: String,
        dec_id: &'static str,
        inc_id: &'static str,
        on_dec: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
        on_inc: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let p = &self.palette;
        div()
            .p(px(9.0))
            .rounded(px(9.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.line)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.ink)
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(self.mini_btn(dec_id, "−", false, on_dec))
                    .child(
                        div()
                            .min_w(px(52.0))
                            .text_center()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.accent)
                            .child(value_label),
                    )
                    .child(self.mini_btn(inc_id, "+", false, on_inc)),
            )
    }

    fn mini_btn(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<SharedString>,
        muted: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let p = &self.palette;
        div()
            .id(id.into())
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(p.line)
            .bg(if muted {
                gpui::transparent_black().into()
            } else {
                p.soft_accent
            })
            .text_size(px(11.5))
            .font_weight(FontWeight::BOLD)
            .text_color(if muted { p.muted } else { p.accent })
            .cursor_pointer()
            .hover(|s| s.bg(p.with_alpha(p.accent, 0.22)))
            .on_click(on_click)
            .child(label.into())
            .into_any_element()
    }

    fn render_settings_ai(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.palette;
        let local_kind = self.settings.local_kind;
        let ping_res = self.ping_result.clone();
        let model_label = self.settings.local_model.clone();

        div()
            .flex()
            .gap(px(14.0))
            // Left Column: Cloud Credentials & Local LLM
            .child(
                self.cfg_card()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("🔐 云端 LLM 登录凭证"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .children(self.sessions.iter().map(|item| {
                                let pid = item.id;
                                let logged_in = item.logged_in;
                                let label = item.label.clone();
                                let enabled = self.settings.is_provider_enabled(pid);
                                let login_control: AnyElement = if logged_in {
                                    div()
                                        .id(SharedString::from(format!("login-{}", item.id_str)))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(p.line)
                                        .bg(p.card_bg.blend(p.with_alpha(p.accent, 0.06)))
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.muted)
                                        .opacity(0.68)
                                        .cursor_default()
                                        .child("已登录")
                                        .into_any_element()
                                } else {
                                    self.mini_btn(
                                        SharedString::from(format!("login-{}", item.id_str)),
                                        "登录",
                                        false,
                                        cx.listener(move |this, _, _, cx| {
                                            let mgr = this.wry_manager.clone();
                                            let _ = WryProviderManager::open_login_window(
                                                &mgr, pid, cx,
                                            );
                                            this.sessions =
                                                this.wry_manager.borrow().get_sessions();
                                            cx.notify();
                                        }),
                                    )
                                };
                                div()
                                    .w_full()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(9.0))
                                    .bg(p.card_bg)
                                    .border_1()
                                    .border_color(p.line)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(6.0))
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.ink)
                                            .child(
                                                div()
                                                    .size(px(6.0))
                                                    .rounded_full()
                                                    .bg(if logged_in {
                                                        rgb(0x22c55e)
                                                    } else {
                                                        rgb(0xf59e0b)
                                                    }),
                                            )
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .flex_shrink_0()
                                            .child(self.mini_btn(
                                                SharedString::from(format!("toggle-{}", item.id_str)),
                                                if enabled { "显示中" } else { "已隐藏" },
                                                !enabled,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.settings.set_provider_enabled(
                                                        pid,
                                                        !this.settings.is_provider_enabled(pid),
                                                    );
                                                    // 若当前选中的是被隐藏的模型，回退到首个可见项。
                                                    if !this
                                                        .settings
                                                        .is_provider_enabled(this.settings.active_provider)
                                                    {
                                                        this.settings.active_provider = this
                                                            .settings
                                                            .visible_providers()
                                                            .into_iter()
                                                            .next()
                                                            .unwrap_or(ProviderId::Local);
                                                        if !this.settings.active_provider.is_cloud() {
                                                            this.wry_manager.borrow_mut().hide_all();
                                                        }
                                                    }
                                                    this.apply_settings_change(cx);
                                                }),
                                            ))
                                            .child(login_control)
                                            .child(self.mini_btn(
                                                SharedString::from(format!("clear-{}", item.id_str)),
                                                "清除",
                                                true,
                                                cx.listener(move |this, _, _, cx| {
                                                    let mgr = this.wry_manager.clone();
                                                    let _ = WryProviderManager::clear_session(
                                                        &mgr, pid, cx,
                                                    );
                                                    this.sessions =
                                                        this.wry_manager.borrow().get_sessions();
                                                    cx.notify();
                                                }),
                                            )),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .mt(px(6.0))
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("🦙 本地 LLM 服务 (Ollama / llama.cpp)"),
                            )
                            .child(self.mini_btn(
                                "test-local-btn",
                                "测试连接",
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.test_local_connection_ui(window, cx);
                                }),
                            )),
                    )
                    // Kind Switch
                    .child(
                        div()
                            .p(px(3.0))
                            .rounded(px(8.0))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .gap(px(4.0))
                            .child(self.kind_btn(
                                "kind-ollama",
                                "Ollama",
                                local_kind == LocalEndpointKind::Ollama,
                                cx.listener(|this, _, window, cx| {
                                    this.settings.local_kind = LocalEndpointKind::Ollama;
                                    if this.settings.local_base_url == "http://127.0.0.1:8080/v1" {
                                        this.settings.local_base_url =
                                            "http://127.0.0.1:11434".into();
                                        this.local_base_url_input.update(cx, |s, cx| {
                                            s.set_value(
                                                this.settings.local_base_url.clone(),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                    this.apply_settings_change(cx);
                                    this.refresh_local_models(cx);
                                }),
                            ))
                            .child(self.kind_btn(
                                "kind-llamacpp",
                                "llama.cpp (OpenAI 兼容)",
                                local_kind == LocalEndpointKind::Llamacpp,
                                cx.listener(|this, _, window, cx| {
                                    this.settings.local_kind = LocalEndpointKind::Llamacpp;
                                    if this.settings.local_base_url == "http://127.0.0.1:11434" {
                                        this.settings.local_base_url =
                                            "http://127.0.0.1:8080/v1".into();
                                        this.local_base_url_input.update(cx, |s, cx| {
                                            s.set_value(
                                                this.settings.local_base_url.clone(),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                    this.apply_settings_change(cx);
                                    this.refresh_local_models(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.soft_ink)
                            .child("服务地址"),
                    )
                    .child(Input::new(&self.local_base_url_input).bg(p.card_bg))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.soft_ink)
                                    .child("模型列表"),
                            )
                            .child(self.mini_btn(
                                "refresh-models-btn",
                                if self.loading_models {
                                    "刷新中…"
                                } else {
                                    "↻ 刷新模型"
                                },
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.refresh_local_models(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("local-model-trigger")
                            .h(px(32.0))
                            .px(px(9.0))
                            .rounded(px(7.0))
                            .border_1()
                            .border_color(p.with_alpha(p.accent, 0.25))
                            .bg(p.card_bg)
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(13.0))
                            .text_color(p.ink)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.local_model_dropdown_open = !this.local_model_dropdown_open;
                                cx.notify();
                            }))
                            .child(model_label)
                            .child("▾"),
                    )
                    .when(self.local_model_dropdown_open, |el| {
                        let mut models = self.detected_models.clone();
                        if !models.contains(&self.settings.local_model)
                            && !self.settings.local_model.trim().is_empty()
                        {
                            models.insert(0, self.settings.local_model.clone());
                        }
                        el.child(
                            div()
                                .id("local-model-list-wrap")
                                .flex_shrink_0()
                                .relative()
                                .max_h(px(120.0))
                                .w_full()
                                .overflow_hidden()
                                .occlude()
                                .rounded(px(7.0))
                                .border_1()
                                .border_color(p.line)
                                .bg(p.card_bg)
                                .shadow_sm()
                                .child(
                                    div()
                                        .id("local-model-list")
                                        .max_h(px(118.0))
                                        .w_full()
                                        .overflow_x_hidden()
                                        .overflow_y_scroll()
                                        .bg(p.card_bg)
                                        .p(px(4.0))
                                        .pr(px(12.0))
                                        .track_scroll(&self.local_model_scroll_handle)
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .when(models.is_empty(), |list| {
                                            list.child(
                                                div()
                                                    .px(px(8.0))
                                                    .py(px(6.0))
                                                    .text_size(px(12.0))
                                                    .text_color(p.muted)
                                                    .child("暂无检测到模型，请点击刷新或在下方手动输入"),
                                            )
                                        })
                                        .children(models.into_iter().enumerate().map(|(idx, m)| {
                                            let active = m == self.settings.local_model;
                                            let m_c = m.clone();
                                            self.font_option_row(
                                                SharedString::from(format!("lm-{idx}")),
                                                m,
                                                active,
                                                cx.listener(move |this, _, window, cx| {
                                                    this.settings.local_model = m_c.clone();
                                                    this.local_model_input.update(cx, |s, cx| {
                                                        s.set_value(m_c.clone(), window, cx);
                                                    });
                                                    this.local_model_dropdown_open = false;
                                                    this.apply_settings_change(cx);
                                                }),
                                            )
                                        })),
                                )
                                .vertical_scrollbar(&self.local_model_scroll_handle),
                        )
                    })
                    .child(Input::new(&self.local_model_input).bg(p.card_bg))
                    .when(!ping_res.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .child(ping_res),
                        )
                    }),
            )
            // Right Column: Custom Right-Click Context Commands
            .child(
                self.cfg_card()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("🖱️ 自定义划词右键菜单"),
                            )
                            .child(self.mini_btn(
                                "restore-cmds-btn",
                                "恢复默认",
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.settings.context_commands = default_context_commands();
                                    this.sync_command_template_inputs(window, cx);
                                    this.apply_settings_change(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("cmd-editor-scroll")
                            .max_h(px(360.0))
                            .flex_shrink_0()
                            .pr(px(12.0))
                            .overflow_y_scroll()
                            .track_scroll(&self.command_list_scroll_handle)
                            .vertical_scrollbar(&self.command_list_scroll_handle)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .children(self.settings.context_commands.iter().map(|cmd| {
                                let cmd_id = cmd.id.clone();
                                let header_label = format!("{} {}", cmd.icon, cmd.label);
                                let is_def = cmd.is_default;
                                let tpl_input = self.cmd_template_inputs.get(&cmd_id).cloned();

                                div()
                                    .p(px(8.0))
                                    .rounded(px(9.0))
                                    .bg(p.card_bg)
                                    .border_1()
                                    .border_color(p.line)
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(p.ink)
                                                    .child(header_label),
                                            )
                                            .when(!is_def, |el| {
                                                let del_id = cmd_id.clone();
                                                el.child(self.mini_btn(
                                                    SharedString::from(format!("del-cmd-{del_id}")),
                                                    "删除",
                                                    true,
                                                    cx.listener(move |this, _, window, cx| {
                                                        this.settings
                                                            .context_commands
                                                            .retain(|c| c.id != del_id);
                                                        this.sync_command_template_inputs(window, cx);
                                                        this.apply_settings_change(cx);
                                                    }),
                                                ))
                                            }),
                                    )
                                    .when_some(tpl_input, |el, input_ent| {
                                        el.child(
                                            Input::new(&input_ent)
                                                .bg(p.card_bg)
                                                .h(px(138.0))
                                                .flex_shrink_0(),
                                        )
                                    })
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .child(Input::new(&self.new_cmd_label_input).bg(p.card_bg))
                            .child(
                                Input::new(&self.new_cmd_template_input)
                                    .bg(p.card_bg)
                                    .h(px(96.0))
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .id("add-cmd-btn")
                                    .py(px(7.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(p.accent)
                                    .text_color(p.on_accent)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.accent_deep))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_context_command(window, cx);
                                    }))
                                    .child("+ 添加右键菜单指令"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn kind_btn(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let p = &self.palette;
        div()
            .id(id)
            .flex_1()
            .py(px(5.0))
            .rounded(px(6.0))
            .bg(if active {
                p.accent
            } else {
                gpui::transparent_black().into()
            })
            .text_center()
            .text_size(px(12.0))
            .font_weight(FontWeight::BOLD)
            .text_color(if active { p.on_accent } else { p.muted })
            .cursor_pointer()
            .on_click(on_click)
            .child(label)
    }

    fn render_settings_about(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.palette;
        div()
            .flex()
            .gap(px(14.0))
            .child(
                self.cfg_card()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("ℹ 软件信息与版权声明"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .child(format!("v{}", AUTHOR_INFO.version)),
                            ),
                    )
                    .child(self.info_row("作者", AUTHOR_INFO.author, None, cx))
                    .child(self.info_row(
                        "联系方式",
                        AUTHOR_INFO.contact,
                        Some(format!("mailto:{}", AUTHOR_INFO.contact)),
                        cx,
                    ))
                    .child(self.info_row(
                        "个人主页",
                        AUTHOR_INFO.homepage,
                        Some(AUTHOR_INFO.homepage.to_string()),
                        cx,
                    ))
                    .child(self.info_row("版权声明", AUTHOR_INFO.copyright, None, cx))
                    .child(
                        div()
                            .min_w_0()
                            .flex_shrink_0()
                            .p(px(10.0))
                            .rounded(px(9.0))
                            .bg(p.card_bg)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child(AUTHOR_INFO.license_name),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(relative(1.6))
                                    .text_color(p.soft_ink)
                                    .child(AUTHOR_INFO.license_summary),
                            ),
                    ),
            )
            .child(
                self.cfg_card()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("☕ 支持作者"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .child("Aurora 系列独立软件"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .line_height(relative(1.6))
                            .text_color(p.soft_ink)
                            .child("创作不易，如果您觉得 AuroraPDF 对您的工作与学习有所帮助，欢迎考虑打赏支持作者继续完善 Aurora 系列工具。"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.0))
                            .child(self.qr_card("support/IMG_2816.JPG", "微信支持"))
                            .child(self.qr_card("support/IMG_2817.JPG", "支付宝支持")),
                    ),
            )
            .into_any_element()
    }

    fn info_row(
        &self,
        key: &'static str,
        val: impl Into<SharedString>,
        url: Option<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = &self.palette;
        let val_str: SharedString = val.into();
        div()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.line)
            .flex()
            .justify_between()
            .gap(px(10.0))
            .text_size(px(13.0))
            .child(div().flex_shrink_0().text_color(p.muted).child(key))
            .child(if let Some(target) = url {
                div()
                    .id(SharedString::from(format!("link-{key}")))
                    .min_w_0()
                    .text_right()
                    .text_color(p.accent)
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .on_click(cx.listener(move |_, _, _, _| {
                        let _ = open::that(&target);
                    }))
                    .child(val_str)
                    .into_any_element()
            } else {
                div()
                    .min_w_0()
                    .text_right()
                    .text_color(p.ink)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(val_str)
                    .into_any_element()
            })
    }

    fn qr_card(&self, asset_path: &'static str, caption: &'static str) -> impl IntoElement {
        let p = &self.palette;
        div()
            .flex_1()
            .p(px(10.0))
            .rounded(px(10.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(img(asset_path).size(px(160.0)).rounded(px(8.0)))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.soft_ink)
                    .child(caption),
            )
    }
}

impl Render for AuroraApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette.clone();
        let maximized = window.is_maximized() || window.is_fullscreen();
        let active_doc_kind = self.active_doc().map(|d| d.is_fixed());
        let entity_for_split = cx.entity().clone();
        let entity_for_zoom_wheel = cx.entity().clone();
        let ctx_menu = self.context_menu.clone();
        let annotation_menu = self.annotation_menu;
        let settings_tab = self.settings_tab;
        let ui_font = self.effective_ui_font();

        let left_stage: AnyElement = match active_doc_kind {
            Some(true) => self.render_fixed_viewer(window, cx),
            Some(false) => self.render_epub_viewer(maximized, cx),
            None => self.render_empty_reader_stage(cx).into_any_element(),
        };

        let right_panel_open = self.right_panel_open();
        let right_panel: Option<AnyElement> = if self.annotation_list_open {
            Some(self.render_annotations_panel(maximized, cx))
        } else if self.llm_panel_open {
            Some(self.render_ai_workspace(maximized, cx).into_any_element())
        } else {
            None
        };
        let reader_width = if right_panel_open {
            self.split_ratio
        } else {
            1.0
        };

        div()
            .id("aurora-app-root")
            .key_context(CONTEXT_NAME)
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when_else(
                cfg!(target_os = "macos"),
                |root| root.child(
                    div().absolute().inset_0().top(px(TOOLBAR_HEIGHT)).bg(p.canvas_bg),
                ),
                |root| root.rounded(frame_radius(maximized)).bg(p.canvas_bg),
            )
            .text_color(p.ink)
            .when_some(ui_font, |el, font| el.font_family(font))
            .on_action(cx.listener(|this, _: &OpenDocumentAction, window, cx| {
                this.open_file_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseDocumentAction, _, cx| {
                if !this.annotation_overlay_open() {
                    if let Some(id) = this.active_doc().map(|doc| doc.id().to_owned()) {
                        this.request_close_tab(&id, cx);
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSearchAction, window, cx| {
                if !this.annotation_overlay_open() && this.active_doc().is_some_and(|doc| doc.is_fixed() && !doc.is_ofd()) {
                    this.search_open = !this.search_open;
                    if this.search_open {
                        this.search_input.update(cx, |s, cx| s.focus(window, cx));
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleCaptureAction, _, cx| {
                if !this.annotation_overlay_open() && this.active_doc().is_some_and(OpenDocState::is_fixed) {
                    this.capture_mode = !this.capture_mode;
                    this.pdf_selection = None;
                    this.crop_drag = None;
                    this.captured_crop = None;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &SaveAnnotationsAction, window, cx| {
                this.save_active_annotations(window, cx);
            }))
            .on_action(cx.listener(|this, _: &EscapeAction, window, cx| {
                if this.annotation_menu.take().is_some() {
                    cx.notify();
                    return;
                }
                if this.dismiss_annotation_overlay(window, cx) {
                    return;
                }
                this.context_menu = None;
                this.capture_mode = false;
                this.crop_drag = None;
                this.captured_crop = None;
                this.close_settings(cx);
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                this.update_pdf_bottom_hover(ev.position, cx);
                this.update_drag_move(ev.position, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_pdf_or_crop_drag(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let context_open = this.context_menu.take().is_some();
                    let annotation_open = this.annotation_menu.take().is_some();
                    if context_open || annotation_open {
                        cx.notify();
                    }
                }),
            )
            // Capture Ctrl/Cmd+wheel before GPUI's built-in scroll listener.
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let entity = entity_for_zoom_wheel.clone();
                        window.on_mouse_event(
                            move |ev: &ScrollWheelEvent, phase, _window, cx| {
                                if phase == DispatchPhase::Capture
                                    && is_zoom_wheel_modifier(ev.modifiers)
                                {
                                    let handled =
                                        entity.update(cx, |app, cx| app.handle_zoom_wheel(ev, cx));
                                    if handled {
                                        cx.stop_propagation();
                                    }
                                }
                            },
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(self.render_top_chrome(window, cx))
            .when_some(self.status_error.clone(), |el, message| {
                el.child(
                    div()
                        .id("reader-error")
                        .w_full()
                        .px(px(12.0))
                        .py(px(7.0))
                        .bg(rgb(0xfde8ea))
                        .text_size(px(12.5))
                        .text_color(rgb(0x982b3b))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(message))
                        .child(
                            div()
                                .id("dismiss-reader-error")
                                .cursor_pointer()
                                .child("关闭")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.status_error = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            // Main Split Workspace
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .flex()
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                entity_for_split.update(cx, |this, _| {
                                    this.split_container_bounds = bounds;
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .w(relative(reader_width))
                            .min_w(px(320.0))
                            .h_full()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(left_stage),
                    )
                    // 5px Vertical Split Resizer
                    .when_some(right_panel, |el, panel| {
                        el.child(div()
                            .id("split-resizer")
                            .w(px(5.0))
                            .flex_shrink_0()
                            .h_full()
                            .bg(p.line)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::ResizeColumn)
                            .hover(|s| s.bg(p.with_alpha(p.accent, 0.35)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| {
                                    this.dragging_split = true;
                                }),
                            )
                            .child(div().w(px(2.0)).h(px(36.0)).rounded_full().bg(p.accent)))
                            .child(panel)
                    }),
            )
            // Floating Customizable Right-Click Context Menu
            .when_some(ctx_menu, |el, menu| {
                el.child(self.render_context_menu(&menu, window, cx))
            })
            .when_some(annotation_menu, |el, (menu, x)| {
                el.child(self.render_annotation_menu(menu, x, window, cx))
            })
            // Settings Modal
            .when_some(settings_tab, |el, tab| {
                el.child(self.render_settings_modal(tab, window, cx))
            })
            .when(self.annotation_overlay_open(), |el| {
                el.child(self.render_annotation_overlay(cx))
            })
    }
}

fn flatten_outline(nodes: &[PdfOutlineNode], depth: usize) -> Vec<(usize, String, Option<usize>)> {
    let mut out = Vec::new();
    for node in nodes {
        out.push((depth, node.title.clone(), node.page_number));
        if !node.children.is_empty() {
            out.extend(flatten_outline(&node.children, depth + 1));
        }
    }
    out
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn rgba_bg(r: u8, g: u8, b: u8, a: f32) -> gpui::Rgba {
    gpui::Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn compute_fit_zoom(stage_w: f32, stage_h: f32, page_w: f32, page_h: f32) -> Option<f32> {
    if stage_w <= 1.0 || stage_h <= 1.0 || page_w <= 1.0 || page_h <= 1.0 {
        return None;
    }
    let avail_w = (stage_w - 40.0).max(80.0);
    let avail_h = (stage_h - 40.0).max(80.0);
    let fit = (avail_w / page_w).min(avail_h / page_h);
    Some(fit.clamp(MIN_PDF_ZOOM, MAX_PDF_ZOOM))
}

fn is_in_bounds(pos: Point<Pixels>, bounds: Bounds<Pixels>) -> bool {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 1.0 || h <= 1.0 {
        return false;
    }
    let x = f32::from(pos.x);
    let y = f32::from(pos.y);
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);
    x >= left && x <= left + w && y >= top && y <= top + h
}

fn is_in_pdf_panel(pos: Point<Pixels>, bounds: Bounds<Pixels>) -> bool {
    is_in_bounds(pos, bounds)
}

fn is_in_expanded_panel(
    pos: Point<Pixels>,
    bounds: Bounds<Pixels>,
    left_inset: f32,
    top_inset: f32,
) -> bool {
    if !is_in_bounds(pos, bounds) {
        return false;
    }
    let x = f32::from(pos.x);
    let y = f32::from(pos.y);
    x >= f32::from(bounds.origin.x) + left_inset
        && y >= f32::from(bounds.origin.y) + top_inset
}

fn apply_pdf_pinch_zoom(current_zoom: f32, magnification: f64) -> f32 {
    if !magnification.is_finite() {
        return current_zoom.clamp(MIN_PDF_ZOOM, MAX_PDF_ZOOM);
    }
    let factor = (magnification.clamp(-0.5, 0.5) as f32).exp();
    (current_zoom * factor).clamp(MIN_PDF_ZOOM, MAX_PDF_ZOOM)
}

/// On macOS the platform modifier is Command; on Linux/Windows zoom is Ctrl+wheel.
fn is_zoom_wheel_modifier(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform || modifiers.control
    } else {
        modifiers.control
    }
}

fn apply_pdf_wheel_zoom(current_zoom: f32, delta_y: f32) -> f32 {
    (current_zoom * (delta_y * 0.004).exp()).clamp(MIN_PDF_ZOOM, MAX_PDF_ZOOM)
}

fn is_in_pdf_bottom_hover_zone(pos: Point<Pixels>, bounds: Bounds<Pixels>) -> bool {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 40.0 || h <= 80.0 {
        return false;
    }
    let x = f32::from(pos.x);
    let y = f32::from(pos.y);
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);
    x >= left && x <= left + w && y >= top + h - 76.0 && y <= top + h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_fit_zoom_clamped_to_supported_range() {
        assert_eq!(compute_fit_zoom(0.0, 600.0, 595.0, 842.0), None);
        let fit = compute_fit_zoom(840.0, 882.0, 595.0, 842.0).unwrap();
        assert!((fit - 1.0).abs() < 0.001);
        assert_eq!(
            compute_fit_zoom(4000.0, 4000.0, 200.0, 200.0),
            Some(MAX_PDF_ZOOM)
        );
        assert_eq!(
            compute_fit_zoom(200.0, 200.0, 2000.0, 2000.0),
            Some(MIN_PDF_ZOOM)
        );
    }

    #[test]
    fn detects_pdf_bottom_hover_zone_boundaries() {
        let bounds = Bounds {
            origin: Point::new(px(100.0), px(50.0)),
            size: gpui::size(px(600.0), px(500.0)),
        };
        assert!(is_in_pdf_bottom_hover_zone(
            Point::new(px(300.0), px(520.0)),
            bounds
        ));
        assert!(is_in_pdf_bottom_hover_zone(
            Point::new(px(300.0), px(474.0)),
            bounds
        ));
        assert!(!is_in_pdf_bottom_hover_zone(
            Point::new(px(300.0), px(400.0)),
            bounds
        ));
        assert!(!is_in_pdf_bottom_hover_zone(
            Point::new(px(50.0), px(520.0)),
            bounds
        ));
    }

    #[test]
    fn detects_pdf_panel_hit_area() {
        let bounds = Bounds {
            origin: Point::new(px(180.0), px(TOOLBAR_HEIGHT)),
            size: gpui::size(px(620.0), px(740.0)),
        };
        assert!(is_in_pdf_panel(Point::new(px(400.0), px(300.0)), bounds));
        assert!(is_in_pdf_panel(Point::new(px(180.0), px(TOOLBAR_HEIGHT)), bounds));
        assert!(!is_in_pdf_panel(Point::new(px(100.0), px(300.0)), bounds));
        assert!(!is_in_pdf_panel(Point::new(px(900.0), px(300.0)), bounds));
        assert!(!is_in_pdf_panel(Point::new(px(400.0), px(20.0)), bounds));
        assert!(!is_in_pdf_panel(
            Point::new(px(400.0), px(300.0)),
            Bounds::default()
        ));
    }

    #[test]
    fn computes_pdf_pinch_zoom_symmetrically_and_clamped() {
        let zoomed_in = apply_pdf_pinch_zoom(1.0, 0.25);
        assert!(zoomed_in > 1.25 && zoomed_in < 1.32);
        let restored = apply_pdf_pinch_zoom(zoomed_in, -0.25);
        assert!((restored - 1.0).abs() < 0.001);
        assert_eq!(apply_pdf_pinch_zoom(2.9, 0.4), MAX_PDF_ZOOM);
        assert_eq!(apply_pdf_pinch_zoom(0.55, -0.4), MIN_PDF_ZOOM);
        assert_eq!(apply_pdf_pinch_zoom(1.2, f64::NAN), 1.2);
    }

    #[test]
    fn computes_pdf_wheel_zoom_and_respects_platform_modifier() {
        let zoomed_in = apply_pdf_wheel_zoom(1.0, 25.0);
        assert!((zoomed_in - 0.1_f32.exp()).abs() < 0.001);
        let restored = apply_pdf_wheel_zoom(zoomed_in, -25.0);
        assert!((restored - 1.0).abs() < 0.001);
        assert_eq!(apply_pdf_wheel_zoom(2.95, 500.0), MAX_PDF_ZOOM);
        assert_eq!(apply_pdf_wheel_zoom(0.55, -500.0), MIN_PDF_ZOOM);

        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        assert!(is_zoom_wheel_modifier(ctrl));
        assert!(!is_zoom_wheel_modifier(Modifiers::default()));
        #[cfg(not(target_os = "macos"))]
        assert!(!is_zoom_wheel_modifier(Modifiers {
            platform: true,
            ..Default::default()
        }));
    }
}
