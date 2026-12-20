<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Phase 1 完成度审计（对照 `doc/prompt-phase1.md`）

审计日期：2026-12-20。范围为 M1–M5 及 prompt 中的横切要求。结论分三等：
**完成**、**完成但有已记录偏差**、**未满足**。

| 里程碑 | 结论 | 主要证据 | 偏差 / 未满足项 |
|---|---|---|---|
| M1 配置/镜像/FP/UART/关机 | 完成但有偏差 | `make test-run`、`make test-inject`（CI）、负向配置 fixtures、`make test-m3` 中使用同一配置链 | 最终代码采用 M3 的 AOU-019：guest FP/SIMD 在静态 1:1 绑定下直接放行；M1 要求的每 VM FP 上下文保存/恢复或 TFP 懒保存未在最终代码中实现。原因是 `fp-audit` 要求 EL2 不执行任何 FP/SIMD，无法在 EL2 保存 V0–V31/FPCR/FPSR；M1 时曾采用 AOU-013 deny-and-hide，M3 因 Linux guest 需要 FP 而 retired。 |
| M2 SMP/vGIC/vTimer | 完成 | `make test-run`（4 核）、PSCI/vTimer/vGIC/维护中断断言、`test-inject-nested` 在 CI 配置 | 本机 `test-inject` 受 aarch64 gdb 的 Python 3.14 动态库缺失影响未复跑；CI 已配置该路径。 |
| M3 Linux guest + virtio + 服务 VM | 完成但有偏差 | `make test-m3`、`test-m3-sa004`、musl BusyBox/服务 daemon/vsock-test 工件、host 生成 DTB | EL2 仍镜像 `DeviceFeaturesSel`/`QueueSel`、feature words 与每队列 shadow（`crates/hv-core/src/virtio.rs`）；prompt/ADR-004 要求“核心不解析 feature/queue 语义，语义全部在服务 VM”。该偏差记录于 ADR-004 实现状态与 AOU-020，未形成读写旁路。 |
| M4 SMMU program-then-lock + host PCIe | 完成 | `make test-m4`（host blk/net/vsock 数据面）、`test-m4-sa003`、锁定 stage-2 STE、全量流表/寄存器审计、锁定后 SMMU MMIO fault | QEMU 11.1.3 smmuv3 模型为功能子集；Phase 2 真板需重新枚举别名/EL3/power/clock/reset 通道（已在 AOU/ADR 记录）。 |
| M5 4-VM/TDM/测量/trait 冻结/跟踪矩阵 | 完成 | `make test-m5`、`make test-m5-tdm`、`make test-m5-tdm-report`、`tools/trace-requirements.py`、`platform-trait-freeze.md`、`architecture-freeze.md`、`m5-tdm-report.md` | TDM 测量为 QEMU TCG 指示性数据，不代表真板时延；prompt 已允许。 |

## 横切门禁（2026-12-20 最终代码）

- `cargo fmt --all --check`、`cargo clippy`（host + bare-metal runtime）、`cargo test --workspace --exclude murus-platform-qemu-virt`、`cargo test --doc --workspace`：通过。
- `make fp-audit`：0 命中；`make unsafe-check`：集合一致（239 处）。
- `python3 tools/check-platform-boundary.py`：通过；`tools/trace-requirements.py` 无非豁免未覆盖段。
- `python3 -m reuse lint`：通过。
- 端到端：`test-run`、`test-m3`、`test-m3-sa004`、`test-m4`、`test-m4-sa003`、`test-m5`、`test-m5-tdm` 均通过。
- 未推送远端；`murus`、`guests`、`service-vm` 均在本地 `develop` 提交。

## 仍待处理

1. M1 FP 上下文要求与 `fp-audit` 的硬约束冲突。实现完整保存/恢复需要允许 EL2 执行 FP/SIMD，或放宽 fp-audit；当前用静态 1:1 绑定与 AOU-019 记录缓解。
2. M3 的 EL2 feature/queue 语义镜像未下沉到服务 VM；`test-m3` 只验证功能与 SA-004，不检查该实现边界。
3. 本机 `make test-inject` 因 gdb 动态库缺失未复跑；需在 CI/干净 Linux 环境确认。
