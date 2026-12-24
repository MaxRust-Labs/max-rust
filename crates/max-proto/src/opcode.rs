//! Complete MAX mobile opcode table extracted from `cfe.java` (26.43.0) and `pwe.java` (26.44.0).

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opcode {
    /// `PING` (1 / 0x0001)
    Ping,
    /// `DEBUG` (2 / 0x0002)
    Debug,
    /// `RECONNECT` (3 / 0x0003)
    Reconnect,
    /// `LOG` (5 / 0x0005)
    Log,
    /// `SESSION_INIT` (6 / 0x0006)
    SessionInit,
    /// `LOGIN2` (8 / 0x0008)
    Login2,
    /// `GET_PROMOTED_CONTENT` (9 / 0x0009)
    GetPromotedContent,
    /// `PROMOTED_CONTENT_CALLBACK` (10 / 0x000A)
    PromotedContentCallback,
    /// `PROFILE` (16 / 0x0010)
    Profile,
    /// `AUTH_REQUEST` (17 / 0x0011)
    AuthRequest,
    /// `AUTH` (18 / 0x0012)
    Auth,
    /// `LOGIN` (19 / 0x0013)
    Login,
    /// `LOGOUT` (20 / 0x0014)
    Logout,
    /// `SYNC` (21 / 0x0015)
    Sync,
    /// `CONFIG` (22 / 0x0016)
    Config,
    /// `AUTH_CONFIRM` (23 / 0x0017)
    AuthConfirm,
    /// `PRESET_AVATARS` (25 / 0x0019)
    PresetAvatars,
    /// `ASSETS_GET` (26 / 0x001A)
    AssetsGet,
    /// `ASSETS_GET_BY_IDS` (28 / 0x001C)
    AssetsGetByIds,
    /// `ASSETS_ADD` (29 / 0x001D)
    AssetsAdd,
    /// `ASSETS_SYNC` (30 / 0x001E)
    AssetsSync,
    /// `CONTACT_INFO` (32 / 0x0020)
    ContactInfo,
    /// `CONTACT_ADD` (33 / 0x0021)
    ContactAdd,
    /// `CONTACT_UPDATE` (34 / 0x0022)
    ContactUpdate,
    /// `CONTACT_PRESENCE` (35 / 0x0023)
    ContactPresence,
    /// `CONTACT_LIST` (36 / 0x0024)
    ContactList,
    /// `CONTACT_SEARCH` (37 / 0x0025)
    ContactSearch,
    /// `CONTACT_PHOTOS` (39 / 0x0027)
    ContactPhotos,
    /// `CONTACT_SORT` (40 / 0x0028)
    ContactSort,
    /// `CONTACT_VERIFY` (42 / 0x002A)
    ContactVerify,
    /// `REMOVE_CONTACT_PHOTO` (43 / 0x002B)
    RemoveContactPhoto,
    /// `CONTACT_INFO_BY_PHONE` (46 / 0x002E)
    ContactInfoByPhone,
    /// `CHAT_INFO` (48 / 0x0030)
    ChatInfo,
    /// `CHAT_HISTORY` (49 / 0x0031)
    ChatHistory,
    /// `CHAT_MARK` (50 / 0x0032)
    ChatMark,
    /// `CHAT_MEDIA` (51 / 0x0033)
    ChatMedia,
    /// `CHAT_DELETE` (52 / 0x0034)
    ChatDelete,
    /// `CHATS_LIST` (53 / 0x0035)
    ChatsList,
    /// `CHAT_CLEAR` (54 / 0x0036)
    ChatClear,
    /// `CHAT_UPDATE` (55 / 0x0037)
    ChatUpdate,
    /// `CHAT_CHECK_LINK` (56 / 0x0038)
    ChatCheckLink,
    /// `CHAT_JOIN` (57 / 0x0039)
    ChatJoin,
    /// `CHAT_LEAVE` (58 / 0x003A)
    ChatLeave,
    /// `CHAT_MEMBERS` (59 / 0x003B)
    ChatMembers,
    /// `PUBLIC_SEARCH` (60 / 0x003C)
    PublicSearch,
    /// `CHAT_PERSONAL_CONFIG` (61 / 0x003D)
    ChatPersonalConfig,
    /// `CHAT_LIVESTREAM_INFO` (62 / 0x003E)
    ChatLivestreamInfo,
    /// `MSG_SEND` (64 / 0x0040)
    MsgSend,
    /// `MSG_TYPING` (65 / 0x0041)
    MsgTyping,
    /// `MSG_DELETE` (66 / 0x0042)
    MsgDelete,
    /// `MSG_EDIT` (67 / 0x0043)
    MsgEdit,
    /// `CHAT_SEARCH` (68 / 0x0044)
    ChatSearch,
    /// `MSG_SHARE_PREVIEW` (70 / 0x0046)
    MsgSharePreview,
    /// `MSG_GET` (71 / 0x0047)
    MsgGet,
    /// `MSG_SEARCH_TOUCH` (72 / 0x0048)
    MsgSearchTouch,
    /// `MSG_SEARCH` (73 / 0x0049)
    MsgSearch,
    /// `MSG_GET_STAT` (74 / 0x004A)
    MsgGetStat,
    /// `CHAT_SUBSCRIBE` (75 / 0x004B)
    ChatSubscribe,
    /// `VIDEO_CHAT_START` (76 / 0x004C)
    VideoChatStart,
    /// `CHAT_MEMBERS_UPDATE` (77 / 0x004D)
    ChatMembersUpdate,
    /// `VIDEO_CHAT_START_ACTIVE` (78 / 0x004E)
    VideoChatStartActive,
    /// `VIDEO_CHAT_HISTORY` (79 / 0x004F)
    VideoChatHistory,
    /// `PHOTO_UPLOAD` (80 / 0x0050)
    PhotoUpload,
    /// `STICKER_UPLOAD` (81 / 0x0051)
    StickerUpload,
    /// `VIDEO_UPLOAD` (82 / 0x0052)
    VideoUpload,
    /// `VIDEO_PLAY` (83 / 0x0053)
    VideoPlay,
    /// `VIDEO_CHAT_CREATE_JOIN_LINK` (84 / 0x0054)
    VideoChatCreateJoinLink,
    /// `CHAT_PIN_SET_VISIBILITY` (86 / 0x0056)
    ChatPinSetVisibility,
    /// `FILE_UPLOAD` (87 / 0x0057)
    FileUpload,
    /// `FILE_DOWNLOAD` (88 / 0x0058)
    FileDownload,
    /// `LINK_INFO` (89 / 0x0059)
    LinkInfo,
    /// `GET_COMMENTS_UPDATES` (91 / 0x005B)
    GetCommentsUpdates,
    /// `MSG_DELETE_RANGE` (92 / 0x005C)
    MsgDeleteRange,
    /// `MSG_DELETE_USER` (94 / 0x005E)
    MsgDeleteUser,
    /// `SESSIONS_INFO` (96 / 0x0060)
    SessionsInfo,
    /// `SESSIONS_CLOSE` (97 / 0x0061)
    SessionsClose,
    /// `PHONE_BIND_REQUEST` (98 / 0x0062)
    PhoneBindRequest,
    /// `PHONE_BIND_CONFIRM` (99 / 0x0063)
    PhoneBindConfirm,
    /// `AUTH_LOGIN_RESTORE_PASSWORD` (101 / 0x0065)
    AuthLoginRestorePassword,
    /// `GET_INBOUND_CALLS` (103 / 0x0067)
    GetInboundCalls,
    /// `AUTH_2FA_DETAILS` (104 / 0x0068)
    AuthTwoFaDetails,
    /// `EXTERNAL_CALLBACK` (105 / 0x0069)
    ExternalCallback,
    /// `PHONE_WEBAPP_SHARE` (106 / 0x006A)
    PhoneWebappShare,
    /// `AUTH_VALIDATE_PASSWORD` (107 / 0x006B)
    AuthValidatePassword,
    /// `AUTH_VALIDATE_HINT` (108 / 0x006C)
    AuthValidateHint,
    /// `AUTH_VERIFY_EMAIL` (109 / 0x006D)
    AuthVerifyEmail,
    /// `AUTH_CHECK_EMAIL` (110 / 0x006E)
    AuthCheckEmail,
    /// `AUTH_SET_2FA` (111 / 0x006F)
    AuthSetTwoFa,
    /// `AUTH_CREATE_TRACK` (112 / 0x0070)
    AuthCreateTrack,
    /// `AUTH_CHECK_PASSWORD` (113 / 0x0071)
    AuthCheckPassword,
    /// `AUTH_LOGIN_CHECK_PASSWORD` (115 / 0x0073)
    AuthLoginCheckPassword,
    /// `AUTH_LOGIN_PROFILE_DELETE` (116 / 0x0074)
    AuthLoginProfileDelete,
    /// `CHAT_COMPLAIN` (117 / 0x0075)
    ChatComplain,
    /// `MSG_SEND_CALLBACK` (118 / 0x0076)
    MsgSendCallback,
    /// `SUSPEND_BOT` (119 / 0x0077)
    SuspendBot,
    /// `LOCATION_STOP` (124 / 0x007C)
    LocationStop,
    /// `LOCATION_SEND` (125 / 0x007D)
    LocationSend,
    /// `LOCATION_REQUEST` (126 / 0x007E)
    LocationRequest,
    /// `GET_LAST_MENTIONS` (127 / 0x007F)
    GetLastMentions,
    /// `NOTIF_MESSAGE` (128 / 0x0080)
    NotifMessage,
    /// `NOTIF_TYPING` (129 / 0x0081)
    NotifTyping,
    /// `NOTIF_MARK` (130 / 0x0082)
    NotifMark,
    /// `NOTIF_CONTACT` (131 / 0x0083)
    NotifContact,
    /// `NOTIF_PRESENCE` (132 / 0x0084)
    NotifPresence,
    /// `NOTIF_CONFIG` (134 / 0x0086)
    NotifConfig,
    /// `NOTIF_CHAT` (135 / 0x0087)
    NotifChat,
    /// `NOTIF_ATTACH` (136 / 0x0088)
    NotifAttach,
    /// `NOTIF_CALL_START` (137 / 0x0089)
    NotifCallStart,
    /// `NOTIF_CONTACT_SORT` (139 / 0x008B)
    NotifContactSort,
    /// `NOTIF_MSG_DELETE_RANGE` (140 / 0x008C)
    NotifMsgDeleteRange,
    /// `NOTIF_MSG_DELETE` (142 / 0x008E)
    NotifMsgDelete,
    /// `NOTIF_CALLBACK_ANSWER` (143 / 0x008F)
    NotifCallbackAnswer,
    /// `CHAT_BOT_COMMANDS` (144 / 0x0090)
    ChatBotCommands,
    /// `BOT_INFO` (145 / 0x0091)
    BotInfo,
    /// `NOTIF_LOCATION` (147 / 0x0093)
    NotifLocation,
    /// `NOTIF_LOCATION_REQUEST` (148 / 0x0094)
    NotifLocationRequest,
    /// `NOTIF_ASSETS_UPDATE` (150 / 0x0096)
    NotifAssetsUpdate,
    /// `NOTIF_MSG_DELAYED` (154 / 0x009A)
    NotifMsgDelayed,
    /// `NOTIF_MSG_REACTIONS_CHANGED` (155 / 0x009B)
    NotifMsgReactionsChanged,
    /// `NOTIF_MSG_YOU_REACTED` (156 / 0x009C)
    NotifMsgYouReacted,
    /// `OK_TOKEN` (158 / 0x009E)
    OkToken,
    /// `NOTIF_PROFILE` (159 / 0x009F)
    NotifProfile,
    /// `WEB_APP_INIT_DATA` (160 / 0x00A0)
    WebAppInitData,
    /// `COMPLAIN` (161 / 0x00A1)
    Complain,
    /// `COMPLAIN_REASONS_GET` (162 / 0x00A2)
    ComplainReasonsGet,
    /// `CALL_HISTORY` (163 / 0x00A3)
    CallHistory,
    /// `CALL_HISTORY_CLEAR` (164 / 0x00A4)
    CallHistoryClear,
    /// `NOTIF_CALL_HISTORY` (165 / 0x00A5)
    NotifCallHistory,
    /// `VIDEO_CHAT_JOIN` (166 / 0x00A6)
    VideoChatJoin,
    /// `VIDEO_CHAT_HANGUP` (167 / 0x00A7)
    VideoChatHangup,
    /// `MSG_REACTION` (178 / 0x00B2)
    MsgReaction,
    /// `MSG_CANCEL_REACTION` (179 / 0x00B3)
    MsgCancelReaction,
    /// `MSG_GET_REACTIONS` (180 / 0x00B4)
    MsgGetReactions,
    /// `MSG_GET_DETAILED_REACTIONS` (181 / 0x00B5)
    MsgGetDetailedReactions,
    /// `STICKER_CREATE` (193 / 0x00C1)
    StickerCreate,
    /// `STICKER_SUGGEST` (194 / 0x00C2)
    StickerSuggest,
    /// `VIDEO_CHAT_MEMBERS` (195 / 0x00C3)
    VideoChatMembers,
    /// `CHAT_HIDE` (196 / 0x00C4)
    ChatHide,
    /// `CHAT_SEARCH_COMMON_PARTICIPANTS` (198 / 0x00C6)
    ChatSearchCommonParticipants,
    /// `PROFILE_DELETE` (199 / 0x00C7)
    ProfileDelete,
    /// `PROFILE_DELETE_TIME` (200 / 0x00C8)
    ProfileDeleteTime,
    /// `TRANSCRIBE_MEDIA` (202 / 0x00CA)
    TranscribeMedia,
    /// `PHOTO_URL_REFRESH` (203 / 0x00CB)
    PhotoUrlRefresh,
    /// `GET_EXTERNAL_CHAT_RESTRICTIONS` (204 / 0x00CC)
    GetExternalChatRestrictions,
    /// `STORIES_LIST` (208 / 0x00D0)
    StoriesList,
    /// `STORIES_LIST_BY_OWNER_ID` (209 / 0x00D1)
    StoriesListByOwnerId,
    /// `STORIES_GET_BY_OWNER_ID` (210 / 0x00D2)
    StoriesGetByOwnerId,
    /// `STORIES_GET_STATS` (211 / 0x00D3)
    StoriesGetStats,
    /// `STORIES_GET_DETAILED_STATS` (212 / 0x00D4)
    StoriesGetDetailedStats,
    /// `STORIES_REACT` (213 / 0x00D5)
    StoriesReact,
    /// `STORIES_MARK` (214 / 0x00D6)
    StoriesMark,
    /// `STORIES_SEND` (215 / 0x00D7)
    StoriesSend,
    /// `NOTIF_STORIES_UPDATE` (216 / 0x00D8)
    NotifStoriesUpdate,
    /// `STORIES_EDIT` (217 / 0x00D9)
    StoriesEdit,
    /// `STORIES_DELETE` (218 / 0x00DA)
    StoriesDelete,
    /// `STORIES_HISTORY_GET_BY_OWNER_ID` (219 / 0x00DB)
    StoriesHistoryGetByOwnerId,
    /// `STORIES_GET_BY_STORY_ID` (220 / 0x00DC)
    StoriesGetByStoryId,
    /// `CHAT_LINKS_LIST` (221 / 0x00DD)
    ChatLinksList,
    /// `CHAT_LINK_CREATE` (222 / 0x00DE)
    ChatLinkCreate,
    /// `CHAT_LINK_DELETE` (223 / 0x00DF)
    ChatLinkDelete,
    /// `GET_PINNED_MESSAGE_STATES` (240 / 0x00F0)
    GetPinnedMessageStates,
    /// `PINNED_MESSAGES_GET` (241 / 0x00F1)
    PinnedMessagesGet,
    /// `PINNED_MESSAGE_UPDATE` (242 / 0x00F2)
    PinnedMessageUpdate,
    /// `NOTIF_CHAT_MESSAGE_PINNED` (243 / 0x00F3)
    NotifChatMessagePinned,
    /// `ORG_INFO` (256 / 0x0100)
    OrgInfo,
    /// `CHAT_REACTIONS_SETTINGS_SET` (257 / 0x0101)
    ChatReactionsSettingsSet,
    /// `REACTIONS_SETTINGS_GET_BY_CHAT_ID` (258 / 0x0102)
    ReactionsSettingsGetByChatId,
    /// `ASSETS_REMOVE` (259 / 0x0103)
    AssetsRemove,
    /// `ASSETS_MOVE` (260 / 0x0104)
    AssetsMove,
    /// `ASSETS_LIST_MODIFY` (261 / 0x0105)
    AssetsListModify,
    /// `FOLDERS_GET` (272 / 0x0110)
    FoldersGet,
    /// `FOLDERS_GET_BY_ID` (273 / 0x0111)
    FoldersGetById,
    /// `FOLDERS_UPDATE` (274 / 0x0112)
    FoldersUpdate,
    /// `FOLDERS_REORDER` (275 / 0x0113)
    FoldersReorder,
    /// `FOLDERS_DELETE` (276 / 0x0114)
    FoldersDelete,
    /// `NOTIF_FOLDERS` (277 / 0x0115)
    NotifFolders,
    /// `AUTH_QR_APPROVE` (290 / 0x0122)
    AuthQrApprove,
    /// `AUTH_BY_TRACK` (291 / 0x0123)
    AuthByTrack,
    /// `NOTIF_BANNERS` (292 / 0x0124)
    NotifBanners,
    /// `NOTIF_TRANSCRIPTION` (293 / 0x0125)
    NotifTranscription,
    /// `AUTH_CHECK_CALL` (294 / 0x0126)
    AuthCheckCall,
    /// `CHAT_SUGGEST` (300 / 0x012C)
    ChatSuggest,
    /// `AUDIO_PLAY` (301 / 0x012D)
    AudioPlay,
    /// `BANNERS_GET` (302 / 0x012E)
    BannersGet,
    /// `MSG_DELIVERY` (303 / 0x012F)
    MsgDelivery,
    /// `SEND_VOTE` (304 / 0x0130)
    SendVote,
    /// `VOTERS_LIST_BY_ANSWER` (305 / 0x0131)
    VotersListByAnswer,
    /// `GET_POLL_UPDATES` (306 / 0x0132)
    GetPollUpdates,
    /// `CHAT_CHECK_ESIA` (307 / 0x0133)
    ChatCheckEsia,
    /// `ENTITY_ORG_INFO` (308 / 0x0134)
    EntityOrgInfo,
    /// `TRUSTED_DEVICE_CREATE` (309 / 0x0135)
    TrustedDeviceCreate,
    /// `TRUSTED_DEVICE_SET` (310 / 0x0136)
    TrustedDeviceSet,
    /// Unrecognized opcode (forward compatibility).
    Unknown(u16),
}

impl Opcode {
    pub const fn as_u16(self) -> u16 {
        match self {
            Self::Ping => 1,
            Self::Debug => 2,
            Self::Reconnect => 3,
            Self::Log => 5,
            Self::SessionInit => 6,
            Self::Login2 => 8,
            Self::GetPromotedContent => 9,
            Self::PromotedContentCallback => 10,
            Self::Profile => 16,
            Self::AuthRequest => 17,
            Self::Auth => 18,
            Self::Login => 19,
            Self::Logout => 20,
            Self::Sync => 21,
            Self::Config => 22,
            Self::AuthConfirm => 23,
            Self::PresetAvatars => 25,
            Self::AssetsGet => 26,
            Self::AssetsGetByIds => 28,
            Self::AssetsAdd => 29,
            Self::AssetsSync => 30,
            Self::ContactInfo => 32,
            Self::ContactAdd => 33,
            Self::ContactUpdate => 34,
            Self::ContactPresence => 35,
            Self::ContactList => 36,
            Self::ContactSearch => 37,
            Self::ContactPhotos => 39,
            Self::ContactSort => 40,
            Self::ContactVerify => 42,
            Self::RemoveContactPhoto => 43,
            Self::ContactInfoByPhone => 46,
            Self::ChatInfo => 48,
            Self::ChatHistory => 49,
            Self::ChatMark => 50,
            Self::ChatMedia => 51,
            Self::ChatDelete => 52,
            Self::ChatsList => 53,
            Self::ChatClear => 54,
            Self::ChatUpdate => 55,
            Self::ChatCheckLink => 56,
            Self::ChatJoin => 57,
            Self::ChatLeave => 58,
            Self::ChatMembers => 59,
            Self::PublicSearch => 60,
            Self::ChatPersonalConfig => 61,
            Self::ChatLivestreamInfo => 62,
            Self::MsgSend => 64,
            Self::MsgTyping => 65,
            Self::MsgDelete => 66,
            Self::MsgEdit => 67,
            Self::ChatSearch => 68,
            Self::MsgSharePreview => 70,
            Self::MsgGet => 71,
            Self::MsgSearchTouch => 72,
            Self::MsgSearch => 73,
            Self::MsgGetStat => 74,
            Self::ChatSubscribe => 75,
            Self::VideoChatStart => 76,
            Self::ChatMembersUpdate => 77,
            Self::VideoChatStartActive => 78,
            Self::VideoChatHistory => 79,
            Self::PhotoUpload => 80,
            Self::StickerUpload => 81,
            Self::VideoUpload => 82,
            Self::VideoPlay => 83,
            Self::VideoChatCreateJoinLink => 84,
            Self::ChatPinSetVisibility => 86,
            Self::FileUpload => 87,
            Self::FileDownload => 88,
            Self::LinkInfo => 89,
            Self::GetCommentsUpdates => 91,
            Self::MsgDeleteRange => 92,
            Self::MsgDeleteUser => 94,
            Self::SessionsInfo => 96,
            Self::SessionsClose => 97,
            Self::PhoneBindRequest => 98,
            Self::PhoneBindConfirm => 99,
            Self::AuthLoginRestorePassword => 101,
            Self::GetInboundCalls => 103,
            Self::AuthTwoFaDetails => 104,
            Self::ExternalCallback => 105,
            Self::PhoneWebappShare => 106,
            Self::AuthValidatePassword => 107,
            Self::AuthValidateHint => 108,
            Self::AuthVerifyEmail => 109,
            Self::AuthCheckEmail => 110,
            Self::AuthSetTwoFa => 111,
            Self::AuthCreateTrack => 112,
            Self::AuthCheckPassword => 113,
            Self::AuthLoginCheckPassword => 115,
            Self::AuthLoginProfileDelete => 116,
            Self::ChatComplain => 117,
            Self::MsgSendCallback => 118,
            Self::SuspendBot => 119,
            Self::LocationStop => 124,
            Self::LocationSend => 125,
            Self::LocationRequest => 126,
            Self::GetLastMentions => 127,
            Self::NotifMessage => 128,
            Self::NotifTyping => 129,
            Self::NotifMark => 130,
            Self::NotifContact => 131,
            Self::NotifPresence => 132,
            Self::NotifConfig => 134,
            Self::NotifChat => 135,
            Self::NotifAttach => 136,
            Self::NotifCallStart => 137,
            Self::NotifContactSort => 139,
            Self::NotifMsgDeleteRange => 140,
            Self::NotifMsgDelete => 142,
            Self::NotifCallbackAnswer => 143,
            Self::ChatBotCommands => 144,
            Self::BotInfo => 145,
            Self::NotifLocation => 147,
            Self::NotifLocationRequest => 148,
            Self::NotifAssetsUpdate => 150,
            Self::NotifMsgDelayed => 154,
            Self::NotifMsgReactionsChanged => 155,
            Self::NotifMsgYouReacted => 156,
            Self::OkToken => 158,
            Self::NotifProfile => 159,
            Self::WebAppInitData => 160,
            Self::Complain => 161,
            Self::ComplainReasonsGet => 162,
            Self::CallHistory => 163,
            Self::CallHistoryClear => 164,
            Self::NotifCallHistory => 165,
            Self::VideoChatJoin => 166,
            Self::VideoChatHangup => 167,
            Self::MsgReaction => 178,
            Self::MsgCancelReaction => 179,
            Self::MsgGetReactions => 180,
            Self::MsgGetDetailedReactions => 181,
            Self::StickerCreate => 193,
            Self::StickerSuggest => 194,
            Self::VideoChatMembers => 195,
            Self::ChatHide => 196,
            Self::ChatSearchCommonParticipants => 198,
            Self::ProfileDelete => 199,
            Self::ProfileDeleteTime => 200,
            Self::TranscribeMedia => 202,
            Self::PhotoUrlRefresh => 203,
            Self::GetExternalChatRestrictions => 204,
            Self::StoriesList => 208,
            Self::StoriesListByOwnerId => 209,
            Self::StoriesGetByOwnerId => 210,
            Self::StoriesGetStats => 211,
            Self::StoriesGetDetailedStats => 212,
            Self::StoriesReact => 213,
            Self::StoriesMark => 214,
            Self::StoriesSend => 215,
            Self::NotifStoriesUpdate => 216,
            Self::StoriesEdit => 217,
            Self::StoriesDelete => 218,
            Self::StoriesHistoryGetByOwnerId => 219,
            Self::StoriesGetByStoryId => 220,
            Self::ChatLinksList => 221,
            Self::ChatLinkCreate => 222,
            Self::ChatLinkDelete => 223,
            Self::GetPinnedMessageStates => 240,
            Self::PinnedMessagesGet => 241,
            Self::PinnedMessageUpdate => 242,
            Self::NotifChatMessagePinned => 243,
            Self::OrgInfo => 256,
            Self::ChatReactionsSettingsSet => 257,
            Self::ReactionsSettingsGetByChatId => 258,
            Self::AssetsRemove => 259,
            Self::AssetsMove => 260,
            Self::AssetsListModify => 261,
            Self::FoldersGet => 272,
            Self::FoldersGetById => 273,
            Self::FoldersUpdate => 274,
            Self::FoldersReorder => 275,
            Self::FoldersDelete => 276,
            Self::NotifFolders => 277,
            Self::AuthQrApprove => 290,
            Self::AuthByTrack => 291,
            Self::NotifBanners => 292,
            Self::NotifTranscription => 293,
            Self::AuthCheckCall => 294,
            Self::ChatSuggest => 300,
            Self::AudioPlay => 301,
            Self::BannersGet => 302,
            Self::MsgDelivery => 303,
            Self::SendVote => 304,
            Self::VotersListByAnswer => 305,
            Self::GetPollUpdates => 306,
            Self::ChatCheckEsia => 307,
            Self::EntityOrgInfo => 308,
            Self::TrustedDeviceCreate => 309,
            Self::TrustedDeviceSet => 310,
            Self::Unknown(v) => v,
        }
    }

    /// Returns `true` for server-initiated push-only opcodes (`128..=159`) excluding
    /// confirmed client RPC exceptions (`144 CHAT_BOT_COMMANDS`, `145 BOT_INFO`, `158 OK_TOKEN`)
    /// (`SEC-03`).
    pub const fn is_push_only(self) -> bool {
        let code = self.as_u16();
        matches!(code, 128..=159) && !matches!(code, 144 | 145 | 158)
    }

    pub const fn wire_name(self) -> Option<&'static str> {
        match self {
            Self::Ping => Some("PING"),
            Self::Debug => Some("DEBUG"),
            Self::Reconnect => Some("RECONNECT"),
            Self::Log => Some("LOG"),
            Self::SessionInit => Some("SESSION_INIT"),
            Self::Login2 => Some("LOGIN2"),
            Self::GetPromotedContent => Some("GET_PROMOTED_CONTENT"),
            Self::PromotedContentCallback => Some("PROMOTED_CONTENT_CALLBACK"),
            Self::Profile => Some("PROFILE"),
            Self::AuthRequest => Some("AUTH_REQUEST"),
            Self::Auth => Some("AUTH"),
            Self::Login => Some("LOGIN"),
            Self::Logout => Some("LOGOUT"),
            Self::Sync => Some("SYNC"),
            Self::Config => Some("CONFIG"),
            Self::AuthConfirm => Some("AUTH_CONFIRM"),
            Self::PresetAvatars => Some("PRESET_AVATARS"),
            Self::AssetsGet => Some("ASSETS_GET"),
            Self::AssetsGetByIds => Some("ASSETS_GET_BY_IDS"),
            Self::AssetsAdd => Some("ASSETS_ADD"),
            Self::AssetsSync => Some("ASSETS_SYNC"),
            Self::ContactInfo => Some("CONTACT_INFO"),
            Self::ContactAdd => Some("CONTACT_ADD"),
            Self::ContactUpdate => Some("CONTACT_UPDATE"),
            Self::ContactPresence => Some("CONTACT_PRESENCE"),
            Self::ContactList => Some("CONTACT_LIST"),
            Self::ContactSearch => Some("CONTACT_SEARCH"),
            Self::ContactPhotos => Some("CONTACT_PHOTOS"),
            Self::ContactSort => Some("CONTACT_SORT"),
            Self::ContactVerify => Some("CONTACT_VERIFY"),
            Self::RemoveContactPhoto => Some("REMOVE_CONTACT_PHOTO"),
            Self::ContactInfoByPhone => Some("CONTACT_INFO_BY_PHONE"),
            Self::ChatInfo => Some("CHAT_INFO"),
            Self::ChatHistory => Some("CHAT_HISTORY"),
            Self::ChatMark => Some("CHAT_MARK"),
            Self::ChatMedia => Some("CHAT_MEDIA"),
            Self::ChatDelete => Some("CHAT_DELETE"),
            Self::ChatsList => Some("CHATS_LIST"),
            Self::ChatClear => Some("CHAT_CLEAR"),
            Self::ChatUpdate => Some("CHAT_UPDATE"),
            Self::ChatCheckLink => Some("CHAT_CHECK_LINK"),
            Self::ChatJoin => Some("CHAT_JOIN"),
            Self::ChatLeave => Some("CHAT_LEAVE"),
            Self::ChatMembers => Some("CHAT_MEMBERS"),
            Self::PublicSearch => Some("PUBLIC_SEARCH"),
            Self::ChatPersonalConfig => Some("CHAT_PERSONAL_CONFIG"),
            Self::ChatLivestreamInfo => Some("CHAT_LIVESTREAM_INFO"),
            Self::MsgSend => Some("MSG_SEND"),
            Self::MsgTyping => Some("MSG_TYPING"),
            Self::MsgDelete => Some("MSG_DELETE"),
            Self::MsgEdit => Some("MSG_EDIT"),
            Self::ChatSearch => Some("CHAT_SEARCH"),
            Self::MsgSharePreview => Some("MSG_SHARE_PREVIEW"),
            Self::MsgGet => Some("MSG_GET"),
            Self::MsgSearchTouch => Some("MSG_SEARCH_TOUCH"),
            Self::MsgSearch => Some("MSG_SEARCH"),
            Self::MsgGetStat => Some("MSG_GET_STAT"),
            Self::ChatSubscribe => Some("CHAT_SUBSCRIBE"),
            Self::VideoChatStart => Some("VIDEO_CHAT_START"),
            Self::ChatMembersUpdate => Some("CHAT_MEMBERS_UPDATE"),
            Self::VideoChatStartActive => Some("VIDEO_CHAT_START_ACTIVE"),
            Self::VideoChatHistory => Some("VIDEO_CHAT_HISTORY"),
            Self::PhotoUpload => Some("PHOTO_UPLOAD"),
            Self::StickerUpload => Some("STICKER_UPLOAD"),
            Self::VideoUpload => Some("VIDEO_UPLOAD"),
            Self::VideoPlay => Some("VIDEO_PLAY"),
            Self::VideoChatCreateJoinLink => Some("VIDEO_CHAT_CREATE_JOIN_LINK"),
            Self::ChatPinSetVisibility => Some("CHAT_PIN_SET_VISIBILITY"),
            Self::FileUpload => Some("FILE_UPLOAD"),
            Self::FileDownload => Some("FILE_DOWNLOAD"),
            Self::LinkInfo => Some("LINK_INFO"),
            Self::GetCommentsUpdates => Some("GET_COMMENTS_UPDATES"),
            Self::MsgDeleteRange => Some("MSG_DELETE_RANGE"),
            Self::MsgDeleteUser => Some("MSG_DELETE_USER"),
            Self::SessionsInfo => Some("SESSIONS_INFO"),
            Self::SessionsClose => Some("SESSIONS_CLOSE"),
            Self::PhoneBindRequest => Some("PHONE_BIND_REQUEST"),
            Self::PhoneBindConfirm => Some("PHONE_BIND_CONFIRM"),
            Self::AuthLoginRestorePassword => Some("AUTH_LOGIN_RESTORE_PASSWORD"),
            Self::GetInboundCalls => Some("GET_INBOUND_CALLS"),
            Self::AuthTwoFaDetails => Some("AUTH_2FA_DETAILS"),
            Self::ExternalCallback => Some("EXTERNAL_CALLBACK"),
            Self::PhoneWebappShare => Some("PHONE_WEBAPP_SHARE"),
            Self::AuthValidatePassword => Some("AUTH_VALIDATE_PASSWORD"),
            Self::AuthValidateHint => Some("AUTH_VALIDATE_HINT"),
            Self::AuthVerifyEmail => Some("AUTH_VERIFY_EMAIL"),
            Self::AuthCheckEmail => Some("AUTH_CHECK_EMAIL"),
            Self::AuthSetTwoFa => Some("AUTH_SET_2FA"),
            Self::AuthCreateTrack => Some("AUTH_CREATE_TRACK"),
            Self::AuthCheckPassword => Some("AUTH_CHECK_PASSWORD"),
            Self::AuthLoginCheckPassword => Some("AUTH_LOGIN_CHECK_PASSWORD"),
            Self::AuthLoginProfileDelete => Some("AUTH_LOGIN_PROFILE_DELETE"),
            Self::ChatComplain => Some("CHAT_COMPLAIN"),
            Self::MsgSendCallback => Some("MSG_SEND_CALLBACK"),
            Self::SuspendBot => Some("SUSPEND_BOT"),
            Self::LocationStop => Some("LOCATION_STOP"),
            Self::LocationSend => Some("LOCATION_SEND"),
            Self::LocationRequest => Some("LOCATION_REQUEST"),
            Self::GetLastMentions => Some("GET_LAST_MENTIONS"),
            Self::NotifMessage => Some("NOTIF_MESSAGE"),
            Self::NotifTyping => Some("NOTIF_TYPING"),
            Self::NotifMark => Some("NOTIF_MARK"),
            Self::NotifContact => Some("NOTIF_CONTACT"),
            Self::NotifPresence => Some("NOTIF_PRESENCE"),
            Self::NotifConfig => Some("NOTIF_CONFIG"),
            Self::NotifChat => Some("NOTIF_CHAT"),
            Self::NotifAttach => Some("NOTIF_ATTACH"),
            Self::NotifCallStart => Some("NOTIF_CALL_START"),
            Self::NotifContactSort => Some("NOTIF_CONTACT_SORT"),
            Self::NotifMsgDeleteRange => Some("NOTIF_MSG_DELETE_RANGE"),
            Self::NotifMsgDelete => Some("NOTIF_MSG_DELETE"),
            Self::NotifCallbackAnswer => Some("NOTIF_CALLBACK_ANSWER"),
            Self::ChatBotCommands => Some("CHAT_BOT_COMMANDS"),
            Self::BotInfo => Some("BOT_INFO"),
            Self::NotifLocation => Some("NOTIF_LOCATION"),
            Self::NotifLocationRequest => Some("NOTIF_LOCATION_REQUEST"),
            Self::NotifAssetsUpdate => Some("NOTIF_ASSETS_UPDATE"),
            Self::NotifMsgDelayed => Some("NOTIF_MSG_DELAYED"),
            Self::NotifMsgReactionsChanged => Some("NOTIF_MSG_REACTIONS_CHANGED"),
            Self::NotifMsgYouReacted => Some("NOTIF_MSG_YOU_REACTED"),
            Self::OkToken => Some("OK_TOKEN"),
            Self::NotifProfile => Some("NOTIF_PROFILE"),
            Self::WebAppInitData => Some("WEB_APP_INIT_DATA"),
            Self::Complain => Some("COMPLAIN"),
            Self::ComplainReasonsGet => Some("COMPLAIN_REASONS_GET"),
            Self::CallHistory => Some("CALL_HISTORY"),
            Self::CallHistoryClear => Some("CALL_HISTORY_CLEAR"),
            Self::NotifCallHistory => Some("NOTIF_CALL_HISTORY"),
            Self::VideoChatJoin => Some("VIDEO_CHAT_JOIN"),
            Self::VideoChatHangup => Some("VIDEO_CHAT_HANGUP"),
            Self::MsgReaction => Some("MSG_REACTION"),
            Self::MsgCancelReaction => Some("MSG_CANCEL_REACTION"),
            Self::MsgGetReactions => Some("MSG_GET_REACTIONS"),
            Self::MsgGetDetailedReactions => Some("MSG_GET_DETAILED_REACTIONS"),
            Self::StickerCreate => Some("STICKER_CREATE"),
            Self::StickerSuggest => Some("STICKER_SUGGEST"),
            Self::VideoChatMembers => Some("VIDEO_CHAT_MEMBERS"),
            Self::ChatHide => Some("CHAT_HIDE"),
            Self::ChatSearchCommonParticipants => Some("CHAT_SEARCH_COMMON_PARTICIPANTS"),
            Self::ProfileDelete => Some("PROFILE_DELETE"),
            Self::ProfileDeleteTime => Some("PROFILE_DELETE_TIME"),
            Self::TranscribeMedia => Some("TRANSCRIBE_MEDIA"),
            Self::PhotoUrlRefresh => Some("PHOTO_URL_REFRESH"),
            Self::GetExternalChatRestrictions => Some("GET_EXTERNAL_CHAT_RESTRICTIONS"),
            Self::StoriesList => Some("STORIES_LIST"),
            Self::StoriesListByOwnerId => Some("STORIES_LIST_BY_OWNER_ID"),
            Self::StoriesGetByOwnerId => Some("STORIES_GET_BY_OWNER_ID"),
            Self::StoriesGetStats => Some("STORIES_GET_STATS"),
            Self::StoriesGetDetailedStats => Some("STORIES_GET_DETAILED_STATS"),
            Self::StoriesReact => Some("STORIES_REACT"),
            Self::StoriesMark => Some("STORIES_MARK"),
            Self::StoriesSend => Some("STORIES_SEND"),
            Self::NotifStoriesUpdate => Some("NOTIF_STORIES_UPDATE"),
            Self::StoriesEdit => Some("STORIES_EDIT"),
            Self::StoriesDelete => Some("STORIES_DELETE"),
            Self::StoriesHistoryGetByOwnerId => Some("STORIES_HISTORY_GET_BY_OWNER_ID"),
            Self::StoriesGetByStoryId => Some("STORIES_GET_BY_STORY_ID"),
            Self::ChatLinksList => Some("CHAT_LINKS_LIST"),
            Self::ChatLinkCreate => Some("CHAT_LINK_CREATE"),
            Self::ChatLinkDelete => Some("CHAT_LINK_DELETE"),
            Self::GetPinnedMessageStates => Some("GET_PINNED_MESSAGE_STATES"),
            Self::PinnedMessagesGet => Some("PINNED_MESSAGES_GET"),
            Self::PinnedMessageUpdate => Some("PINNED_MESSAGE_UPDATE"),
            Self::NotifChatMessagePinned => Some("NOTIF_CHAT_MESSAGE_PINNED"),
            Self::OrgInfo => Some("ORG_INFO"),
            Self::ChatReactionsSettingsSet => Some("CHAT_REACTIONS_SETTINGS_SET"),
            Self::ReactionsSettingsGetByChatId => Some("REACTIONS_SETTINGS_GET_BY_CHAT_ID"),
            Self::AssetsRemove => Some("ASSETS_REMOVE"),
            Self::AssetsMove => Some("ASSETS_MOVE"),
            Self::AssetsListModify => Some("ASSETS_LIST_MODIFY"),
            Self::FoldersGet => Some("FOLDERS_GET"),
            Self::FoldersGetById => Some("FOLDERS_GET_BY_ID"),
            Self::FoldersUpdate => Some("FOLDERS_UPDATE"),
            Self::FoldersReorder => Some("FOLDERS_REORDER"),
            Self::FoldersDelete => Some("FOLDERS_DELETE"),
            Self::NotifFolders => Some("NOTIF_FOLDERS"),
            Self::AuthQrApprove => Some("AUTH_QR_APPROVE"),
            Self::AuthByTrack => Some("AUTH_BY_TRACK"),
            Self::NotifBanners => Some("NOTIF_BANNERS"),
            Self::NotifTranscription => Some("NOTIF_TRANSCRIPTION"),
            Self::AuthCheckCall => Some("AUTH_CHECK_CALL"),
            Self::ChatSuggest => Some("CHAT_SUGGEST"),
            Self::AudioPlay => Some("AUDIO_PLAY"),
            Self::BannersGet => Some("BANNERS_GET"),
            Self::MsgDelivery => Some("MSG_DELIVERY"),
            Self::SendVote => Some("SEND_VOTE"),
            Self::VotersListByAnswer => Some("VOTERS_LIST_BY_ANSWER"),
            Self::GetPollUpdates => Some("GET_POLL_UPDATES"),
            Self::ChatCheckEsia => Some("CHAT_CHECK_ESIA"),
            Self::EntityOrgInfo => Some("ENTITY_ORG_INFO"),
            Self::TrustedDeviceCreate => Some("TRUSTED_DEVICE_CREATE"),
            Self::TrustedDeviceSet => Some("TRUSTED_DEVICE_SET"),
            Self::Unknown(_) => None,
        }
    }
}

impl From<u16> for Opcode {
    fn from(value: u16) -> Self {
        match value {
            1 => Self::Ping,
            2 => Self::Debug,
            3 => Self::Reconnect,
            5 => Self::Log,
            6 => Self::SessionInit,
            8 => Self::Login2,
            9 => Self::GetPromotedContent,
            10 => Self::PromotedContentCallback,
            16 => Self::Profile,
            17 => Self::AuthRequest,
            18 => Self::Auth,
            19 => Self::Login,
            20 => Self::Logout,
            21 => Self::Sync,
            22 => Self::Config,
            23 => Self::AuthConfirm,
            25 => Self::PresetAvatars,
            26 => Self::AssetsGet,
            28 => Self::AssetsGetByIds,
            29 => Self::AssetsAdd,
            30 => Self::AssetsSync,
            32 => Self::ContactInfo,
            33 => Self::ContactAdd,
            34 => Self::ContactUpdate,
            35 => Self::ContactPresence,
            36 => Self::ContactList,
            37 => Self::ContactSearch,
            39 => Self::ContactPhotos,
            40 => Self::ContactSort,
            42 => Self::ContactVerify,
            43 => Self::RemoveContactPhoto,
            46 => Self::ContactInfoByPhone,
            48 => Self::ChatInfo,
            49 => Self::ChatHistory,
            50 => Self::ChatMark,
            51 => Self::ChatMedia,
            52 => Self::ChatDelete,
            53 => Self::ChatsList,
            54 => Self::ChatClear,
            55 => Self::ChatUpdate,
            56 => Self::ChatCheckLink,
            57 => Self::ChatJoin,
            58 => Self::ChatLeave,
            59 => Self::ChatMembers,
            60 => Self::PublicSearch,
            61 => Self::ChatPersonalConfig,
            62 => Self::ChatLivestreamInfo,
            64 => Self::MsgSend,
            65 => Self::MsgTyping,
            66 => Self::MsgDelete,
            67 => Self::MsgEdit,
            68 => Self::ChatSearch,
            70 => Self::MsgSharePreview,
            71 => Self::MsgGet,
            72 => Self::MsgSearchTouch,
            73 => Self::MsgSearch,
            74 => Self::MsgGetStat,
            75 => Self::ChatSubscribe,
            76 => Self::VideoChatStart,
            77 => Self::ChatMembersUpdate,
            78 => Self::VideoChatStartActive,
            79 => Self::VideoChatHistory,
            80 => Self::PhotoUpload,
            81 => Self::StickerUpload,
            82 => Self::VideoUpload,
            83 => Self::VideoPlay,
            84 => Self::VideoChatCreateJoinLink,
            86 => Self::ChatPinSetVisibility,
            87 => Self::FileUpload,
            88 => Self::FileDownload,
            89 => Self::LinkInfo,
            91 => Self::GetCommentsUpdates,
            92 => Self::MsgDeleteRange,
            94 => Self::MsgDeleteUser,
            96 => Self::SessionsInfo,
            97 => Self::SessionsClose,
            98 => Self::PhoneBindRequest,
            99 => Self::PhoneBindConfirm,
            101 => Self::AuthLoginRestorePassword,
            103 => Self::GetInboundCalls,
            104 => Self::AuthTwoFaDetails,
            105 => Self::ExternalCallback,
            106 => Self::PhoneWebappShare,
            107 => Self::AuthValidatePassword,
            108 => Self::AuthValidateHint,
            109 => Self::AuthVerifyEmail,
            110 => Self::AuthCheckEmail,
            111 => Self::AuthSetTwoFa,
            112 => Self::AuthCreateTrack,
            113 => Self::AuthCheckPassword,
            115 => Self::AuthLoginCheckPassword,
            116 => Self::AuthLoginProfileDelete,
            117 => Self::ChatComplain,
            118 => Self::MsgSendCallback,
            119 => Self::SuspendBot,
            124 => Self::LocationStop,
            125 => Self::LocationSend,
            126 => Self::LocationRequest,
            127 => Self::GetLastMentions,
            128 => Self::NotifMessage,
            129 => Self::NotifTyping,
            130 => Self::NotifMark,
            131 => Self::NotifContact,
            132 => Self::NotifPresence,
            134 => Self::NotifConfig,
            135 => Self::NotifChat,
            136 => Self::NotifAttach,
            137 => Self::NotifCallStart,
            139 => Self::NotifContactSort,
            140 => Self::NotifMsgDeleteRange,
            142 => Self::NotifMsgDelete,
            143 => Self::NotifCallbackAnswer,
            144 => Self::ChatBotCommands,
            145 => Self::BotInfo,
            147 => Self::NotifLocation,
            148 => Self::NotifLocationRequest,
            150 => Self::NotifAssetsUpdate,
            154 => Self::NotifMsgDelayed,
            155 => Self::NotifMsgReactionsChanged,
            156 => Self::NotifMsgYouReacted,
            158 => Self::OkToken,
            159 => Self::NotifProfile,
            160 => Self::WebAppInitData,
            161 => Self::Complain,
            162 => Self::ComplainReasonsGet,
            163 => Self::CallHistory,
            164 => Self::CallHistoryClear,
            165 => Self::NotifCallHistory,
            166 => Self::VideoChatJoin,
            167 => Self::VideoChatHangup,
            178 => Self::MsgReaction,
            179 => Self::MsgCancelReaction,
            180 => Self::MsgGetReactions,
            181 => Self::MsgGetDetailedReactions,
            193 => Self::StickerCreate,
            194 => Self::StickerSuggest,
            195 => Self::VideoChatMembers,
            196 => Self::ChatHide,
            198 => Self::ChatSearchCommonParticipants,
            199 => Self::ProfileDelete,
            200 => Self::ProfileDeleteTime,
            202 => Self::TranscribeMedia,
            203 => Self::PhotoUrlRefresh,
            204 => Self::GetExternalChatRestrictions,
            208 => Self::StoriesList,
            209 => Self::StoriesListByOwnerId,
            210 => Self::StoriesGetByOwnerId,
            211 => Self::StoriesGetStats,
            212 => Self::StoriesGetDetailedStats,
            213 => Self::StoriesReact,
            214 => Self::StoriesMark,
            215 => Self::StoriesSend,
            216 => Self::NotifStoriesUpdate,
            217 => Self::StoriesEdit,
            218 => Self::StoriesDelete,
            219 => Self::StoriesHistoryGetByOwnerId,
            220 => Self::StoriesGetByStoryId,
            221 => Self::ChatLinksList,
            222 => Self::ChatLinkCreate,
            223 => Self::ChatLinkDelete,
            240 => Self::GetPinnedMessageStates,
            241 => Self::PinnedMessagesGet,
            242 => Self::PinnedMessageUpdate,
            243 => Self::NotifChatMessagePinned,
            256 => Self::OrgInfo,
            257 => Self::ChatReactionsSettingsSet,
            258 => Self::ReactionsSettingsGetByChatId,
            259 => Self::AssetsRemove,
            260 => Self::AssetsMove,
            261 => Self::AssetsListModify,
            272 => Self::FoldersGet,
            273 => Self::FoldersGetById,
            274 => Self::FoldersUpdate,
            275 => Self::FoldersReorder,
            276 => Self::FoldersDelete,
            277 => Self::NotifFolders,
            290 => Self::AuthQrApprove,
            291 => Self::AuthByTrack,
            292 => Self::NotifBanners,
            293 => Self::NotifTranscription,
            294 => Self::AuthCheckCall,
            300 => Self::ChatSuggest,
            301 => Self::AudioPlay,
            302 => Self::BannersGet,
            303 => Self::MsgDelivery,
            304 => Self::SendVote,
            305 => Self::VotersListByAnswer,
            306 => Self::GetPollUpdates,
            307 => Self::ChatCheckEsia,
            308 => Self::EntityOrgInfo,
            309 => Self::TrustedDeviceCreate,
            310 => Self::TrustedDeviceSet,
            other => Self::Unknown(other),
        }
    }
}

impl From<Opcode> for u16 {
    fn from(value: Opcode) -> Self {
        value.as_u16()
    }
}

impl Serialize for Opcode {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u16(self.as_u16())
    }
}

impl<'de> Deserialize<'de> for Opcode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let code = u16::deserialize(deserializer)?;
        Ok(Self::from(code))
    }
}

impl fmt::Display for Opcode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.wire_name() {
            Some(name) => write!(f, "{}({})", name, self.as_u16()),
            None => write!(f, "UNKNOWN({})", self.as_u16()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_opcodes_roundtrip() {
        assert_eq!(Opcode::from(1), Opcode::Ping);
        assert_eq!(Opcode::from(6), Opcode::SessionInit);
        assert_eq!(Opcode::from(17), Opcode::AuthRequest);
        assert_eq!(Opcode::from(18), Opcode::Auth);
        assert_eq!(Opcode::from(19), Opcode::Login);
        assert_eq!(Opcode::from(23), Opcode::AuthConfirm);
        assert_eq!(Opcode::from(64), Opcode::MsgSend);
        assert_eq!(Opcode::from(128), Opcode::NotifMessage);
        assert_eq!(Opcode::from(290), Opcode::AuthQrApprove);
        assert_eq!(Opcode::from(65000), Opcode::Unknown(65000));
        assert_eq!(Opcode::Unknown(65000).as_u16(), 65000);
    }
}
