# 安全问题反馈

**请勿公开可用于复现漏洞的细节、私钥、口令、令牌、生产主机信息或完整终端记录。**

## 私下联系

1. 打开 [Nexterm 的 Security 页面](https://github.com/Horbin-Magician/nexterm/security)。如果有「Report a vulnerability」，请使用 [GitHub 私密报告](https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/report-privately)。
2. 若该入口不可用，可[创建仅询问联系渠道的 Issue](https://github.com/Horbin-Magician/nexterm/issues/new?title=Private%20security%20contact%20request)。只写「我想私下报告一项安全问题，请告知合适的联系渠道」，等维护者回复后再通过私密渠道沟通。
3. 在私密渠道说明应用版本或提交、操作系统与架构、安装来源、涉及的功能、影响范围、期望和实际结果。只提供使用临时账号和无敏感信息的测试文件复现所需的最少资料。

请优先指出是否涉及跨主机输入、主机身份校验、凭据暴露、非预期执行、文件覆盖或未确认的提交。普通显示和使用问题可以提交[公开 Issue](https://github.com/Horbin-Magician/nexterm/issues)，同样需要脱敏。

## 版本及数据边界

- 目前以最新发布的 0.1.x 试用版为复核目标。不承诺旧分支的修复期限或长期支持。请在隔离环境验证。
- 从[官方发布页](https://github.com/Horbin-Magician/nexterm/releases)获取文件并核对 `SHA256SUMS`。0.1.0 的 Windows 构建未签名，macOS 构建仅有临时签名，未经 Apple 公证。文件摘要本身无法证明发布者身份。
- SSH 首次连接及密钥变更时，请与管理员通过独立渠道核对指纹。命令、监控、进程操作、隧道、目录联动与广播仅用于有权管理的环境。
- 系统凭据、个人密钥、`profiles.toml`、`known_hosts`、明文的本机回退副本、终端日志、命令片段及审计信息均不应公开。即使是加密的 `.nxb` 也请勿作为公开附件上传。
- 「恢复与诊断」可以在导出前预览报告。请另行检查截图、系统崩溃报告和网络日志，避免透露路径、身份或服务信息。详情见[安装与恢复](docs/installation.md)。

## Reporting in English

Use **Report a vulnerability** on the [Security page](https://github.com/Horbin-Magician/nexterm/security) when available. Otherwise open a [contact-only issue](https://github.com/Horbin-Magician/nexterm/issues/new?title=Private%20security%20contact%20request) asking for a private channel. Keep vulnerability details, credentials and logs out of public issues. Share the affected version, operating system, impact and a minimal sanitized example privately.
