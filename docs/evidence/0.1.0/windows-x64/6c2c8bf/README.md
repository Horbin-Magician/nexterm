# 首屏尺寸和首次滚动的内存变化

Windows 11 x64，正式优化级别、启用 `ui-smoke`。在同一开发机用 `python tests/soak.py --cycles 16 --interval 12` 比较。每一轮让五个 SSH 会话轮流进入前台，上传并核对一份新的 2 MiB 文件，其中一个会话断开重连。以下为进程常驻集（RSS），单位为字节。每组的第 0 轮只预热，首末六轮中位值按 Q09 公式比较。**16 轮约 3 分 19 秒，无法据此判定 72 小时达标。**

| 提交与原始记录 | 变化 | 第 9 轮 | 第 10 轮 | 单次增量 | 首六轮 / 末六轮中位值 | 相对增幅 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [672ac75](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-x64/672ac75/q09/initial) | 原有实现 | 89,567,232 | 99,139,584 | 9,572,352 | 89,065,472 / 92,270,592 | +3.599% |
| [9d6c20f](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-x64/9d6c20f/q09/initial) | 仅缩小初始行缓存 | 92,151,808 | 101,785,600 | 9,633,792 | 91,658,240 / 101,918,720 | **+11.194%** |
| [6c2c8bf](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/q09/initial) | 加上认证期间预先测量行列数 | 76,681,216 | 76,951,552 | 270,336 | 83,322,880 / 77,027,328 | −7.556% |

每组第 10 轮，四个持续连接的窗格都首次从 0 行变为 2 行滚动历史，尺寸为 95 × 26。每轮采样均有 5 个活动会话、20 个运行时任务。每组关闭后均回到 0。对照 `samples.tsv` 和 `panes.tsv` 可见，第一、三组在其他轮次也有 RSS 大幅下降。开发机有其他测试同时运行，操作系统回收内存会影响中位值。不能把整段降幅都归因于代码修改。

## 为什么需要两处修改

[先前对照](../a900654/README.md)发现，四个窗格第一次滚动时，底层网格会各预留 1,000 行。9d6c20f 在新的主屏上最多预留 128 行，按行和单元格结构大小估算，另设每个窗格 512 KiB 的上限。备用屏不预留，配置的历史容量不变。极短会话需要多一点初始空间。继续滚动超过预留范围后，底层仍会按原来的方式分批分配。测试没有修改 Q09 的输入或舍弃内存峰值。

单独预留没有消除这次跳升。首次登录时，服务端以 90 × 26 打开 PTY。客户端收到首屏后才改为 95 × 26，列宽变化触发重排，预留空间随之释放。6c2c8bf 在等待身份核验时用实际面板宽度、字体、内边距和状态栏测量可见窗格。连接任务在发出 PTY 请求前读取最新尺寸，未布局的后台窗格仍可先使用默认值。

`python tests/m0.py --gui` 用临时 SSH 服务记录 Shell 启动时的行列数，在展开文件栏前与第一次绘制比较。修改前以 90 × 26 对 95 × 26 失败，修改后双方均为 [95 × 26](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/initial-pty.tsv)，改变窗口后通过 `stty size` 核对为 76 × 21。[网格对照测试](../../../../../crates/nexterm-terminal/tests/grid.rs)还逐次核对了设备应答、选区、宽字符和组合符、备用屏、历史淘汰和重排。

## 72 轮快速复测

使用同一二进制，在两个隔离进程中各重复 72 轮，设定间隔 12 秒。每组均有 73 个不同的 2 MiB 文件摘要，含第 0 轮预热。每轮 5 个会话和 20 个任务，结束后两者均归零。第 1 到第 6 轮与最后 6 轮的中位值对比如下。

| 初始状态 | 实测时长 | 持续连接的窗格历史行数 | 第 9 到 10 轮 RSS 增量 | 首末中位值（字节） | 变化 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [空历史](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/q09/cold/summary.txt) | 871.2 s | [0 → 126](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/q09/cold/panes.tsv) | 139,264 字节 | [90,060,800 / 77,508,608](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/q09/cold/samples.tsv) | −13.937% |
| [各预填 180 行](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/q09/warm/summary.txt) | 870.4 s | [163 → 307](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/q09/warm/panes.tsv) | 282,624 字节 | [102,072,320 / 86,949,888](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/6c2c8bf/q09/warm/samples.tsv) | −14.815% |

两组在本机大文件测试期间均有 RSS 下降。对照第 9 与第 10 轮，空历史组首次滚动时没有重现原先约 9.6 MB 的跳升。这两组覆盖了固定交互次数，不能代替两端各连续 72 小时的长稳试验。
