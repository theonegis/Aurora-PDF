//! Native PDFium backend. No WebView, JavaScript runtime or temporary PDF files.
use super::{
    bgra_to_render_image, BitmapResult, NormRect, PageSize, ParsedPdfMeta, PdfOutlineNode,
    PdfTextSelection,
};
use pdfium_render::prelude::*;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

pub(super) struct Source {
    document: PdfDocument<'static>,
    selection: Mutex<Option<(usize, Vec<Glyph>)>>,
}

fn engine() -> Result<&'static Pdfium, String> {
    static ENGINE: OnceLock<Result<Pdfium, String>> = OnceLock::new();
    ENGINE
        .get_or_init(load_engine)
        .as_ref()
        .map_err(Clone::clone)
}

fn load_engine() -> Result<Pdfium, String> {
    let name = Pdfium::pdfium_platform_library_name();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("找不到应用目录")?;
    let path = match std::env::var_os("AURORA_PDFIUM_PATH") {
        Some(path) => {
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err("AURORA_PDFIUM_PATH 必须是动态库的绝对路径".into());
            }
            path
        }
        None => {
            let local = dir.join(&name);
            let bundled = dir.join("../lib/aurora-pdf").join(&name);
            if local.is_file() {
                local
            } else if cfg!(target_os = "linux") && bundled.is_file() {
                bundled
            } else if cfg!(test) && dir.ends_with("deps") {
                dir.join("..").join(&name)
            } else {
                local
            }
        }
    };
    if !path.is_file() {
        return Err(format!(
            "缺少 PDFium 运行库 {}。请安装原生库或设置 AURORA_PDFIUM_PATH 后重启。",
            path.display()
        ));
    }
    // Avoid searching the working directory (which may contain untrusted PDFs).
    Pdfium::bind_to_library(&path).map(Pdfium::new).map_err(|e| {
        format!("无法加载 PDFium（{}）：{e}。请安装匹配系统架构的原生库或设置 AURORA_PDFIUM_PATH 后重启。", path.display())
    })
}

fn outline<'a>(
    mut item: Option<PdfBookmark<'a>>,
    pages: usize,
    seen: &mut HashSet<PdfBookmark<'a>>,
    depth: usize,
) -> Vec<PdfOutlineNode> {
    let mut nodes = Vec::new();
    while let Some(mark) = item {
        if depth >= 64 || !seen.insert(mark.clone()) {
            break;
        }
        let index = mark
            .destination()
            .and_then(|dest| dest.page_index().ok())
            .or_else(|| {
                mark.action()?
                    .as_local_destination_action()?
                    .destination()
                    .ok()?
                    .page_index()
                    .ok()
            });
        nodes.push(PdfOutlineNode {
            title: mark.title().unwrap_or_default(),
            page_number: index
                .and_then(|i| usize::try_from(i).ok())
                .filter(|i| *i < pages)
                .map(|i| i + 1),
            children: outline(mark.first_child(), pages, seen, depth + 1),
        });
        item = mark.next_sibling();
    }
    nodes
}

pub(super) fn open(bytes: Vec<u8>) -> Result<(Source, ParsedPdfMeta), String> {
    let document = engine()?
        .load_pdf_from_byte_vec(bytes, None)
        .map_err(|e| format!("PDFium 无法打开文档：{e}"))?;
    let pages = document.pages();
    if pages.len() <= 0 {
        return Err("PDF 没有可读页面".into());
    }
    let num_pages = pages.len() as usize;
    let mut page_sizes = Vec::with_capacity(num_pages);
    let mut page_texts = Vec::with_capacity(num_pages);
    for i in pages.as_range() {
        let page = pages
            .get(i)
            .map_err(|e| format!("无法读取 PDF 第 {} 页：{e}", i + 1))?;
        let size = PageSize {
            width: page.width().value,
            height: page.height().value,
        };
        if ![size.width, size.height]
            .into_iter()
            .all(|n| n.is_finite() && n > 0.)
        {
            return Err(format!("PDF 第 {} 页尺寸无效", i + 1));
        }
        page_sizes.push(size);
        page_texts.push(
            page.text()
                .map(|text| {
                    // Extract a whole page in one call, in unrotated PDF coordinates.
                    match page.boundaries().bounding() {
                        Ok(area) => text.inside_rect(area.bounds),
                        Err(_) => text.all(),
                    }
                })
                .unwrap_or_default(),
        );
    }
    let outline = outline(
        document.bookmarks().root(),
        num_pages,
        &mut HashSet::new(),
        0,
    );
    Ok((
        Source {
            document,
            selection: Mutex::new(None),
        },
        ParsedPdfMeta {
            num_pages,
            page_sizes,
            page_texts,
            outline,
        },
    ))
}

fn page(source: &Source, number: usize) -> Result<PdfPage<'_>, String> {
    let index = number
        .checked_sub(1)
        .and_then(|i| i32::try_from(i).ok())
        .ok_or("PDF 页码超出范围")?;
    source
        .document
        .pages()
        .get(index)
        .map_err(|e| format!("无法加载 PDF 第 {number} 页：{e}"))
}

pub(super) fn rasterize_page(
    source: &Source,
    number: usize,
    width: u32,
    height: u32,
) -> BitmapResult {
    let page = page(source, number)?;
    let config = PdfRenderConfig::new()
        .set_target_size(width as i32, height as i32)
        .set_reverse_byte_order(false);
    let bitmap = page
        .render_with_config(&config)
        .map_err(|e| format!("PDF 第 {number} 页渲染失败：{e}"))?;
    let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
    let pixels = bitmap.as_raw_bytes();
    if pixels.len() != w as usize * h as usize * 4 {
        return Err("PDFium 位图格式错误".into());
    }
    Ok(bgra_to_render_image(w, h, pixels))
}

struct Glyph {
    ch: char,
    rect: Option<NormRect>,
}

// Use PageToDevice to account for CropBox offsets and intrinsic page rotation.
// Cache only the current selection page, so a mouse drag needs no repeated FFI.
fn glyphs(page: &PdfPage<'_>) -> Option<Vec<Glyph>> {
    let text = page.text().ok()?;
    let config = PdfRenderConfig::new().set_target_size(10000, 10000);
    let rect = |bounds: PdfRect| {
        let (x1, y1) = page
            .points_to_pixels(bounds.left(), bounds.top(), &config)
            .ok()?;
        let (x2, y2) = page
            .points_to_pixels(bounds.right(), bounds.bottom(), &config)
            .ok()?;
        let unit = |n: i32| n.clamp(0, 10000) as f32 / 10000.;
        let (x, y) = (unit(x1.min(x2)), unit(y1.min(y2)));
        let (w, h) = (unit(x1.max(x2)) - x, unit(y1.max(y2)) - y);
        (w > 0. && h > 0.).then_some(NormRect { x, y, w, h })
    };
    Some(
        text.chars()
            .iter()
            .filter_map(|c| {
                let ch = c.unicode_char()?;
                let rect = c
                    .loose_bounds()
                    .or_else(|_| c.tight_bounds())
                    .ok()
                    .and_then(rect);
                Some(Glyph { ch, rect })
            })
            .collect(),
    )
}

fn select(
    source: &Source,
    number: usize,
    range: impl FnOnce(&[Glyph]) -> Option<(usize, usize)>,
    filter: impl Fn(NormRect) -> bool,
) -> Option<PdfTextSelection> {
    let mut cache = source.selection.lock().ok()?;
    if cache.as_ref().map(|(n, _)| *n) != Some(number) {
        *cache = Some((number, glyphs(&page(source, number).ok()?)?));
    }
    let chars = &cache.as_ref()?.1;
    let (a, b) = range(chars)?;
    let mut text = String::new();
    let mut line_rects: Vec<NormRect> = Vec::new();
    let mut new_line = true;
    for glyph in &chars[a.min(b)..=a.max(b)] {
        if glyph.ch == '\n' || glyph.ch == '\r' {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            new_line = true;
            continue;
        }
        let Some(r) = glyph.rect else {
            if glyph.ch == ' ' && !text.ends_with(' ') {
                text.push(' ');
            }
            continue;
        };
        if !filter(r) {
            continue;
        }
        text.push(glyph.ch);
        if let Some(prev) = line_rects.last_mut().filter(|_| !new_line) {
            let overlap = (prev.y + prev.h).min(r.y + r.h) - prev.y.max(r.y);
            let gap = r.x.max(prev.x) - (r.x + r.w).min(prev.x + prev.w);
            if overlap > 0.4 * prev.h.min(r.h) && gap < r.h {
                let right = (prev.x + prev.w).max(r.x + r.w);
                let bottom = (prev.y + prev.h).max(r.y + r.h);
                prev.x = prev.x.min(r.x);
                prev.y = prev.y.min(r.y);
                prev.w = right - prev.x;
                prev.h = bottom - prev.y;
                continue;
            }
        }
        new_line = false;
        line_rects.push(r);
    }
    let text = text.trim().to_owned();
    (!text.is_empty() && !line_rects.is_empty()).then_some(PdfTextSelection { text, line_rects })
}

pub(super) fn select_text_between_points(
    source: &Source,
    number: usize,
    start: (f32, f32),
    end: (f32, f32),
) -> Option<PdfTextSelection> {
    select(
        source,
        number,
        |chars| {
            let nearest = |(x, y): (f32, f32)| {
                chars
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| {
                        let r = c.rect?;
                        let dx = (x - x.clamp(r.x, r.x + r.w)).abs();
                        let dy = (y - y.clamp(r.y, r.y + r.h)).abs();
                        (dy < 0.025).then_some((i, dx + dy * 8.))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|p| p.0)
            };
            Some((nearest(start)?, nearest(end)?))
        },
        |_| true,
    )
}

pub(super) fn select_word_at_point(
    source: &Source,
    number: usize,
    (x, y): (f32, f32),
) -> Option<PdfTextSelection> {
    select(
        source,
        number,
        |chars| {
            let hit = chars.iter().position(|glyph| {
                glyph.rect.is_some_and(|r| {
                    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
                })
            })?;
            // Limit the search to this run. PDFium returns glyph indices, not UTF-8 offsets.
            let mut start = hit;
            while start > 0 && !chars[start - 1].ch.is_whitespace() {
                start -= 1;
            }
            let run: String = chars[start..]
                .iter()
                .take_while(|g| !g.ch.is_whitespace())
                .map(|g| g.ch)
                .collect();
            let offset = run.char_indices().nth(hit - start)?.0;
            let range = super::word_range(&run, offset)?;
            let first = start + run[..range.start].chars().count();
            Some((first, first + run[range].chars().count() - 1))
        },
        |_| true,
    )
}

pub(super) fn select_text_in_rect(
    source: &Source,
    number: usize,
    area: NormRect,
) -> Option<PdfTextSelection> {
    select(
        source,
        number,
        |chars| Some((0, chars.len().checked_sub(1)?)),
        |r| {
            r.x < area.x + area.w
                && r.x + r.w > area.x
                && r.y < area.y + area.h
                && r.y + r.h > area.y
        },
    )
}
