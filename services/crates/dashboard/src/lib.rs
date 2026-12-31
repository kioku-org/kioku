mod api;
mod app;
#[cfg(test)]
mod tests;
mod ui;
pub use app::Dashboard;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<(), wasm_bindgen::JsValue> {
    let origin = web_sys::window().unwrap().location().origin()?;
    eframe::WebRunner::new()
        .start(
            canvas,
            Default::default(),
            Box::new(move |cc| Ok(Box::new(Dashboard::new(&cc.egui_ctx, origin)))),
        )
        .await
}
