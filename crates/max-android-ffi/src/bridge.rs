use std::collections::HashMap;
use std::sync::{Arc, Once};
use std::time::Instant;

use max_client::{
    AuthCheckpoint, AuthOutcome, CachedMessage, ClientCache, MaxClient, SendMessageBuilder,
    SqliteStore, Update,
};
use max_core::IntegrityBaseline;
use max_proto::payload::{Message, OutgoingAttach};
use max_proto::Opcode;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::dto::{
    chat_matches_folder, map_chat, map_folder, map_message, map_raw_message, now_millis,
    parse_device_preset, AuthStateDto, ChatDto, ClientOptionsDto, ConnectionStateDto,
    EditHistoryEntryDto, FfiError, FolderDto, FtsSearchHitDto, IntegrityInfoDto, MessageDto,
    UpdateEventDto,
};

static LOG_INIT: Once = Once::new();

#[uniffi::export]
pub fn init_android_logging() {
    LOG_INIT.call_once(|| {
        #[cfg(target_os = "android")]
        {
            use tracing_subscriber::layer::SubscriberExt;
            use tracing_subscriber::util::SubscriberInitExt;

            android_logger::init_once(
                android_logger::Config::default()
                    .with_max_level(log::LevelFilter::Info)
                    .with_tag("MaxRust"),
            );
            if let Ok(android_layer) = tracing_android::layer("MaxRust") {
                let _ = tracing_subscriber::registry()
                    .with(android_layer)
                    .try_init();
            }
        }
    });
}

#[uniffi::export(callback_interface)]
pub trait MaxEventListener: Send + Sync {
    fn on_event(&self, event: UpdateEventDto);
}

#[derive(uniffi::Object)]
pub struct MaxAndroidBridge {
    options: RwLock<ClientOptionsDto>,
    sqlite: RwLock<SqliteStore>,
    client: RwLock<Option<MaxClient>>,
    forwarder: RwLock<Option<JoinHandle<()>>>,
}

#[uniffi::export(async_runtime = "tokio")]
pub async fn create_bridge(options: ClientOptionsDto) -> Result<Arc<MaxAndroidBridge>, FfiError> {
    init_android_logging();
    let sqlite = SqliteStore::open(&options.db_path)
        .await
        .map_err(|e| FfiError::Storage {
            detail: e.to_string(),
        })?;
    Ok(Arc::new(MaxAndroidBridge {
        options: RwLock::new(options),
        sqlite: RwLock::new(sqlite),
        client: RwLock::new(None),
        forwarder: RwLock::new(None),
    }))
}

#[uniffi::export(async_runtime = "tokio")]
impl MaxAndroidBridge {
    pub async fn update_options(&self, options: ClientOptionsDto) {
        *self.options.write().await = options;
    }

    pub async fn has_saved_session(&self) -> Result<bool, FfiError> {
        let sqlite = self.sqlite.read().await.clone();
        let rec = sqlite
            .load_session_async()
            .await
            .map_err(|e| FfiError::Storage {
                detail: e.to_string(),
            })?;
        Ok(rec.and_then(|r| r.login_token).is_some())
    }

    pub async fn import_session_json(&self, json: String) -> Result<(), FfiError> {
        let rec: max_core::SessionRecord =
            serde_json::from_str(&json).map_err(|e| FfiError::InvalidArgument {
                detail: format!("Invalid max.session.json: {e}"),
            })?;
        if rec.login_token.as_deref().unwrap_or("").is_empty() {
            return Err(FfiError::InvalidArgument {
                detail: "Session JSON does not contain a login_token".to_owned(),
            });
        }
        let sqlite = self.sqlite.read().await.clone();
        sqlite
            .save_session_async(&rec)
            .await
            .map_err(|e| FfiError::Storage {
                detail: e.to_string(),
            })?;
        Ok(())
    }

    pub async fn connect(&self, listener: Box<dyn MaxEventListener>) -> Result<(), FfiError> {
        self.stop_existing().await;
        let builder = self.configured_builder().await?;
        let client = builder.connect().await?;
        self.install_client(client, listener).await;
        Ok(())
    }

    pub async fn connect_for_auth(
        &self,
        listener: Box<dyn MaxEventListener>,
    ) -> Result<AuthStateDto, FfiError> {
        self.stop_existing().await;
        let builder = self.configured_builder().await?;
        let client = builder.connect_for_auth().await?;
        let state = match client.auth().checkpoint() {
            Some(AuthCheckpoint::CodeRequested { code_length, .. }) => AuthStateDto::CodeSent {
                code_length: code_length.unwrap_or(6),
                hint_duration_ms: 60_000,
            },
            Some(AuthCheckpoint::AwaitingPassword { hint, email, .. }) => {
                AuthStateDto::NeedsPassword { hint, email }
            }
            Some(AuthCheckpoint::AwaitingRegistration { .. }) => AuthStateDto::NeedsRegistration,
            None => AuthStateDto::ReadyForPhone,
        };
        self.install_client(client, listener).await;
        Ok(state)
    }

    pub async fn request_auth_code(
        &self,
        phone: String,
        resend: bool,
    ) -> Result<AuthStateDto, FfiError> {
        let client = self.require_client().await?;
        let resp = client.auth().request_code(phone, resend).await?;
        Ok(AuthStateDto::CodeSent {
            code_length: if resp.code_length > 0 {
                resp.code_length
            } else {
                6
            },
            hint_duration_ms: resp.alt_action_duration,
        })
    }

    pub async fn verify_auth_code(&self, code: String) -> Result<AuthStateDto, FfiError> {
        let client = self.require_client().await?;
        match client.auth().verify_code(code).await? {
            AuthOutcome::LoggedIn { .. } => {
                client.auth().login(true).await?;
                let (uid, name) = self.read_identity(&client);
                Ok(AuthStateDto::LoggedIn {
                    user_id: uid,
                    display_name: name,
                })
            }
            AuthOutcome::NeedsPassword(ch) => Ok(AuthStateDto::NeedsPassword {
                hint: ch.hint,
                email: ch.email,
            }),
            AuthOutcome::NeedsRegistration { .. } => Ok(AuthStateDto::NeedsRegistration),
        }
    }

    pub async fn verify_auth_password(&self, password: String) -> Result<AuthStateDto, FfiError> {
        let client = self.require_client().await?;
        let _ = client.auth().verify_password(password).await?;
        client.auth().login(true).await?;
        let (uid, name) = self.read_identity(&client);
        Ok(AuthStateDto::LoggedIn {
            user_id: uid,
            display_name: name,
        })
    }

    pub async fn confirm_registration(
        &self,
        first_name: String,
        last_name: Option<String>,
    ) -> Result<AuthStateDto, FfiError> {
        let client = self.require_client().await?;
        let _ = client
            .auth()
            .confirm_registration(first_name, last_name)
            .await?;
        client.auth().login(true).await?;
        let (uid, name) = self.read_identity(&client);
        Ok(AuthStateDto::LoggedIn {
            user_id: uid,
            display_name: name,
        })
    }

    pub async fn disconnect(&self) {
        self.stop_existing().await;
    }

    pub async fn reconnect_now(&self) -> Result<(), FfiError> {
        let client = self.require_client().await?;
        client.reconnect_now();
        Ok(())
    }

    pub async fn ping_ms(&self) -> Result<u64, FfiError> {
        let client = self.require_client().await?;
        let started = Instant::now();
        let _seq = client.ping(Some(true)).await?;
        Ok(started.elapsed().as_millis() as u64)
    }

    pub async fn connection_state(&self) -> ConnectionStateDto {
        let guard = self.client.read().await;
        match guard.as_ref() {
            Some(c) => c.connection_state().into(),
            None => ConnectionStateDto::Disconnected,
        }
    }

    pub async fn my_user_id(&self) -> i64 {
        let guard = self.client.read().await;
        guard
            .as_ref()
            .map(|c| c.cache().read().unwrap().my_id)
            .unwrap_or(0)
    }

    pub async fn my_display_name(&self) -> String {
        let guard = self.client.read().await;
        guard
            .as_ref()
            .map(|c| {
                let cache = c.cache().read().unwrap();
                if !cache.my_name.is_empty() {
                    cache.my_name.clone()
                } else if cache.my_id != 0 {
                    cache.contact_name(cache.my_id)
                } else {
                    "MaxGram".to_owned()
                }
            })
            .unwrap_or_else(|| "MaxGram".to_owned())
    }

    pub async fn list_chats(&self, filter: String, folder_id: Option<String>) -> Vec<ChatDto> {
        let Some(client) = self.client.read().await.clone() else {
            return Vec::new();
        };
        let now_ms = now_millis();
        let now_inst = Instant::now();
        let cache = client.cache().read().unwrap();
        let ids = cache.sorted_chat_ids(&filter);

        let folder_obj = folder_id.as_deref().and_then(|fid| {
            if fid.starts_with("__smart_")
                || matches!(fid, "all" | "unread" | "dialogs" | "groups" | "channels")
            {
                None
            } else {
                cache.folders.iter().find(|f| f.id == fid)
            }
        });

        let mut out = Vec::with_capacity(ids.len());
        for chat_id in ids {
            let Some(chat) = cache.chats.get(&chat_id) else {
                continue;
            };
            let matches = match folder_id.as_deref() {
                None | Some("all") | Some("__smart_all") => true,
                Some("unread") | Some("__smart_unread") => chat.new_messages > 0,
                Some("dialogs") | Some("__smart_dialogs") => chat.chat_type == "DIALOG",
                Some("groups") | Some("__smart_groups") => chat.chat_type == "CHAT",
                Some("channels") | Some("__smart_channels") => chat.chat_type == "CHANNEL",
                Some(_) => folder_obj
                    .map(|f| chat_matches_folder(&cache, chat, f))
                    .unwrap_or(true),
            };
            if matches {
                out.push(map_chat(&cache, chat, now_ms, now_inst));
            }
        }
        out
    }

    pub async fn list_folders(&self) -> Vec<FolderDto> {
        let Some(client) = self.client.read().await.clone() else {
            return Vec::new();
        };
        let cache = client.cache().read().unwrap();
        let mut by_id: HashMap<&str, &max_proto::payload::Folder> = HashMap::new();
        for f in &cache.folders {
            by_id.insert(f.id.as_str(), f);
        }
        let mut out = Vec::with_capacity(cache.folders.len());
        let mut seen = std::collections::HashSet::new();
        for id in &cache.folders_order {
            if let Some(f) = by_id.get(id.as_str()) {
                seen.insert(f.id.as_str());
                out.push(map_folder(&cache, f));
            }
        }
        for f in &cache.folders {
            if !seen.contains(f.id.as_str()) {
                out.push(map_folder(&cache, f));
            }
        }
        out
    }

    pub async fn refresh_folders(&self) -> Result<Vec<FolderDto>, FfiError> {
        let client = self.require_client().await?;
        let sync = client.cache().read().unwrap().folder_sync;
        let _ = client.folders().list(sync).await?;
        Ok(self.list_folders().await)
    }

    pub async fn get_messages_local(
        &self,
        chat_id: i64,
        before_time_ms: Option<i64>,
        limit: i64,
    ) -> Result<Vec<MessageDto>, FfiError> {
        let sqlite = self.sqlite.read().await.clone();
        let mut rows = sqlite
            .list_messages_paginated(chat_id, before_time_ms, limit)
            .await
            .map_err(|e| FfiError::Storage {
                detail: e.to_string(),
            })?;

        let client_opt = self.client.read().await.clone();
        if let Some(client) = client_opt {
            let cache = client.cache().read().unwrap();
            if before_time_ms.is_none() {
                if let Some(mem_list) = cache.messages.get(&chat_id) {
                    for mem in mem_list {
                        let exists = if mem.msg.id != 0 {
                            rows.iter().any(|r| r.msg.id == mem.msg.id)
                        } else if let Some(cid) = mem.msg.cid {
                            rows.iter().any(|r| r.msg.id == 0 && r.msg.cid == Some(cid))
                        } else {
                            false
                        };
                        if !exists {
                            rows.push(mem.clone());
                        }
                    }
                    rows.sort_by(|a, b| {
                        a.msg
                            .time
                            .cmp(&b.msg.time)
                            .then_with(|| a.msg.id.cmp(&b.msg.id))
                            .then_with(|| a.msg.cid.cmp(&b.msg.cid))
                    });
                }
            }
            Ok(rows
                .iter()
                .map(|cm| map_message(&cache, chat_id, cm))
                .collect())
        } else {
            let empty_cache = ClientCache::new();
            Ok(rows
                .iter()
                .map(|cm| map_message(&empty_cache, chat_id, cm))
                .collect())
        }
    }

    pub async fn fetch_chat_history(
        &self,
        chat_id: i64,
        from_ms: i64,
        backward: i32,
    ) -> Result<Vec<MessageDto>, FfiError> {
        let client = self.require_client().await?;
        let resp = client
            .messages()
            .history(chat_id, from_ms, backward, 0)
            .await?;
        let _ = client.contacts().resolve_missing_from_cache().await;
        let cache = client.cache().read().unwrap();
        let mut msgs = resp.messages;
        msgs.sort_by(|a, b| a.time.cmp(&b.time).then_with(|| a.id.cmp(&b.id)));
        Ok(msgs
            .iter()
            .map(|m| map_raw_message(&cache, chat_id, m))
            .collect())
    }

    pub async fn send_text_message(
        &self,
        chat_id: i64,
        text: String,
        reply_to_id: Option<i64>,
        silent: bool,
        schedule_at_ms: Option<i64>,
    ) -> Result<MessageDto, FfiError> {
        let client = self.require_client().await?;
        let mut builder = SendMessageBuilder::new(chat_id).text(text.clone());
        if let Some(rid) = reply_to_id {
            builder = builder.reply_to(rid);
        }
        if silent {
            builder = builder.silent(true);
        }
        if let Some(ts) = schedule_at_ms {
            builder = builder.schedule_at(ts, true);
        }
        let resp = client.messages().send(builder).await?;
        let cache = client.cache().read().unwrap();
        let resolved_chat = if resp.chat_id != 0 {
            resp.chat_id
        } else {
            chat_id
        };
        if let Some(msg) = resp.message {
            Ok(map_raw_message(&cache, resolved_chat, &msg))
        } else {
            Ok(map_message(
                &cache,
                resolved_chat,
                &CachedMessage::sent(Message {
                    text,
                    time: now_millis(),
                    sender: cache.my_id,
                    ..Default::default()
                }),
            ))
        }
    }

    pub async fn edit_message(
        &self,
        chat_id: i64,
        message_id: i64,
        new_text: String,
    ) -> Result<MessageDto, FfiError> {
        let client = self.require_client().await?;
        let resp = client
            .messages()
            .edit(chat_id, message_id, new_text.clone())
            .await?;
        let cache = client.cache().read().unwrap();
        if let Some(msg) = resp.message {
            Ok(map_raw_message(&cache, chat_id, &msg))
        } else {
            Ok(map_message(
                &cache,
                chat_id,
                &CachedMessage::sent(Message {
                    id: message_id,
                    text: new_text,
                    status: Some("EDITED".to_owned()),
                    ..Default::default()
                }),
            ))
        }
    }

    pub async fn delete_messages(
        &self,
        chat_id: i64,
        message_ids: Vec<i64>,
        for_me: bool,
    ) -> Result<(), FfiError> {
        let client = self.require_client().await?;
        let _ = client
            .messages()
            .delete(chat_id, message_ids.clone(), for_me)
            .await?;
        let sqlite = self.sqlite.read().await.clone();
        let _ = sqlite.delete_messages(chat_id, &message_ids).await;
        Ok(())
    }

    pub async fn forward_message(
        &self,
        to_chat_id: i64,
        from_chat_id: i64,
        message_id: i64,
        caption: Option<String>,
        without_author: bool,
    ) -> Result<MessageDto, FfiError> {
        let client = self.require_client().await?;
        let builder = if without_author {
            let source_msg = {
                let cache = client.cache().read().unwrap();
                cache
                    .messages
                    .get(&from_chat_id)
                    .and_then(|list| list.iter().find(|m| m.msg.id == message_id))
                    .map(|cm| cm.msg.clone())
            };
            let msg = match source_msg {
                Some(m) => m,
                None => {
                    let resp = client
                        .messages()
                        .get_by_ids(from_chat_id, vec![message_id])
                        .await?;
                    resp.messages
                        .into_iter()
                        .next()
                        .ok_or_else(|| FfiError::InvalidArgument {
                            detail: "Original message not found".to_owned(),
                        })?
                }
            };
            let combined_text = match (caption.as_deref().map(str::trim).filter(|s| !s.is_empty()), msg.text.trim()) {
                (Some(cap), "") => Some(cap.to_owned()),
                (Some(cap), orig) => Some(format!("{cap}\n{orig}")),
                (None, orig) if !orig.is_empty() => Some(orig.to_owned()),
                _ => None,
            };
            let mut b = SendMessageBuilder::new(to_chat_id);
            if let Some(t) = combined_text {
                b = b.text(t);
            }
            for att in &msg.attaches {
                if let Some(out_att) = convert_attach_for_copy(att) {
                    b = b.attach(out_att);
                }
            }
            b
        } else {
            let mut b = SendMessageBuilder::new(to_chat_id).forward(from_chat_id, message_id);
            if let Some(cap) = caption.filter(|s| !s.trim().is_empty()) {
                b = b.text(cap);
            }
            b
        };

        let resp = client.messages().send(builder).await?;
        let cache = client.cache().read().unwrap();
        let resolved_chat = if resp.chat_id != 0 {
            resp.chat_id
        } else {
            to_chat_id
        };
        let msg = resp.message.unwrap_or_default();
        Ok(map_raw_message(&cache, resolved_chat, &msg))
    }

    pub async fn react_message(
        &self,
        chat_id: i64,
        message_id: i64,
        emoji: String,
    ) -> Result<(), FfiError> {
        let client = self.require_client().await?;
        let _ = client.messages().react(chat_id, message_id, emoji).await?;
        Ok(())
    }

    pub async fn cancel_reaction(&self, chat_id: i64, message_id: i64) -> Result<(), FfiError> {
        let client = self.require_client().await?;
        let _ = client.messages().cancel_reaction(chat_id, message_id).await?;
        Ok(())
    }

    pub async fn mark_read(
        &self,
        chat_id: i64,
        mark_ms: i64,
        message_id: Option<i64>,
    ) -> Result<(), FfiError> {
        let client = self.require_client().await?;
        let _ = client
            .messages()
            .mark_read(chat_id, mark_ms, message_id)
            .await?;
        Ok(())
    }

    pub async fn send_typing(&self, chat_id: i64) -> Result<(), FfiError> {
        let client = self.require_client().await?;
        client.messages().typing(chat_id).await?;
        Ok(())
    }

    pub async fn send_photo(
        &self,
        chat_id: i64,
        filename: String,
        bytes: Vec<u8>,
        caption: Option<String>,
    ) -> Result<MessageDto, FfiError> {
        let client = self.require_client().await?;
        let resp = client
            .media()
            .upload_and_send_photo(chat_id, &filename, bytes, caption)
            .await?;
        let cache = client.cache().read().unwrap();
        let resolved_chat = if resp.chat_id != 0 {
            resp.chat_id
        } else {
            chat_id
        };
        let msg = resp.message.unwrap_or_default();
        Ok(map_raw_message(&cache, resolved_chat, &msg))
    }

    pub async fn send_file(
        &self,
        chat_id: i64,
        filename: String,
        bytes: Vec<u8>,
        caption: Option<String>,
    ) -> Result<MessageDto, FfiError> {
        let client = self.require_client().await?;
        let resp = client
            .media()
            .upload_and_send_file(chat_id, &filename, bytes, caption)
            .await?;
        let cache = client.cache().read().unwrap();
        let resolved_chat = if resp.chat_id != 0 {
            resp.chat_id
        } else {
            chat_id
        };
        let msg = resp.message.unwrap_or_default();
        Ok(map_raw_message(&cache, resolved_chat, &msg))
    }

    pub async fn get_file_download_url(
        &self,
        file_id: i64,
        chat_id: i64,
        message_id: i64,
    ) -> Result<String, FfiError> {
        let client = self.require_client().await?;
        let resp = client
            .media()
            .file_download_url(file_id, chat_id, message_id, None)
            .await?;
        Ok(resp.url)
    }

    pub async fn get_edit_history(
        &self,
        chat_id: i64,
        message_id: i64,
    ) -> Result<Vec<EditHistoryEntryDto>, FfiError> {
        let sqlite = self.sqlite.read().await.clone();
        let entries = sqlite
            .get_edit_history(chat_id, message_id)
            .await
            .map_err(|e| FfiError::Storage {
                detail: e.to_string(),
            })?;
        Ok(entries.into_iter().map(EditHistoryEntryDto::from).collect())
    }

    pub async fn search_local_fts(
        &self,
        query: String,
        chat_id: Option<i64>,
        limit: i64,
    ) -> Result<Vec<FtsSearchHitDto>, FfiError> {
        let sqlite = self.sqlite.read().await.clone();
        let hits = sqlite
            .search_messages_fts(&query, chat_id, limit)
            .await
            .map_err(|e| FfiError::Storage {
                detail: e.to_string(),
            })?;
        let client_opt = self.client.read().await.clone();
        if let Some(client) = client_opt {
            let cache = client.cache().read().unwrap();
            Ok(hits
                .into_iter()
                .map(|h| FtsSearchHitDto::from_hit(h, &cache))
                .collect())
        } else {
            let empty = ClientCache::new();
            Ok(hits
                .into_iter()
                .map(|h| FtsSearchHitDto::from_hit(h, &empty))
                .collect())
        }
    }

    pub async fn extract_and_save_integrity_from_apk(
        &self,
        apk_path: String,
        version: String,
    ) -> Result<IntegrityInfoDto, FfiError> {
        let abi = "arm64-v8a".to_owned();
        let path_clone = apk_path.clone();
        let abi_clone = abi.clone();
        let baseline = tokio::task::spawn_blocking(move || {
            IntegrityBaseline::from_apk(&path_clone, &abi_clone)
        })
        .await
        .map_err(|e| FfiError::Internal {
            detail: format!("APK parse task failed: {e}"),
        })?
        .map_err(|e| FfiError::InvalidArgument {
            detail: format!("Failed to extract APK integrity: {e}"),
        })?;

        let sqlite = self.sqlite.read().await.clone();
        sqlite
            .save_integrity_baseline(&version, &abi, &baseline)
            .await
            .map_err(|e| FfiError::Storage {
                detail: e.to_string(),
            })?;

        Ok(IntegrityInfoDto::from_baseline(version, abi, &baseline))
    }

    pub async fn get_active_integrity_info(&self) -> Result<Option<IntegrityInfoDto>, FfiError> {
        let sqlite = self.sqlite.read().await.clone();
        let custom = sqlite
            .load_latest_integrity_baseline("arm64-v8a")
            .await
            .map_err(|e| FfiError::Storage {
                detail: e.to_string(),
            })?;
        Ok(custom.map(|(version, b)| {
            IntegrityInfoDto::from_baseline(version, "arm64-v8a".to_owned(), &b)
        }))
    }

    pub async fn raw_rpc_json(&self, opcode: u16, json_body: String) -> Result<String, FfiError> {
        let client = self.require_client().await?;
        let body_str = if json_body.trim().is_empty() {
            "{}"
        } else {
            json_body.as_str()
        };
        let req_val: rmpv::Value =
            serde_json::from_str(body_str).map_err(|e| FfiError::InvalidArgument {
                detail: format!("Invalid JSON body: {e}"),
            })?;
        let resp_val: rmpv::Value = client.raw_rpc(Opcode::from(opcode), &req_val).await?;
        serde_json::to_string_pretty(&resp_val).map_err(|e| FfiError::Internal {
            detail: format!("JSON encode error: {e}"),
        })
    }

    pub async fn logout(&self) -> Result<(), FfiError> {
        if let Some(client) = self.client.read().await.clone() {
            let _ = client.sessions().logout().await;
        }
        self.stop_existing().await;
        let sqlite = self.sqlite.read().await.clone();
        if let Ok(Some(mut rec)) = sqlite.load_session_async().await {
            rec.login_token = None;
            rec.auth_checkpoint = None;
            let _ = sqlite.save_session_async(&rec).await;
        }
        Ok(())
    }
}

impl MaxAndroidBridge {
    async fn configured_builder(&self) -> Result<max_client::MaxClientBuilder, FfiError> {
        let opts = self.options.read().await.clone();
        let sqlite = self.sqlite.read().await.clone();
        let mut builder = MaxClient::builder()
            .sqlite_store(sqlite.clone())
            .device_preset(parse_device_preset(&opts.device_preset))
            .preserve_deleted_messages(opts.preserve_deleted_messages);

        if let Some(proxy) = opts.proxy_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            builder = builder.proxy_url(proxy)?;
        }

        if let Ok(Some((ver, baseline))) = sqlite.load_latest_integrity_baseline("arm64-v8a").await {
            info!(version = %ver, "using custom integrity baseline from SQLite");
            builder = builder.integrity(baseline);
        }

        Ok(builder)
    }

    async fn require_client(&self) -> Result<MaxClient, FfiError> {
        self.client
            .read()
            .await
            .clone()
            .ok_or_else(|| FfiError::NotConnected {
                detail: "Client is not initialized".to_owned(),
            })
    }

    async fn stop_existing(&self) {
        if let Some(handle) = self.forwarder.write().await.take() {
            handle.abort();
        }
        if let Some(old) = self.client.write().await.take() {
            old.shutdown().await;
        }
    }

    fn read_identity(&self, client: &MaxClient) -> (i64, String) {
        let cache = client.cache().read().unwrap();
        let name = if !cache.my_name.is_empty() {
            cache.my_name.clone()
        } else if cache.my_id != 0 {
            cache.contact_name(cache.my_id)
        } else {
            "MaxGram".to_owned()
        };
        (cache.my_id, name)
    }

    async fn install_client(&self, client: MaxClient, listener: Box<dyn MaxEventListener>) {
        let mut rx = client.subscribe();
        let client_for_loop = client.clone();
        let preserve = self.options.read().await.preserve_deleted_messages;
        let sqlite = self.sqlite.read().await.clone();

        let handle = tokio::spawn(async move {
            let listener: Arc<dyn MaxEventListener> = Arc::from(listener);
            loop {
                match rx.recv().await {
                    Ok(update) => match update {
                        Update::ConnectionState(state) => {
                            listener.on_event(UpdateEventDto::ConnectionChanged {
                                state: state.into(),
                            });
                        }
                        Update::LoggedIn(_) => {
                            let (uid, name) = {
                                let cache = client_for_loop.cache().read().unwrap();
                                let n = if !cache.my_name.is_empty() {
                                    cache.my_name.clone()
                                } else {
                                    cache.contact_name(cache.my_id)
                                };
                                (cache.my_id, n)
                            };
                            listener.on_event(UpdateEventDto::LoggedIn {
                                user_id: uid,
                                display_name: name,
                            });
                            let c_bg = client_for_loop.clone();
                            let l_bg = Arc::clone(&listener);
                            let s_bg = sqlite.clone();
                            tokio::spawn(async move {
                                let _ = c_bg.contacts().resolve_missing_from_cache().await;
                                let sync = c_bg.cache().read().unwrap().folder_sync;
                                if let Ok(f_resp) = c_bg.folders().list(sync).await {
                                    let _ = s_bg
                                        .save_folders(
                                            f_resp.folder_sync,
                                            &f_resp.folders,
                                            &f_resp.folders_order,
                                        )
                                        .await;
                                    l_bg.on_event(UpdateEventDto::FoldersUpdated);
                                }
                            });
                        }
                        Update::NewMessage(notif) => {
                            let msg_dto = {
                                let cache = client_for_loop.cache().read().unwrap();
                                map_raw_message(&cache, notif.chat_id, &notif.message)
                            };
                            listener.on_event(UpdateEventDto::NewMessage {
                                chat_id: notif.chat_id,
                                message: msg_dto,
                                is_silent: notif.invisible,
                            });
                            let c_bg = client_for_loop.clone();
                            tokio::spawn(async move {
                                let _ = c_bg.contacts().resolve_missing_from_cache().await;
                            });
                        }
                        Update::MessageEdited { chat_id, message } => {
                            let msg_dto = {
                                let cache = client_for_loop.cache().read().unwrap();
                                map_raw_message(&cache, chat_id, &message)
                            };
                            listener.on_event(UpdateEventDto::MessageEdited {
                                chat_id,
                                message: msg_dto,
                            });
                        }
                        Update::MessagesDeleted(del) => {
                            listener.on_event(UpdateEventDto::MessagesDeleted {
                                chat_id: del.chat_id,
                                message_ids: del.message_ids,
                                preserved: preserve,
                            });
                        }
                        Update::Typing(t) => {
                            let label = client_for_loop
                                .cache()
                                .read()
                                .unwrap()
                                .typing_label(t.chat_id, Instant::now());
                            listener.on_event(UpdateEventDto::Typing {
                                chat_id: t.chat_id,
                                user_id: t.user_id,
                                label,
                            });
                        }
                        Update::ChatUpdated(chat) => {
                            listener.on_event(UpdateEventDto::ChatUpdated { chat_id: chat.id });
                        }
                        Update::ReadMark(mark) => {
                            listener.on_event(UpdateEventDto::ReadMark {
                                chat_id: mark.chat_id,
                                user_id: mark.user_id,
                                mark_ms: mark.mark,
                                unread_count: mark.unread,
                            });
                        }
                        Update::ReactionsChanged(r) => {
                            listener.on_event(UpdateEventDto::ReactionsChanged {
                                chat_id: r.chat_id,
                                message_id: r.message_id,
                            });
                        }
                        Update::YouReacted(r) => {
                            listener.on_event(UpdateEventDto::ReactionsChanged {
                                chat_id: r.chat_id,
                                message_id: r.message_id,
                            });
                        }
                        Update::FoldersUpdated(f) => {
                            let _ = sqlite
                                .save_folders(f.folder_sync, &f.folders, &f.folders_order)
                                .await;
                            listener.on_event(UpdateEventDto::FoldersUpdated);
                        }
                        Update::Presence(p) => {
                            let online = p.presence.is_online(now_millis());
                            listener.on_event(UpdateEventDto::PresenceUpdated {
                                user_id: p.user_id,
                                is_online: online,
                            });
                        }
                        Update::SessionExpired => {
                            listener.on_event(UpdateEventDto::SessionExpired);
                        }
                        Update::Error { error, .. } => {
                            listener.on_event(UpdateEventDto::Error { message: error });
                        }
                        _ => {}
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        warn!(skipped, "event listener lagged");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        *self.client.write().await = Some(client);
        *self.forwarder.write().await = Some(handle);
    }
}

fn convert_attach_for_copy(att: &max_proto::payload::MessageAttach) -> Option<OutgoingAttach> {
    match att.attach_type.as_str() {
        "PHOTO" => att.token.clone().map(OutgoingAttach::photo),
        "FILE" => Some(OutgoingAttach::file(att.file_id, att.token.clone())),
        "AUDIO" => Some(OutgoingAttach::audio(
            att.audio_id,
            att.token.clone(),
            None,
            att.duration,
        )),
        "VIDEO" => Some(OutgoingAttach::video(
            att.video_id,
            att.token.clone(),
            att.duration,
            None,
        )),
        "STICKER" => att.sticker_id.map(OutgoingAttach::sticker),
        _ => None,
    }
}
