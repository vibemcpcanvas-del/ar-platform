mod core;
#[cfg(windows)]
mod win32;

use crate::core::{
    build_contract_output, parse_hwnd, run_inspect, run_windows, NormalizedPoint, NormalizedRegion,
    ProbeBackend, ProbeError,
};
use std::env;
use std::process;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Windows {
        title_contains: Option<String>,
    },
    Inspect {
        hwnd: u64,
        rel_point: Option<NormalizedPoint>,
        rel_region: Option<NormalizedRegion>,
    },
    Contract,
}

fn parse_args<I>(args: I) -> Result<Command, ProbeError>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    let first = iter.next().ok_or_else(|| {
        ProbeError::einval("missing subcommand: expected `windows`, `inspect`, or `--contract`")
            .with_hint("Run `ar-probe windows`, `ar-probe inspect --hwnd <id>`, or `ar-probe --contract`.")
    })?;

    match first.as_str() {
        "--contract" => {
            if let Some(extra) = iter.next() {
                return Err(ProbeError::einval(format!(
                    "unexpected argument after `--contract`: `{extra}`"
                )));
            }
            Ok(Command::Contract)
        }
        "windows" => {
            let mut title_contains: Option<String> = None;
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--cli" => {}
                    "--title-contains" => {
                        let val = iter.next().ok_or_else(|| {
                            ProbeError::einval("`--title-contains` requires a value")
                        })?;
                        title_contains = Some(val);
                    }
                    other => {
                        return Err(ProbeError::einval(format!(
                            "unknown argument for `windows`: `{other}`"
                        )));
                    }
                }
            }
            Ok(Command::Windows { title_contains })
        }
        "inspect" => {
            let mut hwnd: Option<u64> = None;
            let mut rel_point: Option<NormalizedPoint> = None;
            let mut rel_region: Option<NormalizedRegion> = None;

            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--cli" => {}
                    "--hwnd" => {
                        let val = iter
                            .next()
                            .ok_or_else(|| ProbeError::einval("`--hwnd` requires a value"))?;
                        hwnd = Some(parse_hwnd(&val)?);
                    }
                    "--rel-point" => {
                        let val = iter
                            .next()
                            .ok_or_else(|| ProbeError::einval("`--rel-point` requires x,y"))?;
                        rel_point = Some(NormalizedPoint::parse(&val)?);
                    }
                    "--rel-rect" => {
                        let val = iter
                            .next()
                            .ok_or_else(|| ProbeError::einval("`--rel-rect` requires x,y,w,h"))?;
                        rel_region = Some(NormalizedRegion::parse(&val)?);
                    }
                    other => {
                        return Err(ProbeError::einval(format!(
                            "unknown argument for `inspect`: `{other}`"
                        )));
                    }
                }
            }

            let hwnd = hwnd.ok_or_else(|| {
                ProbeError::einval("missing required flag: `--hwnd <dec|0xhex>`")
            })?;

            Ok(Command::Inspect {
                hwnd,
                rel_point,
                rel_region,
            })
        }
        other => Err(ProbeError::einval(format!(
            "unknown subcommand `{other}`: expected `windows`, `inspect`, or `--contract`"
        ))),
    }
}

fn default_backend() -> Box<dyn ProbeBackend> {
    #[cfg(windows)]
    {
        Box::new(win32::Win32ProbeBackend)
    }
    #[cfg(not(windows))]
    {
        Box::new(core::MockProbeBackend::default())
    }
}

fn emit_error_and_exit(err: ProbeError) -> ! {
    let payload = err.to_error_output();
    match serde_json::to_string(&payload) {
        Ok(json) => eprintln!("{json}"),
        Err(ser_err) => eprintln!(
            "{{\"schema_version\":\"ar-posix.v1\",\"ok\":false,\"errno\":\"einval\",\"error\":\"serialization error: {ser_err}\"}}"
        ),
    }
    process::exit(err.exit_code());
}

fn run_cli<I>(args: I, backend: &dyn ProbeBackend) -> Result<String, ProbeError>
where
    I: IntoIterator<Item = String>,
{
    let cmd = parse_args(args)?;
    match cmd {
        Command::Contract => {
            let out = build_contract_output()?;
            serde_json::to_string(&out)
                .map_err(|e| ProbeError::einval(format!("serialization failed: {e}")))
        }
        Command::Windows { title_contains } => {
            let out = run_windows(backend, title_contains.as_deref())?;
            serde_json::to_string(&out)
                .map_err(|e| ProbeError::einval(format!("serialization failed: {e}")))
        }
        Command::Inspect {
            hwnd,
            rel_point,
            rel_region,
        } => {
            let out = run_inspect(backend, hwnd, rel_point, rel_region)?;
            serde_json::to_string(&out)
                .map_err(|e| ProbeError::einval(format!("serialization failed: {e}")))
        }
    }
}

fn main() {
    #[cfg(windows)]
    win32::ensure_per_monitor_v2_dpi();

    let backend = default_backend();
    match run_cli(env::args(), backend.as_ref()) {
        Ok(json) => println!("{json}"),
        Err(err) => emit_error_and_exit(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        MockProbeBackend, ProbeContractOutput, ProbeInspectOutput, ProbeWindowsOutput,
    };

    #[test]
    fn cli_parses_windows_inspect_and_contract() {
        let cmd = parse_args([
            "ar-probe".to_string(),
            "windows".to_string(),
            "--title-contains".to_string(),
            "Notepad".to_string(),
        ])
        .unwrap();
        assert_eq!(
            cmd,
            Command::Windows {
                title_contains: Some("Notepad".to_string())
            }
        );

        let cmd = parse_args([
            "ar-probe".to_string(),
            "inspect".to_string(),
            "--hwnd".to_string(),
            "0x1234".to_string(),
            "--rel-point".to_string(),
            "500,300".to_string(),
            "--rel-rect".to_string(),
            "100,100,200,200".to_string(),
        ])
        .unwrap();
        assert_eq!(
            cmd,
            Command::Inspect {
                hwnd: 0x1234,
                rel_point: Some(NormalizedPoint { x: 500, y: 300 }),
                rel_region: Some(NormalizedRegion {
                    x: 100,
                    y: 100,
                    w: 200,
                    h: 200
                }),
            }
        );

        let cmd = parse_args(["ar-probe".to_string(), "--contract".to_string()]).unwrap();
        assert_eq!(cmd, Command::Contract);
    }

    #[test]
    fn cli_end_to_end_roundtrip_with_mock_backend() {
        let backend = MockProbeBackend::with_sample_window(0x1234, true);

        let win_json = run_cli(
            [
                "ar-probe".to_string(),
                "windows".to_string(),
                "--title-contains".to_string(),
                "mock".to_string(),
            ],
            &backend,
        )
        .unwrap();
        let win_out: ProbeWindowsOutput = serde_json::from_str(&win_json).unwrap();
        assert_eq!(win_out.windows.len(), 1);
        assert_eq!(win_out.windows[0].hwnd, "0x1234");

        let insp_json = run_cli(
            [
                "ar-probe".to_string(),
                "inspect".to_string(),
                "--hwnd".to_string(),
                "0x1234".to_string(),
                "--rel-point".to_string(),
                "500,300".to_string(),
                "--rel-rect".to_string(),
                "100,100,200,200".to_string(),
            ],
            &backend,
        )
        .unwrap();
        let insp_out: ProbeInspectOutput = serde_json::from_str(&insp_json).unwrap();
        assert!(insp_out.ok);
        assert_eq!(insp_out.point.unwrap().hex_color, "#F08010");
        assert_eq!(insp_out.region.unwrap().sha256.len(), 64);

        let contract_json =
            run_cli(["ar-probe".to_string(), "--contract".to_string()], &backend).unwrap();
        let contract_out: ProbeContractOutput = serde_json::from_str(&contract_json).unwrap();
        assert_eq!(contract_out.schema_version, "ar-posix.v1");
        assert_eq!(contract_out.tool, "ar-probe");
    }
}
