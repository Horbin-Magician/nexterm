# macOS arm64 · 桌面初测

[GitHub Actions 运行](https://github.com/Horbin-Magician/nexterm/actions/runs/52151853960/job/161264387066) · [硬件和版本](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/desktop/build.txt) · [测试程序](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/quality/build.txt)

macOS 15.8.3，Apple M1 (Virtual)，3 个逻辑处理器，7 GiB，1 倍缩放。2026-12-27 18:39:59 UTC 开始。独立 Release 构建带 `ui-smoke`，测试服务均在本机。抽取前核对 GitHub 构件 `17994560297` 的 SHA-256 为 `b6ea8e7b134d41ea9b8e58ff9a30248b61b3d9fb6bc14f8f3f3a708288e28880`。

| 指标 | 数据和结论 |
| --- | --- |
| Q01 | [5 次启动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/quality/start.tsv)中位 390.689 ms，最大 2,005.839 ms，中位值通过。每次新进程和新配置，未清系统文件缓存 |
| Q02 | [空闲](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/quality/idle.tsv) CPU 单核口径 0.0300%，RSS 峰值 71,794,688 B，预热一分钟后取五分钟样本 |
| Q03 | [本机 PTY 回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/quality/echo.tsv) P95 1.386 ms。[30 秒滚动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/quality/scroll.tsv) 612 个不同位置，20.40 FPS，最长间隔 68.73 ms，低于目标。高刷屏另测 |
| Q05 | [连续输出](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/quality/output.txt) 60.003 秒，最后一行 119999，100,020 条保留序号连续。先前 [8b78bbd](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/8b78bbd/build.txt) 在[完成输出](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/8b78bbd/stream.txt)后[退出超时](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/8b78bbd/failure.txt)，ec762f6 修复查找焦点，440eb8d 复测通过 |
| Q07 | 两个本机测试服务，50 个 SSH 会话，49 个在单个断开后仍可用。Tokio 任务 0 → 100 → 0，约 792 ms。见上方运行中的协议步骤 |

**本次运行整体失败**。M0 中窗口[实际可用范围](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/desktop/m0/workspace.layout.tsv)为 1024 × 653，首次打开时不够并排显示 80 列和文件栏，程序按设计收起。旧测试[假定文件栏已展开](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/440eb8d/desktop/m0/failure.txt)。错误报告路径又覆盖报告文件句柄，后续用例未执行。本记录保留失败，仅将已经执行的测量列作基线。
