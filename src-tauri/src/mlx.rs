//! MLX 引擎的启动器探测（仅 macOS）。
//!
//! MLX 通过 `mlx_lm.server`（mlx-lm 包自带的 OpenAI 兼容 server）提供推理，
//! 两种启动形态：
//! - console script：`mlx_lm.server --model ... --host ... --port ...`
//!   （`uv tool install` / `pipx install` 装到 `~/.local/bin`）
//! - python 模块：`<python> -m mlx_lm.server ...`（任意 pip 装过 mlx-lm 的 Python）
//!
//! 关键背景：从 Finder 启动的 GUI 应用拿到的 PATH 只有 `/usr/bin:/bin` 等
//! 系统路径，看不到用户 shell 里的 python3。因此不能依赖 PATH，
//! 必须按常见安装位置的绝对路径逐一探测（覆盖 uv/pipx/python.org/
//! Homebrew arm+Intel/conda，多机器部署通用）。

use crate::config::AppConfig;
use std::path::PathBuf;
use std::time::Duration;

/// `import mlx_lm` 验证的超时。正常 < 2s；30s 上限防挂死。
const VERIFY_TIMEOUT_SECS: u64 = 30;

/// 探测到的启动器。
/// `prefix_args`：python 形态为 `["-m", "mlx_lm.server"]`，script 形态为空。
pub struct MlxLauncher {
    pub program: PathBuf,
    pub prefix_args: &'static [&'static str],
}

impl MlxLauncher {
    /// console script 形态。
    fn script(path: PathBuf) -> Self {
        Self { program: path, prefix_args: &[] }
    }

    /// python 模块形态。
    fn python(path: PathBuf) -> Self {
        Self { program: path, prefix_args: &["-m", "mlx_lm.server"] }
    }
}

/// 按优先级探测可用的 mlx-lm 启动器，逐一验证，首个通过者胜出。
///
/// 优先级（见方案 #14）：
/// 1. 配置的 `mlx_python`（显式指定，支持 python 路径 / venv bin 目录 /
///    mlx_lm.server 脚本路径 / 裸命令名）
/// 2. `~/.local/bin/mlx_lm.server`（uv tool / pipx console script）
/// 3. `~/.local/pipx/venvs/mlx-lm/bin/python`（pipx venv）
/// 4. python.org 安装：`/Library/Frameworks/Python.framework/Versions/*/bin/python3`
/// 5. Homebrew（arm `/opt/homebrew`、Intel `/usr/local`）的 `python3*`
/// 6. conda：`~/miniconda3`、`~/anaconda3`、`/opt/miniconda3`、`/opt/anaconda3`
/// 7. PATH 中的 `python3`（终端启动 dev 模式时的兜底）
pub async fn detect_launcher(cfg: &AppConfig) -> Result<MlxLauncher, String> {
    // 1. 显式配置
    let configured = cfg.mlx_python.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        // 指向目录（如 venv 的 bin/）：补 python3
        let p = if p.is_dir() { p.join("python3") } else { p };
        if is_console_script(&p) {
            return Ok(MlxLauncher::script(p));
        }
        if is_bare_name(configured) || python_has_mlx_lm(&p).await {
            return Ok(MlxLauncher::python(p));
        }
        return Err(format!(
            "mlx_python 配置的 '{configured}' 无法导入 mlx_lm，请确认该 Python 已安装 mlx-lm"
        ));
    }

    // 2. uv tool / pipx console script（存在即可用，shebang 已指向正确 venv）
    if let Some(home) = std::env::var_os("HOME") {
        let script = PathBuf::from(&home).join(".local/bin/mlx_lm.server");
        if script.is_file() {
            log::info!("MLX: 使用 console script {}", script.display());
            return Ok(MlxLauncher::script(script));
        }

        // 3. pipx venv python
        let pipx = PathBuf::from(home).join(".local/pipx/venvs/mlx-lm/bin/python");
        if pipx.is_file() && python_has_mlx_lm(&pipx).await {
            log::info!("MLX: 使用 pipx venv {}", pipx.display());
            return Ok(MlxLauncher::python(pipx));
        }
    }

    // 4-6. 各发行版的 python 候选（新版本优先），import 验证
    for python in python_candidates() {
        if !python.is_file() {
            continue;
        }
        if python_has_mlx_lm(&python).await {
            log::info!("MLX: 使用 {}", python.display());
            return Ok(MlxLauncher::python(python));
        }
    }

    // 7. PATH 兜底（终端启动时 PATH 完整）
    if crate::config::which_minimal("python3") && python_has_mlx_lm(&PathBuf::from("python3")).await
    {
        log::info!("MLX: 使用 PATH 中的 python3");
        return Ok(MlxLauncher::python(PathBuf::from("python3")));
    }

    Err(
        "未找到已安装 mlx-lm 的 Python 环境。请任选其一安装：\n\
         1) uv tool install mlx-lm   （推荐，脚本装到 ~/.local/bin）\n\
         2) pipx install mlx-lm\n\
         3) 在任意 Python 环境 pip install mlx-lm，并在 config.yaml 的 mlx_python 指向该 python 路径"
            .to_string(),
    )
}

/// 路径末段是否为 mlx_lm.server console script。
fn is_console_script(p: &std::path::Path) -> bool {
    p.file_name().map(|n| n == "mlx_lm.server").unwrap_or(false)
}

/// 是否为不含路径分隔符的裸命令名（如 "python3"，交给系统 PATH 解析）。
fn is_bare_name(s: &str) -> bool {
    !s.contains('/')
}

/// 收集常见安装位置的 python3 候选，按版本新→旧排序。
fn python_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();

    // python.org 安装（GUI PATH 不可见，必须走绝对路径）
    out.extend(glob_pythons("/Library/Frameworks/Python.framework/Versions"));
    // Homebrew（Apple Silicon / Intel）
    out.extend(glob_pythons("/opt/homebrew/bin"));
    out.extend(glob_pythons("/usr/local/bin"));
    // conda
    for base in ["miniconda3", "anaconda3"] {
        if let Some(home) = std::env::var_os("HOME") {
            out.push(PathBuf::from(home).join(base).join("bin/python3"));
        }
        out.push(PathBuf::from("/opt").join(base).join("bin/python3"));
    }

    out
}

/// 扫描目录下形如 `python3` / `python3.N` 的解释器，版本降序。
/// python.org 的 Versions/ 目录是版本号目录（内含 bin/python3），
/// Homebrew 的 bin/ 目录直接放 python3.N 文件，两种布局统一处理。
fn glob_pythons(dir: &str) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };

    let mut versioned: Vec<((u32, u32), PathBuf)> = Vec::new();
    let mut plain: Vec<PathBuf> = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy().to_string();
        let path = entry.path();

        if path.is_dir() {
            // python.org 布局：Versions/3.13/bin/python3
            let bin = path.join("bin/python3");
            if bin.is_file() {
                if let Some(v) = parse_version(&name) {
                    versioned.push((v, bin));
                }
            }
        } else if name.starts_with("python3") {
            // Homebrew 布局：bin/python3、bin/python3.12
            if let Some(rest) = name.strip_prefix("python3") {
                if rest.is_empty() {
                    plain.push(path);
                } else if let Some(v) = parse_version(rest.trim_start_matches('.')) {
                    versioned.push((v, path));
                }
            }
        }
    }

    versioned.sort_by(|a, b| b.0.cmp(&a.0));
    versioned.into_iter().map(|(_, p)| p).chain(plain).collect()
}

/// "3.13" → (3, 13)。解析失败返回 None。
fn parse_version(s: &str) -> Option<(u32, u32)> {
    let mut parts = s.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().unwrap_or(0);
    Some((major, minor))
}

/// 验证指定 python 能否 `import mlx_lm`（30s 超时）。
async fn python_has_mlx_lm(python: &std::path::Path) -> bool {
    let result = tokio::time::timeout(
        Duration::from_secs(VERIFY_TIMEOUT_SECS),
        tokio::process::Command::new(python)
            .arg("-c")
            .arg("import mlx_lm")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .output(),
    )
    .await;
    match result {
        Ok(Ok(out)) if out.status.success() => true,
        Ok(Ok(_)) => {
            log::info!("MLX: {} 未安装 mlx-lm", python.display());
            false
        }
        Ok(Err(e)) => {
            log::warn!("MLX: 执行 {} 失败: {e}", python.display());
            false
        }
        Err(_) => {
            log::warn!("MLX: {} 导入验证超时", python.display());
            false
        }
    }
}
