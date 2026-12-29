# 托管桌面复测

## f6ae92c

两个平台都使用同一次提交的 Release 优化构建，启用 `ui-smoke`。每个桌面场景使用独立的临时配置和本地 SSH 服务器。[v0.1.0 归档](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0)保留了原始运行时间、程序摘要和传输报告。

* [Windows Server 2025 x64](https://github.com/Horbin-Magician/nexterm/actions/runs/52159790331/job/161299036632) 的 [31 组用例](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/f6ae92c/results.tsv)全部通过。使用稀疏源与稀疏服务端，实际传输和校验完整字节。[1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/f6ae92c/q08/1GiB/file-large.txt) 和 [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/f6ae92c/q08/10GiB/file-large.txt) 的客户端峰值分别为 65.2 和 58.0 MiB，[差值](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/f6ae92c/q08/summary.txt) −7.281 MiB。10 GiB 上传和下载期间回环回显 P95 分别为 35.2 和 114.7 ms，下载方向有高于 100 ms 的样本。
* [macOS 15.8.3 arm64](https://github.com/Horbin-Magician/nexterm/actions/runs/52159790331/job/161299037275) 的 [31 组用例](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/f6ae92c/results.tsv)有 29 组通过。锁屏及窄窗口展开文件栏均通过。[10 GiB 普通文件](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/f6ae92c/q08/10GiB/file-large.txt)上传 116.30 秒、下载 79.51 秒，三端 SHA-256 一致，回环回显 P95 分别为 33.6 和 75.5 ms。
* Mac 的 1 GiB 下载在回显索引 87 时已经结束。未采满 100 个传输中样本，不能认定该次通过或计算内存差值。24abf3e 之后的 Mac 托管测试为两个文件大小都指定 `--paced`，服务端每秒限 64 MiB，保留每个方向各 100 个独立样本和相同的并发设置。应用与默认的本地测试不限制带宽。
* Mac 的 M1 在管理操作上按左键后选项错误。Windows 本机复现了在两次绘制之间连续按 Tab 和左键导致的问题。f0133ea 在焦点切换当下设置默认操作，之后到达的回调保留新选择。Windows 复测覆盖连续按键、保存、凭据隔离和重连。

f6ae92c 的两个托管机均在约 60 秒内输入 120,000 行，末行编号均为 119999。Windows 保留了连续的 100,022 个序号，Mac 为 100,020 个。Windows 和 Mac 的 100 次本地 PTY 回显 P95 分别为 2.824 和 1.540 ms，30 秒滚动分别为 56.57 和 22.07 FPS，均未达到滚动目标。

## 7e771da 的短周期资源回收

每组固定五个会话，20 秒一轮，连续 72 轮。每轮切换标签、上传、断开并重连其中一个会话。首末六轮的常驻内存中位数不含第 0 轮，两个平台在关闭后均回到零个会话和零个 Tokio 任务。**两组时长均不足 72 小时。**

| 平台与工作流 | 前六轮 / 末六轮（字节） | 增幅 | 每轮样本与摘要 |
| --- | ---: | ---: | --- |
| [Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52157382582/job/161290696125) | 46,155,776 / 19,490,816 | −57.772% | [原始记录](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/7e771da/q09) |
| [macOS](https://github.com/Horbin-Magician/nexterm/actions/runs/52157382582/job/161290696155) | 92,479,488 / 105,463,808 | **+14.040%** | [原始记录](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/7e771da/q09) |

RSS 受系统内存回收策略影响。Mac 上第 9 到第 10 轮单次增长 9,830,400 字节。第 10 到第 72 轮合计增长 1,654,784 字节。主要增长和 [Windows 11 上首次分配历史缓冲](windows-x64/a900654/README.md)发生在相同轮次。7e771da 未逐窗记录缓存大小，仍需对照，不能据此排除持续增长。4290b6c 增加了终端退出和主动淘汰历史时回收缓存的处理，活动连接保留缓存以免重复分配。

## 87ccea2 的首次历史分配

两组都在第 10 轮首次向上滚动出 2 行，四个持续连接的窗格在第 72 轮各保留 126 行。所有 73 个采样点（含预热）都有 5 个连接、20 个 Tokio 任务，结束后均回到零。时间间隔为 20 秒，不能替代按小时采集。

| 平台与工作流 | 桌面用例 | 第 9 至 10 轮 RSS 增量（字节） | 前六轮 / 末六轮中位值（字节） | 增幅与样本 |
| --- | --- | ---: | ---: | --- |
| [Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52164274971/job/161313221313) | [32 / 32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/87ccea2/results.tsv) | 4,317,184 | 46,106,624 / 19,451,904 | [−57.811%](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/87ccea2/q09/cold) |
| [macOS](https://github.com/Horbin-Magician/nexterm/actions/runs/52164274971/job/161313221230) | [30 / 32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/87ccea2/results.tsv) | 9,912,320 | 91,865,088 / 103,874,560 | [**+13.073%**](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/87ccea2/q09/cold) |

Windows [Q08](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/87ccea2/q08/summary.txt) 的 10 GiB 和 1 GiB 峰值相差 −8.449 MiB。Mac [10 GiB 通过](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/87ccea2/q08/10GiB/file-large.txt)，1 GiB 在回显索引 93 时已结束，M1 的连续按键也未通过。该构建早于 f0133ea 和 24abf3e。Mac 的 30 秒滚动共投递 672 个事件，绘制 654 次。成功投递的事件生成间隔 P95 为 73.580 ms，生成到投递的等待 P95 为 0.191 ms，实际平均 21.80 FPS。

另见 [Windows 11 首屏尺寸对照](windows-x64/6c2c8bf/README.md)和[正式 ZIP 的独立复测](../../verification.md#使用-zip-中的正式程序登录和传输)。此表的分母只统计桌面套件，未计入单独的打包和安装作业。

## 672ac75 的完整桌面套件

两端都完成了全部 32 个桌面场景。Windows 因磁盘空间采用稀疏源文件和服务端文件，两种大小的上传、下载和哈希仍覆盖完整文件。macOS 使用普通文件，测试服务每个方向限速 64 MiB/s，保证传输期间有时间收集 100 次回显。所有文件的三端 SHA-256 一致。这里测的是回环，不用于判断物理局域网是否达标。

| 平台与工作流 | 通过数 | 启动中位值 / 空闲单核 CPU | 本地回显 P95 | 30 秒滚动 / 最长间隔 | 1 GiB / 10 GiB 峰值差 | 10 GiB 上传 / 下载期间回显 P95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52170332154/job/161331478401) | [32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/results.tsv) | [103.359 ms / 0.8125%](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/quality/summary.txt) | [3.185 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/quality/echo.txt) | [50.97 FPS / 65.45 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/quality/scroll.txt) | [−7.484 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/q08/summary.txt) | [35.8 / 82.3 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/q08/10GiB/file-large.txt) |
| [macOS](https://github.com/Horbin-Magician/nexterm/actions/runs/52170332154/job/161331478332) | [32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/results.tsv) | [198.256 ms / 0.0333%](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/quality/summary.txt) | [1.720 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/quality/echo.txt) | [21.93 FPS / 87.94 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/quality/scroll.txt) | [+6.109 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/q08/summary.txt) | [29.8 / 49.4 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/q08/10GiB/file-large.txt) |

表中差值为 10 GiB 峰值减去 1 GiB 峰值。查看 [Windows 1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/q08/1GiB/file-large.txt) 和 [Mac 1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/q08/1GiB/file-large.txt) 原始报告。Windows 生成 3,750 个定时输入，成功投递 3,635 个，绘制 1,529 次。Mac 生成 685 个，成功投递 684 个，绘制 658 次。两组都低于 60 FPS。连续输出 12 万行后，[Windows](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/672ac75/quality/output.txt) 和 [Mac](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/672ac75/quality/output.txt) 分别保留连续的 100,022 和 100,020 行，均能定位最后一行。

该次独立的 [Windows ZIP 作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52170332154/job/161332021191)在原生另存为对话框关闭后未找到指定的文件。它不计入 32 个桌面场景。后续版本单独验证取消、默认文件名、自定义路径和多选。

## 0d59485 的滚动历史对照

这一构建早于 9d6c20f 和 6c2c8bf。两端各执行两组 72 轮恢复测试，目标间隔 20 秒，每组约 24 分钟。第一组从空历史开始，第二组在 4 个持续连接的窗格各写入 180 行。各组均有含预热在内的 73 个不同文件摘要，只有标签 1 重连，标签 4 传输。每次采样都有 5 个会话、20 个运行时任务，关闭后全部回到 0。

| 平台与作业 | 起始状态 | 历史行数 | 第 9 到 10 轮 RSS 之差 | 首末各六轮中位值（字节） | 变化 |
| --- | --- | ---: | ---: | ---: | ---: |
| [Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52167803379/job/161322755999) | [空](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/0d59485/q09/cold) | 0 → 126 | +4,087,808 | 46,071,808 / 19,462,144 | −57.757% |
| Windows Server | [预填](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/0d59485/q09/warm) | 163 → 307 | −4,349,952 | 55,113,728 / 19,560,448 | −64.509% |
| [macOS](https://github.com/Horbin-Magician/nexterm/actions/runs/52167803379/job/161322756003) | [空](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/0d59485/q09/cold) | 0 → 126 | +10,207,232 | 91,611,136 / 104,185,856 | **+13.726%** |
| macOS | [预填](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/0d59485/q09/warm) | 163 → 307 | +114,688 | 102,113,280 / 103,907,328 | +1.757% |

Mac 空历史组第 10 轮首次滚动时，RSS 增加超过 10 MB，从那时到第 72 轮净增 1,196,032 字节。预填组第 10 轮没有同量级跳升，初始占用比空历史组更高。Windows 的工作集在过程中大幅收缩，降幅不等同于应用主动释放的堆空间。上述区间均不足 72 小时。

[Windows 桌面](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/0d59485/results.tsv)与[Mac 桌面](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/0d59485/results.tsv)均为 32/32。两轮 Q08 客户端峰值差分别为 [−0.191 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/0d59485/q08/summary.txt)和 [+7.547 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/0d59485/q08/summary.txt)。[Windows 10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/0d59485/q08/10GiB/file-large.txt)使用稀疏源和服务端，[Mac 10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/0d59485/q08/10GiB/file-large.txt)使用普通文件，测试服务双向限速 64 MiB/s。完整传输字节数与三端摘要均已核验。

## f869cba 的 128 行初始历史

在 9d6c20f 限制新窗格第一次分配的历史行数之后，两台托管机分别从空历史和预填 180 行起步。每组运行 72 轮，间隔 20 秒。逐项核对周期序号、文件摘要和 5 个会话，关闭后会话、任务归零。每个链接收录样本、窗格状态与程序摘要。

| 平台与作业 | 起始状态 | 历史行数 | 第 9 到 10 轮 RSS 之差 | 首末各六轮中位值（字节） | 变化 |
| --- | --- | ---: | ---: | ---: | ---: |
| [Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52173479166/job/161343052358) | [空](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/f869cba/q09/cold) | 0 → 126 | +2,035,712 | 46,811,136 / 19,886,080 | −57.518% |
| Windows Server | [预填](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/f869cba/q09/warm) | 163 → 307 | −4,964,352 | 56,330,240 / 19,904,512 | −64.665% |
| [macOS](https://github.com/Horbin-Magician/nexterm/actions/runs/52173479166/job/161343052383) | [空](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/f869cba/q09/cold) | 0 → 126 | +7,651,328 | 93,732,864 / 103,677,952 | **+10.610%** |
| macOS | [预填](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/f869cba/q09/warm) | 163 → 307 | +196,608 | 104,144,896 / 105,889,792 | +1.675% |

Mac 空历史组第 10 轮的增量小于 0d59485，首末两组中位值的变化仍超过 10%。这 72 轮未越过 128 行的下一次扩容。另见 [Windows 11 的 160 轮对照](windows-x64/addf6e3/README.md#应用内重复传输与重连)。这些结果均不满足 Q09 时长。

[Windows](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/f869cba/results.tsv)与[Mac](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/f869cba/results.tsv)另跑了 32 组桌面测试，各 31 组通过。M0 启动时引用了测试组合命令未定义的 `gui` 选项。71ae0fd 修正了参数读取，[后续](#99335cd-的窗口激活对照)两端 32 组均通过。

## 99335cd 的窗口激活对照

[Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52177068521/job/161351447033) 和 [Mac](https://github.com/Horbin-Magician/nexterm/actions/runs/52177068521/job/161351447038) 各用同一份 Release 测试程序先在后台测量，再用前台窗口重复。记录窗口在滚动起止时是否激活，仅统计 30 秒内不同的实际绘制位置。每行链接均含输入与帧统计、100 次键盘回显和输出负载结果。

| 平台与状态 | 键盘 P95 | 已投递 / 已生成 | 已投递输入的生成间隔 P95 | 不同绘制位置 | 平均 FPS | 最长间隔 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Windows 后台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/99335cd/quality/background) | 2.162 ms | 3,721 / 3,750 | 8.401 ms | 1,618 | 53.93 | 48.15 ms |
| [Windows 前台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/99335cd/quality/foreground) | 2.269 ms | 3,750 / 3,750 | 8.336 ms | 1,684 | 56.13 | 47.29 ms |
| [Mac 后台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/99335cd/quality/background) | 1.384 ms | 671 / 673 | 73.425 ms | 646 | 21.53 | 87.53 ms |
| [Mac 前台](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/99335cd/quality/foreground) | 1.283 ms | 688 / 690 | 72.682 ms | 646 | 21.53 | 87.18 ms |

两台均未达到 60 FPS。Mac 生成的输入每秒约 23 次，切至前台未消除这个限制。测试线程原定每 8 ms 产生一次输入，延误后不会补发。上述测试不能测出高刷新率屏幕的滚动上限。两端各两轮输出都读回了以 119999 结束的连续序列。

[Windows 32/32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/99335cd/results.tsv) 和 [Mac 32/32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/99335cd/results.tsv)。[Windows](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/99335cd/q08/summary.txt) 和 [Mac](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/99335cd/q08/summary.txt) 10 GiB 相对 1 GiB 常驻内存峰值变化分别为 −2.590、+6.156 MiB。两端三份摘要相同。[Windows 1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/99335cd/q08/1GiB/file-large.txt) 下载期间的回环回显 P95 达到 175.6 ms，最大 618.0 ms。[同机 10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/99335cd/q08/10GiB/file-large.txt) 为 50.8 ms。Windows 源文件和服务端使用稀疏文件。[Mac 1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/99335cd/q08/1GiB/file-large.txt) 和 [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/99335cd/q08/10GiB/file-large.txt) 使用普通文件，服务端限速 64 MiB/s。Q04 的双上传回环回显 P95 为 [Windows 34.1 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/99335cd/m4/tabs-bench.txt)、[Mac 30.4 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/99335cd/m4/tabs-bench.txt)，物理局域网待验。

## d977bcf 的逐步扩容复测

[Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52184928781/job/161378170342) 和 [Mac](https://github.com/Horbin-Magician/nexterm/actions/runs/52184928781/job/161378170258) 各运行两组 72 轮，间隔 20 秒。每组约 24 分钟。预热与各轮都核对 5 个会话、20 个活动任务、重连代次、传输归属和 2 MiB 样本的 SHA-256。四组关闭后会话和后台任务全部回到零。

| 平台与起始状态 | 历史行数 | 第 9 到 10 轮 RSS 差值 | 第 64 到 65 轮 RSS 差值 | 首末各六轮 RSS 中位值（字节） | 变化 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Windows 空](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/d977bcf/q09/cold) | 0 → 126 | −4,210,688 | +1,310,720 | 47,304,704 / 20,862,976 | −55.897% |
| [Windows 预填](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-server/d977bcf/q09/warm) | 163 → 307 | −3,502,080 | +32,768 | 48,912,384 / 19,734,528 | −59.653% |
| [Mac 空](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/d977bcf/q09/cold) | 0 → 126 | +212,992 | +835,584 | 94,363,648 / 98,074,624 | +3.933% |
| [Mac 预填](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/macos-arm64/d977bcf/q09/warm) | 163 → 307 | +32,768 | 0 | 97,452,032 / 102,154,240 | +4.825% |

与 f869cba 对照，四个持续连接窗格的历史行数一致。空历史组第 10 轮出现 2 行历史，Mac 该轮内存增幅从 7,651,328 降到 212,992 字节。第 65 轮有 112 行历史，达到预留 128 行的 7/8，开始向 256 行扩容。Mac 两组首末中位值增幅均小于 10%。Windows 工作集在运行中显著收缩，数据可能受系统回收物理页影响。详见[历史增长策略与独立对照](windows-x64/addf6e3/README.md)。这些短时测试均不满足 Q09 的 72 小时要求。

[Windows 窗口回归](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/d977bcf/results.tsv)和 [Mac 窗口回归](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/d977bcf/results.tsv)各 32/32。1 和 10 GiB 的三端摘要一致，峰值差分别为 [−8.727 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/d977bcf/q08/summary.txt)、[+4.516 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/d977bcf/q08/summary.txt)。[Windows 10 GiB 下载](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/d977bcf/q08/10GiB/file-large.txt)时回显 P95 为 115.9 ms。上述窗口作业与 ZIP 系统对话框测试分开计数。

解压 [v0.1.0 源码包](https://github.com/Horbin-Magician/nexterm/archive/refs/tags/v0.1.0.zip)，在解压出的项目根目录运行以下命令，可用[离线复核工具](../../../tests/soak_report.py)检查这两份空历史样本。预填样本使用相邻的 `warm` 目录。完整 72 小时检查再加 `--require-full`。

```sh
python tests/soak_report.py docs/evidence/0.1.0/windows-server/d977bcf/q09/cold docs/evidence/0.1.0/macos-arm64/d977bcf/q09/cold
```
