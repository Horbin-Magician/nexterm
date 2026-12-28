# 参与 Nexterm 开发

[架构](docs/architecture.md) · [需求](docs/requirements.md) · [路线图](docs/roadmap.md) · [测试结果](docs/verification.md) · [安全问题](SECURITY.md)

## 本机准备

项目使用 Rust 2024 edition 和 Cargo 解析器 3。使用 stable 工具链、`rustfmt`、`clippy` 与提交的 `Cargo.lock`。各平台原生编译。0.1.0 验证使用 Rust 1.101.0 和 Python 3.14。

- Windows x64 使用 [Visual Studio C++ 桌面开发与 Windows SDK](https://gpui.rs/docs/platforms/windows/)。推荐 Developer PowerShell，检查 `Get-Command cargo, cl, fxc`。本机 SDK 的 `bin\<版本>\x64` 需在 PATH。`.cargo/config.toml` 为 AWS-LC 启用预编译汇编对象选项。
- Apple 芯片 Mac 使用 [Xcode 与 Metal 工具](https://gpui.rs/docs/platforms/macos/)。用 `xcrun --sdk macosx metal --version` 和 `xcrun --sdk macosx --find metallib` 检查。新版 Xcode 缺少 Metal 编译器时可运行 `xcodebuild -downloadComponent MetalToolchain`。
- Rust 构建不依赖 Python。运行测试脚本时，可在仓库根目录用 `python -m venv .local/venv` 建立独立环境。Windows 激活 `.\.local\venv\Scripts\Activate.ps1`，macOS 运行 `source .local/venv/bin/activate`。macOS 未激活前可用 `python3`。

```sh
rustup component add rustfmt clippy
cargo fetch --locked
cargo run --locked
```

普通开发程序使用当前系统用户的 Nexterm 配置。避免用真实会话测试导入、回退、删除或写入冲突。下面的测试脚本使用独立临时目录和测试服务。

## 常用检查

```sh
python -m pip install --only-binary=:all: -r tests/requirements.txt
python tests/i18n.py
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
python tests/m0.py
cargo build --workspace --release --locked
```

- `tests/m0.py` 启动受控的 AsyncSSH 和文件服务，按测试分别创建主机和用户密钥。它单独运行依赖该服务的 `loopback` 测试。默认 Rust 测试输出中的忽略项应按用途分开执行。可将环境变量 `RUST_TEST_THREADS` 设为 `4` 限制并行量。
- 需要图形桌面时运行 `python tests/desktop.py`，或用 `python tests/desktop.py --only m5 m6 m8-manage` 选择一组。`NEXTERM_SMOKE_COMPACT=1` 可复测 1024 × 653 窗口。界面基线另见[设计回归](docs/design/validation.md)。使用受控桌面，避免测试期间操作测试窗口。
- `python tests/desktop.py --large` 加入 1 和 10 GiB 往返。普通数据约需 31 GiB 临时空间。macOS 托管机加 `--paced`，使两种文件大小的 SFTP 测试服务均限速 64 MiB/s，给 100 次独立回显留出时间。默认不限速。可选 `--sparse` 降到约 12 GiB，仍会实际传输和校验全部字节。磁盘不足时检查 `results.tsv` 中的跳过记录。
- Windows 外部输入回归先用 `cargo build --locked --features ui-smoke --bin nexterm`，再运行 `python tests/native_window.py`。脚本仅向自己的测试窗口投递按键和点击，临时目录作为会话配置与下载起点。设置 `NEXTERM_SMOKE_COMPACT=1` 可以在 1024 × 653 的客户区复测。实际发行 ZIP 的 `--packaged` 路径限单独的 GitHub 托管作业，使用一次性账户。macOS 先[检查事件权限](https://developer.apple.com/documentation/coregraphics/cgpreflightposteventaccess%28%29)再向[本次程序](https://developer.apple.com/documentation/coregraphics/cgevent/posttopid%28_%3A%29)投递。Mac 通过方向键选择目录、⌘↵ 预览、再次 ⌘↵ 确认，Windows 通过点击选择和确认。服务端分别记录打开目录和发起扫描，确认前检查目标尚未创建。权限缺失时只确认 CLI 启动没有自动登录、程序退出并保留配置，额外操作明确记录为跳过。
- 向分支推送时，在最后一条提交信息里加 `[native-dialogs]` 可为两个平台各启用三次 ZIP 检查。链接、文件对话框、私钥选择分别使用干净的托管桌面，避免窗口焦点和剪贴板相互影响。两端用 `--clipboard` 检查独立进程设置的中文文本、粘贴后手动回车、回显和复制，不读原剪贴板内容，测试结束清空。`--dialogs` 检查取消保存、按建议名称保存、取消上传和多选上传，核对空文件、空格和中文名称、二进制内容及目标清单。Windows 另测指定新路径。Mac 在本次应用的辅助功能权限可用时，使用工作区工具栏和系统文件对话框，只有系统报告的已选文件集合与专门创建的三个文件完全相同才确认。缺少权限时记录跳过，不请求系统授权。独立的 `native_identity.py` 用例要求事件与文件面板权限可用。它取消一次私钥选择，再选择本轮生成的临时密钥，保存后移除初始路径对应的测试文件，重开程序并确认只登录一次。该作业没有文件上传步骤，测试密钥只用于自己的回环服务。
- 在 Windows 加 `--links` 会在同一个隔离服务上另开两个测试窗口，检查有效 SSH 地址的未保存状态和含命令参数地址的拒绝。分支推送时可在提交信息加入 `[native-dialogs]`，用一次性托管账户在两个已校验 ZIP 上执行跨进程剪贴板与 SSH 链接测试。Windows 另测原生另存为、多选和取消。Mac 用 `open -a` 明确指定本次解压的应用，检查新窗口和预填主机，不改变默认程序。`--clipboard` 和 `--dialogs` 只允许在托管桌面使用。
- 性能、稳定性、Windows Credential Manager 与 macOS Keychain、受限 QEMU Linux 来宾复测见[平台验证](docs/verification.md)。凭据库用例仅在可用的隔离账户中执行。`--fetch` 需要联网下载固定摘要的来宾资源。可在手动工作流打开 `macos_guest`，或在分支提交信息加入 `[desktop-guest]`，使用一次性 Apple Silicon 托管机和 [Homebrew 的 QEMU](https://formulae.brew.sh/formula/qemu) 复测。每项检查新建无磁盘、没有共享目录的 Linux 来宾。只将主机回环地址的一个临时端口转到来宾的 SSH 端口。上传报告只含构建信息、延迟和示例文件摘要。
- 窗口脚本会重新构建启用 `ui-smoke` 的可执行文件。`--prebuilt` 只接受同版本的 Release 测试程序。`tests/quality.py` 还需要以相同参数构建 `--example key_echo`。发布前重新执行普通的 `cargo build --workspace --release --locked`。

## 提交改动

围绕一个用户场景说明问题、重现步骤、行为变化及平台差异。涉及界面时附脱敏前后截图与键盘操作，涉及连接、凭据或文件提交时补充取消、失败、断线和异步结果过期的回归测试。新增本地文案补充中英文目录。保留远端文本原样。不要提交个人配置、密钥、未脱敏日志、大文件或构建输出。

每个变更可通过普通分支或 Pull Request 验证。请在描述中列出已运行的命令、结果和未运行项。新增依赖需要说明用途并复核源代码与许可证。项目按 [MIT](LICENSE) 分发，第三方组件保留各自许可。

## 生成发布产物

在干净检出中进行。Windows 另需 WiX Toolset 3.14，可通过 `WIX_BIN` 指向含 `candle.exe` 和 `light.exe` 的目录。Mac 需 `ditto`、`codesign`、`hdiutil`。示例使用与[工作流](.github/workflows/ci.yml)相同版本的检查工具。

```sh
cargo install cargo-about --locked --version 0.9.3 --features cli
cargo install cargo-audit --locked --version 0.23.0
cargo fetch --locked
cargo audit
python packaging/notices.py
cargo build --workspace --release --locked
python packaging/build.py
```

各平台写入 `dist`，包含 ZIP、MSI 或 DMG 及清单。把同一次提交的两套产物放在一个干净的 `dist`，运行 `python packaging/verify.py` 校验版本、架构、锁文件摘要、实际文件及 ZIP 内容，生成 `SHA256SUMS`。本机默认只验证包内容与程序版本。真实安装、卸载和故障模拟仅在专用 GitHub 托管环境运行。

推送到 `main` 和发布标签时，两平台会对已校验的 ZIP 再执行一次独立的桌面作业。发布作业需要汇总校验与两端窗口测试都成功。分支构建与 Pull Request 不创建 Release。维护者可在 Actions 手动启用 `desktop_metrics` 运行桌面与性能检查，或在分支推送的最后一条提交信息加入 `[desktop-metrics]`。托管桌面用同一个程序先在后台测启动、空闲、回显和滚动，再请求窗口进入前台复测回显和滚动。`build.txt` 说明请求的模式和 Rust 版本来源。`builder` 标记构建机的版本，`runner` 仅表示本地测试机当前安装的版本。`echo.txt` 和 `scroll.txt` 的 `active_start`、`active_end` 记录测量开始和结束时的实际激活状态。滚动报告列出成功投递的滚轮事件生成间隔和等待投递的耗时。两组样本分别保留。合成滚轮输入的目标间隔为 8 ms。Mac 测试程序只在生成模拟输入时使用 [kqueue 单次定时器](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/man/man2/kqueue.2)（`NOTE_NSECONDS`、`NOTE_CRITICAL`），减少系统合并计时造成的长间隔。测试线程沿用默认调度优先级。同时加 `[desktop-soak]` 会运行两组各 72 轮、间隔 20 秒的加速回收测试。第二组用 `--warm-history` 预先填入滚动历史以比较缓存占用。两者均不满足 72 小时验收条件。

需要观察真实的按小时间隔时，可单独勾选 `macos_hourly` 或在分支提交信息中加入 `[mac-hourly]`。该作业在同一台 Mac、同一进程中维持 5 个连接，预热后运行 5 小时。[GitHub 托管作业的时限为 6 小时](https://docs.github.com/en/actions/reference/limits)。这组数据只用于诊断。正式 Q09 请在可保持唤醒的独立机器上使用 `python tests/soak.py` 连续运行 72 小时。

仅推送形如 `vX.Y.Z` 且匹配项目版本的发布标签才进入发布流程。发布说明位于 `docs/releases/vX.Y.Z.md`。

[发布脚本](packaging/publish.py)先检查远端标签与构建提交，再创建 [GitHub 草稿](https://cli.github.com/manual/gh_release_create)。公开前比对每个[附件](https://docs.github.com/en/rest/releases/assets)的状态、名称、大小和 SHA-256，重新下载校验，并复核提交和附件列表。可用 `python tests/release_publish.py` 在本地离线检查下载链接、包内使用指南的版本、发布和恢复行为。

网络中断时，在**原运行**中重试失败的发布作业。脚本只接续带有该运行编号和相同说明的草稿，核验已有文件后补传缺项。遇到同名不同内容、上传状态异常或名称不符时停止，先核对草稿和产物，不自动删除或替换。已经公开且核验一致的版本只复查，不会重复发布。

发布后，Windows 和 macOS 的只读作业会用客户端的更新代码查询公开的最新版本，核对版本与发布前记录的 `SHA256SUMS` 文件摘要。两端各自下载对应的安装包到临时目录，校验后再次读取，退出时清理，不启动安装。发布已经成功而 `published-update` 失败时，先检查公开页面和网络状态，再单独重跑失败的作业。也可指定 `NEXTERM_TEST_SUMS_SHA256` 为已核对的 `SHA256SUMS` 文件本身的 SHA-256，手动运行 `cargo test -p nexterm-session --lib --locked updates::tests::official_latest -- --ignored --exact --nocapture`。
