use statig::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaraBuildMode {
    #[default]
    ShuttleRiver,
    PortalCycle,
    AnchorFarm,
    SweepLoot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    Calibrate,
    Arm,
    Start,
    SwitchBuild(LaraBuildMode),
    RuneOrThreat3Ticks,
    #[cfg(test)]
    Resume,
    FocusLost,
    ResolutionOrDpiChanged,
    ModalConfirmed,
    EscAbort,
    StuckExhausted,
}

#[derive(Debug, Default)]
pub struct SessionMachine {
    pub volatile_secrets_wiped: bool,
    pub hid_queue_cleared: bool,
    pub abort_reason: Option<String>,
    pub build_mode: LaraBuildMode,
    pub loot_elapsed_ms: u64,
    pub non_move_streak: u32,
    pub micro_step_required: bool,
    pub river_mount_cooldown_until_ms: u64,
    pub wind_river_guard_until_ms: u64,
    pub portal_jump_detected: bool,
}

impl SessionMachine {
    fn wipe_and_abort(&mut self, reason: &str) -> Outcome<State> {
        self.volatile_secrets_wiped = true;
        self.hid_queue_cleared = true;
        self.abort_reason = Some(reason.to_string());
        Transition(State::aborted_s9())
    }
}

#[state_machine(
    initial = "State::idle()",
    state(derive(Debug, PartialEq, Eq))
)]
impl SessionMachine {
    #[state]
    fn idle(&mut self, event: &SessionEvent) -> Outcome<State> {
        match event {
            SessionEvent::Calibrate => {
                self.volatile_secrets_wiped = false;
                self.hid_queue_cleared = false;
                self.abort_reason = None;
                Transition(State::calibrating())
            }
            SessionEvent::FocusLost => self.wipe_and_abort("focus_lost_in_idle"),
            SessionEvent::ResolutionOrDpiChanged => self.wipe_and_abort("resolution_or_dpi_changed"),
            SessionEvent::EscAbort => self.wipe_and_abort("esc_abort"),
            _ => Handled,
        }
    }

    #[superstate]
    fn active_session(&mut self, event: &SessionEvent) -> Outcome<State> {
        match event {
            SessionEvent::FocusLost => self.wipe_and_abort("focus_lost"),
            SessionEvent::ResolutionOrDpiChanged => self.wipe_and_abort("resolution_or_dpi_changed"),
            SessionEvent::ModalConfirmed => self.wipe_and_abort("central_modal_confirmed"),
            SessionEvent::EscAbort => self.wipe_and_abort("esc_abort"),
            SessionEvent::StuckExhausted => self.wipe_and_abort("p2_stuck_retries_exhausted"),
            _ => Super,
        }
    }

    #[state(superstate = "active_session")]
    fn calibrating(&mut self, event: &SessionEvent) -> Outcome<State> {
        match event {
            SessionEvent::Arm => Transition(State::armed()),
            _ => Super,
        }
    }

    #[state(superstate = "active_session")]
    fn armed(&mut self, event: &SessionEvent) -> Outcome<State> {
        match event {
            SessionEvent::Start => Transition(State::running()),
            _ => Super,
        }
    }

    #[state(superstate = "active_session")]
    fn running(&mut self, event: &SessionEvent) -> Outcome<State> {
        match event {
            SessionEvent::SwitchBuild(mode) => {
                self.build_mode = *mode;
                Handled
            }
            SessionEvent::RuneOrThreat3Ticks => Transition(State::paused_hitl()),
            _ => Super,
        }
    }

    #[state(superstate = "active_session")]
    fn paused_hitl(&mut self, event: &SessionEvent) -> Outcome<State> {
        match event {
            #[cfg(test)]
            SessionEvent::Resume => Transition(State::running()),
            _ => Super,
        }
    }

    #[state]
    fn aborted_s9(&mut self) -> Outcome<State> {
        Handled
    }
}

pub fn new_session_fsm() -> statig::blocking::StateMachine<SessionMachine> {
    // ADR-001 invariant: never restore serialized state across restarts; always boot into Idle.
    let mut sm = SessionMachine::default().state_machine();
    sm.init();
    sm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statig_hsm_starts_idle_and_preempts_active_session_into_aborted_s9() {
        let mut fsm = new_session_fsm();
        assert_eq!(*fsm.state(), State::idle());

        fsm.handle(&SessionEvent::Calibrate);
        assert_eq!(*fsm.state(), State::calibrating());

        fsm.handle(&SessionEvent::Arm);
        assert_eq!(*fsm.state(), State::armed());

        fsm.handle(&SessionEvent::Start);
        assert_eq!(*fsm.state(), State::running());

        fsm.handle(&SessionEvent::RuneOrThreat3Ticks);
        assert_eq!(*fsm.state(), State::paused_hitl());

        fsm.handle(&SessionEvent::Resume);
        assert_eq!(*fsm.state(), State::running());

        // Superstate preemption from Running -> AbortedS9 with secret & HID queue wipe
        fsm.handle(&SessionEvent::FocusLost);
        assert_eq!(*fsm.state(), State::aborted_s9());
        assert!(fsm.volatile_secrets_wiped);
        assert!(fsm.hid_queue_cleared);
        assert_eq!(fsm.abort_reason.as_deref(), Some("focus_lost"));

        // ESC abort from Calibrating also triggers Superstate -> AbortedS9
        let mut fsm2 = new_session_fsm();
        fsm2.handle(&SessionEvent::Calibrate);
        fsm2.handle(&SessionEvent::EscAbort);
        assert_eq!(*fsm2.state(), State::aborted_s9());
        assert!(fsm2.volatile_secrets_wiped);
        assert!(fsm2.hid_queue_cleared);
    }
}
