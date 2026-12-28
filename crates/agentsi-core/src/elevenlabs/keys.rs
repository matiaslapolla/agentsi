//! Where the ElevenLabs key lives: the keyring of the system, or a file with mode 0600 when the
//! system has none.
//!
//! Nothing here runs when the core starts. A locked keyring can ask the owner for a password,
//! so only a call of the owner may open that question, and each call has a time limit.

use agentsi_proto::elevenlabs_api::{ApiKey, KeyPlace};
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    /// The system has no keyring.
    NoKeyring,
    /// The keyring is locked, or the owner closed its question.
    Locked,
    /// No key is stored.
    Missing,
    Failed(String),
}

/// The keyring of the system. A test gives its own.
pub trait Keyring: Send + Sync {
    /// Stores the key in place of the one before. It can ask the owner to unlock the keyring.
    fn store(&self, key: &ApiKey) -> Result<(), KeyError>;
    /// `ask`: a locked keyring may ask the owner. Without it, a locked keyring is an error.
    fn read(&self, ask: bool) -> Result<ApiKey, KeyError>;
    fn remove(&self) -> Result<(), KeyError>;
}

pub struct Keys {
    keyring: Box<dyn Keyring>,
    file: Result<PathBuf, String>,
}

impl Keys {
    pub fn new(keyring: Box<dyn Keyring>, file: Result<PathBuf, String>) -> Keys {
        Keys { keyring, file }
    }

    pub fn standard() -> Keys {
        Keys::new(
            Box::new(system::System),
            agentsi_store::paths::config_dir()
                .map(|dir| dir.join("elevenlabs.key"))
                .ok_or_else(|| "no config folder: HOME is not set".into()),
        )
    }

    fn file(&self) -> Result<&PathBuf, KeyError> {
        self.file.as_ref().map_err(|e| KeyError::Failed(e.clone()))
    }

    /// Stores the key and says where. Only a system with no keyring uses the file: a keyring
    /// that is locked or fails is an error, so the key never lands in a file by surprise.
    pub fn store(&self, key: &ApiKey) -> Result<KeyPlace, KeyError> {
        match self.keyring.store(key) {
            Ok(()) => {
                self.remove_file()?;
                Ok(KeyPlace::Keyring)
            }
            Err(KeyError::NoKeyring) => {
                let path = self.file()?;
                write_private(path, key.expose())
                    .map_err(|e| KeyError::Failed(format!("{}: {e}", path.display())))?;
                Ok(KeyPlace::File)
            }
            Err(e) => Err(e),
        }
    }

    pub fn read(&self, place: KeyPlace, ask: bool) -> Result<ApiKey, KeyError> {
        match place {
            KeyPlace::Keyring => self.keyring.read(ask),
            KeyPlace::File => {
                let path = self.file()?;
                let text = match std::fs::read_to_string(path) {
                    Ok(text) => text,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        return Err(KeyError::Missing);
                    }
                    Err(e) => return Err(KeyError::Failed(format!("{}: {e}", path.display()))),
                };
                ApiKey::new(&text).ok_or(KeyError::Missing)
            }
        }
    }

    pub fn remove(&self, place: KeyPlace) -> Result<(), KeyError> {
        match place {
            KeyPlace::Keyring => match self.keyring.remove() {
                Ok(()) | Err(KeyError::Missing) => Ok(()),
                Err(e) => Err(e),
            },
            KeyPlace::File => self.remove_file(),
        }
    }

    fn remove_file(&self) -> Result<(), KeyError> {
        let path = self.file()?;
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(KeyError::Failed(format!("{}: {e}", path.display())))
            }
            _ => Ok(()),
        }
    }
}

/// Writes `text` next to `path` with mode 0600, then renames it over `path`, so a reader never
/// sees half a key. A failure leaves no temporary file.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("key.tmp");
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut file| {
            // An old temporary file keeps its own mode.
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            file.write_all(text.as_bytes())
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// The Secret Service of the desktop: GNOME Keyring, KWallet or KeePassXC.
#[cfg(target_os = "linux")]
mod system {
    use super::{ApiKey, KeyError, Keyring};
    use oo7::dbus::{Collection, Error, Item, Service};
    use oo7::zbus;
    use std::collections::HashMap;
    use std::future::Future;
    use std::time::Duration;

    /// A play waits for this one, so it is short.
    const QUIET: Duration = Duration::from_secs(2);
    /// The owner types a password.
    const ASKING: Duration = Duration::from_secs(90);
    const LABEL: &str = "AgentSI: ElevenLabs API key";

    pub struct System;

    fn attributes() -> HashMap<&'static str, &'static str> {
        HashMap::from([("application", "agentsi"), ("service", "elevenlabs")])
    }

    /// Runs `work` to its end on this thread, for at most `limit`.
    fn run<T>(
        limit: Duration,
        work: impl Future<Output = Result<T, KeyError>>,
    ) -> Result<T, KeyError> {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|e| KeyError::Failed(e.to_string()))?
            .block_on(async {
                tokio::time::timeout(limit, work)
                    .await
                    .unwrap_or(Err(KeyError::Failed("the keyring does not answer".into())))
            })
    }

    fn failed(e: Error) -> KeyError {
        match e {
            Error::Dismissed => KeyError::Locked,
            Error::Service(oo7::dbus::ServiceError::IsLocked(_)) => KeyError::Locked,
            Error::NotFound(_) | Error::Deleted => KeyError::Missing,
            e => KeyError::Failed(format!("the keyring failed: {e}")),
        }
    }

    /// The session has no bus, or no program on it keeps secrets. A keyring that does not answer
    /// is another thing: it can hold a key.
    fn is_absent(e: &zbus::Error) -> bool {
        use std::io::ErrorKind::{ConnectionRefused, NotFound};
        match e {
            zbus::Error::Address(_) => true,
            zbus::Error::InputOutput(e) | zbus::Error::Connection(e, ..) => {
                matches!(e.kind(), NotFound | ConnectionRefused)
            }
            zbus::Error::MethodError(name, ..) => name
                .as_str()
                .strip_prefix("org.freedesktop.DBus.Error.")
                .is_some_and(|n| {
                    n == "ServiceUnknown" || n == "NameHasNoOwner" || n.starts_with("Spawn.")
                }),
            zbus::Error::FDO(e) => matches!(
                **e,
                zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)
            ),
            _ => false,
        }
    }

    async fn service() -> Result<Service, KeyError> {
        Service::new().await.map_err(|e| match &e {
            Error::ZBus(z) | Error::Service(oo7::dbus::ServiceError::ZBus(z)) if is_absent(z) => {
                eprintln!("core: this session has no keyring: {e}");
                KeyError::NoKeyring
            }
            _ => failed(e),
        })
    }

    async fn unlock(collection: &Collection, ask: bool) -> Result<(), KeyError> {
        if collection.is_locked().await.map_err(failed)? {
            if !ask {
                return Err(KeyError::Locked);
            }
            collection.unlock(None).await.map_err(failed)?;
        }
        Ok(())
    }

    /// The stored item, with its collection unlocked.
    async fn item(service: &Service, ask: bool) -> Result<Item, KeyError> {
        let collection = service
            .with_alias(Service::DEFAULT_COLLECTION)
            .await
            .map_err(failed)?
            .ok_or(KeyError::Missing)?;
        unlock(&collection, ask).await?;
        let items = collection
            .search_items(&attributes())
            .await
            .map_err(failed)?;
        items.into_iter().next().ok_or(KeyError::Missing)
    }

    impl Keyring for System {
        fn store(&self, key: &ApiKey) -> Result<(), KeyError> {
            run(ASKING, async {
                let service = service().await?;
                let collection = service.default_collection().await.map_err(failed)?;
                unlock(&collection, true).await?;
                collection
                    .create_item(LABEL, &attributes(), key.expose(), true, None)
                    .await
                    .map_err(failed)?;
                Ok(())
            })
        }

        fn read(&self, ask: bool) -> Result<ApiKey, KeyError> {
            run(if ask { ASKING } else { QUIET }, async {
                let service = service().await?;
                let secret = item(&service, ask).await?.secret().await.map_err(failed)?;
                std::str::from_utf8(secret.as_bytes())
                    .ok()
                    .and_then(ApiKey::new)
                    .ok_or(KeyError::Missing)
            })
        }

        fn remove(&self) -> Result<(), KeyError> {
            run(ASKING, async {
                let service = service().await?;
                item(&service, true)
                    .await?
                    .delete(None)
                    .await
                    .map_err(failed)
            })
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use super::{ApiKey, KeyError, Keyring};

    pub struct System;

    impl Keyring for System {
        fn store(&self, _: &ApiKey) -> Result<(), KeyError> {
            Err(KeyError::NoKeyring)
        }

        fn read(&self, _: bool) -> Result<ApiKey, KeyError> {
            Err(KeyError::NoKeyring)
        }

        fn remove(&self) -> Result<(), KeyError> {
            Err(KeyError::NoKeyring)
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    /// A keyring in memory. `Err` is what each call answers.
    #[derive(Clone)]
    pub struct Fake(pub Arc<Mutex<Result<Option<ApiKey>, KeyError>>>);

    impl Fake {
        pub fn new(state: Result<Option<ApiKey>, KeyError>) -> Fake {
            Fake(Arc::new(Mutex::new(state)))
        }
    }

    impl Keyring for Fake {
        fn store(&self, key: &ApiKey) -> Result<(), KeyError> {
            let mut state = self.0.lock().unwrap();
            state.clone()?;
            *state = Ok(Some(key.clone()));
            Ok(())
        }

        fn read(&self, _: bool) -> Result<ApiKey, KeyError> {
            self.0.lock().unwrap().clone()?.ok_or(KeyError::Missing)
        }

        fn remove(&self) -> Result<(), KeyError> {
            let mut state = self.0.lock().unwrap();
            state.clone()?;
            *state = Ok(None);
            Ok(())
        }
    }

    fn key(text: &str) -> ApiKey {
        ApiKey::new(text).unwrap()
    }

    #[test]
    fn a_system_with_no_keyring_gets_a_file_that_only_the_owner_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agentsi/elevenlabs.key");
        let keys = Keys::new(
            Box::new(Fake::new(Err(KeyError::NoKeyring))),
            Ok(path.clone()),
        );
        assert_eq!(keys.store(&key("sk_first_key")), Ok(KeyPlace::File));
        let mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(), 0o600);
        // A file that somebody opened up closes again with the next key.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(keys.store(&key("sk_second_key")), Ok(KeyPlace::File));
        assert_eq!(mode(), 0o600);
        assert_eq!(keys.read(KeyPlace::File, false), Ok(key("sk_second_key")));
        keys.remove(KeyPlace::File).unwrap();
        assert!(!path.exists());
        assert_eq!(keys.read(KeyPlace::File, false), Err(KeyError::Missing));
        assert_eq!(
            keys.remove(KeyPlace::File),
            Ok(()),
            "a second remove is fine"
        );
    }

    #[test]
    fn a_key_in_a_keyring_that_is_gone_is_not_called_deleted() {
        let keys = Keys::new(
            Box::new(Fake::new(Err(KeyError::NoKeyring))),
            Err("x".into()),
        );
        assert_eq!(keys.remove(KeyPlace::Keyring), Err(KeyError::NoKeyring));
    }

    #[test]
    fn a_keyring_replaces_the_file_and_a_locked_one_never_falls_back_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("elevenlabs.key");
        std::fs::write(&path, "sk_from_before").unwrap();
        let ring = Fake::new(Ok(None));
        let keys = Keys::new(Box::new(ring.clone()), Ok(path.clone()));
        assert_eq!(keys.store(&key("sk_first_key")), Ok(KeyPlace::Keyring));
        assert!(!path.exists(), "the old copy goes");
        *ring.0.lock().unwrap() = Err(KeyError::Locked);
        assert_eq!(keys.store(&key("sk_second_key")), Err(KeyError::Locked));
        assert_eq!(keys.read(KeyPlace::Keyring, false), Err(KeyError::Locked));
        assert_eq!(keys.remove(KeyPlace::Keyring), Err(KeyError::Locked));
        assert!(!path.exists());
    }
}
