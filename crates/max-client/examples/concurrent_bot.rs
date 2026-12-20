//! Demonstrates concurrent update handling with `tokio::spawn`, `client.clone()`,
//! and a bounded `Semaphore`.
//!
//! Because `updates.recv().await` runs sequentially in one loop, slow handlers
//! (HTTP/LLM calls, media processing) should be spawned so commands like `/ping`
//! stay responsive while `/slow` is running.
//!
//! Run with:
//! `cargo run -p max-client --example concurrent_bot -- max.session.json`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use max_client::{MaxClient, SendMessageBuilder, Update};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::Semaphore;

const MAX_IN_FLIGHT: usize = 8;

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
    let permits = Arc::new(Semaphore::new(MAX_IN_FLIGHT));

    println!(
        "Connected (my_id={my_id}). Try /ping and /slow (max {MAX_IN_FLIGHT} concurrent tasks)..."
    );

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

        let cmd = notif.message.text.trim().to_owned();
        if cmd != "/ping" && cmd != "/slow" {
            continue;
        }

        let permit = match permits.clone().acquire_owned().await {
            Ok(permit) => permit,
            Err(_) => break,
        };
        let client = client.clone();
        let chat_id = notif.chat_id;
        let reply_to = notif.message.id;

        tokio::spawn(async move {
            let _permit = permit;
            let answer = if cmd == "/slow" {
                tokio::time::sleep(Duration::from_secs(3)).await;
                "done after 3s!"
            } else {
                "pong!"
            };

            if let Err(err) = client
                .messages()
                .send(
                    SendMessageBuilder::new(chat_id)
                        .text(answer)
                        .reply_to(reply_to),
                )
                .await
            {
                eprintln!("Failed to send reply: {err}");
            }
        });
    }

    Ok(())
}
