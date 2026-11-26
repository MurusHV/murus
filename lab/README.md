# lab/ —— 探索性实验

本目录存放开发过程中的**探索性实验与模板**，**不属于 Murus 交付物**（交付代码在 `crates/`）。保留它们是为了追溯 `crates/` 中若干模板（build.rs Ferrocene 探测、链接脚本结构、semihosting 退出写法）的原始出处。

| 子目录 | 内容 |
| --- | --- |
| `hello-aarch64/` | aarch64 裸机「hello world」模板：最小 `_start` 汇编 + PL011 输出 + semihosting 退出。是 `crates/` 中 build.rs（Ferrocene 探测）与链接脚本的模板来源 |

注意：`hello-aarch64/` 内有历史 `target/` 构建产物，与主 workspace 无关。
