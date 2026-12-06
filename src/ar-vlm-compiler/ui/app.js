const invoke = window.__TAURI__.core.invoke;

const ENDPOINT = "https://" + "coarena.ai/api/v1/chat/completions";
const API_KEY = "coa_7020056d3d75d6299b1cb5355ee9f0d3";

let windowsCache = [];
let lastRequestId = null;

const elWinSelect = document.getElementById("winSelect");
const elTargetMeta = document.getElementById("targetMeta");
const elPreviewImg = document.getElementById("previewImg");
const elPreviewEmpty = document.getElementById("previewEmpty");
const elModelSelect = document.getElementById("modelSelect");
const elGoalInput = document.getElementById("goalInput");
const elChkClipboard = document.getElementById("chkClipboard");
const elDslOut = document.getElementById("dslOut");
const elStatus = document.getElementById("statusBar");
const elBtnCompile = document.getElementById("btnCompile");
const elBtnRateUp = document.getElementById("btnRateUp");
const elBtnRateDown = document.getElementById("btnRateDown");

function setStatus(msg, isErr = false) {
  elStatus.textContent = msg;
  elStatus.style.color = isErr ? "#f87171" : "#93c5fd";
}

function updateMeta() {
  const hwnd = Number(elWinSelect.value);
  const w = windowsCache.find((x) => x.hwnd === hwnd);
  if (w) {
    elTargetMeta.textContent = `Target HWND: ${w.hwnd} | ${w.width}x${w.height}`;
  } else {
    elTargetMeta.textContent = "대상 창을 선택하세요";
  }
}

async function refreshWindows() {
  try {
    windowsCache = await invoke("cmd_list_windows");
    elWinSelect.innerHTML = "";
    for (const w of windowsCache) {
      const opt = document.createElement("option");
      opt.value = String(w.hwnd);
      opt.textContent = `[HWND ${w.hwnd}] ${w.title} (${w.width}x${w.height})`;
      elWinSelect.appendChild(opt);
    }
    updateMeta();
    setStatus(`가시 창 ${windowsCache.length}개 로드됨`);
  } catch (e) {
    setStatus(`창 목록 조회 실패: ${e}`, true);
  }
}

async function previewWindow() {
  const hwnd = Number(elWinSelect.value);
  if (!hwnd) return;
  try {
    setStatus(`HWND ${hwnd} 클라이언트 영역 캡처 중...`);
    const dataUrl = await invoke("cmd_preview_window", { hwnd });
    elPreviewImg.src = dataUrl;
    elPreviewImg.style.display = "block";
    elPreviewEmpty.style.display = "none";
    setStatus(`HWND ${hwnd} 캡처 미리보기 완료`);
  } catch (e) {
    setStatus(`캡처 실패: ${e}`, true);
  }
}

async function runCompile() {
  const hwnd = Number(elWinSelect.value);
  const goal = elGoalInput.value.trim();
  if (!hwnd) return setStatus("대상 창을 먼저 선택하세요.", true);
  if (!goal) return setStatus("자연어 지시문(Goal)을 입력하세요.", true);

  elBtnCompile.disabled = true;
  elBtnRateUp.disabled = true;
  elBtnRateDown.disabled = true;
  setStatus(`VLM 추론 및 ActionSequenceV1 생성 중 (${elModelSelect.value})...`);

  try {
    const res = await invoke("cmd_compile", {
      req: {
        hwnd,
        goal,
        model: elModelSelect.value,
        endpoint: ENDPOINT,
        api_key: API_KEY,
        copy_clipboard: elChkClipboard.checked,
      },
    });

    elDslOut.value = JSON.stringify(res.sequence, null, 2);
    elPreviewImg.src = res.overlay_data_url;
    elPreviewImg.style.display = "block";
    elPreviewEmpty.style.display = "none";
    lastRequestId = res.request_id;

    if (lastRequestId) {
      elBtnRateUp.disabled = false;
      elBtnRateDown.disabled = false;
    }

    setStatus(`컴파일 완료! 대상 HWND = ${res.target_hwnd}`);
  } catch (e) {
    setStatus(`컴파일 오류: ${e}`, true);
  } finally {
    elBtnCompile.disabled = false;
  }
}

async function sendRating(rating) {
  if (!lastRequestId) return;
  try {
    await invoke("cmd_send_feedback", {
      endpoint: ENDPOINT,
      api_key: API_KEY,
      request_id: lastRequestId,
      rating,
    });
    elBtnRateUp.disabled = true;
    elBtnRateDown.disabled = true;
    setStatus(`Coarena 평가('${rating}') 전송 완료 (id=${lastRequestId})`);
  } catch (e) {
    setStatus(`피드백 전송 실패: ${e}`, true);
  }
}

document.getElementById("btnRefresh").addEventListener("click", refreshWindows);
document.getElementById("btnPreview").addEventListener("click", previewWindow);
elWinSelect.addEventListener("change", () => {
  updateMeta();
  previewWindow();
});
elBtnCompile.addEventListener("click", runCompile);
document.getElementById("btnCopy").addEventListener("click", async () => {
  if (!elDslOut.value.trim()) return;
  await invoke("cmd_copy_sequence", { text: elDslOut.value });
  setStatus("ActionSequenceV1 JSON이 클립보드에 복사되었습니다.");
});
elBtnRateUp.addEventListener("click", () => sendRating("up"));
elBtnRateDown.addEventListener("click", () => sendRating("down"));

refreshWindows();
