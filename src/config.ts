import type {
  AppSettings,
  ContextCommand,
  ProviderId,
  ThemeId,
} from "./types";

export const SETTINGS_STORAGE_KEY = "aurora-pdf-preferences-v1";
export const SYSTEM_FONT_VALUE = "system";

export const AUTHOR_INFO = {
  appName: "AuroraPDF",
  version: "0.1.0",
  author: "TheOneGIS (Zhenyu Tan)",
  contact: "614106917@qq.com",
  homepage: "https://theonegis.github.io",
  licenseName: "PolyForm Noncommercial License 1.0.0",
  copyright: "Copyright (c) 2026 Zhenyu Tan",
  licenseSummary:
    "本软件可免费用于个人学习、教学、研究与非营利交流。任何商业使用、再分发或将其用于营利性服务前，均须事先获得作者书面同意。",
};

export interface ThemeOption {
  id: ThemeId;
  label: string;
  color: string;
  deep: string;
  alt: string;
  rgb: string;
  dark?: boolean;
}

export const AURORA_THEMES: ThemeOption[] = [
  { id: "red", label: "暖红", color: "#db5d6b", deep: "#c54758", alt: "#ed7e7c", rgb: "219, 93, 107" },
  { id: "orange", label: "橙", color: "#df843d", deep: "#c96c2f", alt: "#efaa57", rgb: "223, 132, 61" },
  { id: "yellow", label: "黄", color: "#bd8b00", deep: "#9e7200", alt: "#dfb52a", rgb: "189, 139, 0" },
  { id: "green", label: "绿", color: "#439c66", deep: "#348452", alt: "#73bd7d", rgb: "67, 156, 102" },
  { id: "cyan", label: "极光青", color: "#348e9b", deep: "#0c666e", alt: "#55b4be", rgb: "52, 142, 155" },
  { id: "blue", label: "蓝", color: "#4a7fc9", deep: "#386aae", alt: "#709ee2", rgb: "74, 127, 201" },
  { id: "purple", label: "紫", color: "#706bdd", deep: "#5853bc", alt: "#9b96ea", rgb: "112, 107, 221" },
  { id: "violet", label: "堇紫", color: "#9965c9", deep: "#814eaf", alt: "#ba7bd9", rgb: "153, 101, 201" },
  { id: "black", label: "墨", color: "#22232c", deep: "#5fd0bf", alt: "#4cbdb3", rgb: "133, 230, 215", dark: true },
];

export const AI_PROVIDERS: Array<{ id: ProviderId; label: string; url: string }> = [
  { id: "doubao", label: "豆包", url: "https://www.doubao.com/chat" },
  { id: "deepseek", label: "DeepSeek", url: "https://chat.deepseek.com" },
  { id: "chatgpt", label: "ChatGPT", url: "https://chatgpt.com" },
  { id: "gemini", label: "Gemini", url: "https://gemini.google.com" },
  { id: "local", label: "本地 LLM", url: "http://127.0.0.1:11434" },
];

export const DEFAULT_CONTEXT_COMMANDS: ContextCommand[] = [
  {
    id: "understand-word",
    icon: "💡",
    label: "帮我理解这个词的含义",
    template: "请结合阅读上下文，帮我理解这个词的含义、词性及典型用法：\n\n「{{selection}}」",
    shortcut: "⌘1",
    isDefault: true,
  },
  {
    id: "explain-sentence",
    icon: "📖",
    label: "帮我解释这句话的意思",
    template: "请结合《{{book_title}}》({{page}}) 的上下文，帮我拆解并解释这句话的意思：\n\n「{{selection}}」",
    shortcut: "⌘2",
    isDefault: true,
  },
  {
    id: "translate-academic",
    icon: "🌐",
    label: "翻译为地道学术中文",
    template: "请将以下内容翻译为准确、地道的学术中文（关键术语保留英文原文）：\n\n{{selection}}",
    shortcut: "⌘3",
  },
  {
    id: "summarize-claim",
    icon: "🧠",
    label: "提炼核心论点与逻辑",
    template: "请提炼这段内容的核心论点、前提假设与推理逻辑：\n\n{{selection}}",
    shortcut: "⌘4",
  },
];

export const DEFAULT_SETTINGS: AppSettings = {
  theme: "cyan",
  customAccentHex: "#348e9b",
  useCustomAccent: false,
  uiFont: SYSTEM_FONT_VALUE,
  uiScale: 1,
  epubFont: '"Songti SC", "SimSun", Georgia, serif',
  epubFontSize: 16,
  epubLineHeight: 1.75,
  epubPaper: "cyan",
  epubLayout: "flow",
  activeProvider: "deepseek",
  contextCommands: DEFAULT_CONTEXT_COMMANDS,
  localKind: "ollama",
  localBaseUrl: "http://127.0.0.1:11434",
  localModel: "qwen2.5-vl:7b",
  localSystemPrompt: "你是 AuroraPDF 内置研读助手。请结合用户框选文本或截图，用清晰、有条理的中文回答。",
};

export function formatPromptTemplate(
  template: string,
  selection: string,
  bookTitle: string,
  pageLabel: string,
): string {
  return template
    .replace(/\{\{\s*selection\s*\}\}/g, selection.trim())
    .replace(/\{\{\s*book_title\s*\}\}/g, bookTitle)
    .replace(/\{\{\s*page\s*\}\}/g, pageLabel);
}

export function hexToRgbString(hex: string): string {
  const clean = hex.replace("#", "").trim();
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return "52, 142, 155";
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return `${r}, ${g}, ${b}`;
}

export function loadSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_STORAGE_KEY);
    if (!raw) return DEFAULT_SETTINGS;
    const parsed = JSON.parse(raw) as Partial<AppSettings>;
    return {
      ...DEFAULT_SETTINGS,
      ...parsed,
      contextCommands:
        Array.isArray(parsed.contextCommands) && parsed.contextCommands.length > 0
          ? parsed.contextCommands
          : DEFAULT_CONTEXT_COMMANDS,
    };
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export function saveSettings(settings: AppSettings): void {
  try {
    localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage quota errors in restricted webviews.
  }
}
