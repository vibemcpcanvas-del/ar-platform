use crate::modules::action_sequence::normalize_and_validate_action_sequence;
use crate::modules::window_capture::CapturedClient;
use anyhow::{bail, Context, Result};
use ar_posix::ActionSequenceV1;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde_json::json;

#[derive(Debug, Clone)]
pub struct VlmCompileOutcome {
    pub response_id: Option<String>,
    pub sequence: ActionSequenceV1,
}

const SYSTEM_PROMPT: &str = concat!(
    "You compile a user's UI goal into one ar-posix.v1 ActionSequenceV1.\n",
    "Return only a JSON object with exactly these root fields: schema_version, id, name, ops.\n",
    "Set schema_version to ar-posix.v1. Each operation uses the ar-posix tagged shape.\n",
    "Click example: {\"op\":\"rel_click\",\"rect\":{\"left\":100,\"top\":200,\"right\":300,\"bottom\":400},\"button\":\"left\"}. ",
    "Coordinates are normalized integers in 0..=1000, relative to the captured client image.\n",
    "Text example: {\"op\":\"type_ascii\",\"text\":\"hello\"}. Use only ASCII text and never put a secret in it.\n",
    "Secret example: {\"op\":\"type_secret\",\"alias\":\"LOGIN_PASSWORD\"}. Use an uppercase alias.\n",
    "Key example: {\"op\":\"key_press\",\"make_code\":28}. Use Windows scan codes: ESC=1, BACKSPACE=14, TAB=15, ENTER=28, SPACE=57, F1..F10=59..68, F11=87, F12=88, UP=57416, LEFT=57419, RIGHT=57421, DOWN=57424.\n",
    "Wait example: {\"op\":\"wait_ms\",\"ms\":200}. Waits must be 1..=60000 milliseconds.\n",
    "The ops array must contain at least one operation. Click rectangles must have ordered edges."
);

pub fn compile_with_vlm(
    endpoint: &str,
    api_key: &str,
    model: &str,
    capture: &CapturedClient,
    goal: &str,
) -> Result<VlmCompileOutcome> {
    let b64 = BASE64.encode(&capture.png_bytes);
    let data_url = format!("data:image/png;base64,{b64}");
    let user_text = format!(
        "Target Window Title: {}\nClient Resolution: {}x{} px\nUser Goal: {}",
        capture.info.title, capture.info.width, capture.info.height, goal
    );

    let payload = json!({
        "model": model,
        "temperature": 0.0,
        "messages": [
            { "role": "system", "content": SYSTEM_PROMPT },
            {
                "role": "user",
                "content": [
                    { "type": "text", "text": user_text },
                    { "type": "image_url", "image_url": { "url": data_url } }
                ]
            }
        ]
    });

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let mut request = client.post(endpoint).json(&payload);
    if !api_key.trim().is_empty() {
        request = request.bearer_auth(api_key.trim());
    }

    let response = request.send().context("VLM API request failed")?;
    let status = response.status();
    let header_request_id = response
        .headers()
        .get("x-coarena-request-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body_text = response.text().context("failed to read VLM response")?;
    if !status.is_success() {
        bail!("VLM API error ({status}): {body_text}");
    }

    let parsed: serde_json::Value = serde_json::from_str(&body_text)?;
    let response_id = header_request_id.or_else(|| parsed["id"].as_str().map(str::to_owned));
    let content = parsed["choices"][0]["message"]["content"]
        .as_str()
        .context("missing choices[0].message.content")?;
    let cleaned = content
        .trim()
        .trim_start_matches("\u{60}\u{60}\u{60}json")
        .trim_start_matches("\u{60}\u{60}\u{60}")
        .trim_end_matches("\u{60}\u{60}\u{60}")
        .trim();

    let mut sequence: ActionSequenceV1 = serde_json::from_str(cleaned)
        .with_context(|| format!("VLM response is not valid ActionSequenceV1 JSON:\n{cleaned}"))?;
    normalize_and_validate_action_sequence(&mut sequence)?;

    Ok(VlmCompileOutcome {
        response_id,
        sequence,
    })
}

pub fn send_coarena_feedback(
    endpoint: &str,
    api_key: &str,
    request_id: &str,
    rating: &str,
) -> Result<()> {
    let base = endpoint.trim_end_matches("/chat/completions");
    let feedback_url = format!("{base}/feedback");
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()?;

    let response = client
        .post(&feedback_url)
        .bearer_auth(api_key.trim())
        .json(&json!({ "request_id": request_id, "rating": rating }))
        .send()
        .context("feedback API request failed")?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().unwrap_or_default();
        bail!("feedback API error ({status}): {body}");
    }
    Ok(())
}
