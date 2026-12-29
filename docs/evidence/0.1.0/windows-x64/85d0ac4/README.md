# Windows 11 x64 发行候选复测

85d0ac4 使用 Rust 1.101.0、GPUI 0.3.0 和 Python 3.14.6。[构建记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/build.txt)包含系统、显示和程序摘要。桌面测试使用临时账户、隔离服务和带测量入口的 Release 构建，窗口在后台运行。正式安装包与 ZIP 另行构建和验证。

## 流程回归

- [32 组桌面测试](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/results.tsv)全部通过。[文件管理](../../../../m8.md#文件管理器的筛选收藏与拒绝写入)覆盖收藏、排序、隐藏项、搜索、写入被拒绝和手动重试。
- [1120 × 700](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/links-normal.txt)和[1024 × 653](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/links-compact.txt)在 200% 缩放下各运行一次。登录时发送的尺寸分别为 95 × 26 和 83 × 24，首条命令后没有改变。两次均验证目录传输、URI 草稿取消与放弃、拒绝带命令参数的链接，配置未变。
- [隔离协议测试](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/protocol.txt) 43 项通过。50 个 SSH 会话使用独立标记，断开一路后另外 49 路仍可交互，任务数 0 → 100 → 0。[五标签两主机](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/m4/tabs-check.txt)另测 20 轮开闭，每轮任务数都回到零。
- [Linux 来宾](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/linux.txt)核对 Vim、less、top、Nano、htop、tmux、中文路径、同配置双登录隔离和双向传输。实测 Bash 与 zsh 目录和退出状态、远程编辑备份、权限变更与过期编辑。完整环境只向测试进程发送一次信号，精简环境缺少依赖时拒绝发送。
- 格式与两种功能配置下的 Clippy 通过。Rust 默认配置通过 124 项，全部功能通过 126 项，两次覆盖大量相同测试。另用优化构建验证 120,000 行历史，解析 162.6 ms、快照 75.2 ms、搜索 23.8 ms。标为忽略的协议、来宾、系统凭据和网络检查按所需环境分开执行。

### 中断恢复复测

从这次桌面运行的独立目录重新校验并启动同一 `ui-smoke` 程序。SFTP 已完成改名但未返回确认，广播仍在预览。结束测试进程后依次检查安全启动、明确核对、离线恢复和手动安全模式。服务端共观察到两次原始登录、一次提交，未观察到命令重放。界面预览与导出的[诊断报告](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/diagnostic.txt)一致。文件为 156 字节，SHA-256 为 `388cc0845bdae0a285c5b87ec56b07282a76b7b9638196dbf9f54e674f3ca546`。含保存路径的窗口截图没有归档。

## 检索与传输

[1,000 条连接检索](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/m1/profile-search.tsv) P95 为 23.212 ms。[标签切换和队列定位](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/m4/navigation.tsv) P95 分别为 15.533、9.609 ms。[空闲和两路上传](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/m4/tabs-latency.tsv)回环回显 P95 分别为 23.7、24.0 ms。每组 100 次。

| 文件 | 上传 / 下载用时 | 上传 / 下载期间回环回显 P95 | 客户端峰值 |
| --- | --- | --- | --- |
| [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/q08/1GiB/file-large.txt) | 11.25 / 6.48 秒 | 23.9 / 40.1 ms | 77.8 MiB |
| [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/q08/10GiB/file-large.txt) | 101.00 / 49.88 秒 | 26.5 / 39.0 ms | 81.2 MiB |

使用普通文件。两次均核实源文件、服务端与下载副本的 SHA-256。[峰值差](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/q08/summary.txt)为 +3.379 MiB。两次采样之间的瞬时峰值也会计入操作系统报告的进程峰值。`memory.tsv` 记录的是按时间采集的工作集，`file-large.txt` 中的峰值和 `summary.txt` 中的差值来自系统高水位，差值在显示值舍入前计算。

## 启动、空闲、滚动和真实 Shell

[测量构建](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/build.txt)与桌面套件的程序摘要一致，使用 60 Hz 屏、200% 缩放。所有窗口请求后台运行。回显开始时窗口未激活，结束时已激活。滚动开始和结束时均未激活。

| 指标 | 观测结果 |
| --- | --- |
| [5 次独立启动](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/start.tsv) | 中位值 146.619 ms，最慢 580.465 ms |
| [空闲 300 秒](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/idle.tsv) | 先预热 60 秒，平均单核 CPU 0.6771%，峰值常驻集 69,959,680 字节 |
| [原生 PTY 回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/echo.txt) | [100 次](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/echo.tsv)，P50 0.891 ms，P95 1.399 ms，最长 1.865 ms |
| [滚动 30 秒](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/input.tsv) | 1,800 个不同绘制位置，60.00 FPS。最长间隔 20.93 ms。单核 CPU 12.22% |
| [12 万行输出](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/output.txt) | 核对保留的 100,022 行到 119999，编号连续。首次查找 117 ms |
| [Linux OpenSSH](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background/linux.txt) | 空闲、上传、下载 P95 为 31.7、53.9、38.6 ms，虚拟网卡上分别传 64 MiB，摘要一致 |

测量期共投递 3,750 个滚轮事件，视口在区间内到达第 3,749 个事件对应的位置。对已到达的位置，投递到首次绘制的延迟 P95 为 16.623 ms。该值与上表的单字符输入回显分开统计。解压 [v0.1.0 源码包](https://github.com/Horbin-Magician/nexterm/archive/refs/tags/v0.1.0.zip)，在解压出的项目根目录运行 `python tests/scroll_report.py docs/evidence/0.1.0/windows-x64/85d0ac4/quality/background` 重算。高刷新率显示器及真实局域网仍待验。
