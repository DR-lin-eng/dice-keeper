use dice_infrastructure::{OpenAiCompatibleProvider, PgRepository, SecretCipher};
use serde::Serialize;
use serde_json::Value;
use std::{env, fs, path::Path, sync::Arc};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct AppState {
    pub repo: Arc<PgRepository>,
    pub ai: Arc<OpenAiCompatibleProvider>,
    pub cipher: Arc<SecretCipher>,
    pub events: broadcast::Sender<ServerEvent>,
    pub config: Arc<Config>,
    pub onebot: Arc<crate::onebot::OneBotHub>,
    pub managed_napcats: Arc<crate::managed_qq::ManagedNapcatRegistry>,
    pub chat_media_client: reqwest::Client,
}

// Each managed slot is unique, so DB tests using the default slot serialize.
#[cfg(test)]
pub(crate) static MANAGED_CONNECTION_TEST_LOCK: tokio::sync::Mutex<()> =
    tokio::sync::Mutex::const_new(());

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind: String,
    pub public_url: String,
    pub session_secret: String,
    pub master_key: String,
    pub static_dir: String,
    pub onebot_token: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerEvent {
    pub event: &'static str,
    pub payload: Value,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let require_secure_secrets = match env::var("DICE_REQUIRE_SECURE_SECRETS") {
            Ok(value) => match value.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => true,
                "0" | "false" | "no" | "off" | "" => false,
                _ => anyhow::bail!(
                    "DICE_REQUIRE_SECURE_SECRETS must be true/false, yes/no, on/off, or 1/0"
                ),
            },
            Err(env::VarError::NotPresent) => false,
            Err(error) => return Err(error.into()),
        };
        let session_secret = env::var("DICE_SESSION_SECRET")
            .unwrap_or_else(|_| "development-session-secret-change-me".into());
        if session_secret.len() < 32 {
            anyhow::bail!("DICE_SESSION_SECRET must contain at least 32 characters");
        }
        let master_key = env::var("DICE_MASTER_KEY")
            .unwrap_or_else(|_| "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into());
        let database_url = env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://dice:dice@127.0.0.1:5432/dice".into());
        if require_secure_secrets {
            validate_secure_secrets(&database_url, &session_secret, &master_key)?;
        }
        Ok(Self {
            database_url,
            bind: env::var("DICE_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into()),
            public_url: env::var("DICE_PUBLIC_URL")
                .unwrap_or_else(|_| "http://localhost:8080".into()),
            session_secret,
            master_key,
            static_dir: env::var("DICE_STATIC_DIR").unwrap_or_else(|_| "frontend/dist".into()),
            onebot_token: secret_env_or_file("ONEBOT_ACCESS_TOKEN", "ONEBOT_ACCESS_TOKEN_FILE")?
                .unwrap_or_default(),
        })
    }
}

pub(crate) fn secret_env_or_file(
    value_name: &str,
    file_name: &str,
) -> anyhow::Result<Option<String>> {
    if let Some(value) = env::var(value_name)
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        return Ok(Some(value));
    }
    let Some(path) = env::var_os(file_name).filter(|path| !path.is_empty()) else {
        return Ok(None);
    };
    read_bounded_secret_file(Path::new(&path))
        .map(Some)
        .map_err(|error| anyhow::anyhow!("cannot read {file_name}: {error}"))
}

fn read_bounded_secret_file(path: &Path) -> std::io::Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_file() || metadata.len() > 4096 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "secret path must be a regular file no larger than 4096 bytes",
        ));
    }
    let value = fs::read_to_string(path)?;
    let value = value.trim_end_matches(['\r', '\n']).to_owned();
    if value.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "secret file is empty",
        ));
    }
    Ok(value)
}

fn validate_secure_secrets(
    database_url: &str,
    session_secret: &str,
    master_key: &str,
) -> anyhow::Result<()> {
    if session_secret == "development-session-secret-change-me"
        || looks_like_placeholder(session_secret)
    {
        anyhow::bail!("DICE_SESSION_SECRET must be replaced with a random production value");
    }
    if master_key == "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
        || looks_like_placeholder(master_key)
    {
        anyhow::bail!("DICE_MASTER_KEY must be replaced with a random production value");
    }
    let database = url::Url::parse(database_url)
        .map_err(|_| anyhow::anyhow!("DATABASE_URL must be a valid URL"))?;
    let password = database.password().unwrap_or_default();
    if password.is_empty() || password == "dice" || looks_like_placeholder(password) {
        anyhow::bail!("DATABASE_URL must contain a non-default database password");
    }
    Ok(())
}

fn looks_like_placeholder(value: &str) -> bool {
    let normalized = value.trim().to_ascii_lowercase();
    normalized.starts_with("replace-with-")
        || normalized.contains("change-me")
        || normalized.contains("changeme")
}

impl AppState {
    pub async fn new(config: Config) -> anyhow::Result<Self> {
        let repo = Arc::new(PgRepository::connect(&config.database_url).await?);
        let ai = Arc::new(OpenAiCompatibleProvider::new()?);
        let cipher = Arc::new(SecretCipher::from_base64_key(&config.master_key)?);
        let managed_napcats = Arc::new(crate::managed_qq::ManagedNapcatRegistry::from_env()?);
        let chat_media_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(20))
            .user_agent("DiceKeeper/0.1 chat-media-cache")
            .build()?;
        let (events, _) = broadcast::channel(1024);
        Ok(Self {
            repo,
            ai,
            cipher,
            events,
            config: Arc::new(config),
            onebot: Arc::new(crate::onebot::OneBotHub::default()),
            managed_napcats,
            chat_media_client,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{read_bounded_secret_file, validate_secure_secrets};
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn production_secret_validation_rejects_published_defaults() {
        assert!(validate_secure_secrets(
            "postgres://dice:dice@postgres:5432/dice",
            "development-session-secret-change-me",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        )
        .is_err());
        assert!(validate_secure_secrets(
            "postgres://dice:replace-with-a-random-database-password@postgres:5432/dice",
            "replace-with-at-least-32-random-characters",
            "replace-with-a-base64-encoded-32-byte-key",
        )
        .is_err());
    }

    #[test]
    fn production_secret_validation_accepts_distinct_values() {
        assert!(validate_secure_secrets(
            "postgres://dice:a-long-random-database-password@postgres:5432/dice",
            "a-distinct-random-session-secret-with-32-characters",
            "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=",
        )
        .is_ok());
    }

    #[test]
    fn bounded_secret_files_trim_only_line_endings_and_reject_symlinks() {
        let directory = std::env::temp_dir().join(format!("dice-secret-file-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).expect("create secret fixture directory");
        let secret = directory.join("token");
        fs::write(&secret, b"  printable-token-value-123456  \r\n").expect("write secret fixture");
        assert_eq!(
            read_bounded_secret_file(&secret).expect("read bounded secret"),
            "  printable-token-value-123456  "
        );

        #[cfg(unix)]
        {
            let link = directory.join("token-link");
            std::os::unix::fs::symlink(&secret, &link).expect("create secret symlink");
            assert!(read_bounded_secret_file(&link).is_err());
        }
        fs::remove_dir_all(directory).expect("remove secret fixture directory");
    }
}
