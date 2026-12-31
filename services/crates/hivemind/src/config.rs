use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
pub struct Settings {
    #[serde(default = "default_db_host")]
    pub db_host: String,
    #[serde(default = "default_db_port")]
    pub db_port: u16,
    #[serde(default = "default_db_name")]
    pub db_name: String,
    #[serde(default = "default_db_user")]
    pub db_user: String,
    #[serde(default = "default_db_password")]
    pub db_password: String,
    #[serde(default = "default_db_max_connections")]
    pub db_max_connections: u32,
    #[serde(default = "default_db_schema")]
    pub db_schema: String,

    #[serde(default = "default_jwt_secret")]
    pub jwt_secret: String,
    #[serde(default = "default_jwt_ttl_seconds")]
    pub jwt_ttl_seconds: i64,
    /// Optional dedicated secret for internal service-to-service calls (e.g. provision).
    /// Falls back to jwt_secret if empty, for backward compat.
    #[serde(default)]
    pub internal_secret: String,

    #[serde(default = "default_kioku_gateway_url")]
    pub kioku_gateway_url: String,
    #[serde(default = "default_kioku_admin_api_url")]
    pub kioku_admin_api_url: String,
    #[serde(default)]
    pub kioku_admin_token: String,

    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,

    // ─── Embeddings (OpenAI-compatible, default: Cohere Embed v4 via OpenRouter) ───
    #[serde(default = "default_embedding_api_url")]
    pub embedding_api_url: String,
    #[serde(default)]
    pub embedding_api_key: String,
    #[serde(default = "default_embedding_model")]
    pub embedding_model: String,
    #[serde(default = "default_embedding_zdr")]
    pub embedding_zdr: bool,

    #[serde(default = "default_embedding_version")]
    pub embedding_version: String,
}

// Default functions for serde
fn default_db_host() -> String {
    "supabase-db".into()
}
fn default_db_port() -> u16 {
    5432
}
fn default_db_name() -> String {
    "postgres".into()
}
fn default_db_user() -> String {
    "postgres".into()
}
fn default_db_password() -> String {
    "postgres".into()
}
fn default_db_max_connections() -> u32 {
    10
}
fn default_db_schema() -> String {
    "hivemind".into()
}
fn default_jwt_secret() -> String {
    "hivemind-secret-change-me".into()
}
fn default_jwt_ttl_seconds() -> i64 {
    30 * 24 * 60 * 60
}
fn default_kioku_gateway_url() -> String {
    "http://kioku-api-gateway:8000".into()
}
fn default_kioku_admin_api_url() -> String {
    "http://kioku-admin-api:8001".into()
}
fn default_host() -> String {
    "0.0.0.0".into()
}
fn default_port() -> u16 {
    9100
}
fn default_embedding_api_url() -> String {
    "https://openrouter.ai/api/v1".into()
}
fn default_embedding_model() -> String {
    "cohere/embed-v4".into()
}
fn default_embedding_zdr() -> bool {
    true
}
fn default_embedding_version() -> String {
    "v1".into()
}

impl Settings {
    pub fn normalized_db_schema(&self) -> String {
        let schema = self.db_schema.trim();
        if schema.is_empty() {
            "hivemind".into()
        } else {
            schema.into()
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            db_host: default_db_host(),
            db_port: default_db_port(),
            db_name: default_db_name(),
            db_user: default_db_user(),
            db_password: default_db_password(),
            db_max_connections: default_db_max_connections(),
            db_schema: default_db_schema(),

            jwt_secret: default_jwt_secret(),
            jwt_ttl_seconds: default_jwt_ttl_seconds(),
            internal_secret: String::new(),

            kioku_gateway_url: default_kioku_gateway_url(),
            kioku_admin_api_url: default_kioku_admin_api_url(),
            kioku_admin_token: String::new(),

            host: default_host(),
            port: default_port(),

            embedding_api_url: default_embedding_api_url(),
            embedding_api_key: String::new(),
            embedding_model: default_embedding_model(),
            embedding_zdr: default_embedding_zdr(),

            embedding_version: default_embedding_version(),
        }
    }
}

pub fn load() -> Settings {
    dotenvy::dotenv().ok();
    let result = config::Config::builder()
        .add_source(config::Environment::default().separator("__"))
        .build();

    let mut settings = match result {
        Ok(c) => match c.try_deserialize::<Settings>() {
            Ok(settings) => settings,
            Err(e) => {
                eprintln!("Failed to deserialize config: {}", e);
                Settings::default()
            }
        },
        Err(e) => {
            eprintln!("Failed to build config: {}", e);
            Settings::default()
        }
    };
    // Prefer canonical configuration throughout the credential transition.
    for (canonical, legacy, value) in [
        (
            "KIOKU_GATEWAY_URL",
            "KIOKU_API_URL",
            &mut settings.kioku_gateway_url,
        ),
        (
            "KIOKU_ADMIN_API_URL",
            "KIOKU_ADMIN_API_URL",
            &mut settings.kioku_admin_api_url,
        ),
        (
            "KIOKU_ADMIN_TOKEN",
            "KIOKU_ADMIN_TOKEN",
            &mut settings.kioku_admin_token,
        ),
    ] {
        if let Ok(configured) = std::env::var(canonical).or_else(|_| std::env::var(legacy)) {
            *value = configured;
        }
    }
    if settings.embedding_api_key.trim().is_empty() {
        if let Ok(key) = std::env::var("OPENROUTER_API_KEY") {
            settings.embedding_api_key = key;
        }
    }
    settings
}
