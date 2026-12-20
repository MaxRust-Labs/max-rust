//! Prints `my_id` and cached chats so you can find a `chat_id` for bots.
//!
//! Run with:
//! `cargo run -p max-client --example list_chats -- max.session.json`

use std::path::PathBuf;

use max_client::MaxClient;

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

    let (my_id, mut chats) = {
        let cache = client.cache().read().unwrap();
        let rows: Vec<_> = cache
            .chats
            .values()
            .map(|c| {
                let title = c
                    .title
                    .as_deref()
                    .filter(|t| !t.is_empty())
                    .unwrap_or("(untitled)")
                    .to_owned();
                let saved = c.id == 0 || c.is_saved_messages(cache.my_id);
                (c.id, c.chat_type.clone(), saved, title)
            })
            .collect();
        (cache.my_id, rows)
    };

    chats.sort_by_key(|(id, _, _, _)| *id);
    println!("my_id={my_id} | cached chats: {}", chats.len());
    for (id, chat_type, saved, title) in chats {
        let marker = if saved { " [saved]" } else { "" };
        println!("  {id:>20} | {chat_type:<8} | {title}{marker}");
    }

    client.shutdown().await;
    Ok(())
}
