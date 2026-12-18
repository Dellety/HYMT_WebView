//! 划词捕获编排 —— UI Automation 优先，剪贴板兜底（仅 Windows 完整实现）。
//!
//! 流程（移植自 Orbit 的 capture/keys 层，去掉用不到的指针探测与回填）：
//! 1. 前台进程不可读（OpenProcess 被拒）→ 以管理员运行，UIPI 隔离，拒绝并提示；
//! 2. 焦点是密码框（状态未知也视为密码框）→ 拒绝；
//! 3. UIA 读焦点控件 TextPattern 选中文字（不碰剪贴板，超时 400ms）；
//! 4. 兜底：等热键松开 → 逐格式快照剪贴板 → 清空 → 模拟 Ctrl+C → 轮询 600ms → 还原剪贴板。
//!
//! 模拟 Ctrl+C 前用哑键 0xE8 释放 Alt/Shift：Alt 弹起会触发菜单 KeyTips，
//! 把 Ctrl+C 吞掉（记事本实测行为，Orbit 同款处理）。

#[cfg(windows)]
mod imp {
    use crate::clipboard;
    use crate::uia::Uia;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    /// 等用户松开热键组合，再发 Ctrl+C（否则残留的修饰键会干扰目标程序）。
    pub const CHORD_RELEASE: Duration = Duration::from_millis(150);
    /// UIA 读不到（慢程序/无障碍树懒加载）转剪贴板兜底的时限。
    const UIA_TIMEOUT: Duration = Duration::from_millis(400);
    /// Ctrl+C 后等待目标程序写剪贴板的时限。
    const CAPTURE_TIMEOUT: Duration = Duration::from_millis(600);
    /// 剪贴板轮询间隔。
    const POLL: Duration = Duration::from_millis(25);

    /// 划词捕获结果。
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum SelectionOutcome {
        Text(String),
        /// UIA 与剪贴板都没取到（目标无选中/不支持复制）
        Empty,
        /// 焦点是密码框（或状态未知），拒绝读取
        Password,
        /// 前台程序以管理员运行，UIPI 隔离读不到
        Elevated,
    }

    impl SelectionOutcome {
        /// 非 Text 结果给 UI 的提示文案；Text 返回 None。
        pub fn message(&self) -> Option<String> {
            match self {
                SelectionOutcome::Text(_) => None,
                SelectionOutcome::Empty => Some(
                    "未取到选中的文本：请先在目标程序里选中文字，再按划词热键（目标程序需支持复制）"
                        .into(),
                ),
                SelectionOutcome::Password => {
                    Some("焦点在密码框，划词翻译不会读取密码".into())
                }
                SelectionOutcome::Elevated => Some(
                    "目标程序以管理员权限运行，系统隔离机制禁止读取其内容（以管理员身份重启本应用才能支持）"
                        .into(),
                ),
            }
        }
    }

    /// 取当前焦点程序的选中文字。阻塞（最坏约 1.2s），放工作线程调用。
    pub fn capture(uia: &Uia) -> SelectionOutcome {
        if foreground_unreadable() {
            return SelectionOutcome::Elevated;
        }
        if uia.password_focused() {
            return SelectionOutcome::Password;
        }
        let read = uia.read(UIA_TIMEOUT);
        if !read.trim().is_empty() {
            return SelectionOutcome::Text(read);
        }
        // 剪贴板兜底：清空 → Ctrl+C → 轮询 → 还原
        std::thread::sleep(CHORD_RELEASE);
        let saved = clipboard::snapshot();
        clipboard::clear();
        send_copy();
        let deadline = Instant::now() + CAPTURE_TIMEOUT;
        let mut out = None;
        while Instant::now() < deadline {
            if let Some(t) = clipboard::read_text() {
                out = Some(t);
                break;
            }
            std::thread::sleep(POLL);
        }
        clipboard::restore(&saved);
        match out {
            Some(t) => SelectionOutcome::Text(t),
            None => SelectionOutcome::Empty,
        }
    }

    /// 前台窗口所属进程是否不可读（管理员/受保护进程）。
    /// 判据与 Orbit 一致：打不开 PROCESS_QUERY_INFORMATION | PROCESS_VM_READ 即不可读。
    fn foreground_unreadable() -> bool {
        // SAFETY: 只读查询；进程句柄在返回前关闭。
        unsafe {
            let h = GetForegroundWindow();
            if h.0.is_null() {
                return true;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == 0 {
                return true;
            }
            match OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) {
                Ok(p) => {
                    let _ = CloseHandle(p);
                    false
                }
                Err(_) => true,
            }
        }
    }

    fn key_input(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    ..Default::default()
                },
            },
        }
    }

    fn send(events: &[INPUT]) {
        // SAFETY: 完整初始化的 INPUT 切片。
        unsafe { SendInput(events, std::mem::size_of::<INPUT>() as i32) };
    }

    fn is_down(vk: u16) -> bool {
        // SAFETY: 只读键态。
        unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
    }

    const VK_SHIFT_: u16 = 0x10;
    const VK_ALT: u16 = 0x12;
    const VK_CTRL: u16 = 0x11;

    /// 发送 Ctrl+`vk`。Alt/Shift 若仍被按住先释放：
    /// 无 key-down 的 Alt key-up 会打开 KeyTips/菜单栏并吞掉 Ctrl+C（哑键 0xE8 规避）。
    fn send_ctrl(vk: u16) {
        if is_down(VK_ALT) {
            send(&[key_input(0xE8, false), key_input(0xE8, true), key_input(VK_ALT, true)]);
        }
        if is_down(VK_SHIFT_) {
            send(&[key_input(VK_SHIFT_, true)]);
        }
        send(&[
            key_input(VK_CTRL, false),
            key_input(vk, false),
            key_input(vk, true),
            key_input(VK_CTRL, true),
        ]);
    }

    fn send_copy() {
        send_ctrl(0x43); // 'C'
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::uia::Uia;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum SelectionOutcome {
        Text(String),
        Empty,
        Password,
        Elevated,
    }

    impl SelectionOutcome {
        pub fn message(&self) -> Option<String> {
            match self {
                SelectionOutcome::Text(_) => None,
                SelectionOutcome::Empty => Some("当前平台暂不支持划词翻译".into()),
                SelectionOutcome::Password => None,
                SelectionOutcome::Elevated => None,
            }
        }
    }

    pub fn capture(_uia: &Uia) -> SelectionOutcome {
        SelectionOutcome::Empty
    }
}

pub use imp::*;
