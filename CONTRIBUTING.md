<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 贡献指南（CONTRIBUTING.md）

本文件规定 Murus 的**分支模型**、提交与代码约定。核心原则：认证证据链必须与代码同生命周期管理，因此「文档义务」由编译器强制（`missing_docs` lint + doctest），任何破坏文档与代码一致性的改动会在 CI 直接失败。

## 分支模型（git-flow）

本仓库采用经典的 [git-flow 分支模型](https://nvie.com/posts/a-successful-git-branching-model/)（nvie, "A successful Git branching model"），以两条长期分支 + 三类临时分支组织开发：

### 长期分支

| 分支 | 角色 | 规则 |
| --- | --- | --- |
| `main` | 生产就绪（release-ready）分支 | 只接受 `release/*` 与 `hotfix/*` 的合并；每次合并到 `main` 打一个版本 tag（`v<semver>`），不直接提交 |
| `develop` | 集成分支 | 接受 `feature/*`、`release/*`、`hotfix/*` 的合并；始终可构建 |

### 临时分支

| 类型 | 从哪分出 | 合并回哪 | 命名 | 生命周期 |
| --- | --- | --- | --- | --- |
| `feature/*` | `develop` | `develop` | `feature/<描述>`，如 `feature/stage2-builder` | 功能完成后删除 |
| `release/*` | `develop` | `main` **和** `develop` | `release/<semver>`，如 `release/0.2.0` | 只允许版本号/元数据与小 bug 修复；路径 A（未打 tag）快进合并到 `main` 并打 tag，同时 `--no-ff` 合并回 `develop`；发布后删除 |
| `hotfix/*` | `main` | `main` **和** `develop` | `hotfix/<semver>`，如 `hotfix/0.1.1` | 修复已发布版本的紧急缺陷；`--no-ff` 合并到 `main` 并打 tag，再 `--no-ff` 合并回 `develop`；修复发布后删除 |

### 分支图

```
main      ●───────────● (v0.1.0)      ● (v0.2.0 release merge)
           \         / \             /
develop     ●───●───●───●───●───●───●
                 \      \
feature/*         ●──────●
```

> 实际历史中 `main` 与 `develop` 起始于同一 commit，`v0.1.0` 直接打在 `main` 的初始提交上（无 release 分支）；自 `v0.2.0` 起按上表的 release 流程执行。

### 当前状态

* 已发布：`v0.1.0`（Phase 0 初始骨架）、`v0.2.0`（Phase 0 收口）、`v0.2.1`（CI 修复）。
* 版本号记录在 `Cargo.toml` 的 `[workspace.package] version`；发布时在 `release/<semver>` 上递增，并在 `main` 的发布合并提交上打 `v<semver>` tag。
* 日常开发在 `develop`；`main` 只承载 release/hotfix 合并提交并打 tag。

### 新增仓库的分支治理（2026-12-21）

Phase 1 新增的 `guests`、`service-vm`、`manifest`、`docs` 在首个发布前只有 `develop`，而 `review` 的评审交付固定在 `main`。为避免长期依赖「孤立 main」，这些仓库在首次稳定发布时按以下流程建立 `main`：

1. 确认 `develop` 已通过该仓库/集成测试；
2. 直接从 `develop` 当前提交创建 `main`（共享历史，不使用空根提交），在 GitHub/Gitee 双远端推送；
3. `main` 设受保护，只接受 release/hotfix 合并；后续按本文件 git-flow 打 `v<semver>` tag；
4. `manifest/default.xml` 与 workspace quickstart 记录默认分支；迁移在 `manifest` 仓库公告并同步 `review` 分支定位。

仓库清单、检出与 CI 同步方式见 [`manifest/README.md`](https://github.com/MurusHV/manifest) 与本文件 §分支模型；不要把 `main` 的缺失当作可长期忽略的仓库状态。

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

与 CI（[`.github/workflows/ci.yml`](./.github/workflows/ci.yml)）逐项对应：

```sh
make build                    # 交叉编译零警告（missing_docs 由 workspace lints 强制）
cargo test -p murus-hv-core   # 主机侧单元测试
cargo test --doc --workspace  # doctest
cargo clippy --target aarch64-unknown-none --workspace --lib --bins -- -D warnings
cargo clippy -p murus-hv-core --all-targets -- -D warnings
tools/fp-audit.sh             # FP/SIMD 门禁（退出码 0）
make test SCENARIO=qemu-4vm-smoke   # 确定性集成场景：退出码 0 + TEST PASS
make test SCENARIO=qemu-4vm-stage2-fault  # 故障注入回归：退出码 4 + TEST FAIL（需 aarch64 版 gdb）
cargo deny check              # 许可证 / advisory 策略
python3 tools/unsafe_check.py # unsafe 落点清单集合相等
python3 -m reuse lint         # SPDX / 版权合规
```

## 发布流程（git-flow）

依据 nvie 的 git-flow：发布分支从 `develop` 分出，只做版本号/元数据准备，然后分别合并到 `main`（打 tag）与 `develop`。示例发布 `0.2.0`：

```sh
git checkout -b release/0.2.0 develop
# 修改 Cargo.toml 的 [workspace.package] version（Cargo.lock 随构建更新）
# 在 CHANGELOG.md 中把 [Unreleased] 的内容归档为本次版本（含日期）
git commit -am "chore(release): bump version to 0.2.0"

git checkout main
git merge --no-ff release/0.2.0      # 首次发布可用 --ff-only
git tag -a v0.2.0 -m "Murus v0.2.0"

git checkout develop
git merge --no-ff release/0.2.0      # 把版本号与发布期修复带回 develop

git branch -d release/0.2.0
git push origin main develop --tags
```

注意：

* 发布分支上**不要**引入新功能；新功能会同时进入 `develop` 与下一个 release，破坏「发布分支只做收尾」的语义。
* `main` 上的每个提交都应带 tag（「每次提交到 `main` 意味着一个新发行版」）。
* 已发布版本出紧急缺陷时走 `hotfix/*`（从 `main` 分出、合并回 `main` 与 `develop`）。
