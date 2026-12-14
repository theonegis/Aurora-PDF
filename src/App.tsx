import { useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
  AURORA_THEMES,
  formatPromptTemplate,
  hexToRgbString,
  loadSettings,
  saveSettings,
  SYSTEM_FONT_VALUE,
} from "./config";
import type {
  AppSettings,
  ContextCommand,
  LocalChatMessage,
  OpenDoc,
  SelectionContextMenuState,
} from "./types";
import { PdfViewer } from "./components/PdfViewer";
import { EpubViewer } from "./components/EpubViewer";
import { AiWorkspace } from "./components/AiWorkspace";
import { SettingsModal } from "./components/SettingsModal";

type LoadedDocResponse =
  | {
      kind: "pdf";
      fileName: string;
      path: string;
      title: string;
      dataBase64: string;
    }
  | {
      kind: "epub";
      fileName: string;
      path: string;
      title: string;
      author: string;
      chapters: Array<{ id: string; title: string; href: string; html: string }>;
      toc: Array<{ id: string; label: string; chapterIndex: number }>;
    };

function base64ToUint8Array(b64: string): Uint8Array {
  const binary = atob(b64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function detectPlatform(): "macos" | "windows" | "linux" {
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes("mac")) return "macos";
  if (ua.includes("win")) return "windows";
  return "linux";
}

function defaultSystemFontStack(platform: "macos" | "windows" | "linux"): string {
  switch (platform) {
    case "macos":
      return '"PingFang SC", "PingFang TC", -apple-system, BlinkMacSystemFont, system-ui, sans-serif';
    case "windows":
      return '"Microsoft YaHei UI", "Microsoft YaHei", system-ui, "Segoe UI", sans-serif';
    case "linux":
      return 'system-ui, ui-sans-serif, "Noto Sans CJK SC", "Source Han Sans SC", "WenQuanYi Micro Hei", sans-serif';
  }
}

export default function App() {
  const [settings, setSettings] = useState<AppSettings>(() => loadSettings());
  const [docs, setDocs] = useState<OpenDoc[]>([]);
  const [activeDocId, setActiveDocId] = useState<string>("");
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [captureMode, setCaptureMode] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [splitRatio, setSplitRatio] = useState(0.56);
  const [settingsTab, setSettingsTab] = useState<"appearance" | "ai" | "about" | null>(
    null,
  );
  const [contextMenu, setContextMenu] = useState<SelectionContextMenuState | null>(null);
  const [localMessages, setLocalMessages] = useState<LocalChatMessage[]>([]);
  const [localBusy, setLocalBusy] = useState(false);
  const [cloudNotice, setCloudNotice] = useState("");
  const [maximized, setMaximized] = useState(false);

  const splitContainerRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const activeStreamMsgIdRef = useRef<string | null>(null);
  const platform = useMemo(() => detectPlatform(), []);
  const hasCustomWindowControls = platform !== "macos" && isTauri();

  const activeDoc: OpenDoc | undefined = docs.find((d) => d.id === activeDocId) ?? docs[0];

  useEffect(() => {
    saveSettings(settings);
  }, [settings]);

  // Reveal window on mount once React commits.
  useEffect(() => {
    if (!isTauri()) return;
    const win = getCurrentWindow();
    void win
      .show()
      .then(() => {
        window.dispatchEvent(new Event("resize"));
      })
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    if (!hasCustomWindowControls) return;
    const win = getCurrentWindow();
    let active = true;
    let latestQuery = 0;
    const syncMaximized = async () => {
      const query = ++latestQuery;
      const value = await win.isMaximized();
      if (active && query === latestQuery) setMaximized(value);
    };
    const subscription = win.onResized(() => {
      void syncMaximized().catch(console.error);
    });
    void subscription.then(syncMaximized).catch(console.error);

    return () => {
      active = false;
      void subscription.then((unlisten) => unlisten()).catch(console.error);
    };
  }, [hasCustomWindowControls]);

  // Listen to streaming chunks from Rust local_llm module.
  useEffect(() => {
    if (!isTauri()) return;
    const unlistenPromise = listen<{
      requestId: string;
      delta: string;
      done: boolean;
      error?: string;
      tokensPerSec?: number;
    }>("local-llm-stream", (event) => {
      const { requestId, delta, done, error, tokensPerSec } = event.payload;
      setLocalMessages((prev) =>
        prev.map((m) => {
          if (m.id !== requestId) return m;
          return {
            ...m,
            content: m.content + (delta || ""),
            streaming: !done,
            error: error || m.error,
            tokensPerSec: tokensPerSec ?? m.tokensPerSec,
          };
        }),
      );
      if (done && activeStreamMsgIdRef.current === requestId) {
        activeStreamMsgIdRef.current = null;
        setLocalBusy(false);
      }
    });

    return () => {
      void unlistenPromise.then((fn) => fn());
    };
  }, []);

  // Global keyboard shortcuts & click-outside dismissal for context menu.
  useEffect(() => {
    const closeMenu = () => setContextMenu(null);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setContextMenu(null);
        setCaptureMode(false);
        setSettingsTab(null);
      }
      if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        if (activeDoc?.kind === "pdf") {
          setCaptureMode((prev) => !prev);
        }
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        if (activeDoc?.kind === "pdf") {
          setSearchOpen((prev) => !prev);
        }
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void handleOpenDocumentDialog();
      }
    };

    window.addEventListener("click", closeMenu);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("click", closeMenu);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [activeDoc]);

  const themeVars = useMemo(() => {
    const themeObj =
      AURORA_THEMES.find((t) => t.id === settings.theme) ?? AURORA_THEMES[4];
    const isDark = Boolean(themeObj.dark);
    const accent = settings.useCustomAccent
      ? settings.customAccentHex
      : themeObj.color;
    const accentRgb = settings.useCustomAccent
      ? hexToRgbString(settings.customAccentHex)
      : themeObj.rgb;
    const defaultStack = defaultSystemFontStack(platform);
    const uiFont =
      settings.uiFont === SYSTEM_FONT_VALUE
        ? defaultStack
        : `"${settings.uiFont}", ${defaultStack}`;

    return {
      isDark,
      style: {
        "--accent": accent,
        "--accent-deep": settings.useCustomAccent ? accent : themeObj.deep,
        "--accent-alt": settings.useCustomAccent ? accent : themeObj.alt,
        "--accent-rgb": accentRgb,
        "--soft-accent": `rgba(${accentRgb}, 0.14)`,
        "--ui-font": uiFont,
        "--ui-scale": String(settings.uiScale),
      } as CSSProperties,
    };
  }, [settings, platform]);

  const updateActiveDoc = (updater: (doc: OpenDoc) => OpenDoc) => {
    if (!activeDoc) return;
    setDocs((prev) => prev.map((d) => (d.id === activeDoc.id ? updater(d) : d)));
  };

  const handleOpenDocumentDialog = async () => {
    if (isTauri()) {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "PDF & EPUB 电子书", extensions: ["pdf", "epub"] }],
      });
      if (typeof selected !== "string" || !selected) return;
      try {
        const loaded = await invoke<LoadedDocResponse>("load_document", {
          path: selected,
        });
        const id = `doc-${Date.now()}`;
        const newDoc: OpenDoc =
          loaded.kind === "pdf"
            ? {
                id,
                kind: "pdf",
                fileName: loaded.fileName,
                path: loaded.path,
                title: loaded.title,
                bytes: base64ToUint8Array(loaded.dataBase64),
                currentPage: 1,
                numPages: 1,
                zoom: 1.15,
              }
            : {
                id,
                kind: "epub",
                fileName: loaded.fileName,
                path: loaded.path,
                title: loaded.title,
                author: loaded.author,
                chapters: loaded.chapters,
                toc: loaded.toc,
                currentChapter: 0,
              };
        setDocs((prev) => [...prev, newDoc]);
        setActiveDocId(id);
        setCaptureMode(false);
      } catch (err) {
        alert(`打开文件失败：${String(err)}`);
      }
    } else {
      fileInputRef.current?.click();
    }
  };

  const handleBrowserFileInput = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    if (file.name.toLowerCase().endsWith(".pdf")) {
      const buf = await file.arrayBuffer();
      const id = `doc-${Date.now()}`;
      setDocs((prev) => [
        ...prev,
        {
          id,
          kind: "pdf",
          fileName: file.name,
          path: "",
          title: file.name.replace(/\.pdf$/i, ""),
          bytes: new Uint8Array(buf),
          currentPage: 1,
          numPages: 1,
          zoom: 1.15,
        },
      ]);
      setActiveDocId(id);
    } else {
      alert("EPUB 文件的 ZIP 解析由桌面端 Rust 核心提供，请使用 Tauri 桌面端打开 EPUB 文件。");
    }
    e.target.value = "";
  };

  const closeDocTab = (id: string) => {
    const remaining = docs.filter((d) => d.id !== id);
    setDocs(remaining);
    if (activeDocId === id) {
      setActiveDocId(remaining[remaining.length - 1]?.id ?? "");
    }
    if (remaining.length === 0) {
      setCaptureMode(false);
      setSearchOpen(false);
    }
  };

  const sendToLocalModel = async (
    promptText: string,
    commandLabel?: string,
    imageDataUrl?: string,
  ) => {
    const userMsgId = `u-${Date.now()}`;
    const aiMsgId = `a-${Date.now()}`;
    const userMsg: LocalChatMessage = {
      id: userMsgId,
      role: "user",
      content: promptText,
      commandLabel,
      imageDataUrl,
    };
    const aiMsg: LocalChatMessage = {
      id: aiMsgId,
      role: "assistant",
      content: "",
      streaming: true,
    };

    const historyForApi = [
      ...localMessages.slice(-8).map((m) => ({
        role: m.role,
        content: m.content,
        imageBase64: m.imageDataUrl ?? null,
      })),
      {
        role: "user",
        content: promptText,
        imageBase64: imageDataUrl ?? null,
      },
    ];

    setLocalMessages((prev) => [...prev, userMsg, aiMsg]);
    setLocalBusy(true);
    activeStreamMsgIdRef.current = aiMsgId;

    if (!isTauri()) {
      setTimeout(() => {
        setLocalMessages((prev) =>
          prev.map((m) =>
            m.id === aiMsgId
              ? {
                  ...m,
                  streaming: false,
                  content:
                    "【浏览器预览回复】在 Tauri 桌面端运行时，此消息会直接流式转发至本地 Ollama / llama.cpp 服务并解析您的划词或截图内容。",
                }
              : m,
          ),
        );
        setLocalBusy(false);
      }, 400);
      return;
    }

    try {
      await invoke("chat_local_llm_stream", {
        request: {
          requestId: aiMsgId,
          kind: settings.localKind,
          baseUrl: settings.localBaseUrl,
          model: settings.localModel,
          messages: historyForApi,
          systemPrompt: settings.localSystemPrompt,
        },
      });
    } catch (err) {
      setLocalMessages((prev) =>
        prev.map((m) =>
          m.id === aiMsgId
            ? { ...m, streaming: false, error: String(err) }
            : m,
        ),
      );
      setLocalBusy(false);
    }
  };

  const dispatchPromptToActiveAi = async (
    promptText: string,
    commandLabel?: string,
    imageDataUrl?: string,
  ) => {
    if (settings.activeProvider === "local") {
      await sendToLocalModel(promptText, commandLabel, imageDataUrl);
      return;
    }

    if (!isTauri()) {
      setCloudNotice(`已准备发送给 ${settings.activeProvider}：${promptText.slice(0, 36)}…`);
      return;
    }

    try {
      await invoke("send_prompt_to_provider", {
        providerId: settings.activeProvider,
        prompt: promptText,
        imageDataUrl: imageDataUrl ?? null,
      });
      setCloudNotice(`✓ 已发送至 ${settings.activeProvider}`);
      setTimeout(() => setCloudNotice(""), 2600);
    } catch (err) {
      try {
        await writeText(promptText);
      } catch {
        // Ignore clipboard errors.
      }
      setCloudNotice(`提示词已复制到剪贴板 (${String(err).slice(0, 26)})`);
    }
  };

  const handleRunContextCommand = (cmd: ContextCommand) => {
    if (!contextMenu) return;
    const formatted = formatPromptTemplate(
      cmd.template,
      contextMenu.selectedText,
      activeDoc?.title ?? "当前文档",
      contextMenu.pageOrChapterLabel,
    );
    const label = `${cmd.icon} ${cmd.label}`;
    setContextMenu(null);
    void dispatchPromptToActiveAi(formatted, label);
  };

  const handleSendAreaCapture = (imageDataUrl: string, customPrompt?: string) => {
    const prompt =
      customPrompt ||
      `请结合《${activeDoc?.title ?? "文档"}》当前页上下文，帮我详细解释这张截图中的内容、图表或公式含义。`;
    void dispatchPromptToActiveAi(prompt, "⛶ 区域截图提问", imageDataUrl);
  };

  const handleCopyAreaCapture = async (imageDataUrl: string) => {
    if (isTauri()) {
      try {
        await invoke("copy_image_to_clipboard", { imageDataUrl });
        setCloudNotice("✓ 选区截图已复制到系统剪贴板");
        setTimeout(() => setCloudNotice(""), 2200);
      } catch (err) {
        alert(`复制截图失败：${String(err)}`);
      }
    }
  };

  const startSplitDrag = (e: React.MouseEvent) => {
    e.preventDefault();
    const container = splitContainerRef.current;
    if (!container) return;
    const onMove = (ev: MouseEvent) => {
      const rect = container.getBoundingClientRect();
      if (rect.width <= 0) return;
      const ratio = (ev.clientX - rect.left) / rect.width;
      setSplitRatio(Math.min(0.72, Math.max(0.35, ratio)));
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  return (
    <div
      className="aurora-app"
      data-platform={platform}
      data-maximized={maximized}
      data-dark={themeVars.isDark ? "true" : "false"}
      style={themeVars.style}
    >
      <input
        ref={fileInputRef}
        type="file"
        accept=".pdf,.epub"
        hidden
        onChange={handleBrowserFileInput}
      />

      {/* Unified 44px Top Chrome */}
      <header className="top-chrome" data-tauri-drag-region="deep">
        <div className="chrome-left">
          <img src="/aurora.svg" className="chrome-brand-logo" alt="AuroraPDF" />
          <div className="doc-tabs">
            {docs.map((doc) => (
              <div
                key={doc.id}
                role="tab"
                tabIndex={0}
                className={`doc-tab ${doc.id === activeDoc?.id ? "is-active" : ""}`}
                onClick={() => {
                  setActiveDocId(doc.id);
                  setCaptureMode(false);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") setActiveDocId(doc.id);
                }}
              >
                <span className="doc-ext">{doc.kind.toUpperCase()}</span>
                <span className="doc-tab-title">{doc.fileName}</span>
                <button
                  type="button"
                  className="doc-tab-close"
                  aria-label={`关闭 ${doc.fileName}`}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    closeDocTab(doc.id);
                  }}
                >
                  ✕
                </button>
              </div>
            ))}
          </div>
          <button
            type="button"
            className="open-file-btn"
            onClick={() => void handleOpenDocumentDialog()}
          >
            ＋ 打开文件
          </button>
        </div>

        {/* Context-Sensitive PDF / EPUB Controls */}
        {activeDoc?.kind === "pdf" ? (
          <div className="center-controls">
            <button
              type="button"
              className={`ctrl-btn ${sidebarOpen ? "is-active" : ""}`}
              onClick={() => setSidebarOpen((v) => !v)}
            >
              ◧ 目录
            </button>
            <span className="ctrl-sep" />
            <button
              type="button"
              className="ctrl-btn"
              disabled={activeDoc.currentPage <= 1}
              onClick={() =>
                updateActiveDoc((d) =>
                  d.kind === "pdf"
                    ? { ...d, currentPage: Math.max(1, d.currentPage - 1) }
                    : d,
                )
              }
            >
              ‹
            </button>
            <span className="page-readout">
              {activeDoc.currentPage} / {activeDoc.numPages}
            </span>
            <button
              type="button"
              className="ctrl-btn"
              disabled={activeDoc.currentPage >= activeDoc.numPages}
              onClick={() =>
                updateActiveDoc((d) =>
                  d.kind === "pdf"
                    ? { ...d, currentPage: Math.min(d.numPages, d.currentPage + 1) }
                    : d,
                )
              }
            >
              ›
            </button>
            <span className="ctrl-sep" />
            <button
              type="button"
              className="ctrl-btn"
              onClick={() =>
                updateActiveDoc((d) =>
                  d.kind === "pdf"
                    ? { ...d, zoom: Math.max(0.5, Number((d.zoom - 0.15).toFixed(2))) }
                    : d,
                )
              }
            >
              −
            </button>
            <span className="page-readout">{Math.round(activeDoc.zoom * 100)}%</span>
            <button
              type="button"
              className="ctrl-btn"
              onClick={() =>
                updateActiveDoc((d) =>
                  d.kind === "pdf"
                    ? { ...d, zoom: Math.min(3.0, Number((d.zoom + 0.15).toFixed(2))) }
                    : d,
                )
              }
            >
              +
            </button>
            <span className="ctrl-sep" />
            <button
              type="button"
              className={`ctrl-btn ${!captureMode ? "is-active" : ""}`}
              onClick={() => setCaptureMode(false)}
            >
              ✎ 划词
            </button>
            <button
              type="button"
              className={`ctrl-btn ${captureMode ? "is-active" : ""}`}
              onClick={() => setCaptureMode((v) => !v)}
              title="图片型 PDF 框选截图提问 (⌘+Shift+A)"
            >
              ⛶ 截图
            </button>
          </div>
        ) : (
          activeDoc?.kind === "epub" && (
            <div className="center-controls">
              <button
                type="button"
                className={`ctrl-btn ${sidebarOpen ? "is-active" : ""}`}
                onClick={() => setSidebarOpen((v) => !v)}
              >
                ◧ 目录
              </button>
              <span className="ctrl-sep" />
              <span className="page-readout">
                Ch.{activeDoc.currentChapter + 1} / {activeDoc.chapters.length}
              </span>
              <span className="ctrl-sep" />
              <button
                type="button"
                className={`ctrl-btn ${settings.epubLayout === "dual" ? "is-active" : ""}`}
                onClick={() =>
                  setSettings((prev) => ({ ...prev, epubLayout: "dual" }))
                }
              >
                双栏
              </button>
              <button
                type="button"
                className={`ctrl-btn ${settings.epubLayout === "flow" ? "is-active" : ""}`}
                onClick={() =>
                  setSettings((prev) => ({ ...prev, epubLayout: "flow" }))
                }
              >
                流式
              </button>
              <span className="ctrl-sep" />
              <div className="paper-dots" title="快速切换纸张背景">
                {(
                  [
                    { id: "cyan", bg: "#eef8f8", label: "青瓷" },
                    { id: "white", bg: "#ffffff", label: "纯白" },
                    { id: "sepia", bg: "#f6efe2", label: "羊皮纸" },
                    { id: "night", bg: "#112831", label: "夜间" },
                  ] as const
                ).map((paper) => (
                  <button
                    key={paper.id}
                    type="button"
                    title={paper.label}
                    className={`paper-dot ${settings.epubPaper === paper.id ? "is-active" : ""}`}
                    style={{ backgroundColor: paper.bg }}
                    onClick={() =>
                      setSettings((prev) => ({ ...prev, epubPaper: paper.id }))
                    }
                  />
                ))}
              </div>
            </div>
          )
        )}

        <div className="chrome-right">
          {searchOpen && activeDoc?.kind === "pdf" && (
            <input
              type="search"
              className="inline-search"
              autoFocus
              placeholder="搜索 PDF 关键词…"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
            />
          )}
          {activeDoc?.kind === "pdf" && (
            <button
              type="button"
              className="icon-pill"
              onClick={() => setSearchOpen((v) => !v)}
            >
              🔍 搜索
            </button>
          )}
          <button
            type="button"
            className="icon-pill"
            onClick={() => setSettingsTab("appearance")}
          >
            ⚙ 设置
          </button>

          {hasCustomWindowControls && (
            <div className="win-controls" role="group" aria-label="窗口控制">
              <button
                type="button"
                onClick={() => void getCurrentWindow().minimize().catch(console.error)}
                title="最小化"
                aria-label="最小化"
              >
                <svg className="win-minimize-icon" viewBox="0 0 12 12" aria-hidden="true">
                  <path d="M1.5 6h9" />
                </svg>
              </button>
              <button
                type="button"
                onClick={() => void getCurrentWindow().toggleMaximize().catch(console.error)}
                title={maximized ? "恢复窗口" : "最大化"}
                aria-label={maximized ? "恢复窗口" : "最大化"}
              >
                <svg viewBox="0 0 12 12" aria-hidden="true">
                  {maximized ? (
                    <path d="M3.5 3.5v-2h7v7h-2m-7-5h7v7h-7z" />
                  ) : (
                    <rect x="1.5" y="1.5" width="9" height="9" />
                  )}
                </svg>
              </button>
              <button
                type="button"
                className="win-close"
                onClick={() => void getCurrentWindow().close().catch(console.error)}
                title="关闭"
                aria-label="关闭"
              >
                <svg viewBox="0 0 12 12" aria-hidden="true">
                  <path d="m2 2 8 8m0-8-8 8" />
                </svg>
              </button>
            </div>
          )}
        </div>
      </header>

      {/* Main Split Workspace */}
      <main ref={splitContainerRef} className="workspace-split">
        <section
          className="left-document-pane"
          style={{ flex: `0 0 ${(splitRatio * 100).toFixed(2)}%` }}
        >
          {activeDoc?.kind === "pdf" ? (
            <PdfViewer
              docId={activeDoc.id}
              title={activeDoc.title}
              bytes={activeDoc.bytes}
              currentPage={activeDoc.currentPage}
              zoom={activeDoc.zoom}
              sidebarOpen={sidebarOpen}
              captureMode={captureMode}
              searchQuery={searchQuery}
              onNumPages={(numPages) =>
                updateActiveDoc((d) => (d.kind === "pdf" ? { ...d, numPages } : d))
              }
              onPageChange={(page) =>
                updateActiveDoc((d) =>
                  d.kind === "pdf" ? { ...d, currentPage: page } : d,
                )
              }
              onZoomChange={(zoom) =>
                updateActiveDoc((d) => (d.kind === "pdf" ? { ...d, zoom } : d))
              }
              onContextSelection={(selectedText, x, y, pageLabel) =>
                setContextMenu({
                  selectedText,
                  x,
                  y,
                  pageOrChapterLabel: pageLabel,
                })
              }
              onSendAreaCapture={handleSendAreaCapture}
              onCopyAreaCapture={(url) => void handleCopyAreaCapture(url)}
              onExitCaptureMode={() => setCaptureMode(false)}
            />
          ) : activeDoc?.kind === "epub" ? (
            <EpubViewer
              title={activeDoc.title}
              author={activeDoc.author}
              chapters={activeDoc.chapters}
              toc={activeDoc.toc}
              currentChapter={activeDoc.currentChapter}
              sidebarOpen={sidebarOpen}
              epubFont={settings.epubFont}
              epubFontSize={settings.epubFontSize}
              epubLineHeight={settings.epubLineHeight}
              epubPaper={settings.epubPaper}
              epubLayout={settings.epubLayout}
              onChapterChange={(index) =>
                updateActiveDoc((d) =>
                  d.kind === "epub" ? { ...d, currentChapter: index } : d,
                )
              }
              onFontSizeChange={(fontSize) =>
                setSettings((prev) => ({ ...prev, epubFontSize: fontSize }))
              }
              onContextSelection={(selectedText, x, y, chapterLabel) =>
                setContextMenu({
                  selectedText,
                  x,
                  y,
                  pageOrChapterLabel: chapterLabel,
                })
              }
            />
          ) : (
            <div className="empty-reader-stage">
              <div className="empty-reader-card">
                <img src="/aurora.svg" className="empty-reader-logo" alt="AuroraPDF Logo" />
                <h1>AuroraPDF · 智能体协同阅读器</h1>
                <p>
                  打开本地 PDF 或 EPUB 电子书，划词右键或框选截图即可联动右侧豆包、DeepSeek、ChatGPT、Gemini 与本地 LLM。
                </p>
                <button
                  type="button"
                  className="primary-btn empty-open-btn"
                  onClick={() => void handleOpenDocumentDialog()}
                >
                  ＋ 打开 PDF / EPUB 文件 (⌘O)
                </button>
              </div>
            </div>
          )}
        </section>

        <div
          className="split-resizer"
          role="separator"
          aria-orientation="vertical"
          onMouseDown={startSplitDrag}
        >
          <span className="split-grip" />
        </div>

        <AiWorkspace
          settings={settings}
          hideNativeWebview={settingsTab !== null}
          localMessages={localMessages}
          localBusy={localBusy}
          onSelectProvider={(provider) =>
            setSettings((prev) => ({ ...prev, activeProvider: provider }))
          }
          onSendLocalPrompt={(text, img) => void sendToLocalModel(text, undefined, img)}
          onClearLocalChat={() => setLocalMessages([])}
          onOpenSettings={(tab = "ai") => setSettingsTab(tab)}
          lastCloudPromptNotice={cloudNotice}
        />
      </main>

      {/* Customizable Right-Click Context Menu */}
      {contextMenu && (
        <div
          className="floating-ctx-menu"
          style={{
            left: Math.min(contextMenu.x, window.innerWidth - 280),
            top: Math.min(contextMenu.y, window.innerHeight - 240),
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <div className="ctx-head">
            <span>发送选中内容至右侧 AI</span>
            <span>{contextMenu.selectedText.length} 字</span>
          </div>
          {settings.contextCommands.map((cmd) => (
            <button
              key={cmd.id}
              type="button"
              className="ctx-item"
              onClick={() => handleRunContextCommand(cmd)}
            >
              <span>
                {cmd.icon} {cmd.label}
              </span>
              {cmd.shortcut && <span className="ctx-kbd">{cmd.shortcut}</span>}
            </button>
          ))}
        </div>
      )}

      {/* Settings Modal */}
      {settingsTab !== null && (
        <SettingsModal
          settings={settings}
          initialTab={settingsTab}
          onUpdate={setSettings}
          onClose={() => setSettingsTab(null)}
        />
      )}
    </div>
  );
}
