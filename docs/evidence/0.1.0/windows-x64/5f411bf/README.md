# Windows 11 · Q01–Q05 复测

[程序版本与摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/build.txt) · [上次回显](../b7c62db/README.md) · [上次滚动](../bdceb5b/README.md)

2026-12-27 19:47:48 UTC。Windows 11 Pro，Ryzen 7 8845HS，16 个逻辑处理器，27.8 GiB 内存，3840 × 2160，60 Hz，缩放 200%。工作树干净，Release 优化加 `ui-smoke`。运行 `python tests/quality.py startup echo output linux`。测试时同机另有构建与桌面回归。

| 项目 | 负载 | 实测 |
| --- | --- | --- |
| [Q01](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/start.tsv) | 5 次新配置启动至接收首键 | 中位 147.614 ms，最大 187.531 ms |
| [Q02](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/idle.tsv) | 单窗口空闲，预热 60 秒，连续 300 秒 | [单核 CPU 0.8177%，常驻集峰值 63,311,872 B](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/summary.txt) |
| [Q03 回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/echo.tsv) | 本地 PTY 100 个按键 | P95 1.429 ms，最大 1.962 ms |
| [Q03 滚动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/scroll.tsv) | 30 秒，[3,750 个滚轮事件](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/wheel.tsv)全部投递 | **1,797 个不同位置，59.90 FPS，最长 32.36 ms，低于 60 FPS 目标** |
| [Q04](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/linux.tsv) | 同机隔离 Linux 来宾，双向各 64 MiB，[摘要相符](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/linux.txt) | 空闲、上传、下载各 100 次，P95 依次为 32.0、54.0、35.0 ms。物理局域网仍待验 |
| [Q05](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5f411bf/quality/stream.txt) | 60.012 秒内 120,000 行，每行 80 列 | 保留 100,022 个连续序号，末尾 119999，第一次查找耗时 112 ms |

滚动绘制记录在约 9.337、12.421 和 19.554 秒处各出现一次超过 30 ms 的间隔。三处间隔内均投递 4 个滚轮事件，每个从生成到派发不足 0.1 ms。输入按时派发并不能保证窗口按时绘制。统计按实际出现的不同滚动位置计数，保留未达目标的样本。
