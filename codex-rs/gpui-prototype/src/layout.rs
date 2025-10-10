use crate::controller::AppController;
use crate::conversation::ConversationPane;
use crate::inspector::InspectorPanel;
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
    inspector_visible: Entity<bool>,
    sidebar: Entity<SessionSidebar>,
    conversation: Entity<ConversationPane>,
    inspector: Entity<InspectorPanel>,
}

impl RootLayout {
    pub fn new(
        window: &mut Window,
        cx: &mut App,
        controller: Entity<AppController>,
    ) -> Entity<Self> {
        let inspector_visible = cx.new(|_| true);
        let sidebar = SessionSidebar::new(controller.clone(), cx);
        let conversation =
            ConversationPane::new(window, controller.clone(), inspector_visible.clone(), cx);
        let inspector = InspectorPanel::new(controller.clone(), cx);

        let controller_for_subscription = controller.clone();
        let inspector_visible_for_observer = inspector_visible.clone();

        cx.new(|cx| {
            cx.subscribe(&controller_for_subscription, |_, _, _, cx| cx.notify())
                .detach();
            cx.observe(&inspector_visible_for_observer, |_, _, cx| cx.notify())
                .detach();

            Self {
                inspector_visible,
                sidebar,
                conversation,
                inspector,
            }
        })
    }
}

impl Render for RootLayout {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inspector_visible = *self.inspector_visible.read(cx);

        let mut layout = h_flex().size_full().items_start().bg(cx.theme().background);
        layout = layout.child(self.sidebar.clone());
        layout = layout.child(self.conversation.clone());

        if inspector_visible {
            layout = layout.child(self.inspector.clone());
        }

        layout
    }
}
