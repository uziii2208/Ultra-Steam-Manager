//! CPU ambient background painter.
//!
//! Ports the visual direction of the 10 signature WebGL scenes in
//! `src/theme/ambientShaders.ts` to an egui [`Painter`]. Each scene is
//! approximated with layered background gradients, a few translucent blobs and
//! a bounded number of particles/shapes (no per-pixel loops), so the full-screen
//! background stays cheap on CPU/iGPUs and works headlessly in tests.
//!
//! The clock is pause-aware: [`AmbientAnimator::update`] only advances time
//! while [`decide_repaint`] says the ambient canvas is painting, and resets the
//! clock baseline while paused so resuming never jumps forward.

use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, Vec2};

use crate::ui::theme::{AmbientShaderId, ThemeId};

/// Maximum number of particles carried by a [`SceneParams`] snapshot.
pub const MAX_PARTICLES: usize = 24;

/// Duration of the repeating animation cycle before the clock wraps.
const CLOCK_WRAP_SECS: f32 = 14_400.0;
/// Largest real-time delta applied in a single update (guards against jumps
/// after the process is suspended or the window is moved between monitors).
const MAX_FRAME_DT: f32 = 0.1;

/// Runtime configuration for the ambient background.
#[derive(Debug, Clone)]
pub struct AmbientConfig {
    pub theme: ThemeId,
    pub shader: Option<AmbientShaderId>,
    pub intensity: f32,
    pub fps: u32,
    pub interactive: bool,
    pub force_motion: bool,
    pub has_custom_background: bool,
}

impl Default for AmbientConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::Default,
            shader: None,
            intensity: 0.9,
            fps: 30,
            interactive: true,
            force_motion: false,
            has_custom_background: false,
        }
    }
}

/// Window/lifecycle gating flags supplied by the shell each frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct AmbientGating {
    pub focused: bool,
    pub minimized: bool,
    pub hidden: bool,
}

/// Whether the ambient canvas should repaint this frame and at what cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmbientDecision {
    StaticNoRepaint,
    Paint { repaint_after: Duration },
}

fn effective_fps(fps: u32) -> u32 {
    match fps {
        24 | 30 | 60 => fps,
        _ => 30,
    }
}

/// Decide whether the ambient painter should animate.
///
/// Painting only happens when an animated shader is active, there is no custom
/// background, the window is neither minimized nor hidden, and the window is
/// focused (or `force_motion` keeps it alive while unfocused).
pub fn decide_repaint(cfg: &AmbientConfig, gating: AmbientGating) -> AmbientDecision {
    let painting = cfg.shader.is_some()
        && !cfg.has_custom_background
        && !gating.minimized
        && !gating.hidden
        && (gating.focused || cfg.force_motion);
    if painting {
        let fps = effective_fps(cfg.fps);
        AmbientDecision::Paint {
            repaint_after: Duration::from_secs_f32(1.0 / fps as f32),
        }
    } else {
        AmbientDecision::StaticNoRepaint
    }
}

/// Pause-aware animation clock and smoothed pointer.
///
/// Pointer coordinates are normalized to `0..=1` with **y pointing up** (the
/// same convention as the WebGL `u_mouse` uniform): `(0, 0)` is bottom-left,
/// `(1, 1)` is top-right. Raw pointer input is accepted in screen pixels
/// (origin top-left) and normalized against `viewport_size`.
#[derive(Debug, Clone)]
pub struct AmbientAnimator {
    /// Accumulated animation time in seconds (0..14400).
    pub time: f32,
    /// Last normalized target pointer (`0..=1`, y-up).
    pub last_mouse: Vec2,
    /// Smoothed pointer output (`0..=1`, y-up).
    pub pointer_smooth: Vec2,
    last_tick: Option<Instant>,
}

impl Default for AmbientAnimator {
    fn default() -> Self {
        Self {
            time: 0.0,
            last_mouse: Vec2::splat(0.5),
            pointer_smooth: Vec2::splat(0.5),
            last_tick: None,
        }
    }
}

impl AmbientAnimator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset clock and pointer state (call when the theme or custom background
    /// changes so the new scene starts cleanly).
    pub fn reset_clock(&mut self) {
        self.time = 0.0;
        self.last_mouse = Vec2::splat(0.5);
        self.pointer_smooth = Vec2::splat(0.5);
        self.last_tick = None;
    }

    /// Advance the animator for one frame.
    ///
    /// Returns `Some(repaint_after)` while painting and `None` when static or
    /// paused. Time only advances by the real elapsed duration while painting,
    /// clamped to [`MAX_FRAME_DT`]; pausing drops the baseline instant so the
    /// clock resumes without a jump. The first painted frame advances by `0`.
    pub fn update(
        &mut self,
        cfg: &AmbientConfig,
        gating: AmbientGating,
        now: Instant,
        raw_pointer: Option<Vec2>,
        viewport_size: Vec2,
    ) -> Option<Duration> {
        let AmbientDecision::Paint { repaint_after } = decide_repaint(cfg, gating) else {
            self.last_tick = None;
            return None;
        };

        let dt = self
            .last_tick
            .map(|last| {
                now.saturating_duration_since(last)
                    .as_secs_f32()
                    .clamp(0.0, MAX_FRAME_DT)
            })
            .unwrap_or(0.0);
        self.last_tick = Some(now);
        self.time = (self.time + dt).rem_euclid(CLOCK_WRAP_SECS);

        let target = if cfg.interactive {
            if let Some(raw) = raw_pointer {
                if let Some(normalized) = normalize_pointer(raw, viewport_size) {
                    self.last_mouse = normalized;
                }
            }
            self.last_mouse
        } else {
            Vec2::splat(0.5)
        };

        let alpha = if dt > 0.0 {
            (1.0 - 0.9_f32.powf(dt * 60.0)).clamp(0.0, 0.5)
        } else {
            0.1
        };
        self.pointer_smooth = Vec2::new(
            lerp_clamped(self.pointer_smooth.x, target.x, alpha),
            lerp_clamped(self.pointer_smooth.y, target.y, alpha),
        );

        Some(repaint_after)
    }
}

fn normalize_pointer(raw: Vec2, viewport_size: Vec2) -> Option<Vec2> {
    if !raw.x.is_finite() || !raw.y.is_finite() {
        return None;
    }
    if !viewport_size.x.is_finite()
        || !viewport_size.y.is_finite()
        || viewport_size.x <= 0.0
        || viewport_size.y <= 0.0
    {
        return None;
    }
    Some(Vec2::new(
        (raw.x / viewport_size.x).clamp(0.0, 1.0),
        (1.0 - raw.y / viewport_size.y).clamp(0.0, 1.0),
    ))
}

fn lerp_clamped(from: f32, to: f32, alpha: f32) -> f32 {
    let value = from + (to - from) * alpha;
    clamp01(value)
}

/// One bounded scene particle (normalized position, y-up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    /// Normalized position in `0..=1` (y-up).
    pub pos: Vec2,
    /// Relative radius (multiplied by the shortest rect side at paint time).
    pub size: f32,
    /// Opacity in `0..=1`; already multiplied by intensity.
    pub alpha: f32,
    /// Scene-specific visual style: 0 dot/star, 1 flake, 2 petal, 3 spark, 4 bubble.
    pub kind: u8,
    /// Per-particle twinkle/rotation phase in `0..=1`.
    pub phase: f32,
}

impl Default for Particle {
    fn default() -> Self {
        Self {
            pos: Vec2::splat(0.5),
            size: 0.0,
            alpha: 0.0,
            kind: 0,
            phase: 0.0,
        }
    }
}

/// Pure, deterministic snapshot of one ambient scene at time `t`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneParams {
    pub shader: AmbientShaderId,
    /// Sanitized clock time in seconds.
    pub t: f32,
    /// Clamped emissive intensity in `0..=1`.
    pub intensity: f32,
    /// Sanitized pointer in `0..=1` (y-up).
    pub pointer: Vec2,
    /// Background gradient top color (sRGB channels in `0..=1`).
    pub bg_top: [f32; 3],
    /// Background gradient bottom color (sRGB channels in `0..=1`).
    pub bg_bottom: [f32; 3],
    /// Primary glow/accent base color (unscaled by intensity).
    pub glow: [f32; 3],
    /// Secondary accent base color (unscaled by intensity).
    pub accent: [f32; 3],
    /// Primary emissive color; scaled by intensity (all zero at intensity 0).
    pub emissive: [f32; 3],
    /// Secondary emissive color; scaled by intensity (all zero at intensity 0).
    pub emissive_secondary: [f32; 3],
    /// Scene phase derived from `t`.
    pub phase: f32,
    /// Slow oscillation in `0..=1`.
    pub wave: f32,
    /// Faster oscillation in `0..=1`.
    pub pulse: f32,
    /// Scrolling grid offset in `0..=1`.
    pub grid_offset: f32,
    /// Scene horizon/focal height in `0..=1` (y-up).
    pub horizon: f32,
    /// Pointer parallax offset in `-1..=1` on each axis.
    pub parallax: Vec2,
    /// Focal glow position in `0..=1` (y-up), shifted by parallax.
    pub glow_pos: Vec2,
    /// Number of valid entries at the front of [`Self::particles`].
    pub particle_count: usize,
    pub particles: [Particle; MAX_PARTICLES],
}

#[derive(Debug, Clone, Copy)]
enum Drift {
    Rise,
    Fall,
    Twinkle,
    Sway,
}

struct SceneBase {
    bg_top: [f32; 3],
    bg_bottom: [f32; 3],
    glow: [f32; 3],
    accent: [f32; 3],
    horizon: f32,
    speed: f32,
    focal: Vec2,
    kind: u8,
    drift: Drift,
    particle_count: usize,
}

fn scene_base(shader: AmbientShaderId) -> SceneBase {
    match shader {
        AmbientShaderId::SonMai => SceneBase {
            bg_top: [0.016, 0.005, 0.007],
            bg_bottom: [0.11, 0.016, 0.013],
            glow: [0.95, 0.70, 0.26],
            accent: [0.52, 0.085, 0.04],
            horizon: 0.45,
            speed: 0.07,
            focal: Vec2::new(0.55, 0.55),
            kind: 1,
            drift: Drift::Fall,
            particle_count: 22,
        },
        AmbientShaderId::HaLong => SceneBase {
            bg_top: [0.006, 0.016, 0.04],
            bg_bottom: [0.028, 0.085, 0.10],
            glow: [0.05, 0.85, 0.74],
            accent: [0.78, 0.96, 0.92],
            horizon: 0.33,
            speed: 0.12,
            focal: Vec2::new(0.74, 0.79),
            kind: 0,
            drift: Drift::Twinkle,
            particle_count: 20,
        },
        AmbientShaderId::Aurora => SceneBase {
            bg_top: [0.004, 0.012, 0.03],
            bg_bottom: [0.012, 0.035, 0.06],
            glow: [0.14, 1.0, 0.55],
            accent: [0.58, 0.16, 0.78],
            horizon: 0.48,
            speed: 0.15,
            focal: Vec2::new(0.5, 0.58),
            kind: 0,
            drift: Drift::Twinkle,
            particle_count: 22,
        },
        AmbientShaderId::Synthwave => SceneBase {
            bg_top: [0.02, 0.01, 0.06],
            bg_bottom: [0.20, 0.03, 0.20],
            glow: [1.0, 0.14, 0.55],
            accent: [1.0, 0.82, 0.25],
            horizon: 0.38,
            speed: 0.20,
            focal: Vec2::new(0.5, 0.55),
            kind: 0,
            drift: Drift::Twinkle,
            particle_count: 16,
        },
        AmbientShaderId::Nebula => SceneBase {
            bg_top: [0.006, 0.005, 0.02],
            bg_bottom: [0.06, 0.045, 0.16],
            glow: [0.95, 0.5, 0.75],
            accent: [0.4, 0.85, 1.0],
            horizon: 0.5,
            speed: 0.04,
            focal: Vec2::new(0.55, 0.55),
            kind: 0,
            drift: Drift::Twinkle,
            particle_count: 24,
        },
        AmbientShaderId::Ember => SceneBase {
            bg_top: [0.008, 0.004, 0.006],
            bg_bottom: [0.05, 0.012, 0.006],
            glow: [1.0, 0.42, 0.05],
            accent: [1.0, 0.75, 0.3],
            horizon: 0.32,
            speed: 0.25,
            focal: Vec2::new(0.5, 0.18),
            kind: 3,
            drift: Drift::Rise,
            particle_count: 22,
        },
        AmbientShaderId::Abyss => SceneBase {
            bg_top: [0.02, 0.085, 0.14],
            bg_bottom: [0.002, 0.01, 0.025],
            glow: [0.2, 0.75, 0.85],
            accent: [0.3, 0.9, 1.0],
            horizon: 0.82,
            speed: 0.18,
            focal: Vec2::new(0.5, 0.82),
            kind: 4,
            drift: Drift::Rise,
            particle_count: 20,
        },
        AmbientShaderId::Sakura => SceneBase {
            bg_top: [0.02, 0.012, 0.03],
            bg_bottom: [0.065, 0.026, 0.06],
            glow: [1.0, 0.84, 0.92],
            accent: [0.92, 0.42, 0.62],
            horizon: 0.78,
            speed: 0.16,
            focal: Vec2::new(0.24, 0.78),
            kind: 2,
            drift: Drift::Fall,
            particle_count: 22,
        },
        AmbientShaderId::Circuit => SceneBase {
            bg_top: [0.004, 0.03, 0.022],
            bg_bottom: [0.006, 0.018, 0.014],
            glow: [0.2, 1.0, 0.6],
            accent: [0.2, 0.9, 1.0],
            horizon: 0.5,
            speed: 0.35,
            focal: Vec2::new(0.5, 0.5),
            kind: 0,
            drift: Drift::Sway,
            particle_count: 18,
        },
        AmbientShaderId::Luxe => SceneBase {
            bg_top: [0.02, 0.018, 0.016],
            bg_bottom: [0.008, 0.007, 0.006],
            glow: [0.95, 0.75, 0.38],
            accent: [0.78, 0.58, 0.26],
            horizon: 0.5,
            speed: 0.12,
            focal: Vec2::new(0.5, 0.55),
            kind: 0,
            drift: Drift::Sway,
            particle_count: 20,
        },
    }
}

fn clamp01(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn sanitize_intensity(intensity: f32) -> f32 {
    if intensity.is_finite() {
        intensity.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn sanitize_pointer(pointer: Vec2) -> Vec2 {
    let axis = |value: f32| {
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.5
        }
    };
    Vec2::new(axis(pointer.x), axis(pointer.y))
}

fn sanitize_rgb(rgb: [f32; 3]) -> [f32; 3] {
    [clamp01(rgb[0]), clamp01(rgb[1]), clamp01(rgb[2])]
}

fn scale_rgb(rgb: [f32; 3], scale: f32) -> [f32; 3] {
    let scale = if scale.is_finite() {
        scale.max(0.0)
    } else {
        0.0
    };
    [
        clamp01(rgb[0] * scale),
        clamp01(rgb[1] * scale),
        clamp01(rgb[2] * scale),
    ]
}

fn mix_rgb(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    let k = clamp01(k);
    let a = sanitize_rgb(a);
    let b = sanitize_rgb(b);
    [
        clamp01(a[0] + (b[0] - a[0]) * k),
        clamp01(a[1] + (b[1] - a[1]) * k),
        clamp01(a[2] + (b[2] - a[2]) * k),
    ]
}

fn rgb_color(rgb: [f32; 3], alpha: f32) -> Color32 {
    let channel = |value: f32| (clamp01(value) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(
        channel(rgb[0]),
        channel(rgb[1]),
        channel(rgb[2]),
        channel(alpha),
    )
}

fn screen(rect: Rect, x: f32, y: f32) -> Pos2 {
    let x = if x.is_finite() { x } else { 0.5 };
    let y = if y.is_finite() { y } else { 0.5 };
    Pos2::new(
        rect.min.x + rect.width() * x,
        rect.min.y + rect.height() * (1.0 - y),
    )
}

fn screen_vec(rect: Rect, p: Vec2) -> Pos2 {
    screen(rect, p.x, p.y)
}

/// Deterministic 0..1 hash for particle generation.
fn hash01(seed: u32, index: u32) -> f32 {
    let mut x = seed
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add(index.wrapping_mul(0x85EB_CA6B))
        .wrapping_add(0xC2B2_AE35);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    ((x >> 8) as f32) / 16_777_216.0
}

/// Pure math for one of the 10 ambient scenes.
///
/// Deterministic for identical inputs; `t` and `intensity` are sanitized,
/// `intensity` is clamped to `0..=1` and only scales the emissive fields,
/// `pointer` is clamped to `0..=1`, and every color channel is finite in
/// `0..=1`.
pub fn scene_params(shader: AmbientShaderId, t: f32, intensity: f32, pointer: Vec2) -> SceneParams {
    let t = if t.is_finite() {
        t.rem_euclid(CLOCK_WRAP_SECS)
    } else {
        0.0
    };
    let intensity = sanitize_intensity(intensity);
    let pointer = sanitize_pointer(pointer);
    let base = scene_base(shader);
    let seed = shader as u32 + 1;
    let seed_f = seed as f32;

    let parallax = Vec2::new(pointer.x * 2.0 - 1.0, pointer.y * 2.0 - 1.0);
    let wave = clamp01(0.5 + 0.5 * (t * (0.35 + base.speed * 0.2) + seed_f * 0.7).sin());
    let pulse = clamp01(
        0.5 + 0.5
            * (t * (0.9 + base.speed * 0.5) + pointer.x * 2.0 + pointer.y * 1.5 + seed_f).sin(),
    );
    let phase = (t * (0.2 + base.speed * 0.4) + seed_f * 0.7).rem_euclid(TAU);
    let grid_offset = (t * (0.1 + base.speed * 0.3) + pointer.x * 0.1).rem_euclid(1.0);

    let bg_top = sanitize_rgb(base.bg_top);
    let bg_bottom = sanitize_rgb(base.bg_bottom);
    let glow = sanitize_rgb(base.glow);
    let accent = sanitize_rgb(base.accent);
    let emissive = scale_rgb(glow, intensity * (0.55 + 0.45 * wave));
    let emissive_secondary = scale_rgb(accent, intensity * (0.4 + 0.6 * pulse));

    let glow_pos = Vec2::new(
        clamp01(base.focal.x + parallax.x * 0.055),
        clamp01(base.focal.y + parallax.y * 0.045),
    );
    let horizon = clamp01(base.horizon);

    let mut particles = [Particle::default(); MAX_PARTICLES];
    let count = base.particle_count.min(MAX_PARTICLES);
    for (i, slot) in particles.iter_mut().take(count).enumerate() {
        let fi = i as u32;
        let h1 = hash01(seed, fi * 4 + 1);
        let h2 = hash01(seed, fi * 4 + 2);
        let h3 = hash01(seed, fi * 4 + 3);
        let h4 = hash01(seed, fi * 4 + 4);
        let speed = 0.6 + h2 * 1.2;
        let depth = 0.35 + h4 * 0.65;
        let (x0, y0) = (h1, h3);

        let pos = match base.drift {
            Drift::Rise => {
                let x = x0
                    + (t * base.speed * 0.15 * speed + fi as f32).sin() * 0.03
                    + parallax.x * 0.02 * depth;
                let y = y0 + t * (0.015 + 0.04 * speed) * (0.5 + base.speed);
                Vec2::new(x.rem_euclid(1.0), y.rem_euclid(1.0))
            }
            Drift::Fall => {
                let x = x0
                    + t * base.speed * 0.12 * speed
                    + (t * 0.5 + fi as f32).sin() * 0.04
                    + parallax.x * 0.025 * depth;
                let y = y0 - t * (0.018 + 0.03 * speed) * (0.6 + base.speed);
                Vec2::new(x.rem_euclid(1.0), y.rem_euclid(1.0))
            }
            Drift::Twinkle => {
                let x =
                    x0 + parallax.x * 0.01 * depth + (t * 0.1 * speed + fi as f32).sin() * 0.006;
                let y = y0
                    + parallax.y * 0.01 * depth
                    + (t * 0.08 * speed + fi as f32 * 1.7).cos() * 0.006;
                Vec2::new(x.rem_euclid(1.0), y.rem_euclid(1.0))
            }
            Drift::Sway => {
                let x = x0 + t * base.speed * 0.18 * speed + parallax.x * 0.02 * depth;
                let y = y0
                    + (t * base.speed * 0.7 * speed + fi as f32).sin() * 0.025
                    + parallax.y * 0.015 * depth;
                Vec2::new(x.rem_euclid(1.0), clamp01(y))
            }
        };

        let twinkle = 0.55 + 0.45 * (t * (0.8 + h4 * 1.6) + h1 * 40.0).sin();
        let alpha = clamp01(intensity * (0.35 + 0.65 * h4) * twinkle);
        let size = match base.kind {
            1 => 0.006 + 0.012 * h2,
            2 => 0.010 + 0.010 * h2,
            3 => 0.003 + 0.006 * h2,
            4 => 0.006 + 0.010 * h2,
            _ => 0.002 + 0.004 * h2,
        };
        *slot = Particle {
            pos: Vec2::new(clamp01(pos.x), clamp01(pos.y)),
            size,
            alpha,
            kind: base.kind,
            phase: clamp01(h1),
        };
    }

    SceneParams {
        shader,
        t,
        intensity,
        pointer,
        bg_top,
        bg_bottom,
        glow,
        accent,
        emissive,
        emissive_secondary,
        phase,
        wave,
        pulse,
        grid_offset,
        horizon,
        parallax,
        glow_pos,
        particle_count: count,
        particles,
    }
}

fn paint_gradient(painter: &Painter, rect: Rect, params: &SceneParams) {
    const BANDS: usize = 8;
    for i in 0..BANDS {
        let t0 = i as f32 / BANDS as f32;
        let t1 = (i + 1) as f32 / BANDS as f32;
        let color = mix_rgb(params.bg_bottom, params.bg_top, (t0 + t1) * 0.5);
        let y_top = rect.top() + rect.height() * (1.0 - t1);
        let y_bottom = rect.top() + rect.height() * (1.0 - t0);
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), y_top),
                Pos2::new(rect.right(), y_bottom),
            ),
            0.0,
            rgb_color(color, 1.0),
        );
    }
}

fn paint_glow(
    painter: &Painter,
    rect: Rect,
    params: &SceneParams,
    radius_frac: f32,
    strength: f32,
) {
    if params.intensity <= 0.0 {
        return;
    }
    let center = screen_vec(rect, params.glow_pos);
    let unit = rect.width().min(rect.height());
    let layers = [(1.0_f32, 0.05_f32), (0.62, 0.08), (0.32, 0.12)];
    for (i, (scale, alpha)) in layers.into_iter().enumerate() {
        let color = if i == 1 { params.accent } else { params.glow };
        let opacity = alpha * strength * params.intensity * (0.55 + 0.45 * params.pulse);
        painter.circle_filled(
            center,
            (unit * radius_frac * scale).max(1.0),
            rgb_color(color, opacity),
        );
    }
}

fn paint_particles(painter: &Painter, rect: Rect, params: &SceneParams) {
    if params.intensity <= 0.0 {
        return;
    }
    let unit = rect.width().min(rect.height());
    let count = params.particle_count.min(MAX_PARTICLES);
    for particle in params.particles.iter().take(count) {
        if particle.alpha <= 0.004 {
            continue;
        }
        let center = screen_vec(rect, particle.pos);
        let radius = (particle.size * unit * 0.55).clamp(0.7, 8.0);
        let base_color = match particle.kind {
            1 => params.glow,
            2 => mix_rgb(params.glow, params.accent, 0.45),
            3 => mix_rgb(params.glow, params.accent, 0.3 + 0.4 * particle.phase),
            4 => params.accent,
            _ => params.glow,
        };
        painter.circle_filled(center, radius, rgb_color(base_color, particle.alpha * 0.9));
        if particle.kind == 4 {
            painter.circle_stroke(
                center,
                radius * 1.9,
                Stroke::new(1.0, rgb_color(params.accent, particle.alpha * 0.35)),
            );
        }
    }
}

fn polyline(painter: &Painter, rect: Rect, points: &[(f32, f32)], color: Color32, width: f32) {
    if points.len() < 2 {
        return;
    }
    let mut pts = Vec::with_capacity(points.len());
    for &(x, y) in points {
        pts.push(screen(rect, x, y));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(width.max(0.5), color)));
}

fn paint_son_mai(painter: &Painter, rect: Rect, p: &SceneParams) {
    for i in 0..4 {
        let fi = i as f32;
        let shift = (p.t * (0.015 + fi * 0.008) + fi * 0.27).rem_euclid(1.0) * 1.3 - 0.2;
        let wobble = (p.t * 0.22 + fi * 1.3).sin() * 0.06;
        let color = mix_rgb(p.glow, p.accent, 0.4);
        let poly = vec![
            screen(rect, shift, 0.0),
            screen(rect, shift + 0.20, 0.0),
            screen(rect, shift + 0.30 + wobble, 1.0),
            screen(rect, shift + 0.08 + wobble, 1.0),
        ];
        painter.add(egui::Shape::convex_polygon(
            poly,
            rgb_color(color, 0.06 + 0.02 * p.wave),
            Stroke::NONE,
        ));
    }
    paint_glow(painter, rect, p, 0.42, 1.1);
    let c = screen_vec(rect, p.glow_pos);
    let w = rect.width();
    let streak = rgb_color([1.0, 0.8, 0.58], 0.14 * p.intensity * (0.5 + 0.5 * p.pulse));
    painter.line_segment(
        [
            Pos2::new(c.x - w * 0.14, c.y + rect.height() * 0.05),
            Pos2::new(c.x + w * 0.10, c.y - rect.height() * 0.04),
        ],
        Stroke::new((rect.height() * 0.012).max(1.0), streak),
    );
    paint_particles(painter, rect, p);
}

fn paint_ha_long(painter: &Painter, rect: Rect, p: &SceneParams) {
    paint_particles(painter, rect, p);
    let horizon = p.horizon;
    let water_bottom = [0.008_f32, 0.032, 0.042];
    let water_top = [0.024_f32, 0.084, 0.092];
    for i in 0..4 {
        let t0 = i as f32 / 4.0;
        let t1 = (i + 1) as f32 / 4.0;
        let y_top = screen(rect, 0.0, horizon * t1).y;
        let y_bottom = screen(rect, 0.0, horizon * t0).y;
        let color = mix_rgb(water_bottom, water_top, (t0 + t1) * 0.5);
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), y_top),
                Pos2::new(rect.right(), y_bottom),
            ),
            0.0,
            rgb_color(color, 1.0),
        );
    }

    let moon_x = 0.74 + p.parallax.x * 0.015;
    let moon = screen(rect, moon_x, 0.79);
    let moon_radius = (rect.height() * 0.052).max(2.0);
    for (scale, alpha) in [(3.6_f32, 0.05_f32), (2.2, 0.08)] {
        painter.circle_filled(
            moon,
            moon_radius * scale,
            rgb_color(p.glow, alpha * p.intensity * (0.6 + 0.4 * p.pulse)),
        );
    }
    painter.circle_filled(moon, moon_radius, rgb_color([0.78, 0.96, 0.92], 0.9));

    for k in 0..3 {
        let fk = k as f32;
        let base_y = horizon + 0.04;
        let height_amp = 0.34 - fk * 0.085;
        let color = mix_rgb([0.045, 0.12, 0.135], [0.006, 0.02, 0.026], fk * 0.5);
        for peak in 0..3 {
            let fp = peak as f32;
            let xc = (fp * 0.38
                + fk * 0.17
                + p.t * 0.004 * (fk + 1.0)
                + p.parallax.x * 0.03 * (0.25 + fk * 0.45))
                .rem_euclid(1.3)
                - 0.15;
            let peak_h = height_amp * (0.55 + 0.45 * (fp * 1.7 + fk * 2.1).sin().abs());
            let half_w = 0.16 + 0.04 * fp;
            let left = screen(rect, xc - half_w, base_y);
            let top = screen(rect, xc, base_y + peak_h);
            let right = screen(rect, xc + half_w, base_y);
            let bottom = screen(rect, xc, horizon - 0.02);
            let poly = vec![left, top, right, bottom];
            painter.add(egui::Shape::convex_polygon(
                poly,
                rgb_color(color, 1.0),
                Stroke::NONE,
            ));
            let rim = rgb_color(
                p.glow,
                0.16 * p.intensity * (0.6 + 0.4 * p.wave) * (1.0 - fk * 0.22),
            );
            painter.line_segment([left, top], Stroke::new(1.0, rim));
            painter.line_segment([top, right], Stroke::new(1.0, rim));
        }
    }

    let hy = screen(rect, 0.0, horizon).y;
    painter.line_segment(
        [Pos2::new(rect.left(), hy), Pos2::new(rect.right(), hy)],
        Stroke::new(1.5, rgb_color(p.glow, 0.28 * p.intensity)),
    );

    for i in 0..4 {
        let fi = i as f32;
        let gy = horizon - 0.025 - fi * 0.028;
        let half = 0.025 + fi * 0.014;
        let wobble = (p.t * 0.9 + fi * 1.7).sin() * 0.02;
        let cx = moon_x + wobble;
        painter.line_segment(
            [screen(rect, cx - half, gy), screen(rect, cx + half, gy)],
            Stroke::new(
                1.0,
                rgb_color(
                    [0.6, 0.92, 0.86],
                    (0.42 - fi * 0.08) * p.intensity * (0.5 + 0.5 * p.pulse),
                ),
            ),
        );
    }

    if p.intensity > 0.0 {
        for i in 0..8 {
            let fi = i as f32;
            let x = (hash01(91, i as u32) + (p.t * 0.02 + fi * 0.13).sin() * 0.03).rem_euclid(1.0);
            let y = (hash01(92, i as u32) * 0.30).max(0.02);
            let alpha =
                (0.25 + 0.35 * p.wave) * p.intensity * (0.5 + 0.5 * (p.t * 1.3 + fi * 1.9).sin());
            let radius = (rect.width().min(rect.height()) * (0.004 + 0.004 * hash01(93, i as u32)))
                .clamp(1.0, 4.0);
            painter.circle_filled(screen(rect, x, y), radius, rgb_color(p.glow, alpha));
        }
    }
}

fn paint_aurora(painter: &Painter, rect: Rect, p: &SceneParams) {
    paint_particles(painter, rect, p);
    let colors = [
        [0.14_f32, 1.0, 0.55],
        [0.05, 0.62, 0.78],
        [0.58, 0.16, 0.78],
    ];
    for k in 0..3 {
        let fk = k as f32;
        for (layer, color) in colors.iter().enumerate() {
            let fl = layer as f32;
            let mut pts = Vec::with_capacity(9);
            for xi in 0..=8 {
                let x = xi as f32 / 8.0;
                let px = x + p.parallax.x * (0.04 + fk * 0.02);
                let base = 0.48
                    + fk * 0.09
                    + 0.08
                        * (px * (1.3 + fk * 0.4) * PI + p.phase * (0.45 + fk * 0.2) + fk * 2.0)
                            .sin()
                    + 0.06 * (px * 2.6 + p.phase * 0.6 + fk * 3.0).sin();
                let y = base - 0.015 - fl * 0.055;
                pts.push((px.clamp(-0.05, 1.05), y));
            }
            let alpha = (0.22 - fl * 0.055) * p.intensity * (0.55 + 0.45 * p.wave);
            let width = 2.5 + fl * 2.5;
            polyline(painter, rect, &pts, rgb_color(*color, alpha), width);
        }
    }
    if p.intensity > 0.0 {
        for i in 0..5 {
            let fi = i as f32;
            let x = (fi * 0.21 + 0.07 + p.parallax.x * 0.05).rem_euclid(1.0);
            let top_y = 0.72 + 0.05 * (p.phase + fi).sin();
            let bottom_y = 0.40 + 0.06 * (p.phase * 0.7 + fi * 1.4).sin();
            painter.line_segment(
                [screen(rect, x, top_y), screen(rect, x + 0.01, bottom_y)],
                Stroke::new(1.0, rgb_color(colors[0], 0.14 * p.intensity * p.pulse)),
            );
        }
    }
    let ridge_points = [
        (0.0_f32, 0.14_f32),
        (0.20, 0.19),
        (0.42, 0.13),
        (0.65, 0.175),
        (0.84, 0.12),
        (1.0, 0.16),
    ];
    for pair in ridge_points.windows(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        let poly = vec![
            screen(rect, x0, 0.0),
            screen(rect, x1, 0.0),
            screen(rect, x1, y1),
            screen(rect, x0, y0),
        ];
        painter.add(egui::Shape::convex_polygon(
            poly,
            rgb_color([0.016, 0.04, 0.055], 1.0),
            Stroke::NONE,
        ));
        let rim = rgb_color([0.45, 1.0, 0.72], 0.16 * p.intensity * (0.5 + 0.5 * p.wave));
        painter.line_segment(
            [screen(rect, x0, y0), screen(rect, x1, y1)],
            Stroke::new(1.2, rim),
        );
    }
}

fn paint_synthwave(painter: &Painter, rect: Rect, p: &SceneParams) {
    paint_particles(painter, rect, p);
    let horizon = p.horizon;
    for i in 0..3 {
        let t0 = i as f32 / 3.0;
        let t1 = (i + 1) as f32 / 3.0;
        let y_top = screen(rect, 0.0, horizon * t1).y;
        let y_bottom = screen(rect, 0.0, horizon * t0).y;
        let color = mix_rgb([0.03, 0.0, 0.06], [0.08, 0.015, 0.12], (t0 + t1) * 0.5);
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), y_top),
                Pos2::new(rect.right(), y_bottom),
            ),
            0.0,
            rgb_color(color, 1.0),
        );
    }

    let sun_x = 0.5 + p.parallax.x * 0.06;
    let sun_y = horizon + 0.17 + p.parallax.y * 0.035;
    let sun = screen(rect, sun_x, sun_y);
    let sun_r = rect.height() * 0.20;
    for (scale, alpha) in [(1.55_f32, 0.08_f32), (1.18, 0.14)] {
        painter.circle_filled(
            sun,
            sun_r * scale,
            rgb_color(p.glow, alpha * p.intensity * (0.6 + 0.4 * p.pulse)),
        );
    }
    let sun_color = mix_rgb([1.0, 0.14, 0.55], [1.0, 0.82, 0.25], p.wave);
    painter.circle_filled(sun, sun_r, rgb_color(sun_color, 0.88));
    for i in 0..6 {
        let fi = i as f32;
        let frac = 0.30 + 0.66 * ((fi + p.grid_offset) / 6.0).rem_euclid(1.0);
        let dy = frac * sun_r;
        let half = (sun_r * sun_r - dy * dy).max(0.0).sqrt();
        let y = sun.y + dy;
        let bar = Rect::from_min_max(
            Pos2::new(sun.x - half, y - 1.4),
            Pos2::new(sun.x + half, y + 1.4),
        );
        painter.rect_filled(
            bar,
            0.0,
            rgb_color(mix_rgb(p.bg_top, p.bg_bottom, 0.25), 0.92),
        );
    }

    let mut ridge = Vec::with_capacity(11);
    for i in 0..=10 {
        let x = i as f32 / 10.0;
        let raw = 0.5 + 0.5 * (x * 9.0 + p.parallax.x * 0.7 + 1.3).sin();
        let mh = horizon + 0.13 * raw.powf(1.6) + 0.025 * (x * 31.0 + p.t * 0.1).sin();
        ridge.push((x, mh));
    }
    polyline(
        painter,
        rect,
        &ridge,
        rgb_color(mix_rgb(p.glow, p.accent, 0.55), 0.38 * p.intensity),
        1.5,
    );

    let vanish = screen(rect, 0.5, horizon);
    for i in 0..6 {
        let k = (i as f32 + p.grid_offset) / 6.0;
        let d = k * k * horizon * 0.94;
        let y = horizon - d;
        let alpha = (0.14 + 0.34 * (1.0 - k)) * p.intensity;
        let color = mix_rgb(p.glow, p.accent, (i % 2) as f32 * 0.35);
        painter.line_segment(
            [screen(rect, 0.02, y), screen(rect, 0.98, y)],
            Stroke::new(1.0, rgb_color(color, alpha)),
        );
    }
    for k in -3..=3 {
        let fx = 0.5 + k as f32 * 0.16 + p.parallax.x * 0.04;
        painter.line_segment(
            [vanish, screen(rect, fx, 0.0)],
            Stroke::new(
                1.0,
                rgb_color(p.accent, 0.16 * p.intensity * (0.5 + 0.5 * p.wave)),
            ),
        );
    }
    let hy = screen(rect, 0.0, horizon).y;
    painter.line_segment(
        [Pos2::new(rect.left(), hy), Pos2::new(rect.right(), hy)],
        Stroke::new(
            1.5,
            rgb_color(p.glow, 0.55 * p.intensity * (0.5 + 0.5 * p.pulse)),
        ),
    );
}

fn paint_nebula(painter: &Painter, rect: Rect, p: &SceneParams) {
    let unit = rect.width().min(rect.height());
    let cloud_colors = [
        p.glow,
        p.accent,
        mix_rgb(p.glow, p.accent, 0.5),
        [0.10, 0.06, 0.32],
    ];
    for (k, color) in cloud_colors.iter().enumerate() {
        let fk = k as f32;
        let cx = clamp01(
            0.5 + 0.24 * (p.t * 0.05 + fk * 1.57 + p.phase * 0.1).cos() + p.parallax.x * 0.06,
        );
        let cy = clamp01(
            0.52 + 0.20 * (p.t * 0.04 + fk * 1.2 + p.phase * 0.08).sin() + p.parallax.y * 0.04,
        );
        let radius = unit * (0.26 + 0.05 * fk);
        painter.circle_filled(
            screen(rect, cx, cy),
            radius,
            rgb_color(
                *color,
                (0.07 + 0.035 * p.wave) * (0.35 + 0.65 * p.intensity),
            ),
        );
    }
    paint_particles(painter, rect, p);

    let cycle = (p.t * 0.07).fract();
    if cycle < 0.3 {
        let prog = cycle / 0.3;
        let sx = 0.78 - prog * 0.42;
        let sy = 0.82 - prog * 0.24;
        let alpha = (PI * prog).sin() * 0.55 * p.intensity;
        painter.line_segment(
            [screen(rect, sx, sy), screen(rect, sx + 0.10, sy + 0.045)],
            Stroke::new(1.4, rgb_color([0.8, 0.9, 1.0], alpha)),
        );
    }
    paint_glow(painter, rect, p, 0.30, 0.8);
}

fn paint_ember(painter: &Painter, rect: Rect, p: &SceneParams) {
    let lava_center = screen(rect, 0.5 + p.parallax.x * 0.05, 0.02);
    painter.circle_filled(
        lava_center,
        rect.width().max(rect.height()) * 0.46,
        rgb_color(
            [0.9, 0.18, 0.02],
            0.10 * p.intensity * (0.6 + 0.4 * p.pulse),
        ),
    );
    paint_glow(painter, rect, p, 0.36, 1.0);
    for j in 0..5 {
        let fj = j as f32;
        let y0 = 0.05 + fj * 0.065;
        let mut pts = Vec::with_capacity(7);
        for xi in 0..=6 {
            let x = xi as f32 / 6.0;
            let y = y0
                + 0.035 * (x * 7.0 + p.t * (0.7 + fj * 0.15) + fj * 2.1).sin()
                + 0.015 * (x * 14.0 - p.t * 0.4).sin();
            pts.push((x, y.clamp(0.0, 0.5)));
        }
        let color = mix_rgb([0.9, 0.18, 0.02], [1.0, 0.75, 0.3], p.wave);
        let alpha = (0.20 + 0.22 * p.pulse * (0.5 + 0.5 * (fj * 1.3).sin().abs())) * p.intensity;
        polyline(
            painter,
            rect,
            &pts,
            rgb_color(color, alpha),
            1.4 + fj * 0.25,
        );
    }
    for i in 0..3 {
        let fi = i as f32;
        let cx = clamp01(0.28 + fi * 0.24 + (p.t * 0.12 + fi).sin() * 0.05 + p.parallax.x * 0.05);
        let cy = clamp01(0.42 + fi * 0.12 + (p.t * 0.1 + fi * 1.7).cos() * 0.04);
        painter.circle_filled(
            screen(rect, cx, cy),
            rect.width().min(rect.height()) * 0.20,
            rgb_color([0.30, 0.08, 0.03], 0.07 * (0.5 + 0.5 * p.intensity)),
        );
    }
    paint_particles(painter, rect, p);
}

fn paint_abyss(painter: &Painter, rect: Rect, p: &SceneParams) {
    let src_x = 0.5 + p.parallax.x * 0.18 + (p.t * 0.1).sin() * 0.05;
    let src = screen(rect, src_x, 1.15);
    for k in 0..5 {
        let fk = k as f32;
        let bx = src_x + (fk - 2.0) * 0.16 + (p.t * 0.08 + fk).sin() * 0.04;
        let half = 0.035 + 0.01 * fk;
        let poly = vec![
            src,
            screen(rect, bx - half, 0.0),
            screen(rect, bx + half, 0.0),
        ];
        let alpha =
            (0.06 + 0.04 * p.wave) * p.intensity * (0.5 + 0.5 * (fk * 1.3 + p.phase).sin().abs());
        let color = mix_rgb(p.glow, p.accent, fk / 5.0);
        painter.add(egui::Shape::convex_polygon(
            poly,
            rgb_color(color, alpha),
            Stroke::NONE,
        ));
    }
    for j in 0..4 {
        let fj = j as f32;
        let y0 = 0.34 + fj * 0.12;
        let mut pts = Vec::with_capacity(8);
        for xi in 0..=7 {
            let x = xi as f32 / 7.0;
            let y = y0
                + 0.025 * (x * 11.0 + p.t * (0.5 + fj * 0.2) + fj * 1.9).sin()
                + 0.012 * (x * 23.0 - p.t * 0.7).sin();
            pts.push((x, y.clamp(0.0, 0.95)));
        }
        let alpha = (0.10 + 0.06 * p.pulse) * p.intensity;
        polyline(
            painter,
            rect,
            &pts,
            rgb_color(mix_rgb(p.glow, p.accent, 0.4), alpha),
            1.2,
        );
    }
    let ptr = screen_vec(rect, p.pointer);
    let unit = rect.width().min(rect.height());
    for (i, scale) in [0.10_f32, 0.18].into_iter().enumerate() {
        let radius = unit * scale * (0.8 + 0.2 * p.wave);
        painter.circle_stroke(
            ptr,
            radius,
            Stroke::new(
                1.0,
                rgb_color(p.accent, (0.16 - i as f32 * 0.06) * p.intensity * p.pulse),
            ),
        );
    }
    paint_glow(painter, rect, p, 0.42, 0.9);
    paint_particles(painter, rect, p);
}

fn paint_sakura(painter: &Painter, rect: Rect, p: &SceneParams) {
    let unit = rect.width().min(rect.height());
    for i in 0..3 {
        let fi = i as f32;
        let cx = clamp01(0.2 + fi * 0.30 + (p.t * 0.03 + fi).sin() * 0.04 + p.parallax.x * 0.03);
        let cy = clamp01(0.22 + fi * 0.12 + p.parallax.y * 0.02);
        painter.circle_filled(
            screen(rect, cx, cy),
            unit * 0.32,
            rgb_color([0.22, 0.07, 0.15], 0.06 + 0.03 * p.intensity),
        );
    }
    let moon = screen(rect, 0.24 + p.parallax.x * 0.02, 0.78);
    let moon_radius = (rect.height() * 0.06).max(2.0);
    for (scale, alpha) in [(3.2_f32, 0.06_f32), (1.9, 0.10)] {
        painter.circle_filled(
            moon,
            moon_radius * scale,
            rgb_color(p.glow, alpha * p.intensity * (0.6 + 0.4 * p.pulse)),
        );
    }
    painter.circle_filled(moon, moon_radius, rgb_color([1.0, 0.9, 0.94], 0.82));
    let branch = [
        (0.0_f32, 0.10_f32),
        (0.12, 0.17),
        (0.24, 0.20),
        (0.36, 0.26),
    ];
    polyline(
        painter,
        rect,
        &branch,
        rgb_color([0.05, 0.03, 0.05], 0.85),
        2.5,
    );
    let branch2 = [(1.0_f32, 0.08_f32), (0.86, 0.15), (0.74, 0.17)];
    polyline(
        painter,
        rect,
        &branch2,
        rgb_color([0.05, 0.03, 0.05], 0.85),
        2.0,
    );
    paint_glow(painter, rect, p, 0.34, 0.8);
    paint_particles(painter, rect, p);
}

fn paint_circuit(painter: &Painter, rect: Rect, p: &SceneParams) {
    let unit = rect.width().min(rect.height());
    let grid_color = rgb_color([0.05, 0.22, 0.15], 0.16 + 0.10 * p.intensity);
    for i in 0..5 {
        let x = (i as f32 + 0.5 + p.grid_offset * 0.2) / 5.0;
        painter.line_segment(
            [screen(rect, x, 0.0), screen(rect, x, 1.0)],
            Stroke::new(1.0, grid_color),
        );
    }
    for i in 0..4 {
        let y = (i as f32 + 0.5) / 4.0;
        painter.line_segment(
            [screen(rect, 0.0, y), screen(rect, 1.0, y)],
            Stroke::new(1.0, grid_color),
        );
    }
    for row in 0..6 {
        let fr = row as f32;
        let y = 0.12 + fr * 0.15;
        let x0 = 0.05 + 0.08 * (row % 3) as f32;
        let x1 = 0.70 + 0.10 * (row % 2) as f32;
        let jog_x = 0.42 + 0.06 * (row % 4) as f32;
        let jog_dy = if row % 2 == 0 { 0.055 } else { -0.055 };
        let body_color = rgb_color(
            mix_rgb(p.glow, p.accent, 0.2),
            (0.22 + 0.18 * p.intensity) * (0.6 + 0.4 * p.wave),
        );
        painter.line_segment(
            [screen(rect, x0, y), screen(rect, jog_x, y)],
            Stroke::new(1.3, body_color),
        );
        painter.line_segment(
            [screen(rect, jog_x, y), screen(rect, jog_x, y + jog_dy)],
            Stroke::new(1.3, body_color),
        );
        painter.line_segment(
            [
                screen(rect, jog_x, y + jog_dy),
                screen(rect, x1, y + jog_dy),
            ],
            Stroke::new(1.3, body_color),
        );
        let pad_color = rgb_color(
            [0.25, 0.75, 0.5],
            (0.35 + 0.25 * p.intensity) * (0.6 + 0.4 * p.pulse),
        );
        let pad_r = (unit * 0.008).clamp(1.5, 4.0);
        painter.circle_stroke(screen(rect, x0, y), pad_r, Stroke::new(1.2, pad_color));
        painter.circle_stroke(
            screen(rect, x1, y + jog_dy),
            pad_r,
            Stroke::new(1.2, pad_color),
        );
        if p.intensity > 0.0 {
            let speed = 0.14 + 0.05 * (row % 3) as f32;
            let u = (p.t * speed + fr * 0.17).rem_euclid(1.0);
            let (px, py) = if u < 0.45 {
                (x0 + (jog_x - x0) * (u / 0.45), y)
            } else if u < 0.62 {
                (jog_x, y + jog_dy * ((u - 0.45) / 0.17))
            } else {
                (jog_x + (x1 - jog_x) * ((u - 0.62) / 0.38), y + jog_dy)
            };
            let packet_color = mix_rgb([0.2, 1.0, 0.6], [0.2, 0.9, 1.0], p.wave);
            let center = screen(rect, px, py);
            let radius = (unit * 0.010).clamp(1.8, 5.0);
            painter.circle_filled(
                center,
                radius * 2.2,
                rgb_color(packet_color, 0.20 * p.intensity),
            );
            painter.circle_filled(center, radius, rgb_color(packet_color, 0.85 * p.intensity));
        }
    }
    if p.intensity > 0.0 {
        let rr = (p.t * 0.3).fract();
        let center = screen_vec(rect, p.pointer);
        let radius = rr * unit * 0.55;
        painter.circle_stroke(
            center,
            radius.max(1.0),
            Stroke::new(
                1.5,
                rgb_color([0.2, 1.0, 0.75], (1.0 - rr) * 0.35 * p.intensity),
            ),
        );
    }
}

fn paint_luxe(painter: &Painter, rect: Rect, p: &SceneParams) {
    for i in 0..4 {
        let fi = i as f32;
        let shift = (p.t * 0.035 + fi * 0.26).rem_euclid(1.0) * 1.2 - 0.25;
        let wobble = (p.t * 0.3 + fi * 1.4).sin() * 0.05;
        let color = mix_rgb([0.02, 0.018, 0.016], p.accent, 0.35 + 0.25 * fi.min(1.0));
        let poly = vec![
            screen(rect, shift, 0.0),
            screen(rect, shift + 0.16, 0.0),
            screen(rect, shift + 0.26 + wobble, 1.0),
            screen(rect, shift + 0.10 + wobble, 1.0),
        ];
        painter.add(egui::Shape::convex_polygon(
            poly,
            rgb_color(color, 0.06 + 0.03 * p.wave),
            Stroke::NONE,
        ));
    }
    for i in 0..3 {
        let fi = i as f32;
        let x = (p.t * 0.04 + fi * 0.33 + p.parallax.x * 0.03).rem_euclid(1.0) * 1.2 - 0.1;
        let mut pts = Vec::with_capacity(5);
        for k in 0..=4 {
            let y = k as f32 / 4.0;
            pts.push((x + y * 0.18 + (p.t * 0.4 + fi + y * 3.0).sin() * 0.025, y));
        }
        let alpha = (0.16 + 0.12 * p.pulse) * p.intensity;
        polyline(painter, rect, &pts, rgb_color(p.glow, alpha), 1.6);
    }
    paint_glow(painter, rect, p, 0.40, 1.0);
    paint_particles(painter, rect, p);
}

/// Paint an ambient scene into `rect` using egui's CPU painter.
///
/// The painter is clipped to `rect` (intersected with its current clip rect).
/// `pointer` is normalized `0..=1` y-up; when `interactive` is false the
/// pointer is ignored and centered.
pub fn paint_background(
    painter: &Painter,
    rect: Rect,
    shader: AmbientShaderId,
    t: f32,
    intensity: f32,
    pointer: Vec2,
    interactive: bool,
) {
    if !rect.is_positive()
        || !rect.width().is_finite()
        || !rect.height().is_finite()
        || !rect.min.x.is_finite()
        || !rect.min.y.is_finite()
    {
        return;
    }
    let clip = rect.intersect(painter.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let effective_pointer = if interactive {
        pointer
    } else {
        Vec2::splat(0.5)
    };
    let params = scene_params(shader, t, intensity, effective_pointer);
    let painter = painter.with_clip_rect(clip);
    paint_gradient(&painter, rect, &params);
    match shader {
        AmbientShaderId::SonMai => paint_son_mai(&painter, rect, &params),
        AmbientShaderId::HaLong => paint_ha_long(&painter, rect, &params),
        AmbientShaderId::Aurora => paint_aurora(&painter, rect, &params),
        AmbientShaderId::Synthwave => paint_synthwave(&painter, rect, &params),
        AmbientShaderId::Nebula => paint_nebula(&painter, rect, &params),
        AmbientShaderId::Ember => paint_ember(&painter, rect, &params),
        AmbientShaderId::Abyss => paint_abyss(&painter, rect, &params),
        AmbientShaderId::Sakura => paint_sakura(&painter, rect, &params),
        AmbientShaderId::Circuit => paint_circuit(&painter, rect, &params),
        AmbientShaderId::Luxe => paint_luxe(&painter, rect, &params),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_SHADERS: [AmbientShaderId; 10] = [
        AmbientShaderId::SonMai,
        AmbientShaderId::HaLong,
        AmbientShaderId::Aurora,
        AmbientShaderId::Synthwave,
        AmbientShaderId::Nebula,
        AmbientShaderId::Ember,
        AmbientShaderId::Abyss,
        AmbientShaderId::Sakura,
        AmbientShaderId::Circuit,
        AmbientShaderId::Luxe,
    ];

    fn config(shader: Option<AmbientShaderId>) -> AmbientConfig {
        AmbientConfig {
            theme: ThemeId::Default,
            shader,
            intensity: 0.9,
            fps: 30,
            interactive: true,
            force_motion: false,
            has_custom_background: false,
        }
    }

    fn focused() -> AmbientGating {
        AmbientGating {
            focused: true,
            minimized: false,
            hidden: false,
        }
    }

    #[test]
    fn decide_repaint_static_theme_never_paints() {
        let mut cfg = config(None);
        cfg.force_motion = true;
        assert_eq!(
            decide_repaint(&cfg, focused()),
            AmbientDecision::StaticNoRepaint
        );
        cfg.shader = Some(AmbientShaderId::Aurora);
        cfg.theme = ThemeId::Aurora;
        cfg.fps = 60;
        assert!(matches!(
            decide_repaint(&cfg, focused()),
            AmbientDecision::Paint { .. }
        ));
    }

    #[test]
    fn decide_repaint_custom_background_never_paints() {
        let mut cfg = config(Some(AmbientShaderId::Aurora));
        cfg.has_custom_background = true;
        cfg.force_motion = true;
        assert_eq!(
            decide_repaint(&cfg, focused()),
            AmbientDecision::StaticNoRepaint
        );
    }

    #[test]
    fn decide_repaint_fps_durations_and_fallback() {
        let mut cfg = config(Some(AmbientShaderId::SonMai));
        for (fps, expected_secs) in [(24u32, 1.0_f32 / 24.0), (30, 1.0 / 30.0), (60, 1.0 / 60.0)] {
            cfg.fps = fps;
            assert_eq!(
                decide_repaint(&cfg, focused()),
                AmbientDecision::Paint {
                    repaint_after: Duration::from_secs_f32(expected_secs)
                }
            );
        }
        for invalid in [0u32, 1, 15, 25, 45, 120, 10_000] {
            cfg.fps = invalid;
            assert_eq!(
                decide_repaint(&cfg, focused()),
                AmbientDecision::Paint {
                    repaint_after: Duration::from_secs_f32(1.0 / 30.0)
                }
            );
        }
    }

    #[test]
    fn decide_repaint_unfocused_respects_force_motion() {
        let mut cfg = config(Some(AmbientShaderId::Nebula));
        let unfocused = AmbientGating {
            focused: false,
            minimized: false,
            hidden: false,
        };
        assert_eq!(
            decide_repaint(&cfg, unfocused),
            AmbientDecision::StaticNoRepaint
        );
        cfg.force_motion = true;
        assert!(matches!(
            decide_repaint(&cfg, unfocused),
            AmbientDecision::Paint { .. }
        ));
    }

    #[test]
    fn decide_repaint_minimized_and_hidden_stop_even_with_force_motion() {
        let mut cfg = config(Some(AmbientShaderId::Circuit));
        cfg.force_motion = true;
        for gating in [
            AmbientGating {
                focused: true,
                minimized: true,
                hidden: false,
            },
            AmbientGating {
                focused: true,
                minimized: false,
                hidden: true,
            },
            AmbientGating {
                focused: true,
                minimized: true,
                hidden: true,
            },
        ] {
            assert_eq!(
                decide_repaint(&cfg, gating),
                AmbientDecision::StaticNoRepaint
            );
        }
    }

    #[test]
    fn animator_clock_freezes_while_paused_and_resumes_without_jump() {
        let mut animator = AmbientAnimator::new();
        let cfg = config(Some(AmbientShaderId::Synthwave));
        let base = Instant::now();

        let r = animator.update(&cfg, focused(), base, None, Vec2::new(800.0, 600.0));
        assert_eq!(r, Some(Duration::from_secs_f32(1.0 / 30.0)));
        assert_eq!(animator.time, 0.0);

        let r = animator.update(
            &cfg,
            focused(),
            base + Duration::from_millis(50),
            None,
            Vec2::new(800.0, 600.0),
        );
        assert!(r.is_some());
        assert!((animator.time - 0.05).abs() < 1e-4);

        let paused = AmbientGating {
            focused: false,
            minimized: false,
            hidden: false,
        };
        let r = animator.update(
            &cfg,
            paused,
            base + Duration::from_millis(200),
            None,
            Vec2::new(800.0, 600.0),
        );
        assert_eq!(r, None);
        assert!((animator.time - 0.05).abs() < 1e-4);

        // Resuming must not add the 300ms spent paused.
        let r = animator.update(
            &cfg,
            focused(),
            base + Duration::from_millis(500),
            None,
            Vec2::new(800.0, 600.0),
        );
        assert!(r.is_some());
        assert!((animator.time - 0.05).abs() < 1e-4);

        let r = animator.update(
            &cfg,
            focused(),
            base + Duration::from_millis(550),
            None,
            Vec2::new(800.0, 600.0),
        );
        assert!(r.is_some());
        assert!((animator.time - 0.10).abs() < 1e-4);
    }

    #[test]
    fn animator_clamps_large_dt_and_returns_frame_interval() {
        let mut animator = AmbientAnimator::new();
        let base = Instant::now();
        let mut cfg = config(Some(AmbientShaderId::Aurora));
        cfg.fps = 24;
        let payload = animator.update(&cfg, focused(), base, None, Vec2::new(100.0, 100.0));
        assert_eq!(payload, Some(Duration::from_secs_f32(1.0 / 24.0)));
        let payload = animator.update(
            &cfg,
            focused(),
            base + Duration::from_secs(10),
            None,
            Vec2::new(100.0, 100.0),
        );
        assert_eq!(payload, Some(Duration::from_secs_f32(1.0 / 24.0)));
        assert!((animator.time - MAX_FRAME_DT).abs() < 1e-5);
    }

    #[test]
    fn animator_pointer_smoothing_is_bounded_and_follows_raw_pointer() {
        let mut animator = AmbientAnimator::new();
        let cfg = config(Some(AmbientShaderId::Luxe));
        let base = Instant::now();
        let viewport = Vec2::new(100.0, 100.0);
        let raw = Some(Vec2::new(100.0, 0.0));
        let mut previous = animator.pointer_smooth;
        for frame in 0..40 {
            let now = base + Duration::from_millis(frame * 16);
            animator.update(&cfg, focused(), now, raw, viewport);
            let p = animator.pointer_smooth;
            assert!(p.x.is_finite() && p.y.is_finite());
            assert!((0.0..=1.0).contains(&p.x));
            assert!((0.0..=1.0).contains(&p.y));
            if frame > 0 {
                assert!(p.x >= previous.x);
                assert!(p.y >= previous.y);
            }
            previous = p;
        }
        assert!(animator.pointer_smooth.x > 0.9);
        assert!(animator.pointer_smooth.y > 0.9);

        // Out-of-bounds and non-finite pointers remain clamped.
        let _ = animator.update(
            &cfg,
            focused(),
            base + Duration::from_secs(1),
            Some(Vec2::new(-500.0, 1_000.0)),
            viewport,
        );
        assert!((0.0..=1.0).contains(&animator.pointer_smooth.x));
        assert!((0.0..=1.0).contains(&animator.pointer_smooth.y));
        let _ = animator.update(
            &cfg,
            focused(),
            base + Duration::from_secs(1) + Duration::from_millis(16),
            Some(Vec2::new(f32::NAN, f32::INFINITY)),
            viewport,
        );
        assert!(animator.pointer_smooth.x.is_finite());
        assert!(animator.pointer_smooth.y.is_finite());
    }

    #[test]
    fn animator_non_interactive_centers_pointer() {
        let mut animator = AmbientAnimator::new();
        animator.pointer_smooth = Vec2::new(1.0, 0.0);
        let mut cfg = config(Some(AmbientShaderId::HaLong));
        cfg.interactive = false;
        let base = Instant::now();
        for frame in 0..30 {
            let now = base + Duration::from_millis(frame * 16);
            animator.update(
                &cfg,
                focused(),
                now,
                Some(Vec2::new(0.0, 0.0)),
                Vec2::new(200.0, 100.0),
            );
            assert!((0.0..=1.0).contains(&animator.pointer_smooth.x));
            assert!((0.0..=1.0).contains(&animator.pointer_smooth.y));
        }
        assert!((animator.pointer_smooth.x - 0.5).abs() < 0.05);
        assert!((animator.pointer_smooth.y - 0.5).abs() < 0.05);
        assert_eq!(animator.last_mouse, Vec2::splat(0.5));
    }

    #[test]
    fn animator_reset_clock_clears_time_and_pointer() {
        let mut animator = AmbientAnimator::new();
        let cfg = config(Some(AmbientShaderId::Ember));
        let base = Instant::now();
        animator.update(
            &cfg,
            focused(),
            base,
            Some(Vec2::new(200.0, 0.0)),
            Vec2::new(200.0, 200.0),
        );
        animator.update(
            &cfg,
            focused(),
            base + Duration::from_millis(50),
            Some(Vec2::new(200.0, 0.0)),
            Vec2::new(200.0, 200.0),
        );
        assert!(animator.time > 0.0);
        assert!(animator.pointer_smooth.x > 0.5);

        animator.reset_clock();
        assert_eq!(animator.time, 0.0);
        assert_eq!(animator.last_mouse, Vec2::splat(0.5));
        assert_eq!(animator.pointer_smooth, Vec2::splat(0.5));

        // First frame after reset advances by zero even at a later instant.
        animator.update(
            &cfg,
            focused(),
            base + Duration::from_secs(5),
            None,
            Vec2::new(200.0, 200.0),
        );
        assert_eq!(animator.time, 0.0);
    }

    fn assert_rgb_finite_unit(rgb: [f32; 3], label: &str) {
        for (i, value) in rgb.iter().enumerate() {
            assert!(
                value.is_finite() && (0.0..=1.0).contains(value),
                "{label}[{i}] = {value} out of range"
            );
        }
    }

    #[test]
    fn scene_params_channels_finite_bounded_for_all_shaders() {
        let pointers = [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.3, 0.8),
            Vec2::new(1.0, 1.0),
            Vec2::new(-5.0, 9.0),
            Vec2::new(f32::NAN, 0.4),
        ];
        for shader in ALL_SHADERS {
            for &pointer in &pointers {
                for t in [0.0_f32, 1.25, 42.0, -3.0, f32::NAN, f32::INFINITY] {
                    for intensity in [0.0_f32, 0.5, 1.0, 2.5, -1.0, f32::NAN] {
                        let p = scene_params(shader, t, intensity, pointer);
                        assert_rgb_finite_unit(p.bg_top, "bg_top");
                        assert_rgb_finite_unit(p.bg_bottom, "bg_bottom");
                        assert_rgb_finite_unit(p.glow, "glow");
                        assert_rgb_finite_unit(p.accent, "accent");
                        assert_rgb_finite_unit(p.emissive, "emissive");
                        assert_rgb_finite_unit(p.emissive_secondary, "emissive_secondary");
                        assert!((0.0..=1.0).contains(&p.intensity));
                        assert!((0.0..=1.0).contains(&p.wave));
                        assert!((0.0..=1.0).contains(&p.pulse));
                        assert!((0.0..=1.0).contains(&p.grid_offset));
                        assert!((0.0..=1.0).contains(&p.horizon));
                        assert!(p.phase.is_finite());
                        assert!(p.parallax.x.is_finite() && p.parallax.y.is_finite());
                        assert!((-1.0..=1.0).contains(&p.parallax.x));
                        assert!((-1.0..=1.0).contains(&p.parallax.y));
                        assert!((0.0..=1.0).contains(&p.glow_pos.x));
                        assert!((0.0..=1.0).contains(&p.glow_pos.y));
                        assert!(p.pointer.x.is_finite() && p.pointer.y.is_finite());
                        assert!((0.0..=1.0).contains(&p.pointer.x));
                        assert!((0.0..=1.0).contains(&p.pointer.y));
                        assert!(p.particle_count <= MAX_PARTICLES);
                        for particle in p.particles.iter().take(p.particle_count) {
                            assert!(particle.pos.x.is_finite() && particle.pos.y.is_finite());
                            assert!((0.0..=1.0).contains(&particle.pos.x));
                            assert!((0.0..=1.0).contains(&particle.pos.y));
                            assert!(particle.size.is_finite() && particle.size >= 0.0);
                            assert!((0.0..=1.0).contains(&particle.alpha));
                            assert!(particle.phase.is_finite());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scene_params_deterministic_and_varies_with_time() {
        for shader in ALL_SHADERS {
            let a = scene_params(shader, 2.5, 0.8, Vec2::new(0.25, 0.75));
            let b = scene_params(shader, 2.5, 0.8, Vec2::new(0.25, 0.75));
            assert_eq!(a, b, "scene_params must be deterministic for {shader:?}");
            let c = scene_params(shader, 4.0, 0.8, Vec2::new(0.25, 0.75));
            // Ignore the stored `t` field itself: the animation math must differ.
            let a_zero = SceneParams { t: 0.0, ..a };
            let c_zero = SceneParams { t: 0.0, ..c };
            assert_ne!(
                a_zero, c_zero,
                "scene_params animation fields must change with t for {shader:?}"
            );
            assert!(
                a.wave != c.wave
                    || a.pulse != c.pulse
                    || a.phase != c.phase
                    || a.grid_offset != c.grid_offset
                    || a.particles != c.particles,
                "scene_params must animate non-t fields for {shader:?}"
            );
        }
    }

    #[test]
    fn scene_params_intensity_zero_clears_emissive_only() {
        for shader in ALL_SHADERS {
            let off = scene_params(shader, 3.0, 0.0, Vec2::new(0.4, 0.6));
            let full = scene_params(shader, 3.0, 1.0, Vec2::new(0.4, 0.6));
            assert_eq!(off.emissive, [0.0, 0.0, 0.0]);
            assert_eq!(off.emissive_secondary, [0.0, 0.0, 0.0]);
            assert_eq!(off.bg_top, full.bg_top);
            assert_eq!(off.bg_bottom, full.bg_bottom);
            assert_eq!(off.glow, full.glow);
            assert_eq!(off.accent, full.accent);
            assert!(full.emissive.iter().sum::<f32>() > 0.0);
            assert!(full.emissive_secondary.iter().sum::<f32>() > 0.0);
            for particle in off.particles.iter().take(off.particle_count) {
                assert_eq!(particle.alpha, 0.0);
            }
            let clamped = scene_params(shader, 3.0, 9.0, Vec2::new(0.4, 0.6));
            assert_eq!(clamped.intensity, 1.0);
            assert_eq!(clamped.emissive, full.emissive);
        }
    }

    #[test]
    fn scene_params_pointer_parallax_bounded() {
        for shader in ALL_SHADERS {
            let low = scene_params(shader, 1.0, 1.0, Vec2::new(0.0, 0.0));
            assert_eq!(low.parallax, Vec2::new(-1.0, -1.0));
            let high = scene_params(shader, 1.0, 1.0, Vec2::new(1.0, 1.0));
            assert_eq!(high.parallax, Vec2::new(1.0, 1.0));
            let clamped = scene_params(shader, 1.0, 1.0, Vec2::new(-3.0, 4.0));
            assert_eq!(clamped.pointer, Vec2::new(0.0, 1.0));
            assert_eq!(clamped.parallax, Vec2::new(-1.0, 1.0));
            let nan = scene_params(shader, 1.0, 1.0, Vec2::new(f32::NAN, f32::INFINITY));
            assert_eq!(nan.pointer, Vec2::splat(0.5));
            assert_eq!(nan.parallax, Vec2::splat(0.0));
        }
    }

    #[test]
    fn scene_params_shaders_are_visually_distinct() {
        for (i, a) in ALL_SHADERS.iter().enumerate() {
            for b in ALL_SHADERS.iter().skip(i + 1) {
                let pa = scene_params(*a, 1.0, 1.0, Vec2::splat(0.5));
                let pb = scene_params(*b, 1.0, 1.0, Vec2::splat(0.5));
                // Ignore the shader tag itself: the generated scene math must differ.
                let na = SceneParams {
                    shader: AmbientShaderId::SonMai,
                    ..pa
                };
                let nb = SceneParams {
                    shader: AmbientShaderId::SonMai,
                    ..pb
                };
                assert_ne!(na, nb, "{a:?} and {b:?} must not share scene math");
            }
        }
    }

    #[test]
    fn paint_background_headless_all_shaders_small_and_fullscreen() {
        let ctx = egui::Context::default();
        let rects = [
            Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(320.0, 200.0)),
            Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1200.0, 780.0)),
            Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(64.0, 48.0)),
        ];
        for rect in rects {
            for shader in ALL_SHADERS {
                for interactive in [true, false] {
                    for intensity in [0.0, 0.85] {
                        let output = ctx.run_pass(egui::RawInput::default(), |ctx| {
                            let painter =
                                Painter::new(ctx.clone(), egui::LayerId::background(), rect);
                            paint_background(
                                &painter,
                                rect,
                                shader,
                                1.25,
                                intensity,
                                Vec2::new(0.3, 0.7),
                                interactive,
                            );
                        });
                        assert!(
                            !output.shapes.is_empty(),
                            "no shapes emitted for {shader:?} in {rect:?}"
                        );
                        let primitives =
                            ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
                        assert!(
                            !primitives.is_empty(),
                            "no tessellated primitives for {shader:?} in {rect:?}"
                        );
                        output.drop_without_applying_deltas();
                    }
                }
            }
        }
    }

    #[test]
    fn paint_background_ignores_degenerate_rects() {
        let ctx = egui::Context::default();
        let full = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(320.0, 200.0));
        ctx.run_pass(egui::RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), egui::LayerId::background(), full);
            let degenerate = [
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(0.0, 0.0)),
                Rect::from_min_max(Pos2::new(10.0, 10.0), Pos2::new(5.0, 5.0)),
                Rect::from_min_max(Pos2::new(f32::NAN, 0.0), Pos2::new(100.0, 100.0)),
            ];
            for rect in degenerate {
                for shader in ALL_SHADERS {
                    paint_background(&painter, rect, shader, 0.0, 1.0, Vec2::splat(0.5), true);
                }
            }
        })
        .drop_without_applying_deltas();
    }
}
