use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::payload::types::{lenient, Chat, Contact, Folder, FolderFilter, FolderOption, Reaction};

// ---------------------------------------------------------------------------
// Folders CRUD (274, 275, 276)
// ---------------------------------------------------------------------------

/// Request payload for `FOLDERS_UPDATE (274)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FoldersUpdateRequest {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub include: Vec<i64>,
    #[serde(default)]
    pub exclude: Vec<i64>,
    #[serde(default)]
    pub filters: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widgets: Option<Vec<rmpv::Value>>,
}

impl FoldersUpdateRequest {
    pub fn with_filters(mut self, filters: &[FolderFilter]) -> Self {
        self.filters = filters.iter().map(|f| f.as_i32()).collect();
        self
    }

    pub fn with_options(mut self, options: &[FolderOption]) -> Self {
        self.options = options.iter().map(|o| o.as_i32()).collect();
        self
    }
}

/// Response payload for `FOLDERS_UPDATE (274)`, `FOLDERS_REORDER (275)`, `FOLDERS_DELETE (276)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FoldersUpdateResponse {
    #[serde(
        rename = "folderSync",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub folder_sync: i64,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub folders: Vec<Folder>,
    #[serde(
        rename = "foldersOrder",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub folders_order: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Folder>,
}

/// Request payload for `FOLDERS_REORDER (275)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldersReorderRequest {
    #[serde(rename = "foldersOrder")]
    pub folders_order: Vec<String>,
    #[serde(
        rename = "folderSync",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub folder_sync: Option<i64>,
}

/// Request payload for `FOLDERS_DELETE (276)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldersDeleteRequest {
    #[serde(rename = "folderIds")]
    pub folder_ids: Vec<String>,
}

// ---------------------------------------------------------------------------
// Chat Invite Links (221, 222, 223)
// ---------------------------------------------------------------------------

/// Invite link metadata returned by `CHAT_LINKS_LIST (221)` / `CHAT_LINK_CREATE (222)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatLink {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub link: String,
    #[serde(
        rename = "chatId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_id: Option<i64>,
    #[serde(
        rename = "creatorId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub creator_id: Option<i64>,
    #[serde(
        rename = "createTime",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub create_time: Option<i64>,
    #[serde(
        rename = "expireTime",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub expire_time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(
        rename = "usersCount",
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub users_count: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked: Option<bool>,
}

/// Request payload for `CHAT_LINKS_LIST (221)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLinksListRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
}

/// Response payload for `CHAT_LINKS_LIST (221)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatLinksListResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub links: Vec<ChatLink>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

/// Request payload for `CHAT_LINK_CREATE (222)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatLinkCreateRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(
        rename = "expireTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub expire_time: Option<i64>,
    #[serde(
        rename = "usageLimit",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub usage_limit: Option<i32>,
    #[serde(
        rename = "revokePrevious",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub revoke_previous: Option<bool>,
}

/// Response payload for `CHAT_LINK_CREATE (222)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatLinkCreateResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(rename = "chatLink", default, skip_serializing_if = "Option::is_none")]
    pub chat_link: Option<ChatLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
}

/// Request payload for `CHAT_LINK_DELETE (223)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLinkDeleteRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub link: String,
}

// ---------------------------------------------------------------------------
// Video Upload (82), Stickers & Lottie Assets (81, 193, 194, 26, 28, 30)
// ---------------------------------------------------------------------------

/// Request payload for `VIDEO_UPLOAD (82)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoUploadRequest {
    #[serde(rename = "type")]
    pub upload_type: i32,
    pub count: i32,
    #[serde(
        rename = "uploaderType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub uploader_type: Option<String>,
}

/// Single upload target inside `VideoUploadResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VideoUploadInfo {
    #[serde(rename = "videoId", default, deserialize_with = "lenient::i64_lenient")]
    pub video_id: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// Response payload for `VIDEO_UPLOAD (82)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VideoUploadResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub info: Vec<VideoUploadInfo>,
}

/// Sticker descriptor returned by `STICKER_SUGGEST (194)`, `STICKER_CREATE (193)`, `ASSETS_GET*`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StickerInfo {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub width: i32,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub height: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(rename = "lottieUrl", default, skip_serializing_if = "Option::is_none")]
    pub lottie_url: Option<String>,
    #[serde(rename = "audioUrl", default, skip_serializing_if = "Option::is_none")]
    pub audio_url: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub sticker_type: Option<String>,
    #[serde(
        rename = "setId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub set_id: Option<i64>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub emojis: Vec<String>,
    #[serde(
        rename = "authorType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub author_type: Option<String>,
}

/// Sticker pack metadata returned by `ASSETS_GET (26)` / `ASSETS_GET_BY_IDS (28)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StickerSet {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub name: String,
    #[serde(rename = "iconUrl", default, skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
    #[serde(
        rename = "authorId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub author_id: Option<i64>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub stickers: Vec<StickerInfo>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub installed: bool,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub set_type: Option<String>,
}

/// Parsed `rlottie` / TGS animation metadata.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LottieAsset {
    pub raw_json: String,
    pub version: Option<String>,
    pub frame_rate: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// Request payload for `STICKER_UPLOAD (81)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickerUploadRequest {
    pub count: i32,
    #[serde(
        rename = "stickerSetId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub sticker_set_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lottie: Option<bool>,
}

/// Single upload target inside `StickerUploadResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StickerUploadInfo {
    #[serde(
        rename = "stickerId",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub sticker_id: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// Response payload for `STICKER_UPLOAD (81)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StickerUploadResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub info: Vec<StickerUploadInfo>,
}

/// Request payload for `STICKER_CREATE (193)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StickerCreateRequest {
    #[serde(rename = "stickerId", default, skip_serializing_if = "Option::is_none")]
    pub sticker_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    #[serde(rename = "lottieUrl", default, skip_serializing_if = "Option::is_none")]
    pub lottie_url: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub sticker_type: Option<String>,
}

/// Response payload for `STICKER_CREATE (193)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StickerCreateResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticker: Option<StickerInfo>,
}

/// Request payload for `STICKER_SUGGEST (194)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickerSuggestRequest {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
}

/// Response payload for `STICKER_SUGGEST (194)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StickerSuggestResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub stickers: Vec<StickerInfo>,
    #[serde(
        rename = "stickerIds",
        default,
        deserialize_with = "lenient::vec_i64_lenient"
    )]
    pub sticker_ids: Vec<i64>,
}

/// Request payload for `ASSETS_GET (26)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AssetsGetRequest {
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub asset_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
}

/// Request payload for `ASSETS_GET_BY_IDS (28)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetsGetByIdsRequest {
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub asset_type: Option<String>,
    pub ids: Vec<i64>,
}

/// Response payload for `ASSETS_GET (26)` / `ASSETS_GET_BY_IDS (28)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AssetsGetResponse {
    #[serde(
        rename = "stickerSets",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub sticker_sets: Vec<StickerSet>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub stickers: Vec<StickerInfo>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub sync: Option<i64>,
}

// ---------------------------------------------------------------------------
// Stories (208..220, 216)
// ---------------------------------------------------------------------------

/// Story view/reaction statistics.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StoryStats {
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub views: i32,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub reactions: i32,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub replies: i32,
}

/// Numeric owner type from nok.java. Unknown types are preserved on receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StoryOwnerKind(pub u8);

impl StoryOwnerKind {
    pub const USER: Self = Self(0);
    pub const CHAT: Self = Self(1);
    pub const CHANNEL: Self = Self(2);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryOwner {
    #[serde(rename = "ownerId", deserialize_with = "lenient::i64_lenient")]
    pub owner_id: i64,
    #[serde(rename = "type")]
    pub kind: StoryOwnerKind,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoriesByOwnersRequest {
    pub owners: Vec<StoryOwner>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PeerStories {
    pub owner: StoryOwner,
    #[serde(default)]
    pub stories: Vec<Story>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoriesByOwnersResponse {
    #[serde(default)]
    pub peer_stories: Vec<PeerStories>,
    #[serde(default)]
    pub stories_previews: Vec<rmpv::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OwnerStoriesRequest {
    pub owner: StoryOwner,
    #[serde(rename = "storyIds")]
    pub story_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OwnerStoryRequest {
    pub owner: StoryOwner,
    #[serde(rename = "storyId")]
    pub story_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reaction: Option<StoryReaction>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoryReaction {
    #[serde(rename = "reactionType")]
    kind: u8,
    pub id: String,
}

impl StoryReaction {
    pub fn emoji(id: impl Into<String>) -> Self {
        Self {
            kind: 0,
            id: id.into(),
        }
    }
    pub fn sticker(id: impl Into<String>) -> Self {
        Self {
            kind: 1,
            id: id.into(),
        }
    }
}

/// MAX 26.45 stories-default-ttl-options indexes durations in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum StoryTtl {
    Hours6 = 6 * 3_600_000,
    Hours12 = 12 * 3_600_000,
    #[default]
    Hours24 = 24 * 3_600_000,
    Hours48 = 48 * 3_600_000,
}

impl StoryTtl {
    pub fn from_option(index: i32) -> Self {
        match index {
            0 => Self::Hours6,
            1 => Self::Hours12,
            3 => Self::Hours48,
            _ => Self::Hours24,
        }
    }
}

impl Serialize for StoryTtl {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i32(*self as i32)
    }
}

/// Fractions of the story canvas. Rotation is measured in degrees.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StoryCoordinates {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rotation: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoryLink {
    pub url: String,
}

/// Clickable LINK (0) or STICKERPOST (1) layer, as encoded by t1h.java.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryLayer {
    #[serde(rename = "type")]
    kind: u8,
    pub coordinates: StoryCoordinates,
    pub clickable_link: StoryLink,
}

impl StoryLayer {
    pub fn link(url: impl Into<String>, mut coordinates: StoryCoordinates) -> Self {
        coordinates.rotation = coordinates.rotation.rem_euclid(360.0);
        Self {
            kind: 0,
            coordinates,
            clickable_link: StoryLink { url: url.into() },
        }
    }

    /// Pass the stories-stickerpost-layer flag. Disabled clients send a regular link.
    pub fn sticker_post(
        url: impl Into<String>,
        coordinates: StoryCoordinates,
        enabled: bool,
    ) -> Self {
        Self {
            kind: u8::from(enabled),
            ..Self::link(url, coordinates)
        }
    }

    pub fn is_sticker_post(&self) -> bool {
        self.kind == 1
    }
}

/// A story inside the 26.45 STORIES_SEND array. Settings are the Android bit mask.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryDraft {
    pub cid: i64,
    pub settings: i32,
    pub media: rmpv::Value,
    pub expiration: StoryTtl,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<StoryLayer>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blacklist_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoriesBatchRequest {
    pub stories: Vec<StoryDraft>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoriesBatchResponse {
    #[serde(default)]
    pub stories: Vec<Story>,
    pub stories_preview: Option<rmpv::Value>,
}

/// Story privacy / publishing settings inside `STORIES_SEND (215)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StorySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    #[serde(
        rename = "allowReplies",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub allow_replies: Option<bool>,
    #[serde(
        rename = "allowReactions",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub allow_reactions: Option<bool>,
}

/// Story item returned by `STORIES_*` endpoints and `NOTIF_STORIES_UPDATE (216)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Story {
    /// MAX 26.45 nested owner. Legacy payloads use the flat owner_id below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<StoryOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiration: Option<i64>,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(rename = "ownerId", default, deserialize_with = "lenient::i64_lenient")]
    pub owner_id: i64,
    #[serde(
        rename = "createdAt",
        alias = "time",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub created_at: i64,
    #[serde(
        rename = "expireAt",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub expire_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<rmpv::Value>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub layers: Vec<rmpv::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<StoryStats>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub viewed: bool,
    #[serde(
        rename = "myReaction",
        default,
        deserialize_with = "lenient::opt_reaction_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub my_reaction: Option<Reaction>,
}

impl Story {
    pub fn effective_owner_id(&self) -> i64 {
        self.owner.map_or(self.owner_id, |owner| owner.owner_id)
    }

    /// Keep unknown layers in the raw payload and expose recognized clickable layers.
    pub fn clickable_layers(&self) -> impl Iterator<Item = StoryLayer> + '_ {
        self.layers.iter().filter_map(|raw| {
            let layer: StoryLayer = rmpv::ext::from_value(raw.clone()).ok()?;
            (layer.kind <= 1).then_some(layer)
        })
    }
}

/// Per-owner story feed inside `StoriesListResponse`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StoryFeed {
    #[serde(rename = "ownerId", default, deserialize_with = "lenient::i64_lenient")]
    pub owner_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Contact>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub stories: Vec<Story>,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub unseen: i32,
}

/// Request payload for `STORIES_LIST (208)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StoriesListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
}

/// Response payload for `STORIES_LIST (208)` and `STORIES_LIST_BY_OWNER_ID (209)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StoriesListResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub stories: Vec<Story>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub feeds: Vec<StoryFeed>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

/// Request payload for `STORIES_LIST_BY_OWNER_ID (209)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesListByOwnerIdRequest {
    #[serde(rename = "ownerId")]
    pub owner_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
}

/// Request payload for `STORIES_GET_BY_STORY_ID (220)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesGetByStoryIdRequest {
    #[serde(rename = "storyIds", default, skip_serializing_if = "Vec::is_empty")]
    pub story_ids: Vec<i64>,
    #[serde(rename = "storyId", default, skip_serializing_if = "Option::is_none")]
    pub story_id: Option<i64>,
}

/// Response payload for `STORIES_GET_BY_STORY_ID (220)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StoriesGetByStoryIdResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub stories: Vec<Story>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story: Option<Story>,
}

/// Request payload for `STORIES_SEND (215)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoriesSendRequest {
    pub cid: i64,
    #[serde(default)]
    pub settings: StorySettings,
    #[serde(default = "default_empty_msgpack_map")]
    pub media: rmpv::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiration: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<rmpv::Value>,
    #[serde(
        rename = "blacklistIds",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub blacklist_ids: Vec<i64>,
}

impl Default for StoriesSendRequest {
    fn default() -> Self {
        Self {
            cid: 0,
            settings: StorySettings::default(),
            media: default_empty_msgpack_map(),
            expiration: None,
            layers: Vec::new(),
            blacklist_ids: Vec::new(),
        }
    }
}

fn default_empty_msgpack_map() -> rmpv::Value {
    rmpv::Value::Map(Vec::new())
}

/// Response payload for `STORIES_SEND (215)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StoriesSendResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story: Option<Story>,
}

/// Request payload for `STORIES_REACT (213)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesReactRequest {
    #[serde(rename = "storyId")]
    pub story_id: i64,
    #[serde(rename = "ownerId")]
    pub owner_id: i64,
    pub reaction: Reaction,
}

/// Request payload for `STORIES_MARK (214)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesMarkRequest {
    #[serde(rename = "storyId")]
    pub story_id: i64,
    #[serde(rename = "ownerId")]
    pub owner_id: i64,
}

/// Request payload for `STORIES_DELETE (218)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesDeleteRequest {
    #[serde(rename = "storyId")]
    pub story_id: i64,
}

/// Server push payload for `NOTIF_STORIES_UPDATE (216)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifStoriesUpdate {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub stories: Vec<Story>,
    #[serde(
        rename = "deletedIds",
        default,
        deserialize_with = "lenient::vec_i64_lenient"
    )]
    pub deleted_ids: Vec<i64>,
    #[serde(
        rename = "ownerId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub owner_id: Option<i64>,
}

// ---------------------------------------------------------------------------
// Calls & Video Chat (76, 78, 79, 84, 137, 163, 165, 166, 167, 195)
// ---------------------------------------------------------------------------

/// Request payload for `VIDEO_CHAT_START (76)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct VideoChatStartRequest {
    #[serde(
        rename = "conversationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub conversation_id: Option<String>,
    #[serde(rename = "calleeIds", default, skip_serializing_if = "Vec::is_empty")]
    pub callee_ids: Vec<i64>,
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "isVideo")]
    pub is_video: bool,
    #[serde(
        rename = "internalParams",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub internal_params: Option<rmpv::Value>,
}

/// Request payload for `VIDEO_CHAT_START_ACTIVE (78)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct VideoChatStartActiveRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "isVideo")]
    pub is_video: bool,
    #[serde(
        rename = "conversationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub conversation_id: Option<String>,
    #[serde(
        rename = "internalParams",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub internal_params: Option<rmpv::Value>,
}

/// Response payload for `VIDEO_CHAT_START (76)`, `VIDEO_CHAT_START_ACTIVE (78)`, `VIDEO_CHAT_JOIN (166)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct VideoChatStartResponse {
    #[serde(
        rename = "conversationId",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub conversation_id: String,
    #[serde(rename = "joinLink", default, skip_serializing_if = "Option::is_none")]
    pub join_link: Option<String>,
    #[serde(
        rename = "turnServer",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub turn_server: Option<rmpv::Value>,
    #[serde(
        rename = "stunServer",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub stun_server: Option<rmpv::Value>,
    #[serde(rename = "sdpOffer", default, skip_serializing_if = "Option::is_none")]
    pub sdp_offer: Option<String>,
    #[serde(rename = "sdpAnswer", default, skip_serializing_if = "Option::is_none")]
    pub sdp_answer: Option<String>,
    #[serde(
        rename = "internalParams",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub internal_params: Option<rmpv::Value>,
    #[serde(
        rename = "chatId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_id: Option<i64>,
    #[serde(
        rename = "callerId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub caller_id: Option<i64>,
}

/// Request payload for `VIDEO_CHAT_JOIN (166)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct VideoChatJoinRequest {
    #[serde(rename = "conversationId")]
    pub conversation_id: String,
    #[serde(rename = "isVideo")]
    pub is_video: bool,
    #[serde(rename = "joinLink", default, skip_serializing_if = "Option::is_none")]
    pub join_link: Option<String>,
    #[serde(
        rename = "internalParams",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub internal_params: Option<rmpv::Value>,
}

/// Request payload for `VIDEO_CHAT_HANGUP (167)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoChatHangupRequest {
    #[serde(rename = "conversationId")]
    pub conversation_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Request payload for `VIDEO_CHAT_MEMBERS (195)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoChatMembersRequest {
    #[serde(rename = "conversationId")]
    pub conversation_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
}

/// Participant entry in `VideoChatMembersResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VideoChatMember {
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(
        rename = "audioEnabled",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub audio_enabled: Option<bool>,
    #[serde(
        rename = "videoEnabled",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub video_enabled: Option<bool>,
}

/// Response payload for `VIDEO_CHAT_MEMBERS (195)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VideoChatMembersResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub members: Vec<VideoChatMember>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

/// Request payload for `VIDEO_CHAT_CREATE_JOIN_LINK (84)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VideoChatCreateJoinLinkRequest {
    #[serde(
        rename = "conversationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub conversation_id: Option<String>,
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "isVideo")]
    pub is_video: bool,
}

/// Response payload for `VIDEO_CHAT_CREATE_JOIN_LINK (84)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VideoChatCreateJoinLinkResponse {
    #[serde(
        rename = "joinLink",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub join_link: String,
    #[serde(
        rename = "conversationId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub conversation_id: Option<String>,
}

/// Request payload for `VIDEO_CHAT_HISTORY (79)` / `CALL_HISTORY (163)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VideoChatHistoryRequest {
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "fromTime", default, skip_serializing_if = "Option::is_none")]
    pub from_time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
}

/// Call history item in `VIDEO_CHAT_HISTORY (79)` / `NOTIF_CALL_HISTORY (165)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CallHistoryEntry {
    #[serde(
        rename = "conversationId",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub conversation_id: String,
    #[serde(
        rename = "chatId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_id: Option<i64>,
    #[serde(
        rename = "callerId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub caller_id: Option<i64>,
    #[serde(
        rename = "isVideo",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub is_video: bool,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub time: i64,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub duration: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

/// Response payload for `VIDEO_CHAT_HISTORY (79)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct VideoChatHistoryResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub calls: Vec<CallHistoryEntry>,
    #[serde(
        rename = "hasMore",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub has_more: bool,
    #[serde(default, deserialize_with = "lenient::i64_map")]
    pub extra: BTreeMap<i64, rmpv::Value>,
}

/// Server push payload for `NOTIF_CALL_START (137)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifCallStart {
    #[serde(
        rename = "conversationId",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub conversation_id: String,
    #[serde(
        rename = "callerId",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub caller_id: i64,
    #[serde(
        rename = "chatId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_id: Option<i64>,
    #[serde(
        rename = "isVideo",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub is_video: bool,
    #[serde(rename = "joinLink", default, skip_serializing_if = "Option::is_none")]
    pub join_link: Option<String>,
    #[serde(
        rename = "internalParams",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub internal_params: Option<rmpv::Value>,
}

/// Server push payload for `NOTIF_CALL_HISTORY (165)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifCallHistory {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub calls: Vec<CallHistoryEntry>,
}

// ---------------------------------------------------------------------------
// 0.17.0 · Stories stats/settings/history & Asset sync/mutations
// ---------------------------------------------------------------------------

/// Request payload for `STORIES_GET_STATS (211)` (`t1h.java:228`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesGetStatsRequest {
    #[serde(rename = "storyIds")]
    pub story_ids: Vec<i64>,
}

/// Response payload for `STORIES_GET_STATS (211)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StoriesGetStatsResponse {
    #[serde(default)]
    pub stats: std::collections::BTreeMap<String, StoryStats>,
}

/// Request payload for `STORIES_GET_DETAILED_STATS (212)` (`t1h.java:277`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesGetDetailedStatsRequest {
    #[serde(rename = "storyId")]
    pub story_id: i64,
    pub filter: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
}

/// Response payload for `STORIES_GET_DETAILED_STATS (212)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StoriesGetDetailedStatsResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<StoryStats>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

/// Request payload for `STORIES_EDIT (217)` (`t1h.java:247`).
/// Distinguishes omitted `blacklist_ids` (`None`) from an explicit empty list (`Some(vec![])`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesEditRequest {
    #[serde(rename = "storyId")]
    pub story_id: i64,
    pub settings: i32,
    #[serde(
        rename = "blacklistIds",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub blacklist_ids: Option<Vec<i64>>,
}

/// Request payload for `STORIES_HISTORY_GET_BY_OWNER_ID (219)` (`t1h.java:175`).
/// Does not include an unconfirmed `owner` field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoriesHistoryRequest {
    pub count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
}

impl Default for StoriesHistoryRequest {
    fn default() -> Self {
        Self {
            count: 30,
            marker: None,
        }
    }
}

/// Request payload for `ASSETS_SYNC (30)` (`i2e.java:230`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetsSyncRequest {
    #[serde(rename = "updatesSync")]
    pub updates_sync: Vec<i64>,
}

/// Response payload for `ASSETS_SYNC (30)` (lenient map/value container).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AssetsSyncResponse {
    #[serde(default)]
    pub sync: i64,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<rmpv::Value>,
}

/// Server push payload for `NOTIF_ASSETS_UPDATE (150)` (`yqd.java:37`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifAssetsUpdate {
    #[serde(rename = "id", default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(default, deserialize_with = "lenient::vec_i64_lenient")]
    pub ids: Vec<i64>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub asset_type: Option<String>,
    #[serde(
        rename = "updateType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub update_type: Option<String>,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub sync: i64,
    #[serde(rename = "recentsList", default)]
    pub recents_list: Vec<rmpv::Value>,
    #[serde(rename = "recentEmojiList", default)]
    pub recent_emoji_list: Vec<rmpv::Value>,
}

/// Request payload for `ASSETS_ADD (29)` (`i2e.java:170`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetsAddRequest {
    #[serde(rename = "type")]
    pub asset_type: String,
    pub id: i64,
}

/// Request payload for `ASSETS_REMOVE (259)` (`i2e.java:205`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetsRemoveRequest {
    #[serde(rename = "type")]
    pub asset_type: String,
    pub ids: Vec<i64>,
}

/// Request payload for `ASSETS_MOVE (260)` (`y60.java:35`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetsMoveRequest {
    #[serde(rename = "type")]
    pub asset_type: String,
    pub id: i64,
    #[serde(rename = "prevId", default, skip_serializing_if = "Option::is_none")]
    pub prev_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i32>,
}

/// Request payload for `ASSETS_LIST_MODIFY (261)` (`w60.java:32`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetsListModifyRequest {
    #[serde(rename = "type")]
    pub asset_type: String,
    pub ids: Vec<i64>,
    #[serde(
        rename = "updateTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub update_time: Option<i64>,
}

/// Common boolean+sync response for asset mutation opcodes (`29`, `259`, `260`, `261`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AssetsModifyResponse {
    #[serde(default)]
    pub success: bool,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub sync: i64,
}

// ---------------------------------------------------------------------------
// 0.19.0 · Call history sync & selective clear (163, 164)
// ---------------------------------------------------------------------------

/// Request payload for `CALL_HISTORY (163)` (`i2e.java:215`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallHistorySyncRequest {
    #[serde(rename = "callHistorySync")]
    pub call_history_sync: i64,
}

/// Lenient response payload for `CALL_HISTORY (163)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CallHistorySyncResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub calls: Vec<CallHistoryEntry>,
    #[serde(
        rename = "callHistorySync",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub call_history_sync: i64,
}

/// Request payload for `CALL_HISTORY_CLEAR (164)` (`i2e.java:134`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallHistoryClearRequest {
    #[serde(rename = "historyIds")]
    pub history_ids: Vec<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Opcode, Packet, PacketCmd};

    #[test]
    fn v11_social_payloads_roundtrip_msgpack() {
        let f_upd = FoldersUpdateRequest {
            id: "work".into(),
            title: "Работа".into(),
            include: vec![10, 20],
            ..Default::default()
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 1, Opcode::FoldersUpdate, &f_upd)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<FoldersUpdateRequest>().unwrap(), f_upd);

        let f_reord = FoldersReorderRequest {
            folders_order: vec!["work".into(), "personal".into()],
            folder_sync: Some(42),
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            2,
            Opcode::FoldersReorder,
            &f_reord,
        )
        .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<FoldersReorderRequest>().unwrap(),
            f_reord
        );

        let f_del = FoldersDeleteRequest {
            folder_ids: vec!["work".into()],
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 3, Opcode::FoldersDelete, &f_del)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<FoldersDeleteRequest>().unwrap(), f_del);

        let v_up = VideoUploadRequest {
            upload_type: 1,
            count: 1,
            uploader_type: Some("VIDEO_MSG".into()),
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 4, Opcode::VideoUpload, &v_up).unwrap();
        assert_eq!(pkt.decode_msgpack::<VideoUploadRequest>().unwrap(), v_up);

        let st_send = StoriesSendRequest {
            cid: 999,
            settings: StorySettings {
                visibility: Some("ALL".into()),
                allow_replies: Some(true),
                allow_reactions: Some(true),
            },
            media: rmpv::Value::Map(vec![(
                rmpv::Value::String("photoToken".into()),
                rmpv::Value::String("tok_story".into()),
            )]),
            expiration: Some(86_400),
            layers: Vec::new(),
            blacklist_ids: vec![55],
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 5, Opcode::StoriesSend, &st_send)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<StoriesSendRequest>().unwrap(), st_send);

        let vc_start = VideoChatStartRequest {
            conversation_id: Some("conv_1".into()),
            callee_ids: vec![42],
            chat_id: None,
            is_video: true,
            internal_params: None,
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            6,
            Opcode::VideoChatStart,
            &vc_start,
        )
        .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<VideoChatStartRequest>().unwrap(),
            vc_start
        );

        let notif_call = NotifCallStart {
            conversation_id: "conv_2".into(),
            caller_id: 77,
            chat_id: Some(500),
            is_video: false,
            join_link: Some("https://max.ru/call/abc".into()),
            internal_params: None,
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            7,
            Opcode::NotifCallStart,
            &notif_call,
        )
        .unwrap();
        assert_eq!(pkt.decode_msgpack::<NotifCallStart>().unwrap(), notif_call);

        let tr_req = TranscribeMediaRequest {
            media_id: 42,
            message_id: 100,
            chat_id: 500,
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            8,
            Opcode::TranscribeMedia,
            &tr_req,
        )
        .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<TranscribeMediaRequest>().unwrap(),
            tr_req
        );

        let tr_notif = NotifTranscription {
            chat_id: 500,
            message_id: 100,
            media_id: 42,
            transcription: Some("Привет, мир!".into()),
            transcription_status: Some(1),
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            0,
            Opcode::NotifTranscription,
            &tr_notif,
        )
        .unwrap();
        let decoded_tr: NotifTranscription = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_tr, tr_notif);
        assert_eq!(decoded_tr.status(), Some(TranscriptionStatus::Success));
    }
}

// ---------------------------------------------------------------------------
// Audio / Video Circle Transcription (202, 293)
// ---------------------------------------------------------------------------

/// Transcription status codes (`qzl.java` in MAX 26.44.0).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TranscriptionStatus {
    Processing,
    Success,
    Failed,
    MediaNotReady,
}

impl TranscriptionStatus {
    pub const fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Processing),
            1 => Some(Self::Success),
            2 => Some(Self::Failed),
            3 => Some(Self::MediaNotReady),
            _ => None,
        }
    }
}

/// Request payload for `TRANSCRIBE_MEDIA (202)` (`sth.java:282`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscribeMediaRequest {
    #[serde(rename = "mediaId")]
    pub media_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "chatId")]
    pub chat_id: i64,
}

/// Response payload for `TRANSCRIBE_MEDIA (202)` (`ryl.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TranscribeMediaResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription: Option<String>,
    #[serde(
        rename = "transcriptionStatus",
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub transcription_status: Option<i32>,
}

impl TranscribeMediaResponse {
    pub fn status(&self) -> Option<TranscriptionStatus> {
        self.transcription_status
            .and_then(TranscriptionStatus::from_i32)
    }
}

/// Server push payload for `NOTIF_TRANSCRIPTION (293)` (`tyd.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifTranscription {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(
        rename = "messageId",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub message_id: i64,
    #[serde(rename = "mediaId", default, deserialize_with = "lenient::i64_lenient")]
    pub media_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription: Option<String>,
    #[serde(
        rename = "transcriptionStatus",
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub transcription_status: Option<i32>,
}

impl NotifTranscription {
    pub fn status(&self) -> Option<TranscriptionStatus> {
        self.transcription_status
            .and_then(TranscriptionStatus::from_i32)
    }
}

// ---------------------------------------------------------------------------
// Common Chats (198)
// ---------------------------------------------------------------------------

/// Default page size used by Android MAX `hr3.java:283` for `CHAT_SEARCH_COMMON_PARTICIPANTS (198)`.
pub const DEFAULT_COMMON_CHATS_COUNT: i32 = 50;

/// Request payload for `CHAT_SEARCH_COMMON_PARTICIPANTS (198)` (`hr3.java:280-290`, case 20).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommonParticipantsRequest {
    #[serde(rename = "userIds")]
    pub user_ids: Vec<i64>,
    pub count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
}

impl CommonParticipantsRequest {
    pub fn new(user_ids: Vec<i64>, count: Option<i32>, marker: Option<i64>) -> Self {
        Self {
            user_ids,
            count: count.unwrap_or(DEFAULT_COMMON_CHATS_COUNT).max(1),
            marker,
        }
    }
}

fn deserialize_non_negative_opt_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = lenient::opt_i64_lenient(deserializer)?;
    Ok(raw.filter(|&v| v >= 0))
}

/// Response payload for `CHAT_SEARCH_COMMON_PARTICIPANTS (198)` (`yf4.java:85-204`).
///
/// Negative `marker` values are normalized to `None` to match Android `yf4.java:170-175`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CommonParticipantsResponse {
    #[serde(
        rename = "commonChats",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub common_chats: Vec<Chat>,
    #[serde(
        rename = "hasMore",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub has_more: bool,
    #[serde(
        default,
        deserialize_with = "deserialize_non_negative_opt_i64",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

#[cfg(test)]
mod common_chats_tests {
    use super::*;

    #[test]
    fn common_participants_request_encodes_expected_wire_keys() {
        let req = CommonParticipantsRequest::new(vec![101, 202], None, None);
        let bytes = rmp_serde::to_vec_named(&req).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        let map = val.as_map().unwrap();
        assert!(map.iter().any(|(k, _)| k.as_str() == Some("userIds")));
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("count") && v.as_i64() == Some(50)));
        assert!(!map.iter().any(|(k, _)| k.as_str() == Some("marker")));

        let paged = CommonParticipantsRequest::new(vec![101], Some(20), Some(999));
        let bytes = rmp_serde::to_vec_named(&paged).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        let map = val.as_map().unwrap();
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("count") && v.as_i64() == Some(20)));
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("marker") && v.as_i64() == Some(999)));
    }

    #[test]
    fn common_participants_response_decodes_pages_and_normalizes_negative_marker() {
        let fixture = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("commonChats".into()),
                rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("id".into()),
                        rmpv::Value::Integer(10.into()),
                    ),
                    (
                        rmpv::Value::String("title".into()),
                        rmpv::Value::String("Team".into()),
                    ),
                ])]),
            ),
            (
                rmpv::Value::String("hasMore".into()),
                rmpv::Value::Boolean(true),
            ),
            (
                rmpv::Value::String("marker".into()),
                rmpv::Value::Integer(555.into()),
            ),
            (
                rmpv::Value::String("unknownField".into()),
                rmpv::Value::String("ignored".into()),
            ),
        ]);
        let decoded: CommonParticipantsResponse = rmpv::ext::from_value(fixture).unwrap();
        assert_eq!(decoded.common_chats.len(), 1);
        assert_eq!(decoded.common_chats[0].id, 10);
        assert_eq!(decoded.common_chats[0].title.as_deref(), Some("Team"));
        assert!(decoded.has_more);
        assert_eq!(decoded.marker, Some(555));

        let neg_marker = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("commonChats".into()),
                rmpv::Value::Array(vec![]),
            ),
            (
                rmpv::Value::String("hasMore".into()),
                rmpv::Value::Boolean(false),
            ),
            (
                rmpv::Value::String("marker".into()),
                rmpv::Value::Integer((-1).into()),
            ),
        ]);
        let decoded_neg: CommonParticipantsResponse = rmpv::ext::from_value(neg_marker).unwrap();
        assert!(decoded_neg.common_chats.is_empty());
        assert!(!decoded_neg.has_more);
        assert_eq!(decoded_neg.marker, None);
    }

    #[test]
    fn common_participants_response_handles_empty_map_and_null_fields() {
        let empty: CommonParticipantsResponse =
            rmpv::ext::from_value(rmpv::Value::Map(vec![])).unwrap();
        assert!(empty.common_chats.is_empty());
        assert!(!empty.has_more);
        assert_eq!(empty.marker, None);

        let nulls: CommonParticipantsResponse = rmpv::ext::from_value(rmpv::Value::Map(vec![
            (rmpv::Value::String("commonChats".into()), rmpv::Value::Nil),
            (rmpv::Value::String("hasMore".into()), rmpv::Value::Nil),
            (rmpv::Value::String("marker".into()), rmpv::Value::Nil),
        ]))
        .unwrap();
        assert!(nulls.common_chats.is_empty());
        assert!(!nulls.has_more);
        assert_eq!(nulls.marker, None);
    }
}

// ---------------------------------------------------------------------------
// Message Statistics (74)
// ---------------------------------------------------------------------------

/// Request payload for `MSG_GET_STAT (74)` (`ys5.java:133-143`, case 18).
///
/// Kept strictly separate from `StoryStats`, reactions, and read marks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MsgGetStatRequest {
    #[serde(rename = "chatId", default, skip_serializing_if = "is_zero_i64")]
    pub chat_id: i64,
    #[serde(rename = "messageIds", default, skip_serializing_if = "Vec::is_empty")]
    pub message_ids: Vec<i64>,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

impl MsgGetStatRequest {
    pub fn new(chat_id: i64, message_ids: Vec<i64>) -> Self {
        Self {
            chat_id,
            message_ids,
        }
    }
}

/// View and forward counters for a single message (`wgc.java:6-35`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MessageStatCounters {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub views: i32,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub forwards: i32,
}

fn deserialize_msg_stats_map<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<i64, Option<MessageStatCounters>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = rmpv::Value::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    let Some(entries) = val.as_map() else {
        return Ok(out);
    };
    for (k, v) in entries {
        let key = k
            .as_i64()
            .or_else(|| k.as_u64().and_then(|u| i64::try_from(u).ok()))
            .or_else(|| k.as_str().and_then(|s| s.parse::<i64>().ok()));
        let Some(msg_id) = key else {
            continue;
        };
        let counters = match v {
            rmpv::Value::Nil => None,
            rmpv::Value::Map(fields) if fields.is_empty() => None,
            rmpv::Value::Map(fields) => {
                let mut views = 0i32;
                let mut forwards = 0i32;
                for (fk, fv) in fields {
                    match fk.as_str() {
                        Some("views") => {
                            if let Some(n) = fv.as_i64().and_then(|x| i32::try_from(x).ok()) {
                                views = n;
                            }
                        }
                        Some("forwards") => {
                            if let Some(n) = fv.as_i64().and_then(|x| i32::try_from(x).ok()) {
                                forwards = n;
                            }
                        }
                        _ => {}
                    }
                }
                Some(MessageStatCounters { views, forwards })
            }
            _ => None,
        };
        out.insert(msg_id, counters);
    }
    Ok(out)
}

/// Response payload for `MSG_GET_STAT (74)` (`v7d.java:19-30`, `wgc.java:15-34`).
///
/// Empty objects `{}` and explicit `null` values decode as `None`, distinct from
/// explicit zero counters `Some(MessageStatCounters { views: 0, forwards: 0 })`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MsgGetStatResponse {
    #[serde(default, deserialize_with = "deserialize_msg_stats_map")]
    pub stats: BTreeMap<i64, Option<MessageStatCounters>>,
}

#[cfg(test)]
mod msg_stat_tests {
    use super::*;

    #[test]
    fn msg_get_stat_request_omits_zero_chat_and_empty_ids() {
        let req = MsgGetStatRequest::new(0, vec![]);
        let bytes = rmp_serde::to_vec_named(&req).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        assert!(val.as_map().unwrap().is_empty());

        let req = MsgGetStatRequest::new(55, vec![101, 102]);
        let bytes = rmp_serde::to_vec_named(&req).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        let map = val.as_map().unwrap();
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("chatId") && v.as_i64() == Some(55)));
        assert!(map.iter().any(|(k, _)| k.as_str() == Some("messageIds")));
    }

    #[test]
    fn msg_get_stat_response_distinguishes_zero_empty_null_partial_and_unknown() {
        let fixture = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("stats".into()),
                rmpv::Value::Map(vec![
                    // Explicit zeros
                    (
                        rmpv::Value::Integer(1.into()),
                        rmpv::Value::Map(vec![
                            (
                                rmpv::Value::String("views".into()),
                                rmpv::Value::Integer(0.into()),
                            ),
                            (
                                rmpv::Value::String("forwards".into()),
                                rmpv::Value::Integer(0.into()),
                            ),
                        ]),
                    ),
                    // Empty map -> None (matches wgc.java:17-19)
                    (rmpv::Value::Integer(2.into()), rmpv::Value::Map(vec![])),
                    // Partial + unknown field
                    (
                        rmpv::Value::Integer(3.into()),
                        rmpv::Value::Map(vec![
                            (
                                rmpv::Value::String("views".into()),
                                rmpv::Value::Integer(42.into()),
                            ),
                            (
                                rmpv::Value::String("extraMetric".into()),
                                rmpv::Value::Integer(999.into()),
                            ),
                        ]),
                    ),
                    // Explicit null
                    (rmpv::Value::Integer(4.into()), rmpv::Value::Nil),
                    // Stringified key (JSON / lenient compatibility)
                    (
                        rmpv::Value::String("5".into()),
                        rmpv::Value::Map(vec![(
                            rmpv::Value::String("forwards".into()),
                            rmpv::Value::Integer(7.into()),
                        )]),
                    ),
                ]),
            ),
            (
                rmpv::Value::String("unknownTop".into()),
                rmpv::Value::Boolean(true),
            ),
        ]);
        let decoded: MsgGetStatResponse = rmpv::ext::from_value(fixture).unwrap();
        assert_eq!(
            decoded.stats.get(&1),
            Some(&Some(MessageStatCounters {
                views: 0,
                forwards: 0
            }))
        );
        assert_eq!(decoded.stats.get(&2), Some(&None));
        assert_eq!(
            decoded.stats.get(&3),
            Some(&Some(MessageStatCounters {
                views: 42,
                forwards: 0
            }))
        );
        assert_eq!(decoded.stats.get(&4), Some(&None));
        assert_eq!(
            decoded.stats.get(&5),
            Some(&Some(MessageStatCounters {
                views: 0,
                forwards: 7
            }))
        );
        assert_eq!(decoded.stats.get(&6), None);

        let missing: MsgGetStatResponse = rmpv::ext::from_value(rmpv::Value::Map(vec![])).unwrap();
        assert!(missing.stats.is_empty());
    }
}

// ---------------------------------------------------------------------------
// Photo URL Refresh (203) — response decoder only (request constructor open)
// ---------------------------------------------------------------------------

/// Response payload for `PHOTO_URL_REFRESH (203)` (`eif.java:4-25`, `cqe.java:272`).
///
/// The outgoing request constructor for opcode `203` is not yet confirmed in
/// `decompiled/26.45.0` / `26.44.1`, so only the response decoder is provided.
/// `Debug` is intentionally redacted to avoid leaking temporary signed URLs.
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PhotoUrlRefreshResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub attaches: Vec<crate::payload::types::MessageAttach>,
}

impl std::fmt::Debug for PhotoUrlRefreshResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhotoUrlRefreshResponse")
            .field("attaches_count", &self.attaches.len())
            .finish()
    }
}

#[cfg(test)]
mod photo_refresh_tests {
    use super::*;

    #[test]
    fn photo_url_refresh_response_decodes_and_redacts_urls_in_debug() {
        let canary = "https://cdn.example.invalid/secret-token-CANARY-999";
        let fixture = rmpv::Value::Map(vec![(
            rmpv::Value::String("attaches".into()),
            rmpv::Value::Array(vec![
                rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("_type".into()),
                        rmpv::Value::String("PHOTO".into()),
                    ),
                    (
                        rmpv::Value::String("baseUrl".into()),
                        rmpv::Value::String(canary.into()),
                    ),
                ]),
                rmpv::Value::String("invalid-entry".into()),
            ]),
        )]);
        let decoded: PhotoUrlRefreshResponse = rmpv::ext::from_value(fixture).unwrap();
        assert_eq!(decoded.attaches.len(), 1);
        let dbg = format!("{decoded:?}");
        assert!(dbg.contains("attaches_count: 1"));
        assert!(!dbg.contains("CANARY-999"));
        assert!(!dbg.contains("secret-token"));
    }
}

// ---------------------------------------------------------------------------
// Organizations (256, 308)
// ---------------------------------------------------------------------------

/// Strongly typed organization identifier (`ORG-02`), distinct from chat/user IDs.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct OrganizationId(pub i64);

/// Nested entity identifier payload used by `ENTITY_ORG_INFO (308)` (`mr7.java:9-13`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityOrgChatIdRef {
    #[serde(rename = "type")]
    pub entity_type: i32,
    #[serde(rename = "primaryId")]
    pub primary_id: i64,
}

/// Wrapper for `entityId: { chatId: { type: 2, primaryId } }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityOrgIdWrapper {
    #[serde(rename = "chatId")]
    pub chat_id: EntityOrgChatIdRef,
}

/// Request payload for `ORG_INFO (256)` (`kte.java:7-13`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OrgInfoRequest {
    #[serde(
        rename = "organizationIds",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub organization_ids: Vec<OrganizationId>,
}

/// Request payload for `ENTITY_ORG_INFO (308)` (`mr7.java:9-13`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityOrgInfoRequest {
    #[serde(rename = "entityId")]
    pub entity_id: EntityOrgIdWrapper,
}

impl EntityOrgInfoRequest {
    /// Construct a lookup request for a chat entity (`type = 2` in `mr7.java:12`).
    pub fn for_chat(chat_id: i64) -> Self {
        Self {
            entity_id: EntityOrgIdWrapper {
                chat_id: EntityOrgChatIdRef {
                    entity_type: 2,
                    primary_id: chat_id,
                },
            },
        }
    }
}

/// Organization card metadata preserving unknown forward-compatible fields (`ORG-02`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OrganizationInfo {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

/// Response payload for `ORG_INFO (256)` (`y9d.java:356-390`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OrgInfoResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub organizations: Vec<OrganizationInfo>,
}

/// Response payload for `ENTITY_ORG_INFO (308)`.
///
/// Distinctly represents an absent organization link (`organization: None`) versus
/// an RPC access error (`Err(...)`). Preserves unknown fields in `extra`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EntityOrgInfoResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<OrganizationInfo>,
    #[serde(
        rename = "organizationId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub organization_id: Option<i64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

#[cfg(test)]
mod org_tests {
    use super::*;

    #[test]
    fn org_requests_encode_expected_wire_shapes() {
        let req256 = OrgInfoRequest {
            organization_ids: vec![OrganizationId(10), OrganizationId(20)],
        };
        let bytes = rmp_serde::to_vec_named(&req256).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        assert!(val
            .as_map()
            .unwrap()
            .iter()
            .any(|(k, _)| k.as_str() == Some("organizationIds")));

        let req308 = EntityOrgInfoRequest::for_chat(777);
        let bytes = rmp_serde::to_vec_named(&req308).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        let entity = val
            .as_map()
            .unwrap()
            .iter()
            .find(|(k, _)| k.as_str() == Some("entityId"))
            .unwrap()
            .1
            .as_map()
            .unwrap();
        let chat = entity
            .iter()
            .find(|(k, _)| k.as_str() == Some("chatId"))
            .unwrap()
            .1
            .as_map()
            .unwrap();
        assert!(chat
            .iter()
            .any(|(k, v)| k.as_str() == Some("type") && v.as_i64() == Some(2)));
        assert!(chat
            .iter()
            .any(|(k, v)| k.as_str() == Some("primaryId") && v.as_i64() == Some(777)));
    }

    #[test]
    fn org_responses_preserve_unknown_fields_and_absent_link() {
        let raw = rmpv::Value::Map(vec![(
            rmpv::Value::String("organizations".into()),
            rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                (
                    rmpv::Value::String("id".into()),
                    rmpv::Value::Integer(5.into()),
                ),
                (
                    rmpv::Value::String("name".into()),
                    rmpv::Value::String("Acme".into()),
                ),
                (
                    rmpv::Value::String("futureFlag".into()),
                    rmpv::Value::Boolean(true),
                ),
            ])]),
        )]);
        let decoded: OrgInfoResponse = rmpv::ext::from_value(raw).unwrap();
        assert_eq!(decoded.organizations.len(), 1);
        assert_eq!(decoded.organizations[0].id, 5);
        assert_eq!(decoded.organizations[0].name.as_deref(), Some("Acme"));
        assert!(decoded.organizations[0].extra.contains_key("futureFlag"));

        let empty308: EntityOrgInfoResponse =
            rmpv::ext::from_value(rmpv::Value::Map(vec![])).unwrap();
        assert!(empty308.organization.is_none());
        assert_eq!(empty308.organization_id, None);
    }
}

// ---------------------------------------------------------------------------
// Livestream Info (62)
// ---------------------------------------------------------------------------

/// Batch size cap used by Android MAX `py3.java:19` for `CHAT_LIVESTREAM_INFO (62)`.
pub const LIVESTREAM_INFO_BATCH_SIZE: usize = 40;

/// Request payload for `CHAT_LIVESTREAM_INFO (62)` (`py3.java:33-43`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatLivestreamInfoRequest {
    #[serde(rename = "chatIds")]
    pub chat_ids: Vec<i64>,
}

/// Livestream metadata item returned in `liveStreams` (`n2b.java:4-18`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LiveStreamInfo {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(
        rename = "updateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub update_time: i64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

/// Response payload for `CHAT_LIVESTREAM_INFO (62)` (`fk6.java:1016,1042`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatLivestreamInfoResponse {
    #[serde(
        rename = "liveStreams",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub live_streams: Vec<LiveStreamInfo>,
}

impl ChatLivestreamInfoResponse {
    /// Merge incoming livestream entries into `target` keeping only monotonically
    /// newer or equal `update_time` values (`LIVE-04`).
    pub fn merge_monotonic(&self, target: &mut BTreeMap<i64, LiveStreamInfo>) {
        for item in &self.live_streams {
            match target.get(&item.chat_id) {
                Some(existing) if item.update_time < existing.update_time => {}
                _ => {
                    target.insert(item.chat_id, item.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod livestream_tests {
    use super::*;

    #[test]
    fn livestream_info_decodes_and_merges_monotonically() {
        let raw = rmpv::Value::Map(vec![(
            rmpv::Value::String("liveStreams".into()),
            rmpv::Value::Array(vec![
                rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("chatId".into()),
                        rmpv::Value::Integer(10.into()),
                    ),
                    (
                        rmpv::Value::String("updateTime".into()),
                        rmpv::Value::Integer(200.into()),
                    ),
                    (
                        rmpv::Value::String("futureState".into()),
                        rmpv::Value::String("ACTIVE".into()),
                    ),
                ]),
                rmpv::Value::Nil,
            ]),
        )]);
        let newer: ChatLivestreamInfoResponse = rmpv::ext::from_value(raw).unwrap();
        assert_eq!(newer.live_streams.len(), 1);
        assert!(newer.live_streams[0].extra.contains_key("futureState"));

        let mut map = BTreeMap::new();
        newer.merge_monotonic(&mut map);
        assert_eq!(map.get(&10).unwrap().update_time, 200);

        // Stale updateTime (150 < 200) must NOT roll back state.
        let stale = ChatLivestreamInfoResponse {
            live_streams: vec![LiveStreamInfo {
                chat_id: 10,
                update_time: 150,
                ..Default::default()
            }],
        };
        stale.merge_monotonic(&mut map);
        assert_eq!(map.get(&10).unwrap().update_time, 200);
    }
}

// ---------------------------------------------------------------------------
// Banners (302, 292)
// ---------------------------------------------------------------------------

/// Request payload for `BANNERS_GET (302)` (`q9b.java:29`, `s01.java:8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BannersGetRequest {
    #[serde(
        rename = "bannersSync",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub banners_sync: Option<i64>,
}

/// Tolerant banner item preserving unknown future fields (`BAN-02`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BannerItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub banner_type: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

/// Response payload for `BANNERS_GET (302)` (`crd.java:6-15`).
///
/// The SDK never opens banner links or acknowledges impressions automatically (`BAN-03`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BannersGetResponse {
    #[serde(
        rename = "showTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub show_time: i64,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub banners: Vec<BannerItem>,
    #[serde(
        rename = "updateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub update_time: i64,
}

impl BannersGetResponse {
    /// Returns true if `now_ms` has reached or passed `show_time` (`BAN-03`).
    pub fn is_due(&self, now_ms: i64) -> bool {
        self.show_time <= now_ms
    }
}

/// Server push payload for `NOTIF_BANNERS (292)` (`xmh.java:415`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifBanners {
    #[serde(
        rename = "showTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub show_time: i64,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub banners: Vec<BannerItem>,
    #[serde(
        rename = "updateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub update_time: i64,
}

#[cfg(test)]
mod banner_tests {
    use super::*;

    #[test]
    fn banners_decode_unknown_types_and_check_show_time() {
        let raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("showTime".into()),
                rmpv::Value::Integer(5_000.into()),
            ),
            (
                rmpv::Value::String("updateTime".into()),
                rmpv::Value::Integer(4_000.into()),
            ),
            (
                rmpv::Value::String("banners".into()),
                rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("id".into()),
                        rmpv::Value::String("b1".into()),
                    ),
                    (
                        rmpv::Value::String("type".into()),
                        rmpv::Value::String("FUTURE_KIND".into()),
                    ),
                    (
                        rmpv::Value::String("payload".into()),
                        rmpv::Value::Boolean(true),
                    ),
                ])]),
            ),
        ]);
        let decoded: BannersGetResponse = rmpv::ext::from_value(raw).unwrap();
        assert_eq!(decoded.banners.len(), 1);
        assert_eq!(
            decoded.banners[0].banner_type.as_deref(),
            Some("FUTURE_KIND")
        );
        assert!(decoded.banners[0].extra.contains_key("payload"));
        assert!(!decoded.is_due(4_999));
        assert!(decoded.is_due(5_000));
    }
}

// ---------------------------------------------------------------------------
// Account Config (22, 134)
// ---------------------------------------------------------------------------

/// Partial account settings payload used by `CONFIG (22)` (`hr3.java:31-167`, case 26).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AccountSettingsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<BTreeMap<String, rmpv::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chats: Option<BTreeMap<String, rmpv::Value>>,
}

impl std::fmt::Debug for AccountSettingsPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountSettingsPatch")
            .field("has_hash", &self.hash.is_some())
            .field("user_keys", &self.user.as_ref().map(BTreeMap::len))
            .field("chats_keys", &self.chats.as_ref().map(BTreeMap::len))
            .finish()
    }
}

impl AccountSettingsPatch {
    /// Merge `self` into `target` preserving fields omitted from `self`, while applying
    /// explicit `false` / numeric / string values (`CFG-02`).
    pub fn merge_into(&self, target: &mut BTreeMap<String, rmpv::Value>) {
        if let Some(user) = &self.user {
            for (k, v) in user {
                target.insert(k.clone(), v.clone());
            }
        }
    }
}

/// Request payload for `CONFIG (22)` (`hr3.java:16-171`, case 26).
///
/// `Debug` is redacted so `push_token`, `push_tokens`, and private settings never leak (`CFG-04`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ConfigUpdateRequest {
    #[serde(rename = "pushToken", default, skip_serializing_if = "Option::is_none")]
    pub push_token: Option<String>,
    #[serde(
        rename = "revisionTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub revision_time: Option<i64>,
    #[serde(
        rename = "pushTokens",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub push_tokens: Option<Vec<String>>,
    #[serde(
        rename = "pushOptions",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub push_options: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<AccountSettingsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<bool>,
}

impl std::fmt::Debug for ConfigUpdateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigUpdateRequest")
            .field("has_push_token", &self.push_token.is_some())
            .field("revision_time", &self.revision_time)
            .field(
                "push_tokens_count",
                &self.push_tokens.as_ref().map(Vec::len),
            )
            .field("has_push_options", &self.push_options.is_some())
            .field("settings", &self.settings)
            .field("reset", &self.reset)
            .finish()
    }
}

/// Server push payload for `NOTIF_CONFIG (134)` (`xmh.java:277`, `bsd.java:4-19`).
///
/// `Debug` is redacted to avoid leaking private account settings (`CFG-04`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<AccountSettingsPatch>,
}

impl std::fmt::Debug for NotifConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifConfig")
            .field("config", &self.config)
            .finish()
    }
}

#[cfg(test)]
mod config_tests {
    use super::*;

    #[test]
    fn config_partial_merge_preserves_omitted_and_redacts_canaries() {
        let canary = "PUSH_TOKEN_CANARY_XYZ_777";
        let mut req_user = BTreeMap::new();
        req_user.insert("SAFE_MODE".into(), rmpv::Value::Boolean(false));
        let req = ConfigUpdateRequest {
            push_token: Some(canary.into()),
            settings: Some(AccountSettingsPatch {
                hash: Some("HASH_CANARY_888".into()),
                user: Some(req_user),
                chats: None,
            }),
            ..Default::default()
        };
        let dbg = format!("{req:?}");
        assert!(!dbg.contains("CANARY_XYZ_777"));
        assert!(!dbg.contains("HASH_CANARY_888"));
        assert!(dbg.contains("has_push_token: true"));

        let mut local = BTreeMap::new();
        local.insert("VIBR".into(), rmpv::Value::Boolean(true));
        local.insert("SAFE_MODE".into(), rmpv::Value::Boolean(true));
        req.settings.as_ref().unwrap().merge_into(&mut local);
        // Omitted field preserved, explicit false applied.
        assert_eq!(local.get("VIBR"), Some(&rmpv::Value::Boolean(true)));
        assert_eq!(local.get("SAFE_MODE"), Some(&rmpv::Value::Boolean(false)));
    }
}

// ---------------------------------------------------------------------------
// Geolocation Read & Events (147, 148)
// ---------------------------------------------------------------------------

/// Geolocation coordinates/telemetry item (`s6b.java:13-53`).
///
/// `Debug` is redacted so coordinates never leak into logs or diagnostics (`GEO-07`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LocationPoint {
    #[serde(default)]
    pub lat: f64,
    #[serde(default)]
    pub lng: f64,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub time: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epu: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdn: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spd: Option<f32>,
}

impl std::fmt::Debug for LocationPoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocationPoint")
            .field("coords", &"[REDACTED]")
            .field("time", &self.time)
            .field("is_valid", &self.is_valid())
            .finish()
    }
}

impl LocationPoint {
    /// Returns true if latitude/longitude are finite and within WGS84 bounds,
    /// and optional accuracy/speed values are finite and non-negative (`GEO-02`).
    pub fn is_valid(&self) -> bool {
        self.lat.is_finite()
            && (-90.0..=90.0).contains(&self.lat)
            && self.lng.is_finite()
            && (-180.0..=180.0).contains(&self.lng)
            && self.alt.is_none_or(f64::is_finite)
            && self.epu.is_none_or(|v| v.is_finite() && v >= 0.0)
            && self.hdn.is_none_or(f32::is_finite)
            && self.spd.is_none_or(|v| v.is_finite() && v >= 0.0)
    }
}

/// Server push payload for `NOTIF_LOCATION (147)` (`nsd.java:4-30`, `xmh.java:380`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifLocation {
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(rename = "deviceId", default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationPoint>,
}

impl std::fmt::Debug for NotifLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifLocation")
            .field("user_id", &self.user_id)
            .field("has_device_id", &self.device_id.is_some())
            .field("location", &self.location)
            .finish()
    }
}

/// Server push payload for `NOTIF_LOCATION_REQUEST (148)` (`xmh.java:373`).
///
/// Kept separate from `NotifLocation` with no assumed coordinate fields (`GEO-03`).
/// Receiving this event NEVER triggers automatic GPS collection or coordinate replies.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifLocationRequest {
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

#[cfg(test)]
mod geo_read_tests {
    use super::*;

    #[test]
    fn location_validation_and_debug_redaction() {
        let valid = LocationPoint {
            lat: 55.7558,
            lng: 37.6173,
            time: 1_700_000_000_000,
            alt: Some(156.0),
            epu: Some(5.0),
            hdn: Some(90.0),
            spd: Some(1.5),
        };
        assert!(valid.is_valid());
        let dbg = format!("{valid:?}");
        assert!(!dbg.contains("55.7558"));
        assert!(!dbg.contains("37.6173"));
        assert!(!dbg.contains("156.0"));
        assert!(dbg.contains("[REDACTED]"));

        // Zero coordinates are valid (Null Island).
        assert!(LocationPoint::default().is_valid());

        // Out-of-bounds, NaN, and negative accuracy/speed rejected.
        assert!(!LocationPoint {
            lat: 91.0,
            ..Default::default()
        }
        .is_valid());
        assert!(!LocationPoint {
            lng: -181.0,
            ..Default::default()
        }
        .is_valid());
        assert!(!LocationPoint {
            lat: f64::NAN,
            ..Default::default()
        }
        .is_valid());
        assert!(!LocationPoint {
            epu: Some(-1.0),
            ..Default::default()
        }
        .is_valid());
        assert!(!LocationPoint {
            spd: Some(-0.5),
            ..Default::default()
        }
        .is_valid());
    }

    #[test]
    fn notif_location_and_request_decode_separately() {
        let loc_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("userId".into()),
                rmpv::Value::Integer(42.into()),
            ),
            (
                rmpv::Value::String("deviceId".into()),
                rmpv::Value::String("dev-1".into()),
            ),
            (
                rmpv::Value::String("location".into()),
                rmpv::Value::Map(vec![
                    (rmpv::Value::String("lat".into()), rmpv::Value::F64(55.7558)),
                    (rmpv::Value::String("lng".into()), rmpv::Value::F64(37.6173)),
                    (
                        rmpv::Value::String("time".into()),
                        rmpv::Value::Integer(1_234.into()),
                    ),
                ]),
            ),
        ]);
        let loc: NotifLocation = rmpv::ext::from_value(loc_raw).unwrap();
        assert_eq!(loc.user_id, 42);
        assert!(loc.location.as_ref().unwrap().is_valid());
        assert!(!format!("{loc:?}").contains("55.7558"));

        let req_raw = rmpv::Value::Map(vec![(
            rmpv::Value::String("unknownField".into()),
            rmpv::Value::Boolean(true),
        )]);
        let req: NotifLocationRequest = rmpv::ext::from_value(req_raw).unwrap();
        assert!(req.extra.contains_key("unknownField"));
    }
}

// ---------------------------------------------------------------------------
// Geolocation Stop (124) — LOCATION_SEND (125) constructor remains open
// ---------------------------------------------------------------------------

/// Request payload for `LOCATION_STOP (124)` (`b7b.java:166-171`).
///
/// The outgoing request constructor for `LOCATION_SEND (125)` remains unconfirmed in
/// `decompiled/26.45.0` / `26.44.1`, so no speculative send struct is added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationStopRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
}

#[cfg(test)]
mod geo_stop_tests {
    use super::*;

    #[test]
    fn location_stop_request_encodes_expected_wire_keys() {
        let req = LocationStopRequest {
            chat_id: 55,
            message_id: 999,
        };
        let bytes = rmp_serde::to_vec_named(&req).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        let map = val.as_map().unwrap();
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("chatId") && v.as_i64() == Some(55)));
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("messageId") && v.as_i64() == Some(999)));
    }
}

// ---------------------------------------------------------------------------
// 0.31.0 · Mini-Apps & WebApp Callbacks (160, 106, 105)
// ---------------------------------------------------------------------------

/// Validates that a launch or callback URL uses the `https://` scheme,
/// has a non-empty host, and contains no ASCII whitespace or control chars.
/// Returns `false` for missing, empty, or non-HTTPS URLs (`javascript:`, `http://`, `file://`, etc.).
pub fn is_valid_https_webapp_url(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty() && !authority.starts_with('@') && !authority.contains('\\')
}

/// Request payload for `WEB_APP_INIT_DATA (160)`.
///
/// Request fields match `references/rumax/src/api/bots.rs:79-97`;
/// `Debug` redacts `start_param` so launch parameters never leak into logs (`APP-04`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WebAppInitDataRequest {
    #[serde(rename = "botId")]
    pub bot_id: i64,
    #[serde(
        rename = "startParam",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub start_param: Option<String>,
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
}

impl std::fmt::Debug for WebAppInitDataRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebAppInitDataRequest")
            .field("bot_id", &self.bot_id)
            .field(
                "start_param",
                &self.start_param.as_ref().map(|_| "[REDACTED]"),
            )
            .field("chat_id", &self.chat_id)
            .finish()
    }
}

/// Response payload for `WEB_APP_INIT_DATA (160)` (`fk6.java:1079-1216`, `fjn.java:4-35`).
///
/// Tolerates unknown fields. `Debug` redacts both `url` and `query_id` (`APP-04`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WebAppInitDataResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_id: Option<String>,
}

impl std::fmt::Debug for WebAppInitDataResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebAppInitDataResponse")
            .field("url", &self.url.as_ref().map(|_| "[REDACTED]"))
            .field("query_id", &self.query_id.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl WebAppInitDataResponse {
    /// Returns the launch URL if present and valid (`https://` with non-empty host).
    pub fn validated_url(&self) -> Option<&str> {
        self.url.as_deref().filter(|u| is_valid_https_webapp_url(u))
    }
}

/// Request payload for `PHONE_WEBAPP_SHARE (106)` (`references/rumax/src/api/bots.rs:99-104`).
///
/// Calling `106` must only happen after explicit user consent (`APP-05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneWebappShareRequest {
    #[serde(rename = "botId")]
    pub bot_id: i64,
}

/// Response payload for `PHONE_WEBAPP_SHARE (106)` (`m4d.java:889-1042`, `otn.java:4-37`).
///
/// `Debug` redacts `phone` and `hash` (`APP-04` / `APP-05`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PhoneWebappShareResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(
        rename = "authDate",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub auth_date: i64,
}

impl std::fmt::Debug for PhoneWebappShareResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhoneWebappShareResponse")
            .field("phone", &self.phone.as_ref().map(|_| "[REDACTED]"))
            .field("hash", &self.hash.as_ref().map(|_| "[REDACTED]"))
            .field("auth_date", &self.auth_date)
            .finish()
    }
}

/// Request payload for `EXTERNAL_CALLBACK (105)` (`references/rumax/src/api/bots.rs:106-111`).
///
/// Distinct from inline button callbacks (`MSG_SEND_CALLBACK (118)`) and phone sharing (`106`).
/// `Debug` redacts `url` so tokens embedded in query strings never leak into logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalCallbackRequest {
    pub url: String,
}

impl std::fmt::Debug for ExternalCallbackRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalCallbackRequest")
            .field("url", &"[REDACTED]")
            .finish()
    }
}

#[cfg(test)]
mod webapp_tests {
    use super::*;

    #[test]
    fn webapp_url_validation_accepts_only_clean_https() {
        assert!(is_valid_https_webapp_url(
            "https://mini.example.org/app?start=1#frag"
        ));
        assert!(!is_valid_https_webapp_url(""));
        assert!(!is_valid_https_webapp_url("https://"));
        assert!(!is_valid_https_webapp_url("http://mini.example.org/app"));
        assert!(!is_valid_https_webapp_url("javascript:alert(1)"));
        assert!(!is_valid_https_webapp_url("file:///etc/passwd"));
        assert!(!is_valid_https_webapp_url("data:text/html,hi"));
        assert!(!is_valid_https_webapp_url("https://mini.example.org/a b"));
        assert!(!is_valid_https_webapp_url("https://mini.example.org/a\nb"));
    }

    #[test]
    fn webapp_payloads_tolerate_unknown_fields_and_redact_debug() {
        let init_req = WebAppInitDataRequest {
            bot_id: 123,
            start_param: Some("canary_start_91a".into()),
            chat_id: Some(456),
        };
        let req_dbg = format!("{init_req:?}");
        assert!(!req_dbg.contains("canary_start_91a"));
        assert!(req_dbg.contains("[REDACTED]"));

        let bytes = rmp_serde::to_vec_named(&init_req).unwrap();
        let val = rmpv::decode::read_value(&mut bytes.as_slice()).unwrap();
        let map = val.as_map().unwrap();
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("botId") && v.as_i64() == Some(123)));
        assert!(map.iter().any(
            |(k, v)| k.as_str() == Some("startParam") && v.as_str() == Some("canary_start_91a")
        ));
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("chatId") && v.as_i64() == Some(456)));

        let init_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("url".into()),
                rmpv::Value::String("https://mini.example.org/launch?tok=canary_url_77".into()),
            ),
            (
                rmpv::Value::String("query_id".into()),
                rmpv::Value::String("canary_qid_88".into()),
            ),
            (
                rmpv::Value::String("extraServerField".into()),
                rmpv::Value::Boolean(true),
            ),
        ]);
        let init_resp: WebAppInitDataResponse = rmpv::ext::from_value(init_raw).unwrap();
        assert!(init_resp.validated_url().is_some());
        let resp_dbg = format!("{init_resp:?}");
        assert!(!resp_dbg.contains("canary_url_77"));
        assert!(!resp_dbg.contains("canary_qid_88"));
        assert!(resp_dbg.contains("[REDACTED]"));

        let phone_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("phone".into()),
                rmpv::Value::String("+79990001234".into()),
            ),
            (
                rmpv::Value::String("hash".into()),
                rmpv::Value::String("canary_hash_55".into()),
            ),
            (
                rmpv::Value::String("authDate".into()),
                rmpv::Value::Integer(1_700_000_000.into()),
            ),
            (
                rmpv::Value::String("unknown".into()),
                rmpv::Value::Integer(1.into()),
            ),
        ]);
        let phone_resp: PhoneWebappShareResponse = rmpv::ext::from_value(phone_raw).unwrap();
        assert_eq!(phone_resp.auth_date, 1_700_000_000);
        let phone_dbg = format!("{phone_resp:?}");
        assert!(!phone_dbg.contains("+79990001234"));
        assert!(!phone_dbg.contains("canary_hash_55"));

        let ext_req = ExternalCallbackRequest {
            url: "https://cb.example.org/hook?secret=canary_ext_42".into(),
        };
        assert!(!format!("{ext_req:?}").contains("canary_ext_42"));
    }
}

// ---------------------------------------------------------------------------
// 0.36.0 · Groups, Channels, Admin Permissions, Join Requests & Complaints
// ---------------------------------------------------------------------------

/// Typed chat/channel administrator permissions (`CHATX-02`).
///
/// Separate wire forms are preserved for `CHAT_UPDATE (55)` (`as_wire_name`) and
/// `CHAT_MEMBERS_UPDATE (77)` (`bitmask`), with zero automatic retry across opcodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChatAdminPermission {
    DeleteMessage,
    AddRemoveMembers,
    AddAdmins,
    ChangeChatInfo,
    PinMessage,
    Write,
    EditLink,
    CanCall,
    PostEditDeleteMessage,
    ViewStats,
}

impl ChatAdminPermission {
    /// Wire string name used in `CHAT_UPDATE (55)` `adminParticipants.<uid>.permissions`.
    pub const fn as_wire_name(self) -> &'static str {
        match self {
            Self::DeleteMessage => "DELETE_MESSAGE",
            Self::AddRemoveMembers => "ADD_REMOVE_MEMBERS",
            Self::AddAdmins => "ADD_ADMINS",
            Self::ChangeChatInfo => "CHANGE_CHAT_INFO",
            Self::PinMessage => "PIN_MESSAGE",
            Self::Write => "WRITE",
            Self::EditLink => "EDIT_LINK",
            Self::CanCall => "CAN_CALL",
            Self::PostEditDeleteMessage => "POST_EDIT_DELETE_MESSAGE",
            Self::ViewStats => "VIEW_STATS",
        }
    }

    /// Bit flag used in `CHAT_MEMBERS_UPDATE (77)` `permissions`.
    pub const fn bit(self) -> i64 {
        match self {
            Self::DeleteMessage => 1 << 0,
            Self::AddRemoveMembers => 1 << 1,
            Self::AddAdmins => 1 << 2,
            Self::ChangeChatInfo => 1 << 3,
            Self::PinMessage => 1 << 4,
            Self::Write => 1 << 5,
            Self::EditLink => 1 << 6,
            Self::CanCall => 1 << 7,
            Self::PostEditDeleteMessage => 1 << 8,
            Self::ViewStats => 1 << 9,
        }
    }

    pub fn bitmask(perms: &[Self]) -> i64 {
        perms.iter().fold(0i64, |acc, p| acc | p.bit())
    }
}

/// Request payload for creating a group (`CHAT`) or channel (`CHANNEL`) via `MSG_SEND (64)`
/// (`CHATX-01`, `references/rumax/src/api/{chats,channels}.rs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateChatControlAttach {
    #[serde(rename = "_type")]
    pub attach_type: String,
    pub event: String,
    #[serde(rename = "chatType")]
    pub chat_type: String,
    pub title: String,
    #[serde(rename = "userIds", default, skip_serializing_if = "Vec::is_empty")]
    pub user_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateChatInnerMessage {
    pub cid: i64,
    pub attaches: Vec<CreateChatControlAttach>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateChatRequest {
    pub message: CreateChatInnerMessage,
    pub notify: bool,
}

impl CreateChatRequest {
    pub fn group(cid: i64, title: impl Into<String>, user_ids: Vec<i64>, notify: bool) -> Self {
        Self::new(cid, "CHAT", title, user_ids, notify)
    }

    pub fn channel(cid: i64, title: impl Into<String>, user_ids: Vec<i64>, notify: bool) -> Self {
        Self::new(cid, "CHANNEL", title, user_ids, notify)
    }

    fn new(
        cid: i64,
        chat_type: &str,
        title: impl Into<String>,
        user_ids: Vec<i64>,
        notify: bool,
    ) -> Self {
        Self {
            message: CreateChatInnerMessage {
                cid,
                attaches: vec![CreateChatControlAttach {
                    attach_type: "CONTROL".to_owned(),
                    event: "new".to_owned(),
                    chat_type: chat_type.to_owned(),
                    title: title.into(),
                    user_ids,
                }],
            },
            notify,
        }
    }
}

/// Request payload for `CHAT_MEMBERS_UPDATE (77)` admin assignment/revocation (`CHATX-02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAdminMembersUpdateRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub operation: String,
    pub members: Vec<crate::payload::MemberTarget>,
    #[serde(rename = "type")]
    pub member_type: String,
    #[serde(
        rename = "showHistory",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub show_history: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<i64>,
}

/// Request payload for `CHAT_MEMBERS_UPDATE (77)` join request approval/rejection (`CHATX-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequestsUpdateRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "userIds")]
    pub user_ids: Vec<i64>,
    pub operation: String,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub member_type: Option<String>,
    #[serde(
        rename = "showHistory",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub show_history: Option<bool>,
}

/// Separate `CONFIG (22)` categories ensuring partial responses never cross-contaminate
/// `privacy` and `push` maps (`CHATX-04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigCategory {
    Privacy,
    Push,
}

impl ConfigCategory {
    pub const fn wire_key(self) -> &'static str {
        match self {
            Self::Privacy => "privacy",
            Self::Push => "push",
        }
    }
}

/// Merge a partial `CONFIG` map strictly into the matching `ConfigCategory`, rejecting
/// mismatched category updates (`error.push.wrong.category`) while preserving unknown keys.
pub fn merge_config_category(
    expected: ConfigCategory,
    actual: ConfigCategory,
    target: &mut BTreeMap<String, rmpv::Value>,
    patch: &BTreeMap<String, rmpv::Value>,
) -> Result<(), &'static str> {
    if expected != actual {
        return Err("error.push.wrong.category");
    }
    for (k, v) in patch {
        target.insert(k.clone(), v.clone());
    }
    Ok(())
}

/// Request payload for `COMPLAIN_REASONS_GET (162)` (`CHATX-05`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ComplaintReasonsRequest {
    #[serde(rename = "complainSync")]
    pub complain_sync: i64,
}

/// Response payload for `COMPLAIN_REASONS_GET (162)` (`CHATX-05`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ComplaintReasonsResponse {
    #[serde(default)]
    pub reasons: Vec<rmpv::Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

/// Request payload for `COMPLAIN (161)` verified against `decompiled/26.45.0/.../hr3.java:293-310`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComplaintRequest {
    #[serde(rename = "typeId")]
    pub type_id: i64,
    #[serde(rename = "reasonId")]
    pub reason_id: i64,
    pub ids: Vec<i64>,
    #[serde(rename = "parentId", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<i64>,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

/// Request payload for `CHAT_COMPLAIN (117)` (`CHATX-05`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatComplainRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complaint: Option<String>,
}

/// Comment-thread history request (`CHAT_HISTORY 49` scoped to `postId`, `CHATX-07`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentThreadHistoryRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "postId")]
    pub post_id: i64,
    pub from: i64,
    pub forward: i32,
    pub backward: i32,
    #[serde(rename = "getChat")]
    pub get_chat: bool,
    #[serde(rename = "getMessages")]
    pub get_messages: bool,
    #[serde(rename = "itemType")]
    pub item_type: String,
}

#[cfg(test)]
mod rel_360_proto_tests {
    use super::*;

    #[test]
    fn config_category_merge_isolates_privacy_and_push() {
        let mut privacy = BTreeMap::new();
        privacy.insert("SEARCH_BY_PHONE".into(), rmpv::Value::from("ALL"));
        privacy.insert("unknownFutureKey".into(), rmpv::Value::Boolean(true));

        let mut push_patch = BTreeMap::new();
        push_patch.insert("SOUND".into(), rmpv::Value::Boolean(false));

        assert_eq!(
            merge_config_category(
                ConfigCategory::Privacy,
                ConfigCategory::Push,
                &mut privacy,
                &push_patch
            ),
            Err("error.push.wrong.category")
        );
        // Untouched on error.
        assert!(!privacy.contains_key("SOUND"));
        assert_eq!(
            privacy.get("unknownFutureKey"),
            Some(&rmpv::Value::Boolean(true))
        );

        let mut privacy_patch = BTreeMap::new();
        privacy_patch.insert("SEARCH_BY_PHONE".into(), rmpv::Value::from("CONTACTS"));
        assert!(merge_config_category(
            ConfigCategory::Privacy,
            ConfigCategory::Privacy,
            &mut privacy,
            &privacy_patch
        )
        .is_ok());
        assert_eq!(
            privacy.get("SEARCH_BY_PHONE"),
            Some(&rmpv::Value::from("CONTACTS"))
        );
        assert_eq!(
            privacy.get("unknownFutureKey"),
            Some(&rmpv::Value::Boolean(true))
        );
    }

    #[test]
    fn admin_permissions_and_create_chat_serialize_cleanly() {
        let mask = ChatAdminPermission::bitmask(&[
            ChatAdminPermission::DeleteMessage,
            ChatAdminPermission::PinMessage,
        ]);
        assert_eq!(mask, (1 << 0) | (1 << 4));
        assert_eq!(
            ChatAdminPermission::PinMessage.as_wire_name(),
            "PIN_MESSAGE"
        );

        let req = CreateChatRequest::channel(123, "News", vec![10, 20], true);
        let bytes = rmp_serde::to_vec_named(&req).unwrap();
        let decoded: CreateChatRequest = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(decoded.message.attaches[0].chat_type, "CHANNEL");
        assert_eq!(decoded.message.attaches[0].event, "new");
    }
}

// ---------------------------------------------------------------------------
// 0.38.0 · Contacts photos, VersionCatalog model & Opcode capability status
// ---------------------------------------------------------------------------

/// Request payload for `CONTACT_PHOTOS (39)` (`OP-01`, `references/rumax/src/api/contacts.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactPhotosRequest {
    #[serde(rename = "contactId")]
    pub contact_id: i64,
    pub from: i64,
    pub count: i64,
}

/// Response payload for `CONTACT_PHOTOS (39)` (`OP-01`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactPhotosResponse {
    #[serde(default)]
    pub photos: Vec<rmpv::Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

/// Request payload for `REMOVE_CONTACT_PHOTO (43)` (`OP-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveContactPhotoRequest {
    #[serde(rename = "photoId")]
    pub photo_id: i64,
}

/// Explicit implementation status for native/WS opcodes (`OP-04`, `OP-05`, `OP-06`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpcodeSupportStatus {
    Implemented,
    DecoderOnly,
    WsOnly,
    Reserved,
    Unconfirmed,
    OutOfScope,
}

/// Entry inside a local user-supplied APK version catalog (`OP-03`).
/// Never fetched automatically over the network by the SDK.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionCatalogEntry {
    pub app_version: String,
    pub build_number: i32,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub os_version: String,
}

/// Local extensible catalog of MAX APK version metadata (`OP-03`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VersionCatalog {
    #[serde(default)]
    pub entries: Vec<VersionCatalogEntry>,
}

impl VersionCatalog {
    pub fn find(&self, app_version: &str) -> Option<&VersionCatalogEntry> {
        self.entries.iter().find(|e| e.app_version == app_version)
    }

    pub fn latest(&self) -> Option<&VersionCatalogEntry> {
        self.entries.iter().max_by_key(|e| e.build_number)
    }

    /// Apply a catalog entry onto a [`crate::payload::UserAgent`] without mutating device identity.
    pub fn apply_to_user_agent(
        entry: &VersionCatalogEntry,
        base: crate::payload::UserAgent,
    ) -> crate::payload::UserAgent {
        let mut ua = base.with_app_version(entry.app_version.clone(), entry.build_number);
        if !entry.arch.trim().is_empty() {
            ua = ua.with_arch(entry.arch.clone());
        }
        if !entry.os_version.trim().is_empty() {
            ua = ua.with_os_version(entry.os_version.clone());
        }
        ua
    }
}

/// Explicit capability matrix status for OP-01/02/04 opcodes where speculative wire payloads
/// are intentionally avoided pending verified captures.
pub fn opcode_audit_status(opcode: crate::Opcode) -> OpcodeSupportStatus {
    use crate::Opcode;
    match opcode {
        Opcode::ContactUpdate
        | Opcode::ContactPhotos
        | Opcode::RemoveContactPhoto
        | Opcode::Config
        | Opcode::BannersGet
        | Opcode::OkToken
        | Opcode::GetInboundCalls
        | Opcode::SuspendBot
        | Opcode::ChatComplain
        | Opcode::Complain
        | Opcode::ComplainReasonsGet
        | Opcode::AuthLoginProfileDelete
        | Opcode::PresetAvatars => OpcodeSupportStatus::Implemented,
        Opcode::GetLastMentions | Opcode::PhotoUrlRefresh => OpcodeSupportStatus::DecoderOnly,
        Opcode::LocationSend
        | Opcode::LocationRequest
        | Opcode::ContactAdd
        | Opcode::ContactSearch
        | Opcode::ContactSort
        | Opcode::ContactVerify
        | Opcode::MsgSearchTouch
        | Opcode::MsgDelivery
        | Opcode::ReactionsSettingsGetByChatId
        | Opcode::GetExternalChatRestrictions => OpcodeSupportStatus::Unconfirmed,
        Opcode::ChatCheckEsia | Opcode::TrustedDeviceCreate | Opcode::TrustedDeviceSet => {
            OpcodeSupportStatus::OutOfScope
        }
        _ => OpcodeSupportStatus::Reserved,
    }
}
