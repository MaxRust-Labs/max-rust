pub mod api;
pub mod cache;
pub mod call_runtime;
pub mod client_state;
pub mod comments;
pub mod config;
pub mod dx;
#[cfg(feature = "e2ee")]
pub mod e2ee;
#[cfg(feature = "e2ee")]
pub mod e2ee_v2;
pub mod error;
pub mod media_cache;
pub mod media_pipeline;
pub mod outbox;
pub mod runtime;
pub mod storage_ext;
pub mod store;
pub mod text_tools;
pub mod transport;
pub mod update;

pub use api::auth::{AuthApi, AuthOutcome};
pub use api::bots::{
    parse_bot_command, strip_leading_bot_mention, verify_init_data, BotsApi, ButtonIntent,
    InitDataClaims, InitDataError, InlineButton, InlineKeyboard, NotReadyRetryPolicy,
    ParsedBotCommand, MAX_BOT_START_PAYLOAD_LEN,
};
pub use api::calls::{CallMediaEngine, CallsApi};
pub use api::calls_signaling::{
    decode_vcp, CallRole, InboundCallsResponse, MediaSettings, OkTokenResponse, OkcdnConfig,
    VcpDecoded, Ws2Incoming, Ws2SignalingMachine, Ws2SignalingState, MAX_VCP_DECOMPRESSED_LEN,
};
pub use api::chats::{ChatsApi, CommonChatsResult, SearchLimits};
pub use api::contacts::ContactsApi;
pub use api::folders::FoldersApi;
pub use api::media::{
    compute_thumbhash_preview, compute_wave, select_video_url, validate_voice_input, MediaApi,
};
#[cfg(feature = "media")]
pub use api::media::{
    AlbumDraft, AlbumPhotoItem, TransferLimits, TransferProgress, UploadRetryPolicy,
    VideoDownloadTarget,
};
pub use api::messages::{MessagesApi, SendMessageBuilder};
pub use api::polls::PollsApi;
pub use api::sessions::SessionsApi;
pub use api::stickers::{decode_lottie_bytes, StickersApi};
pub use api::stories::StoriesApi;
pub use api::MaxClient;
pub use cache::{
    is_terminal_call_state, CachedMessage, CallLifecycleState, ClientCache, ClientCacheSnapshot,
    SendStatus, TranscriptionEntry, TypingEntry,
};
pub use call_runtime::{
    AudioFrame, AudioSink, AudioSource, CallBoxFuture, CallEvent, CallEvents, CallHandle,
    CallRuntimeState, CalloutMode, CalloutStatus, EncodedAudioFrame, EncodedAudioSink,
    EncodedAudioSource, HoldMicRestoreState, IncomingGroupCallSummary, MultiDeviceCallTracker,
    NullCallHandle, RelayOnlyPolicy, RelayTransportFactory, SessionJoinOutcome, TurnProxyRelay,
    TurnTransport, TurnUri, VideoFrame, VideoSink, VideoSource,
};
pub use client_state::{
    build_fts5_prefix_query, chunk_ids_for_hydration, should_confirm_remote_delete,
    should_rank_fts5_query, ChatScrollMemory, DraftKey, DraftRecord, DraftStore, GhostReadEntry,
    GhostReadStore, ImplicitRevealAction, MessageRanges, PrivacyReadPolicy, ReadGateDecision,
    ScrollAnchor, TimeRange, FTS_HYDRATE_CHUNK_SIZE, HISTORY_SETTLE_WINDOW_MS, MIN_RANKED_TERM_LEN,
};
pub use comments::{CommentKey, CommentMutationResult, CommentRecord, CommentThreadStore};
pub use config::{ClientConfig, MaxClientBuilder, ResourceProfile};
pub use dx::{
    clamp_reactions_first_page_size, AccountManager, AccountSlot, AutoSleep, FrameClass,
    InterceptorRegistry, IterBuffer, NoRetries, PingReservedRateLimiter, RetryPolicy, SdkTelemetry,
    SendWindowSignal, Standby, StanzaInterceptor, TelemetrySnapshot,
    DEFAULT_REACTIONS_FIRST_PAGE_SIZE,
};
pub use error::ClientError;
pub use media_cache::{
    deterministic_cache_key, validate_resume_response, CacheCategory, CacheCommitOutcome,
    CacheJanitor, CallSoundEntry, CallSoundManifest, KeepOutcome, LinkPreviewLimits,
    LocalDiskObjectStore, MediaCache, MediaCacheConfig, ObjectStore, StoreBoxFuture,
    CALL_SOUND_KEYS,
};
pub use media_pipeline::{
    adaptive_transfer_timeout, ogg_crc32, parse_upload_response_json, patch_ogg_page_crc,
    repair_latin1_mojibake, sanitize_disk_filename, sanitize_header_param,
    sanitize_mp4_edts_to_free, validate_ogg_opus_voice, AttachReadyTracker, CleanupReport,
    FdOpeningPolicy, MediaFileHandle, MonotonicProgressThrottle, ParsedUploadToken, RangeChunk,
    RangeUploadPlan, UploadsCleanupScheduler, ValidatedOpusVoice,
};
pub use outbox::{
    classify_send_backpressure, BlastDeadLetter, BlastQueue, NewChatRateLimiter,
    NewChatWindowLimits, OutboxDagNode, OutboxDagQueue, OutboxJobKind, OutboxJobState, OutboxScope,
    OutboxSnapshot, ScheduledSendItem, ScheduledSendQueue, SendBackpressureKind, TerminalOutcome,
};
pub use storage_ext::{
    atomic_replace_db_file, check_db_copy_space, check_session_stopped_for_transfer,
    validate_archive_entry_path, verify_state_store_contract, CryptoStore, KdfParams, MediaStore,
    MemoryDomainStore, StateStore, StorageSpaceStatus, TransferGuardError, DB_COPY_RESERVE_BYTES,
};
#[cfg(feature = "e2ee")]
pub use storage_ext::{EncryptedStoreBlob, StoreCipher};
pub use store::{MemoryStore, SessionRecord, SessionStore, StoreError};
pub use text_tools::{
    escape_html, format_mention, parse_html, parse_markdown, parse_vcard, validate_album_size,
    validate_bot_commands_count, validate_chat_title, validate_message_text,
    validate_start_payload, EntityKind, EventKind, FormattedEntity, ParsedFormattedText,
    ParsedVCard, MAX_ALBUM_ITEMS, MAX_BOT_COMMANDS, MAX_MESSAGE_TEXT_CHARS,
    MAX_START_PAYLOAD_CHARS, MAX_TITLE_CHARS, MSG_EDIT_ATTACHMENTS_FIELD, MSG_SEND_ATTACHES_FIELD,
};
pub use transport::{BoxedTransport, NativeTlsConnector, TransportConnector};
pub use update::{ConnectionState, Update};

#[cfg(feature = "webrtc")]
pub use api::calls::webrtc_engine::WebRtcCallSession;
#[cfg(feature = "media-encode")]
pub use api::media::{
    encode_video_circle_mp4, encode_voice_opus, EncodedVideoCircle, EncodedVoice,
};
#[cfg(feature = "e2ee")]
pub use e2ee::{E2eeEnvelope, E2eeManager};
#[cfg(feature = "e2ee")]
pub use e2ee_v2::{
    compute_sas_code, decrypt_attachment_chunk, encrypt_attachment_chunk, OfferBinding,
    PeerIdentityPin, PqHybridMode, RatchetEnvelope, RatchetSession, SFrameCipher, E2EE_V2_VERSION,
    MAX_ADVANCE, MAX_SKIP,
};
#[cfg(feature = "proxy")]
pub use max_transport_native::ProxyConfig;
#[cfg(feature = "json-store")]
pub use store::JsonFileStore;
#[cfg(feature = "sqlite")]
pub use store::{
    FtsSearchHit, MessageCursor, MessageEditEntry, OutboxItem, OutboxStatus, SqliteStore,
};

pub use max_core::{self, AuthCheckpoint, IntegrityBaseline};
pub use max_proto::{
    self,
    payload::{DevicePreset, OutgoingAttach, UserAgent, MAX_APP_VERSION, MAX_BUILD_NUMBER},
    Opcode,
};
