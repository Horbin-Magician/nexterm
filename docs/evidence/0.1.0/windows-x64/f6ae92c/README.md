# Windows x64 · 双窗口锁屏与窄窗口大文件复测

[构建环境](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/f6ae92c/compact/build.txt) · [九项结果](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/f6ae92c/compact/results.tsv) · [原始问题](../../macos-arm64/c8a54fb/README.md)

2026-12-27 19:27:59 UTC。Windows 11 Pro 10.0.26300，AMD Ryzen 7 8845HS，16 逻辑处理器，27.8 GiB 内存，3840 × 2160 / 60 Hz / 200%，Release 加 `ui-smoke`，两个回环服务。构建时 HEAD 为 be734ba，包含 f6ae92c 中尚未提交的窗口探针改动。用 `NEXTERM_SMOKE_COMPACT=1` 限定初始窗口为 1024 × 653 逻辑像素，再运行以下命令。

```sh
python tests/desktop.py --only m7-lock m1 m4 q06-search q06-tabs m6 m11-language --large --sparse
```

- 两窗口锁定时，在测试中强制让第二窗口最后绘制。两套尺寸和解锁按钮分别核对，旧工具栏不可见。错误口令、空闲自动锁定、解锁后原 PTY 可用。另测方向键在连接与安全、侧栏的新增动作间移动，空格打开命令面板。
- Q08 在窄窗口通过可见的控制打开文件栏。使用稀疏夹具，实际上传和下载全部字节。[1 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/f6ae92c/compact/q08/1GiB/file-large.txt) 与 [10 GiB](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/f6ae92c/compact/q08/10GiB/file-large.txt) 三端哈希各自相同，后者上传、下载期间各 100 次回显，P95 为 24.4 / 38.9 ms。常驻集[峰值差](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/f6ae92c/compact/q08/summary.txt)为 +0.074 MiB，低于 100 MiB。此时主机亦在运行编译任务。
