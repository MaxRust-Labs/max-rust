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

    let sync = client.contacts().sync(0).await?;
    println!("Synced contacts: {}", sync.contacts.len());

    let folders = client.folders().list(0).await?;
    println!("Folders ({}):", folders.folders.len());
    for folder in &folders.folders {
        println!(
            "  - [{}] {} (include={})",
            folder.id,
            folder.title,
            folder.include.len()
        );
    }

    let sessions = client.sessions().list().await?;
    println!("Active sessions ({}):", sessions.sessions.len());
    for s in &sessions.sessions {
        let marker = if s.current { "*" } else { " " };
        println!("  {marker} {} | {} | {}", s.client, s.info, s.location);
    }

    client.shutdown().await;
    Ok(())
}
