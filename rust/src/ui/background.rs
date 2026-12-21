//! Custom background image import, resolution and loading.
//!
//! Imported wallpapers are decoded into RGBA, resized to fit within
//! 1920×1080 and written atomically as PNG to `data_dir/custom-background.png`.
//! Preferences store the resulting `file:<path>` reference. Legacy
//! `data:image/...;base64,...` values are still accepted (bounded to 16 MiB).

use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};

use crate::ui::images::{decode_resized_rgba, DecodedImage, MAX_IMAGE_BYTES};

/// File name of the optimized custom background inside the data directory.
pub const BACKGROUND_FILE_NAME: &str = "custom-background.png";
/// Largest decoded custom background (1920×1080 display box).
pub const MAX_BACKGROUND_WIDTH: u32 = 1920;
pub const MAX_BACKGROUND_HEIGHT: u32 = 1080;
/// Upper bound for a source image file read from disk before decoding (64 MiB).
const MAX_BACKGROUND_SOURCE_BYTES: usize = 64 * 1024 * 1024;

/// Open a native file picker filtered to supported image formats.
///
/// Returns `None` when the user cancels or when no desktop portal/file dialog
/// implementation is available.
pub fn pick_background_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Image", &["png", "jpg", "jpeg", "webp"])
        .pick_file()
}

/// Decode `src`, resize it to fit inside 1920×1080 and atomically store it as
/// PNG at `data_dir/custom-background.png`.
///
/// Returns the preference value `file:<absolute path>` on success.
pub fn process_background_file(src: &Path, data_dir: &Path) -> Result<String, String> {
    let bytes =
        read_source_file(src, false)?.ok_or_else(|| "Không thể đọc tệp ảnh nền.".to_string())?;
    let decoded = decode_resized_rgba(&bytes, (MAX_BACKGROUND_WIDTH, MAX_BACKGROUND_HEIGHT))?;

    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            &decoded.rgba,
            decoded.width,
            decoded.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|err| format!("Không thể mã hóa ảnh nền: {err}"))?;

    std::fs::create_dir_all(data_dir)
        .map_err(|err| format!("Không thể tạo thư mục dữ liệu: {err}"))?;
    let target_dir = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let target = target_dir.join(BACKGROUND_FILE_NAME);
    let tmp = target.with_file_name(format!("{BACKGROUND_FILE_NAME}.tmp"));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&png)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &target)?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Không thể lưu ảnh nền: {err}"));
    }

    Ok(format!("file:{}", target.display()))
}

/// Resolve a background preference into the file path it refers to.
///
/// Supports `file:<path>` (relative paths are resolved against `data_dir`).
/// Legacy `data:` URLs have no filesystem path and return `None`.
pub fn resolve_background_path(pref: Option<&str>, data_dir: &Path) -> Option<PathBuf> {
    let pref = pref?.trim();
    let raw = pref.strip_prefix("file:")?.trim();
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(data_dir.join(path))
    }
}

/// Load the configured background as a decoded RGBA image.
///
/// * `None` / blank preference → `Ok(None)`
/// * `file:<path>` missing → `Ok(None)`
/// * `file:<path>` corrupt or unreadable → `Err`
/// * legacy `data:image/...;base64,...` → decoded (16 MiB limit) or `Err`
pub fn load_background(
    pref: Option<&str>,
    data_dir: &Path,
) -> Result<Option<DecodedImage>, String> {
    let Some(pref) = pref.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };

    if pref.starts_with("file:") {
        let raw = pref.strip_prefix("file:").unwrap_or_default().trim();
        if raw.is_empty() {
            return Err("Đường dẫn ảnh nền không hợp lệ.".to_string());
        }
        let Some(path) = resolve_background_path(Some(pref), data_dir) else {
            return Err("Đường dẫn ảnh nền không hợp lệ.".to_string());
        };
        let Some(bytes) = read_source_file(&path, true)? else {
            return Ok(None);
        };
        let decoded = decode_resized_rgba(&bytes, (MAX_BACKGROUND_WIDTH, MAX_BACKGROUND_HEIGHT))?;
        return Ok(Some(decoded));
    }

    if pref.starts_with("data:") {
        let bytes = decode_legacy_data_url(pref)?;
        let decoded = decode_resized_rgba(&bytes, (MAX_BACKGROUND_WIDTH, MAX_BACKGROUND_HEIGHT))?;
        return Ok(Some(decoded));
    }

    Err("Định dạng ảnh nền không được hỗ trợ.".to_string())
}

/// Read at most `max_bytes` from `reader` without ever consuming unbounded
/// input (a `File`/`take` guard limits the read to `max_bytes + 1` bytes).
fn read_limited<R: Read>(reader: R, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut limited = reader.take(max_bytes as u64 + 1);
    let mut bytes = Vec::new();
    limited
        .read_to_end(&mut bytes)
        .map_err(|err| format!("Không thể đọc tệp ảnh nền: {err}"))?;
    if bytes.len() > max_bytes {
        return Err("Tệp ảnh nền quá lớn.".to_string());
    }
    Ok(bytes)
}

/// Open a regular file with bounded reads.
///
/// Rejects non-regular files (device nodes such as `/dev/zero`, FIFOs,
/// directories) before opening them, enforces `MAX_BACKGROUND_SOURCE_BYTES`
/// twice (stat + opened descriptor) and reads through a `take` guard so a
/// growing or unbounded source can never hang or OOM the UI thread.
fn read_source_file(path: &Path, missing_ok: bool) -> Result<Option<Vec<u8>>, String> {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if missing_ok && err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("Không thể đọc tệp ảnh nền: {err}")),
    };
    if !metadata.is_file() {
        return Err("Đường dẫn ảnh nền không phải tệp hợp lệ.".to_string());
    }
    if metadata.len() > MAX_BACKGROUND_SOURCE_BYTES as u64 {
        return Err("Tệp ảnh nền quá lớn.".to_string());
    }
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if missing_ok && err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("Không thể đọc tệp ảnh nền: {err}")),
    };
    let opened = file
        .metadata()
        .map_err(|err| format!("Không thể đọc thông tin tệp ảnh nền: {err}"))?;
    if !opened.is_file() {
        return Err("Đường dẫn ảnh nền không phải tệp hợp lệ.".to_string());
    }
    if opened.len() > MAX_BACKGROUND_SOURCE_BYTES as u64 {
        return Err("Tệp ảnh nền quá lớn.".to_string());
    }
    read_limited(file, MAX_BACKGROUND_SOURCE_BYTES).map(Some)
}

fn decode_legacy_data_url(pref: &str) -> Result<Vec<u8>, String> {
    let Some((header, payload)) = pref.split_once(',') else {
        return Err("URL dữ liệu ảnh nền không hợp lệ.".to_string());
    };
    let header_lower = header.to_ascii_lowercase();
    if !header_lower.starts_with("data:image/") || !header_lower.ends_with(";base64") {
        return Err("URL dữ liệu ảnh nền không được hỗ trợ.".to_string());
    }
    let payload = payload.trim();
    if payload.is_empty() {
        return Err("Dữ liệu ảnh nền rỗng.".to_string());
    }
    let max_encoded = MAX_IMAGE_BYTES
        .saturating_mul(4)
        .div_ceil(3)
        .saturating_add(8);
    if payload.len() > max_encoded {
        return Err("Ảnh nền vượt quá giới hạn 16 MiB.".to_string());
    }
    let decoded = STANDARD
        .decode(payload)
        .map_err(|_| "Dữ liệu base64 ảnh nền không hợp lệ.".to_string())?;
    if decoded.len() > MAX_IMAGE_BYTES {
        return Err("Ảnh nền vượt quá giới hạn 16 MiB.".to_string());
    }
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, RgbaImage};
    use std::io::Cursor;

    fn encode_png(width: u32, height: u32) -> Vec<u8> {
        let mut image = RgbaImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = image::Rgba([(x % 251) as u8, (y % 251) as u8, 120, 255]);
        }
        let mut cursor = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image)
            .write_to(&mut cursor, ImageFormat::Png)
            .expect("encode png");
        cursor.into_inner()
    }

    #[test]
    fn process_background_file_writes_resized_png_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("source.png");
        // Wider than 1920 so the resize path is exercised (3840×20 → 1920×10).
        std::fs::write(&source, encode_png(3840, 20)).expect("write source");

        let data_dir = dir.path().join("data");
        let pref = process_background_file(&source, &data_dir).expect("process background");
        assert!(pref.starts_with("file:"), "pref was {pref}");

        let target = data_dir.join(BACKGROUND_FILE_NAME);
        assert!(target.is_file());
        let tmp = data_dir.join(format!("{BACKGROUND_FILE_NAME}.tmp"));
        assert!(!tmp.exists(), "temporary file must be renamed away");

        let written = std::fs::read(&target).expect("read target");
        assert!(written.starts_with(b"\x89PNG\r\n\x1a\n"));
        let dimensions = image::ImageReader::new(Cursor::new(&written))
            .with_guessed_format()
            .expect("guess format")
            .into_dimensions()
            .expect("read dimensions");
        assert!(dimensions.0 <= MAX_BACKGROUND_WIDTH);
        assert!(dimensions.1 <= MAX_BACKGROUND_HEIGHT);
        assert_eq!(dimensions, (1920, 10));

        let resolved = resolve_background_path(Some(&pref), &data_dir).expect("resolve path");
        assert_eq!(
            resolved,
            std::fs::canonicalize(&target).expect("canonical target")
        );

        let loaded = load_background(Some(&pref), &data_dir)
            .expect("load background")
            .expect("background present");
        assert_eq!((loaded.width, loaded.height), (1920, 10));
        assert_eq!(
            loaded.rgba.len(),
            (loaded.width as usize) * (loaded.height as usize) * 4
        );
    }

    #[test]
    fn process_background_file_rejects_corrupt_source_without_creating_target() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("broken.png");
        std::fs::write(&source, b"not an image").expect("write corrupt source");
        let data_dir = dir.path().join("data");

        assert!(process_background_file(&source, &data_dir).is_err());
        assert!(!data_dir.join(BACKGROUND_FILE_NAME).exists());
        assert!(!data_dir
            .join(format!("{BACKGROUND_FILE_NAME}.tmp"))
            .exists());
        assert!(process_background_file(&dir.path().join("missing.png"), &data_dir).is_err());
    }

    #[test]
    fn load_background_handles_none_missing_and_corrupt_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(load_background(None, dir.path()).expect("none").is_none());
        assert!(load_background(Some("   "), dir.path())
            .expect("blank")
            .is_none());

        let missing_pref = format!("file:{}", dir.path().join("missing.png").display());
        assert!(load_background(Some(&missing_pref), dir.path())
            .expect("missing file")
            .is_none());

        let corrupt = dir.path().join("corrupt.png");
        std::fs::write(&corrupt, b"definitely not a png").expect("write corrupt");
        let corrupt_pref = format!("file:{}", corrupt.display());
        assert!(load_background(Some(&corrupt_pref), dir.path()).is_err());

        assert!(load_background(Some("file:"), dir.path()).is_err());
        assert!(load_background(Some("https://example.com/bg.png"), dir.path()).is_err());
    }

    #[test]
    fn load_background_supports_legacy_base64_data_url() {
        let dir = tempfile::tempdir().expect("tempdir");
        let png = encode_png(8, 6);
        let encoded = STANDARD.encode(&png);
        let pref = format!("data:image/png;base64,{encoded}");

        let loaded = load_background(Some(&pref), dir.path())
            .expect("decode legacy")
            .expect("image present");
        assert_eq!((loaded.width, loaded.height), (8, 6));
        assert_eq!(loaded.rgba.len(), 8 * 6 * 4);

        // JPEG mime header is accepted as long as the payload decodes.
        let webp_pref = format!("data:image/webp;base64,{encoded}");
        assert!(load_background(Some(&webp_pref), dir.path())
            .expect("decode webp header")
            .is_some());

        assert!(load_background(Some("data:image/png;base64,!!!"), dir.path()).is_err());
        assert!(load_background(Some("data:text/plain;base64,AAAA"), dir.path()).is_err());
        assert!(load_background(Some("data:image/png,notbase64"), dir.path()).is_err());
        assert!(load_background(Some("data:image/png;base64,"), dir.path()).is_err());
        // Valid base64 but not an image.
        assert!(load_background(Some("data:image/png;base64,AAAA"), dir.path()).is_err());
    }

    #[test]
    fn bounded_reader_rejects_unbounded_stream_without_reading_forever() {
        assert!(read_limited(std::io::repeat(b'x'), 32).is_err());
        let exact = read_limited(Cursor::new(vec![7u8; 32]), 32).expect("exact limit ok");
        assert_eq!(exact.len(), 32);
        assert!(read_limited(Cursor::new(vec![7u8; 33]), 32).is_err());
    }

    #[test]
    fn load_background_rejects_oversized_sparse_and_non_regular_files() {
        let dir = tempfile::tempdir().expect("tempdir");

        // Sparse file larger than the 64 MiB guard must be rejected from
        // metadata without reading its contents.
        let sparse = dir.path().join("sparse.png");
        let file = std::fs::File::create(&sparse).expect("create sparse");
        file.set_len(MAX_BACKGROUND_SOURCE_BYTES as u64 + 1)
            .expect("set sparse length");
        drop(file);
        let sparse_pref = format!("file:{}", sparse.display());
        assert!(load_background(Some(&sparse_pref), dir.path()).is_err());
        assert!(process_background_file(&sparse, dir.path()).is_err());

        // Device nodes / FIFOs are rejected before opening (so /dev/zero can
        // never hang or allocate without bound).
        if Path::new("/dev/zero").exists() {
            assert!(load_background(Some("file:/dev/zero"), dir.path()).is_err());
            assert!(process_background_file(Path::new("/dev/zero"), dir.path()).is_err());
        }
        assert!(
            load_background(Some(&format!("file:{}", dir.path().display())), dir.path()).is_err()
        );
    }

    #[test]
    fn resolve_background_path_only_resolves_file_references() {
        let dir = Path::new("/tmp/usm-test-data");
        assert_eq!(resolve_background_path(None, dir), None);
        assert_eq!(resolve_background_path(Some(""), dir), None);
        assert_eq!(
            resolve_background_path(Some("data:image/png;base64,AAAA"), dir),
            None
        );
        assert_eq!(resolve_background_path(Some("file:"), dir), None);
        assert_eq!(
            resolve_background_path(Some("file:/abs/bg.png"), dir),
            Some(PathBuf::from("/abs/bg.png"))
        );
        assert_eq!(
            resolve_background_path(Some("file:rel/bg.png"), dir),
            Some(dir.join("rel/bg.png"))
        );
    }
}
