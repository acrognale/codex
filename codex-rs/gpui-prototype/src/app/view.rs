use crate::controller::AppController;
use crate::layout::RootLayout;
use gpui::Context;
use gpui::Entity;
use gpui::Render;
use gpui::Window;
use gpui::prelude::*;

pub struct AppView {
    layout: Entity<RootLayout>,
}

impl AppView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        controller: Entity<AppController>,
    ) -> Self {
        let layout = RootLayout::new(window, cx, controller);
        Self { layout }
    }
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.layout.clone()
    }
}
