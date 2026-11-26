#!/usr/bin/env bash
# fp-audit.sh —— 反汇编审计：确认 ARM64 产物中不含浮点 / SIMD / SVE 指令。
#
# 为什么需要这条检查：
#   hypervisor 在 EL2 运行。只要它的代码一条 FP/SIMD 指令都不执行，客户机的
#   浮点寄存器（V0–V31、FPCR、FPSR）在「陷入 EL2 → 返回客户机」期间天然保持，
#   不需要在 trap 路径上保存/恢复。反过来，一旦 EL2 代码碰到 FP/SIMD 寄存器
#   （哪怕只是编译器为 memcpy / 结构体拷贝生成的 NEON 序列），就会破坏客户机
#   浮点上下文。
#
#   注意 CPTR_EL2.TFP 只 trap EL0/EL1 的 FP/SIMD 访问，**管不到 EL2 自己**，
#   所以只能靠这条静态审计来保证「hypervisor 不碰浮点」。
#
# 只扫描可执行段（TEXT：.text / .text.boot / .vectors 等），不反汇编数据段——
# 数据段（如嵌入的 guest-stub、eh_frame）的字节不是指令，反汇编它们会误判出
# 假 FP/SIMD 指令。
#
# 用法：
#   tools/fp-audit.sh                       # 自动扫描 ./target 与仓库根 target 下的最终 ELF
#   tools/fp-audit.sh path/to/kernel.elf    # 审计指定文件（可多个）
#   tools/fp-audit.sh -v path/to/kernel.elf # 额外打印扫描到的指令总数
#
# 退出码：0 = 干净；1 = 发现 FP/SIMD/SVE 指令；2 = 用法错误或找不到可审计文件。

set -euo pipefail

verbose=0
files=()
for arg in "$@"; do
    case "$arg" in
        -v|--verbose) verbose=1 ;;
        -h|--help)
            awk 'NR > 2 { if ($0 ~ /^set -euo/) exit; sub(/^# ?/, ""); print }' "$0"
            exit 0
            ;;
        -*)
            echo "fp-audit: 未知选项 $arg（-h 查看用法）" >&2
            exit 2
            ;;
        *) files+=("$arg") ;;
    esac
done

# ---- 定位 llvm-objdump -------------------------------------------------------
# 优先用当前工具链自带的那份（与编译器同版本，助记符格式一致），
# 其次 PATH 上的 llvm-objdump，最后退回 GNU objdump。
find_objdump() {
    local rustc_bin
    rustc_bin=$(command -v rustc || true)
    if [ -n "$rustc_bin" ]; then
        local sysroot host
        sysroot=$("$rustc_bin" --print sysroot)
        host=$("$rustc_bin" -vV | sed -n 's/^host: //p')
        if [ -x "$sysroot/lib/rustlib/$host/bin/llvm-objdump" ]; then
            echo "$sysroot/lib/rustlib/$host/bin/llvm-objdump"
            return
        fi
    fi
    if command -v llvm-objdump >/dev/null 2>&1; then
        command -v llvm-objdump
        return
    fi
    if command -v objdump >/dev/null 2>&1; then
        command -v objdump
        return
    fi
    return 1
}

OBJDUMP=$(find_objdump) || {
    echo "fp-audit: 找不到 llvm-objdump 或 objdump（请检查 Rust 工具链安装）" >&2
    exit 2
}

# 两种 objdump 都支持 --no-show-raw-insn（去掉十六进制字节列，解析更稳）。
if "$OBJDUMP" --help 2>/dev/null | grep -q -- "--no-show-raw-insn"; then
    DISASM_ARGS=(-d --no-show-raw-insn)
else
    DISASM_ARGS=(-d)
fi

# ---- 自动发现产物 -----------------------------------------------------------
if [ ${#files[@]} -eq 0 ]; then
    repo_root=$(cd "$(dirname "$0")/.." && pwd)
    search_dirs=()
    [ -d "$PWD/target" ] && search_dirs+=("$PWD/target")
    [ -d "$repo_root/target" ] && search_dirs+=("$repo_root/target")
    if [ ${#search_dirs[@]} -eq 0 ]; then
        echo "fp-audit: 当前目录与仓库根都没有 target/，请先构建或显式传入 ELF 路径" >&2
        exit 2
    fi
    while IFS= read -r f; do
        # 只收最终链接出的 ELF 可执行文件：
        #   .o 单元里 core/alloc 自身的浮点代码（如 fmt 的 float 格式化）不代表
        #   最终产物；这些段在链接时会被 --gc-sections 回收，所以审计对象必须是 ELF。
        if file "$f" 2>/dev/null | grep -q "ELF 64-bit LSB executable.*ARM aarch64"; then
            files+=("$f")
        fi
    done < <(find "${search_dirs[@]}" -type f -path "*aarch64-unknown-none*" \
                  ! -name "*.d" ! -name "*.rlib" ! -name "*.rmeta" 2>/dev/null | sort -u)
    if [ ${#files[@]} -eq 0 ]; then
        echo "fp-audit: 在 target/ 下没有找到 aarch64-unknown-none 的 ELF 产物" >&2
        echo "          先构建（如 cargo build --release），或显式传入 ELF 路径" >&2
        exit 2
    fi
fi

# ---- 违规判定规则 -----------------------------------------------------------
# 只看助记符与操作数列：
#   1) 助记符以 f 开头：fadd/fsub/fmul/fdiv/fmov/fcmp/fcvt/fmla/frint*...
#   2) 操作数里出现 FP/SIMD/SVE 寄存器：q/d/s/h/b（标量浮点）、v（SIMD）、
#      z/p（SVE）；用词边界排除 sp/x29 等整数寄存器造成的误判；
#   3) 显式读写浮点控制寄存器：msr/mrs fpcr|fpsr。
FP_REG_RE='(^|[^[:alnum:]_.])([qdsvh]|z|p)[0-9]{1,2}([^[:alnum:]_]|$)'

violations=0
scanned=0

for f in "${files[@]}"; do
    if [ ! -f "$f" ]; then
        echo "fp-audit: 文件不存在：$f" >&2
        exit 2
    fi
    if ! file "$f" 2>/dev/null | grep -q "ELF.*ARM aarch64"; then
        echo "fp-audit: 不是 ARM64 ELF 文件：$f" >&2
        exit 2
    fi

    # 只反汇编可执行段（TEXT）。数据段字节不是指令，反汇编会误判 FP/SIMD。
    # 若某 ELF 没有标注 TEXT 段（罕见），退回 .text。
    sections=$("$OBJDUMP" -h "$f" 2>/dev/null | awk '$NF == "TEXT" { print $2 }')
    if [ -z "$sections" ]; then
        sections=".text"
    fi

    all_results=""
    for sec in $sections; do
        sec_results=$("$OBJDUMP" "${DISASM_ARGS[@]}" --section="$sec" "$f" 2>/dev/null | awk -v re="$FP_REG_RE" '
            # 只解析形如 "  40080000:        ldr     x0, [x1]" 的指令行
            match($0, /^[ \t]*[0-9a-f]+:[ \t]+/) == 0 { next }
            {
                addr = substr($0, RSTART, RLENGTH)
                gsub(/[ \t:]/, "", addr)
                line = substr($0, RSTART + RLENGTH)
                n = split(line, parts, "\t")
                mnem = parts[1]
                sub(/[ \t]+$/, "", mnem)
                # 兼容 objdump 不带 --no-show-raw-insn 的情况：此时第一列是 8 位
                # 十六进制机器码（AArch64 指令固定 4 字节），真助记符在下一列。
                if (mnem ~ /^[0-9a-f]{8}$/ && n > 1) {
                    mnem = parts[2]
                    sub(/[ \t]+$/, "", mnem)
                    operands = (n > 2) ? parts[3] : ""
                } else {
                    operands = (n > 1) ? parts[2] : ""
                }
                if (mnem == "") next
                total++

                display = mnem
                if (operands != "") display = display " " operands

                fp_mnem = (mnem ~ /^f[a-z0-9]+$/)
                fp_reg  = (operands ~ re)
                fp_ctrl = ((mnem == "msr" || mnem == "mrs") && operands ~ /(^|[^[:alnum:]_])(fpcr|fpsr)([^[:alnum:]_]|$)/)
                if (fp_mnem || fp_reg || fp_ctrl) printf "H\t%s\t%s\n", addr, display
            }
            END { printf "T\t%d\n", total }
        ')
        all_results="${all_results}${sec_results}"$'\n'
    done

    total=$(printf '%s\n' "$all_results" | sed -n 's/^T\t//p' | awk '{s+=$1} END {print s+0}')
    hits=$(printf '%s\n' "$all_results" | sed -n 's/^H\t//p')
    count=$(printf '%s\n' "$hits" | grep -c . || true)
    scanned=$((scanned + 1))

    if [ "$count" -gt 0 ]; then
        echo "fp-audit: ✗ $f（共 $total 条指令，命中 $count 条）"
        printf '%s\n' "$hits" | awk -F'\t' '{ printf "  %-12s %s\n", $1, $2 }'
    elif [ "$verbose" -eq 1 ]; then
        echo "fp-audit: ✓ $f（共 $total 条指令，0 条 FP/SIMD）"
    fi
    violations=$((violations + count))
done

if [ "$violations" -gt 0 ]; then
    echo "fp-audit: 共扫描 $scanned 个文件，发现 $violations 条浮点/SIMD/SVE 指令。" >&2
    echo "          hypervisor 代码必须保持不触碰 FP/SIMD：检查是否用了 f32/f64、" >&2
    echo "          是否调用了会被向量化的 memcpy/memset，或关闭对应的向量化。" >&2
    exit 1
fi

if [ "$verbose" -eq 0 ]; then
    echo "fp-audit: ✓ 共扫描 $scanned 个文件，未发现浮点/SIMD/SVE 指令。"
fi
exit 0
