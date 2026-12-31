use gpui::Rgba;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

pub const SETTINGS_FILE_NAME: &str = "aurora-pdf-preferences-v1.json";
pub const SYSTEM_FONT_VALUE: &str = "system";

pub struct AuthorInfo {
    pub app_name: &'static str,
    pub version: &'static str,
    pub author: &'static str,
    pub contact: &'static str,
    pub homepage: &'static str,
    pub license_name: &'static str,
    pub copyright: &'static str,
    pub license_summary: &'static str,
}

pub const AUTHOR_INFO: AuthorInfo = AuthorInfo {
    app_name: "AuroraPDF",
    version: env!("CARGO_PKG_VERSION"),
    author: "TheOneGIS (Zhenyu Tan)",
    contact: "614106917@qq.com",
    homepage: "https://theonegis.github.io",
    license_name: "PolyForm Noncommercial License 1.0.0",
    copyright: "© 2026 Zhenyu Tan",
    license_summary:
        "个人学习、教学、研究和非营利交流可免费使用。商用、再分发或用于营利服务须事先取得作者书面同意。",
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeId {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Violet,
    Black,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderId {
    Doubao,
    Deepseek,
    Chatgpt,
    Gemini,
    Local,
}

impl ProviderId {
    pub const ALL: [ProviderId; 5] = [
        ProviderId::Doubao,
        ProviderId::Deepseek,
        ProviderId::Chatgpt,
        ProviderId::Gemini,
        ProviderId::Local,
    ];

    pub const CLOUD: [ProviderId; 4] = [
        ProviderId::Doubao,
        ProviderId::Deepseek,
        ProviderId::Chatgpt,
        ProviderId::Gemini,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ProviderId::Doubao => "doubao",
            ProviderId::Deepseek => "deepseek",
            ProviderId::Chatgpt => "chatgpt",
            ProviderId::Gemini => "gemini",
            ProviderId::Local => "local",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            ProviderId::Doubao => "豆包",
            ProviderId::Deepseek => "DeepSeek",
            ProviderId::Chatgpt => "ChatGPT",
            ProviderId::Gemini => "Gemini",
            ProviderId::Local => "本地 LLM",
        }
    }

    pub fn url(&self) -> &'static str {
        match self {
            ProviderId::Doubao => "https://www.doubao.com/chat",
            ProviderId::Deepseek => "https://chat.deepseek.com",
            ProviderId::Chatgpt => "https://chatgpt.com",
            ProviderId::Gemini => "https://gemini.google.com",
            ProviderId::Local => "http://127.0.0.1:11434",
        }
    }

    pub fn is_cloud(&self) -> bool {
        !matches!(self, ProviderId::Local)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocalEndpointKind {
    Ollama,
    Llamacpp,
}

impl LocalEndpointKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            LocalEndpointKind::Ollama => "ollama",
            LocalEndpointKind::Llamacpp => "llamacpp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EpubLayoutMode {
    Dual,
    Flow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EpubPaperTheme {
    Cyan,
    White,
    Sepia,
    Night,
}

impl EpubPaperTheme {
    pub const ALL: [EpubPaperTheme; 4] = [
        EpubPaperTheme::Cyan,
        EpubPaperTheme::White,
        EpubPaperTheme::Sepia,
        EpubPaperTheme::Night,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            EpubPaperTheme::Cyan => "青瓷",
            EpubPaperTheme::White => "纯白",
            EpubPaperTheme::Sepia => "羊皮纸",
            EpubPaperTheme::Night => "夜间",
        }
    }

    pub fn bg_color(&self) -> Rgba {
        match self {
            EpubPaperTheme::Cyan => rgb_u8(0xf2, 0xf9, 0xf9),
            EpubPaperTheme::White => rgb_u8(0xff, 0xff, 0xff),
            EpubPaperTheme::Sepia => rgb_u8(0xf6, 0xef, 0xe2),
            EpubPaperTheme::Night => rgb_u8(0x11, 0x28, 0x31),
        }
    }

    pub fn dot_bg_color(&self) -> Rgba {
        match self {
            EpubPaperTheme::Cyan => rgb_u8(0xee, 0xf8, 0xf8),
            EpubPaperTheme::White => rgb_u8(0xff, 0xff, 0xff),
            EpubPaperTheme::Sepia => rgb_u8(0xf6, 0xef, 0xe2),
            EpubPaperTheme::Night => rgb_u8(0x11, 0x28, 0x31),
        }
    }

    pub fn text_color(&self) -> Rgba {
        match self {
            EpubPaperTheme::Cyan => rgb_u8(0x16, 0x38, 0x3e),
            EpubPaperTheme::White => rgb_u8(0x1a, 0x24, 0x28),
            EpubPaperTheme::Sepia => rgb_u8(0x31, 0x29, 0x1e),
            EpubPaperTheme::Night => rgb_u8(0xe2, 0xf2, 0xf0),
        }
    }

    pub fn border_color(&self) -> Rgba {
        match self {
            EpubPaperTheme::Cyan => rgba_u8(52, 142, 155, 0.16),
            EpubPaperTheme::White => rgba_u8(52, 142, 155, 0.16),
            EpubPaperTheme::Sepia => rgb_u8(0xe4, 0xd8, 0xc3),
            EpubPaperTheme::Night => rgb_u8(0x2f, 0x4f, 0x58),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCommand {
    pub id: String,
    pub icon: String,
    pub label: String,
    pub template: String,
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub is_default: bool,
}

/// serde 默认值：默认启用全部云端模型，保证旧配置文件平滑升级。
fn default_enabled_providers() -> Vec<ProviderId> {
    ProviderId::CLOUD.to_vec()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: ThemeId,
    pub custom_accent_hex: String,
    pub use_custom_accent: bool,
    pub ui_font: String,
    pub ui_scale: f32,
    pub epub_font: String,
    pub epub_font_size: f32,
    pub epub_line_height: f32,
    pub epub_paper: EpubPaperTheme,
    pub epub_layout: EpubLayoutMode,
    pub active_provider: ProviderId,
    /// 右侧 LLM 面板中显示的云端模型。旧配置缺字段时默认全部开启。
    #[serde(default = "default_enabled_providers")]
    pub enabled_providers: Vec<ProviderId>,
    pub context_commands: Vec<ContextCommand>,
    pub local_kind: LocalEndpointKind,
    pub local_base_url: String,
    pub local_model: String,
    pub local_system_prompt: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ThemeOption {
    pub id: ThemeId,
    pub label: &'static str,
    pub color: &'static str,
    pub deep: &'static str,
    pub alt: &'static str,
    pub dark: bool,
}

pub const AURORA_THEMES: [ThemeOption; 9] = [
    ThemeOption { id: ThemeId::Red, label: "暖红", color: "#db5d6b", deep: "#c54758", alt: "#ed7e7c", dark: false },
    ThemeOption { id: ThemeId::Orange, label: "橙", color: "#df843d", deep: "#c96c2f", alt: "#efaa57", dark: false },
    ThemeOption { id: ThemeId::Yellow, label: "黄", color: "#bd8b00", deep: "#9e7200", alt: "#dfb52a", dark: false },
    ThemeOption { id: ThemeId::Green, label: "绿", color: "#439c66", deep: "#348452", alt: "#73bd7d", dark: false },
    ThemeOption { id: ThemeId::Cyan, label: "极光青", color: "#348e9b", deep: "#0c666e", alt: "#55b4be", dark: false },
    ThemeOption { id: ThemeId::Blue, label: "蓝", color: "#4a7fc9", deep: "#386aae", alt: "#709ee2", dark: false },
    ThemeOption { id: ThemeId::Purple, label: "紫", color: "#706bdd", deep: "#5853bc", alt: "#9b96ea", dark: false },
    ThemeOption { id: ThemeId::Violet, label: "堇紫", color: "#9965c9", deep: "#814eaf", alt: "#ba7bd9", dark: false },
    ThemeOption { id: ThemeId::Black, label: "墨", color: "#22232c", deep: "#5fd0bf", alt: "#4cbdb3", dark: true },
];

pub fn default_context_commands() -> Vec<ContextCommand> {
    vec![
        ContextCommand {
            id: "understand-word".into(),
            icon: "💡".into(),
            label: "帮我理解这个词的含义".into(),
            template: "请结合阅读上下文，帮我理解这个词的含义、词性及典型用法：\n\n「{{selection}}」".into(),
            shortcut: Some("⌘1".into()),
            is_default: true,
        },
        ContextCommand {
            id: "explain-sentence".into(),
            icon: "📖".into(),
            label: "帮我解释这句话的意思".into(),
            template: "请结合《{{book_title}}》({{page}}) 的上下文，帮我拆解并解释这句话的意思：\n\n「{{selection}}」".into(),
            shortcut: Some("⌘2".into()),
            is_default: true,
        },
        ContextCommand {
            id: "translate-academic".into(),
            icon: "🌐".into(),
            label: "翻译为地道学术中文".into(),
            template: "请将以下内容翻译为准确、地道的学术中文（关键术语保留英文原文）：\n\n{{selection}}".into(),
            shortcut: Some("⌘3".into()),
            is_default: false,
        },
        ContextCommand {
            id: "summarize-claim".into(),
            icon: "🧠".into(),
            label: "提炼核心论点与逻辑".into(),
            template: "请提炼这段内容的核心论点、前提假设与推理逻辑：\n\n{{selection}}".into(),
            shortcut: Some("⌘4".into()),
            is_default: false,
        },
    ]
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeId::Cyan,
            custom_accent_hex: "#348e9b".into(),
            use_custom_accent: false,
            ui_font: SYSTEM_FONT_VALUE.into(),
            ui_scale: 1.0,
            epub_font: "Songti SC".into(),
            epub_font_size: 16.0,
            epub_line_height: 1.75,
            epub_paper: EpubPaperTheme::Cyan,
            epub_layout: EpubLayoutMode::Flow,
            active_provider: ProviderId::Deepseek,
            enabled_providers: default_enabled_providers(),
            context_commands: default_context_commands(),
            local_kind: LocalEndpointKind::Ollama,
            local_base_url: "http://127.0.0.1:11434".into(),
            local_model: "qwen2.5-vl:7b".into(),
            local_system_prompt:
                "你是 AuroraPDF 内置研读助手。请结合用户框选文本或截图，用清晰、有条理的中文回答。"
                    .into(),
        }
    }
}

impl AppSettings {
    /// 本地 LLM 始终可用；云端模型受 enabled_providers 控制。
    pub fn is_provider_enabled(&self, provider: ProviderId) -> bool {
        if !provider.is_cloud() {
            return true;
        }
        self.enabled_providers.contains(&provider)
    }

    /// 按固定的 ALL 顺序返回应在面板中显示的 provider。
    pub fn visible_providers(&self) -> Vec<ProviderId> {
        ProviderId::ALL
            .into_iter()
            .filter(|p| self.is_provider_enabled(*p))
            .collect()
    }

    /// 切换某个云端模型的启用状态。
    pub fn set_provider_enabled(&mut self, provider: ProviderId, enabled: bool) {
        if !provider.is_cloud() {
            return;
        }
        let existed = self.enabled_providers.contains(&provider);
        if enabled && !existed {
            self.enabled_providers.push(provider);
        } else if !enabled && existed {
            self.enabled_providers.retain(|p| *p != provider);
        }
    }
}

#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub accent: Rgba,
    pub accent_deep: Rgba,
    pub accent_alt: Rgba,
    pub canvas_bg: Rgba,
    pub chrome_bg: Rgba,
    pub sidebar_bg: Rgba,
    pub card_bg: Rgba,
    pub webview_bg: Rgba,
    pub ink: Rgba,
    pub soft_ink: Rgba,
    pub muted: Rgba,
    pub line: Rgba,
    pub soft_accent: Rgba,
    pub on_accent: Rgba,
    pub is_dark: bool,
}

impl ThemePalette {
    pub fn from_settings(settings: &AppSettings) -> Self {
        let theme_opt = AURORA_THEMES
            .iter()
            .find(|t| t.id == settings.theme)
            .unwrap_or(&AURORA_THEMES[4]);

        let is_dark = theme_opt.dark;
        let (r, g, b) = if settings.use_custom_accent {
            parse_hex_rgb(&settings.custom_accent_hex).unwrap_or((52, 142, 155))
        } else {
            parse_hex_rgb(theme_opt.color).unwrap_or((52, 142, 155))
        };

        let accent = rgb_u8(r, g, b);
        let accent_deep = if settings.use_custom_accent {
            accent
        } else {
            let (dr, dg, db) = parse_hex_rgb(theme_opt.deep).unwrap_or((12, 102, 110));
            rgb_u8(dr, dg, db)
        };
        let accent_alt = if settings.use_custom_accent {
            accent
        } else {
            let (ar, ag, ab) = parse_hex_rgb(theme_opt.alt).unwrap_or((85, 180, 190));
            rgb_u8(ar, ag, ab)
        };

        if is_dark {
            let (lr, lg, lb) = if settings.use_custom_accent {
                (r, g, b)
            } else {
                (133, 230, 215)
            };
            Self {
                accent,
                accent_deep,
                accent_alt,
                canvas_bg: rgb_u8(0x0f, 0x20, 0x27),
                chrome_bg: rgba_u8(20, 41, 49, 0.94),
                sidebar_bg: rgba_u8(17, 36, 43, 0.94),
                card_bg: rgb_u8(0x18, 0x30, 0x3b),
                webview_bg: rgb_u8(0x13, 0x27, 0x30),
                ink: rgb_u8(0xe6, 0xf6, 0xf4),
                soft_ink: rgb_u8(0xb2, 0xcc, 0xd1),
                muted: rgb_u8(0x7d, 0xa0, 0xa8),
                line: rgba_u8(lr, lg, lb, 0.18),
                soft_accent: rgba_u8(lr, lg, lb, 0.16),
                on_accent: rgb_u8(0x0d, 0x2f, 0x32),
                is_dark: true,
            }
        } else {
            Self {
                accent,
                accent_deep,
                accent_alt,
                canvas_bg: rgb_u8(0xf1, 0xf4, 0xf8),
                chrome_bg: rgba_u8(255, 255, 255, 0.98),
                sidebar_bg: rgba_u8(248, 250, 252, 0.98),
                card_bg: rgb_u8(0xff, 0xff, 0xff),
                webview_bg: rgb_u8(0xf8, 0xfa, 0xfc),
                ink: rgb_u8(0x16, 0x38, 0x3e),
                soft_ink: rgb_u8(0x46, 0x61, 0x67),
                muted: rgb_u8(0x6f, 0x89, 0x8f),
                line: rgba_u8(r, g, b, 0.16),
                soft_accent: rgba_u8(r, g, b, 0.14),
                on_accent: rgb_u8(0xff, 0xff, 0xff),
                is_dark: false,
            }
        }
    }

    // Match AuroraTex's Mica tint. Only AppKit supplies a blurred backdrop.
    pub fn header_stops(&self, active: bool) -> [Rgba; 2] {
        let strength = if active { 1.0 } else { 0.32 };
        let (base, left, right) = if self.is_dark {
            (gpui::rgb(0x1f2026), 0.14, 0.08)
        } else {
            (gpui::rgb(0xf6f7fb), 0.11, 0.06)
        };
        let mut neighbor = gpui::Hsla::from(self.accent);
        neighbor.h = (neighbor.h + 0.10).fract();
        let mut stops = [
            base.blend(self.with_alpha(self.accent, left * strength)),
            base.blend(self.with_alpha(neighbor.into(), right * strength)),
        ];
        if cfg!(target_os = "macos") {
            for stop in &mut stops {
                stop.a = if self.is_dark { 0.88 } else { 0.86 };
            }
        }
        stops
    }

    pub fn with_alpha(&self, color: Rgba, alpha: f32) -> Rgba {
        Rgba {
            r: color.r,
            g: color.g,
            b: color.b,
            a: alpha,
        }
    }
}

pub const fn rgb_u8(r: u8, g: u8, b: u8) -> Rgba {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

pub fn rgba_u8(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some((r, g, b))
}

pub fn format_prompt_template(
    template: &str,
    selection: &str,
    book_title: &str,
    page_label: &str,
) -> String {
    let trimmed = selection.trim();
    let mut out = template.to_string();
    for pat in ["{{selection}}", "{{ selection }}"] {
        out = out.replace(pat, trimmed);
    }
    for pat in ["{{book_title}}", "{{ book_title }}"] {
        out = out.replace(pat, book_title);
    }
    for pat in ["{{page}}", "{{ page }}"] {
        out = out.replace(pat, page_label);
    }
    out
}

pub fn app_data_dir() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join("com.theonegis.aurorapdf");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn settings_file_path() -> PathBuf {
    app_data_dir().join(SETTINGS_FILE_NAME)
}

pub fn load_settings() -> AppSettings {
    let path = settings_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppSettings::default();
    };
    let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw) else {
        return AppSettings::default();
    };
    if parsed.context_commands.is_empty() {
        parsed.context_commands = default_context_commands();
    }
    parsed.ui_scale = parsed.ui_scale.clamp(0.85, 1.25);
    parsed.epub_font_size = parsed.epub_font_size.clamp(12.0, 28.0);
    parsed.epub_line_height = parsed.epub_line_height.clamp(1.3, 2.3);
    // active_provider 若指向被禁用的云端模型，回退到第一个可见项。
    if !parsed.is_provider_enabled(parsed.active_provider) {
        parsed.active_provider = parsed
            .visible_providers()
            .into_iter()
            .next()
            .unwrap_or(ProviderId::Local);
    }
    parsed
}

pub fn save_settings(settings: &AppSettings) {
    let path = settings_file_path();
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colors_and_computes_palette() {
        assert_eq!(parse_hex_rgb("#348e9b"), Some((52, 142, 155)));
        assert_eq!(parse_hex_rgb("invalid"), None);

        let mut cfg = AppSettings::default();
        let cyan_palette = ThemePalette::from_settings(&cfg);
        assert!(!cyan_palette.is_dark);
        assert!((cyan_palette.accent.r - 52.0 / 255.0).abs() < 0.01);

        cfg.theme = ThemeId::Black;
        let dark_palette = ThemePalette::from_settings(&cfg);
        assert!(dark_palette.is_dark);

        cfg.use_custom_accent = true;
        cfg.custom_accent_hex = "#ff5500".into();
        let custom_palette = ThemePalette::from_settings(&cfg);
        assert!((custom_palette.accent.r - 1.0).abs() < 0.01);
        assert!((custom_palette.accent.g - 85.0 / 255.0).abs() < 0.01);
    }

    #[test]
    fn header_tint_fades_without_changing_opacity() {
        let mut cfg = AppSettings::default();
        for theme in [cfg.theme, ThemeId::Black] {
            cfg.theme = theme;
            let palette = ThemePalette::from_settings(&cfg);
            let active = palette.header_stops(true);
            let inactive = palette.header_stops(false);
            assert_ne!(active, inactive);
            assert_ne!(active[0], active[1]);
            for (a, b) in active.into_iter().zip(inactive) {
                assert_eq!(a.a, b.a);
                assert_eq!(a.a < 1.0, cfg!(target_os = "macos"));
            }
        }
    }

    #[test]
    fn formats_prompt_template_variables() {
        let out = format_prompt_template(
            "《{{book_title}}》({{ page }}): {{selection}}",
            "  linearizability  ",
            "DDIA",
            "P.12",
        );
        assert_eq!(out, "《DDIA》(P.12): linearizability");
    }

    #[test]
    fn settings_json_round_trip_preserves_fields() {
        let mut settings = AppSettings::default();
        settings.theme = ThemeId::Purple;
        settings.epub_font_size = 19.0;
        settings.set_provider_enabled(ProviderId::Doubao, false);
        let json = serde_json::to_string(&settings).unwrap();
        let back: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
        assert!(!back.is_provider_enabled(ProviderId::Doubao));
        assert!(back.is_provider_enabled(ProviderId::Deepseek));
        assert!(back.is_provider_enabled(ProviderId::Local));
        assert_eq!(back.visible_providers().len(), 4);

        let mut previous_settings = serde_json::to_value(&settings).unwrap();
        assert!(previous_settings.get("hideAiPanel").is_none());
        previous_settings["hideAiPanel"] = serde_json::json!(false);
        previous_settings
            .as_object_mut()
            .unwrap()
            .remove("enabledProviders");
        let back: AppSettings = serde_json::from_value(previous_settings).unwrap();
        assert_eq!(back.theme, ThemeId::Purple);
        // 旧配置缺字段时默认全部云端模型开启。
        assert_eq!(back.enabled_providers, ProviderId::CLOUD.to_vec());
        assert!(back.is_provider_enabled(ProviderId::Doubao));
    }

    #[test]
    fn toggling_provider_enabled_never_disables_local() {
        let mut settings = AppSettings::default();
        settings.set_provider_enabled(ProviderId::Local, false);
        assert!(settings.is_provider_enabled(ProviderId::Local));
        for provider in ProviderId::CLOUD {
            settings.set_provider_enabled(provider, false);
        }
        assert!(settings.visible_providers().contains(&ProviderId::Local));
        assert_eq!(settings.visible_providers().len(), 1);
    }
}
