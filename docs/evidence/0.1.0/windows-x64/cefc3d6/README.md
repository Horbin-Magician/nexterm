# Windows 11 候选版性能复测

2026-12-27 20:39:38 UTC 开始。Windows 11 Pro x64、Ryzen 7 8845HS、Radeon 780M、3840 × 2160、200%、60 Hz。与[初测](../b7c62db/README.md)使用同一开发机。程序使用独立临时配置，两组每小时一次的稳定性诊断在后台运行。运行 `python tests/quality.py startup echo output linux`，见[提交与测试程序摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/build.txt)。

| 指标 | 结果 | 原始记录 |
| --- | --- | --- |
| Q01 启动到接受首键 | 新进程、空配置，共 5 次。中位数 142.512 ms，最大 574.944 ms。未清空系统文件缓存 | [5 次样本](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/start.tsv) |
| Q02 空闲资源 | 预热 1 分钟，采样 5 分钟。单核 CPU 平均 0.6823%，RSS 峰值 63,741,952 字节 | [逐秒数据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/idle.tsv) · [汇总](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/summary.txt) |
| Q03 本地 PTY 回显 | 100 次，P50 0.985 ms、P95 1.307 ms、最大 1.655 ms | [逐次数据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/echo.tsv) · [汇总](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/echo.txt) |
| Q03 持续滚动 | 30 秒内 1,799 个不同绘制位置，平均 **59.97 FPS，低于 60**。最长帧间隔 19.41 ms，滚动期间单核占用 14.55% | [各帧时间](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/scroll.tsv) · [滚动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/output.txt) · [CPU](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/scroll-cpu.txt) |
| Q04 OpenSSH 来宾 | 经隔离虚拟网卡传输 64 MiB 普通文件，往返摘要一致。每种状态各 100 次，回显 P95 空闲 31.6 ms、上传 49.3 ms、下载 41.1 ms | [逐次数据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/linux.tsv) · [含 P50 与最大值](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/linux.txt) |
| Q05 终端历史 | 60 秒写入 120,000 行 × 80 列。保留 100,000 行历史，含可见区共 100,022 个连续序号，末行 119999。输出期间完成查找、取消和滚动 | [计数和耗时](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/cefc3d6/output.txt) |

Q03 计时截止到 GPUI 绘制回调。高刷新率实体屏与满足 Q04 条件的物理局域网仍待验证。
