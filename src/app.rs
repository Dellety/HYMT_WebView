//! 应用主体 —— eframe::App 实现：全部 UI 与交互状态。
//!
//! 布局对应旧 Svelte 版：
//! ```text
//! ┌──────────────────────────────────────────┐
//! │ ▪译 本地翻译器                    ─  ✕  │  ← 标题栏（拖动区）
//! ├──────────────────────────────────────────┤
//! │ ● 引擎就绪 [卸载引擎]   目标[自动▾] 📂 ⚙ │  ← 工具栏
//! ├────────────────────┬─────────────────────┤
//! │ 中文        [清空] │ English      [复制] │  ← 面板头
//! │   (输入框)         │   (结果框，只读)     │
//! │ 12 字符    [翻译]  │ 89 字符   耗时 1.2s │  ← 面板脚
//! ├────────────────────┴─────────────────────┤
//! │ 已识别：中文 → 英语   Enter 翻译 · Shift+Enter 换行 │ ← 状态栏
//! └──────────────────────────────────────────┘
//! ```
//!
//! 窗口宽 < 640 时进入紧凑模式（缩小间距/字号，隐藏次要文字），与旧版一致。

use crate::backend::{BackendHandle, Command, UiEvent};
use crate::config::SUPPORTED_LANGUAGES;
use crate::detect::{detect_language, direction_from_text, language_label, DetectedLang};
use crate::llama::EngineStatus;
use crate::translate::TranslateResult;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Key, Modifiers, PointerButton,
    ResizeDirection, Sense, Stroke, UiBuilder, ViewportCommand, pos2, vec2,
};
use eframe::epaint::MarginF32;
use std::time::{Duration, Instant};

// ===== 配色（对应旧版 Tailwind slate / blue / rose 系）=====
const BG: Color32 = Color32::from_rgb(0xf1, 0xf5, 0xf9); // slate-100
const PANEL_BG: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
const PANEL_HEADER_BG: Color32 = Color32::from_rgb(0xf8, 0xfa, 0xfc); // slate-50
const BORDER: Color32 = Color32::from_rgb(0xe2, 0xe8, 0xf0); // slate-200
const TEXT_MAIN: Color32 = Color32::from_rgb(0x33, 0x41, 0x55); // slate-700
const TEXT_SUB: Color32 = Color32::from_rgb(0x64, 0x74, 0x8b); // slate-500
const TEXT_HINT: Color32 = Color32::from_rgb(0x94, 0xa3, 0xb8); // slate-400
const BLUE: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6); // blue-500
const BLUE_DARK: Color32 = Color32::from_rgb(0x25, 0x63, 0xeb); // blue-600
const BLUE_DISABLED: Color32 = Color32::from_rgb(0x93, 0xc5, 0xfd); // blue-300
const ROSE: Color32 = Color32::from_rgb(0xf4, 0x3f, 0x5e); // rose-500
const ROSE_BG: Color32 = Color32::from_rgb(0xff, 0xf1, 0xf2); // rose-50
const ROSE_HOVER_BG: Color32 = Color32::from_rgb(0xff, 0xe4, 0xe6); // rose-100
const HOVER_BG: Color32 = Color32::from_rgb(0xf1, 0xf5, 0xf9); // slate-100
const BLUE_BG: Color32 = Color32::from_rgb(0xef, 0xf6, 0xff); // blue-50
const DOT_GRAY: Color32 = Color32::from_rgb(0x94, 0xa3, 0xb8); // slate-400
const DOT_AMBER: Color32 = Color32::from_rgb(0xfb, 0xbf, 0x24); // amber-400
const DOT_GREEN: Color32 = Color32::from_rgb(0x10, 0xb9, 0x81); // emerald-500

/// 慢启动判定：loading 超过 30 秒提示等待安全软件审核（与旧版 EngineControl 一致）。
const SLOW_START_AFTER: Duration = Duration::from_secs(30);

/// 关闭时等待引擎停止的兜底超时。超时后直接关窗（Job Object 会兜底清理子进程）。
const AWAIT_STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// IME 组合结束后的保护窗口：此窗口内的 Enter 视为输入法确认，不触发翻译。
const IME_GUARD: Duration = Duration::from_millis(300);

/// 划词热键在热键管理器中的 id。
const SEL_HOTKEY_ID: u32 = 1;

/// 窗口关闭流程状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseState {
    /// 无关闭流程
    None,
    /// 已发出 StopEngine，等状态变 Stopped 后真正关窗；deadline 超时兜底
    AwaitStop { deadline: Instant },
}

pub struct HyApp {
    backend: BackendHandle,
    /// config.yaml 的 force_kill_on_exit（决定关闭行为）
    force_kill_on_exit: bool,

    // ===== 翻译状态 =====
    source: String,
    result: String,
    error: Option<String>,
    translating: bool,
    translate_start: Option<Instant>,
    elapsed: Option<f64>,
    /// auto 模式下的输入语言检测结果；固定语言模式下恒为 None（每帧从 source 重算）
    source_lang: Option<DetectedLang>,
    /// 会话内目标语言覆盖（初始值来自 config.yaml；切换不写回 yaml，与旧版一致）
    target_language: String,
    /// 输入框是否有焦点（上一帧快照，供 Enter 消费判定）
    input_focused: bool,
    /// 最近一次 IME 组合/提交时间（IME 守卫）
    ime_active: Option<Instant>,

    // ===== 引擎状态 =====
    /// loading 开始时间（None = 非 loading）；>30s 切换慢启动提示
    loading_since: Option<Instant>,

    // ===== 反馈 =====
    /// 「已复制!」提示截止时间
    copied_until: Option<Instant>,
    /// 引擎操作错误等提示（内容 + 出现时间，6 秒后消失）
    notify: Option<(String, Instant)>,

    // ===== 关闭流程 =====
    close_state: CloseState,
    /// force_kill_on_exit=false 且引擎运行时的退出确认模态框
    show_exit_confirm: bool,

    // ===== 划词翻译 =====
    /// 热键桥接队列：桥接线程阻塞收事件 → 压入此队列并唤醒 egui，
    /// UI 每帧 drain。egui 事件驱动、无输入即休眠，靠它才能及时响应全局热键。
    hotkey_pending: std::sync::Arc<std::sync::Mutex<Vec<u32>>>,
    /// UIA 引擎（专用 STA 线程；clone 句柄给捕获线程用）
    uia: std::sync::Arc<crate::uia::Uia>,
    /// 划词捕获线程 → UI（在途时忽略新的划词触发）
    sel_rx: Option<std::sync::mpsc::Receiver<crate::selection::SelectionOutcome>>,
}

impl HyApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        backend: BackendHandle,
        force_kill_on_exit: bool,
        selection_hotkey: String,
    ) -> Self {
        // 亮色主题（旧版为纯亮色 UI）。
        // 必须先固定主题偏好再设置 visuals：egui 的样式按 Light/Dark 两份存储，
        // 只调 set_visuals 时系统深色主题事件会把当前主题切到 Dark，
        // 原生 widget（ComboBox 等）随之启用默认深色样式。
        cc.egui_ctx.set_theme(egui::Theme::Light);
        cc.egui_ctx.set_visuals(egui::Visuals::light());

        // 划词全局热键：空串禁用；注册失败仅提示（不阻断启动）
        let hotkey_pending = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let hotkey_notice = match selection_hotkey.trim() {
            "" => None,
            combo => {
                match crate::hotkey::Hotkeys::spawn(vec![(SEL_HOTKEY_ID, combo.to_string())]) {
                    Some((hk, results)) if results.first().copied().unwrap_or(false) => {
                        // 桥接线程：阻塞收热键事件 → 压队列 + 唤醒 egui。
                        // egui 无输入即休眠，不这样做热键事件会躺在 channel 里没人读。
                        let pending = hotkey_pending.clone();
                        let ctx_wake = cc.egui_ctx.clone();
                        std::thread::Builder::new()
                            .name("hotkey-bridge".into())
                            .spawn(move || loop {
                                match hk.blocking_recv() {
                                    Some(id) => {
                                        pending.lock().unwrap().push(id);
                                        ctx_wake.request_repaint();
                                    }
                                    None => break, // 热键线程退出（应用关闭）
                                }
                            })
                            .ok();
                        None
                    }
                    Some(_) => Some(format!(
                        "划词热键「{combo}」无法注册（组合键不合法或已被其它程序占用），请修改 config.yaml 的 selection_hotkey"
                    )),
                    None => {
                        log::warn!("热键线程启动失败，划词翻译不可用");
                        None
                    }
                }
            }
        };

        // UIA 引擎 + 预热：浏览器等的无障碍树是懒加载的，启动时空读一次，
        // 首次划词就不用付创建引擎/构建树的延迟
        let uia = std::sync::Arc::new(crate::uia::Uia::new());
        {
            let warm = uia.clone();
            std::thread::Builder::new()
                .name("uia-warmup".into())
                .spawn(move || {
                    std::thread::sleep(Duration::from_millis(500));
                    let _ = warm.read(Duration::from_secs(2));
                })
                .ok();
        }

        let initial_target_language = backend.initial_target_language.clone();
        let mut app = Self {
            backend,
            force_kill_on_exit,
            source: String::new(),
            result: String::new(),
            error: None,
            translating: false,
            translate_start: None,
            elapsed: None,
            source_lang: None,
            target_language: initial_target_language,
            input_focused: false,
            ime_active: None,
            loading_since: None,
            copied_until: None,
            notify: None,
            close_state: CloseState::None,
            show_exit_confirm: false,
            hotkey_pending,
            uia,
            sel_rx: None,
        };
        if let Some(msg) = hotkey_notice {
            app.notify = Some((msg, Instant::now()));
        }
        app
    }
}

impl eframe::App for HyApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // 0. 排空 backend 事件
        self.drain_backend_events();

        // 划词：热键按下 / 捕获完成的事件轮询
        self.poll_selection(&ctx);

        // 1. 引擎状态快照（watch::borrow 不阻塞）
        let status = self.backend.status_rx.borrow().clone();

        // 2. loading 时间跟踪（慢启动提示）+ 呼吸灯动画重绘驱动
        if matches!(status, EngineStatus::Loading) {
            if self.loading_since.is_none() {
                self.loading_since = Some(Instant::now());
            }
            ctx.request_repaint_after(Duration::from_millis(120));
        } else {
            self.loading_since = None;
        }

        // 3. 关闭流程推进：AwaitStop 完成（引擎已停 / 超时）→ 真正关窗
        if let CloseState::AwaitStop { deadline } = self.close_state {
            if !status.is_running() || Instant::now() >= deadline {
                log::info!("关闭流程完成（引擎已停止={}）", !status.is_running());
                self.close_state = CloseState::None;
                ui.send_viewport_cmd(ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }

        // 4. OS 级关闭请求（Alt+F4 / 任务栏关闭）拦截：需要清理引擎时先走清理流程
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested && self.close_state == CloseState::None {
            if status.is_running() {
                ui.send_viewport_cmd(ViewportCommand::CancelClose);
                log::info!("OS 关闭请求被拦截，进入引擎清理流程");
                self.begin_close_flow();
            }
            // 引擎未运行：放行，winit 自行关闭
        }

        // 5. IME 事件扫描（组合中/刚提交 → 守卫窗口内的 Enter 视为输入法确认）
        ctx.input(|i| {
            for e in &i.raw.events {
                if let egui::Event::Ime(ime) = e {
                    match ime {
                        egui::ImeEvent::Preedit { text, .. } if !text.is_empty() => {
                            self.ime_active = Some(Instant::now());
                        }
                        egui::ImeEvent::Commit(_) => {
                            self.ime_active = Some(Instant::now());
                        }
                        _ => {}
                    }
                }
            }
        });

        // 6. 消费输入框内的裸 Enter（Shift+Enter 不受影响，由 TextEdit 换行）。
        //    必须在渲染 TextEdit 之前消费，否则会先插入换行。
        let ime_guarded = self
            .ime_active
            .map(|t| t.elapsed() < IME_GUARD)
            .unwrap_or(false);
        let enter_pressed = self.input_focused
            && !ime_guarded
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        if enter_pressed && !self.translating {
            self.trigger_translate();
        }

        // 7. 派生状态每帧重算（immediate mode：不做脏标记）
        let is_fixed = self.target_language != "auto";
        self.source_lang = if is_fixed {
            None // 固定语言模式不检测输入语言（与旧版一致）
        } else {
            detect_language(&self.source)
        };

        // 8. 翻译中：周期性重绘以等待结果事件
        if self.translating {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        // 9. 过期状态清理
        if let Some((_, at)) = self.notify {
            if at.elapsed() > Duration::from_secs(6) {
                self.notify = None;
            }
        }
        if let Some(t) = self.copied_until {
            if Instant::now() >= t {
                self.copied_until = None;
            }
        }

        // 10. 布局渲染
        let compact = ui.max_rect().width() < 640.0;

        egui::Frame::new().fill(BG).show(ui, |ui| {
            let app_rect = ui.max_rect();
            ui.expand_to_include_rect(app_rect);

            let title_h = if compact { 28.0 } else { 36.0 };
            let toolbar_h = if compact { 28.0 } else { 34.0 };
            let status_h = if compact { 20.0 } else { 26.0 };
            let pad = if compact { 8.0 } else { 12.0 };
            let gap = if compact { 6.0 } else { 10.0 };

            // 标题栏
            let mut title_rect = app_rect;
            title_rect.max.y = title_rect.min.y + title_h;
            self.title_bar_ui(ui, title_rect, &status, compact);

            // 工具栏
            let mut toolbar_rect = app_rect;
            toolbar_rect.min.y = title_rect.max.y;
            toolbar_rect.max.y = toolbar_rect.min.y + toolbar_h;
            self.toolbar_ui(ui, toolbar_rect, &status, compact);

            // 底部状态栏
            let mut status_rect = app_rect;
            status_rect.min.y = status_rect.max.y - status_h;
            self.status_bar_ui(ui, status_rect, compact);

            // 翻译主体（双面板）
            let mut content_rect = app_rect;
            content_rect.min.y = toolbar_rect.max.y + gap;
            content_rect.max.y = status_rect.min.y - gap;
            content_rect.min.x += pad;
            content_rect.max.x -= pad;
            let mut content_ui = ui.new_child(UiBuilder::new().max_rect(content_rect));
            content_ui.columns(2, |cols| {
                self.input_panel(&mut cols[0], compact);
                self.output_panel(&mut cols[1], compact);
            });
        });

        // 11. 窗口边缘缩放热区（无边框窗口没有 OS 缩放边框，自绘 hit 区，
        //     按下时发 BeginResize 让 OS 接管缩放循环）。
        //     放在内容之后注册：热区位于最上层，6px 不遮挡可用控件。
        resize_handles(ui, ui.max_rect());

        // 12. 退出确认模态框（最上层渲染）
        if self.show_exit_confirm {
            self.exit_confirm_modal(&ctx);
        }
    }
}

impl HyApp {
    // ===== backend 事件 =====

    fn drain_backend_events(&mut self) {
        while let Ok(ev) = self.backend.ui_rx.try_recv() {
            match ev {
                UiEvent::TranslateDone(result) => {
                    self.translating = false;
                    if let Some(t0) = self.translate_start.take() {
                        self.elapsed = Some(t0.elapsed().as_secs_f64());
                    }
                    self.result = match result {
                        TranslateResult::Both { result_zh, result_en } => {
                            format!("【中文翻译】\n{result_zh}\n\n【English Translation】\n{result_en}")
                        }
                        TranslateResult::Single { result } => result,
                    };
                    self.error = None;
                }
                UiEvent::TranslateFailed(msg) => {
                    self.translating = false;
                    self.translate_start = None;
                    self.result.clear();
                    self.error = Some(msg);
                }
                UiEvent::Notify(msg) => {
                    self.notify = Some((msg, Instant::now()));
                }
            }
        }
    }

    // ===== 动作 =====

    /// 触发翻译（Enter 或按钮）。
    fn trigger_translate(&mut self) {
        let text = self.source.trim().to_string();
        if text.is_empty() {
            self.result.clear();
            self.error = Some("请先输入要翻译的文本".to_string());
            return;
        }
        let (direction, lang) = direction_from_text(&text, &self.target_language);
        self.source_lang = lang;
        self.translating = true;
        self.result.clear();
        self.error = None;
        self.elapsed = None;
        self.translate_start = Some(Instant::now());
        if let Err(e) = self.backend.cmd_tx.send(Command::Translate { text, direction }) {
            log::error!("发送翻译命令失败: {e}");
            self.translating = false;
            self.translate_start = None;
            self.error = Some("内部错误：backend 线程已退出".to_string());
        }
    }

    /// 引擎启/停切换（对应旧版 EngineControl.handleToggle）。
    fn toggle_engine(&mut self, status: &EngineStatus) {
        let cmd = match status {
            EngineStatus::Ready => Command::StopEngine,
            EngineStatus::Stopped | EngineStatus::Error(_) => Command::StartEngine,
            // loading 时按钮禁用，不会进这里
            EngineStatus::Loading => return,
        };
        if let Err(e) = self.backend.cmd_tx.send(cmd) {
            self.notify = Some((format!("发送引擎命令失败: {e}"), Instant::now()));
        }
    }

    /// 开始关闭流程：force_kill → AwaitStop；否则弹确认框。
    fn begin_close_flow(&mut self) {
        if self.force_kill_on_exit {
            if self.close_state == CloseState::None {
                let _ = self.backend.cmd_tx.send(Command::StopEngine);
                self.close_state = CloseState::AwaitStop {
                    deadline: Instant::now() + AWAIT_STOP_TIMEOUT,
                };
            }
        } else {
            self.show_exit_confirm = true;
        }
    }

    /// 退出确认模态框（对应旧版 TitleBar.svelte 的模态框）。
    fn exit_confirm_modal(&mut self, ctx: &egui::Context) {
        let modal = egui::Modal::new(Id::unique("exit_confirm")).show(ctx, |ui| {
            ui.set_width(280.0);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("确认退出？")
                    .size(14.0)
                    .strong()
                    .color(TEXT_MAIN),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("引擎正在运行，退出将停止引擎并释放显存/内存。")
                    .size(12.0)
                    .color(TEXT_SUB),
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let stop_btn = egui::Button::new(
                        egui::RichText::new("停止引擎并退出").size(12.0).color(Color32::WHITE),
                    )
                    .fill(ROSE);
                    if ui.add(stop_btn).clicked() {
                        let _ = self.backend.cmd_tx.send(Command::StopEngine);
                        self.show_exit_confirm = false;
                        self.close_state = CloseState::AwaitStop {
                            deadline: Instant::now() + AWAIT_STOP_TIMEOUT,
                        };
                    }
                    let cancel_btn = egui::Button::new(
                        egui::RichText::new("取消").size(12.0).color(TEXT_SUB),
                    );
                    if ui.add(cancel_btn).clicked() {
                        self.show_exit_confirm = false;
                    }
                });
            });
        });
        // 点遮罩 / Esc：取消（回到窗口，不退出）
        if modal.should_close() {
            self.show_exit_confirm = false;
        }
    }

    // ===== UI 区域 =====

    /// 标题栏：拖动区 + 应用名 + 最小化/关闭按钮。
    fn title_bar_ui(&mut self, ui: &mut egui::Ui, rect: egui::Rect, status: &EngineStatus, compact: bool) {
        // painter_at 返回独立的 Painter（持有值，不借用 ui），可安全跨 ui 可变调用存活
        let painter = ui.painter_at(rect);

        // 整条作为拖动区（双击切换最大化）
        let drag_resp = ui.interact(rect, Id::unique("title_bar"), Sense::click_and_drag());
        if drag_resp.double_clicked() {
            let is_max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
        }
        if drag_resp.drag_started_by(PointerButton::Primary) {
            ui.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        // 左侧：logo + 应用名
        let logo_size = if compact { 16.0 } else { 18.0 };
        let logo_rect = egui::Rect::from_min_size(
            rect.left_top()
                + vec2(if compact { 8.0 } else { 12.0 }, (rect.height() - logo_size) / 2.0),
            vec2(logo_size, logo_size),
        );
        painter.rect_filled(logo_rect, 4.0, BLUE);
        painter.text(
            logo_rect.center(),
            Align2::CENTER_CENTER,
            "译",
            FontId::proportional(logo_size * 0.55),
            Color32::WHITE,
        );
        if !compact {
            painter.text(
                logo_rect.right_center() + vec2(8.0, 0.0),
                Align2::LEFT_CENTER,
                "本地翻译器",
                FontId::proportional(12.0),
                TEXT_SUB,
            );
        }

        // 右侧窗口按钮（从右往左：✕ ─）
        let btn_w = if compact { 24.0 } else { 28.0 };
        let close_rect = egui::Rect::from_min_size(
            rect.right_top() + vec2(-btn_w - 4.0, (rect.height() - btn_w) / 2.0),
            vec2(btn_w, btn_w),
        );
        let min_rect = egui::Rect::from_min_size(
            rect.right_top() + vec2(-btn_w * 2.0 - 8.0, (rect.height() - btn_w) / 2.0),
            vec2(btn_w, btn_w),
        );

        // 关闭按钮：引擎运行时先走清理流程（对应旧版 handleClose）
        let close_resp = ui.interact(close_rect, Id::unique("btn_close"), Sense::click());
        if close_resp.clicked() && self.close_state == CloseState::None {
            if status.is_running() {
                self.begin_close_flow();
            } else {
                ui.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        paint_glyph_button(ui, close_rect, Glyph::Close, close_resp.hovered());

        let min_resp = ui.interact(min_rect, Id::unique("btn_min"), Sense::click());
        if min_resp.clicked() {
            ui.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        paint_glyph_button(ui, min_rect, Glyph::Minimize, min_resp.hovered());

        // 标题栏底线
        painter.line_segment(
            [
                rect.left_bottom() + vec2(0.0, 0.5),
                rect.right_bottom() + vec2(0.0, 0.5),
            ],
            Stroke::new(1.0, BORDER),
        );
    }

    /// 工具栏：引擎控制 + 目标语言 + 设置按钮。
    fn toolbar_ui(&mut self, ui: &mut egui::Ui, rect: egui::Rect, status: &EngineStatus, compact: bool) {
        let painter = ui.painter_at(rect);

        // 与标题栏之间的分隔线
        painter.line_segment(
            [rect.left_top() + vec2(0.0, 0.5), rect.right_top() + vec2(0.0, 0.5)],
            Stroke::new(1.0, BORDER),
        );

        let mut tb = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tb.add_space(if compact { 8.0 } else { 12.0 });

        // 状态指示灯
        let dot_color = match status {
            EngineStatus::Stopped => DOT_GRAY,
            EngineStatus::Loading => {
                // 呼吸灯：亮度随时间脉动
                let t = ui.input(|i| i.time) as f32;
                let a = 0.45 + 0.55 * (0.5 + 0.5 * (t * 3.0).sin());
                DOT_AMBER.gamma_multiply(a)
            }
            EngineStatus::Ready => DOT_GREEN,
            EngineStatus::Error(_) => ROSE,
        };
        let (dot_rect, _) = tb.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        painter.circle_filled(dot_rect.center(), 4.5, dot_color);

        // 状态文字（紧凑模式隐藏，仅靠指示灯 + 按钮 title 表达）
        if !compact {
            let slow_start = self
                .loading_since
                .map(|t| t.elapsed() > SLOW_START_AFTER)
                .unwrap_or(false);
            let status_text = match status {
                EngineStatus::Stopped => "引擎未运行",
                EngineStatus::Loading => {
                    if slow_start {
                        "正在等待系统审核…（首次启动可能需 10-20 分钟，请耐心等候）"
                    } else {
                        "正在启动引擎…"
                    }
                }
                EngineStatus::Ready => "引擎就绪",
                EngineStatus::Error(_) => "引擎异常",
            };
            let label = tb.label(egui::RichText::new(status_text).size(12.0).color(TEXT_SUB));
            if let EngineStatus::Error(msg) = status {
                label.on_hover_text(msg.as_str());
            }
        }
        tb.add_space(if compact { 6.0 } else { 10.0 });

        // 启动/卸载按钮
        let (btn_label, btn_fill, btn_text) = match status {
            EngineStatus::Stopped => ("启动引擎", BLUE_BG, BLUE_DARK),
            EngineStatus::Loading => ("启动中…", BLUE_DISABLED, Color32::WHITE),
            EngineStatus::Ready => ("卸载引擎", ROSE_BG, ROSE),
            EngineStatus::Error(_) => ("重启引擎", BLUE_BG, BLUE_DARK),
        };
        let btn = egui::Button::new(
            egui::RichText::new(btn_label)
                .size(if compact { 11.0 } else { 12.0 })
                .color(btn_text),
        )
        .fill(btn_fill)
        .stroke(Stroke::new(1.0, BORDER));
        let disabled = matches!(status, EngineStatus::Loading);
        let resp = tb.add_enabled(!disabled, btn);
        // 错误状态下悬停展示错误详情（on_hover_text 消费 Response，需要重新绑定）
        let resp = if let EngineStatus::Error(msg) = status {
            resp.on_hover_text(msg.as_str())
        } else {
            resp
        };
        if resp.clicked() {
            self.toggle_engine(status);
        }

        // 右侧：目标语言下拉 + 文件夹 + 设置（从右往左）
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        right.add_space(if compact { 8.0 } else { 12.0 });

        // 设置（齿轮）按钮
        if icon_button(&mut right, Id::unique("btn_config"), IconKind::Gear, "打开配置文件") {
            if let Err(e) = crate::sysopen::open_config() {
                self.notify = Some((e, Instant::now()));
            }
        }
        right.add_space(4.0);
        // 模型文件夹按钮
        if icon_button(&mut right, Id::unique("btn_models"), IconKind::Folder, "打开模型文件夹") {
            if let Err(e) = crate::sysopen::open_models_dir() {
                self.notify = Some((e, Instant::now()));
            }
        }
        right.add_space(4.0);
        // （划词翻译为全局热键触发，见 config.yaml selection_hotkey；
        // 没有工具栏按钮——点击按钮会把焦点抢到本窗口，划词就取不到目标程序的内容了）
        right.add_space(6.0);
        // 目标语言下拉（right_to_left 布局：先加的在最右。
        // 期望从左到右为「目标 [下拉] 📂 ⚙」，故添加顺序 ⚙→📂→下拉→标签）
        let combo_w = if compact { 76.0 } else { 92.0 };
        egui::ComboBox::from_id_salt("target_lang")
            .width(combo_w)
            .selected_text(language_label(&self.target_language))
            .show_ui(&mut right, |ui| {
                for lang in SUPPORTED_LANGUAGES {
                    ui.selectable_value(
                        &mut self.target_language,
                        (*lang).to_string(),
                        language_label(lang),
                    );
                }
            });
        if !compact {
            right.label(egui::RichText::new("目标").size(11.0).color(TEXT_HINT));
        }
    }

    /// 输入面板（左）。
    fn input_panel(&mut self, ui: &mut egui::Ui, compact: bool) {
        panel_frame(ui, |ui| {
            ui.set_min_size(ui.available_size());

            let header_h = if compact { 24.0 } else { 32.0 };
            let footer_h = if compact { 24.0 } else { 32.0 };
            let body_font = if compact { 12.0 } else { 14.0 };

            // 面板标签：固定模式「输入」；auto 模式按检测结果
            let label = if self.target_language != "auto" {
                "输入"
            } else {
                match self.source_lang {
                    Some(DetectedLang::Zh) => "中文",
                    Some(DetectedLang::NonZh) => "外文",
                    None => "输入文本",
                }
            };
            panel_header(ui, header_h, label, compact, |ui, compact| {
                if small_text_button(ui, "清空", compact) {
                    self.source.clear();
                    self.error = None;
                }
            });

            // 输入框（固定占满 header 与 footer 之间的空间，内容超出时内部滚动。
            // auto_shrink(false) 必须开：默认收缩到内容高度会让空内容时 footer 贴不到底部）
            let edit_h = ui.available_height() - footer_h;
            let edit_margin = if compact {
                MarginF32::symmetric(8.0, 6.0)
            } else {
                MarginF32::symmetric(12.0, 9.0)
            };
            egui::ScrollArea::vertical()
                .id_salt("input_scroll")
                .max_height(edit_h)
                .auto_shrink(false)
                .show(ui, |ui| {
                    // 注意：TextEdit 的 .frame() 与 .margin() 互斥（给了 frame 时 margin
                    // 被忽略），内边距必须写进 frame 的 inner_margin
                    let te = egui::TextEdit::multiline(&mut self.source)
                        .id_salt("input_edit")
                        .hint_text("在此输入文本，自动识别语言并翻译…")
                        .desired_width(f32::INFINITY)
                        .desired_rows(if compact { 10 } else { 16 })
                        .font(egui::FontSelection::FontId(FontId::proportional(body_font)))
                        .frame(egui::Frame::new().inner_margin(edit_margin))
                        .text_color(TEXT_MAIN);
                    let out = te.show(ui);
                    self.input_focused = out.response.has_focus();
                });

            // 面板脚：左字符数 + 右翻译按钮
            // （先取出局部值：左闭包不捕获 self，右闭包才能可变借用 self 调 trigger_translate）
            let source_count = self.source.chars().count();
            let translating = self.translating;
            panel_footer(
                ui,
                footer_h,
                compact,
                move |ui, compact| {
                    ui.label(
                        egui::RichText::new(format!("{source_count} 字符"))
                            .size(if compact { 9.0 } else { 11.0 })
                            .color(TEXT_HINT),
                    );
                },
                move |ui, compact| {
                    let btn_label = if translating { "翻译中…" } else { "翻译" };
                    let btn = egui::Button::new(
                        egui::RichText::new(btn_label)
                            .size(if compact { 11.0 } else { 13.0 })
                            .color(Color32::WHITE),
                    )
                    .fill(if translating { BLUE_DISABLED } else { BLUE });
                    if ui.add_enabled(!translating, btn).clicked() {
                        self.trigger_translate();
                    }
                },
            );
        });
    }

    /// 输出面板（右）。
    fn output_panel(&mut self, ui: &mut egui::Ui, compact: bool) {
        panel_frame(ui, |ui| {
            ui.set_min_size(ui.available_size());

            let header_h = if compact { 24.0 } else { 32.0 };
            let footer_h = if compact { 24.0 } else { 32.0 };
            let body_font = if compact { 12.0 } else { 14.0 };

            // 面板标签：固定模式显示目标语言；auto 模式按检测结果
            let label = if self.target_language != "auto" {
                self.target_language.as_str()
            } else {
                match self.source_lang {
                    Some(DetectedLang::Zh) => "English",
                    Some(DetectedLang::NonZh) => "中文 + English",
                    None => "翻译结果",
                }
            };
            let copied = self.copied_until.is_some();
            let has_result = !self.result.is_empty();
            panel_header(ui, header_h, label, compact, |ui, compact| {
                // 无结果时按钮置灰仍渲染（占位，与旧版 disabled 状态一致）
                let btn_label = if copied { "已复制!" } else { "复制" };
                if small_text_button_enabled(ui, btn_label, compact, has_result) && has_result {
                    ui.ctx().copy_text(self.result.clone());
                    self.copied_until = Some(Instant::now() + Duration::from_millis(1500));
                }
            });

            // 结果框（只读、可选中文本；空内容时显示提示/错误文案。同上固定占满）
            let edit_h = ui.available_height() - footer_h;
            let edit_margin = if compact {
                MarginF32::symmetric(8.0, 6.0)
            } else {
                MarginF32::symmetric(12.0, 9.0)
            };
            egui::ScrollArea::vertical()
                .id_salt("result_scroll")
                .max_height(edit_h)
                .auto_shrink(false)
                .show(ui, |ui| {
                    if self.result.is_empty() {
                        // 空状态：错误信息（红）或默认提示（灰）。
                        // 水平缩进与 TextEdit 内边距对齐（horizontal 布局中 add_space 为水平间距）
                        let (text, color) = match &self.error {
                            Some(e) => (e.as_str(), ROSE),
                            None => ("翻译结果将显示在这里", TEXT_HINT),
                        };
                        ui.add_space(if compact { 6.0 } else { 9.0 });
                        ui.horizontal(|ui| {
                            ui.add_space(if compact { 8.0 } else { 12.0 });
                            ui.label(egui::RichText::new(text).size(body_font).color(color));
                        });
                    } else {
                        // &str 缓冲 = 只读 + 可选中复制（内边距写进 frame，同上互斥规则）
                        let mut view: &str = self.result.as_str();
                        let te = egui::TextEdit::multiline(&mut view)
                            .id_salt("result_edit")
                            .desired_width(f32::INFINITY)
                            .desired_rows(if compact { 10 } else { 16 })
                            .font(egui::FontSelection::FontId(FontId::proportional(body_font)))
                            .frame(
                                egui::Frame::new()
                                    .fill(PANEL_HEADER_BG)
                                    .inner_margin(edit_margin),
                            )
                            .text_color(TEXT_MAIN);
                        te.show(ui);
                    }
                });

            // 面板脚：左字符数 + 右耗时
            panel_footer(
                ui,
                footer_h,
                compact,
                |ui, compact| {
                    let count = self.result.chars().count();
                    ui.label(
                        egui::RichText::new(format!("{count} 字符"))
                            .size(if compact { 9.0 } else { 11.0 })
                            .color(TEXT_HINT),
                    );
                },
                |ui, compact| {
                    if let Some(secs) = self.elapsed {
                        ui.label(
                            egui::RichText::new(format!("耗时 {secs:.1} 秒"))
                                .size(if compact { 9.0 } else { 11.0 })
                                .color(TEXT_HINT),
                        );
                    }
                },
            );
        });
    }

    /// 底部状态栏：检测信息 + 快捷键提示。
    fn status_bar_ui(&mut self, ui: &mut egui::Ui, rect: egui::Rect, compact: bool) {
        let painter = ui.painter();
        painter.line_segment(
            [
                rect.left_top() + vec2(0.0, 0.5),
                rect.right_top() + vec2(0.0, 0.5),
            ],
            Stroke::new(1.0, BORDER),
        );

        let mut sb = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        sb.add_space(if compact { 8.0 } else { 12.0 });

        // 左侧：notify 提示优先，否则检测信息
        let font_size = if compact { 10.0 } else { 12.0 };
        if let Some((msg, _)) = &self.notify {
            sb.label(egui::RichText::new(msg.as_str()).size(font_size).color(ROSE));
        } else {
            let detect_info = if self.target_language != "auto" {
                format!("目标语言：{}", language_label(&self.target_language))
            } else {
                match self.source_lang {
                    Some(DetectedLang::Zh) => "已识别：中文 → 英语".to_string(),
                    Some(DetectedLang::NonZh) => "已识别：外文 → 中文 & 英语".to_string(),
                    None => String::new(),
                }
            };
            sb.label(egui::RichText::new(detect_info).size(font_size).color(TEXT_SUB));
        }

        // 右侧：快捷键提示（紧凑模式隐藏）
        if !compact {
            let mut right = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            right.add_space(12.0);
            right.label(
                egui::RichText::new("Enter 翻译 · Shift+Enter 换行")
                    .size(12.0)
                    .color(TEXT_HINT),
            );
        }
    }
}

// ===== 通用小组件 =====

/// 窗口边缘缩放热区。
///
/// 无边框窗口（decorations:false）没有 OS 缩放边框，需自绘 hit 区：
/// 四边 6px + 四角 14px，悬停时切换对应方向缩放光标，
/// 按下时发 `ViewportCommand::BeginResize` 把后续拖拽交给 OS 处理。
fn resize_handles(ui: &mut egui::Ui, rect: egui::Rect) {
    const B: f32 = 8.0; // 边热区厚度（与 Windows 原生缩放边框相当）
    const C: f32 = 20.0; // 角热区边长

    // (矩形, 缩放方向, 光标)。角注册在后（更上层），命中角时优先生效；
    // 边矩形避开角区域，避免同一手势触发两条 BeginResize。
    let handles: [(egui::Rect, ResizeDirection, CursorIcon); 8] = [
        // 四边
        (
            egui::Rect::from_min_max(pos2(rect.left() + C, rect.top()), pos2(rect.right() - C, rect.top() + B)),
            ResizeDirection::North,
            CursorIcon::ResizeNorth,
        ),
        (
            egui::Rect::from_min_max(pos2(rect.left() + C, rect.bottom() - B), pos2(rect.right() - C, rect.bottom())),
            ResizeDirection::South,
            CursorIcon::ResizeSouth,
        ),
        (
            egui::Rect::from_min_max(pos2(rect.left(), rect.top() + C), pos2(rect.left() + B, rect.bottom() - C)),
            ResizeDirection::West,
            CursorIcon::ResizeWest,
        ),
        (
            egui::Rect::from_min_max(pos2(rect.right() - B, rect.top() + C), pos2(rect.right(), rect.bottom() - C)),
            ResizeDirection::East,
            CursorIcon::ResizeEast,
        ),
        // 四角
        (
            egui::Rect::from_min_size(rect.left_top(), vec2(C, C)),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNorthWest,
        ),
        (
            egui::Rect::from_min_size(pos2(rect.right() - C, rect.top()), vec2(C, C)),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNorthEast,
        ),
        (
            egui::Rect::from_min_size(pos2(rect.left(), rect.bottom() - C), vec2(C, C)),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeSouthWest,
        ),
        (
            egui::Rect::from_min_size(pos2(rect.right() - C, rect.bottom() - C), vec2(C, C)),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeSouthEast,
        ),
    ];

    let just_pressed = ui.input(|i| i.pointer.button_pressed(PointerButton::Primary));
    for (i, (r, dir, icon)) in handles.into_iter().enumerate() {
        let resp = ui.interact(r, Id::unique("resize_handle").with(i), Sense::click_and_drag());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(icon);
        }
        // 按下帧立即交给 OS 缩放循环（原生边缘行为）。
        // 不用 drag_started：它需要移动超过阈值才触发，快速按下时不会发生。
        if just_pressed && resp.hovered() {
            ui.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

/// 双面板容器 Frame。
fn panel_frame(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(PANEL_BG)
        .corner_radius(CornerRadius::same(6))
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(0.0)
        .show(ui, |ui| add(ui));
}

/// 面板头：底色 + 左标签 + 右侧按钮区。
fn panel_header(
    ui: &mut egui::Ui,
    height: f32,
    label: &str,
    compact: bool,
    right: impl FnOnce(&mut egui::Ui, bool),
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, PANEL_HEADER_BG);
    painter.line_segment(
        [
            rect.left_bottom() + vec2(0.0, 0.5),
            rect.right_bottom() + vec2(0.0, 0.5),
        ],
        Stroke::new(1.0, BORDER),
    );
    painter.text(
        rect.left_center() + vec2(if compact { 8.0 } else { 12.0 }, 0.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(if compact { 11.0 } else { 13.0 }),
        TEXT_SUB,
    );
    let mut header_btns = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    header_btns.add_space(if compact { 6.0 } else { 10.0 });
    right(&mut header_btns, compact);
}

/// 面板脚：顶部分隔线 + 左文案 + 右内容。
fn panel_footer(
    ui: &mut egui::Ui,
    height: f32,
    compact: bool,
    left: impl FnOnce(&mut egui::Ui, bool),
    right: impl FnOnce(&mut egui::Ui, bool),
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    painter.line_segment(
        [
            rect.left_top() + vec2(0.0, 0.5),
            rect.right_top() + vec2(0.0, 0.5),
        ],
        Stroke::new(1.0, BORDER),
    );

    let mut right_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    right_ui.add_space(if compact { 6.0 } else { 10.0 });
    right(&mut right_ui, compact);

    let mut left_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    left_ui.add_space(if compact { 8.0 } else { 12.0 });
    left(&mut left_ui, compact);
}

/// 面板头/脚的小号文字按钮（描边样式）。
fn small_text_button(ui: &mut egui::Ui, label: &str, compact: bool) -> bool {
    small_text_button_enabled(ui, label, compact, true)
}

/// 同上，但支持置灰（disabled 仍渲染占位，禁用点击）。
fn small_text_button_enabled(ui: &mut egui::Ui, label: &str, compact: bool, enabled: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(if compact { 10.0 } else { 12.0 })
            .color(if enabled { TEXT_SUB } else { TEXT_HINT }),
    )
    .fill(PANEL_BG)
    .stroke(Stroke::new(1.0, BORDER));
    ui.add_enabled(enabled, btn).clicked()
}

/// 工具栏图标按钮（手绘矢量图标，不依赖字体字形）。
/// `tip` 非空时悬停显示提示。返回是否被点击。
fn icon_button(ui: &mut egui::Ui, id: Id, kind: IconKind, tip: &str) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let resp = ui.interact(rect, id, Sense::click());
    paint_icon(ui, rect, kind, resp.hovered());
    let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    resp.clicked()
}

#[derive(Clone, Copy)]
enum IconKind {
    Folder,
    Gear,
}

/// 画图标按钮（hover 高亮 + 图形，hover 变蓝对应旧版 hover:text-blue-500）。
fn paint_icon(ui: &mut egui::Ui, rect: egui::Rect, kind: IconKind, hovered: bool) {
    let painter = ui.painter_at(rect);
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(4), HOVER_BG);
    }
    let c = if hovered { BLUE } else { TEXT_SUB };
    let center = rect.center();
    let s = 7.0; // 图标半尺寸
    let stroke = Stroke::new(1.4, c);
    match kind {
        IconKind::Folder => {
            // 文件夹：主体矩形 + 顶部折角标签
            let body_top = center.y - s * 0.35;
            let body = egui::Rect::from_min_size(
                pos2(center.x - s, body_top),
                vec2(s * 2.0, s * 1.35),
            );
            painter.rect(
                body,
                CornerRadius::same(2),
                Color32::TRANSPARENT,
                stroke,
                egui::StrokeKind::Outside,
            );
            // 折角标签：从主体左上角向右上延伸
            painter.line_segment(
                [pos2(center.x - s, body_top), pos2(center.x - s * 0.45, body_top)],
                stroke,
            );
            painter.line_segment(
                [pos2(center.x - s * 0.45, body_top), pos2(center.x - s * 0.15, center.y - s)],
                stroke,
            );
            painter.line_segment(
                [pos2(center.x - s * 0.15, center.y - s), pos2(center.x + s, center.y - s)],
                stroke,
            );
            painter.line_segment(
                [pos2(center.x + s, center.y - s), pos2(center.x + s, body_top)],
                stroke,
            );
        }
        IconKind::Gear => {
            // 齿轮：外圈圆 + 6 根辐条 + 中心孔
            painter.circle(center, s * 0.62, Color32::TRANSPARENT, stroke);
            painter.circle_filled(center, s * 0.22, c);
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::TAU / 6.0;
                let dir = vec2(a.cos(), a.sin());
                painter.line_segment([center + dir * (s * 0.62), center + dir * s], stroke);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Minimize,
    Close,
}

/// 窗口控制按钮（自绘 hover 背景 + 线条图形）。
fn paint_glyph_button(ui: &mut egui::Ui, rect: egui::Rect, glyph: Glyph, hovered: bool) {
    let painter = ui.painter_at(rect);
    if hovered {
        let bg = match glyph {
            Glyph::Close => ROSE_HOVER_BG,
            Glyph::Minimize => HOVER_BG,
        };
        painter.rect_filled(rect, CornerRadius::same(4), bg);
    }
    let c = match (glyph, hovered) {
        (Glyph::Close, true) => ROSE,
        _ => TEXT_SUB,
    };
    let stroke = Stroke::new(1.2, c);
    let m = 7.0; // 边距
    match glyph {
        Glyph::Minimize => {
            let y = rect.center().y;
            painter.line_segment([pos2(rect.left() + m, y), pos2(rect.right() - m, y)], stroke);
        }
        Glyph::Close => {
            painter.line_segment(
                [
                    pos2(rect.left() + m, rect.top() + m),
                    pos2(rect.right() - m, rect.bottom() - m),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(rect.right() - m, rect.top() + m),
                    pos2(rect.left() + m, rect.bottom() - m),
                ],
                stroke,
            );
        }
    }
}


// ===== 划词翻译 =====

impl HyApp {
    /// 每帧排空划词相关事件：热键按下、捕获完成。
    fn poll_selection(&mut self, ctx: &egui::Context) {
        // 热键触发（桥接线程已唤醒 repaint）
        let pressed = {
            let mut q = self.hotkey_pending.lock().unwrap();
            let ids: Vec<u32> = q.drain(..).collect();
            ids.contains(&SEL_HOTKEY_ID)
        };
        if pressed {
            self.begin_selection(ctx);
        }

        // 捕获完成 → 落地结果
        if self.sel_rx.is_some() {
            let mut done: Option<crate::selection::SelectionOutcome> = None;
            let mut lost = false;
            if let Some(rx) = &self.sel_rx {
                match rx.try_recv() {
                    Ok(outcome) => done = Some(outcome),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(_) => lost = true,
                }
            }
            if done.is_some() || lost {
                self.sel_rx = None;
                match done {
                    Some(outcome) => self.apply_selection_outcome(ctx, outcome),
                    None => self.notify = Some(("划词捕获线程异常退出".into(), Instant::now())),
                }
            } else {
                // 捕获在途（最坏约 1.2s）：周期重绘等结果
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    /// 触发划词：工作线程跑 UIA → 剪贴板兜底。在途时忽略重复触发。
    fn begin_selection(&mut self, ctx: &egui::Context) {
        if self.sel_rx.is_some() {
            return; // 上一次捕获还在进行
        }
        log::info!("划词: 触发捕获");
        let uia = self.uia.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.sel_rx = Some(rx);
        std::thread::Builder::new()
            .name("selection".into())
            .spawn(move || {
                let outcome = crate::selection::capture(&uia);
                let _ = tx.send(outcome);
            })
            .ok();
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// 捕获结果落地：文字 → 填入输入框自动翻译；其余 → 提示。
    /// 日志只记结果类型与字符数，永不记文本内容（隐私红线）。
    fn apply_selection_outcome(
        &mut self,
        ctx: &egui::Context,
        outcome: crate::selection::SelectionOutcome,
    ) {
        match outcome {
            crate::selection::SelectionOutcome::Text(text) => {
                log::info!("划词: 取得文本 chars={}", text.chars().count());
                self.source = text;
                self.trigger_translate();
                // 捕获发生在目标程序里，本窗口不在前台：带出结果
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            other => {
                let kind = match &other {
                    crate::selection::SelectionOutcome::Empty => "empty",
                    crate::selection::SelectionOutcome::Password => "password",
                    crate::selection::SelectionOutcome::Elevated => "elevated",
                    crate::selection::SelectionOutcome::Text(_) => "text",
                };
                log::info!("划词: 未取到文本 kind={kind}");
                if let Some(msg) = other.message() {
                    self.notify = Some((msg, Instant::now()));
                }
            }
        }
    }
}
