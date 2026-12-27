# CodexUsage 使用说明

[项目主页](https://github.com/xiaocheng121380/CodexUsage) · [下载版本](https://github.com/xiaocheng121380/CodexUsage/releases/latest) · [报告问题](https://github.com/xiaocheng121380/CodexUsage/issues)

CodexUsage 适用于 Windows 10/11 x64。解压整个便携包，双击 `CodexUsage.exe`。界面依赖系统的 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。程序未签名，Windows 可能显示安全提示。

## 校验下载文件

从同一版发布页下载 Windows ZIP 和对应的 `.zip.sha256` 文件，放在同一目录。在该目录打开 PowerShell，运行以下命令。其他版本请把文件名改成实际下载的名称。

```powershell
$file = 'CodexUsage-0.2.2-windows-x64.zip'
$expected = (Get-Content -LiteralPath "$file.sha256" -Raw).Split(' ')[0]
(Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -eq $expected
```

返回 `True` 表示压缩包和校验值一致。如果返回 `False`，请先检查版本与文件来源，再重新下载。

## 日常操作

| 操作 | 方法 |
| --- | --- |
| 查看账户 | 在本机 Codex CLI 使用 ChatGPT 账户登录，再打开“账户额度”并刷新。程序不附带 CLI。 |
| 看用量 | 在“本机用量”选择时间范围和模型，悬停在数字或柱形上查看完整计数。 |
| 切换主题 | 左键点击顶栏的太阳或月亮切换深浅色，右键点击恢复跟随系统。 |
| 刷新 | 点击“刷新”立即查询。默认每轮完成后等待 60 秒再次刷新，设置里可以关闭。 |
| 隐藏和恢复 | 点击关闭或按 `Alt+F4` 隐藏到托盘。点击托盘图标或再次运行程序即可恢复。托盘不可用时会最小化到任务栏。 |
| 退出和升级 | 右键托盘图标选择“退出”，或在设置中点“退出程序”。确认旧版退出后再运行新版，否则系统会唤回旧窗口。 |

有实时额度窗口剩余 10% 或更低时，应用会显示提示并尝试发送系统通知。同一窗口持续低额度时不会反复发送通知。Windows 通知设置可能影响送达。页面上的可用重置次数仅供查看。

## 数据来自哪里

- 实时额度由本机 `codex.exe` 联网查询。设置里可以手动选择可信的可执行文件。应用不会要求你粘贴登录令牌。查询失败时可能显示橙色的日志快照，请留意采集时间。
- 用量来自数据目录内 `sessions` 和 `archived_sessions` 下的 JSONL 日志。读取顺序为设置中指定的目录、环境变量 `CODEX_HOME`、默认目录 `%USERPROFILE%\.codex`。选择目录时请选包含 `sessions` 的上一级。
- 每天按本地时区划分，近 7 天和近 30 天都包含今天。缓存占比为缓存输入总数除以输入总数。缓存输入已经计入输入，推理已经计入输出，无需重复相加。
- 本机统计可能包含不同账户的历史记录。其他设备、尚未写入的请求和仅存于数据库的记录都不在统计范围内。日志不足以覆盖完整额度周期时，本期或上期用量显示“—”。
- 设置和 WebView2 数据保存在 `%LOCALAPPDATA%\CodexUsage\Desktop`。在设置里选择“恢复自动检测路径”会同时清除手动指定的 CLI 和数据目录路径。

## 常见问题

**为什么有本机用量，账户页却没有额度？**

确认 CLI 已使用 ChatGPT 账户登录，并检查设置里显示的 `codex.exe` 和数据目录。未登录或使用 API Key 时，程序仍可统计已有日志。

**为什么图表没有用量？**

先改为“近 30 天”和“全部模型”，再检查日志目录。未写完的末行会在后续刷新时重读。页面会提示不可读的路径数和异常记录数。

**如何反馈问题？**

在程序所在目录打开 PowerShell，执行一次诊断。该命令会读取本机日志并通过 CLI 查询账户额度。

```powershell
.\CodexUsage.exe --diagnose | Out-String
```

诊断结果包含版本、查询状态、记录数与耗时等信息。报告问题前请检查内容，只附与问题有关的字段。不要上传原始会话、`auth.json`、访问令牌或含个人信息的截图。

## 许可

CodexUsage 采用 MIT 许可证。发行包中的 `LICENSE`、`WebView2-LICENSE.txt`、`WebView2-NOTICE.txt` 和 `Rust-NOTICES.txt` 包含项目与第三方组件的许可声明。
