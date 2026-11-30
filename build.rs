//! 构建脚本 —— Windows 下把应用图标嵌入 exe 资源段。
//!
//! 原 Tauri 构建由 tauri.conf.json 的 bundle.icon 完成这件事；
//! 迁移到纯 cargo 后改用 winresource 手动嵌入，
//! 否则 hymt-translator.exe 在资源管理器/任务栏显示默认文件图标。

fn main() {
    // 仅 Windows 目标需要；非 Windows 交叉编译时跳过（winresource 需要 windres）
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        winresource::WindowsResource::new()
            .set_icon("icons/icon.ico")
            .compile()
            .expect("嵌入图标资源失败");
    }
}
