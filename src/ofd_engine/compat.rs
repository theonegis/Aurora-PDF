//! Tolerate producer variations in a private rendering copy only. The original
//! bytes remain the source of the document fingerprint and are never written.
use std::{
    collections::HashMap,
    io::{Cursor, Read, Write},
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

pub(super) fn prepare(bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
    let mut archive = ZipArchive::new(Cursor::new(&bytes))?;
    let mut edits = HashMap::new();
    let mut aliases = Vec::new();
    let names: Vec<_> = archive.file_names().map(str::to_owned).collect();
    let mut by_lower = HashMap::new();
    for name in &names {
        by_lower
            .entry(name.to_ascii_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(Some(name));
    }
    for name in &names {
        let entry = archive.by_name(name)?;
        anyhow::ensure!(entry.size() <= 256 * 1024 * 1024, "OFD 资源过大：{name}");
        if !name.to_ascii_lowercase().ends_with(".xml") {
            continue;
        }
        let mut xml = String::new();
        entry.take(32 * 1024 * 1024 + 1).read_to_string(&mut xml)?;
        anyhow::ensure!(xml.len() <= 32 * 1024 * 1024, "OFD XML 过大：{name}");
        if !(xml.contains("CommonData")
            || xml.contains("Boundary")
            || xml.contains("MediaFile")
            || xml.contains("FontFile"))
        {
            continue;
        }
        let Ok(tree) = roxmltree::Document::parse(&xml) else {
            continue;
        };
        let mut changes = Vec::new();
        for node in tree.descendants().filter(|n| n.is_element()) {
            match node.tag_name().name() {
                "CommonData" if !node.children().any(|n| n.tag_name().name() == "MaxUnitID") => {
                    // This field is required by the parser and unused for drawing.
                    if let Some(child) = node.first_element_child() {
                        let pos = child.range().start;
                        changes.push((pos..pos, "<MaxUnitID>1</MaxUnitID>".to_string()));
                    }
                }
                "MediaFile" | "FontFile" => {
                    let root = tree.root_element();
                    let dir = ofd_core::resolve_path(
                        ofd_core::parent_dir(name),
                        &ofd_core::StLoc(root.attribute("BaseLoc").unwrap_or("").into()),
                    );
                    let path = ofd_core::resolve_path(
                        &dir,
                        &ofd_core::StLoc(node.text().unwrap_or("").trim().into()),
                    );
                    if let Some(Some(actual)) = by_lower.get(&path.to_ascii_lowercase()) {
                        if **actual != path {
                            aliases.push((*actual, path));
                        }
                    }
                }
                _ => {}
            }
            // Hairlines and empty text runs can have one zero-length edge.
            if let Some(attr) = node.attribute_node("Boundary") {
                let mut fields: Vec<_> = attr.value().split_whitespace().collect();
                if fields.len() == 4 && fields[2..].iter().any(|s| s.parse::<f64>() == Ok(0.)) {
                    for edge in &mut fields[2..] {
                        if edge.parse::<f64>() == Ok(0.) {
                            *edge = "0.001";
                        }
                    }
                    changes.push((attr.range_value(), fields.join(" ")));
                }
            }
        }
        if !changes.is_empty() {
            for (range, value) in changes.into_iter().rev() {
                xml.replace_range(range, &value);
            }
            edits.insert(name, xml);
        }
    }
    if edits.is_empty() && aliases.is_empty() {
        return Ok(bytes);
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for name in &names {
        if let Some(xml) = edits.remove(name) {
            writer.start_file(
                name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )?;
            writer.write_all(xml.as_bytes())?;
        } else {
            writer.raw_copy_file(archive.by_name(name)?)?;
        }
    }
    aliases.sort_unstable();
    aliases.dedup();
    for (original, alias) in aliases {
        writer.shallow_copy_file(original, &alias)?;
    }
    Ok(writer.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapts_missing_max_id_hairlines_and_case_mismatched_media() {
        let mut input = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            (
                "Doc/Document.xml",
                "<Document><CommonData><PageArea/></CommonData></Document>",
            ),
            (
                "Doc/Page.xml",
                r#"<Page><PathObject Boundary="1 2 3 0"/></Page>"#,
            ),
            (
                "Doc/Res.xml",
                r#"<Res BaseLoc="Res"><MediaFile>image.jpg</MediaFile></Res>"#,
            ),
            ("DOC/Res/image.jpg", "image data"),
        ] {
            input
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            input.write_all(data.as_bytes()).unwrap();
        }
        let adapted = prepare(input.finish().unwrap().into_inner()).unwrap();
        let mut output = ofd_core::OfdPackage::new(Cursor::new(adapted)).unwrap();
        assert!(output
            .read_to_string("Doc/Document.xml")
            .unwrap()
            .contains("<MaxUnitID>"));
        assert!(output
            .read_to_string("Doc/Page.xml")
            .unwrap()
            .contains("1 2 3 0.001"));
        assert_eq!(output.read("Doc/Res/image.jpg").unwrap(), b"image data");
    }
}
