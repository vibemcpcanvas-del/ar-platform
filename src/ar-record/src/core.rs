use ar_humanizer::core::{humanize_sequence, HumanizeConfig, DEFAULT_MIN_SPAN};
use ar_lint::lint_sequence_json;
use ar_posix::{ActionSequenceV1, NormalizedRect, PosixOp};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const RECORDING_SCHEMA_V1: &str = "ar-recording.v1";
pub const DEFAULT_MIN_DWELL_MS: u32 = 35;
pub const DEFAULT_MIN_BLOCK_MS: u32 = 2000;
pub const DEFAULT_MAX_BLOCK_MS: u32 = 4000;
pub const SAFETY_KEYUP_MAKE_CODE: u16 = 72;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingV1 {
    pub schema_version: String,
    pub recording_id: String,
    pub events: Vec<RecordedEvent>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecordedEvent {
    KeyTap {
        at_ms: u32,
        make_code: u16,
        dwell_ms: u32,
        #[serde(default)]
        minimap_xy: Option<[i32; 2]>,
    },
    KeyHold {
        at_ms: u32,
        make_code: u16,
        duration_ms: u32,
        #[serde(default)]
        minimap_xy: Option<[i32; 2]>,
    },
    Wait {
        at_ms: u32,
        ms: u32,
        #[serde(default)]
        minimap_xy: Option<[i32; 2]>,
    },
    RelClick {
        at_ms: u32,
        rect: NormalizedRect,
        button: String,
        #[serde(default)]
        minimap_xy: Option<[i32; 2]>,
    },
}

impl RecordedEvent {
    pub fn at_ms(&self) -> u32 {
        match self {
            Self::KeyTap { at_ms, .. }
            | Self::KeyHold { at_ms, .. }
            | Self::Wait { at_ms, .. }
            | Self::RelClick { at_ms, .. } => *at_ms,
        }
    }

    pub fn minimap_xy(&self) -> Option<[i32; 2]> {
        match self {
            Self::KeyTap { minimap_xy, .. }
            | Self::KeyHold { minimap_xy, .. }
            | Self::Wait { minimap_xy, .. }
            | Self::RelClick { minimap_xy, .. } => *minimap_xy,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct BuildMetadata {
    pub anchor_farm_point: Option<[i32; 2]>,
    pub shuttle_river_endpoints: Option<[[i32; 2]; 2]>,
    pub portal_cycle_pairs: Vec<[[i32; 2]; 2]>,
    pub sweep_loot_waypoints: Vec<[i32; 2]>,
}

#[derive(Debug, Clone, Copy)]
pub struct CompileConfig {
    pub seed: u64,
    pub min_dwell_ms: u32,
    pub min_block_ms: u32,
    pub max_block_ms: u32,
}

impl Default for CompileConfig {
    fn default() -> Self {
        Self {
            seed: 4000,
            min_dwell_ms: DEFAULT_MIN_DWELL_MS,
            min_block_ms: DEFAULT_MIN_BLOCK_MS,
            max_block_ms: DEFAULT_MAX_BLOCK_MS,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompiledBlock {
    pub file_name: String,
    pub sequence: ActionSequenceV1,
    pub duration_ms: u32,
    pub min_dwell_ms: u32,
}

#[derive(Debug, Clone)]
pub struct CompileResult {
    pub recording_id: String,
    pub blocks: Vec<CompiledBlock>,
    pub dwell_clamped_count: u32,
    pub min_dwell_ms: u32,
    pub bt_tree: Value,
    pub build_metadata: Option<BuildMetadata>,
}

fn new_block_ops() -> (Vec<PosixOp>, u32) {
    // Leading KeyUp(UP=72) + WaitMs(45) safety guard
    (
        vec![
            PosixOp::KeyUp {
                make_code: SAFETY_KEYUP_MAKE_CODE,
            },
            PosixOp::WaitMs { ms: 45 },
        ],
        45,
    )
}

fn finalize_block(
    index: usize,
    tree_id: &str,
    mut ops: Vec<PosixOp>,
    duration_ms: u32,
    cfg: CompileConfig,
) -> Result<CompiledBlock, String> {
    if duration_ms < cfg.min_block_ms {
        let pad = (cfg.min_block_ms - duration_ms).max(cfg.min_dwell_ms);
        ops.push(PosixOp::WaitMs { ms: pad });
    }

    let raw_seq = ActionSequenceV1 {
        schema_version: "ar-posix.v1".to_string(),
        id: format!("{tree_id}_block_{:02}", index + 1),
        name: format!("Recorded Block {:02}", index + 1),
        ops,
    };
    let raw_json = serde_json::to_string(&raw_seq).map_err(|e| e.to_string())?;
    let humanized = humanize_sequence(
        &raw_json,
        HumanizeConfig {
            seed: cfg.seed.saturating_add(index as u64),
            min_span: DEFAULT_MIN_SPAN,
            split_key_dwell: true,
        },
    )?;
    let hum_json = serde_json::to_string(&humanized).map_err(|e| e.to_string())?;
    let min_span_u16 = u16::try_from(cfg.min_dwell_ms)
        .map_err(|_| format!("min_dwell_ms {} exceeds u16::MAX", cfg.min_dwell_ms))?;
    let linted = lint_sequence_json(&hum_json, min_span_u16)
        .map_err(|vs| format!("ar-lint rejected compiled block {}: {vs:?}", index + 1))?;

    let mut actual_duration: u32 = 0;
    let mut observed_min_dwell = u32::MAX;
    for op in &linted.sequence.ops {
        if let PosixOp::WaitMs { ms } = op {
            actual_duration = actual_duration.saturating_add(*ms);
            observed_min_dwell = observed_min_dwell.min(*ms);
        }
    }
    if observed_min_dwell == u32::MAX {
        observed_min_dwell = cfg.min_dwell_ms;
    }

    Ok(CompiledBlock {
        file_name: format!("recorded_block_{:02}.json", index + 1),
        sequence: linted.sequence,
        duration_ms: actual_duration,
        min_dwell_ms: observed_min_dwell,
    })
}

pub fn compile_recording(
    raw_json: &str,
    tree_id: &str,
    sequence_dir: &str,
    cfg: CompileConfig,
) -> Result<CompileResult, String> {
    if cfg.min_dwell_ms < DEFAULT_MIN_DWELL_MS {
        return Err(format!(
            "min_dwell_ms must be >= {DEFAULT_MIN_DWELL_MS}, got {}",
            cfg.min_dwell_ms
        ));
    }
    if cfg.min_block_ms < 500 || cfg.min_block_ms > cfg.max_block_ms {
        return Err(format!(
            "invalid block duration window: {}..={}",
            cfg.min_block_ms, cfg.max_block_ms
        ));
    }
    if tree_id.trim().is_empty() {
        return Err("tree_id must not be empty".to_string());
    }

    let rec: RecordingV1 = serde_json::from_str(raw_json.trim_start_matches('\u{FEFF}'))
        .map_err(|e| format!("invalid recording JSON: {e}"))?;
    if rec.schema_version != RECORDING_SCHEMA_V1 {
        return Err(format!(
            "unsupported schema_version `{}`; expected `{RECORDING_SCHEMA_V1}`",
            rec.schema_version
        ));
    }
    if rec.recording_id.trim().is_empty() || rec.events.is_empty() {
        return Err("recording_id and events must be non-empty".to_string());
    }

    let mut events = rec.events;
    events.sort_by_key(RecordedEvent::at_ms);

    let coords: Vec<[i32; 2]> = events.iter().filter_map(RecordedEvent::minimap_xy).collect();
    let build_metadata = if coords.is_empty() {
        None
    } else {
        let sum_x: i64 = coords.iter().map(|c| i64::from(c[0])).sum();
        let sum_y: i64 = coords.iter().map(|c| i64::from(c[1])).sum();
        let n = coords.len() as i64;
        let anchor = [(sum_x / n) as i32, (sum_y / n) as i32];

        let left_pt = *coords.iter().min_by_key(|c| c[0]).unwrap();
        let right_pt = *coords.iter().max_by_key(|c| c[0]).unwrap();

        let mut portal_pairs = Vec::new();
        let mut waypoints: Vec<[i32; 2]> = Vec::new();
        for &pt in &coords {
            if let Some(&prev) = waypoints.last() {
                let dx = i64::from(pt[0] - prev[0]);
                let dy = i64::from(pt[1] - prev[1]);
                let d2 = dx * dx + dy * dy;
                if d2 >= 150 * 150 {
                    portal_pairs.push([prev, pt]);
                }
                if d2 >= 25 * 25 {
                    waypoints.push(pt);
                }
            } else {
                waypoints.push(pt);
            }
        }

        Some(BuildMetadata {
            anchor_farm_point: Some(anchor),
            shuttle_river_endpoints: Some([left_pt, right_pt]),
            portal_cycle_pairs: portal_pairs,
            sweep_loot_waypoints: waypoints,
        })
    };

    let mut blocks: Vec<CompiledBlock> = Vec::new();
    let (mut cur_ops, mut cur_dur) = new_block_ops();
    let mut dwell_clamped_count: u32 = 0;
    let mut prev_end_ms: u32 = events[0].at_ms();

    for ev in events {
        let mut ev_ops: Vec<PosixOp> = Vec::new();
        let mut ev_dur: u32 = 0;

        let gap = ev.at_ms().saturating_sub(prev_end_ms);
        if gap >= cfg.min_dwell_ms {
            let clamped_gap = gap.min(cfg.max_block_ms / 2);
            ev_ops.push(PosixOp::WaitMs { ms: clamped_gap });
            ev_dur = ev_dur.saturating_add(clamped_gap);
        }

        match ev {
            RecordedEvent::KeyTap {
                at_ms,
                make_code,
                dwell_ms,
                ..
            } => {
                if dwell_ms < cfg.min_dwell_ms {
                    dwell_clamped_count += 1;
                }
                let norm = dwell_ms.max(cfg.min_dwell_ms);
                ev_ops.push(PosixOp::KeyDown { make_code });
                ev_ops.push(PosixOp::WaitMs { ms: norm });
                ev_ops.push(PosixOp::KeyUp { make_code });
                ev_dur = ev_dur.saturating_add(norm);
                prev_end_ms = at_ms.saturating_add(dwell_ms);
            }
            RecordedEvent::KeyHold {
                at_ms,
                make_code,
                duration_ms,
                ..
            } => {
                if duration_ms < cfg.min_dwell_ms {
                    dwell_clamped_count += 1;
                }
                let norm = duration_ms.max(cfg.min_dwell_ms);
                ev_ops.push(PosixOp::KeyDown { make_code });
                ev_ops.push(PosixOp::WaitMs { ms: norm });
                ev_ops.push(PosixOp::KeyUp { make_code });
                ev_dur = ev_dur.saturating_add(norm);
                prev_end_ms = at_ms.saturating_add(duration_ms);
            }
            RecordedEvent::Wait { at_ms, ms, .. } => {
                if ms < cfg.min_dwell_ms {
                    dwell_clamped_count += 1;
                }
                let norm = ms.max(cfg.min_dwell_ms);
                ev_ops.push(PosixOp::WaitMs { ms: norm });
                ev_dur = ev_dur.saturating_add(norm);
                prev_end_ms = at_ms.saturating_add(ms);
            }
            RecordedEvent::RelClick {
                at_ms,
                rect,
                button,
                ..
            } => {
                rect.validate().map_err(|e| format!("invalid rel_click rect: {e}"))?;
                ev_ops.push(PosixOp::RelClick { rect, button });
                ev_ops.push(PosixOp::WaitMs {
                    ms: cfg.min_dwell_ms,
                });
                ev_dur = ev_dur.saturating_add(cfg.min_dwell_ms);
                prev_end_ms = at_ms.saturating_add(cfg.min_dwell_ms);
            }
        }

        if cur_dur >= cfg.min_block_ms && (cur_dur.saturating_add(ev_dur) > cfg.max_block_ms) {
            let idx = blocks.len();
            blocks.push(finalize_block(idx, tree_id, cur_ops, cur_dur, cfg)?);
            let next = new_block_ops();
            cur_ops = next.0;
            cur_dur = next.1;
        }

        cur_ops.extend(ev_ops);
        cur_dur = cur_dur.saturating_add(ev_dur);

        if cur_dur >= cfg.min_block_ms && cur_dur <= cfg.max_block_ms {
            // Keep accumulating until next event would exceed max_block_ms
        }
    }

    if cur_ops.len() > 2 || blocks.is_empty() {
        let idx = blocks.len();
        blocks.push(finalize_block(idx, tree_id, cur_ops, cur_dur, cfg)?);
    }

    let min_dwell_ms = blocks
        .iter()
        .map(|b| b.min_dwell_ms)
        .min()
        .unwrap_or(cfg.min_dwell_ms);

    let mut children = vec![
        json!({ "type": "condition", "name": "p0_focus_guard", "check": "is_foreground" }),
        json!({ "type": "condition", "name": "p0_resolution_guard", "check": "resolution_intact" }),
        json!({ "type": "condition", "name": "p0_dpi_guard", "check": "dpi_intact" }),
        json!({ "type": "condition", "name": "p0_modal_guard", "check": "no_modal_2ticks" }),
        json!({ "type": "condition", "name": "p1_rune_guard", "check": "no_rune_3ticks" }),
    ];
    for (idx, b) in blocks.iter().enumerate() {
        children.push(json!({
            "type": "action_block",
            "name": format!("recorded_step_{:02}", idx + 1),
            "block_file": b.file_name
        }));
    }

    let bt_tree = json!({
        "schema_version": "ar-recipe-bt.v1",
        "tree_id": tree_id,
        "sequence_dir": sequence_dir,
        "root": {
            "type": "reactive_sequence",
            "name": format!("{tree_id}_recorded_subtree"),
            "children": children
        }
    });

    Ok(CompileResult {
        recording_id: rec.recording_id,
        blocks,
        dwell_clamped_count,
        min_dwell_ms,
        bt_tree,
        build_metadata,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_8s_recording_into_2_to_4s_blocks_and_clamps_short_dwell() {
        let rec = json!({
            "schema_version": "ar-recording.v1",
            "recording_id": "demo_8s",
            "events": [
                { "kind": "key_tap", "at_ms": 0, "make_code": 77, "dwell_ms": 18 },
                { "kind": "key_hold", "at_ms": 100, "make_code": 77, "duration_ms": 1400 },
                { "kind": "key_tap", "at_ms": 1600, "make_code": 30, "dwell_ms": 20 },
                { "kind": "key_hold", "at_ms": 1800, "make_code": 75, "duration_ms": 1500 },
                { "kind": "key_tap", "at_ms": 3400, "make_code": 31, "dwell_ms": 22 },
                { "kind": "key_hold", "at_ms": 3600, "make_code": 77, "duration_ms": 1600 },
                { "kind": "key_hold", "at_ms": 5300, "make_code": 75, "duration_ms": 1600 },
                { "kind": "wait", "at_ms": 7000, "ms": 900 }
            ]
        })
        .to_string();

        let res = compile_recording(
            &rec,
            "maple-hunter-recorded",
            "targets/maple-hunter/sequences",
            CompileConfig::default(),
        )
        .unwrap();

        assert!(
            (2..=3).contains(&res.blocks.len()),
            "expected 2..=3 blocks, got {}",
            res.blocks.len()
        );
        assert_eq!(res.dwell_clamped_count, 3);
        assert!(res.min_dwell_ms >= 35);
        for b in &res.blocks {
            assert!(
                b.duration_ms >= 2000 && b.duration_ms <= 4500,
                "block {} duration {} out of range",
                b.file_name,
                b.duration_ms
            );
            assert_eq!(
                b.sequence.ops.first(),
                Some(&PosixOp::KeyUp {
                    make_code: SAFETY_KEYUP_MAKE_CODE
                })
            );
        }
        assert_eq!(res.bt_tree["schema_version"], "ar-recipe-bt.v1");
        assert_eq!(res.bt_tree["root"]["type"], "reactive_sequence");
    }

    #[test]
    fn rejects_invalid_schema_version_or_unknown_fields() {
        let bad = r#"{"schema_version":"bad.v1","recording_id":"x","events":[]}"#;
        assert!(compile_recording(bad, "t", "s", CompileConfig::default()).is_err());

        let unknown = r#"{"schema_version":"ar-recording.v1","recording_id":"x","extra":1,"events":[{"kind":"wait","at_ms":0,"ms":50}]}"#;
        assert!(compile_recording(unknown, "t", "s", CompileConfig::default()).is_err());
    }

    #[test]
    fn extracts_minimap_xy_build_metadata_when_present() {
        let rec = json!({
            "schema_version": "ar-recording.v1",
            "recording_id": "lara_xy_meta",
            "events": [
                { "kind": "key_hold", "at_ms": 0, "make_code": 77, "duration_ms": 1100, "minimap_xy": [200, 500] },
                { "kind": "key_tap", "at_ms": 1200, "make_code": 72, "dwell_ms": 50, "minimap_xy": [450, 500] },
                { "kind": "key_hold", "at_ms": 1400, "make_code": 75, "duration_ms": 1100, "minimap_xy": [780, 220] }
            ]
        })
        .to_string();

        let res = compile_recording(&rec, "lara-meta", "targets/maple-hunter/sequences", CompileConfig::default()).unwrap();
        let meta = res.build_metadata.expect("expected build_metadata");
        assert!(meta.anchor_farm_point.is_some());
        assert_eq!(meta.shuttle_river_endpoints, Some([[200, 500], [780, 220]]));
        assert_eq!(meta.portal_cycle_pairs.len(), 2);
        assert_eq!(meta.sweep_loot_waypoints.len(), 3);
    }
}
