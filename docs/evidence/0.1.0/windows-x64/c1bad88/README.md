# Windows 11 完整回归，c1bad88

2026-12-27 20:19:20 UTC，Windows 11 Pro x64，200% 缩放，60 Hz。工作树干净，`python tests/desktop.py --large` 使用 [Release 测试程序](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/build.txt)、临时配置和隔离 SSH 服务。[32 组场景](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/results.tsv)均通过，无跳过。同时有构建任务和两组按小时运行的长稳诊断。与[上轮](../65738a7/README.md)相比新增 `m6-production`，测试两个窗口操作同名会话时，更新生产标记会使旧的广播和批量执行预览失效，两台主机都未收到命令。

| 项目 | 结果 |
| --- | --- |
| [M3 文件](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/m3/file-check.txt)、[M4 窗口与标签](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/m4/tabs-check.txt) | 取消、失败、重连、提交中断与资源回收符合预期 |
| [Q04 回环](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/m4/tabs-bench.txt) | 空闲与两路上传中各采 100 次，回显 P95 分别为 28.4 和 24.3 ms。物理局域网待验 |
| Q06 1,000 条配置与 5 个标签 | [检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/m1/profile-search.tsv)和[标签切换](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/m4/tabs-lists.txt)各 100 次，P95 分别为 22.916 和 9.961 ms |
| Q07 协议测试 | 另运行 `python tests/m0.py`，42 项通过。断开 50 路中的 1 路后，其余 49 路各自回显，任务数 0 → 100 → 0 |
| Q08 大文件 | 普通文件，未限速。每种大小的源文件、远端和下载件 SHA-256 一致。[客户端峰值增量](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/q08/summary.txt)为 0.172 MiB |

| 数据与三端摘要 | 上传 / 下载 | 上传 / 下载期间回显 P95 | 常驻集峰值 |
| --- | --- | --- | --- |
| [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/q08/1GiB/file-large.txt) | 11.30 / 6.53 秒 | [23.8 / 40.5 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/q08/1GiB/latency.tsv) | [79.6 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/q08/1GiB/memory.tsv) |
| [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/q08/10GiB/file-large.txt) | 101.30 / 51.14 秒 | [25.1 / 39.3 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/q08/10GiB/latency.tsv) | [79.8 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/c1bad88/desktop/q08/10GiB/memory.tsv) |

`cargo test --workspace --locked` 和加 `--all-features` 的测试分别通过 119 和 120 项。另跑 `six_figure_history`，解析 120,000 行用 238.1 ms，快照 73.5 ms，正则搜索 12.0 ms。正式包使用关闭 `ui-smoke` 的独立构建。两套 Clippy、格式、1,685 条静态翻译和 149 个参数模板检查通过。
