use std::path::PathBuf;

use max_client::{MaxClient, Update};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let session_path = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "max.session.json".to_owned()),
    );
    let client = MaxClient::builder().json_store(session_path).connect().await?;
    let mut updates = client.subscribe();
    let my_id = client.cache().read().unwrap().my_id;
    println!("Echo bot connected (my_id={my_id}). Listening for !ping in Saved Messages...");

    while let Ok(update) = updates.recv().await {
        if let Update::NewMessage(notif) = update {
            let is_saved = notif.chat_id == 0
                || notif
                    .chat
                    .as_ref()
                    .map(|c| c.is_saved_messages(my_id))
                    .unwrap_or(false);
            if is_saved && notif.message.text.trim() == "!ping" {
                let _ = client
                    .messages()
                    .react(notif.chat_id, notif.message.id, "👍")
                    .await;
                let _ = client
                    .messages()
                    .send(
                        max_client::SendMessageBuilder::new(notif.chat_id)
                            .text("pong!")
                            .reply_to(notif.message.id),
                    )
                    .await;
            }
        }
    }

    Ok(())
}
