use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod ports;

/// An inclusive rectangle in normalized coordinates from 0 through 1000.
///
/// Bounds may have zero width or height. A point on the 1000 boundary is valid,
/// and each axis must be ordered from its left/top edge to its right/bottom edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

impl NormalizedRect {
    /// Checks that every coordinate is in the inclusive range 0 through 1000 and the edges are ordered.
    pub fn validate(&self) -> Result<(), PosixError> {
        if [self.left, self.top, self.right, self.bottom]
            .iter()
            .any(|coordinate| *coordinate > 1000)
        {
            return Err(PosixError::OutOfRange);
        }

        if self.left > self.right || self.top > self.bottom {
            return Err(PosixError::InvertedBounds);
        }

        Ok(())
    }
}

/// A validation error for normalized rectangle coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PosixError {
    #[error("normalized rectangle coordinates must be in 0..=1000")]
    OutOfRange,
    #[error("normalized rectangle edges must be ordered")]
    InvertedBounds,
}

/// POSIX-style status values used by the contract API.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PosixErrno {
    Ok = 0,
    Eintr = 4,
    Eacces = 13,
    Efocus = 16,
    Enodev = 19,
    Einval = 22,
}

/// An operation in a versioned action sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PosixOp {
    RelClick {
        rect: NormalizedRect,
        button: String,
    },
    TypeAscii {
        text: String,
    },
    TypeSecret {
        alias: String,
    },
    KeyPress {
        make_code: u16,
    },
    KeyDown {
        make_code: u16,
    },
    KeyUp {
        make_code: u16,
    },
    WaitMs {
        ms: u32,
    },
}

impl PosixOp {
    /// Validates operation fields covered by the contract.
    pub fn validate(&self) -> Result<(), PosixErrno> {
        match self {
            Self::RelClick { rect, .. } => rect.validate().map_err(|_| PosixErrno::Einval),
            Self::TypeAscii { text } if !text.is_ascii() => Err(PosixErrno::Einval),
            _ => Ok(()),
        }
    }
}

/// A versioned sequence of POSIX automation operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionSequenceV1 {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub ops: Vec<PosixOp>,
}

impl ActionSequenceV1 {
    /// Checks the schema version and validates every operation.
    pub fn validate(&self) -> Result<(), PosixErrno> {
        if self.schema_version != "ar-posix.v1" {
            return Err(PosixErrno::Einval);
        }

        for op in &self.ops {
            op.validate()?;
        }

        Ok(())
    }
}

/// A serializable response envelope for kernel calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyscallResponse<T> {
    pub ok: bool,
    pub errno: PosixErrno,
    pub state: String,
    pub data: Option<T>,
    pub hint: Option<String>,
}

impl<T> SyscallResponse<T> {
    /// Builds a successful response, optionally carrying data.
    pub fn ok(state: impl Into<String>, data: Option<T>) -> Self {
        Self {
            ok: true,
            errno: PosixErrno::Ok,
            state: state.into(),
            data,
            hint: None,
        }
    }

    /// Builds an error response with an optional user-facing hint.
    pub fn err(errno: PosixErrno, state: impl Into<String>, hint: Option<String>) -> Self {
        Self {
            ok: false,
            errno,
            state: state.into(),
            data: None,
            hint,
        }
    }
}

/// A window descriptor returned by the ArPosixKernel list_windows method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: String,
    pub title: String,
    pub process_name: Option<String>,
}

/// The observable state of an automation kernel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelStatus {
    pub armed: bool,
    pub active_sequence_id: Option<String>,
}

/// Contract for a backend that implements the ar-posix kernel operations.
pub trait ArPosixKernel {
    fn list_windows(&self) -> SyscallResponse<Vec<WindowInfo>>;
    fn arm_sequence(&mut self, sequence: &ActionSequenceV1) -> SyscallResponse<()>;
    fn reset(&mut self) -> SyscallResponse<()>;
    fn status(&self) -> SyscallResponse<KernelStatus>;
}

/// Recorded operation event emitted by [`DryRunRecordingKernel`] without touching OS input APIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DryRunRecordedEvent {
    RelClick {
        button: String,
        rect: NormalizedRect,
        center_px_x: u32,
        center_px_y: u32,
    },
    TypeAscii {
        len: usize,
    },
    TypeSecret {
        alias: String,
    },
    KeyPress {
        make_code: u16,
    },
    KeyDown {
        make_code: u16,
    },
    KeyUp {
        make_code: u16,
    },
    WaitMs {
        ms: u32,
    },
}

/// Full in-memory record of an armed [`ActionSequenceV1`] in [`DryRunRecordingKernel`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DryRunRecordedSequence {
    pub sequence: ActionSequenceV1,
    pub events: Vec<DryRunRecordedEvent>,
    pub total_wait_ms: u64,
}

/// Driverless CI & remote-testing [`ArPosixKernel`] implementation that records sequences in memory.
///
/// Never emits OS keyboard or mouse events.
#[derive(Debug, Clone)]
pub struct DryRunRecordingKernel {
    client_width: u32,
    client_height: u32,
    windows: Vec<WindowInfo>,
    armed: bool,
    active_sequence_id: Option<String>,
    recorded: Vec<DryRunRecordedSequence>,
}

impl Default for DryRunRecordingKernel {
    fn default() -> Self {
        Self::new(1920, 1080)
    }
}

impl DryRunRecordingKernel {
    /// Creates a dry-run recording kernel with the given virtual client pixel dimensions.
    pub fn new(client_width: u32, client_height: u32) -> Self {
        Self {
            client_width: client_width.max(1),
            client_height: client_height.max(1),
            windows: vec![WindowInfo {
                hwnd: "0x1000".to_owned(),
                title: "DryRun Target Window".to_owned(),
                process_name: Some("dryrun.exe".to_owned()),
            }],
            armed: false,
            active_sequence_id: None,
            recorded: Vec::new(),
        }
    }

    /// Replaces the virtual window list exposed by `list_windows`.
    pub fn with_windows(mut self, windows: Vec<WindowInfo>) -> Self {
        self.windows = windows;
        self
    }

    /// Returns all recorded sequences in arming order.
    pub fn recorded_sequences(&self) -> &[DryRunRecordedSequence] {
        &self.recorded
    }

    /// Serializes all recorded sequences and converted events as JSON.
    pub fn recorded_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&self.recorded)
    }

    fn map_center_px(&self, rect: NormalizedRect) -> (u32, u32) {
        let mid_x = (u64::from(rect.left) + u64::from(rect.right)) / 2;
        let mid_y = (u64::from(rect.top) + u64::from(rect.bottom)) / 2;
        let px_x = ((mid_x * u64::from(self.client_width)) / 1000) as u32;
        let px_y = ((mid_y * u64::from(self.client_height)) / 1000) as u32;
        (
            px_x.min(self.client_width.saturating_sub(1)),
            px_y.min(self.client_height.saturating_sub(1)),
        )
    }
}

impl ArPosixKernel for DryRunRecordingKernel {
    fn list_windows(&self) -> SyscallResponse<Vec<WindowInfo>> {
        SyscallResponse::ok("S1", Some(self.windows.clone()))
    }

    fn arm_sequence(&mut self, sequence: &ActionSequenceV1) -> SyscallResponse<()> {
        if let Err(errno) = sequence.validate() {
            return SyscallResponse::err(
                errno,
                "S9",
                Some("sequence failed ar-posix.v1 validation".to_owned()),
            );
        }

        let mut events = Vec::with_capacity(sequence.ops.len());
        let mut total_wait_ms: u64 = 0;

        for op in &sequence.ops {
            match op {
                PosixOp::RelClick { rect, button } => {
                    let (center_px_x, center_px_y) = self.map_center_px(*rect);
                    events.push(DryRunRecordedEvent::RelClick {
                        button: button.clone(),
                        rect: *rect,
                        center_px_x,
                        center_px_y,
                    });
                }
                PosixOp::TypeAscii { text } => {
                    events.push(DryRunRecordedEvent::TypeAscii { len: text.len() });
                }
                PosixOp::TypeSecret { alias } => {
                    events.push(DryRunRecordedEvent::TypeSecret {
                        alias: alias.clone(),
                    });
                }
                PosixOp::KeyPress { make_code } => {
                    events.push(DryRunRecordedEvent::KeyPress {
                        make_code: *make_code,
                    });
                }
                PosixOp::KeyDown { make_code } => {
                    events.push(DryRunRecordedEvent::KeyDown {
                        make_code: *make_code,
                    });
                }
                PosixOp::KeyUp { make_code } => {
                    events.push(DryRunRecordedEvent::KeyUp {
                        make_code: *make_code,
                    });
                }
                PosixOp::WaitMs { ms } => {
                    total_wait_ms = total_wait_ms.saturating_add(u64::from(*ms));
                    events.push(DryRunRecordedEvent::WaitMs { ms: *ms });
                }
            }
        }

        self.armed = true;
        self.active_sequence_id = Some(sequence.id.clone());
        self.recorded.push(DryRunRecordedSequence {
            sequence: sequence.clone(),
            events,
            total_wait_ms,
        });

        SyscallResponse::ok("S7", None)
    }

    fn reset(&mut self) -> SyscallResponse<()> {
        self.armed = false;
        self.active_sequence_id = None;
        SyscallResponse::ok("S1", None)
    }

    fn status(&self) -> SyscallResponse<KernelStatus> {
        let state = if self.armed { "S7" } else { "S1" };
        SyscallResponse::ok(
            state,
            Some(KernelStatus {
                armed: self.armed,
                active_sequence_id: self.active_sequence_id.clone(),
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_sequence() -> ActionSequenceV1 {
        ActionSequenceV1 {
            schema_version: "ar-posix.v1".to_owned(),
            id: "sequence-1".to_owned(),
            name: "Example".to_owned(),
            ops: vec![
                PosixOp::RelClick {
                    rect: NormalizedRect {
                        left: 0,
                        top: 0,
                        right: 1000,
                        bottom: 1000,
                    },
                    button: "left".to_owned(),
                },
                PosixOp::TypeAscii {
                    text: "hello 123".to_owned(),
                },
                PosixOp::TypeSecret {
                    alias: "login-password".to_owned(),
                },
                PosixOp::KeyPress { make_code: 28 },
                PosixOp::WaitMs { ms: 250 },
            ],
        }
    }

    #[test]
    fn validates_action_sequences_and_schema_version() {
        let sequence = valid_sequence();
        assert_eq!(sequence.validate(), Ok(()));

        let mut invalid_version = sequence.clone();
        invalid_version.schema_version = "ar-posix.v2".to_owned();
        assert_eq!(invalid_version.validate(), Err(PosixErrno::Einval));

        let mut invalid_rectangle = sequence.clone();
        if let PosixOp::RelClick { rect, .. } = &mut invalid_rectangle.ops[0] {
            rect.right = 1001;
        }
        assert_eq!(invalid_rectangle.validate(), Err(PosixErrno::Einval));
    }

    #[test]
    fn rejects_non_ascii_type_ascii_text() {
        let op = PosixOp::TypeAscii {
            text: "café".to_owned(),
        };
        assert_eq!(op.validate(), Err(PosixErrno::Einval));

        let mut sequence = valid_sequence();
        sequence.ops[1] = op;
        assert_eq!(sequence.validate(), Err(PosixErrno::Einval));
    }

    #[test]
    fn validates_normalized_rectangle_boundaries_and_order() {
        let boundary_rect = NormalizedRect {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 1000,
        };
        assert_eq!(boundary_rect.validate(), Ok(()));

        let degenerate_rect = NormalizedRect {
            left: 1000,
            top: 1000,
            right: 1000,
            bottom: 1000,
        };
        assert_eq!(degenerate_rect.validate(), Ok(()));

        for rect in [
            NormalizedRect {
                left: 1001,
                ..boundary_rect
            },
            NormalizedRect {
                top: 1001,
                ..boundary_rect
            },
            NormalizedRect {
                right: 1001,
                ..boundary_rect
            },
            NormalizedRect {
                bottom: 1001,
                ..boundary_rect
            },
        ] {
            assert_eq!(rect.validate(), Err(PosixError::OutOfRange));
        }

        let inverted_horizontal = NormalizedRect {
            left: 501,
            right: 500,
            ..boundary_rect
        };
        assert_eq!(
            inverted_horizontal.validate(),
            Err(PosixError::InvertedBounds)
        );

        let inverted_vertical = NormalizedRect {
            top: 501,
            bottom: 500,
            ..boundary_rect
        };
        assert_eq!(
            inverted_vertical.validate(),
            Err(PosixError::InvertedBounds)
        );
    }

    #[test]
    fn serializes_and_deserializes_posix_op() {
        let operation = PosixOp::TypeAscii {
            text: "hello".to_owned(),
        };
        let json = serde_json::to_string(&operation).unwrap();
        assert_eq!(json, r#"{"op":"type_ascii","text":"hello"}"#);
        assert_eq!(serde_json::from_str::<PosixOp>(&json).unwrap(), operation);
    }

    #[test]
    fn serializes_and_deserializes_action_sequence() {
        let sequence = valid_sequence();
        let json = serde_json::to_string(&sequence).unwrap();
        let decoded = serde_json::from_str::<ActionSequenceV1>(&json).unwrap();
        assert_eq!(decoded, sequence);
        assert_eq!(decoded.validate(), Ok(()));
    }

    #[test]
    fn serializes_and_deserializes_syscall_response() {
        let response = SyscallResponse::ok("ready", Some(vec![1_u8, 2, 3]));
        let json = serde_json::to_string(&response).unwrap();
        let decoded = serde_json::from_str::<SyscallResponse<Vec<u8>>>(&json).unwrap();
        assert_eq!(decoded, response);

        let error = SyscallResponse::<()>::err(
            PosixErrno::Eacces,
            "denied",
            Some("not authorized".to_owned()),
        );
        let error_json = serde_json::to_string(&error).unwrap();
        assert_eq!(
            serde_json::from_str::<SyscallResponse<()>>(&error_json).unwrap(),
            error
        );
    }

    #[test]
    fn dry_run_recording_kernel_records_events_and_pixel_coords_without_os_io() {
        let mut kernel = DryRunRecordingKernel::new(1000, 500);
        let windows_resp = kernel.list_windows();
        assert!(windows_resp.ok);
        assert_eq!(windows_resp.data.unwrap().len(), 1);

        let sequence = valid_sequence();
        let arm_resp = kernel.arm_sequence(&sequence);
        assert!(arm_resp.ok);
        assert_eq!(arm_resp.state, "S7");

        let status = kernel.status();
        assert!(status.ok);
        let st = status.data.unwrap();
        assert!(st.armed);
        assert_eq!(st.active_sequence_id.as_deref(), Some("sequence-1"));

        let recorded = kernel.recorded_sequences();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].total_wait_ms, 250);
        assert_eq!(
            recorded[0].events[0],
            DryRunRecordedEvent::RelClick {
                button: "left".to_owned(),
                rect: NormalizedRect {
                    left: 0,
                    top: 0,
                    right: 1000,
                    bottom: 1000,
                },
                center_px_x: 500,
                center_px_y: 250,
            }
        );

        let json = kernel.recorded_json().unwrap();
        let decoded: Vec<DryRunRecordedSequence> = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, recorded);

        let reset_resp = kernel.reset();
        assert!(reset_resp.ok);
        assert_eq!(reset_resp.state, "S1");
        assert!(!kernel.status().data.unwrap().armed);
    }
}
