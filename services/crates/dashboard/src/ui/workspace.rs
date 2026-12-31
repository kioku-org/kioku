use super::*;

impl Dashboard {
    pub(super) fn knowledge(&mut self, ctx: &Context, ui: &mut Ui) {
        card(ui, |ui| {
            let hint = self.t(
                "Search transcripts and documents",
                "Cari transkrip dan dokumen",
            );
            let enter = field(ui, &mut self.search, hint, false);
            let ready = !self.search.trim().is_empty() && !self.busy();
            if (primary(ui, self.t("Search knowledge", "Cari pengetahuan"), ready) || enter)
                && ready
            {
                self.notice.clear();
                self.hits.clear();
                self.call(
                    ctx,
                    Task::Search,
                    "POST",
                    "/hivemind/knowledge/search",
                    json!({"query":self.search.trim(),"limit":10}),
                )
            }
            for hit in &self.hits {
                ui.separator();
                sub(
                    ui,
                    hit["meeting"]["title"]
                        .as_str()
                        .unwrap_or_else(|| text(&hit["chunk"]["metadata"], "filename")),
                );
                ui.label(text(&hit["chunk"], "text"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            title(ui, self.t("Documents", "Dokumen"));
            if primary(ui, self.t("Upload", "Unggah"), !self.busy()) {
                self.error.clear();
                self.api.upload(ctx)
            }
            if ui.button(self.t("Refresh", "Muat ulang")).clicked() {
                self.open(ctx, Page::Knowledge)
            }
        });
        sub(ui, "PDF   ·   DOCX   ·   PPTX   ·   TXT   ·   Markdown");
        if self.documents.is_empty() && !self.busy() {
            sub(ui, self.t("No documents uploaded", "Belum ada dokumen"))
        }
        let mut remove = None;
        let caption = self.t("Delete", "Hapus");
        for d in &self.documents {
            let id = text(d, "id");
            ui.push_id(id, |ui| {
                card(ui, |ui| {
                    title(ui, text(d, "filename"));
                    ui.horizontal_wrapped(|ui| {
                        sub(
                            ui,
                            format!(
                                "{}  ·  {} KB",
                                text(d, "status"),
                                d["file_size"].as_i64().unwrap_or_default() / 1024
                            ),
                        );
                        if confirm(ui, &mut self.confirm, id.into(), caption, self.id_lang) {
                            remove = Some(id.to_owned())
                        }
                    });
                })
            });
        }
        if let Some(id) = remove {
            self.call(
                ctx,
                Task::Refresh,
                "DELETE",
                &format!("/hivemind/knowledge/documents/{id}"),
                Value::Null,
            );
            self.hits.clear()
        }
    }

    pub(super) fn workspace(&mut self, ctx: &Context, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, text(&self.profile, "workspace_name"));
            sub(ui, text(&self.profile, "workspace_slug"));
            if ui
                .button(self.t("Refresh members", "Muat ulang anggota"))
                .clicked()
            {
                self.open(ctx, Page::Workspace)
            }
            for member in &self.members {
                ui.separator();
                ui.strong(text(member, "name"));
                sub(
                    ui,
                    format!("{}  ·  {}", text(member, "email"), text(member, "role")),
                );
            }
        });
    }
    pub(super) fn settings(&mut self, ctx: &Context, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, text(&self.profile, "email"));
            if !self.api.session.is_empty() {
                sub(
                    ui,
                    format!(
                        "{}  ·  {}",
                        text(&self.profile, "workspace_name"),
                        text(&self.profile, "role")
                    ),
                );
            }
            self.language_switch(ui);
            sub(ui, &self.api.origin);
        });
        if self.profile["role"] != "admin" {
            return;
        }
        card(ui, |ui| {
            title(ui, self.t("Workspace API keys", "Kunci API ruang kerja"));
            let hint = self.t("Key name", "Nama kunci");
            field(ui, &mut self.key_name, hint, false);
            if primary(
                ui,
                self.t("Create key", "Buat kunci"),
                !self.busy() && !self.key_name.trim().is_empty(),
            ) {
                self.call(
                    ctx,
                    Task::CreatedKey,
                    "POST",
                    "/hivemind/workspace/auth-keys",
                    json!({"name":self.key_name.trim()}),
                )
            }
            if !self.secret.is_empty() {
                sub(
                    ui,
                    self.t(
                        "Copy this key now. It is shown only once.",
                        "Salin kunci sekarang. Kunci hanya ditampilkan sekali.",
                    ),
                );
                ui.monospace(&self.secret);
                if ui
                    .button(self.t("Copy and hide", "Salin dan sembunyikan"))
                    .clicked()
                {
                    ctx.copy_text(std::mem::take(&mut self.secret))
                }
            }
            let mut revoke = None;
            let caption = self.t("Revoke", "Cabut");
            for key in &self.keys {
                let id = text(key, "id");
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(text(key, "name"));
                    ui.monospace(text(key, "key_prefix"));
                    if confirm(ui, &mut self.confirm, id.into(), caption, self.id_lang) {
                        revoke = Some(id.to_owned())
                    }
                });
            }
            if let Some(id) = revoke {
                self.call(
                    ctx,
                    Task::Revoke,
                    "DELETE",
                    &format!("/hivemind/workspace/auth-keys/{id}"),
                    Value::Null,
                )
            }
        });
    }
    pub(super) fn webhook(&mut self, ctx: &Context, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, self.t("Event delivery", "Pengiriman peristiwa"));
            sub(ui, self.t("HTTPS endpoint", "Alamat HTTPS"));
            field(ui, &mut self.webhook, "https://example.com/events", false);
            sub(
                ui,
                self.t(
                    "Signing secret · leave blank to keep the current secret",
                    "Rahasia penandatanganan · kosongkan untuk mempertahankan nilai saat ini",
                ),
            );
            field(ui, &mut self.signing_secret, "", true);
            if primary(
                ui,
                self.t("Save webhook", "Simpan webhook"),
                self.webhook.trim().starts_with("https://") && !self.busy(),
            ) {
                let mut body = json!({"webhook_url":self.webhook.trim()});
                if !self.signing_secret.is_empty() {
                    body["webhook_secret"] = json!(self.signing_secret)
                }
                self.call(ctx, Task::Webhook, "PUT", "/user/webhook", body);
            }
        });
    }
    pub(super) fn admin(&mut self, ctx: &Context, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, self.t("Operator access", "Akses operator"));
            sub(ui,self.t("The server requires a separate admin key. Leaving this page clears it.","Server memerlukan kunci admin terpisah. Kunci dihapus saat Anda meninggalkan halaman ini."));
            field(ui, &mut self.api.admin, "X-Admin-API-Key", true);
            if primary(
                ui,
                self.t("List users", "Daftar pengguna"),
                !self.busy() && !self.api.admin.trim().is_empty(),
            ) {
                self.get(ctx, Task::Users, "/admin/users")
            }
        });
        let mut edit = None;
        for u in &mut self.users {
            let id = u["id"].as_i64().unwrap_or_default();
            ui.push_id(id, |ui| {
                card(ui, |ui| {
                    title(ui, text(u, "email"));
                    sub(ui, text(u, "tier"));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if self.id_lang {
                            "Batas bot"
                        } else {
                            "Concurrent bots"
                        });
                        let mut limit = u["max_concurrent_bots"].as_i64().unwrap_or_default();
                        if ui
                            .add(egui::DragValue::new(&mut limit).range(0..=1000))
                            .changed()
                        {
                            u["max_concurrent_bots"] = json!(limit)
                        }
                        if ui
                            .button(if self.id_lang { "Simpan" } else { "Save" })
                            .clicked()
                        {
                            edit = Some((id, limit))
                        }
                    });
                })
            });
        }
        if let Some((id, limit)) = edit {
            self.call(
                ctx,
                Task::UserSaved,
                "PATCH",
                &format!("/admin/users/{id}"),
                json!({"max_concurrent_bots":limit}),
            );
        }
    }
    pub(super) fn tools(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, "MCP");
            let config = json!({"mcpServers":{"kioku":{"url":format!("{}/mcp",self.api.origin),"headers":{"Authorization":"Bearer <WORKSPACE_API_KEY>"}}}});
            let config = serde_json::to_string_pretty(&config).unwrap_or_default();
            sub(
                ui,
                self.t(
                    "Replace the placeholder with a workspace key.",
                    "Ganti penanda dengan kunci ruang kerja.",
                ),
            );
            ui.monospace(&config);
            if ui
                .button(self.t("Copy configuration", "Salin konfigurasi"))
                .clicked()
            {
                ui.ctx().copy_text(config)
            }
        });
        card(ui, |ui| {
            title(ui, "REST API");
            sub(
                ui,
                self.t(
                    "Send your meeting API key in the X-API-Key header.",
                    "Kirim kunci API rapat melalui header X-API-Key.",
                ),
            );
            for route in [
                "GET  /meetings",
                "POST /bots",
                "GET  /bots/status",
                "GET  /transcripts/{platform}/{id}",
                "GET  /bots/{platform}/{id}/chat",
                "PUT  /user/webhook",
            ] {
                ui.monospace(route);
            }
            ui.hyperlink_to(
                self.t("Read documentation", "Baca dokumentasi"),
                "https://docs.kioku.chat",
            );
        });
    }
}
