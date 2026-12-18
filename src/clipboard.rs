//! 剪贴板按格式逐字节快照与恢复（仅 Windows 实现）。
//!
//! 划词兜底要「清空剪贴板 → 模拟 Ctrl+C → 读结果 → 还原」，
//! snapshot/restore 保证整个过程对用户无感：图片、HTML 等其它格式原样放回。
//! 移植自 Orbit 的实现（GDI 句柄格式由系统从 CF_DIB / CF_UNICODETEXT 合成，跳过）。

#[cfg(windows)]
mod imp {
    use std::time::Duration;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard,
        SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };

    pub const CF_UNICODETEXT: u32 = 13;

    /// 所有可读格式及其原始字节。
    pub type Snapshot = Vec<(u32, Vec<u8>)>;

    /// GDI 句柄格式不在全局内存里；Windows 会从 CF_DIB / CF_UNICODETEXT 合成它们。
    fn is_handle_format(fmt: u32) -> bool {
        matches!(fmt, 2 | 3 | 9 | 14 | 0x0082 | 0x0083 | 0x008E)
    }

    struct Open;

    impl Open {
        /// 其它程序可能正短暂占用剪贴板；小退避重试。
        fn new() -> Option<Open> {
            for _ in 0..10 {
                // SAFETY: 普通 Win32 调用；Drop 中配对 CloseClipboard。
                if unsafe { OpenClipboard(None) }.is_ok() {
                    return Some(Open);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            None
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: 剪贴板由本线程在 new 中打开。
            let _ = unsafe { CloseClipboard() };
        }
    }

    /// 逐格式快照当前剪贴板内容。
    pub fn snapshot() -> Snapshot {
        let mut snap = Vec::new();
        let Some(_open) = Open::new() else {
            return snap;
        };
        let mut fmt = 0;
        loop {
            // SAFETY: 整个循环期间剪贴板保持打开。
            fmt = unsafe { EnumClipboardFormats(fmt) };
            if fmt == 0 {
                break;
            }
            if is_handle_format(fmt) {
                continue;
            }
            // SAFETY: 句柄是剪贴板拥有的全局内存，仅在拷贝期间锁定。
            unsafe {
                if let Ok(h) = GetClipboardData(fmt) {
                    let g = HGLOBAL(h.0);
                    let p = GlobalLock(g);
                    if !p.is_null() {
                        let n = GlobalSize(g);
                        snap.push((fmt, std::slice::from_raw_parts(p as *const u8, n).to_vec()));
                        let _ = GlobalUnlock(g);
                    }
                }
            }
        }
        snap
    }

    /// 用 `items` 替换剪贴板内容。空列表即清空。
    pub fn set(items: &[(u32, Vec<u8>)]) -> bool {
        let Some(_open) = Open::new() else {
            return false;
        };
        // SAFETY: 剪贴板已打开；每块分配交给剪贴板接管。
        unsafe {
            if EmptyClipboard().is_err() {
                return false;
            }
            for (fmt, data) in items {
                let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)) else {
                    continue;
                };
                let p = GlobalLock(g) as *mut u8;
                if p.is_null() {
                    continue;
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                let _ = GlobalUnlock(g);
                let _ = SetClipboardData(*fmt, HANDLE(g.0));
            }
        }
        true
    }

    pub fn clear() {
        set(&[]);
    }

    pub fn restore(snap: &Snapshot) {
        set(snap);
    }

    /// 读出剪贴板上的纯文本（UTF-16，遇 NUL 截断），无文本返回 None。
    pub fn read_text() -> Option<String> {
        let _open = Open::new()?;
        // SAFETY: 剪贴板已打开；全局句柄仅在拷出文本期间锁定。
        let bytes = unsafe {
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g);
            if p.is_null() {
                return None;
            }
            let n = GlobalSize(g);
            let v = std::slice::from_raw_parts(p as *const u8, n).to_vec();
            let _ = GlobalUnlock(g);
            v
        };
        let units: Vec<u16> = bytes
            .chunks(2)
            .filter(|c| c.len() == 2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        let s = String::from_utf16_lossy(&units);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub type Snapshot = Vec<(u32, Vec<u8>)>;

    pub fn snapshot() -> Snapshot {
        Vec::new()
    }

    pub fn restore(_snap: &Snapshot) {}

    pub fn clear() {}

    pub fn read_text() -> Option<String> {
        None
    }
}

pub use imp::*;
