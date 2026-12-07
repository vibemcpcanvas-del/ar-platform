//! `adaptive-runner-v4` — Deterministic Kernel-Injected Automation Architecture (`[MOD-01]`–`[MOD-04]`).
//!
//! Zero-Bloat / Zero-Ghost Policy (`[FACT-03]`): every module, struct field, and IPC
//! command maps directly to States `S0`–`S9`.

pub mod ar_posix_adapter;
pub mod authority_guard;
pub mod bt_runtime;
pub mod hid_ioctl;
pub mod keyring_store;
pub mod motor_executor;
pub mod motor_rt;
pub mod sequence_store;
pub mod state_machine;
pub mod window_picker;

#[cfg(feature = "tauri-app")]
pub mod app {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use serde::Serialize;
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Emitter, Manager, State as TauriState, WindowEvent};

    use crate::ar_posix_adapter::convert_sequence;
    use crate::authority_guard::{AuthorityGuard, Win32ForegroundProbe};
    use crate::bt_runtime::{
        format_fsm_badge, BtConfig, BtRuntimeState, TelemetryFrame,
    };
    use crate::hid_ioctl::{ArHidDriver, DriverError, HidDriverTransport, KernelTrigger};
    use crate::keyring_store::{
        missing_secret_aliases, os_secret_vault, sequence_secret_aliases, SecretVault,
    };
    use crate::motor_executor::{
        execute_sequence, LiveImeProbe, Win32ClientAreaProbe, Win32ScreenProbe,
    };
    use crate::sequence_store::{map_intent_to_sequence, SequenceStore, SequenceSummary};
    use crate::state_machine::{
        AbortReason, ActionSequence, Event, FsmEffect, LockedTarget, State, StateMachine,
    };
    use crate::window_picker::{list_visible_windows, WindowCandidate};

    const FSM_UPDATE_EVENT: &str = "fsm-update";

    pub struct RuntimeState {
        pub fsm: Mutex<StateMachine>,
        pub guard: Mutex<AuthorityGuard>,
        pub abort_flag: Arc<AtomicBool>,
        pub driver: Mutex<Option<Arc<ArHidDriver>>>,
        pub vault: Arc<dyn SecretVault>,
        pub seq_store: SequenceStore,
        pub trigger_running: Arc<AtomicBool>,
        pub listener_started: AtomicBool,
    }

    #[derive(Serialize, Clone)]
    pub struct UiSnapshot {
        pub state: State,
        pub is_armed: bool,
        pub kernel_ready: bool,
        pub sequence_id: Option<String>,
        pub sequence_name: Option<String>,
        pub masked_steps: Vec<String>,
        pub missing_secret_aliases: Vec<String>,
        pub saved_sequences: Vec<SequenceSummary>,
        pub locked_target: Option<LockedTarget>,
        pub last_error: Option<AbortReason>,
    }

    fn snapshot(rt: &RuntimeState) -> UiSnapshot {
        let (
            state,
            is_armed,
            sequence_id,
            sequence_name,
            masked_steps,
            missing_secret_aliases_vec,
            locked_target,
            last_error,
        ) = {
            let fsm = rt.fsm.lock().expect("fsm lock poisoned");
            let seq_opt = fsm.sequence();
            let missing = seq_opt
                .and_then(|seq| missing_secret_aliases(&*rt.vault, seq).ok())
                .unwrap_or_default();
            (
                fsm.state(),
                fsm.is_armed(),
                seq_opt.map(|s| s.id.clone()),
                seq_opt.map(|s| s.name.clone()),
                seq_opt
                    .map(ActionSequence::masked_preview)
                    .unwrap_or_default(),
                missing,
                fsm.locked_target().cloned(),
                fsm.last_error(),
            )
        };
        let kernel_ready = rt.driver.lock().expect("driver lock poisoned").is_some();
        let saved_sequences = rt.seq_store.list().unwrap_or_default();

        UiSnapshot {
            state,
            is_armed,
            kernel_ready,
            sequence_id,
            sequence_name,
            masked_steps,
            missing_secret_aliases: missing_secret_aliases_vec,
            saved_sequences,
            locked_target,
            last_error,
        }
    }

    fn set_kernel_armed(rt: &RuntimeState, armed: bool) {
        if let Some(driver) = rt.driver.lock().expect("driver lock poisoned").as_ref() {
            let _ = driver.set_armed(armed);
        }
    }

    fn sync_effect(rt: &RuntimeState, effect: FsmEffect) {
        match effect {
            FsmEffect::SetKernelArmed(armed) => set_kernel_armed(rt, armed),
            FsmEffect::ShowAbortToast(_) => set_kernel_armed(rt, false),
            FsmEffect::None | FsmEffect::IgnoreCapsLockLowBeep | FsmEffect::PulseTrayReady => {}
        }
    }

    fn emit_snapshot(app: &AppHandle, rt: &RuntimeState) {
        let _ = app.emit(FSM_UPDATE_EVENT, snapshot(rt));
    }

    fn show_main_window(app: &AppHandle) {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }

    fn ensure_trigger_listener(app: AppHandle) {
        let rt = app.state::<RuntimeState>();
        let Some(driver) = rt.driver.lock().expect("driver lock poisoned").clone() else {
            return;
        };
        if rt
            .listener_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        rt.trigger_running.store(true, Ordering::Release);

        std::thread::Builder::new()
            .name("ar-trigger-listener".to_string())
            .spawn(move || {
                let running = {
                    let rt = app.state::<RuntimeState>();
                    Arc::clone(&rt.trigger_running)
                };

                while running.load(Ordering::Acquire) {
                    match driver.wait_trigger() {
                        Ok(KernelTrigger::EscAbort) => {
                            let rt = app.state::<RuntimeState>();
                            rt.abort_flag.store(true, Ordering::SeqCst);
                            let _ = driver.set_armed(false);

                            let transitioned = {
                                let mut fsm = rt.fsm.lock().expect("fsm lock poisoned");
                                if fsm.state() == State::S8RealtimeMotorLoop {
                                    fsm.apply(Event::EvEmergencyAbort {
                                        reason: AbortReason::PhysicalEscAbort,
                                    })
                                    .ok()
                                } else {
                                    None
                                }
                            };
                            if let Some(eff) = transitioned {
                                sync_effect(&rt, eff);
                            }
                            show_main_window(&app);
                            emit_snapshot(&app, &rt);
                        }
                        Ok(KernelTrigger::CapsLockDown) => {
                            handle_capslock_trigger(&app, &driver);
                        }
                        Err(DriverError::Canceled) => break,
                        Err(_) => {
                            if !running.load(Ordering::Acquire) {
                                break;
                            }
                            let rt = app.state::<RuntimeState>();
                            let was_running_s8 = {
                                let fsm = rt.fsm.lock().expect("fsm lock poisoned");
                                fsm.state() == State::S8RealtimeMotorLoop
                            };
                            if was_running_s8 {
                                rt.abort_flag.store(true, Ordering::SeqCst);
                                let _ = driver.set_armed(false);
                                if let Ok(eff) = rt.fsm.lock().expect("fsm lock poisoned").apply(
                                    Event::EvEmergencyAbort {
                                        reason: AbortReason::IoctlFailure,
                                    },
                                ) {
                                    sync_effect(&rt, eff);
                                    show_main_window(&app);
                                    emit_snapshot(&app, &rt);
                                }
                            }
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })
            .ok();
    }

    fn handle_capslock_trigger(app: &AppHandle, driver: &Arc<ArHidDriver>) {
        let rt = app.state::<RuntimeState>();

        // Refuse reentry if S8 is already executing or not armed in S7.
        let maybe_seq = {
            let fsm = rt.fsm.lock().expect("fsm lock poisoned");
            if fsm.state() != State::S7ArmedTray {
                return;
            }
            fsm.sequence().cloned()
        };
        let Some(seq) = maybe_seq else {
            return;
        };

        // Reset any stale ESC latch from prior runs before verifying target foreground focus.
        let worker_guard = {
            let guard = rt.guard.lock().expect("guard lock poisoned");
            guard.reset_abort();
            let fg_probe = Win32ForegroundProbe;
            if guard.verify_active(&fg_probe).is_err() {
                drop(guard);
                let mut fsm = rt.fsm.lock().expect("fsm lock poisoned");
                if let Ok(eff) = fsm.apply(Event::EvCapsLockDown {
                    foreground_matches_target: false,
                    decrypted_secret: None,
                }) {
                    sync_effect(&rt, eff);
                }
                return;
            }
            guard.clone()
        };

        // Validate all referenced secrets and load primary secret strictly at S7 -> S8 inside Zeroizing<String>.
        let primary_secret = match sequence_secret_aliases(&seq) {
            Ok(aliases) if !aliases.is_empty() => {
                let mut resolved_primary = None;
                let mut secret_missing = false;
                for (idx, alias) in aliases.iter().enumerate() {
                    match rt.vault.read_secret(alias) {
                        Ok(sec) => {
                            if idx == 0 {
                                resolved_primary = Some(sec);
                            }
                        }
                        Err(_) => {
                            secret_missing = true;
                            break;
                        }
                    }
                }
                if secret_missing {
                    let mut fsm = rt.fsm.lock().expect("fsm lock poisoned");
                    if fsm
                        .apply(Event::EvCapsLockDown {
                            foreground_matches_target: true,
                            decrypted_secret: None,
                        })
                        .is_ok()
                    {
                        let _ = fsm.apply(Event::EvEmergencyAbort {
                            reason: AbortReason::IoctlFailure,
                        });
                    }
                    let _ = driver.set_armed(false);
                    drop(fsm);
                    show_main_window(app);
                    emit_snapshot(app, &rt);
                    return;
                }
                resolved_primary
            }
            Ok(_) => None,
            Err(_) => return,
        };

        let entered = {
            let mut fsm = rt.fsm.lock().expect("fsm lock poisoned");
            fsm.apply(Event::EvCapsLockDown {
                foreground_matches_target: true,
                decrypted_secret: primary_secret,
            })
        };
        let Ok(eff) = entered else {
            return;
        };
        sync_effect(&rt, eff);
        emit_snapshot(app, &rt);

        let worker_app = app.clone();
        let worker_driver = Arc::clone(driver);
        let worker_vault = Arc::clone(&rt.vault);

        std::thread::Builder::new()
            .name("ar-motor-s8".to_string())
            .spawn(move || {
                let seed_bits = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1337);

                let result = execute_sequence(
                    &seq,
                    seed_bits,
                    &*worker_driver,
                    &worker_guard,
                    &Win32ForegroundProbe,
                    &Win32ScreenProbe,
                    &Win32ClientAreaProbe,
                    &LiveImeProbe,
                    &*worker_vault,
                );

                let rt = worker_app.state::<RuntimeState>();
                let maybe_eff = {
                    let mut fsm = rt.fsm.lock().expect("fsm lock poisoned");
                    if fsm.state() != State::S8RealtimeMotorLoop {
                        None
                    } else {
                        match result {
                            Ok(()) => fsm.apply(Event::EvSequenceDone).ok(),
                            Err(reason) => fsm.apply(Event::EvEmergencyAbort { reason }).ok(),
                        }
                    }
                };

                if let Some(eff) = maybe_eff {
                    let is_abort = matches!(eff, FsmEffect::ShowAbortToast(_));
                    sync_effect(&rt, eff);
                    if is_abort {
                        show_main_window(&worker_app);
                    }
                    emit_snapshot(&worker_app, &rt);
                }
            })
            .ok();
    }

    #[tauri::command]
    pub fn get_snapshot(rt: TauriState<'_, RuntimeState>) -> UiSnapshot {
        snapshot(&rt)
    }

    #[tauri::command]
    pub fn list_windows() -> Vec<WindowCandidate> {
        list_visible_windows()
    }

    #[tauri::command]
    pub fn request_ai_map(rt: TauriState<'_, RuntimeState>) -> Result<UiSnapshot, String> {
        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvRequestAiMap)
            .map_err(|e| e.to_string())?;
        sync_effect(&rt, eff);
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn map_intent_draft(
        rt: TauriState<'_, RuntimeState>,
        raw_intent: String,
    ) -> Result<UiSnapshot, String> {
        {
            let eff = rt
                .fsm
                .lock()
                .unwrap()
                .apply(Event::EvRequestAiMap)
                .map_err(|e| e.to_string())?;
            sync_effect(&rt, eff);
        }

        match map_intent_to_sequence(&raw_intent) {
            Ok(draft) => {
                let res = rt
                    .fsm
                    .lock()
                    .unwrap()
                    .apply(Event::EvAiMapSuccess { draft });
                match res {
                    Ok(eff) => {
                        sync_effect(&rt, eff);
                        Ok(snapshot(&rt))
                    }
                    Err(err) => {
                        let _ = rt.fsm.lock().unwrap().apply(Event::EvAiMapFailed);
                        Err(err.to_string())
                    }
                }
            }
            Err(err) => {
                let _ = rt.fsm.lock().unwrap().apply(Event::EvAiMapFailed);
                Err(err.to_string())
            }
        }
    }

    #[tauri::command]
    pub fn submit_ai_draft(
        rt: TauriState<'_, RuntimeState>,
        draft: ActionSequence,
    ) -> Result<UiSnapshot, String> {
        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvAiMapSuccess { draft })
            .map_err(|e| e.to_string())?;
        sync_effect(&rt, eff);
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn reject_draft(rt: TauriState<'_, RuntimeState>) -> Result<UiSnapshot, String> {
        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvRejectDraft)
            .map_err(|e| e.to_string())?;
        sync_effect(&rt, eff);
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn approve_sequence(rt: TauriState<'_, RuntimeState>) -> Result<UiSnapshot, String> {
        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvApproveSequence)
            .map_err(|e| e.to_string())?;
        sync_effect(&rt, eff);
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn load_saved_sequence(
        rt: TauriState<'_, RuntimeState>,
        id: String,
    ) -> Result<UiSnapshot, String> {
        let sequence = rt.seq_store.load(&id).map_err(|e| e.to_string())?;
        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvLoadSavedSequence { sequence })
            .map_err(|e| e.to_string())?;
        sync_effect(&rt, eff);
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn delete_saved_sequence(
        rt: TauriState<'_, RuntimeState>,
        id: String,
    ) -> Result<UiSnapshot, String> {
        rt.seq_store.delete(&id).map_err(|e| e.to_string())?;
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn store_keyring_secret(
        rt: TauriState<'_, RuntimeState>,
        alias: String,
        secret: String,
    ) -> Result<UiSnapshot, String> {
        rt.vault
            .write_secret(&alias, &secret)
            .map_err(|e| e.to_string())?;
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn delete_keyring_secret(
        rt: TauriState<'_, RuntimeState>,
        alias: String,
    ) -> Result<UiSnapshot, String> {
        rt.vault.delete_secret(&alias).map_err(|e| e.to_string())?;
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn save_sequence(
        rt: TauriState<'_, RuntimeState>,
        all_secrets_exist_in_keyring: Option<bool>,
    ) -> Result<UiSnapshot, String> {
        let seq = {
            let fsm = rt.fsm.lock().unwrap();
            fsm.sequence()
                .cloned()
                .ok_or_else(|| "no active sequence to save".to_string())?
        };
        let missing = missing_secret_aliases(&*rt.vault, &seq).map_err(|e| e.to_string())?;
        let verified_keyring = missing.is_empty() && all_secrets_exist_in_keyring.unwrap_or(true);

        if verified_keyring {
            rt.seq_store.save(&seq).map_err(|e| e.to_string())?;
        }

        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvSaveSequence {
                all_secrets_exist_in_keyring: verified_keyring,
            })
            .map_err(|e| {
                if !missing.is_empty() {
                    format!(
                        "{e}: missing secret(s) in Windows Credential Manager [{}]",
                        missing.join(", ")
                    )
                } else {
                    e.to_string()
                }
            })?;
        sync_effect(&rt, eff);
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn confirm_target_checkbox(
        rt: TauriState<'_, RuntimeState>,
        target_hwnd: u64,
        exe_path: String,
    ) -> Result<UiSnapshot, String> {
        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvConfirmTargetCheckbox {
                target_hwnd,
                exe_path: exe_path.clone(),
            })
            .map_err(|e| e.to_string())?;
        rt.guard.lock().unwrap().bind_target(LockedTarget {
            hwnd: target_hwnd,
            exe_path,
        });
        sync_effect(&rt, eff);
        Ok(snapshot(&rt))
    }

    #[tauri::command]
    pub fn unlock_reset(
        app: AppHandle,
        rt: TauriState<'_, RuntimeState>,
    ) -> Result<UiSnapshot, String> {
        let driver_handle_valid = {
            let mut drv = rt.driver.lock().expect("driver lock poisoned");
            if drv.is_none() {
                if let Ok(opened) = ArHidDriver::open() {
                    *drv = Some(Arc::new(opened));
                }
            }
            drv.is_some()
        };

        let eff = rt
            .fsm
            .lock()
            .unwrap()
            .apply(Event::EvUnlockReset {
                driver_handle_valid,
            })
            .map_err(|e| e.to_string())?;
        {
            let mut guard = rt.guard.lock().unwrap();
            guard.clear_target();
            guard.reset_abort();
        }
        sync_effect(&rt, eff);
        if driver_handle_valid {
            ensure_trigger_listener(app);
        }
        Ok(snapshot(&rt))
    }

    fn resolve_recipes_dir() -> std::path::PathBuf {
        std::env::var_os("AR_PLATFORM_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"D:\ar-platform"))
            .join("recipes")
    }

    #[tauri::command]
    fn list_recipes() -> Result<Vec<String>, String> {
        let dir = resolve_recipes_dir();
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        let entries = std::fs::read_dir(&dir)
            .map_err(|e| format!("failed to read recipes dir `{}`: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("ps1") {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    names.push(name.to_string());
                }
            }
        }
        names.sort();
        Ok(names)
    }

    #[tauri::command]
    fn run_recipe(name: String, args: Option<Vec<String>>) -> Result<String, String> {
        if name.is_empty()
            || name.contains("..")
            || name.contains('/')
            || name.contains('\\')
            || !name.ends_with(".ps1")
        {
            return Err(format!("invalid recipe filename `{name}`"));
        }
        let path = resolve_recipes_dir().join(&name);
        if !path.is_file() {
            return Err(format!("recipe not found: `{}`", path.display()));
        }
        let mut cmd = std::process::Command::new("powershell");
        cmd.arg("-NoProfile")
            .arg("-ExecutionPolicy")
            .arg("Bypass")
            .arg("-File")
            .arg(&path);
        if let Some(extra) = args {
            cmd.args(extra);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("failed to execute recipe `{name}`: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "recipe `{name}` failed (exit={:?}): {stderr}",
                output.status.code()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    #[tauri::command]
    async fn get_bt_config(bt_rt: TauriState<'_, BtRuntimeState>) -> Result<BtConfig, String> {
        let cfg = bt_rt.config.lock().map_err(|e| e.to_string())?.clone();
        Ok(cfg)
    }

    #[tauri::command]
    async fn set_bt_config(
        bt_rt: TauriState<'_, BtRuntimeState>,
        config: BtConfig,
    ) -> Result<BtConfig, String> {
        let mut guard = bt_rt.config.lock().map_err(|e| e.to_string())?;
        *guard = config.clone();
        Ok(config)
    }

    #[tauri::command]
    async fn subscribe_telemetry(
        bt_rt: TauriState<'_, BtRuntimeState>,
        rt: TauriState<'_, RuntimeState>,
        channel: tauri::ipc::Channel<TelemetryFrame>,
    ) -> Result<(), String> {
        let initial = {
            let fsm = rt.fsm.lock().map_err(|e| e.to_string())?;
            let paused = bt_rt.controller.is_paused();
            TelemetryFrame {
                cycle: 0,
                fsm_state: format_fsm_badge(fsm.state(), paused).to_string(),
                capslock_on: bt_rt.controller.is_capslock_on(),
                paused,
                uipi_alarm: bt_rt.controller.uipi_alarm.load(Ordering::Acquire),
                active_node: None,
                player_x: 500,
                player_y: 500,
                rune_detected: false,
                modal_detected: false,
                summon_a_expired: false,
                summon_b_expired: false,
                loot_elapsed_ms: 0,
                fountain_due: false,
                burst_due: false,
                predicted_ms: 0,
                observed_state: "IDLE".to_string(),
                drift_ms: 0,
            }
        };
        let _ = channel.send(initial);
        let mut slot = bt_rt.telemetry_channel.lock().map_err(|e| e.to_string())?;
        *slot = Some(channel);
        Ok(())
    }

    fn send_telemetry(app: &AppHandle, frame: TelemetryFrame) {
        let bt_rt = app.state::<BtRuntimeState>();
        if let Ok(guard) = bt_rt.telemetry_channel.lock() {
            if let Some(ch) = guard.as_ref() {
                let _ = ch.send(frame);
            }
        };
    }

    #[tauri::command]
    async fn start_bt_loop(app: AppHandle) -> Result<String, String> {
        let rt = app.state::<RuntimeState>();
        let bt_rt = app.state::<BtRuntimeState>();
        if bt_rt.loop_running.swap(true, Ordering::AcqRel) {
            return Ok("BT loop already running".to_string());
        }

        let cfg = bt_rt.config.lock().map_err(|e| e.to_string())?.clone();
        let hwnd_raw = cfg
            .hwnd
            .clone()
            .filter(|h| !h.trim().is_empty())
            .ok_or_else(|| {
                bt_rt.loop_running.store(false, Ordering::Release);
                "Target HWND is required for live BT loop".to_string()
            })?;
        let hwnd_u64 = ar_run::bt::parse_hwnd_u64(&hwnd_raw).map_err(|e| {
            bt_rt.loop_running.store(false, Ordering::Release);
            e
        })?;

        let driver = rt
            .driver
            .lock()
            .map_err(|e| e.to_string())?
            .clone()
            .ok_or_else(|| {
                bt_rt.loop_running.store(false, Ordering::Release);
                "Fail-Closed: ArHidFilter driver not connected (SendInput fallback forbidden)"
                    .to_string()
            })?;

        let mut cycle_state = ar_run::bt::BtCycleState::load(
            std::path::Path::new(&cfg.platform_root),
            std::path::Path::new(&cfg.profile_path),
            std::path::Path::new(&cfg.tree_path),
        )
        .map_err(|e| {
            bt_rt.loop_running.store(false, Ordering::Release);
            e
        })?;

        let app_thread = app.clone();
        std::thread::Builder::new()
            .name("ar-bt-resident-loop".to_string())
            .spawn(move || {
                let rt = app_thread.state::<RuntimeState>();
                let bt_rt = app_thread.state::<BtRuntimeState>();
                let mut capture = ar_run::ports::ArProbeCaptureAdapter::default();
                let mut sensor_pack =
                    maple_hunter::MapleHunterSensorPack::new(maple_hunter::MapleHunterConfig::default());
                let fg_probe = Win32ForegroundProbe;
                let screen_probe = Win32ScreenProbe;
                let client_area_probe = Win32ClientAreaProbe;
                let ime_probe = LiveImeProbe;

                while bt_rt.loop_running.load(Ordering::Acquire) {
                    let paused = bt_rt.controller.is_paused();
                    let fsm_state = rt.fsm.lock().map(|f| f.state()).unwrap_or(State::S9ErrorLocked);
                    if fsm_state == State::S9ErrorLocked {
                        bt_rt.loop_running.store(false, Ordering::Release);
                        break;
                    }
                    if paused || fsm_state != State::S8RealtimeMotorLoop {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }

                    let tick_start = std::time::Instant::now();
                    let predicted_ms = cycle_state.loop_interval_ms;
                    match ar_run::bt::step_bt_cycle(
                        &mut cycle_state,
                        hwnd_u64,
                        &mut capture,
                        &mut sensor_pack,
                        cfg.seed,
                    ) {
                        Ok(outcome) => {
                            if let Some(reason) = outcome.abort_reason.as_deref() {
                                let abort_reason = if reason == "esc_abort" {
                                    AbortReason::PhysicalEscAbort
                                } else {
                                    AbortReason::FocusLost
                                };
                                if let Ok(mut fsm) = rt.fsm.lock() {
                                    let guard = rt.guard.lock().expect("guard lock poisoned");
                                    bt_rt.controller.apply_emergency_lock(
                                        &mut fsm,
                                        &guard,
                                        &*driver,
                                        abort_reason,
                                    );
                                }
                                emit_snapshot(&app_thread, &rt);
                                bt_rt.loop_running.store(false, Ordering::Release);
                                break;
                            }

                            if let Some(seq_v1) = outcome.selected_sequence.as_ref() {
                                if let Ok(action_seq) = convert_sequence(seq_v1) {
                                    let worker_guard = rt.guard.lock().expect("guard lock poisoned").clone();
                                    let seed_bits = cfg.seed.saturating_add(outcome.cycle as u64);
                                    if let Err(err_reason) = execute_sequence(
                                        &action_seq,
                                        seed_bits,
                                        &*driver,
                                        &worker_guard,
                                        &fg_probe,
                                        &screen_probe,
                                        &client_area_probe,
                                        &ime_probe,
                                        &*rt.vault,
                                    ) {
                                        if err_reason == AbortReason::ImeBlocked {
                                            bt_rt.controller.uipi_alarm.store(true, Ordering::Release);
                                        }
                                        if !bt_rt.controller.is_paused() {
                                            if let Ok(mut fsm) = rt.fsm.lock() {
                                                let guard = rt.guard.lock().expect("guard lock poisoned");
                                                bt_rt.controller.apply_emergency_lock(
                                                    &mut fsm,
                                                    &guard,
                                                    &*driver,
                                                    err_reason,
                                                );
                                            }
                                            emit_snapshot(&app_thread, &rt);
                                            bt_rt.loop_running.store(false, Ordering::Release);
                                            break;
                                        }
                                    }
                                }
                            }

                            let elapsed_ms = tick_start.elapsed().as_millis() as i64;
                            let drift_ms = elapsed_ms - (predicted_ms as i64);
                            let st_now = rt.fsm.lock().map(|f| f.state()).unwrap_or(State::S7ArmedTray);
                            let paused_now = bt_rt.controller.is_paused();
                            send_telemetry(
                                &app_thread,
                                TelemetryFrame {
                                    cycle: outcome.cycle,
                                    fsm_state: format_fsm_badge(st_now, paused_now).to_string(),
                                    capslock_on: bt_rt.controller.is_capslock_on(),
                                    paused: paused_now,
                                    uipi_alarm: bt_rt.controller.uipi_alarm.load(Ordering::Acquire),
                                    active_node: outcome.active_block,
                                    player_x: outcome.player_x,
                                    player_y: outcome.player_y,
                                    rune_detected: outcome.rune_detected,
                                    modal_detected: outcome.modal_detected,
                                    summon_a_expired: outcome.summon_a_expired,
                                    summon_b_expired: outcome.summon_b_expired,
                                    loot_elapsed_ms: outcome.loot_elapsed_ms,
                                    fountain_due: outcome.fountain_due,
                                    burst_due: outcome.burst_due,
                                    predicted_ms,
                                    observed_state: format!(
                                        "xy=({},{}) rune={} modal={}",
                                        outcome.player_x,
                                        outcome.player_y,
                                        outcome.rune_detected,
                                        outcome.modal_detected
                                    ),
                                    drift_ms,
                                },
                            );
                        }
                        Err(e) => {
                            if e.contains("Access") || e.contains("UIPI") {
                                bt_rt.controller.uipi_alarm.store(true, Ordering::Release);
                            }
                            if let Ok(mut fsm) = rt.fsm.lock() {
                                let guard = rt.guard.lock().expect("guard lock poisoned");
                                bt_rt.controller.apply_emergency_lock(
                                    &mut fsm,
                                    &guard,
                                    &*driver,
                                    AbortReason::FocusLost,
                                );
                            }
                            emit_snapshot(&app_thread, &rt);
                            bt_rt.loop_running.store(false, Ordering::Release);
                            break;
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn BT loop thread: {e}"))?;

        Ok("BT loop started".to_string())
    }

    #[tauri::command]
    async fn stop_bt_loop(app: AppHandle) -> Result<(), String> {
        let bt_rt = app.state::<BtRuntimeState>();
        let rt = app.state::<RuntimeState>();
        bt_rt.loop_running.store(false, Ordering::Release);
        if let Some(drv) = rt.driver.lock().map_err(|e| e.to_string())?.as_ref() {
            bt_rt.controller.release_directional_keys(&**drv);
        }
        Ok(())
    }

    fn handle_tray_restore(app_handle: &AppHandle) {
        let rt = app_handle.state::<RuntimeState>();
        let state_now = rt.fsm.lock().unwrap().state();
        if state_now == State::S7ArmedTray {
            let maybe_eff = rt.fsm.lock().unwrap().apply(Event::EvTrayRestore);
            if let Ok(eff) = maybe_eff {
                sync_effect(&rt, eff);
            }
        }
        show_main_window(app_handle);
        emit_snapshot(app_handle, &rt);
    }

    pub fn run() {
        let (driver, boot_failure_reason) = match ArHidDriver::open() {
            Ok(drv) => (Some(Arc::new(drv)), None),
            Err(DriverError::AccessDenied(_)) => (None, Some(AbortReason::NonAdminPrivilege)),
            Err(_) => (None, Some(AbortReason::DriverConnectFailed)),
        };
        let mut fsm = StateMachine::new();
        let _ = fsm.apply(Event::EvBootCheck {
            driver_ready: driver.is_some(),
            failure_reason: boot_failure_reason,
        });

        let guard = AuthorityGuard::new();
        let abort_flag = guard.abort_handle();
        let runtime = RuntimeState {
            fsm: Mutex::new(fsm),
            guard: Mutex::new(guard),
            abort_flag,
            driver: Mutex::new(driver),
            vault: Arc::from(os_secret_vault()),
            seq_store: SequenceStore::new(SequenceStore::default_app_dir()),
            trigger_running: Arc::new(AtomicBool::new(false)),
            listener_started: AtomicBool::new(false),
        };

        tauri::Builder::default()
            .manage(runtime)
            .manage(BtRuntimeState::default())
            .setup(|app| {
                ensure_trigger_listener(app.handle().clone());
                #[cfg(windows)]
                {
                    let bt_rt = app.state::<BtRuntimeState>();
                    if !bt_rt.raw_listener_started.swap(true, Ordering::AcqRel) {
                        let app_cb = app.handle().clone();
                        let ctrl = bt_rt.controller.clone();
                        crate::bt_runtime::spawn_raw_input_capslock_thread(ctrl, move |on| {
                            let rt = app_cb.state::<RuntimeState>();
                            let bt_rt = app_cb.state::<BtRuntimeState>();
                            if let Some(drv) = rt.driver.lock().ok().and_then(|d| d.clone()) {
                                let guard = rt.guard.lock().expect("guard lock poisoned");
                                let mut fsm = rt.fsm.lock().expect("fsm lock poisoned");
                                let fg_probe = Win32ForegroundProbe;
                                let _ = bt_rt.controller.apply_capslock_state(
                                    &mut fsm,
                                    &guard,
                                    &*drv,
                                    &fg_probe,
                                    on,
                                );
                            }
                            emit_snapshot(&app_cb, &rt);
                        });
                    }
                }

                let show_item =
                    MenuItemBuilder::with_id("show", "Show Window (Disarm)").build(app)?;
                let quit_item = MenuItemBuilder::with_id("quit", "Quit").build(app)?;
                let menu = MenuBuilder::new(app)
                    .items(&[&show_item, &quit_item])
                    .build()?;

                let _tray = TrayIconBuilder::new()
                    .tooltip("Adaptive Runner v4")
                    .menu(&menu)
                    .on_menu_event(|app_handle, event| match event.id().as_ref() {
                        "show" => handle_tray_restore(app_handle),
                        "quit" => {
                            let rt = app_handle.state::<RuntimeState>();
                            rt.trigger_running.store(false, Ordering::Release);
                            if let Some(driver) =
                                rt.driver.lock().expect("driver lock poisoned").as_ref()
                            {
                                let _ = driver.set_armed(false);
                                driver.cancel_pending_io();
                            }
                            app_handle.exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        }
                        | TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            handle_tray_restore(tray.app_handle());
                        }
                    })
                    .build(app)?;
                Ok(())
            })
            .on_window_event(|window, event| {
                // [STEP-06] Rust-only CloseRequested interception (never duplicated in JS).
                match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        let rt = window.state::<RuntimeState>();
                        let maybe_eff = rt.fsm.lock().unwrap().apply(Event::EvMinimizeToTray);
                        if let Ok(eff) = maybe_eff {
                            api.prevent_close();
                            let _ = window.hide();
                            sync_effect(&rt, eff);
                            emit_snapshot(window.app_handle(), &rt);
                        }
                    }
                    WindowEvent::Destroyed => {
                        let rt = window.state::<RuntimeState>();
                        rt.trigger_running.store(false, Ordering::Release);
                        if let Some(driver) =
                            rt.driver.lock().expect("driver lock poisoned").as_ref()
                        {
                            let _ = driver.set_armed(false);
                            driver.cancel_pending_io();
                        };
                    }
                    _ => {}
                }
            })
            .invoke_handler(tauri::generate_handler![
                get_snapshot,
                list_windows,
                request_ai_map,
                map_intent_draft,
                submit_ai_draft,
                reject_draft,
                approve_sequence,
                load_saved_sequence,
                delete_saved_sequence,
                store_keyring_secret,
                delete_keyring_secret,
                save_sequence,
                confirm_target_checkbox,
                unlock_reset,
                list_recipes,
                run_recipe,
                get_bt_config,
                set_bt_config,
                subscribe_telemetry,
                start_bt_loop,
                stop_bt_loop,
            ])
            .run(tauri::generate_context!())
            .expect("error while running adaptive-runner-v4");
    }
}
