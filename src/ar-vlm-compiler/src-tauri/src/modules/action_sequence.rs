use anyhow::{anyhow, bail, Context, Result};
use ar_posix::{ActionSequenceV1, PosixOp};

pub fn normalize_and_validate_action_sequence(sequence: &mut ActionSequenceV1) -> Result<()> {
    sequence.id = sanitize_id(&sequence.id)?;
    sequence.name = sequence.name.trim().to_owned();
    if sequence.name.is_empty() {
        bail!("ActionSequenceV1 name must not be empty");
    }
    if sequence.ops.is_empty() {
        bail!("ActionSequenceV1 ops must not be empty");
    }

    for (index, operation) in sequence.ops.iter_mut().enumerate() {
        let step = index + 1;
        match operation {
            PosixOp::RelClick { rect, button } => {
                rect.validate().with_context(|| {
                    format!("operation {step} has an invalid normalized rectangle")
                })?;
                let normalized_button = button.trim().to_ascii_lowercase();
                if normalized_button != "left" && normalized_button != "right" {
                    bail!("operation {step} has an unsupported mouse button: {button}");
                }
                *button = normalized_button;
            }
            PosixOp::TypeAscii { text } => {
                if text.is_empty() || text.contains('\n') || text.contains('\r') {
                    bail!("operation {step} text must not be empty or contain a newline");
                }
                if text.contains("{{SECRET:") {
                    bail!("operation {step} must use type_secret for secret values");
                }
            }
            PosixOp::TypeSecret { alias } => {
                *alias = sanitize_alias(alias)
                    .with_context(|| format!("operation {step} has an invalid secret alias"))?;
            }
            PosixOp::KeyPress { .. } | PosixOp::KeyDown { .. } | PosixOp::KeyUp { .. } => {}
            PosixOp::WaitMs { ms } => {
                if *ms == 0 || *ms > 60_000 {
                    bail!("operation {step} wait must be in 1..=60000 milliseconds");
                }
            }
        }
    }

    sequence
        .validate()
        .map_err(|error| anyhow!("ActionSequenceV1 contract validation failed: {error:?}"))
}

fn sanitize_id(raw: &str) -> Result<String> {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '-'
            }
        })
        .collect();
    let clean = clean.trim_matches('-').to_owned();
    if clean.is_empty() || clean.len() > 64 {
        bail!("ActionSequenceV1 id is invalid: {raw}");
    }
    Ok(clean)
}

fn sanitize_alias(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let alias = trimmed
        .strip_prefix("{{SECRET:")
        .and_then(|value| value.strip_suffix("}}"))
        .unwrap_or(trimmed);
    if alias.is_empty()
        || alias.len() > 64
        || !alias.chars().all(|character| {
            character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
        })
    {
        bail!("secret aliases may contain only uppercase ASCII letters, digits, and underscores");
    }
    Ok(alias.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ar_posix::NormalizedRect;

    fn valid_sequence() -> ActionSequenceV1 {
        ActionSequenceV1 {
            schema_version: "ar-posix.v1".to_owned(),
            id: "search-settings".to_owned(),
            name: "Search settings".to_owned(),
            ops: vec![
                PosixOp::RelClick {
                    rect: NormalizedRect {
                        left: 100,
                        top: 200,
                        right: 300,
                        bottom: 400,
                    },
                    button: "left".to_owned(),
                },
                PosixOp::TypeAscii {
                    text: "bluetooth".to_owned(),
                },
                PosixOp::TypeSecret {
                    alias: "LOGIN_PASSWORD".to_owned(),
                },
                PosixOp::KeyPress { make_code: 28 },
                PosixOp::WaitMs { ms: 250 },
            ],
        }
    }

    #[test]
    fn emits_valid_ar_posix_sequence_without_kernel_fields_or_screen_coordinates() {
        let mut sequence = valid_sequence();
        normalize_and_validate_action_sequence(&mut sequence).unwrap();

        assert_eq!(sequence.schema_version, "ar-posix.v1");
        assert_eq!(sequence.validate(), Ok(()));
        for operation in &sequence.ops {
            if let PosixOp::RelClick { rect, .. } = operation {
                assert!([rect.left, rect.top, rect.right, rect.bottom]
                    .into_iter()
                    .all(|coordinate| (0..=1000).contains(&coordinate)));
            }
        }

        let json = serde_json::to_string(&sequence).unwrap();
        assert!(!json.contains("ime"));
        assert!(!json.contains("assume_english"));
        assert!(!json.contains("target_box"));
        assert!(!json.contains("client_origin"));
        assert!(!json.contains("screen"));
    }

    #[test]
    fn rejects_click_rectangles_outside_the_normalized_range() {
        let mut sequence = valid_sequence();
        if let PosixOp::RelClick { rect, .. } = &mut sequence.ops[0] {
            rect.right = 1001;
        }

        assert!(normalize_and_validate_action_sequence(&mut sequence).is_err());
    }

    #[test]
    fn sanitizes_sequence_ids_and_secret_aliases() {
        let mut sequence = valid_sequence();
        sequence.id = "  Settings Search!  ".to_owned();
        if let PosixOp::TypeSecret { alias } = &mut sequence.ops[2] {
            *alias = "{{SECRET:LOGIN_PASSWORD}}".to_owned();
        }

        normalize_and_validate_action_sequence(&mut sequence).unwrap();

        assert_eq!(sequence.id, "settings-search");
        assert!(matches!(
            &sequence.ops[2],
            PosixOp::TypeSecret { alias } if alias == "LOGIN_PASSWORD"
        ));
    }
}
