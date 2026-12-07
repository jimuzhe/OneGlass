use crate::generated_i18n;
use hmac::{Hmac, Mac};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn fnv1a_hash32(text: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in text.as_bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

pub fn random_hex(byte_len: usize) -> String {
    let mut rng = rand::thread_rng();
    let mut buf = vec![0u8; byte_len];
    rng.fill(&mut buf[..]);
    hex_encode(&buf)
}

pub fn hmac_sign_hex(secret: &str, message: &str) -> String {
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(message.as_bytes());
    hex_encode(&mac.finalize().into_bytes())
}

pub fn hmac_verify_hex(secret: &str, device_id: &str, ts_str: &str, sig_hex: &str) -> bool {
    let Ok(ts) = ts_str.parse::<i64>() else {
        return false;
    };
    let diff = (now_ms() as i64 - ts).abs();
    if diff > 600_000 {
        return false;
    }
    let expected = hmac_sign_hex(secret, &format!("{}:{}", device_id, ts_str));
    !expected.is_empty() && expected.eq_ignore_ascii_case(sig_hex)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MonitorInfo {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(rename = "physW", default)]
    pub phys_w: i32,
    #[serde(rename = "physH", default)]
    pub phys_h: i32,
    #[serde(rename = "scaleFactor", default = "default_scale")]
    pub scale_factor: f64,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub internal: bool,
}

fn default_scale() -> f64 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StackMember {
    #[serde(rename = "deviceId")]
    pub device_id: String,
    #[serde(rename = "deviceName")]
    pub device_name: String,
    pub platform: String,
    pub role: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrustedPeer {
    #[serde(rename = "deviceId")]
    pub device_id: String,
    #[serde(rename = "deviceName")]
    pub device_name: String,
    pub platform: String,
    #[serde(rename = "sharedSecret")]
    pub shared_secret: String,
    #[serde(rename = "pairedAt")]
    pub paired_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DisplaySettings {
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default = "default_placement")]
    pub placement: String,
    #[serde(default = "default_resolution")]
    pub resolution: String,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default = "default_bitrate")]
    pub bitrate_mbps: u32,
    #[serde(rename = "audioToDisplay", default)]
    pub audio_to_display: bool,
    #[serde(rename = "displayVolume", default = "default_volume")]
    pub display_volume: u32,
    #[serde(rename = "adaptiveAspectFill", default = "default_true")]
    pub adaptive_aspect_fill: bool,
}

fn default_volume() -> u32 {
    100
}

fn default_mode() -> String {
    "extend".to_string()
}
fn default_placement() -> String {
    "right".to_string()
}
fn default_resolution() -> String {
    "native".to_string()
}
fn default_fps() -> u32 {
    60
}
fn default_bitrate() -> u32 {
    35
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            placement: default_placement(),
            resolution: default_resolution(),
            fps: default_fps(),
            bitrate_mbps: default_bitrate(),
            audio_to_display: false,
            display_volume: default_volume(),
            adaptive_aspect_fill: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteOptions {
    #[serde(rename = "swapCmdCtrl", default = "default_true")]
    pub swap_cmd_ctrl: bool,
    #[serde(rename = "syncClipboard", default = "default_true")]
    pub sync_clipboard: bool,
    #[serde(rename = "streamTargetAudio", default)]
    pub stream_target_audio: bool,
    #[serde(rename = "muteTargetSpeakers", default)]
    pub mute_target_speakers: bool,
    #[serde(rename = "adaptiveAspectFill", default = "default_true")]
    pub adaptive_aspect_fill: bool,
}

fn default_true() -> bool {
    true
}

impl Default for RemoteOptions {
    fn default() -> Self {
        Self {
            swap_cmd_ctrl: true,
            sync_clipboard: true,
            stream_target_audio: false,
            mute_target_speakers: false,
            adaptive_aspect_fill: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LicenseData {
    #[serde(default = "default_trial")]
    pub tier: String,
    #[serde(rename = "trialStartedAt", default = "now_ms")]
    pub trial_started_at: u64,
    #[serde(rename = "debugOverride")]
    pub debug_override: Option<String>,
}

fn default_trial() -> String {
    "pro".to_string()
}

impl Default for LicenseData {
    fn default() -> Self {
        Self {
            tier: "pro".to_string(),
            trial_started_at: now_ms(),
            debug_override: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(rename = "deviceId", default)]
    pub device_id: String,
    #[serde(rename = "deviceName", default)]
    pub device_name: String,
    #[serde(default = "default_auto")]
    pub language: String,
    #[serde(rename = "isDisplayHost", default = "default_true")]
    pub is_display_host: bool,
    #[serde(rename = "launchAtLogin", default)]
    pub launch_at_login: bool,
    #[serde(rename = "preventClamshellSleep", default)]
    pub prevent_clamshell_sleep: bool,
    #[serde(
        rename = "savedLidAction",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub saved_lid_action: Option<[u32; 2]>,
    #[serde(rename = "pinCode", default)]
    pub pin_code: String,
    #[serde(rename = "requirePinPairing", default = "default_true")]
    pub require_pin_pairing: bool,
    #[serde(rename = "onboardingCompleted", default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub display: DisplaySettings,
    #[serde(rename = "remoteOptions", default)]
    pub remote_options: RemoteOptions,
    #[serde(default)]
    pub license: LicenseData,
    #[serde(rename = "trustedPeers", default)]
    pub trusted_peers: HashMap<String, TrustedPeer>,
    #[serde(rename = "manualPeers", default)]
    pub manual_peers: Vec<String>,
}

fn default_version() -> u32 {
    6
}
fn default_auto() -> String {
    "auto".to_string()
}

#[derive(Clone, Debug)]
pub struct EffectiveLicense {
    pub status: String, // "pro" | "trial" | "expired"
    pub days_left: u32,
    pub unlocked: bool,
}

pub struct ConfigStore {
    file_path: PathBuf,
    inner: RwLock<AppConfig>,
}

impl ConfigStore {
    pub fn new(custom_dir: Option<PathBuf>) -> Arc<Self> {
        let base_dir = custom_dir.unwrap_or_else(|| {
            if let Ok(appdata) = std::env::var("APPDATA") {
                PathBuf::from(appdata).join("OneGlass")
            } else {
                std::env::temp_dir().join("OneGlass")
            }
        });
        let _ = fs::create_dir_all(&base_dir);
        let file_path = base_dir.join("lanscreen-config.json");

        let mut loaded_from_v5 = false;
        let mut cfg = if let Ok(raw) = fs::read_to_string(&file_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if val.get("version").and_then(|v| v.as_u64()).unwrap_or(6) < 6
                    && val.get("license").is_none()
                {
                    loaded_from_v5 = true;
                }
            }
            serde_json::from_str::<AppConfig>(&raw).unwrap_or_else(|_| Self::fresh_default())
        } else {
            Self::fresh_default()
        };

        if loaded_from_v5 {
            cfg.license.tier = "pro".to_string();
        }
        cfg.version = 6;
        if cfg.device_id.is_empty() {
            cfg.device_id = random_hex(8);
        }
        if cfg.device_name.trim().is_empty() {
            let suffix = cfg.device_id.chars().take(2).collect::<String>().to_uppercase();
            cfg.device_name = format!("Windows PC {}", suffix);
        }
        if cfg.pin_code.len() != 4 || !cfg.pin_code.chars().all(|c| c.is_ascii_digit()) {
            let mut rng = rand::thread_rng();
            cfg.pin_code = format!("{:04}", rng.gen_range(1000..=9999));
        }

        let store = Arc::new(Self {
            file_path,
            inner: RwLock::new(cfg),
        });
        store.save();
        store
    }

    fn fresh_default() -> AppConfig {
        let dev_id = random_hex(8);
        let suffix = dev_id.chars().take(2).collect::<String>().to_uppercase();
        let mut rng = rand::thread_rng();
        AppConfig {
            version: 6,
            device_id: dev_id,
            device_name: format!("Windows PC {}", suffix),
            language: "auto".to_string(),
            is_display_host: true,
            launch_at_login: false,
            prevent_clamshell_sleep: false,
            saved_lid_action: None,
            pin_code: format!("{:04}", rng.gen_range(1000..=9999)),
            require_pin_pairing: true,
            onboarding_completed: true, // Windows needs zero OS TCC prompts
            display: DisplaySettings::default(),
            remote_options: RemoteOptions::default(),
            license: LicenseData::default(),
            trusted_peers: HashMap::new(),
            manual_peers: Vec::new(),
        }
    }

    pub fn read(&self) -> AppConfig {
        self.inner.read().unwrap().clone()
    }

    pub fn update<F: FnOnce(&mut AppConfig)>(&self, f: F) {
        {
            let mut guard = self.inner.write().unwrap();
            f(&mut guard);
        }
        self.save();
    }

    pub fn save(&self) {
        let guard = self.inner.read().unwrap();
        if let Ok(json) = serde_json::to_string_pretty(&*guard) {
            let tmp = self.file_path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &self.file_path);
            }
        }
    }

    pub fn regenerate_pin(&self) -> String {
        let mut rng = rand::thread_rng();
        let pin = format!("{:04}", rng.gen_range(1000..=9999));
        let ret = pin.clone();
        self.update(|c| c.pin_code = pin);
        ret
    }

    pub fn effective_license(&self) -> EffectiveLicense {
        let c = self.read();
        #[cfg(debug_assertions)]
        if let Some(ref ov) = c.license.debug_override {
            match ov.as_str() {
                "pro" => {
                    return EffectiveLicense {
                        status: "pro".into(),
                        days_left: 0,
                        unlocked: true,
                    }
                }
                "trial" => {
                    return EffectiveLicense {
                        status: "trial".into(),
                        days_left: 14,
                        unlocked: true,
                    }
                }
                "expired" => {
                    return EffectiveLicense {
                        status: "expired".into(),
                        days_left: 0,
                        unlocked: false,
                    }
                }
                _ => {}
            }
        }
        let _ = c;
        EffectiveLicense {
            status: "pro".into(),
            days_left: 0,
            unlocked: true,
        }
    }
}

pub fn detect_system_locale() -> &'static str {
    #[cfg(windows)]
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        let lang_id = GetUserDefaultUILanguage();
        let primary = lang_id & 0x03ff;
        let sub = (lang_id >> 10) & 0x3f;
        if primary == 0x04 {
            // LANG_CHINESE
            // SUBLANG_CHINESE_TRADITIONAL (0x01), HONGKONG (0x03), MACAU (0x05)
            if sub == 0x01 || sub == 0x03 || sub == 0x05 {
                return "zh-Hant";
            }
            return "zh-Hans";
        }
        if primary == 0x11 {
            // LANG_JAPANESE
            return "ja";
        }
        return "en";
    }
    #[cfg(not(windows))]
    {
        let lang = std::env::var("LANG").unwrap_or_default().to_lowercase();
        if lang.contains("zh_tw") || lang.contains("zh_hk") || lang.contains("hant") {
            "zh-Hant"
        } else if lang.contains("zh") {
            "zh-Hans"
        } else if lang.contains("ja") {
            "ja"
        } else {
            "en"
        }
    }
}

pub fn resolve_locale(pref: &str) -> &'static str {
    match pref {
        "zh-Hans" | "zh-CN" => "zh-Hans",
        "zh-Hant" | "zh-TW" => "zh-Hant",
        "en" => "en",
        "ja" => "ja",
        _ => detect_system_locale(),
    }
}

pub fn tr(locale: &str, key: &str) -> &'static str {
    generated_i18n::lookup(locale, key)
}

pub fn tr_vars(locale: &str, key: &str, vars: &[(&str, &str)]) -> String {
    let mut base = generated_i18n::lookup(locale, key).to_string();
    for (k, v) in vars {
        base = base.replace(&format!("{{{}}}", k), v);
    }
    base
}
