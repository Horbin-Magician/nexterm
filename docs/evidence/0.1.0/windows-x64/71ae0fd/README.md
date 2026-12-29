# Windows 11 全套桌面复测

2026-12-27 21:23 UTC，用 `python tests/desktop.py --large` 在 3840 × 2160、200% 缩放、60 Hz 的开发机上运行。使用带 `ui-smoke` 的 release 构建，在后台窗口显式绘制。每组独立配置和受控服务。[32 组](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/results.tsv)全部通过，含首次 PTY 大小、双窗口锁定、重试耗尽、三会话文件队列与中英文界面。[平台与程序摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/build.txt)记录了复测用的二进制文件，分发程序不含测试探针。

## 窗口和交互

- M0 首次打开时，服务端与可见终端均为 [95 列 × 26 行](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m0/initial-pty.tsv)。M2 记录[预编辑区](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m2/ime-commit.tsv)和[行末位置](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m2/ime-last-column.tsv)。原生输入法候选窗仍待真机观察。
- Q06 在 1,000 条配置中[搜索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m1/profile-search.tsv) 100 次，P95 为 24.091 ms。在 5 个活动标签间[切换并查看队列](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m4/navigation.tsv)各 100 次，P95 分别为 8.325 和 9.223 ms。[耗时分布](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m4/tabs-lists.txt)均达到路线图目标。[20 轮关闭回收](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m4/tabs-check.txt)后后台任务数每次均为零。
- M3 另外检验了[取消、磁盘不足与提交回包丢失](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m3/file-check.txt)。
- Q04 补充回环测试，空闲与两路并发上传时回显 P95 分别为 23.8 与 25.1 ms，见[统计](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m4/tabs-bench.txt)及[逐次测量](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/m4/tabs-latency.tsv)。

## Q08 普通文件往返

每组在同一个 SSH 连接上传输，并于空闲、上传、下载期间各测量 100 次回显。两组都核对原件、服务端文件和下载件的 SHA-256。表内时长只含传输，峰值为 Windows 报告的进程峰值工作集。[两组峰值之差](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/q08/summary.txt)用未取整的数据计算，为 +0.457 MiB，符合 ≤ 100 MiB 的要求。

| 文件与摘要 | 上传 / 下载耗时 | 上传 / 下载回显 P95 | 客户端峰值 |
| --- | ---: | ---: | ---: |
| [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/q08/1GiB/file-large.txt) | 10.63 / 6.41 s | [25.5 / 39.8 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/q08/1GiB/latency.tsv) | [81.8 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/q08/1GiB/memory.tsv) |
| [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/q08/10GiB/file-large.txt) | 102.68 / 49.33 s | [23.9 / 39.1 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/q08/10GiB/latency.tsv) | [82.3 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/71ae0fd/q08/10GiB/memory.tsv) |

这里的服务经本机回环访问。测试时另有多个低频稳定性诊断进程，绝对耗时会受系统负载影响。物理局域网、独立服务器和高刷新率屏幕仍需分别验证。
