use crate::app::AppCommand;
use crate::controller::AppController;
use crate::model::SessionDirectory;
use crate::model::SessionId;
use gpui::App;
use gpui::ClickEvent;
use gpui::Context;
use gpui::Entity;
use gpui::PathPromptOptions;
use gpui::Render;
use gpui::SharedString;
use gpui::Window;
use gpui::div;
use gpui::prelude::*;
use gpui::px;
use gpui_component::ActiveTheme;
use gpui_component::Disableable;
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

    fn open_workspace_picker(
        &mut self,
        _event: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from("Open Workspace")),
        });

        let controller = self.controller.clone();
        let async_cx = cx.to_async();
        async_cx
            .spawn(async move |cx| {
                if let Ok(Ok(Some(mut paths))) = receiver.await {
                    if let Some(path) = paths.pop() {
                        let _ = controller.update(cx, move |controller, cx| {
                            controller.handle_command(AppCommand::OpenWorkspace { path }, cx);
                        });
                    }
                }
            })
            .detach();
    }
}

impl Render for SessionSidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controller = self.controller.read(cx);
        let directory: &SessionDirectory = &controller.session_directory;
        let selected = controller.active_session;
        let theme = cx.theme().clone();
        let active_workspace = controller.active_workspace().cloned();

        let header_content = {
            let mut container = v_flex()
                .gap_2()
                .items_start()
                .child(
                    Icon::from(IconName::Folder)
                        .with_size(theme.radius)
                        .text_color(theme.sidebar_accent_foreground),
                );

            if let Some(workspace) = active_workspace.as_ref() {
                container = container.child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.sidebar_foreground)
                                .child(SharedString::from("Active Workspace")),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.sidebar_foreground)
                                .child(SharedString::from(workspace.name.clone())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.sidebar_foreground.opacity(0.6))
                                .child(SharedString::from(workspace.path.display().to_string())),
                        ),
                );
            } else {
                container = container.child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.sidebar_foreground)
                                .child(SharedString::from("No workspace selected")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.sidebar_foreground.opacity(0.7))
                                .child(SharedString::from(
                                    "Choose a folder to connect Codex.",
                                )),
                        ),
                );
            }

            container
        };

        let header = SidebarHeader::new().child(header_content);

        let placeholder_color = theme.sidebar_foreground.opacity(0.6);

        let menu_items = directory.entries().cloned().map(|entry| {
            let is_placeholder = entry.is_placeholder;
            let is_active = Some(entry.id) == selected && !is_placeholder;
            let base_icon = if is_placeholder {
                IconName::Inbox
            } else if is_active {
                IconName::CircleCheck
            } else {
                IconName::CircleUser
            };

            let mut item = SidebarMenuItem::new(SharedString::from(entry.title.clone()))
                .icon(base_icon)
                .active(is_active);

            if !entry.timestamp.trim().is_empty() {
                let timestamp = div()
                    .text_xs()
                    .text_color(theme.sidebar_foreground.opacity(0.6))
                    .child(SharedString::from(entry.timestamp.clone()));
                item = item.suffix(timestamp);
            } else if is_placeholder && !entry.subtitle.trim().is_empty() {
                let subtitle = div()
                    .text_xs()
                    .text_color(placeholder_color)
                    .child(SharedString::from(entry.subtitle.clone()));
                item = item.suffix(subtitle);
            }

            if !is_placeholder {
                let session_id = entry.id;
                item = item.on_click(cx.listener(move |view, event, window, cx| {
                    view.select_session(session_id, event, window, cx);
                }));
            }

            item
        });

            Sidebar::left()
            .width(px(260.))
            .border_width(px(0.))
            .header(header)
            .child(SidebarGroup::new("Recent Sessions").child(SidebarMenu::new().children(menu_items)))
            .footer(
                SidebarFooter::new().child(
                    v_flex()
                        .gap_2()
                        .child(
                            Button::new("open-workspace")
                                .label("Open Folder…")
                                .icon(IconName::FolderOpen)
                                .w_full()
                                .on_click(cx.listener(Self::open_workspace_picker)),
                        )
                        .child(
                            Button::new("new-chat")
                                .label("New Chat")
                                .icon(IconName::Plus)
                                .primary()
                                .w_full()
                                .disabled(active_workspace.is_none())
                                .on_click(cx.listener(Self::start_new_chat)),
                        ),
                ),
            )
    }
}
