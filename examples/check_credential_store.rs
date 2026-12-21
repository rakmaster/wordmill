//! Run with cargo run --locked --example check_credential_store.
//! Uses a unique temporary entry, never the Cloud account credential.
use keyring::{Entry, Error};
use std::process::Command;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let child = std::env::args().nth(1);
    let name = child
        .clone()
        .unwrap_or_else(|| std::process::id().to_string());
    let entry = Entry::new("app.wordmill.credential-test", &name)?;
    const SAMPLE: &str = "synthetic persistence check";
    if child.is_some() {
        if entry.get_password()? != SAMPLE {
            return Err("Unexpected test value".into());
        }
        return Ok(());
    }
    if !matches!(entry.get_password(), Err(Error::NoEntry)) {
        return Err("Credential store unavailable or test entry already exists".into());
    }
    entry.set_password(SAMPLE)?;
    let result = Command::new(std::env::current_exe()?).arg(name).status();
    entry.delete_credential()?;
    if !result?.success() || !matches!(entry.get_password(), Err(Error::NoEntry)) {
        return Err("Persistence or cleanup check failed".into());
    }
    println!("PASS: a second process read the test credential and cleanup was verified.");
    Ok(())
}
