<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# M5 边缘超配测量报告（4 核上 5 vCPU）

本报告记录 M5 固定 4-VM 参考配置的 TDM 边缘超配测量。数字均为 **占位 guest 在 QEMU TCG 下测得**，不代表真板实时性；Phase 2 需用真实 guest 复核。

## 配置与测定方法

- 配置：`crates/platform-qemu-virt/config/m5.toml`。仪表 1 vCPU@pCPU0、ADAS 1 vCPU@pCPU1、服务 VM 1 vCPU@pCPU2、Android Linux 替代 2 vCPU@pCPU3，共 5 vCPU / 4 pCPU。
- pCPU3 TDM：`period_us = 2000`，槽位依次为 Android vCPU0 1000us、vCPU1 1000us，预算之和等于 period，无安全 vCPU 参与。
- 测量：以 `m5-measure.toml`（`tdm_measure = true`）运行，EL2 在每次 TDM 切换时读取 `CNTPCT_EL0`，记录当前槽位预算与自上次定时器重装以来的实际 ticks；使用 `tools/test-m5.py tdm` 解析。QEMU 11.1.3，Darwin x86_64（Apple TCG 主机），`-smp 4 -m 2048`。
- 样本：本次记录共 2460 个 TDM 切换样本（vCPU0 1363、vCPU1 1097）。

## 预算符合性（budget = 1000us）

| vCPU | 样本 | 平均 (us) | p50 (us) | p99 (us) | 最大 (us) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Android vCPU0 | 1363 | 6659 | 6652 | 16494 | 37096 |
| Android vCPU1 | 1097 | 6571 | 6996 | 13762 | 23616 |

- EL2 每次切换都把 `CNTHP_CVAL_EL2` 重装为所选槽位的配置预算；预算在启动配置中静态固定，运行期不修改。
- 实测分配显著大于 1000us：QEMU TCG 的虚拟定时器粒度、MTTCG 主机调度与 guest 关中断区间共同造成，且本配置未启用流水/RT 队列；本机不能据此声称硬实时预算。该偏差在 Phase 2 真板上需重新测量；Phase 1 记录的是机制正确性（槽位选择、预算装载、切换计数）与可观测证据。
- 预算符合性结论：**机制执行（预算装载与 TDM 轮转）通过；QEMU TCG 下实际时间偏差不作为实时性承诺**。

## 抖动分布（实际分配相对预算的超出量）

| vCPU | p50 超出 (us) | p99 超出 (us) | 最大超出 (us) |
| --- | ---: | ---: | ---: |
| Android vCPU0 | 5652 | 15494 | 36096 |
| Android vCPU1 | 5996 | 12762 | 22616 |

上述超出量同时包含 guest 执行与 QEMU 定时器/主机的调度延迟，是 M5「调度延迟/中断延迟」的指示性上界；不作为性能基准结论。vGIC 维护中断与虚拟定时器路径由 `make test-run` 的 `[vgic maint]`/`[timer]` 断言覆盖。

## 退出与注入延迟指示

- **确定性退出延迟**：`m5.toml` + `test-run` 构建，从串口出现 `[Murus] TEST PASS` 到 QEMU 进程退出实测约 **15 ms**（TTY 轮询粒度 2 ms，单次样本）。
- **中断/定时器注入指示**：TDM 样本中「自定时器重装至下一次 EL2 进入」的实测值见上表；vCPU0 p50=6652us、vCPU1 p50=6996us（预算 1000us）。该数字是包含 guest 正常执行的上界，不是纯注入开销；纯注入开销未单独插桩，Phase 2 移出 TCG 后复测。
- **服务 VM 停机故障注入**：由 M3 `make test-m3-sa004` 验证（`virtio write dropped` 与 `guest alive` 日志）；本报告不重复测量其时延。

## 复现

```console
make test-m5          # boot + tdm + test-run
python3 tools/test-m5.py tdm
```

输出位于临时目录的 QEMU 串口日志；`tdm-measure` 行格式为：
`[tdm-measure] core=3 vm=3 vcpu=<n> budget_us=1000 actual_us=<us> ticks=<ticks>`。
