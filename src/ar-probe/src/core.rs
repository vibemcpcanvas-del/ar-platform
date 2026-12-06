use ar_posix::PosixErrno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const CONTRACT_SCHEMA_JSON: &str = include_str!("../../../contracts/ar-probe.v1.schema.json");
pub const SCHEMA_VERSION: &str = "ar-posix.v1";
pub const CONTRACT_PATH: &str = "contracts/ar-probe.v1.schema.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NormalizedPoint {
    pub x: u16,
    pub y: u16,
}

impl NormalizedPoint {
    pub fn parse(raw: &str) -> Result<Self, ProbeError> {
        let parts: Vec<&str> = raw.split(',').collect();
        if parts.len() != 2 {
            return Err(ProbeError::einval(format!(
                "expected `--rel-point x,y`, got `{raw}`"
            )));
        }
        let x = parse_norm_coord(parts[0], "x")?;
        let y = parse_norm_coord(parts[1], "y")?;
        let pt = Self { x, y };
        pt.validate()?;
        Ok(pt)
    }

    pub fn validate(&self) -> Result<(), ProbeError> {
        if self.x > 1000 || self.y > 1000 {
            return Err(ProbeError::einval(format!(
                "normalized point ({}, {}) out of 0..=1000 range",
                self.x, self.y
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NormalizedRegion {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl NormalizedRegion {
    pub fn parse(raw: &str) -> Result<Self, ProbeError> {
        let parts: Vec<&str> = raw.split(',').collect();
        if parts.len() != 4 {
            return Err(ProbeError::einval(format!(
                "expected `--rel-rect x,y,w,h`, got `{raw}`"
            )));
        }
        let x = parse_norm_coord(parts[0], "x")?;
        let y = parse_norm_coord(parts[1], "y")?;
        let w = parse_norm_coord(parts[2], "w")?;
        let h = parse_norm_coord(parts[3], "h")?;
        let region = Self { x, y, w, h };
        region.validate()?;
        Ok(region)
    }

    pub fn validate(&self) -> Result<(), ProbeError> {
        if self.x > 1000 || self.y > 1000 || self.w > 1000 || self.h > 1000 {
            return Err(ProbeError::einval(format!(
                "normalized region ({}, {}, {}, {}) exceeds 0..=1000",
                self.x, self.y, self.w, self.h
            )));
        }
        if self.w == 0 || self.h == 0 {
            return Err(ProbeError::einval(
                "normalized region width and height must be > 0",
            ));
        }
        if u32::from(self.x) + u32::from(self.w) > 1000
            || u32::from(self.y) + u32::from(self.h) > 1000
        {
            return Err(ProbeError::einval(format!(
                "normalized region ({}, {}, {}, {}) overflows 1000 boundary",
                self.x, self.y, self.w, self.h
            )));
        }
        Ok(())
    }
}

fn parse_norm_coord(raw: &str, label: &str) -> Result<u16, ProbeError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('-') {
        return Err(ProbeError::einval(format!(
            "normalized `{label}` cannot be negative: `{trimmed}`"
        )));
    }
    trimmed.parse::<u16>().map_err(|e| {
        ProbeError::einval(format!("invalid normalized `{label}` `{trimmed}`: {e}"))
    })
}

pub fn parse_hwnd(raw: &str) -> Result<u64, ProbeError> {
    let trimmed = raw.trim();
    let val = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        if hex.is_empty() {
            return Err(ProbeError::einval(format!("empty hex HWND `{raw}`")));
        }
        u64::from_str_radix(hex, 16)
            .map_err(|e| ProbeError::einval(format!("invalid hex HWND `{raw}`: {e}")))?
    } else {
        trimmed
            .parse::<u64>()
            .map_err(|e| ProbeError::einval(format!("invalid decimal HWND `{raw}`: {e}")))?
    };
    if val == 0 {
        return Err(ProbeError::einval("HWND 0x0 is invalid"));
    }
    Ok(val)
}

pub fn format_hwnd(hwnd: u64) -> String {
    format!("0x{hwnd:X}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub fn from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Result<Self, ProbeError> {
        if right < left || bottom < top {
            return Err(ProbeError::einval(format!(
                "inverted pixel rect ({left}, {top}, {right}, {bottom})"
            )));
        }
        Ok(Self {
            left,
            top,
            right,
            bottom,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        })
    }
}

pub fn norm_to_client_px(rel: u16, span: u32) -> Result<u32, ProbeError> {
    if rel > 1000 {
        return Err(ProbeError::einval(format!(
            "normalized coordinate {rel} exceeds 1000"
        )));
    }
    if span == 0 {
        return Err(ProbeError::einval("client dimension is 0"));
    }
    let px = (u64::from(rel) * u64::from(span)) / 1000;
    Ok((px as u32).min(span - 1))
}

pub fn norm_region_to_client_rect(
    region: NormalizedRegion,
    client_width: u32,
    client_height: u32,
) -> Result<PixelRect, ProbeError> {
    region.validate()?;
    if client_width == 0 || client_height == 0 {
        return Err(ProbeError::einval(
            "cannot map normalized region onto zero-sized client area",
        ));
    }
    let left = ((u64::from(region.x) * u64::from(client_width)) / 1000) as u32;
    let top = ((u64::from(region.y) * u64::from(client_height)) / 1000) as u32;
    let right_raw =
        ((u64::from(region.x + region.w) * u64::from(client_width)) / 1000).max(u64::from(left) + 1);
    let bottom_raw = ((u64::from(region.y + region.h) * u64::from(client_height)) / 1000)
        .max(u64::from(top) + 1);
    let right = (right_raw as u32).min(client_width);
    let bottom = (bottom_raw as u32).min(client_height);
    if right <= left || bottom <= top {
        return Err(ProbeError::einval(
            "mapped client pixel region has zero area",
        ));
    }
    PixelRect::from_ltrb(left as i32, top as i32, right as i32, bottom as i32)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeWindowInfo {
    pub hwnd: String,
    pub pid: u32,
    pub title: String,
    pub client_rect: PixelRect,
    pub is_foreground: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointSample {
    pub rel_x: u16,
    pub rel_y: u16,
    pub client_x: i32,
    pub client_y: i32,
    pub hex_color: String,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionDigest {
    pub rel_x: u16,
    pub rel_y: u16,
    pub rel_w: u16,
    pub rel_h: u16,
    pub client_rect: PixelRect,
    pub sha256: String,
    pub avg_r: u8,
    pub avg_g: u8,
    pub avg_b: u8,
    pub avg_luminance: f64,
    pub pixel_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeWindowsOutput {
    pub schema_version: String,
    pub ok: bool,
    pub command: String,
    pub windows: Vec<ProbeWindowInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeInspectOutput {
    pub schema_version: String,
    pub ok: bool,
    pub command: String,
    pub window: ProbeWindowInfo,
    pub point: Option<PointSample>,
    pub region: Option<RegionDigest>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeFrameOutput {
    pub schema_version: String,
    pub ok: bool,
    pub command: String,
    pub image_width: u32,
    pub image_height: u32,
    pub client_rect: PixelRect,
    pub sha256: String,
    pub dominant_hex: String,
    pub avg_r: u8,
    pub avg_g: u8,
    pub avg_b: u8,
    pub avg_luminance: f64,
    pub hit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeContractOutput {
    pub schema_version: String,
    pub ok: bool,
    pub command: String,
    pub tool: String,
    pub tool_version: String,
    pub contract_path: String,
    pub schema_sha256: String,
    pub schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeErrorOutput {
    pub schema_version: String,
    pub ok: bool,
    pub errno: PosixErrno,
    pub error: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeError {
    pub errno: PosixErrno,
    pub message: String,
    pub hint: Option<String>,
}

impl ProbeError {
    pub fn einval(message: impl Into<String>) -> Self {
        Self {
            errno: PosixErrno::Einval,
            message: message.into(),
            hint: None,
        }
    }

    pub fn enodev(message: impl Into<String>) -> Self {
        Self {
            errno: PosixErrno::Enodev,
            message: message.into(),
            hint: None,
        }
    }

    pub fn eacces(message: impl Into<String>) -> Self {
        Self {
            errno: PosixErrno::Eacces,
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn exit_code(&self) -> i32 {
        self.errno as i32
    }

    pub fn to_error_output(&self) -> ProbeErrorOutput {
        ProbeErrorOutput {
            schema_version: SCHEMA_VERSION.to_string(),
            ok: false,
            errno: self.errno,
            error: self.message.clone(),
            hint: self.hint.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BgraStats {
    pub sha256: String,
    pub avg_r: u8,
    pub avg_g: u8,
    pub avg_b: u8,
    pub avg_luminance: f64,
    pub pixel_count: usize,
}

pub fn format_hex_rgb(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn normalize_expected_hex(raw: &str) -> Result<String, ProbeError> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix('#')
        .ok_or_else(|| ProbeError::einval(format!("--expected-hex must start with `#`: `{raw}`")))?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ProbeError::einval(format!(
            "--expected-hex must be #RRGGBB, got `{raw}`"
        )));
    }
    Ok(format!("#{}", hex.to_ascii_uppercase()))
}

fn normalize_expected_sha256(raw: &str) -> Result<String, ProbeError> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ProbeError::einval(format!(
            "--expected-sha256 must be 64 hex chars, got `{raw}`"
        )));
    }
    Ok(trimmed.to_ascii_lowercase())
}

pub fn probe_frame_rgba(
    rgba: &[u8],
    img_width: u32,
    img_height: u32,
    region: NormalizedRegion,
    expected_hex: Option<&str>,
    expected_sha256: Option<&str>,
) -> Result<ProbeFrameOutput, ProbeError> {
    if img_width == 0 || img_height == 0 {
        return Err(ProbeError::einval("image dimensions must be > 0"));
    }
    let expected_rgba_len = (img_width as usize)
        .checked_mul(img_height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| ProbeError::einval("image dimensions overflow"))?;
    if rgba.len() != expected_rgba_len {
        return Err(ProbeError::einval(format!(
            "RGBA buffer length {} does not match {}x{}x4",
            rgba.len(),
            img_width,
            img_height
        )));
    }
    if expected_hex.is_none() && expected_sha256.is_none() {
        return Err(ProbeError::einval(
            "probe-frame requires `--expected-hex` and/or `--expected-sha256`",
        ));
    }
    let exp_hex = expected_hex.map(normalize_expected_hex).transpose()?;
    let exp_sha = expected_sha256.map(normalize_expected_sha256).transpose()?;

    let px_rect = norm_region_to_client_rect(region, img_width, img_height)?;
    let mut bgra = Vec::with_capacity((px_rect.width as usize) * (px_rect.height as usize) * 4);
    for y in (px_rect.top as u32)..(px_rect.bottom as u32) {
        for x in (px_rect.left as u32)..(px_rect.right as u32) {
            let idx = ((y * img_width + x) * 4) as usize;
            bgra.push(rgba[idx + 2]);
            bgra.push(rgba[idx + 1]);
            bgra.push(rgba[idx]);
            bgra.push(rgba[idx + 3]);
        }
    }

    let stats = compute_bgra_digest(&bgra, (px_rect.width as usize) * (px_rect.height as usize))?;
    let dominant_hex = format_hex_rgb(stats.avg_r, stats.avg_g, stats.avg_b);
    let hex_ok = exp_hex.as_ref().is_none_or(|h| *h == dominant_hex);
    let sha_ok = exp_sha.as_ref().is_none_or(|s| *s == stats.sha256);

    Ok(ProbeFrameOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: true,
        command: "probe-frame".to_string(),
        image_width: img_width,
        image_height: img_height,
        client_rect: px_rect,
        sha256: stats.sha256,
        dominant_hex,
        avg_r: stats.avg_r,
        avg_g: stats.avg_g,
        avg_b: stats.avg_b,
        avg_luminance: stats.avg_luminance,
        hit: hex_ok && sha_ok,
    })
}

/// Returns `true` when every pixel's R, G, and B channels in a BGRA buffer are zero.
pub fn is_all_rgb_zero(bgra: &[u8]) -> bool {
    !bgra.is_empty() && bgra.chunks_exact(4).all(|px| px[0] == 0 && px[1] == 0 && px[2] == 0)
}

/// 4-tier capture fallback order per ADR-001.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureTier {
    WgcFramePool,
    PrintWindowRenderFullContent,
    PrintWindowClientOnly,
    BitBlt,
}

/// Pure selector verifying the 4-tier capture fallback order.
pub fn select_capture_tier<F>(mut try_tier: F) -> Option<(CaptureTier, Vec<u8>)>
where
    F: FnMut(CaptureTier) -> Option<Vec<u8>>,
{
    let order = [
        CaptureTier::WgcFramePool,
        CaptureTier::PrintWindowRenderFullContent,
        CaptureTier::PrintWindowClientOnly,
        CaptureTier::BitBlt,
    ];
    for tier in order {
        if let Some(buf) = try_tier(tier) {
            if !is_all_rgb_zero(&buf) {
                return Some((tier, buf));
            }
        }
    }
    None
}

/// Maps a client-relative pixel coordinate to virtual desktop coordinates (supports negative origins & DPI scaling).
#[cfg(test)]
pub fn client_px_to_virtual_screen(
    client_px_x: i32,
    client_px_y: i32,
    virtual_origin_x: i32,
    virtual_origin_y: i32,
    dpi_percent: u32,
) -> Result<(i32, i32), ProbeError> {
    if dpi_percent == 0 {
        return Err(ProbeError::einval("dpi_percent must be > 0"));
    }
    let sx = virtual_origin_x + ((i64::from(client_px_x) * i64::from(dpi_percent)) / 100) as i32;
    let sy = virtual_origin_y + ((i64::from(client_px_y) * i64::from(dpi_percent)) / 100) as i32;
    Ok((sx, sy))
}

/// Maps virtual desktop screen coordinates (including negative `SM_XVIRTUALSCREEN`/`SM_YVIRTUALSCREEN`)
/// to `MOUSE_VIRTUAL_DESKTOP` `0..=65535` absolute coordinates.
pub fn virtual_screen_to_mouse_normalized(
    screen_x: i32,
    screen_y: i32,
    virtual_left: i32,
    virtual_top: i32,
    virtual_width: i32,
    virtual_height: i32,
) -> Result<(u16, u16), ProbeError> {
    if virtual_width <= 0 || virtual_height <= 0 {
        return Err(ProbeError::einval("virtual desktop dimensions must be > 0"));
    }
    let rel_x = (i64::from(screen_x) - i64::from(virtual_left)).clamp(0, i64::from(virtual_width - 1));
    let rel_y = (i64::from(screen_y) - i64::from(virtual_top)).clamp(0, i64::from(virtual_height - 1));
    let nx = ((rel_x * 65535) / i64::from(virtual_width.max(1))) as u16;
    let ny = ((rel_y * 65535) / i64::from(virtual_height.max(1))) as u16;
    Ok((nx, ny))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn compute_bgra_digest(bgra: &[u8], expected_pixels: usize) -> Result<BgraStats, ProbeError> {
    if expected_pixels == 0 {
        return Err(ProbeError::einval("region pixel_count cannot be 0"));
    }
    let expected_len = expected_pixels
        .checked_mul(4)
        .ok_or_else(|| ProbeError::einval("region byte size overflow"))?;
    if bgra.len() != expected_len {
        return Err(ProbeError::enodev(format!(
            "captured BGRA buffer length {} does not match expected {}",
            bgra.len(),
            expected_len
        )));
    }

    let mut sum_r: u64 = 0;
    let mut sum_g: u64 = 0;
    let mut sum_b: u64 = 0;
    for chunk in bgra.chunks_exact(4) {
        sum_b += u64::from(chunk[0]);
        sum_g += u64::from(chunk[1]);
        sum_r += u64::from(chunk[2]);
    }

    let count = expected_pixels as f64;
    let mean_r = sum_r as f64 / count;
    let mean_g = sum_g as f64 / count;
    let mean_b = sum_b as f64 / count;
    let avg_luminance = ((0.2126 * mean_r + 0.7152 * mean_g + 0.0722 * mean_b) * 10_000.0).round()
        / 10_000.0;

    Ok(BgraStats {
        sha256: sha256_hex(bgra),
        avg_r: mean_r.round() as u8,
        avg_g: mean_g.round() as u8,
        avg_b: mean_b.round() as u8,
        avg_luminance,
        pixel_count: expected_pixels,
    })
}

pub fn build_contract_output() -> Result<ProbeContractOutput, ProbeError> {
    let schema: serde_json::Value = serde_json::from_str(CONTRACT_SCHEMA_JSON).map_err(|e| {
        ProbeError::einval(format!("embedded contract schema is invalid JSON: {e}"))
    })?;
    Ok(ProbeContractOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: true,
        command: "contract".to_string(),
        tool: env!("CARGO_PKG_NAME").to_string(),
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        contract_path: CONTRACT_PATH.to_string(),
        schema_sha256: sha256_hex(CONTRACT_SCHEMA_JSON.as_bytes()),
        schema,
    })
}

pub trait ProbeBackend {
    fn list_windows(&self, title_contains: Option<&str>) -> Result<Vec<ProbeWindowInfo>, ProbeError>;
    fn inspect_window(&self, hwnd: u64) -> Result<ProbeWindowInfo, ProbeError>;
    fn sample_point(&self, hwnd: u64, client_x: i32, client_y: i32) -> Result<(u8, u8, u8), ProbeError>;
    fn capture_region(&self, hwnd: u64, rect: PixelRect) -> Result<Vec<u8>, ProbeError>;
}

pub fn run_windows(
    backend: &dyn ProbeBackend,
    title_contains: Option<&str>,
) -> Result<ProbeWindowsOutput, ProbeError> {
    let windows = backend.list_windows(title_contains)?;
    Ok(ProbeWindowsOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: true,
        command: "windows".to_string(),
        windows,
    })
}

pub fn run_inspect(
    backend: &dyn ProbeBackend,
    hwnd: u64,
    rel_point: Option<NormalizedPoint>,
    rel_region: Option<NormalizedRegion>,
) -> Result<ProbeInspectOutput, ProbeError> {
    if let Some(pt) = rel_point {
        pt.validate()?;
    }
    if let Some(reg) = rel_region {
        reg.validate()?;
    }

    let window = backend.inspect_window(hwnd)?;
    let width = window.client_rect.width;
    let height = window.client_rect.height;
    if width == 0 || height == 0 {
        return Err(ProbeError::enodev(format!(
            "window {} has zero-sized client area ({}x{})",
            window.hwnd, width, height
        )));
    }

    let point = match rel_point {
        Some(pt) => {
            let cx = norm_to_client_px(pt.x, width)? as i32;
            let cy = norm_to_client_px(pt.y, height)? as i32;
            let (r, g, b) = backend.sample_point(hwnd, cx, cy)?;
            Some(PointSample {
                rel_x: pt.x,
                rel_y: pt.y,
                client_x: cx,
                client_y: cy,
                hex_color: format_hex_rgb(r, g, b),
                r,
                g,
                b,
            })
        }
        None => None,
    };

    let region = match rel_region {
        Some(reg) => {
            let px_rect = norm_region_to_client_rect(reg, width, height)?;
            let bgra = backend.capture_region(hwnd, px_rect)?;
            let expected_pixels = (px_rect.width as usize)
                .checked_mul(px_rect.height as usize)
                .ok_or_else(|| ProbeError::einval("region pixel count overflow"))?;
            let stats = compute_bgra_digest(&bgra, expected_pixels)?;
            Some(RegionDigest {
                rel_x: reg.x,
                rel_y: reg.y,
                rel_w: reg.w,
                rel_h: reg.h,
                client_rect: px_rect,
                sha256: stats.sha256,
                avg_r: stats.avg_r,
                avg_g: stats.avg_g,
                avg_b: stats.avg_b,
                avg_luminance: stats.avg_luminance,
                pixel_count: stats.pixel_count,
            })
        }
        None => None,
    };

    Ok(ProbeInspectOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: true,
        command: "inspect".to_string(),
        window,
        point,
        region,
    })
}

#[derive(Debug, Clone)]
pub struct MockWindow {
    pub hwnd: u64,
    pub pid: u32,
    pub title: String,
    pub visible: bool,
    pub iconic: bool,
    pub accessible: bool,
    pub client_rect: PixelRect,
    pub pixels_bgra: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct MockProbeBackend {
    pub foreground_hwnd: u64,
    pub windows: BTreeMap<u64, MockWindow>,
}

impl MockProbeBackend {
    pub fn with_sample_window(hwnd: u64, is_foreground: bool) -> Self {
        let width = 100u32;
        let height = 100u32;
        let mut pixels_bgra = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y * width + x) * 4) as usize;
                // Deterministic BGRA pattern: B=16, G=128, R=240
                pixels_bgra[idx] = 16;
                pixels_bgra[idx + 1] = 128;
                pixels_bgra[idx + 2] = 240;
                pixels_bgra[idx + 3] = 255;
            }
        }
        let mut windows = BTreeMap::new();
        windows.insert(
            hwnd,
            MockWindow {
                hwnd,
                pid: 4242,
                title: "Mock Target Window".to_string(),
                visible: true,
                iconic: false,
                accessible: true,
                client_rect: PixelRect::from_ltrb(0, 0, width as i32, height as i32).unwrap(),
                pixels_bgra,
            },
        );
        Self {
            foreground_hwnd: if is_foreground { hwnd } else { hwnd + 1 },
            windows,
        }
    }
}

impl ProbeBackend for MockProbeBackend {
    fn list_windows(&self, title_contains: Option<&str>) -> Result<Vec<ProbeWindowInfo>, ProbeError> {
        let needle = title_contains.map(str::to_lowercase);
        let mut out = Vec::new();
        for w in self.windows.values() {
            if !w.visible || !w.accessible {
                continue;
            }
            if let Some(ref sub) = needle {
                if !w.title.to_lowercase().contains(sub) {
                    continue;
                }
            }
            out.push(ProbeWindowInfo {
                hwnd: format_hwnd(w.hwnd),
                pid: w.pid,
                title: w.title.clone(),
                client_rect: w.client_rect,
                is_foreground: w.hwnd == self.foreground_hwnd,
            });
        }
        Ok(out)
    }

    fn inspect_window(&self, hwnd: u64) -> Result<ProbeWindowInfo, ProbeError> {
        let w = self
            .windows
            .get(&hwnd)
            .ok_or_else(|| ProbeError::enodev(format!("HWND {} not found", format_hwnd(hwnd))))?;
        if !w.accessible {
            return Err(ProbeError::eacces(format!(
                "HWND {} is not accessible",
                format_hwnd(hwnd)
            )));
        }
        if !w.visible {
            return Err(ProbeError::enodev(format!(
                "HWND {} is not visible",
                format_hwnd(hwnd)
            )));
        }
        if w.iconic {
            return Err(ProbeError::einval(format!(
                "HWND {} is minimized (IsIconic)",
                format_hwnd(hwnd)
            )));
        }
        Ok(ProbeWindowInfo {
            hwnd: format_hwnd(w.hwnd),
            pid: w.pid,
            title: w.title.clone(),
            client_rect: w.client_rect,
            is_foreground: w.hwnd == self.foreground_hwnd,
        })
    }

    fn sample_point(&self, hwnd: u64, client_x: i32, client_y: i32) -> Result<(u8, u8, u8), ProbeError> {
        let w = self
            .windows
            .get(&hwnd)
            .ok_or_else(|| ProbeError::enodev(format!("HWND {} not found", format_hwnd(hwnd))))?;
        if client_x < 0
            || client_y < 0
            || (client_x as u32) >= w.client_rect.width
            || (client_y as u32) >= w.client_rect.height
        {
            return Err(ProbeError::einval("client point out of bounds"));
        }
        let idx = ((client_y as u32 * w.client_rect.width + client_x as u32) * 4) as usize;
        Ok((
            w.pixels_bgra[idx + 2],
            w.pixels_bgra[idx + 1],
            w.pixels_bgra[idx],
        ))
    }

    fn capture_region(&self, hwnd: u64, rect: PixelRect) -> Result<Vec<u8>, ProbeError> {
        let w = self
            .windows
            .get(&hwnd)
            .ok_or_else(|| ProbeError::enodev(format!("HWND {} not found", format_hwnd(hwnd))))?;
        if rect.left < 0
            || rect.top < 0
            || (rect.right as u32) > w.client_rect.width
            || (rect.bottom as u32) > w.client_rect.height
        {
            return Err(ProbeError::einval("capture rect out of client bounds"));
        }
        let mut out = Vec::with_capacity((rect.width * rect.height * 4) as usize);
        for y in (rect.top as u32)..(rect.bottom as u32) {
            for x in (rect.left as u32)..(rect.right as u32) {
                let idx = ((y * w.client_rect.width + x) * 4) as usize;
                out.extend_from_slice(&w.pixels_bgra[idx..idx + 4]);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_out_of_bounds_normalized_coordinates() {
        assert!(NormalizedPoint::parse("1001,500").is_err());
        assert!(NormalizedPoint::parse("-1,500").is_err());
        assert!(NormalizedPoint::parse("500").is_err());

        assert!(NormalizedRegion::parse("900,0,101,10").is_err());
        assert!(NormalizedRegion::parse("0,900,10,101").is_err());
        assert!(NormalizedRegion::parse("0,0,0,10").is_err());
        assert!(NormalizedRegion::parse("0,0,10,0").is_err());
        assert!(NormalizedRegion::parse("-5,0,10,10").is_err());

        assert!(NormalizedPoint::parse("1000,1000").is_ok());
        assert!(NormalizedRegion::parse("0,0,1000,1000").is_ok());
    }

    #[test]
    fn rejects_invalid_hwnd_and_minimized_window() {
        assert!(parse_hwnd("0x0").is_err());
        assert!(parse_hwnd("0").is_err());
        assert!(parse_hwnd("0x").is_err());
        assert!(parse_hwnd("not_a_hwnd").is_err());
        assert_eq!(parse_hwnd("0x1234").unwrap(), 0x1234);
        assert_eq!(parse_hwnd("4660").unwrap(), 0x1234);

        let mut backend = MockProbeBackend::with_sample_window(0x1234, true);
        assert!(run_inspect(&backend, 0x9999, None, None).is_err());

        backend.windows.get_mut(&0x1234).unwrap().iconic = true;
        let err = run_inspect(&backend, 0x1234, None, None).unwrap_err();
        assert_eq!(err.errno, PosixErrno::Einval);
    }

    #[test]
    fn inspect_reports_focus_color_and_deterministic_sha256() {
        let fg_backend = MockProbeBackend::with_sample_window(0x1234, true);
        let bg_backend = MockProbeBackend::with_sample_window(0x1234, false);

        let pt = NormalizedPoint::parse("500,300").unwrap();
        let reg = NormalizedRegion::parse("100,100,200,200").unwrap();

        let res_fg = run_inspect(&fg_backend, 0x1234, Some(pt), Some(reg)).unwrap();
        let res_bg = run_inspect(&bg_backend, 0x1234, Some(pt), Some(reg)).unwrap();

        assert!(res_fg.window.is_foreground);
        assert!(!res_bg.window.is_foreground);

        let point = res_fg.point.as_ref().unwrap();
        assert_eq!(point.client_x, 50);
        assert_eq!(point.client_y, 30);
        assert_eq!(point.hex_color, "#F08010");
        assert_eq!((point.r, point.g, point.b), (240, 128, 16));

        let reg_fg = res_fg.region.as_ref().unwrap();
        let reg_bg = res_bg.region.as_ref().unwrap();
        assert_eq!(reg_fg.sha256, reg_bg.sha256);
        assert_eq!(reg_fg.sha256.len(), 64);
        assert_eq!((reg_fg.avg_r, reg_fg.avg_g, reg_fg.avg_b), (240, 128, 16));
        assert!(reg_fg.avg_luminance > 140.0 && reg_fg.avg_luminance < 145.0);
    }

    #[test]
    fn denies_unknown_fields_and_matches_contract_schema() {
        let bad_json = r#"{"schema_version":"ar-posix.v1","ok":true,"command":"windows","windows":[],"extra":1}"#;
        assert!(serde_json::from_str::<ProbeWindowsOutput>(bad_json).is_err());

        let contract = build_contract_output().unwrap();
        assert_eq!(contract.schema_version, "ar-posix.v1");
        assert_eq!(contract.tool, "ar-probe");
        assert_eq!(contract.contract_path, "contracts/ar-probe.v1.schema.json");
        assert_eq!(contract.schema_sha256.len(), 64);
        assert_eq!(
            contract.schema.get("title").and_then(|v| v.as_str()),
            Some("ArProbeV1")
        );
    }

    #[test]
    fn detects_all_black_bgra_and_maps_negative_virtual_desktop_and_dpi() {
        assert!(is_all_rgb_zero(&[0, 0, 0, 255, 0, 0, 0, 0]));
        assert!(!is_all_rgb_zero(&[0, 0, 1, 255]));
        assert!(!is_all_rgb_zero(&[]));

        // Secondary monitor left/above primary (-1920, -1080) at 125% and 150% DPI
        let cx = norm_to_client_px(500, 800).unwrap() as i32; // 400
        let cy = norm_to_client_px(250, 600).unwrap() as i32; // 150
        assert_eq!((cx, cy), (400, 150));

        let (sx_125, sy_125) = client_px_to_virtual_screen(cx, cy, -1920, -1080, 125).unwrap();
        assert_eq!((sx_125, sy_125), (-1420, -893));

        let (sx_150, sy_150) = client_px_to_virtual_screen(cx, cy, -1920, -1080, 150).unwrap();
        assert_eq!((sx_150, sy_150), (-1320, -855));
    }

    #[test]
    fn probe_frame_matches_positive_and_rejects_negative_rgba() {
        let mut rgba = vec![0u8; 10 * 10 * 4];
        for px in rgba.chunks_exact_mut(4) {
            px[0] = 0x10;
            px[1] = 0x80;
            px[2] = 0xF0;
            px[3] = 0xFF;
        }
        let region = NormalizedRegion::parse("0,0,500,500").unwrap();
        let pos = probe_frame_rgba(&rgba, 10, 10, region, Some("#1080F0"), None).unwrap();
        assert!(pos.hit);
        assert_eq!(pos.dominant_hex, "#1080F0");
        assert_eq!(pos.sha256.len(), 64);

        let neg = probe_frame_rgba(&rgba, 10, 10, region, Some("#FFFFFF"), None).unwrap();
        assert!(!neg.hit);

        let sha_hit = probe_frame_rgba(&rgba, 10, 10, region, None, Some(&pos.sha256)).unwrap();
        assert!(sha_hit.hit);

        assert!(probe_frame_rgba(&rgba, 10, 10, region, None, None).is_err());
    }

    #[test]
    fn capture_4_tier_fallback_and_negative_virtual_desktop_mouse_mapping() {
        let mut attempts = Vec::new();
        let res = select_capture_tier(|tier| {
            attempts.push(tier);
            match tier {
                CaptureTier::WgcFramePool => None,
                CaptureTier::PrintWindowRenderFullContent => Some(vec![0, 0, 0, 255]), // all black
                CaptureTier::PrintWindowClientOnly => Some(vec![10, 20, 30, 255]),
                CaptureTier::BitBlt => Some(vec![99, 99, 99, 255]),
            }
        });
        assert_eq!(
            attempts,
            vec![
                CaptureTier::WgcFramePool,
                CaptureTier::PrintWindowRenderFullContent,
                CaptureTier::PrintWindowClientOnly,
            ]
        );
        assert_eq!(res.unwrap().0, CaptureTier::PrintWindowClientOnly);

        // Dual monitor: secondary monitor at (-1920, -1080), total virtual desktop 3840x2160
        let (mx, my) =
            virtual_screen_to_mouse_normalized(-1920, -1080, -1920, -1080, 3840, 2160).unwrap();
        assert_eq!((mx, my), (0, 0));

        let (mx_mid, my_mid) =
            virtual_screen_to_mouse_normalized(0, 0, -1920, -1080, 3840, 2160).unwrap();
        assert!((32760..=32775).contains(&mx_mid));
        assert!((32760..=32775).contains(&my_mid));
    }
}
