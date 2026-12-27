# Nexterm 界面设计 · 紧凑双栏

方案 A 已成为默认界面。左侧终端保留实测字格，右侧文件区可随时收起。顶部通过固定编号和端点区分相同名称的连接。确认操作重复显示目标，未核对的传输结果优先于进度和成功信息。

[操作指南](../../README.md) · [设计系统](DESIGN.md) · [提交与组件边界](migration.md) · [回归实测与限制](regression.md)

![Windows 原生 GPUI 窗口，活动标签为 3 号开发机，1 和 2 号在后台上传](../images/design/parallel.png)

## 终端多了多少空间

Windows x64、缩放 200%、Consolas 15 px。同一视口比较列 × 行。顶部与底部常驻区域从合计 122 减为 100 逻辑像素。新标签首次并排预计少于 80 列时先收起文件区，手动展开后保持选择。缩放、改窗和切页不会重复触发收起。

| 逻辑视口 | 改版前并排 | 现在并排 | 对照 |
| --- | ---: | ---: | --- |
| 1120 × 700 | 93 × 24 | 95 × 26 | [旧工作区](../images/m4/parallel.png) · [当前工作区](../images/design/parallel.png) |
| 940 × 600 | 71 × 20 | 76 × 21 | 远端 PTY 与网格同步 |
| 760 × 550 | 49 × 18 | 54 × 19 | [手动展开](../images/design/rename-small.png) · [收起后 88 × 19](../images/design/narrow-terminal.png) |

## 实际界面

下图和链接来自 Windows 的 GPUI 测试窗口，使用临时主机和合成数据。端口、指纹及进度随采集变化。

| 场景 | 操作与观察点 |
| --- | --- |
| [会话编辑](../images/design/profiles.png) · [端口错误](../images/design/port-error.png) | 候选、已选配置和输入焦点分开。错误靠近输入，目标变化后在凭据栏说明清空原因 |
| [首次信任](../images/design/trust-focused.png) · [多行粘贴](../images/design/paste-preview.png) | 信任图中已按 Tab 主动移到批准项。粘贴预览默认收起，单按 Enter 或 Space 无法发送 |
| [终端菜单](../images/design/menu.png) · [回看历史](../images/design/history.png) | 从菜单进入本地工具，终端聚焦时保留远端按键。回看时底栏给出位置和返回入口 |
| [窄窗另存](../images/design/rename-small.png) | 冲突与处理动作留在所属标签，输入另存名时仍能看清原件和远端路径 |
| [两台主机的任务](../images/design/attention.png) · [窄窗队列](../images/design/queue-small.png) | 按标签、连接代次和任务定位。清除范围跨筛选和标签，保留冲突和待核对项 |
| [关闭前核对](../images/design/close-with-risk.png) | 关闭前列出相关标签和待核对路径。图中已将焦点移到确认按钮，普通 Enter 仍不会批准 |

![760×550 窗口内的传输队列，可见五个整行、当前任务焦点和清除范围](../images/design/queue-small.png)

## 第一阶段设计评审

基线 `5dab46a`。以下 SVG 为方向比较稿，实际外观以上方运行截图为准。[比较三种方向](directions.md) · [查看 19 项审计发现](ui-audit.md)

| 默认工作区，1120×700 | 更适合 | 取舍 |
| --- | --- | --- |
| [A · 紧凑双栏](boards/a-workspace.svg) | 终端和文件并用 | 保留两层顶部，迁移范围最小 |
| [B · 垂直会话列表](boards/b-sessions.svg) | 频繁辨认和切换大量连接 | 双侧栏占宽，需新的折叠规则 |
| [C · 全宽终端](boards/c-terminal.svg) | 长日志和全屏程序 | 文件默认收起，端点位于底栏 |

| 推荐方向的关键场景 | 评审重点 |
| --- | --- |
| [最小窗口与文件冲突](boards/a-narrow.svg) | 两边可操作，保留原件与三种决策 |
| [最小窗口与会话表单](boards/a-profiles.svg) | 在线数量、已选配置、口令焦点和返回入口 |
| [最小窗口与全局队列](boards/a-queue.svg) | 五个完整任务行，状态、主机和操作对齐 |
| [最小窗口与多行粘贴](boards/a-paste.svg) | 完整端点、尾换行风险、按需预览和默认取消 |
| [断线后的核对记录](boards/a-review.svg) | 只读末屏、结果与清理状态分离、完整路径 |

[控件状态对照图](boards/controls.svg)汇总按钮、校验失败、搜索候选、配置选择、键盘焦点和传输结果。可结合[设计规范](DESIGN.md)逐项评审。

## 按任务阅读

| 文件 | 内容 |
| --- | --- |
| [inventory.md](inventory.md) | 审计时的页面地图、组件、状态迁移、快捷键与焦点归属 |
| [ui-audit.md](ui-audit.md) | 分级发现、复查场景、源码证据、建议与验收编号 |
| [directions.md](directions.md) | 三个视觉方向、同条件空间预算、关键场景和选择依据 |
| [DESIGN.md](DESIGN.md) | 颜色、对比度、字体、尺寸、交互、可访问性与文案 |
| [migration.md](migration.md) | 组件职责、GPUI 复用、宽高策略、实施顺序及回退 |
| [validation.md](validation.md) | V00–V12 验收用例、平台矩阵、回显口径、测试迁移和评审任务 |
| [evidence.md](evidence.md) | 改版前 28 张仓库截图、44 个源文件的核查范围、统计口径、原始性能数据复算 |
| [regression.md](regression.md) | Windows 实测、终端行列、逐次延迟样本和仍需真机验证的范围 |

**验证边界**　本轮未改 SSH、SFTP 引擎、终端模拟器、配置格式或依赖。Linux 来宾只验证远端。macOS 原生运行、跨屏缩放、系统输入法候选窗、读屏和用户评审需另行验证。产品功能范围见[需求](../requirements.md)与[路线图](../roadmap.md)。
