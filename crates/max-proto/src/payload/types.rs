use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, DeserializeOwned, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// Lenient deserialization helpers for MAX server MessagePack payloads, where:
/// - absent or explicit `nil` fields must fall back to `Default`,
/// - numeric IDs may occasionally arrive as strings,
/// - `Map<Long, V>` keys may arrive as integers or numeric strings.
pub(crate) mod lenient {
    use super::*;

    pub fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
    where
        D: Deserializer<'de>,
        T: Default + Deserialize<'de>,
    {
        Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
    }

    pub fn i64_lenient<'de, D>(deserializer: D) -> Result<i64, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(opt_i64_lenient(deserializer)?.unwrap_or(0))
    }

    pub fn i32_lenient<'de, D>(deserializer: D) -> Result<i32, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(opt_i64_lenient(deserializer)?
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(0))
    }

    pub fn opt_i32_lenient<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(opt_i64_lenient(deserializer)?.and_then(|v| i32::try_from(v).ok()))
    }

    pub fn opt_i64_lenient<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct OptI64Visitor;

        impl<'de> Visitor<'de> for OptI64Visitor {
            type Value = Option<i64>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an optional integer or numeric string")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: Deserializer<'de>,
            {
                deserializer.deserialize_any(OptI64Visitor)
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(Some(v))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                i64::try_from(v).map(Some).map_err(E::custom)
            }

            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                Ok(Some(v as i64))
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                if v.is_empty() {
                    return Ok(None);
                }
                v.parse::<i64>().map(Some).map_err(E::custom)
            }
        }

        deserializer.deserialize_any(OptI64Visitor)
    }

    pub fn vec_i64_lenient<'de, D>(deserializer: D) -> Result<Vec<i64>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct VecI64Visitor;

        impl<'de> Visitor<'de> for VecI64Visitor {
            type Value = Vec<i64>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a sequence of integers or numeric strings")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some(val) = seq.next_element::<rmpv::Value>()? {
                    if let Some(n) = value_to_i64(&val) {
                        out.push(n);
                    }
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(VecI64Visitor)
    }

    pub fn vec_i32_lenient<'de, D>(deserializer: D) -> Result<Vec<i32>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct VecI32Visitor;

        impl<'de> Visitor<'de> for VecI32Visitor {
            type Value = Vec<i32>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a sequence of 32-bit integers")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some(val) = seq.next_element::<rmpv::Value>()? {
                    if let Some(n) = value_to_i64(&val).and_then(|v| i32::try_from(v).ok()) {
                        out.push(n);
                    }
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(VecI32Visitor)
    }

    pub fn i64_map<'de, D, V>(deserializer: D) -> Result<BTreeMap<i64, V>, D::Error>
    where
        D: Deserializer<'de>,
        V: DeserializeOwned,
    {
        struct I64MapVisitor<V>(std::marker::PhantomData<V>);

        impl<'de, V: DeserializeOwned> Visitor<'de> for I64MapVisitor<V> {
            type Value = BTreeMap<i64, V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map with integer or numeric string keys")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(BTreeMap::new())
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(BTreeMap::new())
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut out = BTreeMap::new();
                while let Some(key_val) = map.next_key::<rmpv::Value>()? {
                    if let Some(key) = value_to_i64(&key_val) {
                        let val = map.next_value::<V>()?;
                        out.insert(key, val);
                    } else {
                        let _ = map.next_value::<de::IgnoredAny>()?;
                    }
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(I64MapVisitor(std::marker::PhantomData))
    }

    pub fn chat_id_or_map<'de, D>(deserializer: D) -> Result<i64, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ChatIdVisitor;

        impl<'de> Visitor<'de> for ChatIdVisitor {
            type Value = i64;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a chatId integer, numeric string, or chat map with id")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(0)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(0)
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(v)
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                i64::try_from(v).map_err(E::custom)
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                if v.is_empty() {
                    return Ok(0);
                }
                v.parse::<i64>().map_err(E::custom)
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut id = 0i64;
                while let Some(k) = map.next_key::<String>()? {
                    if k == "id" {
                        let v = map.next_value::<rmpv::Value>()?;
                        if let Some(parsed) = value_to_i64(&v) {
                            id = parsed;
                        }
                    } else {
                        let _ = map.next_value::<de::IgnoredAny>()?;
                    }
                }
                Ok(id)
            }
        }

        deserializer.deserialize_any(ChatIdVisitor)
    }

    pub fn value_to_i64(val: &rmpv::Value) -> Option<i64> {
        if let Some(n) = val.as_i64() {
            return Some(n);
        }
        if let Some(n) = val.as_u64() {
            return i64::try_from(n).ok();
        }
        if let Some(s) = val.as_str() {
            return s.parse::<i64>().ok();
        }
        None
    }

    /// Leniently deserialize a sequence of `T`, skipping `nil` or malformed elements.
    pub fn vec_skip_invalid<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: DeserializeOwned,
    {
        struct VecVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: DeserializeOwned> Visitor<'de> for VecVisitor<T> {
            type Value = Vec<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an optional sequence")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some(raw) = seq.next_element::<rmpv::Value>()? {
                    if raw.is_nil() {
                        continue;
                    }
                    if let Ok(item) = rmpv::ext::from_value::<T>(raw) {
                        out.push(item);
                    }
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(VecVisitor(std::marker::PhantomData))
    }

    /// Leniently deserialize `Message::attaches`, preserving valid entries and text while
    /// marking malformed or unexpected attachment payloads with `malformed = true`.
    pub fn attaches_lenient<'de, D>(deserializer: D) -> Result<Vec<super::MessageAttach>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct AttachesVisitor;

        fn malformed_from_value(raw: &rmpv::Value) -> super::MessageAttach {
            let mut attach_type = "UNKNOWN".to_owned();
            let mut name = None;
            let mut title = None;
            if let Some(entries) = raw.as_map() {
                let find_str = |key: &str| -> Option<String> {
                    entries
                        .iter()
                        .find(|(k, _)| k.as_str() == Some(key))
                        .and_then(|(_, v)| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                };
                if let Some(t) = find_str("_type").or_else(|| find_str("type")) {
                    attach_type = t;
                }
                name = find_str("name");
                title = find_str("title");
            }
            super::MessageAttach {
                attach_type,
                name,
                title,
                malformed: true,
                ..Default::default()
            }
        }

        impl<'de> Visitor<'de> for AttachesVisitor {
            type Value = Vec<super::MessageAttach>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an optional sequence of message attachments")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }

            fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
                Ok(vec![super::MessageAttach {
                    attach_type: "UNKNOWN".to_owned(),
                    malformed: true,
                    ..Default::default()
                }])
            }

            fn visit_i64<E>(self, _v: i64) -> Result<Self::Value, E> {
                Ok(vec![super::MessageAttach {
                    attach_type: "UNKNOWN".to_owned(),
                    malformed: true,
                    ..Default::default()
                }])
            }

            fn visit_u64<E>(self, _v: u64) -> Result<Self::Value, E> {
                Ok(vec![super::MessageAttach {
                    attach_type: "UNKNOWN".to_owned(),
                    malformed: true,
                    ..Default::default()
                }])
            }

            fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
                Ok(vec![super::MessageAttach {
                    attach_type: "UNKNOWN".to_owned(),
                    malformed: true,
                    ..Default::default()
                }])
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                if v.trim().is_empty() {
                    Ok(Vec::new())
                } else {
                    Ok(vec![super::MessageAttach {
                        attach_type: "UNKNOWN".to_owned(),
                        malformed: true,
                        ..Default::default()
                    }])
                }
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut entries = Vec::new();
                while let Some((k, v)) = map.next_entry::<rmpv::Value, rmpv::Value>()? {
                    entries.push((k, v));
                }
                let raw = rmpv::Value::Map(entries);
                match rmpv::ext::from_value::<super::MessageAttach>(raw.clone()) {
                    Ok(att) => Ok(vec![att]),
                    Err(_) => Ok(vec![malformed_from_value(&raw)]),
                }
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some(raw) = seq.next_element::<rmpv::Value>()? {
                    if raw.is_nil() {
                        continue;
                    }
                    match rmpv::ext::from_value::<super::MessageAttach>(raw.clone()) {
                        Ok(att) => out.push(att),
                        Err(_) => out.push(malformed_from_value(&raw)),
                    }
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(AttachesVisitor)
    }

    pub fn opt_reaction_lenient<'de, D>(
        deserializer: D,
    ) -> Result<Option<super::Reaction>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = Option::<rmpv::Value>::deserialize(deserializer)?;
        let Some(val) = raw else {
            return Ok(None);
        };
        if val.is_nil() {
            return Ok(None);
        }
        if let Some(s) = val.as_str() {
            if s.is_empty() {
                return Ok(None);
            }
            return Ok(Some(super::Reaction::emoji(s)));
        }
        match rmpv::ext::from_value::<super::Reaction>(val) {
            Ok(r) if !r.id.is_empty() => Ok(Some(r)),
            _ => Ok(None),
        }
    }
}

/// Name entry inside `Contact::names`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContactName {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "firstName", default, skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(rename = "lastName", default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub name_type: Option<String>,
}

impl ContactName {
    pub fn formatted(&self) -> Option<String> {
        let first = self
            .first_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let last = self
            .last_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match (first, last) {
            (Some(f), Some(l)) => Some(format!("{f} {l}")),
            (Some(f), None) => Some(f.to_owned()),
            (None, Some(l)) => Some(l.to_owned()),
            (None, None) => self
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
        }
    }
}

/// User/contact profile entity returned in `LOGIN (19)` and `CONTACT_INFO (32)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Contact {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub names: Vec<ContactName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<rmpv::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(
        rename = "accountStatus",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub account_status: i32,
    #[serde(rename = "baseUrl", default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(
        rename = "baseRawUrl",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub base_raw_url: Option<String>,
    #[serde(
        rename = "photoId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub photo_id: Option<i64>,
    #[serde(
        rename = "updateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub update_time: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub options: Vec<String>,
}

impl Contact {
    /// Best human-readable display name for this contact.
    pub fn display_name(&self) -> String {
        // Prefer user-assigned custom contact book name if present, then ONEME/any name.
        if let Some(custom) = self
            .names
            .iter()
            .find(|n| n.name_type.as_deref() == Some("CUSTOM"))
            .and_then(ContactName::formatted)
        {
            return custom;
        }
        if let Some(any_name) = self.names.iter().find_map(ContactName::formatted) {
            return any_name;
        }
        if let Some(link) = self
            .link
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return link.to_owned();
        }
        format!("User {}", self.id)
    }

    pub fn is_bot(&self) -> bool {
        self.options.iter().any(|o| o == "BOT")
    }

    pub fn is_official(&self) -> bool {
        self.options
            .iter()
            .any(|o| o == "OFFICIAL" || o == "SERVICE_ACCOUNT")
    }
}

/// Authenticated user's profile wrapper inside `LOGIN (19)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub contact: Contact,
    #[serde(
        rename = "profileOptions",
        default,
        deserialize_with = "lenient::vec_i32_lenient"
    )]
    pub profile_options: Vec<i32>,
}

/// Attachment entry inside `Message::attaches`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MessageAttach {
    #[serde(rename = "_type", default, deserialize_with = "lenient::null_default")]
    pub attach_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub size: Option<i64>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub width: Option<i32>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub height: Option<i32>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub duration: Option<i64>,
    #[serde(rename = "baseUrl", default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(
        rename = "fileId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub file_id: Option<i64>,
    #[serde(
        rename = "videoId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub video_id: Option<i64>,
    #[serde(
        rename = "audioId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub audio_id: Option<i64>,
    #[serde(
        rename = "stickerId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub sticker_id: Option<i64>,
    #[serde(
        rename = "photoId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub photo_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(
        rename = "videoType",
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub video_type: Option<i32>,
    #[serde(
        rename = "contactId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub contact_id: Option<i64>,
    #[serde(rename = "vcfBody", default, skip_serializing_if = "Option::is_none")]
    pub vcf_body: Option<String>,
    #[serde(rename = "firstName", default, skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(rename = "lastName", default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(rename = "photoUrl", default, skip_serializing_if = "Option::is_none")]
    pub photo_url: Option<String>,
    #[serde(
        rename = "previewUrl",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub preview_url: Option<String>,
    #[serde(rename = "mp4Url", default, skip_serializing_if = "Option::is_none")]
    pub mp4_url: Option<String>,
    #[serde(
        rename = "photoToken",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub photo_token: Option<String>,
    #[serde(rename = "gif", default, skip_serializing_if = "is_false")]
    pub is_gif: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub malformed: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Typed outgoing attachment inside `MsgSendRequest::message.attaches`.
#[derive(Debug, Clone, PartialEq)]
pub enum OutgoingAttach {
    Photo {
        photo_token: String,
    },
    File {
        file_id: Option<i64>,
        token: Option<String>,
    },
    Audio {
        audio_id: Option<i64>,
        token: Option<String>,
        wave: Option<Vec<u8>>,
        duration: Option<i64>,
    },
    Video {
        video_id: Option<i64>,
        token: Option<String>,
        video_type: i32,
        wave: Option<Vec<u8>>,
        duration: Option<i64>,
        thumbhash: Option<Vec<u8>>,
    },
    Sticker {
        sticker_id: i64,
    },
    Contact {
        contact_id: Option<i64>,
        vcf_body: Option<String>,
        hash: Option<String>,
    },
    Raw(rmpv::Value),
}

impl OutgoingAttach {
    pub fn photo(photo_token: impl Into<String>) -> Self {
        Self::Photo {
            photo_token: photo_token.into(),
        }
    }

    pub fn file(file_id: Option<i64>, token: Option<String>) -> Self {
        Self::File { file_id, token }
    }

    pub fn audio(
        audio_id: Option<i64>,
        token: Option<String>,
        wave: Option<Vec<u8>>,
        duration: Option<i64>,
    ) -> Self {
        Self::Audio {
            audio_id,
            token,
            wave,
            duration,
        }
    }

    pub fn video(
        video_id: Option<i64>,
        token: Option<String>,
        duration: Option<i64>,
        thumbhash: Option<Vec<u8>>,
    ) -> Self {
        Self::Video {
            video_id,
            token,
            video_type: 0,
            wave: None,
            duration,
            thumbhash,
        }
    }

    /// Video circle (`VIDEO_MSG`, `videoType = 1`).
    pub fn video_circle(
        video_id: Option<i64>,
        token: Option<String>,
        wave: Option<Vec<u8>>,
        duration: Option<i64>,
        thumbhash: Option<Vec<u8>>,
    ) -> Self {
        Self::Video {
            video_id,
            token,
            video_type: 1,
            wave,
            duration,
            thumbhash,
        }
    }

    pub fn sticker(sticker_id: i64) -> Self {
        Self::Sticker { sticker_id }
    }

    /// Share a contact card (`_type = "CONTACT"`, `cp5.java`).
    pub fn contact(
        contact_id: Option<i64>,
        vcf_body: Option<String>,
        hash: Option<String>,
    ) -> Self {
        Self::Contact {
            contact_id,
            vcf_body,
            hash,
        }
    }

    /// Encode into the wire `rmpv::Value` map with `_type` discriminator and binary fields.
    pub fn to_value(&self) -> rmpv::Value {
        let s = |k: &str| rmpv::Value::String(k.to_owned().into());
        match self {
            Self::Photo { photo_token } => rmpv::Value::Map(vec![
                (s("_type"), s("PHOTO")),
                (s("photoToken"), s(photo_token)),
            ]),
            Self::File { file_id, token } => {
                let mut entries = vec![(s("_type"), s("FILE"))];
                if let Some(id) = file_id {
                    entries.push((s("fileId"), rmpv::Value::Integer((*id).into())));
                }
                if let Some(tok) = token {
                    entries.push((s("token"), s(tok)));
                }
                rmpv::Value::Map(entries)
            }
            Self::Audio {
                audio_id,
                token,
                wave,
                duration,
            } => {
                let mut entries = vec![(s("_type"), s("AUDIO"))];
                if let Some(id) = audio_id {
                    entries.push((s("audioId"), rmpv::Value::Integer((*id).into())));
                }
                if let Some(tok) = token {
                    entries.push((s("token"), s(tok)));
                }
                if let Some(w) = wave {
                    entries.push((s("wave"), rmpv::Value::Binary(w.clone())));
                }
                if let Some(dur) = duration {
                    entries.push((s("duration"), rmpv::Value::Integer((*dur).into())));
                }
                rmpv::Value::Map(entries)
            }
            Self::Video {
                video_id,
                token,
                video_type,
                wave,
                duration,
                thumbhash,
            } => {
                let mut entries = vec![
                    (s("_type"), s("VIDEO")),
                    (
                        s("videoType"),
                        rmpv::Value::Integer((*video_type as i64).into()),
                    ),
                ];
                if let Some(id) = video_id {
                    entries.push((s("videoId"), rmpv::Value::Integer((*id).into())));
                }
                if let Some(tok) = token {
                    entries.push((s("token"), s(tok)));
                }
                if let Some(w) = wave {
                    entries.push((s("wave"), rmpv::Value::Binary(w.clone())));
                }
                if let Some(dur) = duration {
                    entries.push((s("duration"), rmpv::Value::Integer((*dur).into())));
                }
                if let Some(th) = thumbhash {
                    entries.push((s("thumbhash"), rmpv::Value::Binary(th.clone())));
                }
                rmpv::Value::Map(entries)
            }
            Self::Sticker { sticker_id } => rmpv::Value::Map(vec![
                (s("_type"), s("STICKER")),
                (s("stickerId"), rmpv::Value::Integer((*sticker_id).into())),
            ]),
            Self::Contact {
                contact_id,
                vcf_body,
                hash,
            } => {
                let mut entries = vec![(s("_type"), s("CONTACT"))];
                if let Some(body) = vcf_body.as_deref().filter(|b| !b.is_empty()) {
                    entries.push((s("vcfBody"), s(body)));
                }
                if let Some(id) = contact_id.filter(|&id| id != 0) {
                    entries.push((s("contactId"), rmpv::Value::Integer(id.into())));
                }
                if let Some(h) = hash.as_deref().filter(|h| !h.is_empty()) {
                    entries.push((s("hash"), s(h)));
                }
                rmpv::Value::Map(entries)
            }
            Self::Raw(val) => val.clone(),
        }
    }
}

impl From<OutgoingAttach> for rmpv::Value {
    fn from(attach: OutgoingAttach) -> Self {
        attach.to_value()
    }
}

impl Serialize for OutgoingAttach {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.to_value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for OutgoingAttach {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let val = rmpv::Value::deserialize(deserializer)?;
        let Some(entries) = val.as_map() else {
            return Ok(Self::Raw(val));
        };
        let get = |name: &str| -> Option<&rmpv::Value> {
            entries
                .iter()
                .find(|(k, _)| k.as_str() == Some(name))
                .map(|(_, v)| v)
        };
        let get_bytes = |name: &str| -> Option<Vec<u8>> {
            let v = get(name)?;
            if let Some(b) = v.as_slice() {
                return Some(b.to_vec());
            }
            v.as_array().map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_u64().and_then(|n| u8::try_from(n).ok()))
                    .collect()
            })
        };
        let attach_type = get("_type").and_then(rmpv::Value::as_str).unwrap_or("");
        match attach_type {
            "PHOTO" => {
                if let Some(tok) = get("photoToken").and_then(rmpv::Value::as_str) {
                    return Ok(Self::Photo {
                        photo_token: tok.to_owned(),
                    });
                }
            }
            "FILE" => {
                return Ok(Self::File {
                    file_id: get("fileId").and_then(lenient::value_to_i64),
                    token: get("token")
                        .and_then(rmpv::Value::as_str)
                        .map(ToOwned::to_owned),
                });
            }
            "AUDIO" => {
                return Ok(Self::Audio {
                    audio_id: get("audioId").and_then(lenient::value_to_i64),
                    token: get("token")
                        .and_then(rmpv::Value::as_str)
                        .map(ToOwned::to_owned),
                    wave: get_bytes("wave"),
                    duration: get("duration").and_then(lenient::value_to_i64),
                });
            }
            "VIDEO" => {
                return Ok(Self::Video {
                    video_id: get("videoId").and_then(lenient::value_to_i64),
                    token: get("token")
                        .and_then(rmpv::Value::as_str)
                        .map(ToOwned::to_owned),
                    video_type: get("videoType")
                        .and_then(lenient::value_to_i64)
                        .and_then(|v| i32::try_from(v).ok())
                        .unwrap_or(0),
                    wave: get_bytes("wave"),
                    duration: get("duration").and_then(lenient::value_to_i64),
                    thumbhash: get_bytes("thumbhash"),
                });
            }
            "STICKER" => {
                if let Some(id) = get("stickerId").and_then(lenient::value_to_i64) {
                    return Ok(Self::Sticker { sticker_id: id });
                }
            }
            "CONTACT" => {
                return Ok(Self::Contact {
                    contact_id: get("contactId").and_then(lenient::value_to_i64),
                    vcf_body: get("vcfBody")
                        .and_then(rmpv::Value::as_str)
                        .map(ToOwned::to_owned),
                    hash: get("hash")
                        .and_then(rmpv::Value::as_str)
                        .map(ToOwned::to_owned),
                });
            }
            _ => {}
        }
        Ok(Self::Raw(val))
    }
}

impl MessageAttach {
    /// Human-readable Russian badge for displaying media/file/control attachments in TUI/CLI.
    pub fn badge(&self) -> String {
        if self.malformed {
            return match self.attach_type.trim() {
                "" | "UNKNOWN" => "[Повреждённое вложение]".to_owned(),
                other => format!("[Повреждённое вложение: {other}]"),
            };
        }
        match self.attach_type.as_str() {
            "PHOTO" => match (self.width, self.height) {
                (Some(w), Some(h)) if w > 0 && h > 0 => format!("[Фото {w}x{h}]"),
                _ => "[Фото]".to_owned(),
            },
            "VIDEO" => match self.duration.filter(|&d| d > 0) {
                Some(d) => format!("[Видео {}]", format_duration(d)),
                None => "[Видео]".to_owned(),
            },
            "VIDEO_MSG" => match self.duration.filter(|&d| d > 0) {
                Some(d) => format!("[Видеосообщение {}]", format_duration(d)),
                None => "[Видеосообщение]".to_owned(),
            },
            "AUDIO" => match self.duration.filter(|&d| d > 0) {
                Some(d) => format!("[Аудио {}]", format_duration(d)),
                None => "[Аудио]".to_owned(),
            },
            "FILE" => {
                let fname = self
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let fsize = self.size.filter(|&s| s > 0).map(format_size);
                match (fname, fsize) {
                    (Some(n), Some(sz)) => format!("[Файл: {n} · {sz}]"),
                    (Some(n), None) => format!("[Файл: {n}]"),
                    (None, Some(sz)) => format!("[Файл · {sz}]"),
                    (None, None) => "[Файл]".to_owned(),
                }
            }
            "STICKER" => "[Стикер]".to_owned(),
            "CALL" => match self.duration.filter(|&d| d > 0) {
                Some(d) => format!("[Звонок {}]", format_duration(d)),
                None => "[Звонок]".to_owned(),
            },
            "SHARE" => {
                if let Some(t) = self
                    .title
                    .as_deref()
                    .or(self.url.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    format!("[Ссылка: {t}]")
                } else {
                    "[Ссылка]".to_owned()
                }
            }
            "CONTACT" => {
                let full_name = [
                    self.first_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty()),
                    self.last_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty()),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
                let display = self
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .or_else(|| (!full_name.is_empty()).then_some(full_name));
                match display {
                    Some(n) => format!("[Контакт: {n}]"),
                    None => "[Контакт]".to_owned(),
                }
            }
            "LOCATION" => "[Геолокация]".to_owned(),
            "POLL" => match self
                .title
                .as_deref()
                .or(self.text.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(t) => format!("[Опрос: {t}]"),
                None => "[Опрос]".to_owned(),
            },
            "PRESENT" => "[Подарок]".to_owned(),
            "INLINE_KEYBOARD" | "REPLY_KEYBOARD" => "[Кнопки]".to_owned(),
            "CONTROL" => match self.event.as_deref() {
                Some("new") => "[Чат создан]".to_owned(),
                Some("add") => "[Добавлены участники]".to_owned(),
                Some("remove") => "[Участник удалён]".to_owned(),
                Some("leave") => "[Участник покинул чат]".to_owned(),
                Some("title") => match self.title.as_deref().filter(|s| !s.is_empty()) {
                    Some(t) => format!("[Название изменено: {t}]"),
                    None => "[Название чата изменено]".to_owned(),
                },
                Some("icon") => "[Фото чата обновлено]".to_owned(),
                Some("pinMessage") => "[Сообщение закреплено]".to_owned(),
                Some("joinByLink") => "[Вход по ссылке]".to_owned(),
                Some("hello") => "[Приветствие]".to_owned(),
                Some(ev) if !ev.is_empty() => format!("[Событие: {ev}]"),
                _ => "[Системное событие]".to_owned(),
            },
            "" => "[Вложение]".to_owned(),
            other => format!("[{other}]"),
        }
    }

    /// Clean human-readable label for chat list previews without raw dimensions or keyboard tags.
    pub fn preview_label(&self) -> Option<String> {
        if self.malformed {
            return Some("Вложение".to_owned());
        }
        match self.attach_type.as_str() {
            "INLINE_KEYBOARD" | "REPLY_KEYBOARD" => None,
            "PHOTO" => Some(if self.is_gif {
                "GIF".to_owned()
            } else {
                "Фото".to_owned()
            }),
            "VIDEO" => Some(match self.duration.filter(|&d| d > 0) {
                Some(d) => format!("Видео {}", format_duration(d)),
                None => "Видео".to_owned(),
            }),
            "VIDEO_MSG" => Some(match self.duration.filter(|&d| d > 0) {
                Some(d) => format!("Видеосообщение {}", format_duration(d)),
                None => "Видеосообщение".to_owned(),
            }),
            "AUDIO" => Some(match self.duration.filter(|&d| d > 0) {
                Some(d) => format!("Аудио {}", format_duration(d)),
                None => "Аудио".to_owned(),
            }),
            "FILE" => Some(
                self.name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|n| format!("Файл: {n}"))
                    .unwrap_or_else(|| "Файл".to_owned()),
            ),
            "STICKER" => Some("Стикер".to_owned()),
            "CALL" => Some("Звонок".to_owned()),
            "SHARE" => Some(
                self.title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|t| format!("Ссылка: {t}"))
                    .unwrap_or_else(|| "Ссылка".to_owned()),
            ),
            "CONTACT" => Some("Контакт".to_owned()),
            "LOCATION" => Some("Геолокация".to_owned()),
            "POLL" => Some(
                self.title
                    .as_deref()
                    .or(self.text.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|t| format!("Опрос: {t}"))
                    .unwrap_or_else(|| "Опрос".to_owned()),
            ),
            "PRESENT" => Some("Подарок".to_owned()),
            "CONTROL" => Some(match self.event.as_deref() {
                Some("new") => "Чат создан".to_owned(),
                Some("add") => "Добавлены участники".to_owned(),
                Some("remove") => "Участник удалён".to_owned(),
                Some("leave") => "Участник покинул чат".to_owned(),
                Some("title") => match self.title.as_deref().filter(|s| !s.is_empty()) {
                    Some(t) => format!("Название изменено: {t}"),
                    None => "Название чата изменено".to_owned(),
                },
                Some("icon") => "Фото чата обновлено".to_owned(),
                Some("pinMessage") => "Сообщение закреплено".to_owned(),
                Some("joinByLink") => "Вход по ссылке".to_owned(),
                Some("hello") => "Приветствие".to_owned(),
                _ => "Системное событие".to_owned(),
            }),
            "" => Some("Вложение".to_owned()),
            other => Some(other.to_owned()),
        }
    }
}

fn format_duration(raw: i64) -> String {
    // MAX uses milliseconds for video/audio durations; guard small values that may already be seconds.
    let total_secs = if raw >= 1000 { raw / 1000 } else { raw };
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

fn format_size(bytes: i64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Text formatting / mention element inside `Message::elements` (`d3c.java` / `e3c.java`).
///
/// `from` and `length` mirror Java/MAX Android string indices (UTF-16 code units).
/// Unknown `element_type` values and extra fields are preserved without dropping message text (`M04`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MessageElement {
    #[serde(rename = "type", default, deserialize_with = "lenient::null_default")]
    pub element_type: String,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub from: i32,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub length: i32,
    #[serde(
        rename = "entityId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub entity_id: Option<i64>,
    #[serde(
        rename = "entityName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub entity_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attributes: Option<BTreeMap<String, rmpv::Value>>,
}

/// Reaction descriptor used in `MSG_REACTION (178)` and `MessageReactionInfo` (`g6c.java` / `xqo.java`).
///
/// Serializes as `{"reactionType": "EMOJI", "id": "👍"}` (wire request format) and
/// deserializes leniently from either that map OR a plain emoji string `"👍"`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Reaction {
    #[serde(rename = "reactionType")]
    pub reaction_type: String,
    pub id: String,
}

impl Reaction {
    pub fn emoji(id: impl Into<String>) -> Self {
        Self {
            reaction_type: "EMOJI".to_owned(),
            id: id.into(),
        }
    }
}

impl<'de> Deserialize<'de> for Reaction {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ReactionVisitor;

        impl<'de> Visitor<'de> for ReactionVisitor {
            type Value = Reaction;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a reaction map or emoji string")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(Reaction::default())
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Reaction::default())
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Reaction::emoji(v))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(Reaction::emoji(v))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut reaction_type: Option<String> = None;
                let mut id: Option<String> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "reactionType" => {
                            reaction_type = map.next_value::<Option<String>>()?;
                        }
                        "id" => {
                            id = map.next_value::<Option<String>>()?;
                        }
                        _ => {
                            let _ = map.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(Reaction {
                    reaction_type: reaction_type.unwrap_or_else(|| "EMOJI".to_owned()),
                    id: id.unwrap_or_default(),
                })
            }
        }

        deserializer.deserialize_any(ReactionVisitor)
    }
}

/// Counter entry inside `MessageReactionInfo::counters` (`tqo.b`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReactionCounter {
    #[serde(default)]
    pub reaction: Reaction,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub count: i32,
}

/// Reaction summary attached to a `Message` (`k6c.java` / `xqo.c`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MessageReactionInfo {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub counters: Vec<ReactionCounter>,
    #[serde(
        rename = "totalCount",
        default,
        deserialize_with = "lenient::i32_lenient"
    )]
    pub total_count: i32,
    #[serde(
        rename = "yourReaction",
        default,
        deserialize_with = "lenient::opt_reaction_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub your_reaction: Option<Reaction>,
}

/// User online/last-seen presence (`bwf` / `f5o.L`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Presence {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub seen: i64,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub status: Option<i32>,
}

impl Presence {
    /// Normalize `seen` to milliseconds (MAX sends Unix seconds on the wire).
    pub fn seen_ms(&self) -> i64 {
        if self.seen > 0 && self.seen < 10_000_000_000 {
            self.seen.saturating_mul(1000)
        } else {
            self.seen
        }
    }

    /// True if the user is currently online (`status == Some(1)` or seen within the last 5 minutes).
    pub fn is_online(&self, now_ms: i64) -> bool {
        if self.status == Some(1) {
            return true;
        }
        let seen_ms = self.seen_ms();
        seen_ms > 0 && now_ms.saturating_sub(seen_ms) <= 5 * 60 * 1000
    }
}

/// Member record returned by `CHAT_MEMBERS (59)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatMember {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub contact: Contact,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<Presence>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub permissions: Option<i32>,
    #[serde(
        rename = "inviterId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub inviter_id: Option<i64>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub member_type: Option<String>,
}

/// Folder inclusion/exclusion filter codes (`tp8.java` in MAX 26.44.0).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FolderFilter {
    Unread,
    Read,
    Channel,
    Chat,
    Dialog,
    Owner,
    Admin,
    Muted,
    Contact,
    NotContact,
    Bot,
    NotMuted,
    MarkedUnread,
    Org,
    Mention,
}

impl FolderFilter {
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::Unread => 0,
            Self::Read => 1,
            Self::Channel => 2,
            Self::Chat => 3,
            Self::Dialog => 4,
            Self::Owner => 5,
            Self::Admin => 6,
            Self::Muted => 7,
            Self::Contact => 8,
            Self::NotContact => 9,
            Self::Bot => 10,
            Self::NotMuted => 11,
            Self::MarkedUnread => 12,
            Self::Org => 13,
            Self::Mention => 14,
        }
    }

    pub const fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Unread),
            1 => Some(Self::Read),
            2 => Some(Self::Channel),
            3 => Some(Self::Chat),
            4 => Some(Self::Dialog),
            5 => Some(Self::Owner),
            6 => Some(Self::Admin),
            7 => Some(Self::Muted),
            8 => Some(Self::Contact),
            9 => Some(Self::NotContact),
            10 => Some(Self::Bot),
            11 => Some(Self::NotMuted),
            12 => Some(Self::MarkedUnread),
            13 => Some(Self::Org),
            14 => Some(Self::Mention),
            _ => None,
        }
    }

    pub fn parse_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "unread" => Some(Self::Unread),
            "read" => Some(Self::Read),
            "channel" | "channels" => Some(Self::Channel),
            "chat" | "chats" => Some(Self::Chat),
            "dialog" | "dialogs" => Some(Self::Dialog),
            "owner" => Some(Self::Owner),
            "admin" => Some(Self::Admin),
            "muted" => Some(Self::Muted),
            "contact" | "contacts" => Some(Self::Contact),
            "not_contact" | "not-contact" | "notcontact" => Some(Self::NotContact),
            "bot" | "bots" => Some(Self::Bot),
            "not_muted" | "not-muted" | "notmuted" => Some(Self::NotMuted),
            "marked_unread" | "marked-unread" => Some(Self::MarkedUnread),
            "org" => Some(Self::Org),
            "mention" | "mentions" => Some(Self::Mention),
            _ => None,
        }
    }
}

/// Folder behavior flags (`hq8.java` in MAX 26.44.0).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FolderOption {
    HideEmpty,
    NoDelete,
    NoTitleEdit,
    NoFiltersEdit,
    ChatSuggest,
    NoExclude,
    HiddenFolder,
}

impl FolderOption {
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::HideEmpty => 0,
            Self::NoDelete => 1,
            Self::NoTitleEdit => 2,
            Self::NoFiltersEdit => 3,
            Self::ChatSuggest => 4,
            Self::NoExclude => 5,
            Self::HiddenFolder => 6,
        }
    }

    pub const fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::HideEmpty),
            1 => Some(Self::NoDelete),
            2 => Some(Self::NoTitleEdit),
            3 => Some(Self::NoFiltersEdit),
            4 => Some(Self::ChatSuggest),
            5 => Some(Self::NoExclude),
            6 => Some(Self::HiddenFolder),
            _ => None,
        }
    }

    pub fn parse_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "hide_empty" | "hide-empty" => Some(Self::HideEmpty),
            "no_delete" | "no-delete" => Some(Self::NoDelete),
            "no_title_edit" | "no-title-edit" => Some(Self::NoTitleEdit),
            "no_filters_edit" | "no-filters-edit" => Some(Self::NoFiltersEdit),
            "chat_suggest" | "chat-suggest" => Some(Self::ChatSuggest),
            "no_exclude" | "no-exclude" => Some(Self::NoExclude),
            "hidden_folder" | "hidden-folder" => Some(Self::HiddenFolder),
            _ => None,
        }
    }
}

/// Chat folder returned by `FOLDERS_GET (272)` / `NOTIF_FOLDERS (277)` (`do8.java` / `ho3.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Folder {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "lenient::vec_i64_lenient")]
    pub include: Vec<i64>,
    #[serde(default, deserialize_with = "lenient::vec_i64_lenient")]
    pub exclude: Vec<i64>,
    #[serde(default, deserialize_with = "lenient::vec_i32_lenient")]
    pub filters: Vec<i32>,
    #[serde(
        rename = "sourceId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub source_id: Option<i64>,
    #[serde(default, deserialize_with = "lenient::vec_i32_lenient")]
    pub options: Vec<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(
        rename = "updateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub update_time: i64,
    #[serde(default, deserialize_with = "lenient::vec_i64_lenient")]
    pub favorites: Vec<i64>,
    #[serde(
        rename = "templateId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub template_id: Option<i64>,
    #[serde(
        rename = "isHiddenForAllFolder",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub is_hidden_for_all_folder: bool,
}

impl Folder {
    pub fn parsed_filters(&self) -> Vec<FolderFilter> {
        self.filters
            .iter()
            .filter_map(|&f| FolderFilter::from_i32(f))
            .collect()
    }

    pub fn parsed_options(&self) -> Vec<FolderOption> {
        self.options
            .iter()
            .filter_map(|&o| FolderOption::from_i32(o))
            .collect()
    }
}

/// Active session info entry returned by `SESSIONS_INFO (96)` (`gmi.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionInfo {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub client: String,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub info: String,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub location: String,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub time: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub current: bool,
}

/// Reply / Forward reference attached to an incoming or historical `Message`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MessageLink {
    #[serde(rename = "type", default, deserialize_with = "lenient::null_default")]
    pub link_type: String,
    #[serde(
        rename = "chatId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_id: Option<i64>,
    #[serde(
        rename = "messageId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub message_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Box<Message>>,
}

/// Scheduling attributes attached to delayed/scheduled messages (`lu6.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DelayedAttributes {
    #[serde(rename = "timeToFire", deserialize_with = "lenient::i64_lenient")]
    pub time_to_fire: i64,
    #[serde(
        rename = "notifySender",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub notify_sender: bool,
}

/// Chat message entity returned across `LOGIN`, `CHAT_HISTORY`, `MSG_SEND`, `MSG_EDIT`, `NOTIF_MESSAGE`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Message {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub time: i64,
    #[serde(
        rename = "updateTime",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub update_time: Option<i64>,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub sender: i64,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub cid: Option<i64>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub text: String,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub msg_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "lenient::attaches_lenient")]
    pub attaches: Vec<MessageAttach>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<MessageLink>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub elements: Vec<MessageElement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<i32>,
    #[serde(
        rename = "reactionInfo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub reaction_info: Option<MessageReactionInfo>,
    #[serde(
        rename = "delayedAttributes",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub delayed_attributes: Option<DelayedAttributes>,
}

impl Message {
    pub fn is_edited(&self) -> bool {
        self.status.as_deref() == Some("EDITED")
    }

    pub fn is_removed(&self) -> bool {
        self.status.as_deref() == Some("REMOVED")
    }

    /// Compact single-line summary used in chat lists and reply previews.
    pub fn preview(&self) -> String {
        if self.is_removed() {
            return "Сообщение удалено".to_owned();
        }
        let trimmed = self.text.trim();
        let labels: Vec<String> = self
            .attaches
            .iter()
            .filter_map(MessageAttach::preview_label)
            .collect();
        if !trimmed.is_empty() {
            let single_line = trimmed.replace(['\r', '\n'], " ");
            if labels.is_empty() {
                single_line
            } else {
                // Avoid cluttering captions with redundant media labels when a photo/video has text.
                let prefix = labels.join(", ");
                format!("{prefix} · {single_line}")
            }
        } else if !labels.is_empty() {
            labels.join(", ")
        } else if let Some(link) = &self.link {
            if link.link_type == "FORWARD" {
                "Пересланное сообщение".to_owned()
            } else {
                "Ответ".to_owned()
            }
        } else {
            String::new()
        }
    }
}

/// Chat / Dialog / Channel entity.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Chat {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(rename = "type", default, deserialize_with = "lenient::null_default")]
    pub chat_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub owner: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Map of `userId -> readMarkTimestampMs` (for dialogs/small groups).
    #[serde(default, deserialize_with = "lenient::i64_map")]
    pub participants: BTreeMap<i64, i64>,
    #[serde(
        rename = "participantsCount",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub participants_count: i32,
    #[serde(
        rename = "newMessages",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub new_messages: i32,
    #[serde(
        rename = "lastMessage",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub last_message: Option<Message>,
    /// Last mention message ID in this chat (`ap3.java:238`, `26.44.1 no3.java:236`).
    /// Defaults to `0` when omitted or null.
    #[serde(
        rename = "lastMentionMessageId",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub last_mention_message_id: i64,
    #[serde(
        rename = "lastEventTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub last_event_time: i64,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub modified: i64,
    #[serde(
        rename = "prevMessageId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub prev_message_id: Option<i64>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub cid: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(
        rename = "baseIconUrl",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub base_icon_url: Option<String>,
    #[serde(
        rename = "baseRawIconUrl",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub base_raw_icon_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<rmpv::Value>,
    #[serde(
        rename = "pinnedMessage",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pinned_message: Option<Box<Message>>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub options: BTreeMap<String, rmpv::Value>,
}

impl Chat {
    /// Best available avatar URL carried directly on the chat entity (groups/channels).
    pub fn icon_url(&self) -> Option<&str> {
        if let Some(url) = self
            .base_icon_url
            .as_deref()
            .or(self.base_raw_icon_url.as_deref())
            .filter(|s| !s.trim().is_empty())
        {
            return Some(url);
        }
        if let Some(icon) = &self.icon {
            if let Some(s) = icon.as_str().filter(|s| !s.trim().is_empty()) {
                return Some(s);
            }
            if let Some(entries) = icon.as_map() {
                for key in ["baseIconUrl", "baseUrl", "url"] {
                    if let Some(s) = entries
                        .iter()
                        .find(|(k, _)| k.as_str() == Some(key))
                        .and_then(|(_, v)| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                    {
                        return Some(s);
                    }
                }
            }
        }
        self.options
            .get("baseIconUrl")
            .or_else(|| self.options.get("iconUrl"))
            .and_then(rmpv::Value::as_str)
            .filter(|s| !s.trim().is_empty())
    }
    /// True if this chat represents "Saved Messages" (Избранное).
    pub fn is_saved_messages(&self, my_id: i64) -> bool {
        if self.id == 0 {
            return true;
        }
        self.chat_type == "DIALOG"
            && my_id != 0
            && self.participants.len() == 1
            && self.participants.contains_key(&my_id)
    }

    /// Returns the other user's ID in a 1-on-1 `DIALOG`, if determinable.
    pub fn dialog_partner_id(&self, my_id: i64) -> Option<i64> {
        if self.chat_type != "DIALOG" || self.is_saved_messages(my_id) {
            return None;
        }
        if let Some((&uid, _)) = self.participants.iter().find(|(&uid, _)| uid != my_id) {
            return Some(uid);
        }
        if let Some(msg) = &self.last_message {
            if msg.sender != 0 && msg.sender != my_id {
                return Some(msg.sender);
            }
        }
        None
    }

    /// True if the chat carries official/service flags.
    pub fn is_service_chat(&self) -> bool {
        self.chat_type == "SERVICE"
            || self
                .options
                .get("SERVICE_CHAT")
                .and_then(rmpv::Value::as_bool)
                .unwrap_or(false)
            || self
                .options
                .get("OFFICIAL")
                .and_then(rmpv::Value::as_bool)
                .unwrap_or(false)
    }

    /// Best timestamp for sorting chats newest-first.
    pub fn sort_timestamp(&self) -> i64 {
        let last_msg_time = self.last_message.as_ref().map(|m| m.time).unwrap_or(0);
        self.last_event_time.max(last_msg_time).max(self.modified)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_display_name_prefers_custom_then_full_name_then_link() {
        let contact = Contact {
            id: 42,
            names: vec![
                ContactName {
                    name: Some("Alexey".into()),
                    first_name: Some("Алексей".into()),
                    last_name: Some("Иванов".into()),
                    name_type: Some("ONEME".into()),
                },
                ContactName {
                    name: None,
                    first_name: Some("Лёша".into()),
                    last_name: None,
                    name_type: Some("CUSTOM".into()),
                },
            ],
            ..Default::default()
        };
        assert_eq!(contact.display_name(), "Лёша");

        let fallback = Contact {
            id: 99,
            link: Some("@maxbot".into()),
            ..Default::default()
        };
        assert_eq!(fallback.display_name(), "@maxbot");

        let bare = Contact {
            id: 777,
            ..Default::default()
        };
        assert_eq!(bare.display_name(), "User 777");
    }

    #[test]
    fn attach_badges_format_human_readable() {
        let photo = MessageAttach {
            attach_type: "PHOTO".into(),
            width: Some(1080),
            height: Some(1448),
            ..Default::default()
        };
        assert_eq!(photo.badge(), "[Фото 1080x1448]");

        let video = MessageAttach {
            attach_type: "VIDEO".into(),
            duration: Some(24_000),
            ..Default::default()
        };
        assert_eq!(video.badge(), "[Видео 0:24]");

        let file = MessageAttach {
            attach_type: "FILE".into(),
            name: Some("doc.pdf".into()),
            size: Some(1_677_722),
            ..Default::default()
        };
        assert_eq!(file.badge(), "[Файл: doc.pdf · 1.6 MB]");
    }

    #[test]
    fn chat_helpers_identify_saved_messages_and_partner() {
        let mut participants = BTreeMap::new();
        participants.insert(10, 1000);
        participants.insert(20, 2000);
        let dialog = Chat {
            id: 555,
            chat_type: "DIALOG".into(),
            participants,
            ..Default::default()
        };
        assert!(!dialog.is_saved_messages(10));
        assert_eq!(dialog.dialog_partner_id(10), Some(20));

        let saved = Chat {
            id: 0,
            chat_type: "DIALOG".into(),
            ..Default::default()
        };
        assert!(saved.is_saved_messages(10));
        assert_eq!(saved.dialog_partner_id(10), None);
    }

    #[test]
    fn reaction_and_presence_lenient_decoding() {
        // Server encodes counters[i].reaction and yourReaction as plain strings in MAX 26.43.0
        let raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("totalCount".into()),
                rmpv::Value::Integer(3.into()),
            ),
            (
                rmpv::Value::String("yourReaction".into()),
                rmpv::Value::String("👍".into()),
            ),
            (
                rmpv::Value::String("counters".into()),
                rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("reaction".into()),
                        rmpv::Value::String("👍".into()),
                    ),
                    (
                        rmpv::Value::String("count".into()),
                        rmpv::Value::Integer(2.into()),
                    ),
                ])]),
            ),
        ]);
        let info: MessageReactionInfo = rmpv::ext::from_value(raw).unwrap();
        assert_eq!(info.total_count, 3);
        assert_eq!(info.your_reaction.as_ref().unwrap().id, "👍");
        assert_eq!(info.counters.len(), 1);
        assert_eq!(info.counters[0].reaction.reaction_type, "EMOJI");
        assert_eq!(info.counters[0].count, 2);

        let now_ms = 1_710_000_000_000i64;
        let online_by_status = Presence {
            seen: 1_700_000_000,
            status: Some(1),
        };
        assert!(online_by_status.is_online(now_ms));
        let online_recent = Presence {
            seen: (now_ms / 1000) - 60,
            status: None,
        };
        assert!(online_recent.is_online(now_ms));
        let offline_old = Presence {
            seen: (now_ms / 1000) - 3600,
            status: Some(0),
        };
        assert!(!offline_old.is_online(now_ms));
    }

    #[test]
    fn outgoing_attach_roundtrips_with_binary_wave_and_thumbhash() {
        let attaches = vec![
            OutgoingAttach::photo("photo_tok_1"),
            OutgoingAttach::file(Some(42), Some("file_tok".into())),
            OutgoingAttach::audio(Some(77), None, Some(vec![10, 128, 255]), Some(3200)),
            OutgoingAttach::video_circle(
                Some(88),
                Some("vid_tok".into()),
                Some(vec![1, 2, 3]),
                Some(5500),
                Some(vec![0xAA, 0xBB]),
            ),
            OutgoingAttach::sticker(9001),
            OutgoingAttach::contact(
                Some(555),
                Some("BEGIN:VCARD\nFN:Alice\nEND:VCARD".into()),
                None,
            ),
            OutgoingAttach::Raw(rmpv::Value::Map(vec![(
                rmpv::Value::String("_type".into()),
                rmpv::Value::String("CUSTOM".into()),
            )])),
        ];
        for attach in attaches {
            let bytes = rmp_serde::to_vec_named(&attach).unwrap();
            let decoded: OutgoingAttach = rmp_serde::from_slice(&bytes).unwrap();
            assert_eq!(decoded, attach);
        }

        assert_eq!(
            FolderFilter::parse_name("not_muted"),
            Some(FolderFilter::NotMuted)
        );
        assert_eq!(FolderFilter::Mention.as_i32(), 14);
        assert_eq!(
            FolderOption::parse_name("hidden_folder"),
            Some(FolderOption::HiddenFolder)
        );
    }

    #[test]
    fn attaches_lenient_preserves_text_and_marks_malformed_attaches() {
        let raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("id".into()),
                rmpv::Value::Integer(901.into()),
            ),
            (
                rmpv::Value::String("sender".into()),
                rmpv::Value::Integer(42.into()),
            ),
            (
                rmpv::Value::String("time".into()),
                rmpv::Value::Integer(1_710_000_000_000i64.into()),
            ),
            (
                rmpv::Value::String("text".into()),
                rmpv::Value::String("Текст сообщения должен сохраниться".into()),
            ),
            (
                rmpv::Value::String("attaches".into()),
                rmpv::Value::Array(vec![
                    rmpv::Value::Map(vec![
                        (
                            rmpv::Value::String("_type".into()),
                            rmpv::Value::String("PHOTO".into()),
                        ),
                        (
                            rmpv::Value::String("width".into()),
                            rmpv::Value::String("800".into()),
                        ),
                        (
                            rmpv::Value::String("height".into()),
                            rmpv::Value::Integer(600.into()),
                        ),
                    ]),
                    rmpv::Value::Map(vec![
                        (
                            rmpv::Value::String("_type".into()),
                            rmpv::Value::String("FUTURE_CARD".into()),
                        ),
                        (
                            rmpv::Value::String("size".into()),
                            rmpv::Value::String("not-a-number".into()),
                        ),
                        (
                            rmpv::Value::String("title".into()),
                            rmpv::Value::String("Card".into()),
                        ),
                    ]),
                    rmpv::Value::Integer(777.into()),
                ]),
            ),
        ]);
        let msg: Message = rmpv::ext::from_value(raw).unwrap();
        assert_eq!(msg.id, 901);
        assert_eq!(msg.text, "Текст сообщения должен сохраниться");
        assert_eq!(msg.attaches.len(), 3);
        assert!(!msg.attaches[0].malformed);
        assert_eq!(msg.attaches[0].width, Some(800));
        assert_eq!(msg.attaches[0].badge(), "[Фото 800x600]");
        assert!(msg.attaches[1].malformed);
        assert_eq!(msg.attaches[1].attach_type, "FUTURE_CARD");
        assert_eq!(msg.attaches[1].title.as_deref(), Some("Card"));
        assert_eq!(
            msg.attaches[1].badge(),
            "[Повреждённое вложение: FUTURE_CARD]"
        );
        assert!(msg.attaches[2].malformed);
        assert_eq!(msg.attaches[2].attach_type, "UNKNOWN");
        assert_eq!(msg.attaches[2].badge(), "[Повреждённое вложение]");
    }
}
