# 参与 Nexterm 开发

[架构](docs/architecture.md) · [界面设计](docs/DESIGN.md) · [安全问题](SECURITY.md)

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

## Windows 常用检查

0.1.0 的客户端测试在 Windows x64 上执行。macOS arm64 的发行流程只编译、签名和打包，命令见[生成发布产物](#生成发布产物)。

```sh
python -m pip install --only-binary=:all: -r tests/requirements.txt
python tests/i18n.py
python tests/release_publish.py
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
python tests/m0.py
cargo build --workspace --release --locked
```

- `tests/m0.py` 启动受控的 AsyncSSH 和文件服务，按测试分别创建主机和用户密钥。它单独运行依赖该服务的 `loopback` 测试。默认 Rust 测试输出中的忽略项应按用途分开执行。可将环境变量 `RUST_TEST_THREADS` 设为 `4` 限制并行量。
- 需要图形桌面时运行 `python tests/desktop.py`，或用 `python tests/desktop.py --only m5 m6 m8-manage` 选择一组。`NEXTERM_SMOKE_COMPACT=1` 可复测 1024 × 653 窗口。使用受控桌面，避免测试期间操作测试窗口。
- `python tests/desktop.py --large` 加入 1 和 10 GiB 往返。普通数据约需 31 GiB 临时空间。可选 `--sparse` 降到约 12 GiB，仍会实际传输和校验全部字节。磁盘不足时检查 `results.tsv` 中的跳过记录。`--paced` 将测试服务限速到 64 MiB/s，默认不限速。
- Windows 外部输入回归先用 `cargo build --locked --features ui-smoke --bin nexterm`，再运行 `python tests/native_window.py`。脚本仅向自己的窗口投递按键和点击，临时目录作为会话配置与下载起点。设置 `NEXTERM_SMOKE_COMPACT=1` 可以复测 1024 × 653 的客户区。发行 ZIP 的 `--packaged` 路径限 GitHub 托管的一次性桌面。
- 分支推送时在最后一条提交信息里加 `[native-dialogs]`，除 MSI 检查外，四台独立的 Windows 托管桌面会分别从发行 ZIP 验证 SSH 链接、文件对话框、SSH 私钥选择和托盘恢复。前两组另用 `--clipboard` 检查跨进程粘贴中文、手动回车、单次回显和纯文本复制。测试不读取原剪贴板，结束时清空。
  - `--links` 检查有效 SSH 地址的未保存状态，并拒绝含命令参数的地址。
  - `--dialogs` 检查两种路径的另存、取消保存、取消上传和多选上传，核对空文件、空格和中文名称、二进制内容与目标清单。
  - `tests/native_identity.py` 取消一次私钥选择，再选择本轮生成的临时密钥。保存后移除初始路径对应的测试文件，重开程序并确认只登录一次。测试密钥只用于本轮的回环服务。
  - `--tray` 登录后通过命令面板隐藏主窗口，向本进程的托盘窗口发送左键回调，恢复后核对原连接和文件传输。没有通知区域时应能最小化和恢复，并明确标注跳过图标回调。测试不操作资源管理器或系统鼠标。仅此作业启用文件完成通知并检查 Nexterm 的发送者注册。通过 [Windows 通知历史](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotificationhistory.gethistory)核对两条通用消息。系统不保留完整记录时，注明实际数量或无法读取。
- Windows Credential Manager 用例仅在隔离账户中执行。
- Linux 演示需要 QEMU 的 `qemu-system-x86_64` 和用户模式网络。运行 `python tests/m2.py --linux --fetch --demo` 下载并校验来宾资源。缓存位于 `target/m2/linux/`，校验失败时请核对 [SHA-256 清单](tests/linux-assets.sha256)。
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
```

- Windows 运行 `python packaging/build.py`。本机检查包内容与程序版本。实际安装、卸载、升级与故障模拟仅在专用的 Windows 托管桌面运行。
- Apple 芯片 Mac 运行 `python packaging/build.py --macos-package-only`。生成临时签名的应用、ZIP 和 DMG，期间不启动客户端，也不挂载 DMG。

每个平台将安装包、ZIP 和 JSON 清单写入 `dist`。在 Windows 上将同一次提交的两套产物放入空的 `dist`，运行 `python packaging/verify.py` 核对版本、平台、锁文件摘要、文件大小和 ZIP 内容，生成 `SHA256SUMS`。该步骤只读取文件。

推送到 `main` 和发布标签时，在两个新 Windows 桌面上分别解压 ZIP 和安装 MSI，用系统输入登录临时 SSH 服务器，预览并确认目录上传与下载。`tests/native_installer.py` 还检查开始菜单快捷方式、SSH 处理程序的注册与卸载，以及原有配置和默认程序的保留情况。另在打包阶段使用模拟旧包检验 MSI 事务中断、恢复、升级与阻止降级。发布作业需要汇总校验与 Windows 的 ZIP 和 MSI 窗口测试都成功。分支构建与 Pull Request 不创建 Release。

### Windows 桌面与稳定性测量

- 在 Actions 手动启用 `desktop_metrics`，或在分支推送的最后一条提交信息中加入 `[desktop-metrics]`。托管桌面先在后台测启动、空闲、回显和滚动，再让同一程序进入前台复测回显和滚动。两组样本分别保留。合成滚轮输入间隔目标为 8 ms，报告记录投递前生成间隔和排队耗时。
- `build.txt` 说明请求的窗口模式和 Rust 版本来源。`builder` 标记构建机的版本，`runner` 仅表示本地测试机当前安装的版本。`echo.txt` 和 `scroll.txt` 的 `active_start`、`active_end` 记录测量开始和结束时的实际激活状态。
- 默认另跑 3 轮加速回收检查。提交信息同时加 `[desktop-metrics] [desktop-soak]` 会运行两组各 72 轮、间隔 20 秒的检查。第二组用 `--warm-history` 预先填入滚动历史以比较缓存占用。加速样本只用于诊断。
- 正式 Q09 需在保持唤醒的独立机器上使用 `python tests/soak.py` 连续运行 72 小时，再用 `python tests/soak_report.py --require-full <采样目录>` 复核。多次短样本不能合并计时。

### 发布与重试

仅推送形如 `vX.Y.Z` 且匹配项目版本的发布标签才进入发布流程。发布说明位于 `docs/releases/vX.Y.Z.md`。

[发布脚本](packaging/publish.py)先检查远端标签与构建提交，再创建 [GitHub 草稿](https://cli.github.com/manual/gh_release_create)。公开前比对每个[附件](https://docs.github.com/en/rest/releases/assets)的状态、名称、大小和 SHA-256，重新下载校验，并复核提交和附件列表。可用 `python tests/release_publish.py` 在本地离线检查下载链接、包内使用指南的版本、发布和恢复行为。

网络中断时，在**原运行**中重试失败的发布作业。脚本只接续带有该运行编号和相同说明的草稿，核验已有文件后补传缺项。遇到同名不同内容、上传状态异常或名称不符时停止，先核对草稿和产物，不自动删除或替换。已经公开且核验一致的版本只复查，不会重复发布。

发布后，Windows 的只读作业会用客户端的更新代码查询公开的最新版本，核对版本与发布前记录的 `SHA256SUMS` 文件摘要。该作业下载 Windows MSI 到临时目录，校验后再次读取，退出时清理，不启动安装。发布已经成功而 `published-update` 失败时，先检查公开页面和网络状态，再单独重跑失败的作业。也可指定 `NEXTERM_TEST_SUMS_SHA256` 为已核对的 `SHA256SUMS` 文件本身的 SHA-256，手动运行 `cargo test -p nexterm-session --lib --locked updates::tests::official_latest -- --ignored --exact --nocapture`。
