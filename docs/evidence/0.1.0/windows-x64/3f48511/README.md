# 滚动响应对照

Windows 11 x64，Ryzen 7 8845HS，3840 × 2160、200%、60 Hz。采用两个不同提交的 Release 程序，开启 `ui-smoke`。每个版本分别跑三次，每次用全新进程，顺序为旧、新、新、旧、旧、新。每轮先在 60 秒内输入 12 万行 80 列文本，启动查找、取消和滚动，保留历史上限为 10 万。六次都保留了连续的 100,022 行，末行编号为 119999。

[完整提交号、程序摘要与负载结果](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/3f48511/probes.txt) · [逐轮指标](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/3f48511/samples.tsv) · [每秒事件数、接收位置、不同绘制位置和最长间隔](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/3f48511/seconds.tsv)

| 三轮中位数 | bc274b9 | 3f48511 |
| --- | ---: | ---: |
| 到接收位置的 P95 | 9.229 ms | 2.298 ms |
| 绘制位置对应的最近输入年龄 P95 | 14.817 ms | 9.831 ms |
| 到首次到达或超过目标位置的绘制 P95 | 22.096 ms | 16.988 ms |
| 平均帧率 | 59.967 FPS | 60.000 FPS |
| 每轮最长帧间隔 | 27.343 ms | 19.708 ms |
| 客户端进程 CPU，单核为 100% | 15.57% | 16.37% |

3f48511 将视口变动后的合并窗口缩短到 6 ms。单纯接收终端输出时仍用 8 ms。两次构建间还包含折行结尾的文本修正、测试和译文调整。三轮新版本中有一次仅绘制 1,799 帧，低于 30 秒 1,800 帧的目标。实测显示延迟降低，CPU 有小幅增加。样本受后台负载和显示器上限影响，高刷屏验收仍待完成。

## 如何复测

在同一台 Windows 主机的各版本执行 `python tests/quality.py output`。同版本后续可加 `--prebuilt` 重用相同的 Release 测试程序。每次产生独立的 `target/quality/<UTC时间>`。把这些目录作为参数传入新版 [scroll_report.py](../../../../../tests/scroll_report.py)，生成逐轮表。

* [窗口探针](../../../../../crates/nexterm-app/src/smoke/quality.rs)独立按 125 Hz 产生滚轮事件，单槽队列满时丢弃本次事件。每个实际投递的事件对应向上三行。只统计 30 秒内绘制的不同位置。帧间隔包含观察窗口两端。
* `wheel.tsv` 记录产生和投递时间，`received.tsv` 记录客户端收到的位置，`scroll.tsv` 记录绘制的位置。从第 n 次投递算到首个偏移达到或超过 3n 的样本。到窗口结束时仍未显示的输入单独用 `dispatched - reached` 计数，每轮 1–2 次。每个绘制位置的最近输入则按该位置的偏移反查。
* CPU 使用观察区间中约 29 秒内的进程 CPU 时间除以经过时间。这里的滚轮响应不代替 Q03 中独立的本地 PTY 100 次键盘回显。
