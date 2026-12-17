//! Explicit live smoke check. Keep session updates in memory and never print chat data.
use max_client::{ClientError, MaxClient, MemoryStore, SessionRecord, SessionStore};

#[tokio::main]
async fn main() -> Result<(), &'static str> {
    let path = std::env::args_os().nth(1).ok_or("supply a session path")?;
    let data = std::fs::read(path).map_err(|_| "session unavailable")?;
    let record: SessionRecord = serde_json::from_slice(&data).map_err(|_| "invalid session")?;
    let store = MemoryStore::default();
    store.save(&record).map_err(|_| "memory store failed")?;
    let client = MaxClient::builder()
        .store(store)
        .auto_reconnect(false)
        .connect()
        .await
        .map_err(|e| match e {
            ClientError::SessionExpired | ClientError::NotLoggedIn => "login required",
            ClientError::Timeout { .. } => "timeout",
            ClientError::Transport(_) => "transport error",
            ClientError::Api(_) => "server rejected login",
            _ => "connection failed",
        })?;
    let populated = !client
        .cache()
        .read()
        .map_err(|_| "cache unavailable")?
        .chats
        .is_empty();
    client.shutdown().await;
    if !populated {
        return Err("login succeeded but chat cache is empty");
    }
    println!("Mobile login and chat list OK");
    Ok(())
}
