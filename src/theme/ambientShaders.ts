// Copyright (c) 2026 @uziii2208 — MIT License
// Ultra Steam Manager — 10 Signature WebGL1 (GLSL ES 1.00) Ambient Scenes (Open Beta Version)
//
// Design rules for every scene:
//  * Single pass, constant-bound loops (<= 4 iterations), no texture fetches -> smooth on iGPUs.
//  * Dark, low-luminance base so UI text stays readable; crisp emissive detail on top.
//  * Parallax depth layers + pointer-driven lighting via `u_mouse` (0..1, y-up).
//  * `u_intensity` scales only the emissive/light terms, never the base tone.
//  * ACES-style tone curve + blue-noise-ish dithering to kill banding on dark gradients.

export type AmbientShaderId =
  | 'sonMai'
  | 'haLong'
  | 'aurora'
  | 'synthwave'
  | 'nebula'
  | 'ember'
  | 'abyss'
  | 'sakura'
  | 'circuit'
  | 'luxe'

export const AMBIENT_VERTEX_SHADER = `
attribute vec2 a_position;
varying vec2 v_uv;
void main() {
  v_uv = a_position * 0.5 + 0.5;
  gl_Position = vec4(a_position, 0.0, 1.0);
}
`

const GLSL_HEADER = `
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif

varying vec2 v_uv;
uniform vec2 u_resolution;
uniform float u_time;
uniform vec2 u_mouse;
uniform float u_intensity;

// Order-agnostic smoothstep (GLSL leaves edge0 >= edge1 undefined).
float ss(float a, float b, float x) {
  float k = clamp((x - a) / (b - a), 0.0, 1.0);
  return k * k * (3.0 - 2.0 * k);
}

float hash21(vec2 p) {
  p = fract(p * vec2(127.1, 311.7));
  p += dot(p, p + 34.23);
  return fract(p.x * p.y);
}

vec2 hash22(vec2 p) {
  float n = hash21(p);
  return vec2(n, hash21(p + n + 17.31));
}

float noise2d(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  float a = hash21(i);
  float b = hash21(i + vec2(1.0, 0.0));
  float c = hash21(i + vec2(0.0, 1.0));
  float d = hash21(i + vec2(1.0, 1.0));
  return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

float fbm4(vec2 p) {
  float v = 0.0;
  float amp = 0.5;
  mat2 r = mat2(0.80, -0.60, 0.60, 0.80);
  for (int i = 0; i < 4; i++) {
    v += amp * noise2d(p);
    p = r * p * 2.03 + vec2(1.7, 9.2);
    amp *= 0.5;
  }
  return v;
}

mat2 rot2(float a) {
  float c = cos(a);
  float s = sin(a);
  return mat2(c, -s, s, c);
}

// Animated Voronoi: returns (F1, F2) distances.
vec2 voronoi(vec2 p, float t) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  float d1 = 8.0;
  float d2 = 8.0;
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) {
      vec2 g = vec2(float(x), float(y));
      vec2 o = hash22(i + g);
      o = 0.5 + 0.5 * sin(t + 6.2831 * o);
      vec2 r = g + o - f;
      float d = dot(r, r);
      if (d < d1) {
        d2 = d1;
        d1 = d;
      } else if (d < d2) {
        d2 = d;
      }
    }
  }
  return vec2(sqrt(d1), sqrt(d2));
}

// Twinkling point-star field (one star max per cell).
float starLayer(vec2 p, float thresh, float t) {
  vec2 i = floor(p);
  vec2 f = fract(p) - 0.5;
  float h = hash21(i);
  vec2 o = (hash22(i + 3.1) - 0.5) * 0.7;
  vec2 d = f - o;
  float tw = 0.55 + 0.45 * sin(t * (0.8 + h * 2.6) + h * 40.0);
  float core = exp(-dot(d, d) * 900.0);
  float halo = exp(-length(d) * 22.0) * 0.18;
  return step(thresh, h) * (core + halo) * tw;
}

vec2 aspectUV() {
  return (v_uv - 0.5) * vec2(u_resolution.x / u_resolution.y, 1.0);
}

vec2 mouseAspect() {
  return (u_mouse - 0.5) * vec2(u_resolution.x / u_resolution.y, 1.0);
}

vec3 tonemap(vec3 c) {
  c = max(c, vec3(0.0));
  return clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), 0.0, 1.0);
}

vec3 finish(vec3 col) {
  vec2 d = v_uv - 0.5;
  col *= 1.0 - dot(d, d) * 1.15;
  col = tonemap(col);
  col += (hash21(gl_FragCoord.xy + fract(u_time * 7.13) * 91.7) - 0.5) * (2.0 / 255.0);
  return col;
}
`

/* ───────────────────────── 1. Sơn Mài Hoàng Kim ───────────────────────── */
const SON_MAI = `
void main() {
  vec2 p = aspectUV();
  vec2 m = u_mouse - 0.5;
  float t = u_time * 0.07;

  // Domain-warped Urushi lacquer folds.
  vec2 q = vec2(noise2d(p * 1.3 + vec2(0.0, t)), noise2d(p * 1.3 + vec2(5.2, -t)));
  vec2 r = vec2(
    fbm4(p * 1.8 + q * 2.4 + vec2(1.7, 9.2) + t * 0.6),
    fbm4(p * 1.8 + q * 2.4 + vec2(8.3, 2.8) - t * 0.5)
  );
  vec2 fp = p * 1.4 + r * 2.0;
  float f = fbm4(fp);

  vec3 ebony = vec3(0.016, 0.005, 0.007);
  vec3 crimson = vec3(0.26, 0.026, 0.022);
  vec3 vermilion = vec3(0.52, 0.085, 0.04);
  vec3 col = mix(ebony, crimson, ss(0.28, 0.78, f));
  col = mix(col, vermilion, ss(0.64, 0.92, f) * 0.5);

  // Clear-coat: normal from height gradient, light follows the pointer.
  float e = 0.012;
  float fx = fbm4(fp + vec2(e, 0.0)) - f;
  float fy = fbm4(fp + vec2(0.0, e)) - f;
  vec3 n = normalize(vec3(-fx * 22.0, -fy * 22.0, 1.0));
  vec3 L = normalize(vec3(m.x * 2.2 + 0.25, m.y * 2.2 + 0.45, 0.75));
  vec3 H = normalize(L + vec3(0.0, 0.0, 1.0));
  float spec = pow(max(dot(n, H), 0.0), 72.0);
  float fres = pow(1.0 - max(n.z, 0.0), 3.0);
  col += vec3(1.0, 0.80, 0.58) * spec * 0.6 * u_intensity;
  col += vec3(0.45, 0.10, 0.06) * fres * 0.35 * u_intensity;

  // Three parallax layers of faceted 24K gold leaf & mother-of-pearl flakes.
  vec3 leaf = vec3(0.0);
  for (int k = 0; k < 3; k++) {
    float fk = float(k);
    float sc = 6.0 + fk * 5.0;
    vec2 gp = p * sc + vec2(t * (0.8 + fk * 0.4), -t * (2.2 + fk * 0.9)) * 1.5 + m * (fk + 1.0) * 0.9;
    vec2 gi = floor(gp);
    vec2 gf = fract(gp) - 0.5;
    float h = hash21(gi + fk * 13.0);
    if (h > 0.80) {
      vec2 o = (hash22(gi + 7.0) - 0.5) * 0.45;
      vec2 lp = rot2(h * 30.0 + u_time * 0.35 * (h - 0.5)) * (gf - o);
      float sz = 0.09 + 0.13 * fract(h * 7.0);
      float d = max(abs(lp.x) + abs(lp.y) * 0.55, abs(lp.y) * 1.35);
      float flake = ss(sz, sz - 0.018, d);
      float glint = pow(0.5 + 0.5 * sin(u_time * 1.4 + h * 50.0 + dot(m, vec2(7.0, 5.0))), 10.0);
      vec3 pearl = (0.5 + 0.5 * cos(6.2831 * (h * 3.0 + u_time * 0.04 + vec3(0.0, 0.33, 0.67)))) * vec3(0.55, 0.85, 0.85);
      vec3 fc = fract(h * 13.0) > 0.72 ? pearl : vec3(0.95, 0.70, 0.26);
      leaf += fc * flake * (0.28 + 1.7 * glint) * (1.0 - fk * 0.22);
    }
  }
  col += leaf * u_intensity;

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 2. Vịnh Hạ Long ───────────────────────── */
const HA_LONG = `
void main() {
  vec2 uv = v_uv;
  float asp = u_resolution.x / u_resolution.y;
  vec2 m = u_mouse - 0.5;
  float t = u_time;
  float horizon = 0.33;

  vec3 col = mix(vec3(0.028, 0.085, 0.10), vec3(0.006, 0.016, 0.04), ss(horizon, 1.0, uv.y));

  // Moon + halo + stars.
  vec2 mp = vec2((uv.x - 0.74 - m.x * 0.015) * asp, uv.y - 0.79);
  float md = length(mp);
  col += vec3(0.78, 0.96, 0.92) * ss(0.052, 0.046, md) * 0.85;
  col += vec3(0.16, 0.42, 0.42) * exp(-md * 5.5) * 0.4 * u_intensity;
  col += vec3(0.7, 0.9, 1.0) * starLayer(vec2(uv.x * asp, uv.y) * 85.0, 0.93, t) * ss(horizon + 0.12, 0.95, uv.y) * 0.55;

  // Three parallax layers of limestone karst sea-stacks with rolling mist between them.
  for (int k = 0; k < 3; k++) {
    float fk = float(k);
    float par = 0.25 + fk * 0.45;
    float x = uv.x * asp * (1.7 + fk * 1.1) + fk * 7.3 + m.x * par;
    float h = noise2d(vec2(x, fk * 11.0));
    h = pow(h, 2.6) * 1.3 + noise2d(vec2(x * 6.0, fk * 5.0)) * 0.035;
    float top = horizon + 0.035 + h * (0.40 - fk * 0.09);
    float mask = ss(top + 0.002, top - 0.002, uv.y) * step(horizon, uv.y);
    vec3 rc = mix(vec3(0.045, 0.12, 0.135), vec3(0.006, 0.02, 0.026), fk * 0.5);
    float rim = ss(top - 0.014, top, uv.y) * mask;
    col = mix(col, rc, mask);
    col += vec3(0.22, 0.55, 0.5) * rim * 0.22 * (1.0 - fk * 0.3) * u_intensity;

    float mist = fbm4(vec2(uv.x * asp * 2.4 - t * 0.025 * (fk + 1.0) + m.x * par * 0.6, uv.y * 7.0 + fk * 4.0));
    float yb = (uv.y - (horizon + 0.03 + 0.045 * (2.0 - fk))) * 10.0;
    col += vec3(0.09, 0.28, 0.26) * mist * exp(-yb * yb) * 0.5 * u_intensity;
  }

  // Bay: perspective water, moon glitter, bioluminescent plankton & pointer ripples.
  if (uv.y < horizon) {
    float d = horizon - uv.y;
    float persp = 1.0 / (d + 0.03);
    vec2 wp = vec2(uv.x * asp * persp * 0.32, persp * 0.6 - t * 0.35);
    float wave = noise2d(wp * vec2(2.0, 1.0));
    vec3 water = vec3(0.008, 0.032, 0.042) + vec3(0.02, 0.06, 0.06) * (1.0 - d / horizon);

    float glit = exp(-abs((uv.x - 0.74 - m.x * 0.015) * asp) * (7.0 + d * 30.0)) * pow(wave, 6.0) * 3.0;
    water += vec3(0.6, 0.92, 0.86) * glit * 0.5 * u_intensity;

    float bio = pow(noise2d(vec2(uv.x * asp * persp * 0.9 + t * 0.05, persp * 1.6 - t * 0.22)), 8.0) * 7.0;
    float pulse = 0.55 + 0.45 * sin(t * 1.3 + uv.x * 12.0);
    vec2 mr = vec2((uv.x - u_mouse.x) * asp, (uv.y - u_mouse.y) * 3.0);
    float rd = length(mr);
    float ripple = max(sin(rd * 60.0 - t * 4.0), 0.0) * exp(-rd * 6.0);
    water += vec3(0.05, 0.85, 0.74) * (bio * pulse * (0.35 + 0.65 * ss(0.0, horizon, d)) + ripple * 0.4) * 0.5 * u_intensity;
    col = water;
  }
  col += vec3(0.1, 0.36, 0.32) * exp(-abs(uv.y - horizon) * 70.0) * 0.3 * u_intensity;

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 3. Cực Quang ───────────────────────── */
const AURORA = `
void main() {
  vec2 uv = v_uv;
  float asp = u_resolution.x / u_resolution.y;
  vec2 m = u_mouse - 0.5;
  float t = u_time;

  vec3 col = mix(vec3(0.004, 0.012, 0.03), vec3(0.012, 0.035, 0.06), 1.0 - uv.y);
  vec2 sp = vec2(uv.x * asp, uv.y);
  col += vec3(0.75, 0.88, 1.0) * starLayer(sp * 70.0 + m * 1.5, 0.9, t) * 0.55;
  col += vec3(0.75, 0.88, 1.0) * starLayer(sp * 140.0 + m * 3.0, 0.88, t * 1.3) * 0.35;

  // Three 3D magnetic curtains: emerald edge -> teal core -> violet corona.
  for (int k = 0; k < 3; k++) {
    float fk = float(k);
    float x = uv.x * asp + m.x * (0.12 + fk * 0.08);
    float base = 0.48 + fk * 0.09
      + 0.08 * sin(x * (1.3 + fk * 0.4) + t * (0.11 + fk * 0.05) + fk * 2.0)
      + 0.06 * fbm4(vec2(x * 1.4 + t * 0.05, fk * 3.0));
    float bx = (uv.x - u_mouse.x) * asp * 3.0;
    base += 0.06 * exp(-bx * bx) * (u_mouse.y - 0.5);
    float dy = uv.y - base;
    float curtain = ss(-0.015, 0.0, dy) * exp(-max(dy, 0.0) * (4.6 - fk * 0.8));
    float rays = 0.4 + 0.6 * noise2d(vec2(x * 30.0 + t * 0.25 * (fk + 1.0), t * 0.2 + fk * 9.0));
    rays *= 0.55 + 0.45 * noise2d(vec2(x * 6.0 - t * 0.15, fk));
    float h = clamp(dy * 3.2, 0.0, 1.0);
    vec3 c = mix(vec3(0.14, 1.0, 0.55), vec3(0.05, 0.62, 0.78), ss(0.0, 0.35, h));
    c = mix(c, vec3(0.58, 0.16, 0.78), ss(0.3, 0.9, h));
    col += c * curtain * rays * (0.5 - fk * 0.1) * u_intensity;
    col += vec3(0.45, 1.0, 0.72) * exp(-abs(dy) * 140.0) * rays * 0.22 * u_intensity;
  }

  // Snowy arctic ridge lit by the aurora.
  float ridge = 0.15 + 0.05 * noise2d(vec2(uv.x * asp * 3.0 + m.x * 0.6, 1.0)) + 0.018 * noise2d(vec2(uv.x * asp * 14.0, 2.0));
  float rm = ss(ridge + 0.003, ridge - 0.003, uv.y);
  vec3 snow = vec3(0.016, 0.04, 0.055) + vec3(0.05, 0.16, 0.12) * ss(ridge - 0.06, ridge, uv.y) * u_intensity;
  col = mix(col, snow, rm);

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 4. Synthwave ───────────────────────── */
const SYNTHWAVE = `
void main() {
  vec2 uv = v_uv;
  float asp = u_resolution.x / u_resolution.y;
  vec2 m = u_mouse - 0.5;
  float t = u_time;
  float hz = 0.38 + m.y * 0.035;
  vec2 c = vec2((uv.x - 0.5 - m.x * 0.06) * asp, uv.y);

  vec3 col = mix(vec3(0.20, 0.03, 0.20), vec3(0.02, 0.01, 0.06), ss(hz, 1.0, uv.y));
  col += vec3(0.9, 0.8, 1.0) * starLayer(vec2(uv.x * asp, uv.y) * 80.0, 0.93, t) * ss(hz + 0.25, 1.0, uv.y) * 0.5;

  // Scanline-sliced neon sun with bloom halo.
  float R = 0.2;
  vec2 sp = vec2(c.x, uv.y - (hz + 0.17));
  float sd = length(sp);
  float sy = sp.y / R;
  float slice = step(0.0, sin(sy * 18.0 + t * 1.2));
  slice = mix(1.0, slice, ss(0.1, -0.6, sy));
  vec3 sunCol = mix(vec3(1.0, 0.14, 0.55), vec3(1.0, 0.82, 0.25), ss(-1.0, 1.0, sy));
  float above = step(hz, uv.y);
  col = mix(col, sunCol * 0.85, ss(R, R - 0.004, sd) * slice * above);
  col += vec3(1.0, 0.2, 0.6) * exp(-max(sd - R, 0.0) * 8.0) * 0.32 * u_intensity * above;

  // Wireframe neon mountain range.
  float mx = c.x * 3.0 + m.x * 0.7;
  float mh = hz + 0.13 * pow(noise2d(vec2(mx, 4.0)), 1.6) + 0.025 * noise2d(vec2(mx * 5.0, 2.0));
  float mMask = step(uv.y, mh) * above;
  float contour = abs(fract((mh - uv.y) * 55.0) - 0.5);
  float wire = ss(0.12, 0.0, contour) * 0.45 + ss(0.004, 0.0, abs(uv.y - mh)) * 1.6;
  col = mix(col, vec3(0.035, 0.0, 0.065) + vec3(0.1, 0.72, 0.92) * wire * 0.35 * u_intensity, mMask);

  // Perspective laser grid racing forward.
  if (uv.y < hz) {
    float d = hz - uv.y;
    float z = 0.12 / (d + 0.0015);
    float gx = c.x * z * 1.4;
    float gz = z + t * 1.6;
    float lx = abs(fract(gx) - 0.5);
    float lz = abs(fract(gz * 0.5) - 0.5);
    float wx = clamp(z * 0.015, 0.025, 0.45);
    float wz = clamp(z * 0.03, 0.03, 0.45);
    float ax = ss(wx, 0.0, lx);
    float az = ss(wz, 0.0, lz);
    float grid = max(ax, az);
    float fog = exp(-z * 0.06);
    vec3 gcol = mix(vec3(0.95, 0.2, 0.85), vec3(0.2, 0.85, 1.0), 0.5 + 0.5 * sin(gz * 0.3));
    vec3 floorC = vec3(0.03, 0.0, 0.06) * (1.0 + fog);
    floorC += gcol * grid * (0.22 + 0.9 * fog) * u_intensity;
    floorC += gcol * ax * az * 1.3 * fog * u_intensity;
    floorC += vec3(1.0, 0.3, 0.6) * exp(-abs(c.x) * 6.0) * exp(-d * 10.0) * 0.25 * u_intensity;
    col = floorC;
  }
  col += vec3(1.0, 0.35, 0.7) * exp(-abs(uv.y - hz) * 90.0) * 0.5 * u_intensity;
  col *= 0.94 + 0.06 * sin(gl_FragCoord.y * 1.5);

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 5. Tinh Vân ───────────────────────── */
const NEBULA = `
void main() {
  vec2 p = aspectUV();
  vec2 mm = mouseAspect();
  float asp = u_resolution.x / u_resolution.y;
  float t = u_time * 0.04;

  vec2 pp = rot2(t * 0.3) * (p + mm * 0.06);
  vec2 q = vec2(fbm4(pp * 1.5 + t), fbm4(pp * 1.5 + vec2(3.1, 1.7) - t));
  float n1 = fbm4(pp * 2.0 + q * 1.8);
  float rg = 1.0 - abs(fbm4(pp * 3.0 + q * 2.5 + vec2(t * 0.5, 0.0)) * 2.0 - 1.0);
  rg = pow(rg, 6.0);

  vec3 col = vec3(0.006, 0.005, 0.02);
  col += vec3(0.10, 0.06, 0.32) * ss(0.3, 0.8, n1);
  col += vec3(0.42, 0.06, 0.30) * ss(0.5, 0.9, n1) * 0.6 * u_intensity;
  col += mix(vec3(0.95, 0.5, 0.75), vec3(0.4, 0.85, 1.0), q.x) * rg * ss(0.35, 0.7, n1) * 0.65 * u_intensity;
  col *= 0.55 + 0.45 * ss(0.2, 0.6, fbm4(pp * 4.0 - q));

  // Three parallax star planes.
  for (int k = 0; k < 3; k++) {
    float fk = float(k);
    vec2 sp = p * (32.0 + fk * 26.0) + mm * (fk + 1.0) * 2.2 + vec2(fk * 7.7, 0.0);
    col += vec3(0.8, 0.85, 1.0) * starLayer(sp, 0.9, u_time) * (0.6 - fk * 0.15);
  }

  // Hero stars with 4-point diffraction spikes.
  vec2 hp = p * 4.0 + mm * 0.5;
  vec2 hi = floor(hp);
  vec2 hf = fract(hp) - 0.5;
  float hh = hash21(hi + 42.0);
  if (hh > 0.80) {
    vec2 o = (hash22(hi) - 0.5) * 0.6;
    vec2 d = hf - o;
    float tw = 0.7 + 0.3 * sin(u_time * 2.0 + hh * 30.0);
    float core = exp(-dot(d, d) * 900.0);
    float halo = exp(-length(d) * 14.0) * 0.3;
    float spikes = exp(-abs(d.x) * 160.0) * exp(-abs(d.y) * 9.0) + exp(-abs(d.y) * 160.0) * exp(-abs(d.x) * 9.0);
    vec3 sc = mix(vec3(0.7, 0.8, 1.0), vec3(1.0, 0.82, 0.6), fract(hh * 9.0));
    col += sc * (core * 1.6 + halo + spikes * 0.7) * tw * u_intensity;
  }

  // Shooting meteor every ~14s.
  float mt = fract(u_time * 0.07);
  float seed = floor(u_time * 0.07);
  vec2 s0 = vec2((hash21(vec2(seed, 1.3)) - 0.2) * asp * 0.6, 0.3 + hash21(vec2(seed, 7.1)) * 0.2);
  vec2 dir = normalize(vec2(-1.0, -0.42));
  vec2 pa = p - (s0 + dir * mt * 1.6);
  float along = dot(pa, -dir);
  vec2 perpV = pa + dir * along;
  float trail = step(0.0, along) * exp(-along * 9.0) * exp(-dot(perpV, perpV) * 40000.0);
  col += vec3(0.8, 0.9, 1.0) * trail * ss(0.0, 0.1, mt) * ss(0.7, 0.45, mt) * 1.3 * u_intensity;

  col += vec3(0.3, 0.25, 0.6) * exp(-length(p - mm) * 5.0) * 0.12 * u_intensity;

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 6. Tàn Lửa ───────────────────────── */
const EMBER = `
void main() {
  vec2 uv = v_uv;
  vec2 p = aspectUV();
  vec2 mm = mouseAspect();
  float t = u_time;

  vec3 col = mix(vec3(0.05, 0.012, 0.006), vec3(0.008, 0.004, 0.006), uv.y);

  // Molten magma fissures beneath basalt crust.
  vec2 vo = voronoi(vec2(p.x * 5.0 + mm.x * 0.4, uv.y * 9.0), t * 0.25);
  float edge = vo.y - vo.x;
  float crack = ss(0.09, 0.0, edge);
  float lavaZone = ss(0.42, 0.0, uv.y);
  float pulse = 0.65 + 0.35 * sin(t * 1.1 + vo.x * 8.0 + p.x * 3.0);
  vec3 lava = mix(vec3(0.9, 0.18, 0.02), vec3(1.0, 0.75, 0.3), crack * crack);
  col += lava * crack * lavaZone * pulse * 1.1 * u_intensity;
  col += vec3(0.5, 0.09, 0.01) * ss(0.3, 0.0, edge) * lavaZone * 0.25 * u_intensity;

  // Heat-lit forge smoke.
  float sm = fbm4(vec2(p.x * 2.0 + sin(uv.y * 3.0 + t * 0.2) * 0.3, uv.y * 2.0 - t * 0.18));
  col += vec3(0.30, 0.08, 0.03) * sm * sm * ss(1.0, 0.1, uv.y) * 0.5 * u_intensity;
  col += vec3(0.06, 0.04, 0.04) * ss(0.5, 0.8, sm) * 0.4;

  // Four parallax layers of incandescent sparks with motion trails, swirling around the pointer.
  vec2 dm = p - mm;
  float infl = exp(-dot(dm, dm) * 18.0);
  for (int k = 0; k < 4; k++) {
    float fk = float(k);
    float sc = 10.0 + fk * 6.0;
    vec2 sp = p * sc;
    sp.y -= t * (0.10 + fk * 0.05) * sc;
    sp.x += sin(sp.y * 0.35 + fk * 3.0 + t * 0.6) * 0.6 + sign(dm.x) * infl * sc * 0.15;
    vec2 si = floor(sp);
    vec2 sf = fract(sp) - 0.5;
    float h = hash21(si + fk * 31.0);
    if (h > 0.86) {
      vec2 o = (hash22(si + fk) - 0.5) * 0.6;
      vec2 d = sf - o;
      float head = exp(-dot(d, d) * (500.0 + fk * 200.0));
      float tr = exp(-d.x * d.x * 2500.0) * step(d.y, 0.0) * exp(d.y * 9.0) * 0.45;
      float life = 0.5 + 0.5 * sin(t * 3.0 + h * 60.0);
      vec3 c3 = mix(vec3(1.0, 0.35, 0.05), vec3(1.0, 0.9, 0.6), head);
      col += c3 * (head * 2.0 + tr) * life * (1.0 - fk * 0.18) * (0.5 + 0.5 * (1.0 - uv.y)) * u_intensity;
    }
  }

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 7. Vực Thẳm ───────────────────────── */
const ABYSS = `
void main() {
  vec2 uv = v_uv;
  vec2 p = aspectUV();
  vec2 mm = mouseAspect();
  float asp = u_resolution.x / u_resolution.y;
  float t = u_time;

  vec3 col = mix(vec3(0.002, 0.01, 0.025), vec3(0.02, 0.085, 0.14), pow(uv.y, 1.5));

  // Volumetric god-rays fanning from the surface.
  vec2 src = vec2(0.5 + (u_mouse.x - 0.5) * 0.18 + sin(t * 0.1) * 0.05, 1.25);
  vec2 dv = vec2((uv.x - src.x) * asp, uv.y - src.y);
  float ang = atan(dv.x, -dv.y);
  float rays = noise2d(vec2(ang * 9.0 + t * 0.15, t * 0.1)) * noise2d(vec2(ang * 23.0 - t * 0.22, 3.0));
  rays = pow(rays, 1.5) * 2.0;
  float fall = ss(0.0, 1.0, uv.y);
  col += vec3(0.14, 0.5, 0.6) * rays * fall * 0.5 * u_intensity;

  // Dual-layer Voronoi caustic web with pointer refraction ripple.
  vec2 rv = p - mm;
  float rd = length(rv);
  vec2 cp = p * 3.0 + vec2(t * 0.05, 0.0) + (rv / (rd + 0.001)) * sin(rd * 30.0 - t * 3.0) * exp(-rd * 5.0) * 0.18;
  vec2 v1 = voronoi(cp, t * 0.4);
  vec2 v2 = voronoi(cp * 1.7 + 4.0, -t * 0.3);
  float c1 = ss(0.12, 0.0, v1.y - v1.x);
  float c2 = ss(0.1, 0.0, v2.y - v2.x);
  float caust = c1 * 0.6 + c2 * 0.45 + c1 * c2 * 1.5;
  col += vec3(0.2, 0.75, 0.85) * caust * (0.15 + 0.5 * fall) * 0.45 * u_intensity;

  // Bioluminescent marine snow & bokeh orbs on three depth planes.
  for (int k = 0; k < 3; k++) {
    float fk = float(k);
    float sc = 5.0 + fk * 7.0;
    vec2 sp = p * sc + mm * (fk + 1.0) * 0.6;
    sp.y -= t * (0.03 + fk * 0.025) * sc;
    sp.x += sin(sp.y * 0.5 + t * 0.3 + fk) * 0.3;
    vec2 si = floor(sp);
    vec2 sf = fract(sp) - 0.5;
    float h = hash21(si + fk * 19.0);
    if (h > 0.78) {
      vec2 d = sf - (hash22(si) - 0.5) * 0.5;
      float r = mix(0.28, 0.05, fk * 0.5);
      float l = length(d);
      float disc = ss(r, r * 0.7, l);
      float ring = ss(r * 0.1, 0.0, abs(l - r * 0.85)) * (1.0 - fk * 0.5);
      float tw = 0.5 + 0.5 * sin(t + h * 40.0);
      col += vec3(0.3, 0.9, 1.0) * (disc * (0.12 + fk * 0.3) + ring * 0.35) * tw * 0.6 * u_intensity;
    }
  }

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 8. Hoa Anh Đào ───────────────────────── */
const SAKURA = `
void main() {
  vec2 uv = v_uv;
  vec2 p = aspectUV();
  vec2 mm = mouseAspect();
  float asp = u_resolution.x / u_resolution.y;
  float t = u_time;

  vec3 col = mix(vec3(0.02, 0.012, 0.03), vec3(0.065, 0.026, 0.06), 1.0 - uv.y);

  // Full moon + plum night mist.
  vec2 mp = vec2((uv.x - 0.24) * asp, uv.y - 0.78);
  float md = length(mp);
  col += vec3(1.0, 0.9, 0.94) * ss(0.06, 0.054, md) * 0.75;
  col += vec3(0.42, 0.18, 0.3) * exp(-md * 4.5) * 0.35 * u_intensity;
  col += vec3(0.22, 0.07, 0.15) * fbm4(p * 2.0 + vec2(t * 0.02, 0.0)) * 0.45 * u_intensity;

  // Four depth layers: blurred far bokeh -> crisp foreground blossoms & notched petals.
  for (int k = 0; k < 4; k++) {
    float fk = float(k);
    float sc = 13.0 - fk * 3.0;
    vec2 wind = vec2(t * (0.05 + fk * 0.03), -t * (0.045 + fk * 0.028));
    vec2 sp = (p + mm * (0.03 + fk * 0.04)) * sc + wind * sc;
    sp.x += sin(sp.y * 0.6 + t * 0.5 + fk * 2.0) * 0.35;
    vec2 si = floor(sp);
    vec2 sf = fract(sp) - 0.5;
    float h = hash21(si + fk * 23.0);
    if (h > 0.72) {
      vec2 q = sf - (hash22(si) - 0.5) * 0.45;
      float spin = h > 0.86 ? 1.0 : -1.0;
      q = rot2(t * (0.3 + h) * spin + h * 20.0) * q;
      float blur = mix(0.11, 0.01, fk / 3.0);
      float d;
      float lr = length(q);
      if (fract(h * 7.0) > 0.5) {
        float R = 0.16 + 0.06 * fract(h * 5.0);
        float a = atan(q.y, q.x);
        d = lr - R * (0.45 + 0.55 * pow(abs(cos(a * 2.5)), 0.5));
      } else {
        vec2 pq = q * vec2(1.7, 1.0);
        float R = 0.13;
        d = length(pq) - R;
        d = max(d, -(length(pq - vec2(0.0, R * 1.05)) - R * 0.32));
      }
      float shape = ss(blur, -blur * 0.3, d);
      vec3 pc = mix(vec3(1.0, 0.84, 0.92), vec3(0.92, 0.42, 0.62), clamp(lr * 5.0, 0.0, 1.0));
      col = mix(col, pc * (0.22 + 0.42 * u_intensity), shape * (0.22 + fk * 0.2));
    }
  }

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 9. Mạch Cyber ───────────────────────── */
const CIRCUIT = `
// Returns (trace body+glow, travelling packet, via pad).
vec3 traceLayer(vec2 g, float seed, float t) {
  float row = floor(g.y);
  float fy = fract(g.y) - 0.5;
  float on = step(0.42, hash21(vec2(row, seed)));
  float segLen = 3.0 + floor(hash21(vec2(row, seed + 1.0)) * 4.0);
  float seg = floor(g.x / segLen);
  float fx = fract(g.x / segLen);
  float segOn = step(0.3, hash21(vec2(row * 7.0 + seg, seed + 2.0))) * on;
  float inSeg = step(0.04, fx) * step(fx, 0.96);
  float line = ss(0.07, 0.0, abs(fy)) * inSeg * segOn;
  float glow = exp(-abs(fy) * 12.0) * inSeg * segOn;
  float pd = min(length(vec2((fx - 0.04) * segLen, fy)), length(vec2((fx - 0.96) * segLen, fy)));
  float pad = (ss(0.17, 0.13, pd) - ss(0.08, 0.05, pd) * 0.75) * segOn;
  float dirv = hash21(vec2(row, seed + 3.0)) > 0.5 ? 1.0 : -1.0;
  float spd = 0.18 + hash21(vec2(row, seed + 4.0)) * 0.4;
  float fxd = dirv > 0.0 ? fx : 1.0 - fx;
  float packet = pow(fract(fxd - t * spd + hash21(vec2(row * 3.0 + seg, seed))), 16.0);
  return vec3(line + glow * 0.22, packet * (line + glow * 0.6), pad);
}

void main() {
  vec2 p = aspectUV();
  vec2 mm = mouseAspect();
  float t = u_time;
  vec2 gp = (p + mm * 0.04) * 7.0;

  vec3 col = vec3(0.006, 0.018, 0.014);
  // Silicon substrate micro-grid.
  col += vec3(0.02, 0.075, 0.055) * ss(0.07, 0.0, length(fract(gp * 4.0) - 0.5)) * 0.35;

  vec3 a = traceLayer(gp, 1.0, t);
  vec3 b = traceLayer(vec2(gp.y, gp.x) + 0.5, 11.0, t * 0.9);
  vec2 dg = rot2(0.7853982) * gp * 0.75;
  vec3 c = traceLayer(dg + 0.25, 23.0, t * 1.2) * 0.75;

  float body = a.x + b.x + c.x;
  float packets = a.y + b.y + c.y;
  float pads = a.z + b.z + c.z;

  float rd = length(p - mm);
  float near = 1.0 + exp(-rd * 4.0) * 0.8 * u_intensity;
  col += vec3(0.05, 0.42, 0.26) * body * 0.42 * near;
  col += mix(vec3(0.2, 1.0, 0.6), vec3(0.2, 0.9, 1.0), 0.5 + 0.5 * sin(t * 0.5 + p.x * 2.0)) * packets * 1.5 * u_intensity;
  col += vec3(0.25, 0.75, 0.5) * pads * 0.45 * near;

  // Holographic EMI radar pulse from the pointer.
  float rr = fract(t * 0.3);
  col += vec3(0.2, 1.0, 0.75) * exp(-abs(rd - rr * 0.9) * 70.0) * (1.0 - rr) * 0.5 * u_intensity;

  gl_FragColor = vec4(finish(col), 1.0);
}
`

/* ───────────────────────── 10. Hoàng Kim Đen ───────────────────────── */
const LUXE = `
float silkHeight(vec2 p, float t) {
  float w = fbm4(p * 1.1 + vec2(t * 0.4, -t * 0.3));
  return sin(p.x * 2.1 + p.y * 1.4 + w * 2.8 + t * 1.3) * 0.5
       + sin(-p.x * 1.2 + p.y * 3.0 + w * 1.5 + t * 0.9) * 0.22;
}

void main() {
  vec2 p = aspectUV();
  vec2 mm = mouseAspect();
  float t = u_time * 0.12;

  float e = 0.006;
  float h = silkHeight(p, t);
  float hx = silkHeight(p + vec2(e, 0.0), t) - h;
  float hy = silkHeight(p + vec2(0.0, e), t) - h;
  vec3 n = normalize(vec3(-hx / e * 0.09, -hy / e * 0.09, 1.0));

  float band = sin(p.x * 1.4 - p.y * 2.2 + h * 1.8 + t * 0.8) * 0.5 + 0.5;
  float gold = ss(0.58, 0.82, band);
  vec3 albedo = mix(vec3(0.02, 0.018, 0.016), vec3(0.78, 0.58, 0.26), gold);
  vec3 F0 = mix(vec3(0.05), albedo, gold);
  float rough = mix(0.42, 0.22, gold);
  float a2 = rough * rough * rough * rough;

  vec3 V = vec3(0.0, 0.0, 1.0);
  vec3 L1 = normalize(vec3(-0.5, 0.6, 0.7));
  vec3 L2 = normalize(vec3(mm - p, 0.45));

  vec3 col = albedo * 0.06;
  for (int k = 0; k < 2; k++) {
    vec3 L = k == 0 ? L1 : L2;
    float lw = k == 0 ? 0.7 : 1.1;
    vec3 H = normalize(L + V);
    float nl = max(dot(n, L), 0.0);
    float nh = max(dot(n, H), 0.0);
    float dd = nh * nh * (a2 - 1.0) + 1.0;
    float D = a2 / (3.14159 * dd * dd);
    vec3 F = F0 + (1.0 - F0) * pow(1.0 - max(dot(H, V), 0.0), 5.0);
    col += albedo * nl * 0.08 * lw;
    col += F * D * nl * 0.05 * lw * u_intensity;
  }

  // Brushed-fibre anisotropy + drifting golden micro-dust.
  col *= 0.88 + 0.12 * noise2d(rot2(0.6) * p * vec2(3.0, 220.0));
  col += vec3(1.0, 0.8, 0.45) * starLayer(p * 60.0 + vec2(t * 2.0, t * 1.2) + mm * 1.5, 0.94, u_time) * 0.55 * u_intensity;

  gl_FragColor = vec4(finish(col), 1.0);
}
`

const withHeader = (body: string) => `${GLSL_HEADER}\n${body}`

export const AMBIENT_FRAGMENT_SHADERS: Record<AmbientShaderId, string> = {
  sonMai: withHeader(SON_MAI),
  haLong: withHeader(HA_LONG),
  aurora: withHeader(AURORA),
  synthwave: withHeader(SYNTHWAVE),
  nebula: withHeader(NEBULA),
  ember: withHeader(EMBER),
  abyss: withHeader(ABYSS),
  sakura: withHeader(SAKURA),
  circuit: withHeader(CIRCUIT),
  luxe: withHeader(LUXE),
}
