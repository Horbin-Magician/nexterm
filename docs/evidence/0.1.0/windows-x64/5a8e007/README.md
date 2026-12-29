# Windows 11 x64 复测

在 5a8e007 上用同一份 Release 测试程序运行[32 组桌面流程](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/results.tsv)、[Linux 来宾互操作](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/linux.txt)和两种尺寸的窗口测试。各次运行使用独立的临时配置和隔离服务，窗口在后台运行。带测量功能的程序不随正式版发布。

## 登录与终端

- [协议测试](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/protocol.txt) 43 项通过。Q07 断开 50 路 SSH 中的一路，余下 49 路均能交互，任务数 0 → 100 → 0。
- [普通窗口](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/links-normal.txt)为 1120 × 700，[紧凑窗口](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/links-compact.txt)为 1024 × 653，均为 200% 缩放。服务端第一次申请的 PTY 分别是 95 列 26 行、83 列 24 行，与第一条命令后的尺寸一致。关闭 SSH 后分别打开有效和无效的 URI，验证取消、放弃和拒绝命令参数。每次只有一次手动确认的登录。
- 通过虚拟网卡连接 Linux OpenSSH。除 Vim、Nano、less、top、htop、tmux 外，复测了两标签间的目录与输入隔离、SFTP 备份和编辑冲突、Bash 与 zsh 的工作目录与退出状态、最小系统上的进程身份核对。

### 本地 Shell 的首个事件

[Windows Server 作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52182669953/job/161363585987)在 Windows PowerShell 的首次提示符处超时。会话先发布就绪通知，但接收端优先取出最新的画面。旧测试允许第一条事件是画面，随后直接丢弃它。如果该帧包含完整提示符，Shell 在调整尺寸或收到输入前不会再输出。应用窗口[已经保存这一帧](../../../../../crates/nexterm-app/src/tab.rs)。

在[本地 PTY 测试](../../../../../crates/nexterm-session/tests/local.rs)的独立副本中，在第一次读取事件前插入 `tokio::time::sleep(Duration::from_millis(2000)).await`，并记录首帧是否已有提示符。5a8e007 已见提示符，丢弃后 25 秒超时。保留首个事件再参与匹配，Windows PowerShell 和 CMD 各连续 6 次通过。见[原始输出节选](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/local-first-frame.txt)。修正未延长等待时间，也未改变应用代码。

## 文件与检索

1,000 条连接的[检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/m1/profile-search.tsv) P95 为 25.856 ms，[活动标签切换和队列定位](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/m4/navigation.tsv) P95 分别为 14.215、12.653 ms。另查[连接开闭次数与窗口退出](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/m4/tabs-check.txt)。[回环回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/m4/tabs-latency.tsv)空闲、两路上传的 P95 分别为 24.9、24.3 ms，仍需物理局域网复测。

| 文件 | 上传 / 下载 | 上传 / 下载期间回环回显 P95 | 客户端峰值 |
| --- | --- | --- | --- |
| [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/q08/1GiB/file-large.txt) | 11.25 / 6.30 秒 | 25.1 / 40.5 ms | 81.2 MiB |
| [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/q08/10GiB/file-large.txt) | 101.53 / 51.86 秒 | 25.5 / 40.5 ms | 82.1 MiB |

两种大小都核对了源文件、服务器和下载副本的 SHA-256。[峰值差](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/q08/summary.txt)为 +0.949 MiB。两次采样之间的瞬时峰值也会计入操作系统报告的进程峰值。`memory.tsv` 记录的是按时间采集的工作集，`file-large.txt` 中的峰值和 `summary.txt` 中的差值来自系统高水位，差值在显示值舍入前计算。

## 启动、回显和滚动

在 Windows 11 60 Hz 屏、200% 缩放下复用上述程序。[机器与构建信息](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/build.txt)和[性能测试程序摘要](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/build.txt)一致。窗口请求在后台运行，回显和滚动起止时均未激活。计时到绘制回调为止。

| 指标 | 观测结果 |
| --- | --- |
| [5 次独立启动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/start.tsv) | 中位值 144.559 ms，最慢 597.299 ms |
| [预热 60 秒后空闲 300 秒](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/idle.tsv) | 平均占单核 0.4792%，常驻集峰值 65,646,592 字节 |
| [100 次本地回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/echo.tsv) | P50 1.043 ms，P95 1.324 ms，最长 2.372 ms |
| [滚动 30 秒](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/input.tsv) | 1,800 个不同绘制位置，平均 60.00 FPS。最长间隔约 19.54 ms。滚动期间单核 CPU 为 16.32% |
| [连续输出](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/output.txt) | 60.015 秒内输出 120,000 行，核对保留的 100,022 行至 119999，首次查找 143 ms |
| [64 MiB 双向 OpenSSH](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/linux.txt) | 空闲、上传、下载各 100 次，回显 P95 分别 32.1、53.9、41.0 ms，摘要一致 |

共投递 3,750 次滚轮事件，测量结束时已画到第 3,749 次对应的位置。对包含在绘制结果中的输入，投递到首次到达或经过目标位置的绘制 P95 为 17.023 ms。解压 [v0.1.0 源码包](https://github.com/Horbin-Magician/nexterm/archive/refs/tags/v0.1.0.zip)，在解压出的项目根目录用 `python tests/scroll_report.py docs/evidence/0.1.0/windows-x64/5a8e007/quality/background` 从[投递](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/wheel.tsv)、[接收](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/received.tsv)和[绘制](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/5a8e007/quality/background/scroll.tsv)三个文件重算。该结果只反映本次 60 Hz 环境，未验高刷屏。
