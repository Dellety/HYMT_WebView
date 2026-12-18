# HYMT Translator

基于 **Rust 原生 egui（eframe 0.37）** 的本地翻译桌面应用，使用腾讯 Hy 翻译模型 + llama.cpp，无需联网，所有翻译在本地完成。

> **架构演进**：前身是 Java + Web（见 `legacy/`），2026-07 用 Tauri 2 + Svelte 重写（见 `main` 分支），
> 现已迁移为 **纯 Rust 原生 GUI**——不再依赖 WebView2 Runtime，也不再需要 Node.js 前端工具链。
> 产物就是一个独立的 `.exe`（或 macOS 裸二进制），拷走即用。

## 架构

```
egui UI 线程 ──mpsc 命令──▶ backend 线程(tokio runtime) ──reqwest──▶ llama-server:7780 (仅 127.0.0.1)
     ▲                          │                                        │
     │  watch(引擎状态)          ├──tokio::process──▶ spawn llama-server（可启停）
     │  mpsc(翻译结果)           │
     └──────────────────────────┴──Job Object / 进程组──▶ 子进程随主进程退出（防残留）
```

- **GUI**：egui 0.37 + eframe（glow 后端），自绘无边框紧凑界面
- **后端**：Rust + tokio + reqwest，与 UI 通过 mpsc 命令通道 + watch 状态通道解耦
- **推理**：llama.cpp（外部进程，用户自行安装）
- **中文渲染**：egui `system_fonts` 特性，经 DirectWrite/CoreText 按需回退系统字体

## 功能

- 🔄 **引擎生命周期控制**：「启动/卸载引擎」按钮，按需加载模型，释放内存
- 🛡️ **进程防残留**：三层保护（Windows Job Object / Unix 进程组 + kill_on_drop + 单实例锁）
- 🌐 **自动语言检测**：中文 → 英文；外文 → 中文 + 英文
- 🎯 **目标语言切换**：下拉临时覆盖 config.yaml 的 `target_language`（会话内生效）
- ✂️ **划词翻译**（Windows）：全局热键（默认 `Ctrl+Alt+Space`，`selection_hotkey` 可配），
  在任意程序里选中文字后按下，自动取词翻译。UI Automation 直读选中内容（不碰剪贴板），
  不支持无障碍的程序自动回退模拟 Ctrl+C（剪贴板先快照后还原，用户无感）；
  密码框永不读取，管理员程序明确提示而非静默失败——全程无需管理员
- 🔒 **纯本地推理**：所有请求走 127.0.0.1，数据不离开本机
- 🪟 **无标题栏紧凑界面**：自绘拖动栏，适合小窗口常驻；宽 < 640px 自动紧凑模式
- ⌨️ **Enter 翻译，Shift+Enter 换行**；中文输入法组合中 Enter 不误触发

## 快速开始

### 1. 准备运行时

#### llama.cpp
- **Windows**：从 [llama.cpp releases](https://github.com/ggml-org/llama.cpp/releases) 下载对应 CPU 的压缩包（如 `llama-b3974-bin-win-avx2-x64.zip`），解压到项目根目录或任意位置，然后在 `config.yaml` 的 `llamacpp_dir` 配置路径。
- **Mac**：`brew install llama.cpp`

#### 模型
下载 Hy 翻译模型 GGUF 文件，放入 `models/` 目录：
- [Hy-MT3-1.8B-Q4_K_M.gguf](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF)（推荐，约 1.3GB；第三代模型，支持 102 种语言）
- 更多量化与规格（Q8_0 / 7B 等）见 [tencent/Hy-MT3-1.8B-GGUF](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF) 与 [Hy-MT3 合集](https://huggingface.co/collections/tencent/hy-mt3)

### 2. 配置

编辑 `config.yaml`（字段均有默认值，缺字段自动回退）：

```yaml
# 引擎生命周期
auto_start: true              # 启动时自动加载引擎
force_kill_on_exit: true      # 关闭窗口时强制清理进程（false=弹窗确认）

# llama.cpp 路径（留空自动检测）
llamacpp_dir:

# 模型文件名
model: Hy-MT3-1.8B-Q4_K_M.gguf

# llama-server 端口（仅回环；端口冲突时改这里）
llama_port: 7780

# 引擎启动超时（秒）。安全软件首次审核可能挂起很久，可调大如 1200
ready_timeout_secs: 60

# 推理参数
temperature: 0.7
top_p: 0.6
top_k: 20
repeat_penalty: 1.05
max_tokens: 2048
context_size: 4096

# 划词翻译热键（留空 "" 禁用；仅 Windows）
selection_hotkey: Ctrl+Alt+Space
```

### 3. 构建与运行

只需 Rust（stable，≥1.95）：

```bash
cargo run            # 开发运行
cargo build --release
```

产物：`target/release/hymt-translator.exe`（Windows）/ `target/release/hymt-translator`（macOS）。

### 4. 分发

**单文件分发**（无需安装器、无需 WebView2 Runtime）：把 exe 与以下资源放同一目录即可：

```
hymt-translator.exe
config.yaml            # 可选，没有则用默认值
models/                # .gguf 模型
llama/                 # llama-server（或在 config.yaml 配置 llamacpp_dir 指向别处）
```

- **Windows**：未签名 exe 可能触发 SmartScreen，「更多信息 → 仍要运行」
- **Mac**：裸二进制可直接跑（brew 安装的 llama-server 走 PATH 自动检测）；
  如需 .app/dmg 打包脚本可在后续版本补充

## 用户资源位置

- **Windows**：exe 同目录（`config.yaml`、`models/`、`hymt-translator.log`）
- **macOS**：`~/Library/Application Support/HYMTTranslator/`（首次启动自动创建，
  写入带注释的默认 `config.yaml` 与空 `models/`；.app 包内不放用户资源）
  - 界面右上角**齿轮按钮**：用系统默认编辑器打开 `config.yaml`
  - 界面右上角**文件夹按钮**：打开 `models/`，把 `.gguf` 拖进去即可

## 引擎生命周期

应用提供对 llama-server 进程的完整控制：

| 状态 | 指示灯 | 含义 |
|---|---|---|
| stopped | 灰色 | 引擎未运行，内存已释放 |
| loading | 黄色脉冲 | 正在启动，加载模型中（超 30 秒提示等待安全软件审核） |
| ready | 绿色 | 就绪，可翻译 |
| error | 红色 | 启动失败或进程异常退出（悬停查看错误详情） |

- **关闭窗口行为**：由 `force_kill_on_exit` 控制
  - `true`（默认）：自动停止引擎后退出（进程残留由 Job Object 内核兜底）
  - `false`：引擎运行时弹窗确认（「停止引擎并退出」/「取消」）

## 使用说明

- **Enter** 键直接翻译，**Shift+Enter** 换行
- 左侧面板输入文本，右侧显示翻译结果；「复制」按钮复制结果
- 顶部显示引擎状态与目标语言下拉，底部显示语言检测信息

## 翻译逻辑

| 输入语言 | 输出 |
|---------|------|
| 中文 | 英文 |
| 英文 | 中文 + 英文 |
| 其他语言 | 中文 + 英文 |

`target_language` 设为具体语言（如 `Japanese`）时，无论输入什么都翻译到该语言。

## 项目结构

```
HYMT_WebView/                ← 仓库根（历史目录名）
├── Cargo.toml               ← 单 crate（无 Node 依赖）
├── src/
│   ├── main.rs              ← 入口：日志、单实例、资源目录、backend、eframe
│   ├── app.rs               ← 全部 UI（标题栏/工具栏/双面板/状态栏/模态框）
│   ├── backend.rs           ← backend 线程：tokio runtime + 命令循环
│   ├── llama.rs             ← 引擎管理状态机（watch 广播状态）
│   ├── translate.rs         ← 翻译逻辑 + 提示词
│   ├── config.rs            ← serde_yaml 配置加载（含单元测试）
│   ├── detect.rs            ← 语言检测（CJK 占比 >30% 判中文）
│   ├── sysopen.rs           ← 打开 config.yaml / models/（系统默认程序）
│   ├── single_instance.rs   ← Windows 命名互斥量单实例
│   ├── logging.rs           ← 文件 + stderr 双路日志
│   └── platform/            ← 平台特定（Win Job Object / Unix 进程组）
├── icons/                   ← 窗口图标
├── config.yaml              ← 默认配置模板（首次启动嵌入写入用户目录）
└── legacy/                  ← 旧 Java 版（归档参考）
```

> 历史版本：`main` 分支保留了 Tauri 2 + Svelte 实现（依赖 WebView2 Runtime），
> `legacy/` 是最初的 Java + Web 版本。

## 许可证

MIT
