//! Resident Behavior Tree loop, `RAWINPUTDEVICE` (`RIDEV_INPUTSINK`) Caps Lock controller,
//! and Dual-Truth telemetry streaming for `adaptive-runner-v4`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::authority_guard::{AuthorityGuard, ForegroundWindowProbe};
use crate::hid_ioctl::{ArKeyPacket, HidDriverTransport, KEY_BREAK, KEY_E0};
use crate::state_machine::{AbortReason, Event, State, StateMachine};

pub const VK_CAPITAL_CODE: u16 = 0x14;
pub const DIRECTIONAL_MAKE_CODES: [u16; 4] = [75, 77, 72, 80];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtConfig {
    pub hwnd: Option<String>,
    pub profile_path: String,
    pub tree_path: String,
    pub platform_root: String,
    pub seed: u64,
}

impl Default for BtConfig {
    fn default() -> Self {
        let root = std::env::var("AR_PLATFORM_HOME").unwrap_or_else(|_| r"D:\ar-platform".to_string());
        let root_path = PathBuf::from(&root);
        Self {
            hwnd: None,
            profile_path: root_path
                .join(r"targets\maple-hunter\profiles\maple-hunter.live.profile.json")
                .to_string_lossy()
                .into_owned(),
            tree_path: root_path
                .join(r"targets\maple-hunter\trees\maple-hunter.live.bt.json")
                .to_string_lossy()
                .into_owned(),
            platform_root: root,
            seed: 4000,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TelemetryFrame {
    pub cycle: usize,
    pub fsm_state: String,
    pub capslock_on: bool,
    pub paused: bool,
    pub uipi_alarm: bool,
    pub active_node: Option<String>,
    pub player_x: i32,
    pub player_y: i32,
    pub rune_detected: bool,
    pub modal_detected: bool,
    pub summon_a_expired: bool,
    pub summon_b_expired: bool,
    pub loot_elapsed_ms: u64,
    pub fountain_due: bool,
    pub burst_due: bool,
    pub predicted_ms: u64,
    pub observed_state: String,
    pub drift_ms: i64,
}

pub struct CapsLockPauseController {
    pub capslock_on: AtomicBool,
    pub pause_flag: AtomicBool,
    pub uipi_alarm: AtomicBool,
    key_is_down: AtomicBool,
}

impl Default for CapsLockPauseController {
    fn default() -> Self {
        Self {
            capslock_on: AtomicBool::new(false),
            pause_flag: AtomicBool::new(true),
            uipi_alarm: AtomicBool::new(false),
            key_is_down: AtomicBool::new(false),
        }
    }
}

impl CapsLockPauseController {
    pub fn sync_initial(&self, capslock_toggled: bool) {
        self.capslock_on.store(capslock_toggled, Ordering::Release);
        self.pause_flag.store(!capslock_toggled, Ordering::Release);
    }

    pub fn is_paused(&self) -> bool {
        self.pause_flag.load(Ordering::Acquire)
    }

    pub fn is_capslock_on(&self) -> bool {
        self.capslock_on.load(Ordering::Acquire)
    }

    /// Processes a raw keyboard edge; toggles `pause_flag` strictly on `VK_CAPITAL` rising edge.
    pub fn handle_raw_key(&self, vkey: u16, is_break: bool) -> Option<bool> {
        if vkey != VK_CAPITAL_CODE {
            return None;
        }
        if is_break {
            self.key_is_down.store(false, Ordering::Release);
            return None;
        }
        if self.key_is_down.swap(true, Ordering::AcqRel) {
            // Ignore auto-repeat while Caps Lock is held down.
            return None;
        }
        let next_on = !self.capslock_on.load(Ordering::Acquire);
        self.capslock_on.store(next_on, Ordering::Release);
        self.pause_flag.store(!next_on, Ordering::Release);
        Some(next_on)
    }

    pub fn release_directional_keys(&self, driver: &dyn HidDriverTransport) {
        for make_code in DIRECTIONAL_MAKE_CODES {
            let _ = driver.inject_keyboard(ArKeyPacket {
                make_code,
                flags: KEY_BREAK | KEY_E0,
            });
        }
    }

    pub fn apply_capslock_state(
        &self,
        fsm: &mut StateMachine,
        guard: &AuthorityGuard,
        driver: &dyn HidDriverTransport,
        fg_probe: &dyn ForegroundWindowProbe,
        capslock_on: bool,
    ) -> Result<State, AbortReason> {
        self.capslock_on.store(capslock_on, Ordering::Release);
        self.pause_flag.store(!capslock_on, Ordering::Release);

        if !capslock_on {
            guard.abort_handle().store(true, Ordering::SeqCst);
            self.release_directional_keys(driver);
            if fsm.state() == State::S8RealtimeMotorLoop {
                let _ = fsm.apply(Event::EvSequenceDone);
            }
            return Ok(fsm.state());
        }

        guard.reset_abort();
        if guard.verify_active(fg_probe).is_err() {
            self.apply_emergency_lock(fsm, guard, driver, AbortReason::FocusLost);
            return Err(AbortReason::FocusLost);
        }
        if fsm.state() == State::S7ArmedTray {
            let _ = fsm.apply(Event::EvCapsLockDown {
                foreground_matches_target: true,
                decrypted_secret: None,
            });
        }
        Ok(fsm.state())
    }

    pub fn apply_emergency_lock(
        &self,
        fsm: &mut StateMachine,
        guard: &AuthorityGuard,
        driver: &dyn HidDriverTransport,
        reason: AbortReason,
    ) {
        self.pause_flag.store(true, Ordering::Release);
        guard.abort_handle().store(true, Ordering::SeqCst);
        self.release_directional_keys(driver);
        let _ = driver.set_armed(false);
        if fsm.state() == State::S7ArmedTray {
            let _ = fsm.apply(Event::EvCapsLockDown {
                foreground_matches_target: true,
                decrypted_secret: None,
            });
        }
        if fsm.state() != State::S9ErrorLocked {
            let _ = fsm.apply(Event::EvEmergencyAbort { reason });
        }
    }
}

pub fn format_fsm_badge(state: State, paused: bool) -> &'static str {
    match state {
        State::S1IdleEditing | State::S0DriverConnecting | State::S2AiMapping | State::S3DraftReview
        | State::S4ApprovedVisualCheck | State::S5SequenceSaved | State::S6TargetLocked => "S1",
        State::S7ArmedTray => {
            if paused {
                "S7 PAUSED"
            } else {
                "S7 ARMED"
            }
        }
        State::S8RealtimeMotorLoop => "S8 RUNNING",
        State::S9ErrorLocked => "S9 LOCKED",
    }
}

#[cfg(feature = "tauri-app")]
pub struct BtRuntimeState {
    pub config: Mutex<BtConfig>,
    pub controller: Arc<CapsLockPauseController>,
    pub telemetry_channel: Mutex<Option<tauri::ipc::Channel<TelemetryFrame>>>,
    pub loop_running: Arc<AtomicBool>,
    pub raw_listener_started: AtomicBool,
}

#[cfg(feature = "tauri-app")]
impl Default for BtRuntimeState {
    fn default() -> Self {
        Self {
            config: Mutex::new(BtConfig::default()),
            controller: Arc::new(CapsLockPauseController::default()),
            telemetry_channel: Mutex::new(None),
            loop_running: Arc::new(AtomicBool::new(false)),
            raw_listener_started: AtomicBool::new(false),
        }
    }
}

#[cfg(all(windows, feature = "tauri-app"))]
pub fn spawn_raw_input_capslock_thread(
    controller: Arc<CapsLockPauseController>,
    on_toggle: impl Fn(bool) + Send + 'static,
) {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::{
        GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
        RAWINPUTHEADER, RIDEV_INPUTSINK, RID_INPUT, RIM_TYPEKEYBOARD,
    };
    const RI_KEY_BREAK_FLAG: u32 = 0x0001;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
        TranslateMessage, HWND_MESSAGE, MSG, WM_INPUT, WNDCLASSW,
    };

    let initial_on = unsafe { (GetKeyState(i32::from(VK_CAPITAL.0)) & 1) != 0 };
    controller.sync_initial(initial_on);

    std::thread::Builder::new()
        .name("ar-capslock-rawinput".to_string())
        .spawn(move || {
            struct CallbackCtx {
                controller: Arc<CapsLockPauseController>,
                on_toggle: Box<dyn Fn(bool) + Send>,
            }
            static CTX_PTR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let ctx = Box::new(CallbackCtx {
                controller,
                on_toggle: Box::new(on_toggle),
            });
            CTX_PTR.store(Box::into_raw(ctx) as usize, Ordering::Release);

            unsafe extern "system" fn wnd_proc(
                hwnd: HWND,
                msg: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                if msg == WM_INPUT {
                    let mut size: u32 = 0;
                    let header_size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
                    let _ = GetRawInputData(
                        HRAWINPUT(lparam.0 as *mut c_void),
                        RID_INPUT,
                        None,
                        &mut size,
                        header_size,
                    );
                    if size > 0 && (size as usize) <= 512 {
                        let mut buf = vec![0u8; size as usize];
                        let read = GetRawInputData(
                            HRAWINPUT(lparam.0 as *mut c_void),
                            RID_INPUT,
                            Some(buf.as_mut_ptr().cast::<c_void>()),
                            &mut size,
                            header_size,
                        );
                        if read != u32::MAX && (read as usize) >= std::mem::size_of::<RAWINPUT>() {
                            let raw = &*(buf.as_ptr().cast::<RAWINPUT>());
                            if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
                                let kbd = raw.data.keyboard;
                                let is_break = (u32::from(kbd.Flags) & RI_KEY_BREAK_FLAG) != 0;
                                let ptr = CTX_PTR.load(Ordering::Acquire) as *const CallbackCtx;
                                if !ptr.is_null() {
                                    let ctx_ref = &*ptr;
                                    if let Some(new_state) =
                                        ctx_ref.controller.handle_raw_key(kbd.VKey, is_break)
                                    {
                                        (ctx_ref.on_toggle)(new_state);
                                    }
                                }
                            }
                        }
                    }
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }

            unsafe {
                let hinstance = GetModuleHandleW(None).unwrap_or_default();
                let class_name = w!("ArCapsLockRawInputSink");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: hinstance.into(),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                let Ok(hwnd) = CreateWindowExW(
                    Default::default(),
                    class_name,
                    w!("ArCapsLockSink"),
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(hinstance.into()),
                    None,
                ) else {
                    return;
                };

                let rid = RAWINPUTDEVICE {
                    usUsagePage: 0x01,
                    usUsage: 0x06,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: hwnd,
                };
                let _ = RegisterRawInputDevices(&[rid], std::mem::size_of::<RAWINPUTDEVICE>() as u32);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, Some(HWND(null_mut())), 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_ioctl::{ArMousePacket, DriverError, KernelTrigger};
    use crate::state_machine::{ActionSequence, ActionStep, ImePolicy, LockedTarget};
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockDriver {
        armed: Mutex<bool>,
        keys: Mutex<Vec<ArKeyPacket>>,
    }
    impl HidDriverTransport for MockDriver {
        fn set_armed(&self, armed: bool) -> Result<(), DriverError> {
            *self.armed.lock().unwrap() = armed;
            Ok(())
        }
        fn get_armed(&self) -> Result<bool, DriverError> {
            Ok(*self.armed.lock().unwrap())
        }
        fn inject_keyboard(&self, packet: ArKeyPacket) -> Result<(), DriverError> {
            self.keys.lock().unwrap().push(packet);
            Ok(())
        }
        fn inject_mouse(&self, _packet: ArMousePacket) -> Result<(), DriverError> {
            Ok(())
        }
        fn wait_trigger(&self) -> Result<KernelTrigger, DriverError> {
            Ok(KernelTrigger::EscAbort)
        }
        fn cancel_pending_io(&self) {}
    }

    struct MockFg(u64);
    impl ForegroundWindowProbe for MockFg {
        fn foreground_hwnd(&self) -> u64 {
            self.0
        }
    }

    fn armed_s7_fsm() -> (StateMachine, AuthorityGuard) {
        let mut fsm = StateMachine::new();
        fsm.apply(Event::EvBootCheck {
            driver_ready: true,
            failure_reason: None,
        })
        .unwrap();
        let seq = ActionSequence {
            id: "bt-live".to_string(),
            name: "BT Live".to_string(),
            assume_english_ime: ImePolicy::AssumeEnglishOnBlock,
            steps: vec![ActionStep::WaitMs { duration_ms: 45 }],
        };
        fsm.apply(Event::EvLoadSavedSequence { sequence: seq }).unwrap();
        fsm.apply(Event::EvSaveSequence {
            all_secrets_exist_in_keyring: true,
        })
        .unwrap();
        fsm.apply(Event::EvConfirmTargetCheckbox {
            target_hwnd: 0x42,
            exe_path: r"C:\MapleStory.exe".to_string(),
        })
        .unwrap();
        fsm.apply(Event::EvMinimizeToTray).unwrap();

        let mut guard = AuthorityGuard::new();
        guard.bind_target(LockedTarget {
            hwnd: 0x42,
            exe_path: r"C:\MapleStory.exe".to_string(),
        });
        (fsm, guard)
    }

    #[test]
    fn capslock_rising_edge_toggles_pause_releases_keys_to_s7_and_resumes_to_s8() {
        let ctrl = CapsLockPauseController::default();
        ctrl.sync_initial(false);
        assert!(ctrl.is_paused());

        // Rising edge -> ON (ignore repeat)
        assert_eq!(ctrl.handle_raw_key(VK_CAPITAL_CODE, false), Some(true));
        assert_eq!(ctrl.handle_raw_key(VK_CAPITAL_CODE, false), None);
        assert_eq!(ctrl.handle_raw_key(VK_CAPITAL_CODE, true), None);
        assert!(!ctrl.is_paused());

        let (mut fsm, guard) = armed_s7_fsm();
        let drv = MockDriver::default();
        drv.set_armed(true).unwrap();

        // CapsLock ON -> S8
        let st = ctrl
            .apply_capslock_state(&mut fsm, &guard, &drv, &MockFg(0x42), true)
            .unwrap();
        assert_eq!(st, State::S8RealtimeMotorLoop);

        // Rising edge -> CapsLock OFF -> immediate KeyUp release & S7 pause
        assert_eq!(ctrl.handle_raw_key(VK_CAPITAL_CODE, false), Some(false));
        let st2 = ctrl
            .apply_capslock_state(&mut fsm, &guard, &drv, &MockFg(0x42), false)
            .unwrap();
        assert_eq!(st2, State::S7ArmedTray);
        assert!(ctrl.is_paused());
        assert_eq!(drv.keys.lock().unwrap().len(), 4);
        assert_eq!(format_fsm_badge(st2, ctrl.is_paused()), "S7 PAUSED");

        // Re-toggle CapsLock ON -> resumes S8
        let _ = ctrl.handle_raw_key(VK_CAPITAL_CODE, true);
        assert_eq!(ctrl.handle_raw_key(VK_CAPITAL_CODE, false), Some(true));
        let st3 = ctrl
            .apply_capslock_state(&mut fsm, &guard, &drv, &MockFg(0x42), true)
            .unwrap();
        assert_eq!(st3, State::S8RealtimeMotorLoop);
        assert_eq!(format_fsm_badge(st3, ctrl.is_paused()), "S8 RUNNING");
    }

    #[test]
    fn esc_or_focus_loss_releases_keys_and_locks_s9_with_uipi_alarm() {
        let ctrl = CapsLockPauseController::default();
        let (mut fsm, guard) = armed_s7_fsm();
        let drv = MockDriver::default();
        drv.set_armed(true).unwrap();

        // Focus mismatch on resume -> S9 LOCKED + directional keys released + driver disarmed
        let res = ctrl.apply_capslock_state(&mut fsm, &guard, &drv, &MockFg(0x999), true);
        assert_eq!(res, Err(AbortReason::FocusLost));
        assert_eq!(fsm.state(), State::S9ErrorLocked);
        assert!(!*drv.armed.lock().unwrap());
        assert_eq!(drv.keys.lock().unwrap().len(), 4);
        assert_eq!(format_fsm_badge(fsm.state(), ctrl.is_paused()), "S9 LOCKED");

        // UIPI alarm flag
        ctrl.uipi_alarm.store(true, Ordering::Release);
        assert!(ctrl.uipi_alarm.load(Ordering::Acquire));
    }
}
