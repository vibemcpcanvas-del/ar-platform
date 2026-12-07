use crate::hsm::{new_session_fsm, SessionEvent, State as HsmState};
pub use crate::ports::{
    ArProbeCaptureAdapter, Blackboard, DomainSensorPack, DryRunActuator, EventStreamSensorPack,
    KmdfDriverKernelActuator, MockCapturePort, ScreenCapturePort, SensorEvent,
    SensorProfileSimple, ActuatorPort,
};
use ar_humanizer::core::{humanize_sequence, HumanizeConfig, DEFAULT_MIN_SPAN};
use ar_lint::lint_sequence_json;
use ar_posix::{ActionSequenceV1, PosixOp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeBtV1 {
    pub schema_version: String,
    pub tree_id: String,
    pub sequence_dir: String,
    pub root: BtNode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BtNode {
    ReactiveSequence {
        name: String,
        children: Vec<BtNode>,
    },
    Fallback {
        name: String,
        children: Vec<BtNode>,
    },
    Cooldown {
        name: String,
        cooldown_cycles: u32,
        child: Box<BtNode>,
    },
    Condition {
        name: String,
        check: ConditionCheck,
    },
    ActionBlock {
        name: String,
        block_file: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionCheck {
    IsForeground,
    ResolutionIntact,
    DpiIntact,
    #[serde(rename = "no_modal_2ticks")]
    NoModal2ticks,
    #[serde(rename = "no_rune_3ticks")]
    NoRune3ticks,
    #[serde(rename = "not_stuck_3cycles")]
    NotStuck3cycles,
    CoordWithinTolerance,
    MinimapRightBound,
    MinimapLeftBound,
    LootSweepDue,
    MicroStepRequired,
    AlwaysTrue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtStatus {
    Success,
    Failure,
}

#[derive(Debug, Clone, Serialize)]
pub struct BtAuditEntry {
    pub cycle: usize,
    pub hsm_state: String,
    pub action: String,
    pub block: Option<String>,
    pub min_dwell_ms: Option<u32>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct TrajectorySummary {
    pub node_activations: BTreeMap<String, u32>,
    pub preemptions: u32,
    pub resource_gap_ticks: u32,
    pub idle_patrol_ticks: u32,
    pub max_preemption_ticks: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct BtRunReport {
    pub schema_version: String,
    pub ok: bool,
    pub exit_code: i32,
    pub state: String,
    pub halted_tier: Option<String>,
    pub hitl_required: bool,
    pub preempted_p3: bool,
    pub auto_captcha_attempted: bool,
    pub volatile_secrets_wiped: bool,
    pub hid_queue_cleared: bool,
    pub cycles_executed: usize,
    pub min_dwell_ms: u32,
    pub p2_retries: u32,
    pub directions_used: Vec<String>,
    pub trajectory_summary: TrajectorySummary,
    pub audit_log: Vec<BtAuditEntry>,
}

pub fn parse_hwnd_u64(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty HWND".to_string());
    }
    let val = if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16)
            .map_err(|_| format!("invalid hexadecimal HWND `{trimmed}`"))?
    } else {
        trimmed
            .parse::<u64>()
            .map_err(|_| format!("invalid decimal HWND `{trimmed}`"))?
    };
    if val == 0 {
        return Err("HWND must be non-zero".to_string());
    }
    Ok(val)
}

pub struct BtEvalContext<'a> {
    pub cycle: usize,
    pub event: SensorEvent,
    pub modal_streak: u32,
    pub p1_streak: u32,
    pub stuck_streak: u32,
    pub p2_retries: u32,
    pub direction_left: bool,
    pub left_bound: i32,
    pub right_bound: i32,
    pub coord_tolerance: i32,
    pub cooldown_last_cycle: HashMap<String, usize>,
    pub executed_blocks: Vec<String>,
    pub min_dwell_observed: u32,
    pub actuator: &'a mut dyn ActuatorPort,
    pub base_seed: u64,
    pub sequence_dir: std::path::PathBuf,
    pub failed_guard: Option<ConditionCheck>,
    pub node_activations: BTreeMap<String, u32>,
    pub loot_sweep_due: bool,
    pub micro_step_required: bool,
    pub active_directional_keys: Vec<u16>,
}

pub fn release_directional_keys(actuator: &mut dyn ActuatorPort) -> Result<(), String> {
    let release_seq = ar_posix::ActionSequenceV1 {
        schema_version: "ar-posix.v1".to_string(),
        id: "halt_release_directional_keys".to_string(),
        name: "Halt Release Directional Keys".to_string(),
        ops: vec![
            PosixOp::KeyUp { make_code: 75 }, // Left
            PosixOp::KeyUp { make_code: 77 }, // Right
            PosixOp::KeyUp { make_code: 72 }, // Up
            PosixOp::KeyUp { make_code: 80 }, // Down
            PosixOp::WaitMs { ms: 35 },
        ],
    };
    let _ = actuator.arm_and_execute(&release_seq)?;
    Ok(())
}

impl<'a> BtEvalContext<'a> {
    fn check_condition(&self, check: ConditionCheck) -> bool {
        match check {
            ConditionCheck::IsForeground => self.event.is_foreground,
            ConditionCheck::ResolutionIntact => !self.event.resolution_changed,
            ConditionCheck::DpiIntact => !self.event.dpi_changed,
            ConditionCheck::NoModal2ticks => self.modal_streak < 2,
            ConditionCheck::NoRune3ticks => self.p1_streak < 3,
            ConditionCheck::NotStuck3cycles => self.stuck_streak < 3,
            ConditionCheck::CoordWithinTolerance => {
                let tx = self.event.target_x.unwrap_or(self.event.minimap_x);
                (self.event.minimap_x - tx).abs() <= self.coord_tolerance
            }
            ConditionCheck::MinimapRightBound => self.direction_left,
            ConditionCheck::MinimapLeftBound => !self.direction_left,
            ConditionCheck::LootSweepDue => self.loot_sweep_due,
            ConditionCheck::MicroStepRequired => self.micro_step_required,
            ConditionCheck::AlwaysTrue => true,
        }
    }

    fn execute_block(&mut self, block_file: &str) -> Result<u32, String> {
        let path = self.sequence_dir.join(block_file);
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read `{}`: {e}", path.display()))?;
        let humanized = humanize_sequence(
            &raw,
            HumanizeConfig {
                seed: self.base_seed + (self.cycle as u64),
                min_span: DEFAULT_MIN_SPAN,
                split_key_dwell: true,
            },
        )?;
        let hum_json = serde_json::to_string(&humanized).map_err(|e| e.to_string())?;
        let lint_out = lint_sequence_json(&hum_json, DEFAULT_MIN_SPAN)
            .map_err(|vs| format!("ar-lint rejected `{block_file}`: {vs:?}"))?;

        let mut block_min_dwell = u32::MAX;
        for op in &lint_out.sequence.ops {
            if let PosixOp::WaitMs { ms } = op {
                block_min_dwell = block_min_dwell.min(*ms);
            }
        }
        if block_min_dwell == u32::MAX {
            block_min_dwell = 35;
        }
        self.min_dwell_observed = self.min_dwell_observed.min(block_min_dwell);

        let _state = self.actuator.arm_and_execute(&lint_out.sequence)?;
        for op in &lint_out.sequence.ops {
            match op {
                PosixOp::KeyDown { make_code }
                    if matches!(make_code, 72 | 75 | 77 | 80)
                        && !self.active_directional_keys.contains(make_code) =>
                {
                    self.active_directional_keys.push(*make_code);
                }
                PosixOp::KeyUp { make_code } => {
                    self.active_directional_keys.retain(|c| c != make_code);
                }
                _ => {}
            }
        }
        self.executed_blocks.push(block_file.to_string());
        Ok(block_min_dwell)
    }
}

pub fn tick_bt_node(node: &BtNode, ctx: &mut BtEvalContext) -> Result<BtStatus, String> {
    let node_name = match node {
        BtNode::Condition { name, .. }
        | BtNode::ReactiveSequence { name, .. }
        | BtNode::Fallback { name, .. }
        | BtNode::Cooldown { name, .. }
        | BtNode::ActionBlock { name, .. } => name,
    };
    *ctx.node_activations.entry(node_name.clone()).or_insert(0) += 1;

    match node {
        BtNode::Condition { check, .. } => {
            if ctx.check_condition(*check) {
                Ok(BtStatus::Success)
            } else {
                if ctx.failed_guard.is_none() {
                    ctx.failed_guard = Some(*check);
                }
                Ok(BtStatus::Failure)
            }
        }
        BtNode::ReactiveSequence { children, .. } => {
            // Re-evaluate all conditions/children from index 0 every tick; any failure cancels immediately.
            for child in children {
                let status = tick_bt_node(child, ctx)?;
                if status != BtStatus::Success {
                    return Ok(status);
                }
            }
            Ok(BtStatus::Success)
        }
        BtNode::Fallback { children, .. } => {
            for child in children {
                let status = tick_bt_node(child, ctx)?;
                if status != BtStatus::Failure {
                    return Ok(status);
                }
            }
            Ok(BtStatus::Failure)
        }
        BtNode::Cooldown {
            name,
            cooldown_cycles,
            child,
        } => {
            let last = ctx.cooldown_last_cycle.get(name).copied().unwrap_or(0);
            let due = ctx.event.skill_due || (ctx.cycle - last) >= (*cooldown_cycles as usize);
            if !due {
                return Ok(BtStatus::Failure);
            }
            let status = tick_bt_node(child, ctx)?;
            if status == BtStatus::Success && ctx.event.quickslot_changed {
                ctx.cooldown_last_cycle.insert(name.clone(), ctx.cycle);
            }
            Ok(status)
        }
        BtNode::ActionBlock { block_file, .. } => {
            ctx.execute_block(block_file)?;
            Ok(BtStatus::Success)
        }
    }
}

pub fn run_bt_session(
    platform_root: &Path,
    profile_path: &Path,
    tree_path: &Path,
    hwnd_raw: Option<&str>,
    events: &[SensorEvent],
    max_cycles: usize,
    base_seed: u64,
    dry_run: bool,
) -> Result<BtRunReport, String> {
    let (hwnd_u64, hwnd_str) = match hwnd_raw {
        Some(raw) if !raw.trim().is_empty() => {
            let trimmed = raw.trim();
            let parsed = parse_hwnd_u64(trimmed)?;
            (parsed, trimmed.to_string())
        }
        _ if !dry_run => {
            return Err("Fail-Closed (Einval): --hwnd is required when --dry-run is not set".to_string());
        }
        _ => (0x1000, String::new()),
    };

    let mut capture: Box<dyn ScreenCapturePort> = if events.is_empty() {
        Box::new(ArProbeCaptureAdapter::default())
    } else {
        Box::new(MockCapturePort::new(vec![]))
    };
    let mut actuator: Box<dyn ActuatorPort> = if dry_run {
        Box::new(DryRunActuator::default())
    } else {
        Box::new(KmdfDriverKernelActuator::new(&hwnd_str))
    };
    let mut sensor_pack: Box<dyn DomainSensorPack> = if events.is_empty() {
        let profile_raw = fs::read_to_string(profile_path)
            .map_err(|e| format!("failed to read profile `{}`: {e}", profile_path.display()))?;
        let profile: SensorProfileSimple =
            serde_json::from_str(profile_raw.trim_start_matches('\u{FEFF}'))
                .map_err(|e| format!("invalid profile JSON: {e}"))?;
        let is_maple_hunter = profile.target.as_deref() == Some("maple-hunter")
            || profile.profile_id.starts_with("maple-hunter");
        if is_maple_hunter {
            Box::new(maple_hunter::MapleHunterSensorPack::new(
                maple_hunter::MapleHunterConfig::default(),
            ))
        } else {
            Box::new(crate::ports::ProfileRoiSensorPack)
        }
    } else {
        Box::new(EventStreamSensorPack::new(events.to_vec()))
    };

    run_bt_session_with_ports(
        platform_root,
        profile_path,
        tree_path,
        hwnd_u64,
        capture.as_mut(),
        actuator.as_mut(),
        sensor_pack.as_mut(),
        max_cycles,
        base_seed,
        dry_run,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn run_bt_session_with_ports(
    platform_root: &Path,
    profile_path: &Path,
    tree_path: &Path,
    hwnd: u64,
    capture: &mut dyn ScreenCapturePort,
    actuator: &mut dyn ActuatorPort,
    sensor_pack: &mut dyn DomainSensorPack,
    max_cycles: usize,
    base_seed: u64,
    dry_run: bool,
) -> Result<BtRunReport, String> {
    let profile_raw = fs::read_to_string(profile_path)
        .map_err(|e| format!("failed to read profile `{}`: {e}", profile_path.display()))?;
    let profile: SensorProfileSimple =
        serde_json::from_str(profile_raw.trim_start_matches('\u{FEFF}'))
            .map_err(|e| format!("invalid profile JSON: {e}"))?;
    if profile.schema_version != "ar-sensor-profile.v1" {
        return Err(format!("invalid profile schema_version `{}`", profile.schema_version));
    }
    if profile.profile_id.trim().is_empty()
        || profile.dpi_policy != "PerMonitorV2"
        || profile.capture_mode != "bitblt_with_printwindow_fallback"
        || profile.rois.is_empty()
        || !profile.target_window.is_object()
        || !profile.thresholds.is_object()
    {
        return Err("profile failed ar-sensor-profile.v1 contract invariants".to_string());
    }

    let tree_raw = fs::read_to_string(tree_path)
        .map_err(|e| format!("failed to read tree `{}`: {e}", tree_path.display()))?;
    let tree: RecipeBtV1 = serde_json::from_str(&tree_raw)
        .map_err(|e| format!("invalid BT JSON: {e}"))?;
    if tree.schema_version != "ar-recipe-bt.v1" {
        return Err(format!("invalid tree schema_version `{}`", tree.schema_version));
    }

    if !dry_run {
        let drv = ar_drvctl::build_status(ar_drvctl::default_probe().as_ref());
        if !drv.ready {
            return Err(format!("Fail-Closed: driver not ready ({})", drv.detail));
        }
    }

    let mut fsm = new_session_fsm();
    fsm.handle(&SessionEvent::Calibrate);
    fsm.handle(&SessionEvent::Arm);
    fsm.handle(&SessionEvent::Start);

    let mut bb = Blackboard::default();
    let mut ctx = BtEvalContext {
        cycle: 0,
        event: bb.event.clone(),
        modal_streak: 0,
        p1_streak: 0,
        stuck_streak: 0,
        p2_retries: 0,
        direction_left: false,
        left_bound: 200,
        right_bound: 800,
        coord_tolerance: 25,
        cooldown_last_cycle: HashMap::new(),
        executed_blocks: Vec::new(),
        min_dwell_observed: u32::MAX,
        actuator,
        base_seed,
        sequence_dir: platform_root.join(&tree.sequence_dir),
        failed_guard: None,
        node_activations: BTreeMap::new(),
        loot_sweep_due: false,
        micro_step_required: false,
        active_directional_keys: Vec::new(),
    };

    let loop_interval_ms = profile
        .thresholds
        .get("loop_interval_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(2000);

    let mut audit_log = Vec::new();
    let mut directions_used = Vec::new();
    let mut halted_tier: Option<String> = None;
    let mut preempted_p3 = false;
    let mut cycles_executed = 0usize;
    let mut preemptions: u32 = 0;
    let mut resource_gap_ticks: u32 = 0;
    let mut idle_patrol_ticks: u32 = 0;
    let mut max_preemption_ticks: u32 = 0;
    let mut preemption_pending_since: Option<usize> = None;

    for cycle in 1..=max_cycles {
        let frame = capture.capture_client_frame(hwnd)?;
        sensor_pack.sense(&frame, &profile, &mut bb)?;
        let ev = bb.event.clone();

        bb.elapsed_ms = bb.elapsed_ms.saturating_add(loop_interval_ms);
        bb.loot_elapsed_ms = bb.loot_elapsed_ms.saturating_add(loop_interval_ms);
        bb.non_move_streak = bb.non_move_streak.saturating_add(1);
        bb.micro_step_required = bb.non_move_streak >= 30;

        ctx.cycle = cycle;
        ctx.event = ev.clone();
        ctx.failed_guard = None;
        ctx.executed_blocks.clear();
        ctx.loot_sweep_due = bb.loot_elapsed_ms >= 95_000;
        ctx.micro_step_required = bb.micro_step_required;

        if ev.modal_detected {
            ctx.modal_streak += 1;
        } else {
            ctx.modal_streak = 0;
        }
        if ev.rune_detected || ev.threat_detected {
            ctx.p1_streak += 1;
        } else {
            ctx.p1_streak = 0;
        }
        if ev.coord_unchanged {
            ctx.stuck_streak += 1;
        } else {
            ctx.stuck_streak = 0;
            ctx.p2_retries = 0;
        }

        if ev.minimap_x >= ctx.right_bound {
            ctx.direction_left = true;
        } else if ev.minimap_x <= ctx.left_bound {
            ctx.direction_left = false;
        }

        cycles_executed = cycle;

        let interrupt_active = !ev.is_foreground
            || ev.resolution_changed
            || ev.dpi_changed
            || ev.esc_abort
            || ev.modal_detected
            || ev.rune_detected
            || ev.threat_detected
            || ev.coord_unchanged;
        if interrupt_active {
            if preemption_pending_since.is_none() {
                preemption_pending_since = Some(cycle);
            }
        } else {
            preemption_pending_since = None;
        }

        if ev.esc_abort {
            let _ = release_directional_keys(ctx.actuator);
            fsm.handle(&SessionEvent::EscAbort);
            halted_tier = Some("P0".to_string());
            preemptions += 1;
            let lat = preemption_pending_since.map_or(1, |s| (cycle - s + 1) as u32);
            max_preemption_ticks = max_preemption_ticks.max(lat);
            audit_log.push(BtAuditEntry {
                cycle,
                hsm_state: "AbortedS9".to_string(),
                action: "halt_s9_esc_abort".to_string(),
                block: None,
                min_dwell_ms: None,
                detail: "esc_abort".to_string(),
            });
            break;
        }

        // Check P2 retry exhaustion before ticking unstuck block a 3rd time
        if ctx.stuck_streak >= 3 && ctx.p2_retries >= 2 {
            let _ = release_directional_keys(ctx.actuator);
            fsm.handle(&SessionEvent::StuckExhausted);
            halted_tier = Some("P2".to_string());
            preemptions += 1;
            let lat = preemption_pending_since.map_or(1, |s| (cycle - s + 1) as u32);
            max_preemption_ticks = max_preemption_ticks.max(lat);
            audit_log.push(BtAuditEntry {
                cycle,
                hsm_state: "AbortedS9".to_string(),
                action: "halt_s9_circuit_breaker".to_string(),
                block: None,
                min_dwell_ms: None,
                detail: "p2_stuck_retries_exhausted".to_string(),
            });
            break;
        }

        let status = tick_bt_node(&tree.root, &mut ctx)?;
        if status == BtStatus::Failure {
            match ctx.failed_guard {
                Some(ConditionCheck::IsForeground) => {
                    let _ = release_directional_keys(ctx.actuator);
                    fsm.handle(&SessionEvent::FocusLost);
                    halted_tier = Some("P0".to_string());
                    preemptions += 1;
                    let lat = preemption_pending_since.map_or(1, |s| (cycle - s + 1) as u32);
                    max_preemption_ticks = max_preemption_ticks.max(lat);
                    audit_log.push(BtAuditEntry {
                        cycle,
                        hsm_state: "AbortedS9".to_string(),
                        action: "halt_s9_hitl".to_string(),
                        block: None,
                        min_dwell_ms: None,
                        detail: "focus_lost".to_string(),
                    });
                    break;
                }
                Some(ConditionCheck::ResolutionIntact | ConditionCheck::DpiIntact) => {
                    let _ = release_directional_keys(ctx.actuator);
                    fsm.handle(&SessionEvent::ResolutionOrDpiChanged);
                    halted_tier = Some("P0".to_string());
                    preemptions += 1;
                    let lat = preemption_pending_since.map_or(1, |s| (cycle - s + 1) as u32);
                    max_preemption_ticks = max_preemption_ticks.max(lat);
                    audit_log.push(BtAuditEntry {
                        cycle,
                        hsm_state: "AbortedS9".to_string(),
                        action: "halt_s9_hitl".to_string(),
                        block: None,
                        min_dwell_ms: None,
                        detail: "resolution_or_dpi_changed".to_string(),
                    });
                    break;
                }
                Some(ConditionCheck::NoModal2ticks) => {
                    let _ = release_directional_keys(ctx.actuator);
                    fsm.handle(&SessionEvent::ModalConfirmed);
                    halted_tier = Some("P0".to_string());
                    preemptions += 1;
                    let lat = preemption_pending_since.map_or(1, |s| (cycle - s + 1) as u32);
                    max_preemption_ticks = max_preemption_ticks.max(lat);
                    audit_log.push(BtAuditEntry {
                        cycle,
                        hsm_state: "AbortedS9".to_string(),
                        action: "halt_s9_hitl".to_string(),
                        block: None,
                        min_dwell_ms: None,
                        detail: "central_modal_confirmed".to_string(),
                    });
                    break;
                }
                Some(ConditionCheck::NoRune3ticks) => {
                    if !ctx.active_directional_keys.is_empty() {
                        let _ = release_directional_keys(ctx.actuator);
                        ctx.active_directional_keys.clear();
                    }
                    if ev.skill_due {
                        preempted_p3 = true;
                    }
                    fsm.handle(&SessionEvent::RuneOrThreat3Ticks);
                    halted_tier = Some("P1".to_string());
                    preemptions += 1;
                    let lat = preemption_pending_since.map_or(1, |s| (cycle - s + 1) as u32);
                    max_preemption_ticks = max_preemption_ticks.max(lat);
                    audit_log.push(BtAuditEntry {
                        cycle,
                        hsm_state: "PausedHitl".to_string(),
                        action: "pause_hitl".to_string(),
                        block: None,
                        min_dwell_ms: None,
                        detail: "p1_preempts_p3_no_auto_captcha".to_string(),
                    });
                    break;
                }
                _ => {}
            }
        }

        let executed_resource_deploy = ctx.executed_blocks.iter().any(|b| {
            !b.starts_with("patrol_") && !b.starts_with("nav_move_") && b != "nav_unstuck_jump.json"
        });
        let executed_patrol = ctx
            .executed_blocks
            .iter()
            .any(|b| b.starts_with("patrol_") || b.starts_with("nav_move_"));

        if (bb.summon_a_expired || bb.summon_b_expired || ev.skill_due) && !executed_resource_deploy
        {
            resource_gap_ticks += 1;
        }
        if executed_patrol {
            idle_patrol_ticks += 1;
        }

        if let Some(block) = ctx.executed_blocks.last().cloned() {
            if block == "lara_sweep_loot.json" {
                bb.loot_elapsed_ms = 0;
            } else if block == "lara_micro_step.json" {
                bb.non_move_streak = 0;
                bb.micro_step_required = false;
            }
            if block == "nav_unstuck_jump.json" {
                ctx.p2_retries += 1;
            } else if block == "nav_move_left.json" && !directions_used.contains(&"left".to_string()) {
                directions_used.push("left".to_string());
            } else if block == "nav_move_right.json" && !directions_used.contains(&"right".to_string()) {
                directions_used.push("right".to_string());
            }
            audit_log.push(BtAuditEntry {
                cycle,
                hsm_state: "Running".to_string(),
                action: "bt_action_block".to_string(),
                block: Some(block),
                min_dwell_ms: Some(ctx.min_dwell_observed),
                detail: "ok".to_string(),
            });
        }
    }

    let min_dwell_ms = if ctx.min_dwell_observed == u32::MAX {
        0
    } else {
        ctx.min_dwell_observed
    };

    let (ok, exit_code, state_str, hitl_required) = match *fsm.state() {
        HsmState::AbortedS9 {} => (false, 22, "S9".to_string(), true),
        HsmState::PausedHitl {} => (true, 0, "HITL_PAUSE".to_string(), true),
        _ => (true, 0, "COMPLETED".to_string(), false),
    };

    Ok(BtRunReport {
        schema_version: "ar-recipe-run.v1".to_string(),
        ok,
        exit_code,
        state: state_str,
        halted_tier,
        hitl_required,
        preempted_p3,
        auto_captcha_attempted: false,
        volatile_secrets_wiped: fsm.volatile_secrets_wiped,
        hid_queue_cleared: fsm.hid_queue_cleared,
        cycles_executed,
        min_dwell_ms,
        p2_retries: ctx.p2_retries,
        directions_used,
        trajectory_summary: TrajectorySummary {
            node_activations: ctx.node_activations,
            preemptions,
            resource_gap_ticks,
            idle_patrol_ticks,
            max_preemption_ticks,
        },
        audit_log,
    })
}

#[derive(Default)]
struct InProcessSelectActuator {
    last_sequence: Option<ActionSequenceV1>,
}

impl ActuatorPort for InProcessSelectActuator {
    fn arm_and_execute(&mut self, sequence: &ActionSequenceV1) -> Result<String, String> {
        self.last_sequence = Some(sequence.clone());
        Ok("SELECTED".to_string())
    }
}

pub struct BtCycleState {
    pub cycle: usize,
    pub profile: SensorProfileSimple,
    pub tree: RecipeBtV1,
    pub sequence_dir: std::path::PathBuf,
    pub bb: Blackboard,
    pub modal_streak: u32,
    pub p1_streak: u32,
    pub stuck_streak: u32,
    pub p2_retries: u32,
    pub direction_left: bool,
    pub left_bound: i32,
    pub right_bound: i32,
    pub coord_tolerance: i32,
    pub cooldown_last_cycle: HashMap<String, usize>,
    pub loop_interval_ms: u64,
}

impl BtCycleState {
    pub fn load(
        platform_root: &Path,
        profile_path: &Path,
        tree_path: &Path,
    ) -> Result<Self, String> {
        let profile_raw = fs::read_to_string(profile_path)
            .map_err(|e| format!("failed to read profile `{}`: {e}", profile_path.display()))?;
        let profile: SensorProfileSimple =
            serde_json::from_str(profile_raw.trim_start_matches('\u{FEFF}'))
                .map_err(|e| format!("invalid profile JSON: {e}"))?;
        if profile.schema_version != "ar-sensor-profile.v1" {
            return Err(format!("invalid profile schema_version `{}`", profile.schema_version));
        }

        let tree_raw = fs::read_to_string(tree_path)
            .map_err(|e| format!("failed to read tree `{}`: {e}", tree_path.display()))?;
        let tree: RecipeBtV1 = serde_json::from_str(&tree_raw)
            .map_err(|e| format!("invalid BT JSON: {e}"))?;
        if tree.schema_version != "ar-recipe-bt.v1" {
            return Err(format!("invalid tree schema_version `{}`", tree.schema_version));
        }

        let loop_interval_ms = profile
            .thresholds
            .get("loop_interval_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(2000);

        Ok(Self {
            cycle: 0,
            profile,
            sequence_dir: platform_root.join(&tree.sequence_dir),
            tree,
            bb: Blackboard::default(),
            modal_streak: 0,
            p1_streak: 0,
            stuck_streak: 0,
            p2_retries: 0,
            direction_left: false,
            left_bound: 200,
            right_bound: 800,
            coord_tolerance: 25,
            cooldown_last_cycle: HashMap::new(),
            loop_interval_ms,
        })
    }
}

#[derive(Debug, Clone)]
pub struct BtCycleOutcome {
    pub cycle: usize,
    pub active_block: Option<String>,
    pub selected_sequence: Option<ActionSequenceV1>,
    pub halted_tier: Option<String>,
    pub abort_reason: Option<String>,
    pub player_x: i32,
    pub player_y: i32,
    pub rune_detected: bool,
    pub modal_detected: bool,
    pub summon_a_expired: bool,
    pub summon_b_expired: bool,
    pub loot_elapsed_ms: u64,
    pub fountain_due: bool,
    pub burst_due: bool,
    pub non_move_streak: u32,
    pub micro_step_required: bool,
}

/// Evaluates a single Behavior Tree tick in-process and returns the selected `ActionSequenceV1`
/// without spawning external `ar-sh.exe` subprocesses.
pub fn step_bt_cycle(
    state: &mut BtCycleState,
    hwnd: u64,
    capture: &mut dyn ScreenCapturePort,
    sensor_pack: &mut dyn DomainSensorPack,
    base_seed: u64,
) -> Result<BtCycleOutcome, String> {
    let frame = capture.capture_client_frame(hwnd)?;
    sensor_pack.sense(&frame, &state.profile, &mut state.bb)?;
    let ev = state.bb.event.clone();

    state.cycle = state.cycle.saturating_add(1);
    state.bb.elapsed_ms = state.bb.elapsed_ms.saturating_add(state.loop_interval_ms);
    state.bb.loot_elapsed_ms = state
        .bb
        .loot_elapsed_ms
        .saturating_add(state.loop_interval_ms);
    state.bb.non_move_streak = state.bb.non_move_streak.saturating_add(1);
    state.bb.micro_step_required = state.bb.non_move_streak >= 30;

    if ev.modal_detected {
        state.modal_streak += 1;
    } else {
        state.modal_streak = 0;
    }
    if ev.rune_detected || ev.threat_detected {
        state.p1_streak += 1;
    } else {
        state.p1_streak = 0;
    }
    if ev.coord_unchanged {
        state.stuck_streak += 1;
    } else {
        state.stuck_streak = 0;
        state.p2_retries = 0;
    }

    if ev.minimap_x >= state.right_bound {
        state.direction_left = true;
    } else if ev.minimap_x <= state.left_bound {
        state.direction_left = false;
    }

    let mut halted_tier = None;
    let mut abort_reason = None;
    let mut active_block = None;
    let mut selected_sequence = None;

    if ev.esc_abort {
        halted_tier = Some("P0".to_string());
        abort_reason = Some("esc_abort".to_string());
    } else if state.stuck_streak >= 3 && state.p2_retries >= 2 {
        halted_tier = Some("P2".to_string());
        abort_reason = Some("p2_stuck_retries_exhausted".to_string());
    } else {
        let mut selector = InProcessSelectActuator::default();
        let mut ctx = BtEvalContext {
            cycle: state.cycle,
            event: ev,
            modal_streak: state.modal_streak,
            p1_streak: state.p1_streak,
            stuck_streak: state.stuck_streak,
            p2_retries: state.p2_retries,
            direction_left: state.direction_left,
            left_bound: state.left_bound,
            right_bound: state.right_bound,
            coord_tolerance: state.coord_tolerance,
            cooldown_last_cycle: std::mem::take(&mut state.cooldown_last_cycle),
            executed_blocks: Vec::new(),
            min_dwell_observed: u32::MAX,
            actuator: &mut selector,
            base_seed,
            sequence_dir: state.sequence_dir.clone(),
            failed_guard: None,
            node_activations: BTreeMap::new(),
            loot_sweep_due: state.bb.loot_elapsed_ms >= 95_000,
            micro_step_required: state.bb.micro_step_required,
            active_directional_keys: Vec::new(),
        };

        let status = tick_bt_node(&state.tree.root, &mut ctx)?;
        state.cooldown_last_cycle = ctx.cooldown_last_cycle;

        if status == BtStatus::Failure {
            match ctx.failed_guard {
                Some(ConditionCheck::IsForeground) => {
                    halted_tier = Some("P0".to_string());
                    abort_reason = Some("focus_lost".to_string());
                }
                Some(ConditionCheck::ResolutionIntact | ConditionCheck::DpiIntact) => {
                    halted_tier = Some("P0".to_string());
                    abort_reason = Some("resolution_or_dpi_changed".to_string());
                }
                Some(ConditionCheck::NoModal2ticks) => {
                    halted_tier = Some("P0".to_string());
                    abort_reason = Some("central_modal_confirmed".to_string());
                }
                Some(ConditionCheck::NoRune3ticks) => {
                    halted_tier = Some("P1".to_string());
                    abort_reason = Some("rune_or_threat_3ticks".to_string());
                }
                _ => {}
            }
        }

        if let Some(block) = ctx.executed_blocks.last().cloned() {
            if block == "lara_sweep_loot.json" {
                state.bb.loot_elapsed_ms = 0;
            } else if block == "lara_micro_step.json" {
                state.bb.non_move_streak = 0;
                state.bb.micro_step_required = false;
            } else if block == "nav_unstuck_jump.json" {
                state.p2_retries += 1;
            }
            active_block = Some(block);
            selected_sequence = selector.last_sequence;
        }
    }

    Ok(BtCycleOutcome {
        cycle: state.cycle,
        active_block,
        selected_sequence,
        halted_tier,
        abort_reason,
        player_x: state.bb.player_x,
        player_y: state.bb.player_y,
        rune_detected: state.bb.event.rune_detected,
        modal_detected: state.bb.event.modal_detected,
        summon_a_expired: state.bb.summon_a_expired,
        summon_b_expired: state.bb.summon_b_expired,
        loot_elapsed_ms: state.bb.loot_elapsed_ms,
        fountain_due: state.bb.fountain_due,
        burst_due: state.bb.burst_due,
        non_move_streak: state.bb.non_move_streak,
        micro_step_required: state.bb.micro_step_required,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactive_sequence_preempts_running_child_on_guard_failure() {
        let tree = BtNode::ReactiveSequence {
            name: "root".to_string(),
            children: vec![
                BtNode::Condition {
                    name: "fg".to_string(),
                    check: ConditionCheck::IsForeground,
                },
                BtNode::Condition {
                    name: "rune".to_string(),
                    check: ConditionCheck::NoRune3ticks,
                },
                BtNode::Condition {
                    name: "ok".to_string(),
                    check: ConditionCheck::AlwaysTrue,
                },
            ],
        };

        let mut actuator = DryRunActuator::default();
        let mut ctx = BtEvalContext {
            cycle: 1,
            event: SensorEvent {
                is_foreground: true,
                resolution_changed: false,
                dpi_changed: false,
                esc_abort: false,
                modal_detected: false,
                rune_detected: true,
                threat_detected: false,
                coord_unchanged: false,
                minimap_x: 500,
                target_x: None,
                skill_due: true,
                quickslot_changed: true,
                summon_a_expired: false,
                summon_b_expired: false,
            },
            modal_streak: 0,
            p1_streak: 3,
            stuck_streak: 0,
            p2_retries: 0,
            direction_left: false,
            left_bound: 200,
            right_bound: 800,
            coord_tolerance: 25,
            cooldown_last_cycle: HashMap::new(),
            executed_blocks: Vec::new(),
            min_dwell_observed: u32::MAX,
            actuator: &mut actuator,
            base_seed: 1,
            sequence_dir: std::path::PathBuf::from("."),
            failed_guard: None,
            node_activations: BTreeMap::new(),
            loot_sweep_due: false,
            micro_step_required: false,
            active_directional_keys: Vec::new(),
        };

        let res = tick_bt_node(&tree, &mut ctx).unwrap();
        assert_eq!(res, BtStatus::Failure);
        assert_eq!(ctx.failed_guard, Some(ConditionCheck::NoRune3ticks));
    }

    #[test]
    fn port_traits_decouple_bt_loop_with_mock_capture_and_custom_sensor_pack() {
        use crate::ports::CapturedFrame;

        struct CustomRuneSensorPack {
            ticks: usize,
        }

        impl DomainSensorPack for CustomRuneSensorPack {
            fn sense(
                &mut self,
                frame: &CapturedFrame,
                _profile: &SensorProfileSimple,
                bb: &mut Blackboard,
            ) -> Result<(), String> {
                self.ticks += 1;
                bb.event.is_foreground = frame.is_foreground;
                bb.event.rune_detected = self.ticks >= 2;
                bb.event.skill_due = self.ticks == 4;
                Ok(())
            }
        }

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let profile = root.join("contracts/profiles/local-test-loop.profile.json");
        let tree = root.join("contracts/profiles/local-test-loop.bt.json");

        let mut capture = MockCapturePort::new(vec![CapturedFrame {
            width: 400,
            height: 300,
            is_foreground: true,
            bgra: vec![0x10u8; 400 * 300 * 4],
        }]);
        let mut actuator = DryRunActuator::default();
        let mut sensor_pack = CustomRuneSensorPack { ticks: 0 };

        let report = run_bt_session_with_ports(
            root,
            &profile,
            &tree,
            0x1234,
            &mut capture,
            &mut actuator,
            &mut sensor_pack,
            5,
            900,
            true,
        )
        .unwrap();

        assert_eq!(report.state, "HITL_PAUSE");
        assert_eq!(report.halted_tier.as_deref(), Some("P1"));
        assert!(report.preempted_p3);
        assert_eq!(report.cycles_executed, 4);
        assert_eq!(actuator.kernel.recorded_sequences().len(), 3);
        assert_eq!(report.trajectory_summary.preemptions, 1);
        assert_eq!(report.trajectory_summary.max_preemption_ticks, 3);
    }

    #[test]
    fn trajectory_summary_measures_resource_gap_and_improves_after_cooldown_tuning() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let profile = root.join("targets/maple-hunter/profiles/maple-hunter.profile.json");
        let base_tree_path = root.join("targets/maple-hunter/trees/maple-hunter.bt.json");

        // 6-tick scenario where summon_a is expired on ticks 2..6
        let events: Vec<SensorEvent> = (1..=6)
            .map(|cycle| SensorEvent {
                is_foreground: true,
                resolution_changed: false,
                dpi_changed: false,
                esc_abort: false,
                modal_detected: false,
                rune_detected: false,
                threat_detected: false,
                coord_unchanged: false,
                minimap_x: 500,
                target_x: None,
                skill_due: false,
                quickslot_changed: true,
                summon_a_expired: cycle >= 2,
                summon_b_expired: false,
            })
            .collect();

        // Un-tuned tree (cooldown_cycles = 30) leaves summon_a_expired unaddressed
        let raw_tree = fs::read_to_string(&base_tree_path).unwrap();
        let untuned_tree = raw_tree.replace("\"cooldown_cycles\": 2", "\"cooldown_cycles\": 30");
        let tmp_untuned = std::env::temp_dir().join("ar-run-untuned-maple-hunter.bt.json");
        fs::write(&tmp_untuned, &untuned_tree).unwrap();
        let baseline = run_bt_session(root, &profile, &tmp_untuned, None, &events, 6, 4000, true).unwrap();
        let _ = fs::remove_file(&tmp_untuned);
        assert!(
            baseline.trajectory_summary.resource_gap_ticks > 0,
            "expected resource_gap_ticks > 0 when summon_a_expired is neglected"
        );
        assert_eq!(baseline.trajectory_summary.resource_gap_ticks, 5);
        assert_eq!(baseline.trajectory_summary.idle_patrol_ticks, 6);

        // Tuned tree (cooldown_cycles = 1) deploys summon_a immediately when expired
        let tuned_tree = untuned_tree.replace("\"cooldown_cycles\": 30", "\"cooldown_cycles\": 1");
        let tmp_tree = std::env::temp_dir().join("ar-run-tuned-maple-hunter.bt.json");
        fs::write(&tmp_tree, tuned_tree).unwrap();

        let tuned = run_bt_session(root, &profile, &tmp_tree, None, &events, 6, 4000, true).unwrap();
        let _ = fs::remove_file(&tmp_tree);

        assert!(
            tuned.trajectory_summary.resource_gap_ticks
                < baseline.trajectory_summary.resource_gap_ticks,
            "expected tuned cooldown to reduce resource_gap_ticks ({} vs {})",
            tuned.trajectory_summary.resource_gap_ticks,
            baseline.trajectory_summary.resource_gap_ticks
        );
        assert_eq!(tuned.trajectory_summary.resource_gap_ticks, 0);
        assert!(tuned
            .trajectory_summary
            .node_activations
            .get("deploy_summon_a")
            .copied()
            .unwrap_or(0)
            > 0);
    }

    #[test]
    fn halt_releases_active_directional_keys_in_single_tick() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let profile = root.join("contracts/profiles/local-test-loop.profile.json");
        let tree = root.join("contracts/profiles/local-test-loop.bt.json");

        let events = vec![
            SensorEvent {
                is_foreground: true,
                resolution_changed: false,
                dpi_changed: false,
                esc_abort: false,
                modal_detected: false,
                rune_detected: false,
                threat_detected: false,
                coord_unchanged: false,
                minimap_x: 500,
                target_x: None,
                skill_due: false,
                quickslot_changed: true,
                summon_a_expired: false,
                summon_b_expired: false,
            },
            SensorEvent {
                is_foreground: false, // P0 guard failure triggers halt() in this single tick
                resolution_changed: false,
                dpi_changed: false,
                esc_abort: false,
                modal_detected: false,
                rune_detected: false,
                threat_detected: false,
                coord_unchanged: false,
                minimap_x: 500,
                target_x: None,
                skill_due: false,
                quickslot_changed: true,
                summon_a_expired: false,
                summon_b_expired: false,
            },
        ];

        let mut capture = MockCapturePort::new(vec![]);
        let mut actuator = DryRunActuator::default();
        let mut sensor_pack = EventStreamSensorPack::new(events);

        let report = run_bt_session_with_ports(
            root,
            &profile,
            &tree,
            0x1234,
            &mut capture,
            &mut actuator,
            &mut sensor_pack,
            5,
            4000,
            true,
        )
        .unwrap();

        assert_eq!(report.state, "S9");
        assert_eq!(report.cycles_executed, 2);
        let recorded = actuator.kernel.recorded_sequences();
        let last_seq = recorded.last().expect("expected halt key release sequence");
        assert_eq!(last_seq.sequence.id, "halt_release_directional_keys");
        for code in [75u16, 77, 72, 80] {
            assert!(
                last_seq
                    .sequence
                    .ops
                    .contains(&PosixOp::KeyUp { make_code: code }),
                "missing KeyUp({code}) on halt"
            );
        }
    }

    #[test]
    fn parse_hwnd_u64_and_run_bt_session_require_hwnd_when_live() {
        assert_eq!(parse_hwnd_u64("0x60A06").unwrap(), 0x60A06);
        assert_eq!(parse_hwnd_u64("395782").unwrap(), 395782);
        assert!(parse_hwnd_u64("0x0").is_err());
        assert!(parse_hwnd_u64("").is_err());
        assert!(parse_hwnd_u64("not_hex").is_err());

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let profile = root.join("targets/maple-hunter/profiles/maple-hunter.live.profile.json");
        let tree = root.join("targets/maple-hunter/trees/maple-hunter.live.bt.json");
        let err = run_bt_session(root, &profile, &tree, None, &[], 1, 4000, false).unwrap_err();
        assert!(err.contains("--hwnd"));
    }
}
