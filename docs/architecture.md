# Nexterm 架构设计

[返回项目概览](../README.md) · [M0 验证](m0.md) · [M1 验证](m1.md) · [M2 验证](m2.md) · [M3 验证](m3.md) · [M4 验证](m4.md) · [实施与验收计划](roadmap.md)

## 1. 一次登录，两条通道

窗口包含多个标签，每个标签可以有一棵分屏树。树叶对应独立窗格，代码中的 `Tab` 和 `TabId` 表示这些实例。多个窗格使用同一个主机配置时分别认证。远程窗格先在通道 A 申请伪终端（PTY）并启动 Shell，首次列目录时在同一连接的通道 B 请求 SFTP 子系统。窄窗口可先收起文件面板。传输无需向终端注入命令。各窗口的队列按窗格汇总。

```text
一个远程窗格
└── Session（一个已认证的 SSH 连接）
    ├── 通道 A · 交互终端
    │   ├── 键盘 / 输入法 → 输入编码 → 远端 PTY → Shell
    │   └── Shell 输出 → VT 解析与屏幕网格 → 可见行快照 → GPUI 绘制
    └── 通道 B · SFTP（按需打开）
        ├── 目录操作 → SFTP 请求 → 目录列表 → 文件面板
        └── 本地文件 ⇄ 分块读写 ⇄ 远程文件（进度显示在面板底部）
```

SSH 允许多条会话通道共用一条连接，每条通道只启动一种服务。实现时通过 [russh 的 Handle](https://docs.rs/russh/latest/russh/client/struct.Handle.html) 分别创建两个 `channel_open_session`，并用 [Channel](https://docs.rs/russh/latest/russh/struct.Channel.html) 发起请求。按顺序等待 PTY、Shell 和子系统各自的成功回复，处理拒绝、超时和提前关闭。协议依据见 [RFC 4254 第 5、6 节](https://www.rfc-editor.org/rfc/rfc4254#section-5)。

**共用连接也会共用带宽和故障。** 服务端可能禁用 SFTP，或通过 [OpenSSH MaxSessions](https://man.openbsd.org/sshd_config#MaxSessions) 限制并发会话。第二条通道被拒时只在文件面板提示原因和重试入口，保留 Shell。底层连接断开时，两条通道一起失效。普通 SFTP 操作不会为此重连。监控和批量命令可使用独立的 exec 通道。隧道在用户确认后另行连接，生命周期独立于终端。

## 2. Cargo 工作区

四个 crate 共享一份锁文件。依赖从界面指向业务和终端核心。终端模型可脱离网络做字节级测试，会话、配置与文件提交可在隔离主机上脱离 GPUI 联调。

| 模块 | 职责与入口 |
| --- | --- |
| [nexterm-app](../crates/nexterm-app/src) | `main.rs` 初始化运行时和窗口。`workspace` 管理窗口、分屏树、标签、焦点、工具面板、队列、运维与锁。`tab.rs` 持有一个窗格的状态。`terminal_view`、`files`、`manager` 负责交互绘制 |
| [nexterm-session](../crates/nexterm-session/src) | `ssh`、`local`、`terminal_io` 负责连接、PTY 和事件循环。`sftp`、`transfer`、`scheduler`、`manager` 负责文件任务。`network`、`vault`、`trust`、`profile`、`settings` 管理身份与配置。`shell`、`commands`、`recording`、`ops`、`tunnel`、`recovery`、`updates` 提供专项能力 |
| [nexterm-terminal](../crates/nexterm-terminal/src) | `codec`、`input` 按编码和模式处理数据。`lib.rs` 维护解析器和终端，`frame` 生成绘制快照，`viewport` 管理滚动与选择，`search` 处理逻辑行、字格和正则匹配 |
| [nexterm-i18n](../crates/nexterm-i18n/src) | `catalog` 管理中英文固定文案。动态格式由 `fmt!` 分支生成。远程文件名、输出、用户输入不送入翻译目录 |

[自动化测试](../tests)使用受控服务器、配置和文件。`ui-smoke` 仅用于测试程序，允许在指定临时目录内驱动真实窗口。正式构建不含此模块。[打包脚本](../packaging/build.py)核验版本字符串，拒绝带探针标记的二进制。[工作流](../.github/workflows/ci.yml)先保存正式产物，再单独构建和传递探针。

## 3. 依赖基线

| 用途 | 主要依赖 | 选择理由 |
| --- | --- | --- |
| 桌面界面 | [gpui](https://docs.rs/gpui/latest/gpui/) + [gpui_platform](https://gpui.rs/docs/installation/) | 同一套窗口和输入模型，终端用自定义绘制。两者按[版本说明](https://gpui.rs/docs/reference/versioning/)配套升级 |
| 终端模拟 | [alacritty_terminal](https://docs.rs/alacritty_terminal/latest/alacritty_terminal/term/struct.Term.html) | 复用 VT 解析、屏幕网格、历史、模式和脏区。应用负责输入编码和渲染 |
| 网络与传输 | [Tokio](https://docs.rs/tokio/latest/tokio/) + [russh](https://docs.rs/russh/latest/russh/client/index.html) + [russh-sftp](https://docs.rs/russh-sftp/latest/russh_sftp/client/struct.SftpSession.html) | 后台异步 I/O，可在已认证的连接上打开 SFTP 流，直接获取文件操作结果和进度 |
| 配置 | directories、serde、toml、uuid、tempfile、zeroize | 定位用户目录，用 UUID 区分重名会话，校验文件并原子替换。系统凭据保存独立于配置 |
| 本地终端与编码 | portable-pty、encoding_rs | 本地和 SSH 共用终端网格与输入处理。按会话增量转码 |
| 备份与更新 | argon2、aes-gcm、reqwest、sha2 | [加密会话备份](m11.md#换机或分享一组会话)、限定来源的 HTTPS 更新及包校验 |

关键依赖摘自根目录 [Cargo.toml](../Cargo.toml)。各 crate 只继承自己需要的依赖，具体解析结果见 [Cargo.lock](../Cargo.lock)。

```toml
[workspace.dependencies]
gpui = "=0.3.0"
gpui_platform = { version = "=0.3.0", features = ["font-kit"] }
alacritty_terminal = { version = "=0.26.0", default-features = false }
tokio = { version = "1", features = ["rt-multi-thread", "net", "fs", "io-util", "sync", "time", "macros"] }
russh = "=0.67.1"
russh-sftp = { version = "=4.0.0", features = ["raw-string"] }
serde = { version = "1", features = ["derive"] }
toml = "1"
uuid = { version = "1", features = ["v4", "serde"] }
```

Windows x64 与 macOS arm64 的工具链和窗口验证见[平台矩阵](verification.md)。`raw-string` 保留 SFTP 路径原始字节，遇到非 UTF-8 名称时跳过并显示数量，避免有损转换后选错文件。

## 4. 会话与线程边界

**布局按组展示，运行状态按窗格保存。** 任何异步回调都必须能定位最初的对象。名称、当前选择和列表下标都会变化。

- `Workspace` 持有 `Profiles`、有序的 `Entity<Tab>` 集合、`Group` 布局和活动窗格的 `TabId`。窗格标识在进程内唯一。移动整组时复用原始实体，复制和重新打开布局时另行创建。`Pane` 控制会话列表、终端和传输队列三个页面。顶层先处理切换快捷键，普通输入交给活动窗格的焦点控件。分屏内其他可见窗格仍会绘制。
- `ProfileBook` 保存已提交的主机配置，`Editor` 保留独立的草稿。`ListState` 单独保存最后一次搜索词和折叠分组。使用文件锁、旧值检查和同目录原子替换，其他窗口已经修改时跳过写入。
- `Tab` 持有连接目标快照 `Target`、一次登录的 `Attempt`、指纹确认、终端 `Surface`、文件面板 `Explorer` 及焦点。`Page` 指示终端或重连表单，`Phase` 区分连接中、已连接、终端已退出及已断开。认证秘密来自当次输入或已确认的系统凭据引用。编辑或删除已保存的主机不会改写现有窗格的连接目标。
- `Tab::set_foreground` 在不可见时停止生成可见帧，清空输入法预编辑、未确认粘贴和重连口令。后台 PTY 继续解析输出、回复查询并进行文件传输。返回时显示最新快照并恢复文件编辑或终端焦点。标签栏只观察连接状态、待处理标记、队列长度和进度等变化。
- 每次连接使用新的 `generation` 和消息通道。网络事件、选择器和异步确认都要核对所属标签与代次。在线重连等旧连接的 `Closed` 到达后才开始新连接，收到 `Ready` 后才重置旧屏幕和目录。重连失败仍可回看旧终端。
- 移除标签前先等待传输清理或最终提交。若在确认关闭后发现清理结果或提交结果不确定，保留标签与核对路径。后台标签用标记提示，前台会话继续接收输入。窗口整体退出时等待所有标签关闭。

| 对象 | 状态与动作 |
| --- | --- |
| 连接 | `Connecting → VerifyingHost → Authenticating → Ready`。可取消或超时。断开后允许手动重连。仅可重试的网络错误按配置退避重连。均不重放按键和命令 |
| 终端 | `Opening → Running → Exited`。Shell 正常退出保留末屏。若仍在传文件，保持文件通道直到完成或用户明确关闭 |
| 文件面板 | `Idle → Opening → Ready / Unavailable`。收起面板不取消任务。切换目录时用请求序号忽略过期结果 |
| 传输 | `Queued → Running → Finalizing → Done`。启用续传的单文件可保留同进程检查点。失败或取消要保留结果和清理状态。提交结果不明时标记为待核对 |

- **界面线程**处理焦点、输入、绘制和弹窗。通过 `Session` 发出输入、改尺寸、列目录、上传、下载、取消、关闭等命令。主机指纹核对使用一次性回复，关闭窗口就取消等待。
- **后台 Tokio 运行时**由应用持有一份。每个会话有一个管理任务，分别驱动终端读写、文件操作和取消。慢磁盘、密钥解密和目录扫描不会在 GPUI 回调里执行。
- **消息队列**按语义区分。用有界 `mpsc` 传送命令，`watch` 发布最新可见帧和尺寸，`oneshot` 返回主机指纹确认结果。原始字节按序解析，UI 输入队列满时提示用户。单次粘贴上限 1 MiB。只合并中间帧、尺寸和进度，保留任务完成、错误和信任确认。关闭有独立取消信号。
- **退出顺序**先确认活动传输，停止接受新任务，取消或等候文件写入，关闭通道与 SSH，超时后释放后台任务。切换标签只改变可见性，不中断 I/O。

## 5. 终端显示与输入

1. 每个会话独占解析器和 `Term`。将收到的原始字节按序交给增量解析器，保留跨包 UTF-8 和转义序列。把 [PtyWrite 等终端事件](https://docs.rs/alacritty_terminal/latest/alacritty_terminal/event/enum.Event.html) 的必要协议应答写回原通道，默认禁止远端通过 OSC 52 读写本地剪贴板。
2. 后台用 `watch` 合并可见帧，常规更新的最短间隔为 8 ms，通道退出前可以立即发布末帧。GPUI 的 `canvas` 裁剪到终端边界，同样式连续 ASCII 合并绘制。中文宽字符和组合字符按独立字格定位，避免字体回退造成后续列错位。保留完整可见区快照，[本机回显延迟](m2.md#回显延迟)已达到当前目标。
3. 窗口、字体、缩放或文件面板宽度变化时，以可用区域和实测字格计算行列，至少 2 列、1 行。同步更新本地网格和远端 `window_change`。用远端 `stty size` 检查最后的尺寸。
4. [EntityInputHandler](https://docs.rs/gpui/latest/gpui/trait.EntityInputHandler.html) 只向输入法暴露预编辑文本。`Composition` 在 UTF-16 和 Rust 字节边界之间转换，保持局部替换、选区和插入点一致。预编辑在本地绘制，最终提交一次。隐藏光标时仍保留插入点供候选窗定位。取消、失焦、切页和断开会清除预编辑。
5. 终端历史默认保留 5,000 行，上限为 100,000 行。`ViewAction` 的坐标相对可见区，应用时转换成带历史偏移的网格锚点。`Input::Copy` 在同一队列中排在最后一次拖动之后，以 `oneshot` 取回文本。复制保留实际换行和组合字符，合并软折行并跳过隐藏内容。PTY 结束后 `Event::Scrollback` 把网格所有权交给窗口，离线回看与复制不依赖后台任务。
6. 按键和鼠标在 SSH 工作线程按最新 VT 模式编码。应用请求鼠标时支持普通、UTF-8 与 SGR 编码，按住 `Shift` 则在本地选字。备用屏未开启鼠标且允许滚轮翻页时，滚轮转成适配当前光标模式的上下键。焦点报告按需发送。相关协议见 [xterm 控制序列](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)。
7. 粘贴统一换行并过滤控制字符，保留制表符和换行。多行文本须确认。确认时核对会话代次、主屏或备用屏及括号粘贴模式，工作线程在写入前再检查当前模式。模式不一致时丢弃请求并提示用户。
8. 查找在后台从有界[逻辑行快照](../crates/nexterm-terminal/src/search.rs)生成匹配。请求编号与网格版本防止过期结果覆盖新查询，历史淘汰后不再复用旧坐标。复制匹配文本会返回查找栏，关闭后恢复该终端的焦点。控制序列与普通字符按当前连接的 UTF-8、GBK 或 GB18030 编码分开处理。

## 6. SFTP 数据完整性

- **每个窗格独立调度**。`files/queue.rs` 在任务入队时分配窗口内唯一的 `JobId`。上传批次先整体检查路径和余量，再按顺序入队。每个连接同时运行一个单文件任务，最多等待 64 个，最多另存 128 条历史。跨连接传输通过[进程级 FIFO](../crates/nexterm-session/src/scheduler.rs)申请名额，默认 3，范围 1–16。某一窗格等待同名决策或核对时，只有它自己的后续任务暂停。
- **全局队列只汇总和分派**。`workspace/queue.rs` 以 `(TabId, generation, JobId)` 路由点击。执行前核对原始标签、代次和任务。只有发给会话后才取得 `FileTicket`，避免用跨连接重复的协议请求号定位行。断线时把等待项改为已取消，重连不会重新提交。清除记录保留尚未解决的冲突和核对项。
- **文件面板独立维护远程目录**。SFTP 子系统请求成功后，将 `channel.into_stream()` 交给 `SftpSession::new`。以远端 `canonicalize(".")` 作为起始目录，首版按常见 OpenSSH 的 POSIX 路径验收。默认手动导航。可为当前窗格启用 [Shell 事件](m8.md#目录联动)，按代次接收最新路径。远端路径单独建模，本地使用 `PathBuf`。下载前拒绝路径穿越、平台保留名和非法分隔符。目录传输使用[有界扫描与逐项结果](../crates/nexterm-session/src/manager/batch.rs)，跳过链接与特殊项。
- **目录和文件共用一个 SFTP 子系统**。目录循环用 `watch` 保留最新目的地，允许已发出的请求读完并关闭句柄，旧回复不会覆盖当前列表。文件循环用有界 `mpsc` 接收操作。两者仅在建立或重置子系统时持锁。请求失败后不会用过期的通道引用清除更新的连接。
- **流水传输**。普通路径使用 64 KiB 缓冲区，具体包长和在途请求受协议库限制。第一次写入后发送进度，后续间隔至少 100 ms，结束事件立即送达。取消和进入最终提交竞争同一个原子状态，进入提交后等待实际结果。`Transferred` 是唯一的成功信号。
- **目标同名时跳过或另存**。在目标目录内独占创建随机临时文件。远端使用 [CREATE 和 EXCLUDE](https://docs.rs/russh-sftp/latest/russh_sftp/protocol/struct.OpenFlags.html)，待写入、关闭和长度检查成功后，以不覆盖已有文件的操作提交。不能保证不覆盖时停止并提示，避免先删目标或调用会覆盖的 [posix_rename](https://docs.rs/russh-sftp/latest/russh_sftp/client/struct.SftpSession.html#method.posix_rename)。
- **失败或取消后只清理本次创建且能核对的临时文件**。下载使用 `same-file` 比较原始文件句柄与临时路径，上传将 `FSTAT` 与关闭后的 `LSTAT` 属性比对。断线时不扫描或批量删除 `.part`。查阅[中断和恢复](m3.md#中断和恢复)了解手工核对流程与协议限制。普通重试从零开始。
- **明确区分重试与续传**。[可续传模式](../crates/nexterm-session/src/transfer/resume.rs)以 256 KiB 为校验块，记录对端、原文件信息、临时路径、已确认偏移、完整与前缀摘要。重连后重新验证，无用户确认不续写。提交结果不明保留待核对状态。
- **远端文本编辑**。同目录临时文件回读校验，复核原件内容、权限和属主后，将原件移到备份，再对备份和目标进行核对，最后尝试发布临时文件。两次改名之间可能暴露短暂的路径空缺。详见[保存和冲突处理](m8.md#远端文本与冲突)。

## 7. 信任与开源发布

- 使用 [russh 主机密钥回调](https://docs.rs/russh/latest/russh/client/trait.Handler.html#method.check_server_key) 和应用专用的 [known_hosts](https://docs.rs/russh/latest/russh/keys/known_hosts/index.html)。首次连接显示主机、端口、算法与 SHA-256 指纹，提示通过可信渠道核对。明确确认后才保存并认证。已记录的密钥不匹配时中止，保留旧记录，允许单独核验后更新。详见 [RFC 4251 主机密钥](https://www.rfc-editor.org/rfc/rfc4251#section-4.1)。
- [会话文件](m1.md#会话文件)和 `known_hosts` 分开保存。`profiles.toml` 只允许版本号及规定的会话字段。写入进程持有独立的 `profiles.lock` 文件锁，同目录临时文件写完并同步后，再比较磁盘上的原文并替换。遇到版本不兼容、内容损坏或写入冲突，保持原文件并提示处理。
- 密码和私钥口令默认仅供本次使用。主动绑定后，[系统凭据库](../crates/nexterm-session/src/vault.rs)保存秘密，配置只保存主机、账号、认证类型、路径和引用等信息。主机验证通过后才能提交用户认证。导入的会话使用新标识，必须重新确认目标、认证资料和指纹。[迁移与本机回退](m11.md#配置与迁移)保留版本与原文校验。
- 应用锁在进程内生效。进入锁定后隐藏窗口内容、清除未提交输入、停止广播、抑制通知。已有传输与连接可继续。锁不会加密本机数据或保护其他进程。
- [命令面板](m9.md)按当前窗口的目标实例和连接代次发送预览过的文本。多行文本依赖目标的括号粘贴模式。批量命令新开 exec 通道并分别记录退出状态。终端回显不作为批量成功凭证。网络中断后远端命令可能仍在运行。
- [运维中心](m10.md)按连接发起显式监控和批量请求。Linux 进程操作复核启动身份并通过 pidfd 发送信号。独立隧道有自己的连接、状态、退避和停止令牌。暴露非回环监听和操作生产目标均需额外确认。
- 区分[运行诊断](../crates/nexterm-session/src/recovery.rs)、本机审计和用户主动启用的终端日志。诊断仅保留有限事件，审计按目标标识与动作记录结果。终端日志可能包含敏感回显，应按实际数据权限管理。进程标记在正常退出时清除，遗留标记触发安全启动，恢复只重建离线布局。
- 项目采用 [MIT](../LICENSE)。[第三方声明](../packaging/notices.py)按平台、锁文件和实际依赖生成。更新仅查询指定仓库的正式发布，校验元数据、平台清单、校验文件和安装包字节。用户确认后才备份当前会话配置并交给系统打开。签名状况与限制见[安装指南](m11.md#选择安装包)。
