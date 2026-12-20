//! Listens for `!ping` in Saved Messages, reacts with 👍, and replies `pong!`.
//!
//! Create a session first with:
//! `cargo run -p max-client --example login -- max.session.json`
//!
//! Then run:
//! `cargo run -p max-client --example echo_bot -- max.session.json`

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
    let client = MaxClient::builder()
        .json_store(session_path)
        .connect()
        .await?;
    let mut updates = client.subscribe();
    let my_id = client.cache().read().unwrap().my_id;
    println!("Connected (my_id={my_id}). Listening for !ping in Saved Messages...");

    loop {
        let notif = match updates.recv().await {
            Ok(Update::NewMessage(notif)) => notif,
            Ok(Update::SessionExpired) => {
                return Err("Session expired; run --example login to sign in again".into());
            }
            Ok(_) => continue,
            Err(RecvError::Lagged(skipped)) => {
                eprintln!("Missed {skipped} updates; reconciling cache...");
                if let Err(err) = client.reconcile_after_lag(None).await {
                    eprintln!("Failed to reconcile after lag: {err}");
                }
                continue;
            }
            Err(RecvError::Closed) => break,
        };

        let is_saved = notif.chat_id == 0
            || notif
                .chat
                .as_ref()
                .map(|c| c.is_saved_messages(my_id))
                .unwrap_or(false);
        if is_saved && notif.message.text.trim() == "!ping" {
            if let Err(err) = client
                .messages()
                .react(notif.chat_id, notif.message.id, "👍")
                .await
            {
                eprintln!("Failed to react: {err}");
            }
            if let Err(err) = client
                .messages()
                .send(
                    SendMessageBuilder::new(notif.chat_id)
                        .text("pong!")
                        .reply_to(notif.message.id),
                )
                .await
            {
                eprintln!("Failed to send reply: {err}");
            }
        }
    }

    Ok(())
}
