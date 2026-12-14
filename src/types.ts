export type ThemeId =
  | "red"
  | "orange"
  | "yellow"
  | "green"
  | "cyan"
  | "blue"
  | "purple"
  | "violet"
  | "black";

export type ProviderId = "doubao" | "deepseek" | "chatgpt" | "gemini" | "local";
export type CloudProviderId = Exclude<ProviderId, "local">;

export type LocalEndpointKind = "ollama" | "llamacpp";
export type EpubLayoutMode = "dual" | "flow";
export type EpubPaperTheme = "cyan" | "white" | "sepia" | "night";

export interface ContextCommand {
  id: string;
  icon: string;
  label: string;
  template: string;
  shortcut?: string;
  isDefault?: boolean;
}

export interface AppSettings {
  theme: ThemeId;
  customAccentHex: string;
  useCustomAccent: boolean;
  uiFont: string;
  uiScale: number;
  epubFont: string;
  epubFontSize: number;
  epubLineHeight: number;
  epubPaper: EpubPaperTheme;
  epubLayout: EpubLayoutMode;
  activeProvider: ProviderId;
  contextCommands: ContextCommand[];
  localKind: LocalEndpointKind;
  localBaseUrl: string;
  localModel: string;
  localSystemPrompt: string;
}

export interface EpubTocItem {
  id: string;
  label: string;
  chapterIndex: number;
}

export interface EpubChapter {
  id: string;
  title: string;
  href: string;
  html: string;
}

export type OpenDoc =
  | {
      id: string;
      kind: "pdf";
      fileName: string;
      path: string;
      title: string;
      bytes: Uint8Array;
      currentPage: number;
      numPages: number;
      zoom: number;
    }
  | {
      id: string;
      kind: "epub";
      fileName: string;
      path: string;
      title: string;
      author: string;
      chapters: EpubChapter[];
      toc: EpubTocItem[];
      currentChapter: number;
    };

export interface SelectionContextMenuState {
  x: number;
  y: number;
  selectedText: string;
  pageOrChapterLabel: string;
}

export interface LocalChatMessage {
  id: string;
  role: "user" | "assistant";
  content: string;
  commandLabel?: string;
  imageDataUrl?: string;
  tokensPerSec?: number;
  streaming?: boolean;
  error?: string;
}

export interface ProviderSessionInfo {
  id: CloudProviderId;
  label: string;
  url: string;
  profilePath: string;
  hasSessionData: boolean;
  activeLoaded: boolean;
}
