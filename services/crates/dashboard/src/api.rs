use ehttp::Request;
use serde_json::Value;
use std::{
    sync::mpsc::{self, Receiver},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Task {
    SignIn,
    MeetingLogin,
    Link,
    List,
    Transcript,
    Chat,
    Join,
    Refresh,
    Saved,
    Documents,
    Search,
    Keys,
    CreatedKey,
    Members,
    Users,
    Webhook,
    Upload,
    UserSaved,
    Revoke,
    Removed,
    Stop,
    Sent,
}
pub type Result = std::result::Result<Value, String>;

#[derive(Default)]
pub struct Api {
    pub origin: String,
    pub session: String,
    pub meeting: String,
    pub admin: String,
    pub pending: Option<(Task, Receiver<Result>)>,
}

fn decode(response: ehttp::Result<ehttp::Response>) -> Result {
    let resp = response.map_err(|_| "Cannot reach Kioku. Check your connection.".to_owned())?;
    if resp.ok && resp.bytes.is_empty() {
        return Ok(Value::Null);
    }
    let value = serde_json::from_slice::<Value>(&resp.bytes);
    if resp.ok {
        return value.map_err(|_| "Unexpected response from Kioku".to_owned());
    }
    let message = value
        .as_ref()
        .ok()
        .and_then(|v| {
            ["detail", "error", "message"]
                .iter()
                .find_map(|k| v[k].as_str())
        })
        .unwrap_or(match resp.status {
            401 => "Sign in again or check your key",
            403 => "Access denied",
            404 => "Not found",
            _ => "Request failed",
        });
    Err(format!(
        "{} · {}",
        resp.status,
        message.chars().take(180).collect::<String>()
    ))
}

const SESSION_KEY: &str = "kioku.session";

#[cfg(target_arch = "wasm32")]
fn browser_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

impl Api {
    pub fn restore_session() -> String {
        #[cfg(target_arch = "wasm32")]
        {
            browser_storage()
                .and_then(|storage| storage.get_item(SESSION_KEY).ok().flatten())
                .unwrap_or_default()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            String::new()
        }
    }

    pub fn persist_session(&self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(storage) = browser_storage() {
            if self.session.is_empty() {
                let _ = storage.remove_item(SESSION_KEY);
            } else {
                let _ = storage.set_item(SESSION_KEY, &self.session);
            }
        }
    }

    pub fn clear_session() {
        #[cfg(target_arch = "wasm32")]
        if let Some(storage) = browser_storage() {
            let _ = storage.remove_item(SESSION_KEY);
        }
    }

    fn request(&self, method: &str, path: &str, body: Value) -> Request {
        let mut request = Request::get(format!("{}{path}", self.origin));
        request.method = method.into();
        if !body.is_null() {
            request.headers.insert("Content-Type", "application/json");
            request.body = body.to_string().into_bytes();
        }
        if path.starts_with("/admin/") {
            request.headers.insert("X-Admin-API-Key", &self.admin);
        } else if path == "/hivemind/auth/token" {
            request.headers.insert("X-API-Key", &self.meeting);
        } else if path.starts_with("/hivemind/") {
            if !self.session.is_empty() {
                request
                    .headers
                    .insert("Authorization", format!("Bearer {}", self.session));
            }
        } else if !self.meeting.is_empty() {
            request.headers.insert("X-API-Key", &self.meeting);
        }
        request.with_timeout(Some(Duration::from_secs(30)))
    }

    pub fn call(&mut self, ctx: &egui::Context, task: Task, method: &str, path: &str, body: Value) {
        if self.pending.is_some() {
            return;
        }
        let req = self.request(method, path, body);
        let (tx, rx) = mpsc::channel();
        self.pending = Some((task, rx));
        let ctx = ctx.clone();
        ehttp::fetch(req, move |res| {
            let _ = tx.send(decode(res));
            ctx.request_repaint();
        });
    }

    pub fn logout(&self) {
        Self::clear_session();
        if !self.session.is_empty() {
            ehttp::fetch(
                self.request("POST", "/hivemind/auth/signout", Value::Null),
                |_| {},
            );
        }
    }

    pub fn upload(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some((Task::Upload, rx));
        let url = format!("{}/hivemind/knowledge/documents", self.origin);
        let session = self.session.clone();
        let ctx = ctx.clone();
        let picked = move |file: Option<(String, Vec<u8>)>| {
            let Some((name, bytes)) = file else {
                let _ = tx.send(Ok(Value::Null));
                ctx.request_repaint();
                return;
            };
            let clean = name.replace(['"', '\r', '\n', '\\', '/'], "_");
            let form = ehttp::multipart::MultipartBuilder::new()
                .add_stream(&mut bytes.as_slice(), "file", Some(&clean), None)
                .expect("writing to a byte buffer");
            let mut req =
                Request::multipart(url, form).with_timeout(Some(Duration::from_secs(120)));
            req.headers
                .insert("Authorization", format!("Bearer {session}"));
            ehttp::fetch(req, move |result| {
                let _ = tx.send(decode(result));
                ctx.request_repaint();
            });
        };
        let extensions = ["pdf", "md", "txt", "docx", "pptx"];
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter("Documents", &extensions)
                .pick_file()
                .await;
            match file {
                Some(file) => picked(Some((file.file_name(), file.read().await))),
                None => picked(None),
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let file = rfd::FileDialog::new()
                .add_filter("Documents", &extensions)
                .pick_file();
            picked(file.and_then(|p| {
                Some((
                    p.file_name()?.to_string_lossy().into_owned(),
                    std::fs::read(&p).ok()?,
                ))
            }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_are_scoped() {
        let api = Api {
            session: "session".into(),
            meeting: "personal".into(),
            admin: "operator".into(),
            ..Default::default()
        };
        for (path, name, expected) in [
            ("/meetings", "X-API-Key", "personal"),
            ("/hivemind/auth/me", "Authorization", "Bearer session"),
            ("/admin/users", "X-Admin-API-Key", "operator"),
        ] {
            let r = api.request("GET", path, Value::Null);
            assert_eq!(r.headers.get(name), Some(expected));
            for other in ["X-API-Key", "Authorization", "X-Admin-API-Key"] {
                if other != name {
                    assert_eq!(r.headers.get(other), None);
                }
            }
        }
    }
}
