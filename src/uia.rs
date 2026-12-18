//! 通过 UI Automation 读焦点控件的选中文字，不碰剪贴板（仅 Windows 实现）。
//!
//! COM 必须按线程初始化，而 egui 主线程不是 STA，因此照 Orbit 的模式开一条
//! 专用 STA 线程跑 `CUIAutomation`，请求/结果经通道往返：
//! `GetFocusedElement → TextPattern.GetSelection → GetText`。
//! 无需管理员权限；但目标程序以管理员运行时 UIPI 会拒读（由 selection 层探测并提示）。

#[cfg(windows)]
mod imp {
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::Duration;
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Accessibility::*;

    /// 某些程序（Win11 记事本）把焦点报告成桌面窗口。
    const DESKTOP_CLASS: &str = "#32769";

    enum Req {
        Selection(Sender<String>),
        PasswordFocus(Sender<bool>),
    }

    /// UIA 引擎句柄。可在任意线程 clone 后投递请求；引擎固定在专用线程上跑。
    #[derive(Clone)]
    pub struct Uia {
        tx: Sender<Req>,
    }

    impl Uia {
        /// 启动 COM 线程。首次请求要付创建引擎的开销，启动后尽快调一次
        /// `read` 预热（浏览器等的无障碍树也是懒加载，首读常为空）。
        pub fn new() -> Uia {
            let (tx, rx): (Sender<Req>, Receiver<Req>) = channel();
            std::thread::Builder::new()
                .name("hymt-uia".into())
                .spawn(move || {
                    // SAFETY: COM 只在本线程初始化，所有 UIA 对象都留在本线程。
                    let auto: Option<IUIAutomation> = unsafe {
                        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
                    };
                    for req in rx {
                        match req {
                            Req::Selection(reply) => {
                                let _ = reply.send(
                                    auto.as_ref()
                                        .and_then(|a| selection_from_focus(a))
                                        .unwrap_or_default(),
                                );
                            }
                            Req::PasswordFocus(reply) => {
                                // SAFETY: UIA 调用都在本线程自己的对象上。
                                let r = auto
                                    .as_ref()
                                    .map(|a| {
                                        settled(|| {
                                            element_is_password(unsafe { a.GetFocusedElement() })
                                        })
                                    })
                                    .unwrap_or(true); // 读不到状态就当密码框，宁可不做
                                let _ = reply.send(r);
                            }
                        }
                    }
                })
                .expect("uia thread");
            Uia { tx }
        }

        /// 焦点控件的选中文字；不支持/为空/密码框/超时都返回空串。
        pub fn read(&self, timeout: Duration) -> String {
            let (rtx, rrx) = channel();
            if self.tx.send(Req::Selection(rtx)).is_err() {
                return String::new();
            }
            rrx.recv_timeout(timeout).unwrap_or_default()
        }

        /// 键盘焦点是否是密码框（状态未知时也返回 true，宁可不做）。
        pub fn password_focused(&self) -> bool {
            let (rtx, rrx) = channel();
            if self.tx.send(Req::PasswordFocus(rtx)).is_err() {
                return true;
            }
            rrx.recv_timeout(Duration::from_secs(8)).unwrap_or(true)
        }
    }

    /// 浏览器的无障碍树是惰性构建的：前几次查询可能返回空，重试几次再放弃。
    fn settled(get: impl Fn() -> Option<bool>) -> bool {
        for _ in 0..5 {
            if let Some(v) = get() {
                return v;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        true
    }

    fn element_is_password(el: windows::core::Result<IUIAutomationElement>) -> Option<bool> {
        // SAFETY: UIA 属性读取，对象属于本线程。
        el.ok()
            .and_then(|e| unsafe { e.CurrentIsPassword() }.ok())
            .map(|b| b.as_bool())
    }

    fn selection_of(el: &IUIAutomationElement) -> String {
        // SAFETY: UIA 调用都在本线程自己的对象上。
        unsafe {
            if el.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false) {
                return String::new();
            }
            let Ok(p) = el.GetCurrentPattern(UIA_TextPatternId) else {
                return String::new();
            };
            let Ok(tp) = p.cast::<IUIAutomationTextPattern>() else {
                return String::new();
            };
            let Ok(ranges) = tp.GetSelection() else {
                return String::new();
            };
            let Ok(n) = ranges.Length() else {
                return String::new();
            };
            let mut parts = Vec::new();
            for i in 0..n {
                if let Ok(r) = ranges.GetElement(i) {
                    if let Ok(t) = r.GetText(100_000) {
                        parts.push(t.to_string());
                    }
                }
            }
            let text = parts.join("\n");
            if text.trim().is_empty() {
                String::new()
            } else {
                text
            }
        }
    }

    /// 焦点控件的选中文字；无焦点或焦点报告为桌面时返回 None。
    fn selection_from_focus(auto: &IUIAutomation) -> Option<String> {
        // SAFETY: UIA 调用都在本线程自己的对象上。
        unsafe {
            let e = auto.GetFocusedElement().ok()?;
            let class = e
                .CurrentClassName()
                .map(|c| c.to_string())
                .unwrap_or_default();
            (class != DESKTOP_CLASS).then(|| selection_of(&e))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    /// 非 Windows 平台占位：UIA 不可用，read 恒为空、密码检查恒拒绝。
    #[derive(Clone)]
    pub struct Uia;

    impl Uia {
        pub fn new() -> Uia {
            Uia
        }

        pub fn read(&self, _timeout: std::time::Duration) -> String {
            String::new()
        }

        pub fn password_focused(&self) -> bool {
            true
        }
    }
}

pub use imp::*;
