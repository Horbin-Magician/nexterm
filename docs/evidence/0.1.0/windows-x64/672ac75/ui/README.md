# 0.1.0 与 D6 的窗口回归

在同一台 Windows 11 x64 上，用 672ac75 的调试构建与独立工作区保存的 [D6 基线](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/windows-x64-ui-layout.tsv)对照。GPUI 报告的缩放为 2。两个工作区各自编译。下表中的一轮为 100 次独立按键，单位为毫秒。取各轮 P95 的中位值，与基线比较，容差取 3 ms 和基线的 10% 中较大者。

| 条件 | D6 | 首次采集 | 第二次采集 |
| --- | --- | --- | --- |
| 空闲 | 27.268 | 28.345 | 27.082 |
| 两路上传 | 27.646 | 28.127 | 27.983 |

两组均在容差内。[逐次回显](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/672ac75/ui/echo.tsv)包含 1,800 个样本。这是同机界面回归，物理局域网的 Q04 另测。

- [布局和状态](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/672ac75/ui/layout.tsv)。每次采集 72 个场景。与 D6 比较，所有场景的截图尺寸、逻辑尺寸、缩放、页面和关闭确认状态一致，含标签的 56 个场景保持相同的标签、代次、状态和焦点，有终端网格的 45 个场景行列数相同。检查每个裁剪后的控件边界都在窗口内。
- `same_layout_vs_d6` 比较含所有控件的完整记录。10 个场景完全相同。其余场景包括新增 Agent、交互认证、分组层级、传输管理入口和标签导航。紧凑窗口中可以通过前后箭头访问未展示的标签。会话列表以可见行号比较位置，实际操作仍以配置标识区分。
- `repeat_layout` 比较两次 672ac75 采集的完整记录。72 个场景的控件、位置及状态一致。`repeat_image` 比较 PNG 摘要。[逐像素计数](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/672ac75/ui/pixels.tsv)用 32 位 ARGB 对比同位置的像素，结论一致。初始登录、表单校验和损坏配置提示逐像素相同。其余场景含临时端口、指纹、进度或实时命令输出，均保留差异计数和包含差异的最小矩形，未屏蔽区域。差异比例最高的场景是 Linux `top`（0.9443%）。像素差异比例本身不能证明文本正确，另核对窗口测试中的连接、传输与焦点断言。
- 屏幕内容只保留在本地，仓库记录不含屏幕文本或输入。用下列命令在配置好 [QEMU 来宾](../../../../../verification.md#复现与扩大验证)后重采，两次输出目录须不同。

```sh
python tests/ui_regression.py capture target/design/first --linux --large
python tests/ui_regression.py capture target/design/second --linux --large
python tests/ui_regression.py compare target/design/first target/design/second
```
