//! Chord 模式底层能力（0.8.5 §六）。
//!
//! **交互模型**：主窗 visible + 用户未开始交互（query 空 + 结果空）时，按用户自定义的
//! 组合键触发对应动作。前端 `keyboard.js` 监听 keydown，匹配配置的组合键后调用
//! `invoke("trigger_chord")`。后端只提供注册表 + 触发分派，**不碰 LL hook**。
//!
//! **四域约束**（0.8.4）：Chord 动作是 Execution 域消费者。真实动作（截图/划词/剪贴板）
//! 自行采集所需 Awareness（如划词调 selection 模块），参数注入必须显式
//! （`ExecArg::UserExplicit`），不能无脑抽 snapshot 重蹈 0.8.4 修掉的 bug。
//!
//! **i18n**（0.8.5.1 §6.6）：`label` 走 `LocalizableText`——registry 侧声明 zh/en
//! 双语，`list()` 按当前 UI 语言解析成字符串给前端；ChordAction 实现方（本 mod 的
//! StubAction / ClipboardHistoryAction）用 `LocalizableText::Localized` 双语字面量。

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use tauri::Emitter;

use crate::domain::plugin::LocalizableText;

/// Chord 触发后的窗口形态（决定前端如何切主窗形态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordSurface {
    /// 全屏截图覆盖
    Screenshot,
    /// 主窗缩成悬浮小球
    MiniBall,
    /// 主窗切面板形态（预留：未来 AI 面板等真需要独占屏幕的动作）
    /// **0.8.5 §6.4 之后无当前消费者**——C 剪贴板已改走 `Default` + fill-query。
    /// 保留变体以维持 surface 扩展位；trigger_chord command 层暂无分派。
    #[allow(dead_code)]
    Panel,
    /// 不变形，直接执行后按 execute 内部决定 UI 反馈（如 emit fill-query）
    Default,
}

impl ChordSurface {
    /// 序列化给前端的字符串标签。
    pub fn as_str(&self) -> &'static str {
        match self {
            ChordSurface::Screenshot => "screenshot",
            ChordSurface::MiniBall => "mini_ball",
            ChordSurface::Panel => "panel",
            ChordSurface::Default => "default",
        }
    }
}

/// Chord 快捷键绑定：修饰键 + 主键 + 显示文本。
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
pub struct ChordBinding {
    pub modifiers: Vec<String>,
    pub key: String,
    pub display: String,
}

impl ChordBinding {
    /// 构造并自动归一化修饰键、生成 display。
    pub fn new(modifiers: &[&str], key: &str) -> Self {
        let normalized_mods: Vec<String> = modifiers.iter().map(|m| normalize_modifier(m)).collect();
        // 去重并保持稳定顺序：Ctrl / Alt / Shift / Meta
        let modifiers = dedup_modifiers(&normalized_mods);
        let key = key.to_lowercase();
        let display = format_display(&modifiers, &key);
        Self {
            modifiers,
            key,
            display,
        }
    }

    pub fn with_alt(key: &str) -> Self {
        Self::new(&["alt"], key)
    }

    pub fn with_plain(key: &str) -> Self {
        Self::new(&[], key)
    }

    /// 用于匹配：忽略修饰键顺序，统一小写。
    pub fn canonical(&self) -> (Vec<String>, String) {
        (self.modifiers.clone(), self.key.to_lowercase())
    }
}

impl<'de> Deserialize<'de> for ChordBinding {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;

        // 兼容旧配置：值为单个字母字符串时，默认当作 Alt+该字母。
        if let Some(s) = value.as_str() {
            if !s.is_empty() {
                return Ok(ChordBinding::with_alt(s));
            }
        }

        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            modifiers: Vec<String>,
            key: String,
            #[serde(default)]
            display: String,
        }

        let raw = Raw::deserialize(value).map_err(serde::de::Error::custom)?;
        let binding = ChordBinding::new(&raw.modifiers.iter().map(|s| s.as_str()).collect::<Vec<_>>(), &raw.key);
        // 如果配置里已有 display，则保留；否则用 new() 生成的。
        if !raw.display.is_empty() {
            Ok(ChordBinding {
                modifiers: binding.modifiers,
                key: binding.key,
                display: raw.display,
            })
        } else {
            Ok(binding)
        }
    }
}

/// 把具体侧别修饰键归一化为通用名，便于跨前端/后端匹配。
fn normalize_modifier(m: &str) -> String {
    match m.to_lowercase().as_str() {
        "lctrl" | "rctrl" | "ctrl" => "ctrl".to_string(),
        "lalt" | "ralt" | "alt" => "alt".to_string(),
        "lshift" | "rshift" | "shift" => "shift".to_string(),
        "meta" | "win" | "cmd" | "command" => "meta".to_string(),
        _ => m.to_lowercase(),
    }
}

/// 去重并按固定顺序排列修饰键。
fn dedup_modifiers(mods: &[String]) -> Vec<String> {
    let order = ["ctrl", "alt", "shift", "meta"];
    order
        .iter()
        .filter(|&o| mods.iter().any(|m| m == *o))
        .map(|s| s.to_string())
        .collect()
}

/// 生成人类可读的组合键显示文本。
fn format_display(modifiers: &[String], key: &str) -> String {
    let mut parts: Vec<String> = modifiers
        .iter()
        .map(|m| match m.as_str() {
            "ctrl" => "Ctrl".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "meta" => "Win".to_string(),
            _ => m.clone(),
        })
        .collect();

    let key_display = match key {
        " " => "Space".to_string(),
        "arrowup" => "↑".to_string(),
        "arrowdown" => "↓".to_string(),
        "arrowleft" => "←".to_string(),
        "arrowright" => "→".to_string(),
        "escape" => "Esc".to_string(),
        "delete" => "Del".to_string(),
        "enter" => "Enter".to_string(),
        "backspace" => "Backspace".to_string(),
        "tab" => "Tab".to_string(),
        _ => {
            if key.starts_with('f') && key.len() <= 3 && key[1..].parse::<u8>().is_ok() {
                key.to_uppercase()
            } else {
                key.to_uppercase()
            }
        }
    };
    parts.push(key_display);
    parts.join("+")
}

/// Chord 动作契约（0.8.6 §8.1.1：`ChordAction: Action` supertrait）。
///
/// 在 `Action` trait 基础上扩展 Chord 特有属性（触发绑定 / 窗口形态 / 显示名）。
/// `execute` 统一走 `Action::execute`，返回 `ActionOutcome`（Emit / Nop 等）。
/// 实现方注册到 [`ChordRegistry`]，前端按完整组合键触发。
#[async_trait::async_trait]
pub trait ChordAction: crate::domain::execution::Action {
    /// 默认快捷键绑定。用户未覆盖时生效。
    fn default_binding(&self) -> ChordBinding;
    /// 显示名（走 `LocalizableText`——registry 声明 zh/en，`list()` 按 language 解析）。
    fn label(&self) -> &LocalizableText;
    /// 触发后的窗口形态。
    fn surface(&self) -> ChordSurface;
}

/// Chord 动作注册表。
pub struct ChordRegistry {
    actions: Vec<Arc<dyn ChordAction>>,
    /// 动作 id → 快捷键绑定覆盖映射。未覆盖的动作使用其默认绑定。
    /// 用 RwLock 支持启动后热更新（set_config 改键后立即生效，无需重启）。
    key_overrides: RwLock<HashMap<String, ChordBinding>>,
}

impl ChordRegistry {
    pub fn new() -> Self {
        Self {
            actions: Vec::new(),
            key_overrides: RwLock::new(HashMap::new()),
        }
    }

    /// 注册一个动作。
    pub fn register(&mut self, action: Arc<dyn ChordAction>) {
        let binding = self.resolve_binding(&action);
        tracing::debug!(id = action.id(), binding = %binding.display, "chord action registered");
        self.actions.push(action);
    }

    /// 设置用户自定义按键映射，覆盖动作默认绑定。
    pub fn set_key_overrides(&self, overrides: HashMap<String, ChordBinding>) {
        if let Ok(mut guard) = self.key_overrides.write() {
            *guard = overrides;
        }
    }

    /// 解析动作当前应使用的触发绑定：优先用户覆盖，否则用默认。
    fn resolve_binding(&self, action: &Arc<dyn ChordAction>) -> ChordBinding {
        self.key_overrides
            .read()
            .ok()
            .and_then(|m| m.get(action.id()).cloned())
            .unwrap_or_else(|| action.default_binding())
    }

    /// 列出所有动作元数据（供前端 Ghost overlay 提示层渲染）。
    ///
    /// - `disabled`:被 disable 的 action id 列表,命中即跳过
    /// - `language`:当前 UI 语言（`AppConfig.language`）,用于解析 `LocalizableText` 到字符串
    pub fn list(&self, disabled: &[String], language: &str) -> Vec<serde_json::Value> {
        self.actions
            .iter()
            .filter(|a| !disabled.iter().any(|d| d == a.id()))
            .map(|a| {
                let binding = self.resolve_binding(a);
                serde_json::json!({
                    "id": a.id(),
                    "binding": binding,
                    "label": a.label().resolve(language),
                    "surface": a.surface().as_str(),
                })
            })
            .collect()
    }

    /// 列出所有动作 + 各自 enabled 状态（供设置页展示所有可开关的 Chord）。
    /// 与 `list` 的区别:不过滤 disabled,而是把 disabled 状态作为 `enabled` 字段返回。
    pub fn list_all(&self, disabled: &[String], language: &str) -> Vec<serde_json::Value> {
        self.actions
            .iter()
            .map(|a| {
                let is_enabled = !disabled.iter().any(|d| d == a.id());
                let binding = self.resolve_binding(a);
                serde_json::json!({
                    "id": a.id(),
                    "binding": binding,
                    "label": a.label().resolve(language),
                    "surface": a.surface().as_str(),
                    "enabled": is_enabled,
                })
            })
            .collect()
    }

    /// 按完整绑定查找已注册动作的 id（无关 disabled 状态）。
    ///
    /// 供 command 层做 disabled 门禁——先查 id → 再对比 DB 里的 disabled 列表。
    /// registry 本身不持 disabled 状态，保持"注册/分派"单一职责。
    pub fn action_id_for_binding(&self, binding: &ChordBinding) -> Option<&str> {
        let (mods, key) = binding.canonical();
        self.actions
            .iter()
            .find(|a| {
                let b = self.resolve_binding(a);
                let (a_mods, a_key) = b.canonical();
                a_key == key && a_mods == mods
            })
            .map(|a| a.id())
    }

    /// 按动作 id 触发对应 Chord 动作（供全局热键直接调用，无需主窗焦点）。
    ///
    /// 0.8.6 重构：统一走 `Action::execute` 返回 `ActionOutcome`，
    /// registry 层按 outcome 分派副作用（Emit → emit 事件）。
    pub async fn trigger_by_id(
        &self,
        action_id: &str,
        app: &tauri::AppHandle,
    ) -> Result<ChordSurface, String> {
        let action = self
            .actions
            .iter()
            .find(|a| a.id() == action_id)
            .ok_or_else(|| format!("未注册的 chord action: {}", action_id))?;
        let surface = action.surface();
        let resolved = self.resolve_binding(action);
        tracing::info!(id = action_id, binding = %resolved.display, surface = ?surface, "chord trigger");

        let cx = crate::domain::execution::ActionContext::new(app, None);
        let outcome = action.execute(&cx).await.map_err(|e| e.to_string())?;
        // 按 outcome 分派副作用
        match outcome {
            crate::domain::execution::ActionOutcome::Copy { text, .. } => {
                // Chord 动作的 Copy：当前无 Chord action 产出此变体（预留 0.9）。
                // 真正的剪贴板写入由 command 层或 SearchService::search 的 Copy 路径处理。
                tracing::debug!(len = text.len(), "chord action Copy outcome（当前未消费）");
            }
            crate::domain::execution::ActionOutcome::Emit { event, payload } => {
                app.emit(&event, payload).map_err(|e| e.to_string())?;
            }
            crate::domain::execution::ActionOutcome::Open { path } => {
                if let Err(e) = open::that(&path) {
                    tracing::error!(error = %e, %path, "chord action 打开路径失败");
                }
            }
            crate::domain::execution::ActionOutcome::Nop => {}
        }
        Ok(surface)
    }

    /// 按完整绑定触发对应动作，返回动作的 surface（供 command 层决定显示哪个窗口）。
    /// 未注册 → Err（前端会 log，不弹窗）。
    pub async fn trigger(
        &self,
        binding: &ChordBinding,
        app: &tauri::AppHandle,
    ) -> Result<ChordSurface, String> {
        let action_id = self
            .actions
            .iter()
            .find(|a| {
                let b = self.resolve_binding(a);
                let (a_mods, a_key) = b.canonical();
                let (mods, key) = binding.canonical();
                a_key == key && a_mods == mods
            })
            .map(|a| a.id())
            .ok_or_else(|| format!("未注册的 chord 绑定: {}", binding.display))?;
        self.trigger_by_id(action_id, app).await
    }
}

impl Default for ChordRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ── stub 动作（0.8.5 骨架占位，#10 截图落地时替换）─────────────────────────────

struct StubAction {
    id: &'static str,
    binding: ChordBinding,
    label: LocalizableText,
    surface: ChordSurface,
}

#[async_trait::async_trait]
impl crate::domain::execution::Action for StubAction {
    fn id(&self) -> &str {
        self.id
    }
    fn title(&self) -> &LocalizableText {
        &self.label
    }
    fn subtitle(&self) -> &LocalizableText {
        &self.label // stub: subtitle 同 title
    }
    /// 0.9.0 §3.3 铁则:Chord 动作显式覆盖 schema.
    /// Stub 未落地——description 标"stub"给 AI 看得清楚,免误调用
    fn schema(&self) -> crate::domain::execution::ActionSchema {
        crate::domain::execution::ActionSchema::empty(
            self.id,
            "Chord stub action (not yet implemented)",
        )
    }
    /// Stub 无副作用——Safe
    fn danger_class(&self) -> crate::domain::execution::DangerClass {
        crate::domain::execution::DangerClass::Safe
    }
    async fn execute(&self, _cx: &crate::domain::execution::ActionContext<'_>) -> Result<crate::domain::execution::ActionOutcome, crate::domain::execution::ExecError> {
        tracing::info!(id = self.id, "chord stub action（待 #10 实现）");
        Ok(crate::domain::execution::ActionOutcome::Nop)
    }
}

#[async_trait::async_trait]
impl ChordAction for StubAction {
    fn default_binding(&self) -> ChordBinding {
        self.binding.clone()
    }
    fn label(&self) -> &LocalizableText {
        &self.label
    }
    fn surface(&self) -> ChordSurface {
        self.surface
    }
}

/// LocalizableText 便捷构造:zh/en 双语。
fn bilingual(zh: &str, en: &str) -> LocalizableText {
    let mut map = std::collections::HashMap::new();
    map.insert("zh".to_string(), zh.to_string());
    map.insert("en".to_string(), en.to_string());
    LocalizableText::Localized(map)
}

/// 构建默认 ChordRegistry（注册第一批动作）。
/// - A 区域截图（0.8.7：ScreenshotAction 真实实现）
/// - Q 划词翻译（MiniBall surface）
/// - C 剪贴板历史（0.8.5 §6.4）
pub fn build_default_registry() -> ChordRegistry {
    let mut reg = ChordRegistry::new();
    reg.register(Arc::new(ScreenshotAction {
        label: bilingual("区域截图", "Screenshot"),
    }));
    reg.register(Arc::new(StubAction {
        id: "selection",
        binding: ChordBinding::with_plain("q"),
        label: bilingual("划词翻译", "Selection translate"),
        surface: ChordSurface::MiniBall,
    }));
    reg.register(Arc::new(ClipboardHistoryAction {
        label: bilingual("剪贴板历史", "Clipboard history"),
    }));
    reg
}

/// A 区域截图（0.8.7 §九）。
///
/// **执行时序**（防"截到自己"竞态）：
/// 1. 隐藏主窗 → sleep 80ms 让 DWM 合成完成
/// 2. `begin_session` 截取虚拟屏幕存进 SESSION（此刻桌面已无 blink 窗口）
/// 3. `show_screenshot_overlay(meta)` 建 overlay + SetWindowPos 按物理像素定位
/// 4. overlay 前端拉 `blink-screenshot://capture` → 只读 SESSION → 拖选 → capture_region 落地
struct ScreenshotAction {
    label: LocalizableText,
}

#[async_trait::async_trait]
impl crate::domain::execution::Action for ScreenshotAction {
    fn id(&self) -> &str {
        "screenshot"
    }
    fn title(&self) -> &LocalizableText {
        &self.label
    }
    fn subtitle(&self) -> &LocalizableText {
        &self.label
    }
    /// 0.9.0 §3.3 铁则:Chord 动作显式覆盖 schema
    fn schema(&self) -> crate::domain::execution::ActionSchema {
        crate::domain::execution::ActionSchema::empty(
            "screenshot",
            "Capture a region of the screen (A chord). Interactive—no arguments.",
        )
    }
    /// 截图只读屏幕像素,不改文件系统——Safe
    fn danger_class(&self) -> crate::domain::execution::DangerClass {
        crate::domain::execution::DangerClass::Safe
    }
    async fn execute(&self, cx: &crate::domain::execution::ActionContext<'_>) -> Result<crate::domain::execution::ActionOutcome, crate::domain::execution::ExecError> {
        let t0 = std::time::Instant::now();

        // 1. 隐藏主窗——走 cloak 路径（无 Win11 fade 动画，瞬间从桌面消失）
        crate::infra::platform::window::hide_for_screenshot(cx.app_handle);

        // 2. 等 DWM 完成一次不含主窗的新合成（DwmFlush + IsVisible 轮询，通常 <20ms）
        let app_handle = cx.app_handle.clone();
        tokio::task::spawn_blocking(move || {
            crate::infra::platform::window::wait_frame_after_hide(&app_handle);
        })
        .await
        .ok();

        // 3. 截屏存 SESSION（此刻桌面上没有 blink，BitBlt 不会拍到自己）。
        //    Win32 阻塞调用（BitBlt + GetDIBits 合计 ~50-100ms 全屏）—— 走 spawn_blocking
        //    避免挤占 tokio worker。
        let meta = tokio::task::spawn_blocking(crate::infra::platform::screenshot::begin_session)
            .await
            .map_err(|e| crate::domain::execution::ExecError::Runtime(format!("截屏 task 崩溃: {e}")))?
            .map_err(|e| {
                // 截屏失败也要撤销 cloak,避免主窗永远隐形
                crate::infra::platform::window::unhide_after_screenshot(cx.app_handle);
                crate::domain::execution::ExecError::Runtime(e)
            })?;

        // 4. 撤销 cloak（主窗保持 hidden 状态，只是解除 DWM 雾化标志）——放在建 overlay
        //    之前：万一建 overlay 失败也不会残留 cloak；主窗不 show 用户看不到差别
        crate::infra::platform::window::unhide_after_screenshot(cx.app_handle);

        // 5. 建 overlay + 按 meta 精确定位（物理像素）
        crate::infra::platform::window::show_screenshot_overlay(cx.app_handle, meta)
            .map_err(|e| {
                crate::infra::platform::screenshot::end_session();
                crate::domain::execution::ExecError::Runtime(e)
            })?;
        tracing::info!(total_ms = t0.elapsed().as_millis() as u64, "screenshot overlay 已就绪");
        Ok(crate::domain::execution::ActionOutcome::Nop)
    }
}

#[async_trait::async_trait]
impl ChordAction for ScreenshotAction {
    fn default_binding(&self) -> ChordBinding {
        ChordBinding::with_plain("a")
    }
    fn label(&self) -> &LocalizableText {
        &self.label
    }
    fn surface(&self) -> ChordSurface {
        ChordSurface::Screenshot
    }
}

/// C 剪贴板历史（0.8.5 §6.4 定位反思后重构）。
///
/// **策略**：Chord 只提供快捷键直达能力，不新造独占 UI。execute 里：
/// 1. `window::invoke(app)` — 主窗 show + 焦点
/// 2. 返回 `ActionOutcome::Emit { event: "blink://chord-fill-query" }` — 前端填搜索框 + dispatch input
/// 3. 后续走 ClipboardEngine 常规召回链，激活时 SearchAction::Copy + record_clipboard_hit
///
/// surface = Default —— 不切窗口形态、不 emit chord-panel（Panel 变体已 deprecated）。
struct ClipboardHistoryAction {
    label: LocalizableText,
}

#[async_trait::async_trait]
impl crate::domain::execution::Action for ClipboardHistoryAction {
    fn id(&self) -> &str {
        "clipboard_history"
    }
    fn title(&self) -> &LocalizableText {
        &self.label
    }
    fn subtitle(&self) -> &LocalizableText {
        &self.label
    }
    /// 0.9.0 §3.3 铁则:Chord 动作显式覆盖 schema
    fn schema(&self) -> crate::domain::execution::ActionSchema {
        crate::domain::execution::ActionSchema::empty(
            "clipboard_history",
            "Open the clipboard history browser (C chord). No arguments—fills the main search box.",
        )
    }
    /// 剪贴板浏览只读——Safe
    fn danger_class(&self) -> crate::domain::execution::DangerClass {
        crate::domain::execution::DangerClass::Safe
    }
    async fn execute(&self, cx: &crate::domain::execution::ActionContext<'_>) -> Result<crate::domain::execution::ActionOutcome, crate::domain::execution::ExecError> {
        // 主窗 show + 焦点（同步）
        crate::infra::platform::window::invoke(cx.app_handle);
        // 返回 Emit outcome，由 ChordRegistry::trigger 负责实际 emit
        Ok(crate::domain::execution::ActionOutcome::Emit {
            event: "blink://chord-fill-query".to_string(),
            payload: serde_json::Value::String("剪贴板 ".to_string()),
        })
    }
}

#[async_trait::async_trait]
impl ChordAction for ClipboardHistoryAction {
    fn default_binding(&self) -> ChordBinding {
        ChordBinding::with_plain("c")
    }
    fn label(&self) -> &LocalizableText {
        &self.label
    }
    fn surface(&self) -> ChordSurface {
        ChordSurface::Default
    }
}
