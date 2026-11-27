//! 日志初始化 —— 把日志同时写到文件和 stderr。
//!
//! 背景:release 版 GUI 程序是 windows 子系统,没有控制台,`env_logger` 默认写到
//! stderr 的日志会全部丢失。出问题时用户和开发者都看不到任何信息。
//!
//! 方案:用 `env_logger` 的 `Target::Pipe` 指向一个自定义 writer,该 writer
//! 把每条日志同时写入「文件」和「stderr」。
//!
//! 文件位置(与 config.yaml 同目录,用户能直接找到):
//! - Windows:exe 同目录的 `hymt-translator.log`
//! - macOS:  `~/Library/Application Support/HYMTTranslator/hymt-translator.log`
//!
//! 每次启动覆盖旧日志(单次启动的日志才最有诊断价值,避免无限增长)。

use env_logger::{Builder, Target};
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::{Arc, Mutex};

/// 初始化全局日志。
///
/// 失败不致命:文件打不开就退化为纯 stderr(开发期不会失败)。
/// 用 `try_init()` 避免重复初始化 panic(理论上一进程一次)。
pub fn init() {
    let log_path = crate::config::resolve_base_dir().join("hymt-translator.log");

    // 打开(覆盖)日志文件。失败则只用 stderr。
    let file = match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)
    {
        Ok(f) => Some(f),
        Err(e) => {
            // 文件打不开,记录到 stderr(开发期能看到)
            eprintln!("[logging] 无法打开日志文件 {}: {e}", log_path.display());
            None
        }
    };

    let writer: Box<dyn Write + Send> = match file {
        Some(f) => Box::new(MultiWriter {
            file: Some(Arc::new(Mutex::new(f))),
        }),
        None => Box::new(std::io::stderr()),
    };

    let mut builder = Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    builder.target(Target::Pipe(writer));
    // 格式:带时间戳和模块路径,便于定位
    builder.format(|buf, record| {
        writeln!(
            buf,
            "{} [{}] {}",
            buf.timestamp(),
            record.level(),
            record.args()
        )
    });

    let _ = builder.try_init();
    log::info!("=== HYMT Translator 启动 ===");
    log::info!("日志文件: {}", log_path.display());
}

/// 多路写入器:同时写文件和 stderr。
struct MultiWriter {
    file: Option<Arc<Mutex<std::fs::File>>>,
}

impl Write for MultiWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // 先写 stderr(开发控制台)
        // 注意:release GUI 下 stderr 写入会失败,忽略错误
        let _ = std::io::stderr().write_all(buf);
        // 再写文件
        if let Some(f) = &self.file {
            if let Ok(mut guard) = f.lock() {
                let _ = guard.write_all(buf);
                let _ = guard.flush(); // 立即 flush,崩溃前也能保留
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(f) = &self.file {
            if let Ok(mut guard) = f.lock() {
                let _ = guard.flush();
            }
        }
        Ok(())
    }
}
