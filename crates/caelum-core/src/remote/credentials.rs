mod oauth;
use super::{
    boat::{api, Boat},
    Credential,
};
use boat_sdk::Client;
use std::sync::Arc;
use tokio::sync::Mutex;

const SERVICE: &str = "dev.caelum.desktop.boat";
const ACCOUNT: &str = "api-key";
const MISSING: &str = "Sign in with Boat in Settings → Remote machines.";
// Both native SSH and the remote backend can renew the same rotating grant.
static STORAGE: Mutex<()> = Mutex::const_new(());

async fn read() -> Result<Credential, String> {
    platform::read().await.and_then(|bytes| {
        String::from_utf8(bytes)
            .map(Credential::new)
            .map_err(|_| MISSING.into())
    })
}

pub(super) struct Session {
    pub boat: Arc<Boat>,
    pub expires: u64,
}

impl Session {
    pub fn current(&self) -> bool {
        self.expires > oauth::now() + 90
    }
}

async fn authenticate(key: &Credential) -> Result<Session, String> {
    let (client, expires) = match oauth::grant(key)? {
        Some(grant) => (Client::from_access_token(grant.access), grant.expires),
        None => (Client::new(key.0.trim()), u64::MAX),
    };
    Ok(Session {
        boat: Arc::new(Boat::authenticate(client.map_err(api)?).await?),
        expires,
    })
}

pub(super) async fn saved() -> Result<Session, String> {
    let guard = STORAGE.lock().await;
    let mut key = read().await?;
    if let Some(grant) = oauth::grant(&key)? {
        if grant.expires <= oauth::now() + 90 {
            key = oauth::refresh(grant.refresh).await?;
            platform::store(Some(&key)).await?;
        }
    }
    drop(guard);
    authenticate(&key).await
}

pub(super) async fn authorize(
    key: &Option<Credential>,
    finish: impl AsyncFnOnce(Credential) -> Result<super::Inventory, String>,
) -> Result<super::Inventory, String> {
    match key {
        Some(key) if key.0.starts_with('{') => Err("Invalid Boat API key".into()),
        Some(key) => finish(key.clone()).await,
        None => oauth::sign_in(finish).await,
    }
}

pub(super) async fn connect(key: Credential) -> Result<(Session, super::Inventory), String> {
    let session = authenticate(&key).await?;
    let inventory = session.boat.inventory().await?;
    let _guard = STORAGE.lock().await;
    platform::store(Some(&key)).await?;
    Ok((session, inventory))
}

pub(super) async fn disconnect() -> Result<(), String> {
    let _guard = STORAGE.lock().await;
    match read().await {
        Ok(key) => {
            if let Some(grant) = oauth::grant(&key)? {
                oauth::revoke(grant.refresh).await?;
            }
        }
        Err(e) if e == MISSING => return Ok(()),
        Err(e) => return Err(e),
    }
    platform::store(None).await
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    pub(super) async fn read() -> Result<Vec<u8>, String> {
        get_generic_password(SERVICE, ACCOUNT).map_err(|e| {
            if e.code() == -25300 {
                MISSING.to_owned()
            } else {
                format!("Could not read Boat key from Keychain: {e}")
            }
        })
    }
    pub(in crate::remote) async fn store(key: Option<&Credential>) -> Result<(), String> {
        match key {
            Some(key) => set_generic_password(SERVICE, ACCOUNT, key.0.as_bytes()),
            None => delete_generic_password(SERVICE, ACCOUNT).or_else(|e| {
                if e.code() == -25300 {
                    Ok(())
                } else {
                    Err(e)
                }
            }),
        }
        .map_err(|e| format!("Could not update Boat key in Keychain: {e}"))
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use secret_service::{EncryptionType, SecretService};
    use std::collections::HashMap;

    async fn service() -> Result<SecretService<'static>, String> {
        SecretService::connect(EncryptionType::Dh)
            .await
            .map_err(|e| format!("Could not open Secret Service: {e}"))
    }
    fn attributes() -> HashMap<&'static str, &'static str> {
        HashMap::from([("service", SERVICE), ("account", ACCOUNT)])
    }
    pub(super) async fn read() -> Result<Vec<u8>, String> {
        let service = service().await?;
        let items = service
            .search_items(attributes())
            .await
            .map_err(|e| e.to_string())?;
        let item = items
            .unlocked
            .first()
            .or(items.locked.first())
            .ok_or(MISSING)?;
        item.unlock().await.map_err(|e| e.to_string())?;
        item.get_secret().await.map_err(|e| e.to_string())
    }
    pub(in crate::remote) async fn store(key: Option<&Credential>) -> Result<(), String> {
        let service = service().await?;
        if let Some(key) = key {
            let collection = service
                .get_default_collection()
                .await
                .map_err(|e| e.to_string())?;
            collection.unlock().await.map_err(|e| e.to_string())?;
            collection
                .create_item(
                    "Caelum · Boat",
                    attributes(),
                    key.0.as_bytes(),
                    true,
                    "text/plain",
                )
                .await
                .map_err(|e| e.to_string())?;
        } else {
            let items = service
                .search_items(attributes())
                .await
                .map_err(|e| e.to_string())?;
            for item in items.unlocked.into_iter().chain(items.locked) {
                item.unlock().await.map_err(|e| e.to_string())?;
                item.delete().await.map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}
