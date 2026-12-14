use crate::{config::app_data_dir, pdf_engine::NormRect};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};
use tempfile::NamedTempFile;

const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HighlightColor {
    Yellow,
    Green,
    Blue,
    Pink,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum AnnotationKind {
    Highlight { color: HighlightColor },
    Underline,
    Strikethrough,
    Note { text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "snake_case")]
pub(crate) enum AnnotationAnchor {
    Pdf {
        page: usize,
        rects: Vec<NormRect>,
    },
    Epub {
        chapter: usize,
        block: usize,
        start: usize,
        end: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Annotation {
    pub anchor: AnnotationAnchor,
    pub quote: String,
    pub kind: AnnotationKind,
}

#[derive(Serialize, Deserialize)]
struct AnnotationFile {
    version: u32,
    annotations: Vec<Annotation>,
}

pub(crate) struct AnnotationBook {
    path: PathBuf,
    pub items: Vec<Annotation>,
    saved: Vec<Annotation>,
    pub load_error: Option<String>,
}

impl AnnotationBook {
    pub fn open(fingerprint: &str) -> Self {
        Self::read(
            app_data_dir()
                .join("annotations")
                .join(format!("{fingerprint}.json")),
        )
    }

    fn read(path: PathBuf) -> Self {
        let result = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<AnnotationFile>(&bytes)
                .map_err(|error| error.to_string())
                .and_then(|file| {
                    if file.version == FORMAT_VERSION {
                        Ok(file.annotations)
                    } else {
                        Err(format!("不支持的批注格式版本 {}", file.version))
                    }
                }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.to_string()),
        };
        let (saved, load_error) = match result {
            Ok(items) => (items, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        Self {
            path,
            items: saved.clone(),
            saved,
            load_error,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.items != self.saved
    }

    pub fn save(&mut self) -> Result<(), String> {
        if let Some(error) = &self.load_error {
            return Err(format!("原有批注无法读取：{error}"));
        }
        if !self.is_dirty() {
            return Ok(());
        }
        let dir = self
            .path
            .parent()
            .expect("annotation file has a parent directory");
        fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        let mut temp = NamedTempFile::new_in(dir).map_err(|error| error.to_string())?;
        let file = AnnotationFile {
            version: FORMAT_VERSION,
            annotations: self.items.clone(),
        };
        serde_json::to_writer_pretty(&mut temp, &file).map_err(|error| error.to_string())?;
        temp.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        temp.persist(&self.path)
            .map_err(|error| error.to_string())?;
        self.saved = file.annotations;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_pdf_and_epub_annotations_and_overwrites_after_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("annotations").join("document.json");
        let mut book = AnnotationBook::read(path.clone());
        assert!(!book.is_dirty());
        book.items.push(Annotation {
            anchor: AnnotationAnchor::Pdf {
                page: 2,
                rects: vec![NormRect {
                    x: 0.1,
                    y: 0.2,
                    w: 0.3,
                    h: 0.04,
                }],
            },
            quote: "PDF 文本".into(),
            kind: AnnotationKind::Highlight {
                color: HighlightColor::Green,
            },
        });
        book.items.push(Annotation {
            anchor: AnnotationAnchor::Epub {
                chapter: 0,
                block: 1,
                start: 0,
                end: 6,
            },
            quote: "文本".into(),
            kind: AnnotationKind::Note {
                text: "这里需要回读。".into(),
            },
        });
        assert!(book.is_dirty());
        book.save().unwrap();
        assert_eq!(AnnotationBook::read(path.clone()).items, book.items);
        assert!(!book.is_dirty());
        book.items.clear();
        book.save().unwrap();
        assert!(AnnotationBook::read(path).items.is_empty());
    }

    #[test]
    fn an_unreadable_batch_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("document.json");
        fs::write(&path, b"broken JSON").unwrap();
        let mut book = AnnotationBook::read(path.clone());
        assert!(book.load_error.is_some());
        assert!(book.save().is_err());
        assert_eq!(fs::read(path).unwrap(), b"broken JSON");
    }
}
