<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# 变更记录（CHANGELOG.md）

本文件记录对外可见的变更。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循 [语义化版本](https://semver.org/lang/zh-CN/)。发布流程见 [CONTRIBUTING.md](./CONTRIBUTING.md)。

## [Unreleased]

## [0.3.0] - 2027-01-02

Phase 1 / Phase 1.5 集成发布：覆盖批次 1–7 重构、每角色独立镜像与 staging 镜像源、
SMMU/PCIe、TDM、故障遏制与外部重启接口，并收口 review N-31～N-42 与 console 连接提示。

### Changed (2027-01-02 配套仓库分支治理)

- `CONTRIBUTING.md` 记录配套仓库分支规则：`guests`/`service-vm`/`manifest` 跟随发布节奏，`docs` 的 `main` 只从 `develop` fast-forward，`review` 只保留 `main`；`manifest` 中 `review` 改为 `notdefault`，`docs` 留在默认组。

### Changed (2027-01-02 console 连接提示)

- console 连接命令与 `make run`/`make test` 提示统一为 `stty raw -echo; stty opost onlcr; nc 127.0.0.1 4444; stty sane`：`stty raw` 会关闭输出侧 `OPOST`/`ONLCR`，补上 `stty opost onlcr` 后只输出 LF 的裸机 stub（primacy 心跳）在 macOS 和 Linux 上都能回到行首；同步更新 `README.md`、`doc/user/console.md`、`doc/user/quickstart.md`、`doc/user/troubleshooting.md`。

### Fixed (2027-01-02 第十一轮 review 核实 N-36～N-42)

- FP helper 门控（N-36）：`hv-core/src/arch/fp.rs` 的 `enabled` 由「无 SMMU」改为「本配置存在同 pCPU vCPU 复用（`vcpus>1` 或 TDM）」，两处调用点、模块注释与 `aou-assumptions.md`/`architecture-freeze.md` 声明同步；新增 `murus.fp_test=1` 配置/DTB/cmdline 传递，`qemu-4vm-tdm.toml`、`qemu-4vm-full.toml`、`qemu-4vm-smmu-pcie.toml`、`qemu-4vm-smmu-audit-reject.toml` 在 guest2 运行新的 `murus-fp-test`（两 vCPU 各写不同 `q0–q31`/`FPCR`/`FPSR` 并跨 TDM 切换回读比对），`test-tdm.py`/`test-full.py`/`test-smmu.py` 增加 PASS/FAIL 断言。
- vGIC（N-38）：`ICH_HCR_EL2` 只置 `En`，不再置 `VGrp1DIE`，避免 guest 清 `ICC_IGRPEN1_EL1` 时维护 PPI 风暴；guest `murus-irq` 驱动新增 `MURUS_IRQ_IOC_GROUP1` 禁用/恢复周期，`murus-irq-test` 输出 `[irq] group1 disable state=ok` 并在 `test-irq.py` 的 `qemu-4vm-irq` 与完整场景中断言；反向注入旧位段会卡死超时。
- 镜像头（N-39）：`image::Header` 的 `load_offset`/`entry_offset` 字段改为保留（32–48 字节必须为 0），删除无人使用的 `offsets()` 与 `write_header` 的偏移参数，`wrap_image` 与测试同步；`qemu-4vm-image-reject` 扩展保留字检查并保持正向恢复。
- 静态清理（N-40～N-42）：归档文档中旧 `make test-m3/m4/m5` 等历史命令统一补「历史记录」注记；修正 `guest_id_aa64pfr0_el1`/`CPTR_EL2` 注释并删除位段错误的 `emulate_id_read`；`TEST PASS` 标签由不准确的 `switches` 改为 `rounds`，同步测试断言与场景说明；更新过期 Cargo.toml/注释，`boot_group`/`el2_phys_eoi` 等残留说明与 unsafe 清单收口；`guests` 新增 FP 测试程序并更新构建/校验脚本。
- 验证：`qemu-4vm-full`、`qemu-4vm-smmu-pcie`、`qemu-4vm-smmu-audit-reject`、`qemu-4vm-tdm-smp`、`qemu-4vm-irq`、`qemu-4vm-image-reject` 六场景及 `qemu-4vm`/`qemu-4vm-tdm-deterministic` PASS；`make check` 全绿；N-36 矩阵冲突 3→0，N-37 helper 关闭注入红、N-38 VGrp1DIE 反向注入超时红。

### Fixed (2027-01-02 第十轮 review 核实 N-31～N-35)

- console 测试链路：`tools/console_check.py` 的 `Link` 在 `connect` 探测与 `pump`/`expect` 读到 EOF 时标记 `closed`，`wait_log`/`expect`/`expect_regex` 在 peer 关闭时立即以 `console: peer closed ...` 失败；`connect` 对 QEMU 接受后立即关闭的启动竞态重连一次，持续关闭在数秒内失败，不再耗尽整段超时。`wait_log` 同时接受预生成的日志回调，`text` 超时未命中也带缺失标记与尾部。
- `hv-core` 的 `reset_vm`：SMMU owner（`shim_vm`）重建前校验 shim 与 service Linux 两个镜像，坏镜像返回 `false` 并让外部重启回 `RestartRejected`/`rebuild-failed`（不再出现先装载后退出）；冷启动 `smmu_handle_probe_fault` 的装载失败仍稳定 `exit(2)`。`qemu-4vm-image-reload-reject` 扩展为 guest1 与 SMMU owner 两段反向/恢复校验，并断言整机只 boot 一次。
- staging 元数据机判：`tools/check-rename.py` 校验各配置 `staging` 条目的 `base`/`max_len`/`kind` 与对应 VM/`shim` 配置一致；`tools/scenario.py` 校验 staging 的对齐、长度上下限与 kind 集合。
- 构建脚本与注释：`guests/scripts/build-primacy-stub.sh` 在 `murus/` 内调用 cargo/rustc，工作区根与 `murus/` 两处调用均可用；`murus/README.md`、`guests/README.md` 同步构建调用说明。`murus-config`、`image.rs`、`platform-qemu-virt/build.rs` 的注释更新为 staging 实现后的真实职责与依赖输入。
- 验证：`qemu-4vm-image-reload-reject`、`qemu-4vm-full`、`qemu-4vm-console`（`CONSOLE_ESCAPE=0x1d`）、`qemu-4vm-single-uart`（`CONSOLE_ESCAPE=0x02`）全部 PASS；`check-rename` 正反两向 PASS/FAIL/PASS；console peer 关闭注入均在 0.3 s 内以 `peer closed` 失败。

### Changed (2026-12-31 M9 真板前研契约与证据收口)

- 收口文档：`docs/murus-archive/design/phase2-preflight.md` 新增「真板引导器/分区加载契约」节并追加两项未勾选的真板前置项（启动期校验/拷贝开销实测、staging 常驻占用在完整平台内存图中的 2 GiB/`RAM_SIZE_MIB` 预算复核）；`architecture-decisions.md` ADR-019 追加 2026-12-31 实现说明（staging 布局/字段/错误码、四条装载路径、场景装载元数据、角色产物命名、验收结果）；`aou-assumptions.md` AOU-038–042 补齐 2026-12-31 当前状态；`requirements.md` 追加 E1 对账（无新增需求 ID，保持 95 项 = 26 doctest + 69 书面降级）；`platform-trait-freeze.md`/`architecture-freeze.md` 追加现行确认（`Platform` trait 保持 `platform-trait-1.3.0` 未变更）。
- 复核证据：`make -C murus check` 全绿；QEMU 场景 `qemu-4vm`、`qemu-4vm-full`、`qemu-4vm-vm-restart`、`qemu-4vm-vm-fault-isolation`、`qemu-4vm-image-reject`、`qemu-4vm-image-reload-reject`、`qemu-4vm-staging-hidden`、`qemu-4vm-irq` 复跑通过；hypervisor ELF 290,328 字节（M6 前 12,781,480 字节，约 97.73% 缩减）；QEMU 11.1.3 TCG 下 `qemu-4vm-full` 冷启动 staging 校验 1.26–1.33 s（4 次，CNTPCT 62.5 MHz），仅作参考、非真板结论；真板引导器/保留内存/安全启动链与实测数字保持「真板待验」。详见 `docs/murus-distinct-images/run/06-report.md`。

### Changed (2026-12-31 M8 场景配置全面切换到角色镜像)

- 10 份含 Linux 的配置切换到独立角色镜像：`service`/`guest1`/`guest2` 分别使用 `service-linux.img`/`guest1-linux.img`/`guest2-linux.img`，`primacy` 使用 `primacy-stub.img`；`qemu-4vm.toml` 保持 4 个 stub（`guest-stub.mimg`）。`qemu-4vm-irq` 因 route A 需要可在 guest 内运行 IRQ 自测的 Linux primacy，使用单 vCPU 且带自测载荷的 `guest1-linux.img`（不新增第 5 份角色镜像），该例外在 docs 05 报告中记录。
- `scenarios.json` 的每配置 staging 表与各配置镜像保持一致，`artifact_files` 不再列出兼容共享 `Image`/`guest-linux.img`/`initramfs.cpio.gz`/`rootfs.ext2`；适配层 `testlib._image_path` 对 `artifact_files` 中任意角色镜像解析到 `../tarball/artifacts/`，测试进程默认 rootfs 改用 `rootfs.guest1.ext2`（`test-full`/`test-vm-restart`/`test-image-reload`/`test-smmu`）。
- 测试新增每 VM 角色身份断言（Linux `murus-role: <role>`；primacy stub `primacy` 身份与 `stub alive uptime=` 心跳），覆盖 full、irq、console、single-uart、ipc、virtio、smmu-pcie、service-fault-isolation、tdm、vm-fault-isolation、vm-restart、image-reload；`check-rename.py` 机判角色镜像映射、`qemu-4vm-irq` 例外、禁止旧共享路径及 staging 元数据与配置一致；缺角色镜像时 precheck 清晰失败。
- 文档：`doc/user/scenarios.md` 与 `README.md` 更新角色镜像/irq 例外说明；文档仓库回填实现证据并新增 M8 报告。

### Added / Changed (2026-12-30 按角色独立镜像与日志可观测性)

- 镜像产物：`guests/scripts/build-all.sh` 产出 4 份独立 MURU 包装镜像——kind-3 `service-linux.img`、`guest1-linux.img`、`guest2-linux.img` 与 kind-2 `primacy-stub.img`（来自 `guest-stub`，构建后检查小于 `0x1000`）；兼容 `guest-linux.img`/`Image` 继续保留用于当前场景过渡。角色镜像分别只含该角色的 `/init`、根文件系统和载荷：service 含后端与 service rootfs、不含 guest 测试；guest1/guest2 含 guest 测试与 rootfs、不含 service overlay/后端。
- 角色身份与构建：每个角色镜像及 rootfs 带 `/etc/murus-role`，`/init` 启动时打印 `murus-role: <role>`；`build-rootfs.sh`/`build-initramfs.sh` 按 `compat|service|guest1|guest2` 参数化，`build-kernel.sh` 为每个角色独立嵌入 initramfs 生成 `Image.service`/`Image.guest1`/`Image.guest2`，`verify-artifacts.py` 校验角色标记、交叉角色载荷缺失、各 rootfs 与包装头/CRC/kind，并将边界产物纳入 `SHA256SUMS`（22 个工件 + `SHA256SUMS`）。
- 日志可观测性：`guest-stub` 的 `guest_loop` 基于 `CNTVCT_EL0`/`CNTFRQ_EL0` 每 5 秒经虚拟 PL011 输出 `stub alive uptime=<n>s`（不新增 HVC/EL2 接口，保留 `guest_loop`/`x19`/`stub_print` 语义与镜像小于 `0x1000` 的约束）；guest 内核 defconfig 启用 `CONFIG_PRINTK_TIME=y`，Linux 日志在 VM 标签后带 `[   x.yyyyyy]` 时间戳；`tools/test*.py` 在不弱化原断言的前提下兼容时间戳前缀，并在 `qemu-4vm-full` 校验三台 Linux VM 均有时间戳行。
- 文档：`guests/README.md`、`guests/kernel/README.md`、`service-vm` README/rootfs 说明同步按角色镜像、transitional 共享镜像与 printk 必选项；`doc/user/scenarios.md` 登记角色产物；docs 仓库更新实现证据、AOU-042 与本批报告（本批未新增 Rust 需求 ID，E1 计数不变）。

### Added / Changed (2026-12-30 镜像外置：staging 镜像源与启动期校验)

- `hv-core`：`VmConfig.image` 与 `ShimConfig.image` 从 `&'static [u8]` 改为静态 `image::ImageSource { base, max_len, kind }`（运行时仍无 TOML 解析，INV-3）；`image::validate` 改为从 staging 物理地址校验并返回 `ImageInfo { payload_addr, payload_len, kind }`，`ImageInfo.payload` 不再返回内嵌 slice；新增 `ImageError::KindMismatch`（`0x10B`）与 `ImageError::BeyondStaging`（`0x10C`），保留 `0x101`–`0x10A` 语义；配置校验新增 `ErrorCode::Staging`（`0x02D`）与 `ErrorCode::StagingOverlap`（`0x02E`），拒绝 staging 与 hypervisor ELF、EL2 栈、locked stage-2、VM 分区/UART、virtio、IPC 共享区、MMIO、PCIe 物理窗口及 SMMU 表的重叠，并校验互不重叠、对齐、上限与 RAM 预算。
- 构建：`murus-config` 不再 `fs::read` 或包装 guest 镜像、不再发射 `include_bytes!`/`vm*.mimg`，只生成每 VM 的 staging 布局与期望 kind（保留 DTB 生成）；`crates/platform-qemu-virt/build.rs` 负责包装 `guest-stub`/`smmu-shim`，产物统一位于 `target/murus-images/{guest-stub,smmu-shim}.mimg`，Linux 过渡镜像仍为 `../tarball/artifacts/guest-linux.img`。`platform-qemu-virt/linker.ld` 以 PHDRS 将固定地址的 `.stage2_locked` 池独立为 PT_LOAD 段，避免内核段覆盖 staging 区间，并保留 `0x4F000000` 栈区、`0x4F100000` locked stage-2 与新增的 ELF/staging 边界断言；hypervisor ELF 从 12,781,480 字节降至 290,328 字节。
- 装载：`boot.rs` 以 `validate_staged_image`/`load_staged_image`、`validate_vm_image`/`load_vm_image`、`validate_shim_image`/`load_shim_image` 统一校验与拷贝；冷启动在首个 VM 进入前预校验全部 VM 与 shim，失败整机退出（稳定错误码）；`reset_vm` 重校验目标后再清状态/重载；`smmu_handle_probe_fault` 在 SMMU 锁定与锁定后写探测完成后才装载 service Linux；PSCI `CPU_ON` 二次拉起重新校验 staging，但不覆盖运行中的 VM 内存。`tools/unsafe-inventory.tsv` 登记新增物理内存访问站点。
- 场景：`scenarios.json` 增加每 VM 镜像文件与 staging 映射；`scenario.py`/`testlib.py` 追加 `-device loader,file=<img>,addr=<pa>,force-raw=on`（QEMU 11.1.3 本机验证、CI 10.2.1 以 CI 日志为准），缺镜像在 precheck 清晰失败；新增 `qemu-4vm-image-reject`（缺镜像、<64 字节、坏 magic/version、kind 不匹配、坏 CRC、超 64 MiB、超 staging 上限 8 类整机拒绝并恢复正启动）、`qemu-4vm-image-reload-reject`（GDB 破坏 CRC 后触发 `reset_vm`，`rebuild-failed`，恢复后重载）与 `qemu-4vm-staging-hidden`（GDB 解码全部 stage-2 表池，断言 staging 映射数 0）；接入 `scenarios.json`、CI `qemu-guest-scenarios` 与 `doc/user/scenarios.md`。
- 文档：`README.md`、`doc/user/scenarios.md` 同步镜像外置说明；`docs` 仓库更新 AOU/需求/E1 与追踪报告（见 `docs/murus-distinct-images/run/03-report.md`）。

### Changed (2026-12-28 文档整理：murus/doc 收敛为产品文档)

- `murus/doc` 收敛为 `doc/README.md` + `doc/user/{quickstart,scenarios,console,troubleshooting}.md` 共 5 篇；其余 32 篇非产品文档迁往 docs 仓库 `murus-archive/`（design/audits/research/prompts/refactor-2026-12-22；任务书按 33 篇核算，仓库实际为 32 篇）。
- README 文档地图、CONTRIBUTING、NOTES、`doc/user/*`、`tools/ferrocene-check.sh`、traceability.py 生成说明，以及 Cargo.toml/rust-toolchain.toml/deny.toml/NOTICE/build.rs 注释中的引用改指 docs 新位置；README 新增“作者”章节。
- `tools/check-rename.py` 移除对已迁文档的仓库内断言（ADR-017、refactor 链接、INV-1..10）并清理对应白名单。

### Added / Changed (2026-12-22 重构批次 7：故障遏制、复位一致性与外部重启接口)

- INV-9：lower-EL FIQ/SError 由 `hv_async_handler` 归因当前 VM，记录 VM/核/kind/ESR/FAR/ELR 证据并将整个 VM 置为 halted（全部 vCPU 不调度），发布 `vm-state state=guest-fault`；其它 VM 继续调度，不再 `p.exit(3)`/整机复位；EL2/嵌套异常仍走 INV-6 安全出口；同步 guest fault/test-run 语义未变。QEMU `platform-qemu-virt` 仅为真实 lower-EL FIQ 夹具启用 GICv3 Group0 路由，既有 Group1/中断场景语义未变。
- INV-10：`reset_vm` 清空分区/镜像/DTB 或 shim、descriptor、全部 vCPU 上下文/FP/cntvoff、vGIC 与每 vCPU pending/SGI、console RX/焦点、IPC pending、virtio pending/drop，并复位 SMMU owner 的 `SMMU_LOCKED`/`SMMU_PROBE_DONE`/审计寄存器快照，重载 shim 入口+描述符后重走 program-then-lock 五步（枚举→审计→lock→锁后写 probe `state_unchanged=1`→切 Linux）；SMMU ID 复核对不上时确定性拒绝；新增主机单测覆盖清理/校验。
- ADR-018：合入 `docs/murus-archive/design/architecture-decisions.md`（紧随 ADR-017）——外部安全岛单 VM 重启走 Platform 事件通道而非 guest hypercall；`Platform` trait EVOLUTION 追加带默认实现的 `poll_platform_command`/`publish_vm_state`/`wait_for_idle`（`platform-trait-1.3.0`）；新增静态 `restart_allowlist`（默认空，校验器 `ErrorCode::RestartAllowlist`=0x02C 拒绝未知/重复），`qemu-4vm-full.toml` 仅允许 `service`/`guest1`；EL2 校验动作/目标/允许列表/seq/目标已 halted，非法/陈旧/重复命令确定性拒绝且不影响运行 VM；QEMU 非 guest 映射控制/状态夹具经共享 EL2 路径投递并发布 `[Murus] vm-state ...`/`[Murus] external restart ...`；EL2 不含看门狗/健康策略/自动重启。
- 新增场景 `qemu-4vm-vm-fault-isolation`（复用 `qemu-4vm-virtio.toml`）与 `qemu-4vm-vm-restart`（复用 `qemu-4vm-full.toml`），接入 `scenarios.json`、CI `qemu-guest-scenarios` 与场景文档。
- 文档：`docs/murus-archive/design/architecture-decisions.md`（ADR-017 INV-6/9/10 状态回填 + ADR-018 合入）、`docs/murus-archive/design/platform-trait-freeze.md`（1.3.0）、`docs/murus-archive/design/phase2-preflight.md`（INV-9/10 状态 + 批次 7 收口/Phase 2 残留）、`docs/murus-archive/design/aou-assumptions.md`（AOU-009/EVID-NO-WATCHDOG 更正 + AOU-033..037）、`docs/murus-archive/design/requirements.md`（E1 97 段/26 doctest/71 降级）、`docs/murus-archive/design/architecture-freeze.md`/`docs/murus-archive/audits/phase1-audit.md`/`doc/user/scenarios.md`/README/CI 同步；证据见 `docs/murus-refactor/run/07-report.md`。

### Added / Changed (2026-12-22 重构批次 6：ASIL-D 仪表准入不变量 / ADR-017 INV-7)

- vGIC 中断语义补齐：注入优先级改为读取目标 vCPU 的 guest `GICD_IPRIORITYR`/`GICR_IPRIORITYR0`（未实现位默认 `0xA0`），待注入队列按数值优先级出队并保留显式溢出计数（容量仍为编译期 `MAX_PENDING`，不引入动态分配）；per-vCPU 虚拟中断状态使用静态池；新增只读 `vgic::PendingQueue` 优先级单元测试与 GIC 优先级寄存器单测。
- 通用 SPI 注入：`[[irq]]` 路由按 `vm`/`vcpu` 目标投递并在目标 vCPU 上检查使能，所有配置路由统一记账/掩码/恢复（保留 35..38 INTx 行为）；虚拟 UART 中断使用统一优先级来源（仅核验）。
- 唯一新增 hypercall `HVC #6`：同 VM 跨 vCPU SGI 注入，`x0`=目标 vCPU 索引、`x1`=SGI INTID 0..=15；返回 `0`/INVALID/`NOT_READY`；越界或 INTID>15 返回 INVALID，目标未 live 返回 NOT_READY 且不修改 pending；`HVC #0`–`#5` 语义与 IPC ring 布局未改，不扩大 `MAX_IPC_CHANNELS`。
- 新增 `qemu-4vm-irq` 场景（`crates/platform-qemu-virt/config/qemu-4vm-irq.toml`、`tools/test-irq.py`、`scenarios.json`、CI `qemu-guest-scenarios`）：路线 A 的 4 个 Linux 占位 VM，`guest2` 2 vCPU@pCPU3 静态 TDM，primacy 的 virtio-mmio net/vsock 与 guest2 的 virtio-mmio blk 使用独立 SPI 路由；机判 vGIC 优先级顺序/抢占/EOI、HVC #6 边界负例、guest2 双向 SGI 各恰好处理一次、SPI 48/49 不误投、零溢出，演示顺序不依赖 QEMU TCG 墙钟。
- guest 工件：新增内核 driver `drivers/misc/murus-irq.c`（目标补丁队列 `0002-murus-irq.patch`）与 `murus-irq-test` 测试程序，仅在 `murus.irq_test=1` 时启用；init 在通过 IRQ 断言后触发 virtio-net/virtio-blk I/O 以供宿主观测 SPI 路由；`tarball/m3` 重建并生成 `SHA256SUMS`。
- service-vm：virtio 后端从单一 peer RAM 改为按设备记录 peer 区间，支持同一服务后端服务不同 VM 拥有的多个 virtio-mmio 设备；不改 virtio 寄存器/队列转发语义。
- 文档：ADR-017 回填 INV-7 实现说明与攻击面、AOU-032（HVC #6）、`docs/murus-archive/design/phase2-preflight.md` 将 INV-7 登记为已满足（Phase 1 QEMU 级；INV-9/INV-10 仍待批次 7）、`docs/murus-archive/design/architecture-freeze.md`/`docs/murus-archive/audits/phase1-audit.md`/需求 E1（90 段）与场景文档同步；证据见 `docs/murus-refactor/run/06-report.md`（本机 QEMU 11.1.3；CI 固定 10.2.1 以 CI 日志为准）。

### Added / Changed (2026-12-22 重构批次 5：CI、文档拆分与遗留项收口)

- CI 收敛为两个逻辑 job：`build-and-test`（`make check` + 免工件场景，不检出 sibling、不构建 guest 工件）与 `qemu-guest-scenarios`（一次检出、一次共享 setup、一次 `build-all.sh`，经 `make test` 运行全部需工件场景）；新增共享 composite action `.github/actions/setup`。
- `tools/check-rename.py` 机判检查接入 `make check` 与 `build-and-test`；文档命令校验 `tools/check-docs-commands.py` 覆盖新文档。
- 文档拆分：门户 `README.md`、`doc/README.md`、`doc/user/{quickstart,scenarios,console,troubleshooting}.md`；`CONTRIBUTING`/`NOTES`/`CHANGELOG` 同步；历史证据与需求 ID 保留。
- 新增产品形态累积参考场景 `qemu-4vm-full`（`tools/test-full.py`、`qemu-4vm-full.toml`）并接入 `qemu-guest-scenarios`。
- 遗留项闭合：guest 工件校验改为未提交的 `tarball/m3/SHA256SUMS`；guest RAM `-m` 使用 `RAM_SIZE_MIB` 单一真值；场景超时/静默短路规则统一。
- ADR-017 合入；`docs/murus-archive/design/project-vision.md` 追加 2026-12-24 ASIL-D 更正；ADR-009/010 追加更正；`docs/murus-archive/design/phase2-preflight.md` 登记 INV-1..10（INV-7 待批次 6，INV-9/10 待批次 7）。
- 迁移：旧的 `m3-end-to-end`/`m4-end-to-end` job、单测试脚本/旧 Makefile 目标与 guest 工件锁文件不再作为当前入口；见 `docs/murus-refactor/run/05-report.md` 的旧→新映射。
- 前批遗留缺陷修复：`test-run` 的 4 核切换计数改为各核达到 `TEST_SWITCHES`（12）后停止计数并等待其余核，`TEST PASS (switches = N)` 重新确定（修复此前核间竞态输出 14 导致 `qemu-4vm-smoke` 超时）。

### Added / Changed (2026-12-22 重构批次 4：console 与单 UART)

- 交互 console 统一为 4-VM 通用基线场景 `qemu-4vm-console`：UART0 完整日志（EL2 + 所有 VM 带标签，含焦点镜像），UART1 仅焦点 VM 原始流与 `[murus-console]` 控制消息；补齐 `p` 暂停/恢复、`log-only`、双前缀字面量、`?` 状态（各 VM `rx-dropped` + `tx-dropped`）与伪造标签拒绝的自动化断言。
- `[hypervisor] console_escape` 正式化并支持构建期 `CONSOLE_ESCAPE` 覆盖（默认 `Ctrl-A`/`0x01`，接受 `0x1d`/`Ctrl-]`/`^]` 等）；允许非打印控制字节，拒绝 NUL/可打印/CR/LF/TAB/退格/ESC/Ctrl-C/Ctrl-D/Ctrl-Q/Ctrl-S/Ctrl-Z；`Plan:`/启动日志打印实际前缀；核心提示/帮助/错误文案使用当前前缀与通用 VM 名。
- 交互连接统一 `nc 127.0.0.1 4444`（`CONSOLE_PORT` 覆盖），不再要求额外串口转发工具；`make run SCENARIO=qemu-4vm-console` 改用 `-monitor stdio` + `-echr`（与 EL2 前缀不同），当前终端 monitor 输入 `quit` 退出，删除不实的 `Ctrl-A x`/`Ctrl-C` 退出说明，并增加 monitor 启动/退出冒烟。
- guest 交互 shell 取得控制终端（消除 `can't access tty` 并验证 Ctrl-C/作业控制）；DTB bootargs 移除 `keep_bootcon`（保留 `earlycon`），测试断言同一 printk 只出现一次。
- 新增单物理 UART 目标形态场景 `qemu-4vm-single-uart`：单 chardev 承载 EL2/VM 带标签日志与输入 escape mux，焦点 VM 原始流、非焦点带标签行、`log-only` 全部带标签；新增静态有界 TX 环与非阻塞排空/丢弃计数；`platform-trait-1.2.0` 追加带默认实现的 `console_output_dropped`。双串口仅测试夹具，单 UART 目标形态见 ADR-016，QEMU 产品形态定位见 ADR-007 追加说明与 ADR-015 更正。
- 文档/门禁：README、ADR-015/016/007、`docs/murus-archive/design/architecture-freeze.md`、`docs/murus-archive/design/platform-trait-freeze.md`、`docs/murus-archive/audits/phase1-audit.md`、`docs/murus-archive/design/phase2-preflight.md`、`docs/murus-archive/prompts/prompt-phase1.md`、NOTES 与需求追踪口径同步；证据与限制见 `docs/murus-refactor/run/04-report.md`。

### Added (Phase 1 收尾：交互 console 与 handoff 修复)

- 交互式 Linux VM console：EL2 对 UART1 实现焦点/日志暂停 mux，platform trait 追加 `console_read`/`console_write`/`set_log_paused`/`set_console_focus`（`platform-trait-1.1.0`，全默认实现）；新增 `m3-console.toml`、`make console`、`make test-console` 与 guest 侧 shell 模式，`make run` 使用 QEMU 串口 mux 支持 `Ctrl-A x` 退出。见 ADR-015。
- 文档：README 增加命令语义名/旧别名、QEMU 参考平台定位、里程碑配置矩阵、交互 console 用法、64 行切换日志上限与 M5 独立配置说明；toolchain 补充 clang/musl/CI QEMU；CONTRIBUTING/manifest 记录新仓库 `main` 分支治理；platform trait/architecture/Phase 2 前置清单同步 console、M5 继承偏差与 `main` 治理。

### Fixed (handoff 2026-12-21)

- M4 shim 窗口内 timer IRQ 早退时重新装载 CNTHP，避免 QEMU 10.x 下 `test-m4`/`test-m4-sa003` 因计时器风暴必现失败。
- `tools/traceability.py` 报告头部内嵌的 SPDX 字符串加 `REUSE-IgnoreStart/End`，修复 GitHub REUSE 6.3 将其误判为第二条许可证声明导致 `build-and-test` 失败；同时补 `tools/test-console.py` SPDX 与 unsafe 清单 287 处。
- GitHub run `50803327999`、`50809912101` 的 `build-and-test` 仍在其 REUSE 步骤失败；本机 Python 3.9 只可安装 REUSE 5.1.1，本地通过不能代表 CI 的 6.3.0。CI 6.3.0 会解析 `NOTES.md` 正文中的字面 SPDX 标识；已改写该正文。CI 现改为在临时 venv 中显式安装 `reuse==6.3.0`，失败时输出日志尾，以保证与本地门禁可复现。
- 端到端测试（M3/M4/M5）输出拆分行与阶段提示，避免长时间静默；Makefile 增加语义目标别名并修正 console 焦点说明。


### Added (Linux VM 通用 IPC)

- Linux guest 端点：host 构建期 DTB 生成 `murus,ipc` 节点（channel-id/role/receiver IRQ），新增 built-in platform 驱动 `guests/kernel/driver/murus-ipc.c` 与 UAPI 头文件，暴露 `/dev/murus-ipcN`；sender 经 ioctl 的 `HVC #4` 门铃、receiver 由虚拟 IRQ 唤醒并 ACK。
- 新增 `ipc-linux.toml` 与 `make test-ipc-linux`（ADAS sender → service receiver，`send PASS`/`recv PASS`）；内核目标补丁队列加入 `0001-murus-ipc.patch`、defconfig 启用 `CONFIG_MURUS_IPC=y`；Linux 测试程序进入 musl 工件与 artifact lock；文档见 AOU-031、ADR-014。

### Added (通用 IPC)

- 配置驱动的静态单向 IPC 通道：`[[ipc]]`（name/from/to/base/irq）、8 KiB 共享区、sender/receiver stage-2 映射、`HVC #4` doorbell、per-VM pending 合并与虚拟 IRQ 注入；EL2 不解析 payload。
- `make test-ipc`：bare-metal 双 VM sender/receiver 端到端测试（`ipc sent` / `ipc recv ping`）；host 单测覆盖通道重叠/IRQ 冲突与 pending 合并清除；文档见 ADR-013、AOU-030。

### Changed (Phase 1 收尾)

- M3 virtio 共享页完成“owner 全 trap + 服务 VM mailbox/每队列视图”重构，消除 EL2 feature/queue 语义镜像；M4 host PCIe DMA 经 stage-2 STE 翻译；M5 TDM vCPU 切换使用 EL1 FP helper（AOU-029），EL2 fp-audit 保持 0。unsafe 清单更新为 287 处，host 测试 55 项、doctest 25 项、E1 89 段（25/64）。
- 文档审计同步：README、architecture-freeze、phase1-audit、phase2-preflight、AOU-019/020/029、ADR-004/012 与 CHANGELOG 移除已解决偏差，更新测试/unsafe 计数。

### Changed (Phase 1 M3)

- 服务 VM 用户态统一为 musl 静态运行时：`busybox`、`murus-service`、`vsock-test` 以 aarch64 musl sysroot 构建，替换此前的 glibc 静态替代；工件校验清单、SHA256SUMS 与 CI 构建链同步，CI 安装 aarch64 musl 工具链；M3/M4/M5 端到端回归保持通过。
### Added (Phase 1 M1)

- 声明式 TOML 配置与 `murus-config` host 工具：解析/校验配置、校验 guest 镜像、生成 const 配置快照与 `.mimg` 镜像；默认配置含 3 个 stub VM（instrument/adas/service）。
- 构建期/运行时配置验证器：分区对齐/互不重叠/越界、镜像 magic/版本/类型/对齐/大小/CRC、pCPU 绑定、TDM 预算表、中断路由、virtio/MMIO 区域冲突等稳定错误码；非法配置启动即失败。
- 负向配置夹具（14 个非法 + 1 个合法 3-VM）及 `crates/config-tool/tests/negative_fixtures.rs` 集成测试，纳入 CI。
- 配置驱动的 VM 数/分区/调度器；每 VM 独立虚拟 PL011（MMIO trap 模拟），输出经共享 UART1 后端并带 VM 标签（`-serial stdio -serial file:target/murus-vm-uart.log`）。
- guest 入口描述符（magic/vm_index/counter/ipc/虚拟 UART/stack）；guest-stub 改用虚拟 PL011 输出。
- 定稿 guest 镜像格式（magic/version/alignment/size/CRC-32）；stage-2 4KB Level-3 + 每区间 Device-nGnRnE/权限属性。
- hypervisor 级真实退出路径（PSCI `SYSTEM_OFF`/`SYSTEM_RESET`），semihosting 仅用于 `test-run` 确定性退出。
- FP/SIMD deny-and-hide（`CPTR_EL2.TFP/TZ` + guest `ID_AA64PFR0_EL1` 屏蔽，AOU-013；AOU-007 retired），保持 fp-audit 0 命中。

### Added (Phase 1 M2)

- SMP：`-smp 4` 下逐核 GICR/定时器/vGIC 初始化与每核调度器；默认三 VM 绑定 pCPU 0/1/2，主核经 PSCI `CPU_ON`（SMC64）启动次核。
- guest PSCI 子集（HVC + TSC 捕获 SMC）：VERSION/FEATURES/CPU_ON/AFFINITY_INFO/CPU_OFF/SYSTEM_OFF/SYSTEM_RESET；vCPU0 之外的 CPU_ON 返回明确错误码。
- vTimer：每 VM `CNTVOFF_EL2` 偏移 + `CNTV_CTL/CVAL` 保存/恢复，到期注入虚拟定时器 INTID 27。
- vGICv3：`ICH_HCR_EL2`/`ICH_VMCR_EL2` 初始化、LR 注入（含 EOI 位）、维护 PPI 25 处理与已完成 LR 清理、每 VM 8 项软件溢出队列（`vgic.rs`）。
- guest stub 探测 PSCI（HVC/SMC）、自测 vTimer 并打印 `vtimer`；EL1 向量表与 IRQ 处理；`stub_print` 屏蔽 IRQ 保证按 VM 行原子输出。
- CI 增加 M2 断言：`[vgic maint]`、`core=0/1/2`、每 VM `psci/smc/guest/vtimer`。

### Added (Phase 1 M3)

- Linux guest 启动链：`config-tool/src/dtb.rs` 在主机侧生成 DTB 并作为 const 嵌入；运行时 `fdt.rs` 将 DTB 复制到分区顶部，Linux 以 x0 接收 DTB（不再写入口描述符）；支持 GICv3、虚拟定时器 PPI 27、PL011 与 virtio-mmio 节点。
- GICD/GICR 最小模拟：`vgic_mmio.rs` 为每个 Linux VM 维护分布式/重分发状态，EL2 按 MMIO trap 模拟寄存器访问，Linux 可完成 GICv3 初始化并使用 vGIC。
- virtio-mmio 共享页链：每设备 4 KiB 共享页，owner 只读、服务 VM canonical 可写、alias 只读，全部 Device-nGnRnE；服务 VM 通过 alias 写 `InterruptStatus` 注入 owner IRQ；服务 VM 停机时 owner 写丢弃并允许 status=0 复位（SA-004-2）。
- 服务 VM 后端：静态 `murus-service`，经 `/dev/mem` 映射共享页/peer RAM，提供 blk（ext2/ramdisk）、net（loopback）与 vsock（echo）后端；ADAS Linux 以 virtio-blk rootfs 启动。
- guest 构建链（sibling repos `guests`/`service-vm`）：kernel 6.18.68 + 静态 BusyBox + initramfs + ext2 rootfs + 工件锁；`tools/test-m3.py` 提供 `normal` 与 `sa004` 两种端到端验收；Makefile/CI 增加 `m3-end-to-end` job。
- SA-004 验证：共享页权限/Device 属性的主机静态断言、50 次 net stress、服务 VM 停机 drop、非 owner 越权写 fault；AOU-019..022、ADR-004 M3 实现备注。

### Added (Phase 1 M5)

- 4-VM 参考配置 `crates/platform-qemu-virt/config/m5.toml`：仪表/ADAS/服务 VM 绑定 pCPU0–2，Android Linux 替代 VM 以 2 vCPU@pCPU3 运行，形成 5 vCPU / 4 pCPU 超配；`m5-measure.toml` 打开 TDM 测量。
- 多 vCPU：`Vm` 持有每 vCPU 的 `GuestContext` 与 halted 位图；`VmId` 增加 `vmid`；PSCI `CPU_ON`/`AFFINITY_INFO`/`CPU_OFF` 支持次级 vCPU；`VMPIDR`、GICR 帧与 DT CPU 节点按 vCPU 展开。
- TDM 调度：`Scheduler` 支持每 pCPU 的静态槽位表（vm/vcpu/budget），按槽位选择 vCPU 并以预算重装 CNTHP；`tdm_measure` 输出 `[tdm-measure]` 样本。
- 测量与验收：`tools/test-m5.py`（boot/tdm/test-run）、`make test-m5`、`docs/murus-archive/design/m5-tdm-report.md`；QEMU TCG 下 3713 个样本的预算/抖动数据（仅指示性）。
- 平台契约冻结：`docs/murus-archive/design/platform-trait-freeze.md`（`platform-trait-1.0.0`）、`tools/check-platform-boundary.py`；需求追踪 `tools/traceability.py` + `docs/murus-archive/design/traceability-report.md`（89 项，25 doctest / 64 书面豁免）。
- 文档：AOU-027/028、NOTES §8、架构定型声明、requirements E1 更新为 89 段（25 doctest/64 降级）、CI 增加 traceability/platform-boundary 与 M5 验收步骤、夜间触发。
### Added (Phase 1 M4)

- QEMU SMMUv3 平台：`-M virt,virtualization=on,gic-version=3,iommu=smmuv3` 配置 `crates/platform-qemu-virt/config/m4.toml`（service/ADAS/instrument 三 VM；服务 VM 宿主 `virtio-blk-pci`/`virtio-net-pci`/`virtio-serial-pci` + Unix chardev，全部位于 SMMUv3 之后）；config schema 新增 `pcie`/`smmu`/`shim` 段与对应校验、错误码。
- 服务 VM 两阶段启动：新增 `crates/smmu-shim`（no_std、无堆、单线程、IRQ 屏蔽）；构建期静态流表（64 项：service host SID 为 stage-2 STE，其余 abort，S2TTB 固定到 locked stage-2 root）随镜像加载，shim 编程后经 `HVC #2` 通知 EL2；EL2 全量审计（64 个流表项、21 个寄存器、只读 ID 快照与组合哈希）→ 锁定（切到 locked stage-2：PCIe ECAM/32/64-bit MMIO/IO 映射、SMMU MMIO `Access::None`，`TLBI`+`DSB/ISB`）→ shim 实测一次 SMMU 写触发 fault 并确认寄存器不变 → 切换 Linux；`HVC #3` 报告 shim 失败；审计失败拒绝锁定并保持 Linux 不进入（SA-003-1）。
- QEMU 宿主 PCIe 设备与 guest DT：Linux service DT 增加 `pcie@10000000` 节点（ECAM 0x4010000000、32-bit MMIO 0x10000000、IO 0x3eff0000、64-bit CPU 地址经 IPA 别名 0x0e0000000；3 个 ranges、7 cells/window）；guest DT 不包含 SMMU 节点/iommu-map；stage-2 输出地址提升为 40-bit（`VTCR_EL2.PS=0b010`）；host legacy INTx 映射 SPI 35..38。
- 测试/CI：`tools/test-m4.py normal|sa003`、`make test-m4`/`test-m4-sa003`、CI `m4-end-to-end` job；断言五步记录、锁定后写 fault、shim→Linux 顺序、service Linux PCIe 枚举与 virtio-pci 绑定、host virtio-blk 出 `[vda]`，SA-003 注入时审计失败且不进入 Linux。
- 宿主数据面：service VM `murus-service` 接入 host ext2 块设备、socket netdev 与 Unix chardev（vsock 宿主桥），补齐 virtio-net/blk feature、控制队列与配置 MAC；`make test-m4` 验证 ADAS net/vsock 端到端及 rootfs 挂载。
- 文档：AOU-023..026、ADR-003 M4 实现备注、NOTES §8；E1 计数更新为 89 段（25 doctest + 64 降级）；unsafe 清单更新为 238 处（集合相等）。

### Changed

- 移除 Phase 0 的固定 `VM0/VM1` 分区常量与 `MemoryLayout` 校验；QEMU `make build` 仅交叉编译运行时 crates（host 配置工具不参与裸机构建）。
- `test-inject` 脚本从默认配置解析首个 VM 的 `ram_base`，并使用软件断点以兼容本机 QEMU gdbstub。
- 文档：README、NOTES、requirements E1 表、AoU（AOU-004/005/007/011 更新 + AOU-013）同步 M1 状态；M2 更新 README/NOTES、requirements E1 计数（21 doctest/57 降级/78 段）、AoU（AOU-004 retired；新增 AOU-014..018）；M3 更新 README/NOTES/ADR-004/AoU（AOU-013 retired；新增 AOU-019..022），requirements E1 计数更新为 21 doctest/60 降级/81 段；M5 更新 E1 为 25 doctest/64 降级/89 段。
- 文档：README、NOTES、requirements E1 表、AoU（AOU-004/005/007/011 更新 + AOU-013）同步 M1 状态；M2 更新 README/NOTES、requirements E1 计数（21 doctest/57 降级/78 段）、AoU（AOU-004 retired；新增 AOU-014..018）；M3 更新 README/NOTES/ADR-004/AoU（AOU-013 retired；新增 AOU-019..022），requirements E1 计数更新为 21 doctest/60 降级/81 段；M4 更新 README/NOTES/ADR-003/AoU（新增 AOU-023..026），requirements E1 计数更新为 25 doctest/64 降级/89 段。
- M3 的 EL2 virtio 共享页已改为“owner 全 trap + 服务 VM mailbox/队列视图”实现，原 feature/queue 镜像偏差消除（ADR-004、AOU-020）；M5 TDM 的 vCPU 分时增加 EL1 FP helper（AOU-029），M4 保持静态 1:1 直接放行；M4 host PCIe SID 已启用 stage-2 STE（固定 locked stage-2 root）。服务 VM 后端故障恢复仍以停机 drop 为主。

### Fixed

- 最终门禁修复：SMMU 审计寄存器初始化改为 `MaybeUninit` + volatile 写，`fp-audit` 恢复 0 命中；新增 `expected_registers_into` 并补齐 unsafe 清单（238 处）；同步 README/NOTES/CHANGELOG 的主机测试、E1 与 unsafe 计数。
- M4 宿主数据面收尾：补 `CONFIG_PACKET`、host net/vsock 后端、virtio feature/控制队列（MAC/MTU/FLUSH/CONFIG_WCE/DISCARD/WRITE_ZEROS）与 `test-m4` 的 host backend 断言；修复 host SPI INTx 的 `ICENABLER` 禁用/维护重装，使 service Linux 在 QEMU 下稳定启动。
- 主机 clippy：`stage2.rs` 使用 `is_multiple_of`。
- unsafe 清单补齐 M1/M2/M3/M4 新增落点（238 处，与源码集合相等）；新增 `smmu.rs`、shim 编排与 IRQ 路由的 unsafe 落点论证。
- 修复 vGIC 维护中断：LR 必须带 EOI 位（bit 41），维护处理需清除已完成 LR，避免 level 中断风暴。
- 修复 PSCI/guest 启动：SMC 捕获时推进 ELR 4 字节；guest stub 镜像保持在 `0x1000` 以下，避免覆盖计数器页。
- 嵌套 EL2 trap 策略闭环：EL2 自身异常向量不重置栈、每核 `EL2_NESTING` 深度检测，嵌套异常确定性打印并退出 5；新增 `make test-inject-nested` 维护中断路径故障注入回归（AOU-017 从已知缺口更新为已实现，unsafe 清单增至 160 处）。

## [0.2.1] - 2026-12-16

CI 修复版本：确保集成测试门禁稳定通过，不涉及 hypervisor 行为变更。

### Fixed

- 修复 CI 中 awk 断言脚本因注释里的撇号提前结束程序，导致集成输出断言失败。
- REUSE 门禁升级到 `fsfe/reuse-action@v6`，识别 `REUSE.toml` 并正确处理 `Cargo.lock`；
  同时在扫描前清理构建/测试步骤留下的未跟踪文件。

## [0.2.0] - 2026-12-03

Phase 0 收口：在 `v0.1.0` 骨架之上补齐故障隔离、运行时可观测性与工程质量门禁，并修正首轮 review 指出的
stage-2 语义问题。

### Added

- 故障隔离：guest 触发同步异常时按分区终止该 VM 并继续调度；`test-run` 模式下打印
  `TEST FAIL (vm halted = <bitmap>)` 并以退出码 4 结束，全部 VM 终止时以退出码 5 结束。
- `make test-inject`：用 gdb 破坏 VM0 的计数器基址，断言 stage-2 fault 被隔离（退出码 4）。
- 未知 hypercall 立即数返回错误值（`u64::MAX`）而不终止整机；hypercall ABI 四要素写入模块文档。
- 每次切换都重装 `CNTHP_CVAL_EL2`（绝对到期），并在 `[switch]` 行输出 `cntpct` 与
  `reload=<before>..<after>`。
- 启动期 `MemoryLayout::validate()` 布局校验；QEMU `-m` 由 `tools/ram_mib.sh` 从
  `RAM_SIZE_MIB` 单一真值派生。
- 工程质量门禁：clippy（交叉/主机）、doctest、`cargo deny`、REUSE 合规、unsafe 落点清单
  集合相等（`tools/unsafe_sites.py` + `tools/unsafe-inventory.tsv` + `tools/unsafe_check.py`）、
  `cargo geiger` 的 `forbids_unsafe` 硬门。
- 文档：`docs/murus-archive/design/requirements.md` §6 示例覆盖表、AoU 边界说明、git-flow 发布流程。

### Changed

- stage-2 描述符 `MemAttr[3:0]` 改为 Arm DDI 0487 Table D8-96 的**直接编码**
  （RAM = `0b1111` Normal WB、MMIO = `0b0000` Device-nGnRnE）；不再配置 `MAIR_EL2`，
  `VTCR_EL2.DS` 保持 0。
- stage-2 执行禁止位改为 `bit[54]`（cortex-a72 无 FEAT_XNX，`bit[53]` 为 RES0）。
- stage-2 构建器改为两级 walk（L1 → L2），并拒绝跨 1 GiB 边界的非对齐分区。
- 调度器分离「选择」与「计数」：`pick_next_live()` 只选不计数，`record_switch()` 在真正切换时
  计数（自切换不再累加）。
- `guest-stub` 的 `_start` 从 `global_asm!` 移到 `crates/guest-stub/src/entry.s`，Rust 侧启用
  `#![forbid(unsafe_code)]`。

### Fixed

- GICD_CTLR 使能位错误（把 `EnableGrp1NS` 当成 bit0），导致 `CNTHP` 中断永不投递。
- `VBAR_EL2` 安装缺 `:lo12:` 重定位（向量表未页对齐时跳到页首）。
- GICR 的 SGI 寄存器偏移双重累加（访问到未映射的 VLPI 帧）。
- stage-2 `S2AP` 编码错误（读写应为 `0b11`，原值 `0b00` = 禁止访问）。
- `VTCR_EL2.SL0` 编码（4KB 颗粒下 `0b01` 才表示「从 Level 1 开始」）。
- 非 EL2 自检分支在栈指针建立前调用函数，导致报错路径自身崩溃。
- panic / early-abort 退化为超时（改为 semihosting 真实退出码 1 / 2）。
- 向量表未实现入口的 `b .` 死循环（改为显式防御路径，lower-EL 例外按分区隔离）。

## [0.1.0] - 2026-11-26

### Added

- Phase 0 骨架：EL2 启动自检、静态分区双 VM、stage-2 页表构建器、GICv3（物理侧）+
  `CNTHP` 时间片轮转、`ERET`/`hvc` 上下文切换、IPC 布局常量、`fp-audit` FP/SIMD 静态审计。
