# 5e8d10f 分发包核对

**这些摘要只适用于本次候选构建。安装用户请取[发布页的校验清单](https://github.com/Horbin-Magician/nexterm/releases/download/v0.1.0/SHA256SUMS)。** 不同提交生成的安装包和清单会有差异。

[Windows 构建](https://github.com/Horbin-Magician/nexterm/actions/runs/52188232988/job/161389416259)和 [Mac 构建](https://github.com/Horbin-Magician/nexterm/actions/runs/52188232988/job/161389416288)通过[汇合检查](https://github.com/Horbin-Magician/nexterm/actions/runs/52188232988/job/161389833979)。另行下载工作流产物 `18007064587`，大小 53,924,598 字节，整体 SHA-256 为 `8365ea94a52d58a9390c98537ef840246b5b02f9fd1a745ffa43c3e4c668ba24`。核对了包内 7 个文件、两个平台的记录、锁文件摘要、版本、ZIP 文件清单、资源与许可。原始 [SHA256SUMS](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/5e8d10f/SHA256SUMS) 和重算结果逐字节一致。

| 平台清单 | 系统 | 签名 | 窗口实测 |
| --- | --- | --- | --- |
| [Windows x64](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/5e8d10f/Nexterm-0.1.0-windows-x64.json) | Server 2025，10.0.26100 | 未签名 | [SSH 链接](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/zip-links.txt)、[文件对话框](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/zip-dialogs.txt) |
| [macOS arm64](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/5e8d10f/Nexterm-0.1.0-macos-arm64.json) | macOS 15.8.3 | 临时签名，未公证 | [SSH 链接](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/zip-links.txt)、[文件对话框未通过](https://github.com/Horbin-Magician/nexterm/actions/runs/52188232988/job/161389971123) |

三个通过的窗口作业均检查中文剪贴板、按回车后单次执行、单次登录、目录双向传输和退出。每次窗口日志中的程序摘要都与对应 ZIP 的可执行文件相同，往返文件的摘要一致。另一个 Mac 作业能观察到保存面板，向主进程投递 Escape 后等待面板关闭超时。

两端分别使用一次性账户运行系统凭据库测试。另各有 43 项独立协议测试，其中 Q07 均断开 50 路连接中的一路，余下 49 路保持可用，关闭后 100 个任务归零。见 [Windows 记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/protocol.txt)和 [Mac 记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/protocol.txt)。

## 桌面与性能

[Windows](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/results.tsv) 和 [Mac](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/results.tsv) 各通过 32 组桌面测试。性能用 `ui-smoke` 版本，两个平台均与 85d0ac4 使用相同的 Rust 源文件和锁文件。两个构建作业分别记录了 Rust 1.101.0。[Windows 测试机](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/build.txt)和 [Mac 测试机](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/build.txt)中列出的 1.100.1 是桌面作业本地安装的工具链版本。

| 单项，均为后台请求 | Windows Server | macOS |
| --- | --- | --- |
| 5 次启动中位值 / 最大值 | [105.898 / 158.379 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/quality/background/start.tsv) | [314.619 / 1,225.128 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/quality/background/start.tsv) |
| 空闲 CPU / 常驻内存峰值 | [0.5312% / 47,124,480 B](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/quality/background/summary.txt) | [0.0466% / 70,205,440 B](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/quality/background/summary.txt) |
| 双上传回环回显 P95，空闲 / 传输中 | [33.1 / 33.6 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/m4/tabs-latency.tsv) | [34.2 / 32.1 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/m4/tabs-latency.tsv) |
| 检查的连续编号行 | [100,022](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/quality/background/output.txt) | [100,020](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/quality/background/output.txt) |
| 1,000 个配置中检索 / 5 个活动标签切换 P95 | [38.234](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/m1/profile-search.tsv) / [19.552 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/m4/navigation.tsv) | [25.799](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/m1/profile-search.tsv) / [18.022 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/m4/navigation.tsv) |
| 10 GiB 比 1 GiB 峰值变化 | [−9.004 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/q08/summary.txt) | [+2.516 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/q08/summary.txt) |

回显、检索与切换均各取 100 次。Mac 有一次启动超过 1 秒，Q01 按 5 次的中位值判定。两平台输出序号都到 119999。

| 窗口与数据目录 | 本地回显 P95 | 30 秒投递数 / 产生数 | 投递事件生成间隔 P95 | 不同绘制位置 | 平均 FPS / 最长间隔 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Windows 后台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/quality/background) | 2.923 ms | 3,750 / 3,750 | 8.308 ms | 1,714 | 57.13 / 47.42 ms |
| [Windows 前台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/quality/foreground) | 3.071 ms | 3,750 / 3,750 | 8.367 ms | 1,674 | 55.80 / 46.95 ms |
| [Mac 后台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/quality/background) | 1.971 ms | 689 / 692 | 73.218 ms | 660 | 22.00 / 86.46 ms |
| [Mac 前台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/quality/foreground) | 1.938 ms | 704 / 704 | 73.056 ms | 680 | 22.67 / 87.18 ms |

4 次滚动均低于目标。Mac 改用 Mach 绝对时间后，输入生成间隔 P95 仍超过 73 ms，远高于预设 8 ms。该样本未向应用提供每秒 60 次滚轮输入。原始记录保留输入、接收和绘制时间，前后台均按开始和结束时的实际窗口状态核对。

## 大文件传输期间的回环回显

| 平台与文件 | 上传 P95 / 最大值 | 下载 P95 / 最大值 |
| --- | ---: | ---: |
| [Windows 1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/q08/1GiB/file-large.txt) | 35.6 / 47.0 ms | **160.6 / 381.3 ms** |
| [Windows 10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/5e8d10f/q08/10GiB/file-large.txt) | 35.4 / 50.9 ms | **128.3 / 352.0 ms** |
| [Mac 1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/q08/1GiB/file-large.txt) | 33.0 / 36.2 ms | 45.6 / 90.8 ms |
| [Mac 10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/5e8d10f/q08/10GiB/file-large.txt) | 29.8 / 37.2 ms | 39.5 / 81.7 ms |

Windows 的数据源和服务端为稀疏文件，下载件为普通文件。Mac 使用普通文件，测试服务端每个方向限速 64 MiB/s。四次往返均传输了全部字节，源文件、服务器和下载文件的 SHA-256 分别一致。Windows 两次下载的回显 P95 都高于 100 ms，原因尚未定位。[Windows 11 普通文件](../windows-x64/85d0ac4/README.md#检索与传输)的相应结果是 40.1 与 39.0 ms。Q04 正式判定要求在物理局域网测试空闲与上传回显，以上为回环补充数据。
