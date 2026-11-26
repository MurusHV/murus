//! 探测当前 rustc 是否带有 Ferrocene 认证补丁，据此决定是否启用 `ferrocene` cfg。
//!
//! 背景：`ferrocene::unvalidated` lint 与 `#[ferrocene::prevalidated]` 属性是 Ferrocene
//! 对 rustc 的补丁，普通 rustc 会分别报 `E0710` 与 `E0433`。因此源码中的认证标注全部用
//! 自定义 cfg `ferrocene` 门控，这里负责在"编译器真的支持"时把它打开。
//!
//! 探测方式是**试编译**（能否编译 `#![warn(ferrocene::unvalidated)]`），而不是匹配
//! `rustc --version` 的字符串——后者依赖 Ferrocene 的输出格式，且猜错时只会静默失效。
//!
//! - 探测通过：输出 `cargo:rustc-cfg=ferrocene`，crate 根的 `deny(warnings)` /
//!   `deny(ferrocene::unvalidated)` 与 `#[ferrocene::prevalidated]` 全部生效。
//! - 探测失败：视为普通开发构建，打印一条 `cargo:warning`。
//! - 环境变量 `FERROCENE_REQUIRED=1`（由 `tools/ferrocene-check.sh` 设置）时探测失败
//!   直接 panic：认证流水线绝不允许在普通 rustc 上"静默跳过"检查。
//!
//! 不用 `RUSTFLAGS` 传 `--cfg ferrocene` 的原因：`RUSTFLAGS` 会覆盖
//! `.cargo/config.toml` 里的 `[target.*] rustflags`，把 `-Tlinker.ld` 等链接参数丢掉
//! （实测现象：链接期 `undefined symbol: __stack_top`）。build script 的 `rustc-cfg`
//! 与 cargo/config 的 flag 来源互不冲突。

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(ferrocene)");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=FERROCENE_REQUIRED");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let probe_src = out_dir.join("ferrocene_probe.rs");
    let probe_bin = out_dir.join("ferrocene_probe");

    std::fs::write(&probe_src, "#![warn(ferrocene::unvalidated)]\nfn main() {}\n")
        .expect("write ferrocene probe source");

    // 先删掉上一次的探针产物：某些包装器失败时仍返回成功状态码，
    // 残留文件会让 probe_bin.exists() 误判为"支持"。
    let _ = std::fs::remove_file(&probe_bin);

    let rustc = env::var_os("RUSTC").expect("cargo sets RUSTC");
    let status = Command::new(rustc)
        .args(["--edition", "2021"])
        .arg(&probe_src)
        .arg("-o")
        .arg(&probe_bin)
        .status()
        .expect("run rustc for ferrocene probe");

    // 以产物是否存在兜底：个别平台/包装器在失败时仍返回成功状态码。
    let supported = status.success() && probe_bin.exists();

    if supported {
        println!("cargo:rustc-cfg=ferrocene");
    } else if env::var_os("FERROCENE_REQUIRED").is_some() {
        panic!(
            "FERROCENE_REQUIRED=1，但当前 rustc 不支持 ferrocene::unvalidated。\n\
             认证检查必须使用 Ferrocene 26.11.x 工具链（订阅版二进制），\n\
             主机 x86_64-unknown-linux-gnu、目标 aarch64-unknown-none。\n\
             参见 doc/ferrocene-certified-subset.md §7。"
        );
    } else {
        println!(
            "cargo:warning=ferrocene::unvalidated 不可用（当前不是 Ferrocene 工具链），\
             认证 lint 已关闭；认证检查请用 tools/ferrocene-check.sh"
        );
    }
}
