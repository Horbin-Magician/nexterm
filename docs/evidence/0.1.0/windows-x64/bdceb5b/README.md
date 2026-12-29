# Windows x64 · 滚轮事件与绘制复测

[构建与程序摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/build.txt) · [探针](../../../../../crates/nexterm-app/src/smoke/quality.rs) · [首轮测量](../b7c62db/README.md)

2026-12-27 19:02:11 UTC，Windows 11 Pro 10.0.26300，AMD Ryzen 7 8845HS，16 逻辑处理器，内存 27.8 GiB，3840 × 2160，60 Hz，缩放 200%。1120 × 700 逻辑像素窗口，100,000 行历史，AsyncSSH 回环，Release 加 `ui-smoke`。复现时设置 `NEXTERM_SMOKE_BACKGROUND=1`，运行 `python tests/quality.py output`。后台输入发生器向 GPUI 投递滚轮事件，终端仍经过正常命中测试、历史滚动、网格快照和窗口绘制。测量 30 秒内绘制回调中出现的不同位置，**不代表屏幕实际扫描输出**。

| 时钟 | 已派发 / 生成事件 | 不同位置 | 平均 FPS | 最长间隔 |
| --- | --- | --- | --- | --- |
| [异步计时器](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/async-timer/wheel.tsv) | 1,960 / 1,962 | [1,784](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/async-timer/scroll.tsv) | 59.47 | 33.12 ms |
| [独立线程计时器](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/wheel.tsv) | 3,750 / 3,750 | [1,800](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/scroll.tsv) | 60.00 | 19.92 ms |

第一轮使用[未提交的探针](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/async-timer/build.txt)，希望按 8 ms 的周期触发，实测派发间隔中位数约 15.8 ms。第二轮使用 b1234aa 提交的探针，独立线程按单调时钟模拟 125 Hz 滚轮。如果界面繁忙，最多保留一个等待派发的事件。两轮均未更改生产绘制逻辑、系统时钟或显示模式。此屏第二轮达到数值目标，Q03 的高刷新率显示器仍待验。

[连续输出](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/output.txt) 120,000 行 × 80 列耗时 60.013 秒。历史与 132 × 24 网格中有 100,022 条连续编号，末行 119999，首次查询 110 ms。取消、滚动、返回底部后发送和退出均成功。

## 其他本机复测

- [节省磁盘的 Q08](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/sparse/results.tsv)使用与上面相同的[程序摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/sparse/build.txt)。2026-12-27 19:03:29 UTC，测试脚本的稀疏文件改动在 6edc7c5 提交，运行时尚未提交。脚本还复核了网络中断后重试、心跳失效与主动恢复。命令为 `python tests/desktop.py --only m7-retry m7-outage --large --sparse`。
- [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/sparse/q08/1GiB/file-large.txt) 和 [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/sparse/q08/10GiB/file-large.txt) 的源文件与测试服务器为稀疏文件。两轮实际上传、下载各 1,073,741,824 与 10,737,418,240 字节，客户端下载为常规文件，分别读取三份文件核对 SHA-256。10 GiB 轮峰值比 1 GiB 轮[低 0.840 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/sparse/q08/summary.txt)，差异可能来自测量波动。普通随机数据对照见 [440eb8d](../440eb8d/README.md)。
- 更早的[窄窗口专项](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/compact/results.tsv)使用[独立构建](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/compact/build.txt)。2026-12-27 18:51:03 UTC，在 4913209 工作树加上 c8a54fb 提交的探针改动，设置 `NEXTERM_SMOKE_COMPACT=1`。测试窗口初始可用区域为 1024 × 653 逻辑像素，保留场景内部主动调整尺寸，不改变系统分辨率。所选 24 组全部通过。
