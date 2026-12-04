//! macOS Keychain storage for the 32-byte SQLCipher encryption key.
use keyring::{Entry, Error as KeyringError};
use zeroize::Zeroizing;

const SERVICE_NAME: &str = "com.shaikniyaz.vinxa-live";
const ACCOUNT_NAME: &str = "sqlcipher-db-key";

/// Retrieves the existing 32-byte key from the OS keychain, or generates and
/// persists a new cryptographically random 32-byte key on first run.
pub fn get_or_create_db_key() -> Result<Zeroizing<[u8; 32]>, String> {
    let entry = Entry::new(SERVICE_NAME, ACCOUNT_NAME)
        .map_err(|e| format!("Failed to access keychain entry: {e}"))?;

    match entry.get_password() {
        Ok(hex_str) => {
            let hex_zero = Zeroizing::new(hex_str);
            decode_hex_key(&hex_zero)
        }
        Err(KeyringError::NoEntry) => {
            let mut key = Zeroizing::new([0u8; 32]);
            getrandom::fill(&mut *key)
                .map_err(|e| format!("Failed to generate random DB key: {e}"))?;
            let hex = Zeroizing::new(
                key.iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
            );
            entry
                .set_password(&hex)
                .map_err(|e| format!("Failed to store DB key in keychain: {e}"))?;
            Ok(key)
        }
        Err(err) => Err(format!("Failed to read DB key from keychain: {err}")),
    }
}

fn decode_hex_key(hex: &str) -> Result<Zeroizing<[u8; 32]>, String> {
    let trimmed = hex.trim();
    if trimmed.len() != 64 {
        return Err("Stored keychain DB key has invalid length".to_string());
    }
    let mut key = Zeroizing::new([0u8; 32]);
    for (i, byte) in key.iter_mut().enumerate() {
        let slice = &trimmed[i * 2..i * 2 + 2];
        *byte = u8::from_str_radix(slice, 16)
            .map_err(|_| "Stored keychain DB key contains invalid hex".to_string())?;
    }
    Ok(key)
}
