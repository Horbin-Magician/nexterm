# 证据与核查范围

> **改版前基线**　本文记录 `5dab46a`。源码行号以该提交为准，可用 `git show 5dab46a:路径` 查看原文。[当前实现](migration.md) · [回归结果](regression.md)

[总览](README.md) · [审计](ui-audit.md) · [验收](validation.md)

2026-12-27，Git `5dab46a`。[需求](../requirements.md)、[架构](../architecture.md)、[路线图](../roadmap.md)、[锁定依赖](../../Cargo.toml)与 [M4 实测](../m4.md)共同确定范围。实际界面以这个版本的源代码为准。以下每张图均已查看，路径可从干净检出打开。

## 截图索引

**M4 八张**用于判断当前工作区的层级和布局。**其余二十张**用于追溯单项交互，顶部品牌、单标签、可见行数和上传入口已随版本变化。PNG 的像素尺寸不等于逻辑尺寸。常见 2240×1400 和 1520×1100 对应此批 2 倍图的 1120×700 和 760×550。另有一张 1880×1200。

| 截图 | 审查重点 |
| --- | --- |
| [login](../images/login.png) | 早期单表单，启动结构已变 |
| [fingerprint](../images/fingerprint.png) | 指纹核对区仍有参考价值，旧页头已变 |
| [workspace](../images/workspace.png) | 早期上传下载与终端同屏 |
| [resized](../images/resized.png) | 940×600 调整后的历史网格，不能当作 M4 行数 |
| [m1/profiles](../images/m1/profiles.png) | 保存状态、分组、认证切换、复制与删除 |
| [m1/connected](../images/m1/connected.png) | 重连成功与文件完成反馈 |
| [m1/closed](../images/m1/closed.png) | 断开保留末屏与只读文件区 |
| [m1/reconnect](../images/m1/reconnect.png) | 原目标及重新输入凭据 |
| [m2/confirm](../images/m2/confirm.png) | 粘贴换行数、尾换行风险与明确确认键 |
| [m2/history](../images/m2/history.png) | 回看、选区、偏移和回到底部 |
| [m2/less](../images/m2/less.png) | 备用屏中的远端搜索与反色，非本地查找 |
| [m2/menu](../images/m2/menu.png) | 本地菜单和助记键 |
| [m2/top](../images/m2/top.png) | 高密度 ANSI 输出，勿叠加界面染色 |
| [m2/vim-preedit](../images/m2/vim-preedit.png) | 中文组合文字与下划线，不能证明系统候选窗位置 |
| [m2/vim](../images/m2/vim.png) | 提交后宽字符与多行内容 |
| [m3/conflict](../images/m3/conflict.png) | 同名三种选择，未提供覆盖 |
| [m3/openssh](../images/m3/openssh.png) | 中文空格文件名与上传完成 |
| [m3/rename-small](../images/m3/rename-small.png) | 760 宽，冲突另存挤压列表，旧版 49 × 19 |
| [m3/review](../images/m3/review.png) | 已发现同名目标仍需核对，临时路径可复制 |
| [m3/upload](../images/m3/upload.png) | 跨目录时仍应显示上传目标、速度、取消 |
| [m4/parallel](../images/m4/parallel.png) | 五标签、两个开发机、两项进度、当前终端与空目录 |
| [m4/narrow](../images/m4/narrow.png) | 末页两项、分页箭头、49 × 18 和收缩后的底栏 |
| [m4/profiles-small](../images/m4/profiles-small.png) | 搜索、在线数、原标签与新建表单共存 |
| [m4/queue](../images/m4/queue.png) | 同名上传靠编号与端口区分，运行与等待 |
| [m4/queue-small](../images/m4/queue-small.png) | 窄列、筛选、清除及部分可见行 |
| [m4/linux-queue](../images/m4/linux-queue.png) | 同配置独立实例、不同路径与双向记录 |
| [m4/confirm](../images/m4/confirm.png) | 关闭单个忙碌标签，给出范围、数量和后果 |
| [m4/cleanup](../images/m4/cleanup.png) | 已断开并保留待核对路径，标题仍显示已取消 |

另外查看了本机已有的 11 张窗口测试输出，辅助比对空会话、指纹、私钥、重连、粘贴、传输失败与恢复筛选等状态。具体为 target 下 m0 的 login、fingerprint，m1 的 compact-key、reconnect，m2 的 confirm，m3 的 cancelled、disk-full、rename-small、review，m4 的 attention、restore。这些临时图未纳入交付，不保证对应相同提交，结论不依赖其存在。

**缺图场景**　长端点关闭、指纹变更、配置损坏或写入冲突、退出清理中、未知总量、提交中、已保存但清理未完成、系统 IME 候选窗、原生文件选择器、非 200% 缩放与 macOS。不得将合成示意图当作这些场景的实测。

## 逐文件阅读清单

已通读三个 crate 的 src 目录，共 44 个 Rust 源文件。app 为 25 个常规源文件（含内嵌测试，8,150 行）与 5 个 ui-smoke 文件（3,272 行），合计 11,422 行。另读 session 10 个文件、terminal 4 个文件，核对事件、数据、错误和绘制边界。集成测试和 Python 脚本用于定位验证入口，不计入上述源文件数。

| nexterm-app/src | 审查范围 |
| --- | --- |
| [main.rs](../../crates/nexterm-app/src/main.rs) | 启动、平台、最小窗口与退出 |
| [ui.rs](../../crates/nexterm-app/src/ui.rs) | 颜色、28 个图标、布局、按钮与文本塑形 |
| [workspace.rs](../../crates/nexterm-app/src/workspace.rs) | 导航、焦点、表单提交、生命周期与失效范围 |
| [workspace/bar.rs](../../crates/nexterm-app/src/workspace/bar.rs) | 分页、快捷键、标记与鼠标关闭 |
| [workspace/closing.rs](../../crates/nexterm-app/src/workspace/closing.rs) | 草稿、活动任务、二次确认与退出协调 |
| [workspace/queue.rs](../../crates/nexterm-app/src/workspace/queue.rs) | 聚合、过滤、状态映射、按身份分派 |
| [profiles.rs](../../crates/nexterm-app/src/profiles.rs) | 草稿、分组搜索、持久化与选择器 |
| [profiles_view.rs](../../crates/nexterm-app/src/profiles_view.rs) | 列表、表单、在线统计和变更确认 |
| [field.rs](../../crates/nexterm-app/src/field.rs) | 文本选择、秘密值与输入法桥接 |
| [tab.rs](../../crates/nexterm-app/src/tab.rs) | 连接代次、后台、断开和保留 |
| [tab/view.rs](../../crates/nexterm-app/src/tab/view.rs) | 页头、主内容和状态栏 |
| [host_key.rs](../../crates/nexterm-app/src/host_key.rs) | 首连等待和指纹动作 |
| [reconnect.rs](../../crates/nexterm-app/src/reconnect.rs) | 重连、口令与键盘分支 |
| [terminal_view.rs](../../crates/nexterm-app/src/terminal_view.rs) | 几何、画布、光标与选区 |
| [terminal_view/commands.rs](../../crates/nexterm-app/src/terminal_view/commands.rs) | 剪贴板、通知、快捷键、焦点和缩放 |
| [terminal_view/ime.rs](../../crates/nexterm-app/src/terminal_view/ime.rs) | 预编辑、定位和提交 |
| [terminal_view/menu.rs](../../crates/nexterm-app/src/terminal_view/menu.rs) | 菜单、显隐与导航 |
| [terminal_view/pointer.rs](../../crates/nexterm-app/src/terminal_view/pointer.rs) | 滚轮、拖选、滚动条和远端鼠标 |
| [files.rs](../../crates/nexterm-app/src/files.rs) | 浏览器、选择器、事件和核对 |
| [files/navigation.rs](../../crates/nexterm-app/src/files/navigation.rs) | 历史、路径、面包屑 |
| [files/editor.rs](../../crates/nexterm-app/src/files/editor.rs) | 路径和另存编辑 |
| [files/transfer.rs](../../crates/nexterm-app/src/files/transfer.rs) | 进度、速率、结果与名称 |
| [files/queue.rs](../../crates/nexterm-app/src/files/queue.rs) | 排队、重试、取消和归档 |
| [files/view.rs](../../crates/nexterm-app/src/files/view.rs) | 工具栏、目录虚拟列表、提示与错误 |
| [files/view/card.rs](../../crates/nexterm-app/src/files/view/card.rs) | 传输操作与结果卡片 |
| [smoke.rs](../../crates/nexterm-app/src/smoke.rs) | 开窗夹具、截图与回显采样 |
| [smoke/profiles.rs](../../crates/nexterm-app/src/smoke/profiles.rs) | 会话、私钥、版本、删改和重连 |
| [smoke/terminal.rs](../../crates/nexterm-app/src/smoke/terminal.rs) | IME、粘贴、鼠标、回看和真实远端程序 |
| [smoke/files.rs](../../crates/nexterm-app/src/smoke/files.rs) | 路径、故障、冲突和大文件 |
| [smoke/tabs.rs](../../crates/nexterm-app/src/smoke/tabs.rs) | 同名隔离、迟到事件、并行任务、关闭与恢复 |

| 下层模块 | 读取范围 |
| --- | --- |
| 终端 | [lib](../../crates/nexterm-terminal/src/lib.rs)、[frame](../../crates/nexterm-terminal/src/frame.rs)、[input](../../crates/nexterm-terminal/src/input.rs)、[viewport](../../crates/nexterm-terminal/src/viewport.rs)。网格边界、色板、光标、模式、选区与回滚 |
| 连接 | [lib](../../crates/nexterm-session/src/lib.rs)、[ssh](../../crates/nexterm-session/src/ssh.rs)、[trust](../../crates/nexterm-session/src/trust.rs)、[profile](../../crates/nexterm-session/src/profile.rs)、[profile/list_state](../../crates/nexterm-session/src/profile/list_state.rs)。输入通道、可见性、生命周期、信任、配置与筛选 |
| 文件 | [request](../../crates/nexterm-session/src/request.rs)、[sftp](../../crates/nexterm-session/src/sftp.rs)、[transfer](../../crates/nexterm-session/src/transfer.rs)、[transfer/local](../../crates/nexterm-session/src/transfer/local.rs)、[transfer/target](../../crates/nexterm-session/src/transfer/target.rs)。失败类型、取消权、列目录、最终提交、同名与清理 |

## 静态统计与复算

扫描 app/src，排除 smoke.rs 和 smoke/，每文件只取首次 `#[cfg(test)]` 以前的文本。统计源码匹配次数，用于定位重复模式。一个函数可以渲染多个实例。

| 观察项 | 次数 | 判断 |
| --- | ---: | --- |
| 6 或 8 位十六进制颜色字面量 | 36 处，32 个不同值 | 含基础常量和画布透明色。相近的选中底、悬停底适合归并，终端画布另管 |
| 固定 gap | 77 处，17 个值 | 常用值集中在 6、8、10，逐步移到间距表 |
| 固定圆角 | 30 处，8 个值 | 4、5、6、7、8、9、12、14，未计全圆 |
| 固定文字大小 | 47 处，10 个值 | 其中 11 有 9 处，12 有 25 处，不含画布塑形的数值参数 |
| 点击与焦点 | 61 处 on_click、3 处 track_focus、1 处 tab_stop | 同一函数可渲染多实例，不能由此直接算键盘覆盖率。结合事件分派逐路径核对 |
| 截断与提示 | truncate 与 tooltip 各 28 处 | 二者未逐一对应，尤其要检查确认目标和错误信息 |

在项目根目录可用 Python 标准库复算。颜色对比按不透明 sRGB 相对亮度，先将通道归一化，低于等于 0.04045 时除以 12.92，其余按 2.4 次幂线性化，亮度系数为 0.2126、0.7152、0.0722。比较较亮和较暗亮度各加 0.05 后的比值。半透明、抗锯齿、光标叠色、远端自定义颜色需另看真实渲染。

```python
from pathlib import Path
import re

src = Path("crates/nexterm-app/src")
files = [p for p in src.rglob("*.rs") if "smoke" not in p.as_posix()]
code = "\n".join(p.read_text(encoding="utf8").split("#[cfg(test)]")[0] for p in files)
for pattern in [r"0x[0-9a-f]{6,8}", r"\.gap\(px\(([\d.]+)\)",
                r"\.rounded\(px\(([\d.]+)\)", r"\.text_size\(px\(([\d.]+)\)",
                r"\.(on_click|track_focus|tab_stop|truncate|tooltip)\("]:
    from collections import Counter
    matches = re.findall(pattern, code)
    print(pattern, len(matches), len(set(matches)), Counter(matches))

def lum(hex_color):
    rgb = [v / 255 for v in bytes.fromhex(hex_color)]
    linear = [v / 12.92 if v <= .04045 else ((v + .055) / 1.055)**2.4 for v in rgb]
    return sum(v * k for v, k in zip(linear, (.2126, .7152, .0722)))

def contrast(fg, bg):
    dark, light = sorted((lum(fg), lum(bg)))
    return round((light + .05) / (dark + .05), 2)

print(contrast("D5DCE8", "10141B"), contrast("435062", "10141B"))
```

## 性能证据的边界

复算 [M4 原始 TSV](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/windows-x64-m4-latency.tsv)，每组升序取第 50、95 和 100 项，单位 ms。与[记录](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/windows-x64-m4-tabs.txt)的一位小数吻合。

| 同机五标签回环 | 样本量 | P50 | P95 | 最大 |
| --- | ---: | ---: | ---: | ---: |
| 空闲 | 100 | 25.458 | 31.744 | 33.529 |
| 两路上传 | 100 | 25.014 | 30.389 | 40.936 |

这批数据从 GPUI 文本输入到回显帧进入绘制，包含回环 SSH。没有测本次设计、物理上屏、纯本地延迟、真实局域网或 macOS。两组差值不足以说明传输能改善延迟。[CI](../../.github/workflows/ci.yml)包含双平台构建与协议测试，不能替代 GUI 手工验证。
