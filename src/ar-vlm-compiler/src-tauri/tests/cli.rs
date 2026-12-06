use ar_posix::ActionSequenceV1;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn offline_cli_writes_only_valid_action_sequence_json_to_stdout() {
    let plan_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("action-sequence.json");
    let output = Command::new(env!("CARGO_BIN_EXE_ar-vlm-compiler"))
        .args([
            "--cli",
            "--hwnd",
            "1234",
            "--goal",
            "offline test",
            "--offline-plan",
        ])
        .arg(plan_path)
        .output()
        .expect("CLI process should start");

    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let sequence: ActionSequenceV1 =
        serde_json::from_slice(&output.stdout).expect("stdout should contain only sequence JSON");
    assert_eq!(sequence.schema_version, "ar-posix.v1");
    assert_eq!(sequence.validate(), Ok(()));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Reading offline ActionSequenceV1"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("ime"));
}
