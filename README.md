<h1 align="center">
  <img src="docs/assets/icon.svg" width="40" height="40" align="absmiddle" alt="">
  CodexUsage
</h1>

<p align="center">
  在 Windows 桌面查看 Codex 剩余额度、重置倒计时和各模型的 Token 用量。
</p>

<p align="center">
  <a href="https://github.com/xiaocheng121380/CodexUsage/releases/download/v0.2.2/CodexUsage-0.2.2-windows-x64.zip"><img src="docs/assets/download.svg" width="244" height="44" alt="下载 CodexUsage v0.2.2 Windows x64 便携版"></a>
</p>

<p align="center">
  <a href="https://github.com/xiaocheng121380/CodexUsage/releases/latest">最新版本</a> · <a href="docs/usage.md">使用指南</a> · <a href="docs/architecture.md">开发文档</a> · <a href="https://github.com/xiaocheng121380/CodexUsage/issues">反馈问题</a>
</p>

<p align="center">
  <a href="docs/screenshots/account-light.png"><img src="docs/screenshots/account-light.png" width="56%" alt="浅色主题下的账户额度、重置时间与近 30 天用量趋势"></a>
  <a href="docs/screenshots/usage-dark.png"><img src="docs/screenshots/usage-dark.png" width="40%" alt="深色主题下的本机用量、模型筛选与最近记录"></a>
  <br>
  <sub>截图使用示例数据 · <a href="docs/screenshots/account-dark.png">深色账户页</a> · <a href="docs/screenshots/usage-light.png">浅色用量页</a></sub>
</p>

## 快速开始

1. **下载并解压**　[Windows x64 便携版 v0.2.2](https://github.com/xiaocheng121380/CodexUsage/releases/download/v0.2.2/CodexUsage-0.2.2-windows-x64.zip) 适用于 Windows 10 / 11。程序尚未签名，建议先[核对 SHA-256](docs/usage.md#校验下载文件)。
2. **启动程序**　双击 `CodexUsage.exe`。如果系统缺少 [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)，请先安装运行时。
3. **查看额度**　用 ChatGPT 账户登录 [Codex CLI](https://github.com/openai/codex)，回到面板点击“刷新”。只看本机用量时，有会话日志即可。

> [!TIP]
> **升级前请先退出旧版。** 点击关闭或按 `Alt+F4` 会让程序留在托盘。右键托盘图标选择“退出”，再启动新版。

## 功能一览

<table>
  <thead>
    <tr><th align="left" width="104">功能</th><th align="left">使用方式</th></tr>
  </thead>
  <tbody>
    <tr><th scope="row">账户额度</th><td>查看剩余比例和重置倒计时，对比本期与上期的本机用量。</td></tr>
    <tr><th scope="row">额度提醒</th><td>默认每 60 秒刷新。实时剩余额度降至 10% 或以下时提醒，持续低额度时不重复通知。</td></tr>
    <tr><th scope="row">用量趋势</th><td>按小时查看今天的用量，或按天对比近 7 天、近 30 天的用量。悬停在柱形上可查看精确值。</td></tr>
    <tr><th scope="row">模型筛选</th><td>选择模型后，图表、缓存占比和最近 8 条记录一起更新。大数以万、亿、万亿显示。</td></tr>
    <tr><th scope="row">桌面操作</th><td>点击顶栏主题按钮切换深浅色，右键恢复跟随系统。点击托盘图标可重新打开窗口。</td></tr>
  </tbody>
</table>

## 数据与隐私

**账户额度**由本机 Codex CLI 联网查询。查询失败时，页面可能显示带有采集时间的日志快照。CodexUsage 不直接读取 `auth.json`，不发送对话，也不会执行额度重置。

**本机用量**在本地统计，默认读取 `CODEX_HOME` 或 `%USERPROFILE%\.codex` 下的会话日志。可在设置中更改数据目录和 `codex.exe` 路径。

<details>
<summary><strong>为什么本机用量和账户额度对不上？</strong></summary>

本机日志可能包含多个账户的历史记录，也可能缺少其他设备的用量。Token 数无法直接换算成账户的剩余百分比或账单金额。日志未覆盖完整额度周期时，卡片会显示“—”。

更多信息见[统计范围与常见问题](docs/usage.md#数据来自哪里)。

</details>

<details>
<summary><strong>如何从源码构建？</strong></summary>

在 Windows x64 上准备 Rustup、MSVC C++ x64 工具和 Windows SDK。仓库包含构建所需的 WebView2 SDK 文件，并通过 `rust-toolchain.toml` 固定 Rust 工具链。

```powershell
git clone https://github.com/xiaocheng121380/CodexUsage.git
cd CodexUsage
cargo build --release --locked
```

生成的程序位于 `target\release\CodexUsage.exe`。执行 `.\scripts\build-windows.ps1 -Package` 可运行检查、测试并打包。详见[构建与架构](docs/architecture.md)。

</details>

---

CodexUsage 是独立的社区项目，采用 [MIT 许可证](LICENSE)。[WebView2 SDK](third_party/webview2/README.md) 和 Rust 依赖保留各自的许可。
