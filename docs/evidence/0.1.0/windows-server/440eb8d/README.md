# Windows Server 2025 x64 · 托管桌面初测

[GitHub Actions 构建任务](https://github.com/Horbin-Magician/nexterm/actions/runs/52151853960/job/161264387436) · [环境及二进制摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/desktop/build.txt) · [窗口结果](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/desktop/results.tsv) · [同一提交的 macOS 数据](../../macos-arm64/440eb8d/README.md)

2026-12-27 18:47:19 UTC 开始。托管虚拟机，4 个逻辑处理器、约 16 GiB、1024 × 768，窗口 1024 × 700，100% 缩放。系统报告刷新率为 1，不能用来判断实际屏幕刷新率。Rust 1.101.0，Python 3.14.11，Release 加 `ui-smoke`，本机临时 AsyncSSH 服务。原始构件 `17993918137` 的 SHA-256 已核对，为 `a84a6fc52f4473bda49bc63c4a2c0d2cab9e86e895de39c35fd0e1e07fa757e8`。

| 指标 | 实测 |
| --- | --- |
| Q01、Q02 | [5 次启动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/quality/start.tsv)中位 97.783 ms，最大 178.494 ms。[空闲](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/quality/idle.tsv) CPU 单核口径 0.5521%，RSS 峰值 42,504,192 B。[摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/quality/summary.txt) |
| Q03 | [100 次本地 PTY](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/quality/echo.tsv) P95 2.898 ms。[30 秒滚动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/quality/scroll.tsv)共 1,677 个独立位置，55.9 FPS，最长间隔 49.12 ms。未达 60 FPS |
| Q04 | [回环样本](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/desktop/m4/tabs-latency.tsv)中空闲、两路上传 P95 分别为 33.8 和 34.8 ms，不含真实局域网 |
| Q05 | [60 秒持续输出](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/quality/output.txt)末行 119999，100,022 行连续，历史 100,000 行。查找首次用时 136 ms |
| Q06 | [1,000 条配置检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/desktop/m1/profile-search.tsv) P95 39.596 ms。[切换标签及队列](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/desktop/m4/navigation.tsv) P95 分别为 18.959 / 18.603 ms |
| Q07 | 构建任务协议步骤测试 50 个连接，强制断开一路后其他 49 路正常，Tokio 任务 0 → 100 → 0，耗时 1.454 s |
| Q08 | [1 GiB 往返](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/440eb8d/desktop/q08/1GiB/file-large.txt)三端摘要一致，峰值 65.4 MiB。磁盘不足，10 GiB 跳过，无峰值差结论 |

本次 Windows 作业成功。相同工作流的 macOS 窗口测试失败，未触发打包。两项情况均保留在原始记录中。
