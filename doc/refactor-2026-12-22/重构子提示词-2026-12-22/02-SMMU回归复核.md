<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# 批次 2：SMMU 回归复核
> 总纲：`../开发机重构提示词-2026-12-22.md`（唯一规范真值，冲突时以总纲为准）。  
依赖：批次 1 完成并确认（配置已改名/按 4-VM 重排/坐标重算，SMMU 配置已按 §2.6 调整到新槽位）。后续：批次 3、4、5；重构主体完成后另有批次 6（INV-7 补齐，见 `06-ASIL-D准入不变量.md`）与批次 7（故障遏制、复位一致性与外部重启接口，见 `07-故障遏制与恢复接口.md`）。  
变更仓库：`murus`（SMMU 场景配置/测试断言/实现备注与证据文档）；`guests` 仅当确需同步 SMMU 相关 guest 侧证据/工件时改动并重建；`review` 不修改。
>

## 1. 开工必读与边界
阅读总纲 §1（安全路径不可变）、§2.1、§2.6、§6.1、§6.2 第 11 项、§6.3、§7、§8，并复核批次 0/1 的坐标表与完成报告。

本批只负责 **SMMU program-then-lock（ADR-003）在 4-VM 基线与 **`primacy → service → guest1 → guest2`** 重排下的坐标/断言/证据复核**。允许调整的只有 §2.6 明确允许的坐标与断言期望值、测试脚本读取方式、文档追加说明；**不得删减、弱化或改变五步语义、SA-003 注入拒绝路径、审计比较、锁定后写探测、stage-2 映射规则与 **`Platform`**/核心抽象**。不顺手修改 IPC、console、CI、文档拆分或引入新特性。

## 2. 本批任务
1. **配置复核**：确认 `qemu-4vm-smmu-pcie.toml` 与 `qemu-4vm-smmu-audit-reject.toml` 为 4 VM（`primacy` 占位 stub、`service` 两阶段、`guest1` Linux 占位、`guest2` 2 vCPU TDM），`[pcie]`/`[smmu]`/`[shim]` 只出现在 `qemu-4vm-smmu-pcie.toml`、`qemu-4vm-smmu-audit-reject.toml` 与产品形态累积参考配置 `qemu-4vm-full.toml`（其 SMMU/PCIe 坐标与两阶段语义沿用 `qemu-4vm-smmu-pcie`，组合验收归批次 5）；其余场景不映射 SMMU/PCIe 设备与 SMMU MMIO（含批次 6 的 `qemu-4vm-irq` 不启用 `[pcie]/[smmu]/[shim]`）；`[shim].vm`/`[smmu].owner_vm`/`host_vm`/`shift` 仍按 VM 名解析，不得把数字索引写死在源码/脚本中。
2. **坐标重算核对**：逐项核对并更新（按 §2.6 与批次 0 表）：`service` index 1/pCPU1；`[smmu].stream_table_base`；`[shim]` 的 `load_offset`/`entry_offset`；service 分区 `ram_base`/`descriptor_base`/`uart_base`/`uart_irq`；DTB 地址；PCIe legacy INTx SPI 35..38 与其他 IRQ 路由；`guest2` TDM slot 表；shim descriptor 布局不覆盖 `BOOT_INFO_*` 触发页逻辑。所有地址/索引/IRQ 必须与当前配置和实现一致，并有内存不重叠、窗口/地址对齐核对说明。
3. **测试断言同步（不得削弱）**：更新 `tools/test-smmu.py`（及 `qemu-4vm-smmu-audit-reject` 模式）中的硬编码期望值：`[smmu] lock ok vm=1`（新索引）、`[smmu] lock probe fault vm1 write=1`、`[smmu] shim->linux switch vm1 entry=<新地址>`、`far=<新值>` 等；优先从构建产物/配置元数据取期望值，避免多写一份常量。必须保留全部断言与顺序关系：
    - `audit ok entries=64 registers=21`、表哈希/状态哈希/ID 快照校验；
    - `lock ok`（`pcie_mapped=1`、`smmu_mmio=AccessNone`、`window_ticks=`）；
    - `lock probe fault`（`write=1`、`far=<期望>`、`state_unchanged=1`）；
    - `shim->linux switch`；
    - 顺序 `audit < lock < probe < switch < [service] linux booted`；
    - SA-003 注入模式：`audit failed: refusing to lock; service VM Linux not entered`，并禁止 `audit ok`/`lock ok`/`lock probe fault`/`shim->linux switch`/`[service] linux booted`；
    - 禁止 guest DT 出现 `smmuv3`、guest 驱动出现 `arm-smmu`；保留 `[smmu] enumerate channels`、窗口时长证据及 AOU-023..026、EVID-M4-* 追溯 ID。
4. **非回归与边界**：确认 `primacy` 不被 `service` shim 窗口阻塞且不映射/编程 SMMU MMIO；`guest1`/`guest2` 按启动偏序在 `service` 之后启动且不引入等待就绪/`boot_group` 分阶段；`hv_irq_handler` 在 shim 窗口内处理 timer IRQ 时重装载 CNTHP 的修复不回归（窗口正常结束、无 timer 风暴日志）；确认除 `qemu-4vm-smmu-pcie`、`qemu-4vm-smmu-audit-reject` 与 `qemu-4vm-full` 外其他场景未映射 SMMU MMIO（含 `qemu-4vm-irq` 不启用 SMMU/PCIe）；`qemu-4vm-full` 的 SMMU 五步/审计断言由批次 5 组合验收复核，本批只确认其坐标与两阶段语义与 `qemu-4vm-smmu-pcie` 一致；不得为了让测试变绿修改五步语义、跳步、放宽审计比较或修改 QEMU SMMU 功能子集边界说明。
5. **证据/文档同步（追加而非改写历史）**：同步 ADR-003 实现备注、ADR-010、AOU-023..026、EVID-M4-*、`doc/phase1-audit.md` 等中文档追加说明与追溯引用；保留 Phase 2 真板重枚举说明；不抹去历史记录。

## 3. 本批验收与完成报告
必须实际执行并记录完整输出/日志路径：

+ `make test SCENARIO=qemu-4vm-smmu-pcie`：PASS，五步证据齐全、顺序正确、`service` 为 index 1/pCPU1、新地址/断言一致、无 timer 风暴。
+ `make test SCENARIO=qemu-4vm-smmu-audit-reject`：PASS，审计失败拒绝锁定且未进入 Linux，所有禁止项均未出现。
+ 相关主机门禁（至少涉及修改的测试/追溯/边界/`fp-audit`/`unsafe_check`/fmt/clippy；最终全门禁在批次 5 复验）；非 SMMU 场景不映射 SMMU MMIO 的核对命令与结果。
+ 如本机缺少 QEMU/工件/gdb 等前置，按总纲 §1 第 8 条实际检查并标注未复跑原因、已有替代证据；不得凭历史记录断言。

完成报告包含：改动文件；旧→新坐标/索引/断言对照表；两个场景实跑命令与完整证据摘要（日志路径、关键行、顺序断言结果）；五步语义与 SA-003 未弱化声明及证据；未复跑项/限制；文档/追溯更新清单；与总纲/批次 1 的偏差；下一批入口条件。

