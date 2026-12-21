use std::time::Duration;

use max_proto::payload::{
    Chat, LoginResponse, NotifAssetsUpdate, NotifAttach, NotifBanners, NotifCallHistory,
    NotifCallStart, NotifCallbackAnswer, NotifConfig, NotifContact, NotifFolders, NotifLocation,
    NotifLocationRequest, NotifMark, NotifMessage, NotifMsgDelayed, NotifMsgDelete,
    NotifMsgDeleteRange, NotifMsgReactionsChanged, NotifMsgYouReacted, NotifPresence, NotifProfile,
    NotifStoriesUpdate, NotifTranscription, NotifTyping, PinnedMessagesState, TamError,
};
use max_proto::Opcode;
use serde::Serialize;

/// Live connection state of the `MaxClient` transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting { delay: Duration, reason: String },
    Disconnected,
}

/// High-level update stream delivered via `MaxClient::subscribe()`.
#[non_exhaustive]
#[derive(Debug, Clone, Serialize)]
pub enum Update {
    ConnectionState(ConnectionState),
    LoggedIn(Box<LoginResponse>),
    NewMessage(Box<NotifMessage>),
    MessageEdited {
        chat_id: i64,
        message: Box<max_proto::payload::Message>,
    },
    MessagesDeleted(NotifMsgDelete),
    MessagesDeletedRange(Box<NotifMsgDeleteRange>),
    AttachUpdated(NotifAttach),
    PinnedMessagesUpdated {
        state: PinnedMessagesState,
        needs_resync: bool,
    },
    AssetsUpdated(Box<NotifAssetsUpdate>),
    ContactUpdated(Box<NotifContact>),
    ContactSortUpdated,
    Typing(NotifTyping),
    ReadMark(NotifMark),
    ChatUpdated(Box<Chat>),
    Presence(NotifPresence),
    ReactionsChanged(NotifMsgReactionsChanged),
    YouReacted(NotifMsgYouReacted),
    FoldersUpdated(NotifFolders),
    ProfileUpdated(Box<NotifProfile>),
    StoriesUpdated(NotifStoriesUpdate),
    IncomingCall(Box<NotifCallStart>),
    CallHistoryUpdated(NotifCallHistory),
    CallbackAnswer(NotifCallbackAnswer),
    DelayedMessageUpdated(Box<NotifMsgDelayed>),
    TranscriptionUpdated(NotifTranscription),
    BannersUpdated(NotifBanners),
    ConfigUpdated(NotifConfig),
    LocationUpdated(NotifLocation),
    LocationRequested(NotifLocationRequest),
    OutboxConfirmed {
        chat_id: i64,
        cid: i64,
        message: Box<max_proto::payload::Message>,
    },
    OutboxFailed {
        chat_id: i64,
        cid: i64,
        reason: String,
        permanent: bool,
    },
    SessionExpired,
    StorageError {
        operation: String,
        error: String,
    },
    Error {
        opcode: Option<Opcode>,
        error: String,
        api_error: Option<TamError>,
    },
}
