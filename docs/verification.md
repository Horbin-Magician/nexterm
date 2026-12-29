# Nexterm 0.1.0 验证记录

[下载与安装](releases/v0.1.0.md) · [实机复测](desktop-check.md) · [运行指南](../CONTRIBUTING.md) · [验收用例](roadmap.md) · [性能标准](requirements.md#非功能需求与测量)

**0.1.0 最终版的客户端测试仅在 Windows x64 上运行。macOS arm64 只构建和打包，未对最终应用做运行或安装测试。** 下文保留早期开发提交在 macOS 及 Linux 来宾上的历史记录。

M5–M11 共 44 条用例的步骤、预期和实测见下方分章。**单项通过只适用于记录的环境**。原生输入、真机显示、物理局域网与连续 72 小时运行还需要独立复核。

## 如何读这份记录

- [分发程序](../packaging/build.py)使用 `cargo build --workspace --release --locked`，内含版本信息，禁止带测试入口的程序打包。Windows 安装验证检查原生可见窗口、进程退出、资源和安装前后的配置。
- [窗口测试](../tests/desktop.py)使用另一次 Release 构建，启用 `ui-smoke`。测试驱动真实的 GPUI、PTY、SSH 和 SFTP，使用临时配置和两组隔离的测试身份。发送事件到绘制回调的耗时不含显示器延迟。部分系统交互由固定输入替代。
- [协议测试](../crates/nexterm-session/tests/loopback.rs)使用独立的 AsyncSSH 服务。失联、超时、拒绝、替换密钥和延迟响应均由本机夹具控制。另有通过虚拟网卡连接的 Linux OpenSSH 来宾。两项测试均不使用个人主机和个人密钥。
- [原始数据](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0)保存在 v0.1.0 标签下，按系统和采样时的提交归档。初测、失败和修复后的数据分别保留。复测使用同一脚本时，主机负载、系统缓存和后台任务仍会影响耗时。

## Windows 发布候选的系统集成

[候选提交 22a4dba 的汇总与样本](evidence/0.1.0/README.md)覆盖 Windows 11、Windows Server 2025 和同一批次的 MSI 与 ZIP。新增安装版 SSH 登录与目录传输、旧包降级拦截、托盘回调、通知历史、连续取消三次私钥选择后重开。托管桌面持续滚动低于 60 FPS。以下按提交保留早期对照。

0992059 在三个独立的 Windows Server 2025 桌面上解压同一 ZIP。核对各自执行的 `nexterm.exe`，二进制 SHA-256 与压缩包内一致。以下均使用一次性账户与隔离回环服务。

| 路径 | 实测 |
| --- | --- |
| [私钥选择和重启](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/0992059/zip-identity.txt) | 取消选择不更改会话。重选含空格和中文的临时私钥，保存不登录。移除旧测试文件后重启，按回车才启动 SSH，恰好一次认证、一个终端和一个 SFTP 通道 |
| [系统对话框](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/0992059/zip-dialogs.txt) | 取消下载、建议名称、指定名称、取消上传、多选上传均通过。目录下载与上传摘要一致 |
| [SSH 链接与中文剪贴板](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/0992059/zip-links.txt) | 有效地址只预填，取消和放弃正常，拒绝含命令参数的地址。粘贴内容只在回车后执行一次，复制为纯文本 |
| [协议与凭据](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/0992059/protocol.txt) | 43 项隔离协议测试及 2 项系统凭据测试通过。50 路连接中断开一路后其余 49 路仍可用，全部关闭后任务数从 100 回到 0 |

[Windows 打包作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52197755391/job/161418583908)检查 ZIP、MSI、升级中断和恢复。[Mac 打包作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52197755391/job/161418583809)只执行编译产物的组装、临时签名与压缩。

## 分发包与凭据库

| 平台 | 已执行的检查 | 仍需复核 |
| --- | --- | --- |
| Windows Server 2025 x64 | [编译和凭据库](https://github.com/Horbin-Magician/nexterm/actions/runs/52154254050/job/161272129272) · [ZIP 和 MSI](https://github.com/Horbin-Magician/nexterm/actions/runs/52154254050/job/161280234286)。解压打开 1024 × 700 窗口，当前用户安装，检查可选 SSH 关联，再启动和卸载 | Windows 11 干净用户、原生关联选择与通知送达 |
| macOS 15.8.3 arm64 | [编译和钥匙串](https://github.com/Horbin-Magician/nexterm/actions/runs/52154254050/job/161272129587) · [ZIP 和 DMG](https://github.com/Horbin-Magician/nexterm/actions/runs/52154254050/job/161280234298)。ZIP 窗口 1024 × 681，验证并挂载磁盘映像，检查签名，复制应用，启动并移除 | 下载隔离属性、真实访达安装、Retina 与通知中心 |

以上为 7f1c02e 的[汇总验证](https://github.com/Horbin-Magician/nexterm/actions/runs/52154254050/job/161280529177)。两端在托管机上运行，启动子进程的搜索路径去除开发工具，未连接个人 Agent。系统本身仍有开发工具。预置 v1 数据逐字节比对通过。凭据库用例在一次性账户创建、读取、替换和清除测试记录。Windows 未签名，macOS 为临时签名且未公证。

### 使用 ZIP 中的正式程序登录和传输

0d59485 的[汇总验证](https://github.com/Horbin-Magician/nexterm/actions/runs/52167803379/job/161323209167)通过后，[Windows Server 2025](https://github.com/Horbin-Magician/nexterm/actions/runs/52167803379/job/161323330086) 和 [macOS 15 arm64](https://github.com/Horbin-Magician/nexterm/actions/runs/52167803379/job/161323330112) 各在新的托管桌面解压本平台 ZIP。测试程序只用系统事件操作这个进程的窗口，开发工具从客户端搜索路径移除。临时输入和服务端均属于本次测试。下载 7 个文件并复核后，两个包内的可执行文件摘要都与窗口日志中的程序一致。

| 平台与客户区 | ZIP 内可执行文件 SHA-256 | 下载件和回传件共同的 SHA-256 |
| --- | --- | --- |
| Windows，1024 × 700 | `b10c947ba72b026df5a9cb65517e177b6b3838e67b45d5b95378f1e9740e817c` | `dde492478d94ff331e6869f825af1b1a5ea250315ec7da95cd54c11b03bff53b` |
| Mac，1024 × 653 | `ef3cc5691cf9a2b521b914aa81713dfa4ed6f5dbe7da152cbc0136d4ffc6c4ea` | `d7bb588135b4419844ca774734111e98a3eb80219b50ae423a82682d5e66e816` |

`--session` 只定位。按回车后各建立一个 SSH 连接、一个终端和文件通道，服务端只收到一次指定的回显命令。双栏管理器预览下载目录，确认后核对 196,617 字节的随机样本。服务端改名保留原件后，反向预览并上传。两次确认前均检查目标不存在。退出后会话配置未变，无崩溃标记。先前 87ccea2 的 Windows 作业缺少系统路径，Mac 已登录却未能通过模拟点击下载。修复了 Windows 子进程的系统路径，Mac 改用发到本进程的菜单快捷键和方向键。上表记录的是复测构建，最终发布包请使用[发布页的 SHA256SUMS](releases/v0.1.0.md#下载与安装)。

f869cba 在一次性桌面上加入原生剪贴板和文件选择测试。[Mac](https://github.com/Horbin-Magician/nexterm/actions/runs/52173479166/job/161343740556) 和 [Windows](https://github.com/Horbin-Magician/nexterm/actions/runs/52173479166/job/161343740555) 均可从系统剪贴板粘贴中文。按回车前服务端未收到完整命令，回显仅一次。全选并复制后，外部进程取得了无转义序列的纯文本。Mac 同次完成目录往返。Windows 的取消保存、按建议文件名保存、另存到指定路径和取消上传均通过，多选输入框的内容与测试给出的三个路径不一致，未确认上传。

99335cd 缩短了三个测试文件的绝对路径，保留空格、中文、空文件和二进制内容。[Windows 复测](https://github.com/Horbin-Magician/nexterm/actions/runs/52177068521/job/161352030053)逐项验证了 5 次对话框开关。取消另存时服务端未读源文件，按建议名和按指定路径保存均逐字节一致。取消上传后远端目录不变，多选上传产生了且只产生了预期的 3 个文件，大小分别为 0、32,768 和 65,536 字节。此轮 [Mac](https://github.com/Horbin-Magician/nexterm/actions/runs/52177068521/job/161352030060) 和 Windows 的 ZIP 均通过跨进程中文剪贴板、单次登录、SFTP 目录往返和退出清理。Mac 此轮未操作系统文件对话框。

在 Windows 11 200% 缩放下，使用 99335cd 的测试构建和 `tests/native_window.py --links`。从真实窗口消息完成登录、目录下载与回传、退出。再分别打开带有效 SSH 地址和非法查询参数的窗口。前者关闭时提示有未保存的草稿，可取消和放弃。后者没有修改表单。全程只观察到第一次手动登录，配置保留。见 [1120 × 700](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/links-1.txt) 和 [1024 × 653](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/99335cd/links-2.txt)。本地探针从临时目录读取请求参数，注册表命令由 MSI 作业另查。Windows 默认处理程序没有改变。

a5926b0 在 [Windows Server](https://github.com/Horbin-Magician/nexterm/actions/runs/52179350972/job/161361851592) 复测 ZIP。程序从含空格和中文的文件夹启动，传输和退出后再分别接收合法地址和带命令参数的地址。前者产生未保存的草稿，关闭时能取消，也能明确放弃。后者没有创建草稿。整个过程只建立最初手动确认的一次 SSH 连接，配置保持原样。此项直接按注册表中的参数形式启动，未修改系统默认关联。

该次 [Mac 作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52179350972/job/161361851535)也从同类路径启动并通过跨进程剪贴板，文件选择超时。服务端记录首次申请 90 列后马上收到改尺寸的请求，测试按最早的临时列数判断文件面板是否展开。112fcca 提前计算无分屏窗口的首个终端大小，后续测试核对首次分配和首条命令后的行列数。文件面板与链接改在独立的桌面上验证。

d977bcf 的 [Windows 链接](https://github.com/Horbin-Magician/nexterm/actions/runs/52184928781/job/161378833551)、[Windows 文件选择](https://github.com/Horbin-Magician/nexterm/actions/runs/52184928781/job/161378833610) 和 [Mac 链接](https://github.com/Horbin-Magician/nexterm/actions/runs/52184928781/job/161378833608)都在单独的托管桌面运行。Windows 的首次 PTY 为 83 × 26，Mac 为 110 × 24，均与第一条命令发送后的尺寸一致。Mac 通过 `open -a` 将地址交给已验证的应用包，新增窗口中的主机名为 `127.0.0.1`，未增加登录次数。两端 ZIP 均验证了跨进程粘贴、复制、目录双向传输、退出和配置保持。没有更改默认 SSH 处理程序。

同次 [Mac 文件选择作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52184928781/job/161378833586)由一个窗口变为两个，未发现模态标记，等待面板超时。测试没有将此轮记为通过。GPUI 用异步方法显示 [AppKit 文件面板](https://developer.apple.com/documentation/appkit/nssavepanel)。后续检查额外识别受测进程的独立窗口，结合取消前后的服务端读写、保存件内容和上传清单判断结果。

[5e8d10f 的分发包与系统测试](evidence/0.1.0/5e8d10f/README.md)列出每个工作流和产物摘要。Windows 与 Mac 均能通过系统入口打开 SSH 地址，登录、目录往返和退出正常。Windows 的另存与多选上传通过。Mac 已能识别独立文件面板，向主进程发送 Escape 后未能确认面板关闭。

### 原生文件对话框与 SSH 链接

[cbebbf2 的 10 个作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52193643041)均通过。另行下载汇总产物 `18010860417`，共 53,924,603 字节，SHA-256 为 `98e5b2968a1d079d7c288fc8b3bc556b81f513f459a886b86dfefea1f55c6db5`。按该提交的版本和锁文件核对 7 个文件，两个 ZIP 内的可执行文件摘要分别与下列窗口记录一致。此处是候选样本。安装时请使用[正式发行包的校验值](releases/v0.1.0.md#下载与安装)。

| 窗口日志 | 对话框结果 | 地址入口 |
| --- | --- | --- |
| [Windows Server](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/cbebbf2/zip-dialogs.txt) | 取消保存、按建议名保存、指定路径另存、取消上传及多选上传通过 | [命令行 URI](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-server/cbebbf2/zip-links.txt)打开未保存表单，能取消或放弃，拒绝带命令参数的地址 |
| [macOS](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/cbebbf2/zip-dialogs.txt) | 取消保存、按中文建议名保存、取消上传及多选上传通过 | [系统 URL 事件](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/macos-arm64/cbebbf2/zip-links.txt)打开第二窗口，预填主机正确 |

[Mac 测试](../tests/native_mac.swift)只读取受测进程的窗口与文件面板，在系统返回选中清单后才确认。两端在取消保存时均无服务端读取，取消上传时远端目录不变。多选后只新增 0、32,768 和 65,536 字节的三个文件，名称含中文和空格，内容逐字节一致。全部四个作业还检查了单次登录、跨进程中文剪贴板、双向目录传输及退出清理。系统默认 SSH 关联、访达和资源管理器定位留给实机复核。

### 安装中断与恢复

7e771da 的 [Windows 测试](https://github.com/Horbin-Magician/nexterm/actions/runs/52157382582/job/161290696141)用[一次性 MSI](../packaging/msi.py)模拟旧产品。安装包版本 0.0.1，使用同一客户端程序和特有的说明文件，只存在于托管作业的临时目录。先分别从 ZIP 和 MSI 启动，再安装模拟旧产品。让测试升级事务在执行更改后、最终确认前返回 1603。检查日志确实到达指定步骤，旧产品注册、说明文件和原配置恢复，窗口仍可启动。再用正常 MSI 升级，核对文件和版本，重开窗口并卸载。四次开窗均为 1024 × 700。没有上一正式版可验证跨版本客户端兼容性。

同一提交的 [macOS 作业](https://github.com/Horbin-Magician/nexterm/actions/runs/52157382582/job/161290696170)核对 ZIP 与重新挂载的 DMG，两次均打开 1024 × 681 窗口。[七份文件汇总校验](https://github.com/Horbin-Magician/nexterm/actions/runs/52157382582/job/161291139648)通过。

## 共同回归

| [路线图场景](roadmap.md#4-windows-和-macos-通用回归) | 覆盖和结果 | 边界 |
| --- | --- | --- |
| 信任与登录 | [M0](m0.md)、[M1](m1.md) 和 [43 项协议复测](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/protocol.txt)。首连拒绝、超时、密码和私钥、密钥变更、通道开闭均通过 | Windows 原生私钥选择通过，独立主机待验 |
| 真实终端 | [M2](m2.md)、[M5](m5.md#验证记录)。中文、选区、滚动、缩放、退出恢复和窗口尺寸均有固定样本。Windows 经 Linux 来宾复测六个全屏程序 | 不同键盘、系统输入法和更多剪贴板格式待验 |
| 文件正确性 | [M3](m3.md)、[M8](m8.md#验证记录)。空文件、中文名二进制、1 GiB 与 10 GiB 各核对原件、服务端与下载件 | 真实磁盘、局域网组合待验 |
| 传输故障 | 已覆盖取消、拒绝写入、晚到的同名文件、断线、清理失败、重试与核对后续传 | 提交应答丢失时保留「待核对」，请人工比较两端文件 |
| 通道隔离 | 禁用 SFTP 后 PTY 仍能回显，坏掉的文件通道不终止整个会话。另测 [OpenSSH 文件服务](m3.md)和[两个同配置标签隔离](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/linux.txt) | 其他服务端实现待验 |
| 并发与重连 | [M4](m4.md) 的[20 轮报告](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/440eb8d/m4/tabs-check.txt)、[Q07 断开一路](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/protocol.txt)和 M7 心跳恢复核对了输入、文件队列归属及资源回收 | 物理局域网下的 Q04 仍待验 |

[Windows 11 与 UI 工作区的对照](evidence/0.1.0/windows-x64/672ac75/ui/README.md)覆盖 72 个场景。两次独立运行的控件位置与焦点状态一致，45 个终端场景的行列数保持 D6 基线，紧凑窗口可聚焦私钥口令框。空闲和双上传的三轮回显 P95 中位值均在基线容差内。

## M5–M11 功能覆盖

各行首列链接到逐项实测。窗口场景名可传给 `python tests/desktop.py --only`，不含协议、操作系统凭据库和来宾测试。Windows 11 的[首轮完整记录](evidence/0.1.0/windows-x64/440eb8d/README.md)和[1024 × 653 窄窗口复测](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/bdceb5b/compact/results.tsv)可分别查看。[65738a7 完整复测](evidence/0.1.0/windows-x64/65738a7/README.md)的 31 组场景均通过，包括 1 与 10 GiB 普通文件。[c1bad88 完整复测](evidence/0.1.0/windows-x64/c1bad88/README.md)加入跨窗口生产标记变更，32 组全部通过，10 GiB 相对 1 GiB 常驻集峰值增加 0.172 MiB。

| 用例 | 窗口场景与其他检查 | 人工复测重点 |
| --- | --- | --- |
| [M5-01–06](m5.md#验证记录) | `m5`、`m2`，大小写、正则、软折行、宽字符复制、链接、编码、字体及 Q03 / Q05 | Windows 125% / 150%、Retina、输入法候选窗、图标字体、高刷屏 |
| [M6-01–06](m6.md#验证记录) | `m6`、`m6-organize`、`m6-production`、`q06-search`、`q06-tabs`，窗格输入归属、转移标签、离线恢复、继承、并发编辑、环境标识 | 移除外接屏、跨屏缩放与换主题组合 |
| [M7-01–07](m7.md#验证记录) | `m7`、`m7-mfa`、`m7-config`、`m7-lock`、`m7-retry`、`m7-outage`，另测系统凭据、Agent、多跳和代理。[Windows PowerShell 和 CMD](evidence/0.1.0/windows-x64/5a8e007/README.md#本地-shell-的首个事件)及 macOS Bash 和 zsh 运行本地 PTY | WSL、实体安全设备、独立网络间切换 |
| [M8-01–07](m8.md#验证记录) | `m8-manage`、`m8-resume`、`m8-pool`，[目录树、链接与目录时间差](evidence/0.1.0/windows-x64/99335cd/README.md)、[筛选、排序和权限拒绝](m8.md#文件管理器的筛选收藏与拒绝写入)、队列并发、前缀核对、编辑冲突和 SFTP 跟随 | Finder / 资源管理器拖放、下载定位、实机文件选择 |
| [M9-01–05](m9.md#验证记录) | `m9`、`m9-startup`、`m9-events`，模板、历史、广播、连接后动作、退出码、过期事件、日志及快捷键 | 系统通知点击与不同键盘布局 |
| [M10-01–05](m10.md#验证记录) | `m10`，隔离服务上的 SSH 转发、多跳校验、批量执行与取消。用[完整与精简配置的 Linux 来宾](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/85d0ac4/linux.txt)核对采样和进程操作 | 其他 Linux 发行版、受限权限和网络组合 |
| [M11-01–08](m11.md#验证记录) | `m11-backup`、`m11-link`、`m11-recover`、`m11-tray`、`m11-language`，另测版本和摘要校验、中断、迁移、异常退出与安装 | 尚无前一正式版本。仍需实际点击托盘菜单与系统通知、跨正式版本升级和 Q09 长稳验收 |

## 性能样本

[Windows 11 的 85d0ac4](evidence/0.1.0/windows-x64/85d0ac4/README.md)和[同版 Rust 源码的两台托管机](evidence/0.1.0/5e8d10f/README.md#桌面与性能)各通过 32 组桌面和 43 项协议测试。Windows 11 在 60 Hz 屏上一次测得 60.00 FPS，托管机均未达到 60 FPS。三台机器的 1 GiB 与 10 GiB 双向传输均通过三端摘要和内存检查。Windows Server 两次[下载期间的回显 P95](evidence/0.1.0/5e8d10f/README.md#大文件传输期间的回环回显)为 160.6、128.3 ms。相应上传为 35.6、35.4 ms。物理局域网尚未实测。

### 初测

以[标准](requirements.md#非功能需求与测量)为准。下表按 **Windows 11 开发机**、**Windows Server 托管机**、**macOS 托管机**区分。初测时分别为 60 Hz / 200%、虚拟显示 / 100%、虚拟显示 / 1 倍。系统版本、处理器、内存、窗口和二进制摘要见各份记录。

| 指标 | Windows 11 | Windows Server | macOS arm64 |
| --- | --- | --- | --- |
| Q01 启动中位值 / 最大值，5 次 | 141.639 / 197.055 ms | 97.783 / 178.494 ms | 390.689 / 2,005.839 ms |
| Q02 单核平均 CPU / 常驻集峰值 | 0.5937% / 57,544,704 B | 0.5521% / 42,504,192 B | 0.0300% / 71,794,688 B |
| Q03 本地回显 P95，100 次 | 1.379 ms | 2.898 ms | 1.386 ms |
| Q03 30 秒滚动 / 最长帧间隔 | 58.97 FPS / 33.67 ms，复测 60.00 / 19.92 ms | 55.90 FPS / 49.12 ms | 20.40 FPS / 68.73 ms |
| Q04 空闲 / 两路上传 P95，回环各 100 次 | 24.3 / 24.3 ms | 33.8 / 34.8 ms | 33.3 / 31.0 ms |
| Q05 连续输出 120,000 行，保留序号连续 | 100,022 行 | 100,022 行 | 100,020 行 |
| Q06 检索 / 切换标签 P95，各 100 次 | 23.477 / 8.274 ms | 39.596 / 18.959 ms | 24.424 / 14.972 ms |
| Q07 断开 1 路后的存活数 / 清理后任务 | 49 / 0 | 49 / 0 | 49 / 0 |
| Q08 1 与 10 GiB 峰值之差 | +0.012 MiB | 初测仅 1 GiB | 首轮中止 |
| Q09 72 小时 | 待验 | 待验 | 待验 |

- Windows 11 的 [Q01–Q05](evidence/0.1.0/windows-x64/b7c62db/README.md)、[绘制复测](evidence/0.1.0/windows-x64/bdceb5b/README.md)、[检索和大文件](evidence/0.1.0/windows-x64/440eb8d/README.md)、[并发](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/4913209/protocol.txt)。Q04 另测 OpenSSH 来宾，空闲、上传、下载的 P95 为 32.4、49.8、39.3 ms，虚拟网卡承载 64 MiB 双向传输。
- [Windows Server 初测](evidence/0.1.0/windows-server/440eb8d/README.md)与 [macOS 初测](evidence/0.1.0/macos-arm64/440eb8d/README.md)。Mac 第一次出现窄窗口文件栏被自动收起，测试未主动展开导致 M0 中止。[c8a54fb 复测](evidence/0.1.0/macos-arm64/c8a54fb/README.md)补齐 Q04 与 Q06，锁屏和大文件场景出现另外三项失败。[f6ae92c 的双平台对照](evidence/0.1.0/hosted.md)中，Windows 31 组均通过，Mac 锁屏与 10 GiB 通过，焦点和 1 GiB 测试各有一处失败。
- Q01 每次使用新进程和空配置，未清除操作系统缓存。Q02 单窗口空闲 60 秒后连续采样 300 秒。Q03 两个托管桌面初测均低于 60 FPS。Windows 11 使用独立节拍投递滚轮事件后，一次达到 60.00 FPS，[下一次](evidence/0.1.0/windows-x64/5f411bf/README.md)为 59.90 FPS，仍有间隔超过 30 ms 的样本。[后续六轮对照](evidence/0.1.0/windows-x64/3f48511/README.md)中缩短了视口变化的等待时间，滚轮输入到首次到达目标位置的绘制 P95 中位值由 22.10 降至 16.99 ms，进程 CPU 从单核的 15.57% 升至 16.37%。高刷屏仍待验。Q04 仍缺 RTT ≤ 10 ms 的物理局域网。Q05 末行均为 119999，保留行数包括 100,000 行历史和当前可见的带序号内容。
- Q07 使用两个独立回环服务。Q08 普通文件与稀疏夹具分开记录，均通过 SFTP 传输实际字节。Q09 需 5 个会话连续运行 72 小时，每小时一轮，末 6 小时的空闲常驻集中位值相对前 6 小时增幅不超过 10%，最终任务数回到起点。[短周期对照](evidence/0.1.0/windows-x64/a900654/README.md)中，16 轮样本增长 14.610%，第 10 轮首次分配历史缓冲。另两组 72 轮分别为 +1.929% 和 −10.365%。三组关闭后任务数均回到 0。[托管机短周期样本](evidence/0.1.0/hosted.md#7e771da-的短周期资源回收)也有增长超过 10% 的情况。[后续实测](evidence/0.1.0/windows-x64/6c2c8bf/README.md)发现，首次登录时调整列数会丢弃初始缓存。改为在认证期间测量可见窗格后，第 9 到第 10 轮的增量由约 9.6 MB 降到 0.27 MB。

### Windows 11 候选版复测

[99335cd 目录修正后](evidence/0.1.0/windows-x64/99335cd/README.md)的 43 项协议测试、32 组桌面回归均通过。10 GiB 双向传输比 1 GiB 增加 0.137 MiB 峰值。目录下载问题原先在 16 次中出现 4 次，修正后追加的 20 轮均通过。另见[托管桌面的 32 组结果与滚动历史对照](evidence/0.1.0/hosted.md#0d59485-的滚动历史对照)。

[71ae0fd 全套桌面回归](evidence/0.1.0/windows-x64/71ae0fd/README.md)在修正首次 PTY 大小和锁定期间的文件选择后运行。32 组全部通过。1,000 条配置检索、5 个活动标签间切换 P95 分别为 24.091 和 8.325 ms。10 GiB 与 1 GiB 文件往返峰值相差 0.457 MiB，三端摘要均一致。

[cefc3d6 的 Q01–Q05 样本](evidence/0.1.0/windows-x64/cefc3d6/README.md)中，启动中位数 142.512 ms，空闲单核 CPU 0.6823%，常驻内存峰值 63,741,952 字节。100 次本地回显 P95 1.307 ms。30 秒滚动有 1,799 个不同绘制位置，平均 59.97 FPS，仍低于目标。加载 120,000 行后核实连续的 100,022 行。OpenSSH 虚拟网卡空闲、上传、下载期间 P95 分别为 31.6、49.3 和 41.1 ms。高刷屏和物理局域网待验。

[73cdbae 复测](evidence/0.1.0/windows-x64/73cdbae/README.md)同时记录输入投递和窗口激活状态。启动中位数 146.794 ms，空闲单核 CPU 0.6667%，常驻内存峰值 65,978,368 字节。本地键盘回显 P95 1.548 ms。3,750 次滚轮事件全部投递，绘制 1,799 次，平均 59.97 FPS。OpenSSH 来宾空闲、上传和下载回显 P95 分别为 32.5、54.8 和 39.4 ms。

## 复现与扩大验证

先按[贡献指南](../CONTRIBUTING.md)准备依赖和隔离测试账户。窗口探针会写入测试剪贴板，建议在独立桌面运行。只使用测试数据，勿在生产主机上执行故障、进程和凭据用例。

```sh
python tests/m0.py
cargo test -p nexterm-session --locked --test local -- --nocapture
cargo test -p nexterm-session --lib --locked vault::tests:: -- --ignored --nocapture
python tests/quality.py startup echo output
python tests/desktop.py --large
python tests/soak.py
```

- [质量测量](../tests/quality.py)输出到 `target/quality`。[桌面回归](../tests/desktop.py)输出到 `target/desktop`，可分别指定 `--only m5 m6` 或 `--large --sparse`。后者让源文件和测试服务器使用稀疏文件，客户端仍完整下载，需另备至少 12 GiB 空闲空间。
- [稳定性](../tests/soak.py)默认每 3,600 秒一轮，共 72 轮，含预热和结束清理，输出到 `target/q09`。缩短间隔或轮数均记录为诊断。请关闭自动睡眠，电源接通，另外记录机器是否锁屏或承受其他负载。用 `python tests/soak_report.py <采样目录>` 可离线复核逐轮文件摘要、会话和窗格状态、时间、任务基线与内存中位值。`--require-full` 拒绝短时、加速或缺少窗格明细的样本，不会拼接各次运行。
- [Linux 来宾](../tests/linux_guest.py)需要 QEMU。首次运行 `python tests/m2.py --linux --fullscreen --release --fetch` 下载并校验夹具。然后运行 `python tests/m3.py --linux --release`、`python tests/m4.py --linux --release`、`python tests/m10.py`、`python tests/m10.py --minimal`。本机测试网络只绑定回环。
- [工作流](../.github/workflows/ci.yml)将桌面测试程序与分发包分开。Windows 执行桌面测量及发行 ZIP 和 MSI 检查。Mac 使用 `--macos-package-only` 生成应用、ZIP 和 DMG。汇总作业在 Windows 上静态检查两套清单和 ZIP 内容，核对提交、文件名、字节数和 SHA-256。

## 依赖与发布边界

`cargo audit` 使用当前 RustSec 数据检查锁文件。记录时无已知漏洞报告，有两项停止维护提示。[paste](https://rustsec.org/advisories/RUSTSEC-2024-0436.html) 在锁文件的 rav1e 依赖链上，当前两个分发目标的普通依赖树均未选中。[ttf-parser](https://rustsec.org/advisories/RUSTSEC-2026-0192.html) 由 GPUI 0.3 的依赖链引入。需跟进上游升级并复测字体回退、宽字符和窗口渲染。依赖扫描无法排除所有缺陷。
