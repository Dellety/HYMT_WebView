//! 单实例保护 —— 替代旧版的 tauri-plugin-single-instance。
//!
//! Windows：进程启动时创建命名互斥量 `Local\HYMTTranslator`；
//! 若已存在（ERROR_ALREADY_EXISTS），说明已有实例在运行：
//! 找到已有窗口 → 还原并置前 → 本进程退出。
//!
//! macOS / Linux：暂未实现（正常使用场景极少同时开两个实例），
//! 直接放行，后续有需要再补 socket 文件方案。

#[cfg(windows)]
pub fn ensure_single_instance() {
    use std::sync::atomic::{AtomicPtr, Ordering};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    // 互斥量句柄需要保持到进程结束（句柄关闭后若无人持有，内核会销毁互斥量）。
    // HANDLE 不是 Send/Sync，用 AtomicPtr 持有原始指针（与 platform/win.rs 相同的手法）。
    static MUTEX_HANDLE: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

    let name = w!("Local\\HYMTTranslator");
    let handle = unsafe { CreateMutexW(None, false, name) };
    if let Ok(h) = handle {
        MUTEX_HANDLE.store(h.0, Ordering::Release);
    }

    // 已有实例在运行：还原 + 置前已有窗口，然后退出
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_exists {
        log::info!("检测到已有实例运行，激活已有窗口后退出");
        let title = w!("本地翻译器");
        unsafe {
            // class name 传 null，按窗口标题查找（with_title 设置的标题）
            let hwnd = FindWindowW(PCWSTR::null(), title);
            if let Ok(hwnd) = hwnd {
                if !hwnd.is_invalid() && hwnd != HWND::default() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
        std::process::exit(0);
    }
}

#[cfg(not(windows))]
pub fn ensure_single_instance() {
    // 非 Windows 暂不实现单实例（见模块注释）
}
