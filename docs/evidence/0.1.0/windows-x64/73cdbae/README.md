# Windows 11 输入、绘制与 OpenSSH 复测

于 2026-12-27 21:36:38 UTC 在 Windows 11 Pro x64、Ryzen 7 8845HS、Radeon 780M、3840 × 2160、200%、60 Hz 上运行。与[上一轮](../cefc3d6/README.md)使用相同的测试流程，另在记录中加入滚轮事件间隔、分发延迟、测量开始和结束时的窗口激活状态。测试使用后台窗口，另有四个按小时采样的进程。见[环境、版本与二进制摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/build.txt)。

运行 `python tests/quality.py --prebuilt startup echo output linux`。每次启动使用新的配置目录和新进程，保留系统文件缓存。首键耗时依据收到按键的程序内时间戳计算。此前脚本有一次读到刚重命名的文件时遇到共享冲突，修正后完整重跑。

| 指标 | 实测 | 记录 |
| --- | --- | --- |
| Q01 启动 | 5 次，首键中位数 146.794 ms，最大值 588.024 ms | [逐次耗时](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/start.tsv) |
| Q02 空闲 | 预热 60 秒，采样 300 秒。平均占单核 0.6667%，进程常驻峰值 65,978,368 字节 | [逐秒用量](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/idle.tsv) · [汇总](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/summary.txt) |
| Q03 本地 PTY | 100 次，P50 1.032 ms，P95 1.548 ms，最大值 2.064 ms | [原始数据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/echo.tsv) · [分布与激活状态](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/echo.txt) |
| Q03 持续滚动 | 30 秒 1,799 个不同绘制位置，59.97 FPS，**低于 60**。最长帧间隔 19.74 ms。期间单核占用 15.62% | [绘制时间](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/scroll.tsv) · [滚动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/scroll.txt) · [CPU](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/scroll-cpu.txt) |
| Q04 OpenSSH | Linux 来宾经隔离虚拟网卡双向传输 64 MiB，往返摘要一致。空闲、上传和下载各取 100 次回显，P95 分别为 32.5、54.8、39.4 ms | [逐次数据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/linux.tsv) · [分布与摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/linux.txt) |
| Q05 连续输出 | 约 60 秒写入 120,000 行 × 80 列，保留历史 100,000 行，含可见区的 100,022 个序号连续。期间完成查找、取消与滚动，末行 119999 | [历史与绘制](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/output.txt) |

[滚轮输入统计](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/73cdbae/input.tsv)由 `tests/scroll_report.py` 生成。共投递 3,750 次，每次 3 行，生成间隔 P95 为 8.468 ms，生成至投递 P95 为 1.198 ms。客户端收到 3,670 个不同视口，最后一次绘制涵盖第 3,748 个事件。末尾 2 次未在区间内绘制，未计入帧数。合并同一帧内的事件后，已绘制输入从投递到首次呈现其位置或更远位置的 P95 为 16.927 ms。这里按 GPUI 的绘制回调计时，键盘首字回显单独测量。

本次使用 60 Hz 屏和虚拟网卡，高刷新率屏幕与规定的物理局域网仍待测。
