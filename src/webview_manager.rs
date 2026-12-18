use crate::config::{app_data_dir, ProviderId};
use crate::document::copy_image_to_clipboard;
use gpui::{
    div, prelude::*, px, rgb, App, Bounds, ContentMask, Context, Element, ElementId,
    GlobalElementId, Hitbox, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    MouseDownEvent, ParentElement, Pixels, Render, SharedString, Size, Style, Styled, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::HashMap, fs, path::PathBuf, rc::Rc};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use wry::WebViewBuilderExtDarwin;
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    BackgroundThrottlingPolicy, NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder,
};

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

fn build_child_webview(
    provider: ProviderId,
    window: &Window,
    bounds: Rect,
    web_context: &mut WebContext,
) -> Result<WebView, String> {
    let raw_url = provider_url(provider.as_str())
        .ok_or_else(|| format!("未知的模型平台：{}", provider.as_str()))?;

    #[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(unused_mut))]
    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_url(raw_url)
        .with_user_agent(DESKTOP_USER_AGENT)
        .with_background_throttling(BackgroundThrottlingPolicy::Disabled)
        .with_clipboard(true)
        .with_bounds(bounds)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Allow);

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        builder = builder.with_data_store_identifier(provider_store_identifier(provider.as_str()));
    }

    builder
        .build_as_child(window)
        .map_err(|e| format!("创建 {} WebView 失败：{e}", provider.label()))
}

/// Manages embedded child Wry WebViews for cloud AI providers inside the main GPUI window.
pub struct WryProviderManager {
    webviews: HashMap<ProviderId, Rc<WebView>>,
    contexts: HashMap<ProviderId, WebContext>,
    login_windows: HashMap<ProviderId, WindowHandle<ProviderLoginWindowView>>,
    active_visible_provider: Option<ProviderId>,
    last_bounds: HashMap<ProviderId, (i32, i32, i32, i32)>,
    pub last_error: Option<String>,
}

impl Default for WryProviderManager {
    fn default() -> Self {
        Self {
            webviews: HashMap::new(),
            contexts: HashMap::new(),
            login_windows: HashMap::new(),
            active_visible_provider: None,
            last_bounds: HashMap::new(),
            last_error: None,
        }
    }
}

impl WryProviderManager {
    pub fn ensure_provider_webview(
        &mut self,
        provider: ProviderId,
        window: &Window,
        bounds: Rect,
    ) -> Result<Rc<WebView>, String> {
        if let Some(existing) = self.webviews.get(&provider) {
            return Ok(existing.clone());
        }
        let dir = provider_profile_dir(provider.as_str())?;
        let ctx = self
            .contexts
            .entry(provider)
            .or_insert_with(|| WebContext::new(Some(dir)));
        let wv = Rc::new(build_child_webview(provider, window, bounds, ctx)?);
        self.webviews.insert(provider, wv.clone());
        Ok(wv)
    }

    /// Synchronizes child WebView bounds and visibility with the GPUI right-hand dock slot.
    pub fn sync_bounds(
        &mut self,
        active_provider: ProviderId,
        visible: bool,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) {
        let should_show = visible
            && active_provider.is_cloud()
            && f32::from(bounds.size.width) > 20.0
            && f32::from(bounds.size.height) > 20.0;

        for provider in ProviderId::CLOUD {
            if !should_show || provider != active_provider {
                if let Some(wv) = self.webviews.get(&provider) {
                    let _ = wv.set_visible(false);
                }
            }
        }

        if !should_show {
            self.active_visible_provider = None;
            return;
        }

        let rect = logical_rect_from_bounds(bounds);
        match self.ensure_provider_webview(active_provider, window, rect) {
            Ok(wv) => {
                self.last_error = None;
                let key = (
                    f32::from(bounds.origin.x).round() as i32,
                    f32::from(bounds.origin.y).round() as i32,
                    f32::from(bounds.size.width).round() as i32,
                    f32::from(bounds.size.height).round() as i32,
                );
                if self.last_bounds.get(&active_provider).copied() != Some(key) {
                    if let Err(err) = wv.set_bounds(rect) {
                        self.last_error = Some(format!("调整 WebView 坐标失败：{err}"));
                    } else {
                        self.last_bounds.insert(active_provider, key);
                    }
                }
                let _ = wv.set_visible(true);
                self.active_visible_provider = Some(active_provider);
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

    pub fn active_visible_webview(&self) -> Option<Rc<WebView>> {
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
        let title: SharedString = format!("{} 登录与凭证管理 · AuroraPDF", provider.label()).into();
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
                |_, cx| {
                    cx.new(|_| ProviderLoginWindowView {
                        provider,
                        webview: None,
                        web_context: None,
                        error: None,
                        main_provider_webview: main_wv_ref,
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
        _cx: &mut App,
    ) -> Self::PrepaintState {
        self.manager
            .borrow_mut()
            .sync_bounds(self.active_provider, self.visible, bounds, window);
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
}

/// Separate sign-in window sharing the exact same persistent profile store as the main panel.
pub struct ProviderLoginWindowView {
    provider: ProviderId,
    webview: Option<Rc<WebView>>,
    web_context: Option<WebContext>,
    error: Option<String>,
    main_provider_webview: Option<Rc<WebView>>,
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
        let rect = logical_rect_from_bounds(bounds);
        self.view.update(cx, |this, _| {
            if this.webview.is_none() && this.error.is_none() {
                match provider_profile_dir(this.provider.as_str()) {
                    Ok(dir) => {
                        let ctx = this
                            .web_context
                            .get_or_insert_with(|| WebContext::new(Some(dir)));
                        match build_child_webview(this.provider, window, rect, ctx) {
                            Ok(wv) => this.webview = Some(Rc::new(wv)),
                            Err(err) => this.error = Some(err),
                        }
                    }
                    Err(err) => this.error = Some(err),
                }
            } else if let Some(wv) = &this.webview {
                let _ = wv.set_bounds(rect);
            }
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
