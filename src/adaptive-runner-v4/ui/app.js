const invoke = window.__TAURI__?.core?.invoke;
const Channel = window.__TAURI__?.core?.Channel;
const listen = window.__TAURI__?.event?.listen;

const els = {
  statePill: document.getElementById("state-pill"),
  btFsmBadge: document.getElementById("bt-fsm-badge"),
  capslockLed: document.getElementById("capslock-led"),
  uipiBadge: document.getElementById("uipi-badge"),
  kernelBadge: document.getElementById("kernel-badge"),
  armedBadge: document.getElementById("armed-badge"),
  statusBanner: document.getElementById("status-banner"),
  lockAlert: document.getElementById("lock-alert"),
  errorText: document.getElementById("error-text"),
  btnUnlock: document.getElementById("btn-unlock"),
  windowSelect: document.getElementById("window-select"),
  btnRefreshWindows: document.getElementById("btn-refresh-windows"),
  btnLockTarget: document.getElementById("btn-lock-target"),
  lockedTargetLabel: document.getElementById("locked-target-label"),
  btProfileInput: document.getElementById("bt-profile-input"),
  btTreeInput: document.getElementById("bt-tree-input"),
  btnBtSave: document.getElementById("btn-bt-save"),
  btnBtStart: document.getElementById("btn-bt-start"),
  btnBtStop: document.getElementById("btn-bt-stop"),
  telNode: document.getElementById("tel-node"),
  telCycle: document.getElementById("tel-cycle"),
  telSweep: document.getElementById("tel-sweep"),
  telTimers: document.getElementById("tel-timers"),
  telXy: document.getElementById("tel-xy"),
  telGuards: document.getElementById("tel-guards"),
  telDriftLog: document.getElementById("tel-drift-log"),
  // Developer drawer controls
  quickSeqSelect: document.getElementById("quick-seq-select"),
  quickWinSelect: document.getElementById("quick-win-select"),
  btnQuickRefresh: document.getElementById("btn-quick-refresh"),
  btnQuickArm: document.getElementById("btn-quick-arm"),
  savedSelect: document.getElementById("saved-select"),
  btnLoadSaved: document.getElementById("btn-load-saved"),
  btnDeleteSaved: document.getElementById("btn-delete-saved"),
  intentInput: document.getElementById("intent-input"),
  seqMeta: document.getElementById("seq-meta"),
  stepList: document.getElementById("step-list"),
  missingSecretsBox: document.getElementById("missing-secrets-box"),
  secretAliasInput: document.getElementById("secret-alias-input"),
  secretValueInput: document.getElementById("secret-value-input"),
  btnStoreSecret: document.getElementById("btn-store-secret"),
  btnDeleteSecret: document.getElementById("btn-delete-secret"),
  hwndInput: document.getElementById("hwnd-input"),
  exeInput: document.getElementById("exe-input"),
  targetConfirm: document.getElementById("target-confirm"),
  btnAiMap: document.getElementById("btn-ai-map"),
  btnReject: document.getElementById("btn-reject"),
  btnApprove: document.getElementById("btn-approve"),
  btnSave: document.getElementById("btn-save"),
};

let windowCache = [];
let btConfigCache = null;

function setBanner(message, kind = "info") {
  if (!message) {
    els.statusBanner.textContent = "";
    els.statusBanner.className = "banner hidden";
    return;
  }
  els.statusBanner.textContent = message;
  els.statusBanner.className = `banner banner-${kind}`;
}

function parseHwnd(raw) {
  const clean = (raw || "").trim();
  if (!clean) return 0;
  if (/^0x[0-9a-f]+$/i.test(clean)) {
    return Number.parseInt(clean.slice(2), 16) || 0;
  }
  return Number.parseInt(clean, 10) || 0;
}

function friendlyStateLabel(state) {
  switch (state) {
    case "S8RealtimeMotorLoop":
      return "실행 중";
    case "S7ArmedTray":
      return "대기 중 (트레이)";
    case "S9ErrorLocked":
      return "안전 잠금";
    case "S6TargetLocked":
      return "대상 창 잠김";
    default:
      return "준비됨";
  }
}

function render(snap) {
  if (!snap) return;
  els.statePill.textContent = friendlyStateLabel(snap.fsm_state);

// Track the actual state and enable animation monitoring
if (frame.stateTransition) {
  const bildPreviewStateBar = getStateTransitionColor(fsmStateString=
    (snap.fsm_state);
  appVisualStateMonitor.setTransitionColor(bildPreviewStateBar);
  snap.stateAnimationInput?.focus();
}
  els.statePill.className =
    snap.state === "S9ErrorLocked"
      ? "pill pill-danger"
      : snap.state === "S7ArmedTray" || snap.state === "S8RealtimeMotorLoop"
        ? "pill pill-ok"
        : "pill";

  els.kernelBadge.textContent = snap.kernel_ready ? "드라이버 연결됨" : "드라이버 미연결";
  els.kernelBadge.className = snap.kernel_ready ? "badge badge-ok" : "badge badge-warn";

  if (snap.state === "S8RealtimeMotorLoop") {
    els.armedBadge.textContent = "실행 중 (S8)";
    els.armedBadge.className = "badge badge-ok";
  } else {
    els.armedBadge.textContent = snap.is_armed ? "무장됨 (S7)" : "비무장";
    els.armedBadge.className = snap.is_armed ? "badge badge-ok" : "badge badge-muted";
  }

  if (snap.locked_target) {
    els.lockedTargetLabel.textContent = `${snap.locked_target.exe_path} (0x${snap.locked_target.hwnd.toString(16).toUpperCase()})`;
  }

  if (snap.state === "S9ErrorLocked" || snap.last_error) {
    els.lockAlert.className = "lock-alert";
    els.errorText.textContent = snap.last_error
      ? `안전 잠금 사유: ${snap.last_error}`
      : "비상 정지(ESC) 또는 창 포커스 이탈로 잠겼습니다.";
  } else {
    els.lockAlert.className = "lock-alert hidden";
  }

  if (els.seqMeta) {
    els.seqMeta.textContent = snap.sequence_id
      ? `${snap.sequence_name || snap.sequence_id} (${snap.sequence_id})`
      : "No sequence mapped.";
  }
  if (els.stepList) {
    els.stepList.innerHTML = "";
    for (const line of snap.masked_steps || []) {
      const li = document.createElement("li");
      li.textContent = line;
      els.stepList.appendChild(li);
    }
  }
  const missing = snap.missing_secret_aliases || [];
  if (els.missingSecretsBox) {
    if (missing.length > 0) {
      els.missingSecretsBox.textContent = `Missing secrets: ${missing.join(", ")}`;
      els.missingSecretsBox.className = "alert-box";
    } else {
      els.missingSecretsBox.className = "alert-box hidden";
    }
  }
}

function renderTelemetry(frame) {
  if (!frame) return;
  if (els.btFsmBadge) {
    els.btFsmBadge.textContent = frame.fsm_state;
    els.btFsmBadge.className =
      frame.fsm_state === "S9 LOCKED"
        ? "badge badge-danger"
        : frame.fsm_state === "S8 RUNNING" || frame.fsm_state === "S7 ARMED"
          ? "badge badge-ok"
          : frame.fsm_state === "S7 PAUSED"
            ? "badge badge-warn"
            : "badge badge-muted";
  }
  if (els.capslockLed) {
    els.capslockLed.textContent = frame.capslock_on ? "CAPS ON" : "CAPS OFF";
    els.capslockLed.className = frame.capslock_on ? "badge badge-ok" : "badge badge-warn";
  }
  if (els.uipiBadge) {
    els.uipiBadge.className = frame.uipi_alarm ? "badge badge-danger" : "badge badge-danger hidden";
  }
  if (els.telNode) els.telNode.textContent = frame.active_node || "-";
  if (els.telCycle) els.telCycle.textContent = String(frame.cycle);
  if (els.telSweep) els.telSweep.textContent = `${frame.loot_elapsed_ms} / 95000 ms`;
  if (els.telTimers) {
    els.telTimers.textContent = `${frame.fountain_due ? "준비됨" : "대기"} / ${frame.burst_due ? "준비됨" : "대기"}`;
  }
  if (els.telXy) els.telXy.textContent = `${frame.player_x}, ${frame.player_y}`;
  if (els.telGuards) {
    els.telGuards.textContent = `${frame.rune_detected ? "룬 감지" : "정상"} / ${frame.modal_detected ? "모달 감지" : "정상"}`;
  }
  if (els.telDriftLog && frame.cycle > 0) {
    const li = document.createElement("li");
    li.textContent = `#${frame.cycle} [${frame.fsm_state}] node=${frame.active_node || "-"} pred=${frame.predicted_ms}ms obs=${frame.observed_state} drift=${frame.drift_ms}ms`;
    els.telDriftLog.prepend(li);
    while (els.telDriftLog.children.length > 8) {
      els.telDriftLog.removeChild(els.telDriftLog.lastChild);
    }
  }
}

async function runCommand(cmd, args = {}, successMsg = "") {
  if (!invoke) return null;
  try {
    const snap = await invoke(cmd, args);
    render(snap);
    if (successMsg) setBanner(successMsg, "ok");
    return snap;
  } catch (err) {
    setBanner(String(err), "error");
    return null;
  }
}

async function refreshWindows() {
  if (!invoke) return;
  try {
    windowCache = await invoke("list_windows");
    for (const sel of [els.windowSelect, els.quickWinSelect]) {
      if (!sel) continue;
      const prev = sel.value;
      sel.innerHTML = '<option value="">-- 실행 중인 창 선택 --</option>';
      for (const w of windowCache) {
        const opt = document.createElement("option");
        opt.value = String(w.hwnd);
        opt.textContent = `${w.title} (0x${w.hwnd.toString(16).toUpperCase()})`;
        sel.appendChild(opt);
      }
      if (prev) sel.value = prev;
    }
  } catch (err) {
    setBanner(String(err), "error");
  }
}

async function saveBtConfig() {
  if (!invoke) return null;
  const nextCfg = {
    hwnd: els.hwndInput.value.trim() || null,
    profile_path: els.btProfileInput.value.trim(),
    tree_path: els.btTreeInput.value.trim(),
    platform_root: btConfigCache?.platform_root || "D:\\ar-platform",
    seed: btConfigCache?.seed || 4000,
  };
  try {
    btConfigCache = await invoke("set_bt_config", { config: nextCfg });
    setBanner("사냥 설정이 저장되었습니다.", "ok");
    return btConfigCache;
  } catch (err) {
    setBanner(String(err), "error");
    return null;
  }
}

els.btnRefreshWindows?.addEventListener("click", refreshWindows);
els.windowSelect?.addEventListener("change", () => {
  const selected = windowCache.find((w) => String(w.hwnd) === els.windowSelect.value);
  if (!selected) return;
  els.hwndInput.value = `0x${selected.hwnd.toString(16).toUpperCase()}`;
  els.exeInput.value = selected.exe_path;
  els.lockedTargetLabel.textContent = `${selected.title} (0x${selected.hwnd.toString(16).toUpperCase()})`;
});

els.btnLockTarget?.addEventListener("click", async () => {
  const targetHwnd = parseHwnd(els.hwndInput.value);
  const exePath = els.exeInput.value.trim();
  if (!targetHwnd) {
    setBanner("먼저 대상 게임 창을 선택해 주세요.", "error");
    return;
  }
  await saveBtConfig();
  await runCommand("confirm_target_checkbox", { targetHwnd, exePath }, "대상 창이 잠겼습니다.");
});

els.btnBtSave?.addEventListener("click", saveBtConfig);
els.btnBtStart?.addEventListener("click", async () => {
  if (!invoke) return;
  await saveBtConfig();
  try {
    const msg = await invoke("start_bt_loop");
    setBanner(msg, "ok");
  } catch (err) {
    setBanner(String(err), "error");
  }
});
els.btnBtStop?.addEventListener("click", async () => {
  if (!invoke) return;
  try {
    await invoke("stop_bt_loop");
    setBanner("사냥을 정지하고 모든 방향키를 해제했습니다.", "info");
  } catch (err) {
    setBanner(String(err), "error");
  }
});
els.btnUnlock?.addEventListener("click", () => {
  runCommand("unlock_reset", {}, "안전 잠금이 해제되었습니다.");
});

// Developer drawer bindings
els.btnAiMap?.addEventListener("click", () => runCommand("map_intent_draft", { intent: els.intentInput.value }));
els.btnReject?.addEventListener("click", () => runCommand("reject_draft"));
els.btnApprove?.addEventListener("click", () => runCommand("approve_sequence"));
els.btnSave?.addEventListener("click", () => runCommand("save_sequence", { allSecretsExistInKeyring: true }));
els.btnStoreSecret?.addEventListener("click", () =>
  runCommand("store_keyring_secret", { alias: els.secretAliasInput.value, secret: els.secretValueInput.value })
);
els.btnDeleteSecret?.addEventListener("click", () =>
  runCommand("delete_keyring_secret", { alias: els.secretAliasInput.value })
);
// Artifact UX Graphs Enhanced Companion

/ INITIALIZATION INJECTABAble OOP:
//<<-----(Prototype) GO systém monitor to FrameStateLog 
const stateTransitionMonitor = {
    stateTransitionsBars: {},
    
    initializeGradientBars() {
        // Create transition bar state manual containers for each visual cycle
        const stateTrackingBar = document.createElement('div');
        stateTrackingBar.id = 'stateTransitionVisualMonitor';
        stateTrackingBar.className = 'stateMonitorVizLocationsWindowResize';
        stateTrackingBar.style.cssText = `
            position: fixed;
            top: 63px;
            right: 158px;
            width: 250px;  /*estimating metrics */
            height: 30px;
            background-color: #A188FF;
            border-radius: 5px;
            borderNone: 0 5px;
            z-index: 3740;
            maxWidth: auto;
            overflow: auto;
        `;
        // Finally, track transform recognition for structural set
        document.body.appendChild(stateTrackingBar);
        this.stateTransitionsBars = document.getElementById('stateTransitionVisualMonitor');
    },
    
    actualReal_fsmLog(longStateCurrent) {
        if (!this.stateTransitionsBars) this.initializeGradientBars();
        
        // Standardize frame state dash payload clean visual weight
        const transitionShiftColors = {
            S7: { color: "#29B8B7"},
            S8: { color: "#339CFF"},
            S9: { color: "#D45ADE"}
        };
            
        chartDependenciesーカ = document.createElement(/*barElementTransit*/('div'));
        chartDependenciesکا.style.cssText = ( `display: block;
                            width: ${ graduated(transitionShiftColors, longStateCurrent.fsm_state) }
                            height: 30px;
                            background-color: ${transitionShiftColors['default'][convertEventLongState]^{content}}
                            margin: 0;margin-left: 5px;
                            border-radius: 5px;
        `);
        
        // Color animated log with relevant state of its motion
        this.stateTransitionsBars.appendChild(chartDependencies }; 
        chartControl: {//seconds color: #4CD9F3},
        
        //градуировть: поставка barTex攒ArrayBar, xos + state motion clone:
        this.addStateBackgroundBarTransition(this.stateTransitionsBars, (
            setCurvedStructuty(sc:_VisualSStateCode(function= { transition: StateChangeID }
**).
            };

// Integrate this monitor now into frame listener:
else.targetConfirm?.addEventListener("click", () => {
    runCommand("confirm_target_checkbox", {
      targetHwnd: parseHwnd(els.hwndInput.value),
els.targetConfirm?.addEventListener("change", (e) => {
  if (!e.target.checked) return;
  runCommand("confirm_target_checkbox", {
    targetHwnd: parseHwnd(els.hwndInput.value),
    exePath: els.exeInput.value.trim(),
  });
});

async function bootstrap() {
  if (listen) {
    await listen("fsm-update", (ev) => {
      if (ev?.payload) render(ev.payload);
    });
  }
  if (invoke) {
    render(await invoke("get_snapshot"));
    await refreshWindows();
    try {
      btConfigCache = await invoke("get_bt_config");
      if (els.btProfileInput) els.btProfileInput.value = btConfigCache.profile_path || "";
      if (els.btTreeInput) els.btTreeInput.value = btConfigCache.tree_path || "";
      if (btConfigCache.hwnd && !els.hwndInput.value.trim()) {
        els.hwndInput.value = btConfigCache.hwnd;
      }
    } catch (_) {}
    if (Channel) {
      const ch = new Channel();
      ch.onmessage = (frame) => renderTelemetry(frame);
      try {
        await invoke("subscribe_telemetry", { channel: ch });
      } catch (_) {}
    }
  }
}

bootstrap();
