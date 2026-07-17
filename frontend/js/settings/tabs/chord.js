/**
 * Chord 动作 Tab 模块
 * 渲染 chord-actions-container：为每个 Chord 动作录制组合键 + 启用/禁用开关。
 */

import { invoke } from "../../tauri.js";
import { t } from "../../i18n/index.js";
import { renderCombo } from "../../kbd.js";
import { saveConfig } from "../../config-keys.js";

/**
 * 初始化 Chord 动作 Tab
 */
export function initChordTab() {
  loadChordActions();
}

/**
 * 加载并渲染 Chord 动作列表
 */
async function loadChordActions() {
  const container = document.getElementById("chord-actions-container");
  if (!container) return;

  let actions = [];
  try {
    // list_all_chord_actions 返回全部动作（含被禁用的），用于交叉比对展示
    actions = await invoke("list_all_chord_actions");
  } catch (e) {
    console.error("list_all_chord_actions failed:", e);
    return;
  }

  if (!Array.isArray(actions) || actions.length === 0) {
    container.innerHTML = `<div class="action-list-empty">${t("chord.actions.empty")}</div>`;
    return;
  }

  // Chord id → 图标 + 副标题（一眼看懂每个 Chord 做啥）
  const CHORD_META = {
    screenshot: { icon: "🖼", subtitle: t("chord.action.screenshot.subtitle") },
    selection: { icon: "✂️", subtitle: t("chord.action.selection.subtitle") },
    clipboard_history: { icon: "📋", subtitle: t("chord.action.clipboard_history.subtitle") },
  };

  container.innerHTML = actions
    .map((a) => {
      const meta = CHORD_META[a.id] || { icon: "•", subtitle: "" };
      const rowClass = a.enabled ? "" : "is-disabled";
      const display = a.binding?.display || a.binding?.modifiers?.join("+") + "+" + (a.binding?.key || "");
      const subtitleHtml = meta.subtitle
        ? `<div class="action-subtitle">${escapeHtml(meta.subtitle)}</div>`
        : "";
      return `<div class="action-list-row ${rowClass}" data-chord-id="${escapeAttr(a.id)}">
        <div class="action-icon">${meta.icon}</div>
        <button type="button"
                class="chord-key-record"
                data-id="${escapeAttr(a.id)}"
                aria-label="${t("chord.key_input.label", { label: escapeAttr(a.label) })}">
        </button>
        <div class="action-info">
          <div class="action-title">${escapeHtml(a.label)}</div>
          ${subtitleHtml}
        </div>
        <label class="switch action-toggle">
          <input type="checkbox" class="chord-action-toggle" data-id="${escapeAttr(a.id)}" ${a.enabled ? "checked" : ""} />
          <span class="slider"></span>
        </label>
      </div>`;
    })
    .join("");

  // 回填每个按钮的当前快捷键显示，并把绑定挂到按钮上供保存时读取
  actions.forEach((a) => {
    const btn = container.querySelector(`.chord-key-record[data-id="${CSS.escape(a.id)}"]`);
    if (btn) {
      btn._binding = a.binding;
      renderBindingInto(btn, a.binding);
    }
  });

  bindEvents(container, actions);
}

function bindEvents(container, actions) {
  let isRecording = false;

  async function save() {
    const disabled = Array.from(container.querySelectorAll(".chord-action-toggle"))
      .filter((el) => !el.checked)
      .map((el) => el.dataset.id);

    const chordKeys = {};
    let hasInvalid = false;
    const seen = new Map();

    container.querySelectorAll(".chord-key-record").forEach((el) => {
      const id = el.dataset.id;
      const action = actions.find((a) => a.id === id);
      // 本次录制的新绑定优先，未录制则沿用后端返回的原始绑定
      const binding = el._binding || action?.binding;
      if (!binding || !binding.key) {
        hasInvalid = true;
        el.classList.add("is-invalid");
        return;
      }
      el.classList.remove("is-invalid");
      el.title = "";

      const canonical = [...binding.modifiers].sort().join("+") + "+" + binding.key;
      if (seen.has(canonical)) {
        hasInvalid = true;
        el.classList.add("is-invalid");
        container.querySelector(`.chord-key-record[data-id="${CSS.escape(seen.get(canonical))}"]`)?.classList.add("is-invalid");
        return;
      }
      seen.set(canonical, id);
      chordKeys[id] = binding;
    });

    if (hasInvalid) {
      console.warn("[chord] 存在非法或重复快捷键，跳过保存");
      return;
    }

    try {
      await saveConfig("chord_keys", chordKeys);
      await saveConfig("disabled_chord_actions", disabled);
    } catch (e) {
      console.error("save chord config failed:", e);
    }
  }

  container.querySelectorAll(".chord-action-toggle").forEach((el) => {
    el.addEventListener("change", (e) => {
      const row = e.target.closest(".action-list-row");
      if (row) row.classList.toggle("is-disabled", !e.target.checked);
      save();
    });
  });

  container.querySelectorAll(".chord-key-record").forEach((btn) => {
    btn.addEventListener("click", async (e) => {
      if (isRecording) return;
      const id = e.currentTarget.dataset.id;
      const action = actions.find((a) => a.id === id);
      isRecording = true;
      btn.classList.add("recording");
      const originalText = btn.innerHTML;
      btn.textContent = t("chord.key_input.recording");

      try {
        const binding = await recordKey();
        btn._binding = binding;
        renderBindingInto(btn, binding);
        await save();
      } catch (err) {
        console.error("record chord hotkey failed:", err);
        // 恢复显示
        btn.innerHTML = originalText;
      } finally {
        btn.classList.remove("recording");
        isRecording = false;
      }
    });
  });
}

/**
 * 录制单个快捷键。
 *
 * 优先用页面 keydown 事件（设置页本身有焦点时即可立即捕获，无需切到别的窗口）；
 * 若录制过程中窗口失焦（如用户 Alt+Tab 切走），则回退到后端全局 LL hook，保证
 * 在其它应用上按键也能被录到。
 */
function recordKey() {
  return new Promise((resolve, reject) => {
    let settled = false;
    let timer = null;
    let fallbackInvoked = false;

    const cleanup = () => {
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("blur", onBlur);
      clearTimeout(timer);
    };

    const finish = (binding) => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(binding);
    };

    const fail = (err) => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(err);
    };

    const startFallback = async () => {
      if (fallbackInvoked || settled) return;
      fallbackInvoked = true;
      cleanup();
      try {
        const result = await invoke("record_hotkey");
        const binding = {
          modifiers: result.modifiers.map(normalizeModifier),
          key: result.key.toLowerCase(),
          display: result.display,
        };
        binding.modifiers = sortModifiers(binding.modifiers);
        finish(binding);
      } catch (e) {
        fail(e);
      }
    };

    const onBlur = () => {
      // 窗口失焦：切到后端全局钩子兜底
      startFallback();
    };

    const onKey = (ev) => {
      if (ev.isComposing || ev.keyCode === 229) return; // IME 组字放行
      // 单独按下修饰键时不结束录制，等组合键的主键
      if (["Alt", "Control", "Shift", "Meta"].includes(ev.key)) return;

      ev.preventDefault();
      ev.stopPropagation();

      const modifiers = [];
      if (ev.altKey) modifiers.push("alt");
      if (ev.ctrlKey) modifiers.push("ctrl");
      if (ev.shiftKey) modifiers.push("shift");
      if (ev.metaKey) modifiers.push("meta");

      const key = ev.key.length === 1 ? ev.key.toLowerCase() : ev.key.toLowerCase();
      finish({
        modifiers: sortModifiers(modifiers),
        key,
        display: formatDisplay({ modifiers, key }),
      });
    };

    document.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", onBlur);
    timer = setTimeout(() => fail(new Error("recording timeout")), 10000);
  });
}

/** 把绑定渲染到按钮内（按钮清空后填入 kbd 组）。 */
function renderBindingInto(btn, binding) {
  if (!btn || !binding) return;
  btn.innerHTML = "";
  const display = binding.display || formatDisplay(binding);
  btn.appendChild(renderCombo(display));
  btn.title = t("chord.key_input.click_to_record");
}

/** 修饰键名归一化（与后端 ChordBinding 一致）。 */
function normalizeModifier(m) {
  const lower = String(m).toLowerCase();
  if (["lctrl", "rctrl", "ctrl"].includes(lower)) return "ctrl";
  if (["lalt", "ralt", "alt"].includes(lower)) return "alt";
  if (["lshift", "rshift", "shift"].includes(lower)) return "shift";
  if (["meta", "win", "cmd", "command"].includes(lower)) return "meta";
  return lower;
}

/** 固定修饰键顺序：Ctrl / Alt / Shift / Meta。 */
function sortModifiers(mods) {
  const order = ["ctrl", "alt", "shift", "meta"];
  return order.filter((o) => mods.includes(o));
}

/** 无 display 时兜底生成。 */
function formatDisplay(binding) {
  const parts = binding.modifiers.map((m) => {
    switch (m) {
      case "ctrl": return "Ctrl";
      case "alt": return "Alt";
      case "shift": return "Shift";
      case "meta": return "Win";
      default: return m;
    }
  });
  const key = String(binding.key).toUpperCase();
  parts.push(key);
  return parts.join("+");
}

/** HTML 转义 */
function escapeHtml(str) {
  const div = document.createElement("div");
  div.textContent = str;
  return div.innerHTML;
}

/** 属性转义 */
function escapeAttr(str) {
  return String(str).replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}
