pub use ar_posix::ports::{
    Blackboard, CapturedFrame, DomainSensorPack, LaraBuildMode, SensorEvent, SensorProfileSimple,
};
use ar_posix::{ActionSequenceV1, ArPosixKernel, DryRunRecordingKernel};
use ar_probe::core::{compute_bgra_digest, format_hwnd, PixelRect, ProbeBackend};
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Port 1: Client frame capture interface (4-tier ar-probe or mock).
pub trait ScreenCapturePort {
    fn capture_client_frame(&mut self, hwnd: u64) -> Result<CapturedFrame, String>;
}

/// Port 2: Action execution interface (KmdfDriverKernel Fail-Closed or DryRunRecordingKernel).
pub trait ActuatorPort {
    fn arm_and_execute(&mut self, sequence: &ActionSequenceV1) -> Result<String, String>;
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

pub struct KmdfDriverKernelActuator {
    pub hwnd: String,
    pub bin_dir: PathBuf,
}

impl KmdfDriverKernelActuator {
    pub fn new(hwnd: impl Into<String>) -> Self {
        let bin_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from(r"D:\ar-platform\bin"));
        Self {
            hwnd: hwnd.into(),
            bin_dir,
        }
    }

    pub fn with_bin_dir(hwnd: impl Into<String>, bin_dir: impl Into<PathBuf>) -> Self {
        Self {
            hwnd: hwnd.into(),
            bin_dir: bin_dir.into(),
        }
    }
}

impl ActuatorPort for KmdfDriverKernelActuator {
    fn arm_and_execute(&mut self, sequence: &ActionSequenceV1) -> Result<String, String> {
        if self.hwnd.trim().is_empty() {
            return Err(
                "Fail-Closed (Einval): --hwnd is required for live KmdfDriverKernelActuator"
                    .to_string(),
            );
        }
        sequence
            .validate()
            .map_err(|e| format!("Fail-Closed (Einval): sequence validation failed: {e:?}"))?;
        let status = ar_drvctl::build_status(ar_drvctl::default_probe().as_ref());
        if !status.ready {
            // ADR-001 / ADR-002 invariant: never fall back to SendInput.
            return Err(format!(
                "Fail-Closed (Enodev/Eacces): KmdfDriverKernel not ready ({}); SendInput fallback forbidden",
                status.detail
            ));
        }

        let seq_json = serde_json::to_string(sequence)
            .map_err(|e| format!("Fail-Closed (Einval): sequence serialize failed: {e}"))?;
        let ar_sh_path = self.bin_dir.join("ar-sh.exe");
        let mut cmd = Command::new(&ar_sh_path);
        cmd.args(["exec", "--hwnd", &self.hwnd])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "Fail-Closed (Enodev): failed to spawn `{}`: {e}",
                ar_sh_path.display()
            )
        })?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(seq_json.as_bytes())
                .map_err(|e| format!("Fail-Closed (Einval): failed to write stdin to ar-sh: {e}"))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("Fail-Closed (Enodev): failed waiting for ar-sh: {e}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            return Err(format!(
                "Fail-Closed (Einval): ar-sh arm failed (exit={:?}): {stderr}",
                output.status.code()
            ));
        }
        let val: serde_json::Value = serde_json::from_str(&stdout)
            .map_err(|e| format!("Fail-Closed (Einval): invalid ar-sh JSON: {e}"))?;
        let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let state = val
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("S9")
            .to_string();
        if !ok {
            let hint = val
                .get("hint")
                .and_then(|v| v.as_str())
                .unwrap_or("ar-sh arm returned ok=false");
            return Err(format!("Fail-Closed (Eacces/Einval): {hint} (state={state})"));
        }
        Ok(state)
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
            target: None,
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

    #[test]
    fn kmdf_actuator_requires_hwnd_and_fails_closed_without_sendinput() {
        let seq = ActionSequenceV1 {
            schema_version: "ar-posix.v1".to_string(),
            id: "test-kmdf".to_string(),
            name: "test".to_string(),
            ops: vec![ar_posix::PosixOp::WaitMs { ms: 45 }],
        };

        let mut no_hwnd = KmdfDriverKernelActuator::new("");
        let err = no_hwnd.arm_and_execute(&seq).unwrap_err();
        assert!(err.contains("--hwnd"));

        let mut with_hwnd = KmdfDriverKernelActuator::with_bin_dir("0x60A06", r"D:\ar-platform\bin");
        // In CI/sandbox without KMDF driver installed, must fail closed without SendInput fallback;
        // if driver is present, ar-sh arm will still reject nonexistent HWND 0x60A06 fail-closed.
        let res = with_hwnd.arm_and_execute(&seq);
        assert!(res.is_err());
    }
}
