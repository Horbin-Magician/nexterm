# Nexterm 架构设计

[返回项目概览](../README.md) · [M0 验证](m0.md) · [M1 验证](m1.md) · [M2 验证](m2.md) · [M3 验证](m3.md) · [M4 验证](m4.md) · [实施与验收计划](roadmap.md)

## 1. 一次登录，两条通道

窗口可以同时打开多个标签，同一主机配置可重复打开。每个标签独立持有一个 `Session`。认证通过后，先在通道 A 上申请远程伪终端（PTY）并启动 Shell。文件面板默认展开，首次列目录时在同一连接的通道 B 上请求 SFTP 子系统。传输文件无需向终端注入命令。窗口的传输队列直接汇总各标签状态，无需额外登录。

```text
一个远程标签
└── Session（一个已认证的 SSH 连接）
    ├── 通道 A · 交互终端
    │   ├── 键盘 / 输入法 → 输入编码 → 远端 PTY → Shell
    │   └── Shell 输出 → VT 解析与屏幕网格 → 可见行快照 → GPUI 绘制
    └── 通道 B · SFTP（按需打开）
        ├── 目录操作 → SFTP 请求 → 目录列表 → 文件面板
        └── 本地文件 ⇄ 分块读写 ⇄ 远程文件（进度显示在面板底部）
```

SSH 允许多条会话通道共用一条连接，每条通道只启动一种服务。实现时通过 [russh 的 Handle](https://docs.rs/russh/latest/russh/client/struct.Handle.html) 分别创建两个 `channel_open_session`，并用 [Channel](https://docs.rs/russh/latest/russh/struct.Channel.html) 发起请求。按顺序等待 PTY、Shell 和子系统各自的成功回复，处理拒绝、超时和提前关闭。协议依据见 [RFC 4254 第 5、6 节](https://www.rfc-editor.org/rfc/rfc4254#section-5)。

**共用连接也会共用带宽和故障。** 服务端可能禁用 SFTP，或通过 [OpenSSH MaxSessions](https://man.openbsd.org/sshd_config#MaxSessions) 限制并发会话。第二条通道被拒时只在文件面板提示原因和重试入口，保留 Shell。底层连接断开时，两条通道一起失效。首版不隐式建立第二条连接。

## 2. Cargo 工作区

当前工作区使用三个 crate。终端模拟器可以离线测试，SSH 与文件传输可以脱离 GUI 联调。

```text
nexterm/
├── Cargo.toml                       # workspace，edition 2024，resolver 3
├── Cargo.lock                       # 应用提交锁文件
├── crates/
│   ├── nexterm-app/src/             # 唯一依赖 GPUI 的 crate
│   │   ├── main.rs                  # 初始化窗口、后台运行时和退出流程
│   │   ├── workspace.rs             # 窗口级导航、标签顺序与生命周期
│   │   ├── workspace/
│   │   │   ├── bar.rs              # 标签栏、快捷键和窄窗口翻页
│   │   │   ├── closing.rs          # 关闭确认和退出协调
│   │   │   └── queue.rs            # 聚合各标签的文件任务和操作
│   │   ├── tab.rs                   # 单个标签的目标、连接代次和事件分派
│   │   ├── tab/view.rs              # 标签内的终端、文件面板与状态栏
│   │   ├── profiles.rs              # 会话编辑、异步读写、列表导航
│   │   ├── profiles_view.rs         # 分组、搜索、表单、变更确认
│   │   ├── reconnect.rs             # 重连、重新输入凭据与快捷键
│   │   ├── field.rs                 # 表单输入、选区与口令遮掩
│   │   ├── host_key.rs              # 主机指纹核对
│   │   ├── ui.rs                    # 颜色、图标与基础控件
│   │   ├── smoke.rs                 # ui-smoke 特性启用的本机窗口测试
│   │   ├── smoke/profiles.rs        # 跨进程会话管理与重连验证
│   │   ├── smoke/terminal.rs        # GPUI 终端事件与真实 Linux 程序验证
│   │   ├── smoke/files.rs           # 导航、进度、冲突、重试和断线核对
│   │   ├── smoke/tabs.rs            # 多标签隔离、队列、关闭和并发回显
│   │   ├── terminal_view.rs         # 字格、字形、光标、选区及滚动条绘制
│   │   ├── terminal_view/
│   │   │   ├── ime.rs              # UTF-16 预编辑、提交与候选窗位置
│   │   │   ├── commands.rs         # 快捷键、粘贴确认、焦点、缩放
│   │   │   ├── menu.rs             # 本地右键菜单
│   │   │   └── pointer.rs          # 点击、跨屏拖动、滚轮和远端鼠标
│   │   ├── files.rs                 # 文件选择、请求路由、重连与结果核对
│   │   └── files/
│   │       ├── navigation.rs       # 已确认的路径历史、面包屑
│   │       ├── editor.rs           # 地址和另存文件名输入、焦点
│   │       ├── transfer.rs         # 进度、速率、重试和冲突状态
│   │       ├── queue.rs            # 单标签排队、提交、取消与历史
│   │       ├── view.rs             # 目录工具栏、虚拟列表
│   │       └── view/card.rs        # 传输卡片和操作
│   ├── nexterm-session/src/         # 连接与任务的生命周期
│   │   ├── lib.rs                   # Session、Updates、命令与事件
│   │   ├── profile.rs               # 会话结构、版本校验、原子写入
│   │   ├── profile/list_state.rs    # 会话搜索和分组折叠偏好
│   │   ├── ssh.rs                   # 登录、通道、超时和关闭
│   │   ├── trust.rs                 # 主机密钥校验与记录
│   │   ├── request.rs               # 操作、请求编号、取消权和失败类型
│   │   ├── sftp.rs                  # 共享 SFTP 子系统、目录与传输循环
│   │   ├── transfer.rs              # 分块读写、取消、远端临时文件和提交
│   │   ├── transfer/target.rs       # 目标探测、自动编号和重名判断
│   │   └── transfer/local.rs        # 下载临时文件身份校验和本地提交
│   └── nexterm-terminal/src/        # 纯终端逻辑
│       ├── lib.rs                   # VT 解析、网格、回滚、模式、协议应答
│       ├── input.rs                 # 模式、按键、鼠标和粘贴编码
│       ├── viewport.rs              # 历史、选区和断开后的只读操作
│       └── frame.rs                 # 可见行、样式区间、光标
├── tests/m0.py                      # 临时 SSH 服务与桌面测试入口
├── tests/m1.py                      # 验证多次独立启动的配置与连接行为
├── tests/m2.py                      # 两种终端测试与交互演示
├── tests/m3.py                      # 文件面板测试、OpenSSH 和 1 GiB 往返
├── tests/m4.py                      # 双主机、多标签、重开、队列和回显测试
├── tests/linux_guest.py             # 按需启动本机一次性 Linux 测试机
├── tests/linux-assets.sha256        # Linux 测试资源校验值
├── docs/
└── .github/workflows/ci.yml         # Windows 与 macOS 构建和测试
```

依赖方向为 `app → session → terminal`。`session` 向界面导出只读帧和状态，网络库的句柄只在内部使用。集成测试放在相应的 `crates/<包名>/tests/` 下。工作区根目录只放共享样本。以后接入本地 Shell 时，复用终端字节流和尺寸接口，文件服务仍是远程连接独有的能力。

## 3. 依赖基线

| 用途 | 主要依赖 | 选择理由 |
| --- | --- | --- |
| 桌面界面 | [gpui](https://docs.rs/gpui/latest/gpui/) + [gpui_platform](https://gpui.rs/docs/installation/) | 同一套窗口和输入模型，终端用自定义绘制。两者按[版本说明](https://gpui.rs/docs/reference/versioning/)配套升级 |
| 终端模拟 | [alacritty_terminal](https://docs.rs/alacritty_terminal/latest/alacritty_terminal/term/struct.Term.html) | 复用 VT 解析、屏幕网格、历史、模式和脏区。应用负责输入编码和渲染 |
| 网络与传输 | [Tokio](https://docs.rs/tokio/latest/tokio/) + [russh](https://docs.rs/russh/latest/russh/client/index.html) + [russh-sftp](https://docs.rs/russh-sftp/latest/russh_sftp/client/struct.SftpSession.html) | 后台异步 I/O，可在已认证的连接上打开 SFTP 流，直接获取文件操作结果和进度 |
| 配置 | directories、serde、toml、uuid、tempfile、zeroize | 定位用户目录，用 UUID 区分重名会话，校验文件并原子替换。口令只传入本次连接 |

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

Windows x64 已用 Rust 1.101.0 MSVC 构建并完成窗口联调。`raw-string` 保留 SFTP 路径原始字节，遇到非 UTF-8 名称时跳过并显示数量，避免有损转换后选错文件。

## 4. 会话与线程边界

**一个窗口管理标签，每个标签管理自己的连接。** 任何异步回调都必须能定位最初的对象。名称、当前选择和列表下标都会变化。

- `Workspace` 持有 `Profiles`、有序的 `Entity<Tab>` 集合和选中标签的 `TabId`。标签编号在窗口内不复用。`Pane` 控制会话列表、终端和传输队列三个页面。顶层先处理切换快捷键，普通输入交给前台标签的焦点控件。
- `ProfileBook` 保存已提交的主机配置，`Editor` 保留独立的草稿。`ListState` 单独保存最后一次搜索词和折叠分组。使用文件锁、旧值检查和同目录原子替换，其他窗口已经修改时跳过写入。
- `Tab` 持有连接目标快照 `Target`、一次登录的 `Attempt`、指纹确认、终端 `Surface`、文件面板 `Explorer` 及焦点。`Page` 指示终端或重连表单，`Phase` 区分连接中、已连接、终端已退出及已断开。密码和私钥口令只供当前登录使用。编辑或删除已保存的主机不会改写现有标签的连接目标。
- `Tab::set_foreground` 在离开时停止生成可见帧，清空输入法预编辑、未确认粘贴和重连口令。后台 PTY 继续解析输出、回复查询并进行文件传输。返回时显示最新快照并恢复文件编辑或终端焦点。标签栏只观察连接状态、待处理标记、队列长度和进度等变化。
- 每次连接使用新的 `generation` 和消息通道。网络事件、选择器和异步确认都要核对所属标签与代次。在线重连等旧连接的 `Closed` 到达后才开始新连接，收到 `Ready` 后才重置旧屏幕和目录。重连失败仍可回看旧终端。
- 移除标签前先等待传输清理或最终提交。若在确认关闭后发现清理结果或提交结果不确定，保留标签与核对路径。后台标签用标记提示，前台会话继续接收输入。窗口整体退出时等待所有标签关闭。

| 对象 | 状态与动作 |
| --- | --- |
| 连接 | `Connecting → VerifyingHost → Authenticating → Ready`。可取消或超时。断开后允许手动重连，不重放按键和命令 |
| 终端 | `Opening → Running → Exited`。Shell 正常退出保留末屏。若仍在传文件，保持文件通道直到完成或用户明确关闭 |
| 文件面板 | `Idle → Opening → Ready / Unavailable`。收起面板不取消任务。切换目录时用请求序号忽略过期结果 |
| 传输 | `Queued → Running → Finalizing → Done`。失败或取消要保留结果和清理状态。提交结果不明时标记为待核对 |

- **界面线程**处理焦点、输入、绘制和弹窗。通过 `Session` 发出输入、改尺寸、列目录、上传、下载、取消、关闭等命令。主机指纹核对使用一次性回复，关闭窗口就取消等待。
- **后台 Tokio 运行时**由应用持有一份。每个会话有一个管理任务，分别驱动终端读写、文件操作和取消。慢磁盘、密钥解密和目录扫描不会在 GPUI 回调里执行。
- **消息队列**按语义区分。用有界 `mpsc` 传送命令，`watch` 发布最新可见帧和尺寸，`oneshot` 返回主机指纹确认结果。原始字节按序解析，UI 输入队列满时提示用户。单次粘贴上限 1 MiB。只合并中间帧、尺寸和进度，保留任务完成、错误和信任确认。关闭有独立取消信号。
- **退出顺序**先确认活动传输，停止接受新任务，取消或等候文件写入，关闭通道与 SSH，超时后释放后台任务。切换标签只改变可见性，不中断 I/O。

## 5. 终端显示与输入

1. 每个会话独占解析器和 `Term`。将收到的原始字节按序交给增量解析器，保留跨包 UTF-8 和转义序列。把 [PtyWrite 等终端事件](https://docs.rs/alacritty_terminal/latest/alacritty_terminal/event/enum.Event.html) 的必要协议应答写回原通道，默认禁止远端通过 OSC 52 读写本地剪贴板。
2. 后台用 `watch` 合并可见帧，常规更新的最短间隔为 8 ms，通道退出前可以立即发布末帧。GPUI 的 `canvas` 裁剪到终端边界，同样式连续 ASCII 合并绘制。中文宽字符和组合字符按独立字格定位，避免字体回退造成后续列错位。保留完整可见区快照，[本机回显延迟](m2.md#回显延迟)已达到当前目标。
3. 窗口、字体、缩放或文件面板宽度变化时，以可用区域和实测字格计算行列，至少 2 列、1 行。同步更新本地网格和远端 `window_change`。用远端 `stty size` 检查最后的尺寸。
4. [EntityInputHandler](https://docs.rs/gpui/latest/gpui/trait.EntityInputHandler.html) 只向输入法暴露预编辑文本。`Composition` 在 UTF-16 和 Rust 字节边界之间转换，保持局部替换、选区和插入点一致。预编辑在本地绘制，最终提交一次。隐藏光标时仍保留插入点供候选窗定位。取消、失焦、切页和断开会清除预编辑。
5. 终端持有最多 5,000 行历史。`ViewAction` 的坐标相对可见区，应用时转换成带历史偏移的网格锚点。`Input::Copy` 在同一队列中排在最后一次拖动之后，以 `oneshot` 取回文本。复制保留实际换行和组合字符，合并软折行并跳过隐藏内容。PTY 结束后 `Event::Scrollback` 把网格所有权交给窗口，离线回看与复制不依赖后台任务。
6. 按键和鼠标在 SSH 工作线程按最新 VT 模式编码。应用请求鼠标时支持普通、UTF-8 与 SGR 编码，按住 `Shift` 则在本地选字。备用屏未开启鼠标且允许滚轮翻页时，滚轮转成适配当前光标模式的上下键。焦点报告按需发送。相关协议见 [xterm 控制序列](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)。
7. 粘贴统一换行并过滤控制字符，保留制表符和换行。多行文本须确认。确认时核对会话代次、主屏或备用屏及括号粘贴模式，工作线程在写入前再检查当前模式。模式不一致时丢弃请求并提示用户。

## 6. SFTP 数据完整性

- **每个标签独立调度**。`files/queue.rs` 在任务入队时分配窗口内唯一的 `JobId`。上传批次先整体检查路径和余量，再按顺序入队。每个标签同时运行一个任务，最多等待 64 个，最多另存 128 条历史。不同标签并行，某一标签等待同名决策或核对时，只有它自己的后续任务暂停。
- **全局队列只汇总和分派**。`workspace/queue.rs` 以 `(TabId, generation, JobId)` 路由点击。执行前核对原始标签、代次和任务。只有发给会话后才取得 `FileTicket`，避免用跨连接重复的协议请求号定位行。断线时把等待项改为已取消，重连不会重新提交。清除记录保留尚未解决的冲突和核对项。
- **文件面板独立维护远程目录**。SFTP 子系统请求成功后，将 `channel.into_stream()` 交给 `SftpSession::new`。以远端 `canonicalize(".")` 作为起始目录，首版按常见 OpenSSH 的 POSIX 路径验收。终端里执行 `cd` 不会自动改变文件面板。远端路径单独建模，本地使用 `PathBuf`。下载前拒绝路径穿越、平台保留名和非法分隔符。首版只传普通文件，不递归跟随符号链接。
- **目录和文件共用一个 SFTP 子系统**。目录循环用 `watch` 保留最新目的地，允许已发出的请求读完并关闭句柄，旧回复不会覆盖当前列表。文件循环用有界 `mpsc` 接收操作。两者仅在建立或重置子系统时持锁。请求失败后不会用过期的通道引用清除更新的连接。
- **每个会话同时传一个文件**。应用使用 64 KiB 缓冲区，具体包长和在途请求受协议库限制。第一次写入后发送进度，后续间隔至少 100 ms，结束事件立即送达。取消和进入最终提交竞争同一个原子状态，进入提交后等待实际结果。`Transferred` 是唯一的成功信号。
- **目标同名时跳过或另存**。在目标目录内独占创建随机临时文件。远端使用 [CREATE 和 EXCLUDE](https://docs.rs/russh-sftp/latest/russh_sftp/protocol/struct.OpenFlags.html)，待写入、关闭和长度检查成功后，以不覆盖已有文件的操作提交。不能保证不覆盖时停止并提示，避免先删目标或调用会覆盖的 [posix_rename](https://docs.rs/russh-sftp/latest/russh_sftp/client/struct.SftpSession.html#method.posix_rename)。
- **失败或取消后只清理本次创建且能核对的临时文件**。下载使用 `same-file` 比较原始文件句柄与临时路径，上传将 `FSTAT` 与关闭后的 `LSTAT` 属性比对。断线时不扫描或批量删除 `.part`。查阅[中断和恢复](m3.md#中断和恢复)了解手工核对流程与协议限制。重试从零开始。

## 7. 信任与开源发布

- 使用 [russh 主机密钥回调](https://docs.rs/russh/latest/russh/client/trait.Handler.html#method.check_server_key) 和应用专用的 [known_hosts](https://docs.rs/russh/latest/russh/keys/known_hosts/index.html)。首次连接显示主机、端口、算法与 SHA-256 指纹，提示通过可信渠道核对。明确确认后才保存并认证。已记录的密钥不匹配时中止，保留旧记录，允许单独核验后更新。详见 [RFC 4251 主机密钥](https://www.rfc-editor.org/rfc/rfc4251#section-4.1)。
- [会话文件](m1.md#会话文件)和 `known_hosts` 分开保存。`profiles.toml` 只允许版本号及规定的会话字段。写入进程持有独立的 `profiles.lock` 文件锁，同目录临时文件写完并同步后，再比较磁盘上的原文并替换。遇到版本不兼容、内容损坏或写入冲突，保持原文件并提示处理。
- 密码和私钥口令仅用于当次登录。私钥文件可读性在保存和登录时检查，解析和解密在连接前由后台线程完成。主机公钥核验通过后才进行用户认证。日志禁止记录按键、终端内容、口令、私钥和文件内容。
- 建议先评估 [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)。若更希望分发的衍生版本继续开源，可评估 [GPL-3.0-or-later](https://spdx.org/licenses/GPL-3.0-or-later.html)。项目许可证尚未确定。发布前核查锁文件、打包资源、字体与第三方声明，首版优先系统字体。
