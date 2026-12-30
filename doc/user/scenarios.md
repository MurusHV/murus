<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 场景清单

唯一机器真值是 `scenarios.json`；`make help` 由它生成。下表列出全部 22 个场景。
“工件”列“是”表示需先在工作区根运行一次 `guests/scripts/build-all.sh`；
“否”表示只需 hypervisor 与（故障注入场景所需的）aarch64 gdb。

`guests/scripts/build-all.sh` 产出按角色独立的 kind-3 镜像
`service-linux.img`、`guest1-linux.img`、`guest2-linux.img`（各自带
`/etc/murus-role` 标记及独立 initramfs/rootfs），以及 kind-2 的
`primacy-stub.img`；角色镜像的 SHA-256 互不相同。除 `qemu-4vm.toml`
（4 个 stub，镜像由 hypervisor 构建生成 `guest-stub.mimg`）外，全部
11 份配置已切换到角色镜像：`service`/`guest1`/`guest2` 分别使用
`service-linux.img`/`guest1-linux.img`/`guest2-linux.img`，
`primacy` 默认使用 `primacy-stub.img`。唯一例外是 `qemu-4vm-irq`：
该场景的 primacy 必须运行 Linux 才能在 guest 内跑 IRQ 自测，因此使用
单 vCPU 且带 IRQ 自测载荷的 `guest1-linux.img`（不新增第 5 份角色镜像）。
旧共享 `guest-linux.img` 不再被任何配置、`scenarios.json` 或 precheck
引用；它仅作为 guests 构建的兼容产物保留，murus 场景不消费。
每个场景的测试断言对应 VM 的角色身份：Linux 角色输出
`murus-role: <role>`，bare-metal stub 输出 `primacy` 身份标记并每 5 秒
输出 `stub alive uptime=<n>s`。Linux 内核日志在 VM 标签之后带
`[   x.yyyyyy]` printk 时间戳，测试按前缀容忍并保留原有断言。

| 场景 | 配置 | 工件 | 入口 | 断言 / 通过判据（日志在 `target/test-<scenario>-logs/`） |
| --- | --- | --- | --- | --- |
| `qemu-4vm` | `qemu-4vm.toml` | 否 | 默认交互/冒烟（`make run` 或 `make test SCENARIO=qemu-4vm`） | 4 个 VM banner/Plan；`TEST PASS` 且 12 次切换；脚本 `tools/test-smoke.py` |
| `qemu-4vm-smoke` | `qemu-4vm.toml` | 否 | 自动 | `TEST PASS`、4 VM banner、12 次切换；`tools/test-smoke.py` |
| `qemu-4vm-stage2-fault` | `qemu-4vm.toml` | 否 | 自动 | stage-2 故障注入：QEMU 退出码 4、`TEST FAIL`、guest fault 证据；`tools/test-stage2-fault.py` |
| `qemu-4vm-nested-el2-fault` | `qemu-4vm.toml` | 否 | 自动 | 嵌套 EL2 异常：QEMU 退出码 5；`tools/test-nested-el2-fault.py` |
| `qemu-4vm-image-reject` | `qemu-4vm.toml` | 否 | 自动 | staging 镜像校验：缺镜像、<64 字节、坏 magic/version、kind 不匹配、坏 CRC、payload 超 64 MiB 或超 staging 上限共 8 类整机拒绝且输出稳定错误码；恢复后 4×stub 正常启动；`tools/test-image-reject.py` |
| `qemu-4vm-image-reload-reject` | `qemu-4vm-full.toml` | 是 | 自动（需 aarch64 gdb） | 反向注入：GDB 破坏 guest1 staging 处 CRC 后经平台事件触发 `reset_vm`，必须 `rebuild-failed` 且不完成；恢复 CRC 后同一路径完成重载并重新启动 guest1；`tools/test-image-reload.py` |
| `qemu-4vm-staging-hidden` | `qemu-4vm-full.toml` | 是 | 自动（需 aarch64 gdb） | 在全部 stage-2 表构建后经 gdb 转储并解码真实表池，断言 4 个 VM 与 locked SMMU 表的映射均不覆盖任何 staging 源物理区间；`tools/test-staging-hidden.py` |
| `qemu-4vm-console` | `qemu-4vm-console.toml` | 是 | 自动（默认前缀与 `CONSOLE_ESCAPE=0x1d`） | 双 UART console 语义：UART0 带标签 EL2 日志、UART1 焦点原始输出、可配置 escape、tty/respawn、暂停/log-only、丢弃计数、QEMU monitor 冒烟；`tools/test-console.py` |
| `qemu-4vm-single-uart` | `qemu-4vm-single-uart.toml` | 是 | 自动（默认前缀与 `CONSOLE_ESCAPE=0x02`） | 单物理 UART 共享通道：EL2/VM 带标签日志、焦点原始输出、log-only、可配置 escape、有界 TX 环丢弃计数；`tools/test-single-uart.py` |
| `qemu-4vm-ipc` | `qemu-4vm-ipc.toml` | 是 | 自动 | 4-VM 启动；6 条单向 IPC 通道逐条 send/recv 配对且各出现一次；`tools/test-ipc.py` |
| `qemu-4vm-virtio` | `qemu-4vm-virtio.toml` | 是 | 自动 | 通用 guest 标签；net 测试与 vsock 测试均 PASS；无 guest fault；`tools/test-virtio.py` |
| `qemu-4vm-irq` | `qemu-4vm-irq.toml` | 是 | 自动 | 4-VM Linux 角色镜像（primacy 用 guest1 镜像跑 IRQ 自测）；vGIC 优先级/抢占/EOI；HVC #6 越界/INTID>15→INVALID、未 live→NOT_READY；guest2 双 vCPU 双向 SGI 各处理一次；SPI 48/49 分别只投递到 guest2/primacy；零溢出；`tools/test-irq.py` |
| `qemu-4vm-service-fault-isolation` | `qemu-4vm-service-fault-isolation.toml` | 是 | 自动 | 服务 VM halt 被观测；其他 guest 存活；无越权写成功；`tools/test-service-fault-isolation.py` |
| `qemu-4vm-smmu-pcie` | `qemu-4vm-smmu-pcie.toml` | 是 | 自动 | SMMU 五步顺序、表/状态哈希与 ID 快照；PCIe/virtio 绑定；guest1 net/vsock PASS；`tools/test-smmu.py` |
| `qemu-4vm-smmu-audit-reject` | `qemu-4vm-smmu-audit-reject.toml` | 是 | 自动 | 审计失败并拒绝锁定（`audit failed: refusing to lock`），服务 VM Linux 不进入；`tools/test-smmu.py` |
| `qemu-4vm-tdm` | `qemu-4vm-tdm.toml` | 是 | 自动 | guest2 2 vCPU 启动；net/vsock PASS；TDM 证据；`TEST PASS`；`tools/test-tdm.py` |
| `qemu-4vm-tdm-smp` | `qemu-4vm-tdm.toml` | 是 | 自动 | guest2 2 vCPU SMP 启动证据（`smp: Brought up 1 node, 2 CPUs` 等）；`tools/test-tdm.py` |
| `qemu-4vm-tdm-budget` | `qemu-4vm-tdm-budget.toml` | 是 | 自动 | 每个 vCPU 至少 20 个 TDM 样本；预算/周期证据；`tools/test-tdm.py` |
| `qemu-4vm-tdm-deterministic` | `qemu-4vm-tdm.toml` | 是 | 自动 | 4-VM/TDM 确定性运行 `TEST PASS`；`tools/test-tdm.py` |
| `qemu-4vm-full` | `qemu-4vm-full.toml` | 是 | 自动 | 累积产品形态：4 VM + TDM vCPU1、SMMU 审计/锁定/探测/PCIe、virtio blk/net/serial、guest1 net/vsock、6 条 IPC 通道、双 UART console 焦点/暂停/帮助；`tools/test-full.py` |
| `qemu-4vm-vm-fault-isolation` | `qemu-4vm-virtio.toml` | 是 | 自动（需 aarch64 gdb） | INV-9：真实 lower-EL Group-0 FIQ 归因 primacy，`guest async fault`/`vm-state` 证据、故障 VM 不再调度、其它 VM 继续启动与 virtio 数据面、无整机退出；`tools/test-vm-fault-isolation.py` |
| `qemu-4vm-vm-restart` | `qemu-4vm-full.toml` | 是 | 自动（需 aarch64 gdb） | ADR-018/INV-10：平台夹具外部单 VM 重启（受理/完成/seq/状态发布、guest1 重新启动）；非法/未知动作/未允许/重复/陈旧 seq/未 halted 拒绝且无状态变化；service SMMU owner 重建五步 + `state_unchanged=1`；其它 VM 保持；`tools/test-vm-restart.py` |

单功能配置（`qemu-4vm-virtio`、`qemu-4vm-ipc`、`qemu-4vm-irq`、`qemu-4vm-smmu-*`、
`qemu-4vm-tdm*`、`qemu-4vm-console`、`qemu-4vm-single-uart` 等）用于定位与回归分解；
**产品形态覆盖以 `qemu-4vm-full` 累积参考场景为准**，它把 4-VM/TDM、IPC、virtio、
SMMU/PCIe 与 console 同时启用来验证组合不退化。批次 6 的中断准入使用独立专项配置
做 ADR-017 INV-7 不变量验证（route A：Linux 占位 + virtio-mmio），不要求把其设备组合
并入 `qemu-4vm-full`。批次 7 的 INV-9 场景复用 `qemu-4vm-virtio.toml` 的设备组合，
INV-10/ADR-018 场景复用 `qemu-4vm-full.toml` 的产品组合；两者均需 aarch64 gdb 投递
真实故障/平台命令，但命令与复位仍走共享 EL2 产品路径。

## 场景选择建议

- 只想确认 hypervisor 能启动：`qemu-4vm-smoke`（无需工件）。
- 验证故障注入：`qemu-4vm-stage2-fault` / `qemu-4vm-nested-el2-fault`（需 aarch64 gdb）。
- 验证交互 console：`qemu-4vm-console`；目标单物理 UART 形态：`qemu-4vm-single-uart`。
- 验证完整组合：`qemu-4vm-full`。

## 运行与日志

```sh
make test SCENARIO=qemu-4vm-smoke
make run SCENARIO=qemu-4vm-console
```

`make test` 的脚本只在断言全部满足时以 0 退出；故障注入场景按元数据期望非零退出（4/5），
并由脚本校验具体证据。首次失败先看脚本打印的日志尾部，再查
`target/test-<scenario>-logs/` 与 [troubleshooting.md](troubleshooting.md)。

## Phase 2 场景/证据边界

Phase 1（批次 0–7）的场景均已登记在 `scenarios.json`；真板累积参考配置、真实安全岛
传输/FTTI/认证、自动恢复策略与 SMMU 失败处置/回退路径属 Phase 2，不在上述场景中冒称
已通过；Phase 2 开始前按 [murus-archive/design/phase2-preflight.md](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md) 核对。
