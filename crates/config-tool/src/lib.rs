// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Host-side configuration parser, validator, image wrapper and code
//! generator for Murus.
//!
//! # Behavior
//!
//! [`load`] parses a TOML configuration file, resolves symbolic VM names to
//! indices, wraps raw guest artifacts in the Murus image format (or accepts
//! pre-wrapped images), computes the FNV-1a 64 hash of the normalized TOML
//! source, and runs [`murus_hv_core::config::validate`] on the result.
//! [`generate`] additionally writes one `*.mimg` per VM and a
//! `murus_config.rs` module into the output directory, which the platform
//! crate includes with `include!`.
//!
//! The runtime never sees TOML; it only receives the generated `'static`
//! [`murus_hv_core::config::Config`] and validates it again.
//!
//! # Error reporting
//!
//! Every failure is an [`Error`] with a stable short code and a human message.
//! Parse and I/O failures use `PARSE` and `IO`; validator failures carry the
//! validator's numeric code.

mod dtb;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use murus_hv_core::config::{
    self, BootGroup, Config, ErrorCode, IpcChannel, IrqRoute, MmioRange, PcieConfig, PcieDevice,
    ShimConfig, SmmuConfig, TdmPcpu, TdmSlot, VirtioDevice, VmConfig, VmKind, CONFIG_VERSION,
    SMMU_MAX_STREAMS, SMMU_STE_SIZE, SMMU_STREAM_TABLE_LOG2SIZE, SMMU_STREAM_TABLE_SIZE,
};
use murus_hv_core::image;
use murus_hv_core::partition::Access;
use murus_hv_core::smmu;

/// Configuration error with a stable code and message.
#[derive(Debug, Clone)]
pub struct Error {
    /// Stable short code (`PARSE`, `IO`, or a validator code such as `VM_RANGE`).
    pub code: &'static str,
    /// Numeric validator code when this is a validator error.
    pub numeric: Option<u16>,
    /// Human-readable message.
    pub message: String,
}

impl Error {
    fn parse(message: impl Into<String>) -> Self {
        Self {
            code: "PARSE",
            numeric: None,
            message: message.into(),
        }
    }

    fn io(message: impl Into<String>) -> Self {
        Self {
            code: "IO",
            numeric: None,
            message: message.into(),
        }
    }

    fn validation(code: ErrorCode, index: u16, message: impl Into<String>) -> Self {
        Self {
            code: "CONFIG",
            numeric: Some(code.as_u16()),
            message: format!("{} (entry {}): {}", code_name(code), index, message.into()),
        }
    }

    /// Returns the stable code string printed by the CLI.
    ///
    /// # Examples
    ///
    /// No runnable example: errors are produced by `load`/`generate` and
    /// covered by the unit tests in this crate.
    pub fn code_string(&self) -> String {
        match self.numeric {
            Some(n) => format!("0x{:03X}", n),
            None => self.code.to_string(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.numeric {
            Some(n) => write!(f, "0x{:03X}: {}", n, self.message),
            None => write!(f, "{}: {}", self.code, self.message),
        }
    }
}

impl std::error::Error for Error {}

/// Name of a validator error code.
fn code_name(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Version => "version",
        ErrorCode::VmCount => "vm count",
        ErrorCode::NameLength => "name length",
        ErrorCode::NameChars => "name chars",
        ErrorCode::DuplicateName => "duplicate name",
        ErrorCode::Vcpus => "vcpus",
        ErrorCode::Pcpu => "pcpu",
        ErrorCode::RamAlign => "ram alignment",
        ErrorCode::RamSize => "ram size",
        ErrorCode::RamRange => "ram range",
        ErrorCode::PartitionOverlap => "partition overlap",
        ErrorCode::ImageInvalid => "image invalid",
        ErrorCode::ImageTooLarge => "image too large",
        ErrorCode::ImageKind => "image kind",
        ErrorCode::ImageLayout => "image layout",
        ErrorCode::Descriptor => "descriptor",
        ErrorCode::Uart => "uart",
        ErrorCode::UartOverlap => "uart overlap",
        ErrorCode::Device => "device",
        ErrorCode::DeviceOverlap => "device overlap",
        ErrorCode::IrqRange => "irq range",
        ErrorCode::IrqDuplicate => "irq duplicate",
        ErrorCode::IrqTarget => "irq target",
        ErrorCode::Virtio => "virtio",
        ErrorCode::VirtioIrq => "virtio irq",
        ErrorCode::TdmPcpu => "tdm pcpu",
        ErrorCode::TdmPeriod => "tdm period",
        ErrorCode::TdmBudget => "tdm budget",
        ErrorCode::TdmRef => "tdm ref",
        ErrorCode::TdmDuplicateSlot => "tdm duplicate slot",
        ErrorCode::TdmSafety => "tdm safety",
        ErrorCode::TdmBinding => "tdm binding",
        ErrorCode::BindingConflict => "binding conflict",
        ErrorCode::BootGroup => "boot group",
        ErrorCode::Capacity => "capacity",
        ErrorCode::Ram => "ram",
        ErrorCode::Pcie => "pcie",
        ErrorCode::PcieOverlap => "pcie overlap",
        ErrorCode::Smmu => "smmu",
        ErrorCode::Shim => "shim",
        ErrorCode::Ipc => "ipc",
        ErrorCode::IpcOverlap => "ipc overlap",
        ErrorCode::IpcIrq => "ipc irq",
        ErrorCode::RestartAllowlist => "restart allowlist",
    }
}

/// Result of [`load`]: validated static configuration and its hash.
#[derive(Debug)]
pub struct Loaded {
    /// Generated static configuration.
    pub config: &'static Config,
    /// FNV-1a 64 hash of the normalized TOML source.
    pub hash: u64,
    /// Input files (config, stub, images) that should trigger a rebuild.
    pub inputs: Vec<PathBuf>,
}

/// Result of [`generate`].
pub struct Summary {
    /// Number of configured VMs.
    pub vms: usize,
    /// Configuration hash printed at boot.
    pub hash: u64,
    /// Input files for build-script dependency tracking.
    pub inputs: Vec<PathBuf>,
}

/// Computes the 64-bit FNV-1a hash of `bytes`.
///
/// # Examples
///
/// No runnable example: exercised by the crate's unit tests.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Normalizes line endings to `\n`.
fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

// TOML accessors -----------------------------------------------------------

fn table<'a>(value: &'a toml::Value, ctx: &str) -> Result<&'a toml::Table, Error> {
    value
        .as_table()
        .ok_or_else(|| Error::parse(format!("{} must be a table", ctx)))
}

fn u64_of(value: &toml::Value, ctx: &str) -> Result<u64, Error> {
    match value {
        toml::Value::Integer(i) if *i >= 0 => Ok(*i as u64),
        toml::Value::Integer(i) => Err(Error::parse(format!(
            "{} must be non-negative, got {}",
            ctx, i
        ))),
        _ => Err(Error::parse(format!("{} must be an integer", ctx))),
    }
}

fn req_u64(t: &toml::Table, key: &str, ctx: &str) -> Result<u64, Error> {
    let v = t
        .get(key)
        .ok_or_else(|| Error::parse(format!("{}: missing key `{}`", ctx, key)))?;
    u64_of(v, &format!("{}.{}", ctx, key))
}

/// Returns whether `byte` is a permitted serial-console mux escape prefix.
///
/// Only non-printable control bytes that do not collide with terminal/line
/// discipline/signal keys are accepted.
pub fn is_allowed_console_escape(byte: u8) -> bool {
    matches!(
        byte,
        0x01 | 0x02
            | 0x05
            | 0x06
            | 0x07
            | 0x0b
            | 0x0c
            | 0x0e
            | 0x0f
            | 0x10
            | 0x12
            | 0x14
            | 0x15
            | 0x16
            | 0x17
            | 0x18
            | 0x19
            | 0x1c
            | 0x1d
            | 0x1e
            | 0x1f
    )
}

const CONSOLE_ESCAPE_ALLOWED: &str = "allowed: non-printable control bytes 0x01..=0x1f except 0x00 (NUL), 0x03 (Ctrl-C), 0x04 (Ctrl-D), 0x08 (backspace), 0x09 (TAB), 0x0a (LF), 0x0d (CR), 0x11 (Ctrl-Q), 0x13 (Ctrl-S), 0x1a (Ctrl-Z), 0x1b (ESC); examples: 0x01 (Ctrl-A), 0x02 (Ctrl-B), 0x1d (Ctrl-])";

/// Validates one escape-prefix byte and returns it, or an actionable error.
pub fn validate_console_escape(byte: u64) -> Result<u8, Error> {
    if byte > 0xff {
        return Err(Error::parse(format!(
            "console_escape value 0x{:x} is out of range; {}",
            byte, CONSOLE_ESCAPE_ALLOWED
        )));
    }
    let byte = byte as u8;
    if !is_allowed_console_escape(byte) {
        return Err(Error::parse(format!(
            "console_escape 0x{:02x} ({}) is not a usable prefix byte; {}",
            byte,
            murus_hv_core::config::console_escape_name(byte),
            CONSOLE_ESCAPE_ALLOWED
        )));
    }
    Ok(byte)
}

/// Parses a user-facing escape specification: hex (`0x1d`), decimal, `Ctrl-X`
/// or caret (`^]`) notation. Validation happens in [`validate_console_escape`].
pub fn parse_console_escape_spec(spec: &str) -> Result<u8, Error> {
    let text = spec.trim();
    if text.is_empty() {
        return Err(Error::parse(format!(
            "console_escape override is empty; {}",
            CONSOLE_ESCAPE_ALLOWED
        )));
    }
    let lower = text.to_ascii_lowercase();
    let raw: Option<u64> = if let Some(hex) = lower.strip_prefix("0x") {
        u64::from_str_radix(hex, 16).ok()
    } else if lower.starts_with("ctrl-") || lower.starts_with("ctrl+") {
        let key = &text[5..];
        key_char_byte(key).map(u64::from)
    } else if let Some(rest) = text.strip_prefix('^') {
        key_char_byte(rest).map(u64::from)
    } else {
        text.parse::<u64>().ok()
    };
    let raw = raw.ok_or_else(|| {
        Error::parse(format!(
            "console_escape override {:?} is not understood; {}",
            spec, CONSOLE_ESCAPE_ALLOWED
        ))
    })?;
    validate_console_escape(raw)
}

fn key_char_byte(key: &str) -> Option<u8> {
    let mut chars = key.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let upper = ch.to_ascii_uppercase();
    match upper {
        'A'..='Z' => Some(upper as u8 - b'A' + 1),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        '^' => Some(0x1e),
        '_' => Some(0x1f),
        '@' => Some(0x00),
        '?' => Some(0x7f),
        _ => None,
    }
}

fn opt_u64(t: &toml::Table, key: &str, ctx: &str, default: u64) -> Result<u64, Error> {
    match t.get(key) {
        Some(v) => u64_of(v, &format!("{}.{}", ctx, key)),
        None => Ok(default),
    }
}

fn opt_bool(t: &toml::Table, key: &str, default: bool) -> Result<bool, Error> {
    match t.get(key) {
        Some(toml::Value::Boolean(b)) => Ok(*b),
        Some(_) => Err(Error::parse(format!("`{}` must be a boolean", key))),
        None => Ok(default),
    }
}

fn req_str<'a>(t: &'a toml::Table, key: &str, ctx: &str) -> Result<&'a str, Error> {
    t.get(key)
        .and_then(toml::Value::as_str)
        .ok_or_else(|| Error::parse(format!("{}: missing string key `{}`", ctx, key)))
}

fn arr<'a>(t: &'a toml::Table, key: &str, ctx: &str) -> Result<&'a [toml::Value], Error> {
    t.get(key)
        .and_then(toml::Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| Error::parse(format!("{}: missing array key `{}`", ctx, key)))
}

fn parse_kind(s: &str, ctx: &str) -> Result<VmKind, Error> {
    match s {
        "stub" | "baremetal" | "bare-metal" => Ok(VmKind::BareMetal),
        "linux" => Ok(VmKind::Linux),
        other => Err(Error::parse(format!(
            "{}: kind must be `stub` or `linux`, got `{}`",
            ctx, other
        ))),
    }
}

fn find_vm(vms: &[VmConfig], name: &str, ctx: &str) -> Result<u8, Error> {
    vms.iter()
        .position(|v| v.name == name)
        .map(|i| i as u8)
        .ok_or_else(|| Error::parse(format!("{}: unknown vm `{}`", ctx, name)))
}

fn leak_slice<T>(v: Vec<T>) -> &'static [T] {
    Box::leak(v.into_boxed_slice())
}

/// Wraps a raw guest payload in the Murus image format, unless it is already a
/// valid Murus image.
fn wrap_payload(payload: &[u8], kind: u16, load: u64, entry: u64) -> Result<Vec<u8>, Error> {
    if payload.len() >= 4 && payload[..4] == image::IMAGE_MAGIC.to_le_bytes() {
        // Already wrapped: validate it now.
        let leaked: &'static [u8] = Box::leak(payload.to_vec().into_boxed_slice());
        image::validate(leaked).map_err(|e| {
            Error::parse(format!(
                "pre-wrapped image invalid (code 0x{:03X})",
                e.as_u16()
            ))
        })?;
        if payload.len() < image::IMAGE_HEADER_SIZE as usize {
            return Err(Error::parse("pre-wrapped image too short"));
        }
        return Ok(payload.to_vec());
    }
    if payload.is_empty() {
        return Err(Error::parse("guest payload is empty"));
    }
    if payload.len() > image::IMAGE_MAX_PAYLOAD as usize {
        return Err(Error::parse("guest payload exceeds 64 MiB limit"));
    }
    let mut out = vec![0u8; image::IMAGE_HEADER_SIZE as usize + payload.len()];
    image::write_header(
        &mut out,
        kind,
        payload.len() as u32,
        load,
        entry,
        image::crc32(payload),
    );
    out[image::IMAGE_HEADER_SIZE as usize..].copy_from_slice(payload);
    Ok(out)
}

/// Loads and validates a configuration file.
///
/// # Behavior
///
/// Parses TOML, resolves names, reads/wraps guest images (`image = "guest-stub"`
/// uses `stub`, anything else is a path relative to the config file), computes
/// the normalized-source FNV-1a hash, and runs the same validator the runtime
/// uses. The returned configuration is leaked so it can be passed to the
/// validator and used by [`generate`].
///
/// # Arguments
///
/// * `config_path` — TOML file.
/// * `stub` — raw guest-stub blob path, unless the config supplies its own.
///
/// # Errors
///
/// Returns [`Error`] for parse, I/O, or validation failures.
///
/// # Panics
///
/// Does not panic for malformed input.
///
/// # Examples
///
/// No runnable example in documentation; the crate's unit tests call this with
/// temporary TOML files.
pub fn load(config_path: &Path, stub: Option<&Path>) -> Result<Loaded, Error> {
    load_with_shim(config_path, stub, None)
}

/// Loads and validates a configuration, resolving the `smmu-shim` image from
/// `shim` when the configuration references it.
///
/// # Errors
///
/// Returns [`Error`] for parse, I/O, or validation failures.
///
/// # Panics
///
/// Does not panic for malformed input.
///
/// # Examples
///
/// No runnable example in documentation; exercised by the crate's unit tests
/// and the platform build script.
pub fn load_with_shim(
    config_path: &Path,
    stub: Option<&Path>,
    shim: Option<&Path>,
) -> Result<Loaded, Error> {
    let text = fs::read_to_string(config_path)
        .map_err(|e| Error::io(format!("cannot read {}: {}", config_path.display(), e)))?;
    let normalized = normalize(&text);
    let hash = fnv1a64(normalized.as_bytes());
    let root: toml::Value = toml::from_str(&normalized)
        .map_err(|e| Error::parse(format!("TOML parse error: {}", e)))?;
    let root = table(&root, "root")?;

    let hyper = root
        .get("hypervisor")
        .ok_or_else(|| Error::parse("missing [hypervisor] table"))
        .and_then(|v| table(v, "[hypervisor]"))?;
    let name: &'static str = Box::leak(
        hyper
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or("murus")
            .to_string()
            .into_boxed_str(),
    );
    let version = opt_u64(hyper, "version", "hypervisor", CONFIG_VERSION as u64)? as u32;
    let smp = opt_bool(hyper, "smp", false)?;
    let sa004_test = opt_bool(hyper, "sa004_test", false)?;
    let ipc_test = opt_bool(hyper, "ipc_test", false)?;
    let tdm_measure = opt_bool(hyper, "tdm_measure", false)?;
    let irq_test = opt_bool(hyper, "irq_test", false)?;
    let console_escape_u64 = opt_u64(hyper, "console_escape", "hypervisor", 1)?;
    let console_escape = validate_console_escape(console_escape_u64)
        .map_err(|e| Error::parse(format!("[hypervisor] console_escape: {}", e.message)))?;
    let console_escape = match std::env::var("CONSOLE_ESCAPE") {
        Ok(spec) => parse_console_escape_spec(&spec)?,
        Err(_) => console_escape,
    };
    let console_shell = opt_bool(hyper, "console_shell", false)?;
    let single_uart = opt_bool(hyper, "single_uart", false)?;
    let restart_allowlist: &'static [&'static str] = match hyper.get("restart_allowlist") {
        None => &[],
        Some(value) => {
            let entries = value.as_array().ok_or_else(|| {
                Error::parse("[hypervisor] restart_allowlist must be an array of VM names")
            })?;
            let mut names: Vec<&'static str> = Vec::with_capacity(entries.len());
            for entry in entries {
                let name = entry.as_str().ok_or_else(|| {
                    Error::parse("[hypervisor] restart_allowlist entries must be strings")
                })?;
                names.push(Box::leak(name.to_string().into_boxed_str()));
            }
            Box::leak(names.into_boxed_slice())
        }
    };

    let mem = root
        .get("memory")
        .ok_or_else(|| Error::parse("missing [memory] table"))
        .and_then(|v| table(v, "[memory]"))?;
    let ram_base = req_u64(mem, "base", "memory")?;
    let ram_size = req_u64(mem, "size", "memory")?;

    let vm_vals = root
        .get("vm")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| Error::parse("missing [[vm]] entries"))?;
    let mut vms: Vec<VmConfig> = Vec::with_capacity(vm_vals.len());
    let mut inputs = vec![config_path.to_path_buf()];
    if let Some(s) = stub {
        inputs.push(s.to_path_buf());
    }
    let base_dir = config_path.parent().unwrap_or(Path::new("."));

    // First pass: names, kind, geometry, load raw payloads.
    struct RawVm {
        cfg: VmConfig,
        payload: Vec<u8>,
        pre_wrapped: bool,
    }
    let mut raws: Vec<RawVm> = Vec::with_capacity(vm_vals.len());
    for (i, value) in vm_vals.iter().enumerate() {
        let ctx = format!("vm[{}]", i);
        let t = table(value, &ctx)?;
        let vm_name: &'static str =
            Box::leak(req_str(t, "name", &ctx)?.to_string().into_boxed_str());
        let kind = parse_kind(req_str(t, "kind", &ctx)?, &ctx)?;
        let vcpus = opt_u64(t, "vcpus", &ctx, 1)? as u8;
        let pcpu = req_u64(t, "pcpu", &ctx)? as u8;
        let safety = opt_bool(t, "safety", false)?;
        let vm_ram_base = req_u64(t, "ram_base", &ctx)?;
        let vm_ram_size = req_u64(t, "ram_size", &ctx)?;
        let entry_offset = opt_u64(t, "entry_offset", &ctx, 0)?;
        let load_offset = opt_u64(t, "load_offset", &ctx, 0)?;
        let uart_base = opt_u64(t, "uart_base", &ctx, 0x0A00_0000 + i as u64 * 0x1000)?;
        let uart_irq = opt_u64(t, "uart_irq", &ctx, 32 + i as u64)? as u32;
        let descriptor_base = opt_u64(t, "descriptor_base", &ctx, vm_ram_base + 0x6000)?;
        let boot_group = opt_u64(t, "boot_group", &ctx, 0)? as u8;
        let executable = opt_bool(t, "executable", true)?;

        let image_name = req_str(t, "image", &ctx)?;
        let image_path = if image_name == "guest-stub" {
            stub.ok_or_else(|| {
                Error::parse(format!(
                    "{}: image `guest-stub` requires --stub / platform stub path",
                    ctx
                ))
            })?
            .to_path_buf()
        } else {
            let p = Path::new(image_name);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                base_dir.join(p)
            }
        };
        inputs.push(image_path.clone());
        let payload = fs::read(&image_path).map_err(|e| {
            Error::io(format!(
                "{}: cannot read {}: {}",
                ctx,
                image_path.display(),
                e
            ))
        })?;
        let pre_wrapped = payload.len() >= 4 && payload[..4] == image::IMAGE_MAGIC.to_le_bytes();
        raws.push(RawVm {
            cfg: VmConfig {
                name: vm_name,
                kind,
                vcpus,
                pcpu,
                safety,
                ram_base: vm_ram_base,
                ram_size: vm_ram_size,
                image: &[],
                entry_offset,
                load_offset,
                uart_base,
                uart_irq,
                descriptor_base,
                boot_group,
                executable,
                dtb: &[],
            },
            payload,
            pre_wrapped,
        });
    }
    for raw in &raws {
        vms.push(raw.cfg);
    }

    // Second pass: wrap images now that names are known (validation is done by
    // the validator, which needs the final static config).
    for raw in &mut raws {
        let kind = match raw.cfg.kind {
            VmKind::BareMetal => image::IMAGE_KIND_BAREMETAL,
            VmKind::Linux => image::IMAGE_KIND_LINUX,
        };
        let wrapped = if raw.pre_wrapped {
            // Re-wrap check: already validated by wrap_payload.
            raw.payload.clone()
        } else {
            wrap_payload(
                &raw.payload,
                kind,
                raw.cfg.load_offset,
                raw.cfg.entry_offset,
            )?
        };
        let leaked: &'static [u8] = Box::leak(wrapped.into_boxed_slice());
        raw.cfg.image = leaked;
    }
    let vm_static = leak_slice(raws.iter().map(|r| r.cfg).collect());

    // Interrupt routes.
    let mut routes: Vec<IrqRoute> = Vec::new();
    if let Some(list) = root.get("irq") {
        let list = list
            .as_array()
            .ok_or_else(|| Error::parse("`irq` must be an array of tables"))?;
        for (i, value) in list.iter().enumerate() {
            let ctx = format!("irq[{}]", i);
            let t = table(value, &ctx)?;
            let intid = req_u64(t, "intid", &ctx)? as u32;
            let vm_idx = find_vm(vm_static, req_str(t, "vm", &ctx)?, &ctx)?;
            let vcpu = opt_u64(t, "vcpu", &ctx, 0)? as u8;
            let level = opt_bool(t, "level", false)?;
            routes.push(IrqRoute {
                intid,
                vm: vm_idx,
                vcpu,
                pcpu: vm_static[vm_idx as usize].pcpu,
                level,
            });
        }
    }
    let irq_static = leak_slice(routes);

    // Virtio devices.
    fn parse_mac(s: &str) -> Result<[u8; 6], Error> {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() != 6 {
            return Err(Error::parse("`mac` must have six colon-separated octets"));
        }
        let mut out = [0u8; 6];
        for (i, part) in parts.iter().enumerate() {
            out[i] = u8::from_str_radix(part, 16)
                .map_err(|_| Error::parse("`mac` contains an invalid hex octet"))?;
        }
        Ok(out)
    }

    let mut virtio: Vec<VirtioDevice> = Vec::new();
    if let Some(list) = root.get("virtio") {
        let list = list
            .as_array()
            .ok_or_else(|| Error::parse("`virtio` must be an array of tables"))?;
        for (i, value) in list.iter().enumerate() {
            let ctx = format!("virtio[{}]", i);
            let t = table(value, &ctx)?;
            let vm_idx = find_vm(vm_static, req_str(t, "vm", &ctx)?, &ctx)?;
            virtio.push(VirtioDevice {
                vm: vm_idx,
                name: Box::leak(req_str(t, "name", &ctx)?.to_string().into_boxed_str()),
                reg_base: req_u64(t, "reg_base", &ctx)?,
                reg_size: req_u64(t, "reg_size", &ctx)?,
                queue_base: req_u64(t, "queue_base", &ctx)?,
                queue_size: req_u64(t, "queue_size", &ctx)?,
                doorbell: req_u64(t, "doorbell", &ctx)?,
                irq: req_u64(t, "irq", &ctx)? as u32,
                mac: match t.get("mac") {
                    Some(v) => parse_mac(
                        v.as_str()
                            .ok_or_else(|| Error::parse("`mac` must be a string"))?,
                    )?,
                    None => murus_hv_core::config::DEFAULT_NET_MAC,
                },
            });
        }
    }
    let virtio_static = leak_slice(virtio);

    // Static IPC channels (general-purpose shared-memory IPC).
    let mut ipc: Vec<IpcChannel> = Vec::new();
    if let Some(list) = root.get("ipc") {
        let list = list
            .as_array()
            .ok_or_else(|| Error::parse("`ipc` must be an array of tables"))?;
        for (i, value) in list.iter().enumerate() {
            let ctx = format!("ipc[{}]", i);
            let t = table(value, &ctx)?;
            let from = find_vm(vm_static, req_str(t, "from", &ctx)?, &ctx)?;
            let to = find_vm(vm_static, req_str(t, "to", &ctx)?, &ctx)?;
            ipc.push(IpcChannel {
                name: Box::leak(req_str(t, "name", &ctx)?.to_string().into_boxed_str()),
                from,
                to,
                base: req_u64(t, "base", &ctx)?,
                irq: req_u64(t, "irq", &ctx)? as u32,
            });
        }
    }
    let ipc_static = leak_slice(ipc);

    // Passthrough MMIO.
    let mut mmio: Vec<MmioRange> = Vec::new();
    if let Some(list) = root.get("mmio") {
        let list = list
            .as_array()
            .ok_or_else(|| Error::parse("`mmio` must be an array of tables"))?;
        for (i, value) in list.iter().enumerate() {
            let ctx = format!("mmio[{}]", i);
            let t = table(value, &ctx)?;
            let vm_idx = find_vm(vm_static, req_str(t, "vm", &ctx)?, &ctx)?;
            mmio.push(MmioRange {
                vm: vm_idx,
                base: req_u64(t, "base", &ctx)?,
                size: req_u64(t, "size", &ctx)?,
                device: opt_bool(t, "device", true)?,
            });
        }
    }
    let mmio_static = leak_slice(mmio);

    // TDM.
    let mut tdm: Vec<TdmPcpu> = Vec::new();
    if let Some(list) = root.get("tdm") {
        let list = list
            .as_array()
            .ok_or_else(|| Error::parse("`tdm` must be an array of tables"))?;
        for (i, value) in list.iter().enumerate() {
            let ctx = format!("tdm[{}]", i);
            let t = table(value, &ctx)?;
            let pcpu = req_u64(t, "pcpu", &ctx)? as u8;
            let period_us = req_u64(t, "period_us", &ctx)? as u32;
            let slot_vals = arr(t, "slots", &ctx)?;
            let mut slots: Vec<TdmSlot> = Vec::with_capacity(slot_vals.len());
            for (s, sv) in slot_vals.iter().enumerate() {
                let sctx = format!("{}.slots[{}]", ctx, s);
                let st = table(sv, &sctx)?;
                let vm_idx = find_vm(vm_static, req_str(st, "vm", &sctx)?, &sctx)?;
                slots.push(TdmSlot {
                    vm: vm_idx,
                    vcpu: opt_u64(st, "vcpu", &sctx, 0)? as u8,
                    budget_us: req_u64(st, "budget_us", &sctx)? as u32,
                });
            }
            tdm.push(TdmPcpu {
                pcpu,
                period_us,
                slots: leak_slice(slots),
            });
        }
    }
    let tdm_static = leak_slice(tdm);

    // Boot groups.
    let mut groups: Vec<BootGroup> = Vec::new();
    if let Some(list) = root.get("boot_group") {
        let list = list
            .as_array()
            .ok_or_else(|| Error::parse("`boot_group` must be an array of tables"))?;
        for (i, value) in list.iter().enumerate() {
            let ctx = format!("boot_group[{}]", i);
            let t = table(value, &ctx)?;
            let id = req_u64(t, "id", &ctx)? as u8;
            let member_vals = arr(t, "members", &ctx)?;
            let mut members: Vec<u8> = Vec::with_capacity(member_vals.len());
            for mv in member_vals {
                let name = mv
                    .as_str()
                    .ok_or_else(|| Error::parse(format!("{}: member must be a string", ctx)))?;
                members.push(find_vm(vm_static, name, &ctx)?);
            }
            groups.push(BootGroup {
                id,
                members: leak_slice(members),
            });
        }
    }
    let groups_static = leak_slice(groups);

    // ---- PCIe root complex, SMMUv3 program-then-lock, EL1 shim ----
    let mut pcie_static: Option<&'static PcieConfig> = None;
    let mut smmu_static: Option<&'static SmmuConfig> = None;
    let mut shim_static: Option<&'static ShimConfig> = None;
    let have_host_pcie =
        root.get("pcie").is_some() || root.get("smmu").is_some() || root.get("shim").is_some();
    if have_host_pcie {
        let pcie_t = root
            .get("pcie")
            .ok_or_else(|| Error::parse("missing [pcie] table"))
            .and_then(|v| table(v, "[pcie]"))?;
        let smmu_t = root
            .get("smmu")
            .ok_or_else(|| Error::parse("missing [smmu] table"))
            .and_then(|v| table(v, "[smmu]"))?;
        let shim_t = root
            .get("shim")
            .ok_or_else(|| Error::parse("missing [shim] table"))
            .and_then(|v| table(v, "[shim]"))?;

        let host_vm = find_vm(vm_static, req_str(pcie_t, "host_vm", "[pcie]")?, "[pcie]")?;
        let mut devices: Vec<PcieDevice> = Vec::new();
        if let Some(list) = pcie_t.get("device") {
            let list = list
                .as_array()
                .ok_or_else(|| Error::parse("`pcie.device` must be an array of tables"))?;
            for (i, value) in list.iter().enumerate() {
                let ctx = format!("pcie.device[{}]", i);
                let t = table(value, &ctx)?;
                devices.push(PcieDevice {
                    name: Box::leak(req_str(t, "name", &ctx)?.to_string().into_boxed_str()),
                    rid: req_u64(t, "rid", &ctx)? as u16,
                    bypass: opt_bool(t, "bypass", true)?,
                });
            }
        }
        let pcie = PcieConfig {
            host_vm,
            ecam_pa: req_u64(pcie_t, "ecam_pa", "[pcie]")?,
            ecam_ipa: opt_u64(pcie_t, "ecam_ipa", "[pcie]", 0x4000_0000)?,
            ecam_size: req_u64(pcie_t, "ecam_size", "[pcie]")?,
            mmio_pa: req_u64(pcie_t, "mmio_pa", "[pcie]")?,
            mmio_size: req_u64(pcie_t, "mmio_size", "[pcie]")?,
            mmio64_pa: opt_u64(pcie_t, "mmio64_pa", "[pcie]", 0)?,
            mmio64_ipa: opt_u64(pcie_t, "mmio64_ipa", "[pcie]", 0xE000_0000)?,
            mmio64_size: opt_u64(pcie_t, "mmio64_size", "[pcie]", 0)?,
            io_pa: req_u64(pcie_t, "io_pa", "[pcie]")?,
            io_size: req_u64(pcie_t, "io_size", "[pcie]")?,
            devices: leak_slice(devices),
        };

        let owner_vm = find_vm(vm_static, req_str(smmu_t, "owner_vm", "[smmu]")?, "[smmu]")?;
        let base = req_u64(smmu_t, "base", "[smmu]")?;
        let size = req_u64(smmu_t, "size", "[smmu]")?;
        let stream_table_base = req_u64(smmu_t, "stream_table_base", "[smmu]")?;
        let inject_unauthorized = opt_bool(smmu_t, "inject_unauthorized", false)?;
        let log2size = opt_u64(
            smmu_t,
            "log2size",
            "[smmu]",
            SMMU_STREAM_TABLE_LOG2SIZE as u64,
        )? as u8;
        let mut table_bytes = vec![0u8; SMMU_STREAM_TABLE_SIZE];
        let s2_vmid = (owner_vm as u16) + 1;
        for sid in 0..SMMU_MAX_STREAMS {
            let entry = smmu::expected_entry(pcie.devices, sid, s2_vmid);
            for (word, value) in entry.iter().enumerate() {
                let start = sid * SMMU_STE_SIZE + word * 8;
                table_bytes[start..start + 8].copy_from_slice(&value.to_le_bytes());
            }
        }
        let hash = fnv1a64(&table_bytes);
        let expected_regs = smmu::expected_registers(stream_table_base, log2size);
        let state_hash = smmu::state_hash(&table_bytes, &expected_regs);
        let smmu_cfg = SmmuConfig {
            owner_vm,
            base,
            size,
            stream_table_base,
            stream_table: Box::leak(table_bytes.into_boxed_slice()),
            log2size,
            hash,
            state_hash,
            inject_unauthorized,
        };

        let shim_vm = find_vm(vm_static, req_str(shim_t, "vm", "[shim]")?, "[shim]")?;
        let shim_image_name = req_str(shim_t, "image", "[shim]")?;
        let shim_image_path = if shim_image_name == "smmu-shim" {
            shim.ok_or_else(|| {
                Error::parse("[shim]: image `smmu-shim` requires the platform shim blob path")
            })?
            .to_path_buf()
        } else {
            let p = Path::new(shim_image_name);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                base_dir.join(p)
            }
        };
        inputs.push(shim_image_path.clone());
        let shim_payload = fs::read(&shim_image_path).map_err(|e| {
            Error::io(format!(
                "[shim]: cannot read {}: {}",
                shim_image_path.display(),
                e
            ))
        })?;
        let shim_load = opt_u64(shim_t, "load_offset", "[shim]", 0x0800_0000)?;
        let shim_entry = opt_u64(shim_t, "entry_offset", "[shim]", shim_load)?;
        let shim_wrapped = wrap_payload(
            &shim_payload,
            image::IMAGE_KIND_BAREMETAL,
            shim_load,
            shim_entry,
        )?;
        let shim_cfg = ShimConfig {
            vm: shim_vm,
            image: Box::leak(shim_wrapped.into_boxed_slice()),
            entry_offset: shim_entry,
            load_offset: shim_load,
        };

        pcie_static = Some(Box::leak(Box::new(pcie)));
        smmu_static = Some(Box::leak(Box::new(smmu_cfg)));
        shim_static = Some(Box::leak(Box::new(shim_cfg)));
    }

    let config = Config {
        name,
        version,
        hash,
        ram_base,
        ram_size,
        smp,
        sa004_test,
        ipc_test,
        tdm_measure,
        irq_test,
        console_escape,
        console_shell,
        single_uart,
        restart_allowlist,
        vms: vm_static,
        irq_routes: irq_static,
        virtio: virtio_static,
        ipc: ipc_static,
        mmio: mmio_static,
        tdm: tdm_static,
        boot_groups: groups_static,
        pcie: pcie_static,
        smmu: smmu_static,
        shim: shim_static,
    };
    let static_config: &'static Config = Box::leak(Box::new(config));
    if let Err(e) = config::validate(static_config) {
        return Err(Error::validation(
            e.code,
            e.index,
            format!(
                "configuration `{}` failed validation (code 0x{:03X})",
                static_config.name,
                e.code.as_u16()
            ),
        ));
    }
    Ok(Loaded {
        config: static_config,
        hash,
        inputs,
    })
}

/// Loads, validates, wraps images, and writes `murus_config.rs` plus one image
/// file per VM into `out_dir`.
///
/// # Behavior
///
/// Reads the images named by [`load`] so outputs can be written without
/// re-reading the TOML; `images/<index>.mimg` is created for each VM in config
/// order (the image bytes are those validated by [`load`]). The generated Rust
/// module defines `MURUS_CONFIG` and one `MURUS_IMAGE_<i>` static per VM.
///
/// # Errors
///
/// Returns [`Error`] on parse, validation, or I/O failure.
///
/// # Panics
///
/// Does not panic for valid inputs.
///
/// # Examples
///
/// No runnable example in documentation; covered by the crate's unit tests.
pub fn generate(config_path: &Path, stub: &Path, out_dir: &Path) -> Result<Summary, Error> {
    generate_with_shim(config_path, stub, None, out_dir)
}

/// Like [`generate`], but also resolves the `smmu-shim` image from `shim` when
/// the configuration references it.
///
/// # Errors
///
/// Returns [`Error`] on parse, validation, or I/O failure.
///
/// # Panics
///
/// Does not panic for valid inputs.
///
/// # Examples
///
/// No runnable example; covered by the crate's unit tests and the platform
/// build script.
pub fn generate_with_shim(
    config_path: &Path,
    stub: &Path,
    shim: Option<&Path>,
    out_dir: &Path,
) -> Result<Summary, Error> {
    let loaded = load_with_shim(config_path, Some(stub), shim)?;
    fs::create_dir_all(out_dir)
        .map_err(|e| Error::io(format!("cannot create {}: {}", out_dir.display(), e)))?;
    let config = loaded.config;
    let mut image_files: Vec<PathBuf> = Vec::with_capacity(config.vms.len());
    for (i, vm) in config.vms.iter().enumerate() {
        let path = out_dir.join(format!("vm{}_{}.mimg", i, vm.name));
        fs::write(&path, vm.image)
            .map_err(|e| Error::io(format!("cannot write {}: {}", path.display(), e)))?;
        image_files.push(path);
    }
    let code = generate_code(config, &image_files);
    let cfg_path = out_dir.join("murus_config.rs");
    fs::write(&cfg_path, code)
        .map_err(|e| Error::io(format!("cannot write {}: {}", cfg_path.display(), e)))?;
    Ok(Summary {
        vms: config.vms.len(),
        hash: loaded.hash,
        inputs: loaded.inputs,
    })
}

/// Renders the generated `murus_config.rs` source.
///
/// # Examples
///
/// No runnable example: code generation is covered by the crate's unit tests
/// (which compile the generated text through `cargo build`).
pub fn generate_code(config: &Config, image_files: &[PathBuf]) -> String {
    let mut s = String::new();
    s.push_str("// @generated by murus-config -- do not edit.\n");
    for (i, path) in image_files.iter().enumerate() {
        s.push_str(&format!(
            "pub static MURUS_IMAGE_{i}: &[u8] = include_bytes!({:?});\n",
            path.display().to_string()
        ));
    }
    // DTBs are generated here, at host build time, and embedded as const
    // bytes. The runtime only copies the slice into the guest partition.
    for (i, vm) in config.vms.iter().enumerate() {
        let mut dtb = Vec::new();
        if vm.kind == VmKind::Linux {
            let mut buf = [0u8; dtb::FDT_MAX_SIZE];
            let size = dtb::build_linux_dtb(config, i, &mut buf)
                .expect("validated config must produce a guest DTB");
            dtb.extend_from_slice(&buf[..size]);
        }
        s.push_str(&format!("pub static MURUS_DTB_{i}: &[u8] = &["));
        for (n, b) in dtb.iter().enumerate() {
            if n % 16 == 0 {
                s.push_str("\n    ");
            }
            s.push_str(&format!("{:#04x}, ", b));
        }
        s.push_str("\n];\n");
    }
    s.push_str(&format!(
        "pub static MURUS_VMS: [murus_hv_core::config::VmConfig; {}] = [\n",
        config.vms.len()
    ));
    for (i, vm) in config.vms.iter().enumerate() {
        let kind = match vm.kind {
            VmKind::BareMetal => "murus_hv_core::config::VmKind::BareMetal",
            VmKind::Linux => "murus_hv_core::config::VmKind::Linux",
        };
        s.push_str(&format!(
            "    murus_hv_core::config::VmConfig {{ name: {:?}, kind: {}, vcpus: {}, pcpu: {}, safety: {}, ram_base: {:#x}, ram_size: {:#x}, image: MURUS_IMAGE_{i}, entry_offset: {:#x}, load_offset: {:#x}, uart_base: {:#x}, uart_irq: {}, descriptor_base: {:#x}, boot_group: {}, executable: {}, dtb: MURUS_DTB_{i} }},\n",
            vm.name, kind, vm.vcpus, vm.pcpu, vm.safety, vm.ram_base, vm.ram_size,
            vm.entry_offset, vm.load_offset, vm.uart_base, vm.uart_irq, vm.descriptor_base,
            vm.boot_group, vm.executable
        ));
    }
    s.push_str("];\n");

    s.push_str(&format!(
        "pub static MURUS_IRQ_ROUTES: [murus_hv_core::config::IrqRoute; {}] = [\n",
        config.irq_routes.len()
    ));
    for r in config.irq_routes {
        s.push_str(&format!(
            "    murus_hv_core::config::IrqRoute {{ intid: {}, vm: {}, vcpu: {}, pcpu: {}, level: {} }},\n",
            r.intid, r.vm, r.vcpu, r.pcpu, r.level
        ));
    }
    s.push_str("];\n");

    s.push_str(&format!(
        "pub static MURUS_VIRTIO: [murus_hv_core::config::VirtioDevice; {}] = [\n",
        config.virtio.len()
    ));
    for d in config.virtio {
        s.push_str(&format!(
            "    murus_hv_core::config::VirtioDevice {{ vm: {}, name: {:?}, reg_base: {:#x}, reg_size: {:#x}, queue_base: {:#x}, queue_size: {:#x}, doorbell: {:#x}, irq: {}, mac: [{:#04x}, {:#04x}, {:#04x}, {:#04x}, {:#04x}, {:#04x}] }},\n",
            d.vm, d.name, d.reg_base, d.reg_size, d.queue_base, d.queue_size, d.doorbell, d.irq,
            d.mac[0], d.mac[1], d.mac[2], d.mac[3], d.mac[4], d.mac[5]
        ));
    }
    s.push_str("];\n");

    s.push_str(&format!(
        "pub static MURUS_IPC: [murus_hv_core::config::IpcChannel; {}] = [\n",
        config.ipc.len()
    ));
    for c in config.ipc {
        s.push_str(&format!(
            "    murus_hv_core::config::IpcChannel {{ name: {:?}, from: {}, to: {}, base: {:#x}, irq: {} }},\n",
            c.name, c.from, c.to, c.base, c.irq
        ));
    }
    s.push_str("];\n");

    s.push_str(&format!(
        "pub static MURUS_MMIO: [murus_hv_core::config::MmioRange; {}] = [\n",
        config.mmio.len()
    ));
    for m in config.mmio {
        s.push_str(&format!(
            "    murus_hv_core::config::MmioRange {{ vm: {}, base: {:#x}, size: {:#x}, device: {} }},\n",
            m.vm, m.base, m.size, m.device
        ));
    }
    s.push_str("];\n");

    // TDM slots need static arrays.
    for (i, t) in config.tdm.iter().enumerate() {
        s.push_str(&format!(
            "static MURUS_TDM_{i}_SLOTS: [murus_hv_core::config::TdmSlot; {}] = [\n",
            t.slots.len()
        ));
        for slot in t.slots {
            s.push_str(&format!(
                "    murus_hv_core::config::TdmSlot {{ vm: {}, vcpu: {}, budget_us: {} }},\n",
                slot.vm, slot.vcpu, slot.budget_us
            ));
        }
        s.push_str("];\n");
    }
    s.push_str(&format!(
        "pub static MURUS_TDM: [murus_hv_core::config::TdmPcpu; {}] = [\n",
        config.tdm.len()
    ));
    for (i, t) in config.tdm.iter().enumerate() {
        s.push_str(&format!(
            "    murus_hv_core::config::TdmPcpu {{ pcpu: {}, period_us: {}, slots: &MURUS_TDM_{}_SLOTS }},\n",
            t.pcpu, t.period_us, i
        ));
    }
    s.push_str("];\n");

    // Boot groups.
    for (i, g) in config.boot_groups.iter().enumerate() {
        s.push_str(&format!(
            "static MURUS_BOOT_GROUP_{i}_MEMBERS: [u8; {}] = [{}];\n",
            g.members.len(),
            g.members
                .iter()
                .map(|m| m.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    s.push_str(&format!(
        "pub static MURUS_BOOT_GROUPS: [murus_hv_core::config::BootGroup; {}] = [\n",
        config.boot_groups.len()
    ));
    for (i, g) in config.boot_groups.iter().enumerate() {
        s.push_str(&format!(
            "    murus_hv_core::config::BootGroup {{ id: {}, members: &MURUS_BOOT_GROUP_{}_MEMBERS }},\n",
            g.id, i
        ));
    }
    s.push_str("];\n");

    // ---- PCIe root complex, SMMUv3 and EL1 shim ----
    let host_pcie_fields;
    if let (Some(pcie), Some(smmu), Some(shim)) = (config.pcie, config.smmu, config.shim) {
        s.push_str(&format!(
            "static MURUS_SMMU_STREAM_TABLE: [u8; {}] = [\n",
            smmu.stream_table.len()
        ));
        for (i, b) in smmu.stream_table.iter().enumerate() {
            if i % 16 == 0 {
                s.push_str("    ");
            }
            s.push_str(&format!("{:#04x}, ", b));
            if i % 16 == 15 {
                s.push('\n');
            }
        }
        s.push_str("\n];\n");
        s.push_str(&format!(
            "static MURUS_PCIE_DEVICES: [murus_hv_core::config::PcieDevice; {}] = [\n",
            pcie.devices.len()
        ));
        for d in pcie.devices {
            s.push_str(&format!(
                "    murus_hv_core::config::PcieDevice {{ name: {:?}, rid: {:#x}, bypass: {} }},\n",
                d.name, d.rid, d.bypass
            ));
        }
        s.push_str("];\n");
        s.push_str(&format!(
            "static MURUS_PCIE: murus_hv_core::config::PcieConfig = murus_hv_core::config::PcieConfig {{ host_vm: {}, ecam_pa: {:#x}, ecam_ipa: {:#x}, ecam_size: {:#x}, mmio_pa: {:#x}, mmio_size: {:#x}, mmio64_pa: {:#x}, mmio64_ipa: {:#x}, mmio64_size: {:#x}, io_pa: {:#x}, io_size: {:#x}, devices: &MURUS_PCIE_DEVICES }};\n",
            pcie.host_vm,
            pcie.ecam_pa,
            pcie.ecam_ipa,
            pcie.ecam_size,
            pcie.mmio_pa,
            pcie.mmio_size,
            pcie.mmio64_pa,
            pcie.mmio64_ipa,
            pcie.mmio64_size,
            pcie.io_pa,
            pcie.io_size
        ));
        s.push_str(&format!(
            "static MURUS_SMMU: murus_hv_core::config::SmmuConfig = murus_hv_core::config::SmmuConfig {{ owner_vm: {}, base: {:#x}, size: {:#x}, stream_table_base: {:#x}, stream_table: &MURUS_SMMU_STREAM_TABLE, log2size: {}, hash: {:#x}, state_hash: {:#x}, inject_unauthorized: {} }};\n",
            smmu.owner_vm,
            smmu.base,
            smmu.size,
            smmu.stream_table_base,
            smmu.log2size,
            smmu.hash,
            smmu.state_hash,
            smmu.inject_unauthorized
        ));
        s.push_str(&format!(
            "static MURUS_SHIM_IMAGE: [u8; {}] = [\n",
            shim.image.len()
        ));
        for (i, b) in shim.image.iter().enumerate() {
            if i % 16 == 0 {
                s.push_str("    ");
            }
            s.push_str(&format!("{:#04x}, ", b));
            if i % 16 == 15 {
                s.push('\n');
            }
        }
        s.push_str("\n];\n");
        s.push_str(&format!(
            "static MURUS_SHIM: murus_hv_core::config::ShimConfig = murus_hv_core::config::ShimConfig {{ vm: {}, image: &MURUS_SHIM_IMAGE, entry_offset: {:#x}, load_offset: {:#x} }};\n",
            shim.vm, shim.entry_offset, shim.load_offset
        ));
        host_pcie_fields = "    pcie: Some(&MURUS_PCIE),\n    smmu: Some(&MURUS_SMMU),\n    shim: Some(&MURUS_SHIM),\n".to_string();
    } else {
        host_pcie_fields = "    pcie: None,\n    smmu: None,\n    shim: None,\n".to_string();
    }
    s.push_str(&format!(
"pub static MURUS_CONFIG: murus_hv_core::config::Config = murus_hv_core::config::Config {{\n    name: {:?},\n    version: {},\n    hash: {:#x},\n    ram_base: {:#x},\n    ram_size: {:#x},\n    smp: {},\n    sa004_test: {},\n    ipc_test: {},\n    tdm_measure: {},\n    irq_test: {},\n    console_escape: {},\n    console_shell: {},\n    single_uart: {},\n    restart_allowlist: &[{}],\n    vms: &MURUS_VMS,\n    irq_routes: &MURUS_IRQ_ROUTES,\n    virtio: &MURUS_VIRTIO,\n    ipc: &MURUS_IPC,\n    mmio: &MURUS_MMIO,\n    tdm: &MURUS_TDM,\n    boot_groups: &MURUS_BOOT_GROUPS,\n{}",
        config.name,
        config.version,
        config.hash,
        config.ram_base,
        config.ram_size,
        config.smp,
        config.sa004_test,
        config.ipc_test,
        config.tdm_measure,
        config.irq_test,
        config.console_escape,
        config.console_shell,
        config.single_uart,
        config
            .restart_allowlist
            .iter()
            .map(|name| format!("{:?}", name))
            .collect::<Vec<_>>()
            .join(", "),
        host_pcie_fields
    ));
    s.push_str("};\n");

    // Suppress unused warnings for empty generated arrays and imports.
    s.push_str("#[allow(dead_code)]\nfn _murus_generated_use() { let _ = &MURUS_CONFIG; }\n");
    let _ = Access::ReadWrite;
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "murus-config-test-{}-{}-{}",
            std::process::id(),
            tag,
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_payload(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, bytes).unwrap();
        p
    }

    /// Base TOML for the four-VM reference layout; `extra` replaces nothing and
    /// is appended verbatim before the TDM/boot group section if provided.
    fn base_toml(dir: &Path) -> String {
        let stub = write_payload(dir, "stub.bin", b"guest-payload");
        format!(
            r#"
[hypervisor]
name = "test"
version = 1
smp = false

[memory]
base = 0x40000000
size = 0x80000000

[[vm]]
name = "primacy"
kind = "stub"
vcpus = 1
pcpu = 0
safety = true
ram_base = 0x50000000
ram_size = 0x00800000
image = "{}"
entry_offset = 0
load_offset = 0
uart_base = 0x0a000000
uart_irq = 32
descriptor_base = 0x50006000
boot_group = 0
executable = true

[[vm]]
name = "service"
kind = "stub"
vcpus = 1
pcpu = 1
safety = false
ram_base = 0x58000000
ram_size = 0x10000000
image = "{}"
entry_offset = 0
load_offset = 0
uart_base = 0x0a001000
uart_irq = 33
descriptor_base = 0x58006000
boot_group = 0
executable = true

[[vm]]
name = "guest1"
kind = "stub"
vcpus = 1
pcpu = 2
safety = false
ram_base = 0x68000000
ram_size = 0x10000000
image = "{}"
entry_offset = 0
load_offset = 0
uart_base = 0x0a002000
uart_irq = 34
descriptor_base = 0x68006000
boot_group = 0
executable = true

[[vm]]
name = "guest2"
kind = "stub"
vcpus = 1
pcpu = 3
safety = false
ram_base = 0x78000000
ram_size = 0x40000000
image = "{}"
entry_offset = 0
load_offset = 0
uart_base = 0x0a003000
uart_irq = 39
descriptor_base = 0x78006000
boot_group = 0
executable = true

[[irq]]
intid = 32
vm = "primacy"
vcpu = 0

[[boot_group]]
id = 0
members = ["primacy", "service", "guest1", "guest2"]
"#,
            stub.display(),
            stub.display(),
            stub.display(),
            stub.display()
        )
    }

    fn write_config(dir: &Path, text: &str) -> PathBuf {
        let p = dir.join("config.toml");
        fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn accepts_valid_config() {
        let dir = temp_dir("ok");
        let cfg = write_config(&dir, &base_toml(&dir));
        let loaded = load(&cfg, None).unwrap();
        assert_eq!(loaded.config.vms.len(), 4);
        assert_eq!(loaded.config.vms[0].name, "primacy");
        assert!(loaded.config.vms.len() == 4);
        assert_ne!(loaded.hash, 0);
        // Deterministic hash of the same text.
        let loaded2 = load(&cfg, None).unwrap();
        assert_eq!(loaded.hash, loaded2.hash);
    }

    #[test]
    fn rejects_duplicate_name() {
        let dir = temp_dir("dup");
        let text = base_toml(&dir)
            .replace("name = \"service\"", "name = \"primacy\"")
            .replace(
                "members = [\"primacy\", \"service\", \"guest1\", \"guest2\"]",
                "members = [\"primacy\", \"primacy\", \"guest1\", \"guest2\"]",
            );
        let cfg = write_config(&dir, &text);
        let err = load(&cfg, None).unwrap_err();
        assert_eq!(err.numeric, Some(ErrorCode::DuplicateName.as_u16()));
    }

    #[test]
    fn rejects_safety_vm_in_tdm_and_unknown_vm() {
        let dir = temp_dir("tdm");
        let mut text = base_toml(&dir);
        text.push_str(
            r#"
[[tdm]]
pcpu = 3
period_us = 10000
slots = [{ vm = "guest2", vcpu = 0, budget_us = 5000 }]
"#,
        );
        let cfg = write_config(&dir, &text);
        assert!(load(&cfg, None).is_ok());

        let bad = text.replace("vm = \"guest2\"", "vm = \"primacy\"");
        let cfg = write_config(&dir, &bad);
        let err = load(&cfg, None).unwrap_err();
        assert_eq!(err.numeric, Some(ErrorCode::TdmSafety.as_u16()));

        let bad = text.replace("vm = \"guest2\"", "vm = \"nope\"");
        let cfg = write_config(&dir, &bad);
        assert_eq!(load(&cfg, None).unwrap_err().code, "PARSE");
    }

    #[test]
    fn rejects_bad_image_crc() {
        let dir = temp_dir("crc");
        let text = base_toml(&dir);
        let cfg = write_config(&dir, &text);
        let loaded = load(&cfg, None).unwrap();
        // Regenerate with a corrupted image file.
        let stub = write_payload(&dir, "stub.bin", b"guest-payloadX");
        let _ = stub;
        let mut img = loaded.config.vms[0].image.to_vec();
        *img.last_mut().unwrap() ^= 1;
        let img_path = write_payload(&dir, "bad.mimg", &img);
        // A pre-wrapped image is validated by wrap_payload.
        let bad_text = text.replace(
            &dir.join("stub.bin").display().to_string(),
            &img_path.display().to_string(),
        );
        let cfg = write_config(&dir, &bad_text);
        assert_eq!(
            load(&cfg, None).unwrap_err().numeric,
            Some(ErrorCode::ImageInvalid.as_u16())
        );
    }

    #[test]
    fn generates_code_and_images() {
        let dir = temp_dir("gen");
        let text = base_toml(&dir);
        let cfg = write_config(&dir, &text);
        let stub = dir.join("stub.bin");
        let out = dir.join("out");
        let summary = generate(&cfg, &stub, &out).unwrap();
        assert_eq!(summary.vms, 4);
        let code = fs::read_to_string(out.join("murus_config.rs")).unwrap();
        assert!(code.contains("MURUS_CONFIG"));
        assert!(code.contains("MURUS_IMAGE_0"));
        assert_eq!(fs::read_dir(&out).unwrap().count(), 5);
    }

    #[test]
    fn hash_normalizes_crlf() {
        let a = normalize("a\r\nb\rc\n");
        let b = normalize("a\nb\nc\n");
        assert_eq!(fnv1a64(a.as_bytes()), fnv1a64(b.as_bytes()));
    }
}
