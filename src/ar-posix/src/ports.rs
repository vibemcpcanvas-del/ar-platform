use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaraBuildMode {
    #[default]
    ShuttleRiver,
    PortalCycle,
    AnchorFarm,
    SweepLoot,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SensorEvent {
    #[serde(default = "default_true")]
    pub is_foreground: bool,
    #[serde(default)]
    pub resolution_changed: bool,
    #[serde(default)]
    pub dpi_changed: bool,
    #[serde(default)]
    pub esc_abort: bool,
    #[serde(default)]
    pub modal_detected: bool,
    #[serde(default)]
    pub rune_detected: bool,
    #[serde(default)]
    pub threat_detected: bool,
    #[serde(default)]
    pub coord_unchanged: bool,
    #[serde(default = "default_mid")]
    pub minimap_x: i32,
    #[serde(default)]
    pub target_x: Option<i32>,
    #[serde(default)]
    pub skill_due: bool,
    #[serde(default = "default_true")]
    pub quickslot_changed: bool,
    #[serde(default)]
    pub summon_a_expired: bool,
    #[serde(default)]
    pub summon_b_expired: bool,
}

fn default_true() -> bool {
    true
}

fn default_mid() -> i32 {
    500
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SensorProfileSimple {
    pub schema_version: String,
    pub profile_id: String,
    #[serde(default)]
    pub build_mode: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    pub target_window: serde_json::Value,
    pub dpi_policy: String,
    pub capture_mode: String,
    pub rois: Vec<serde_json::Value>,
    pub thresholds: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub is_foreground: bool,
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Blackboard {
    pub event: SensorEvent,
    pub last_region_sha256: Option<String>,
    pub custom_flags: HashMap<String, bool>,
    pub at_left_edge: bool,
    pub at_right_edge: bool,
    pub summon_a_expired: bool,
    pub summon_b_expired: bool,
    pub rune_ready: bool,
    pub modal_ticks: u32,
    pub build_mode: LaraBuildMode,
    pub elapsed_ms: u64,
    pub loot_elapsed_ms: u64,
    pub non_move_streak: u32,
    pub micro_step_required: bool,
    pub river_mount_cooldown_until_ms: u64,
    pub wind_river_guard_until_ms: u64,
    pub portal_jump_detected: bool,
    pub player_x: i32,
    pub player_y: i32,
    pub erupt_due: bool,
    pub swell_due: bool,
    pub fountain_due: bool,
    pub burst_due: bool,
}

impl Default for Blackboard {
    fn default() -> Self {
        Self {
            event: SensorEvent {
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
            last_region_sha256: None,
            custom_flags: HashMap::new(),
            at_left_edge: false,
            at_right_edge: false,
            summon_a_expired: false,
            summon_b_expired: false,
            rune_ready: false,
            modal_ticks: 0,
            build_mode: LaraBuildMode::ShuttleRiver,
            elapsed_ms: 0,
            loot_elapsed_ms: 0,
            non_move_streak: 0,
            micro_step_required: false,
            river_mount_cooldown_until_ms: 0,
            wind_river_guard_until_ms: 0,
            portal_jump_detected: false,
            player_x: 500,
            player_y: 500,
            erupt_due: false,
            swell_due: false,
            fountain_due: false,
            burst_due: false,
        }
    }
}

/// Port 3: Domain sensor pack interpreting captured frames into Blackboard state.
pub trait DomainSensorPack {
    fn sense(
        &mut self,
        frame: &CapturedFrame,
        profile: &SensorProfileSimple,
        bb: &mut Blackboard,
    ) -> Result<(), String>;
}
