//! Edge TTS(微软在线神经声音):WSS 协议直连 speech.platform.bing.com。
//! 免费、无需 API key、无需模型;DRM 为 Sec-MS-GEC v2
//! (自定义 SHA-256 变体 + CS64 混淆,对照 edge-tts(Python) 7.x 逆向协议移植,
//! token 逐 bit 与 Python 实现一致,单元测试固化)。
//! 试听 = 合成 mp3(可停) + afplay 播放(可停);保存 = mp3 直出 / ffmpeg 转 M4A。

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

use super::media_tts_cmds::TtsDone;

const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const BASE_URL: &str = "speech.platform.bing.com/consumer/speech/synthesize/readaloud";
const SEC_MS_GEC_VERSION: &str = "2-143.0.3650.75";

/* ---------------- DRM v2 常量(与 edge-tts drm.py 逐一对应) ---------------- */

const SHA256_INITIAL: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
const SHA256_STATE: [u32; 8] = [
    0xFD9FBEA2, 0x91243CE7, 0xBE499094, 0xCD2E1E0A, 0x6C006F49, 0x04BD35AB, 0xFEB0A7E4, 0x03EFFBD2,
];
const SHA256_SCHEDULE: [u32; 14] = [
    0xEB24BF9E, 0x1558691F, 0xA0C09EE2, 0x0CFA32BA, 0xA622EE8C, 0xD1DD9491, 0xC0DD25A0, 0xF9E70AB6,
    0xF0C31573, 0x7058CE4E, 0x7188E606, 0x00E5AB33, 0xD258B060, 0x72766564,
];
const SHA256_ROUND_CONSTANTS: [u32; 64] = [
    0x428A2F98, 0x71374491, 0xB5C0FBCF, 0xE9B5DBA5, 0x3956C25B, 0x59F111F1, 0x923F82A4, 0xAB1C5ED5,
    0xD807AA98, 0x12835B01, 0x243185BE, 0x550C7DC3, 0x72BE5D74, 0x80DEB1FE, 0x9BDC06A7, 0xC19BF174,
    0xE49B69C1, 0xEFBE4786, 0x0FC19DC6, 0x240CA1CC, 0x2DE92C6F, 0x4A7484AA, 0x5CB0A9DC, 0x76F988DA,
    0x983E5152, 0xA831C66D, 0xB00327C8, 0xBF597FC7, 0xC6E00BF3, 0xD5A79147, 0x06CA6351, 0x14292967,
    0x27B70A85, 0x2E1B2138, 0x4D2C6DFC, 0x53380D13, 0x650A7354, 0x766A0ABB, 0x81C2C92E, 0x92722C85,
    0xA2BFE8A1, 0xA81A664B, 0xC24B8B70, 0xC76C51A3, 0xD192E819, 0xD6990624, 0xF40E3585, 0x106AA070,
    0x19A4C116, 0x1E376C08, 0x2748774C, 0x34B0BCB5, 0x391C0CB3, 0x4ED8AA4A, 0x5B9CCA4F, 0x682E6FF3,
    0x748F82EE, 0x78A5636F, 0x84C87814, 0x8CC70208, 0x90BEFFFA, 0xA4506CEB, 0xBEF9A3F7, 0xC67178F2,
];
const SHA256_ADJUSTMENT: u32 = 0xC9DC06A7;
const SIGMA0_ADJUSTMENT: u32 = 0x059C0B80;
const SIGMA1_ADJUSTMENT: u32 = 0x000B92C0;
const CS64_COEFFICIENTS: [(u32, u32); 14] = [
    (0xE82E91B1, 0xB32700D0),
    (0x44DE24C6, 0x88DFF51D),
    (0x3BEB65BC, 0x29514038),
    (0xC89C5933, 0xB328CBDF),
    (0x8D1EC211, 0xD405B4D5),
    (0x314EF5D5, 0x26E55F3C),
    (0xE92491B1, 0x607801C6),
    (0xF0A5B9D5, 0x82B2C1FB),
    (0x06064CF3, 0xFA51A3DA),
    (0xDA79FA60, 0x207CC464),
    (0xBED20560, 0x3C3C74F3),
    (0x89F9C9F8, 0xD2D14B61),
    (0x35FA38C6, 0xBB04A2C1),
    (0xCB49E3C6, 0xC5626167),
];
const CS64_FACTOR: u32 = 0x82893933;
const CS64_ADJUSTMENT0: u32 = 0xF2F90B1A;
const CS64_ADJUSTMENT1: u32 = 0x0B1A0000;

const fn rol16(v: u32) -> u32 {
    v.rotate_left(16)
}

const fn sigma0(v: u32) -> u32 {
    v.rotate_right(7) ^ v.rotate_right(18) ^ (v >> 3)
}

const fn sigma1(v: u32) -> u32 {
    v.rotate_right(17) ^ v.rotate_right(19) ^ (v >> 10)
}

fn words_le4_even(data: &[u8]) -> Vec<u32> {
    let pad = (4 - data.len() % 4) % 4;
    let mut buf = data.to_vec();
    buf.extend(std::iter::repeat_n(0u8, pad));
    let mut words: Vec<u32> = buf
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    if words.len() % 2 == 1 {
        words.push(0);
    }
    words
}

/// SHA-256 轮(标准语义;first_round=14 时第 14 个常量替换为 ADJUSTMENT)。
fn sha256_rounds(state: &[u32; 8], words: &[u32], first_round: usize) -> [u32; 8] {
    let mut constants = SHA256_ROUND_CONSTANTS;
    if first_round == 14 {
        constants[14] = SHA256_ADJUSTMENT;
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for index in first_round..64 {
        let t1 = h
            .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
            .wrapping_add(g ^ (e & (f ^ g)))
            .wrapping_add(constants[index])
            .wrapping_add(words[index]);
        let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
            .wrapping_add((a & b) | (c & (a | b)));
        let new_a = t1.wrapping_add(t2);
        let new_e = d.wrapping_add(t1);
        h = g;
        g = f;
        f = e;
        e = new_e;
        d = c;
        c = b;
        b = a;
        a = new_a;
    }
    [a, b, c, d, e, f, g, h]
}

fn expand_schedule(words: &mut Vec<u32>, first_word: usize) {
    for index in first_word..64 {
        let x = words[index - 2];
        let y = words[index - 15];
        let s1 = x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10);
        let s0 = y.rotate_right(7) ^ y.rotate_right(18) ^ (y >> 3);
        words.push(
            s1.wrapping_add(words[index - 7])
                .wrapping_add(s0)
                .wrapping_add(words[index - 16]),
        );
    }
}

/// 变体 SHA-256 初始状态(盐 = 输入前 7 字节)。
fn sha256_init(data7: &[u8]) -> [u32; 8] {
    let mut words: Vec<u32> = vec![0; 14];
    words.push(u32::from_be_bytes([0, data7[0], data7[1], data7[2]]));
    words.push(u32::from_be_bytes([data7[3], data7[4], data7[5], data7[6]]));
    for index in 16..30usize {
        let mut value = SHA256_SCHEDULE[index - 16];
        value = value.wrapping_add(if index == 16 {
            sigma1(words[index - 2]) ^ SIGMA1_ADJUSTMENT
        } else {
            sigma1(words[index - 2])
        });
        if index >= 21 {
            value = value.wrapping_add(words[index - 7]);
        }
        if index == 29 {
            value = value.wrapping_add(sigma0(words[index - 15]) ^ SIGMA0_ADJUSTMENT);
        }
        words.push(value);
    }
    words.push(
        sigma1(words[28])
            .wrapping_add(words[23])
            .wrapping_add(sigma0(words[15]))
            .wrapping_add(words[14])
            .wrapping_add(SHA256_ADJUSTMENT)
            .wrapping_sub(SHA256_ROUND_CONSTANTS[14]),
    );
    expand_schedule(&mut words, 31);
    let working = sha256_rounds(&SHA256_STATE, &words, 14);
    let mut out = [0u32; 8];
    for i in 0..8 {
        out[i] = SHA256_INITIAL[i].wrapping_add(working[i]);
    }
    out
}

/// 变体 SHA-256 digest(padding 按 57+len 计,盐为前 7 字节)。
fn sha256_digest(data: &[u8]) -> [u32; 8] {
    let length = 57 + data.len();
    let mut padded: Vec<u8> = data[7..].to_vec();
    padded.push(0x80);
    let pad = (55isize - length as isize).rem_euclid(64) as usize;
    padded.extend(std::iter::repeat_n(0u8, pad));
    padded.extend_from_slice(&((length as u64) * 8).to_be_bytes());
    let mut state = sha256_init(&data[..7]);
    for block in padded.chunks(64) {
        let mut words: Vec<u32> = block
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_be_bytes(*c))
            .collect();
        expand_schedule(&mut words, 16);
        let working = sha256_rounds(&state, &words, 0);
        for i in 0..8 {
            state[i] = state[i].wrapping_add(working[i]);
        }
    }
    state
}

/// CS64 混淆 digest → (swap_last^state, swap_acc^acc)。
fn cs64_digest(data: &[u8], digest: &[u32; 8]) -> (u32, u32) {
    // Python: struct.pack(">8I", state) 后 unpack_from("<II") = 字节反转
    let key_a = digest[0].swap_bytes() | 1;
    let key_b = digest[1].swap_bytes() | 1;
    let factors = [
        key_a.wrapping_mul(CS64_FACTOR),
        key_b.wrapping_mul(CS64_FACTOR),
    ];
    let mut terms: Vec<u32> = Vec::with_capacity(64);
    let mut offsets: Vec<u32> = Vec::with_capacity(64);
    for (index, (coefficient, offset)) in CS64_COEFFICIENTS.iter().enumerate() {
        terms.push(coefficient.wrapping_mul(factors[index % 2]));
        offsets.push(*offset);
    }
    let mut prefixed: Vec<u8> = vec![0];
    prefixed.extend_from_slice(data);
    for (index, word) in words_le4_even(&prefixed).iter().enumerate() {
        let mut term = word.wrapping_mul(if index % 2 == 0 { key_a } else { key_b });
        let mut offset = rol16(*word).wrapping_mul(if index % 2 == 0 {
            0xEF05_69FB
        } else {
            0xC317_13DB
        });
        if index == 0 {
            term = term.wrapping_add(CS64_ADJUSTMENT0.wrapping_mul(factors[0]));
            offset = offset.wrapping_add(CS64_ADJUSTMENT1);
        }
        terms.push(term);
        offsets.push(offset);
    }
    let mut swap_acc: u32 = 0;
    let mut swap_last: u32 = 0;
    let mut state: u32 = 0;
    let mut acc: u32 = 0;
    for index in (0..terms.len()).step_by(2) {
        let x = terms[index];
        let y = terms[index + 1];
        let t = rol16(offsets[index].wrapping_add(x));
        let q = t.wrapping_mul(0x76F5_0F34);
        swap_acc = swap_acc.wrapping_add(rol16(q).wrapping_mul(0xC3EF_EA97).wrapping_add(q));
        let t = rol16(offsets[index + 1].wrapping_add(y));
        let q = t.wrapping_mul(0x1881_CE3C);
        swap_last = rol16(q).wrapping_mul(0x35BD_1EC9).wrapping_add(q);
        swap_acc = swap_acc.wrapping_add(swap_last);

        state = state.wrapping_mul(key_a).wrapping_add(x);
        state = rol16(state).wrapping_mul(0xCF98_B111);
        state = rol16(state).wrapping_mul(0x8708_5B9F);
        state = rol16(state).wrapping_mul(0x12CE_B96D);
        state = rol16(state).wrapping_mul(0x257E_1D83);
        acc = acc.wrapping_add(state);
        let mut t = state.wrapping_mul(key_b).wrapping_add(y);
        t = rol16(t).wrapping_mul(0xA274_16F5);
        t = rol16(t).wrapping_mul(0xD383_96FF);
        state = rol16(rol16(t).wrapping_mul(0x7C93_2B89)).wrapping_mul(0xBFA4_9F69);
        acc = acc.wrapping_add(state);
    }
    (swap_last ^ state, swap_acc ^ acc)
}

/// Sec-MS-GEC v2:"<cs64 16hex>-<sha256 64hex>"。
/// ticks 用 f64 完全复刻 Python 运算(先加 epoch、% 300、×1e7)保证逐 bit 一致。
fn sec_ms_gec_v2(unix_ts: f64) -> String {
    let mut ticks = unix_ts + 11_644_473_600.0;
    ticks -= ticks % 300.0;
    ticks *= 1e9 / 100.0;
    let input = format!("{ticks:.0}{TRUSTED_CLIENT_TOKEN}");
    let bytes = input.as_bytes();
    let digest = sha256_digest(bytes);
    let (c0, c1) = cs64_digest(bytes, &digest);
    // Python: struct.pack("<II", r0, r1).hex() 为 LE 字节序 hex
    let cs64 = format!("{:08X}{:08X}", c0.swap_bytes(), c1.swap_bytes());
    let sha: String = digest.iter().map(|b| format!("{b:08X}")).collect();
    format!("{cs64}-{sha}")
}

/* ---------------- 声音预置 ---------------- */

/// 一个 Edge 在线神经声音。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EdgeVoice {
    /// 微软声音 ID(SSML voice name)
    pub name: &'static str,
    /// 中文显示名
    pub label: &'static str,
    /// BCP-47 语言标签
    pub locale: &'static str,
    /// female / male
    pub gender: &'static str,
}

const EDGE_VOICES: &[EdgeVoice] = &[
    EdgeVoice {
        name: "zh-CN-XiaoxiaoNeural",
        label: "晓晓（女·温暖）",
        locale: "zh-CN",
        gender: "female",
    },
    EdgeVoice {
        name: "zh-CN-XiaoyiNeural",
        label: "晓伊（女·活泼）",
        locale: "zh-CN",
        gender: "female",
    },
    EdgeVoice {
        name: "zh-CN-YunxiNeural",
        label: "云希（男·阳光）",
        locale: "zh-CN",
        gender: "male",
    },
    EdgeVoice {
        name: "zh-CN-YunyangNeural",
        label: "云扬（男·新闻）",
        locale: "zh-CN",
        gender: "male",
    },
    EdgeVoice {
        name: "zh-CN-YunjianNeural",
        label: "云健（男·解说）",
        locale: "zh-CN",
        gender: "male",
    },
    EdgeVoice {
        name: "zh-HK-HiuMaanNeural",
        label: "曉曼（粤语·女）",
        locale: "zh-HK",
        gender: "female",
    },
    EdgeVoice {
        name: "zh-TW-HsiaoChenNeural",
        label: "曉臻（台湾·女）",
        locale: "zh-TW",
        gender: "female",
    },
    EdgeVoice {
        name: "en-US-AriaNeural",
        label: "Aria（女）",
        locale: "en-US",
        gender: "female",
    },
    EdgeVoice {
        name: "en-US-JennyNeural",
        label: "Jenny（女）",
        locale: "en-US",
        gender: "female",
    },
    EdgeVoice {
        name: "en-US-GuyNeural",
        label: "Guy（男）",
        locale: "en-US",
        gender: "male",
    },
    EdgeVoice {
        name: "en-US-EmmaMultilingualNeural",
        label: "Emma（多语·女）",
        locale: "en-US",
        gender: "female",
    },
];

/// 预置声音列表(静态,无需网络)。
#[tauri::command]
pub fn media_tts_edge_voices() -> Vec<EdgeVoice> {
    EDGE_VOICES.to_vec()
}

/* ---------------- 合成核心 ---------------- */

/// 安装进程级默认 CryptoProvider（rustls 0.23 要求）。
///
/// rustls 0.23.48 起把 ring provider 标记为 deprecated（它不支持后量子密钥交换）。
/// 本项目刻意只用 ring，避免 aws-lc-rs 的 C 构建依赖；Edge TTS 的 WSS 连接不依赖
/// 后量子算法，因此接受该弃用并在此说明理由。
#[expect(
    deprecated,
    reason = "rustls 0.23.48 起 ring provider 标记 deprecated（无后量子算法）；项目刻意只用 ring，避免 aws-lc-rs 的 C 构建"
)]
fn crypto_installed() -> &'static () {
    static CELL: OnceLock<()> = OnceLock::new();
    CELL.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    })
}

fn connect_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// JS Date().toString() 风格时间戳(UTC)。
fn date_to_string() -> String {
    let days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let day_secs = secs % 86400;
    let (h, mi, s) = (day_secs / 3600, (day_secs % 3600) / 60, day_secs % 60);
    let total_days = secs / 86400;
    let wd = ((total_days + 4) % 7) as usize;
    let z = total_days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u64;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as usize;
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{} {} {:02} {} {:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
        days[wd],
        months[m - 1],
        d,
        y,
        h,
        mi,
        s
    )
}

fn escape_ssml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// 语速(1.0 常速,0.5~1.5) → SSML prosody rate "+30%" / "-20%"。
fn speed_to_rate(speed: f64) -> String {
    let pct = ((speed - 1.0) * 100.0).round() as i32;
    if pct >= 0 {
        format!("+{pct}%")
    } else {
        format!("{pct}%")
    }
}

/// 输出格式:mp3(保存/试听) 或 riff wav(Windows 试听,SoundPlayer 仅支持 wav)。
#[derive(Clone, Copy)]
enum EdgeFormat {
    Mp3,
    /// Windows SoundPlayer 仅支持 wav,试听走 riff 格式(macOS 用 afplay 直播 mp3)。
    #[cfg(not(target_os = "macos"))]
    Wav,
}

impl EdgeFormat {
    fn output_format(&self) -> &'static str {
        match self {
            EdgeFormat::Mp3 => "audio-24khz-48kbitrate-mono-mp3",
            #[cfg(not(target_os = "macos"))]
            EdgeFormat::Wav => "riff-24khz-16bit-mono-pcm",
        }
    }
}

/// WSS 合成一次文本,返回音频字节。stopped 每条消息检查(支持试听停止)。
async fn synth_edge(
    text: &str,
    voice: &str,
    rate: &str,
    fmt: EdgeFormat,
    stopped: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let _ = crypto_installed();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let gec = sec_ms_gec_v2(now);
    let muid = uuid::Uuid::new_v4().simple().to_string()[..16].to_string();
    let url = format!(
        "wss://{BASE_URL}/edge/v1?TrustedClientToken={TRUSTED_CLIENT_TOKEN}&ConnectionId={}&Sec-MS-GEC={gec}&Sec-MS-GEC-Version={SEC_MS_GEC_VERSION}",
        connect_id()
    );
    let mut req = url
        .into_client_request()
        .map_err(|e| format!("请求构造失败: {e}"))?;
    let h = req.headers_mut();
    h.insert(
        "Origin",
        "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold"
            .parse()
            .map_err(|_| "header 解析失败")?,
    );
    h.insert(
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0"
            .parse()
            .map_err(|_| "header 解析失败")?,
    );
    h.insert(
        "Cookie",
        format!("muid={muid};")
            .parse()
            .map_err(|_| "header 解析失败")?,
    );

    let (mut ws, _resp) = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        tokio_tungstenite::connect_async(req),
    )
    .await
    .map_err(|_| "连接微软语音服务超时,请检查网络".to_string())?
    .map_err(|e| format!("连接微软语音服务失败: {e}"))?;

    let config = format!(
        "X-Timestamp:{}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"{}\"}}}}}}}}",
        date_to_string(),
        fmt.output_format()
    );
    ws.send(Message::Text(config.into()))
        .await
        .map_err(|e| format!("发送配置失败: {e}"))?;

    let ssml = format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='{voice}'><prosody pitch='+0Hz' rate='{rate}' volume='+0%'>{}</prosody></voice></speak>",
        escape_ssml(text)
    );
    let ssml_msg = format!(
        "X-RequestId:{}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{}Z\r\nPath:ssml\r\n\r\n{ssml}",
        connect_id(),
        date_to_string()
    );
    ws.send(Message::Text(ssml_msg.into()))
        .await
        .map_err(|e| format!("发送合成请求失败: {e}"))?;

    let mut audio: Vec<u8> = Vec::new();
    let deadline = std::time::Duration::from_secs(60);
    loop {
        let msg = tokio::time::timeout(deadline, ws.next())
            .await
            .map_err(|_| "接收音频超时".to_string())?
            .ok_or("连接被服务端关闭")?
            .map_err(|e| format!("接收失败: {e}"))?;
        if stopped.load(Ordering::SeqCst) {
            let _ = ws.close(None).await;
            return Err(STOPPED.into());
        }
        match msg {
            Message::Binary(bin) => {
                if bin.len() < 2 {
                    continue;
                }
                let header_len = u16::from_be_bytes([bin[0], bin[1]]) as usize;
                if header_len + 2 > bin.len() {
                    continue;
                }
                let data = &bin[2 + header_len..];
                if !data.is_empty() {
                    audio.extend_from_slice(data);
                }
            }
            Message::Text(t) if t.contains("Path:turn.end") => break,
            _ => {}
        }
    }
    let _ = ws.close(None).await;
    if audio.len() < 1000 {
        return Err("合成结果异常(音频过短),该声音可能暂时不可用,请稍后重试".into());
    }
    Ok(audio)
}

/* ---------------- 试听(两阶段可停:合成检查停止标志 + 杀播放进程) ---------------- */

const STOPPED: &str = "已停止";

static SPEAKING: AtomicBool = AtomicBool::new(false);
static SPEAK_STOP: AtomicBool = AtomicBool::new(false);

fn speak_child_cell() -> &'static Mutex<Option<std::process::Child>> {
    static CELL: OnceLock<Mutex<Option<std::process::Child>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(None))
}

fn speak_stopped() -> bool {
    SPEAK_STOP.load(Ordering::SeqCst)
}

fn wait_speak_child() {
    loop {
        let finished = match speak_child_cell().lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(c) => c.try_wait().ok().flatten().is_some(),
                None => true,
            },
            Err(_) => true,
        };
        if finished {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// 起播放器:macOS afplay(支持 mp3/wav);Windows PowerShell SoundPlayer(仅 wav)。
fn spawn_player(path: &std::path::Path, is_wav: bool) -> Result<std::process::Child, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = is_wav;
        std::process::Command::new("afplay")
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|err| format!("无法调用 afplay: {err}"))
    }
    #[cfg(target_os = "windows")]
    {
        if !is_wav {
            return Err("该平台试听仅支持 wav 格式".into());
        }
        let script = format!(
            "(New-Object Media.SoundPlayer '{}').PlaySync()",
            path.display()
        );
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-c", &script])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|err| format!("无法调用播放器: {err}"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, is_wav);
        Err("当前平台不支持播放".into())
    }
}

/// 试听结束事件(media://tts-edge-speak-done)。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct EdgeSpeakDone {
    error: Option<String>,
}

fn cache_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("无法获取缓存目录: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建缓存目录: {e}"))?;
    Ok(dir)
}

/// 试听:合成(可停) → 播放(可停) → media://tts-edge-speak-done。
#[tauri::command]
pub fn media_tts_edge_speak(
    app: AppHandle,
    text: String,
    voice: String,
    speed: Option<f64>,
) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err("文本为空".into());
    }
    let speed = speed.unwrap_or(1.0).clamp(0.5, 2.0);
    if SPEAKING.swap(true, Ordering::SeqCst) {
        return Err("已有试听在播放".into());
    }
    SPEAK_STOP.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        let error = speak_and_play(&app, &trimmed, &voice, speed)
            .err()
            .filter(|err| err != STOPPED);
        SPEAKING.store(false, Ordering::SeqCst);
        let _ = app.emit("media://tts-edge-speak-done", EdgeSpeakDone { error });
    });
    Ok(())
}

fn speak_and_play(app: &AppHandle, text: &str, voice: &str, speed: f64) -> Result<(), String> {
    let dir = cache_dir(app)?;
    // Windows SoundPlayer 仅支持 wav,试听走 riff 格式
    #[cfg(target_os = "macos")]
    let (fmt, ext, is_wav) = (EdgeFormat::Mp3, "mp3", false);
    #[cfg(not(target_os = "macos"))]
    let (fmt, ext, is_wav) = (EdgeFormat::Wav, "wav", true);
    let out = dir.join(format!("tts-edge-preview.{ext}"));
    let result = (|| {
        let audio = tauri::async_runtime::block_on(synth_edge(
            text,
            voice,
            &speed_to_rate(speed),
            fmt,
            &SPEAK_STOP,
        ))?;
        if speak_stopped() {
            return Err(STOPPED.into());
        }
        std::fs::write(&out, &audio).map_err(|e| format!("写入临时文件失败: {e}"))?;
        if speak_stopped() {
            return Err(STOPPED.into());
        }
        let child = spawn_player(&out, is_wav)?;
        if let Ok(mut guard) = speak_child_cell().lock() {
            *guard = Some(child);
        }
        wait_speak_child();
        Ok(())
    })();
    let _ = std::fs::remove_file(&out);
    result
}

/// 停止试听:置停止标志(合成阶段检查) + 清槽杀播放进程。
#[tauri::command]
pub fn media_tts_edge_speak_stop() {
    SPEAK_STOP.store(true, Ordering::SeqCst);
    if let Ok(mut guard) = speak_child_cell().lock()
        && let Some(mut child) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/* ---------------- 保存为文件 ---------------- */

/// 合成并保存(后台线程,mp3 直出;.m4a/.wav 经 ffmpeg 转码;media://tts-done)。
#[tauri::command]
pub fn media_tts_edge_save(
    app: AppHandle,
    text: String,
    voice: String,
    speed: Option<f64>,
    output: String,
) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err("文本为空".into());
    }
    let out = output.trim().to_string();
    if out.is_empty() {
        return Err("保存路径为空".into());
    }
    let speed = speed.unwrap_or(1.0).clamp(0.5, 2.0);
    std::thread::spawn(move || {
        let _ = deskpet_os::thread_qos::set_utility();
        let done = run_edge_save(&app, &trimmed, &voice, speed, &out);
        let _ = app.emit("media://tts-done", done);
    });
    Ok(())
}

fn run_edge_save(app: &AppHandle, text: &str, voice: &str, speed: f64, output: &str) -> TtsDone {
    let fail = |error: String| TtsDone {
        ok: false,
        path: None,
        error: Some(error),
    };
    let audio = match tauri::async_runtime::block_on(synth_edge(
        text,
        voice,
        &speed_to_rate(speed),
        EdgeFormat::Mp3,
        &AtomicBool::new(false),
    )) {
        Ok(a) => a,
        Err(err) => return fail(err),
    };
    let lower = output.to_lowercase();
    if lower.ends_with(".mp3") {
        return match std::fs::write(output, &audio) {
            Ok(()) => TtsDone {
                ok: true,
                path: Some(output.to_string()),
                error: None,
            },
            Err(err) => fail(err.to_string()),
        };
    }
    // .m4a/.wav 等经 ffmpeg 从 mp3 转码
    let Some(ffmpeg) = super::media_cmds::tool_path("ffmpeg") else {
        return fail("保存该格式需要 ffmpeg,请先在视频处理标签安装".into());
    };
    let dir = match cache_dir(app) {
        Ok(d) => d,
        Err(err) => return fail(err),
    };
    let tmp = dir.join("tts-edge-save.mp3");
    if let Err(err) = std::fs::write(&tmp, &audio) {
        return fail(format!("写入临时文件失败: {err}"));
    }
    let args: Vec<&str> = if lower.ends_with(".m4a") {
        vec!["-c:a", "aac", "-b:a", "64k"]
    } else {
        vec![]
    };
    let out = std::process::Command::new(ffmpeg)
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&tmp)
        .args(&args)
        .arg(output)
        .output();
    let _ = std::fs::remove_file(&tmp);
    match out {
        Ok(o) if o.status.success() => TtsDone {
            ok: true,
            path: Some(output.to_string()),
            error: None,
        },
        Ok(o) => fail(format!(
            "转码失败: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(err) => fail(err.to_string()),
    }
}

/* ---------------- 测试:token 与 Python edge-tts 逐 bit 对照固化 ---------------- */

#[cfg(test)]
mod tests {
    use super::sec_ms_gec_v2;

    /// 对照值由 edge-tts(Python) 7.x generate_sec_ms_gec_v2(1234567890.0) 生成。
    /// 若微软升级 DRM 导致失败,以最新 edge-tts 源码为准重新移植并更新对照值。
    #[test]
    fn sec_ms_gec_v2_matches_python_reference() {
        assert_eq!(
            sec_ms_gec_v2(1_234_567_890.0),
            "BA405D1577B8E0CE-61F01E88539977A1A1E969572D82EECFA45FB1E5DEBD122D6ACBAF0054F959E5"
        );
    }

    #[test]
    fn speed_to_rate_formats() {
        assert_eq!(super::speed_to_rate(1.0), "+0%");
        assert_eq!(super::speed_to_rate(1.5), "+50%");
        assert_eq!(super::speed_to_rate(0.5), "-50%");
        assert_eq!(super::speed_to_rate(1.3), "+30%");
    }

    /// 端到端真实合成(需联网,不进 CI):在 tauri::async_runtime 环境跑完整 WSS 协议,
    /// 与 app 内 media_tts_edge_speak 的执行路径一致(block_on 驱动 synth_edge)。
    /// 本地显式运行:cargo test -p desk-pet edge_synth -- --ignored
    #[test]
    #[ignore = "真实联网调用微软服务,CI 环境网络受限会随机红"]
    fn edge_synth_end_to_end_real_network() {
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let audio = tauri::async_runtime::block_on(super::synth_edge(
            "你好,这是在线合成测试。",
            "zh-CN-XiaoxiaoNeural",
            "+0%",
            super::EdgeFormat::Mp3,
            &stopped,
        ))
        .expect("Edge 在线合成失败");
        assert!(audio.len() > 1000, "音频过短: {} 字节", audio.len());
        // ID3 头或裸 MPEG 帧同步(0xFF Ex)均合法
        let ok = &audio[0..3] == b"ID3" || (audio[0] == 0xFF && (audio[1] & 0xE0) == 0xE0);
        assert!(ok, "应为 mp3,实际前 3 字节: {:02X?}", &audio[0..3]);
        // 验证 afplay 能播放该产物(app 试听链路用 afplay,播放失败需可见)
        let out = std::env::temp_dir().join("tts-edge-e2e-test.mp3");
        std::fs::write(&out, &audio).expect("写测试音频失败");
        let status = std::process::Command::new("afplay")
            .arg(&out)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("无法调用 afplay");
        let _ = std::fs::remove_file(&out);
        assert!(status.success(), "afplay 播放 Edge mp3 失败: {status}");
    }
}
