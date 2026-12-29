# Windows x64 · Q01–Q05 初测

2026-12-27 18:07:50 UTC 开始。提交及探针程序 SHA-256 见 [build.txt](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/build.txt)。Windows 11 Pro 10.0.26300，AMD Ryzen 7 8845HS，16 逻辑处理器，内存 27.8 GiB，3840 × 2160 / 60 Hz / 200%，初始客户区 1120 × 700 逻辑像素。Rust 1.101.0 MSVC，Python 3.14。桌面同时运行其他任务，数据用于工程回归。

使用 `NEXTERM_SMOKE_BACKGROUND=1 python tests/quality.py startup echo output linux`。探针为独立的 Release + `ui-smoke` 构建，使用真实窗口和隔离配置。首键与输入计时到 GPUI 接受事件或绘制字符，未测显示器响应。每次启动使用新目录，不清空操作系统文件缓存。长输出经本机 AsyncSSH，保留 100,000 行，`linux` 使用 Linux 来宾的 OpenSSH 与虚拟网卡。

| 项 | 实测 | 证据 |
| --- | --- | --- |
| Q01 | 5 次中位数 141.639 ms，最大 197.055 ms | [启动样本](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/start.tsv) |
| Q02 | 单核口径 CPU 0.5937%，RSS 峰值 57,544,704 B。预热 60 秒，300 秒每秒采样，含起点 | [空闲样本](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/idle.tsv) · [摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/summary.txt) |
| Q03 | 100 次本地 PTY 回显 P95 1.379 ms。30 秒内 1,769 个不同绘制位置，58.97 FPS，最长间隔 33.67 ms。此屏未达到 60 FPS，高刷新率屏待验 | [输入](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/echo.tsv) · [汇总](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/echo.txt) · [逐帧](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/scroll.tsv) |
| Q04 | 空闲、上传、下载各 100 次，P95 分别为 32.4、49.8、39.3 ms。双向各 64 MiB，摘要一致。物理局域网仍待测 | [样本](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/linux.tsv) · [传输记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/linux.txt) |
| Q05 | 60.015 秒写入 120,000 行 × 80 列，末行 119999，132 × 24 网格与历史共核对连续 100,022 行。首次查询 110 ms，输出停止后更新 | [计数与耗时](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/b7c62db/output.txt) |
