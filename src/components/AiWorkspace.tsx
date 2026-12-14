import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AI_PROVIDERS } from "../config";
import type {
  AppSettings,
  LocalChatMessage,
  ProviderId,
} from "../types";

const MIN_COMPOSER_HEIGHT = 88;
const MAX_COMPOSER_HEIGHT = 360;
const DEFAULT_COMPOSER_HEIGHT = 136;

interface AiWorkspaceProps {
  settings: AppSettings;
  hideNativeWebview: boolean;
  localMessages: LocalChatMessage[];
  localBusy: boolean;
  onSelectProvider: (provider: ProviderId) => void;
  onSendLocalPrompt: (text: string, imageDataUrl?: string) => void;
  onClearLocalChat: () => void;
  onOpenSettings: (tab?: "appearance" | "ai" | "about") => void;
  lastCloudPromptNotice: string;
}

export function AiWorkspace({
  settings,
  hideNativeWebview,
  localMessages,
  localBusy,
  onSelectProvider,
  onSendLocalPrompt,
  onClearLocalChat,
  onOpenSettings,
  lastCloudPromptNotice,
}: AiWorkspaceProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chatScrollRef = useRef<HTMLDivElement>(null);
  const [composerText, setComposerText] = useState("");
  const [composerHeight, setComposerHeight] = useState<number>(DEFAULT_COMPOSER_HEIGHT);
  const [copiedMsgId, setCopiedMsgId] = useState<string | null>(null);

  const activeProviderMeta =
    AI_PROVIDERS.find((p) => p.id === settings.activeProvider) ?? AI_PROVIDERS[1];
  const isCloud = settings.activeProvider !== "local";

  // Synchronize native child WebView bounds with the host element rectangle.
  useEffect(() => {
    if (!isTauri()) return;
    const el = hostRef.current;

    const pushBounds = () => {
      if (!el || hideNativeWebview || !isCloud) {
        void invoke("sync_provider_webview", {
          activeProvider: settings.activeProvider,
          visible: false,
          x: 0,
          y: 0,
          width: 0,
          height: 0,
        }).catch(() => undefined);
        return;
      }

      const rect = el.getBoundingClientRect();
      void invoke("sync_provider_webview", {
        activeProvider: settings.activeProvider,
        visible: rect.width > 20 && rect.height > 20,
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      }).catch(() => undefined);
    };

    pushBounds();
    const ro = el ? new ResizeObserver(pushBounds) : null;
    if (el && ro) ro.observe(el);
    window.addEventListener("resize", pushBounds);
    const unlistenResize = listen("tauri://resize", pushBounds);

    return () => {
      ro?.disconnect();
      window.removeEventListener("resize", pushBounds);
      void unlistenResize.then((fn) => fn());
    };
  }, [settings.activeProvider, hideNativeWebview, isCloud]);

  useEffect(() => {
    if (chatScrollRef.current) {
      chatScrollRef.current.scrollTop = chatScrollRef.current.scrollHeight;
    }
  }, [localMessages]);

  const handleReloadCloud = () => {
    if (!isTauri() || !isCloud) return;
    void invoke("reload_provider_webview", {
      providerId: settings.activeProvider,
    });
  };

  const handleOpenLoginWindow = () => {
    if (!isTauri() || !isCloud) return;
    void invoke("open_provider_login_window", {
      providerId: settings.activeProvider,
    });
  };

  const handleLocalSubmit = () => {
    const trimmed = composerText.trim();
    if (!trimmed || localBusy) return;
    setComposerText("");
    onSendLocalPrompt(trimmed);
  };

  const handleCopyText = async (id: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedMsgId(id);
      setTimeout(() => setCopiedMsgId(null), 1400);
    } catch {
      // Ignore clipboard rejection.
    }
  };

  const startComposerResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const startY = e.clientY;
    const startHeight = composerHeight;

    const onMove = (ev: MouseEvent) => {
      const next = Math.min(
        MAX_COMPOSER_HEIGHT,
        Math.max(MIN_COMPOSER_HEIGHT, startHeight + (startY - ev.clientY)),
      );
      setComposerHeight(next);
    };

    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  return (
    <aside className="ai-dock" aria-label="AI 辅助阅读面板">
      <div className="model-bar">
        <div className="model-pills" role="tablist" aria-label="模型切换">
          {AI_PROVIDERS.map((provider) => {
            const active = settings.activeProvider === provider.id;
            return (
              <button
                key={provider.id}
                type="button"
                role="tab"
                aria-selected={active}
                className={`model-pill ${active ? "is-active" : ""}`}
                onClick={() => onSelectProvider(provider.id)}
              >
                <span
                  className={provider.id === "local" ? "dot-local" : "dot-live"}
                />
                <span>{provider.label}</span>
              </button>
            );
          })}
        </div>

        <div className="wv-actions">
          {isCloud && lastCloudPromptNotice && (
            <span className="cloud-toast-pill">{lastCloudPromptNotice}</span>
          )}
          {isCloud ? (
            <>
              <button
                type="button"
                className="wv-mini-btn"
                title="独立登录 / 切换账号"
                onClick={handleOpenLoginWindow}
              >
                🔑
              </button>
              <button
                type="button"
                className="wv-mini-btn"
                title="刷新当前模型网页"
                onClick={handleReloadCloud}
              >
                ↻
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                className="wv-mini-btn"
                title="在设置中配置本地 LLM 服务地址与模型"
                onClick={() => onOpenSettings("ai")}
              >
                ⚙
              </button>
              <button
                type="button"
                className="wv-mini-btn"
                title="清空本地对话"
                onClick={onClearLocalChat}
              >
                🗑
              </button>
            </>
          )}
        </div>
      </div>

      {isCloud ? (
        <div ref={hostRef} className="webview-host-slot">
          {!isTauri() && (
            <div className="webview-browser-placeholder">
              <strong>{activeProviderMeta.label} 原生 WebView 挂载区</strong>
              <p>
                在桌面端运行时，此处由 Tauri 2 原生子 WebView 实时渲染{" "}
                <code>{activeProviderMeta.url}</code> 并自动保存登录态与注入划词提问。
              </p>
              {lastCloudPromptNotice && (
                <div className="notice-pill">{lastCloudPromptNotice}</div>
              )}
              <button
                type="button"
                className="secondary-pill"
                onClick={() => onSelectProvider("local")}
              >
                切换到本地 LLM 交互视图预览
              </button>
            </div>
          )}
        </div>
      ) : (
        <div className="local-llm-view">
          <div ref={chatScrollRef} className="local-chat-scroll">
            {localMessages.length === 0 ? (
              <div className="local-empty-card">
                <strong>本地 LLM 交互视图就绪</strong>
                <p>
                  选中左侧 PDF / EPUB 中的单词或句子右键提问，或使用「⛶ 截图」框选公式图片直接发送。服务地址与模型可在「设置 → AI 凭证与菜单」中配置。
                </p>
              </div>
            ) : (
              localMessages.map((msg) =>
                msg.role === "user" ? (
                  <div key={msg.id} className="msg-user">
                    {msg.commandLabel && (
                      <div className="msg-cmd">{msg.commandLabel}</div>
                    )}
                    {msg.imageDataUrl && (
                      <img
                        src={msg.imageDataUrl}
                        alt="PDF 选区截图"
                        className="msg-shot-img"
                      />
                    )}
                    <div className="msg-user-text">{msg.content}</div>
                  </div>
                ) : (
                  <div key={msg.id} className="msg-ai">
                    <div className="msg-ai-head">
                      <span>{settings.localModel}</span>
                      <div className="msg-ai-meta">
                        {msg.tokensPerSec && (
                          <span>{msg.tokensPerSec.toFixed(1)} tok/s</span>
                        )}
                        {msg.content && (
                          <button
                            type="button"
                            className="copy-reply-btn"
                            onClick={() => void handleCopyText(msg.id, msg.content)}
                          >
                            {copiedMsgId === msg.id ? "✓ 已复制" : "复制"}
                          </button>
                        )}
                      </div>
                    </div>
                    {msg.error ? (
                      <div className="msg-error">{msg.error}</div>
                    ) : (
                      <div className="msg-ai-body">
                        {msg.content || (msg.streaming ? "正在思考…" : "")}
                        {msg.streaming && <span className="streaming-caret" />}
                      </div>
                    )}
                  </div>
                ),
              )
            )}
          </div>

          <div
            className="composer-resizer"
            role="separator"
            aria-orientation="horizontal"
            aria-label="拖动调整输入对话框高度"
            onMouseDown={startComposerResize}
          >
            <span className="composer-grip" />
          </div>

          <div
            className="local-composer"
            style={{ height: `${composerHeight}px` }}
          >
            <textarea
              value={composerText}
              placeholder={`向本地模型提问当前文档内容… (Enter 发送，Shift+Enter 换行)`}
              onChange={(e) => setComposerText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  handleLocalSubmit();
                }
              }}
            />
            <button
              type="button"
              className="send-pill"
              disabled={localBusy || !composerText.trim()}
              onClick={handleLocalSubmit}
            >
              {localBusy ? "生成中" : "发送"}
            </button>
          </div>
        </div>
      )}
    </aside>
  );
}
