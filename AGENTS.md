# 本地翻译器 (HYMT Translator)

> ⚠️ **架构已迁移（2026-07，egui-native 分支）**：本项目经历了两次重写：
> - Java + Web → `legacy/`（归档参考）
> - Tauri 2 + Rust + Svelte（WebView2）→ `main` 分支（归档参考）
> - **当前：Rust 原生 egui（eframe 0.37）**——单 crate、无 WebView2 依赖、无 Node 工具链。
> - 新架构：`egui UI 线程 ──mpsc 命令──▶ backend 线程(tokio) ──reqwest──▶ llama-server:7780`
> - 新版开发请参考 `README.md` 和 `src/` 下的 Rust 代码。

## 项目概述（当前架构）

基于 egui 0.37 + tokio + llama.cpp + 腾讯 Hy 翻译模型的本地翻译桌面应用。跨平台（Windows/Mac），单一代码库。提供引擎加载/卸载按钮，进程防残留（Job Object / 进程组 + kill_on_drop）。

### 当前架构关键文件

| 文件 | 用途 |
|------|------|
| `src/main.rs` | 入口：日志、单实例、资源目录、backend 线程、eframe |
| `src/app.rs` | 全部 UI（标题栏/工具栏/双面板/状态栏/退出模态框）|
| `src/backend.rs` | backend 线程：tokio runtime + 命令循环（mpsc）|
| `src/llama.rs` | 引擎管理状态机（spawn/stop/health/translate，watch 广播状态）|
| `src/translate.rs` | 翻译逻辑 + 提示词 |
| `src/config.rs` | serde_yaml 配置加载（含单元测试）|
| `src/detect.rs` | 语言检测（CJK 占比 >30% 判中文）|
| `src/single_instance.rs` | Windows 命名互斥量单实例 |
| `src/sysopen.rs` | 系统默认程序打开 config.yaml / models/ |
| `src/hotkey.rs` | 全局热键：专用线程 RegisterHotKey + WM_HOTKEY 循环（仅 Windows）|
| `src/uia.rs` | UI Automation 专用 STA 线程：直读焦点控件选中文字/密码框检查（仅 Windows）|
| `src/clipboard.rs` | 剪贴板逐格式快照/恢复/读文本（划词兜底的前置保护，仅 Windows）|
| `src/selection.rs` | 划词编排：前台管理员探测 → UIA 读选区 → 剪贴板兜底（模拟 Ctrl+C，Alt 释放技巧）|
| `src/platform/` | 平台特定（Windows Job Object / Unix 进程组）|
| `config.yaml` | 配置（`auto_start`、`force_kill_on_exit`、`llama_port`、`ready_timeout_secs`、`selection_hotkey`）|

---

# 以下为旧 Java 版历史记录（归档参考）



## 项目概述

基于 Java 8 + llama.cpp + 腾讯 Hy 翻译模型的本地翻译 Web 服务。跨平台（Windows/Mac），单一代码库。用户习惯小窗口使用，界面需尽量紧凑。

## 架构

```
浏览器 → Java HTTP Server (7779) → llama-server (7780) → GGUF 模型推理
```

- Java 端口: 7779
- llama-server 端口: 7780
- 模型: 通过 `config.yaml` 配置，默认 `Hy-MT2-1.8B-Q4_K_M.gguf`
- 模型目录: `models/` 下放置 `.gguf` 文件

## 关键文件

| 文件 | 用途 |
|------|------|
| `src/TranslatorServer.java` | 全部后端：HTTP 服务器、子进程管理、翻译代理 |
| `config.yaml` | 模型和推理参数配置（修改后重启生效） |
| `web/index.html` | 翻译界面（无标题栏，紧凑布局） |
| `web/style.css` | 样式（固定 header/footer 32px，面板对齐） |
| `web/app.js` | 前端逻辑（自动语言检测） |
| `start.sh` / `start.bat` | Mac / Windows 启动脚本 |
| `stop.sh` / `stop.bat` | Mac / Windows 停止脚本 |
| `build.bat` | Windows 编译打包到 dist/ |
| `models/下载说明.txt` | 模型下载链接和说明 |

## 翻译逻辑

- **中文输入** → 自动翻译为英文（direction: `zh2en`）
- **非中文输入** → 同时翻译为中文 + 英文（direction: `en2both`）
- 支持 `de2en`（德语→英语）方向
- 无需手动选择语言方向

## 配置文件 (config.yaml)

```yaml
llamacpp_dir:                     # llama.cpp 目录（可选，留空自动检测）
model: Hy-MT2-1.8B-Q4_K_M.gguf  # models/ 目录下的文件名
temperature: 0.7
top_p: 0.6
top_k: 20
repeat_penalty: 1.05
max_tokens: 2048
context_size: 4096
```

- 无 config.yaml 时使用默认值，自动检测最大模型文件
- 推理参数同时影响 llama-server 启动和 API 请求

## 编译 & 运行

```bash
# Mac（一键启动）
./start.sh

# 手动编译运行
javac -source 8 -target 8 -encoding UTF-8 -d build src/TranslatorServer.java
cp -r web build/
cd build && java TranslatorServer

# Windows
build.bat          # 编译打包到 dist/
dist\start.bat     # 启动
```

## UI 设计要点

- 无标题栏，顶部仅一行状态栏（连接状态 + 语言检测信息）
- 双面板等高对齐：header/footer 固定 32px，textarea flex 撑满
- textarea resize: none，窗口小到 300px 高度仍可用
- body height: 100vh, overflow: hidden，面板始终填满视口

## 跨平台支持

- `detectLlamaBinary()` 通过 `isWindows()` 区分平台
- **Mac**: 优先用 PATH 中的 llama-server（brew install llama.cpp）
- **Windows**: 检测 `llama-*-bin-win-*` 目录下捆绑的 llama-server.exe
- 源代码单一代码库，通过 .sh/.bat 脚本区分启动方式

---

## 任务记录

### #1 [completed] Create TranslatorServer.java
Java 后端：HTTP 服务器 (com.sun.net.httpserver)、llama-server 子进程管理、翻译代理。使用 /v1/chat/completions 端点，无外部依赖，兼容 Java 8。

### #2 [completed] Create web frontend (HTML/CSS/JS)
前端翻译界面：双面板布局、自动语言检测（CJK 字符比例）、Ctrl+Enter 快捷键、周期性健康检查。

### #3 [completed] Test on Mac with llama.cpp
Mac + Q4_K_M 模型全方向测试通过：
- 英语→中文+英语 (en2both) ✓
- 中文→英语 (zh2en) ✓
- 德语→中文+英语 (en2both) ✓
- llama-server 端口 7780 ✓
- buildUserPrompt() 集成修复 ✓
- Windows llama.cpp 检测与 DLL 路径处理 ✓

### #4 [completed] 创建分发脚本
- `build.bat` — 编译、打 JAR、复制 web/llama/models 到 dist/
- `start.bat` — 检查依赖、延迟打开浏览器、启动 java -jar
- `stop.bat` — taskkill llama-server.exe + wmic 终止 translater.jar 进程
- `models/下载说明.txt` — Q4_K_M/Q8_0 下载链接

### #5 [completed] UI 紧凑化与对齐修复
- 移除标题栏和 controls 区，顶部仅保留一行状态栏
- 固定 panel-header/panel-footer 高度 32px，确保左右面板三条水平线对齐
- body 100vh + overflow hidden，面板填满视口
- 小窗口（300px 高）可用

### #6 [completed] YAML 配置 + Mac 支持
- 新增 `config.yaml`：可配置模型名称和推理参数
- `TranslatorServer.java`：加载 YAML 配置、cfg() 辅助方法
- `detectLlamaBinary()` 重构：Mac 优先 PATH，Windows 检测捆绑目录
- 新增 `start.sh` / `stop.sh`：Mac 启动/停止脚本
- `build.bat` 更新：打包时包含 config.yaml
- Mac 测试通过（homebrew llama-server + Hy-MT2 模型）

### #7 [completed] Enter 键触发翻译
- `app.js`：Enter 直接翻译，Shift+Enter 换行（替代原 Ctrl+Enter）
- web/ 已同步到 build/ 和 dist/

### #8 [completed] llamacpp_dir 配置 + .gitignore + README
- `config.yaml` 新增 `llamacpp_dir` 字段，可手动指定 llama-server 所在目录
- `detectLlamaBinary()` 优先检查配置的 `llamacpp_dir`
- `.gitignore` 补充 llama 二进制目录、build/dist 输出
- 新增 `README.md`

### 待做
- [ ] 打包为 ZIP 测试 Windows 部署

### #9 [completed] 代码审查修复（安全 + Bug + 效率）
- **绑定回环地址**：HTTP server 改为 `new InetSocketAddress(LLAMA_HOST, PORT)`（127.0.0.1），不再暴露到 LAN
- **收紧 CORS**：仅反射 `localhost`/`127.0.0.1` 来源，移除 `*`，防止任意网页调用本地 API
- **路径穿越修复**：`StaticFileHandler` 用 `getCanonicalFile()` 校验，越界请求返回 403
- **IME Enter 守卫**：`app.js` 排除 `e.isComposing / keyCode 229`，中文输入法确认候选不再误触发翻译
- **isCommandAvailable 修复**：`finally` 中 `destroy()` 探测进程，消除进程泄漏
- **en2both 单次双目标**：一次 prompt 产出中英，解析失败自动回退两次调用，延迟减半且不损正确性（新增 `splitBoth()`）
- **清理**：删除重复 `extractContent` 死分支、未用的 `callLlamaApi(String)` 重载；`shutdown()` 先 `destroy()` 再 3 秒后升级 `destroyForcibly()`
- `.gitignore` 补充 `.codegraph/` 和 `build/`
- 编译验证通过（javac -source 8）

  Codex --resume 422c54da-233d-443b-99cc-798e4d1cc54b

### #10 [completed] en2both 翻译结果显示 prompt 模板的修复
- **现象**：外文输入翻译时，结果显示 `[ZH]\n<Chinese translation>\n[EN]\n<English translation>` 这类 prompt 模板文本，而非真实翻译
- **初次假设（错误）**：以为是 prompt 字面量 `\\n` 导致，改为真实换行 `\n` —— 浏览器实测无效
- **真正根因**：Hy-MT2-1.8B 是专用翻译小模型，无法遵循"一次产出双语 + 格式标记"的复合指令；它把整个 prompt（含 `<Chinese translation>` 等格式示例）当作原文翻译并原样保留。模型输出里带 `[ZH]/[EN]` 标记，`splitBoth()` 误判解析成功，跳过了回退路径
- **修复**：`en2both` 直接走两次独立调用（一次中文、一次英文），不再尝试单次双目标；删除不再使用的 `splitBoth()`
- **浏览器实测通过**：`test`→`测试`/`test`、`Hello world...`→`你好世界...`/`Hello world...`、`你好...`→`Hello...`（zh2en 方向未受影响）
- 编译验证通过（javac -source 8），jar 已重新打包

### #11 [completed] Tauri 2 Mac 构建（macOS 26 / arm64）
- **环境**：本机 macOS 26.5 arm64，Node 24 / Rust 1.96 / Xcode CLT，aarch64-apple-darwin target
- **流程**：`npm install` → `npm run tauri build`，release 编译约 2m54s
- **产物**：`src-tauri/target/release/bundle/dmg/HYMT Translator_1.0.0_aarch64.dmg`（2.6MB）
- **验证**：Mach-O arm64 原生，`LSMinimumSystemVersion: 10.15`，可在 macOS 26 运行
- **签名状态**：未签名 + 未公证（按需求，由用户自行在系统设置里点"仍要打开"）
- **首次打开方案**（已写入 README）：
  - 方式 A：访达右键「打开」→「仍要打开」；若提示已损坏，去「系统设置 → 隐私与安全性」底部点「仍要打开」
  - 方式 B：终端 `xattr -cr "/Applications/HYMT Translator.app"` 清除 quarantine 隔离标记
- **编译告警**：`src/platform/unix.rs:12` 的 `use std::os::unix::process::CommandExt;` 未使用（非阻塞，留待清理）
- **遗留**：仅 arm64；Intel Mac 需加 `x86_64-apple-darwin` target 另行编译

### #12 [completed] Mac 用户资源迁移出 .app 包 + 齿轮按钮修复
- **问题 1**：`resolve_base_dir()` 返回 `current_exe().parent()`，Mac 上即 `HYMT Translator.app/Contents/MacOS/`。导致 `models/` 和 `config.yaml` 被定位到 .app 包内部，普通用户无法维护
- **问题 2**：齿轮按钮调 `cmd_open_config`，在 .app 内找不到 config.yaml（dmg 没打包），返回 Err，前端弹的 alert 被忽略 → 表现为"按下没反应"
- **修复**：`config.rs` 区分平台：
  - macOS：`app_support_dir()` = `~/Library/Application Support/HYMTTranslator`
  - 新增 `ensure_user_resources()`：首次启动幂等创建目录、写入带注释的默认 `config.yaml`（`include_str!("../../config.yaml")` 编译期嵌入模板）、创建 `models/`
  - `lib.rs` setup 阶段调用 `ensure_user_resources()`，保证齿轮按钮永远能打开到 config.yaml
  - Windows 行为完全不变（exe 同目录）
- **实测**：清空目录后启动，日志确认三步依次完成（初始化默认配置 → 创建 models/ → 加载配置），配置从新路径加载成功，`./llama` 相对路径正确相对于新 base_dir 解析
- 编译验证通过（cargo build --release），dmg 已重新打包
- README Mac 段落补充"用户资源位置"说明，告知用户去 `~/Library/Application Support/HYMTTranslator` 维护文件

### #13 [completed] 窗口关闭 bug 修复（引擎运行时按叉无反应）
- **现象**：引擎运行（ready/loading）时直接按窗口叉无任何反应；手动点「卸下引擎」让状态变 Stopped 后才能正常关闭
- **根因（默认值不一致）**：
  - 项目根 `config.yaml` 模板第 13 行写的是 `force_kill_on_exit: false`
  - Rust `AppConfig::default()` 兜底用的是 `default_true()` → **true**
  - 首次启动把模板原样拷贝到 `~/Library/Application Support/`，用户实际拿到 `false`
  - 关闭流程：引擎运行 → `on_window_event` 走 else 分支 → `api.prevent_close()` 阻止真正关闭 → 前端 `TitleBar.handleClose` 用 `setTimeout 100ms + confirm()` 兜底，但 `confirm()` 在 Tauri WebView 里不稳定（经常不弹），用户感知就是"按了没反应"
- **修复 1（核心）**：`config.yaml` 模板的 `force_kill_on_exit` 从 `false` 改为 `true`，与 Rust 默认值对齐。绝大多数场景按叉直接生效（`on_window_event` 走 stop_blocking → 真正关闭）
- **修复 2（兜底，处理用户显式设 false 的场景）**：
  - 前端 `TitleBar.svelte`：用 Svelte 模态框替代不可靠的 `confirm()`；监听 `engine://status`，用户在其它途径卸下引擎后若仍处于"待关闭"状态自动补 `destroyWindow()`
  - `window.ts`：新增 `destroyWindow()`（调 `appWindow.destroy()`，绕过 `prevent_close`，因为 destroy 不触发 `CloseRequested`）
  - 模态框「停止引擎并退出」→ `engineStop()` → 监听器收到 Stopped → `destroyWindow()`；1.5s 超时兜底
- **实测**：启动正常，引擎加载到 PID；类型检查（svelte-check）0 错 0 警告；cargo build --release 通过
- dmg 已重新打包

### #15 [completed] 默认模型切换到 Hy-MT3-1.8B
- **背景**：腾讯 2026-11 发布第三代翻译模型 Hy-MT3（1.8B/7B/30B-A3B），官方支持 102 种语言
- **变更**：`config.rs default_model()`、`config.yaml` 模板、README 的默认模型名从
  Hy-MT2 改为 `Hy-MT3-1.8B-Q4_K_M.gguf`（[tencent/Hy-MT3-1.8B-GGUF](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF)）
- **pack/models/**：放入 Hy-MT3-1.8B-Q4_K_M.gguf（1.25GB），Hy-MT2 保留作为备用
- **实测**（egui UI + 真实引擎）：1.5s 就绪；中文 → 英语质量良好（0.7s）；
  **法语 → 中英双语正常输出（0.9s）** —— Hy-MT2 时代法语遵循度差（原样返回），
  Hy-MT3 已解决，印证 102 语言支持
- **后续（同日）**：SUPPORTED_LANGUAGES 补回 French/Russian（含 detect.rs 中文标签、
  config.yaml 注释同步）；实测法语/俄语固定方向输出高质量译文
  （"Les livres sont l'échelle du progrès humain." / "Книги — это лестница человеческого прогресса."）

### #16 [todo] Mac 版构建与适配（待用户在 Mac 机器上处理）
- **构建**：`cargo build --release` 即可（rust ≥1.95），产物 `target/release/hymt-translator` 裸二进制；
  后续如需 .app/dmg 打包脚本再补（icons/icon.icns 已保留在仓库）
- **标题栏适配（重要）**：当前对所有平台统一 `with_decorations(false)`，macOS 上这样会
  失去红黄绿窗口按钮。建议参考 egui 0.37 官方示例 custom_window_frame：
  macOS 走 `with_fullsize_content_view(true) + with_titlebar_shown(false) + with_title_shown(false)`
  保留原生 traffic lights（eframe 提供 `frame.set_traffic_lights_position` 调位置），
  并跳过自绘的最小化/关闭按钮（`cfg!(target_os = "macos")` 分支）
- **已就绪的部分**（无需改动）：platform/unix.rs（setsid+killpg 防残留）、
  sysopen.rs（open 命令）、config.rs（用户资源在 `~/Library/Application Support/HYMTTranslator`）、
  build.rs（非 Windows 跳过图标嵌入，无 windres 依赖）、single_instance（非 Windows 空实现）、
  llama-server 检测（brew 安装走 PATH 自动命中）
- **验证清单**：brew llama.cpp + Hy-MT3 模型跑通翻译；关闭行为（killpg 收进程组）；
  Retina 下像素密度（eframe 处理 native_pixels_per_point，重点看字体清晰度）；
  标题栏拖动（BeginResize/StartDrag 在 macOS 无边框窗口的行为）

### #14 [completed] GUI 迁移：Tauri WebView2 → Rust 原生 egui（egui-native 分支）
- **动机**：去掉 WebView2 Runtime 依赖与 Node 工具链，产物为单文件 exe，拷走即用
- **技术选型**：eframe 0.37（glow 后端 + `system_fonts` 特性——经 DirectWrite/CoreText
  按需回退系统字体，中文渲染无需手动加载字体文件）
- **线程模型**：egui UI 线程 ──mpsc 命令──▶ backend 线程（tokio runtime 串行消费）；
  引擎状态用 `tokio::sync::watch` 广播（`borrow()` 随时读最新值，替代 Tauri 事件订阅）
- **复用**：config/llama/translate/logging/platform 五个模块原样迁移，
  仅 llama.rs 去掉 `AppHandle` 参数、emit 改 watch send
- **UI 移植**：自绘标题栏（拖动/最小化/关闭 + 退出确认 Modal）、工具栏（状态呼吸灯/
  启停按钮/目标语言下拉/齿轮文件夹按钮）、双面板（清空/复制/字符数/耗时）、底部状态栏；
  宽 <640 紧凑模式；Enter 翻译（渲染前 `consume_key` 防插入换行）；
  IME 守卫（`ImeEvent::Preedit/Commit` 后 300ms 内 Enter 不触发翻译）
- **关闭流程**：✕/Alt+F4 → 引擎运行时 CancelClose 拦截 → force_kill=true 发 StopEngine
  进 AwaitStop（引擎停或 5 秒超时后真关窗，Job Object 兜底）；false 弹确认模态框
- **单实例**：Windows 命名互斥量 `Local\HYMTTranslator`，二次启动 FindWindow 激活已有窗口后退出
- **release 构建**：cargo build --release 3m06s（rustc 1.97.1），cargo test 11 项全过
- **端到端实测**（独立测试目录 + pack/ 真实 llama-server + Q4_K_M 模型，egui UIAutomation 驱动）：
  - 启动链路：日志/配置加载 → llama-server spawn（Job Object 绑定无警告）→ 2.5s 就绪 ✓
  - 英文输入 → en2both 双语结果 + 耗时 0.9s +「已识别：外文 → 中文 & 英语」✓
  - 中文输入 → zh2en 单语结果 +「已识别：中文 → 英语」✓；复制按钮「已复制!」状态切换 ✓
  - force_kill_on_exit=true：WM_CLOSE（Alt+F4 等价）→ 自动停引擎 → 应用退出，双进程零残留，端口释放 ✓
  - force_kill_on_exit=false：WM_CLOSE → 弹「确认退出？」模态框；取消→窗口保留；确认→停引擎退出无残留 ✓
  - compact：窗口缩至 <640 逻辑宽，状态文字/快捷键提示/「目标」标签隐藏，核心控件保留 ✓
- **待人工确认**（锁屏环境无法测）：像素级中文渲染效果、真实 IME 组合输入时 Enter 不误触发、
  标题栏拖动、目标语言下拉展开样式
