use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use gpui::{AssetSource, RenderImage, SharedString};
use image::Frame;
use smallvec::SmallVec;
use std::{borrow::Cow, sync::Arc};

const HEADER_ICON: &[u8] = include_bytes!("../assets/icons/128x128.png");
const AURORA_LOGO_SVG: &[u8] = include_bytes!("../assets/aurora.svg");
const SUPPORT_WECHAT_JPG: &[u8] = include_bytes!("../assets/support/IMG_2816.JPG");
const SUPPORT_ALIPAY_JPG: &[u8] = include_bytes!("../assets/support/IMG_2817.JPG");

// Original SVGs from @phosphor-icons/core 2.1.1, Regular weight.
macro_rules! phosphor_regular_icons {
    ($($name:literal),+ $(,)?) => {
        &[$((
            concat!("icons/phosphor-regular/", $name, ".svg"),
            include_bytes!(concat!("../assets/icons/phosphor-regular/", $name, ".svg")) as &[u8],
        )),+]
    };
}

const PHOSPHOR_REGULAR_ICONS: &[(&str, &[u8])] = phosphor_regular_icons![
    "arrow-clockwise",
    "arrow-up",
    "book-open-text",
    "caret-down",
    "chats-circle",
    "corners-in",
    "corners-out",
    "cursor-text",
    "floppy-disk",
    "folder-open",
    "gear-six",
    "highlighter",
    "magnifying-glass",
    "minus",
    "note-pencil",
    "notebook",
    "plus",
    "robot",
    "selection",
    "sidebar-simple",
    "sign-in",
    "spinner-gap",
    "stop",
    "text-underline",
    "trash",
    "x",
];

// Window control glyphs copied from the system GTK icon theme (Colloid), so
// the Linux headerbar buttons match the native look. gpui renders SVGs as a
// single-color mask tinted by `text_color`, so only the shape matters here;
// the color follows the app theme just as GTK tints its symbolic icons.
const WINDOW_CONTROL_ICONS: &[(&str, &[u8])] = &[
    (
        "icons/window-controls/window-minimize.svg",
        include_bytes!("../assets/icons/window-controls/window-minimize.svg") as &[u8],
    ),
    (
        "icons/window-controls/window-maximize.svg",
        include_bytes!("../assets/icons/window-controls/window-maximize.svg") as &[u8],
    ),
    (
        "icons/window-controls/window-restore.svg",
        include_bytes!("../assets/icons/window-controls/window-restore.svg") as &[u8],
    ),
    (
        "icons/window-controls/window-close.svg",
        include_bytes!("../assets/icons/window-controls/window-close.svg") as &[u8],
    ),
];

/// Embedded application assets, Phosphor Regular icons and gpui-component icons.
pub struct AuroraAssets;

impl AssetSource for AuroraAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let path = path.trim_start_matches('/');
        match path {
            "icons/128x128.png" => Ok(Some(Cow::Borrowed(HEADER_ICON))),
            "aurora.svg" => Ok(Some(Cow::Borrowed(AURORA_LOGO_SVG))),
            "support/IMG_2816.JPG" => Ok(Some(Cow::Borrowed(SUPPORT_WECHAT_JPG))),
            "support/IMG_2817.JPG" => Ok(Some(Cow::Borrowed(SUPPORT_ALIPAY_JPG))),
            _ => match WINDOW_CONTROL_ICONS.iter().find(|(name, _)| *name == path) {
                Some((_, bytes)) => Ok(Some(Cow::Borrowed(*bytes))),
                None => match PHOSPHOR_REGULAR_ICONS.iter().find(|(name, _)| *name == path) {
                    Some((_, bytes)) => Ok(Some(Cow::Borrowed(*bytes))),
                    None => gpui_component_assets::Assets.load(path),
                },
            },
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = gpui_component_assets::Assets.list(path).unwrap_or_default();
        if matches!(path.trim_end_matches('/'), "" | "." | "icons") {
            items.push("icons/128x128.png".into());
        }
        if path.is_empty() || path == "." {
            items.push("aurora.svg".into());
            items.push("support/IMG_2816.JPG".into());
            items.push("support/IMG_2817.JPG".into());
        }
        if matches!(
            path.trim_end_matches('/'),
            "" | "." | "icons" | "icons/phosphor-regular"
        ) {
            items.extend(PHOSPHOR_REGULAR_ICONS.iter().map(|(path, _)| (*path).into()));
        }
        if matches!(
            path.trim_end_matches('/'),
            "" | "." | "icons" | "icons/window-controls"
        ) {
            items.extend(WINDOW_CONTROL_ICONS.iter().map(|(path, _)| (*path).into()));
        }
        Ok(items)
    }
}

/// Decodes raw PNG/JPEG/WebP bytes into a GPUI `RenderImage` (BGRA8888).
pub fn decode_bytes_to_render_image(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut rgba = image::load_from_memory(bytes).ok()?.into_rgba8();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(SmallVec::from_elem(
        Frame::new(rgba),
        1,
    ))))
}

/// Decodes a `data:image/...;base64,...` URL (or raw base64 string) into a GPUI `RenderImage`.
pub fn decode_data_url_to_render_image(data_url: &str) -> Option<Arc<RenderImage>> {
    let raw_b64 = data_url
        .split_once(',')
        .map(|(_, b)| b)
        .unwrap_or(data_url);
    let bytes = BASE64.decode(raw_b64.trim()).ok()?;
    decode_bytes_to_render_image(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_phosphor_and_bundled_icons() {
        let assets = AuroraAssets;
        for &(icon, bytes) in PHOSPHOR_REGULAR_ICONS {
            assert_eq!(assets.load(icon).unwrap().as_deref(), Some(bytes));
        }
        for &(icon, bytes) in WINDOW_CONTROL_ICONS {
            assert_eq!(assets.load(icon).unwrap().as_deref(), Some(bytes));
        }
        for bundled in [
            "icons/chevron-left.svg",
            "icons/chevron-right.svg",
            "icons/close.svg",
        ] {
            let loaded = assets.load(bundled).unwrap();
            assert!(loaded.is_some(), "missing bundled icon {bundled}");
        }
        for dir in ["icons", "icons/phosphor-regular"] {
            let icon_list = assets.list(dir).unwrap();
            for &(icon, _) in PHOSPHOR_REGULAR_ICONS {
                assert!(icon_list.iter().any(|item| item.as_ref() == icon));
            }
        }
    }
}
