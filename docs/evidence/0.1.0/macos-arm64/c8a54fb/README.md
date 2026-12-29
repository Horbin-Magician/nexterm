# macOS arm64 · 窄窗口复测

[托管任务记录](https://github.com/Horbin-Magician/nexterm/actions/runs/52155636680/job/161276542683) · [构建和系统](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/build.txt) · [31 项运行结果](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/results.tsv) · [上次失败](../440eb8d/README.md)

2026-12-27 19:18:11 UTC，macOS 15.8.3，Apple M1 (Virtual)，3 个逻辑处理器，7 GiB，1 倍虚拟显示器，初始可用范围 1024 × 653。使用独立的 Release 加 `ui-smoke`，两组 AsyncSSH 服务在本机运行。抽取前核对 GitHub 构件 `17996001124` 的 SHA-256 为 `6576907ff6162474a9b310c7d4c670b12cadd9f03639b7b97bbdae091227008f`。

**28 项通过，3 项失败**。首次登录、密码和私钥、终端、[文件故障](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m3/file-check.txt)、[五标签和 20 轮回收](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m4/tabs-check.txt)在窄窗口通过。M5–M11 的细分结果见上表。已完成的样本如下。

- Q04 [空闲和双上传回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m4/tabs-latency.tsv)各 100 次，[P95](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m4/tabs-bench.txt) 分别为 33.3 与 31.0 ms，均为回环网络。
- Q06 [检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m1/profile-search.tsv) P95 为 24.424 ms。[标签和队列](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m4/navigation.tsv) P95 分别为 14.972 / 23.472 ms，见[统计](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m4/tabs-lists.txt)。样本为 1,000 条配置、5 个标签、每项 100 次。

M7 双窗口锁屏时，第二个窗口绘制会替换探针记录的首个窗口坐标，触发[尺寸一致性检查](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/m7-lock/failure.txt)。Q08 的 [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/q08/1GiB/failure.txt) 与 [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/c8a54fb/desktop/q08/10GiB/failure.txt) 进入窄窗口后找不到上传按钮。两轮均在选择文件前结束，内存采样仅覆盖初始化，不用于大文件判定。
