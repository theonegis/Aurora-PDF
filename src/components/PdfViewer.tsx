import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import * as pdfjsLib from "pdfjs-dist";
import type { PDFDocumentProxy } from "pdfjs-dist";
import pdfWorkerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import "pdfjs-dist/web/pdf_viewer.css";

pdfjsLib.GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

const MIN_PDF_ZOOM = 0.5;
const MAX_PDF_ZOOM = 3.0;
const THUMB_LOGICAL_WIDTH = 124;

interface PdfOutlineNode {
  title: string;
  pageNumber: number | null;
  items?: PdfOutlineNode[];
}

interface CropRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface PageSize {
  width: number;
  height: number;
}

interface PdfViewerProps {
  docId: string;
  title: string;
  bytes: Uint8Array;
  currentPage: number;
  zoom: number;
  sidebarOpen: boolean;
  captureMode: boolean;
  searchQuery: string;
  onNumPages: (numPages: number) => void;
  onPageChange: (page: number) => void;
  onZoomChange: (zoom: number) => void;
  onContextSelection: (text: string, x: number, y: number, pageLabel: string) => void;
  onSendAreaCapture: (imageDataUrl: string, customPrompt?: string) => void;
  onCopyAreaCapture: (imageDataUrl: string) => void;
  onExitCaptureMode: () => void;
}

function clamp(val: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, val));
}

interface PdfThumbnailItemProps {
  pdfProxy: PDFDocumentProxy;
  pageNumber: number;
  isActive: boolean;
  defaultSize: PageSize;
  sidebarRef: React.RefObject<HTMLElement | null>;
  onSelect: (pageNumber: number) => void;
}

function PdfThumbnailItem({
  pdfProxy,
  pageNumber,
  isActive,
  defaultSize,
  sidebarRef,
  onSelect,
}: PdfThumbnailItemProps) {
  const itemRef = useRef<HTMLButtonElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [visible, setVisible] = useState(false);
  const [renderedFor, setRenderedFor] = useState<PDFDocumentProxy | null>(null);
  const [aspectHeight, setAspectHeight] = useState<number>(() =>
    Math.round((THUMB_LOGICAL_WIDTH / defaultSize.width) * defaultSize.height),
  );

  useEffect(() => {
    const el = itemRef.current;
    if (!el) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisible(true);
        }
      },
      { root: sidebarRef.current, rootMargin: "300px 0px" },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [sidebarRef]);

  useEffect(() => {
    if (isActive && itemRef.current) {
      itemRef.current.scrollIntoView({ block: "nearest" });
    }
  }, [isActive]);

  useEffect(() => {
    if (!visible || renderedFor === pdfProxy) return;
    let cancelled = false;
    let renderTask: ReturnType<Awaited<ReturnType<PDFDocumentProxy["getPage"]>>["render"]> | null =
      null;

    pdfProxy.getPage(pageNumber).then(async (page) => {
      if (cancelled) return;
      const vp1 = page.getViewport({ scale: 1 });
      const scale = THUMB_LOGICAL_WIDTH / vp1.width;
      const viewport = page.getViewport({ scale });
      const logicalH = Math.max(1, Math.round(viewport.height));
      setAspectHeight(logicalH);

      const canvas = canvasRef.current;
      if (!canvas) return;
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const offscreen = document.createElement("canvas");
      offscreen.width = Math.max(1, Math.floor(THUMB_LOGICAL_WIDTH * dpr));
      offscreen.height = Math.max(1, Math.floor(viewport.height * dpr));
      const offCtx = offscreen.getContext("2d");
      if (!offCtx) return;
      offCtx.setTransform(dpr, 0, 0, dpr, 0, 0);

      renderTask = page.render({ canvasContext: offCtx, viewport });
      try {
        await renderTask.promise;
      } catch {
        return;
      }
      if (cancelled) return;

      canvas.width = offscreen.width;
      canvas.height = offscreen.height;
      const ctx = canvas.getContext("2d");
      if (ctx) {
        ctx.drawImage(offscreen, 0, 0);
      }
      setRenderedFor(pdfProxy);
    });

    return () => {
      cancelled = true;
      renderTask?.cancel();
    };
  }, [pdfProxy, pageNumber, visible, renderedFor]);

  return (
    <button
      ref={itemRef}
      type="button"
      className={`pdf-thumb-card ${isActive ? "is-active" : ""}`}
      onClick={() => onSelect(pageNumber)}
    >
      <div
        className="pdf-thumb-frame"
        style={{ width: `${THUMB_LOGICAL_WIDTH}px`, height: `${aspectHeight}px` }}
      >
        <canvas ref={canvasRef} className="pdf-thumb-canvas" />
      </div>
      <span className="pdf-thumb-label">第 {pageNumber} 页</span>
    </button>
  );
}

interface PdfPageItemProps {
  docId: string;
  pdfProxy: PDFDocumentProxy;
  pageNumber: number;
  zoom: number;
  defaultSize: PageSize;
  scrollStageRef: React.RefObject<HTMLDivElement | null>;
  captureMode: boolean;
  onContextSelection: (text: string, x: number, y: number, pageLabel: string) => void;
  onSendAreaCapture: (imageDataUrl: string, customPrompt?: string) => void;
  onCopyAreaCapture: (imageDataUrl: string) => void;
  onExitCaptureMode: () => void;
}

function PdfPageItem({
  docId,
  pdfProxy,
  pageNumber,
  zoom,
  defaultSize,
  scrollStageRef,
  captureMode,
  onContextSelection,
  onSendAreaCapture,
  onCopyAreaCapture,
  onExitCaptureMode,
}: PdfPageItemProps) {
  const pageBoxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const textLayerRef = useRef<HTMLDivElement>(null);

  const [baseSize, setBaseSize] = useState<PageSize>(defaultSize);
  const [nearViewport, setNearViewport] = useState(pageNumber <= 2);

  const [dragOrigin, setDragOrigin] = useState<{ x: number; y: number } | null>(null);
  const [cropRect, setCropRect] = useState<CropRect | null>(null);
  const [capturedUrl, setCapturedUrl] = useState<string | null>(null);

  useEffect(() => {
    setCropRect(null);
    setCapturedUrl(null);
    setDragOrigin(null);
  }, [zoom, captureMode, docId]);

  useEffect(() => {
    let cancelled = false;
    pdfProxy.getPage(pageNumber).then((page) => {
      if (cancelled) return;
      const vp1 = page.getViewport({ scale: 1 });
      setBaseSize({ width: vp1.width, height: vp1.height });
    });
    return () => {
      cancelled = true;
    };
  }, [pdfProxy, pageNumber]);

  useEffect(() => {
    const el = pageBoxRef.current;
    if (!el) return;
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          setNearViewport(entry.isIntersecting);
        }
      },
      { root: scrollStageRef.current, rootMargin: "1000px 0px" },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [scrollStageRef]);

  const boxWidth = Math.max(1, Math.floor(baseSize.width * zoom));
  const boxHeight = Math.max(1, Math.floor(baseSize.height * zoom));

  useEffect(() => {
    const canvas = canvasRef.current;
    const textLayerEl = textLayerRef.current;
    if (!nearViewport) {
      if (canvas) {
        canvas.width = 0;
        canvas.height = 0;
      }
      if (textLayerEl) {
        textLayerEl.innerHTML = "";
      }
      return;
    }

    let cancelled = false;
    let renderTask: ReturnType<Awaited<ReturnType<PDFDocumentProxy["getPage"]>>["render"]> | null =
      null;
    let textLayerInstance: pdfjsLib.TextLayer | null = null;

    const delay = canvas && canvas.width > 0 ? 90 : 0;
    const timer = window.setTimeout(() => {
      pdfProxy.getPage(pageNumber).then(async (page) => {
        if (cancelled) return;
        const liveCanvas = canvasRef.current;
        const liveTextLayer = textLayerRef.current;
        if (!liveCanvas || !liveTextLayer) return;

        const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
        const viewport = page.getViewport({ scale: zoom });
        const targetW = Math.max(1, Math.floor(viewport.width * dpr));
        const targetH = Math.max(1, Math.floor(viewport.height * dpr));

        const offscreen = document.createElement("canvas");
        offscreen.width = targetW;
        offscreen.height = targetH;
        const offCtx = offscreen.getContext("2d");
        if (!offCtx) return;
        offCtx.setTransform(dpr, 0, 0, dpr, 0, 0);

        renderTask = page.render({ canvasContext: offCtx, viewport });
        try {
          await renderTask.promise;
        } catch {
          return;
        }
        if (cancelled) return;

        liveCanvas.width = targetW;
        liveCanvas.height = targetH;
        const liveCtx = liveCanvas.getContext("2d");
        if (liveCtx) {
          liveCtx.drawImage(offscreen, 0, 0);
        }

        liveTextLayer.innerHTML = "";
        textLayerInstance = new pdfjsLib.TextLayer({
          textContentSource: page.streamTextContent(),
          container: liveTextLayer,
          viewport,
        });
        await textLayerInstance.render().catch(() => undefined);
      });
    }, delay);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      renderTask?.cancel();
      textLayerInstance?.cancel();
    };
  }, [pdfProxy, pageNumber, zoom, nearViewport]);

  const handleContextMenu = (e: React.MouseEvent) => {
    if (captureMode) return;
    const selected = window.getSelection()?.toString().trim() ?? "";
    if (!selected) return;
    e.preventDefault();
    onContextSelection(selected, e.clientX, e.clientY, `P.${pageNumber}`);
  };

  const relativeCoords = (e: React.MouseEvent): { x: number; y: number } | null => {
    const box = pageBoxRef.current;
    if (!box) return null;
    const rect = box.getBoundingClientRect();
    return {
      x: Math.max(0, Math.min(rect.width, e.clientX - rect.left)),
      y: Math.max(0, Math.min(rect.height, e.clientY - rect.top)),
    };
  };

  const startCrop = (e: React.MouseEvent) => {
    if (!captureMode || e.button !== 0) return;
    const pos = relativeCoords(e);
    if (!pos) return;
    setCapturedUrl(null);
    setDragOrigin(pos);
    setCropRect({ x: pos.x, y: pos.y, w: 0, h: 0 });
  };

  const moveCrop = (e: React.MouseEvent) => {
    if (!captureMode || !dragOrigin) return;
    const pos = relativeCoords(e);
    if (!pos) return;
    setCropRect({
      x: Math.min(dragOrigin.x, pos.x),
      y: Math.min(dragOrigin.y, pos.y),
      w: Math.abs(pos.x - dragOrigin.x),
      h: Math.abs(pos.y - dragOrigin.y),
    });
  };

  const finishCrop = () => {
    if (!captureMode || !dragOrigin) return;
    setDragOrigin(null);
    if (!cropRect || cropRect.w < 16 || cropRect.h < 16) {
      setCropRect(null);
      return;
    }
    const canvas = canvasRef.current;
    const box = pageBoxRef.current;
    if (!canvas || !box || canvas.width === 0) return;
    const scaleX = canvas.width / box.clientWidth;
    const scaleY = canvas.height / box.clientHeight;
    const off = document.createElement("canvas");
    off.width = Math.max(1, Math.round(cropRect.w * scaleX));
    off.height = Math.max(1, Math.round(cropRect.h * scaleY));
    const ctx = off.getContext("2d");
    if (!ctx) return;
    ctx.drawImage(
      canvas,
      cropRect.x * scaleX,
      cropRect.y * scaleY,
      cropRect.w * scaleX,
      cropRect.h * scaleY,
      0,
      0,
      off.width,
      off.height,
    );
    setCapturedUrl(off.toDataURL("image/png"));
  };

  return (
    <div
      ref={pageBoxRef}
      data-page-number={pageNumber}
      className={`pdf-page-box ${captureMode ? "is-capture" : ""}`}
      style={
        {
          width: `${boxWidth}px`,
          height: `${boxHeight}px`,
          "--scale-factor": String(zoom),
        } as React.CSSProperties
      }
      onContextMenu={handleContextMenu}
      onMouseDown={startCrop}
      onMouseMove={moveCrop}
      onMouseUp={finishCrop}
    >
      <canvas
        ref={canvasRef}
        className="pdf-canvas"
        style={{ width: `${boxWidth}px`, height: `${boxHeight}px` }}
      />
      <div
        ref={textLayerRef}
        className="textLayer"
        style={{ pointerEvents: captureMode ? "none" : "auto" }}
      />

      {captureMode && cropRect && cropRect.w > 4 && cropRect.h > 4 && (
        <>
          <div
            className="crop-overlay-rect"
            style={{
              left: cropRect.x,
              top: cropRect.y,
              width: cropRect.w,
              height: cropRect.h,
            }}
          >
            <span className="crop-dim-tag">
              {Math.round(cropRect.w)} × {Math.round(cropRect.h)} px
            </span>
          </div>

          {capturedUrl && (
            <div
              className="crop-floating-actions"
              style={{
                left: Math.max(8, cropRect.x),
                top: cropRect.y + cropRect.h + 10,
              }}
              onMouseDown={(e) => e.stopPropagation()}
            >
              <button
                type="button"
                className="crop-action-primary"
                onClick={() => {
                  onSendAreaCapture(capturedUrl);
                  setCropRect(null);
                  setCapturedUrl(null);
                }}
              >
                ✨ 发送截图给右侧模型
              </button>
              <button
                type="button"
                onClick={() => {
                  onSendAreaCapture(
                    capturedUrl,
                    "请精确识别截图中的所有公式与文字，将数学公式转换为标准 LaTeX 并解释含义。",
                  );
                  setCropRect(null);
                  setCapturedUrl(null);
                }}
              >
                ∑ 识别 LaTeX
              </button>
              <button
                type="button"
                onClick={() => {
                  onCopyAreaCapture(capturedUrl);
                  setCropRect(null);
                  setCapturedUrl(null);
                }}
              >
                📋 复制截图
              </button>
              <button
                type="button"
                onClick={() => {
                  setCropRect(null);
                  setCapturedUrl(null);
                  onExitCaptureMode();
                }}
              >
                ✕
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

export function PdfViewer({
  docId,
  title,
  bytes,
  currentPage,
  zoom,
  sidebarOpen,
  captureMode,
  searchQuery,
  onNumPages,
  onPageChange,
  onZoomChange,
  onContextSelection,
  onSendAreaCapture,
  onCopyAreaCapture,
  onExitCaptureMode,
}: PdfViewerProps) {
  const [pdfProxy, setPdfProxy] = useState<PDFDocumentProxy | null>(null);
  const [defaultPageSize, setDefaultPageSize] = useState<PageSize>({ width: 595, height: 842 });
  const [outline, setOutline] = useState<PdfOutlineNode[]>([]);
  const [sideTab, setSideTab] = useState<"pages" | "outline">("pages");
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState("");
  const [searchHits, setSearchHits] = useState<number[]>([]);

  const scrollStageRef = useRef<HTMLDivElement>(null);
  const sidebarRef = useRef<HTMLElement>(null);
  const lastScrolledPageRef = useRef<number>(currentPage);
  const zoomRef = useRef<number>(zoom);
  const prevZoomRef = useRef<number>(zoom);
  const onZoomChangeRef = useRef(onZoomChange);
  const onPageChangeRef = useRef(onPageChange);
  const gestureStartZoomRef = useRef<number>(zoom);
  const lastWheelPinchTimeRef = useRef<number>(0);

  zoomRef.current = zoom;
  onZoomChangeRef.current = onZoomChange;
  onPageChangeRef.current = onPageChange;

  useEffect(() => {
    let cancelled = false;
    let loadedDoc: PDFDocumentProxy | null = null;
    setLoading(true);
    setErrorMsg("");
    setOutline([]);
    setPdfProxy(null);
    lastScrolledPageRef.current = 1;

    const task = pdfjsLib.getDocument({ data: new Uint8Array(bytes) });
    task.promise
      .then(async (doc) => {
        if (cancelled) {
          await doc.destroy();
          return;
        }
        loadedDoc = doc;
        try {
          const firstPage = await doc.getPage(1);
          if (!cancelled) {
            const vp = firstPage.getViewport({ scale: 1 });
            setDefaultPageSize({ width: vp.width, height: vp.height });
          }
        } catch {
          // Use fallback page dimensions.
        }
        if (cancelled) {
          await doc.destroy();
          return;
        }
        setPdfProxy(doc);
        onNumPages(doc.numPages);

        try {
          const rawOutline = await doc.getOutline();
          if (rawOutline && !cancelled) {
            const resolveItems = async (
              items: typeof rawOutline,
            ): Promise<PdfOutlineNode[]> => {
              const out: PdfOutlineNode[] = [];
              for (const item of items) {
                let pageNumber: number | null = null;
                if (typeof item.dest === "string") {
                  const dest = await doc.getDestination(item.dest);
                  if (Array.isArray(dest) && dest[0]) {
                    pageNumber = (await doc.getPageIndex(dest[0])) + 1;
                  }
                } else if (Array.isArray(item.dest) && item.dest[0]) {
                  pageNumber = (await doc.getPageIndex(item.dest[0])) + 1;
                }
                const children = item.items?.length
                  ? await resolveItems(item.items)
                  : undefined;
                out.push({ title: item.title, pageNumber, items: children });
              }
              return out;
            };
            setOutline(await resolveItems(rawOutline));
          }
        } catch {
          // Outline is optional.
        }
        if (!cancelled) setLoading(false);
      })
      .catch((err) => {
        if (!cancelled) {
          setErrorMsg(`无法解析 PDF 文档：${String(err)}`);
          setLoading(false);
        }
      });

    return () => {
      cancelled = true;
      if (loadedDoc) {
        void loadedDoc.destroy();
      }
    };
  }, [docId, bytes]);

  const scrollToPage = useCallback((pageNum: number) => {
    const stage = scrollStageRef.current;
    lastScrolledPageRef.current = pageNum;
    onPageChangeRef.current(pageNum);
    if (!stage) return;
    const target = stage.querySelector<HTMLElement>(`[data-page-number="${pageNum}"]`);
    if (!target) return;
    const stageRect = stage.getBoundingClientRect();
    const targetRect = target.getBoundingClientRect();
    stage.scrollTo({
      top: Math.max(0, stage.scrollTop + (targetRect.top - stageRect.top) - 14),
      behavior: "auto",
    });
  }, []);

  useEffect(() => {
    if (!pdfProxy) return;
    if (currentPage !== lastScrolledPageRef.current) {
      lastScrolledPageRef.current = currentPage;
      const stage = scrollStageRef.current;
      const target = stage?.querySelector<HTMLElement>(`[data-page-number="${currentPage}"]`);
      if (stage && target) {
        const stageRect = stage.getBoundingClientRect();
        const targetRect = target.getBoundingClientRect();
        stage.scrollTo({
          top: Math.max(0, stage.scrollTop + (targetRect.top - stageRect.top) - 14),
          behavior: "auto",
        });
      }
    }
  }, [currentPage, pdfProxy]);

  useLayoutEffect(() => {
    const stage = scrollStageRef.current;
    const prevZoom = prevZoomRef.current;
    prevZoomRef.current = zoom;
    if (!stage || prevZoom === zoom || prevZoom <= 0) return;
    const ratio = zoom / prevZoom;
    stage.scrollTop = Math.max(0, stage.scrollTop * ratio);
  }, [zoom]);

  useEffect(() => {
    const stage = scrollStageRef.current;
    if (!stage) return;
    let rafId = 0;

    const handleScroll = () => {
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        const stageRect = stage.getBoundingClientRect();
        const thresholdY = stageRect.top + stageRect.height * 0.38;
        const pages = stage.querySelectorAll<HTMLElement>(".pdf-page-box[data-page-number]");
        let activeNum = 1;
        for (const el of pages) {
          const rect = el.getBoundingClientRect();
          if (rect.top <= thresholdY) {
            const num = Number(el.dataset.pageNumber);
            if (num > 0) activeNum = num;
          } else {
            break;
          }
        }
        if (activeNum !== lastScrolledPageRef.current) {
          lastScrolledPageRef.current = activeNum;
          onPageChangeRef.current(activeNum);
        }
      });
    };

    stage.addEventListener("scroll", handleScroll, { passive: true });
    return () => {
      stage.removeEventListener("scroll", handleScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [pdfProxy]);

  useEffect(() => {
    const stage = scrollStageRef.current;
    if (!stage) return;

    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      lastWheelPinchTimeRef.current = Date.now();
      const nextZoom = clamp(
        Number((zoomRef.current * Math.exp(-e.deltaY * 0.006)).toFixed(3)),
        MIN_PDF_ZOOM,
        MAX_PDF_ZOOM,
      );
      if (nextZoom !== zoomRef.current) {
        onZoomChangeRef.current(nextZoom);
      }
    };

    const onGestureStart = (e: Event) => {
      e.preventDefault();
      gestureStartZoomRef.current = zoomRef.current;
    };

    const onGestureChange = (e: Event) => {
      e.preventDefault();
      if (Date.now() - lastWheelPinchTimeRef.current < 100) return;
      const scale = (e as unknown as { scale?: number }).scale ?? 1;
      const nextZoom = clamp(
        Number((gestureStartZoomRef.current * scale).toFixed(3)),
        MIN_PDF_ZOOM,
        MAX_PDF_ZOOM,
      );
      if (nextZoom !== zoomRef.current) {
        onZoomChangeRef.current(nextZoom);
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

  useEffect(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!pdfProxy || q.length < 2) {
      setSearchHits([]);
      return;
    }
    let cancelled = false;
    (async () => {
      const hits: number[] = [];
      for (let i = 1; i <= pdfProxy.numPages; i++) {
        if (cancelled) return;
        const page = await pdfProxy.getPage(i);
        const content = await page.getTextContent();
        const text = content.items
          .map((item) => ("str" in item ? item.str : ""))
          .join(" ")
          .toLowerCase();
        if (text.includes(q)) hits.push(i);
      }
      if (!cancelled) setSearchHits(hits);
    })();
    return () => {
      cancelled = true;
    };
  }, [pdfProxy, searchQuery]);

  const totalPages = pdfProxy?.numPages ?? 0;

  return (
    <div className={`reader-body ${sidebarOpen ? "with-sidebar" : "no-sidebar"}`}>
      {sidebarOpen && (
        <aside ref={sidebarRef} className="doc-sidebar" aria-label="PDF 导航侧边栏">
          <div className="side-tabs">
            <button
              type="button"
              className={sideTab === "pages" ? "is-active" : ""}
              onClick={() => setSideTab("pages")}
            >
              缩略图
            </button>
            <button
              type="button"
              className={sideTab === "outline" ? "is-active" : ""}
              onClick={() => setSideTab("outline")}
            >
              目录
            </button>
          </div>

          {searchQuery.trim().length >= 2 && (
            <div className="search-hits-box">
              <span>搜索命中：{searchHits.length} 页</span>
              <div className="hit-pills">
                {searchHits.map((p) => (
                  <button
                    key={p}
                    type="button"
                    className={p === currentPage ? "is-active" : ""}
                    onClick={() => scrollToPage(p)}
                  >
                    P.{p}
                  </button>
                ))}
              </div>
            </div>
          )}

          {sideTab === "pages" ? (
            <div className="pdf-thumb-list">
              {pdfProxy &&
                Array.from({ length: totalPages }, (_, i) => i + 1).map((p) => (
                  <PdfThumbnailItem
                    key={`${docId}-thumb-${p}`}
                    pdfProxy={pdfProxy}
                    pageNumber={p}
                    isActive={p === currentPage}
                    defaultSize={defaultPageSize}
                    sidebarRef={sidebarRef}
                    onSelect={scrollToPage}
                  />
                ))}
            </div>
          ) : (
            <div className="toc-list">
              {outline.length > 0 ? (
                outline.map((node, idx) => (
                  <div key={`${node.title}-${idx}`}>
                    <button
                      type="button"
                      className={`toc-btn ${node.pageNumber === currentPage ? "is-active" : ""}`}
                      onClick={() => node.pageNumber && scrollToPage(node.pageNumber)}
                    >
                      {node.title}
                    </button>
                    {node.items?.map((sub, sIdx) => (
                      <button
                        key={`${sub.title}-${sIdx}`}
                        type="button"
                        className={`toc-btn toc-sub ${sub.pageNumber === currentPage ? "is-active" : ""}`}
                        onClick={() => sub.pageNumber && scrollToPage(sub.pageNumber)}
                      >
                        {sub.title}
                      </button>
                    ))}
                  </div>
                ))
              ) : (
                <div className="toc-empty">
                  <p>{title}</p>
                  <small>该 PDF 未内置大纲书签，可切换「缩略图」快速跳转。</small>
                </div>
              )}
            </div>
          )}
        </aside>
      )}

      <div ref={scrollStageRef} className="pdf-scroll-stage">
        {loading && <div className="doc-state-banner">正在渲染 PDF 页面…</div>}
        {errorMsg && <div className="doc-state-banner is-error">{errorMsg}</div>}

        {captureMode && (
          <div className="capture-hint-pill">
            ⛶ 图片框选模式已启用：在任意页面按住左键拖拽选区，松开即可截图发给右侧模型（Esc 退出）
          </div>
        )}

        {pdfProxy &&
          Array.from({ length: totalPages }, (_, i) => i + 1).map((p) => (
            <PdfPageItem
              key={`${docId}-page-${p}`}
              docId={docId}
              pdfProxy={pdfProxy}
              pageNumber={p}
              zoom={zoom}
              defaultSize={defaultPageSize}
              scrollStageRef={scrollStageRef}
              captureMode={captureMode}
              onContextSelection={onContextSelection}
              onSendAreaCapture={onSendAreaCapture}
              onCopyAreaCapture={onCopyAreaCapture}
              onExitCaptureMode={onExitCaptureMode}
            />
          ))}
      </div>
    </div>
  );
}
