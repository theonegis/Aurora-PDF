use crate::assets::decode_data_url_to_render_image;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use gpui::RenderImage;
use scraper::{Html, Node, Selector};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs,
    io::{Cursor, Read},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpubTocItem {
    pub id: String,
    pub label: String,
    pub chapter_index: usize,
}

#[derive(Debug, Clone)]
pub enum EpubBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph {
        text: String,
    },
    Quote {
        text: String,
    },
    ListItem {
        text: String,
    },
    Image {
        data_url: String,
        render_image: Option<Arc<RenderImage>>,
    },
}

#[derive(Debug, Clone)]
pub struct EpubChapter {
    pub id: String,
    pub title: String,
    pub href: String,
    pub html: String,
    pub blocks: Vec<EpubBlock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixedFormat {
    Pdf,
    Ofd,
}

#[derive(Debug, Clone)]
pub enum LoadedDocument {
    Fixed {
        format: FixedFormat,
        file_name: String,
        path: String,
        fingerprint: String,
        title: String,
        bytes: Vec<u8>,
    },
    Epub {
        file_name: String,
        path: String,
        fingerprint: String,
        title: String,
        author: String,
        chapters: Vec<EpubChapter>,
        toc: Vec<EpubTocItem>,
    },
}

/// Loads a local PDF, OFD or EPUB file into an in-memory document structure.
pub fn load_document_from_path(path: &Path) -> Result<LoadedDocument, String> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Document")
        .to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let path_str = path.to_string_lossy().into_owned();

    let bytes = fs::read(path).map_err(|e| format!("无法读取文件：{e}"))?;
    let fingerprint = format!("{:x}", Sha256::digest(&bytes));

    match ext.as_str() {
        "pdf" | "ofd" => {
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&file_name)
                .to_owned();
            Ok(LoadedDocument::Fixed {
                format: if ext == "ofd" {
                    FixedFormat::Ofd
                } else {
                    FixedFormat::Pdf
                },
                file_name,
                path: path_str,
                fingerprint,
                title,
                bytes,
            })
        }
        "epub" => {
            let parsed = parse_epub_bytes(&bytes)?;
            Ok(LoadedDocument::Epub {
                file_name: file_name.clone(),
                path: path_str,
                fingerprint,
                title: if parsed.title.is_empty() {
                    file_name
                } else {
                    parsed.title
                },
                author: parsed.author,
                chapters: parsed.chapters,
                toc: parsed.toc,
            })
        }
        _ => Err(format!(
            "暂不支持该文件格式（仅支持 PDF / OFD / EPUB）：.{ext}"
        )),
    }
}

/// Copies a cropped PNG data URL (or raw base64) to the system clipboard as a bitmap image.
pub fn copy_image_to_clipboard(image_data_url: String) -> Result<(), String> {
    let raw_b64 = image_data_url
        .split_once(',')
        .map(|(_, b)| b)
        .unwrap_or(image_data_url.as_str());
    let png_bytes = BASE64
        .decode(raw_b64.trim())
        .map_err(|e| format!("图像 Base64 解码失败：{e}"))?;
    let dyn_img =
        image::load_from_memory(&png_bytes).map_err(|e| format!("图像解析失败：{e}"))?;
    let rgba = dyn_img.to_rgba8();
    let (width, height) = rgba.dimensions();

    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("无法访问系统剪贴板：{e}"))?;
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: Cow::Owned(rgba.into_raw()),
        })
        .map_err(|e| format!("写入剪贴板图像失败：{e}"))
}

pub(crate) struct ParsedEpub {
    pub title: String,
    pub author: String,
    pub chapters: Vec<EpubChapter>,
    pub toc: Vec<EpubTocItem>,
}

/// Parses an EPUB ZIP archive into sanitized HTML chapters with inlined image assets and GPUI blocks.
pub(crate) fn parse_epub_bytes(bytes: &[u8]) -> Result<ParsedEpub, String> {
    let reader = Cursor::new(bytes);
    let mut archive =
        ZipArchive::new(reader).map_err(|e| format!("EPUB 压缩包损坏或格式无效：{e}"))?;

    let container_xml = read_zip_text(&mut archive, "META-INF/container.xml")
        .ok_or_else(|| "无效 EPUB：缺少 META-INF/container.xml".to_string())?;
    let opf_path = extract_rootfile_path(&container_xml)
        .ok_or_else(|| "无效 EPUB：未找到 OPF rootfile 路径".to_string())?;
    let opf_xml = read_zip_text(&mut archive, &opf_path)
        .ok_or_else(|| format!("无效 EPUB：无法读取 {opf_path}"))?;

    let opf_dir = Path::new(&opf_path)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    let opf_doc = Html::parse_document(&opf_xml);
    let title = first_selector_text(&opf_doc, &["dc\\:title", "title"]).unwrap_or_default();
    let author = first_selector_text(&opf_doc, &["dc\\:creator", "creator"]).unwrap_or_default();

    let mut manifest: HashMap<String, (String, String)> = HashMap::new();
    let mut ncx_href: Option<String> = None;
    let mut nav_href: Option<String> = None;
    if let Ok(item_sel) = Selector::parse("manifest item, item") {
        for el in opf_doc.select(&item_sel) {
            let Some(id) = el.value().attr("id") else {
                continue;
            };
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            let media_type = el.value().attr("media-type").unwrap_or("").to_string();
            let props = el.value().attr("properties").unwrap_or("");
            let resolved = resolve_zip_path(&opf_dir, href);
            if media_type == "application/x-dtbncx+xml" || id.eq_ignore_ascii_case("ncx") {
                ncx_href = Some(resolved.clone());
            }
            if props.split_whitespace().any(|p| p == "nav") {
                nav_href = Some(resolved.clone());
            }
            manifest.insert(id.to_string(), (resolved, media_type));
        }
    }

    let mut spine_ids = Vec::new();
    if let Ok(itemref_sel) = Selector::parse("spine itemref, itemref") {
        for el in opf_doc.select(&itemref_sel) {
            if let Some(idref) = el.value().attr("idref") {
                spine_ids.push(idref.to_string());
            }
        }
    }

    let mut toc_map: HashMap<String, String> = HashMap::new();
    if let Some(nav_path) = nav_href {
        if let Some(nav_html) = read_zip_text(&mut archive, &nav_path) {
            let nav_dir = parent_zip_dir(&nav_path);
            extract_nav_toc(&nav_html, &nav_dir, &mut toc_map);
        }
    }
    if toc_map.is_empty() {
        if let Some(ncx_path) = ncx_href {
            if let Some(ncx_xml) = read_zip_text(&mut archive, &ncx_path) {
                let ncx_dir = parent_zip_dir(&ncx_path);
                extract_ncx_toc(&ncx_xml, &ncx_dir, &mut toc_map);
            }
        }
    }

    let mut chapters = Vec::new();
    let mut toc = Vec::new();
    for (idx, idref) in spine_ids.iter().enumerate() {
        let Some((href, media_type)) = manifest.get(idref) else {
            continue;
        };
        if !media_type.contains("html") && !href.ends_with(".xhtml") && !href.ends_with(".html") {
            continue;
        }
        let Some(raw_html) = read_zip_text(&mut archive, href) else {
            continue;
        };
        let chapter_dir = parent_zip_dir(href);
        let (chapter_heading, sanitized_html) =
            extract_and_inline_chapter_html(&raw_html, &chapter_dir, &mut archive);
        if sanitized_html.trim().is_empty() {
            continue;
        }
        let blocks = parse_chapter_blocks(&sanitized_html);
        if blocks.is_empty() {
            continue;
        }
        let chapter_idx = chapters.len();
        let label = toc_map
            .get(href)
            .cloned()
            .or(chapter_heading)
            .unwrap_or_else(|| format!("第 {} 章", idx + 1));

        toc.push(EpubTocItem {
            id: idref.clone(),
            label: label.clone(),
            chapter_index: chapter_idx,
        });
        chapters.push(EpubChapter {
            id: idref.clone(),
            title: label,
            href: href.clone(),
            html: sanitized_html,
            blocks,
        });
    }

    if chapters.is_empty() {
        return Err("EPUB 中未解析到可读章节内容。".into());
    }

    Ok(ParsedEpub {
        title,
        author,
        chapters,
        toc,
    })
}

/// Converts sanitized chapter HTML into structured blocks for native GPUI typography & selection.
pub fn parse_chapter_blocks(html: &str) -> Vec<EpubBlock> {
    let fragment = Html::parse_fragment(html);
    let mut blocks = Vec::new();
    collect_blocks_from_node(fragment.root_element(), &mut blocks);

    if blocks.is_empty() {
        let plain = normalize_whitespace(&fragment.root_element().text().collect::<Vec<_>>().join(" "));
        if !plain.is_empty() {
            blocks.push(EpubBlock::Paragraph { text: plain });
        }
    }
    blocks
}

fn collect_blocks_from_node(el: scraper::ElementRef<'_>, out: &mut Vec<EpubBlock>) {
    for child in el.children() {
        match child.value() {
            Node::Element(elem) => {
                let Some(child_el) = scraper::ElementRef::wrap(child) else {
                    continue;
                };
                let tag = elem.name().to_ascii_lowercase();
                match tag.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        let level = tag[1..].parse::<u8>().unwrap_or(2);
                        let text = extract_text_excluding_images(child_el);
                        if !text.is_empty() {
                            out.push(EpubBlock::Heading { level, text });
                        }
                        collect_nested_images(child_el, out);
                    }
                    "p" | "pre" => {
                        let text = extract_text_excluding_images(child_el);
                        if !text.is_empty() {
                            out.push(EpubBlock::Paragraph { text });
                        }
                        collect_nested_images(child_el, out);
                    }
                    "blockquote" => {
                        let text = extract_text_excluding_images(child_el);
                        if !text.is_empty() {
                            out.push(EpubBlock::Quote { text });
                        }
                        collect_nested_images(child_el, out);
                    }
                    "li" => {
                        let text = extract_text_excluding_images(child_el);
                        if !text.is_empty() {
                            out.push(EpubBlock::ListItem { text });
                        }
                        collect_nested_images(child_el, out);
                    }
                    "img" => {
                        if let Some(src) = elem.attr("src") {
                            let render_image = if src.starts_with("data:") {
                                decode_data_url_to_render_image(src)
                            } else {
                                None
                            };
                            out.push(EpubBlock::Image {
                                data_url: src.to_string(),
                                render_image,
                            });
                        }
                    }
                    "div" | "section" | "article" | "main" | "ul" | "ol" | "figure" | "body"
                    | "html" => {
                        let has_block_children = child_el.children().any(|grand| {
                            matches!(
                                grand.value(),
                                Node::Element(ge) if matches!(
                                    ge.name().to_ascii_lowercase().as_str(),
                                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "blockquote" | "li" | "div" | "section" | "article" | "ul" | "ol" | "img" | "figure" | "pre"
                                )
                            )
                        });
                        if has_block_children {
                            collect_blocks_from_node(child_el, out);
                        } else {
                            let text = extract_text_excluding_images(child_el);
                            if !text.is_empty() {
                                out.push(EpubBlock::Paragraph { text });
                            }
                        }
                    }
                    _ => {
                        collect_blocks_from_node(child_el, out);
                    }
                }
            }
            Node::Text(txt) => {
                let cleaned = normalize_whitespace(&txt.text);
                if !cleaned.is_empty()
                    && matches!(
                        el.value().name().to_ascii_lowercase().as_str(),
                        "body" | "div" | "section" | "article" | "html"
                    )
                {
                    out.push(EpubBlock::Paragraph { text: cleaned });
                }
            }
            _ => {}
        }
    }
}

fn collect_nested_images(el: scraper::ElementRef<'_>, out: &mut Vec<EpubBlock>) {
    if let Ok(sel) = Selector::parse("img") {
        for img_el in el.select(&sel) {
            if let Some(src) = img_el.value().attr("src") {
                let render_image = if src.starts_with("data:") {
                    decode_data_url_to_render_image(src)
                } else {
                    None
                };
                out.push(EpubBlock::Image {
                    data_url: src.to_string(),
                    render_image,
                });
            }
        }
    }
}

fn extract_text_excluding_images(el: scraper::ElementRef<'_>) -> String {
    normalize_whitespace(&el.text().collect::<Vec<_>>().join(" "))
}

fn normalize_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_zip_text(archive: &mut ZipArchive<Cursor<&[u8]>>, path: &str) -> Option<String> {
    let bytes = read_zip_bytes(archive, path)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_zip_bytes(archive: &mut ZipArchive<Cursor<&[u8]>>, path: &str) -> Option<Vec<u8>> {
    let normalized = path.trim_start_matches('/');
    if let Ok(mut file) = archive.by_name(normalized) {
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_ok() {
            return Some(buf);
        }
    }
    for i in 0..archive.len() {
        if let Ok(mut file) = archive.by_index(i) {
            if file.name().eq_ignore_ascii_case(normalized) {
                let mut buf = Vec::new();
                if file.read_to_end(&mut buf).is_ok() {
                    return Some(buf);
                }
            }
        }
    }
    None
}

fn extract_rootfile_path(container_xml: &str) -> Option<String> {
    let doc = Html::parse_document(container_xml);
    let sel = Selector::parse("rootfile").ok()?;
    doc.select(&sel)
        .find_map(|el| el.value().attr("full-path").map(|s| s.to_string()))
}

fn first_selector_text(doc: &Html, selectors: &[&str]) -> Option<String> {
    for raw in selectors {
        if let Ok(sel) = Selector::parse(raw) {
            if let Some(el) = doc.select(&sel).next() {
                let text = el.text().collect::<Vec<_>>().join(" ").trim().to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

fn parent_zip_dir(path: &str) -> String {
    Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn resolve_zip_path(base_dir: &str, relative: &str) -> String {
    let clean_rel = relative.split('#').next().unwrap_or(relative);
    let combined = if base_dir.is_empty() {
        PathBuf::from(clean_rel)
    } else {
        Path::new(base_dir).join(clean_rel)
    };
    let mut parts: Vec<String> = Vec::new();
    for comp in combined.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    parts.join("/")
}

fn extract_nav_toc(nav_html: &str, nav_dir: &str, out: &mut HashMap<String, String>) {
    let doc = Html::parse_document(nav_html);
    if let Ok(sel) = Selector::parse("nav a, a") {
        for el in doc.select(&sel) {
            let Some(href) = el.value().attr("href") else {
                continue;
            };
            let label = el.text().collect::<Vec<_>>().join(" ").trim().to_string();
            if label.is_empty() {
                continue;
            }
            let target = resolve_zip_path(nav_dir, href);
            out.entry(target).or_insert(label);
        }
    }
}

fn extract_ncx_toc(ncx_xml: &str, ncx_dir: &str, out: &mut HashMap<String, String>) {
    let doc = Html::parse_document(ncx_xml);
    let Ok(np_sel) = Selector::parse("navPoint, navpoint") else {
        return;
    };
    let Ok(label_sel) = Selector::parse("navLabel text, navlabel text") else {
        return;
    };
    let Ok(content_sel) = Selector::parse("content") else {
        return;
    };

    for point in doc.select(&np_sel) {
        let label = point
            .select(&label_sel)
            .next()
            .map(|el| el.text().collect::<Vec<_>>().join(" ").trim().to_string())
            .unwrap_or_default();
        let src = point
            .select(&content_sel)
            .next()
            .and_then(|el| el.value().attr("src"))
            .unwrap_or("");
        if !label.is_empty() && !src.is_empty() {
            let target = resolve_zip_path(ncx_dir, src);
            out.entry(target).or_insert(label);
        }
    }
}

fn extract_and_inline_chapter_html(
    raw_html: &str,
    chapter_dir: &str,
    archive: &mut ZipArchive<Cursor<&[u8]>>,
) -> (Option<String>, String) {
    let doc = Html::parse_document(raw_html);
    let heading = first_selector_text(&doc, &["h1", "h2", "title"]);
    let body_inner = Selector::parse("body")
        .ok()
        .and_then(|sel| doc.select(&sel).next().map(|el| el.inner_html()))
        .unwrap_or_else(|| raw_html.to_string());

    let without_scripts = strip_tag_blocks(&body_inner, "script");
    let clean_html = strip_tag_blocks(&without_scripts, "style");
    let inlined = inline_images_in_html(&clean_html, chapter_dir, archive);
    (heading, inlined)
}

fn strip_tag_blocks(input: &str, tag: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_start) = lower[cursor..].find(&open_pat) {
        let start = cursor + rel_start;
        out.push_str(&input[cursor..start]);
        if let Some(rel_end) = lower[start..].find(&close_pat) {
            cursor = start + rel_end + close_pat.len();
        } else {
            cursor = input.len();
            break;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn inline_images_in_html(
    html: &str,
    chapter_dir: &str,
    archive: &mut ZipArchive<Cursor<&[u8]>>,
) -> String {
    let mut output = String::with_capacity(html.len());
    let mut cursor = 0;
    let lower = html.to_ascii_lowercase();

    while let Some(pos) = lower[cursor..].find("src=") {
        let attr_start = cursor + pos + 4;
        output.push_str(&html[cursor..attr_start]);

        let quote = html.as_bytes().get(attr_start).copied();
        if quote == Some(b'"') || quote == Some(b'\'') {
            let val_start = attr_start + 1;
            if let Some(rel_end) = html[val_start..].find(quote.unwrap() as char) {
                let val_end = val_start + rel_end;
                let src = &html[val_start..val_end];
                if !src.starts_with("data:") && !src.starts_with("http") {
                    let resolved = resolve_zip_path(chapter_dir, src);
                    if let Some(img_bytes) = read_zip_bytes(archive, &resolved) {
                        let mime = guess_image_mime(&resolved);
                        output.push('"');
                        output.push_str(&format!("data:{mime};base64,{}", BASE64.encode(img_bytes)));
                        output.push('"');
                        cursor = val_end + 1;
                        continue;
                    }
                }
            }
        }
        cursor = attr_start;
    }
    output.push_str(&html[cursor..]);
    output
}

fn guess_image_mime(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn parses_in_memory_epub_with_toc_chapters_and_blocks() {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();

            zip.start_file("META-INF/container.xml", opts).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/content.opf", opts).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Aurora Test Book</dc:title><dc:creator>Zhenyu Tan</dc:creator></metadata><manifest><item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/><item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine toc="ncx"><itemref idref="ch1"/></spine></package>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/toc.ncx", opts).unwrap();
            zip.write_all(
                br#"<ncx><navMap><navPoint id="n1"><navLabel><text>Chapter One</text></navLabel><content src="text/ch1.xhtml"/></navPoint></navMap></ncx>"#,
            )
            .unwrap();

            zip.start_file("OEBPS/text/ch1.xhtml", opts).unwrap();
            zip.write_all(
                br#"<html><body><h1>Chapter One</h1><p>Linearizability guarantees strong consistency.</p><blockquote>Key axiom</blockquote><script>alert(1)</script></body></html>"#,
            )
            .unwrap();

            zip.finish().unwrap();
        }

        let parsed = parse_epub_bytes(buf.get_ref()).unwrap();
        assert_eq!(parsed.title, "Aurora Test Book");
        assert_eq!(parsed.author, "Zhenyu Tan");
        assert_eq!(parsed.chapters.len(), 1);
        assert_eq!(parsed.toc[0].label, "Chapter One");
        assert!(parsed.chapters[0].html.contains("Linearizability"));
        assert!(!parsed.chapters[0].html.contains("<script>"));
        assert_eq!(parsed.chapters[0].blocks.len(), 3);
        match &parsed.chapters[0].blocks[0] {
            EpubBlock::Heading { level, text } => {
                assert_eq!(*level, 1);
                assert_eq!(text, "Chapter One");
            }
            other => panic!("unexpected block: {other:?}"),
        }
        match &parsed.chapters[0].blocks[2] {
            EpubBlock::Quote { text } => assert_eq!(text, "Key axiom"),
            other => panic!("unexpected block: {other:?}"),
        }
    }
}
