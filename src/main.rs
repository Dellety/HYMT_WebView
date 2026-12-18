//! HYMT Translator —— Rust 原生 egui 桌面应用入口。
//!
//! 启动流程：
//! 1. 初始化日志（文件 + stderr）
//! 2. 单实例检查（Windows：二次启动激活已有窗口后退出）
//! 3. 用户资源目录就绪（首次启动写默认 config.yaml / models/）
//! 4. 加载配置
//! 5. 拉起 backend 线程（tokio runtime + LlamaManager）
//! 6. eframe 运行 UI

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![cfg_attr(all(windows, debug_assertions), windows_subsystem = "console")]

mod app;
mod backend;
mod clipboard;
mod config;
mod detect;
mod hotkey;
mod llama;
mod logging;
mod platform;
mod selection;
mod single_instance;
mod sysopen;
mod translate;
mod uia;

use eframe::egui;

fn main() -> eframe::Result {
    // 1. 日志：release GUI 无控制台，靠文件日志诊断目标机问题
    logging::init();

    // 2. 单实例：已有实例运行时聚焦它并退出
    single_instance::ensure_single_instance();

    // 3. 保障用户资源目录就绪（macOS: ~/Library/Application Support/HYMTTranslator）
    //    首次启动写入默认 config.yaml、创建 models/。
    if let Err(e) = config::ensure_user_resources() {
        log::error!("初始化用户资源目录失败: {e}");
        // 不致命：降级走默认配置
    }

    // 4. 加载配置
    let cfg = config::load_config();
    let force_kill_on_exit = cfg.force_kill_on_exit;
    let selection_hotkey = cfg.selection_hotkey.clone();

    // 5. backend 线程（进程管理 + 翻译请求）
    let backend = backend::spawn(cfg);

    // 6. 窗口：无边框紧凑界面（与旧版 Tauri decorations:false 一致）
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("本地翻译器")
        .with_inner_size([1000.0, 640.0])
        .with_min_inner_size([500.0, 360.0])
        .with_decorations(false);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "HYMT Translator",
        options,
        Box::new(move |cc| Ok(Box::new(app::HyApp::new(cc, backend, force_kill_on_exit, selection_hotkey)))),
    )
}

/// 加载窗口/任务栏图标（编译期嵌入 icons/128x128.png）。
fn load_window_icon() -> Option<egui::IconData> {
    let png = include_bytes!("../icons/128x128.png");
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        width,
        height,
        rgba: img.into_raw(),
    })
}
