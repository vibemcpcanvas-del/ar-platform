use ar_posix::{ActionSequenceV1, NormalizedRect, PosixOp};
use serde::Deserialize;
use std::f64::consts::TAU;

pub const MIN_DWELL_MS: u32 = 35;
pub const DEFAULT_MIN_SPAN: u16 = 12;
pub const AR1_PHI: f64 = 0.70;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrictNormalizedRect {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum StrictPosixOp {
    RelClick {
        rect: StrictNormalizedRect,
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrictActionSequenceV1 {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub ops: Vec<StrictPosixOp>,
}

impl From<StrictNormalizedRect> for NormalizedRect {
    fn from(r: StrictNormalizedRect) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

impl From<StrictPosixOp> for PosixOp {
    fn from(op: StrictPosixOp) -> Self {
        match op {
            StrictPosixOp::RelClick { rect, button } => Self::RelClick {
                rect: rect.into(),
                button,
            },
            StrictPosixOp::TypeAscii { text } => Self::TypeAscii { text },
            StrictPosixOp::TypeSecret { alias } => Self::TypeSecret { alias },
            StrictPosixOp::KeyPress { make_code } => Self::KeyPress { make_code },
            StrictPosixOp::KeyDown { make_code } => Self::KeyDown { make_code },
            StrictPosixOp::KeyUp { make_code } => Self::KeyUp { make_code },
            StrictPosixOp::WaitMs { ms } => Self::WaitMs { ms },
        }
    }
}

impl From<StrictActionSequenceV1> for ActionSequenceV1 {
    fn from(seq: StrictActionSequenceV1) -> Self {
        Self {
            schema_version: seq.schema_version,
            id: seq.id,
            name: seq.name,
            ops: seq.ops.into_iter().map(Into::into).collect(),
        }
    }
}

/// Deterministic SplitMix64 PRNG.
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a uniform f64 in `(0.0, 1.0)`.
    pub fn next_open01(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        ((bits as f64) + 0.5) / ((1u64 << 53) as f64)
    }

    pub fn next_normal(&mut self) -> f64 {
        let u1 = self.next_open01();
        let u2 = self.next_open01();
        (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos()
    }

    pub fn next_exp(&mut self, tau: f64) -> f64 {
        let u = self.next_open01();
        -tau * u.ln()
    }
}

/// Ex-Gaussian + AR(1) ($\phi = 0.70$) temporal interval generator with 35 ms floor.
#[derive(Debug, Clone)]
pub struct ExGaussianAr1 {
    rng: SplitMix64,
    ar1_state: f64,
}

impl ExGaussianAr1 {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: SplitMix64::new(seed),
            ar1_state: 0.0,
        }
    }

    pub fn next_interval_ms(&mut self, base_ms: Option<u32>) -> u32 {
        let z_ar = self.rng.next_normal();
        self.ar1_state = AR1_PHI * self.ar1_state + 18.0 * z_ar;

        let z_gauss = self.rng.next_normal();
        let exp_tail = self.rng.next_exp(45.0);
        let mu = base_ms.map(|b| f64::from(b).max(60.0)).unwrap_or(60.0);

        let sample = mu + 8.0 * z_gauss + exp_tail + self.ar1_state;
        let clamped = sample.round().max(f64::from(MIN_DWELL_MS));
        clamped.min(f64::from(u32::MAX)) as u32
    }
}

pub fn clamp_rect_min_span(rect: NormalizedRect, min_span: u16) -> NormalizedRect {
    let span = min_span.clamp(1, 1000);
    let (left, right) = expand_axis(rect.left, rect.right, span);
    let (top, bottom) = expand_axis(rect.top, rect.bottom, span);
    NormalizedRect {
        left,
        top,
        right,
        bottom,
    }
}

fn expand_axis(start: u16, end: u16, min_span: u16) -> (u16, u16) {
    let s = start.min(1000);
    let e = end.min(1000).max(s);
    if e - s >= min_span {
        return (s, e);
    }
    let center = (u32::from(s) + u32::from(e)) / 2;
    let half = u32::from(min_span) / 2;
    let mut new_s = center.saturating_sub(half);
    let mut new_e = new_s + u32::from(min_span);
    if new_e > 1000 {
        new_e = 1000;
        new_s = 1000 - u32::from(min_span);
    }
    (new_s as u16, new_e as u16)
}

#[derive(Debug, Clone, Copy)]
pub struct HumanizeConfig {
    pub seed: u64,
    pub min_span: u16,
    pub split_key_dwell: bool,
}

pub fn humanize_sequence(
    raw_json: &str,
    config: HumanizeConfig,
) -> Result<ActionSequenceV1, String> {
    let strict: StrictActionSequenceV1 = serde_json::from_str(raw_json)
        .map_err(|e| format!("input JSON failed strict ar-posix.v1 schema: {e}"))?;
    let input: ActionSequenceV1 = strict.into();
    input
        .validate()
        .map_err(|errno| format!("input sequence invalid: {errno:?}"))?;

    let mut model = ExGaussianAr1::new(config.seed);
    let mut out_ops = Vec::with_capacity(input.ops.len() * 2);

    for op in input.ops {
        match op {
            PosixOp::RelClick { rect, button } => {
                let safe_rect = clamp_rect_min_span(rect, config.min_span);
                out_ops.push(PosixOp::RelClick {
                    rect: safe_rect,
                    button,
                });
            }
            PosixOp::KeyPress { make_code } if config.split_key_dwell => {
                let dwell_ms = model.next_interval_ms(None);
                out_ops.push(PosixOp::KeyDown { make_code });
                out_ops.push(PosixOp::WaitMs { ms: dwell_ms });
                out_ops.push(PosixOp::KeyUp { make_code });
            }
            PosixOp::WaitMs { ms } => {
                let modulated = model.next_interval_ms(Some(ms));
                out_ops.push(PosixOp::WaitMs { ms: modulated });
            }
            other => out_ops.push(other),
        }
    }

    let output = ActionSequenceV1 {
        schema_version: input.schema_version,
        id: input.id,
        name: input.name,
        ops: out_ops,
    };
    output
        .validate()
        .map_err(|errno| format!("humanized sequence invalid: {errno:?}"))?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistical_ex_gaussian_ar1_properties_over_1000_samples() {
        let mut model = ExGaussianAr1::new(0x5EED_2026);
        let n = 1000usize;
        let samples: Vec<f64> = (0..n)
            .map(|_| f64::from(model.next_interval_ms(None)))
            .collect();

        assert!(samples.iter().all(|&x| x >= 35.0));

        let mean = samples.iter().sum::<f64>() / (n as f64);
        let m2 = samples.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (n as f64);
        let std = m2.sqrt();
        let m3 = samples.iter().map(|&x| (x - mean).powi(3)).sum::<f64>() / (n as f64);
        let skew = m3 / std.powi(3);

        let num: f64 = samples
            .windows(2)
            .map(|w| (w[0] - mean) * (w[1] - mean))
            .sum();
        let lag1_ac = num / (m2 * (n as f64));

        assert!(skew > 0.5, "expected positive skew > 0.5, got {skew}");
        assert!(
            (0.10..=0.45).contains(&lag1_ac),
            "expected lag-1 AC in [0.10, 0.45], got {lag1_ac}"
        );
    }

    #[test]
    fn splits_key_press_clamps_narrow_rect_and_preserves_secret_alias() {
        let input = r#"{
            "schema_version": "ar-posix.v1",
            "id": "hum-1",
            "name": "Humanize Test",
            "ops": [
                {"op": "rel_click", "rect": {"left": 996, "top": 0, "right": 998, "bottom": 2}, "button": "left"},
                {"op": "key_press", "make_code": 28},
                {"op": "wait_ms", "ms": 10},
                {"op": "type_secret", "alias": "login-password"}
            ]
        }"#;

        let out = humanize_sequence(
            input,
            HumanizeConfig {
                seed: 42,
                min_span: DEFAULT_MIN_SPAN,
                split_key_dwell: true,
            },
        )
        .unwrap();

        match &out.ops[0] {
            PosixOp::RelClick { rect, .. } => {
                assert!(rect.right <= 1000 && rect.bottom <= 1000);
                assert!(rect.right - rect.left >= DEFAULT_MIN_SPAN);
                assert!(rect.bottom - rect.top >= DEFAULT_MIN_SPAN);
            }
            other => panic!("expected RelClick, got {other:?}"),
        }

        assert!(matches!(out.ops[1], PosixOp::KeyDown { make_code: 28 }));
        match out.ops[2] {
            PosixOp::WaitMs { ms } => assert!(ms >= MIN_DWELL_MS),
            ref other => panic!("expected WaitMs, got {other:?}"),
        }
        assert!(matches!(out.ops[3], PosixOp::KeyUp { make_code: 28 }));
        match out.ops[4] {
            PosixOp::WaitMs { ms } => assert!(ms >= MIN_DWELL_MS),
            ref other => panic!("expected WaitMs, got {other:?}"),
        }
        assert_eq!(
            out.ops[5],
            PosixOp::TypeSecret {
                alias: "login-password".to_string()
            }
        );
    }
}
