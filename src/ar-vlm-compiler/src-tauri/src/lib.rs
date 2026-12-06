pub mod modules;

use anyhow::{bail, Context, Result};
use ar_posix::{ActionSequenceV1, PosixOp};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use image::{Rgba, RgbaImage};
use modules::action_sequence::normalize_and_validate_action_sequence;
use modules::clipboard::copy_text_to_clipboard;
use modules::vlm_client::{compile_with_vlm, send_coarena_feedback};
use modules::window_capture::{
    capture_client_png, init_dpi_awareness, list_visible_windows, resolve_target_window,
    CapturedClient, WindowInfo,
};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::Cursor;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct WindowDto {
    pub hwnd: isize,
    pub title: String,
    pub width: u32,
    pub height: u32,
}

impl From<WindowInfo> for WindowDto {
    fn from(window: WindowInfo) -> Self {
        Self {
            hwnd: window.hwnd,
            title: window.title,
            width: window.width,
            height: window.height,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CompileRequest {
    pub hwnd: isize,
    pub goal: String,
    pub model: String,
    pub endpoint: String,
    pub api_key: String,
    pub copy_clipboard: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompileResponse {
    pub target_hwnd: isize,
    pub sequence: ActionSequenceV1,
    pub overlay_data_url: String,
    pub request_id: Option<String>,
}

#[tauri::command]
fn cmd_list_windows() -> Vec<WindowDto> {
    list_visible_windows()
        .into_iter()
        .map(WindowDto::from)
        .collect()
}

#[tauri::command]
fn cmd_preview_window(hwnd: isize) -> Result<String, String> {
    let window = resolve_target_window(Some(hwnd), None).map_err(|error| error.to_string())?;
    let capture = capture_client_png(&window).map_err(|error| error.to_string())?;
    let base64_png = BASE64.encode(&capture.png_bytes);
    Ok(format!("data:image/png;base64,{base64_png}"))
}

#[tauri::command]
fn cmd_compile(request: CompileRequest) -> Result<CompileResponse, String> {
    if request.goal.trim().is_empty() {
        return Err("자연어 지시문(Goal)을 입력하세요.".into());
    }
    let window =
        resolve_target_window(Some(request.hwnd), None).map_err(|error| error.to_string())?;
    let capture = capture_client_png(&window).map_err(|error| error.to_string())?;

    let outcome = compile_with_vlm(
        &request.endpoint,
        &request.api_key,
        &request.model,
        &capture,
        request.goal.trim(),
    )
    .map_err(|error| error.to_string())?;

    let sequence = outcome.sequence;
    let sequence_json =
        serde_json::to_string_pretty(&sequence).map_err(|error| error.to_string())?;
    let overlay_data_url =
        render_overlay_data_url(&capture, &sequence).map_err(|error| error.to_string())?;

    if request.copy_clipboard {
        copy_text_to_clipboard(&sequence_json).map_err(|error| error.to_string())?;
    }

    Ok(CompileResponse {
        target_hwnd: window.hwnd,
        sequence,
        overlay_data_url,
        request_id: outcome.response_id,
    })
}

#[tauri::command]
fn cmd_send_feedback(
    endpoint: String,
    api_key: String,
    request_id: String,
    rating: String,
) -> Result<(), String> {
    send_coarena_feedback(&endpoint, &api_key, &request_id, &rating)
        .map_err(|error| error.to_string())
}

fn render_overlay_data_url(
    capture: &CapturedClient,
    sequence: &ActionSequenceV1,
) -> anyhow::Result<String> {
    let mut image: RgbaImage = image::load_from_memory(&capture.png_bytes)?.to_rgba8();
    let width = capture.info.width as i32;
    let height = capture.info.height as i32;
    let green = Rgba([0, 230, 118, 255]);

    for operation in &sequence.ops {
        if let PosixOp::RelClick { rect, .. } = operation {
            let x1 = normalized_to_image_pixel(rect.left, capture.info.width);
            let y1 = normalized_to_image_pixel(rect.top, capture.info.height);
            let x2 = normalized_to_image_pixel(rect.right, capture.info.width);
            let y2 = normalized_to_image_pixel(rect.bottom, capture.info.height);

            for thickness in 0..3 {
                let left = (x1 - thickness).max(0);
                let top = (y1 - thickness).max(0);
                let right = (x2 + thickness).min(width - 1);
                let bottom = (y2 + thickness).min(height - 1);
                for x in left..=right {
                    image.put_pixel(x as u32, top as u32, green);
                    image.put_pixel(x as u32, bottom as u32, green);
                }
                for y in top..=bottom {
                    image.put_pixel(left as u32, y as u32, green);
                    image.put_pixel(right as u32, y as u32, green);
                }
            }
        }
    }

    let mut output = Vec::new();
    image.write_to(&mut Cursor::new(&mut output), image::ImageFormat::Png)?;
    Ok(format!("data:image/png;base64,{}", BASE64.encode(&output)))
}

fn normalized_to_image_pixel(coordinate: u16, dimension: u32) -> i32 {
    let pixel = (u64::from(coordinate) * u64::from(dimension)) / 1000;
    pixel.min(u64::from(dimension.saturating_sub(1))) as i32
}

#[derive(Debug)]
struct CliOptions {
    hwnd: isize,
    goal: String,
    endpoint: String,
    api_key: String,
    model: String,
    offline_plan: Option<PathBuf>,
}

pub fn run_cli(arguments: &[OsString]) -> Result<()> {
    let options = parse_cli_options(arguments)?;
    let mut sequence = if let Some(path) = &options.offline_plan {
        eprintln!("Reading offline ActionSequenceV1 from {}", path.display());
        let contents = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read offline plan at {}", path.display()))?;
        serde_json::from_str(&contents)
            .with_context(|| format!("offline plan at {} is not valid JSON", path.display()))?
    } else {
        init_dpi_awareness();
        eprintln!("Capturing target window {}", options.hwnd);
        let window = resolve_target_window(Some(options.hwnd), None)?;
        let capture = capture_client_png(&window)?;
        eprintln!("Compiling goal with model {}", options.model);
        compile_with_vlm(
            &options.endpoint,
            &options.api_key,
            &options.model,
            &capture,
            options.goal.trim(),
        )?
        .sequence
    };

    normalize_and_validate_action_sequence(&mut sequence)?;
    let json = serde_json::to_string_pretty(&sequence)?;
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(json.as_bytes())?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

fn parse_cli_options(arguments: &[OsString]) -> Result<CliOptions> {
    let mut hwnd = None;
    let mut goal = None;
    let mut endpoint = std::env::var("AR_VLM_ENDPOINT")
        .unwrap_or_else(|_| "https://coarena.ai/api/v1/chat/completions".to_owned());
    let api_key = std::env::var("AR_VLM_API_KEY")
        .or_else(|_| std::env::var("COARENA_API_KEY"))
        .unwrap_or_default();
    let mut model = std::env::var("AR_VLM_MODEL").unwrap_or_else(|_| "gemini-3-8-flash".to_owned());
    let mut offline_plan = None;

    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index]
            .to_str()
            .context("CLI arguments must be valid Unicode")?;
        index += 1;
        if let Some(value) = argument.strip_prefix("--hwnd=") {
            hwnd = Some(parse_hwnd(value)?);
            continue;
        }
        if let Some(value) = argument.strip_prefix("--goal=") {
            goal = Some(value.to_owned());
            continue;
        }
        if let Some(value) = argument.strip_prefix("--endpoint=") {
            endpoint = value.to_owned();
            continue;
        }
        if let Some(value) = argument.strip_prefix("--model=") {
            model = value.to_owned();
            continue;
        }
        if let Some(value) = argument.strip_prefix("--offline-plan=") {
            offline_plan = Some(PathBuf::from(value));
            continue;
        }

        let value = match argument {
            "--hwnd" | "--goal" | "--endpoint" | "--model" | "--offline-plan" => {
                let value = arguments
                    .get(index)
                    .context(format!("missing value for {argument}"))?
                    .to_str()
                    .context("CLI option values must be valid Unicode")?;
                index += 1;
                Some(value)
            }
            _ => None,
        };
        match argument {
            "--hwnd" => hwnd = Some(parse_hwnd(value.context("missing HWND")?)?),
            "--goal" => goal = Some(value.context("missing goal")?.to_owned()),
            "--endpoint" => endpoint = value.context("missing endpoint")?.to_owned(),
            "--model" => model = value.context("missing model")?.to_owned(),
            "--offline-plan" => {
                offline_plan = Some(PathBuf::from(value.context("missing offline plan")?))
            }
            _ => bail!("unknown CLI option: {argument}"),
        }
    }

    let hwnd = hwnd.context("--hwnd is required")?;
    let goal = goal.context("--goal is required")?;
    if goal.trim().is_empty() {
        bail!("--goal must not be empty");
    }
    if endpoint.trim().is_empty() {
        bail!("--endpoint must not be empty");
    }
    if model.trim().is_empty() {
        bail!("--model must not be empty");
    }

    Ok(CliOptions {
        hwnd,
        goal,
        endpoint,
        api_key,
        model,
        offline_plan,
    })
}

fn parse_hwnd(value: &str) -> Result<isize> {
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        let value =
            usize::from_str_radix(hex, 16).context("--hwnd is not a valid hexadecimal handle")?;
        isize::try_from(value).context("--hwnd is outside the supported handle range")
    } else {
        value
            .parse()
            .context("--hwnd is not a valid integer handle")
    }
}

#[tauri::command]
fn cmd_copy_sequence(text: String) -> Result<(), String> {
    copy_text_to_clipboard(&text).map_err(|error| error.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_dpi_awareness();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            cmd_list_windows,
            cmd_preview_window,
            cmd_compile,
            cmd_copy_sequence,
            cmd_send_feedback
        ])
        .run(tauri::generate_context!())
        .expect("error while running ar-vlm-compiler");
}

#[cfg(test)]
mod cli_tests {
    use super::parse_cli_options;
    use std::ffi::OsString;

    #[test]
    fn parses_gnu_style_arguments_and_hexadecimal_hwnd() {
        let arguments = [
            "--hwnd".into(),
            "0x4d2".into(),
            "--goal".into(),
            "open settings".into(),
            "--offline-plan".into(),
            "sequence.json".into(),
        ];
        let options = parse_cli_options(&arguments).unwrap();

        assert_eq!(options.hwnd, 1234);
        assert_eq!(options.goal, "open settings");
        assert_eq!(
            options.offline_plan,
            Some(std::path::PathBuf::from("sequence.json"))
        );
    }

    #[test]
    fn rejects_missing_required_arguments() {
        let arguments = [OsString::from("--hwnd"), OsString::from("1234")];
        assert!(parse_cli_options(&arguments).is_err());
    }
}
