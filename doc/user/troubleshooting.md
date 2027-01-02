<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 故障排查

## 缺 guest 工件（需工件场景立即失败）

**现象**：启动前提示缺 `tarball/artifacts/` 工件，或 host `verify-artifacts.py` 结构校验失败。

**处理**：在包含 `murus`/`guests`/`service-vm` 的工作区根执行
`guests/scripts/build-all.sh`。脚本末尾会运行 `guests/scripts/verify-artifacts.py` 的结构校验
并生成 `../tarball/artifacts/SHA256SUMS`；不再以仓库跟踪的锁文件判断。
工件不会被自动重建，也不会检查新鲜度。

## 找不到 QEMU / 版本不符

**处理**：确认 `qemu-system-aarch64` 在 `PATH`（开发机常用 `~/.local/qemu/bin`）并可执行；
`make test` 会按场景元数据检查版本。开发机实测 11.1.3，CI 固定/断言 10.2.1；版本不符时
以 CI 结果为准并记录实际版本，不要凭旧日志断言通过。

## 故障注入场景缺 gdb

`qemu-4vm-stage2-fault` / `qemu-4vm-nested-el2-fault` 需要可用的 aarch64 gdb
（CI 使用 `gdb-multiarch`）。环境缺 gdb 时这些场景不会通过；记录为未复跑项并在具备
gdb 的 CI runner 复跑，不能放宽断言。

## console 连不上 / 端口占用

- 先确认 `make run` 打印的连接端口；默认 4444，可用 `CONSOLE_PORT` 覆盖。
- 用 `stty raw -echo; stty opost onlcr; nc 127.0.0.1 <port>; stty sane`；不要用其他串口转发方案。
  `stty raw -echo` 避免终端行规程吞掉/回显控制字符，`stty opost onlcr` 恢复输出侧 CR/LF 转换
  （只发 LF 的裸机 stub 也需要）；若连接异常中断，手动执行 `stty sane`。
- 焦点切换用 `<prefix><digit>`，暂停用 `<prefix>p`，帮助 `<prefix>?`；
  escape 有效值由配置与 `CONSOLE_ESCAPE` 决定，非法值会直接报错。
- 详见 [console.md](console.md)。

## 超时或测试静默

场景超时由 `scenarios.json` 的 `timeout_s` 与公共 `testlib` 等待函数约束；超时后先看
`target/test-<scenario>-logs/` 的最后输出与脚本打印的日志尾部。超时属失败，不得跳过或
放宽断言；按 [scenarios.md](scenarios.md) 的前置重新确认工件、QEMU 与 gdb。

## 主机门禁失败

`make check` 各门禁独立打印结果；`check-rename.py` 失败会给出类别与首条错误
（角色名/连接方案/escape/配置真值/场景/CI/文档）。`check-docs-commands.py` 校验文档中的
`make` 目标与场景名。可选工具（cargo-deny/cargo-geiger/reuse）未安装时打印 `SKIP`，
以 CI 结果或安装后复跑为准。

## 文档与实现不一致

文档命令/场景名以 `scenarios.json` 和 Makefile 为准；发现漂移先跑
`make check`，再修文档或元数据，不要删除场景或放宽断言来收尾。
