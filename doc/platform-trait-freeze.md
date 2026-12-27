<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Platform trait 冻结记录（platform-trait-1.3.0）

**冻结版本**：`platform-trait-1.3.0`（Phase 1 末首次冻结 1.0.0，2026-12-20；2026-12-21 追加交互 console 能力；2026-12-26 追加 console 输出丢弃计数查询；2026-12-27 追加外部单 VM 重启平台事件通道与 VM 状态发布）。依据 ADR-002：platform crate 只通过 hv-core 公开的最小 trait 集与配置类型交互，不得反向依赖核心内部类型。

## Stable 契约

以下签名与语义在 Phase 1 之后保持兼容；EVOLUTION 项允许在不改变既有签名/语义前提下追加默认方法或新枚举变体（平台实现必须处理）。

```rust
pub enum El2Irq {
    Timer,
    Maintenance,
    Spi(u32),
    Spurious,
}

pub trait Platform {
    fn puts(&self, s: &str);
    fn putc(&self, b: u8);
    fn config(&self) -> &'static crate::config::Config;
    fn vm_uart_putc(&self, vm_index: usize, byte: u8);
    fn init_interrupts(&self);
    fn init_core_interrupts(&self, core: usize);
    fn start_secondary(&self, core: usize, entry: u64) -> i64;
    fn on_el2_irq(&self) -> El2Irq;
    fn gic_enable_spi(&self, intid: u32, core: usize) {}
    fn gic_disable_spi(&self, intid: u32) {}
    fn console_read(&self) -> Option<u8> { None }
    fn console_write(&self, s: &str) { self.puts(s); }
    fn set_log_paused(&self, _paused: bool) {}
    fn set_console_focus(&self, _focus: u8) {}
    fn console_output_dropped(&self) -> u64 { 0 }
    fn timer_reload(&self) -> (u64, u64);
    fn timer_reload_us(&self, micros: u32) -> (u64, u64) { ... } // 默认回退 timer_reload
    fn read_cntpct(&self) -> u64;
    fn counter_freq(&self) -> u64 { 0 }                           // 默认不可用
    fn poll_platform_command(&self) -> Option<crate::lifecycle::PlatformCommand> { None }
    fn publish_vm_state(&self, _event: crate::lifecycle::VmStateEvent) {}
    fn wait_for_idle(&self) { /* WFI */ }
    fn exit(&self, status: u64) -> !;
}
```

| 方法 | 语义 | 调用上下文 |
| --- | --- | --- |
| `puts` / `putc` | 轮询写平台控制台，不依赖中断。 | EL2，任意阶段；由核心日志锁串行化。 |
| `config` | 返回构建期生成的 `'static Config`。 | EL2，任意阶段；只读。 |
| `vm_uart_putc` | 将 guest 虚拟 PL011 的一个字节交给平台共享后端（平台负责 VM 标签格式）。 | EL2，MMIO trap 路径；不得阻塞等待 FIFO。 |
| `init_interrupts` | 初始化 CPU0 的 GIC 分发器/重分发器、EL2 物理定时器。 | CPU0 启动，在 EL2 系统寄存器配置之后、VM 启动之前。 |
| `init_core_interrupts` | 初始化指定核的 GICR/CPU interface 与 CNTHP。 | 每个 secondary 核启动后（及 CPU0 可行时）。 |
| `start_secondary` | 通过平台 PSCI conduit 启动 secondary 到 `entry`，返回 PSCI 状态。 | 仅 CPU0 启动阶段。 |
| `on_el2_irq` | 确认并 EOI 一次 EL2 物理 IRQ，分类返回；M4 的 `Spi(u32)` 用于宿主 PCIe INTx 路由。 | EL2 IRQ 入口；不允许调用会再次进入同一中断路径的阻塞操作。 |
| `gic_enable_spi` / `gic_disable_spi` | 宿主 PCIe INTx 转发时临时停用/在 guest EOI 后恢复物理 SPI；默认实现为空。`Spi(u32)` 处理路径先 EOI 物理中断并 disable 物理 SPI，再注入虚拟中断；维护中断按已完成的虚拟 INTID 恢复对应 SPI。 | EL2 IRQ 入口/维护中断；不得改变 guest 可见的 vGIC 状态。 |
| `console_read` | 非阻塞读取交互 console 后端的一个输入字节；默认 `None`，不影响纯测试平台。 | EL2 定时器/调度窗口轮询；不得阻塞或睡眠。 |
| `console_write` | 向交互 console 后端写 mux/控制消息；默认回退 `puts`。 | EL2 控制台状态机；不得改变 guest 可见状态。 |
| `set_log_paused` | 暂停/恢复虚拟 UART 日志路由；默认无操作。 | EL2 console 输入处理。 |
| `set_console_focus` | 选择路由焦点：0=仅日志，N=VM N-1；默认无操作。 | EL2 console 输入处理；不改变调度或 VM 绑定。 |
| `console_output_dropped` | 返回平台有界 console 输出队列累计丢弃字节数；默认 `0`；QEMU 单 UART 静态 TX 环覆盖（ADR-016）。 | EL2 console 状态查询（`?`）；不得阻塞。 |
| `timer_reload` | 重装 EL2 物理定时器 1ms，返回重装前后 `CNTPCT_EL0`。 | 每次切换上下文末尾（ERET 之前）。 |
| `timer_reload_us` | 以配置的 TDM 预算重装定时器；默认回退 1ms。 | M5 TDM 切换末尾；核心在重装前已选定槽位。 |
| `read_cntpct` | 读取物理计数器，用于 CNTVOFF 与切换观测。 | EL2 任意阶段。 |
| `counter_freq` | 返回 `CNTFRQ_EL0` 频率；0 表示不可用。 | M5 测量/换算；不要求平台硬编码。 |
| `poll_platform_command` | 非阻塞读取平台事件通道的一条外部单 VM 命令（`PlatformCommand { action, target_vm, seq }`）；默认无通道返回 `None`。平台只搬运原始字段，动作/目标/静态 allowlist/seq/目标状态由 EL2 `evaluate_command` 校验；不得映射进入任何 guest stage-2。 | EL2 定时器与空闲安全点有界轮询；不得阻塞、忙等或睡眠。 |
| `publish_vm_state` | 将 VM 生命周期状态（`VmStateEvent { vm, state, reason, seq }`）写入平台可读状态通道；默认空操作。QEMU 夹具写入非 guest 映射的静态状态区，EL2 同时输出 `[Murus] vm-state ...` 日志；状态区不得映射进入任何 guest stage-2。 | EL2 状态变化点（启动/故障/停机/外部重启受理/完成/失败）；有界、无分配。 |
| `wait_for_idle` | 无可运行 VM 时的等待原语；默认单次 `WFI`。平台事件通道为内存轮询时可覆盖为有界等待；核心每次返回后重新轮询命令通道，以受理已停机 VM 的外部重启。 | EL2 空闲循环；不得忙等。 |
| `exit` | 生产形态走 PSCI SYSTEM_OFF/RESET；`test-run` 走 semihosting。 | 致命错误或确定性测试退出；永不返回。 |

## 允许演化（EVOLUTION）

1. 新增带默认实现的 trait 方法（旧平台无需改动）。
2. 新增 `El2Irq` 变体；已有 `Timer`/`Maintenance`/`Spurious` 语义不变；平台必须显式处理新变体。
3. `config::Config` 只能追加带默认值的字段；构建期生成器与平台同时更新。
4. 1.1.0/1.2.0 的 console 方法全部带默认实现，旧平台无需改动；交互 console 是**可选平台能力**，纯测试平台保持无输出/无输入语义。
5. 1.3.0 的 `poll_platform_command`/`publish_vm_state`/`wait_for_idle` 全部带默认实现，旧平台无需改动；外部单 VM 重启是**可选平台能力**，默认平台不接收命令、不发布状态。`crate::lifecycle::{PlatformCommand, VmStateEvent}` 是 `hv-core` 公开的平台-核心契约类型，平台 crate 允许引用（见 ADR-018）。

不兼容变更必须提升主版本（`platform-trait-2.0.0`）并在 ADR/CHANGELOG 记录。

## 反向依赖检查

CI 执行：

```console
python3 tools/check-platform-boundary.py
```

检查范围：`crates/platform-qemu-virt/src` 与 `crates/smmu-shim/src` 中所有 `murus_hv_core::<root>` 引用；仅允许冻结根 `Platform`、`El2Irq`、`config`、`boot`（核心入口 `boot::run`），以及 1.3.0 的 `lifecycle` 契约类型（`PlatformCommand`/`VmStateEvent`）。`hv-core` 其余公共模块视为核心内部，平台不得引用。检查通过即作为 ADR-002 的静态断言证据。

## Changelog

- `platform-trait-1.0.0`（2026-12-20）：Phase 1 首次冻结；包含 M2 SMP/vGIC、M3 virtio/DTB、M4 `El2Irq::Spi` 与物理 SPI 转发握手（`gic_enable_spi`/`gic_disable_spi`）、M5 TDM 计时接口。
- `platform-trait-1.1.0`（2026-12-21）：追加 `console_read`/`console_write`/`set_log_paused`/`set_console_focus` 四个带默认实现的交互 console 方法；不改变既有方法/枚举语义，见 ADR-015。
- `platform-trait-1.2.0`（2026-12-26）：追加 `console_output_dropped`（默认返回 `0`），使单物理 UART 的静态有界 TX 环丢弃计数可被 EL2 状态查询；不改变既有方法/枚举语义，见 ADR-016。
- `platform-trait-1.3.0`（2026-12-27）：追加 `poll_platform_command`（默认 `None`）、`publish_vm_state`（默认空）、`wait_for_idle`（默认 `WFI`）三个带默认实现的方法，接入外部安全岛单 VM 重启平台事件通道与 VM 状态发布；不改变既有方法/枚举语义，见 ADR-018。
