# 0.1.0 发布候选的 Windows 验证

[平台验收矩阵](../../verification.md) · [复测步骤](../../desktop-check.md) · [指标定义](../../requirements.md#非功能需求与测量) · [构建与检查记录](https://github.com/Horbin-Magician/nexterm/actions/runs/52202661562)

以下样本来自 [22a4dba](https://github.com/Horbin-Magician/nexterm/commit/22a4dbacd597cac1c8bf6ab988b1fc7d5b06e2f8)。[原始记录](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence)保存在 v0.1.0 标签下，按平台和采样提交归档。最终下载文件请核对 [v0.1.0 的 SHA256SUMS](https://github.com/Horbin-Magician/nexterm/releases/download/v0.1.0/SHA256SUMS)。macOS arm64 只构建和打包。其他提交的记录用于对照早期开发结果。

## Windows 安装与系统集成

在独立的 Windows Server 2025 桌面上使用同一批 MSI 和 ZIP。两个包里的 `nexterm.exe` 均报告 0.1.0，程序文件的 SHA-256 均为 `2e21d875f29fcb144b8a5db4cbc38ff6b84b27859b7f16bf2fc028a902af0b87`。测试使用临时账户和本地回环 SSH 服务。每项记录首行链接到对应作业。

| 复查入口 | 观察结果 |
| --- | --- |
| [安装版](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/installed-msi.txt) | 开始菜单快捷方式和可选 SSH 注册正确。登录一次，启动 PTY，目录下载及回传摘要一致。卸载保留配置、主机信任、语言和原 SSH 默认关联。 |
| [升级与降级](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/msi-upgrade.txt) | 使用同一客户端、不同资源和版本号 0.0.1 构造旧 MSI。升级中断会恢复旧程序和配置。重新升级后能读取配置，直接重装旧包被阻止。尚无前一正式版可供升级测试。 |
| [私钥选择](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/zip-identity.txt) | 连续取消三次，原会话保持不变。选取带空格及中文名的私钥，保存后未连接。删除旧测试密钥再重启，按回车后只登录一次。 |
| [文件对话框](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/zip-dialogs.txt) | 取消不开始传输。建议文件名、指定保存名、含空文件和中文名的多选上传均通过。 |
| [剪贴板与链接](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/zip-links.txt) | 粘贴中文后手动回车，只执行一次，复制保留纯文本。有效 SSH 地址仅预填，含命令的查询被拒绝。 |
| [托盘与通知](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/zip-tray.txt) | 给本进程托盘窗口发送左键回调，原窗口恢复，登录与目录传输正常。通知中心记录两条不同的通用传输消息。仍需真人点击系统图标与通知横幅。 |
| [协议与凭据库](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/protocol.txt) | 43 项 SSH 和 SFTP 回环测试、2 项 Windows 凭据库测试通过。50 路会话断开一路后其余 49 路正常，后台任务数从 0 增至 100，全部关闭后回到 0。 |

[早期私钥复测](https://github.com/Horbin-Magician/nexterm/actions/runs/52198406831/job/161423232416)曾在取消后再次打开时超时。当前测试等待原窗口可用再发送输入。客户端防止重复打开，焦点丢失时恢复到选择按钮，锁定前尚未返回的选择不能改写解锁后的表单。窗口测试还模拟了跨窗口锁定和取消时的口令保留。

## 窗口、回显与大文件

这里使用带 `ui-smoke` 的 Release 构建，版本信息和程序摘要分别见 [Windows 11](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/build.txt) 与 [Windows Server 2025](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/build.txt)。实际分发包不带该测试入口。回显和切换延迟统计到 GPUI 绘制回调，不包括显示器延迟。表中各 P95 取 100 次测量的第 95 个值。点击数据可展开逐次记录。Q07 的 50 路连接结果见上方协议测试。

| 指标 | Windows 11 x64 | Windows Server 2025 x64 |
| --- | --- | --- |
| 通过的窗口场景 | [32 / 32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/results.tsv) | [32 / 32](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/results.tsv) |
| Q01 五次启动中位数 / 最大值 | [143.160 / 621.380 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/quality/background/start.tsv) | [102.429 / 144.282 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/quality/background/start.tsv) |
| Q02 空闲单核平均 CPU / 常驻集峰值 | [1.2031% / 73,183,232 B](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/quality/background/summary.txt) | [0.4167% / 42,627,072 B](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/quality/background/summary.txt) |
| Q03 本地 PTY 回显 P95 | [1.473 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/quality/background/echo.txt) | [3.140 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/quality/background/echo.txt) |
| Q03 后台滚动 30 秒 / 最长帧间隔 | [59.97 FPS / 19.62 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/quality/background/input.tsv) | [53.23 FPS / 49.27 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/quality/background/input.tsv) |
| Q04 回环空闲 / 两路上传回显 P95 | [22.629 / 23.302 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/m4/tabs-latency.tsv) | [34.383 / 19.517 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/m4/tabs-latency.tsv) |
| Q05 追加 120,000 行后核实末尾连续行数 | [100,022 行](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/quality/background/output.txt) | [100,022 行](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/quality/background/output.txt) |
| Q06 千条配置检索 / 五标签切换 P95 | [22.626](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/m1/profile-search.tsv) / [9.489 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/m4/navigation.tsv) | [37.863](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/m1/profile-search.tsv) / [4.547 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/m4/navigation.tsv) |
| Q08 10 GiB 上传 / 下载期间回显 P95 | [31.366 / 42.509 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/q08/10GiB/latency.tsv) | [35.589 / 96.916 ms](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/q08/10GiB/latency.tsv) |
| Q08 相对 1 GiB 的峰值常驻集增量 | [-0.176 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/q08/summary.txt) | [-7.434 MiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/q08/summary.txt) |

Q02 测量单个无连接的空闲窗口，预热 60 秒后记录 300 秒。Windows 11 本次首轮结果为 1.2031%，高于单核 1% 目标。该轮同时运行独立的连接和传输测试。高频循环和大文件测试结束后，用相同程序、全新空白配置[重复采样](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/quality/repeat/summary.txt)，单核平均 CPU 为 0.8073%，常驻集峰值 69,488,640 字节。当时另一个按小时采样的测试进程仍在运行。两次均保留原值。

托管桌面前台[滚动复测](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/quality/foreground/input.tsv)为 56.03 FPS，最长帧间隔 49.255 ms，前台[本地回显 P95](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/quality/foreground/echo.txt)为 2.898 ms。托管环境的持续滚动低于 60 FPS。Q03 仍需高刷新率屏，Q04 仍需 RTT 不超过 10 ms 的物理局域网。Windows 11 使用普通文件，托管桌面使用稀疏源文件，传输量均为完整字节数。两端的传输记录分别见 Windows 11 的 [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/q08/1GiB/file-large.txt)、[10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/q08/10GiB/file-large.txt) 和托管桌面的 [1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/q08/1GiB/file-large.txt)、[10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/q08/10GiB/file-large.txt)。Q08 分别核对原文件、远端和下载件，10 GiB 与 1 GiB 的峰值差可能为负，受进程驻留和采样时点影响。

## 连续运行

[托管桌面的短时记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/q09/accelerated/summary.txt)包含 5 个会话，间隔 20 秒，3 轮后主动关闭。任务数回到 0。[逐窗格明细](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/22a4dba/q09/accelerated/panes.tsv)用于复核哪一个连接重登、哪一个连接传输。

Windows 11 上[每 20 秒一轮的 72 轮测试](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/q09/accelerated/summary.txt)从首次到末次采样经过 1446.8 秒。每轮核对传输摘要，断线重连后采样时均为 5 个在线会话和 20 个后台任务。[首末各六轮](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/22a4dba/q09/accelerated/samples.tsv)的空闲常驻集中位值变化为 -18.822%。全部关闭时会话数和任务数均为 0。

另有一组 [554f185 的早期逐小时数据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/554f185/interrupted/samples.tsv)，共 9 个采样点，跨度 8 小时 7 秒。各轮文件摘要、5 个在线会话和 20 个任务均符合预期。采集环境重置使测试中断，没有最终会话关闭和任务回收数据，未纳入完整验收。

使用 [soak_report.py](../../../tests/soak_report.py) 可重新生成每轮 2 MiB 样本的 SHA-256 并复核状态和资源回收。连续 72 小时、每小时一轮的 Q09 仍待验。不同运行的时长分别报告。
