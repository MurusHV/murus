<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 需求编号规范与文档约定（requirements.md）

本文档定义 Murus 的**需求管理规范**：需求如何编号、如何以 doc-comment 承载、如何随代码演进。这是认证证据链（certification evidence chain）的骨架——需求与代码同生命周期管理，靠编译器强制（`missing_docs` lint + doctest）保证不脱节。

> 设计借鉴 Ferrocene 认证库的模式：需求以 doc-comment 形式内嵌在源码中，随代码一起评审、一起版本化。

## 1. 需求编号规范

**需求 ID = 模块路径**（编译器保证唯一，无需人工编号）。

* 模块级需求 = 该模块的模块 doc-comment（`//!`）。
* 函数级需求 = 该函数的 doc-comment（`///`）。
* 常量/类型/结构体字段级需求 = 其 doc-comment。

需求 ID 示例（对应源码路径）：

| 需求 ID | 承载位置 | 含义 |
| --- | --- | --- |
| `murus_hv_core::stage2` | `crates/hv-core/src/stage2.rs` 模块 doc-comment | stage-2 页表构建的模块级需求 |
| `murus_hv_core::stage2::Stage2Builder::build` | 该函数的 doc-comment | stage-2 构建函数的函数级需求 |
| `murus_hv_core::partition::Access` | 该类型的 doc-comment | 分区访问权限编码需求 |

编号优势：

* **零人工分配成本**：`rustdoc` 的模块路径天然唯一、稳定；
* **可 grep / 可追溯**：需求 ID 就是源码坐标，`cargo doc` 生成的需求列表与代码一一对应；
* **变更即审计**：需求随代码在 git 中同 PR 演进，历史即证据。

## 2. doc-comment 需求模板

每个承载需求的 doc-comment **必须**包含以下四要素（缺一 `missing_docs` 之外还要靠 review 与 doctest 兜底）：

```rust
/// <一句话行为描述>。
///
/// # Behavior
/// <输入 → 输出的可观察行为；边界条件；对系统状态的影响>
///
/// # Examples
/// ```
/// <doctest：可编译、可运行的示例，主机侧 `cargo test --doc` 会执行>
/// ```
///
/// # Safety（unsafe 函数必填）
/// <调用方必须满足的前置条件；违反会导致什么后果>
///
/// # Panics
/// <何种输入会 panic；或明确写「不 panic」>
pub fn ...
```

> 段名一律英文（rustdoc 只识别英文节名：`# Examples`／`# Safety`／`# Panics` 等），正文可用中文。中文节名与单数形式均不合规（§6.3 的 grep 只认英文复数）。

要点：

* **行为描述**：写「做什么」，不写「怎么实现」（实现细节放普通注释，不进需求）；
* **示例（doctest）**：示例既说明行为、又是回归测试——`cargo test --doc` 在 CI 强制执行；
* **安全说明**：`unsafe fn` 必须有 `# Safety` 段（rustdoc/clippy 只识别英文段名），说明调用契约（前置条件 + 违反后果）；
* **panic 说明**：`# Panic` 段声明 panic 条件，或声明「不 panic」。

## 3. 需求状态机

每条需求经历三个状态，且**永不删除**（变更历史即审计证据）：

```
draft ──(PR 合并)──▶ approved ──(需求变更)──▶ retired
```

* **draft**：PR 中的新需求/修改中的需求，尚未合入 `develop`/`main`；
* **approved**：随 PR 合并进入 `develop` 即 approved；所有已合并代码中的 doc-comment 默认都是 approved；
* **retired**：需求变更时，旧需求（旧 doc-comment 内容）**标记 retired 后保留其历史**，新需求重新进入 draft → approved。

状态在 git 历史中天然记录：

* 「旧需求 retired」= 修改该 doc-comment 的 commit，其 diff 即「旧需求 → 新需求」的完整变更证据；
* 任何需求的历史都可通过 `git log -p -- <模块路径>` 追溯，无需额外的状态表。

## 4. 文档变更管理约定

* **文档与代码同 PR 变更**：改动函数签名、行为、unsafe 契约的 PR，必须同步更新对应 doc-comment；CI 的 `missing_docs` + doctest 使「改了代码忘改文档」直接编译失败。
* **需求变更流程**：旧需求内容在原 doc-comment 位置被替换（历史保留在 git），新内容重新评审、随 PR 重新 approved；不允许把需求挪到别处「另起炉灶」——需求 ID（模块路径）本身不变，变的是其内容历史。
* **changelog 规范**：
    * 顶层 `CHANGELOG.md`（Phase 1 引入，Phase 0 以 Conventional Commits 的提交历史充当 changelog）；
    * 每个 release 记录：新增/变更/退役的需求 ID 集合 + 对应 PR 链接；
    * 语义化版本：`main` 分支的 tag 号即 release 号（见 [`CONTRIBUTING.md`](../CONTRIBUTING.md) 分支模型）。

## 5. 与 CI 的挂钩

* `#![deny(missing_docs)]`：所有公开项必须有 doc-comment，否则交叉编译失败；
* `cargo test --doc`：所有 doc-comment 中的示例必须可运行且通过；
* `tools/fp-audit.sh`：反汇编硬门禁（与需求 `murus_hv_core::arch` 的「hypervisor 不碰 FP/SIMD」对应）；
* `tools/traceability.py --check`：需求 ID→doctest/书面豁免追踪，未覆盖即失败（M5 交付）；
* `tools/check-platform-boundary.py`：platform 反向依赖静态检查（ADR-002 冻结）。

## 6. `# Examples` 覆盖表（E1）

每个 `pub` 项的二选一：**doctest**（可运行 `# Examples`）或**书面降级**（明确写不提供示例的理由）。下表是全覆盖对账，新增/删除 pub 项时必须同步更新。段名一律英文（rustdoc 只识别英文节名），正文可用中文。

### 6.1 doctest 覆盖（23 项，`cargo test --doc` 强制执行）

| 需求 ID（模块路径） | 状态 |
| --- | --- |
| `murus_hv_core::vm::VmId::{vmid, next, index, from_index}` | doctest |
| `murus_hv_core::vm::GuestContext::new_entry` | doctest |
| `murus_hv_core::partition::Partition`（struct） | doctest |
| `murus_hv_core::partition::Access::s2ap_bits` | doctest |
| `murus_hv_core::partition::Partition::{is_2m_aligned, counter_addr, ipc_addr, code_addr, guest_stack_addr}` | doctest |
| `murus_hv_core::scheduler::Scheduler::{new, new_bound, new_bound_tdm, current, current_vcpu, has_vms, switches, rounds, pick_next_live, record_switch, should_exit}` | doctest |
| `murus_hv_core::scheduler::Scheduler::{new, new_bound, current, has_vms, switches, rounds, pick_next_live, record_switch, should_exit}` | doctest |
| `murus_hv_core::smmu::fnv1a64` | doctest |
| `murus_hv_core::smmu::expected_word0` | doctest |

### 6.2 书面降级（63 项）

理由分两类，均已在各函数的 doc-comment `# Examples` 段内写明：

**AArch64 内联汇编 / MMIO / EL2 入口与永不返回路径**（38 项）：`arch::sysregs`（13）、`arch::vectors::install`（1）、`arch::context::{save_sysregs, restore_sysregs, restore_and_eret}`（3）、`arch::boot`（2）、`boot::run`（1）、`gic::{init, init_core, ack, eoi}`（4）、`timer`（3）、`uart`（8）、`platform_qemu_virt` 的 `semihosting_exit`（1）与平台入口/辅助（2）—— 均含 `mrs`/`msr`/`hlt`/MMIO 访问或为 EL2 入口，仅在 AArch64 EL2 有效，由 `make test-run`（QEMU）覆盖。

**配置 / 镜像 / stage-2 / 工具与平台新增项**（25 项）：`hv-core::config`（13，含 M4 的 `PcieDevice`/`PcieConfig`/`SmmuConfig`/`ShimConfig` 等 3 段降级说明）、`image`（5）、`stage2`（2）、`murus-config` 的加载/生成函数（5）—— 以 `# Examples` 内的书面降级说明覆盖（配置/镜像由 host 单测与 CI 负向夹具覆盖，平台生成由 QEMU 集成测试覆盖）。

合计 23（fn doctest）＋60（降级）＝83 个 `# Examples` 段；其中缩进 4 的有 23 个 doctest + 10 个降级，列 0 的有 50 个降级。
合计 23（fn doctest）＋63（降级）＝86 个 `# Examples` 段；其中缩进 4 的有 21 个 doctest + 10 个降级，列 0 的有 2 个 doctest + 53 个降级。

### 6.3 对账口径（机器可判）

`# Examples` 段分两种缩进：模块级/自由函数与 `extern "C"` 声明在列 0（`/// # Examples`），`impl` 块内的方法缩进 4 格（`    /// # Examples`）。三条 grep 命令的输出必须与下面的构成逐项相等（`cargo test --doc -- --list` 另行验证 doctest 数为 21）：

```console
$ grep -rh '/// # Examples' crates --include='*.rs' | wc -l       # 83
83
$ grep -rh '^/// # Examples' crates --include='*.rs' | wc -l      # 50（列 0）
50
$ grep -rh '^    /// # Examples' crates --include='*.rs' | wc -l  # 33（缩进 4）
33
$ grep -rh '/// # Examples' crates --include='*.rs' | wc -l       # 86
86
$ grep -rh '^/// # Examples' crates --include='*.rs' | wc -l      # 55（列 0）
55
$ grep -rh '^    /// # Examples' crates --include='*.rs' | wc -l  # 31（缩进 4）
31
$ cargo test --doc -- --list | grep -c ': test'                   # 23
23
```

构成：

```text
83 = 50（列 0：50 个书面降级）
   + 33（缩进 4：23 个 fn doctest + 10 个书面降级）
   = 23 个 doctest + 60 个降级
```

`cargo test --doc --workspace` 另行验证 23 个 doctest 可运行（23 个 fn）。

### 6.4 自动化需求追踪

`python3 tools/traceability.py --report doc/traceability-report.md --check` 从带 `# Examples` 的公共项生成需求清单，验证每项被 doctest 或书面豁免覆盖；`doc/traceability-report.md` 为当前报告，CI 在构建后执行 `--check`。
86 = 55（列 0：2 个 fn doctest + 53 个书面降级）
   + 31（缩进 4：21 个 fn doctest + 10 个书面降级）
   = 23 个 doctest + 63 个降级
```

`cargo test --doc --workspace` 另行验证 23 个 doctest 可运行（23 个 fn）。
