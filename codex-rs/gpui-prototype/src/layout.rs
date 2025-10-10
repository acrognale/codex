use crate::controller::AppController;
use crate::conversation::ConversationPane;
use crate::sidebar::SessionSidebar;
use gpui::App;
use gpui::Context;
use gpui::Entity;
use gpui::Render;
use gpui::Window;
use gpui::prelude::*;
use gpui_component::ActiveTheme;
use gpui_component::h_flex;

pub struct RootLayout {
    sidebar: Entity<SessionSidebar>,
    conversation: Entity<ConversationPane>,
}

impl RootLayout {
    pub fn new(
        window: &mut Window,
        cx: &mut App,
        controller: Entity<AppController>,
    ) -> Entity<Self> {
        let sidebar = SessionSidebar::new(controller.clone(), cx);
        let conversation =
            ConversationPane::new(window, controller.clone(), cx);

        let controller_for_subscription = controller.clone();

        cx.new(|cx| {
            cx.subscribe(&controller_for_subscription, |_, _, _, cx| cx.notify())
                .detach();

            Self {
                sidebar,
                conversation,
            }
        })
    }
}

impl Render for RootLayout {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_start()
            .bg(cx.theme().background)
            .child(self.sidebar.clone())
            .child(self.conversation.clone())
    }
}
