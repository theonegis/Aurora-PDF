import { useCallback, useEffect, useRef } from "react";
import type { CSSProperties } from "react";
import type {
  EpubChapter,
  EpubLayoutMode,
  EpubPaperTheme,
  EpubTocItem,
} from "../types";

const MIN_EPUB_FONT_SIZE = 12;
const MAX_EPUB_FONT_SIZE = 28;

interface EpubViewerProps {
  title: string;
  author: string;
  chapters: EpubChapter[];
  toc: EpubTocItem[];
  currentChapter: number;
  sidebarOpen: boolean;
  epubFont: string;
  epubFontSize: number;
  epubLineHeight: number;
  epubPaper: EpubPaperTheme;
  epubLayout: EpubLayoutMode;
  onChapterChange: (index: number) => void;
  onFontSizeChange: (fontSize: number) => void;
  onContextSelection: (text: string, x: number, y: number, chapterLabel: string) => void;
}

function clamp(val: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, val));
}

export function EpubViewer({
  title,
  author,
  chapters,
  toc,
  currentChapter,
  sidebarOpen,
  epubFont,
  epubFontSize,
  epubLineHeight,
  epubPaper,
  epubLayout,
  onChapterChange,
  onFontSizeChange,
  onContextSelection,
}: EpubViewerProps) {
  const safeIndex = Math.min(Math.max(0, currentChapter), Math.max(0, chapters.length - 1));
  const progress = chapters.length > 0 ? Math.round(((safeIndex + 1) / chapters.length) * 100) : 100;

  const scrollStageRef = useRef<HTMLDivElement>(null);
  const lastScrolledChapterRef = useRef<number>(safeIndex);
  const onChapterChangeRef = useRef(onChapterChange);
  const onFontSizeChangeRef = useRef(onFontSizeChange);
  const fontSizeRef = useRef<number>(epubFontSize);
  const pinchAccumFontSizeRef = useRef<number>(epubFontSize);
  const gestureStartFontSizeRef = useRef<number>(epubFontSize);
  const lastWheelPinchTimeRef = useRef<number>(0);

  onChapterChangeRef.current = onChapterChange;
  onFontSizeChangeRef.current = onFontSizeChange;
  fontSizeRef.current = epubFontSize;
  if (Math.round(pinchAccumFontSizeRef.current) !== epubFontSize) {
    pinchAccumFontSizeRef.current = epubFontSize;
  }

  const scrollToChapter = useCallback((idx: number) => {
    const stage = scrollStageRef.current;
    lastScrolledChapterRef.current = idx;
    onChapterChangeRef.current(idx);
    if (!stage) return;
    const target = stage.querySelector<HTMLElement>(`[data-chapter-index="${idx}"]`);
    if (!target) return;
    const stageRect = stage.getBoundingClientRect();
    const targetRect = target.getBoundingClientRect();
    stage.scrollTo({
      top: Math.max(0, stage.scrollTop + (targetRect.top - stageRect.top) - 14),
      behavior: "auto",
    });
  }, []);

  useEffect(() => {
    if (safeIndex !== lastScrolledChapterRef.current) {
      lastScrolledChapterRef.current = safeIndex;
      const stage = scrollStageRef.current;
      const target = stage?.querySelector<HTMLElement>(`[data-chapter-index="${safeIndex}"]`);
      if (stage && target) {
        const stageRect = stage.getBoundingClientRect();
        const targetRect = target.getBoundingClientRect();
        stage.scrollTo({
          top: Math.max(0, stage.scrollTop + (targetRect.top - stageRect.top) - 14),
          behavior: "auto",
        });
      }
    }
  }, [safeIndex]);

  useEffect(() => {
    const stage = scrollStageRef.current;
    if (!stage) return;
    let rafId = 0;

    const handleScroll = () => {
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        const stageRect = stage.getBoundingClientRect();
        const thresholdY = stageRect.top + stageRect.height * 0.35;
        const blocks = stage.querySelectorAll<HTMLElement>("[data-chapter-index]");
        let activeIdx = 0;
        for (const el of blocks) {
          const rect = el.getBoundingClientRect();
          if (rect.top <= thresholdY) {
            const num = Number(el.dataset.chapterIndex);
            if (!Number.isNaN(num)) activeIdx = num;
          } else {
            break;
          }
        }
        if (activeIdx !== lastScrolledChapterRef.current) {
          lastScrolledChapterRef.current = activeIdx;
          onChapterChangeRef.current(activeIdx);
        }
      });
    };

    stage.addEventListener("scroll", handleScroll, { passive: true });
    return () => {
      stage.removeEventListener("scroll", handleScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [chapters]);

  useEffect(() => {
    const stage = scrollStageRef.current;
    if (!stage) return;

    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      lastWheelPinchTimeRef.current = Date.now();
      pinchAccumFontSizeRef.current = clamp(
        pinchAccumFontSizeRef.current * Math.exp(-e.deltaY * 0.006),
        MIN_EPUB_FONT_SIZE,
        MAX_EPUB_FONT_SIZE,
      );
      const rounded = Math.round(pinchAccumFontSizeRef.current);
      if (rounded !== fontSizeRef.current) {
        onFontSizeChangeRef.current(rounded);
      }
    };

    const onGestureStart = (e: Event) => {
      e.preventDefault();
      gestureStartFontSizeRef.current = fontSizeRef.current;
    };

    const onGestureChange = (e: Event) => {
      e.preventDefault();
      if (Date.now() - lastWheelPinchTimeRef.current < 100) return;
      const scale = (e as unknown as { scale?: number }).scale ?? 1;
      const next = clamp(
        Math.round(gestureStartFontSizeRef.current * scale),
        MIN_EPUB_FONT_SIZE,
        MAX_EPUB_FONT_SIZE,
      );
      if (next !== fontSizeRef.current) {
        onFontSizeChangeRef.current(next);
      }
    };

    const onGestureEnd = (e: Event) => {
      e.preventDefault();
    };

    stage.addEventListener("wheel", onWheel, { passive: false });
    stage.addEventListener("gesturestart", onGestureStart, { passive: false });
    stage.addEventListener("gesturechange", onGestureChange, { passive: false });
    stage.addEventListener("gestureend", onGestureEnd, { passive: false });

    return () => {
      stage.removeEventListener("wheel", onWheel);
      stage.removeEventListener("gesturestart", onGestureStart);
      stage.removeEventListener("gesturechange", onGestureChange);
      stage.removeEventListener("gestureend", onGestureEnd);
    };
  }, []);

  const handleChapterContextMenu = (e: React.MouseEvent, chapterTitle: string) => {
    const selected = window.getSelection()?.toString().trim() ?? "";
    if (!selected) return;
    e.preventDefault();
    onContextSelection(selected, e.clientX, e.clientY, chapterTitle);
  };

  return (
    <div className={`reader-body ${sidebarOpen ? "with-sidebar" : "no-sidebar"}`}>
      {sidebarOpen && (
        <aside className="doc-sidebar" aria-label="EPUB 章节目录">
          <div className="epub-sidebar-meta">
            <strong>{title}</strong>
            {author && <small>{author}</small>}
          </div>

          <div className="toc-list">
            {(toc.length > 0
              ? toc
              : chapters.map((ch, idx) => ({
                  id: ch.id,
                  label: ch.title,
                  chapterIndex: idx,
                }))
            ).map((item) => (
              <button
                key={`${item.id}-${item.chapterIndex}`}
                type="button"
                className={`toc-btn ${item.chapterIndex === safeIndex ? "is-active" : ""}`}
                onClick={() => scrollToChapter(item.chapterIndex)}
              >
                {item.label}
              </button>
            ))}
          </div>

          <div className="epub-progress-card">
            <div className="epub-progress-row">
              <span>章节进度</span>
              <strong>{progress}%</strong>
            </div>
            <div className="epub-progress-track">
              <i style={{ width: `${progress}%` }} />
            </div>
          </div>
        </aside>
      )}

      <div ref={scrollStageRef} className="epub-scroll-stage">
        {chapters.length > 0 ? (
          chapters.map((chapter, idx) => (
            <article
              key={`${chapter.id}-${idx}`}
              data-chapter-index={idx}
              className="epub-sheet epub-sheet-continuous"
              data-paper={epubPaper}
              onContextMenu={(e) =>
                handleChapterContextMenu(e, chapter.title || `Ch.${idx + 1}`)
              }
            >
              <div className="epub-sheet-meta">
                <span>{chapter.title || title}</span>
                <span>
                  第 {idx + 1} / {chapters.length} 章 · 字体可在设置中更改
                </span>
              </div>

              <div
                className={`epub-content-body ${epubLayout === "dual" ? "is-dual" : "is-flow"}`}
                style={
                  {
                    "--epub-font": epubFont,
                    fontSize: `${epubFontSize}px`,
                    lineHeight: epubLineHeight,
                  } as CSSProperties
                }
                dangerouslySetInnerHTML={{ __html: chapter.html }}
              />
            </article>
          ))
        ) : (
          <article className="epub-sheet epub-sheet-continuous" data-paper={epubPaper}>
            <div className="epub-content-body is-flow">
              <p>暂无章节内容</p>
            </div>
          </article>
        )}
      </div>
    </div>
  );
}
