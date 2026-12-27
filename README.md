# CodexUsage

在 Windows 桌面查看 Codex 账户的剩余额度、下次重置时间，以及这台电脑上的 Token 用量。解压即用，关闭窗口后可以留在系统托盘。

**[下载 Windows x64 便携版](https://github.com/xiaocheng121380/CodexUsage/releases/latest)** · [使用说明](docs/usage.md) · [构建与架构](docs/architecture.md) · [反馈问题](https://github.com/xiaocheng121380/CodexUsage/issues)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/account-dark.png">
  <img src="docs/screenshots/account-light.png" width="960" alt="账户额度页面，显示剩余百分比、重置倒计时、本期与上期用量，以及近 30 天趋势">
</picture>

*截图使用模拟数据。实际可见的额度窗口、套餐和重置次数取决于 Codex 返回的结果。*

## 开始使用

1. 在 [Releases](https://github.com/xiaocheng121380/CodexUsage/releases) 下载名称以 `-windows-x64.zip` 结尾的压缩包。程序尚未签名，建议用同页的 `.sha256` 文件[核对下载内容](docs/usage.md#校验下载文件)。
2. 在 Windows 10 或 11 x64 上解压，双击 `CodexUsage.exe`。如果系统缺少 [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)，请先安装运行时。
3. 查看实时额度需要本机已安装 [Codex CLI](https://github.com/openai/codex) 并使用 ChatGPT 账户登录。已有会话日志时，即使实时查询不可用，也能查看本机统计。

**从旧版本升级时**，请先右键托盘图标选择“退出”，再运行新版。直接关闭窗口会保留旧进程，再次启动只会唤回已有窗口。

## 看懂两页数据

**账户额度**显示各个额度窗口还剩多少、何时重置。默认每 60 秒刷新一次。实时剩余比例降至 10% 或以下时，应用会提醒你。如果实时查询失败，页面可能显示标有采集时间的“日志快照”。

**本机用量**可以看今天的小时分布，也可以对比近 7 天、近 30 天的每日用量。按模型筛选后，图表、缓存占比和最近 8 条记录会一起更新。大数按万、亿、万亿显示，悬停可查看精确值。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/usage-dark.png">
  <img src="docs/screenshots/usage-light.png" width="960" alt="本机用量页面，显示日期范围、模型筛选、每日 Token 柱状图和最近记录">
</picture>

本机用量只覆盖当前数据目录中的会话日志，可能混合多个账户，也不包含其他设备的记录。它不能用来推算账户账单或剩余额度。日志覆盖不足时，额度卡片会用“—”表示未知。

## 隐私和设置

- CodexUsage 是独立的社区项目。它通过本机 Codex CLI 联网查询账户额度，登录凭据由 CLI 管理。程序不直接读取 `auth.json`，不会自动发送对话或执行额度重置。
- 用量统计在本机完成。默认从 `CODEX_HOME` 或 `%USERPROFILE%\.codex` 读取日志，设置里可以改选数据目录和可信的 `codex.exe`。
- 点击顶栏的太阳或月亮切换深浅色，右键点击可恢复跟随系统。托盘运行期间仍可自动刷新，开关在设置里。

## 从源码构建

准备 Windows x64、Rustup、Visual Studio 的 MSVC C++ x64 工具和 Windows SDK。仓库固定 Rust 工具链，并包含构建所需的 WebView2 SDK 文件。

```powershell
git clone https://github.com/xiaocheng121380/CodexUsage.git
cd CodexUsage
cargo build --release --locked
```

生成的程序位于 `target\release\CodexUsage.exe`。执行 `.\scripts\build-windows.ps1 -Package` 可运行检查、测试并生成便携包。详见[开发说明](docs/architecture.md)。

## 许可

项目代码采用 [MIT 许可证](LICENSE)。[WebView2 SDK](third_party/webview2/README.md) 和 Rust 依赖保留各自的许可，便携包内附相关声明。
