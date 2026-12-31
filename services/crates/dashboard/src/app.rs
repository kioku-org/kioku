use crate::api::{Api, Task};
use serde_json::{json, Value};
use web_time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Page {
    #[default]
    Meetings,
    Detail,
    Join,
    Knowledge,
    Workspace,
    Settings,
    Webhook,
    Admin,
    Tools,
}
#[derive(Default, PartialEq, Clone, Copy)]
pub enum Login {
    #[default]
    Email,
    Register,
    Key,
}

#[derive(Default)]
pub struct Dashboard {
    pub(crate) api: Api,
    pub(crate) page: Page,
    pub(crate) login: Login,
    pub(crate) login_started: bool,
    pub(crate) id_lang: bool,
    pub(crate) profile: Value,
    pub(crate) email: String,
    pub(crate) name: String,
    pub(crate) password: String,
    pub(crate) key: String,
    pub(crate) workspace_key: bool,
    pub(crate) error: String,
    pub(crate) notice: String,
    pub(crate) query: String,
    pub(crate) offset: usize,
    pub(crate) more: bool,
    pub(crate) meetings: Vec<Value>,
    pub(crate) current: Value,
    pub(crate) messages: Vec<Value>,
    pub(crate) chat: String,
    pub(crate) title: String,
    pub(crate) notes: String,
    pub(crate) show_chat: bool,
    pub(crate) url: String,
    pub(crate) bot: String,
    pub(crate) language: String,
    pub(crate) documents: Vec<Value>,
    pub(crate) search: String,
    pub(crate) hits: Vec<Value>,
    pub(crate) members: Vec<Value>,
    pub(crate) users: Vec<Value>,
    pub(crate) keys: Vec<Value>,
    pub(crate) key_name: String,
    pub(crate) secret: String,
    pub(crate) webhook: String,
    pub(crate) signing_secret: String,
    pub(crate) confirm: String,
    pub(crate) next_poll: Option<Instant>,
}

pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
pub fn label(m: &Value) -> &str {
    [
        text(&m["data"], "name"),
        text(m, "native_meeting_id"),
        text(m, "platform"),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or("Meeting")
}
pub fn live(m: &Value) -> bool {
    matches!(
        text(m, "status"),
        "requested" | "joining" | "awaiting_admission" | "active" | "stopping"
    )
}
pub fn pair(m: &Value) -> String {
    format!(
        "{}/{}",
        urlencoding::encode(text(m, "platform")),
        urlencoding::encode(text(m, "native_meeting_id"))
    )
}
fn rows(v: Value) -> Vec<Value> {
    if let Value::Array(items) = v {
        items
    } else {
        vec![]
    }
}

impl Dashboard {
    pub fn new(ctx: &egui::Context, origin: String) -> Self {
        crate::ui::style(ctx);
        let session = Api::restore_session();
        let mut dashboard = Self {
            api: Api {
                origin: origin.trim_end_matches('/').to_owned(),
                session,
                ..Default::default()
            },
            bot: "Kioku".into(),
            ..Default::default()
        };
        if !dashboard.api.session.is_empty() {
            dashboard
                .api
                .call(ctx, Task::SignIn, "GET", "/hivemind/auth/me", Value::Null);
        }
        dashboard
    }
    pub(crate) fn t(&self, en: &'static str, id: &'static str) -> &'static str {
        if self.id_lang {
            id
        } else {
            en
        }
    }
    pub(crate) fn busy(&self) -> bool {
        self.api.pending.is_some()
    }
    pub(crate) fn call(
        &mut self,
        ctx: &egui::Context,
        task: Task,
        method: &str,
        path: &str,
        body: Value,
    ) {
        if self.busy() {
            return;
        }
        self.error.clear();
        self.api.call(ctx, task, method, path, body);
    }
    pub(crate) fn get(&mut self, ctx: &egui::Context, task: Task, path: &str) {
        self.call(ctx, task, "GET", path, Value::Null)
    }
    pub(crate) fn open(&mut self, ctx: &egui::Context, page: Page) {
        if self.busy() {
            return;
        }
        self.page = page;
        self.confirm.clear();
        self.notice.clear();
        self.error.clear();
        self.next_poll = None;
        self.secret.clear();
        self.signing_secret.clear();
        if page != Page::Admin {
            self.api.admin.clear();
            self.users.clear()
        }
        match page {
            Page::Meetings if !self.api.meeting.is_empty() => self.load(ctx),
            Page::Knowledge => self.get(ctx, Task::Documents, "/hivemind/knowledge/documents"),
            Page::Settings if self.profile["role"] == "admin" => {
                self.get(ctx, Task::Keys, "/hivemind/workspace/auth-keys")
            }
            Page::Workspace => self.get(ctx, Task::Members, "/hivemind/workspace/members"),
            Page::Detail => self.detail(ctx),
            _ => {}
        }
    }
    pub(crate) fn load(&mut self, ctx: &egui::Context) {
        let path = format!(
            "/meetings?offset={}&limit=25&search={}",
            self.offset,
            urlencoding::encode(self.query.trim())
        );
        self.get(ctx, Task::List, &path);
    }
    pub(crate) fn detail(&mut self, ctx: &egui::Context) {
        let path = pair(&self.current);
        if self.show_chat {
            self.get(
                ctx,
                Task::Chat,
                &format!("/bots/{path}/chat?meeting_id={}", self.current["id"]),
            )
        } else {
            self.get(
                ctx,
                Task::Transcript,
                &format!("/transcripts/{path}?meeting_id={}", self.current["id"]),
            )
        }
    }
    pub(crate) fn select(&mut self, ctx: &egui::Context, m: Value) {
        self.title = label(&m).to_owned();
        self.notes = text(&m["data"], "notes").to_owned();
        self.current = m;
        self.messages.clear();
        self.chat.clear();
        self.show_chat = false;
        self.open(ctx, Page::Detail);
    }
    pub(crate) fn sign_out(&mut self, ctx: &egui::Context) {
        self.api.logout();
        // A fresh receiver prevents old results from reappearing in a later session.
        let id = self.id_lang;
        *self = Self::new(ctx, self.api.origin.clone());
        self.id_lang = id;
    }
    fn received(&mut self, ctx: &egui::Context, task: Task, mut v: Value) {
        match task {
            Task::SignIn => {
                self.api.session = v["token"].take().as_str().unwrap_or_default().to_owned();
                self.api.meeting.clear();
                self.key.clear();
                self.password.clear();
                if self.api.session.is_empty() {
                    Api::clear_session();
                    self.error = "Missing session token".into();
                    return;
                }
                self.api.persist_session();
                self.profile = v;
                self.get(ctx, Task::Link, "/hivemind/kioku/token");
            }
            Task::MeetingLogin => {
                self.profile = v;
                self.key.clear();
                self.load(ctx)
            }
            Task::Link => {
                self.api.meeting = text(&v, "kioku_api_key").into();
                if !self.api.meeting.is_empty() {
                    self.load(ctx);
                }
            }
            Task::List => {
                self.more = v["has_more"] == true;
                self.meetings = rows(v["meetings"].take());
            }
            Task::Join => {
                self.url.clear();
                self.offset = 0;
                self.query.clear();
                self.select(ctx, v);
            }
            Task::Transcript => {
                if v["id"] == self.current["id"] {
                    self.current = v;
                }
            }
            Task::Chat => {
                if v["meeting_id"] == self.current["id"] {
                    self.messages = rows(v["messages"].take())
                } else {
                    self.error = "Chat belongs to a different meeting.".into();
                }
            }
            Task::Sent => {
                self.chat.clear();
                self.detail(ctx)
            }
            Task::Saved => {
                self.notice = self.t("Changes saved", "Perubahan disimpan").into();
                self.detail(ctx)
            }
            Task::Stop | Task::Removed => self.open(ctx, Page::Meetings),
            Task::Documents => self.documents = rows(v),
            Task::Search => {
                self.hits = rows(v);
                if self.hits.is_empty() {
                    self.notice = self
                        .t("No matching passages", "Tidak ada kutipan yang cocok")
                        .into();
                }
            }
            Task::Members => self.members = rows(v),
            Task::Upload if v.is_null() => {}
            Task::Upload | Task::Refresh => {
                self.get(ctx, Task::Documents, "/hivemind/knowledge/documents")
            }
            Task::Keys => self.keys = rows(v),
            Task::CreatedKey | Task::Revoke => {
                self.secret = text(&v, "key").into();
                self.key_name.clear();
                self.get(ctx, Task::Keys, "/hivemind/workspace/auth-keys");
            }
            Task::Users => self.users = rows(v),
            Task::UserSaved => self.get(ctx, Task::Users, "/admin/users"),
            Task::Webhook => {
                self.signing_secret.clear();
                self.notice = self.t("Webhook updated", "Webhook diperbarui").into();
            }
        }
    }
    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        if let Some((task, rx)) = &self.api.pending {
            let task = *task;
            let res = match rx.try_recv() {
                Ok(res) => res,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Request cancelled".into()),
            };
            self.api.pending = None;
            self.confirm.clear();
            match res {
                Ok(v) => self.received(ctx, task, v),
                Err(error) => {
                    if matches!(task, Task::MeetingLogin | Task::SignIn) {
                        self.api.meeting.clear()
                    }
                    if task == Task::SignIn {
                        self.api.session.clear();
                        Api::clear_session();
                        self.profile = Value::Null;
                    }
                    if task == Task::Users {
                        self.users.clear();
                        self.api.admin.clear()
                    }
                    self.error = error;
                }
            }
            if !self.busy() {
                self.next_poll = match self.page {
                    Page::Detail if live(&self.current) => {
                        Some(Instant::now() + Duration::from_secs(5))
                    }
                    Page::Meetings if self.meetings.iter().any(live) => {
                        Some(Instant::now() + Duration::from_secs(15))
                    }
                    _ => None,
                };
            }
        }
        if let Some(next) = self.next_poll {
            if next <= Instant::now()
                && !self.busy()
                && self.error.is_empty()
                && self.confirm.is_empty()
            {
                self.next_poll = None;
                match self.page {
                    Page::Detail => self.detail(ctx),
                    Page::Meetings => self.load(ctx),
                    _ => {}
                }
            } else if next > Instant::now() {
                ctx.request_repaint_after(next.saturating_duration_since(Instant::now()));
            }
        }
    }

    pub(crate) fn submit_login(&mut self, ctx: &egui::Context) {
        match self.login {
            Login::Key => {
                self.key = self.key.trim().to_owned();
                self.api.meeting = self.key.clone();
                if self.workspace_key {
                    self.call(
                        ctx,
                        Task::SignIn,
                        "POST",
                        "/hivemind/auth/token",
                        Value::Null,
                    );
                } else {
                    self.get(ctx, Task::MeetingLogin, "/auth/me");
                }
            }
            Login::Email | Login::Register => {
                let path = if self.login == Login::Register {
                    "/hivemind/auth/register/personal"
                } else {
                    "/hivemind/auth/signin"
                };
                self.call(ctx,Task::SignIn,"POST",path,json!({"name":self.name.trim(),"email":self.email.trim(),"password":self.password}));
            }
        }
    }
}
