<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Console 与 UART

## 形态

- **双 UART 测试夹具**（`qemu-4vm-console.toml`）：UART0 只出 EL2/带标签日志，
  UART1 是交互 console 通道；QEMU 用 `-serial file:...` + TCP chardev。
  双串口只是测试夹具，不是产品目标形态。
- **单物理 UART 目标形态**（`qemu-4vm-single-uart.toml`）：一个 chardev 承载带标签
  EL2/VM 日志与交互输入，静态有界 TX 环，`-monitor none`。
- **4-VM 通用基线**：`qemu-4vm-console`；`make run` 默认 `qemu-4vm` 为全 stub 冒烟。

目标形态与双串口差异的架构结论见 ADR-016。

## 连接

```sh
make run SCENARIO=qemu-4vm-console
# 另开终端：
stty raw -echo; stty opost onlcr; nc 127.0.0.1 4444; stty sane
```

端口默认 4444，可用 `CONSOLE_PORT=<port>` 覆盖。`stty raw -echo` 关闭本终端的行缓冲、
回显和信号处理，避免 escape 前缀或控制字符被本地终端吞掉；`stty opost onlcr` 单独恢复
输出侧的 CR/LF 转换（`stty raw` 会关闭 `OPOST`），这样只输出 LF 的裸机 stub（如 primacy
心跳）也能回到行首，macOS 下尤其需要。连接结束后用 `stty sane` 恢复终端（若异常中断
连接，可在同一终端手动执行 `stty sane`）。QEMU monitor 在
console 场景使用 stdio（`-echr` 已与 EL2 前缀错开），用 `quit` 退出；不要依赖外部
串口转发工具，连接方案是 `nc`。单 UART 场景的 QEMU monitor 为 `none`。

## 焦点与命令

EL2 的 console 多路复用器接收输入前缀（默认 `Ctrl-A`，可经配置 `console_escape`
或环境 `CONSOLE_ESCAPE` 覆盖为其他字节，例如 `0x1d`/`Ctrl-]`）。在前缀后：

| 输入 | 作用 |
| --- | --- |
| `<prefix>0` | log-only（只看日志，不向任何 guest 注入输入） |
| `<prefix>1` | 焦点切到 `primacy` |
| `<prefix>2` | 焦点切到 `service` |
| `<prefix>3` | 焦点切到 `guest1` |
| `<prefix>4` | 焦点切到 `guest2` |
| `<prefix>p` | 暂停/恢复 guest UART 日志（EL2 日志不受影响） |
| `<prefix>?` | 帮助：当前前缀/名称、焦点、drop 计数 |
| `<prefix><prefix>` | 向当前焦点 guest 原样送出该前缀字节 |

焦点 VM 的输出以原始字节出现在 console；非焦点 VM 输出以带标签形式进入日志。
`/bin/busybox tty` 应显示 `/dev/ttyAMA0`；交互 shell 退出后会 spawn 提示并重启 shell。

## Escape 的配置与真值

- 默认值由配置声明，`CONSOLE_ESCAPE` 只在构建/测试时覆盖；非法值会报错并列出范围。
- 测试统一读取 `testlib.console_escape(item)` 的有效前缀，不硬编码默认字节。
- 双前缀转义可把前缀字面量送入 guest（见上表）。
- `-echr` 只影响 QEMU monitor，不能与 EL2 前缀混淆。

## 日志与退出

- 交互运行：`target/murus-hv-uart.log`（EL2/UART0）与 `target/murus-vm-uart.log`（VM/UART1）。
- 自动 console 场景：`target/test-qemu-4vm-console-logs/` 与
  `target/test-qemu-4vm-single-uart-logs/`。
- 正常退出：双 UART 用 QEMU monitor `quit`；单 UART 由 QEMU 测试脚本结束进程。
- 限制：QEMU 输出只作机制验证；真板的生产日志采集、时间戳与独立缓冲属于 Phase 2。

## 失败后的下一步

见 [troubleshooting.md](troubleshooting.md)：端口占用改 `CONSOLE_PORT`；缺工件先 `build-all.sh`；
焦点/escape 不符先确认配置与 `CONSOLE_ESCAPE` 的有效值。
