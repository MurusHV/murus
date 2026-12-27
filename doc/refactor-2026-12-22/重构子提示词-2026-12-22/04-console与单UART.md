<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# 批次 4：console 与单 UART
> 总纲：`../开发机重构提示词-2026-12-22.md`（唯一规范真值，冲突时以总纲为准）。  
依赖：批次 1 完成并确认（入口/场景/配置/脚本命名与 4-VM 重排）；批次 0/1 报告可用。后续：批次 5 最终验收与文档收口；重构主体完成后另有批次 6（INV-7 补齐，见 `06-ASIL-D准入不变量.md`）与批次 7（故障遏制、复位一致性与外部重启接口，见 `07-故障遏制与恢复接口.md`）。  
变更仓库：`murus`（console 配置/核心 mux/platform/脚本/测试/ADR/traceability）、`guests`（`rootfs/init` 交互 tty 等，改动后重建 `../tarball/m3` 工件与校验）；`review` 不修改。
>

## 1. 开工必读与边界
阅读总纲 §1、§2.1、§3.1、§3.2、§6.1、§6.2 第 4/5 项、§6.3、§7、§8，并复核批次 0/1 报告。

本批只负责 **console 真可用性、escape 可配置、交互 tty、单 UART 目标形态验证及对应 ADR/追溯更新**。不修改 IPC 多端点、SMMU 五步语义、CI 两逻辑 job 合并、文档体系整体拆分或新增无关功能。`README.md`/`doc/user/` 的完整拆分与逐条实跑由批次 5 完成；本批完成报告必须给出批次 5 可直接写入的准确事实（命令、退出键、escape 配置与允许范围、`nc` 连接、日志路径、限制），并确保 Makefile/`Plan:`/帮助提示与实现一致。ADR-015/016/007 及 `doc/phase2-preflight.md`、`doc/phase1-audit.md`、`doc/prompt-phase1.md`、`doc/platform-trait-freeze.md` 的追加说明与追溯在本批同步。

## 2. 本批任务
1. **双 UART 语义与完整断言（§3.1 第 1 点）**：
    - UART0 为完整日志通道：EL2 日志 + 所有 VM 带 `[vmname]` 标签输出（含焦点 VM 的镜像行；禁止 guest 伪造标签）；
    - UART1 为交互控制台通道：焦点 VM 原始字节流 + `[murus-console]` 控制消息，非焦点 VM 不向 UART1 输出；
    - `log-only` 时 UART1 只收控制消息、所有 guest 输出带标签进 UART0；escape 前缀 + `p` 只暂停/恢复 UART0 日志中的 guest 行（不影响 EL2 日志与焦点 VM 的 UART1 交互流）；`?`/状态显示各 VM `CONSOLE_DROPPED` RX 丢弃计数；双按 escape 向焦点 guest 发送字面转义字节；escape + `0`/`1..4` 对应 log-only 与四个通用 VM，提示显示通用 VM 名和当前前缀；
    - 按此语义修正测试与文档；`make test SCENARIO=qemu-4vm-console` PASS，补齐 `p` 暂停/恢复、`log-only` 不投递输入、双 escape 字面量、RX 溢出可见性的自动化断言。
2. **QEMU 兼容与退出说明（§3.1 第 2 点）**：`make run SCENARIO=qemu-4vm-console` 的 monitor/chardev 参数必须在 CI 固定 QEMU 10.2.1 与开发机 11.1.3 均工作（按实测选择可移植写法或明确支持版本并同步后续 CI）；删除不实 `Ctrl-C` 退出说明，按实测写明退出按键；为 `make run SCENARIO=qemu-4vm-console` 的 QEMU 参数加启动/退出冒烟测试（pty 或等价方式）。
3. **连接方式改用 **`nc`**（§3.1 第 3 点）**：Makefile 提示、脚本说明、现有用户文档/ADR 中交互连接统一 `nc 127.0.0.1 4444`（端口由 `CONSOLE_PORT` 覆盖）；删除 `socat` 依赖与全部 socat 说明（本批清理现有文件，批次 5 做全仓 grep/门禁）；验证 `nc` 下 escape 焦点 mux、双 escape、backspace 等输入正常，如有行规程/回显差异给 `stty` 可复制说明但不回退 socat；测试脚本用 socket，不依赖 socat。
4. **交互终端（§3.1 第 4 点）**：`guests/rootfs/init` 交互 shell 取得控制终端（如 BusyBox `setsid -c` 或 `cttyhack`），消除 `can't access tty; job control turned off`，验证 Ctrl-C/作业控制可用；改动后重建 guest 工件。
5. **console 覆盖范围（§3.1 第 5 点）**：`qemu-4vm-console` 覆盖 4-VM 基线的通用 VM 交互（至少两个可登录 Linux 占位 VM + `service` 与只读日志 VM 的预期行为；`primacy` 若 stub 为只读日志/机制输出，若 Linux 占位同样不得依赖 SMMU/直通设备）；无单独 3-VM console 配置或“Android shell”遗留说法；同步 ADR-015/016、`doc/phase2-preflight.md`、`doc/phase1-audit.md` 与测试对应关系。
6. `keep_bootcon`**（§3.1 第 6 点）**：确认无保留必要后从生成 DTB bootargs 去掉 `keep_bootcon`（保留 `earlycon`），加“同一 printk 只出现一次”的快速断言；若确需保留，文档说明代价并保持断言口径一致。
7. **escape 前缀可配置全链路（§3.1 第 7 点）**：
    - 配置 `[hypervisor] console_escape`（单字节，默认 `0x01`=Ctrl-A）正式化，支持用户入口覆盖而不改源码（如 `make run SCENARIO=qemu-4vm-console CONSOLE_ESCAPE=0x1d` 及 `make test SCENARIO=... CONSOLE_ESCAPE=0x1d` 或等价机制，接受十六进制/常用控制键名；需重新构建 hypervisor 时 `Plan:` 说明）；`Plan:`/启动提示打印实际前缀字节与按键名；场景配置可显式设其他值；
    - 合法值与校验：只允许非打印控制字节，拒绝 `0x00`、ASCII 可打印字符、CR/LF/TAB/BACKSPACE/ESC/Ctrl-C/Ctrl-D/Ctrl-Z 等终端/行规程/信号键；非法值在配置生成/校验阶段失败并给允许范围与示例；不得引入动态分配或全局可变运行时状态；
    - 核心与提示：`console_help`、`unknown command`、`no such VM`、焦点/状态提示等面向用户输出使用当前配置前缀名称（默认 `Ctrl-A`，自定义如 `Ctrl-]`/`0x1d`）；不得在核心/平台代码、测试脚本或文档把字面 `Ctrl-A` 当作唯一按键；
    - QEMU/终端冲突：`make run SCENARIO=qemu-4vm-console` 的 QEMU monitor/stdio escape（如 `-echr` 或两版本等价 chardev 参数，必须在 QEMU 10.2.1 与 11.1.3 实测）与 EL2 前缀不同按键，或在提示/文档明确区别与调整方法；不得让 QEMU monitor 先吞掉 EL2 mux 前缀；
    - 测试与文档：`test-console.py`、`qemu-4vm-console`、`qemu-4vm-single-uart` 自动化参数化 escape 字节，至少覆盖默认 `0x01` 与非默认值（如 `0x1d`/`0x02`）下的 `0`/`1..n` 焦点、`p` 暂停/恢复、`?` 帮助、双前缀字面量、`log-only` 与输入透传；脚本不得写死 `\x01`；ADR-015 追加说明写清默认 Ctrl-A、换键方法、允许范围及终端/QEMU 冲突注意项（用户文档由批次 5 写入）。
8. **单物理 UART 目标形态（§3.2）**：
    - 提供 4-VM 单 UART 模式配置/入口 `qemu-4vm-single-uart`（`make run/test SCENARIO=qemu-4vm-single-uart`）及自动化测试 `tools/test-single-uart.py`；
    - 语义：仅一个物理 UART 后端（单 chardev），EL2 日志与所有 VM 日志带标签同通道输出；输入 escape mux（可配置前缀，默认 Ctrl-A）同通道工作，焦点只影响输入路由与焦点 VM 输出形态，不改变调度/绑定；焦点 VM 原始流、非焦点带标签行、控制消息 `[murus-console]`、`log-only` 全部带标签；输出路径不得在 timer/调度路径忙等 FIFO；高带宽输出具备静态有界缓冲/丢弃计数（不得堆分配）；
    - 若需扩展 `Platform` trait，只按 `platform-trait-1.1.0` EVOLUTION 追加默认方法并同步 `doc/platform-trait-freeze.md`、ADR、边界检查与需求追踪；若收敛在 `platform-qemu-virt` 接线层（不改 trait），在文档说明如何保证核心逻辑与单/双串口无关；
    - 按 §3.2 追加 ADR-016（双串口仅夹具、单 UART 目标形态、QEMU 工作形态统一 4-VM 通用基线且核心保持任意 VM 数量）与 ADR-007 追加说明（QEMU 产品形态定位），并同步 `doc/architecture-freeze.md`、`doc/phase1-audit.md`、`doc/prompt-phase1.md` 的追踪口径（追加而非篡改历史）；真板生产化内容留 Phase 2，仅保留方向/约束。
9. **复用已有约束**：保持 `Platform` 既有签名/语义（除非按 EVOLUTION 追加）、不把平台细节上移核心、不新增 unsafe/动态分配、不改变调度/TDM/隔离/stage-2 语义；复用批次 1 的场景元数据与脚本公共规则。

## 3. 本批验收与完成报告
必须实际执行并记录输出：

+ `make test SCENARIO=qemu-4vm-console`（默认 escape `0x01` 与非默认 `CONSOLE_ESCAPE=0x1d` 至少各一次）PASS；覆盖双 UART 语义、`p`、`log-only`、双前缀字面量、RX 丢弃可见、控制提示显示当前前缀/通用名、两可登录 Linux VM 交互、交互 shell 无 tty 警告、Ctrl-C/作业控制可用。
+ `make test SCENARIO=qemu-4vm-single-uart`（至少含非默认 escape 用例）PASS，覆盖单通道带标签、焦点/escape、log-only、有界丢弃；`make run SCENARIO=qemu-4vm-console` 的参数/退出冒烟测试通过；在 QEMU 10.2.1 与 11.1.3 上实测记录（若某版本本机不可用，按 §1 第 8 条如实检查并说明 CI/后续验证方式，不得未测宣称通过）。
+ 主机门禁：`make test`、`make check` 中可执行项（fmt/clippy/unsafe/`fp-audit`/边界/追溯/REUSE 等）；escape 硬编码检查与 `socat` 零命中（当前改动范围）；`guests` 工件重建与校验结果。
+ 未复跑项/限制与实际检查证据；QEMU 版本/按键冲突实测结论。

完成报告包含：改动文件；双 UART/单 UART 语义与断言覆盖清单；escape 配置/允许范围/非法值校验/QEMU 冲突实测；实际退出按键与 `nc` 连接说明（供批次 5 文档写入）；交互 tty 修复与验证结果；`keep_bootcon` 处理结论；ADR/AOU/需求/追溯更新；工件重建路径与校验；未复跑项及原因；与总纲/批次 1 的偏差；下一批入口条件。

