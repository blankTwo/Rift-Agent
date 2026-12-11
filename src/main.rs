#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bundled_ext;
mod bundled_prompts;
mod bundled_skills;
mod bundled_tools;
mod config;
mod platform;
mod rpc;
mod sessions;
mod ui;

use std::sync::Arc;

use gpui_kit::component::Root;
use gpui_kit::*;
use tracing_subscriber::EnvFilter;

use crate::app::RiftAgentApp;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let tokio_rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to initialize Tokio runtime"),
    );

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::component::init(cx);
            // Quit the application cleanly when the last window closes so the
            // Windows message loop / accessibility hooks stop polling a
            // destroyed HWND (0x80070578).
            cx.on_window_closed(|cx, _window_id| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            // Restore the persisted appearance instead of always starting light.
            let ui_prefs = crate::config::pi_config::load_ui_prefs();
            crate::ui::theme::apply_theme_mode(ui_prefs.dark_mode, cx);

            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("rift-agent".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1360.0), px(860.0)),
                    cx,
                ))),
                ..Default::default()
            };

            let rt = tokio_rt.clone();
            cx.open_window(options, move |window, cx| {
                // Intercept WM_CLOSE before Win32 destroys the HWND out from
                // under GPUI's VSync thread: quit the app first so the render
                // loop stops cleanly before PiProcess::drop runs taskkill.
                window.on_window_should_close(cx, |_window, cx| {
                    cx.quit();
                    false
                });
                let app_view = cx.new(|cx| RiftAgentApp::new(rt.clone(), window, cx));
                cx.new(|cx| Root::new(app_view, window, cx))
            })
            .expect("failed to open the rift-agent window");
        });
}
