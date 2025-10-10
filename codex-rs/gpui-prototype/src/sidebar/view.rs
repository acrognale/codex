use crate::app::AppCommand;
use crate::controller::AppController;
use crate::model::SessionDirectory;
use crate::model::SessionId;
use gpui::App;
use gpui::ClickEvent;
use gpui::Context;
use gpui::Entity;
use gpui::Render;
use gpui::SharedString;
use gpui::Window;
use gpui::div;
use gpui::prelude::*;
use gpui::px;
use gpui_component::ActiveTheme;
use gpui_component::Icon;
use gpui_component::IconName;
use gpui_component::Sizable;
use gpui_component::button::Button;
use gpui_component::button::ButtonVariants;
use gpui_component::sidebar::Sidebar;
use gpui_component::sidebar::SidebarFooter;
use gpui_component::sidebar::SidebarGroup;
use gpui_component::sidebar::SidebarHeader;
use gpui_component::sidebar::SidebarMenu;
use gpui_component::sidebar::SidebarMenuItem;
use gpui_component::v_flex;

pub struct SessionSidebar {
    controller: Entity<AppController>,
}

impl SessionSidebar {
    pub fn new(controller: Entity<AppController>, cx: &mut App) -> Entity<Self> {
        let controller_for_subscription = controller.clone();
        let controller_for_struct = controller.clone();

        cx.new(|cx| {
            cx.subscribe(&controller_for_subscription, |_, _, _, cx| cx.notify())
                .detach();

            Self {
                controller: controller_for_struct,
            }
        })
    }

    fn select_session(
        &mut self,
        session_id: SessionId,
        _event: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.controller.update(cx, |controller, cx| {
            controller.handle_command(AppCommand::SelectSession(session_id), cx)
        });
    }

    fn start_new_chat(
        &mut self,
        _event: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.controller.update(cx, |controller, cx| {
            controller.handle_command(AppCommand::StartNewSession, cx)
        });
    }
}

impl Render for SessionSidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controller = self.controller.read(cx);
        let directory: &SessionDirectory = &controller.session_directory;
        let selected = controller.active_session;
        let theme = cx.theme().clone();

        let active_workspace = directory
            .active_workspace()
            .map(|workspace| SharedString::from(workspace.to_string()));

        let header = SidebarHeader::new().when_some(active_workspace, |header, workspace| {
            header.child(
                v_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::from(IconName::Folder)
                            .with_size(theme.radius)
                            .text_color(theme.sidebar_accent_foreground),
                    )
                    .child(
                        v_flex()
                            .gap_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.sidebar_foreground)
                                    .child(SharedString::from("Active Workspace")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.sidebar_foreground.opacity(0.7))
                                    .child(workspace),
                            ),
                    ),
            )
        });

        let menu_items = directory.entries().cloned().map(|entry| {
            let is_active = Some(entry.id) == selected;
            let session_id = entry.id;
            let timestamp = div()
                .text_xs()
                .text_color(theme.sidebar_foreground.opacity(0.6))
                .child(SharedString::from(entry.timestamp.clone()));

            SidebarMenuItem::new(SharedString::from(entry.title.clone()))
                .icon(if is_active {
                    IconName::CircleCheck
                } else {
                    IconName::CircleUser
                })
                .active(is_active)
                .suffix(timestamp)
                .on_click(cx.listener(move |view, event, window, cx| {
                    view.select_session(session_id, event, window, cx);
                }))
        });

        Sidebar::left()
            .width(px(260.))
            .border_width(px(0.))
            .header(header)
            .child(
                SidebarGroup::new("Recent Sessions").child(SidebarMenu::new().children(menu_items)),
            )
            .footer(
                SidebarFooter::new().child(
                    Button::new("new-chat")
                        .label("New Chat")
                        .icon(IconName::Plus)
                        .primary()
                        .w_full()
                        .on_click(cx.listener(Self::start_new_chat)),
                ),
            )
    }
}
