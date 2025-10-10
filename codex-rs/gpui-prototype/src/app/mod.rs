mod event;
mod view;

pub use event::AppCommand;
pub use event::AppEvent;

use gpui::App;
use gpui::AppContext;
use gpui::Bounds;
use gpui::SharedString;
use gpui::TitlebarOptions;
use gpui::WindowBounds;
use gpui::WindowOptions;
use gpui::px;
use gpui::size;
use gpui_component::Root;
use gpui_component::{self};

use crate::controller::AppController;

use self::view::AppView;

pub fn launch_app(app: &mut App) {
    gpui_component::init(app);

    let bounds = Bounds::centered(None, size(px(1200.0), px(720.0)), app);
    let controller = AppController::new(app);

    app.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::new_static("Codex GPUI Prototype")),
                ..Default::default()
            }),
            ..WindowOptions::default()
        },
        move |window, cx| {
            let controller = controller.clone();
            let content = cx.new(|cx| AppView::new(window, cx, controller.clone()));
            cx.new(|cx| Root::new(content.into(), window, cx))
        },
    )
    .expect("failed to open window");

    app.activate(true);
}
