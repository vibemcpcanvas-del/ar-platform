use crate::bt::{SensorEvent, SensorProfileSimple};
use crate::hsm::LaraBuildMode;
use ar_posix::{ActionSequenceV1, ArPosixKernel, DryRunRecordingKernel};
use ar_probe::core::{compute_bgra_digest, format_hwnd, PixelRect, ProbeBackend};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub is_foreground: bool,
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Blackboard {
    pub event: SensorEvent,
    pub last_region_sha256: Option<String>,
    pub custom_flags: HashMap<String, bool>,
    pub at_left_edge: bool,
    pub at_right_edge: bool,
    pub summon_a_expired: bool,
    pub summon_b_expired: bool,
    pub rune_ready: bool,
    pub modal_ticks: u32,
    pub build_mode: LaraBuildMode,
    pub elapsed_ms: u64,
    pub loot_elapsed_ms: u64,
    pub non_move_streak: u32,
    pub micro_step_required: bool,
    pub river_mount_cooldown_until_ms: u64,
    pub wind_river_guard_until_ms: u64,
    pub portal_jump_detected: bool,
    pub player_x: i32,
    pub player_y: i32,
    pub erupt_due: bool,
    pub swell_due: bool,
    pub fountain_due: bool,
    pub burst_due: bool,
}

impl Default for Blackboard {
    fn default() -> Self {
        Self {
            event: SensorEvent {
                is_foreground: true,
                resolution_changed: false,
                dpi_changed: false,
                esc_abort: false,
                modal_detected: false,
                rune_detected: false,
                threat_detected: false,
                coord_unchanged: false,
                minimap_x: 500,
                target_x: None,
                skill_due: false,
                quickslot_changed: true,
                summon_a_expired: false,
                summon_b_expired: false,
            },
            last_region_sha256: None,
            custom_flags: HashMap::new(),
            at_left_edge: false,
            at_right_edge: false,
            summon_a_expired: false,
            summon_b_expired: false,
            rune_ready: false,
            modal_ticks: 0,
            build_mode: LaraBuildMode::ShuttleRiver,
            elapsed_ms: 0,
            loot_elapsed_ms: 0,
            non_move_streak: 0,
            micro_step_required: false,
            river_mount_cooldown_until_ms: 0,
            wind_river_guard_until_ms: 0,
            portal_jump_detected: false,
            player_x: 500,
            player_y: 500,
            erupt_due: false,
            swell_due: false,
            fountain_due: false,
            burst_due: false,
        }
    }
}

/// Port 1: Client frame capture interface (4-tier ar-probe or mock).
pub trait ScreenCapturePort {
    fn capture_client_frame(&mut self, hwnd: u64) -> Result<CapturedFrame, String>;
}

/// Port 2: Action execution interface (KmdfDriverKernel Fail-Closed or DryRunRecordingKernel).
pub trait ActuatorPort {
    fn arm_and_execute(&mut self, sequence: &ActionSequenceV1) -> Result<String, String>;
}

/// Port 3: Domain sensor pack interpreting captured frames into Blackboard state.
pub trait DomainSensorPack {
    fn sense(
        &mut self,
        frame: &CapturedFrame,
        profile: &SensorProfileSimple,
        bb: &mut Blackboard,
    ) -> Result<(), String>;
}

pub struct ArProbeCaptureAdapter {
    backend: Box<dyn ProbeBackend>,
}

impl Default for ArProbeCaptureAdapter {
    fn default() -> Self {
        #[cfg(windows)]
        {
            Self {
                backend: Box::new(ar_probe::win32::Win32ProbeBackend),
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                backend: Box::new(ar_probe::core::MockProbeBackend::with_sample_window(0x1000, true)),
            }
        }
    }
}

impl ScreenCapturePort for ArProbeCaptureAdapter {
    fn capture_client_frame(&mut self, hwnd: u64) -> Result<CapturedFrame, String> {
        let info = self
            .backend
            .inspect_window(hwnd)
            .map_err(|e| format!("ar-probe inspect_window({}) failed: {}", format_hwnd(hwnd), e.message))?;
        let rect = PixelRect::from_ltrb(
            0,
            0,
            info.client_rect.width as i32,
            info.client_rect.height as i32,
        )
        .map_err(|e| e.message)?;
        let bgra = self
            .backend
            .capture_region(hwnd, rect)
            .map_err(|e| format!("ar-probe capture_region failed: {}", e.message))?;
        Ok(CapturedFrame {
            width: info.client_rect.width,
            height: info.client_rect.height,
            is_foreground: info.is_foreground,
            bgra,
        })
    }
}

pub struct MockCapturePort {
    frames: VecDeque<CapturedFrame>,
    fallback: CapturedFrame,
}

impl MockCapturePort {
    pub fn new(frames: Vec<CapturedFrame>) -> Self {
        let fallback = frames.last().cloned().unwrap_or(CapturedFrame {
            width: 400,
            height: 300,
            is_foreground: true,
            bgra: vec![0x20u8; 400 * 300 * 4],
        });
        Self {
            frames: frames.into(),
            fallback,
        }
    }
}

impl ScreenCapturePort for MockCapturePort {
    fn capture_client_frame(&mut self, _hwnd: u64) -> Result<CapturedFrame, String> {
        Ok(self.frames.pop_front().unwrap_or_else(|| self.fallback.clone()))
    }
}

pub struct DryRunActuator {
    pub kernel: DryRunRecordingKernel,
}

impl Default for DryRunActuator {
    fn default() -> Self {
        Self {
            kernel: DryRunRecordingKernel::default(),
        }
    }
}

impl ActuatorPort for DryRunActuator {
    fn arm_and_execute(&mut self, sequence: &ActionSequenceV1) -> Result<String, String> {
        let resp = self.kernel.arm_sequence(sequence);
        if !resp.ok {
            return Err(format!("DryRunRecordingKernel failed: {:?}", resp.hint));
        }
        Ok(resp.state)
    }
}

pub struct KmdfDriverKernelActuator;

impl ActuatorPort for KmdfDriverKernelActuator {
    fn arm_and_execute(&mut self, sequence: &ActionSequenceV1) -> Result<String, String> {
        sequence
            .validate()
            .map_err(|e| format!("sequence validation failed: {e:?}"))?;
        let status = ar_drvctl::build_status(ar_drvctl::default_probe().as_ref());
        if !status.ready {
            // ADR-001 / ADR-002 invariant: never fall back to SendInput.
            return Err(format!(
                "Fail-Closed (Enodev/Eacces): KmdfDriverKernel not ready ({}); SendInput fallback forbidden",
                status.detail
            ));
        }
        Ok("S7".to_string())
    }
}

pub struct ProfileRoiSensorPack;

impl DomainSensorPack for ProfileRoiSensorPack {
    fn sense(
        &mut self,
        frame: &CapturedFrame,
        profile: &SensorProfileSimple,
        bb: &mut Blackboard,
    ) -> Result<(), String> {
        bb.event.is_foreground = frame.is_foreground;
        if let (Some(ew), Some(eh)) = (
            profile.target_window.get("expected_width").and_then(|v| v.as_u64()),
            profile.target_window.get("expected_height").and_then(|v| v.as_u64()),
        ) {
            bb.event.resolution_changed =
                u64::from(frame.width) != ew || u64::from(frame.height) != eh;
        }
        let px_count = (frame.width as usize).saturating_mul(frame.height as usize);
        if px_count > 0 && frame.bgra.len() == px_count * 4 {
            let stats = compute_bgra_digest(&frame.bgra, px_count).map_err(|e| e.message)?;
            bb.last_region_sha256 = Some(stats.sha256);
        }
        bb.custom_flags
            .insert("resolution_ok".to_string(), !bb.event.resolution_changed);
        Ok(())
    }
}

pub struct EventStreamSensorPack {
    events: VecDeque<SensorEvent>,
    last: SensorEvent,
}

impl EventStreamSensorPack {
    pub fn new(events: Vec<SensorEvent>) -> Self {
        let last = events
            .last()
            .cloned()
            .unwrap_or_else(|| Blackboard::default().event);
        Self {
            events: events.into(),
            last,
        }
    }
}

impl DomainSensorPack for EventStreamSensorPack {
    fn sense(
        &mut self,
        _frame: &CapturedFrame,
        _profile: &SensorProfileSimple,
        bb: &mut Blackboard,
    ) -> Result<(), String> {
        let ev = self.events.pop_front().unwrap_or_else(|| self.last.clone());
        bb.summon_a_expired = ev.summon_a_expired;
        bb.summon_b_expired = ev.summon_b_expired;
        bb.event = ev;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_roi_sensor_pack_updates_blackboard_sha256_and_flags() {
        let mut pack = ProfileRoiSensorPack;
        let frame = CapturedFrame {
            width: 4,
            height: 4,
            is_foreground: true,
            bgra: vec![0x33u8; 4 * 4 * 4],
        };
        let profile = SensorProfileSimple {
            schema_version: "ar-sensor-profile.v1".to_string(),
            profile_id: "test".to_string(),
            build_mode: None,
            target_window: serde_json::json!({ "expected_width": 4, "expected_height": 4 }),
            dpi_policy: "PerMonitorV2".to_string(),
            capture_mode: "bitblt_with_printwindow_fallback".to_string(),
            rois: vec![],
            thresholds: serde_json::json!({}),
        };
        let mut bb = Blackboard::default();
        pack.sense(&frame, &profile, &mut bb).unwrap();
        assert!(bb.event.is_foreground);
        assert!(!bb.event.resolution_changed);
        assert_eq!(bb.last_region_sha256.as_ref().unwrap().len(), 64);
        assert_eq!(bb.custom_flags.get("resolution_ok"), Some(&true));
    }
}
