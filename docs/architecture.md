# 构建与架构

[返回项目主页](../README.md) · [使用与诊断](usage.md)

## 在 Windows x64 上构建

安装 Rustup、Visual Studio Build Tools 的“使用 C++ 的桌面开发”工作负载（含 MSVC x64 和 Windows SDK），以及 WebView2 Runtime。项目通过 [rust-toolchain.toml](../rust-toolchain.toml) 固定 Rust 1.101.0，首次构建会下载工具链和锁定的 Cargo 依赖。页面直接由 Rust 构建脚本打包，无需 Node.js。

在仓库根目录使用 PowerShell。

```powershell
cargo build --locked
cargo test --locked
.\scripts\build-windows.ps1 -Package
```

[打包脚本](../scripts/build-windows.ps1) 会检查 [WebView2 SDK](../third_party/webview2/README.md) 的文件哈希，运行格式检查、Clippy 和单元测试，构建优化版本，再用 `dumpbin` 检查运行时依赖。最后以模拟数据启动真实 WebView2 进行冒烟测试，需要可用的桌面会话。若要单独运行该检查，可执行 `.\target\release\CodexUsage.exe --smoke-test`。

加上 `-Package` 后，脚本从 [Cargo.toml](../Cargo.toml) 读取版本，生成 `dist\CodexUsage-<版本>-windows-x64.zip` 和同名的 `.sha256` 文件。发行包包含程序、离线使用说明和许可声明。打包前请退出正在使用该输出目录的旧实例。

## 一次刷新的流程

1. [页面](../ui/app.js) 通过 WebView2 消息调用 `refresh`。[Windows 窗口](../shell-windows/shell.cpp) 将数据请求交给 [Rust 桥接层](../src/bridge.rs)，顶栏窗口操作则直接调用 Win32 API。
2. [协议层](../src/protocol.rs) 校验请求版本、编号、方法和参数。[核心任务](../src/core.rs) 并行查询账户与扫描日志。已有任务运行时不会启动重复查询。
3. 每项任务完成后分别通知页面。`overview` 返回额度和 30 天概览，`getLocalUsage` 按天数与模型过滤本机数据。更改数据目录或 CLI 路径后会重建相应状态。
4. 页面用 SVG 绘制额度环和趋势图。[构建脚本](../build.rs) 通过 [ui-bundle](../tools/ui-bundle/mod.rs) 内嵌 HTML、样式和脚本，并计算内容安全策略所需的哈希。界面不依赖本地 HTTP 服务。

## 账户额度

[App Server 客户端](../src/app_server.rs) 启动 `codex.exe app-server --listen stdio://`，通过标准输入输出完成 `initialize` 和 `initialized` 握手，调用 `account/read` 与 `account/rateLimits/read`。单轮查询限时 30 秒。程序不通过 Shell 运行包装脚本，不主动请求刷新令牌。

[额度解析](../src/quota.rs) 优先读取多池结果，并兼容单池。窗口按实际时长显示。连接失败时，在允许的情况下使用日志快照并标明时间。已知未登录或登录方式不支持时隐藏快照。低额度提醒只使用实时结果。

## 本机用量

[日志索引](../src/logs.rs) 扫描 `sessions` 与 `archived_sessions`，跳过修改时间早于 31 天前的文件。索引保留已读偏移和文件指纹，重试不完整的末行，检测到截断或替换时重新读取。单行上限为 8 MiB。

- 同一文件有有效的 `token_usage_record` 时优先选用，使用 `response_id` 跨文件去重。没有 ID 的记录独立保留。
- 仅有旧格式时，按 `token_count` 累计值做差。计数下降后重新累计。新旧格式分别位于不同文件时仍可能存在重叠。
- [统计逻辑](../src/report.rs) 按本地自然日汇总，今天按小时展示。夏令时重复的小时合并。总量采用日志的 `total_tokens` 字段。额度窗口按左闭右开区间计算，缺少完整覆盖时返回未知。

[配置模块](../src/store.rs) 负责路径检测和设置持久化。用量索引保存在内存中，程序不将会话正文、账户标识或原始 RPC 数据写入自己的设置文件。
