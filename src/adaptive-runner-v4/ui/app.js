const invoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;

const els = {
  statePill: document.getElementById("state-pill"),
  kernelBadge: document.getElementById("kernel-badge"),
  armedBadge: document.getElementById("armed-badge"),
  statusBanner: document.getElementById("status-banner"),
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
  windowSelect: document.getElementById("window-select"),
  btnRefreshWindows: document.getElementById("btn-refresh-windows"),
  hwndInput: document.getElementById("hwnd-input"),
  exeInput: document.getElementById("exe-input"),
  targetConfirm: document.getElementById("target-confirm"),
  errorText: document.getElementById("error-text"),
  btnAiMap: document.getElementById("btn-ai-map"),
  btnReject: document.getElementById("btn-reject"),
  btnApprove: document.getElementById("btn-approve"),
  btnSave: document.getElementById("btn-save"),
  btnUnlock: document.getElementById("btn-unlock"),
  toolsIntegrityBadge: document.getElementById("tools-integrity-badge"),
  btnRefreshOs: document.getElementById("btn-refresh-os"),
  osToolsList: document.getElementById("os-tools-list"),
  recipeHwndInput: document.getElementById("recipe-hwnd-input"),
  recipeGoalInput: document.getElementById("recipe-goal-input"),
  osRecipesList: document.getElementById("os-recipes-list"),
  btnArshWindows: document.getElementById("btn-arsh-windows"),
  btnArshStatus: document.getElementById("btn-arsh-status"),
  btnArshReset: document.getElementById("btn-arsh-reset"),
  arshArgsInput: document.getElementById("arsh-args-input"),
  arshStdinInput: document.getElementById("arsh-stdin-input"),
  btnArshExec: document.getElementById("btn-arsh-exec"),
  arshConsoleLog: document.getElementById("arsh-console-log"),
};

let windowCache = [];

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
  const clean = raw.trim();
  if (!clean) return 0;
  if (/^0x[0-9a-f]+$/i.test(clean)) {
    return Number.parseInt(clean.slice(2), 16) || 0;
  }
  return Number.parseInt(clean, 10) || 0;
}

function renderSavedOptions(saved) {
  for (const sel of [els.savedSelect, els.quickSeqSelect]) {
    const current = sel.value;
    const placeholder = sel === els.quickSeqSelect ? "-- 1. Select Sequence --" : "-- Select Saved Sequence --";
    sel.innerHTML = `<option value="">${placeholder}</option>`;
    for (const item of saved || []) {
      const opt = document.createElement("option");
      opt.value = item.id;
      opt.textContent = `${item.name} (${item.id}, ${item.step_count} steps)`;
      sel.appendChild(opt);
    }
    if (current && [...sel.options].some((o) => o.value === current)) {
      sel.value = current;
    } else if (sel === els.quickSeqSelect && (saved || []).length > 0) {
      sel.value = saved[saved.length - 1].id;
    }
  }
}

function render(snap) {
  els.statePill.textContent = snap.state;
  els.statePill.className =
    snap.state === "S9ErrorLocked"
      ? "pill pill-danger"
      : snap.state === "S7ArmedTray" || snap.state === "S8RealtimeMotorLoop"
        ? "pill pill-ok"
        : "pill";

  els.kernelBadge.textContent = snap.kernel_ready ? "KERNEL READY" : "KERNEL DISCONNECTED";
  els.kernelBadge.className = snap.kernel_ready ? "badge badge-ok" : "badge badge-warn";

  if (snap.state === "S8RealtimeMotorLoop") {
    els.armedBadge.textContent = "EXECUTING (S8)";
    els.armedBadge.className = "badge badge-ok";
  } else {
    els.armedBadge.textContent = snap.is_armed ? "ARMED (TRAY)" : "DISARMED";
    els.armedBadge.className = snap.is_armed ? "badge badge-ok" : "badge badge-muted";
  }

  els.seqMeta.textContent = snap.sequence_id
    ? `${snap.sequence_name || snap.sequence_id} (${snap.sequence_id}) — Secrets masked as ••••`
    : "No sequence mapped. Secrets are strictly masked as ••••.";

  els.stepList.innerHTML = "";
  for (const line of snap.masked_steps || []) {
    const li = document.createElement("li");
    li.textContent = line;
    els.stepList.appendChild(li);
  }

  const missing = snap.missing_secret_aliases || [];
  if (missing.length > 0) {
    els.missingSecretsBox.textContent = `Missing in Windows Credential Manager: ${missing.join(", ")}`;
    els.missingSecretsBox.className = "alert-box";
    if (!els.secretAliasInput.value.trim()) {
      els.secretAliasInput.value = missing[0];
    }
  } else {
    els.missingSecretsBox.textContent = "";
    els.missingSecretsBox.className = "alert-box hidden";
  }

  renderSavedOptions(snap.saved_sequences);

  if (snap.locked_target) {
    els.hwndInput.value = String(snap.locked_target.hwnd);
    els.exeInput.value = snap.locked_target.exe_path;
  }

  els.errorText.textContent = snap.last_error
    ? `Locked (${snap.last_error})`
    : "No active error.";
  els.errorText.className = snap.last_error ? "hint error-active" : "hint";

  const isIdle = snap.state === "S1IdleEditing";
  const isReview = snap.state === "S3DraftReview";
  const isApproved = snap.state === "S4ApprovedVisualCheck";
  const isSaved = snap.state === "S5SequenceSaved";
  const isLocked =
    snap.state === "S6TargetLocked" ||
    snap.state === "S7ArmedTray" ||
    snap.state === "S8RealtimeMotorLoop";

  els.btnAiMap.disabled = !isIdle;
  els.btnLoadSaved.disabled = !isIdle;
  els.btnDeleteSaved.disabled = !isIdle;
  els.btnReject.disabled = !isReview;
  els.btnApprove.disabled = !isReview;
  els.btnSave.disabled = !isApproved;
  els.targetConfirm.disabled = !isSaved;
  els.targetConfirm.checked = isLocked;
  els.btnUnlock.disabled = snap.state !== "S9ErrorLocked";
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
    windowCache = (await invoke("list_windows")) || [];
    for (const sel of [els.windowSelect, els.quickWinSelect]) {
      const prev = sel.value;
      const placeholder = sel === els.quickWinSelect
        ? "-- 2. Select Target Window --"
        : "-- Pick running window or enter manually --";
      sel.innerHTML = `<option value="">${placeholder}</option>`;
      for (const w of windowCache) {
        const exeName = w.exe_path.split(/[/\\]/).pop() || w.exe_path;
        const opt = document.createElement("option");
        opt.value = String(w.hwnd);
        opt.textContent = `${w.title} [${exeName}] (${w.hwnd})`;
        sel.appendChild(opt);
      }
      if (prev && [...sel.options].some((o) => o.value === prev)) {
        sel.value = prev;
      }
    }
  } catch (err) {
    setBanner(`Window enumeration failed: ${err}`, "error");
  }
}

async function quickArmAllInOne() {
  if (!invoke) return;
  const seqId = els.quickSeqSelect.value;
  const targetHwnd = Number(els.quickWinSelect.value);
  const winObj = windowCache.find((w) => w.hwnd === targetHwnd);

  if (!seqId) return setBanner("1번 드롭다운에서 실행할 시퀀스를 선택하세요.", "error");
  if (!winObj) return setBanner("2번 드롭다운에서 대상 창을 선택하세요.", "error");

  try {
    let snap = await invoke("get_snapshot");
    if (snap.state === "S9ErrorLocked") {
      snap = await invoke("unlock_reset");
    } else if (snap.state !== "S1IdleEditing") {
      if (snap.state === "S3DraftReview") {
        snap = await invoke("reject_draft");
      } else {
        snap = await invoke("unlock_reset");
      }
    }

    snap = await invoke("load_saved_sequence", { id: seqId });
    snap = await invoke("save_sequence");
    snap = await invoke("confirm_target_checkbox", {
      targetHwnd: winObj.hwnd,
      exePath: winObj.exe_path,
    });

    render(snap);
    setBanner(
      `준비 완료 (S6 Target Locked: ${winObj.title}) — 이제 우측 상단 X 버튼을 눌러 트레이로 내린 뒤 대상 창에서 CapsLock을 누르세요!`,
      "ok"
    );
  } catch (err) {
    setBanner(`원클릭 무장 실패: ${err}`, "error");
    render(await invoke("get_snapshot"));
  }
}

els.btnQuickRefresh.addEventListener("click", async () => {
  if (!invoke) return;
  render(await invoke("get_snapshot"));
  await refreshWindows();
  setBanner("시퀀스 및 실행 창 목록을 최신 상태로 갱신했습니다.", "ok");
});

els.quickSeqSelect.addEventListener("change", () => {
  els.savedSelect.value = els.quickSeqSelect.value;
});

els.quickWinSelect.addEventListener("change", () => {
  const selected = windowCache.find((w) => String(w.hwnd) === els.quickWinSelect.value);
  if (!selected) return;
  els.windowSelect.value = els.quickWinSelect.value;
  els.hwndInput.value = String(selected.hwnd);
  els.exeInput.value = selected.exe_path;
});

els.btnQuickArm.addEventListener("click", quickArmAllInOne);

els.btnAiMap.addEventListener("click", () => {
  runCommand("map_intent_draft", { rawIntent: els.intentInput.value }, "Draft mapped to S3.");
});

els.btnLoadSaved.addEventListener("click", () => {
  const id = els.savedSelect.value;
  if (!id) {
    setBanner("Select a saved sequence first.", "error");
    return;
  }
  runCommand("load_saved_sequence", { id }, `Loaded sequence '${id}' to S4.`);
});

els.btnDeleteSaved.addEventListener("click", () => {
  const id = els.savedSelect.value;
  if (!id) {
    setBanner("Select a saved sequence to delete.", "error");
    return;
  }
  runCommand("delete_saved_sequence", { id }, `Deleted saved sequence '${id}'.`);
});

els.btnReject.addEventListener("click", () => {
  runCommand("reject_draft", {}, "Draft discarded; back to S1.");
});

els.btnApprove.addEventListener("click", () => {
  runCommand("approve_sequence", {}, "Visual check approved (S4).");
});

els.btnStoreSecret.addEventListener("click", async () => {
  const alias = els.secretAliasInput.value.trim().toUpperCase();
  const secret = els.secretValueInput.value;
  els.secretValueInput.value = "";
  const snap = await runCommand(
    "store_keyring_secret",
    { alias, secret },
    `Stored {{SECRET:${alias}}} in Windows Credential Manager.`
  );
  if (snap) {
    els.secretAliasInput.value = alias;
  }
});

els.btnDeleteSecret.addEventListener("click", () => {
  const alias = els.secretAliasInput.value.trim().toUpperCase();
  runCommand(
    "delete_keyring_secret",
    { alias },
    `Removed {{SECRET:${alias}}} from Windows Credential Manager.`
  );
});

els.btnSave.addEventListener("click", () => {
  runCommand("save_sequence", {}, "Sequence verified against Keyring and saved (S5).");
});

els.btnRefreshWindows.addEventListener("click", refreshWindows);

els.windowSelect.addEventListener("change", () => {
  const selected = windowCache.find((w) => String(w.hwnd) === els.windowSelect.value);
  if (!selected) return;
  els.quickWinSelect.value = els.windowSelect.value;
  els.hwndInput.value = String(selected.hwnd);
  els.exeInput.value = selected.exe_path;
});

els.targetConfirm.addEventListener("change", async (e) => {
  if (!invoke || !e.target.checked) return;
  const targetHwnd = parseHwnd(els.hwndInput.value);
  const exePath = els.exeInput.value.trim();
  const snap = await runCommand(
    "confirm_target_checkbox",
    { targetHwnd, exePath },
    "Target locked (S6). Click window X to minimize to tray and arm."
  );
  if (!snap) {
    e.target.checked = false;
  }
});

els.btnUnlock.addEventListener("click", () => {
  runCommand("unlock_reset", {}, "Unlocked and reset to S1.");
});

window.addEventListener("focus", async () => {
  if (invoke) {
    render(await invoke("get_snapshot"));
  }
});

function appendConsoleLog(label, payload) {
  if (!els.arshConsoleLog) return;
  const line = typeof payload === "string" ? payload : JSON.stringify(payload, null, 2);
  const stamp = new Date().toLocaleTimeString();
  els.arshConsoleLog.textContent = `[${stamp}] ${label}\n${line}\n\n${els.arshConsoleLog.textContent}`;
}

async function refreshOsCatalog() {
  if (!invoke) return;
  try {
    const [tools, recipes] = await Promise.all([
      invoke("list_installed_tools"),
      invoke("list_recipes"),
    ]);
    const verifiedCount = tools.filter((t) => t.sha256_verified).length;
    const allOk = tools.length > 0 && verifiedCount === tools.length;
    els.toolsIntegrityBadge.textContent = allOk
      ? `${verifiedCount}/${tools.length} VERIFIED`
      : `${verifiedCount}/${tools.length} TAMPERED`;
    els.toolsIntegrityBadge.className = `badge ${allOk ? "badge-ok" : "badge-warn"}`;

    els.osToolsList.innerHTML = "";
    for (const tool of tools) {
      const item = document.createElement("div");
      item.className = "os-item";
      const info = document.createElement("div");
      const title = document.createElement("div");
      title.className = "os-item-title";
      title.textContent = `${tool.name} (${tool.binary})`;
      const meta = document.createElement("div");
      meta.className = "os-item-meta";
      meta.textContent = tool.role || "No description";
      info.appendChild(title);
      info.appendChild(meta);

      const badge = document.createElement("span");
      badge.className = `badge ${tool.sha256_verified ? "badge-ok" : "badge-warn"}`;
      badge.textContent = tool.sha256_verified ? "VERIFIED" : "TAMPERED";
      item.appendChild(info);
      item.appendChild(badge);
      els.osToolsList.appendChild(item);
    }

    els.osRecipesList.innerHTML = "";
    for (const recipe of recipes) {
      const item = document.createElement("div");
      item.className = "os-item";
      const info = document.createElement("div");
      const title = document.createElement("div");
      title.className = "os-item-title";
      title.textContent = recipe.name;
      const meta = document.createElement("div");
      meta.className = "os-item-meta";
      meta.textContent = recipe.args_schema?.length
        ? `Args: ${recipe.args_schema.join(", ")}`
        : "No parameters";
      info.appendChild(title);
      info.appendChild(meta);

      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "primary";
      btn.textContent = "Run";
      btn.addEventListener("click", async () => {
        const rawHwnd = (els.recipeHwndInput.value || els.hwndInput.value || "").trim();
        const hwnd = rawHwnd ? parseHwnd(rawHwnd) : null;
        const goal = els.recipeGoalInput.value.trim() || null;
        try {
          const res = await invoke("execute_recipe", {
            recipeName: recipe.name,
            hwnd,
            goal,
          });
          appendConsoleLog(`recipe ${recipe.name} (exit=${res.exit_code})`, res);
          render(await invoke("get_snapshot"));
        } catch (err) {
          appendConsoleLog(`recipe ${recipe.name} error`, String(err));
        }
      });
      item.appendChild(info);
      item.appendChild(btn);
      els.osRecipesList.appendChild(item);
    }
  } catch (err) {
    setBanner(`OS catalog load failed: ${err}`, "error");
  }
}

async function runArSh(args, stdinJson = null) {
  if (!invoke) return;
  try {
    const res = await invoke("invoke_ar_sh", { args, stdinJson });
    appendConsoleLog(`ar-sh ${args.join(" ")} (exit=${res.exit_code})`, res.response || res);
    render(await invoke("get_snapshot"));
  } catch (err) {
    appendConsoleLog(`ar-sh ${args.join(" ")} error`, String(err));
  }
}

els.btnRefreshOs?.addEventListener("click", refreshOsCatalog);
els.btnArshWindows?.addEventListener("click", () => runArSh(["windows"]));
els.btnArshStatus?.addEventListener("click", () => runArSh(["status"]));
els.btnArshReset?.addEventListener("click", () => runArSh(["reset"]));
els.btnArshExec?.addEventListener("click", () => {
  const args = (els.arshArgsInput.value || "")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (!args.length) return;
  const stdinVal = els.arshStdinInput.value.trim();
  runArSh(args, stdinVal || null);
});

async function bootstrap() {
  if (listen) {
    await listen("fsm-update", (ev) => {
      if (ev?.payload) {
        render(ev.payload);
      }
    });
  }
  if (invoke) {
    render(await invoke("get_snapshot"));
    await refreshWindows();
    await refreshOsCatalog();
  }
}

bootstrap();