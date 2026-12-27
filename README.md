# Nexterm

用 Rust 和 GPUI 构建的 SSH 桌面客户端。每个标签独立登录，标签内的终端和 SFTP 共用一条 SSH 连接。支持会话分组和搜索、手动重连、中文输入、终端回看与文件传输。

**紧凑双栏**把终端放在左侧，右侧是可收起的远程文件面板。每个标签有固定编号，切换时后台连接和传输继续运行。打开[传输队列](docs/images/design/attention.png)，可以按主机与标签确认文件归属，回到原标签处理冲突，或单独取消、重试任务。

![五个标签同时在线，当前在 3 号标签输入，两台主机正在后台上传](docs/images/design/parallel.png)

## 运行

从仓库根目录执行。连接自己的服务器只需要 Rust 和平台构建工具。

```sh
cargo run --locked
```

- **Windows x64** 使用稳定版 Rust MSVC、Visual Studio 的 C++ 桌面开发工具和 Windows SDK。若 PowerShell 找不到 Cargo，先执行 `$env:Path = "$HOME\.cargo\bin;$env:Path"`。运行 `cargo build --release --locked` 后可直接双击 `target\release\nexterm.exe`。
- **macOS arm64** 使用稳定版 Rust、完整 Xcode 和 Metal 编译工具。已配置[双平台 CI](.github/workflows/ci.yml)，macOS 构建、开窗和输入法仍待真机验证。平台依赖见 [GPUI Windows](https://gpui.rs/docs/platforms/windows/) 和 [GPUI macOS](https://gpui.rs/docs/platforms/macos/)。
- **没有现成服务器**时可以运行[五标签演示](docs/m4.md#本地演示)、[文件传输演示](docs/m3.md#本地演示)或[会话演示](docs/m1.md#本地演示)。也可以用[本机 Linux 演示](docs/m2.md#本机演示)练习 Vim、less、top，需 QEMU 和已校验的测试资源。正常使用客户端无需安装演示依赖。

## 保存和连接

1. 在[会话列表](docs/images/design/profiles.png)点「新建」，填写主机、端口、用户名，选择密码或 OpenSSH 私钥。会话名称留空时自动取连接地址，分组可留空。「保存」只写配置。「连接」直接使用当前表单，适合一次性连接。有已打开的标签时，按钮显示为「在新标签中连接」。
2. 从左侧列表选择会话。密码或加密私钥需要当次输入密码或口令。首次连接时通过可信渠道核对[主机指纹](docs/images/design/trust-focused.png)，一致后再点「信任并连接」。密钥变更时会中止连接，保留旧记录。
3. 在[终端和文件面板](docs/images/design/parallel.png)中运行 `pwd`、`ls` 或 `stty size`。点击文件夹进入目录，点击文件下载，点「上传」选择一个或多个本地文件。终端里的 `cd` 与文件面板互相独立。新标签并排放不下 80 列时先[收起文件面板](docs/images/design/narrow-terminal.png)。点「文件」可随时展开，调整窗宽不会自动开合。
4. 点「＋」或「会话」，选择主机再连接，就能保留原会话并打开新标签。按顶部的编号辨认同名标签。点标签可切换，中键或「×」关闭。关闭最后一个标签会回到会话列表。
5. [传输队列](docs/m4.md#传输队列)可以筛选所有标签的任务。一个标签内依次执行，不同标签可以并行。点击主机名可返回文件面板。
6. 「断开」会保留标签，仍可[回看和复制](docs/images/design/history.png)。「重连」使用该标签打开时的主机和账号，重新检查指纹，旧命令与文件任务都不会自动重发。

| 操作 | Windows | macOS |
| --- | --- | --- |
| 会话页新建、搜索、保存 | `Ctrl+N`、`Ctrl+F`、`Ctrl+S` | `⌘N`、`⌘F`、`⌘S` |
| 选择搜索结果 | `↑` / `↓`，再按 `Enter` | 同左 |
| 连接、取消当前操作 | `Enter`、`Esc` | 同左 |
| 打开会话列表以新建标签 | `Ctrl+Shift+T` | `⌘T` |
| 下一个、上一个标签 | `Ctrl+Tab`、`Ctrl+Shift+Tab` | 同左 |
| 切到第 1 至 9 个标签（按位置） | `Ctrl+1` 至 `Ctrl+9` | `⌘1` 至 `⌘9` |
| 关闭当前终端标签 | `Ctrl+Shift+W` | `⌘W` |
| 打开、收起传输队列 | `Ctrl+Shift+J` | `⌘⇧J` |
| 重连当前标签 | `Ctrl+Shift+R` | `⌘⇧R` |
| 编辑 SFTP 路径，回车前往 | `Ctrl+Shift+L` | `⌘⇧L` |
| 终端复制、粘贴、全选 | `Ctrl+Shift+C`、`Ctrl+Shift+V`、`Ctrl+Shift+A` | `⌘C`、`⌘V`、`⌘A` |
| 确认多行粘贴、取消 | `Ctrl+Enter`、`Esc` | `⌘Enter`、`Esc` |
| 普通屏翻页、到最早或最新 | `Shift+PgUp/PgDn`、`Shift+Home/End` | 同左，或用触控板和底部「回到底部」 |
| 调整字号、还原 | `Ctrl` 加滚轮或 `+` / `-`，`Ctrl+0` | `⌘` 加滚轮或 `+` / `-`，`⌘0` |

拖动选字，双击选词，三击选逻辑行。右键打开[终端菜单](docs/images/design/menu.png)。Vim 等程序启用鼠标时，按住 `Shift` 再拖选或点右键可使用本地操作。终端内 `Ctrl+C`、`Ctrl+V`、`Ctrl+R` 等按键交给远端。多行粘贴[需要确认](docs/images/design/paste-preview.png)。可以先展开本地预览核对目标和内容。预览可能只显示开头，确认后会发送完整的待粘贴内容。服务器禁用 SFTP 时终端仍可使用。

### 只用键盘操作

终端聚焦时，`Tab`、方向键和功能键仍发往远端。要操作本地控件，按 `Menu` 打开终端菜单，再按 `↑`、`Enter` 选择「聚焦工作区工具栏」。macOS 也可从「窗口」菜单进入。使用 `Tab` / `Shift+Tab` 切换组，用方向键选择，`Space` 执行当前操作，`Esc` 逐层返回。

| 焦点位置 | 操作 |
| --- | --- |
| 会话 | 在搜索框按 `↑` / `↓` 选候选，`Enter` 载入。在表单里按 `Tab` 从输入框移到操作组。方向键切换认证方式。聚焦「浏览」「保存」或「连接」后按 `Space` 执行 |
| 文件列表 | `↑` / `↓` 移动，`Home` / `End` 跳到首尾，`←` 返回上级，`→` 看详情。`Enter` 进入目录或下载文件 |
| [传输队列](docs/images/design/queue-small.png) | `←` / `→` 切换筛选，`↑` / `↓` 选任务，`Enter` 前往所属标签。`Tab` 进入行操作，`←` / `→` 选择，`Space` 执行 |
| 指纹、删除、关闭或放弃核对 | 默认在安全返回项。先核对目标与后果，`Tab` 切换，`Space` 确认。单按 `Enter` 不批准。多行粘贴仍使用上表的专用组合键 |

## 远程文件

- 用后退、前进、上一级、主目录、刷新或面包屑切换目录。点击铅笔可直接输入 `/var/log`、`~/项目 资料` 或相对路径。`Esc` 取消编辑。
- 传输时可以继续使用终端、浏览文件夹或收起面板。点「取消」后等清理完成。点「重试」会用原来的源路径和目标路径从头传输。
- [遇到同名文件](docs/images/design/rename-small.png)可以跳过、另存为或保留两份。保留两份会自动找空闲编号，如 `报告 (1).csv`。原文件会保留。
- 如果最终提交时断线，重连后先[刷新核对](docs/m3.md#中断和恢复)。请检查目标内容和提示的临时路径。客户端不会自动重传或批量清理临时文件。断线后仍可查看和复制路径。
- **清除记录跨越所有标签和筛选条件**，包括已完成、普通失败、取消和跳过的记录。清除不会删除文件，也不会丢弃同名冲突和待核对项。

## 配置与隐私

Windows 使用 `%APPDATA%\Nexterm\config\`，macOS 使用 `~/Library/Application Support/Nexterm/`。`profiles.toml` 以明文保存主机信息和私钥路径，`known_hosts` 单独记录信任的主机公钥。正常退出时 `session-list.toml` 以明文记录最后一次搜索词和折叠的分组。客户端不保存密码、私钥口令、私钥内容、标签或传输队列。详见[配置格式和冲突处理](docs/m1.md#会话文件)。

## 代码与验证

| 模块 | 职责 |
| --- | --- |
| [nexterm-app](crates/nexterm-app/src) | GPUI 窗口、标签与焦点、登录和重连、终端绘制、文件面板及跨会话队列 |
| [nexterm-session](crates/nexterm-session/src) | 配置读写、Tokio 后台任务、SSH 主机验证、PTY 和 SFTP |
| [nexterm-terminal](crates/nexterm-terminal/src) | VT 解析、网格、历史和选区、按键、鼠标与粘贴编码 |

- [界面设计与截图](docs/design/README.md)汇总紧凑双栏的布局、键盘路径、组件约定及[回归实测](docs/design/regression.md)。
- [M4 多标签与队列](docs/m4.md)包含标签切换、输入隔离、队列策略、关闭保护与并行传输实测。
- [M3 文件传输](docs/m3.md)包含冲突决策、取消与重试、异常断线处理、文件校验和复测命令。
- [M2 操作与测试](docs/m2.md)包含输入法、选区、历史、全屏程序、真实 Linux 测试和回显延迟。
- [M1 使用和验证记录](docs/m1.md)涵盖配置、跨进程重启、重连和传输隔离。
- [M0 验证记录](docs/m0.md)保留首次跑通双通道时的文件校验与延迟数据。
- [架构设计](docs/architecture.md)说明线程、消息和文件写入边界。
- [实施计划](docs/roadmap.md)列出终端兼容性、多标签、队列和双平台验收。当前未包含 SSH Agent、交互式多因素认证、目录递归和断点续传。

项目采用 [MIT 许可证](LICENSE)。
