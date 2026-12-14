use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use gpui::{AssetSource, RenderImage, SharedString};
use image::Frame;
use smallvec::SmallVec;
use std::{borrow::Cow, sync::Arc};

const AURORA_LOGO_SVG: &[u8] = include_bytes!("../../public/aurora.svg");
const SUPPORT_WECHAT_JPG: &[u8] = include_bytes!("../../public/support/IMG_2816.JPG");
const SUPPORT_ALIPAY_JPG: &[u8] = include_bytes!("../../public/support/IMG_2817.JPG");

/// Embedded application assets plus gpui-component's bundled SVG icon set.
pub struct AuroraAssets;

impl AssetSource for AuroraAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path.trim_start_matches('/') {
            "aurora.svg" => Ok(Some(Cow::Borrowed(AURORA_LOGO_SVG))),
            "support/IMG_2816.JPG" => Ok(Some(Cow::Borrowed(SUPPORT_WECHAT_JPG))),
            "support/IMG_2817.JPG" => Ok(Some(Cow::Borrowed(SUPPORT_ALIPAY_JPG))),
            _ => gpui_component_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = gpui_component_assets::Assets.list(path).unwrap_or_default();
        if path.is_empty() || path == "." {
            items.push("aurora.svg".into());
            items.push("support/IMG_2816.JPG".into());
            items.push("support/IMG_2817.JPG".into());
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
