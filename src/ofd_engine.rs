mod compat;
use crate::pdf_engine::{bgra_to_render_image, PageSize, PdfOutlineNode, RenderedPageBitmap};
use ofd_core::{resolve_path, LoadedDocument, OfdPackage, OfdReader, RenderOptions, StBox};
use roxmltree::Node;
use std::{collections::HashMap, io::Cursor};

pub(crate) struct OfdBackend {
    reader: OfdReader<Cursor<Vec<u8>>>,
    docs: Vec<LoadedDocument>,
    // Flatten DocBody sections into one continuous, 1-based reader navigation space.
    pages: Vec<(usize, usize)>,
}

impl OfdBackend {
    pub fn open(bytes: Vec<u8>) -> anyhow::Result<(Self, Vec<PageSize>, Vec<PdfOutlineNode>)> {
        let mut reader = OfdReader::new(OfdPackage::new(Cursor::new(compat::prepare(bytes)?))?)?;
        let mut docs = Vec::new();
        let mut pages = Vec::new();
        let mut sizes = Vec::new();
        let mut outline = Vec::new();
        for body in reader.ofd().doc_bodies.clone() {
            let doc = reader.load_document(&body)?;
            let mut ids = HashMap::new();
            for (index, reference) in doc.pages().iter().enumerate() {
                let page = reader.load_page(&doc, reference)?;
                let area = page
                    .area
                    .as_ref()
                    .or(doc.document.common_data.page_area.as_ref())
                    .map(|area| area.physical_box)
                    .unwrap_or(StBox::A4_MM);
                let size = PageSize {
                    width: (area.width * 72.0 / 25.4) as f32,
                    height: (area.height * 72.0 / 25.4) as f32,
                };
                anyhow::ensure!(
                    [size.width, size.height]
                        .into_iter()
                        .all(|v| v.is_finite() && v > 0.0 && v <= 100_000.0),
                    "第 {} 页尺寸无效",
                    pages.len() + 1
                );
                sizes.push(size);
                pages.push((docs.len(), index));
                ids.insert(reference.id.0, pages.len());
            }
            if let Some(root) = body.doc_root {
                let xml = reader
                    .package_mut()
                    .read_to_string(&resolve_path("", &root))?;
                outline.extend(read_outline(&xml, &ids));
            }
            docs.push(doc);
        }
        anyhow::ensure!(!pages.is_empty(), "文档没有页面");
        Ok((
            Self {
                reader,
                docs,
                pages,
            },
            sizes,
            outline,
        ))
    }

    pub fn render(&mut self, number: usize, dpi: f64) -> Result<RenderedPageBitmap, String> {
        let &(doc, page) = number
            .checked_sub(1)
            .and_then(|i| self.pages.get(i))
            .ok_or_else(|| "OFD 页码超出范围".to_string())?;
        let bitmap = self
            .reader
            .render_page(&self.docs[doc], page, &RenderOptions::with_dpi(dpi))
            .map_err(|e| format!("OFD 第 {number} 页渲染失败：{e}"))?;
        let (width, height) = (bitmap.width(), bitmap.height());
        let mut pixels = bitmap.take();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(bgra_to_render_image(width, height, pixels))
    }
}

// ofd-core 0.3 only models Action/Dest. Also handle Action/Goto/Dest and
// named bookmarks. Only resolve local page IDs, never execute document actions.
fn read_outline(xml: &str, ids: &HashMap<u64, usize>) -> Vec<PdfOutlineNode> {
    let Ok(tree) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let root = tree.root_element();
    let destination = |node: Node<'_, '_>| {
        node.descendants()
            .find(|n| n.tag_name().name() == "Dest")?
            .attribute("PageID")?
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|id| ids.get(&id).copied())
    };
    let mut bookmarks = HashMap::new();
    let mut fallback = Vec::new();
    for item in root
        .descendants()
        .filter(|n| n.tag_name().name() == "Bookmark")
    {
        if let (Some(name), Some(page)) = (item.attribute("Name"), destination(item)) {
            bookmarks.insert(name, page);
            fallback.push(PdfOutlineNode {
                title: name.to_owned(),
                page_number: Some(page),
                children: vec![],
            });
        }
    }
    fn children(
        parent: Node<'_, '_>,
        depth: usize,
        bookmarks: &HashMap<&str, usize>,
        destination: &impl Fn(Node<'_, '_>) -> Option<usize>,
    ) -> Vec<PdfOutlineNode> {
        if depth >= 64 {
            return vec![];
        }
        parent
            .children()
            .filter(|n| n.tag_name().name() == "OutlineElem")
            .map(|item| {
                let page_number = item
                    .children()
                    .filter(|n| n.tag_name().name() == "Actions")
                    .find_map(|actions| {
                        destination(actions).or_else(|| {
                            let bookmark = actions
                                .descendants()
                                .find(|n| n.tag_name().name() == "Bookmark")?;
                            bookmarks.get(bookmark.attribute("Name")?).copied()
                        })
                    });
                PdfOutlineNode {
                    title: item.attribute("Title").unwrap_or_default().to_owned(),
                    page_number,
                    children: children(item, depth + 1, bookmarks, destination),
                }
            })
            .collect()
    }
    if let Some(outlines) = root.children().find(|n| n.tag_name().name() == "Outlines") {
        let nodes = children(outlines, 0, &bookmarks, &destination);
        if !nodes.is_empty() {
            return nodes;
        }
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{load_document_from_path, FixedFormat, LoadedDocument};
    use crate::pdf_engine::FixedDocumentHandle;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn sample() -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut add = |path: &str, xml: &str| {
            zip.start_file(path, SimpleFileOptions::default()).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        };
        add(
            "OFD.xml",
            r#"<OFD Version="1.0" DocType="OFD"><DocBody><DocInfo/><DocRoot>D/Document.xml</DocRoot></DocBody></OFD>"#,
        );
        add(
            "D/Document.xml",
            r#"<ofd:Document xmlns:ofd="http://www.ofdspec.org/2016">
          <ofd:CommonData><ofd:MaxUnitID>100</ofd:MaxUnitID>
            <ofd:PageArea><ofd:PhysicalBox>0 0 25.4 50.8</ofd:PhysicalBox></ofd:PageArea>
          </ofd:CommonData>
          <ofd:Pages><ofd:Page ID="73" BaseLoc="a.xml"/><ofd:Page ID="9" BaseLoc="b.xml"/></ofd:Pages>
          <ofd:Outlines><ofd:OutlineElem Title="目录">
            <ofd:OutlineElem Title="第二页"><ofd:Actions><ofd:Action Event="CLICK">
              <ofd:Goto><ofd:Dest Type="Fit" PageID="9"/></ofd:Goto>
            </ofd:Action></ofd:Actions></ofd:OutlineElem>
          </ofd:OutlineElem></ofd:Outlines>
        </ofd:Document>"#,
        );
        add(
            "D/a.xml",
            r#"<Page><Content><Layer ID="2">
          <PathObject ID="3" Boundary="0 0 20 20" Fill="true" Stroke="false">
            <FillColor Value="231 41 7"/>
            <AbbreviatedData>M 0 0 L 20 0 L 20 20 L 0 20 C</AbbreviatedData>
          </PathObject></Layer></Content></Page>"#,
        );
        add(
            "D/b.xml",
            "<Page><Area><PhysicalBox>0 0 50.8 25.4</PhysicalBox></Area></Page>",
        );
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn loads_mixed_case_ofd_and_resolves_nested_outline_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("示例.OfD");
        std::fs::write(&path, sample()).unwrap();
        let LoadedDocument::Fixed {
            format,
            bytes,
            title,
            ..
        } = load_document_from_path(&path).unwrap()
        else {
            panic!()
        };
        assert_eq!(format, FixedFormat::Ofd);
        assert_eq!(title, "示例");
        let doc = FixedDocumentHandle::open(format, bytes).unwrap();
        assert_eq!(doc.num_pages, 2);
        assert_eq!(doc.outline[0].page_number, None);
        assert_eq!(doc.outline[0].children[0].page_number, Some(2));
        assert_eq!(doc.outline[0].children[0].title, "第二页");
        assert!(doc
            .select_text_in_rect(
                1,
                crate::pdf_engine::NormRect {
                    x: 0.,
                    y: 0.,
                    w: 1.,
                    h: 1.
                }
            )
            .is_none());
    }

    #[test]
    fn renders_color_zoom_thumbnail_and_page_specific_dimensions() {
        let mut doc = FixedDocumentHandle::open(FixedFormat::Ofd, sample()).unwrap();
        let first = doc.render_page(1, 1., 1.).unwrap();
        assert_eq!((first.width, first.height), (72, 144));
        let zoomed = doc.render_page(1, 2., 1.).unwrap();
        assert_eq!((zoomed.width, zoomed.height), (144, 288));
        let thumb = doc.render_thumbnail(1).unwrap();
        assert_eq!((thumb.width, thumb.height), (248, 496));
        for image in [first, zoomed, thumb] {
            let pos = (image.width * 5 + 5) as usize * 4;
            assert_eq!(&image.bgra[pos..pos + 4], &[7, 41, 231, 255]);
            assert_eq!(&image.bgra[image.bgra.len() - 4..], &[255; 4]);
        }
        let second = doc.render_page(2, 1., 1.).unwrap();
        assert_eq!((second.width, second.height), (144, 72));
        assert!(doc.render_page(0, 1., 1.).is_err());
        assert!(doc.render_thumbnail(3).is_err());
    }

    #[test]
    fn resolves_bookmarks_and_rejects_invalid_files() {
        let xml = r#"<Document><Bookmarks><Bookmark Name="附录"><Dest PageID="15"/></Bookmark></Bookmarks></Document>"#;
        let nodes = read_outline(xml, &HashMap::from([(15, 3)]));
        assert_eq!(nodes[0].page_number, Some(3));
        assert!(FixedDocumentHandle::open(FixedFormat::Ofd, vec![0; 32]).is_err());
    }

    #[test]
    fn background_job_keeps_document_and_zoom_caches_separate() {
        let mut doc = FixedDocumentHandle::open(FixedFormat::Ofd, sample()).unwrap();
        let mut other = FixedDocumentHandle::open(FixedFormat::Ofd, sample()).unwrap();
        let key = doc.page_key(1, 1., 1.);
        let mut next = None;
        assert!(doc.view_bitmap(key, &mut next).is_none());
        let job = next.take().unwrap();
        assert!(doc.view_bitmap(doc.thumbnail_key(1), &mut next).is_none());
        assert!(next.is_none());
        let result = std::thread::spawn(move || {
            let result = job.render();
            (job, result)
        })
        .join()
        .unwrap();
        other.finish_job(&result.0, result.1.clone());
        doc.finish_job(&result.0, result.1);
        assert_eq!(doc.view_bitmap(key, &mut next).unwrap().unwrap().width, 72);
        assert!(other.view_bitmap(key, &mut next).is_none());
        assert!(next.take().is_some());
        assert!(doc
            .view_bitmap(doc.page_key(1, 2., 1.), &mut next)
            .is_none());
        assert!(next.is_some());
    }
}
