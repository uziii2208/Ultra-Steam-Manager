//! Bounded LRU cache of egui GPU textures for artwork and remote images.
//!
//! UI code asks for an image through [`TextureCache::get_or_request`]; a cache
//! miss enqueues a single [`Command::LoadImage`] to Core and returns
//! [`ImageState::Loading`]. Decoded results arrive out of band and are uploaded
//! to the GPU via [`TextureCache::ingest`]. The cache never holds more than
//! `max_entries` entries (60 by default) so decoded pixel buffers cannot grow
//! without bound; evicting an entry drops its `TextureHandle`, releasing the
//! GPU texture.

use std::collections::{HashMap, VecDeque};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::app::{Command, CoreHandle};
use crate::ui::images::{DecodedImage, ImageKey, ImageSource};

/// Maximum number of images kept in the LRU cache.
pub const MAX_TEXTURES: usize = 60;

/// Maximum stored length (in characters) for a failed image's error message.
const MAX_ERROR_CHARS: usize = 160;

/// State of an image requested through the cache.
///
/// `Ready` carries a cheap clone of the texture handle; the cache keeps its own
/// handle, so dropping the returned clone does not free the texture.
#[derive(Clone)]
pub enum ImageState {
    Loading,
    Ready(TextureHandle),
    Failed,
}

impl std::fmt::Debug for ImageState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Loading => f.write_str("ImageState::Loading"),
            Self::Ready(handle) => write!(f, "ImageState::Ready({:?})", handle.id()),
            Self::Failed => f.write_str("ImageState::Failed"),
        }
    }
}

enum EntryState {
    Loading,
    Ready {
        handle: TextureHandle,
        size: (u32, u32),
    },
    Failed {
        error: String,
    },
}

struct Entry {
    state: EntryState,
}

impl Entry {
    fn public_state(&self) -> ImageState {
        match &self.state {
            EntryState::Loading => ImageState::Loading,
            EntryState::Ready { handle, .. } => ImageState::Ready(handle.clone()),
            EntryState::Failed { .. } => ImageState::Failed,
        }
    }
}

/// Bounded least-recently-used texture cache.
pub struct TextureCache {
    max_entries: usize,
    entries: HashMap<ImageKey, Entry>,
    lru: VecDeque<ImageKey>,
}

impl TextureCache {
    /// Create a cache with at most `max_entries` entries (use [`MAX_TEXTURES`]
    /// for the production default; tests may use a small bound).
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: HashMap::new(),
            lru: VecDeque::new(),
        }
    }

    /// Number of entries currently cached (including pending and failed ones).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the cache holds no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// True when `key` has an entry (loading, ready or failed).
    pub fn contains(&self, key: &ImageKey) -> bool {
        self.entries.contains_key(key)
    }

    /// Entry for `key` without touching the LRU order.
    ///
    /// **Note:** an unknown key returns [`ImageState::Loading`], because
    /// `ImageState` has no `Empty` variant. Use [`Self::contains`] (or
    /// [`Self::ready_size`] / [`Self::failed_error`]) when the caller must
    /// distinguish "not cached yet" from "request in flight".
    pub fn state(&self, key: &ImageKey) -> ImageState {
        self.entries
            .get(key)
            .map_or(ImageState::Loading, Entry::public_state)
    }

    /// Drop every cached entry, freeing all GPU textures.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.lru.clear();
    }

    /// Remove one entry and forget it, allowing a later request to refetch.
    pub fn remove(&mut self, key: &ImageKey) {
        self.entries.remove(key);
        self.lru.retain(|candidate| candidate != key);
    }

    /// Forget `key` so the next `get_or_request` enqueues a fresh fetch.
    ///
    /// This is the explicit retry path; `Loading` and `Failed` entries are
    /// otherwise never re-requested on their own.
    pub fn invalidate(&mut self, key: &ImageKey) {
        self.remove(key);
    }

    /// Mark `key` as most recently used if it is cached.
    pub fn touch(&mut self, key: &ImageKey) {
        if !self.entries.contains_key(key) {
            return;
        }
        self.lru.retain(|candidate| candidate != key);
        self.lru.push_back(key.clone());
    }

    /// Ensure `key` has a texture: return a ready handle (refreshing LRU) or
    /// enqueue a `Command::LoadImage` once and return `Loading`.
    ///
    /// Repeated calls while `Loading` or `Failed` do not send another command;
    /// call [`Self::invalidate`] first to retry a failed image.
    pub fn get_or_request(
        &mut self,
        _ctx: &egui::Context,
        key: ImageKey,
        source: ImageSource,
        max_size: (u32, u32),
        core: &CoreHandle,
    ) -> ImageState {
        if let Some(state) = self.entries.get(&key).map(Entry::public_state) {
            if matches!(state, ImageState::Ready(_)) {
                self.touch(&key);
            }
            return state;
        }

        self.insert_entry(
            key.clone(),
            Entry {
                state: EntryState::Loading,
            },
        );
        core.send(Command::LoadImage {
            key,
            source,
            max_size,
        });
        ImageState::Loading
    }

    /// Insert or replace an entry and keep it as most recently used, evicting
    /// the oldest entries until the cache is within its bound.
    fn insert_entry(&mut self, key: ImageKey, entry: Entry) {
        self.entries.insert(key.clone(), entry);
        self.lru.retain(|candidate| candidate != &key);
        self.lru.push_back(key);
        self.evict_to_bound();
    }

    fn evict_to_bound(&mut self) {
        while self.entries.len() > self.max_entries {
            let Some(oldest) = self.lru.pop_front() else {
                // Defensive: entries without LRU bookkeeping should not happen,
                // but avoid looping forever if the map and deque ever diverge.
                self.entries.clear();
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    /// Upload a decoded image (or record a failure) for `key`.
    ///
    /// On success the RGBA buffer is uploaded as an unmultiplied `ColorImage`
    /// with linear filtering. Invalid dimensions/missing pixels mark the image
    /// as failed instead of panicking. On error only a short message is kept;
    /// the failed entry holds no pixel data or texture.
    pub fn ingest(
        &mut self,
        ctx: &egui::Context,
        key: ImageKey,
        result: Result<DecodedImage, String>,
    ) {
        match result {
            Ok(image) => {
                if let Err(message) = validate_decoded(&image) {
                    self.insert_entry(
                        key,
                        Entry {
                            state: EntryState::Failed { error: message },
                        },
                    );
                    return;
                }
                let name = texture_name(&key);
                let color_image = ColorImage::from_rgba_unmultiplied(
                    [image.width as usize, image.height as usize],
                    &image.rgba,
                );
                let handle = ctx.load_texture(name, color_image, TextureOptions::LINEAR);
                let size = (image.width, image.height);
                self.insert_entry(
                    key,
                    Entry {
                        state: EntryState::Ready { handle, size },
                    },
                );
            }
            Err(err) => {
                self.insert_entry(
                    key,
                    Entry {
                        state: EntryState::Failed {
                            error: short_error(&err),
                        },
                    },
                );
            }
        }
    }
}

impl Default for TextureCache {
    fn default() -> Self {
        Self::new(MAX_TEXTURES)
    }
}

fn validate_decoded(image: &DecodedImage) -> Result<(), String> {
    if image.width == 0 || image.height == 0 {
        return Err("Kích thước ảnh không hợp lệ.".to_string());
    }
    let expected = (image.width as usize)
        .checked_mul(image.height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if expected != Some(image.rgba.len()) {
        return Err("Dữ liệu ảnh không hợp lệ.".to_string());
    }
    Ok(())
}

fn short_error(err: &str) -> String {
    let trimmed = err.trim();
    if trimmed.is_empty() {
        return "Không thể tải ảnh.".to_string();
    }
    let mut out: String = trimmed.chars().take(MAX_ERROR_CHARS).collect();
    if trimmed.chars().count() > MAX_ERROR_CHARS {
        out.push('…');
    }
    out
}

fn texture_name(key: &ImageKey) -> String {
    match key {
        ImageKey::Artwork { app_id, kind } => format!("artwork-{app_id}-{}", kind.as_str()),
        ImageKey::Remote { url_hash } => format!("remote-{url_hash:016x}"),
        ImageKey::Qr { session_id } => format!("qr-{session_id}"),
        ImageKey::CustomBackground => "custom-background".to_string(),
    }
}

/// Accessors used by tests and tooling to inspect resolved texture metadata.
impl TextureCache {
    /// Cached pixel dimensions for a ready image, if present.
    pub fn ready_size(&self, key: &ImageKey) -> Option<(u32, u32)> {
        match self.entries.get(key) {
            Some(Entry {
                state: EntryState::Ready { size, .. },
            }) => Some(*size),
            _ => None,
        }
    }

    /// Stored short error for a failed image, if present.
    pub fn failed_error(&self, key: &ImageKey) -> Option<&str> {
        match self.entries.get(key) {
            Some(Entry {
                state: EntryState::Failed { error },
            }) => Some(error.as_str()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{CoreConfig, CoreHandle};
    use crate::ui::images::{ArtKind, ImageKey, ImageSource};
    use eframe::egui::{Context, Pos2, RawInput, Rect};
    use std::sync::Arc;
    use std::time::Duration;

    fn raw_input() -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
            ..RawInput::default()
        }
    }

    fn key(name: &str) -> ImageKey {
        ImageKey::Qr {
            session_id: name.to_string(),
        }
    }

    fn decoded(width: u32, height: u32) -> DecodedImage {
        DecodedImage {
            width,
            height,
            rgba: [255u8, 0, 0, 255].repeat((width * height) as usize),
        }
    }

    fn spawn_core() -> (tempfile::TempDir, CoreHandle) {
        let dir = tempfile::tempdir().expect("tempdir");
        let core = CoreHandle::spawn(CoreConfig {
            data_dir: dir.path().to_path_buf(),
            repaint: Arc::new(|| {}),
            auto_resume: false,
            force_file_vault: true,
        });
        (dir, core)
    }

    fn shutdown_core(mut core: CoreHandle) {
        core.shutdown(Duration::from_secs(2));
    }

    fn run_frame(ctx: &Context, mut f: impl FnMut(&mut egui::Ui)) {
        let output = ctx.run_ui(raw_input(), |ui| f(ui));
        output.drop_without_applying_deltas();
    }

    #[test]
    fn lru_evicts_oldest_when_over_bound_and_touch_refreshes() {
        let ctx = Context::default();
        let mut cache = TextureCache::new(2);
        let k1 = key("one");
        let k2 = key("two");
        let k3 = key("three");

        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, k1.clone(), Ok(decoded(2, 2)));
            cache.ingest(&ctx, k2.clone(), Ok(decoded(2, 2)));
            assert_eq!(cache.len(), 2);
            assert!(cache.contains(&k1));
            assert!(cache.contains(&k2));

            // Touching k1 makes k2 the oldest entry.
            cache.touch(&k1);
            cache.ingest(&ctx, k3.clone(), Ok(decoded(2, 2)));
        });

        assert_eq!(cache.len(), 2);
        assert!(cache.contains(&k1));
        assert!(!cache.contains(&k2));
        assert!(cache.contains(&k3));

        // Without a touch, ingesting another entry evicts k1.
        run_frame(&ctx, |_ui| {
            let k4 = key("four");
            cache.ingest(&ctx, k4.clone(), Ok(decoded(2, 2)));
            assert!(cache.contains(&k4));
        });
        assert_eq!(cache.len(), 2);
        assert!(!cache.contains(&k1));
        assert!(cache.contains(&k3));
    }

    #[test]
    fn lru_remove_invalidate_and_clear_keep_bounds() {
        let ctx = Context::default();
        let mut cache = TextureCache::new(2);
        let k1 = key("one");
        let k2 = key("two");

        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, k1.clone(), Ok(decoded(1, 1)));
            cache.ingest(&ctx, k2.clone(), Ok(decoded(1, 1)));
            assert_eq!(cache.len(), 2);

            cache.remove(&k1);
            assert_eq!(cache.len(), 1);
            assert!(!cache.contains(&k1));

            cache.invalidate(&k2);
            assert_eq!(cache.len(), 0);
            assert!(cache.is_empty());

            cache.ingest(&ctx, k1.clone(), Ok(decoded(1, 1)));
            assert_eq!(cache.len(), 1);
            cache.clear();
        });
        assert_eq!(cache.len(), 0);
        assert!(cache.is_empty());
    }

    #[test]
    fn ingest_uploads_texture_and_rejects_invalid_payloads() {
        let ctx = Context::default();
        let mut cache = TextureCache::new(MAX_TEXTURES);
        let ok_key = key("ok");
        let bad_len_key = key("bad-len");
        let zero_key = key("zero");

        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, ok_key.clone(), Ok(decoded(3, 2)));
            match cache.state(&ok_key) {
                ImageState::Ready(handle) => {
                    assert_eq!(handle.resolution(), [3, 2]);
                }
                other => panic!("expected Ready, got {other:?}"),
            }
            assert_eq!(cache.ready_size(&ok_key), Some((3, 2)));

            cache.ingest(
                &ctx,
                bad_len_key.clone(),
                Ok(DecodedImage {
                    width: 2,
                    height: 2,
                    rgba: vec![0, 0, 0, 255],
                }),
            );
            assert!(matches!(cache.state(&bad_len_key), ImageState::Failed));
            assert!(cache.failed_error(&bad_len_key).is_some());

            cache.ingest(&ctx, zero_key.clone(), Ok(decoded(0, 4)));
            assert!(matches!(cache.state(&zero_key), ImageState::Failed));
        });
        assert_eq!(cache.len(), 3);
    }

    #[test]
    fn ingest_error_marks_failed_without_pixel_bytes() {
        let ctx = Context::default();
        let mut cache = TextureCache::new(MAX_TEXTURES);
        let k = key("fail");
        let long_error = "x".repeat(MAX_ERROR_CHARS + 50);

        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, k.clone(), Err(long_error.clone()));
        });

        match cache.state(&k) {
            ImageState::Failed => {}
            other => panic!("expected Failed, got {other:?}"),
        }
        assert!(cache.ready_size(&k).is_none());
        let stored = cache.failed_error(&k).expect("error stored");
        assert!(stored.chars().count() <= MAX_ERROR_CHARS + 1);
        assert!(stored.ends_with('…'));

        // Empty error gets the generic fallback message.
        let k_empty = key("empty");
        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, k_empty.clone(), Err("   ".to_string()));
        });
        assert_eq!(cache.failed_error(&k_empty), Some("Không thể tải ảnh."));
    }

    #[test]
    fn get_or_request_handles_ready_loading_failed_and_missing_core_paths() {
        let (dir, core) = spawn_core();
        let ctx = Context::default();
        let mut cache = TextureCache::new(MAX_TEXTURES);

        let ready_key = ImageKey::Artwork {
            app_id: 42,
            kind: ArtKind::Cover,
        };
        let source = ImageSource::Url("file:///not-allowed".to_string());

        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, ready_key.clone(), Ok(decoded(4, 4)));
            let state =
                cache.get_or_request(&ctx, ready_key.clone(), source.clone(), (64, 64), &core);
            match state {
                ImageState::Ready(handle) => assert_eq!(handle.resolution(), [4, 4]),
                other => panic!("expected Ready, got {other:?}"),
            }
        });

        // Missing key: first call enqueues one request and returns Loading;
        // repeated calls while Loading do not add new entries.
        let loading_key = key("loading");
        let state =
            cache.get_or_request(&ctx, loading_key.clone(), source.clone(), (64, 64), &core);
        assert!(matches!(state, ImageState::Loading));
        assert!(cache.contains(&loading_key));
        let len_after_first = cache.len();
        let state =
            cache.get_or_request(&ctx, loading_key.clone(), source.clone(), (64, 64), &core);
        assert!(matches!(state, ImageState::Loading));
        assert_eq!(cache.len(), len_after_first);

        // A failed result sticks until explicitly invalidated.
        run_frame(&ctx, |_ui| {
            cache.ingest(&ctx, loading_key.clone(), Err("boom".to_string()));
        });
        let len_after_fail = cache.len();
        let state =
            cache.get_or_request(&ctx, loading_key.clone(), source.clone(), (64, 64), &core);
        assert!(matches!(state, ImageState::Failed));
        assert_eq!(cache.len(), len_after_fail);

        // Invalidate makes the next request enqueue again (Loading).
        cache.invalidate(&loading_key);
        assert!(!cache.contains(&loading_key));
        let state = cache.get_or_request(&ctx, loading_key.clone(), source, (64, 64), &core);
        assert!(matches!(state, ImageState::Loading));
        assert!(cache.contains(&loading_key));

        shutdown_core(core);
        drop(dir);
    }

    #[test]
    fn cache_never_grows_past_bound_with_many_keys() {
        let ctx = Context::default();
        let mut cache = TextureCache::new(3);
        run_frame(&ctx, |_ui| {
            for i in 0..25 {
                cache.ingest(&ctx, key(&format!("k{i}")), Ok(decoded(1, 1)));
                assert!(cache.len() <= 3);
            }
        });
        assert_eq!(cache.len(), 3);
        // Only the three newest keys remain.
        assert!(cache.contains(&key("k22")));
        assert!(cache.contains(&key("k23")));
        assert!(cache.contains(&key("k24")));
        assert!(!cache.contains(&key("k0")));
    }

    #[test]
    fn repeated_requests_while_loading_or_failed_do_not_enqueue_extra_loads() {
        use crate::app::Event;
        use std::time::Instant;

        let (dir, core) = spawn_core();
        let ctx = Context::default();
        let mut cache = TextureCache::new(MAX_TEXTURES);
        let k = key("no-duplicate-requests");
        let source = ImageSource::Url("file:///not-allowed".to_string());

        // Three calls while Loading must produce exactly one LoadImage command
        // (each command results in one ImageLoaded event from Core).
        for _ in 0..3 {
            let state = cache.get_or_request(&ctx, k.clone(), source.clone(), (64, 64), &core);
            assert!(matches!(state, ImageState::Loading));
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut loaded_events = 0usize;
        loop {
            for event in core.drain_events() {
                if matches!(
                    event,
                    Event::ImageLoaded { key, result: Err(_) } if key == k
                ) {
                    loaded_events += 1;
                }
            }
            if loaded_events > 0 || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(80));
        for event in core.drain_events() {
            if matches!(
                event,
                Event::ImageLoaded { key, result: Err(_) } if key == k
            ) {
                loaded_events += 1;
            }
        }
        assert_eq!(loaded_events, 1, "duplicate LoadImage commands were sent");

        // After a failed ingest, repeated calls return Failed without sending
        // any new LoadImage command.
        run_frame(&ctx, |_| {
            cache.ingest(&ctx, k.clone(), Err("boom".to_string()));
        });
        for _ in 0..4 {
            let state = cache.get_or_request(&ctx, k.clone(), source.clone(), (64, 64), &core);
            assert!(matches!(state, ImageState::Failed));
        }
        std::thread::sleep(Duration::from_millis(100));
        let extra_events: Vec<Event> = core.drain_events();
        assert!(
            !extra_events.iter().any(|event| matches!(
                event,
                Event::ImageLoaded { key, .. } if *key == k
            )),
            "unexpected ImageLoaded after Failed"
        );
        assert_eq!(cache.len(), 1);

        shutdown_core(core);
        drop(dir);
    }
}
