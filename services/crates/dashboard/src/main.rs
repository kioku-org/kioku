#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    let gateway =
        std::env::var("KIOKU_API_URL").unwrap_or_else(|_| "http://127.0.0.1:8056".to_owned());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1140., 760.])
            .with_min_inner_size([360., 480.]),
        ..Default::default()
    };
    eframe::run_native(
        "Kioku",
        options,
        Box::new(move |cc| {
            Ok(Box::new(kioku_dashboard::Dashboard::new(
                &cc.egui_ctx,
                gateway,
            )))
        }),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {}
