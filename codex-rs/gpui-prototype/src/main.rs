mod app;
mod composer;
mod controller;
mod conversation;
mod inspector;
mod layout;
mod messages;
mod model;
mod runtime;
mod sidebar;
mod workspace;

use app::launch_app;
use gpui::Application;

fn main() {
    Application::new().run(|app| launch_app(app));
}
