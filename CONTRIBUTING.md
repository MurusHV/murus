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

* 已发布：`v0.1.0`（Phase 0 初始骨架）、`v0.2.0`（Phase 0 收口）、`v0.2.1`（CI 修复）、`v0.3.0`（Phase 1 / 1.5 集成发布）。
* 版本号记录在 `Cargo.toml` 的 `[workspace.package] version`；发布时在 `release/<semver>` 上递增，并在 `main` 的发布合并提交上打 `v<semver>` tag。
* 日常开发在 `develop`；`main` 只承载 release/hotfix 合并提交并打 tag。

### 配套仓库的分支治理（2027-01-02）

`murus` 使用本文件的完整 git-flow；配套仓库按发布职责采用以下规则：

| 仓库 | 长期分支 | 规则 |
| --- | --- | --- |
| `guests`、`service-vm`、`manifest` | `develop`、`main` | 跟随 Murus 的发布节奏。首次稳定发布可直接由 `develop` 当前提交建立/快进 `main`（共享历史，不使用空根提交）；后续按本文件 release/hotfix 流程合并并打 `v<semver>` tag。 |
| `docs` | `develop`、`main` | 日常提交在 `develop`；`main` 只能通过 `git merge --ff-only develop` 跟随，不做 `release/*`、`hotfix/*`；发布时在 `main` 打与 Murus 对应的 `v<semver>` tag。 |
| `review` | `main` | 评审交付只需 `main`，不设 `develop`；快照用 `review-YYYYMMDD-roundN` tag 固化。 |

2027-01-02 的 `v0.3.0` 发布是 `guests`、`service-vm`、`manifest` 首次建立 `main`。仓库清单与检出方式见 [`manifest/README.md`](https://github.com/MurusHV/manifest)：`review` 为 `notdefault`，`docs` 保留在默认组；`repo init -b main`/`-b develop` 分别检出各仓库的对应长期分支。

## 提交约定

* 一个 commit 做一件事；`fix:`/`feat:`/`docs:`/`refactor:`/`test:`/`chore:` 前缀按常规提交（Conventional Commits）书写。
* **文档与代码同 PR 变更**：任何改动函数签名 / 行为 / unsafe 契约的 PR，必须同步更新对应 doc-comment（需求文档）。

## 代码约定

* 注释与标识符用**英文**；README 与 `doc/` 文档类用**中文或中英双语**。
* `unsafe` 圈禁于 `arch`/`platform` 模块，开启 `#![deny(unsafe_op_in_unsafe_fn)]`；禁止 `#![allow(unsafe_op_in_unsafe_fn)]` 之类豁免。
* `no_std` + 禁用 `alloc` + `panic = "abort"`；panic handler = 记录状态 + 安全停机。
* 每个 crate 根放置 `#![cfg_attr(ferrocene, deny(warnings))]` 与 `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]`，并配同名 `build.rs` 探测 `ferrocene` cfg。
* 需求编号 = 模块路径（编译器保证唯一），doc-comment 必须含行为描述、示例（doctest）、unsafe 时的安全说明、panic 说明——完整规范见 [`murus-archive/design/requirements.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/requirements.md)。

## 提交前自检清单

与 CI（[`.github/workflows/ci.yml`](./.github/workflows/ci.yml)）逐项对应：

- **`build-and-test`**（PR、push、手动、nightly）：运行 `make check`、`python3 tools/check-rename.py`、免工件场景 `qemu-4vm-smoke` / `qemu-4vm-stage2-fault` / `qemu-4vm-nested-el2-fault`，随后安装并执行 `cargo deny`、`cargo geiger`（unsafe 门禁与清单集合相等）、REUSE 6.3.0 lint。**不** checkout sibling 仓库、不构建 guest 工件。
- **`qemu-guest-scenarios`**（仅 push `develop`、nightly、手动）：一次检出 `murus`/`guests`/`service-vm`，一次安装共享工具链（composite action `.github/actions/setup`），只运行一次 `guests/scripts/build-all.sh` 生成 `tarball/artifacts`（含 `SHA256SUMS`），随后经 `make test` 的 `SCENARIO=<name>` 入口运行全部需工件场景：`qemu-4vm-ipc`、`qemu-4vm-virtio`、`qemu-4vm-irq`、`qemu-4vm-service-fault-isolation`、`qemu-4vm-smmu-pcie`、`qemu-4vm-smmu-audit-reject`、`qemu-4vm-tdm`、`qemu-4vm-tdm-smp`、`qemu-4vm-tdm-budget`、`qemu-4vm-tdm-deterministic`、`qemu-4vm-full`，以及 `qemu-4vm-console`/`qemu-4vm-single-uart` 的默认与非默认 escape 用例。新增场景须同步接入此 job 与 `scenarios.json`。

本地等价命令：

```sh
make check                                 # fmt/clippy/host 单测/doctest/追溯/边界/fp-audit/unsafe/check-rename 等
make build                                 # 交叉编译零警告
make test                                  # 主机单元测试（murus-hv-core + murus-config）
make test SCENARIO=qemu-4vm-smoke           # 确定性免工件场景
make test SCENARIO=qemu-4vm-stage2-fault    # 故障注入（需 aarch64 gdb），退出码按场景判据
make test SCENARIO=qemu-4vm-nested-el2-fault
guests/scripts/build-all.sh                 # 需工件场景前在工作区根执行一次
make test SCENARIO=qemu-4vm-ipc             # 需工件场景（其他见 doc/user/scenarios.md）
```

`make check` 在缺少 `cargo-deny`/`cargo-geiger`/`reuse` 时打印 `SKIP`；PR 前以 CI 结果或安装后本地复跑为准。文档命令由 `tools/check-docs-commands.py` 校验，场景真值/旧名/CI 结构/文档覆盖由 `tools/check-rename.py` 校验，二者都在 `make check` 与 CI 中执行。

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
