use gpui_kit::*;

fn main() {
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
        gpui_kit::init(cx);
        let (w, h) = aesas::settings::load().window.unwrap_or((1180., 820.));
        let bounds = Bounds::centered(None, size(px(w.max(900.)), px(h.max(600.))), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.), px(600.))),
            ..gpui_kit::component::TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| aesas::gui::AppView::new(window, cx)))
            .detach_and_log_err(cx);
    });
}
