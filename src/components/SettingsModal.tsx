import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { getSystemFonts } from "tauri-plugin-system-fonts-api";
import {
  AURORA_THEMES,
  AUTHOR_INFO,
  DEFAULT_CONTEXT_COMMANDS,
  DEFAULT_SETTINGS,
  SYSTEM_FONT_VALUE,
} from "../config";
import type {
  AppSettings,
  CloudProviderId,
  ContextCommand,
  ProviderSessionInfo,
} from "../types";

interface SettingsModalProps {
  settings: AppSettings;
  initialTab?: "appearance" | "ai" | "about";
  onUpdate: (updater: (prev: AppSettings) => AppSettings) => void;
  onClose: () => void;
}

const FALLBACK_SYSTEM_FONTS: string[] = [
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

export function SettingsModal({
  settings,
  initialTab = "appearance",
  onUpdate,
  onClose,
}: SettingsModalProps) {
  const [tab, setTab] = useState<"appearance" | "ai" | "about">(initialTab);
  const [systemFonts, setSystemFonts] = useState<string[]>(FALLBACK_SYSTEM_FONTS);
  const [sessions, setSessions] = useState<ProviderSessionInfo[]>([]);
  const [detectedModels, setDetectedModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const [pingResult, setPingResult] = useState<string>("");
  const [newCmdLabel, setNewCmdLabel] = useState("");
  const [newCmdTemplate, setNewCmdTemplate] = useState("");

  useEffect(() => {
    let active = true;
    if (isTauri()) {
      getSystemFonts()
        .then((list) => {
          if (!active) return;
          const unique = Array.from(
            new Set(list.map((f) => f.name.trim()).filter(Boolean)),
          ).sort((a, b) => a.localeCompare(b));
          if (unique.length > 0) setSystemFonts(unique);
        })
        .catch(() => undefined);

      invoke<ProviderSessionInfo[]>("get_provider_sessions")
        .then((res) => {
          if (active) setSessions(res);
        })
        .catch(() => undefined);
    }
    return () => {
      active = false;
    };
  }, []);

  const refreshSessions = () => {
    if (!isTauri()) return;
    invoke<ProviderSessionInfo[]>("get_provider_sessions")
      .then(setSessions)
      .catch(() => undefined);
  };

  const handleOpenLogin = async (id: CloudProviderId) => {
    if (!isTauri()) return;
    await invoke("open_provider_login_window", { providerId: id });
    refreshSessions();
  };

  const handleClearSession = async (id: CloudProviderId) => {
    if (!isTauri()) return;
    await invoke("clear_provider_session", { providerId: id });
    refreshSessions();
  };

  const refreshLocalModels = async () => {
    if (!isTauri()) return;
    setLoadingModels(true);
    try {
      const models = await invoke<string[]>("list_local_llm_models", {
        kind: settings.localKind,
        baseUrl: settings.localBaseUrl,
      });
      setDetectedModels(models);
      if (models.length > 0) {
        onUpdate((prev) => ({
          ...prev,
          localModel: models.includes(prev.localModel) ? prev.localModel : models[0],
        }));
      }
    } catch {
      // Keep previously detected or manual model value when offline.
    } finally {
      setLoadingModels(false);
    }
  };

  useEffect(() => {
    if (tab === "ai" && isTauri()) {
      void refreshLocalModels();
    }
  }, [tab, settings.localKind, settings.localBaseUrl]);

  const handleTestLocal = async () => {
    if (!isTauri()) {
      setPingResult("仅桌面端可执行本地端口探测");
      return;
    }
    setPingResult("连接测试中…");
    try {
      const res = await invoke<{
        ok: boolean;
        latencyMs: number;
        models: string[];
        message: string;
      }>("test_local_llm_connection", {
        kind: settings.localKind,
        baseUrl: settings.localBaseUrl,
      });
      if (res.ok) {
        setDetectedModels(res.models);
        if (res.models.length > 0) {
          onUpdate((prev) => ({
            ...prev,
            localModel: res.models.includes(prev.localModel)
              ? prev.localModel
              : res.models[0],
          }));
        }
      }
      setPingResult(
        res.ok
          ? `✓ ${res.message} · 发现 ${res.models.length} 个模型`
          : `✕ ${res.message}`,
      );
    } catch (err) {
      setPingResult(`✕ ${String(err)}`);
    }
  };

  const addContextCommand = () => {
    const label = newCmdLabel.trim();
    if (!label) return;
    const template =
      newCmdTemplate.trim() || `${label}：\n\n{{selection}}`;
    const nextCmd: ContextCommand = {
      id: `cmd-${Date.now()}`,
      icon: "✦",
      label,
      template,
    };
    onUpdate((prev) => ({
      ...prev,
      contextCommands: [...prev.contextCommands, nextCmd],
    }));
    setNewCmdLabel("");
    setNewCmdTemplate("");
  };

  const removeContextCommand = (id: string) => {
    onUpdate((prev) => ({
      ...prev,
      contextCommands: prev.contextCommands.filter((c) => c.id !== id),
    }));
  };

  const restoreDefaultCommands = () => {
    onUpdate((prev) => ({
      ...prev,
      contextCommands: DEFAULT_CONTEXT_COMMANDS,
    }));
  };

  const openHomepage = () => {
    if (isTauri()) {
      void openUrl(AUTHOR_INFO.homepage);
    } else {
      window.open(AUTHOR_INFO.homepage, "_blank", "noopener,noreferrer");
    }
  };

  return (
    <div
      className="modal-scrim"
      role="dialog"
      aria-modal="true"
      aria-label="AuroraPDF 设置"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="settings-modal">
        <header className="modal-head">
          <h2 className="modal-title-brand">
            <img src="/aurora.svg" className="modal-brand-logo" alt="AuroraPDF" />
            <span>AuroraPDF 偏好设置</span>
          </h2>
          <div className="modal-tab-bar" role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={tab === "appearance"}
              className={`modal-tab-btn ${tab === "appearance" ? "is-active" : ""}`}
              onClick={() => setTab("appearance")}
            >
              外观与字体
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "ai"}
              className={`modal-tab-btn ${tab === "ai" ? "is-active" : ""}`}
              onClick={() => setTab("ai")}
            >
              AI 凭证与菜单
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "about"}
              className={`modal-tab-btn ${tab === "about" ? "is-active" : ""}`}
              onClick={() => setTab("about")}
            >
              软件信息与版权
            </button>
          </div>
          <button
            type="button"
            className="modal-close-btn"
            aria-label="关闭设置"
            onClick={onClose}
          >
            ✕
          </button>
        </header>

        <div className="modal-body">
          {tab === "appearance" && (
            <div className="modal-two-col">
              <section className="cfg-card">
                <div className="cfg-title">
                  <span>🎨 主题颜色</span>
                  <small>
                    {settings.useCustomAccent
                      ? settings.customAccentHex.toUpperCase()
                      : AURORA_THEMES.find((t) => t.id === settings.theme)?.label ?? "极光青"}
                  </small>
                </div>

                <div className="theme-grid" role="radiogroup" aria-label="界面主题色">
                  {AURORA_THEMES.map((theme) => (
                    <button
                      key={theme.id}
                      type="button"
                      className={`theme-swatch ${
                        !settings.useCustomAccent && settings.theme === theme.id
                          ? "is-selected"
                          : ""
                      }`}
                      onClick={() =>
                        onUpdate((prev) => ({
                          ...prev,
                          theme: theme.id,
                          useCustomAccent: false,
                        }))
                      }
                    >
                      <i style={{ backgroundColor: theme.color }} />
                      <span>{theme.label}</span>
                    </button>
                  ))}
                </div>

                <div className="custom-color-row">
                  <label htmlFor="custom-accent-picker">自定义主题主色</label>
                  <div className="color-picker-wrap">
                    <input
                      id="custom-accent-picker"
                      type="color"
                      value={settings.customAccentHex}
                      onChange={(e) =>
                        onUpdate((prev) => ({
                          ...prev,
                          customAccentHex: e.target.value,
                          useCustomAccent: true,
                        }))
                      }
                    />
                    <code>{settings.customAccentHex.toUpperCase()}</code>
                  </div>
                </div>

                <div className="font-section-box">
                  <div className="font-row-head">
                    <label htmlFor="ui-font-select">软件 UI 字体（系统字体）</label>
                    <small>{settings.uiFont === SYSTEM_FONT_VALUE ? "系统默认" : settings.uiFont}</small>
                  </div>
                  <select
                    id="ui-font-select"
                    className="native-select"
                    value={settings.uiFont}
                    onChange={(e) =>
                      onUpdate((prev) => ({ ...prev, uiFont: e.target.value }))
                    }
                  >
                    <option value={SYSTEM_FONT_VALUE}>系统默认（macOS 苹方 / Windows 微软雅黑 / Linux 系统字体）</option>
                    {systemFonts.map((fontName) => (
                      <option key={`ui-${fontName}`} value={fontName}>
                        {fontName}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="font-section-box">
                  <div className="font-row-head">
                    <label htmlFor="ui-scale-range">界面缩放</label>
                    <small>{Math.round(settings.uiScale * 100)}%</small>
                  </div>
                  <input
                    id="ui-scale-range"
                    type="range"
                    min="0.85"
                    max="1.25"
                    step="0.05"
                    value={settings.uiScale}
                    onChange={(e) =>
                      onUpdate((prev) => ({
                        ...prev,
                        uiScale: Number(e.target.value),
                      }))
                    }
                  />
                </div>
              </section>

              <section className="cfg-card">
                <div className="cfg-title">
                  <span>📖 EPUB 电子书排版与系统字体</span>
                  <small>{settings.epubFontSize}px</small>
                </div>

                <div className="font-section-box">
                  <div className="font-row-head">
                    <label htmlFor="epub-font-select">EPUB 阅读字体（从系统字体选择）</label>
                  </div>
                  <select
                    id="epub-font-select"
                    className="native-select"
                    value={settings.epubFont}
                    onChange={(e) =>
                      onUpdate((prev) => ({ ...prev, epubFont: e.target.value }))
                    }
                  >
                    <option value={DEFAULT_SETTINGS.epubFont}>
                      默认学术衬线（Songti SC / Georgia）
                    </option>
                    {systemFonts.map((fontName) => (
                      <option key={`epub-${fontName}`} value={`"${fontName}", serif`}>
                        {fontName}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="font-section-box">
                  <div className="font-row-head">
                    <label htmlFor="epub-size-range">正文字号</label>
                    <small>{settings.epubFontSize} px</small>
                  </div>
                  <input
                    id="epub-size-range"
                    type="range"
                    min="13"
                    max="24"
                    step="1"
                    value={settings.epubFontSize}
                    onChange={(e) =>
                      onUpdate((prev) => ({
                        ...prev,
                        epubFontSize: Number(e.target.value),
                      }))
                    }
                  />
                </div>

                <div className="font-section-box">
                  <div className="font-row-head">
                    <label htmlFor="epub-lh-range">行间距</label>
                    <small>{settings.epubLineHeight.toFixed(2)}</small>
                  </div>
                  <input
                    id="epub-lh-range"
                    type="range"
                    min="1.45"
                    max="2.1"
                    step="0.05"
                    value={settings.epubLineHeight}
                    onChange={(e) =>
                      onUpdate((prev) => ({
                        ...prev,
                        epubLineHeight: Number(e.target.value),
                      }))
                    }
                  />
                </div>

                <div
                  className="epub-font-preview"
                  style={{
                    fontFamily: settings.epubFont,
                    fontSize: `${Math.min(18, settings.epubFontSize)}px`,
                    lineHeight: settings.epubLineHeight,
                  }}
                >
                  EPUB 实时排版预览：Linearizability guarantees that every read returns the
                  most recent completed write. 极光阅读，静谧专注。
                </div>
              </section>
            </div>
          )}

          {tab === "ai" && (
            <div className="modal-two-col">
              <section className="cfg-card">
                <div className="cfg-title">
                  <span>🔐 云端 LLM 登录凭证</span>
                  <small>独立 Profile 持久化</small>
                </div>
                <div className="acc-grid">
                  {(sessions.length > 0
                    ? sessions
                    : ([
                        { id: "doubao", label: "豆包", hasSessionData: false },
                        { id: "deepseek", label: "DeepSeek", hasSessionData: false },
                        { id: "chatgpt", label: "ChatGPT", hasSessionData: false },
                        { id: "gemini", label: "Gemini", hasSessionData: false },
                      ] as ProviderSessionInfo[])
                  ).map((item) => (
                    <div key={item.id} className="acc-row">
                      <span className="acc-name">
                        <i className={item.hasSessionData ? "dot-ok" : "dot-wait"} />
                        {item.label}
                      </span>
                      <div className="acc-actions">
                        <button
                          type="button"
                          className="mini-btn"
                          onClick={() => void handleOpenLogin(item.id)}
                        >
                          登录
                        </button>
                        <button
                          type="button"
                          className="mini-btn is-muted"
                          onClick={() => void handleClearSession(item.id)}
                        >
                          清除
                        </button>
                      </div>
                    </div>
                  ))}
                </div>

                <div className="cfg-title" style={{ marginTop: 6 }}>
                  <span>🦙 本地 LLM 服务 (Ollama / llama.cpp)</span>
                  <button
                    type="button"
                    className="mini-btn"
                    onClick={() => void handleTestLocal()}
                  >
                    测试连接
                  </button>
                </div>

                <div className="local-cfg-box">
                  <div className="kind-switch">
                    <button
                      type="button"
                      className={settings.localKind === "ollama" ? "is-active" : ""}
                      onClick={() =>
                        onUpdate((prev) => ({
                          ...prev,
                          localKind: "ollama",
                          localBaseUrl:
                            prev.localBaseUrl === "http://127.0.0.1:8080/v1"
                              ? "http://127.0.0.1:11434"
                              : prev.localBaseUrl,
                        }))
                      }
                    >
                      Ollama
                    </button>
                    <button
                      type="button"
                      className={settings.localKind === "llamacpp" ? "is-active" : ""}
                      onClick={() =>
                        onUpdate((prev) => ({
                          ...prev,
                          localKind: "llamacpp",
                          localBaseUrl:
                            prev.localBaseUrl === "http://127.0.0.1:11434"
                              ? "http://127.0.0.1:8080/v1"
                              : prev.localBaseUrl,
                        }))
                      }
                    >
                      llama.cpp (OpenAI 兼容)
                    </button>
                  </div>

                  <label className="cfg-field-label" htmlFor="local-base-url">
                    服务地址
                  </label>
                  <input
                    id="local-base-url"
                    type="text"
                    className="cfg-input"
                    value={settings.localBaseUrl}
                    placeholder="http://127.0.0.1:11434"
                    onChange={(e) =>
                      onUpdate((prev) => ({ ...prev, localBaseUrl: e.target.value }))
                    }
                  />

                  <div className="cfg-field-row">
                    <label className="cfg-field-label" htmlFor="local-model-select">
                      模型列表
                    </label>
                    <button
                      type="button"
                      className="mini-btn"
                      onClick={() => void refreshLocalModels()}
                      disabled={loadingModels}
                    >
                      {loadingModels ? "刷新中…" : "↻ 刷新模型"}
                    </button>
                  </div>
                  <select
                    id="local-model-select"
                    className="native-select"
                    value={settings.localModel}
                    onChange={(e) =>
                      onUpdate((prev) => ({ ...prev, localModel: e.target.value }))
                    }
                  >
                    {Array.from(
                      new Set(
                        [settings.localModel, ...detectedModels].filter((m) =>
                          Boolean(m.trim()),
                        ),
                      ),
                    ).map((m) => (
                      <option key={m} value={m}>
                        {m}
                      </option>
                    ))}
                  </select>

                  <input
                    type="text"
                    className="cfg-input"
                    value={settings.localModel}
                    placeholder="或手动输入模型名称（如 qwen2.5-vl:7b）"
                    onChange={(e) =>
                      onUpdate((prev) => ({ ...prev, localModel: e.target.value }))
                    }
                  />
                  {pingResult && <div className="ping-result">{pingResult}</div>}
                </div>
              </section>

              <section className="cfg-card">
                <div className="cfg-title">
                  <span>🖱️ 自定义划词右键菜单</span>
                  <button
                    type="button"
                    className="mini-btn"
                    onClick={restoreDefaultCommands}
                  >
                    恢复默认
                  </button>
                </div>

                <div className="cmd-editor-list">
                  {settings.contextCommands.map((cmd) => (
                    <div key={cmd.id} className="cmd-editor-item">
                      <div className="cmd-editor-head">
                        <strong>
                          {cmd.icon} {cmd.label}
                        </strong>
                        {!cmd.isDefault && (
                          <button
                            type="button"
                            className="mini-btn is-muted"
                            onClick={() => removeContextCommand(cmd.id)}
                          >
                            删除
                          </button>
                        )}
                      </div>
                      <textarea
                        rows={2}
                        className="cfg-textarea"
                        value={cmd.template}
                        onChange={(e) =>
                          onUpdate((prev) => ({
                            ...prev,
                            contextCommands: prev.contextCommands.map((item) =>
                              item.id === cmd.id
                                ? { ...item, template: e.target.value }
                                : item,
                            ),
                          }))
                        }
                      />
                    </div>
                  ))}
                </div>

                <div className="add-cmd-box">
                  <input
                    type="text"
                    className="cfg-input"
                    placeholder="新增菜单名称（如：生成复习卡片）"
                    value={newCmdLabel}
                    onChange={(e) => setNewCmdLabel(e.target.value)}
                  />
                  <input
                    type="text"
                    className="cfg-input"
                    placeholder="指令模板（支持 {{selection}} / {{book_title}} / {{page}}）"
                    value={newCmdTemplate}
                    onChange={(e) => setNewCmdTemplate(e.target.value)}
                  />
                  <button
                    type="button"
                    className="primary-btn"
                    onClick={addContextCommand}
                  >
                    + 添加右键菜单指令
                  </button>
                </div>
              </section>
            </div>
          )}

          {tab === "about" && (
            <div className="modal-two-col">
              <section className="cfg-card">
                <div className="cfg-title">
                  <span>ℹ 软件信息与版权声明</span>
                  <small>v{AUTHOR_INFO.version}</small>
                </div>

                <dl className="info-dl">
                  <div>
                    <dt>作者</dt>
                    <dd>{AUTHOR_INFO.author}</dd>
                  </div>
                  <div>
                    <dt>联系方式</dt>
                    <dd>
                      <a href={`mailto:${AUTHOR_INFO.contact}`}>{AUTHOR_INFO.contact}</a>
                    </dd>
                  </div>
                  <div>
                    <dt>个人主页</dt>
                    <dd>
                      <a
                        href={AUTHOR_INFO.homepage}
                        onClick={(e) => {
                          e.preventDefault();
                          openHomepage();
                        }}
                      >
                        {AUTHOR_INFO.homepage}
                      </a>
                    </dd>
                  </div>
                  <div>
                    <dt>版权声明</dt>
                    <dd>
                      {AUTHOR_INFO.copyright} · {AUTHOR_INFO.licenseName}
                    </dd>
                  </div>
                </dl>

                <div className="license-card">
                  <strong>使用许可说明：</strong>
                  <p>{AUTHOR_INFO.licenseSummary}</p>
                </div>
              </section>

              <section className="cfg-card">
                <div className="cfg-title">
                  <span>☕ 支持作者</span>
                  <small>Aurora 系列独立软件</small>
                </div>
                <p className="support-copy">
                  创作不易，如果您觉得 AuroraPDF 对您的工作与学习有所帮助，欢迎考虑打赏支持作者继续完善 Aurora 系列工具。
                </p>
                <div className="qr-grid">
                  <figure className="qr-card">
                    <img src="/support/IMG_2816.JPG" alt="微信打赏码" />
                    <figcaption>微信支持</figcaption>
                  </figure>
                  <figure className="qr-card">
                    <img src="/support/IMG_2817.JPG" alt="支付宝打赏码" />
                    <figcaption>支付宝支持</figcaption>
                  </figure>
                </div>
              </section>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
