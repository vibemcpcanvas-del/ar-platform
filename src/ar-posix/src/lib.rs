use serde::{Deserialize, Serialize};
use thiserror::Error;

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

/// Virtual OS filesystem mount points mapped onto the portable AR-Platform root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VirtualMount {
    Bin,
    Manifests,
    EtcRecipes,
    StateSequences,
    Contracts,
}

impl VirtualMount {
    pub const ALL: [Self; 5] = [
        Self::Bin,
        Self::Manifests,
        Self::EtcRecipes,
        Self::StateSequences,
        Self::Contracts,
    ];

    /// POSIX virtual mount path inside AR-OS.
    pub const fn virtual_path(self) -> &'static str {
        match self {
            Self::Bin => "/bin",
            Self::Manifests => "/manifests",
            Self::EtcRecipes => "/etc/recipes",
            Self::StateSequences => "/state/sequences",
            Self::Contracts => "/contracts",
        }
    }

    /// Relative host path under `AR_PLATFORM_HOME` (default `D:\ar-platform`).
    pub const fn host_rel_path(self) -> &'static str {
        match self {
            Self::Bin => "bin",
            Self::Manifests => "manifests",
            Self::EtcRecipes => "recipes",
            Self::StateSequences => "state/sequences",
            Self::Contracts => "contracts",
        }
    }

    /// Resolves this mount against an explicit platform root directory.
    pub fn resolve(self, platform_root: &std::path::Path) -> std::path::PathBuf {
        match self {
            Self::Bin => platform_root.join("bin"),
            Self::Manifests => platform_root.join("manifests"),
            Self::EtcRecipes => platform_root.join("recipes"),
            Self::StateSequences => platform_root.join("state").join("sequences"),
            Self::Contracts => platform_root.join("contracts"),
        }
    }

    /// Resolves this mount against `AR_PLATFORM_HOME` or `D:\ar-platform`.
    pub fn resolve_default(self) -> std::path::PathBuf {
        let root = std::env::var_os("AR_PLATFORM_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"D:\ar-platform"));
        self.resolve(&root)
    }
}

/// Installed `/bin` tool descriptor with live SHA-256 verification status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolManifestV1 {
    pub name: String,
    pub binary: String,
    pub role: String,
    pub sha256_verified: bool,
    pub args_schema: Vec<String>,
}

/// `/etc/recipes` script descriptor with parameter schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeEntryV1 {
    pub name: String,
    pub binary: String,
    pub role: String,
    pub sha256_verified: bool,
    pub args_schema: Vec<String>,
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
    fn maps_virtual_mounts_and_serializes_catalog_entries() {
        let root = std::path::Path::new(r"D:\ar-platform");
        assert_eq!(VirtualMount::Bin.virtual_path(), "/bin");
        assert_eq!(VirtualMount::Bin.resolve(root), root.join("bin"));
        assert_eq!(VirtualMount::Manifests.virtual_path(), "/manifests");
        assert_eq!(VirtualMount::Manifests.resolve(root), root.join("manifests"));
        assert_eq!(VirtualMount::EtcRecipes.virtual_path(), "/etc/recipes");
        assert_eq!(VirtualMount::EtcRecipes.resolve(root), root.join("recipes"));
        assert_eq!(
            VirtualMount::StateSequences.virtual_path(),
            "/state/sequences"
        );
        assert_eq!(
            VirtualMount::StateSequences.resolve(root),
            root.join("state").join("sequences")
        );
        assert_eq!(VirtualMount::Contracts.virtual_path(), "/contracts");
        assert_eq!(VirtualMount::Contracts.resolve(root), root.join("contracts"));

        let tool = ToolManifestV1 {
            name: "ar-sh".to_owned(),
            binary: "bin/ar-sh.exe".to_owned(),
            role: "kernel CLI".to_owned(),
            sha256_verified: true,
            args_schema: vec!["windows".to_owned(), "arm --hwnd <HWND>".to_owned()],
        };
        let tool_json = serde_json::to_string(&tool).unwrap();
        assert_eq!(serde_json::from_str::<ToolManifestV1>(&tool_json).unwrap(), tool);

        let recipe = RecipeEntryV1 {
            name: "run-vlm-task.ps1".to_owned(),
            binary: "recipes/run-vlm-task.ps1".to_owned(),
            role: "VLM pipe recipe".to_owned(),
            sha256_verified: true,
            args_schema: vec!["-Hwnd <HWND>".to_owned(), "-Goal <GOAL>".to_owned()],
        };
        let recipe_json = serde_json::to_string(&recipe).unwrap();
        assert_eq!(
            serde_json::from_str::<RecipeEntryV1>(&recipe_json).unwrap(),
            recipe
        );
    }
}
