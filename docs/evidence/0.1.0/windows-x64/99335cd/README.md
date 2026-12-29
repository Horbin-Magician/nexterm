# 远程目录预览与复制

2026-12-27，Windows 11 x64、Rust 1.101.0、Python 3.14.6，使用仓库内的隔离 SFTP 测试服务。c0f70b3 在上传后立即预览同目录下载时出现一次误报。期望成功 77 项，实测根目录在预览阶段被标记为属性已变，目标未创建。

## 定位与复测

[36 次原用例记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/directory.tsv)里，`before` 为加了属性差异记录的 c0f70b3，`after` 为 a308600 的修正。每轮都在新的临时目录和测试服务中运行 `manager::management_directory_roundtrip_and_cancel`。

- 修改前 16 次有 4 次失败。4 次的 `READDIR` 目录修改时间均比 `LSTAT` 早 1 秒，类型、权限、所有者均一致。表中仅在失败时记录两个时间戳，单位为 Unix 秒。
- 修改后 20 次全部通过。每次都检查分层目录和空目录、同名文件不覆盖、跳过循环联接、72 个文件的往返字节和取消后清理。
- [固定回归用例](../../../../../crates/nexterm-session/tests/loopback/manager.rs)用旧 1 秒的时间重现错误。另单独改变权限，以及在生成预览后把目录时间向后调 60 秒。前者拒绝遍历，后者拒绝创建目标，子项跳过。

[扫描](../../../../../crates/nexterm-session/src/manager/batch.rs)在列出子项之前，以服务端直接查询到的目录修改时间建立新的只读预览。权限、类型、所有者和父目录重定向检查仍生效，文件不使用此规则。复制时逐项复查预览中的全部属性。SFTP v3 的属性精度和服务端并发行为仍有限制，复查不提供整个目录的事务隔离。

## 协议套件

在 99335cd 运行 `python tests/m0.py`，并发测试线程数为 4。[43 项结果](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/protocol.txt)全部通过，包括故障恢复、会话归属和目录用例。Q07 的 50 个会话各自有独立标识，断开其中一个，其余 49 个继续交互。运行时任务数 0 → 100 → 0。

## 桌面回归

[系统和测试二进制](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/build.txt) · [32 组场景及耗时](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/results.tsv) · [首次 PTY](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/m0/initial-pty.tsv)

同一提交运行 `python tests/desktop.py --prebuilt --large`。32 组全部通过。Windows 200% 缩放、60 Hz，窗口在后台显式绘制。[1,000 项检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/m1/profile-search.tsv)与[5 个活动标签切换](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/m4/navigation.tsv)各测 100 次，P95 分别为 24.752 与 15.559 ms。[队列检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/m4/tabs-lists.txt) P95 为 14.214 ms。[20 次开关](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/m4/tabs-check.txt)每次都清空后台任务。空闲和两路同时上传时的回环回显 P95 分别为 24.6 和 23.8 ms，见[分布](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/m4/tabs-bench.txt)和[原始数据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/m4/tabs-latency.tsv)。

两轮均使用普通文件，实际经 SFTP 发送和读取每个字节。原件、服务端和下载件的 SHA-256 相同。[峰值差](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/q08/summary.txt)由两个客户端进程峰值工作集的原始字节数计算，为 +0.137 MiB。物理局域网未测。

| 文件和完整报告 | 上传 / 下载耗时 | 上传 / 下载期间回显 P95 | 客户端峰值 |
| --- | ---: | ---: | ---: |
| [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/q08/1GiB/file-large.txt) | 11.25 / 6.67 s | [24.0 / 39.7 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/q08/1GiB/latency.tsv) | [81.6 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/q08/1GiB/memory.tsv) |
| [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/q08/10GiB/file-large.txt) | 101.15 / 51.61 s | [23.6 / 40.1 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/q08/10GiB/latency.tsv) | [81.7 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/q08/10GiB/memory.tsv) |
