<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# 批次 3：统一 IPC 多端点
> 总纲：`../开发机重构提示词-2026-12-22.md`（唯一规范真值，冲突时以总纲为准）。  
依赖：批次 1 完成并确认（配置/脚本/入口已完成 4-VM 与通用命名重排）；批次 0 坐标表与批次 1 报告可用。后续：批次 5 最终验收（批次 2/4 可在本批前后独立推进）；重构主体完成后另有批次 6（INV-7 补齐，见 `06-ASIL-D准入不变量.md`）与批次 7（故障遏制、复位一致性与外部重启接口，见 `07-故障遏制与恢复接口.md`）。  
变更仓库：`murus`（`boot.rs`、`arch`/descriptor、`guest-stub`、配置/测试/追溯/实现文档）、`guests`（`tests/murus-ipc-test.c`、必要时 `kernel/driver/murus-ipc.c`、`rootfs/init`、`scripts/` 文档；改动后必须重建 `../tarball/m3` 工件与校验）；`review` 不修改。
>

## 1. 开工必读与边界
阅读总纲 §1、§2.1、§2.7、§6.1、§6.2 第 13 项、§6.3、§7、§8，并复核批次 0/1 报告。

本批只负责 **唯一 IPC 验收形态 **`qemu-4vm-ipc`** 的多端点机制补齐与验收**。不修改 SMMU/PCIe、console/单 UART、CI 两逻辑 job 合并、文档拆分或引入新功能。硬边界：本批不得新增/修改 hypercall（HVC #4 语义与 AOU-030 不变；HVC #6 属批次 6、与 IPC 无关）、不得扩大 `MAX_IPC_CHANNELS`(8)、不得改变 8 KiB 环形布局与 EL2 不解析 payload/ring 语义、不得让 `service` 参与本场景 IPC 或运行 `murus-ipc-test`、不得用改 `guest2` 为 1 vCPU 或关闭 TDM 的方式绕过投递问题、不得引入动态分配/新 unsafe 落点（如需变更须按总纲 §1 同步清单与论证）。

## 2. 本批任务
1. **统一配置与脚本**：完成 `qemu-4vm-ipc.toml` 的唯一 4-VM 拓扑（`primacy` stub、`service` Linux 仅启动存活、`guest1`/`guest2` Linux 占位）：`primacy`/`guest1`/`guest2` 三者两两双向共 6 条静态单向 `[[ipc]]` 通道（每对 2 条、`from`/`to` 互换）；每条通道独立 8 KiB 对齐共享区与独立 SPI；每个 receiver 2 条入向通道配 2 个不同 IRQ 及对应 `[[irq]]` 路由；删除旧 `ipc.toml`/`ipc-linux.toml` 与 `tools/test-linux-ipc.py` 的残留引用，测试脚本为唯一 `tools/test-ipc.py`。
2. **descriptor 与 **`boot.rs`** 多端点**：
    - 按 §2.7 固定布局：保留 `0x00..0x3F` 旧字段语义，`0x18`/`0x30`/`0x38` 填首个端点（无端点时回退 `partition.ipc_addr()`/0/0）；新增端点表于 `0x100`：`0x100` 为 u64 计数，`0x108` 起每项 3 个 u64 `{ring_base, channel_and_role(低32通道索引, 高32: 1=send/2=recv), irq}`，容量 ≥8；本场景每 VM 4 个端点（2 发 2 收），三 VM 共 12 个端点；
    - 端点表不得覆盖 shim descriptor 独立布局（`SHIM_MAGIC` 占用 `0x00..0x68`，两种布局互不复用/互不覆盖）；同步更新 `BOOT_INFO_SIZE`（或新增常量）与 descriptor 文档；`boot.rs` 冷启动与 PSCI `CPU_ON` 二次拉起两条路径都必须写全端点表；
    - 补 host 单测验证端点表编码（0/1/多条端点、角色位、无端点回退、容量边界）与 pending 合并/清除语义（保留并扩展既有测试）。
3. `guest-stub`** 多端点**：按端点表工作，同一裸机 VM 支持 2 条发送 + 2 条接收端点；发送逐端点写可区分 payload + `HVC #4`；IRQ handler 按 `ICC_IAR1_EL1` 匹配任意接收端点 IRQ、读对应 ring、推进 read index 作 ACK；等待 ACK 期间必须允许 EL1 IRQ 被处理，不得关中断自旋造成死锁；发送遇 `IPC_ERR_NOT_READY` 应有节流重试并允许 IRQ，不得打印 `ipc error` 或退出，`IPC_ERR_INVALID`/未知非零状态才失败并输出 `FAIL`；`primacy` 启动/初始化不等待其他 VM 就绪；保留既有输出与 `guest_loop` 等符号，扩展镜像不覆盖 descriptor/counter/栈且满足配置校验；新增汇编不引入 Rust unsafe，保持 `unsafe_check.py` 集合相等与 `fp-audit` 0 命中；更新 crate 文档与 AOU-030/031 多端点说明。
4. **Linux 多端点测试与激活控制**：修改 `guests/tests/murus-ipc-test.c`（必要时驱动 `guests/kernel/driver/murus-ipc.c`）枚举本 VM 全部 `/dev/murus-ipcN`/DTB 端点（本场景 4 个：2 发 2 收），按 sender/receiver 角色并发或轮询处理，同一 VM 收发端点不得互相阻塞死锁；每条通道发送带通道/来源标识的可区分 payload，receiver 校验 payload 与通道归属后推进 read index 作为 ACK，sender 等到 ACK 才输出成功；输出可机判包含通道号/角色/对端/结果（如 `send PASS channel=<idx> to=<vm>`、`recv PASS channel=<idx> from=<vm>`，VM 标签由 EL2 添加），不使用业务角色标签；等待 ACK 有超时，超时输出 `FAIL` 与原因。`murus.ipc_test=1`（或现有等价配置/bootarg）只对拥有 IPC 端点的 Linux VM 生效（本场景 `guest1`/`guest2`），`service` 不运行；`guests/rootfs/init` 的 IPC 分支使用通用角色/日志。
5. **验收脚本与断言**：更新 `tools/test-ipc.py` 断言 4-VM 启动（`primacy`/`service`/`guest1`/`guest2` 或 `vms=4` 证据）、`service` Linux 启动存活、6 条单向通道每一条都有按通道配对的“发送成功 + 接收/ACK 成功”证据（发送与接收两端可按通道号/角色/对端配对，不得只断言一次 ping 或错配日志）、允许启动早期 `IPC_ERR_NOT_READY` 重试（不计入最终错误）、无 `guest fault`/`panic`/`ipc error`/`FAIL`；超时容纳 2 个 Linux 启动与全部收发，首败打印完整串口日志。`make help`/场景元数据标明其需 guest 工件。
6. **多 vCPU TDM 投递证明**：针对 `guest2` 2 vCPU@pCPU3 静态 TDM，验证 `vgic_inject_virtual` 写当前物理核 `ICH_LR` 且注入后 `clear_pending` 的现有语义下，每条入向通道只被处理一次（无重复 ACK/重复 payload/漏收）、两个 vCPU 都能推进且 Linux 正常收包；若出现 LR 串扰/丢中断/重复处理，先修复注入/LR 归属语义（仅做满足本场景验收的最小正确性修复，不得扩展 vGIC 优先级/抢占、SPI/SGI 或完整 per-vCPU 虚拟中断状态——归批次 6，见总纲 §2.7 与 `06-ASIL-D准入不变量.md` §2.0 第 5 条）再验收，不得绕过；在报告中给出对应日志/证据。
7. **工件与追溯**：`guests` 改动后执行 `guests/scripts/build-all.sh` 重建 `../tarball/m3`，记录产物路径与校验值（`SHA256SUMS` 生成/清理遗留逻辑如尚未完成按批次 5 处理，但本批不得伪造校验）；更新 AOU-030/031、需求/追溯 ID 与 `tools/traceability.py --check`。

## 3. 本批验收与完成报告
必须实际执行并记录输出：

+ `make test SCENARIO=qemu-4vm-ipc`：PASS，6 条单向通道逐条成对成功、`service` 启动存活且不跑 IPC、允许早期 `NOT_READY`、无错误/fault/panic、超时与日志断言通过；给出多 vCPU TDM 无重复/无漏收证据。
+ IPC 主机单测（含多端点 descriptor 编码、pending 合并/清除）在 `make test` 中通过；`make check` 中可执行的既有门禁（fmt/clippy/unsafe/`fp-audit`/边界/追溯/REUSE 等）通过。
+ 配置解析确认 `qemu-4vm-ipc.toml` 为 4 VM、6 通道、每 receiver 2 IRQ 且互不冲突、共享区 8 KiB 对齐且不重叠、通道数 ≤8。
+ 工件重建与校验结果、必要日志路径与实际命令输出。

完成报告包含：改动文件；descriptor 布局/端点数量/通道与 IRQ 映射；旧单端点行为→新多端点行为与测试证据；`qemu-4vm-ipc` 实跑命令/结果/日志摘要；早期 `NOT_READY` 与多 vCPU TDM 投递证据；未新增/修改 hypercall、`MAX_IPC_CHANNELS`、ring 布局的反例自检；工件校验结果；与总纲/批次 1 的偏差；下一批入口条件。

