# Windows x64 · 桌面回归和大文件

[构建环境及测试程序 SHA-256](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/build.txt) · [分组结果](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/results.tsv) · [脚本](../../../../../tests/desktop.py)

2026-12-27 18:23 UTC，Windows 11，3840 × 2160，60 Hz，200% 缩放。运行 `python tests/desktop.py --large`。在 440eb8d 上一次构建，复制同一个带 `ui-smoke` 的 release 程序，后台窗口显式绘制。每个场景用隔离配置和临时 SSH 服务，逐进程检查。26 组窗口与性能场景、2 组 Q08 均通过。后续新增的 `m7-outage` 和 `m8-pool` 需单独看复测记录。这些是带探针的测量，正式安装包不包含该功能。

* [Q06 搜索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/m1/profile-search.tsv)、[标签和队列](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/m4/navigation.tsv) 各 100 次，单位为毫秒。另有 [20 轮回收记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/m4/tabs-check.txt)、[两路并发上传的回显分布](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/m4/tabs-bench.txt) 和 [原始样本](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/m4/tabs-latency.tsv)。
* Q08 的两轮均为单个 SSH 连接，空闲、上传和下载各发 100 次回显。用 Windows 进程峰值工作集做比较，每 250 ms 左右采一次当前工作集。峰值可能出现在采样间隔内。[峰值增量](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/q08/summary.txt) 小于 100 MiB。文件由测试脚本生成，三端分别计算 SHA-256。
* 两台服务均使用本机回环，Q04 的真实局域网验收待补。窗口流程不覆盖系统输入法、原生文件选择或系统通知的实际送达。

| 单文件 | 三端摘要、峰值及耗时 | 常驻集 | 绘制延迟 |
| --- | --- | --- | --- |
| 1 GiB | [报告](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/q08/1GiB/file-large.txt) | [采样](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/q08/1GiB/memory.tsv) | [300 次](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/q08/1GiB/latency.tsv) |
| 10 GiB | [报告](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/q08/10GiB/file-large.txt) | [采样](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/q08/10GiB/memory.tsv) | [300 次](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/q08/10GiB/latency.tsv) |
