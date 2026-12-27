# 托管桌面复测

## f6ae92c

两个平台都使用同一次提交的 Release 优化构建，启用 `ui-smoke`。每个桌面场景使用独立的临时配置和本地 SSH 服务器。目录中有原始运行时间、程序摘要和传输报告。

* [Windows Server 2025 x64](https://github.com/Horbin-Magician/nexterm/actions/runs/52159790331/job/161299036632) 的 [31 组用例](windows-server/f6ae92c/results.tsv)全部通过。使用稀疏源与稀疏服务端，实际传输和校验完整字节。[1 GiB](windows-server/f6ae92c/q08/1GiB/file-large.txt) 和 [10 GiB](windows-server/f6ae92c/q08/10GiB/file-large.txt) 的客户端峰值分别为 65.2 和 58.0 MiB，[差值](windows-server/f6ae92c/q08/summary.txt) −7.281 MiB。10 GiB 上传和下载期间回环回显 P95 分别为 35.2 和 114.7 ms，下载方向有高于 100 ms 的样本。
* [macOS 15.8.3 arm64](https://github.com/Horbin-Magician/nexterm/actions/runs/52159790331/job/161299037275) 的 [31 组用例](macos-arm64/f6ae92c/results.tsv)有 29 组通过。锁屏及窄窗口展开文件栏均通过。[10 GiB 普通文件](macos-arm64/f6ae92c/q08/10GiB/file-large.txt)上传 116.30 秒、下载 79.51 秒，三端 SHA-256 一致，回环回显 P95 分别为 33.6 和 75.5 ms。
* Mac 的 1 GiB 下载在回显索引 87 时已经结束。未采满 100 个传输中样本，不能认定该次通过或计算内存差值。24abf3e 之后的 Mac 托管测试为两个文件大小都指定 `--paced`，服务端每秒限 64 MiB，保留每个方向各 100 个独立样本和相同的并发设置。应用与默认的本地测试不限制带宽。
* Mac 的 M1 在管理操作上按左键后选项错误。Windows 本机复现了在两次绘制之间连续按 Tab 和左键导致的问题。f0133ea 在焦点切换当下设置默认操作，之后到达的回调保留新选择。Windows 复测覆盖连续按键、保存、凭据隔离和重连。

f6ae92c 的两个托管机均在约 60 秒内输入 120,000 行，末行编号均为 119999。Windows 保留了连续的 100,022 个序号，Mac 为 100,020 个。Windows 和 Mac 的 100 次本地 PTY 回显 P95 分别为 2.824 和 1.540 ms，30 秒滚动分别为 56.57 和 22.07 FPS，均未达到滚动目标。

## 7e771da 的短周期资源回收

每组固定五个会话，20 秒一轮，连续 72 轮。每轮切换标签、上传、断开并重连其中一个会话。首末六轮的常驻内存中位数不含第 0 轮，两个平台在关闭后均回到零个会话和零个 Tokio 任务。**两组时长均不足 72 小时。**

| 平台与工作流 | 前六轮 / 末六轮（字节） | 增幅 | 每轮样本与摘要 |
| --- | ---: | ---: | --- |
| [Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52157382582/job/161290696125) | 46,155,776 / 19,490,816 | −57.772% | [原始记录](windows-server/7e771da/q09/) |
| [macOS](https://github.com/Horbin-Magician/nexterm/actions/runs/52157382582/job/161290696155) | 92,479,488 / 105,463,808 | **+14.040%** | [原始记录](macos-arm64/7e771da/q09/) |

RSS 受系统内存回收策略影响。Mac 上第 9 到第 10 轮单次增长 9,830,400 字节。第 10 到第 72 轮合计增长 1,654,784 字节。主要增长和 [Windows 11 上首次分配历史缓冲](windows-x64/a900654/README.md)发生在相同轮次。7e771da 未逐窗记录缓存大小，仍需对照，不能据此排除持续增长。4290b6c 增加了终端退出和主动淘汰历史时回收缓存的处理，活动连接保留缓存以免重复分配。
