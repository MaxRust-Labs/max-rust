//! Interactive CLI login that creates or refreshes a `max.session.json` file.
//!
//! Run with:
//! `cargo run -p max-client --example login -- max.session.json`

use std::io::{self, Write};
use std::path::PathBuf;

use max_client::{AuthOutcome, MaxClient};

fn prompt(label: &str) -> Result<String, io::Error> {
    print!("{label}");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input.trim().to_owned())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let session_path = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "max.session.json".to_owned()),
    );

    let client = MaxClient::builder()
        .json_store(&session_path)
        .connect_for_auth()
        .await?;

    if !client.auth().has_login_token() {
        let phone = prompt("Phone number (e.g. +79990001122): ")?;
        let req_resp = client.auth().request_code(&phone, false).await?;
        println!(
            "Verification code requested (length: {:?}).",
            req_resp.code_length
        );

        let code = prompt("Verification code: ")?;
        match client.auth().verify_code(&code).await? {
            AuthOutcome::LoggedIn { .. } => {}
            AuthOutcome::NeedsPassword(challenge) => {
                if let Some(hint) = &challenge.hint {
                    println!("2FA hint: {hint}");
                }
                let password = prompt("2FA password: ")?;
                client.auth().verify_password(&password).await?;
            }
            AuthOutcome::NeedsRegistration { .. } => {
                let first_name = prompt("First name: ")?;
                let last_name = prompt("Last name (optional): ")?;
                let last_name = if last_name.is_empty() {
                    None
                } else {
                    Some(last_name)
                };
                client
                    .auth()
                    .confirm_registration(first_name, last_name)
                    .await?;
            }
        }
    } else {
        println!("Existing login token found in {}.", session_path.display());
    }

    let login = client.auth().login(true).await?;
    let my_id = client.cache().read().unwrap().my_id;
    println!(
        "Logged in (my_id={my_id}, chats={}). Session saved to {}.",
        login.chats.len(),
        session_path.display()
    );

    client.shutdown().await;
    Ok(())
}
