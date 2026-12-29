# Q09 短周期诊断

Windows 11 x64，发布优化构建，启用 `ui-smoke`。[测试程序](../../../../../tests/soak.py)每轮切换五个会话、上传并校验一份新文件、让其中一路断开并重连。下表按第 1–6 轮与最后 6 轮的空闲常驻集（RSS）中位值比较，未将预热轮算入。

| 提交与原始记录 | 间隔 × 轮数 | 前 6 轮 / 末 6 轮（字节） | 增幅 |
| --- | --- | --- | --- |
| [7e771da](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-x64/7e771da/q09) | 20 秒 × 72 | 73,134,080 / 74,545,152 | +1.929% |
| [a900654 初始无历史](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-x64/a900654/cold) | 12 秒 × 16 | 71,223,296 / 81,629,184 | **+14.610%** |
| [a900654 预先滚动](https://github.com/Horbin-Magician/nexterm/tree/v0.1.0/docs/evidence/0.1.0/windows-x64/a900654/warm) | 12 秒 × 72 | 83,101,696 / 74,487,808 | −10.365% |

16 轮的增幅高于 10%。从第 9 到第 10 轮，RSS 从 71,852,032 跳到 81,518,592 字节。同一时间，[四个持续连接的窗格](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/a900654/cold/panes.tsv)各自首次滚出 2 行历史。终端依赖 `alacritty_terminal 0.26.0` 的 `Storage::initialize` 在第一次扩展时预留 1,000 行缓存。四个 95 列窗格按每格 24 字节估算，单元格本身约占 9,120,000 字节，接近这次增量。

用同一可执行文件和相同间隔做对照，增加 `--warm-history` 在预热时让每个持续连接的窗格输出 180 行。第 9 到第 10 轮 [RSS](https://github.com/Horbin-Magician/nexterm/blob/v0.1.0/docs/evidence/0.1.0/windows-x64/a900654/warm/samples.tsv) 从 83,333,120 到 83,431,424 字节，没有复现同等增量。两轮测试并行运行，系统内存回收和其他负载可能影响样本。数据支持首次分配与此处峰值有关，仍需长时间观察才能判断是否有持续增长。

三组样本均保持 5 个活动会话，空闲时 20 个 Tokio 任务，全部关闭后回到 0。每组目录包含构建标识、逐轮摘要与汇总。**这些短时诊断都不满足 72 小时的持续时间要求。**
