use anyhow::Result;
use kioku_cli::auth::AuthFile;
use kioku_cli::client::KiokuClient;

pub fn require_auth() -> Result<AuthFile> {
    AuthFile::load()?.ok_or_else(|| anyhow::anyhow!("not signed in — run `kioku signin`"))
}

pub fn make_client(auth: &AuthFile) -> KiokuClient {
    let mut client = KiokuClient::with_token(&auth.server_url, &auth.token);
    client.set_workspace_id(auth.active_workspace_id.clone());
    client
}
