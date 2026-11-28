<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 贡献指南（CONTRIBUTING.md）

本文件规定 Murus 的**分支模型**、提交与代码约定。核心原则：认证证据链必须与代码同生命周期管理，因此「文档义务」由编译器强制（`missing_docs` lint + doctest），任何破坏文档与代码一致性的改动会在 CI 直接失败。

## 分支模型（git-flow）

本仓库采用经典的 [git-flow 分支模型](https://nvie.com/posts/a-successful-git-branching-model/)（nvie, "A successful Git branching model"），以两条长期分支 + 三类临时分支组织开发：

### 长期分支

| 分支 | 角色 | 规则 |
| --- | --- | --- |
| `main` | 生产就绪（release-ready）分支 | 只接受 `release/*` 与 `hotfix/*` 的合并；每个 commit 打版本 tag |
| `develop` | 集成分支 | 接受 `feature/*`、`release/*`、`hotfix/*` 的合并；始终可构建 |

### 临时分支

| 类型 | 从哪分出 | 合并回哪 | 命名 | 生命周期 |
| --- | --- | --- | --- | --- |
| `feature/*` | `develop` | `develop` | `feature/<描述>`，如 `feature/stage2-builder` | 功能完成后删除 |
| `release/*` | `develop` | `main` **和** `develop` | `release/<semver>`，如 `release/0.1.0` | 版本发布后删除；合并到 `main` 时打 tag |
| `hotfix/*` | `main` | `main` **和** `develop` | `hotfix/<semver>`，如 `hotfix/0.1.1` | 修复发布后删除；合并到 `main` 时打 tag |

### 分支图

```
main      ●───────●─────────────●  (release 0.1.0)     ●  (hotfix 0.1.1)
           \     / \           /                      / \
develop     ●───●───●────●────●──────────────────────●───●
                    \    \
feature/*            ●────●
```

### 当前状态

本仓库当前（Phase 0 骨架）尚未打任何 release tag。初始提交直接落在 `main` 与 `develop`（从同一初始 commit 分出，Phase 0 里程碑完成后在 `main` 打 `v0.1.0`）。

## 提交约定

* 一个 commit 做一件事；`fix:`/`feat:`/`docs:`/`refactor:`/`test:`/`chore:` 前缀按常规提交（Conventional Commits）书写。
* **文档与代码同 PR 变更**：任何改动函数签名 / 行为 / unsafe 契约的 PR，必须同步更新对应 doc-comment（需求文档）。

## 代码约定

* 注释与标识符用**英文**；README 与 `doc/` 文档类用**中文或中英双语**。
* `unsafe` 圈禁于 `arch`/`platform` 模块，开启 `#![deny(unsafe_op_in_unsafe_fn)]`；禁止 `#![allow(unsafe_op_in_unsafe_fn)]` 之类豁免。
* `no_std` + 禁用 `alloc` + `panic = "abort"`；panic handler = 记录状态 + 安全停机。
* 每个 crate 根放置 `#![cfg_attr(ferrocene, deny(warnings))]` 与 `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]`，并配同名 `build.rs` 探测 `ferrocene` cfg。
* 需求编号 = 模块路径（编译器保证唯一），doc-comment 必须含行为描述、示例（doctest）、unsafe 时的安全说明、panic 说明——完整规范见 [`doc/requirements.md`](./doc/requirements.md)。

## 提交前自检清单

```sh
make build           # 交叉编译零警告（含 missing_docs 强制）
cargo test -p murus-hv-core   # 主机侧单元测试
cargo test --doc --workspace  # doctest
tools/fp-audit.sh             # FP/SIMD 门禁（退出码 0）
make test-run                 # 集成测试，退出码 0 + TEST PASS
```
