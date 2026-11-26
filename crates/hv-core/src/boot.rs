//! 启动编排与 trap 处理（aarch64 专用，unsafe 圈禁区）。
//!
//! [`run`] 是 Hypervisor 的「主程序」：安装向量表、配置 EL2、构建 stage-2、
//! 初始化中断、加载 guest、初始化上下文，最后 ERET 进入 VM0。之后所有控制流都由
//! trap（hvc / CNTHP 定时器）驱动，经 [`hv_sync_handler`] / [`hv_irq_handler`]
//! 在 guest 之间轮转。

use crate::arch;
use crate::partition::{Access, Partition};
use crate::platform::Platform;
use crate::scheduler::Scheduler;
use crate::stage2::{Stage2Builder, STAGE2_SIZE};
use crate::vm::{GuestContext, Vm, VmId};
use core::mem::MaybeUninit;

/// 每个 guest 分区内为 guest EL1 栈保留的空间（分区基址 + 此偏移）。
const GUEST_STACK_OFFSET: u64 = 0x8000;

/// 全局 Hypervisor 状态（在 [`run`] 中一次性初始化，此后只读）。
struct Hypervisor {
    /// 两个 VM。
    vms: [Vm; 2],
    /// 轮转调度器。
    scheduler: Scheduler,
    /// 平台（`'static`，由 platform crate 注入）。
    platform: &'static dyn Platform,
}

static mut HV: MaybeUninit<Hypervisor> = MaybeUninit::uninit();

/// 4KB 对齐的 Stage-2 表结构（Level-1 根表 + Level-2 块表，共 [`STAGE2_SIZE`] 字节；
/// VTTBR_EL2 要求根表 4KB 对齐）。
#[repr(align(4096))]
struct Stage2Table([u8; STAGE2_SIZE]);

static mut VM0_STAGE2: Stage2Table = Stage2Table([0; STAGE2_SIZE]);
static mut VM1_STAGE2: Stage2Table = Stage2Table([0; STAGE2_SIZE]);

/// 返回全局 Hypervisor 状态的可变引用。
///
/// # Safety
/// [`run`] 必须在任何 trap handler 运行前完成 `HV` 的初始化（本 crate 保证：
/// handler 只可能在 ERET 进入 guest 之后、即 `run` 写入 `HV` 之后被触发）。
/// 调用方不得同时持有两个该引用。
unsafe fn hv() -> &'static mut Hypervisor {
    // SAFETY: 见函数契约；`addr_of_mut!` 取址而不构造引用，避开对 `static mut`
    // 的引用（`static_mut_refs`）。
    unsafe { &mut *core::ptr::addr_of_mut!(HV).cast::<Hypervisor>() }
}

/// 启动 Hypervisor：安装向量表、配置 EL2、构建 stage-2、初始化中断、加载 guest，
/// 然后进入 VM0（此后控制流由 trap 驱动，本函数不再返回）。
///
/// # Safety
/// 必须在 EL2 下、且仅调用一次（由 `murus_platform_run` 在确认 EL2 后调用）。
pub unsafe fn run(platform: &'static dyn Platform) -> ! {
    platform.puts("[Murus] Type-1 hypervisor booting (Phase 0)\n");
    platform.puts("[Murus] running at EL2 on aarch64\n");

    // 1. 向量表 + EL2 系统寄存器
    unsafe {
        arch::vectors::install();
        arch::sysregs::configure_el2();
    }

    let layout = platform.memory_layout();
    let vm0_part = Partition {
        base: layout.vm0_base,
        size: layout.vm0_size,
        access: Access::ReadWrite,
        executable: true,
        memattr: 0,
    };
    let vm1_part = Partition {
        base: layout.vm1_base,
        size: layout.vm1_size,
        access: Access::ReadWrite,
        executable: true,
        memattr: 0,
    };

    // 2. 构建 stage-2 表
    unsafe {
        let vm0_root_pa = core::ptr::addr_of!(VM0_STAGE2.0) as u64;
        let vm1_root_pa = core::ptr::addr_of!(VM1_STAGE2.0) as u64;
        Stage2Builder::build(&vm0_part, &mut *core::ptr::addr_of_mut!(VM0_STAGE2.0), vm0_root_pa)
            .expect("vm0 stage2 build failed");
        Stage2Builder::build(&vm1_part, &mut *core::ptr::addr_of_mut!(VM1_STAGE2.0), vm1_root_pa)
            .expect("vm1 stage2 build failed");
    }

    // 3. GICv3 + CNTHP 定时器
    platform.init_interrupts();

    // 4. 把 guest stub 复制到两个分区（guest 代码 offset 0）
    let stub = platform.guest_stub();
    unsafe {
        core::ptr::copy_nonoverlapping(stub.as_ptr(), layout.vm0_base as *mut u8, stub.len());
        core::ptr::copy_nonoverlapping(stub.as_ptr(), layout.vm1_base as *mut u8, stub.len());
    }

    // 5. 初始化两个 VM 的上下文
    let vm0 = Vm {
        id: VmId::Vm0,
        partition: vm0_part,
        context: GuestContext::new_entry(
            vm0_part.code_addr(),
            vm0_part.counter_addr(),
            vm0_part.base + GUEST_STACK_OFFSET,
        ),
    };
    let vm1 = Vm {
        id: VmId::Vm1,
        partition: vm1_part,
        context: GuestContext::new_entry(
            vm1_part.code_addr(),
            vm1_part.counter_addr(),
            vm1_part.base + GUEST_STACK_OFFSET,
        ),
    };

    unsafe {
        // SAFETY: `addr_of_mut!` 取址不构造引用；`write` 等价于 `MaybeUninit::write`。
        core::ptr::addr_of_mut!(HV)
            .cast::<Hypervisor>()
            .write(Hypervisor {
                vms: [vm0, vm1],
                scheduler: Scheduler::new(),
                platform,
            });
    }

    platform.puts("[Murus] entering VM0 (timer-driven preemption every 1ms)\n");

    // 6. 切到 VM0：VTTBR_EL2 + CURRENT_CONTEXT + ERET
    unsafe {
        arch::sysregs::set_vttbr(
            VmId::Vm0.vmid(),
            core::ptr::addr_of!(VM0_STAGE2.0) as u64,
        );
        let ctx = core::ptr::addr_of_mut!(hv().vms[0].context);
        arch::vectors::CURRENT_CONTEXT = ctx;
        arch::context::restore_sysregs(&*ctx);
        arch::context::restore_and_eret(ctx);
    }
}

/// EL2 同步 trap（来自 EL1 的 `hvc`）处理入口，由 trap 汇编 `bl` 调用。
///
/// 解码 ESR_EL2 的 `imm16`：`hvc #0` = YIELD（切换）、`hvc #1` = LOG（打印并返回
/// 同一 guest）。其余 sync trap（如未处理的数据中止）打印并停机。
///
/// # Safety
/// 由向量表汇编以 `x0 = GuestContext 指针` 调用，且 GPR 已存入 `ctx.x`。
#[no_mangle]
pub unsafe extern "C" fn hv_sync_handler(ctx: *mut GuestContext) -> ! {
    unsafe {
        arch::context::save_sysregs(&mut *ctx);

        let esr = arch::sysregs::read_esr();
        let ec = (esr >> 26) & 0x3F;
        let imm = (esr & 0xFFFF) as u16;

        if ec != 0x16 {
            let hv = hv();
            hv.platform.puts("[Murus] unexpected sync trap EC=");
            put_hex(hv.platform, ec);
            hv.platform.puts(" esr=");
            put_hex(hv.platform, esr);
            hv.platform.puts(" elr=");
            put_hex(hv.platform, arch::sysregs::read_elr_el2());
            hv.platform.puts(" far=");
            put_hex(hv.platform, arch::sysregs::read_far_el2());
            hv.platform.puts(" hpfar=");
            put_hex(hv.platform, arch::sysregs::read_hpfar_el2());
            hv.platform.putc(b'\n');
            hv.platform.exit(2);
        }

        match imm {
            // hvc #0 = YIELD：让出，切换到下一个 VM
            0 => switch_next(),
            // hvc #1 = LOG：打印 x0，返回同一 guest
            1 => {
                let hv = hv();
                let arg = (*ctx).x[0];
                let vm = hv.scheduler.current();
                hv.platform.puts("[hypercall] vm");
                put_dec(hv.platform, vm.index() as u64);
                hv.platform.puts(" LOG ");
                put_hex(hv.platform, arg);
                hv.platform.putc(b'\n');
                arch::context::restore_sysregs(&*ctx);
                arch::context::restore_and_eret(ctx);
            }
            // 未知 hypercall
            _ => {
                let hv = hv();
                hv.platform.puts("[Murus] unknown hypercall imm=");
                put_dec(hv.platform, imm as u64);
                hv.platform.putc(b'\n');
                hv.platform.exit(1);
            }
        }
    }
}

/// EL2 IRQ trap（来自 EL1 的物理 IRQ = CNTHP 定时器）处理入口。
///
/// 确认并重载定时器后切换到下一个 VM。
///
/// # Safety
/// 由向量表汇编以 `x0 = GuestContext 指针` 调用，且 GPR 已存入 `ctx.x`。
#[no_mangle]
pub unsafe extern "C" fn hv_irq_handler(ctx: *mut GuestContext) -> ! {
    unsafe {
        arch::context::save_sysregs(&mut *ctx);
        hv().platform.on_el2_timer_irq();
        switch_next();
    }
}

/// 切换到下一个 VM：打印切换行、推进调度器、（可选）确定性退出、切 stage-2 与
/// VTTBR_EL2、更新 CURRENT_CONTEXT，最后恢复并 ERET 进入下一个 guest。
unsafe fn switch_next() -> ! {
    unsafe {
        let hv = hv();

        // 1. 读当前 VM 的计数器并打印切换行
        let from = hv.scheduler.current();
        let from_counter =
            core::ptr::read_volatile(hv.vms[from.index()].partition.counter_addr() as *const u64);
        hv.platform.puts("[switch ");
        put_dec(hv.platform, hv.scheduler.switches() + 1);
        hv.platform.puts("] vm=");
        put_dec(hv.platform, from.index() as u64);
        hv.platform.puts(" counter=");
        put_dec(hv.platform, from_counter);
        hv.platform.putc(b'\n');

        // 2. 推进调度器
        hv.scheduler.advance();

        // 3. 达到阈值则确定性退出
        if hv.scheduler.should_exit() {
            hv.platform.puts("[Murus] TEST PASS (switches = ");
            put_dec(hv.platform, hv.scheduler.switches());
            hv.platform.puts(")\n");
            hv.platform.exit(0);
        }

        let to = hv.scheduler.current();
        let to_vmid = to.vmid();
        let to_table = match to {
            VmId::Vm0 => core::ptr::addr_of!(VM0_STAGE2.0) as u64,
            VmId::Vm1 => core::ptr::addr_of!(VM1_STAGE2.0) as u64,
        };
        let to_ctx = core::ptr::addr_of_mut!(hv.vms[to.index()].context);

        // 4. 切 stage-2 + TLB 失效 + 更新 CURRENT_CONTEXT
        arch::sysregs::set_vttbr(to_vmid, to_table);
        arch::vectors::CURRENT_CONTEXT = to_ctx;

        // 5. 恢复并进入下一个 guest
        arch::context::restore_sysregs(&*to_ctx);
        arch::context::restore_and_eret(to_ctx);
    }
}

/// 打印一个 `u64` 为十进制（无前导零，0 打印 `"0"`）。
fn put_dec(platform: &dyn Platform, mut v: u64) {
    if v == 0 {
        platform.putc(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    for &b in &buf[i..] {
        platform.putc(b);
    }
}

/// 打印一个 `u64` 为十六进制（`0x` 前缀，小写，压缩前导零但至少 1 位）。
fn put_hex(platform: &dyn Platform, v: u64) {
    platform.puts("0x");
    let mut started = false;
    for i in (0..16).rev() {
        let digit = ((v >> (i * 4)) & 0xF) as u8;
        if digit != 0 || started || i == 0 {
            started = true;
            platform.putc(if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            });
        }
    }
}
