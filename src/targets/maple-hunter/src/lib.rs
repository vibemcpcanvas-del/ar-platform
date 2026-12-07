use ar_posix::ports::{Blackboard, CapturedFrame, DomainSensorPack, SensorProfileSimple};
use ar_posix::NormalizedRect;

#[derive(Debug, Clone)]
pub struct MapleHunterConfig {
    pub minimap_roi: NormalizedRect,
    pub summon_a_roi: NormalizedRect,
    pub summon_b_roi: NormalizedRect,
    pub rune_roi: NormalizedRect,
    pub modal_roi: NormalizedRect,
    pub left_bound: i32,
    pub right_bound: i32,
    pub marker_rgb: (u8, u8, u8),
    pub summon_active_rgb: (u8, u8, u8),
    pub rune_rgb: (u8, u8, u8),
    pub modal_rgb: (u8, u8, u8),
    pub color_tolerance: u8,
    pub portal_jump_threshold: i32,
    pub move_epsilon: i32,
    pub tick_interval_ms: u64,
}

impl Default for MapleHunterConfig {
    fn default() -> Self {
        Self {
            minimap_roi: NormalizedRect {
                left: 0,
                top: 0,
                right: 250,
                bottom: 200,
            },
            summon_a_roi: NormalizedRect {
                left: 700,
                top: 800,
                right: 780,
                bottom: 920,
            },
            summon_b_roi: NormalizedRect {
                left: 800,
                top: 800,
                right: 880,
                bottom: 920,
            },
            rune_roi: NormalizedRect {
                left: 250,
                top: 100,
                right: 750,
                bottom: 260,
            },
            modal_roi: NormalizedRect {
                left: 300,
                top: 300,
                right: 700,
                bottom: 700,
            },
            left_bound: 200,
            right_bound: 800,
            marker_rgb: (255, 220, 0),
            summon_active_rgb: (40, 180, 90),
            rune_rgb: (180, 70, 220),
            modal_rgb: (200, 40, 40),
            color_tolerance: 20,
            portal_jump_threshold: 150,
            move_epsilon: 5,
            tick_interval_ms: 2000,
        }
    }
}

pub struct MapleHunterSensorPack {
    cfg: MapleHunterConfig,
    rune_streak: u32,
    modal_streak: u32,
    prev_xy: Option<(i32, i32)>,
    elapsed_ms: u64,
    loot_elapsed_ms: u64,
    non_move_streak: u32,
}

impl MapleHunterSensorPack {
    pub fn new(cfg: MapleHunterConfig) -> Self {
        Self {
            cfg,
            rune_streak: 0,
            modal_streak: 0,
            prev_xy: None,
            elapsed_ms: 0,
            loot_elapsed_ms: 0,
            non_move_streak: 0,
        }
    }

    fn rgb_matches(r: u8, g: u8, b: u8, target: (u8, u8, u8), tol: u8) -> bool {
        r.abs_diff(target.0) <= tol
            && g.abs_diff(target.1) <= tol
            && b.abs_diff(target.2) <= tol
    }

    fn roi_pixel_bounds(
        roi: NormalizedRect,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32, u32, u32), String> {
        if roi.validate().is_err() || width == 0 || height == 0 {
            return Err("invalid ROI or empty frame".to_string());
        }
        let x0 = ((u64::from(roi.left) * u64::from(width)) / 1000) as u32;
        let y0 = ((u64::from(roi.top) * u64::from(height)) / 1000) as u32;
        let x1 = (((u64::from(roi.right) * u64::from(width)) / 1000).max(u64::from(x0) + 1))
            .min(u64::from(width)) as u32;
        let y1 = (((u64::from(roi.bottom) * u64::from(height)) / 1000).max(u64::from(y0) + 1))
            .min(u64::from(height)) as u32;
        Ok((x0, y0, x1, y1))
    }

    fn roi_has_color(
        &self,
        frame: &CapturedFrame,
        roi: NormalizedRect,
        target: (u8, u8, u8),
    ) -> Result<bool, String> {
        let (x0, y0, x1, y1) = Self::roi_pixel_bounds(roi, frame.width, frame.height)?;
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = ((y * frame.width + x) * 4) as usize;
                let (b, g, r) = (frame.bgra[idx], frame.bgra[idx + 1], frame.bgra[idx + 2]);
                if Self::rgb_matches(r, g, b, target, self.cfg.color_tolerance) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn detect_minimap_xy(&self, frame: &CapturedFrame) -> Result<Option<(i32, i32)>, String> {
        let (x0, y0, x1, y1) =
            Self::roi_pixel_bounds(self.cfg.minimap_roi, frame.width, frame.height)?;
        let mut sum_x: u64 = 0;
        let mut sum_y: u64 = 0;
        let mut count: u64 = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = ((y * frame.width + x) * 4) as usize;
                let (b, g, r) = (frame.bgra[idx], frame.bgra[idx + 1], frame.bgra[idx + 2]);
                if Self::rgb_matches(r, g, b, self.cfg.marker_rgb, self.cfg.color_tolerance) {
                    sum_x += u64::from(x - x0);
                    sum_y += u64::from(y - y0);
                    count += 1;
                }
            }
        }
        if count == 0 {
            return Ok(None);
        }
        let span_x = u64::from((x1 - x0).max(1));
        let span_y = u64::from((y1 - y0).max(1));
        let avg_local_x = sum_x / count;
        let avg_local_y = sum_y / count;
        let norm_x = ((avg_local_x * 1000) / span_x).min(1000) as i32;
        let norm_y = ((avg_local_y * 1000) / span_y).min(1000) as i32;
        Ok(Some((norm_x, norm_y)))
    }
}

impl DomainSensorPack for MapleHunterSensorPack {
    fn sense(
        &mut self,
        frame: &CapturedFrame,
        profile: &SensorProfileSimple,
        bb: &mut Blackboard,
    ) -> Result<(), String> {
        let expected_len = (frame.width as usize)
            .checked_mul(frame.height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "frame dimensions overflow".to_string())?;
        if frame.bgra.len() != expected_len {
            return Err("frame BGRA length mismatch".to_string());
        }

        bb.event.is_foreground = frame.is_foreground;
        if let (Some(ew), Some(eh)) = (
            profile.target_window.get("expected_width").and_then(|v| v.as_u64()),
            profile.target_window.get("expected_height").and_then(|v| v.as_u64()),
        ) {
            bb.event.resolution_changed =
                u64::from(frame.width) != ew || u64::from(frame.height) != eh;
        }

        let interval = profile
            .thresholds
            .get("loop_interval_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(self.cfg.tick_interval_ms);
        self.elapsed_ms = self.elapsed_ms.saturating_add(interval);
        self.loot_elapsed_ms = self.loot_elapsed_ms.saturating_add(interval);
        bb.elapsed_ms = self.elapsed_ms;
        bb.loot_elapsed_ms = self.loot_elapsed_ms;
        bb.erupt_due = self.elapsed_ms >= 18_000 && (self.elapsed_ms % 18_000) < interval;
        bb.swell_due = self.elapsed_ms >= 20_000 && (self.elapsed_ms % 20_000) < interval;
        bb.fountain_due = self.elapsed_ms >= 60_000 && (self.elapsed_ms % 60_000) < interval;
        bb.burst_due = self.elapsed_ms >= 60_000 && (self.elapsed_ms % 60_000) < interval;

        if let Some((mx, my)) = self.detect_minimap_xy(frame)? {
            bb.event.minimap_x = mx;
            bb.player_x = mx;
            bb.player_y = my;
            bb.at_left_edge = mx <= self.cfg.left_bound;
            bb.at_right_edge = mx >= self.cfg.right_bound;

            if let Some((px, py)) = self.prev_xy {
                let dx = i64::from(mx - px);
                let dy = i64::from(my - py);
                let dist_sq = dx * dx + dy * dy;
                let thresh = i64::from(self.cfg.portal_jump_threshold);
                let eps = i64::from(self.cfg.move_epsilon);
                bb.portal_jump_detected = dist_sq >= thresh * thresh;
                if dist_sq <= eps * eps {
                    self.non_move_streak = self.non_move_streak.saturating_add(1);
                } else {
                    self.non_move_streak = 0;
                }
            } else {
                bb.portal_jump_detected = false;
            }
            self.prev_xy = Some((mx, my));
            bb.non_move_streak = self.non_move_streak;
            bb.micro_step_required = self.non_move_streak >= 30;
        } else {
            bb.portal_jump_detected = false;
        }

        let summon_a_active =
            self.roi_has_color(frame, self.cfg.summon_a_roi, self.cfg.summon_active_rgb)?;
        let summon_b_active =
            self.roi_has_color(frame, self.cfg.summon_b_roi, self.cfg.summon_active_rgb)?;
        bb.summon_a_expired = !summon_a_active;
        bb.summon_b_expired = !summon_b_active;

        let rune_seen = self.roi_has_color(frame, self.cfg.rune_roi, self.cfg.rune_rgb)?;
        if rune_seen {
            self.rune_streak += 1;
        } else {
            self.rune_streak = 0;
        }
        bb.event.rune_detected = rune_seen;
        bb.rune_ready = self.rune_streak >= 3;

        let modal_seen = self.roi_has_color(frame, self.cfg.modal_roi, self.cfg.modal_rgb)?;
        if modal_seen {
            self.modal_streak += 1;
        } else {
            self.modal_streak = 0;
        }
        bb.event.modal_detected = modal_seen;
        bb.modal_ticks = self.modal_streak;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_profile() -> SensorProfileSimple {
        SensorProfileSimple {
            schema_version: "ar-sensor-profile.v1".to_string(),
            profile_id: "maple-hunter".to_string(),
            build_mode: None,
            target: None,
            target_window: serde_json::json!({
                "title_contains": "maple-test",
                "expected_width": 200,
                "expected_height": 100,
                "expected_dpi": 96
            }),
            dpi_policy: "PerMonitorV2".to_string(),
            capture_mode: "bitblt_with_printwindow_fallback".to_string(),
            rois: vec![serde_json::json!({"id": "minimap_roi"})],
            thresholds: serde_json::json!({"max_stuck_cycles": 3}),
        }
    }

    fn blank_frame(width: u32, height: u32) -> CapturedFrame {
        CapturedFrame {
            width,
            height,
            is_foreground: true,
            bgra: vec![0x10u8; (width * height * 4) as usize],
        }
    }

    fn paint_pixel(frame: &mut CapturedFrame, x: u32, y: u32, rgb: (u8, u8, u8)) {
        let idx = ((y * frame.width + x) * 4) as usize;
        frame.bgra[idx] = rgb.2;
        frame.bgra[idx + 1] = rgb.1;
        frame.bgra[idx + 2] = rgb.0;
        frame.bgra[idx + 3] = 255;
    }

    #[test]
    fn tracks_minimap_marker_and_left_right_edges() {
        let cfg = MapleHunterConfig::default();
        let mut pack = MapleHunterSensorPack::new(cfg.clone());
        let profile = synthetic_profile();
        let mut bb = Blackboard::default();

        // minimap_roi is 0..=250 of width 200 -> px 0..50
        let mut left_frame = blank_frame(200, 100);
        paint_pixel(&mut left_frame, 5, 5, cfg.marker_rgb); // 5/50 * 1000 = 100 <= 200
        pack.sense(&left_frame, &profile, &mut bb).unwrap();
        assert!(bb.at_left_edge);
        assert!(!bb.at_right_edge);

        let mut right_frame = blank_frame(200, 100);
        paint_pixel(&mut right_frame, 45, 5, cfg.marker_rgb); // 45/50 * 1000 = 900 >= 800
        pack.sense(&right_frame, &profile, &mut bb).unwrap();
        assert!(!bb.at_left_edge);
        assert!(bb.at_right_edge);
    }

    #[test]
    fn detects_summon_a_and_summon_b_expiration() {
        let cfg = MapleHunterConfig::default();
        let mut pack = MapleHunterSensorPack::new(cfg.clone());
        let profile = synthetic_profile();
        let mut bb = Blackboard::default();

        // Active summon_a at (145, 85), expired summon_b
        let mut frame = blank_frame(200, 100);
        paint_pixel(&mut frame, 145, 85, cfg.summon_active_rgb);
        pack.sense(&frame, &profile, &mut bb).unwrap();
        assert!(!bb.summon_a_expired);
        assert!(bb.summon_b_expired);
    }

    #[test]
    fn enforces_asymmetric_debouncing_for_modal_and_rune() {
        let cfg = MapleHunterConfig::default();
        let mut pack = MapleHunterSensorPack::new(cfg.clone());
        let profile = synthetic_profile();
        let mut bb = Blackboard::default();

        let mut modal_and_rune = blank_frame(200, 100);
        paint_pixel(&mut modal_and_rune, 80, 40, cfg.modal_rgb);
        paint_pixel(&mut modal_and_rune, 80, 15, cfg.rune_rgb);

        // Tick 1: modal_ticks = 1, rune_ready = false
        pack.sense(&modal_and_rune, &profile, &mut bb).unwrap();
        assert_eq!(bb.modal_ticks, 1);
        assert!(!bb.rune_ready);

        // Tick 2: modal_ticks = 2 (P0 threshold reached), rune_ready = false
        pack.sense(&modal_and_rune, &profile, &mut bb).unwrap();
        assert_eq!(bb.modal_ticks, 2);
        assert!(!bb.rune_ready);

        // Tick 3: rune_ready = true (P1 3-tick threshold reached)
        pack.sense(&modal_and_rune, &profile, &mut bb).unwrap();
        assert!(bb.rune_ready);

        // Reset on clean frame
        let clean = blank_frame(200, 100);
        pack.sense(&clean, &profile, &mut bb).unwrap();
        assert_eq!(bb.modal_ticks, 0);
        assert!(!bb.rune_ready);
    }

    #[test]
    fn tracks_minimap_xy_portal_jump_non_move_and_periodic_timers() {
        let mut pack = MapleHunterSensorPack::new(MapleHunterConfig::default());
        let profile = synthetic_profile();
        let mut bb = Blackboard::default();

        // Stationary marker at (5, 5) for 31 ticks -> non_move_streak == 30, micro_step_required == true
        let mut stationary = blank_frame(200, 100);
        paint_pixel(&mut stationary, 5, 5, (255, 220, 0));
        for _ in 0..31 {
            pack.sense(&stationary, &profile, &mut bb).unwrap();
        }
        assert_eq!(bb.non_move_streak, 30);
        assert!(bb.micro_step_required);
        assert!(bb.elapsed_ms >= 60_000);

        // Large displacement -> portal_jump_detected == true, non_move_streak resets to 0
        let mut jumped = blank_frame(200, 100);
        paint_pixel(&mut jumped, 40, 16, (255, 220, 0));
        pack.sense(&jumped, &profile, &mut bb).unwrap();
        assert!(bb.portal_jump_detected);
        assert_eq!(bb.non_move_streak, 0);
        assert!(!bb.micro_step_required);
    }
}
