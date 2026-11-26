//! 最小 aarch64 裸机程序：QEMU virt 机器上通过 PL011 UART 输出。
//!
//! 编译：cargo build --release
//! 运行：./run.sh

#![no_std]
#![no_main]
// Ferrocene 认证检查：`ferrocene::unvalidated` 与 `#[ferrocene::prevalidated]` 是
// Ferrocene 对 rustc 的补丁，普通 rustc 1.99.1 不认识（分别 E0710 / E0433），
// 所以认证标注全部用自定义 cfg `ferrocene` 门控。该 cfg 由 build.rs 试编译探测后
// 自动打开（见 build.rs 与 doc/ferrocene-certified-subset.md §7）。
// 认证模式下任何告警即失败；单个调用点的豁免写 `#[cfg_attr(ferrocene, allow(...))]`。
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]

use core::panic::PanicInfo;

/// QEMU virt 的 PL011 UART 基地址
const UART_BASE: usize = 0x0900_0000;

#[cfg_attr(ferrocene, ferrocene::prevalidated)]
fn uart_putc(byte: u8) {
    unsafe {
        // FR (Flag Register) offset 0x18, bit5 = TXFF (TX FIFO full)
        let fr = (UART_BASE + 0x18) as *const u32;
        while core::ptr::read_volatile(fr) & (1 << 5) != 0 {}
        core::ptr::write_volatile(UART_BASE as *mut u32, byte as u32);
    }
}

#[cfg_attr(ferrocene, ferrocene::prevalidated)]
fn uart_puts(s: &str) {
    for b in s.bytes() {
        if b == b'\n' {
            uart_putc(b'\r');
        }
        uart_putc(b);
    }
}

core::arch::global_asm!(
    r#"
    .section .text.boot, "ax"
    .global _start
_start:
    ldr x0, =__stack_top
    mov sp, x0
    bl kmain
1:  wfe
    b 1b
"#
);

/// 当前异常级别（1/2/3），来自 CurrentEL 的 bits[3:2]
#[cfg_attr(ferrocene, ferrocene::prevalidated)]
fn current_el() -> u64 {
    let el: u64;
    unsafe {
        core::arch::asm!("mrs {}, CurrentEL", out(reg) el);
    }
    (el >> 2) & 0b11
}

#[cfg_attr(ferrocene, ferrocene::prevalidated)]
#[no_mangle]
pub extern "C" fn kmain() -> ! {
    uart_puts("\n");
    uart_puts("[hello-aarch64] Rust bare-metal is running on QEMU virt (aarch64)\n");
    uart_puts("[hello-aarch64] output via PL011 UART @ 0x0900_0000\n");

    let el = current_el();
    uart_puts("[hello-aarch64] CurrentEL = EL");
    uart_putc(b'0' + el as u8);
    uart_puts("\n");

    uart_puts("[hello-aarch64] exiting through ARM semihosting (SYS_EXIT)\n");
    unsafe { semihosting_exit(0) }
}

/// ARM semihosting SYS_EXIT：QEMU 带 -semihosting 时据此退出并返回状态码。
/// AArch64 的约定是 x1 指向一个参数块 { 停止原因, 退出状态 }。
#[cfg_attr(ferrocene, ferrocene::prevalidated)]
unsafe fn semihosting_exit(status: u64) -> ! {
    let block: [u64; 2] = [0x20026 /* ADP_Stopped_ApplicationExit */, status];
    core::arch::asm!(
        "mov x0, #0x18",
        "mov x1, {block}",
        "hlt #0xf000",
        block = in(reg) block.as_ptr(),
        options(noreturn)
    );
}

#[cfg_attr(ferrocene, ferrocene::prevalidated)]
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    uart_puts("[panic]\n");
    loop {
        // CORE_CSTR_0050：core::arch 与 spin_loop 属架构相关代码，正确性由项目自证；
        // 自证后在该调用点显式豁免（普通 rustc 下 cfg_attr 自动消失）。
        #[cfg_attr(ferrocene, allow(ferrocene::unvalidated))]
        core::hint::spin_loop();
    }
}
