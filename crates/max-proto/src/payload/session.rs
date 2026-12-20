use serde::{Deserialize, Serialize};

/// Default MAX Android `appVersion` sent in `SESSION_INIT (6)` (`e6j.java` / `s7j.java`).
pub const MAX_APP_VERSION: &str = "26.45.0";

/// Default MAX Android `buildNumber` sent in `SESSION_INIT (6)` (`e6j.java` / `s7j.java`).
pub const MAX_BUILD_NUMBER: i32 = 6960;

/// Stored Mobile versions eligible for automatic migration to the current default.
pub const LEGACY_MOBILE_VERSIONS: &[&str] = &["26.43.0", "26.44.0", "26.44.1"];

/// Supported realistic Android device presets matching `MAX` 26.45.0 fingerprints.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DevicePreset {
    #[default]
    Pixel8,
    SamsungS24,
    Xiaomi14,
    OnePlus12,
}

/// Device/app metadata sent inside `SESSION_INIT (6)` (`nki.java:136-150`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserAgent {
    #[serde(rename = "deviceType")]
    pub device_type: String,
    #[serde(
        rename = "pushDeviceType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub push_device_type: Option<String>,
    #[serde(rename = "appVersion")]
    pub app_version: String,
    pub arch: String,
    #[serde(rename = "buildNumber")]
    pub build_number: i32,
    #[serde(rename = "osVersion")]
    pub os_version: String,
    pub locale: String,
    #[serde(rename = "deviceLocale")]
    pub device_locale: String,
    #[serde(rename = "deviceName")]
    pub device_name: String,
    pub screen: String,
    pub timezone: String,
}

impl UserAgent {
    /// Default Android client fingerprint matching MAX 26.45.0 (build 6960)
    /// and exact string formatting from `e6j.java` / `znm.java` / `s7j.java`.
    pub fn default_android() -> Self {
        Self::from_preset(DevicePreset::Pixel8)
    }

    /// Construct a `UserAgent` from a realistic Android device preset.
    pub fn from_preset(preset: DevicePreset) -> Self {
        let (device_name, screen) = match preset {
            DevicePreset::Pixel8 => ("Google Pixel 8", "420dpi 420dpi 1080x2400"),
            DevicePreset::SamsungS24 => ("Samsung SM-S921B", "450dpi 450dpi 1080x2340"),
            DevicePreset::Xiaomi14 => ("Xiaomi 23127PN0CG", "440dpi 440dpi 1200x2670"),
            DevicePreset::OnePlus12 => ("OnePlus CPH2581", "480dpi 480dpi 1440x3168"),
        };
        Self {
            device_type: "ANDROID".to_owned(),
            push_device_type: Some("GCM".to_owned()),
            app_version: MAX_APP_VERSION.to_owned(),
            arch: "arm64-v8a".to_owned(),
            build_number: MAX_BUILD_NUMBER,
            os_version: "Android 14".to_owned(),
            locale: "ru".to_owned(),
            device_locale: "ru".to_owned(),
            device_name: device_name.to_owned(),
            screen: screen.to_owned(),
            timezone: "Europe/Moscow".to_owned(),
        }
    }

    /// Override `appVersion` and `buildNumber` (for example, to target an older APK release).
    pub fn with_app_version(mut self, app_version: impl Into<String>, build_number: i32) -> Self {
        self.app_version = app_version.into();
        self.build_number = build_number;
        self
    }

    pub fn with_device_type(mut self, device_type: impl Into<String>) -> Self {
        self.device_type = device_type.into();
        self
    }

    pub fn with_push_device_type(mut self, push_device_type: Option<String>) -> Self {
        self.push_device_type = push_device_type;
        self
    }

    pub fn with_arch(mut self, arch: impl Into<String>) -> Self {
        self.arch = arch.into();
        self
    }

    pub fn with_os_version(mut self, os_version: impl Into<String>) -> Self {
        self.os_version = os_version.into();
        self
    }

    pub fn with_locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = locale.into();
        self
    }

    pub fn with_device_locale(mut self, device_locale: impl Into<String>) -> Self {
        self.device_locale = device_locale.into();
        self
    }

    pub fn with_device_name(mut self, device_name: impl Into<String>) -> Self {
        self.device_name = device_name.into();
        self
    }

    pub fn with_screen(mut self, screen: impl Into<String>) -> Self {
        self.screen = screen.into();
        self
    }

    pub fn with_timezone(mut self, timezone: impl Into<String>) -> Self {
        self.timezone = timezone.into();
        self
    }
}

impl Default for UserAgent {
    fn default() -> Self {
        Self::default_android()
    }
}

/// Request payload for `SESSION_INIT (6)` (`nki.java:135-157`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInitRequest {
    #[serde(rename = "userAgent")]
    pub user_agent: UserAgent,
    #[serde(rename = "deviceId")]
    pub device_id: String,
    #[serde(rename = "clientSessionId")]
    pub client_session_id: i64,
    #[serde(
        rename = "mt_instanceid",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub mt_instance_id: Option<String>,
}

/// Response payload for `SESSION_INIT (6)` (`pki.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionInitResponse {
    #[serde(default)]
    pub location: Option<String>,
    #[serde(rename = "app-update-type", default)]
    pub app_update_type: i32,
    #[serde(rename = "reg-country-code", default)]
    pub reg_country_code: Vec<String>,
    #[serde(rename = "recovery-url", default)]
    pub recovery_url: Option<String>,
    #[serde(rename = "callsSeed", default)]
    pub calls_seed: Option<i64>,
    #[serde(rename = "isVpn", default)]
    pub is_vpn: bool,
}

/// Request payload for `PING (1)` (`y60.java` / `cfe.f`).
/// Mobile client sends an optional `interactive` flag or an empty map.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PingRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interactive: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Opcode, Packet, PacketCmd};

    #[test]
    fn session_init_roundtrip_msgpack_and_wire() {
        let req = SessionInitRequest {
            user_agent: UserAgent::default_android(),
            device_id: "00000000-0000-4000-8000-000000000001".to_owned(),
            client_session_id: 123456789,
            mt_instance_id: None,
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 1, Opcode::SessionInit, &req).unwrap();
        let wire = pkt.encode().unwrap();
        let decoded_pkt = Packet::decode(&wire).unwrap();
        let decoded_req: SessionInitRequest = decoded_pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_req, req);
    }

    #[test]
    fn device_presets_produce_distinct_fingerprints() {
        let p = UserAgent::from_preset(DevicePreset::Pixel8);
        let s = UserAgent::from_preset(DevicePreset::SamsungS24);
        let x = UserAgent::from_preset(DevicePreset::Xiaomi14);
        let o = UserAgent::from_preset(DevicePreset::OnePlus12);
        assert_eq!(p, UserAgent::default_android());
        assert_ne!(s.device_name, p.device_name);
        assert_ne!(x.screen, p.screen);
        assert_eq!(o.app_version, MAX_APP_VERSION);
        assert_eq!(o.build_number, MAX_BUILD_NUMBER);
    }

    #[test]
    fn custom_user_agent_builders_override_individual_fields() {
        let ua = UserAgent::default()
            .with_device_type("ANDROID")
            .with_push_device_type(None)
            .with_arch("x86_64")
            .with_os_version("Android 16")
            .with_locale("en")
            .with_device_locale("en")
            .with_device_name("HONOR BRP-NX1")
            .with_screen("480dpi 480dpi 1264x2780")
            .with_timezone("UTC");
        assert_eq!(ua.push_device_type, None);
        assert_eq!(ua.arch, "x86_64");
        assert_eq!(ua.os_version, "Android 16");
        assert_eq!(ua.locale, "en");
        assert_eq!(ua.device_locale, "en");
        assert_eq!(ua.device_name, "HONOR BRP-NX1");
        assert_eq!(ua.screen, "480dpi 480dpi 1264x2780");
        assert_eq!(ua.timezone, "UTC");
    }
}
