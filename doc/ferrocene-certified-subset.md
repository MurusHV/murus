<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Ferrocene 认证子集接口查找指南
> 本文档描述：在使用普通 Rust 编译器（非 Ferrocene）进行编码时，如何判断一个 Rust 接口（语言特性或标准库 API）是否属于 Ferrocene 经过认证（qualified）的子集。
>
> 所有证据均来自本地 Ferrocene 源码仓库（26.11 系列发布分支 `release/1.99`，锁定 Rust 1.99.x）。**项目编码基线推荐 Ferrocene 26.11.0（Rust 1.99）**，应以该发布分支的认证清单为准，而非 main（rolling）主干快照（见第 2 节）。
>
> 本文档在 Phase 0 开发中的落地要求（锁定 rustc 1.99.1、文档骨架等）见 [prompt-phase0.md](./prompt-phase0.md)。
>
> **路径约定**：本文所有本地路径均相对工作区根（本机为 `/Users/aningsk/work/Hypervisor`）。Ferrocene 仓库位于 `ferrocene/`，其产品目录在 `ferrocene/ferrocene/`，故本地文档路径写作 `ferrocene/ferrocene/doc/...`；而 `ferrocene/compiler/...`、`ferrocene/src/version` 等位于仓库根一层（`compiler/`、`src/` 直接挂在 `ferrocene/` 下，不用再多一层 `ferrocene/`）。在 GitHub 上浏览 `ferrocene/ferrocene` 仓库时，同一路径写作 `ferrocene/doc/...`（少一层，见 §2.4 第 2 条）。

## 1. 背景与两层定义
Ferrocene 的"认证接口"分两个层次定义，查找方法不同：

| 层次 | 认证对象 | 仓库中的权威来源 |
| --- | --- | --- |
| 语言层 | Rust 语言特性（表达式、类型系统、unsafe、宏、FFI、内联汇编等） | `ferrocene/ferrocene/doc/specification/src/*.rst`（Ferrocene Language Specification，FLS） |
| 标准库层 | 标准库 API 符号（函数、方法、trait impl） | `ferrocene/ferrocene/doc/symbol-report.csv`（机器可读白名单）；构建后的 Certified Standard Library API docs 为最终权威 |


## 2. 发布版本与 Rust 版本对应
### 2.1 版本号规则与发布节奏
+ Ferrocene 版本号 = 发布年月（如 `26.11` = 2026 年 11 月），每年发布 4 次（2、5、8、11 月）。
+ **每个发布版锁定一个上游 Rust 稳定版本**。认证材料（FLS、白名单、qualification material）与该版本绑定，编译时 rustc 与库版本必须匹配（Safety Manual 约束 CORE_CSTR_0040），不可跨版本混用。
+ Ferrocene 发布分支按上游 Rust 版本命名（如 26.11 系列 = `release/1.99`），分支的 `src/version` 即锁定的 Rust 版本号。
+ 规律：Ferrocene 约滞后上游 Rust 1~2 个版本（认证周期所致）。

### 2.2 对照表
以下数据来自仓库 `ferrocene/ferrocene/doc/release-notes/src/`：

| Ferrocene 版本 | 发布分支 / 锁定 Rust 版本 | 认证里程碑 |
| --- | --- | --- |
| 24.05.0 | release/1.76（1.76） |  |
| 24.08.0 | release/1.79（1.79） |  |
| 24.11.0 | release/1.81（1.81） | 医疗器械 IEC 62304 认证 |
| 25.02.0 | release/1.83（1.83） |  |
| 25.05.0 | release/1.86（1.86） |  |
| 25.08.0 | release/1.88（1.88） | core 子集认证进入实验预览（未认证） |
| 25.11.0 | release/1.90（1.90） | **首个 IEC 61508 SIL 2 认证 core 库子集** |
| 26.02.0 | release/1.92（1.92） | **core 子集获 ISO 26262 ASIL B（SIL2 大幅扩展）；新增合格目标 `aarch64-a53-none`、`thumbv7em-m4-none-eabihf`** |
| 26.05.0 | release/1.95（1.95） | **上述两个专用目标退休，改用 `aarch64-unknown-none` + `-C target-cpu=cortex-a53`、`thumbv7em-none-eabihf` + `-C target-cpu=cortex-m4`；新增合格目标（含 aarch64-rhivos2）** |
| 26.08.0 | release/1.97（1.97.1） | flip-link 工具纳入质量管理 |
| **26.11.0** | **release/1.99（1.99.1）** | **alloc 子集加入认证库（须自带经认证 allocator）；EN 50716 铁路认证；仅 LLVM 后端、外部 linker 须支持 `-fuse-ld`** |
| rolling（main 主干） | 1.101.0-dev | 27.02 开发版，认证材料为开发态快照 |


对应关系判定依据：各 `release/<Rust版本>` 分支的 `src/version` 与 `ferrocene/ferrocene/doc/release-notes/src/` 中最新的发布说明（如 release/1.99 上 `src/version = 1.99.1` 且最新发布说明为 `26.11.0.rst`）。24.05.0~25.05.0 的锁定版本同时有发布说明文字直接佐证（"inclusion of Rust X.Y"）。

### 2.3 推荐基线：26.11.0
1. 截至 2026-11-24 的最新完整发布版；编码基线向上对齐，未来订阅时拿到的一定是 26.11 或更新版本，白名单只会扩大，不会与已写代码冲突。CI 中锁定具体版本，不依赖"最新"。
2. `alloc` 子集首次进入认证库（本版公开语义为 `alloc`/`realloc`/`dealloc` 三个基础函数，白名单另含 `realloc_nonnull`/`dealloc_nonnull` 两个变体，且**用户必须自带经认证的 allocator**）。但 ADR-005 已裁决：**Murus 核心禁用 alloc**（全部内存静态分配/池化，简化 TCB 并避免认证 allocator 与 CORE_CSTR_0070 的额外证据义务）；服务 VM 与 Linux guest 可用 alloc（不在认证核心内）。若未来核心确实需要 alloc，再引入 26.11 alloc 子集并补"认证 allocator + CORE_CSTR_0070 证据"。
3. `#[ferrocene::prevalidated]` 扩展到模块/trait/impl 块，并新增 `#[ferrocene::requires_validation]`，将来自证接口时标记负担更小。
4. core 子集 SIL 2 认证自 25.11.0 起已具备，26.11.0 在此基础上新增 `slice::as_chunks_mut` 等符号。

若倾向"被审计时间最长、最保守"的版本，25.11.0（Rust 1.90）是 core 库认证首发版，但缺少 alloc，后续升级需重审，不推荐作为新代码基线。

### 2.4 获取指定发布版的认证清单
发布分支按上游 Rust 版本命名（26.11 系列 = `release/1.99`）。获取方法：

1. **检出发布分支**（推荐）：

```bash
cd ferrocene
git checkout origin/release/1.99   # 26.11 系列发布分支，锁定 Rust 1.99.x
git tag 26.11                      # 可选：本地打 tag
```

验证：`cat src/version` 应为 `1.99.x`，`ferrocene/version` 不再指向 rolling（二者均相对 `ferrocene/` 仓库根，即工作区下的 `ferrocene/src/version` 与 `ferrocene/ferrocene/version`）。

2. **GitHub 网页版**：按 `release/<Rust 版本>` 分支浏览 `ferrocene/ferrocene` 仓库，查看对应快照的 `ferrocene/doc/symbol-report.csv` 与 `ferrocene/doc/specification/src/`。
3. **官方渲染文档**：`https://public-docs.ferrocene.dev/<版本>/...`（订阅后可获得数字签名版本，用于认证提交）。

**反面教训**：不要在 main（rolling 主干）上按 release-notes 文件历史找提交——那只是"同步发布说明"的中间提交，`src/version` 仍是开发版本号（如 1.101.0），且白名单与发布分支有 100+ 行差异。以哪种方式获取不重要，关键是**白名单版本必须与迁移时使用的 Ferrocene 工具链版本一致**。

## 3. 标准库 API：查询 symbol-report.csv
### 3.1 白名单文件
+ 路径：`ferrocene/ferrocene/doc/symbol-report.csv`
+ 格式：每行一个认证符号的完整路径，无表头（release/1.99 快照共 8957 行）
+ 行格式有两种：
    - 自由函数/关联函数：`core::sync::atomic::atomic_max`
    - trait 实现方法：`<&T as core::convert::AsRef<U>>::as_ref`（含泛型实例化）

该文件被库认证文档直接引用：`ferrocene/ferrocene/doc/core-certification/src/safety-report/subset.rst`。

### 3.2 查询步骤
1. 在源码中确定待查接口的完整路径（IDE 的 go-to-definition 可给出全限定名）。
2. 在 `symbol-report.csv` 中精确匹配该路径：

```bash
grep -x 'core::option::Option::<T>::unwrap' ferrocene/ferrocene/doc/symbol-report.csv
```

> 注意：泛型类型上的关联函数必须带 turbofish（如 `core::option::Option::<T>::unwrap`）；简写 `core::option::Option::unwrap` 匹配不到（实测无输出）。

3. 若待查接口是某个类型的 trait 方法（如 `Vec::<T>::clone`），需按 `<Type as Trait>::method` 形式查询，并注意泛型实例化可能有多种形式（`<&T as ...>`、`<&mut T as ...>` 等均为独立条目）。
4. **白名单中没有，即不在认证子集内。** 若确需使用，需自行证明该接口在本项目使用上下文中的安全性（Safety Manual 允许，但证据责任在项目侧）。

### 3.3 当前认证范围边界（26.11.0 基线）
+ **已认证**：`core`（白名单主体）；`alloc` 子集共 8 个符号——5 个基础分配函数（`alloc::alloc::{alloc, realloc, dealloc, realloc_nonnull, dealloc_nonnull}`）+ 3 个 `alloc::vec::Vec` 的 `*::precondition_check` 内部函数。release-notes 将其概述为 "only the basic alloc, realloc and dealloc functions"；以 `symbol-report.csv` 实际清单为准。**alloc 子集的使用前提：用户必须自带经认证的 allocator（CORE_CSTR_0070 规定其正确性由项目验证）；release-notes 未标 alloc 子集的认证等级，不得默认 ASIL D，需按 Ferrocene 证书/安全计划确认**。
+ **不在认证范围**：`std`（Safety Plan 原文："`std` is currently out of scope of the certification"）。项目采用 `no_std` 路线，天然避开该限制。
+ 认证范围定义见 `ferrocene/ferrocene/doc/core-certification/src/safety-plan/scope.rst`（认证库 = `core` + `alloc`；认证标准 = ISO 26262 SEooC、IEC 61508 Route 3S、EN 50716）。注：该目录在 26.11 系列中名为 `core-certification`，main 主干已改名为 `library-certification`。

### 3.4 认证主机与目标范围（26.11.0）
+ **唯一合格主机**：`x86_64-unknown-linux-gnu`。Intel Mac（`x86_64-apple-darwin`）自 25.08 起不再提供认证二进制；macOS 仅 `aarch64-apple-darwin` 为 Quality managed（非认证）。**认证构建必须在 x86_64 Linux 上完成**（CI runner / Linux 容器 / 虚拟机）。
+ **合格目标**（26.11）：`aarch64-unknown-none`、`armv7r-none-eabihf`、`thumbv7em-none-eabi(hf)`、`thumbv8m.main-none-eabi(hf)`、`x86_64-unknown-linux-gnu`。其中 `aarch64-unknown-none` 的认证库为 `core` + `alloc`；`x86_64-unknown-linux-gnu` 未认证 `std`/`test`（`proc_macro` 为 Qualified）。
+ **软浮点变体不合格**：`aarch64-unknown-none-softfloat` 不在 Ferrocene 支持列表；仅 `aarch64r82-unknown-none-softfloat`、`aarch64v8r-unknown-none-softfloat` 出现在 target-names.toml 且仍未认证。Hypervisor 基线必须用 `aarch64-unknown-none`（hard-float）。
+ **`-C target-cpu` 约束**：默认不设（= generic ARMv8-A）即认证配置；仅允许 `cortex-a53`（26.05 起以 `aarch64-unknown-none` + `-C target-cpu=cortex-a53` 取代已退休的专用目标 `aarch64-a53-none`）。RK3588S 的 A76/A55 核必须保持 generic 基线（不设 target-cpu）；用 v9 核时需核 RES1/ID 寄存器与 AArch32 可选性。

### 3.5 客户机 FP/SIMD 与 fp-audit
+ **核心（EL2）自身禁用 FP/SIMD/SVE**：只要 hypervisor 一条 FP/SIMD 指令都不执行，客户机的浮点寄存器（V0–V31、FPCR、FPSR）在"陷入 EL2 → 返回客户机"期间天然保持，无需在 trap 路径上保存/恢复。`CPTR_EL2.TFP` 只 trap EL0/EL1 的 FP/SIMD 访问，**管不到 EL2 自己**，因此只能靠静态审计保证 hypervisor 不碰浮点。
+ **门禁**：`tools/fp-audit.sh` 反汇编审计最终 ELF，三条判定——`f*` 助记符、操作数含 q/d/s/h/v/z/p 寄存器、`msr`/`mrs` 读写 `fpcr`/`fpsr`；退出码 0 = 干净，1 = 命中，2 = 用法/找不到文件。
+ **客户机 FP 状态是 Hypervisor 的职责**：Phase 0 的 guest stub 不使用 FP，故不保存；Phase 1 接 Linux/Android guest 时，须在上下文切换中保存/恢复 FPCR/FPSR/V0–V31（或用 `CPTR_EL2.TFP` 策略），并确保不谎报 ID 寄存器、按需屏蔽 SVE。

## 4. 语言特性：查询 FLS
### 4.1 规范位置
+ `ferrocene/ferrocene/doc/specification/src/`：22 个章节 + 6 个附录，每章一个 `.rst` 文件。
+ 章节覆盖：词法元素、items、类型与 trait、模式、表达式、值、语句、函数、关联项、实现、泛型、属性、名字解析、所有权与析构、异常与错误、并发、程序结构与编译、unsafe、宏、FFI、内联汇编等。
+ 每条规则有唯一 ID（如 `fls_3xvm61x0t251`），可通过 `ferrocene/tools/traceability-matrix` 追溯至编译器测试。

### 4.2 查询步骤
1. 判断待查特性属于哪一章节（如 `unsafe` 相关 → `unsafety.rst`；内联汇编 → `inline-assembly.rst`）。
2. 在该章节中搜索对应概念：

```bash
grep -rn 'naked_asm' ferrocene/ferrocene/doc/specification/src/inline-assembly.rst
```

3. **FLS 中出现且给出合法性规则（Legality Rules）的，即为认证的语言接口。** FLS 覆盖的语言构造与 Rust Reference 同源，未稳定（unstable）的语言特性一律不在认证范围内（Safety Manual 约束 CORE_CSTR_0030：禁止使用实验性 API）。

## 5. 认证接口的配套使用约束
仅接口在子集内还不够，Safety Manual 对用户代码有硬性约束（`ferrocene/ferrocene/doc/safety-manual/src/core/constraints.rst`），用普通 rustc 同样必须遵守：

| 约束 ID | 要求 |
| --- | --- |
| CORE_CSTR_0010 | 只使用认证子集 |
| CORE_CSTR_0020 | 必须 `-C panic=abort` |
| CORE_CSTR_0030 | 禁止实验性（unstable）API |
| CORE_CSTR_0040 | rustc 与认证库版本必须匹配 |
| CORE_CSTR_0050 | `core::arch` 全部函数与 `core::hint::spin_loop` 为架构相关代码，正确性由项目自证 |
| CORE_CSTR_0060 | 宏展开生成的代码由用户验证正确性 |
| CORE_CSTR_0070 | 自定义全局 allocator 的正确性由项目验证 |
| CORE_CSTR_0080 | 必须静态链接（`-C prefer-dynamic=no`） |


## 6. 普通 rustc 下的实践注意事项
1. **锁定 rustc 版本为 1.99.x**：编码基线 Ferrocene 26.11.0 对应 Rust 1.99.x，开发机编译器必须是同一系列（推荐 1.99.1，与 `release/1.99` 分支的 `src/version=1.99.1` 一致）。判断标准：`rustc --version` 输出 `1.99.x`。不能依赖"当前恰好是 1.99.1"——稳定通道会浮动升级（如 1.100.0 已发布），一旦更新就偏离基线。固定方法：在仓库根目录放置 `rust-toolchain.toml`：

```toml
[toolchain]
channel = "1.99.1"
```

随 git 分发后，任何开发机 clone 仓库即自动使用锁定的 1.99.1。另可在 Cargo.toml 声明 `rust-version = "1.99"` 作为 MSRV 契约（互补，不自动切换）。官方 1.99.x 与 Ferrocene 26.11 是不同二进制（官方版无认证补丁），但语言特性与标准库接口一致，这正是"普通 rustc 开发、Ferrocene 编译"策略可行的前提。

2. **普通 rustc 下没有子集自动检查**：合规检查依赖 `ferrocene::unvalidated` lint，这是 Ferrocene 对 rustc 的补丁（实现在 `ferrocene/compiler/rustc_lint/src/ferrocene/mod.rs`），普通 rustc 没有该 lint，配套的 `#[ferrocene::prevalidated]` 属性也不可用。因此编码期间只能靠人工对照白名单自律；换用 Ferrocene 后由 `tools/ferrocene-check.sh` 做两态检查（见 §7）。
3. **换用 Ferrocene 时需验证**：迁移后应在每个 crate 根启用 `#![warn(ferrocene::unvalidated)]` 并以 `-D warnings` 编译；若有告警，说明编码期间使用了子集外的接口，需按 Safety Manual 指引处理（预验证、自证或改写）。
4. **版本对应关系**：子集随版本演进，迁移时使用的 Ferrocene 版本决定白名单版本；应以该发行分支（如 `release/1.99`）对应的 `symbol-report.csv` 和 FLS 为准，而非 main（rolling）主干快照。
5. **编译通过 ≠ 安全合规**：Ferrocene 工具链的认证背书是"工具链正确翻译代码"（编译器不会引入系统性错误），配合 lint 只能证明"代码只用认证子集"。项目本身的功能安全仍需 SEooC 证据链（需求、设计、测试、覆盖率）支撑。
6. **26.11 链接约束**：26.11 只允许 LLVM 后端；外部 linker 必须支持 `-fuse-ld=...`（此前该 flag 被静默丢弃，现在不支持即报错）——影响自定义链接脚本、macOS 开发机与 CI 链接器选择。约定：认证构建使用 rust-lld 或支持 `-fuse-ld` 的外部 linker；CI 在 x86_64 Linux 上验证；macOS 不作为认证构建环境。

## 7. 两态构建：普通 rustc 开发 + Ferrocene 认证检查
所谓"两态构建"指：开发态用官方 rustc 1.99.1（无认证补丁，但语言/库接口一致），认证检查态用 Ferrocene 26.11.x（订阅版二进制）。二者是不同二进制，但代码只用认证子集时结果一致。

1. **crate 根标注**：每个 crate 根放 `#![cfg_attr(ferrocene, deny(warnings))]` 与 `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]`；自定义 cfg `ferrocene` 由该 crate 的 `build.rs` 试编译探测后自动打开（模板 `lab/hello-aarch64/build.rs`）。
2. **认证检查统一走 `tools/ferrocene-check.sh`**：探测编译器（非 Ferrocene 退出码 3）→ 拒绝 softfloat 目标（退出码 4）→ 用 `cargo metadata` 检查每个 crate 根有 `deny(ferrocene::unvalidated)`（漏配退出码 5）→ 设 `FERROCENE_REQUIRED=1` 后执行 cargo。**不要用 `RUSTFLAGS` 传 `--cfg ferrocene`**：它会整体覆盖 `.cargo/config.toml` 的 target rustflags，丢掉 `-Tlinker.ld`（实测链接期 `undefined symbol: __stack_top`）。
3. **本项目的 Ferrocene 策略（不订阅，保持 Ferrocene-ready）**：Murus 自身**不订阅** Ferrocene 编译器，认证检查也不进入项目自身 CI（认证构建只能在 x86_64 Linux 主机 + 订阅版二进制，见 §3.4；本机 Intel Mac 无法跑）。但代码全程只用认证子集，并保留上面的 crate 根标注 + `build.rs` 探测机制，因此**任何持有订阅的采纳者拿到代码，即可用 Ferrocene 直接编译并通过子集检查**——这是“随时可被认证”，而非“本项目自己认证”。`tools/ferrocene-check.sh` 保留给订阅者自检；项目侧只跑普通 rustc 与 `tools/fp-audit.sh`。
