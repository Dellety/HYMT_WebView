//! 后台桥接线程 —— 连接 egui UI 线程与 tokio 异步后端。
//!
//! 线程模型：
//! - 本模块在独立 std 线程里建一个 tokio runtime，阻塞消费 UI 发来的命令；
//! - UI → backend：`std::sync::mpsc::Sender<Command>`（UI 每次点击发一条）；
//! - backend → UI：`std::sync::mpsc::Sender<UiEvent>`（UI 每帧 try_recv 排空）；
//! - 引擎状态：`tokio::sync::watch`（LlamaManager 广播，UI 线程 `borrow()` 读最新值，
//!   不会错过中间态也不会阻塞）。
//!
//! 这样 UI 线程永不阻塞、不做异步；backend 线程串行处理命令，天然避免并发竞态。

use crate::config::AppConfig;
use crate::llama::{EngineStatus, LlamaManager};
use crate::translate::{Direction, TranslateResult};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

/// UI 发给 backend 的命令。
pub enum Command {
    /// 启动引擎
    StartEngine,
    /// 停止引擎
    StopEngine,
    /// 翻译文本（direction 字符串与旧 Tauri 版协议一致，由 Direction::parse 解析）
    Translate { text: String, direction: String },
}

/// backend 发给 UI 的事件（UI 每帧 try_recv 排空）。
pub enum UiEvent {
    /// 翻译成功
    TranslateDone(TranslateResult),
    /// 翻译失败（已格式化的错误信息）
    TranslateFailed(String),
    /// 引擎操作失败等需要提示的信息
    Notify(String),
}

/// UI 持有的 backend 句柄。
pub struct BackendHandle {
    /// 发送命令（可 clone）。
    pub cmd_tx: mpsc::Sender<Command>,
    /// 接收事件（每帧 try_recv 排空）。
    pub ui_rx: mpsc::Receiver<UiEvent>,
    /// 引擎状态（`borrow()` 读最新值，替代旧版的事件订阅）。
    pub status_rx: tokio::sync::watch::Receiver<EngineStatus>,
    /// 初始目标语言（来自 config.yaml 的 target_language）。
    pub initial_target_language: String,
}

/// 拉起 backend 线程并返回句柄。
pub fn spawn(cfg: AppConfig) -> BackendHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
    let (ui_tx, ui_rx) = mpsc::channel::<UiEvent>();
    let (status_tx, status_rx) = tokio::sync::watch::channel(EngineStatus::Stopped);
    let initial_target_language = cfg.target_language.clone();
    let auto_start = cfg.auto_start;

    std::thread::Builder::new()
        .name("backend".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    log::error!("创建 tokio runtime 失败: {e}");
                    let _ = ui_tx.send(UiEvent::Notify(format!("内部错误: {e}")));
                    return;
                }
            };

            let manager = Arc::new(LlamaManager::new(cfg, status_tx));

            // auto_start：延迟 500ms 启动引擎（等窗口先显示出来），与旧 Tauri 版行为一致。
            // 不阻塞命令循环：auto_start 失败不影响后续手动命令。
            if auto_start {
                let mgr = manager.clone();
                rt.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    if let Err(e) = mgr.start().await {
                        log::error!("自动启动引擎失败: {e}");
                    }
                });
            }

            // 命令循环：串行处理 UI 命令。cmd_tx 被 drop（窗口关闭）后退出。
            while let Ok(cmd) = cmd_rx.recv() {
                let mgr = manager.clone();
                let ui = ui_tx.clone();
                if let Err(e) = rt.block_on(handle_command(&mgr, &ui, cmd)) {
                    log::error!("处理命令失败: {e}");
                }
            }
            log::info!("backend 线程退出（UI 已关闭）");
            // 线程结束时 manager / runtime 依次 drop；
            // Child 带 kill_on_drop，Job Object 兜底，llama-server 不会残留。
        })
        .expect("启动 backend 线程失败");

    BackendHandle {
        cmd_tx,
        ui_rx,
        status_rx,
        initial_target_language,
    }
}

/// 处理单条命令（在 tokio runtime 上执行）。
async fn handle_command(
    mgr: &Arc<LlamaManager>,
    ui: &mpsc::Sender<UiEvent>,
    cmd: Command,
) -> Result<(), String> {
    match cmd {
        Command::StartEngine => {
            if let Err(e) = mgr.start().await {
                // 错误信息已经写入引擎状态（Error(msg)），这里不再重复推送
                log::warn!("启动引擎失败: {e}");
            }
            Ok(())
        }
        Command::StopEngine => {
            if let Err(e) = mgr.stop().await {
                let _ = ui.send(UiEvent::Notify(format!("停止引擎失败: {e}")));
            }
            Ok(())
        }
        Command::Translate { text, direction } => {
            let dir = Direction::parse(&direction);
            match mgr.translate(&text, dir).await {
                Ok(result) => {
                    let _ = ui.send(UiEvent::TranslateDone(result));
                }
                Err(e) => {
                    let _ = ui.send(UiEvent::TranslateFailed(e.to_string()));
                }
            }
            Ok(())
        }
    }
}
