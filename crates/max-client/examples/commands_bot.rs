//! Starter command bot responding to `/ping` and `/help` with replies.
//!
//! If `MAX_CHAT_ID` is set, only that chat is handled (see `--example list_chats`).
//! Otherwise, the bot listens in Saved Messages and ignores its own messages only
//! when targeting another chat.
//!
//! Run with:
//! `cargo run -p max-client --example commands_bot -- max.session.json`

use std::path::PathBuf;

use max_client::{MaxClient, SendMessageBuilder, Update};
use tokio::sync::broadcast::error::RecvError;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let session_path = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "max.session.json".to_owned()),
    );
    let target_chat: Option<i64> = std::env::var("MAX_CHAT_ID")
        .ok()
        .map(|s| s.parse())
        .transpose()?;

    let client = MaxClient::builder()
        .json_store(session_path)
        .connect()
        .await?;
    let mut updates = client.subscribe();
    let my_id = client.cache().read().unwrap().my_id;

    match target_chat {
        Some(chat_id) => println!("Connected (my_id={my_id}). Listening in chat_id={chat_id}..."),
        None => println!("Connected (my_id={my_id}). Listening in Saved Messages..."),
    }

    loop {
        let notif = match updates.recv().await {
            Ok(Update::NewMessage(notif)) => notif,
            Ok(Update::SessionExpired) => {
                return Err("Session expired; run --example login to sign in again".into());
            }
            Ok(_) => continue,
            Err(RecvError::Lagged(skipped)) => {
                eprintln!("Missed {skipped} updates; reconciling cache...");
                if let Err(err) = client.reconcile_after_lag(target_chat).await {
                    eprintln!("Failed to reconcile after lag: {err}");
                }
                continue;
            }
            Err(RecvError::Closed) => break,
        };

        let in_scope = match target_chat {
            Some(chat_id) => notif.chat_id == chat_id && notif.message.sender != my_id,
            None => {
                notif.chat_id == 0
                    || notif
                        .chat
                        .as_ref()
                        .map(|c| c.is_saved_messages(my_id))
                        .unwrap_or(false)
            }
        };
        if !in_scope {
            continue;
        }

        let answer = match notif.message.text.trim() {
            "/ping" => "pong!",
            "/help" => "Commands: /ping, /help",
            _ => continue,
        };

        if let Err(err) = client
            .messages()
            .send(
                SendMessageBuilder::new(notif.chat_id)
                    .text(answer)
                    .reply_to(notif.message.id),
            )
            .await
        {
            eprintln!("Failed to send reply: {err}");
        }
    }

    Ok(())
}
