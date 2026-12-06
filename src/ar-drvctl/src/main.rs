use ar_drvctl::{
    build_contract, build_status, default_probe, DrvctlErrorOutput, SCHEMA_VERSION,
};
use ar_posix::PosixErrno;
use std::env;
use std::process;

#[derive(Debug, PartialEq, Eq)]
enum CliCommand {
    Status { strict: bool },
    Contract,
}

fn parse_args<I>(args: I) -> Result<CliCommand, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    let first = iter
        .next()
        .ok_or_else(|| "missing subcommand: expected `status` or `--contract`".to_string())?;

    match first.as_str() {
        "--contract" => {
            if let Some(extra) = iter.next() {
                return Err(format!("unexpected argument after `--contract`: `{extra}`"));
            }
            Ok(CliCommand::Contract)
        }
        "status" => {
            let mut strict = false;
            for arg in iter {
                match arg.as_str() {
                    "--cli" => {}
                    "--strict" => strict = true,
                    other => return Err(format!("unknown argument for `status`: `{other}`")),
                }
            }
            Ok(CliCommand::Status { strict })
        }
        other => Err(format!(
            "unknown subcommand `{other}`: expected `status` or `--contract`"
        )),
    }
}

fn emit_error_and_exit(errno: PosixErrno, message: String) -> ! {
    let payload = DrvctlErrorOutput {
        schema_version: SCHEMA_VERSION.to_string(),
        ok: false,
        errno,
        error: message,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        eprintln!("{json}");
    }
    process::exit(errno as i32);
}

fn main() {
    let cmd = match parse_args(env::args()) {
        Ok(c) => c,
        Err(msg) => emit_error_and_exit(PosixErrno::Einval, msg),
    };

    match cmd {
        CliCommand::Contract => match build_contract() {
            Ok(out) => match serde_json::to_string(&out) {
                Ok(json) => println!("{json}"),
                Err(e) => {
                    emit_error_and_exit(PosixErrno::Einval, format!("serialization failed: {e}"))
                }
            },
            Err(msg) => emit_error_and_exit(PosixErrno::Einval, msg),
        },
        CliCommand::Status { strict } => {
            let probe = default_probe();
            let status = build_status(probe.as_ref());
            match serde_json::to_string(&status) {
                Ok(json) => println!("{json}"),
                Err(e) => {
                    emit_error_and_exit(PosixErrno::Einval, format!("serialization failed: {e}"))
                }
            }
            if strict && !status.ready {
                let errno = if status.access_denied {
                    PosixErrno::Eacces
                } else {
                    PosixErrno::Enodev
                };
                emit_error_and_exit(errno, status.detail);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ar_drvctl::{DriverProbe, DrvctlStatusOutput, ProbeSnapshot};

    struct TestProbe(ProbeSnapshot);
    impl DriverProbe for TestProbe {
        fn probe(&self) -> ProbeSnapshot {
            self.0.clone()
        }
    }

    #[test]
    fn status_reports_ready_only_when_device_and_service_present() {
        let ready_probe = TestProbe(ProbeSnapshot {
            device_openable: true,
            access_denied: false,
            service_registered: true,
            detail: "ok".to_string(),
        });
        let st = build_status(&ready_probe);
        assert!(st.ready);
        assert!(st.device_openable);
        assert!(st.service_registered);

        let missing_probe = TestProbe(ProbeSnapshot {
            device_openable: false,
            access_denied: false,
            service_registered: false,
            detail: "missing".to_string(),
        });
        let st_missing = build_status(&missing_probe);
        assert!(!st_missing.ready);
    }

    #[test]
    fn parses_status_strict_and_contract_args() {
        assert_eq!(
            parse_args(["ar-drvctl".into(), "status".into(), "--strict".into()]).unwrap(),
            CliCommand::Status { strict: true }
        );
        assert_eq!(
            parse_args(["ar-drvctl".into(), "--contract".into()]).unwrap(),
            CliCommand::Contract
        );
        assert!(parse_args(["ar-drvctl".into()]).is_err());
    }

    #[test]
    fn denies_unknown_fields_and_matches_contract_schema() {
        let bad = r#"{"schema_version":"ar-posix.v1","ok":true,"command":"status","device_path":"\\\\.\\ArHidFilter","device_openable":false,"access_denied":false,"service_name":"ArHidFilter","service_registered":false,"ready":false,"detail":"x","extra":1}"#;
        assert!(serde_json::from_str::<DrvctlStatusOutput>(bad).is_err());

        let contract = build_contract().unwrap();
        assert_eq!(contract.schema_version, "ar-posix.v1");
        assert_eq!(contract.tool, "ar-drvctl");
        assert_eq!(contract.schema_sha256.len(), 64);
    }
}
