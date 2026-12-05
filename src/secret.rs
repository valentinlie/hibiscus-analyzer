//! Database password in the Secret Service keyring (inside Flatpak: the app's own keyring
//! file, encrypted via the Secret portal).

const ATTRS: [(&str, &str); 1] = [("application", crate::APP_ID)];

/// The stored password, if any.
pub async fn get() -> Result<Option<String>, String> {
    let Some(item) = keyring().await?.search_items(&ATTRS).await.map_err(err)?.into_iter().next() else { return Ok(None) };
    let s = item.secret().await.map_err(err)?;
    Ok(Some(String::from_utf8_lossy(&s).into_owned()))
}

pub async fn store(pw: &str) -> Result<(), String> {
    keyring().await?.create_item("Hibiscus-Datenbank (Hibiscus Analyzer)", &ATTRS, pw, true).await.map_err(err)
}

async fn keyring() -> Result<oo7::Keyring, String> {
    let k = oo7::Keyring::new().await.map_err(err)?;
    k.unlock().await.map_err(err)?;
    Ok(k)
}

fn err(e: oo7::Error) -> String {
    format!("Schlüsselbund nicht verfügbar: {e}")
}
