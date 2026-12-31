use crate::{
    api::Task,
    app::{pair, Dashboard, Page},
};
use serde_json::json;
use std::sync::mpsc;

#[test]
fn screens_render_at_phone_and_desktop_widths() {
    for width in [360., 1152.] {
        for indonesian in [false, true] {
            let ctx = egui::Context::default();
            let mut dashboard = Dashboard::new(&ctx, "https://example.test/".into());
            dashboard.id_lang = indonesian;
            let render = |app: &mut Dashboard| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 760.),
                    )),
                    ..Default::default()
                };
                let frame = ctx.run(input, |ctx| app.render(ctx));
                assert!(!frame.shapes.is_empty());
            };
            render(&mut dashboard);
            dashboard.profile =
                json!({"email":"dara@example.test","role":"admin","workspace_name":"Tim"});
            dashboard.api.meeting = "test".to_string();
            dashboard.api.session = "session".to_string();
            dashboard.current = json!({"id":42,"platform":"google_meet","status":"active","native_meeting_id":"abc-defg-hij","segments":[{"speaker":"Dara","text":"Halo"}]});
            dashboard.meetings.push(dashboard.current.clone());
            for page in [
                Page::Meetings,
                Page::Detail,
                Page::Join,
                Page::Knowledge,
                Page::Workspace,
                Page::Settings,
                Page::Admin,
                Page::Webhook,
                Page::Tools,
            ] {
                dashboard.page = page;
                render(&mut dashboard);
                assert!(!dashboard.busy());
            }
        }
    }
}

#[test]
fn signout_discards_in_flight_data_and_credentials() {
    let ctx = egui::Context::default();
    let mut dashboard = Dashboard::new(&ctx, "https://example.test/".into());
    dashboard.profile = json!({"email":"one@example.test"});
    dashboard.api.meeting = "test".into();
    dashboard.api.admin = "admin".into();
    dashboard.secret = "secret".into();
    dashboard.id_lang = true;
    let (tx, rx) = mpsc::channel();
    dashboard.api.pending = Some((Task::List, rx));
    dashboard.sign_out(&ctx);
    assert!(tx.send(Ok(json!({"meetings":[{"id":1}]}))).is_err());
    assert!(dashboard.api.admin.is_empty() && dashboard.api.meeting.is_empty());
    assert!(dashboard.profile.is_null() && dashboard.secret.is_empty());
    assert!(dashboard.id_lang);
    assert_eq!(dashboard.api.origin, "https://example.test");
}

#[test]
fn stale_chat_does_not_appear_in_another_meeting() {
    let ctx = egui::Context::default();
    let mut app = Dashboard::new(&ctx, String::new());
    app.current = json!({"id":2,"platform":"teams","native_meeting_id":"a/b?x"});
    assert_eq!(pair(&app.current), "teams/a%2Fb%3Fx");
    let (tx, rx) = mpsc::channel();
    app.api.pending = Some((Task::Chat, rx));
    tx.send(Ok(json!({"meeting_id":1,"messages":[{"text":"private"}]})))
        .unwrap();
    app.poll(&ctx);
    assert!(app.messages.is_empty());
    assert!(!app.error.is_empty());
}
