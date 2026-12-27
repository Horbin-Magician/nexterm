Nexterm 0.1.0
=============

本次发布供试用。请先用不含敏感数据的账号验证常用操作。
从 https://github.com/Horbin-Magician/nexterm/releases 下载。
根据同一发布页的 SHA256SUMS 核对所选包的 SHA-256 值。
Windows 文件未使用 Authenticode 签名。macOS 应用使用临时签名，
未经 Apple 公证。若组织策略或系统阻止启动，请从可核对的源码构建。

Windows x64
  将 ZIP 解压到可写目录，运行 nexterm.exe。
  也可使用 MSI 安装到当前账户。退出程序后从系统的已安装应用中卸载。
  便携版可直接删除解压的程序目录。

macOS arm64
  解压 ZIP 或打开 DMG，把 Nexterm.app 拖到 Applications 后启动。
  卸载时先退出程序，再把 Nexterm.app 移入废纸篓。

开始使用
  输入主机、端口和账号，选择认证方式。首次连接前向管理员独立核对指纹。
  保存会话和立即连接是两个操作。不要把密码或私钥内容写入备注。
  传输中遇到“提交结果待核对”时，请先核对两端文件，避免重复覆盖。
  升级前退出所有窗口并备份配置。保留旧应用包以便回退。
  卸载应用不会主动删除密码库记录、SSH 密钥或用户配置。

使用指南、平台测试记录、已知限制和问题反馈
  https://github.com/Horbin-Magician/nexterm/tree/v0.1.0
  https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/SECURITY.md

License: MIT. See LICENSE and THIRD-PARTY-NOTICES.txt for details.
