//! macOS SMC 传感器读取：CPU 温度与风扇转速。
//!
//! AppleSMC 是私有 user client，通过 IOKit C 接口按结构体调用：
//! 先 `SMC_CMD_READ_KEYINFO` 取长度/类型，再 `SMC_CMD_READ_BYTES` 取值。
//! 结构体布局与 smctemp/osx-cpu-temp 一致（关键偏移：key@0、keyInfo.dataSize@28、
//! dataType@32、data8@42、data32@44、bytes@48，总长 80）。

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// (CPU 温度 °C, 风扇转速 RPM)
pub type Thermal = (Option<f32>, Option<u32>);

/// 每次采样要探测的 CPU 温度键（按序取第一个落在合理区间的值）。
/// Apple Silicon 各代键位不同（参考 stats/smctemp），Intel 用 TC0*。
const CPU_TEMP_KEYS: &[&str] = &[
    "Tp1t", "Tp01", "Tp05", "Tp09", "Tp0f", "Tp04", "Tp08", "Tp0D", "Tp0C", "Tp0G", "Tp0K", "Tp1h",
    "Tp1p", "Tp1l", "Tp0n", "Tp0j", "Tp0r", "TC0D", "TC0E", "TC0F", "TC0P",
];

/// 温度合理区间（°C）：区间外的读数视为无效传感器。
const TEMP_VALID_RANGE: std::ops::Range<f32> = 10.0..120.0;

const KERNEL_INDEX_SMC: u32 = 2;
const SMC_CMD_READ_BYTES: u8 = 5;
const SMC_CMD_READ_KEYINFO: u8 = 9;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const std::os::raw::c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, task: u32, owning_type: u32, connect: *mut u32) -> i32;
    fn IOServiceClose(connect: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input_struct: *const c_void,
        input_struct_size: usize,
        output_struct: *mut c_void,
        output_struct_size: *mut usize,
    ) -> i32;
    // mach_task_self_ 是数据符号（全局变量存当前 task port），不是函数
    static mach_task_self_: u32;
}

#[repr(C)]
struct SmcVersions {
    major: u8,
    minor: u8,
    build: u8,
    reserved: [u8; 1],
    release: u16,
}

#[repr(C)]
struct SmcPLimitData {
    version: u16,
    length: u16,
    cpu_p_limit: u32,
    gpu_p_limit: u32,
    mem_p_limit: u32,
}

#[repr(C)]
struct SmcKeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
struct SmcKeyData {
    key: u32,
    vers: SmcVersions,
    p_limit_data: SmcPLimitData,
    key_info: SmcKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

impl SmcKeyData {
    fn zeroed() -> Self {
        Self {
            key: 0,
            vers: SmcVersions {
                major: 0,
                minor: 0,
                build: 0,
                reserved: [0],
                release: 0,
            },
            p_limit_data: SmcPLimitData {
                version: 0,
                length: 0,
                cpu_p_limit: 0,
                gpu_p_limit: 0,
                mem_p_limit: 0,
            },
            key_info: SmcKeyInfo {
                data_size: 0,
                data_type: 0,
                data_attributes: 0,
            },
            result: 0,
            status: 0,
            data8: 0,
            data32: 0,
            bytes: [0; 32],
        }
    }
}

/// 4 字符键 → u32（大端组合，与 strtoul(key, 4, 16) 等价）。
fn key_to_u32(key: &str) -> u32 {
    key.bytes()
        .take(4)
        .fold(0u32, |acc, b| (acc << 8) | u32::from(b))
}

/// dataType u32 → 4 字符（大端还原，与 smctemp ultostr 一致）。
fn type_to_str(value: u32) -> [u8; 4] {
    [
        (value >> 24) as u8,
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
    ]
}

/// 一次 AppleSMC 连接会话，drop 时关闭。
struct SmcConnection(u32);

impl SmcConnection {
    fn open() -> Option<Self> {
        unsafe {
            let name = b"AppleSMC\0";
            let matching = IOServiceMatching(name.as_ptr() as *const std::os::raw::c_char);
            if matching.is_null() {
                return None;
            }
            // kIOMainPortDefault = 0；服务引用计数交给 IOServiceGetMatchingService，
            // 必须 release 防泄漏
            let device = IOServiceGetMatchingService(0, matching);
            if device == 0 {
                return None;
            }
            let mut conn = 0u32;
            let result = IOServiceOpen(device, mach_task_self_, 0, &mut conn);
            IOObjectRelease(device);
            if result == 0 && conn != 0 {
                Some(Self(conn))
            } else {
                None
            }
        }
    }

    fn call(&self, input: &mut SmcKeyData) -> Option<SmcKeyData> {
        let mut output = SmcKeyData::zeroed();
        let result = unsafe {
            IOConnectCallStructMethod(
                self.0,
                KERNEL_INDEX_SMC,
                input as *const SmcKeyData as *const c_void,
                std::mem::size_of::<SmcKeyData>(),
                &mut output as *mut SmcKeyData as *mut c_void,
                &mut std::mem::size_of::<SmcKeyData>(),
            )
        };
        if result == 0 { Some(output) } else { None }
    }

    /// 读取一个 SMC 键的原始字节（先查 keyInfo 拿长度，再读值）。
    fn read_key(&self, key: &str) -> Option<([u8; 4], usize, [u8; 32])> {
        let mut input = SmcKeyData::zeroed();
        input.key = key_to_u32(key);
        input.data8 = SMC_CMD_READ_KEYINFO;
        let info = self.call(&mut input)?;
        let data_size = info.key_info.data_size as usize;
        if data_size == 0 || data_size > 32 {
            return None;
        }
        input.key_info.data_size = info.key_info.data_size;
        input.data8 = SMC_CMD_READ_BYTES;
        let value = self.call(&mut input)?;
        Some((type_to_str(info.key_info.data_type), data_size, value.bytes))
    }
}

impl Drop for SmcConnection {
    fn drop(&mut self) {
        unsafe { IOServiceClose(self.0) };
    }
}

/// 按 dataType 解码为数值（覆盖温度/转速会用到的类型，参考 smctemp ReadValue）。
fn decode(data_type: [u8; 4], data_size: usize, bytes: &[u8; 32]) -> Option<f64> {
    let be16 = |i: usize| u16::from_be_bytes([bytes[i], bytes[i + 1]]);
    let type_str = std::str::from_utf8(&data_type).ok()?;
    Some(match (type_str, data_size) {
        ("flt ", _) => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64,
        ("fpe2", 2) => f64::from(be16(0)) / 4.0,
        ("sp78", 2) => f64::from(be16(0) as i16) / 256.0,
        ("sp87", 2) => f64::from(be16(0) as i16) / 128.0,
        ("sp96", 2) => f64::from(be16(0) as i16) / 64.0,
        ("ui8 ", 1) => f64::from(bytes[0]),
        ("ui16", 2) => f64::from(be16(0)),
        ("ui32", 4) => f64::from(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        _ => return None,
    })
}

/// 读一个键并解码为数值。
fn read_value(conn: &SmcConnection, key: &str) -> Option<f64> {
    let (data_type, data_size, bytes) = conn.read_key(key)?;
    decode(data_type, data_size, &bytes)
}

/// 热量读数缓存：主窗口/状态浮层/悬浮条共用同一采样器时序（3s 轮询），
/// 短 TTL 去重避免同进程并发打开多个 AppleSMC 连接。
static THERMO_CACHE: Mutex<Option<(Instant, Thermal)>> = Mutex::new(None);
const THERMO_TTL: Duration = Duration::from_millis(1500);

/// CPU 温度 + 风扇转速快照（带 TTL 缓存）。
pub fn thermal_snapshot() -> Thermal {
    if let Ok(guard) = THERMO_CACHE.lock()
        && let Some((at, value)) = *guard
        && at.elapsed() < THERMO_TTL
    {
        return value;
    }
    let value = read_thermal();
    if let Ok(mut guard) = THERMO_CACHE.lock() {
        *guard = Some((Instant::now(), value));
    }
    value
}

/// 实际读取：按候选键序探测温度（取第一个落在合理区间的读数），
/// 有风扇（FNum≥1）再读 F0Ac 当前转速；读取失败或机型无传感器返回 None。
fn read_thermal() -> Thermal {
    let conn = match SmcConnection::open() {
        Some(c) => c,
        None => return (None, None),
    };
    let temp = CPU_TEMP_KEYS.iter().find_map(|key| {
        read_value(&conn, key)
            .map(|v| v as f32)
            .filter(|v| TEMP_VALID_RANGE.contains(v))
    });
    let fan = read_value(&conn, "FNum")
        .filter(|count| *count >= 1.0)
        .and_then(|_| read_value(&conn, "F0Ac"))
        .filter(|rpm| *rpm > 0.0 && *rpm <= 30_000.0)
        .map(|rpm| rpm.round() as u32);
    (temp, fan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smc_reads_cpu_temp_and_fan() {
        // 真机读取：失败时断言 None（等价于「传感器不可用」的正常降级路径）
        let (temp, fan) = thermal_snapshot();
        if let Some(t) = temp {
            assert!(TEMP_VALID_RANGE.contains(&t), "温度读数应在合理区间: {t}");
        }
        if let Some(r) = fan {
            assert!((1..=30_000).contains(&r), "转速读数应合理: {r}");
        }
    }

    #[test]
    fn key_encoding_matches_smctemp() {
        assert_eq!(key_to_u32("Tp01"), 0x5470_3031);
        assert_eq!(key_to_u32("FNum"), 0x464E_756D);
        assert_eq!(type_to_str(0x666C_7420), *b"flt ");
        assert_eq!(type_to_str(0x7569_3820), *b"ui8 ");
    }

    #[test]
    fn decode_matches_smctemp_formulas() {
        let mut bytes = [0u8; 32];
        // flt 为原生小端存储：11.5f32 = 0x41380000 → LE 字节序 00 00 38 41
        bytes[0] = 0x00;
        bytes[1] = 0x00;
        bytes[2] = 0x38;
        bytes[3] = 0x41;
        let v = decode(*b"flt ", 4, &bytes).unwrap();
        assert!((v - 11.5).abs() < 0.01);
        // sp78: 0x2780 = 10112 / 256 = 39.5
        bytes[0] = 0x27;
        bytes[1] = 0x80;
        let v = decode(*b"sp78", 2, &bytes).unwrap();
        assert!((v - 39.5).abs() < 0.01);
        // fpe2: 0x24B0 = 9392 / 4 = 2348 rpm
        bytes[0] = 0x24;
        bytes[1] = 0xB0;
        let v = decode(*b"fpe2", 2, &bytes).unwrap();
        assert!((v - 2348.0).abs() < 0.01);
        // ui8
        bytes[0] = 2;
        let v = decode(*b"ui8 ", 1, &bytes).unwrap();
        assert!((v - 2.0).abs() < 0.01);
    }
}
