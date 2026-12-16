mod state;
mod tui;

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;

use clap::{Parser, Subcommand};
use max_client::{
    AuthCheckpoint, AuthOutcome, E2eeManager, JsonFileStore, MaxClient, MaxClientBuilder,
    SendMessageBuilder, SessionStore, SqliteStore,
};
use max_core::{Clock, SystemClock};
use max_proto::payload::{
    AuthSetTwoFaRequest, ChatLinkCreateRequest, FolderFilter, FolderOption, FoldersUpdateRequest,
};
use max_transport_native::{Endpoint, DEFAULT_HOST, DEFAULT_PORT};
use std::time::Duration;
use tracing_subscriber::EnvFilter;

use crate::tui::ui::{format_hhmm, format_short_time, truncate_to_width};
use crate::tui::TuiOptions;

#[derive(Debug, Parser)]
#[command(name = "max-cli", about = "MAX primary-device mobile client CLI & TUI")]
struct Cli {
    /// Target API host
    #[arg(long, default_value = DEFAULT_HOST)]
    host: String,

    /// Target API port
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,

    /// Path to persistent session/checkpoint JSON file
    #[arg(long, default_value = "max.session.json")]
    session_file: PathBuf,

    /// Optional path to MAX.apk to derive integrity hashes dynamically (defaults to built-in 26.45.0 hashes)
    #[arg(long)]
    apk: Option<PathBuf>,

    /// Optional outbound proxy URL (e.g. socks5://127.0.0.1:1080 or http://127.0.0.1:8080)
    #[arg(long)]
    proxy: Option<String>,

    /// Optional fallback endpoints as host:port (repeatable)
    #[arg(long = "fallback")]
    fallbacks: Vec<String>,

    /// Optional SQLite database path (uses async sqlx SqliteStore instead of JSON session file)
    #[arg(long)]
    sqlite: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Connect over TLS, run SESSION_INIT (6) and PING (1), and print server response.
    Probe,
    /// Interactive primary-device auth (SMS code request -> verify -> optional register -> LOGIN).
    Auth {
        /// Phone number in E.164 format, e.g. +79990001122
        #[arg(long)]
        phone: Option<String>,
        /// Resend verification code instead of starting fresh
        #[arg(long, default_value_t = false)]
        resend: bool,
    },
    /// Connect and send LOGIN (19) using an already stored login token.
    Login,
    /// Launch interactive terminal TUI messenger.
    #[command(visible_alias = "chat")]
    Tui {
        /// Enable mouse click and scroll wheel support (off by default to keep native terminal text selection)
        #[arg(long, default_value_t = false)]
        mouse: bool,
        /// Write tracing logs to a file instead of disabling logging in TUI mode
        #[arg(long)]
        log_file: Option<PathBuf>,
        /// Disable sending MSG_TYPING indicators while composing messages
        #[arg(long, default_value_t = false)]
        no_typing: bool,
    },
    /// List chats with resolved contact names, unread counters, and last message previews.
    Chats,
    /// Print recent messages for a chat (--chat 0 targets Saved Messages).
    History {
        /// Target chat ID (0 = Saved Messages / Избранное)
        #[arg(long)]
        chat: i64,
        /// Number of recent messages to fetch
        #[arg(long, default_value_t = 20)]
        limit: i32,
    },
    /// Send a single text message from the command line (--chat 0 targets Saved Messages).
    Send {
        /// Target chat ID (0 = Saved Messages / Избранное)
        #[arg(long)]
        chat: i64,
        /// Text content of the message
        #[arg(long)]
        text: String,
        /// Optional message ID to reply to
        #[arg(long)]
        reply_to: Option<i64>,
        /// Send silently without push/sound notification (`notify = false`)
        #[arg(long, default_value_t = false)]
        silent: bool,
        /// Schedule delivery at Unix timestamp in milliseconds (`delayedAttributes.timeToFire`)
        #[arg(long)]
        schedule: Option<i64>,
        /// Do not notify sender when the scheduled message fires (`delayedAttributes.notifySender = false`)
        #[arg(long, default_value_t = false)]
        no_notify_sender: bool,
    },
    /// Search messages inside a chat (--chat 0 targets Saved Messages).
    Search {
        /// Target chat ID (0 = Saved Messages / Избранное)
        #[arg(long)]
        chat: i64,
        /// Search query text
        #[arg(long)]
        query: String,
        /// Maximum number of results to return
        #[arg(long, default_value_t = 20)]
        limit: i32,
    },
    /// Add or remove a reaction on a message.
    React {
        /// Target chat ID (0 = Saved Messages / Избранное)
        #[arg(long)]
        chat: i64,
        /// Target message ID
        #[arg(long)]
        msg: i64,
        /// Emoji reaction (ignored with --cancel)
        #[arg(long, default_value = "👍")]
        emoji: String,
        /// Cancel your reaction on the message instead of adding one
        #[arg(long, default_value_t = false)]
        cancel: bool,
    },
    /// List active MAX sessions for this account.
    Sessions,
    /// List chat folders configured on this account.
    Folders,
    /// Look up a MAX user by phone number.
    Whois {
        /// Phone number in E.164 format, e.g. +79990001122
        #[arg(long)]
        phone: String,
    },
    /// Create or update a chat folder (`FOLDERS_UPDATE 274`).
    FolderUpdate {
        #[arg(long)]
        id: String,
        #[arg(long)]
        title: String,
        /// Comma-separated chat IDs to include
        #[arg(long, default_value = "")]
        include: String,
        /// Comma-separated chat IDs to exclude
        #[arg(long, default_value = "")]
        exclude: String,
        /// Comma-separated folder filters (e.g. UNREAD,CHANNELS,BOTS)
        #[arg(long, default_value = "")]
        filters: String,
        /// Comma-separated folder options
        #[arg(long, default_value = "")]
        options: String,
        #[arg(long)]
        emoji: Option<String>,
    },
    /// Delete chat folders by ID (`FOLDERS_DELETE 276`).
    FolderDelete {
        /// Comma-separated folder IDs
        #[arg(long)]
        ids: String,
    },
    /// List invite links for a chat (`CHAT_LINKS_LIST 221`).
    Links {
        #[arg(long)]
        chat: i64,
    },
    /// Create a new invite link for a chat (`CHAT_LINK_CREATE 222`).
    LinkCreate {
        #[arg(long)]
        chat: i64,
        #[arg(long)]
        title: Option<String>,
    },
    /// Resolve metadata for a MAX invite/deep link (`LINK_INFO 89`).
    LinkInfo {
        #[arg(long)]
        link: String,
    },
    /// Fetch specific messages by ID (`MSG_GET 71`).
    MsgGet {
        #[arg(long)]
        chat: i64,
        /// Comma-separated message IDs
        #[arg(long)]
        ids: String,
    },
    /// Upload and send a photo, file, voice message, or video circle.
    SendMedia {
        #[arg(long)]
        chat: i64,
        /// Media type: photo | file | voice | circle
        #[arg(long)]
        kind: String,
        /// Path to the local media file
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        caption: Option<String>,
        /// Transcode voice (Opus/Ogg) or video circle (384x384 MP4) with ffmpeg before upload
        #[arg(long, default_value_t = false)]
        encode: bool,
    },
    /// Suggest stickers by text query (`STICKER_SUGGEST 194`).
    Stickers {
        #[arg(long)]
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: i32,
    },
    /// List stories feed, owner stories, or fetch a story by ID (`STORIES_*`).
    Stories {
        #[arg(long)]
        owner: Option<i64>,
        #[arg(long)]
        id: Option<i64>,
        #[arg(long, default_value_t = 20)]
        limit: i32,
    },
    /// Show recent call / video chat history (`VIDEO_CHAT_HISTORY 79`).
    Calls {
        #[arg(long)]
        chat: Option<i64>,
        #[arg(long, default_value_t = 20)]
        limit: i32,
    },
    /// Demonstrate or send an E2EE encrypted message (X25519 + HKDF-SHA256 + ChaCha20-Poly1305).
    E2ee {
        #[arg(long, default_value_t = 0)]
        chat: i64,
        #[arg(long)]
        peer_id: i64,
        #[arg(long)]
        text: String,
        /// Actually send the encrypted envelope to --chat
        #[arg(long, default_value_t = false)]
        send: bool,
    },
    /// Send a contact card attachment (`_type = CONTACT`).
    SendContact {
        /// Target chat ID (0 = Saved Messages / Избранное)
        #[arg(long)]
        chat: i64,
        /// MAX user ID of the contact (alternative to --phone)
        #[arg(long)]
        contact_id: Option<i64>,
        /// Phone number in E.164 format to resolve contact ID via WHOIS
        #[arg(long)]
        phone: Option<String>,
        /// Path to a .vcf vCard file to attach as `vcfBody`
        #[arg(long)]
        vcf: Option<PathBuf>,
        /// Optional contact card hash
        #[arg(long)]
        hash: Option<String>,
    },
    /// Terminate all other active MAX sessions (`SESSIONS_CLOSE 97`).
    SessionsTerminate,
    /// Inspect or configure 2FA (`AUTH_2FA_DETAILS 104`, `AUTH_CREATE_TRACK 112`, `AUTH_SET_2FA 111`).
    TwoFa {
        /// Set a new 2FA password
        #[arg(long)]
        set_password: Option<String>,
        /// Update existing 2FA password (passes new password alongside --hint if provided)
        #[arg(long)]
        update_password: Option<String>,
        /// Remove 2FA password using a newly created track
        #[arg(long, default_value_t = false)]
        remove: bool,
        /// Password hint for setting or updating 2FA password
        #[arg(long)]
        hint: Option<String>,
    },
    /// Request audio/video message transcription (`TRANSCRIBE_MEDIA 202`).
    Transcribe {
        /// Chat ID containing the message
        #[arg(long)]
        chat: i64,
        /// Message ID containing the voice/video note
        #[arg(long)]
        msg: i64,
        /// Media attachment ID (fileId / audioId / videoId)
        #[arg(long)]
        media: i64,
    },
}

fn init_logging(command: &Command) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Command::Tui { log_file, .. } => {
            if let Some(path) = log_file {
                let file = OpenOptions::new().create(true).append(true).open(path)?;
                tracing_subscriber::fmt()
                    .with_ansi(false)
                    .with_writer(Mutex::new(file))
                    .with_env_filter(
                        EnvFilter::try_from_default_env()
                            .unwrap_or_else(|_| EnvFilter::new("info")),
                    )
                    .init();
            }
        }
        Command::Chats
        | Command::History { .. }
        | Command::Send { .. }
        | Command::Search { .. }
        | Command::React { .. }
        | Command::Sessions
        | Command::Folders
        | Command::Whois { .. } => {
            tracing_subscriber::fmt()
                .with_writer(io::stderr)
                .with_env_filter(
                    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
                )
                .init();
        }
        Command::Probe | Command::Auth { .. } | Command::Login => {
            tracing_subscriber::fmt()
                .with_env_filter(
                    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
                )
                .init();
        }
        _ => {
            tracing_subscriber::fmt()
                .with_writer(io::stderr)
                .with_env_filter(
                    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
                )
                .init();
        }
    }
    Ok(())
}

fn prompt(label: &str) -> io::Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    Ok(buf.trim().to_owned())
}

async fn make_builder(cli: &Cli) -> Result<MaxClientBuilder, Box<dyn std::error::Error>> {
    let mut builder = MaxClient::builder().endpoint(cli.host.clone(), cli.port);
    if let Some(sqlite_path) = &cli.sqlite {
        let store = SqliteStore::open(sqlite_path).await?;
        builder = builder.sqlite_store(store);
    } else {
        builder = builder.json_store(cli.session_file.clone());
    }
    if let Some(proxy_url) = &cli.proxy {
        builder = builder.proxy_url(proxy_url)?;
    }
    if !cli.fallbacks.is_empty() {
        let mut eps = Vec::with_capacity(cli.fallbacks.len());
        for raw in &cli.fallbacks {
            let (host, port) = raw
                .rsplit_once(':')
                .ok_or_else(|| format!("invalid fallback endpoint '{raw}', expected host:port"))?;
            let port: u16 = port.parse()?;
            eps.push(Endpoint {
                host: host.to_owned(),
                port,
                connect_timeout: Duration::from_secs(15),
            });
        }
        builder = builder.fallback_endpoints(eps);
    }
    if let Some(apk) = &cli.apk {
        builder = builder.apk_integrity(apk);
    }
    Ok(builder)
}

async fn ensure_authenticated_store(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    let record = if let Some(sqlite_path) = &cli.sqlite {
        let store = SqliteStore::open(sqlite_path).await?;
        store
            .load_session_async()
            .await?
            .ok_or("no session in SQLite store; run `max-cli --sqlite <path> auth` first")?
    } else {
        let store = JsonFileStore::new(&cli.session_file);
        store
            .load()?
            .ok_or("no session file found; run `max-cli auth` first")?
    };
    if record.login_token.is_none() {
        return Err("session has no login_token; run `max-cli auth` first".into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    init_logging(&cli.command)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(4 * 1024 * 1024)
        .build()?;
    rt.block_on(Box::pin(run_cli(cli)))
}

async fn run_cli(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let clock = SystemClock;

    match &cli.command {
        Command::Probe => {
            let client = make_builder(&cli)
                .await?
                .auto_reconnect(false)
                .connect_for_auth()
                .await?;
            let seq = client.ping(Some(true)).await?;
            println!("PING OK (seq={seq})");
            client.shutdown().await;
            Ok(())
        }
        Command::Auth { phone, resend } => {
            let phone_arg = phone.clone();
            let resend_flag = *resend;
            let client = make_builder(&cli)
                .await?
                .auto_reconnect(false)
                .connect_for_auth()
                .await?;
            let auth = client.auth();

            let awaiting_password_or_reg = matches!(
                auth.checkpoint(),
                Some(
                    AuthCheckpoint::AwaitingPassword { .. }
                        | AuthCheckpoint::AwaitingRegistration { .. }
                )
            );
            let has_verify_token = matches!(
                auth.checkpoint(),
                Some(AuthCheckpoint::CodeRequested {
                    verify_token: Some(_),
                    ..
                })
            );

            if !auth.has_login_token() && !awaiting_password_or_reg {
                if !has_verify_token || resend_flag {
                    let phone_num = match phone_arg {
                        Some(p) => p,
                        None => prompt("Phone (+7...): ")?,
                    };
                    let resp = auth.request_code(phone_num, resend_flag).await?;
                    println!("AUTH_REQUEST OK: {resp:#?}");
                } else {
                    println!("Resuming saved AUTH_REQUEST checkpoint...");
                }

                let code = prompt("Enter SMS verification code: ")?;
                match auth.verify_code(code).await? {
                    AuthOutcome::LoggedIn { .. } => {
                        println!("AUTH OK (login token obtained)");
                    }
                    AuthOutcome::NeedsPassword(challenge) => {
                        println!("2FA password required!");
                        if let Some(h) = challenge.hint.filter(|s| !s.is_empty()) {
                            println!("  Hint: {h}");
                        }
                        if let Some(e) = challenge.email.filter(|s| !s.is_empty()) {
                            println!("  Email: {e}");
                        }
                    }
                    AuthOutcome::NeedsRegistration { .. } => {
                        println!("AUTH OK (registration required)");
                    }
                }
            }

            if matches!(
                auth.checkpoint(),
                Some(AuthCheckpoint::AwaitingPassword { .. })
            ) {
                loop {
                    let password = prompt("Enter 2FA password: ")?;
                    match auth.verify_password(password).await {
                        Ok(resp) => {
                            println!("AUTH_LOGIN_CHECK_PASSWORD OK: {resp:#?}");
                            break;
                        }
                        Err(err) => {
                            eprintln!("2FA check failed: {err}");
                            if !err.to_string().contains("password") {
                                client.shutdown().await;
                                return Err(err.into());
                            }
                        }
                    }
                }
            }

            if matches!(
                auth.checkpoint(),
                Some(AuthCheckpoint::AwaitingRegistration { .. })
            ) {
                let first_name = prompt("New account! First name: ")?;
                let last_name = prompt("Last name (optional): ")?;
                let last_name = (!last_name.is_empty()).then_some(last_name);
                let resp = auth.confirm_registration(first_name, last_name).await?;
                println!("AUTH_CONFIRM OK: {resp:#?}");
            }

            if auth.has_login_token() {
                println!("Login token saved to {:?}", cli.session_file);
                let resp = auth.login(true).await?;
                let name = resp
                    .profile
                    .as_ref()
                    .map(|p| p.contact.display_name())
                    .unwrap_or_else(|| "Unknown".to_owned());
                println!(
                    "LOGIN OK! Profile: {name}, chats: {}, contacts: {}, time: {}",
                    resp.chats.len(),
                    resp.contacts.len(),
                    resp.time
                );
            }

            client.shutdown().await;
            Ok(())
        }
        Command::Login => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            {
                let cache = client.cache().read().unwrap();
                let name = if cache.my_name.is_empty() {
                    "Unknown".to_owned()
                } else {
                    cache.my_name.clone()
                };
                println!(
                    "LOGIN OK! Profile: {name} (id={}), chats: {}, contacts: {}",
                    cache.my_id,
                    cache.chats.len(),
                    cache.contacts.len()
                );
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Tui {
            mouse, no_typing, ..
        } => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.connect().await?;
            let options = TuiOptions {
                mouse: *mouse,
                send_typing: !*no_typing,
            };
            tui::run_tui(client, options).await
        }
        Command::Chats => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            let _ = client.contacts().resolve_missing_from_cache().await;

            {
                let cache = client.cache().read().unwrap();
                let ids = cache.sorted_chat_ids("");
                println!(
                    "Профиль: {} (id={}) · Чатов: {}\n",
                    cache.my_name,
                    cache.my_id,
                    ids.len()
                );
                println!(
                    "{:<16} {:<8} {:<4} {:<26} {:<8} ПОСЛЕДНЕЕ СООБЩЕНИЕ",
                    "CHAT_ID", "ТИП", "НОВ", "НАЗВАНИЕ", "ВРЕМЯ"
                );
                println!("{}", "─".repeat(96));
                for chat_id in ids {
                    let Some(chat) = cache.chats.get(&chat_id) else {
                        continue;
                    };
                    let kind = if chat.is_saved_messages(cache.my_id) {
                        "SAVED"
                    } else {
                        chat.chat_type.as_str()
                    };
                    let unread = if chat.new_messages > 0 {
                        format!("[{}]", chat.new_messages)
                    } else {
                        "-".to_owned()
                    };
                    let title = truncate_to_width(&cache.chat_title(chat_id), 25);
                    let time = format_short_time(chat.sort_timestamp());
                    let preview = chat
                        .last_message
                        .as_ref()
                        .map(|m| truncate_to_width(&m.preview(), 40))
                        .unwrap_or_default();
                    println!(
                        "{:<16} {:<8} {:<4} {:<26} {:<8} {}",
                        chat_id, kind, unread, title, time, preview
                    );
                }
            }
            client.shutdown().await;
            Ok(())
        }
        Command::History { chat, limit } => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let _ = client
                .messages()
                .history(target_chat_id, clock.now_millis(), (*limit).max(1), 0)
                .await?;
            let _ = client.contacts().resolve_missing_from_cache().await;

            {
                let cache = client.cache().read().unwrap();
                println!(
                    "=== {} (chat_id={}) ===\n",
                    cache.chat_title(target_chat_id),
                    target_chat_id
                );
                let msgs = cache
                    .messages
                    .get(&target_chat_id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                if msgs.is_empty() {
                    println!("(сообщений нет)");
                } else {
                    let start = msgs.len().saturating_sub((*limit).max(1) as usize);
                    for cm in &msgs[start..] {
                        let ts = format_hhmm(cm.msg.time);
                        let sender = cache.sender_label(cm.msg.sender);
                        let edited = if cm.msg.is_edited() { " (ред.)" } else { "" };
                        println!("[{ts}] #{id} {sender}{edited}:", id = cm.msg.id);
                        if let Some(link) = &cm.msg.link {
                            if let Some(linked) = &link.message {
                                println!(
                                    "  ↩ {}: {}",
                                    cache.sender_label(linked.sender),
                                    truncate_to_width(&linked.preview(), 72)
                                );
                            }
                        }
                        if !cm.msg.attaches.is_empty() {
                            let badges = cm
                                .msg
                                .attaches
                                .iter()
                                .map(|a| a.badge())
                                .collect::<Vec<_>>()
                                .join(" ");
                            println!("  {badges}");
                        }
                        if !cm.msg.text.is_empty() {
                            for line in cm.msg.text.lines() {
                                println!("  {line}");
                            }
                        }
                        if let Some(ri) = &cm.msg.reaction_info {
                            if !ri.counters.is_empty() {
                                let r_str = ri
                                    .counters
                                    .iter()
                                    .map(|c| format!("{} {}", c.reaction.id, c.count))
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                println!("  [{r_str}]");
                            }
                        }
                    }
                }
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Send {
            chat,
            text,
            reply_to,
            silent,
            schedule,
            no_notify_sender,
        } => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let mut builder = SendMessageBuilder::new(target_chat_id)
                .text(text.clone())
                .silent(*silent);
            if let Some(reply_id) = reply_to {
                builder = builder.reply_to(*reply_id);
            }
            if let Some(time_to_fire) = schedule {
                builder = builder.schedule_at(*time_to_fire, !*no_notify_sender);
            }
            let resp = client.messages().send(builder).await?;
            let msg_id = resp.message.as_ref().map(|m| m.id).unwrap_or(0);
            let cid = resp.message.as_ref().and_then(|m| m.cid).unwrap_or(0);
            println!(
                "Отправлено! chat_id={}, message_id={}, cid={}{}",
                resp.chat_id,
                msg_id,
                cid,
                if schedule.is_some() { " (отложено)" } else { "" }
            );
            client.shutdown().await;
            Ok(())
        }
        Command::Search { chat, query, limit } => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let resp = client
                .messages()
                .search(target_chat_id, query.clone(), (*limit).max(1), None)
                .await?;
            let _ = client.contacts().resolve_missing_from_cache().await;
            {
                let cache = client.cache().read().unwrap();
                println!(
                    "Поиск «{}» в {} (найдено: {}, показано: {}):\n",
                    query,
                    cache.chat_title(target_chat_id),
                    resp.total,
                    resp.result.len()
                );
                for hit in &resp.result {
                    let ts = format_short_time(hit.message.time);
                    let sender = cache.sender_label(hit.message.sender);
                    println!(
                        "[{}] #{} {}: {}",
                        ts,
                        hit.message.id,
                        sender,
                        hit.message.preview()
                    );
                }
            }
            client.shutdown().await;
            Ok(())
        }
        Command::React {
            chat,
            msg,
            emoji,
            cancel,
        } => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let resp = if *cancel {
                client.messages().cancel_reaction(target_chat_id, *msg).await?
            } else {
                client
                    .messages()
                    .react(target_chat_id, *msg, emoji.clone())
                    .await?
            };
            if let Some(info) = resp.reaction_info {
                let summary = info
                    .counters
                    .iter()
                    .map(|c| format!("{} {}", c.reaction.id, c.count))
                    .collect::<Vec<_>>()
                    .join(" · ");
                println!(
                    "Реакции на #{}: total={} [{}]",
                    msg, info.total_count, summary
                );
            } else {
                println!("OK (реакция обновлена для #{msg})");
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Sessions => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            let resp = client.sessions().list().await?;
            println!("Активные сессии ({}):\n", resp.sessions.len());
            for s in &resp.sessions {
                let marker = if s.current { "*" } else { " " };
                let ts = format_short_time(s.time);
                println!(
                    "{marker} {} | {} | {} | {}",
                    s.client, s.info, s.location, ts
                );
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Folders => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            let resp = client.folders().list(0).await?;
            println!(
                "Папки (folderSync={}, всего {}):\n",
                resp.folder_sync,
                resp.folders.len()
            );
            for folder in &resp.folders {
                let emoji = folder.emoji.as_deref().unwrap_or("");
                let filters: Vec<String> = folder
                    .parsed_filters()
                    .iter()
                    .map(|f| format!("{f:?}"))
                    .collect();
                let options: Vec<String> = folder
                    .parsed_options()
                    .iter()
                    .map(|o| format!("{o:?}"))
                    .collect();
                println!(
                    "  [{}] {} {} (include: {}, exclude: {}, filters: [{}], options: [{}])",
                    folder.id,
                    emoji,
                    folder.title,
                    folder.include.len(),
                    folder.exclude.len(),
                    filters.join(", "),
                    options.join(", ")
                );
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Whois { phone } => {
            ensure_authenticated_store(&cli).await?;
            let client = make_builder(&cli).await?.auto_reconnect(false).connect().await?;
            match client.contacts().find_by_phone(phone.clone()).await? {
                Some(contact) => {
                    println!(
                        "Найден: {} (id={}, link={:?}, status={:?})",
                        contact.display_name(),
                        contact.id,
                        contact.link,
                        contact.status
                    );
                }
                None => {
                    println!("Пользователь с телефоном {phone} не найден");
                }
            }
            client.shutdown().await;
            Ok(())
        }
        _ => Box::pin(run_v11_cli(&cli)).await,
    }
}

async fn run_v11_cli(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    match &cli.command {
        Command::FolderUpdate {
            id,
            title,
            include,
            exclude,
            filters,
            options,
            emoji,
        } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let include_ids = parse_i64_list(include)?;
            let exclude_ids = parse_i64_list(exclude)?;
            let parsed_filters: Vec<FolderFilter> = filters
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|name| {
                    FolderFilter::parse_name(name)
                        .ok_or_else(|| format!("Неизвестный фильтр папки: {name}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let parsed_options: Vec<FolderOption> = options
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|name| {
                    FolderOption::parse_name(name)
                        .ok_or_else(|| format!("Неизвестная опция папки: {name}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let resp = client
                .folders()
                .update(
                    FoldersUpdateRequest {
                        id: id.clone(),
                        title: title.clone(),
                        include: include_ids,
                        exclude: exclude_ids,
                        emoji: emoji.clone(),
                        ..Default::default()
                    }
                    .with_filters(&parsed_filters)
                    .with_options(&parsed_options),
                )
                .await?;
            println!(
                "Папка обновлена (folderSync={}, папок: {})",
                resp.folder_sync,
                resp.folders.len()
            );
            client.shutdown().await;
            Ok(())
        }
        Command::FolderDelete { ids } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let folder_ids: Vec<String> = ids
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            let resp = client.folders().delete(folder_ids).await?;
            println!("Папки удалены (folderSync={})", resp.folder_sync);
            client.shutdown().await;
            Ok(())
        }
        Command::Links { chat } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let resp = client.chats().list_links(target_chat_id, None, None).await?;
            println!("Ссылки чата {target_chat_id} ({}):", resp.links.len());
            for link in &resp.links {
                println!(
                    "  {} | title={:?} | users={:?} | revoked={:?}",
                    link.link, link.title, link.users_count, link.revoked
                );
            }
            client.shutdown().await;
            Ok(())
        }
        Command::LinkCreate { chat, title } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let resp = client
                .chats()
                .create_link(ChatLinkCreateRequest {
                    chat_id: target_chat_id,
                    title: title.clone(),
                    ..Default::default()
                })
                .await?;
            let url = resp
                .link
                .or_else(|| resp.chat_link.map(|l| l.link))
                .unwrap_or_default();
            println!("Создана ссылка: {url}");
            client.shutdown().await;
            Ok(())
        }
        Command::LinkInfo { link } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let resp = client.chats().link_info(link.clone()).await?;
            println!("LinkInfo: {resp:#?}");
            client.shutdown().await;
            Ok(())
        }
        Command::MsgGet { chat, ids } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let msg_ids: Vec<i64> = ids
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()?;
            let resp = client.messages().get_by_ids(target_chat_id, msg_ids).await?;
            println!("Получено сообщений: {}", resp.messages.len());
            for m in &resp.messages {
                println!("  #{} sender={}: {}", m.id, m.sender, m.preview());
            }
            client.shutdown().await;
            Ok(())
        }
        Command::SendMedia {
            chat,
            kind,
            path,
            caption,
            encode,
        } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let bytes = std::fs::read(path)?;
            let filename = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("media.bin");
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("bin");

            let resp = match kind.as_str() {
                "photo" => {
                    client
                        .media()
                        .upload_and_send_photo(target_chat_id, filename, bytes, caption.clone())
                        .await?
                }
                "file" => {
                    client
                        .media()
                        .upload_and_send_file(target_chat_id, filename, bytes, caption.clone())
                        .await?
                }
                "voice" => {
                    if *encode {
                        client
                            .media()
                            .send_encoded_voice(target_chat_id, &bytes, ext)
                            .await?
                    } else {
                        client
                            .media()
                            .send_voice(target_chat_id, filename, bytes, None, None)
                            .await?
                    }
                }
                "circle" => {
                    if *encode {
                        client
                            .media()
                            .send_encoded_video_circle(target_chat_id, &bytes, ext)
                            .await?
                    } else {
                        client
                            .media()
                            .send_video_circle(target_chat_id, filename, bytes, None, None, None)
                            .await?
                    }
                }
                other => {
                    client.shutdown().await;
                    return Err(format!("unknown media kind '{other}' (expected photo|file|voice|circle)").into());
                }
            };
            println!(
                "Медиа отправлено! chat_id={}, message_id={}",
                resp.chat_id,
                resp.message.map(|m| m.id).unwrap_or(0)
            );
            client.shutdown().await;
            Ok(())
        }
        Command::Stickers { query, limit } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let resp = client.stickers().suggest(query.clone(), Some(*limit)).await?;
            println!(
                "Стикеры по запросу «{}»: {} шт. (ids: {:?})",
                query,
                resp.stickers.len(),
                resp.sticker_ids
            );
            for st in &resp.stickers {
                println!(
                    "  id={} {}x{} lottie={:?}",
                    st.id, st.width, st.height, st.lottie_url
                );
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Stories { owner, id, limit } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            if let Some(story_id) = id {
                let resp = client.stories().get_by_ids(vec![*story_id]).await?;
                println!("История #{story_id}: {resp:#?}");
            } else if let Some(owner_id) = owner {
                let resp = client
                    .stories()
                    .list_by_owner(*owner_id, None, Some(*limit))
                    .await?;
                println!(
                    "Истории пользователя {owner_id}: {} шт.",
                    resp.stories.len()
                );
                for st in &resp.stories {
                    println!("  #{} created={} text={:?}", st.id, st.created_at, st.text);
                }
            } else {
                let resp = client.stories().list(None, Some(*limit)).await?;
                println!(
                    "Лента историй: {} историй, {} фидов",
                    resp.stories.len(),
                    resp.feeds.len()
                );
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Calls { chat, limit } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let resp = client.calls().history(*chat, None, Some(*limit)).await?;
            println!("История звонков ({}):", resp.calls.len());
            for c in &resp.calls {
                println!(
                    "  conv={} chat={:?} video={} dur={}s state={:?}",
                    c.conversation_id, c.chat_id, c.is_video, c.duration, c.state
                );
            }
            client.shutdown().await;
            Ok(())
        }
        Command::E2ee {
            chat,
            peer_id,
            text,
            send,
        } => {
            let alice = E2eeManager::generate(1);
            let bob = E2eeManager::generate(*peer_id);
            alice.register_peer_key(*peer_id, bob.public_key_bytes());
            bob.register_peer_key(1, alice.public_key_bytes());
            let envelope = alice.encrypt_for_peer(*peer_id, *chat, text.as_bytes())?;
            let (from, plain) = bob.decrypt_in_chat(*chat, &envelope)?;
            println!(
                "E2EE roundtrip OK (from={from}, pub={}, cipher_len={}): {}",
                alice.public_key_hex(),
                envelope.len(),
                String::from_utf8_lossy(&plain)
            );
            if *send {
                ensure_authenticated_store(cli).await?;
                let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
                let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
                let resp = client
                    .messages()
                    .send(SendMessageBuilder::new(target_chat_id).text(envelope))
                    .await?;
                println!(
                    "E2EE конверт отправлен! chat_id={}, msg_id={}",
                    resp.chat_id,
                    resp.message.map(|m| m.id).unwrap_or(0)
                );
                client.shutdown().await;
            }
            Ok(())
        }
        Command::SendContact {
            chat,
            contact_id,
            phone,
            vcf,
            hash,
        } => {
            if contact_id.is_none() && phone.is_none() && vcf.is_none() {
                return Err(
                    "Укажите хотя бы один из параметров: --contact-id, --phone или --vcf".into(),
                );
            }
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let resolved_contact_id = match (contact_id, phone) {
                (Some(id), _) => Some(*id),
                (None, Some(phone)) => {
                    let contact = client
                        .contacts()
                        .find_by_phone(phone.clone())
                        .await?
                        .ok_or_else(|| format!("Контакт с телефоном {phone} не найден"))?;
                    Some(contact.id)
                }
                (None, None) => None,
            };
            let vcf_body = match vcf {
                Some(path) => Some(std::fs::read_to_string(path)?),
                None => None,
            };
            let resp = client
                .messages()
                .send(SendMessageBuilder::new(target_chat_id).contact(
                    resolved_contact_id,
                    vcf_body,
                    hash.clone(),
                ))
                .await?;
            println!(
                "Контакт отправлен! chat_id={}, message_id={}",
                resp.chat_id,
                resp.message.map(|m| m.id).unwrap_or(0)
            );
            client.shutdown().await;
            Ok(())
        }
        Command::SessionsTerminate => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            client.sessions().terminate_others().await?;
            println!("Все остальные активные сессии завершены.");
            client.shutdown().await;
            Ok(())
        }
        Command::TwoFa {
            set_password,
            update_password,
            remove,
            hint,
        } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            if set_password.is_none() && update_password.is_none() && !*remove {
                let details = client.auth().two_fa_details(None).await?;
                println!("2FA статус: password={:?}", details.password);
            } else {
                let track = client.auth().create_two_fa_track().await?;
                let req = if let Some(password) = set_password {
                    AuthSetTwoFaRequest::set_password(
                        track.track_id,
                        password.clone(),
                        hint.clone(),
                    )
                } else if let Some(password) = update_password {
                    AuthSetTwoFaRequest::update_password(
                        track.track_id,
                        password.clone(),
                        hint.clone(),
                    )
                } else {
                    AuthSetTwoFaRequest::remove(track.track_id)
                };
                client.auth().set_two_fa(req).await?;
                println!("Настройки 2FA обновлены.");
            }
            client.shutdown().await;
            Ok(())
        }
        Command::Transcribe { chat, msg, media } => {
            ensure_authenticated_store(cli).await?;
            let client = make_builder(cli).await?.auto_reconnect(false).connect().await?;
            let target_chat_id = client.cache().read().unwrap().resolve_chat_id(*chat);
            let resp = client.messages().transcribe(target_chat_id, *msg, *media).await?;
            println!(
                "Расшифровка медиа (status={:?}): {}",
                resp.status(),
                resp.transcription
                    .as_deref()
                    .unwrap_or("(в процессе / нет текста)")
            );
            client.shutdown().await;
            Ok(())
        }
        _ => unreachable!(),
    }
}

fn parse_i64_list(raw: &str) -> Result<Vec<i64>, std::num::ParseIntError> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse)
        .collect()
}
