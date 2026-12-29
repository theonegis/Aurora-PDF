use crate::{document::FixedFormat, ofd_engine::OfdBackend};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageBuffer, ImageFormat, Rgba};
use smallvec::SmallVec;
use std::{collections::HashMap, io::Cursor, sync::Arc};

pub const THUMB_LOGICAL_WIDTH: u32 = 124;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

impl Default for PageSize {
    fn default() -> Self {
        Self {
            width: 595.0,
            height: 842.0,
        }
    }
}

/// Normalized rectangle in top-left `[0.0, 1.0]` page coordinates.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfOutlineNode {
    pub title: String,
    pub page_number: Option<usize>,
    pub children: Vec<PdfOutlineNode>,
}

#[derive(Debug, Clone)]
pub struct PdfTextSelection {
    pub text: String,
    pub line_rects: Vec<NormRect>,
}

/// Byte offsets into rendered text. Spaces and punctuation are not selectable words.
pub(crate) fn word_range(text: &str, offset: usize) -> Option<std::ops::Range<usize>> {
    static WORD: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    WORD.get_or_init(|| {
        regex::Regex::new(r"\p{Han}+|[\p{L}\p{M}\d--\p{Han}]+(?:['’-][\p{L}\p{M}\d--\p{Han}]+)*").unwrap()
    })
    .find_iter(text)
    .find(|m| m.range().contains(&offset))
    .map(|m| m.range())
}

#[derive(Clone)]
pub struct RenderedPageBitmap {
    pub render_image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<Vec<u8>>,
}

#[derive(Clone)]
enum Backend {
    Pdf(Arc<platform::Source>),
    Ofd(Arc<std::sync::Mutex<OfdBackend>>),
}

type BitmapResult = Result<RenderedPageBitmap, String>;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RasterKey {
    page: usize,
    width: u32,
    height: u32,
    thumbnail: bool,
}

pub(crate) struct RasterJob {
    source: Backend,
    key: RasterKey,
    dpi: f64,
}

impl RasterJob {
    pub fn render(&self) -> BitmapResult {
        match &self.source {
            Backend::Pdf(source) => {
                platform::rasterize_page(source, self.key.page, self.key.width, self.key.height)
            }
            Backend::Ofd(source) => source
                .lock()
                .map_err(|_| "OFD 渲染器不可用".to_string())?
                .render(self.key.page, self.dpi),
        }
    }
}

pub struct FixedDocumentHandle {
    backend: Backend,
    pub num_pages: usize,
    pub page_sizes: Vec<PageSize>,
    pub outline: Vec<PdfOutlineNode>,
    pub page_texts: Vec<String>,
    page_cache: HashMap<RasterKey, BitmapResult>,
    thumb_cache: HashMap<RasterKey, BitmapResult>,
    rendering: bool,
}

pub type PdfDocumentHandle = FixedDocumentHandle;

impl FixedDocumentHandle {
    pub fn open(format: FixedFormat, bytes: Vec<u8>) -> Result<Self, String> {
        match format {
            FixedFormat::Pdf => Self::from_bytes(bytes),
            FixedFormat::Ofd => {
                let (backend, page_sizes, outline) =
                    OfdBackend::open(bytes).map_err(|e| format!("无法打开 OFD：{e}"))?;
                Ok(Self {
                    backend: Backend::Ofd(Arc::new(std::sync::Mutex::new(backend))),
                    num_pages: page_sizes.len(),
                    page_sizes,
                    outline,
                    page_texts: Vec::new(),
                    page_cache: HashMap::new(),
                    thumb_cache: HashMap::new(),
                    rendering: false,
                })
            }
        }
    }

    pub fn is_ofd(&self) -> bool {
        matches!(self.backend, Backend::Ofd(_))
    }

    /// Parses a PDF byte buffer and loads page dimensions, outline bookmarks, and searchable text.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let (source, parsed) = platform::open(bytes)?;
        Ok(Self {
            backend: Backend::Pdf(Arc::new(source)),
            num_pages: parsed.num_pages,
            page_sizes: parsed.page_sizes,
            outline: parsed.outline,
            page_texts: parsed.page_texts,
            page_cache: HashMap::new(),
            thumb_cache: HashMap::new(),
            rendering: false,
        })
    }

    pub fn page_size(&self, page_number: usize) -> PageSize {
        page_number
            .checked_sub(1)
            .and_then(|idx| self.page_sizes.get(idx).copied())
            .unwrap_or_default()
    }

    /// Returns `true` when the PDF has essentially no extractable text (image/scanned PDF).
    pub fn is_image_only_pdf(&self) -> bool {
        let non_ws_chars: usize = self
            .page_texts
            .iter()
            .map(|text| text.chars().filter(|ch| !ch.is_whitespace()).count())
            .sum();
        non_ws_chars < 10
    }

    /// Searches all pages case-insensitively and returns 1-based matching page numbers.
    pub fn search_pages(&self, query: &str) -> Vec<usize> {
        let q = query.trim().to_lowercase();
        if q.chars().count() < 2 {
            return Vec::new();
        }
        self.page_texts
            .iter()
            .enumerate()
            .filter_map(|(idx, text)| {
                if text.to_lowercase().contains(&q) {
                    Some(idx + 1)
                } else {
                    None
                }
            })
            .collect()
    }

    pub(crate) fn page_key(&self, page: usize, zoom: f32, scale_factor: f32) -> RasterKey {
        let size = self.page_size(page);
        let dpr = scale_factor.clamp(1.0, 2.5);
        RasterKey {
            page,
            width: ((size.width * zoom * dpr).round() as u32).clamp(16, 4096),
            height: ((size.height * zoom * dpr).round() as u32).clamp(16, 4096),
            thumbnail: false,
        }
    }

    pub(crate) fn thumbnail_key(&self, page: usize) -> RasterKey {
        let size = self.page_size(page);
        let width = THUMB_LOGICAL_WIDTH * 2;
        let height = ((width as f32 * size.height / size.width).round() as u32).clamp(16, 4096);
        RasterKey {
            page,
            width,
            height,
            thumbnail: true,
        }
    }

    fn cache(&mut self, key: RasterKey, result: BitmapResult) {
        let (cache, limit) = if key.thumbnail {
            (&mut self.thumb_cache, 96)
        } else {
            (&mut self.page_cache, 24)
        };
        if cache.len() >= limit {
            cache.clear();
        }
        cache.insert(key, result);
    }

    fn raster_job(&self, key: RasterKey) -> RasterJob {
        let size = self.page_size(key.page);
        let scale =
            (key.width as f64 / size.width as f64).min(key.height as f64 / size.height as f64);
        RasterJob {
            source: self.backend.clone(),
            key,
            dpi: 72.0 * scale,
        }
    }

    // One outstanding job per document. Re-evaluate the viewport after each
    // completion so a rapid scroll or zoom never queues a backlog of stale work.
    pub(crate) fn view_bitmap(
        &mut self,
        key: RasterKey,
        next: &mut Option<RasterJob>,
    ) -> Option<BitmapResult> {
        let cache = if key.thumbnail {
            &self.thumb_cache
        } else {
            &self.page_cache
        };
        if let Some(cached) = cache.get(&key) {
            return Some(cached.clone());
        }
        #[cfg(target_os = "macos")]
        if let Backend::Pdf(bytes) = &self.backend {
            let result = platform::rasterize_page(bytes, key.page, key.width, key.height);
            self.cache(key, result.clone());
            return Some(result);
        }
        if !self.rendering {
            *next = Some(self.raster_job(key));
            self.rendering = true;
        }
        None
    }

    pub(crate) fn finish_job(&mut self, job: &RasterJob, result: BitmapResult) {
        let matches = match (&self.backend, &job.source) {
            (Backend::Pdf(a), Backend::Pdf(b)) => Arc::ptr_eq(a, b),
            (Backend::Ofd(a), Backend::Ofd(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if matches {
            self.rendering = false;
            self.cache(job.key, result);
        }
    }

    fn render_now(&mut self, key: RasterKey) -> BitmapResult {
        let mut next = None;
        if let Some(result) = self.view_bitmap(key, &mut next) {
            return result;
        }
        let job = next.ok_or_else(|| "正在渲染页面，请稍后重试".to_string())?;
        let result = job.render();
        self.finish_job(&job, result.clone());
        result
    }

    pub fn render_page(&mut self, page: usize, zoom: f32, scale_factor: f32) -> BitmapResult {
        self.render_now(self.page_key(page, zoom, scale_factor))
    }

    pub fn render_thumbnail(&mut self, page: usize) -> BitmapResult {
        self.render_now(self.thumbnail_key(page))
    }

    /// Selects text between two normalized `[0.0, 1.0]` top-left points on a 1-based PDF page.
    pub fn select_text_between_points(
        &self,
        page_number: usize,
        start_norm: (f32, f32),
        end_norm: (f32, f32),
    ) -> Option<PdfTextSelection> {
        let Backend::Pdf(bytes) = &self.backend else {
            return None;
        };
        platform::select_text_between_points(bytes, page_number, start_norm, end_norm)
    }

    pub(crate) fn select_word_at_point(
        &self,
        page_number: usize,
        point: (f32, f32),
    ) -> Option<PdfTextSelection> {
        let Backend::Pdf(bytes) = &self.backend else {
            return None;
        };
        platform::select_word_at_point(bytes, page_number, point)
    }

    /// Selects text inside a normalized `[0.0, 1.0]` top-left rectangle on a 1-based PDF page.
    pub fn select_text_in_rect(
        &self,
        page_number: usize,
        norm_rect: NormRect,
    ) -> Option<PdfTextSelection> {
        let Backend::Pdf(bytes) = &self.backend else {
            return None;
        };
        platform::select_text_in_rect(bytes, page_number, norm_rect)
    }

    /// Crops a normalized `[0.0, 1.0]` region of `page_number` and encodes it as a PNG data URL.
    pub fn crop_region_to_png_data_url(
        &mut self,
        page_number: usize,
        norm_rect: NormRect,
        zoom: f32,
    ) -> Result<String, String> {
        let bitmap = if self.is_ofd() || self.rendering {
            // Reuse the displayed raster while the worker prefetches other pages.
            self.page_cache.iter()
                .filter(|(key, result)| key.page == page_number && result.is_ok())
                .max_by_key(|(key, _)| key.width)
                .and_then(|(_, result)| result.as_ref().ok()).cloned()
                .ok_or_else(|| "请等待当前页渲染完成".to_string())?
        } else {
            self.render_page(page_number, zoom, 2.0)?
        };
        let nx = norm_rect.x.clamp(0.0, 1.0);
        let ny = norm_rect.y.clamp(0.0, 1.0);
        let nw = norm_rect.w.clamp(0.0, 1.0 - nx);
        let nh = norm_rect.h.clamp(0.0, 1.0 - ny);

        let px_x = ((nx * bitmap.width as f32).floor() as u32).min(bitmap.width.saturating_sub(1));
        let px_y = ((ny * bitmap.height as f32).floor() as u32).min(bitmap.height.saturating_sub(1));
        let px_w = ((nw * bitmap.width as f32).ceil() as u32)
            .max(1)
            .min(bitmap.width.saturating_sub(px_x));
        let px_h = ((nh * bitmap.height as f32).ceil() as u32)
            .max(1)
            .min(bitmap.height.saturating_sub(px_y));

        let mut rgba_buf = Vec::with_capacity((px_w * px_h * 4) as usize);
        let stride = (bitmap.width * 4) as usize;
        for row in px_y..(px_y + px_h) {
            let row_start = row as usize * stride + (px_x as usize * 4);
            let row_end = row_start + (px_w as usize * 4);
            let slice = &bitmap.bgra[row_start..row_end];
            for px in slice.chunks_exact(4) {
                // BGRA -> RGBA
                rgba_buf.push(px[2]);
                rgba_buf.push(px[1]);
                rgba_buf.push(px[0]);
                rgba_buf.push(px[3]);
            }
        }

        let img_buf: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(px_w, px_h, rgba_buf)
            .ok_or_else(|| "创建裁剪图像缓冲区失败".to_string())?;
        let mut png_bytes = Vec::new();
        DynamicImage::ImageRgba8(img_buf)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .map_err(|e| format!("PNG 编码失败：{e}"))?;

        Ok(format!("data:image/png;base64,{}", BASE64.encode(&png_bytes)))
    }
}

pub(crate) fn bgra_to_render_image(width: u32, height: u32, bgra: Vec<u8>) -> RenderedPageBitmap {
    let shared_bgra = Arc::new(bgra.clone());
    let img_buf: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(width, height, bgra)
        .expect("BGRA buffer dimensions match width * height * 4");
    let render_image = Arc::new(RenderImage::new(SmallVec::from_elem(
        Frame::new(img_buf),
        1,
    )));
    RenderedPageBitmap {
        render_image,
        width,
        height,
        bgra: shared_bgra,
    }
}

struct ParsedPdfMeta {
    pub num_pages: usize,
    pub page_sizes: Vec<PageSize>,
    pub outline: Vec<PdfOutlineNode>,
    pub page_texts: Vec<String>,
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::{c_void, CStr, CString};
    use std::os::raw::c_char;

    #[repr(C)]
    #[derive(Copy, Clone, Debug)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Copy, Clone, Debug)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Copy, Clone, Debug)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[repr(C)]
    #[derive(Copy, Clone, Debug)]
    struct CGAffineTransform {
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        tx: f64,
        ty: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGDataProviderCreateWithData(
            info: *mut c_void,
            data: *const c_void,
            size: usize,
            release_data: Option<extern "C" fn(*mut c_void, *const c_void, usize)>,
        ) -> *mut c_void;
        fn CGDataProviderRelease(provider: *mut c_void);
        fn CGPDFDocumentCreateWithProvider(provider: *mut c_void) -> *mut c_void;
        fn CGPDFDocumentRelease(doc: *mut c_void);
        fn CGPDFDocumentGetNumberOfPages(doc: *mut c_void) -> usize;
        fn CGPDFDocumentGetPage(doc: *mut c_void, page_number: usize) -> *mut c_void;
        fn CGPDFPageGetBoxRect(page: *mut c_void, box_type: i32) -> CGRect;
        fn CGPDFPageGetRotationAngle(page: *mut c_void) -> i32;
        fn CGPDFPageGetDrawingTransform(
            page: *mut c_void,
            box_type: i32,
            rect: CGRect,
            rotate: i32,
            preserve_aspect_ratio: bool,
        ) -> CGAffineTransform;
        fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        fn CGColorSpaceRelease(cs: *mut c_void);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *mut c_void,
            bitmap_info: u32,
        ) -> *mut c_void;
        fn CGContextRelease(ctx: *mut c_void);
        fn CGContextSetRGBFillColor(ctx: *mut c_void, r: f64, g: f64, b: f64, a: f64);
        fn CGContextFillRect(ctx: *mut c_void, rect: CGRect);
        fn CGContextConcatCTM(ctx: *mut c_void, transform: CGAffineTransform);
        fn CGContextScaleCTM(ctx: *mut c_void, sx: f64, sy: f64);
        fn CGContextDrawPDFPage(ctx: *mut c_void, page: *mut c_void);
    }

    #[link(name = "Foundation", kind = "framework")]
    extern "C" {}

    #[link(name = "PDFKit", kind = "framework")]
    extern "C" {}

    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    pub(super) type Source = Vec<u8>;

    pub(super) fn open(bytes: Vec<u8>) -> Result<(Source, ParsedPdfMeta), String> {
        let meta = inspect_pdf(&bytes)?;
        Ok((bytes, meta))
    }

    unsafe fn cls(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        objc_getClass(c.as_ptr())
    }

    unsafe fn sel(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        sel_registerName(c.as_ptr())
    }

    unsafe fn nsstring_to_string(ns: *mut c_void) -> String {
        if ns.is_null() {
            return String::new();
        }
        let send_utf8: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *const c_char =
            std::mem::transmute(objc_msgSend as *const c_void);
        let ptr = send_utf8(ns, sel("UTF8String"));
        if ptr.is_null() {
            return String::new();
        }
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }

    unsafe fn open_pdfkit_document(bytes: &[u8]) -> *mut c_void {
        let send_data: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            *const c_void,
            usize,
        ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const c_void);
        let send_obj: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_obj1: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const c_void);

        let ns_data = send_data(
            cls("NSData"),
            sel("dataWithBytes:length:"),
            bytes.as_ptr() as *const c_void,
            bytes.len(),
        );
        if ns_data.is_null() {
            return std::ptr::null_mut();
        }
        let alloc = send_obj(cls("PDFDocument"), sel("alloc"));
        if alloc.is_null() {
            return std::ptr::null_mut();
        }
        send_obj1(alloc, sel("initWithData:"), ns_data)
    }

    unsafe fn release_objc(obj: *mut c_void) {
        if !obj.is_null() {
            let send_void: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                std::mem::transmute(objc_msgSend as *const c_void);
            send_void(obj, sel("release"));
        }
    }

    unsafe fn read_outline_children(
        pdf_doc: *mut c_void,
        outline_node: *mut c_void,
        num_pages: usize,
        depth: usize,
    ) -> Vec<PdfOutlineNode> {
        if outline_node.is_null() || depth > 8 {
            return Vec::new();
        }
        let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_idx: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_obj: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_index_for_page: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) -> usize = std::mem::transmute(objc_msgSend as *const c_void);
        let send_responds: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) -> bool = std::mem::transmute(objc_msgSend as *const c_void);

        let count = send_usize(outline_node, sel("numberOfChildren"));
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let child = send_idx(outline_node, sel("childAtIndex:"), i);
            if child.is_null() {
                continue;
            }
            let title = nsstring_to_string(send_obj(child, sel("label")))
                .trim()
                .to_string();
            let mut dest = send_obj(child, sel("destination"));
            if dest.is_null() {
                let action = send_obj(child, sel("action"));
                if !action.is_null() && send_responds(action, sel("respondsToSelector:"), sel("destination")) {
                    dest = send_obj(action, sel("destination"));
                }
            }
            let page_number = if !dest.is_null() {
                let page_obj = send_obj(dest, sel("page"));
                if !page_obj.is_null() {
                    let idx = send_index_for_page(pdf_doc, sel("indexForPage:"), page_obj);
                    if idx < num_pages {
                        Some(idx + 1)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            let children = read_outline_children(pdf_doc, child, num_pages, depth + 1);
            if !title.is_empty() || !children.is_empty() {
                out.push(PdfOutlineNode {
                    title: if title.is_empty() {
                        "未命名章节".into()
                    } else {
                        title
                    },
                    page_number,
                    children,
                });
            }
        }
        out
    }

    fn effective_page_size(cg_page: *mut c_void) -> (CGRect, PageSize) {
        unsafe {
            // kCGPDFCropBox = 1, kCGPDFMediaBox = 0
            let mut box_rect = CGPDFPageGetBoxRect(cg_page, 1);
            if box_rect.size.width <= 1.0 || box_rect.size.height <= 1.0 {
                box_rect = CGPDFPageGetBoxRect(cg_page, 0);
            }
            let rot = CGPDFPageGetRotationAngle(cg_page).rem_euclid(360);
            let (w, h) = if rot == 90 || rot == 270 {
                (box_rect.size.height as f32, box_rect.size.width as f32)
            } else {
                (box_rect.size.width as f32, box_rect.size.height as f32)
            };
            (
                box_rect,
                PageSize {
                    width: if w > 1.0 { w } else { 595.0 },
                    height: if h > 1.0 { h } else { 842.0 },
                },
            )
        }
    }

    pub(super) fn inspect_pdf(bytes: &[u8]) -> Result<ParsedPdfMeta, String> {
        objc2::rc::autoreleasepool(|_| unsafe {
            let provider = CGDataProviderCreateWithData(
                std::ptr::null_mut(),
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                None,
            );
            if provider.is_null() {
                return Err("无法初始化 CoreGraphics PDF 数据源".into());
            }
            let cg_doc = CGPDFDocumentCreateWithProvider(provider);
            CGDataProviderRelease(provider);
            if cg_doc.is_null() {
                return Err("无法解析 PDF 文档（文件损坏或格式无效）".into());
            }

            let num_pages = CGPDFDocumentGetNumberOfPages(cg_doc);
            if num_pages == 0 {
                CGPDFDocumentRelease(cg_doc);
                return Err("PDF 文档不包含任何页面".into());
            }

            let mut page_sizes = Vec::with_capacity(num_pages);
            for p in 1..=num_pages {
                let page = CGPDFDocumentGetPage(cg_doc, p);
                if page.is_null() {
                    page_sizes.push(PageSize::default());
                } else {
                    page_sizes.push(effective_page_size(page).1);
                }
            }
            CGPDFDocumentRelease(cg_doc);

            let mut outline = Vec::new();
            let mut page_texts = vec![String::new(); num_pages];
            let pdf_doc = open_pdfkit_document(bytes);
            if !pdf_doc.is_null() {
                let send_obj: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                    std::mem::transmute(objc_msgSend as *const c_void);
                let send_idx: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
                    std::mem::transmute(objc_msgSend as *const c_void);

                let root = send_obj(pdf_doc, sel("outlineRoot"));
                if !root.is_null() {
                    outline = read_outline_children(pdf_doc, root, num_pages, 0);
                }

                for i in 0..num_pages {
                    let pdf_page = send_idx(pdf_doc, sel("pageAtIndex:"), i);
                    if !pdf_page.is_null() {
                        let ns_str = send_obj(pdf_page, sel("string"));
                        page_texts[i] = nsstring_to_string(ns_str);
                    }
                }
                release_objc(pdf_doc);
            }

            Ok(ParsedPdfMeta {
                num_pages,
                page_sizes,
                outline,
                page_texts,
            })
        })
    }

    pub(super) fn rasterize_page(
        bytes: &[u8],
        page_number: usize,
        width: u32,
        height: u32,
    ) -> Result<RenderedPageBitmap, String> {
        unsafe {
            let provider = CGDataProviderCreateWithData(
                std::ptr::null_mut(),
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                None,
            );
            if provider.is_null() {
                return Err("创建 CoreGraphics 数据源失败".into());
            }
            let cg_doc = CGPDFDocumentCreateWithProvider(provider);
            CGDataProviderRelease(provider);
            if cg_doc.is_null() {
                return Err("打开 CoreGraphics PDF 失败".into());
            }

            let cg_page = CGPDFDocumentGetPage(cg_doc, page_number);
            if cg_page.is_null() {
                CGPDFDocumentRelease(cg_doc);
                return Err(format!("PDF 第 {page_number} 页不存在"));
            }

            let w = width.max(1) as usize;
            let h = height.max(1) as usize;
            let mut buf = vec![0u8; w * h * 4];
            let cs = CGColorSpaceCreateDeviceRGB();
            // kCGImageAlphaPremultipliedFirst (2) | kCGBitmapByteOrder32Little (2 << 12) => BGRA8888
            let ctx = CGBitmapContextCreate(
                buf.as_mut_ptr() as *mut c_void,
                w,
                h,
                8,
                w * 4,
                cs,
                2 | (2 << 12),
            );
            if ctx.is_null() {
                CGColorSpaceRelease(cs);
                CGPDFDocumentRelease(cg_doc);
                return Err("创建 CGBitmapContext 失败".into());
            }

            let target_rect = CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize {
                    width: w as f64,
                    height: h as f64,
                },
            };
            CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
            CGContextFillRect(ctx, target_rect);

            let box_type = if CGPDFPageGetBoxRect(cg_page, 1).size.width > 1.0 {
                1
            } else {
                0
            };
            let (_, page_size) = effective_page_size(cg_page);
            let page_rect = CGRect {
                origin: target_rect.origin,
                size: CGSize { width: page_size.width as f64, height: page_size.height as f64 },
            };
            // CoreGraphics centers a page in a larger rectangle without enlarging it.
            // Rotate and position at page size, then scale to the actual bitmap dimensions.
            let transform = CGPDFPageGetDrawingTransform(cg_page, box_type, page_rect, 0, true);
            CGContextScaleCTM(ctx, w as f64 / page_rect.size.width, h as f64 / page_rect.size.height);
            CGContextConcatCTM(ctx, transform);
            CGContextDrawPDFPage(ctx, cg_page);

            CGContextRelease(ctx);
            CGColorSpaceRelease(cs);
            CGPDFDocumentRelease(cg_doc);

            Ok(bgra_to_render_image(width, height, buf))
        }
    }

    pub(super) fn select_text_between_points(
        bytes: &[u8],
        page_number: usize,
        start_norm: (f32, f32),
        end_norm: (f32, f32),
    ) -> Option<PdfTextSelection> {
        let idx = page_number.checked_sub(1)?;
        objc2::rc::autoreleasepool(|_| unsafe {
            let pdf_doc = open_pdfkit_document(bytes);
            if pdf_doc.is_null() {
                return None;
            }
            let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize =
                std::mem::transmute(objc_msgSend as *const c_void);
            let send_idx: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const c_void);
            let send_box_rect: unsafe extern "C" fn(
                *mut c_void,
                *mut c_void,
                isize,
            ) -> CGRect = std::mem::transmute(objc_msgSend as *const c_void);
            let send_pts: unsafe extern "C" fn(
                *mut c_void,
                *mut c_void,
                CGPoint,
                CGPoint,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const c_void);
            let send_rect_sel: unsafe extern "C" fn(
                *mut c_void,
                *mut c_void,
                CGRect,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const c_void);

            let count = send_usize(pdf_doc, sel("pageCount"));
            if idx >= count {
                release_objc(pdf_doc);
                return None;
            }
            let page = send_idx(pdf_doc, sel("pageAtIndex:"), idx);
            if page.is_null() {
                release_objc(pdf_doc);
                return None;
            }

            // Use CropBox (1) if valid, else MediaBox (0)
            let mut box_rect = send_box_rect(page, sel("boundsForBox:"), 1);
            if box_rect.size.width <= 1.0 || box_rect.size.height <= 1.0 {
                box_rect = send_box_rect(page, sel("boundsForBox:"), 0);
            }
            if box_rect.size.width <= 1.0 || box_rect.size.height <= 1.0 {
                release_objc(pdf_doc);
                return None;
            }

            let p1 = CGPoint {
                x: box_rect.origin.x + start_norm.0.clamp(0.0, 1.0) as f64 * box_rect.size.width,
                y: box_rect.origin.y
                    + (1.0 - start_norm.1.clamp(0.0, 1.0) as f64) * box_rect.size.height,
            };
            let p2 = CGPoint {
                x: box_rect.origin.x + end_norm.0.clamp(0.0, 1.0) as f64 * box_rect.size.width,
                y: box_rect.origin.y
                    + (1.0 - end_norm.1.clamp(0.0, 1.0) as f64) * box_rect.size.height,
            };

            let mut selection = send_pts(page, sel("selectionFromPoint:toPoint:"), p1, p2);
            let mut parsed = extract_selection_lines(selection, page, box_rect);
            if parsed.as_ref().map(|s| s.text.trim().is_empty()).unwrap_or(true) {
                let min_x = p1.x.min(p2.x);
                let min_y = p1.y.min(p2.y);
                let rect = CGRect {
                    origin: CGPoint { x: min_x, y: min_y },
                    size: CGSize {
                        width: (p1.x - p2.x).abs().max(2.0),
                        height: (p1.y - p2.y).abs().max(2.0),
                    },
                };
                selection = send_rect_sel(page, sel("selectionForRect:"), rect);
                parsed = extract_selection_lines(selection, page, box_rect);
            }

            release_objc(pdf_doc);
            parsed.filter(|s| !s.text.trim().is_empty())
        })
    }

    pub(super) fn select_text_in_rect(
        bytes: &[u8],
        page_number: usize,
        norm_rect: NormRect,
    ) -> Option<PdfTextSelection> {
        select_on_page(bytes, page_number, |page, bounds| unsafe {
            let rect = CGRect {
                origin: CGPoint {
                    x: bounds.origin.x + norm_rect.x as f64 * bounds.size.width,
                    y: bounds.origin.y
                        + (1.0 - (norm_rect.y + norm_rect.h) as f64) * bounds.size.height,
                },
                size: CGSize {
                    width: (norm_rect.w as f64 * bounds.size.width).max(2.0),
                    height: (norm_rect.h as f64 * bounds.size.height).max(2.0),
                },
            };
            let send: unsafe extern "C" fn(*mut c_void, *mut c_void, CGRect) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const c_void);
            send(page, sel("selectionForRect:"), rect)
        })
    }

    pub(super) fn select_word_at_point(
        bytes: &[u8],
        page_number: usize,
        (x, y): (f32, f32),
    ) -> Option<PdfTextSelection> {
        select_on_page(bytes, page_number, |page, bounds| unsafe {
            let point = CGPoint {
                x: bounds.origin.x + x as f64 * bounds.size.width,
                y: bounds.origin.y + (1.0 - y as f64) * bounds.size.height,
            };
            let send: unsafe extern "C" fn(*mut c_void, *mut c_void, CGPoint) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const c_void);
            send(page, sel("selectionForWordAtPoint:"), point)
        })
    }

    fn select_on_page(
        bytes: &[u8],
        page_number: usize,
        select: impl FnOnce(*mut c_void, CGRect) -> *mut c_void,
    ) -> Option<PdfTextSelection> {
        let idx = page_number.checked_sub(1)?;
        objc2::rc::autoreleasepool(|_| unsafe {
            let pdf_doc = open_pdfkit_document(bytes);
            if pdf_doc.is_null() {
                return None;
            }
            let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize =
                std::mem::transmute(objc_msgSend as *const c_void);
            let send_idx: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const c_void);
            let send_box_rect: unsafe extern "C" fn(
                *mut c_void,
                *mut c_void,
                isize,
            ) -> CGRect = std::mem::transmute(objc_msgSend as *const c_void);
            let count = send_usize(pdf_doc, sel("pageCount"));
            if idx >= count {
                release_objc(pdf_doc);
                return None;
            }
            let page = send_idx(pdf_doc, sel("pageAtIndex:"), idx);
            if page.is_null() {
                release_objc(pdf_doc);
                return None;
            }

            let mut box_rect = send_box_rect(page, sel("boundsForBox:"), 1);
            if box_rect.size.width <= 1.0 || box_rect.size.height <= 1.0 {
                box_rect = send_box_rect(page, sel("boundsForBox:"), 0);
            }
            if box_rect.size.width <= 1.0 || box_rect.size.height <= 1.0 {
                release_objc(pdf_doc);
                return None;
            }

            let selection = select(page, box_rect);
            let parsed = extract_selection_lines(selection, page, box_rect);
            release_objc(pdf_doc);
            parsed.filter(|s| !s.text.trim().is_empty())
        })
    }

    unsafe fn extract_selection_lines(
        selection: *mut c_void,
        page: *mut c_void,
        box_rect: CGRect,
    ) -> Option<PdfTextSelection> {
        if selection.is_null() {
            return None;
        }
        let send_obj: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_usize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_idx: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_bounds_for_page: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) -> CGRect = std::mem::transmute(objc_msgSend as *const c_void);

        let text = nsstring_to_string(send_obj(selection, sel("string")))
            .trim()
            .to_string();
        if text.is_empty() {
            return None;
        }

        let lines = send_obj(selection, sel("selectionsByLine"));
        let mut line_rects = Vec::new();
        if !lines.is_null() {
            let line_count = send_usize(lines, sel("count"));
            for i in 0..line_count {
                let line = send_idx(lines, sel("objectAtIndex:"), i);
                if line.is_null() {
                    continue;
                }
                let r = send_bounds_for_page(line, sel("boundsForPage:"), page);
                if r.size.width > 0.5 && r.size.height > 0.5 {
                    let nx = ((r.origin.x - box_rect.origin.x) / box_rect.size.width) as f32;
                    let ny = (1.0
                        - (r.origin.y + r.size.height - box_rect.origin.y) / box_rect.size.height)
                        as f32;
                    let nw = (r.size.width / box_rect.size.width) as f32;
                    let nh = (r.size.height / box_rect.size.height) as f32;
                    line_rects.push(NormRect {
                        x: nx.clamp(0.0, 1.0),
                        y: ny.clamp(0.0, 1.0),
                        w: nw.clamp(0.0, 1.0),
                        h: nh.clamp(0.0, 1.0),
                    });
                }
            }
        }

        Some(PdfTextSelection { text, line_rects })
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[path = "pdfium_backend.rs"]
mod platform;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pdf_bytes() -> Vec<u8> {
        use std::fmt::Write;
        let stream =
            |data: &str| format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len());
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Outlines 8 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 /Resources << /Font << /F1 4 0 R >> >> >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 5 0 R >>".into(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
            stream("BT /F1 16 Tf 30 340 Td (Hello AuroraPDF World) Tj ET"),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 320] /Rotate 90 /Contents 7 0 R >>".into(),
            stream("1 0 0 rg 60 110 80 100 re f 0 g BT /F1 14 Tf 20 280 Td (Second Page) Tj ET"),
            "<< /Type /Outlines /First 9 0 R /Last 9 0 R /Count 2 >>".into(),
            "<< /Title (First) /Parent 8 0 R /Dest [3 0 R /Fit] /First 10 0 R /Last 10 0 R /Count 1 >>".into(),
            "<< /Title (Rotated) /Parent 9 0 R /Dest [6 0 R /Fit] >>".into(),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut xref = String::from("0000000000 65535 f \n");
        for (i, object) in objects.iter().enumerate() {
            writeln!(xref, "{:010} 00000 n ", pdf.len()).unwrap();
            writeln!(pdf, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
        }
        let offset = pdf.len();
        let size = objects.len() + 1;
        writeln!(pdf, "xref\n0 {size}\n{xref}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF").unwrap();
        pdf.into_bytes()
    }

    #[test]
    fn context_words_use_utf8_offsets_and_skip_blank_space() {
        let text = "湖泊研究GPUI，don't re-read";
        for (pos, expected) in [(3, "湖泊研究"), (14, "GPUI"), (22, "don't"), (29, "re-read")] {
            assert_eq!(&text[word_range(text, pos).unwrap()], expected);
        }
        for pos in [16, 24, text.len()] {
            assert!(word_range(text, pos).is_none());
        }
    }

    #[test]
    fn context_word_does_not_capture_nearby_words_or_blank_space() {
        let doc = PdfDocumentHandle::from_bytes(sample_pdf_bytes()).unwrap();
        let selection = doc.select_word_at_point(1, (0.35, 0.135)).unwrap();
        assert_eq!(selection.text, "AuroraPDF");
        assert!(!selection.line_rects.is_empty());
        assert!(doc.select_word_at_point(1, (0.90, 0.135)).is_none());
    }

    #[test]
    fn navigates_outline_and_renders_rotated_color_page() {
        let mut doc = PdfDocumentHandle::from_bytes(sample_pdf_bytes()).unwrap();
        assert_eq!(doc.num_pages, 2);
        assert_eq!(doc.search_pages("second"), vec![2]);
        assert_eq!(doc.outline[0].page_number, Some(1));
        assert_eq!(doc.outline[0].children[0].title, "Rotated");
        assert_eq!(doc.outline[0].children[0].page_number, Some(2));
        assert_eq!(
            doc.page_size(2),
            PageSize {
                width: 320.,
                height: 200.
            }
        );
        let key = doc.page_key(2, 1., 1.);
        let mut next = None;
        let bitmap = doc
            .view_bitmap(key, &mut next)
            .unwrap_or_else(|| {
                let job = next.take().unwrap();
                let (job, result) = std::thread::spawn(move || {
                    let result = job.render();
                    (job, result)
                })
                .join()
                .unwrap();
                doc.finish_job(&job, result);
                doc.view_bitmap(key, &mut next).unwrap()
            })
            .unwrap();
        assert_eq!((bitmap.width, bitmap.height), (320, 200));
        for image in [bitmap, doc.render_thumbnail(2).unwrap()] {
            let at = ((image.height / 2 * image.width + image.width / 2) * 4) as usize;
            let pixel = &image.bgra[at..at + 4];
            assert!(
                pixel[2] > 230 && pixel[1] < 25 && pixel[0] < 25,
                "{pixel:?}"
            );
        }
        let probe = NormRect {
            x: 0.04,
            y: 0.08,
            w: 0.9,
            h: 0.13,
        };
        assert!(doc
            .select_text_in_rect(1, probe)
            .unwrap()
            .text
            .contains("AuroraPDF"));
        assert!(doc
            .select_text_in_rect(1, NormRect { y: 0.7, ..probe })
            .is_none());
        assert!(PdfDocumentHandle::from_bytes(b"%PDF-invalid".to_vec()).is_err());
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn selection_tracks_rotated_page_and_reverse_drag() {
        let doc = PdfDocumentHandle::from_bytes(sample_pdf_bytes()).unwrap();
        let selected = doc
            .select_text_in_rect(
                2,
                NormRect {
                    x: 0.8,
                    y: 0.,
                    w: 0.2,
                    h: 0.9,
                },
            )
            .unwrap();
        assert!(selected.text.contains("Second Page"), "{}", selected.text);
        assert!(selected
            .line_rects
            .iter()
            .all(|r| r.x > 0.8 && r.x + r.w <= 1.0));
        let reverse = doc
            .select_text_between_points(1, (0.85, 0.14), (0.05, 0.13))
            .unwrap();
        assert!(reverse.text.contains("AuroraPDF"));
    }

    #[test]
    fn parses_in_memory_pdf_rasterizes_and_crops_png() {
        let mut handle = PdfDocumentHandle::from_bytes(sample_pdf_bytes()).unwrap();
        assert_eq!(handle.num_pages, 2);
        let expected_size = PageSize {
            width: 300.0,
            height: 400.0,
        };
        assert_eq!(handle.page_size(1), expected_size);

        let bmp = handle.render_page(1, 1.0, 1.0).unwrap();
        assert_eq!(bmp.width, expected_size.width as u32);
        assert_eq!(bmp.height, expected_size.height as u32);
        assert_eq!(
            bmp.bgra.len(),
            expected_size.width as usize * expected_size.height as usize * 4
        );

        let data_url = handle
            .crop_region_to_png_data_url(
                1,
                NormRect {
                    x: 0.05,
                    y: 0.05,
                    w: 0.5,
                    h: 0.25,
                },
                1.0,
            )
            .unwrap();
        assert!(data_url.starts_with("data:image/png;base64,"));
        let b64 = data_url.trim_start_matches("data:image/png;base64,");
        let decoded = BASE64.decode(b64).unwrap();
        let loaded = image::load_from_memory(&decoded).unwrap();
        assert!(loaded.width() > 50);
        assert!(loaded.height() > 50);

        assert!(!handle.is_image_only_pdf());
        assert_eq!(handle.search_pages("AuroraPDF"), vec![1]);
        let sel = handle
            .select_text_between_points(1, (0.05, 0.13), (0.85, 0.14))
            .expect("should select sample PDF text");
        assert!(sel.text.contains("AuroraPDF"));
        assert!(!sel.line_rects.is_empty());
        let retina = handle.render_page(1, 1.0, 2.0).unwrap();
        assert_eq!((retina.width, retina.height), (600, 800));
        // The first ink pixel should stay at the same normalized location on Retina.
        let first_ink_row = |bitmap: &RenderedPageBitmap| {
            let index = bitmap
                .bgra
                .chunks_exact(4)
                .position(|pixel| pixel[0].max(pixel[1]).max(pixel[2]) < 100)
                .expect("rendered PDF contains dark text");
            (index / bitmap.width as usize) as f32 / bitmap.height as f32
        };
        assert!((first_ink_row(&bmp) - first_ink_row(&retina)).abs() < 0.01);
    }

    #[test]
    fn detects_image_only_pdf_when_page_texts_lack_text() {
        let mut handle = PdfDocumentHandle::from_bytes(sample_pdf_bytes()).unwrap();
        handle.page_texts = vec![String::new(), "   \n\t ".into()];
        assert!(handle.is_image_only_pdf());

        handle.page_texts = vec!["12345".into(), "67890".into()];
        assert!(!handle.is_image_only_pdf());
    }
}
