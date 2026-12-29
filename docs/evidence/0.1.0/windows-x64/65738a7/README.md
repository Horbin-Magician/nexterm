# Windows 11 · 31 组完整回归

[运行记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/results.tsv) · [环境与二进制摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/build.txt) · [初次测量](../440eb8d/README.md) · [双窗口与窄屏复测](../f6ae92c/README.md)

2026-12-27 19:34:22 UTC。Windows 11 Pro，200% 缩放，60 Hz，默认 1120 × 700 逻辑像素。`python tests/desktop.py --large` 构建 `65738a7` 的 Release 测试程序。构建时工作树另有文档和未归档的测量数据，故标有 `dirty=True`。使用本机临时 SSH 服务和隔离配置。测试期间另有并行编译和 Q09 诊断。31 组均通过，无跳过。

| 项目 | 测量结果 |
| --- | --- |
| [M3 文件](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/m3/file-check.txt)与 [M4 标签](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/m4/tabs-check.txt) | 传输、取消、失败、切换与 20 轮关闭回收通过 |
| [Q04](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/m4/tabs-bench.txt) | 两组各 100 次，空闲和两路上传中的回显 P95 分别为 25.4、30.7 ms。只覆盖本机回环 |
| [Q06 检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/m1/profile-search.tsv)与[切换](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/m4/tabs-lists.txt) | 1,000 条配置，100 次检索 P95 为 22.161 ms，五标签切换 P95 为 8.756 ms |
| [Q08 峰值差](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/q08/summary.txt) | [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/q08/1GiB/file-large.txt) 与 [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/q08/10GiB/file-large.txt) 普通文件。每份均实际传输全部字节并比对三端 SHA-256，10 GiB 常驻集峰值增量为 0.145 MiB |
| [10 GiB 传输中回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/65738a7/desktop/q08/10GiB/latency.tsv) | 上传耗时 106.28 秒，下载耗时 59.60 秒。各测 100 次输入，P95 为 24.0、38.0 ms |

[M5–M11 操作图](../../../../../README.md#快速上手)取自该轮窗口测试，主机和文件均为测试数据。
