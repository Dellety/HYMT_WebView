//! 全局热键 —— 专用线程 RegisterHotKey + WM_HOTKEY 消息循环（仅 Windows 生效）。
//!
//! `RegisterHotKey(hwnd=None)` 把热键绑定到调用线程，按下事件由该线程的
//! GetMessage 循环以 WM_HOTKEY 收到，因此注册必须发生在热键线程内：
//! [`Hotkeys::spawn`] 把 (id, 组合键) 列表发过去，线程注册完毕回执（逐条成功与否），
//! 之后把按下事件（id）经通道回传，UI 线程每帧 `try_recv` 排空。
//! Drop 时 `PostThreadMessage(WM_QUIT)` 结束循环；热键随线程退出自动失效。
//!
//! 无需管理员权限：RegisterHotKey 是标准用户权限 API。

#[cfg(windows)]
mod imp {
    use std::sync::mpsc::{channel, Receiver};
    use std::thread::JoinHandle;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT,
    };

    /// 全局热键管理器句柄。
    pub struct Hotkeys {
        events_rx: Receiver<u32>,
        tid: u32,
        handle: Option<JoinHandle<()>>,
    }

    impl Hotkeys {
        /// 启动热键线程并注册列表，返回逐条注册结果
        /// （false = 组合键不合法或已被其它程序占用）。None = 线程启动失败。
        pub fn spawn(regs: Vec<(u32, String)>) -> Option<(Hotkeys, Vec<bool>)> {
            let (reg_tx, reg_rx) = channel::<Vec<(u32, String)>>();
            let (ack_tx, ack_rx) = channel::<(u32, Vec<bool>)>();
            let (events_tx, events_rx) = channel::<u32>();
            let handle = std::thread::Builder::new()
                .name("hotkeys".into())
                .spawn(move || unsafe {
                    // 消息循环属本线程：hwnd=None 的热键绑定调用线程，注册必须在此完成
                    let regs = match reg_rx.recv() {
                        Ok(r) => r,
                        Err(_) => return,
                    };
                    let mut results = Vec::with_capacity(regs.len());
                    for (id, combo) in &regs {
                        let ok = match super::parse_combo(combo) {
                            Some((mods, vk)) => RegisterHotKey(
                                None,
                                *id as i32,
                                HOT_KEY_MODIFIERS(mods),
                                vk,
                            )
                            .is_ok(),
                            None => false,
                        };
                        if ok {
                            log::info!("热键已注册: id={id} {combo}");
                        } else {
                            log::warn!("热键注册失败: id={id} {combo}");
                        }
                        results.push(ok);
                    }
                    let tid = GetCurrentThreadId();
                    if ack_tx.send((tid, results)).is_err() {
                        return;
                    }
                    let mut msg = MSG::default();
                    loop {
                        // GetMessage 返回 -1 表示出错（句柄失效等），避免死循环
                        let r = GetMessageW(&mut msg, None, 0, 0);
                        if r.0 <= 0 {
                            break; // 0 = WM_QUIT，-1 = 错误
                        }
                        if msg.message == WM_HOTKEY {
                            let _ = events_tx.send(msg.wParam.0 as u32);
                        }
                    }
                })
                .ok()?;
            reg_tx.send(regs).ok()?;
            let (tid, results) = ack_rx.recv().ok()?;
            Some((
                Hotkeys {
                    events_rx,
                    tid,
                    handle: Some(handle),
                },
                results,
            ))
        }

        /// 取一条按下事件（热键 id），无则 None。UI 线程每帧调用排空。
        pub fn try_recv(&self) -> Option<u32> {
            self.events_rx.try_recv().ok()
        }

        /// 阻塞等待下一条按下事件；热键线程退出（Drop）后返回 None。
        /// 供桥接线程使用：收到事件即唤醒 egui，UI 平时休眠不轮询。
        pub fn blocking_recv(&self) -> Option<u32> {
            self.events_rx.recv().ok()
        }
    }

    impl Drop for Hotkeys {
        fn drop(&mut self) {
            unsafe {
                // 结束消息循环；已注册热键随线程退出自动失效，无需逐条注销
                let _ = PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    /// 非 Windows 平台占位：热键不可用，spawn 恒返回 None。
    pub struct Hotkeys;

    impl Hotkeys {
        pub fn spawn(_regs: Vec<(u32, String)>) -> Option<(Hotkeys, Vec<bool>)> {
            None
        }

        pub fn try_recv(&self) -> Option<u32> {
            None
        }

        pub fn blocking_recv(&self) -> Option<u32> {
            None
        }
    }
}

pub use imp::Hotkeys;

/// 解析 "Ctrl+Alt+X" 形式的组合键 → (修饰键位掩码, 虚拟键码)。
/// 修饰键支持 Ctrl / Alt / Shift / Win（不区分大小写），
/// 主键支持字母、数字、F1-F12、Space、方向键等常用键。
/// 自动附加 MOD_NOREPEAT（按住不放不重复触发）。
pub fn parse_combo(combo: &str) -> Option<(u32, u32)> {
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_WIN: u32 = 0x0008;
    const MOD_NOREPEAT: u32 = 0x4000;

    let mut mods = 0u32;
    let mut key: Option<u32> = None;
    for part in combo.split('+') {
        let p = part.trim().to_ascii_lowercase();
        if p.is_empty() {
            return None;
        }
        match p.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            _ => {
                if key.is_some() {
                    return None; // 出现两个主键
                }
                key = Some(vk_of(&p)?);
            }
        }
    }
    Some((mods | MOD_NOREPEAT, key?))
}

/// 主键名 → 虚拟键码。
fn vk_of(key: &str) -> Option<u32> {
    let b = key.as_bytes();
    if b.len() == 1 {
        let c = b[0];
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u32);
        }
        if c.is_ascii_digit() {
            return Some(c as u32);
        }
        return None;
    }
    Some(match key {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" => 0x0d,
        "esc" | "escape" => 0x1b,
        "backspace" => 0x08,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "insert" => 0x2d,
        "delete" => 0x2e,
        k if k.len() >= 2 && k.as_bytes()[0] == b'f' => {
            let n: u32 = k[1..].parse().ok()?;
            if !(1..=12).contains(&n) {
                return None;
            }
            0x70 + n - 1
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_and_modifiers() {
        assert_eq!(parse_combo("Ctrl+Alt+X"), Some((0x0002 | 0x0001 | 0x4000, 0x58)));
        assert_eq!(parse_combo("alt+q"), Some((0x0001 | 0x4000, 0x51)));
        assert_eq!(parse_combo("Shift+F9"), Some((0x0004 | 0x4000, 0x78)));
        assert_eq!(parse_combo("F9"), Some((0x4000, 0x78)));
        assert_eq!(parse_combo("Ctrl+Shift+Space"), Some((0x0002 | 0x0004 | 0x4000, 0x20)));
        assert_eq!(parse_combo("win+d"), Some((0x0008 | 0x4000, 0x44)));
    }

    #[test]
    fn rejects_bad_combos() {
        assert_eq!(parse_combo(""), None);
        assert_eq!(parse_combo("Ctrl++"), None);
        assert_eq!(parse_combo("Ctrl+Alt"), None); // 无主键
        assert_eq!(parse_combo("Ctrl+A+B"), None); // 两个主键
        assert_eq!(parse_combo("Ctrl+F25"), None);
        assert_eq!(parse_combo("Ctrl+ab"), None);
    }
}
