<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 依赖与许可证清单（Phase 1 M1）

运行时 crate（`murus-hv-core`、`murus-platform-qemu-virt`、`murus-guest-stub`）**零第三方依赖**：构建期配置由 host 工具 `murus-config` 解析/验证/生成，运行时只接收生成后的 const 数据与镜像字节。

`murus-config` 是 host 构建依赖（`platform-qemu-virt` 的 `build-dependencies`，也用于 `cargo test -p murus-config`），其传递依赖全部锁定在 `Cargo.lock`，来源均为 crates.io，许可证均在 `deny.toml` 白名单（Apache-2.0 / MIT）内：

| crate | 版本 | 许可证 | 来源 |
| --- | --- | --- | --- |
| serde | 1.0.229 | MIT OR Apache-2.0 | crates.io |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | crates.io |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | crates.io |
| serde_spanned | 0.6.9 | MIT OR Apache-2.0 | crates.io |
| toml | 0.8.23 | MIT OR Apache-2.0 | crates.io |
| toml_datetime | 0.6.11 | MIT OR Apache-2.0 | crates.io |
| toml_edit | 0.22.27 | MIT OR Apache-2.0 | crates.io |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | crates.io |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | crates.io |
| equivalent | 1.0.3 | MIT OR Apache-2.0 | crates.io |
| memchr | 2.8.3 | MIT OR Unlicense | crates.io |
| winnow | 0.7.15 | MIT | crates.io |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | crates.io |
| quote | 1.0.47 | MIT OR Apache-2.0 | crates.io |
| syn | 3.0.10 | MIT OR Apache-2.0 | crates.io |
| unicode-ident | 1.0.27 | MIT OR Apache-2.0 | crates.io |

门禁：`cargo deny check licenses bans sources` 通过（advisories 需联网刷新 advisory DB，CI 以 `cargo-deny-action` 执行全量检查）。
