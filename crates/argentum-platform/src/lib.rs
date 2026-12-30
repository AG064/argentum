// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use argentum_security::SecretValue;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[cfg(target_os = "android")]
mod android_app;
#[cfg(any(target_os = "android", test))]
mod android_authority;
mod android_secret_store;
mod android_shared_storage;
mod android_workspace;
mod authority;
mod clock;
mod hardware;
mod report;
#[cfg(target_os = "android")]
pub use android_app::AndroidApp;
pub use android_secret_store::AndroidSecretStore;
pub use android_shared_storage::{
    shared_path_from_tree, shared_workspace_at_start, validate_shared_workspace,
    SharedWorkspaceRefusal, SharedWorkspaceStart, ValidatedSharedWorkspace,
    EXTERNAL_STORAGE_AUTHORITY,
};
pub use android_workspace::android_app_private_workspace;
#[cfg(target_os = "android")]
pub use android_workspace::android_app_private_workspace_for_app;
pub use android_workspace::ValidatedAndroidAppPaths;
#[cfg(all(unix, not(target_os = "android")))]
pub use authority::UnixCurrentUserBridge;
#[cfg(windows)]
pub use authority::WindowsCurrentUserBridge;
pub use authority::{
    AuthorityDependentService, PlatformAuthorityBridge, PlatformAuthorityBroker,
    PlatformAuthorityFuture, PlatformAuthorityLease, PlatformCapabilityProbe,
};
pub use clock::local_offset_seconds;
pub use hardware::{detect_hardware, GpuInfo, HardwareInfo};
pub use report::issue_report_url;

const MAX_WORKSPACE_CONFIG_BYTES: u64 = 8 * 1024;
const DATA_DIR_ENV: &str = "ARGENTUM_DATA_DIR";
pub const SECRET_SERVICE: &str = "com.argentum.Argentum";
/// Where this install keeps its device identity in the credential store.
pub const DEVICE_IDENTITY_SECRET_KEY: &str = "device/identity-ed25519";

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("the operating system did not provide an application data directory")]
    MissingDataDirectory,
    #[error("ARGENTUM_DATA_DIR must be an absolute path")]
    DataDirectoryOverrideNotAbsolute,
    #[error("secure storage is not available in this build")]
    SecureStorageUnavailable,
    #[error("secure storage operation failed: {0}")]
    SecureStorage(String),
    #[error("the saved workspace configuration is invalid")]
    InvalidWorkspaceConfiguration,
    #[error("the selected workspace is not an accessible directory")]
    WorkspaceUnavailable,
    #[error("the provider credential profile ID is invalid")]
    InvalidProviderCredentialProfile,
    #[error("the operating system credential prompt is not available in this build")]
    CredentialPromptUnavailable,
    #[error("the operating system credential prompt was cancelled")]
    CredentialPromptCancelled,
    #[error("the Android secret vault is unavailable")]
    VaultUnavailable,
    #[error("the Android secret vault is corrupt or uses an unsupported format")]
    VaultCorrupt,
    #[error("the Android secret vault is too large")]
    VaultTooLarge,
    #[error("the Android secret vault passphrase is invalid")]
    VaultPassphraseInvalid,
    #[error("the Android secret vault could not authenticate")]
    VaultAuthenticationFailed,
    #[error("the Android secret vault key is invalid")]
    VaultKeyInvalid,
    #[error("the Android secret vault value is invalid")]
    VaultValueInvalid,
    #[error("the platform authority probe is invalid")]
    InvalidAuthorityProbe,
    #[error("the operating system authority identity probe failed")]
    AuthorityIdentityProbeFailed,
    #[error("the initial authority generation must have ordinal 1")]
    InvalidInitialAuthorityGeneration,
    #[error("platform authority identifier generation failed")]
    AuthorityIdentifierUnavailable,
    #[error("the authority-dependent service ID is invalid")]
    InvalidAuthorityServiceId,
    #[error("the authority-dependent service ID does not match the mounted ID")]
    AuthorityDependentIdMismatch,
    #[error("the authority-dependent service is already mounted")]
    DuplicateAuthorityDependent,
    #[error("platform authority admission is closed")]
    AuthorityAdmissionClosed,
    #[error("platform authority is unavailable")]
    AuthorityUnavailable,
    #[error("platform authority lifecycle operation failed")]
    AuthorityLifecycleFailed,
    #[error("platform authority release was cancelled")]
    AuthorityReleaseCancelled,
    #[error("platform authority release failed")]
    AuthorityReleaseFailed,
    #[error("authority-dependent cleanup failed for '{service_id}'")]
    AuthorityDependentCleanup { service_id: String },
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub database: PathBuf,
    pub logs_dir: PathBuf,
    pub workspace_config: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self, PlatformError> {
        Self::discover_with_override(std::env::var_os(DATA_DIR_ENV).as_deref().map(Path::new))
    }

    fn discover_with_override(override_path: Option<&Path>) -> Result<Self, PlatformError> {
        if let Some(path) = override_path {
            if !path.is_absolute() {
                return Err(PlatformError::DataDirectoryOverrideNotAbsolute);
            }
            return Ok(Self::from_data_dir(path));
        }

        let dirs = ProjectDirs::from("com", "Argentum", "Argentum")
            .ok_or(PlatformError::MissingDataDirectory)?;
        Ok(Self::from_data_dir(dirs.data_dir()))
    }

    pub fn from_data_dir(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            database: data_dir.join("argentum.db"),
            logs_dir: data_dir.join("logs"),
            workspace_config: data_dir.join("workspace.json"),
            data_dir,
        }
    }

    /// The paths to use when a database is named explicitly. The workspace
    /// choice for another database is kept next to it, as
    /// `<database file>.workspace.json`, so setting it up never replaces the
    /// choice the desktop app saved. This app's own database keeps its own.
    pub fn for_database(&self, database: &Path) -> Self {
        let parent = match database.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let resolved = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let Some(name) = database.file_name() else {
            return self.clone();
        };
        if Some(name) == self.database.file_name() && resolved(parent) == resolved(&self.data_dir) {
            return self.clone();
        }
        let mut config = name.to_os_string();
        config.push(".workspace.json");
        Self {
            data_dir: parent.to_path_buf(),
            database: database.to_path_buf(),
            logs_dir: self.logs_dir.clone(),
            workspace_config: parent.join(config),
        }
    }

    pub fn load_workspace(&self) -> Result<Option<PathBuf>, PlatformError> {
        let metadata = match fs::symlink_metadata(&self.workspace_config) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(PlatformError::InvalidWorkspaceConfiguration),
        };
        if metadata_is_path_redirect(&metadata)
            || !metadata.is_file()
            || metadata.len() > MAX_WORKSPACE_CONFIG_BYTES
        {
            return Err(PlatformError::InvalidWorkspaceConfiguration);
        }
        let file = File::open(&self.workspace_config)
            .map_err(|_| PlatformError::InvalidWorkspaceConfiguration)?;
        let mut payload = String::new();
        file.take(MAX_WORKSPACE_CONFIG_BYTES + 1)
            .read_to_string(&mut payload)
            .map_err(|_| PlatformError::InvalidWorkspaceConfiguration)?;
        if payload.len() as u64 > MAX_WORKSPACE_CONFIG_BYTES {
            return Err(PlatformError::InvalidWorkspaceConfiguration);
        }
        let config = serde_json::from_str::<WorkspaceConfig>(&payload)
            .map_err(|_| PlatformError::InvalidWorkspaceConfiguration)?;
        validate_workspace(&config.path).map(Some)
    }

    pub fn save_workspace(&self, workspace: impl AsRef<Path>) -> Result<PathBuf, PlatformError> {
        self.save_workspace_with_operation_hooks(workspace, None, || {}, || {})
    }

    pub(crate) fn save_workspace_with_operation_hooks<F, G>(
        &self,
        workspace: impl AsRef<Path>,
        operation_marker: Option<&str>,
        after_canonicalize: F,
        after_commit: G,
    ) -> Result<PathBuf, PlatformError>
    where
        F: FnOnce(),
        G: FnOnce(),
    {
        let canonical = validate_workspace(workspace.as_ref())?;
        after_canonicalize();
        fs::create_dir_all(&self.data_dir)
            .map_err(|_| PlatformError::InvalidWorkspaceConfiguration)?;
        let temporary = self.workspace_config.with_file_name(format!(
            "{}.{}.{}.tmp",
            self.workspace_config
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("workspace.json"),
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        let payload = serde_json::to_vec(&WorkspaceConfig {
            path: canonical.clone(),
            operation_marker: operation_marker.map(str::to_owned),
        })
        .map_err(|_| PlatformError::InvalidWorkspaceConfiguration)?;
        let mut file = OpenOptions::new()
            .create(true)
            .create_new(true)
            .truncate(true)
            .write(true)
            .open(&temporary)
            .map_err(|_| PlatformError::InvalidWorkspaceConfiguration)?;
        if file
            .write_all(&payload)
            .and_then(|_| file.sync_all())
            .is_err()
        {
            drop(file);
            let _ = fs::remove_file(&temporary);
            return Err(PlatformError::InvalidWorkspaceConfiguration);
        }
        drop(file);
        if let Ok(metadata) = fs::symlink_metadata(&self.workspace_config) {
            if metadata_is_path_redirect(&metadata) || !metadata.is_file() {
                let _ = fs::remove_file(&temporary);
                return Err(PlatformError::InvalidWorkspaceConfiguration);
            }
            fs::remove_file(&self.workspace_config).map_err(|_| {
                let _ = fs::remove_file(&temporary);
                PlatformError::InvalidWorkspaceConfiguration
            })?;
        }
        if fs::rename(&temporary, &self.workspace_config).is_err() {
            let _ = fs::remove_file(&temporary);
            return Err(PlatformError::InvalidWorkspaceConfiguration);
        }
        after_commit();
        Ok(canonical)
    }

    pub fn clear_workspace(&self) -> Result<(), PlatformError> {
        if let Ok(metadata) = fs::symlink_metadata(&self.workspace_config) {
            if metadata_is_path_redirect(&metadata) || !metadata.is_file() {
                return Err(PlatformError::InvalidWorkspaceConfiguration);
            }
        }
        match fs::remove_file(&self.workspace_config) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(PlatformError::InvalidWorkspaceConfiguration),
        }
    }
}

fn metadata_is_path_redirect(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink() || metadata_is_reparse_point(metadata)
}

#[cfg(windows)]
fn metadata_is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn metadata_is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

#[derive(Debug, Serialize, Deserialize)]
struct WorkspaceConfig {
    path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    operation_marker: Option<String>,
}

/// The same check [`AppPaths::save_workspace`] makes, for a folder the owner
/// typed or picked before it is saved: the path must resolve to an accessible
/// directory. Returns the resolved path.
pub fn check_workspace_folder(path: impl AsRef<Path>) -> Result<PathBuf, PlatformError> {
    validate_workspace(path.as_ref())
}

/// Where [`default_project_folder`] would be, without creating it: an
/// `Argentum` folder in the owner's Documents folder, or in the home folder
/// of a system that names no Documents folder.
pub fn default_project_folder_path() -> Option<PathBuf> {
    let folders = directories::UserDirs::new()?;
    let among = folders.document_dir().unwrap_or(folders.home_dir());
    Some(among.join(DEFAULT_PROJECT_FOLDER))
}

/// The folder of [`default_project_folder_path`], created when it is missing.
/// The desktop app offers it at the first start for an owner who has no
/// project folder yet. Returns the resolved path.
pub fn default_project_folder() -> Option<PathBuf> {
    make_project_folder(&default_project_folder_path()?)
}

const DEFAULT_PROJECT_FOLDER: &str = "Argentum";

fn make_project_folder(folder: &Path) -> Option<PathBuf> {
    fs::create_dir_all(folder).ok()?;
    validate_workspace(folder).ok()
}

fn validate_workspace(path: &Path) -> Result<PathBuf, PlatformError> {
    let canonical = fs::canonicalize(path).map_err(|_| PlatformError::WorkspaceUnavailable)?;
    if !canonical.is_dir() {
        return Err(PlatformError::WorkspaceUnavailable);
    }
    Ok(canonical)
}

pub fn provider_credential_key(profile_id: &str) -> Result<String, PlatformError> {
    let profile_id = profile_id.trim();
    if profile_id.is_empty()
        || profile_id.len() > 64
        || !profile_id.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
    {
        return Err(PlatformError::InvalidProviderCredentialProfile);
    }
    Ok(format!("provider/{profile_id}"))
}

pub fn credential_prompt_target(profile_id: &str) -> Result<String, PlatformError> {
    let key = provider_credential_key(profile_id)?;
    let target = format!("{SECRET_SERVICE}/{key}");
    if target.len() > 256 {
        return Err(PlatformError::InvalidProviderCredentialProfile);
    }
    Ok(target)
}

#[cfg(windows)]
pub fn prompt_provider_credential(profile_id: &str) -> Result<SecretValue, PlatformError> {
    use std::mem::size_of;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::ERROR_CANCELLED;
    use windows_sys::Win32::Security::Credentials::{
        CredUIPromptForCredentialsW, CREDUI_FLAGS_DO_NOT_PERSIST, CREDUI_FLAGS_GENERIC_CREDENTIALS,
        CREDUI_FLAGS_PASSWORD_ONLY_OK, CREDUI_INFOW,
    };
    use zeroize::Zeroizing;

    const USERNAME_CAPACITY: usize = 256;
    const PASSWORD_CAPACITY: usize = 16 * 1024;
    const CREDENTIAL_PROMPT_FLAGS: u32 = CREDUI_FLAGS_GENERIC_CREDENTIALS
        | CREDUI_FLAGS_PASSWORD_ONLY_OK
        | CREDUI_FLAGS_DO_NOT_PERSIST;

    let target = credential_prompt_target(profile_id)?;
    let mut target_wide = target.encode_utf16().collect::<Vec<_>>();
    target_wide.push(0);
    let mut username = Zeroizing::new(vec![0u16; USERNAME_CAPACITY]);
    let mut profile_wide = profile_id.encode_utf16().collect::<Vec<_>>();
    if profile_wide.len() + 1 > username.len() {
        return Err(PlatformError::InvalidProviderCredentialProfile);
    }
    username[..profile_wide.len()].copy_from_slice(&profile_wide);
    let mut password = Zeroizing::new(vec![0u16; PASSWORD_CAPACITY]);
    let mut save = 0;
    let prompt_info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: null_mut(),
        pszMessageText: null(),
        pszCaptionText: null(),
        hbmBanner: null_mut(),
    };
    let result = unsafe {
        CredUIPromptForCredentialsW(
            &prompt_info,
            target_wide.as_ptr(),
            null(),
            0,
            username.as_mut_ptr(),
            username.len() as u32,
            password.as_mut_ptr(),
            password.len() as u32,
            &mut save,
            CREDENTIAL_PROMPT_FLAGS,
        )
    };
    profile_wide.zeroize();
    if result == ERROR_CANCELLED {
        return Err(PlatformError::CredentialPromptCancelled);
    }
    if result != 0 {
        return Err(PlatformError::SecureStorage(format!(
            "credential prompt failed with Windows error {result}"
        )));
    }
    let username_end = username
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(username.len());
    if String::from_utf16(&username[..username_end])
        .ok()
        .as_deref()
        != Some(profile_id)
    {
        return Err(PlatformError::SecureStorage(
            "credential prompt returned an unexpected profile ID".into(),
        ));
    }
    let password_end = password
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(password.len());
    let value = Zeroizing::new(String::from_utf16(&password[..password_end]).map_err(|_| {
        PlatformError::SecureStorage("credential prompt returned invalid text".into())
    })?);
    if value.trim().is_empty() {
        return Err(PlatformError::SecureStorage(
            "credential prompt returned an empty credential".into(),
        ));
    }
    Ok(SecretValue::new(value.as_str()))
}

#[cfg(not(windows))]
pub fn prompt_provider_credential(_profile_id: &str) -> Result<SecretValue, PlatformError> {
    Err(PlatformError::CredentialPromptUnavailable)
}

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError>;
    fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError>;
    fn delete(&self, key: &str) -> Result<(), PlatformError>;

    /// False for a key this store never accepts, so no value can be saved
    /// under it. A store that accepts any key keeps the default.
    fn can_hold(&self, _key: &str) -> bool {
        true
    }
}

#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "ios",
    target_os = "linux"
))]
#[derive(Debug, Clone)]
pub struct OsSecretStore {
    service: String,
}

#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "ios",
    target_os = "linux"
))]
impl OsSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, PlatformError> {
        keyring::Entry::new(&self.service, key)
            .map_err(|error| PlatformError::SecureStorage(error.to_string()))
    }
}

#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "ios",
    target_os = "linux"
))]
impl SecretStore for OsSecretStore {
    fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
        match self.entry(key)?.get_password() {
            Ok(value) => Ok(Some(SecretValue::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(PlatformError::SecureStorage(error.to_string())),
        }
    }

    fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError> {
        self.entry(key)?
            .set_password(value.expose())
            .map_err(|error| PlatformError::SecureStorage(error.to_string()))
    }

    fn delete(&self, key: &str) -> Result<(), PlatformError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(PlatformError::SecureStorage(error.to_string())),
        }
    }
}

pub fn default_secret_store(service: impl Into<String>) -> Arc<dyn SecretStore> {
    #[cfg(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "linux"
    ))]
    {
        Arc::new(OsSecretStore::new(service))
    }

    #[cfg(target_os = "android")]
    {
        let _ = service;
        let Ok(passphrase) = std::env::var("ARGENTUM_VAULT_PASSPHRASE") else {
            return Arc::new(UnavailableSecretStore);
        };
        let passphrase = SecretValue::new(passphrase);
        let Ok(paths) = AppPaths::discover() else {
            return Arc::new(UnavailableSecretStore);
        };
        match AndroidVaultSecretStore::new(paths.data_dir.join("secrets.vault"), passphrase) {
            Ok(store) => Arc::new(store),
            Err(_) => Arc::new(UnavailableSecretStore),
        }
    }

    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        let _ = service;
        Arc::new(UnavailableSecretStore)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableSecretStore;

impl SecretStore for UnavailableSecretStore {
    fn get(&self, _key: &str) -> Result<Option<SecretValue>, PlatformError> {
        Err(PlatformError::SecureStorageUnavailable)
    }

    fn set(&self, _key: &str, _value: SecretValue) -> Result<(), PlatformError> {
        Err(PlatformError::SecureStorageUnavailable)
    }

    fn delete(&self, _key: &str) -> Result<(), PlatformError> {
        Err(PlatformError::SecureStorageUnavailable)
    }
}

const VAULT_MAGIC: &[u8; 8] = b"AGVAULT1";
const VAULT_VERSION: u8 = 1;
const VAULT_SALT_BYTES: usize = 16;
const VAULT_NONCE_BYTES: usize = 24;
const VAULT_LENGTH_BYTES: usize = 4;
const VAULT_HEADER_BYTES: usize =
    VAULT_MAGIC.len() + 1 + VAULT_SALT_BYTES + VAULT_NONCE_BYTES + VAULT_LENGTH_BYTES;
const VAULT_AAD: &[u8] = b"com.argentum.Argentum/android-vault/v1";
const MAX_VAULT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_VAULT_PLAINTEXT_BYTES: usize = 4 * 1024 * 1024;
const MAX_VAULT_ENTRIES: usize = 128;
const MAX_VAULT_KEY_BYTES: usize = 256;
const MAX_VAULT_VALUE_BYTES: usize = 16 * 1024;

#[derive(Clone)]
pub struct AndroidVaultSecretStore {
    path: PathBuf,
    passphrase: SecretValue,
    values: Arc<Mutex<BTreeMap<String, SecretValue>>>,
}

impl std::fmt::Debug for AndroidVaultSecretStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AndroidVaultSecretStore")
            .field("path", &self.path)
            .field(
                "entry_count",
                &self
                    .values
                    .lock()
                    .map(|values| values.len())
                    .unwrap_or_default(),
            )
            .finish_non_exhaustive()
    }
}

impl AndroidVaultSecretStore {
    pub fn new(path: impl AsRef<Path>, passphrase: SecretValue) -> Result<Self, PlatformError> {
        let path = validate_vault_path(path.as_ref())?;
        validate_vault_passphrase(&passphrase)?;
        let values = load_vault_values(&path, &passphrase)?;
        Ok(Self {
            path,
            passphrase,
            values: Arc::new(Mutex::new(values)),
        })
    }

    fn persist(&self, values: &BTreeMap<String, SecretValue>) -> Result<(), PlatformError> {
        let encoded = encode_vault(values, &self.passphrase)?;
        write_vault_file(&self.path, &encoded)
    }
}

impl SecretStore for AndroidVaultSecretStore {
    fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
        validate_vault_key(key)?;
        let values = self
            .values
            .lock()
            .map_err(|_| PlatformError::VaultUnavailable)?;
        Ok(values.get(key).cloned())
    }

    fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError> {
        validate_vault_key(key)?;
        validate_vault_value(&value)?;
        let mut updated = self
            .values
            .lock()
            .map_err(|_| PlatformError::VaultUnavailable)?
            .clone();
        updated.insert(key.to_owned(), value);
        self.persist(&updated)?;
        *self
            .values
            .lock()
            .map_err(|_| PlatformError::VaultUnavailable)? = updated;
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), PlatformError> {
        validate_vault_key(key)?;
        let mut updated = self
            .values
            .lock()
            .map_err(|_| PlatformError::VaultUnavailable)?
            .clone();
        if updated.remove(key).is_none() {
            return Ok(());
        }
        self.persist(&updated)?;
        *self
            .values
            .lock()
            .map_err(|_| PlatformError::VaultUnavailable)? = updated;
        Ok(())
    }

    fn can_hold(&self, key: &str) -> bool {
        validate_vault_key(key).is_ok()
    }
}

#[derive(Debug, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct VaultEntry {
    key: String,
    value: String,
}

fn validate_vault_path(path: &Path) -> Result<PathBuf, PlatformError> {
    if !path.is_absolute()
        || path.as_os_str().to_string_lossy().len() > 2_048
        || path.file_name().is_none()
    {
        return Err(PlatformError::VaultUnavailable);
    }
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(PlatformError::VaultCorrupt);
        }
    }
    Ok(path.to_path_buf())
}

fn validate_vault_passphrase(passphrase: &SecretValue) -> Result<(), PlatformError> {
    let value = passphrase.expose();
    if value.trim().is_empty() || value.len() < 8 || value.len() > 4 * 1024 {
        return Err(PlatformError::VaultPassphraseInvalid);
    }
    Ok(())
}

fn validate_vault_key(key: &str) -> Result<(), PlatformError> {
    if key.is_empty()
        || key.len() > MAX_VAULT_KEY_BYTES
        || key.contains("//")
        || key
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || !key.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '/' | '-' | '_' | '.')
        })
    {
        return Err(PlatformError::VaultKeyInvalid);
    }
    Ok(())
}

fn validate_vault_value(value: &SecretValue) -> Result<(), PlatformError> {
    if value.expose().is_empty()
        || value.expose().len() > MAX_VAULT_VALUE_BYTES
        || value.expose().chars().any(char::is_control)
    {
        return Err(PlatformError::VaultValueInvalid);
    }
    Ok(())
}

fn load_vault_values(
    path: &Path,
    passphrase: &SecretValue,
) -> Result<BTreeMap<String, SecretValue>, PlatformError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(_) => return Err(PlatformError::VaultUnavailable),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(PlatformError::VaultCorrupt);
    }
    if metadata.len() > MAX_VAULT_BYTES {
        return Err(PlatformError::VaultTooLarge);
    }
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(|_| PlatformError::VaultUnavailable)?;
    file.take(MAX_VAULT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PlatformError::VaultUnavailable)?;
    if bytes.len() as u64 > MAX_VAULT_BYTES {
        return Err(PlatformError::VaultTooLarge);
    }
    decode_vault(&bytes, passphrase)
}

fn decode_vault(
    bytes: &[u8],
    passphrase: &SecretValue,
) -> Result<BTreeMap<String, SecretValue>, PlatformError> {
    if bytes.len() < VAULT_HEADER_BYTES || &bytes[..VAULT_MAGIC.len()] != VAULT_MAGIC {
        return Err(PlatformError::VaultCorrupt);
    }
    let version_offset = VAULT_MAGIC.len();
    if bytes[version_offset] != VAULT_VERSION {
        return Err(PlatformError::VaultCorrupt);
    }
    let salt_start = version_offset + 1;
    let nonce_start = salt_start + VAULT_SALT_BYTES;
    let length_start = nonce_start + VAULT_NONCE_BYTES;
    let ciphertext_start = length_start + VAULT_LENGTH_BYTES;
    let ciphertext_len = u32::from_le_bytes(
        bytes[length_start..ciphertext_start]
            .try_into()
            .map_err(|_| PlatformError::VaultCorrupt)?,
    ) as usize;
    if ciphertext_len < 16
        || ciphertext_len > MAX_VAULT_PLAINTEXT_BYTES.saturating_add(16)
        || ciphertext_start.saturating_add(ciphertext_len) != bytes.len()
    {
        return Err(PlatformError::VaultCorrupt);
    }
    // Read the nonce before the key exists, so a bad length cannot return
    // early past the key's zeroizing.
    let nonce = XNonce::try_from(&bytes[nonce_start..length_start])
        .map_err(|_| PlatformError::VaultCorrupt)?;
    let mut key = derive_vault_key(passphrase, &bytes[salt_start..nonce_start])?;
    let cipher =
        XChaCha20Poly1305::new_from_slice(&key).map_err(|_| PlatformError::VaultCorrupt)?;
    let plaintext = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &bytes[ciphertext_start..],
                aad: VAULT_AAD,
            },
        )
        .map_err(|_| PlatformError::VaultAuthenticationFailed);
    key.zeroize();
    let plaintext = Zeroizing::new(plaintext?);
    if plaintext.len() > MAX_VAULT_PLAINTEXT_BYTES {
        return Err(PlatformError::VaultTooLarge);
    }
    let entries = serde_json::from_slice::<Vec<VaultEntry>>(&plaintext)
        .map_err(|_| PlatformError::VaultCorrupt)?;
    if entries.len() > MAX_VAULT_ENTRIES {
        return Err(PlatformError::VaultCorrupt);
    }
    let mut values = BTreeMap::new();
    for entry in entries {
        let key = entry.key.clone();
        let value = SecretValue::new(entry.value.clone());
        validate_vault_key(&key)?;
        validate_vault_value(&value)?;
        if values.insert(key, value).is_some() {
            return Err(PlatformError::VaultCorrupt);
        }
    }
    Ok(values)
}

fn encode_vault(
    values: &BTreeMap<String, SecretValue>,
    passphrase: &SecretValue,
) -> Result<Vec<u8>, PlatformError> {
    if values.len() > MAX_VAULT_ENTRIES {
        return Err(PlatformError::VaultTooLarge);
    }
    let entries = values
        .iter()
        .map(|(key, value)| {
            validate_vault_key(key)?;
            validate_vault_value(value)?;
            Ok(VaultEntry {
                key: key.clone(),
                value: value.expose().to_owned(),
            })
        })
        .collect::<Result<Vec<_>, PlatformError>>()?;
    let plaintext =
        Zeroizing::new(serde_json::to_vec(&entries).map_err(|_| PlatformError::VaultUnavailable)?);
    if plaintext.len() > MAX_VAULT_PLAINTEXT_BYTES {
        return Err(PlatformError::VaultTooLarge);
    }
    let mut salt = [0u8; VAULT_SALT_BYTES];
    let mut nonce = [0u8; VAULT_NONCE_BYTES];
    getrandom::fill(&mut salt).map_err(|_| PlatformError::VaultUnavailable)?;
    getrandom::fill(&mut nonce).map_err(|_| PlatformError::VaultUnavailable)?;
    let mut key = derive_vault_key(passphrase, &salt)?;
    let cipher =
        XChaCha20Poly1305::new_from_slice(&key).map_err(|_| PlatformError::VaultUnavailable)?;
    let ciphertext = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &plaintext,
                aad: VAULT_AAD,
            },
        )
        .map_err(|_| PlatformError::VaultUnavailable);
    key.zeroize();
    let ciphertext = ciphertext?;
    if ciphertext.len() > u32::MAX as usize
        || VAULT_HEADER_BYTES.saturating_add(ciphertext.len()) as u64 > MAX_VAULT_BYTES
    {
        return Err(PlatformError::VaultTooLarge);
    }
    let mut output = Vec::with_capacity(VAULT_HEADER_BYTES + ciphertext.len());
    output.extend_from_slice(VAULT_MAGIC);
    output.push(VAULT_VERSION);
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&(ciphertext.len() as u32).to_le_bytes());
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

fn derive_vault_key(passphrase: &SecretValue, salt: &[u8]) -> Result<[u8; 32], PlatformError> {
    let params =
        Params::new(19 * 1024, 2, 1, Some(32)).map_err(|_| PlatformError::VaultUnavailable)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon
        .hash_password_into(passphrase.expose().as_bytes(), salt, &mut key)
        .map_err(|_| PlatformError::VaultUnavailable)?;
    Ok(key)
}

fn write_vault_file(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    if bytes.len() as u64 > MAX_VAULT_BYTES {
        return Err(PlatformError::VaultTooLarge);
    }
    let parent = path.parent().ok_or(PlatformError::VaultUnavailable)?;
    fs::create_dir_all(parent).map_err(|_| PlatformError::VaultUnavailable)?;
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(PlatformError::VaultCorrupt);
        }
    }
    let temporary = path.with_file_name(format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("vault"),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|_| PlatformError::VaultUnavailable)?;
    let write_result = file.write_all(bytes).and_then(|_| file.sync_all());
    if write_result.is_err() {
        drop(file);
        let _ = fs::remove_file(&temporary);
        return Err(PlatformError::VaultUnavailable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600)).is_err() {
            drop(file);
            let _ = fs::remove_file(&temporary);
            return Err(PlatformError::VaultUnavailable);
        }
    }
    drop(file);
    if replace_vault_file(&temporary, path).is_err() {
        let _ = fs::remove_file(&temporary);
        return Err(PlatformError::VaultUnavailable);
    }
    Ok(())
}

#[cfg(not(windows))]
fn replace_vault_file(temporary: &Path, path: &Path) -> std::io::Result<()> {
    fs::rename(temporary, path)
}

#[cfg(windows)]
fn replace_vault_file(temporary: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;

    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, ReplaceFileW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        REPLACEFILE_WRITE_THROUGH,
    };

    let mut temporary_wide = temporary.as_os_str().encode_wide().collect::<Vec<_>>();
    let mut path_wide = path.as_os_str().encode_wide().collect::<Vec<_>>();
    temporary_wide.push(0);
    path_wide.push(0);
    let result = unsafe {
        if path.exists() {
            ReplaceFileW(
                path_wide.as_ptr(),
                temporary_wide.as_ptr(),
                null(),
                REPLACEFILE_WRITE_THROUGH,
                null(),
                null(),
            )
        } else {
            MoveFileExW(
                temporary_wide.as_ptr(),
                path_wide.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_paths_discover_uses_an_absolute_data_dir_override() {
        let data = tempfile::tempdir().expect("data directory");
        let paths = AppPaths::discover_with_override(Some(data.path()))
            .expect("absolute data directory override");

        assert_eq!(paths.data_dir, data.path());
        assert_eq!(paths.database, data.path().join("argentum.db"));
        assert_eq!(paths.logs_dir, data.path().join("logs"));
        assert_eq!(paths.workspace_config, data.path().join("workspace.json"));
    }

    #[test]
    fn app_paths_discover_rejects_a_relative_data_dir_override() {
        let error = AppPaths::discover_with_override(Some(Path::new("relative-data")))
            .expect_err("relative data directory override");

        assert!(matches!(
            error,
            PlatformError::DataDirectoryOverrideNotAbsolute
        ));
        assert!(error.to_string().contains("absolute"));
    }

    #[test]
    fn app_paths_discover_without_override_keeps_project_dirs() {
        let dirs = ProjectDirs::from("com", "Argentum", "Argentum").expect("project directories");
        let paths = AppPaths::discover_with_override(None).expect("default data directory");

        assert_eq!(paths.data_dir, dirs.data_dir());
        assert_eq!(paths.database, dirs.data_dir().join("argentum.db"));
        assert_eq!(paths.logs_dir, dirs.data_dir().join("logs"));
        assert_eq!(
            paths.workspace_config,
            dirs.data_dir().join("workspace.json")
        );
    }

    #[test]
    fn a_named_database_keeps_its_workspace_choice_beside_it() {
        let app = tempfile::tempdir().expect("app data");
        let other = tempfile::tempdir().expect("other data");
        let first = tempfile::tempdir().expect("first workspace");
        let second = tempfile::tempdir().expect("second workspace");
        let defaults = AppPaths::from_data_dir(app.path());
        let saved = defaults.save_workspace(first.path()).expect("app choice");

        let named = defaults.for_database(&other.path().join("test.db"));
        assert_eq!(
            named.workspace_config,
            other.path().join("test.db.workspace.json")
        );
        let beside = named.save_workspace(second.path()).expect("named choice");

        assert_eq!(defaults.load_workspace().expect("app"), Some(saved));
        assert_eq!(named.load_workspace().expect("named"), Some(beside));
        assert_eq!(
            defaults.for_database(&defaults.database).workspace_config,
            defaults.workspace_config
        );
    }

    #[test]
    fn workspace_selection_persists_as_a_bounded_validated_path() {
        let data = tempfile::tempdir().expect("data directory");
        let workspace = tempfile::tempdir().expect("workspace");
        let paths = AppPaths {
            data_dir: data.path().to_path_buf(),
            database: data.path().join("argentum.db"),
            logs_dir: data.path().join("logs"),
            workspace_config: data.path().join("workspace.json"),
        };

        assert_eq!(paths.load_workspace().expect("empty config"), None);
        let saved = paths
            .save_workspace(workspace.path())
            .expect("save workspace");
        assert_eq!(
            saved,
            std::fs::canonicalize(workspace.path()).expect("canonical")
        );
        assert_eq!(paths.load_workspace().expect("load workspace"), Some(saved));
    }

    #[test]
    fn the_default_project_folder_is_created_once_and_kept() {
        let documents = tempfile::tempdir().expect("documents");
        let folder =
            make_project_folder(&documents.path().join(DEFAULT_PROJECT_FOLDER)).expect("created");
        assert_eq!(
            folder,
            std::fs::canonicalize(documents.path().join("Argentum")).expect("canonical")
        );
        std::fs::write(folder.join("notes.txt"), "kept").expect("file");
        assert_eq!(
            make_project_folder(&documents.path().join(DEFAULT_PROJECT_FOLDER)),
            Some(folder.clone())
        );
        assert!(folder.join("notes.txt").is_file());

        // A file where the folder should be is not opened as a project.
        let blocked = tempfile::tempdir().expect("blocked");
        std::fs::write(blocked.path().join("Argentum"), "file").expect("file");
        assert_eq!(
            make_project_folder(&blocked.path().join(DEFAULT_PROJECT_FOLDER)),
            None
        );

        // The offer names the folder without creating it.
        if let Some(offered) = default_project_folder_path() {
            assert!(offered.ends_with(DEFAULT_PROJECT_FOLDER));
        }
    }

    #[test]
    fn workspace_config_rejects_missing_or_malformed_paths() {
        let data = tempfile::tempdir().expect("data directory");
        let paths = AppPaths {
            data_dir: data.path().to_path_buf(),
            database: data.path().join("argentum.db"),
            logs_dir: data.path().join("logs"),
            workspace_config: data.path().join("workspace.json"),
        };
        std::fs::write(&paths.workspace_config, "not json").expect("malformed config");
        assert!(matches!(
            paths.load_workspace(),
            Err(PlatformError::InvalidWorkspaceConfiguration)
        ));
    }

    #[test]
    fn workspace_config_redirect_is_rejected_without_touching_its_target() {
        let data = tempfile::tempdir().expect("data directory");
        let workspace = tempfile::tempdir().expect("workspace");
        let outside = tempfile::tempdir().expect("outside directory");
        let target = outside.path().join("outside-config.json");
        std::fs::write(&target, b"unchanged").expect("outside marker");
        let paths = AppPaths::from_data_dir(data.path());
        if !create_workspace_config_link(&target, &paths.workspace_config) {
            return;
        }

        assert!(paths.load_workspace().is_err());
        assert!(paths.save_workspace(workspace.path()).is_err());
        assert!(paths.clear_workspace().is_err());
        assert_eq!(
            std::fs::read(&target).expect("outside marker remains"),
            b"unchanged"
        );
    }

    #[cfg(windows)]
    fn create_workspace_config_link(target: &Path, link: &Path) -> bool {
        std::os::windows::fs::symlink_file(target, link).is_ok()
    }

    #[cfg(unix)]
    fn create_workspace_config_link(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[cfg(not(any(windows, unix)))]
    fn create_workspace_config_link(_target: &Path, _link: &Path) -> bool {
        false
    }

    #[test]
    fn provider_credential_keys_are_scoped_to_safe_profile_ids() {
        assert_eq!(
            provider_credential_key("minimax").expect("credential key"),
            "provider/minimax"
        );
        assert!(provider_credential_key("../secret").is_err());
        assert!(provider_credential_key("provider/key").is_err());
    }

    #[test]
    fn credential_prompt_target_is_scoped_and_bounded() {
        assert_eq!(
            credential_prompt_target("minimax").expect("prompt target"),
            "com.argentum.Argentum/provider/minimax"
        );
        for profile_id in ["", "../secret", "provider/key"] {
            assert!(credential_prompt_target(profile_id).is_err());
        }
        let long_profile_id = "x".repeat(65);
        assert!(credential_prompt_target(&long_profile_id).is_err());
    }

    #[test]
    fn android_vault_round_trips_and_hides_plaintext() {
        let directory = tempfile::tempdir().expect("vault directory");
        let path = directory.path().join("vault.bin");
        let secret = "vault-secret-value";
        let vault =
            AndroidVaultSecretStore::new(&path, SecretValue::new("passphrase")).expect("new vault");
        vault
            .set("provider/openai", SecretValue::new(secret))
            .expect("write vault");
        assert_eq!(
            vault
                .get("provider/openai")
                .expect("read vault")
                .expect("secret")
                .expose(),
            secret
        );
        let bytes = std::fs::read(&path).expect("vault bytes");
        assert!(!bytes
            .windows(secret.len())
            .any(|window| window == secret.as_bytes()));

        drop(vault);
        let reopened = AndroidVaultSecretStore::new(&path, SecretValue::new("passphrase"))
            .expect("reopen vault");
        assert_eq!(
            reopened
                .get("provider/openai")
                .expect("read reopened vault")
                .expect("reopened secret")
                .expose(),
            secret
        );
    }

    #[test]
    fn android_vault_rejects_wrong_passphrase_corruption_and_oversized_files() {
        let directory = tempfile::tempdir().expect("vault directory");
        let path = directory.path().join("vault.bin");
        let vault =
            AndroidVaultSecretStore::new(&path, SecretValue::new("passphrase")).expect("new vault");
        vault
            .set("provider/deepseek", SecretValue::new("secret"))
            .expect("write vault");
        drop(vault);

        assert!(matches!(
            AndroidVaultSecretStore::new(&path, SecretValue::new("wrong-passphrase")),
            Err(PlatformError::VaultAuthenticationFailed)
        ));
        std::fs::write(&path, b"corrupt").expect("corrupt vault");
        assert!(matches!(
            AndroidVaultSecretStore::new(&path, SecretValue::new("passphrase")),
            Err(PlatformError::VaultCorrupt)
        ));
        let oversized = directory.path().join("oversized.bin");
        let file = File::create(&oversized).expect("oversized vault");
        file.set_len(MAX_VAULT_BYTES + 1).expect("set file size");
        drop(file);
        assert!(matches!(
            AndroidVaultSecretStore::new(&oversized, SecretValue::new("passphrase")),
            Err(PlatformError::VaultTooLarge)
        ));
    }

    #[test]
    fn android_vault_delete_and_replacement_leave_one_valid_file() {
        let directory = tempfile::tempdir().expect("vault directory");
        let path = directory.path().join("vault.bin");
        let vault =
            AndroidVaultSecretStore::new(&path, SecretValue::new("passphrase")).expect("new vault");
        vault
            .set("provider/minimax", SecretValue::new("first"))
            .expect("first write");
        vault
            .set("provider/minimax", SecretValue::new("second"))
            .expect("replacement write");
        vault.delete("provider/minimax").expect("delete");
        assert!(vault
            .get("provider/minimax")
            .expect("read deleted value")
            .is_none());
        let temporary_files = std::fs::read_dir(directory.path())
            .expect("vault directory entries")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
            .count();
        assert_eq!(temporary_files, 0);
    }
}

#[cfg(test)]
mod vault_compatibility_tests {
    use super::*;

    /// A vault written by Argentum 0.1.0 (argon2 0.5, chacha20poly1305 0.10),
    /// holding provider.fixture = fixture-secret-value under the passphrase
    /// "fixture passphrase". Later crate versions must still open it.
    const VAULT_0_1_0: &[&str] = &[
        "41475641554c5431010ab9554c47554e8a0f596b04b27f652f43eb41c1493e0516e999a4139e7b88",
        "121bdd34043a96edec4b0000004db1f0e483f2c176726073e62f95525a9bb33d1dc9a1509dddcfd6",
        "4dad81a76fdf650af373a8636ae8fb7e44fe5466a3f934fb553d192aaf8501a10212287dcbff6892",
        "94e0ec359dd6ae13",
    ];

    fn hex_bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn a_vault_written_by_0_1_0_still_opens() {
        let bytes = hex_bytes(&VAULT_0_1_0.concat());
        let values = decode_vault(&bytes, &SecretValue::new("fixture passphrase")).unwrap();
        assert_eq!(values.len(), 1);
        assert_eq!(
            values
                .get("provider.fixture")
                .map(|value| value.expose().to_owned()),
            Some("fixture-secret-value".to_owned())
        );
        assert!(matches!(
            decode_vault(&bytes, &SecretValue::new("wrong passphrase")),
            Err(PlatformError::VaultAuthenticationFailed)
        ));
    }

    #[test]
    fn the_vault_key_derivation_is_unchanged() {
        let key = derive_vault_key(&SecretValue::new("fixture passphrase"), &[7u8; 16]).unwrap();
        assert_eq!(
            key.to_vec(),
            hex_bytes("7ea5cc2148631b120d31e471d7b0613e62e0bc17c2e9126e3daec445ef3200de")
        );
    }
}
