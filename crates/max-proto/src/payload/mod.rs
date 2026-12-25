pub mod auth;
pub mod error;
pub mod messaging;
pub mod session;
pub mod social;
pub mod social_ext;
pub mod types;

pub use auth::{
    merge_login2_if_same_connection, needs_login2, AuthCheckCodeRequest, AuthCheckEmailRequest,
    AuthCheckEmailResponse, AuthCheckPasswordRequest, AuthCheckPasswordResponse,
    AuthConfirmRequest, AuthConfirmResponse, AuthCreateTrackRequest, AuthCreateTrackResponse,
    AuthLoginCheckPasswordRequest, AuthLoginCheckPasswordResponse, AuthLoginProfileDeleteRequest,
    AuthLoginProfileDeleteResponse, AuthRegisterWithAvatarRequest, AuthRequest,
    AuthRequestResponse, AuthRequestType, AuthResponse, AuthSetTwoFaRequest, AuthTrackRequest,
    AuthTrackResponse, AuthTwoFaDetailsRequest, AuthTwoFaDetailsResponse, AuthTwoFaPasswordInfo,
    AuthValidateHintRequest, AuthValidatePasswordRequest, AuthVerifyEmailRequest,
    AuthVerifyEmailResponse, CallTrackId, LoginExperiments, LoginRequest, PasswordChallenge,
    PresetAvatarsResponse, SetProfilePhotoRequest, TokenAttr, TwoFaCapability,
};
pub use error::{ApiErrorKind, TamError};
pub use messaging::{
    ChatHistoryRequest, ChatHistoryResponse, ChatMarkRequest, ChatMarkResponse, ContactInfoRequest,
    ContactInfoResponse, GetLastMentionsResponse, LinkInfoRequest, LinkInfoResponse, LoginResponse,
    MsgDeleteRequest, MsgDeleteResponse, MsgEditRequest, MsgEditResponse, MsgGetRequest,
    MsgGetResponse, MsgSendCallbackRequest, MsgSendCallbackResponse, MsgSendRequest,
    MsgSendResponse, MsgTypingRequest, NotifAttach, NotifCallbackAnswer, NotifChat, NotifMark,
    NotifMessage, NotifMessageAck, NotifMsgDelayed, NotifMsgDelete, NotifMsgDeleteRange,
    NotifTyping, OutgoingMessage, OutgoingMessageLink,
};
pub use session::{
    DevicePreset, PingRequest, SessionInitRequest, SessionInitResponse, UserAgent,
    LEGACY_MOBILE_VERSIONS, MAX_APP_VERSION, MAX_BUILD_NUMBER,
};
pub use social::{
    AudioPlayRequest, AudioPlayResponse, AuthQrApproveRequest, BotCommand, BotInfoRequest,
    BotInfoResponse, ChatBotCommandsRequest, ChatBotCommandsResponse, ChatCheckLinkRequest,
    ChatCheckLinkType, ChatClearRequest, ChatDeleteRequest, ChatHideRequest, ChatIdRef,
    ChatInfoRequest, ChatInfoResponse, ChatJoinRequest, ChatJoinResponse, ChatLeaveRequest,
    ChatMediaRequest, ChatMediaResponse, ChatMembersRequest, ChatMembersResponse,
    ChatMembersUpdateRequest, ChatMembersUpdateResponse, ChatPersonalConfigRequest,
    ChatPinSetVisibilityRequest, ChatReactionsSettings, ChatReactionsSettingsSetRequest,
    ChatReactionsSettingsSetResponse, ChatSearchRequest, ChatSearchResponse, ChatSubscribeRequest,
    ChatSuggestRequest, ChatSuggestResponse, ChatUpdateRequest, ChatUpdateResponse,
    ChatsListRequest, ChatsListResponse, CommentInfoUpdate, CommentsInfo, ComplainRequest,
    ComplainType, ContactInfoByPhoneRequest, ContactInfoByPhoneResponse, ContactListRequest,
    ContactListResponse, ContactPresenceRequest, ContactPresenceResponse, ContactUpdateRequest,
    ContactUpdateResponse, ContactsSyncRequest, ContactsSyncResponse, DetailedReactionEntry,
    EmptyRequest, FileDownloadRequest, FileDownloadResponse, FileUploadInfo, FileUploadRequest,
    FileUploadResponse, FoldersGetByIdRequest, FoldersGetRequest, FoldersGetResponse,
    GetCommentsUpdatesRequest, GetCommentsUpdatesResponse, GetPinnedMessageStatesRequest,
    GetPinnedMessageStatesResponse, GetPollUpdatesRequest, GetPollUpdatesResponse, MemberTarget,
    MsgCancelReactionRequest, MsgDeleteRangeRequest, MsgDeleteRangeResponse, MsgDeleteUserRequest,
    MsgGetDetailedReactionsRequest, MsgGetDetailedReactionsResponse, MsgGetReactionsRequest,
    MsgGetReactionsResponse, MsgReactionRequest, MsgReactionResponse, MsgSearchRequest,
    MsgSearchResponse, MsgSharePreviewRequest, MsgSharePreviewResponse, NotifContact, NotifFolders,
    NotifMsgReactionsChanged, NotifMsgYouReacted, NotifPresence, NotifProfile, PhotoUploadRequest,
    PhotoUploadResponse, PinnedAction, PinnedMessageUpdateRequest, PinnedMessageUpdateV2Request,
    PinnedMessagesGetRequest, PinnedMessagesGetResponse, PinnedMessagesState,
    PinnedMessagesStateEnvelope, PollQuery, PollVoter, ProfileUpdateRequest, ProfileUpdateResponse,
    PublicSearchRequest, PublicSearchResponse, PublicSearchResult, SearchMessageResult,
    SendVoteRequest, SendVoteResponse, SessionsInfoResponse, SyncAddressBookRequest,
    SyncAddressBookResponse, VideoPlayRequest, VideoPlayResponse, VotersListByAnswerRequest,
    VotersListByAnswerResponse,
};
pub use social_ext::{
    is_valid_https_webapp_url, merge_config_category, opcode_audit_status, AccountSettingsPatch,
    AssetsAddRequest, AssetsGetByIdsRequest, AssetsGetRequest, AssetsGetResponse,
    AssetsListModifyRequest, AssetsModifyResponse, AssetsMoveRequest, AssetsRemoveRequest,
    AssetsSyncRequest, AssetsSyncResponse, BannerItem, BannersGetRequest, BannersGetResponse,
    CallHistoryClearRequest, CallHistoryEntry, CallHistorySyncRequest, CallHistorySyncResponse,
    ChatAdminMembersUpdateRequest, ChatAdminPermission, ChatComplainRequest, ChatLink,
    ChatLinkCreateRequest, ChatLinkCreateResponse, ChatLinkDeleteRequest, ChatLinksListRequest,
    ChatLinksListResponse, ChatLivestreamInfoRequest, ChatLivestreamInfoResponse,
    CommentThreadHistoryRequest, CommonParticipantsRequest, CommonParticipantsResponse,
    ComplaintReasonsRequest, ComplaintReasonsResponse, ComplaintRequest, ConfigCategory,
    ConfigUpdateRequest, ContactPhotosRequest, ContactPhotosResponse, CreateChatControlAttach,
    CreateChatInnerMessage, CreateChatRequest, EntityOrgChatIdRef, EntityOrgIdWrapper,
    EntityOrgInfoRequest, EntityOrgInfoResponse, ExternalCallbackRequest, FoldersDeleteRequest,
    FoldersReorderRequest, FoldersUpdateRequest, FoldersUpdateResponse, JoinRequestsUpdateRequest,
    LiveStreamInfo, LocationPoint, LocationStopRequest, LottieAsset, MessageStatCounters,
    MsgGetStatRequest, MsgGetStatResponse, NotifAssetsUpdate, NotifBanners, NotifCallHistory,
    NotifCallStart, NotifConfig, NotifLocation, NotifLocationRequest, NotifStoriesUpdate,
    NotifTranscription, OpcodeSupportStatus, OrgInfoRequest, OrgInfoResponse, OrganizationId,
    OrganizationInfo, OwnerStoriesRequest, OwnerStoryRequest, PeerStories, PhoneWebappShareRequest,
    PhoneWebappShareResponse, PhotoUrlRefreshResponse, RemoveContactPhotoRequest,
    StickerCreateRequest, StickerCreateResponse, StickerInfo, StickerSet, StickerSuggestRequest,
    StickerSuggestResponse, StickerUploadInfo, StickerUploadRequest, StickerUploadResponse,
    StoriesBatchRequest, StoriesBatchResponse, StoriesByOwnersRequest, StoriesByOwnersResponse,
    StoriesDeleteRequest, StoriesEditRequest, StoriesGetByStoryIdRequest,
    StoriesGetByStoryIdResponse, StoriesGetDetailedStatsRequest, StoriesGetDetailedStatsResponse,
    StoriesGetStatsRequest, StoriesGetStatsResponse, StoriesHistoryRequest,
    StoriesListByOwnerIdRequest, StoriesListRequest, StoriesListResponse, StoriesMarkRequest,
    StoriesReactRequest, StoriesSendRequest, StoriesSendResponse, Story, StoryCoordinates,
    StoryDraft, StoryFeed, StoryLayer, StoryLink, StoryOwner, StoryOwnerKind, StoryReaction,
    StorySettings, StoryStats, StoryTtl, TranscribeMediaRequest, TranscribeMediaResponse,
    TranscriptionStatus, VersionCatalog, VersionCatalogEntry, VideoChatCreateJoinLinkRequest,
    VideoChatCreateJoinLinkResponse, VideoChatHangupRequest, VideoChatHistoryRequest,
    VideoChatHistoryResponse, VideoChatJoinRequest, VideoChatMember, VideoChatMembersRequest,
    VideoChatMembersResponse, VideoChatStartActiveRequest, VideoChatStartRequest,
    VideoChatStartResponse, VideoUploadInfo, VideoUploadRequest, VideoUploadResponse,
    WebAppInitDataRequest, WebAppInitDataResponse, DEFAULT_COMMON_CHATS_COUNT,
    LIVESTREAM_INFO_BATCH_SIZE,
};
pub use types::{
    Chat, ChatMember, Contact, ContactName, DelayedAttributes, Folder, FolderFilter, FolderOption,
    Message, MessageAttach, MessageElement, MessageLink, MessageReactionInfo, OutgoingAttach,
    Presence, Profile, Reaction, ReactionCounter, SessionInfo,
};
