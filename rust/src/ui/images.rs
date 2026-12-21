//! Image keys, bounded fetching, decoding/resizing and QR rendering.
//!
//! Decoding always caps the source dimensions before allocating the full
//! bitmap, and resizes down to the caller's display box while preserving the
//! aspect ratio (never upscaling).

use std::io::Cursor;
use std::sync::OnceLock;
use std::time::Duration;

use qrcode::{Color, QrCode};

use crate::services::http::USER_AGENT_VALUE;

/// Maximum accepted source width/height (pixels) before decoding.
pub const MAX_IMAGE_DIMENSION: u32 = 8192;
/// Maximum accepted source pixel count before decoding (64 megapixels).
pub const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// Default upper bound for fetched image bodies (16 MiB).
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// HTTP timeout for image requests.
pub const IMAGE_FETCH_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum QR output side length in pixels (guards against huge scale values).
const MAX_QR_SIDE_PX: u64 = 4096;
const QR_QUIET_ZONE_MODULES: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ArtKind {
    Cover,
    Header,
    Hero,
}

impl ArtKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Header => "header",
            Self::Hero => "hero",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ImageKey {
    Artwork { app_id: i32, kind: ArtKind },
    Remote { url_hash: u64 },
    Qr { session_id: String },
    CustomBackground,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    Url(String),
    Artwork { app_id: i32, kind: ArtKind },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Stable 64-bit FNV-1a hash for URL-keyed remote images.
pub fn url_hash(url: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    let mut hash = OFFSET_BASIS;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Validate that a URL uses only `http://` or `https://` and has a host.
pub fn validate_http_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("URL ảnh rỗng.".to_string());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("URL ảnh không hợp lệ.".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &trimmed["https://".len()..]
    } else if lower.starts_with("http://") {
        &trimmed["http://".len()..]
    } else {
        return Err("Chỉ hỗ trợ tải ảnh qua giao thức http hoặc https.".to_string());
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() {
        return Err("URL ảnh thiếu tên máy chủ.".to_string());
    }
    Ok(trimmed)
}

fn image_http_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT_VALUE)
            .timeout(IMAGE_FETCH_TIMEOUT)
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|_| "Không thể khởi tạo HTTP client cho ảnh.".to_string())
    });
    client.as_ref().map_err(Clone::clone)
}

fn map_fetch_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "Hết thời gian tải ảnh.".to_string()
    } else if err.is_connect() {
        "Không thể kết nối tới máy chủ ảnh.".to_string()
    } else {
        // Deliberately avoid formatting `err` directly: reqwest includes the
        // full URL in its Display output, which may contain query tokens.
        "Không thể tải ảnh.".to_string()
    }
}

/// Fetch an image over http/https with a bounded body and a 15 second timeout.
///
/// The URL is never included in returned error messages.
pub async fn fetch_image_bytes(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let url = validate_http_url(url)?;
    let client = image_http_client()?;
    let mut response = client
        .get(url)
        .timeout(IMAGE_FETCH_TIMEOUT)
        .send()
        .await
        .map_err(|err| map_fetch_error(&err))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "Máy chủ ảnh trả về mã lỗi HTTP {}.",
            status.as_u16()
        ));
    }
    if let Some(length) = response.content_length() {
        if length > max_bytes as u64 {
            return Err("Ảnh vượt quá giới hạn dung lượng cho phép.".to_string());
        }
    }

    let mut out = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| map_fetch_error(&err))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err("Ảnh vượt quá giới hạn dung lượng cho phép.".to_string());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn open_reader(bytes: &[u8]) -> Result<image::ImageReader<Cursor<&[u8]>>, String> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "Không thể nhận dạng định dạng ảnh.".to_string())
}

/// Decode an image and resize it (preserving aspect ratio, never upscaling) to
/// fit inside `max_size`, returning RGBA8 pixel data.
pub fn decode_resized_rgba(bytes: &[u8], max_size: (u32, u32)) -> Result<DecodedImage, String> {
    if bytes.is_empty() {
        return Err("Dữ liệu ảnh rỗng.".to_string());
    }
    if max_size.0 == 0 || max_size.1 == 0 {
        return Err("Kích thước ảnh đích không hợp lệ.".to_string());
    }

    let (width, height) = open_reader(bytes)?
        .into_dimensions()
        .map_err(|_| "Không thể đọc kích thước ảnh.".to_string())?;
    if width == 0 || height == 0 {
        return Err("Kích thước ảnh không hợp lệ.".to_string());
    }
    if width > MAX_IMAGE_DIMENSION
        || height > MAX_IMAGE_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err("Ảnh có kích thước quá lớn.".to_string());
    }

    let image = open_reader(bytes)?
        .decode()
        .map_err(|_| "Không thể giải mã ảnh.".to_string())?;
    let resized = if image.width() > max_size.0 || image.height() > max_size.1 {
        image.thumbnail(max_size.0, max_size.1)
    } else {
        image
    };
    let rgba = resized.to_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    Ok(DecodedImage {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

/// Render a QR code URL into an RGBA image with a 4-module white quiet zone.
pub fn render_qr_rgba(url: &str, scale: u32) -> Result<DecodedImage, String> {
    if url.trim().is_empty() {
        return Err("URL tạo mã QR rỗng.".to_string());
    }
    if scale == 0 {
        return Err("Tỉ lệ mã QR phải lớn hơn 0.".to_string());
    }
    let code = QrCode::new(url.as_bytes())
        .map_err(|_| "Không thể tạo mã QR cho nội dung này.".to_string())?;
    let modules = code.width();
    let total_modules = modules
        .checked_add(QR_QUIET_ZONE_MODULES * 2)
        .ok_or_else(|| "Kích thước mã QR quá lớn.".to_string())?;
    let side_px = (total_modules as u64)
        .checked_mul(u64::from(scale))
        .ok_or_else(|| "Kích thước mã QR quá lớn.".to_string())?;
    if side_px == 0 || side_px > MAX_QR_SIDE_PX {
        return Err("Kích thước mã QR quá lớn.".to_string());
    }
    let side = side_px as usize;
    let colors = code.into_colors();
    if colors.len() != modules * modules {
        return Err("Dữ liệu mã QR không hợp lệ.".to_string());
    }

    let mut rgba = vec![255u8; side * side * 4];
    let scale_px = scale as usize;
    for my in 0..modules {
        for mx in 0..modules {
            if colors[my * modules + mx] != Color::Dark {
                continue;
            }
            let x0 = (mx + QR_QUIET_ZONE_MODULES) * scale_px;
            let y0 = (my + QR_QUIET_ZONE_MODULES) * scale_px;
            for dy in 0..scale_px {
                let row = (y0 + dy) * side;
                for dx in 0..scale_px {
                    let idx = (row + x0 + dx) * 4;
                    rgba[idx] = 0;
                    rgba[idx + 1] = 0;
                    rgba[idx + 2] = 0;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    Ok(DecodedImage {
        width: side as u32,
        height: side as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, RgbaImage};

    fn encode_png(image: DynamicImage) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        image
            .write_to(&mut cursor, ImageFormat::Png)
            .expect("encode png");
        cursor.into_inner()
    }

    #[test]
    fn url_hash_is_deterministic_fnv1a() {
        assert_eq!(url_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(
            url_hash("https://example.com/a"),
            url_hash("https://example.com/a")
        );
        assert_ne!(
            url_hash("https://example.com/a"),
            url_hash("https://example.com/b")
        );
    }

    #[test]
    fn decode_png_1x1_keeps_pixel_and_dimensions() {
        let img =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, image::Rgba([10, 20, 30, 255])));
        let bytes = encode_png(img);
        let decoded = decode_resized_rgba(&bytes, (100, 100)).expect("decode 1x1");
        assert_eq!(decoded.width, 1);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.rgba, vec![10, 20, 30, 255]);
    }

    #[test]
    fn decode_png_4x2_resizes_with_aspect_within_max() {
        let mut buffer = RgbaImage::new(4, 2);
        for (x, y, pixel) in buffer.enumerate_pixels_mut() {
            *pixel = image::Rgba([x as u8 * 10, y as u8 * 20, 0, 255]);
        }
        let bytes = encode_png(DynamicImage::ImageRgba8(buffer));
        let decoded = decode_resized_rgba(&bytes, (2, 2)).expect("decode 4x2");
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.rgba.len(), 2 * 4);

        // Already within bounds: never upscaled.
        let original = decode_resized_rgba(&bytes, (10, 10)).expect("decode 4x2 no upscale");
        assert_eq!((original.width, original.height), (4, 2));
    }

    #[test]
    fn decode_corrupt_bytes_returns_err() {
        assert!(decode_resized_rgba(b"", (64, 64)).is_err());
        assert!(decode_resized_rgba(b"not an image at all", (64, 64)).is_err());
        assert!(decode_resized_rgba(&[0x89, b'P', b'N', b'G', 0, 1, 2, 3], (64, 64)).is_err());
        let img =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255])));
        let bytes = encode_png(img);
        assert!(decode_resized_rgba(&bytes, (0, 10)).is_err());
    }

    #[test]
    fn decode_oversized_dimensions_returns_err() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            MAX_IMAGE_DIMENSION + 1,
            1,
            image::Rgba([0, 0, 0, 255]),
        ));
        let bytes = encode_png(img);
        assert!(decode_resized_rgba(&bytes, (64, 64)).is_err());
    }

    #[test]
    fn render_qr_rgba_has_square_pixels_and_white_quiet_border() {
        let image = render_qr_rgba("https://example.com", 4).expect("render qr");
        assert_eq!(image.width, image.height);
        assert!(image.width >= (21 + 8) * 4);
        assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);

        let side = image.width as usize;
        let quiet_px = QR_QUIET_ZONE_MODULES * 4;
        // Top quiet border is fully white and opaque.
        for y in 0..quiet_px {
            for x in 0..side {
                let idx = (y * side + x) * 4;
                assert_eq!(&image.rgba[idx..idx + 4], &[255, 255, 255, 255]);
            }
        }
        // Left quiet border is fully white and opaque.
        for x in 0..quiet_px {
            for y in 0..side {
                let idx = (y * side + x) * 4;
                assert_eq!(&image.rgba[idx..idx + 4], &[255, 255, 255, 255]);
            }
        }
        // At least one dark module exists.
        assert!(image.rgba.chunks_exact(4).any(|px| px == [0, 0, 0, 255]));
    }

    #[test]
    fn render_qr_rgba_rejects_empty_huge_and_zero_scale() {
        assert!(render_qr_rgba("", 4).is_err());
        assert!(render_qr_rgba("   ", 4).is_err());
        let huge_url = "a".repeat(10_000);
        assert!(render_qr_rgba(&huge_url, 4).is_err());
        assert!(render_qr_rgba("https://example.com", 0).is_err());
        assert!(render_qr_rgba("https://example.com", 100_000).is_err());
    }

    #[tokio::test]
    async fn fetch_image_bytes_rejects_non_http_schemes_without_network() {
        assert!(fetch_image_bytes("", 1024).await.is_err());
        assert!(fetch_image_bytes("file:///etc/passwd", 1024).await.is_err());
        assert!(fetch_image_bytes("ftp://example.com/a.png", 1024)
            .await
            .is_err());
        assert!(fetch_image_bytes("data:image/png;base64,AAAA", 1024)
            .await
            .is_err());
        assert!(fetch_image_bytes("http://", 1024).await.is_err());
        assert!(fetch_image_bytes("https:///missing-host", 1024)
            .await
            .is_err());
        assert!(fetch_image_bytes("http://example.com/a b.png", 1024)
            .await
            .is_err());
    }
}
