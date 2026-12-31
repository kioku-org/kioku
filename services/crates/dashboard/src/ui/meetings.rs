use super::*;
use chrono::{Local, NaiveDateTime};

fn meeting_date(raw: &str) -> String {
    NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f")
        .map(|stamp| {
            stamp
                .and_utc()
                .with_timezone(&Local)
                .format("%d %b %Y  ·  %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| raw.to_owned())
}

fn status(ui: &mut Ui, m: &Value) {
    let c = if live(m) {
        TEAL
    } else if m["status"] == "failed" {
        RED
    } else {
        MUTED
    };
    ui.colored_label(c, text(m, "status").replace('_', " "));
}

impl Dashboard {
    pub(super) fn meeting_list(&mut self, ctx: &Context, ui: &mut Ui) {
        if self.api.meeting.is_empty() {
            if !self.busy() {
                card(ui, |ui| {
                    title(ui, self.t("Connect your meetings", "Hubungkan rapat Anda"));
                    sub(
                        ui,
                        self.t(
                            "Ask your operator to link your meeting account, then retry.",
                            "Minta operator menautkan akun rapat Anda, lalu coba lagi.",
                        ),
                    );
                    if ui.button(self.t("Retry", "Coba lagi")).clicked() {
                        self.get(ctx, Task::Link, "/hivemind/kioku/token")
                    }
                });
            }
            return;
        }
        let hint = if ui.available_width() < 490. {
            self.t("Search", "Cari")
        } else {
            self.t(
                "Search by meeting name or code",
                "Cari nama atau kode rapat",
            )
        };
        ui.horizontal(|ui| {
            let entry = ui.add(
                TextEdit::singleline(&mut self.query)
                    .hint_text(hint)
                    .desired_width((ui.available_width() - 190.).max(75.))
                    .margin(10),
            );
            if ui.button(self.t("Search", "Cari")).clicked()
                || entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                self.offset = 0;
                self.load(ctx)
            }
            if ui
                .button(self.t("Refresh", "Muat ulang"))
                .on_hover_text(self.t("Refresh", "Muat ulang"))
                .clicked()
            {
                self.load(ctx)
            }
        });
        if self.meetings.is_empty() {
            if !self.busy() && self.error.is_empty() {
                card(ui, |ui| {
                    if self.query.is_empty() && self.offset == 0 {
                        landscape(ui);
                        title(ui, self.t("No meetings yet", "Belum ada rapat"));
                        sub(
                            ui,
                            self.t(
                                "Add a Meet, Teams or Zoom link to request a transcript.",
                                "Tambahkan tautan Meet, Teams, atau Zoom untuk meminta transkrip.",
                            ),
                        );
                        if primary(ui, self.t("Add meeting", "Tambah rapat"), true) {
                            self.open(ctx, Page::Join)
                        }
                    } else {
                        sub(
                            ui,
                            self.t("No matching meetings", "Tidak ada rapat yang cocok"),
                        )
                    }
                });
            }
        } else {
            let mut selected = None;
            for m in &self.meetings {
                ui.push_id(m["id"].as_i64(), |ui| {
                    card(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            status(ui, m);
                            sub(
                                ui,
                                match text(m, "platform") {
                                    "google_meet" => "Google Meet",
                                    "teams" | "microsoft_teams" => "Microsoft Teams",
                                    "zoom" => "Zoom",
                                    other => other,
                                },
                            );
                            sub(ui, meeting_date(text(m, "created_at")));
                        });
                        if ui
                            .add_enabled(
                                !self.busy(),
                                egui::Link::new(R::new(label(m)).strong().size(19.).color(INK)),
                            )
                            .clicked()
                        {
                            selected = Some(m.clone());
                        }
                        if let Some(summary) = m["data"]["summary"].as_str() {
                            sub(ui, summary.chars().take(170).collect::<String>())
                        }
                    })
                });
            }
            if let Some(m) = selected {
                self.select(ctx, m);
                return;
            }
        }
        if self.offset > 0 || self.more {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.busy() && self.offset > 0,
                        Button::new(self.t("Previous", "Sebelumnya")),
                    )
                    .clicked()
                {
                    self.offset = self.offset.saturating_sub(25);
                    self.load(ctx)
                }
                sub(
                    ui,
                    format!(
                        "{} – {}",
                        self.offset + 1,
                        self.offset + self.meetings.len()
                    ),
                );
                if ui
                    .add_enabled(
                        !self.busy() && self.more,
                        Button::new(self.t("Next", "Berikutnya")),
                    )
                    .clicked()
                {
                    self.offset += 25;
                    self.load(ctx)
                }
            });
        }
    }

    pub(super) fn join(&mut self, ctx: &Context, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, self.t("Meeting link", "Tautan rapat"));
            sub(ui, "Google Meet   ·   Microsoft Teams   ·   Zoom");
            field(
                ui,
                &mut self.url,
                "https://meet.google.com/abc-defg-hij",
                false,
            );
            sub(ui, self.t("Bot display name", "Nama bot"));
            field(ui, &mut self.bot, "Kioku", false);
            sub(ui, self.t("Spoken language", "Bahasa rapat"));
            ui.horizontal_wrapped(|ui| {
                for (code, name) in [("", "Auto"), ("en", "English"), ("id", "Indonesia")] {
                    if ui.selectable_label(self.language == code, name).clicked() {
                        self.language = code.into()
                    }
                }
            });
            ui.separator();
            sub(
                ui,
                self.t(
                    "Ask participants for consent before starting transcription.",
                    "Minta persetujuan peserta sebelum memulai transkripsi.",
                ),
            );
            let ready = self.url.trim().starts_with("https://")
                && !self.bot.trim().is_empty()
                && !self.busy();
            if primary(
                ui,
                self.t("Request transcription", "Minta transkripsi"),
                ready,
            ) {
                let mut body = json!({"meeting_url":self.url.trim(),"bot_name":self.bot.trim()});
                if !self.language.is_empty() {
                    body["language"] = json!(self.language)
                }
                self.call(ctx, Task::Join, "POST", "/bots", body)
            }
        });
    }

    pub(super) fn meeting_detail(&mut self, ctx: &Context, ui: &mut Ui) {
        let path = pair(&self.current);
        let available = !self.busy();
        if ui
            .add_enabled(
                available,
                Button::new(self.t("All meetings", "Semua rapat")),
            )
            .clicked()
        {
            self.open(ctx, Page::Meetings);
            return;
        }
        card(ui, |ui| {
            title(ui, label(&self.current));
            ui.horizontal_wrapped(|ui| {
                status(ui, &self.current);
                sub(ui, meeting_date(text(&self.current, "created_at")));
                if ui
                    .add_enabled(available, Button::new(self.t("Refresh", "Muat ulang")))
                    .clicked()
                {
                    self.detail(ctx)
                }
            });
            if let Some(summary) = self.current["data"]["summary"].as_str() {
                ui.label(summary);
            }
            if let Some(reason) = self.current["completion_reason"].as_str() {
                sub(ui, reason)
            }
            ui.collapsing(self.t("Name and notes", "Nama dan catatan"), |ui| {
                field(ui, &mut self.title, "", false);
                ui.add(
                    TextEdit::multiline(&mut self.notes)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
                if primary(ui, self.t("Save", "Simpan"), available) {
                    self.call(
                        ctx,
                        Task::Saved,
                        "PATCH",
                        &format!("/meetings/{path}?meeting_id={}", self.current["id"]),
                        json!({"name":self.title,"notes":self.notes}),
                    );
                }
            });
            ui.horizontal_wrapped(|ui| {
                let (task, route, caption) = if live(&self.current) {
                    (Task::Stop, "bots", self.t("Stop bot", "Hentikan bot"))
                } else {
                    (
                        Task::Removed,
                        "meetings",
                        self.t("Delete meeting", "Hapus rapat"),
                    )
                };
                if available && confirm(ui, &mut self.confirm, path.clone(), caption, self.id_lang)
                {
                    self.call(
                        ctx,
                        task,
                        "DELETE",
                        &format!("/{route}/{path}?meeting_id={}", self.current["id"]),
                        Value::Null,
                    )
                }
            });
        });
        ui.horizontal(|ui| {
            for (chat, caption) in [
                (false, self.t("Transcript", "Transkrip")),
                (true, self.t("Chat", "Obrolan")),
            ] {
                if ui
                    .selectable_label(self.show_chat == chat, caption)
                    .clicked()
                    && available
                    && self.show_chat != chat
                {
                    self.show_chat = chat;
                    self.detail(ctx);
                }
            }
        });
        card(ui, |ui| {
            if self.show_chat && self.current["status"] == "active" {
                let hint = self.t("Message the meeting", "Kirim pesan ke rapat");
                let enter = field(ui, &mut self.chat, hint, false);
                let ready = !self.chat.trim().is_empty() && available;
                if ready && (primary(ui, self.t("Send", "Kirim"), ready) || enter) {
                    self.call(
                        ctx,
                        Task::Sent,
                        "POST",
                        &format!("/bots/{path}/chat?meeting_id={}", self.current["id"]),
                        json!({"text":self.chat.trim()}),
                    )
                }
            }
            let entries = if self.show_chat {
                &self.messages[..]
            } else {
                self.current["segments"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
            };
            if entries.is_empty() {
                sub(ui, self.t("Nothing here yet", "Belum ada isi"));
            }
            for entry in entries {
                let seconds = entry["start_time"].as_f64().unwrap_or_default() as u64;
                ui.horizontal_wrapped(|ui| {
                    if !self.show_chat {
                        ui.monospace(format!("{:02}:{:02}", seconds / 60, seconds % 60));
                    }
                    ui.colored_label(
                        TEAL,
                        text(entry, if self.show_chat { "sender" } else { "speaker" }),
                    );
                });
                ui.label(
                    entry["text"]
                        .as_str()
                        .unwrap_or_else(|| text(entry, "message")),
                );
                ui.separator();
            }
        });
    }
}
