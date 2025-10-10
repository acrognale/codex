use crate::composer::ComposerBar;
use crate::controller::AppController;
use crate::messages::render_entry;
use gpui::App;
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
use gpui_component::StyledExt;
use gpui_component::h_flex;
use gpui_component::scroll::ScrollbarAxis;
use gpui_component::tag::Tag;
use gpui_component::v_flex;

pub struct ConversationPane {
    controller: Entity<AppController>,
    composer: Entity<ComposerBar>,
}

impl ConversationPane {
    pub fn new(
        window: &mut Window,
        controller: Entity<AppController>,
        cx: &mut App,
    ) -> Entity<Self> {
        let composer = ComposerBar::new(window, controller.clone(), cx);
        let composer_for_struct = composer.clone();
        let controller_for_subscription = controller.clone();
        let controller_for_struct = controller.clone();

        cx.new(|cx| {
            cx.subscribe(&controller_for_subscription, |_, _, _, cx| cx.notify())
                .detach();

            Self {
                controller: controller_for_struct,
                composer: composer_for_struct,
            }
        })
    }
}

impl Render for ConversationPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controller = self.controller.read(cx);
        let Some(record) = controller.active_record() else {
            return v_flex()
                .flex_1()
                .bg(cx.theme().background)
                .justify_center()
                .items_center()
                .child(SharedString::from("No session selected"))
                .into_any_element();
        };

        let radius = cx.theme().radius;
        let theme = cx.theme().clone();
        let header_theme = theme.clone();
        let workspace = record.workspace(&controller.workspaces);

        let status_tag = record.conversation.status.clone().map(|status| {
            let lower = status.to_lowercase();
            let tag = if lower.contains("fail") || lower.contains("error") {
                Tag::danger()
            } else {
                Tag::info()
            };
            tag.small()
                .rounded(radius)
                .child(SharedString::from(status))
        });

        let mut meta_parts = Vec::new();
        if let Some(workspace) = workspace {
            if !workspace.name.trim().is_empty() {
                meta_parts.push(workspace.name.clone());
            }
        }
        if !record.subtitle.trim().is_empty() {
            meta_parts.push(record.subtitle.clone());
        }

        let mut info_block = v_flex().gap_0().child(
            div()
                .text_sm()
                .text_color(header_theme.foreground)
                .child(SharedString::from(record.title.clone())),
        );

        if !meta_parts.is_empty() {
            info_block = info_block.child(
                div()
                    .text_xs()
                    .text_color(header_theme.muted_foreground)
                    .child(SharedString::from(meta_parts.join(" • "))),
            );
        }

        let header = h_flex()
            .id("conversation-header")
            .justify_between()
            .items_center()
            .p_4()
            .gap_4()
            .bg(header_theme.background)
            .border_b_1()
            .border_color(header_theme.border)
            .child(
                v_flex().gap_1().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .rounded_full()
                                .size(px(32.))
                                .bg(header_theme.primary.opacity(0.2))
                                .text_color(header_theme.primary_foreground)
                                .items_center()
                                .justify_center()
                                .child(Icon::from(IconName::Bot)),
                        )
                        .child(info_block),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when_some(status_tag, |this, tag| this.child(tag)),
            );

        let transcript = v_flex()
            .gap_3()
            .children(
                record
                    .conversation
                    .entries
                    .iter()
                    .map(|entry| render_entry(entry, radius, &theme)),
            )
            .p_4()
            .bg(theme.background)
            .scrollable(ScrollbarAxis::Vertical)
            .flex_1();

        v_flex()
            .flex_1()
            .gap_0()
            .bg(cx.theme().background)
            .child(header)
            .child(transcript)
            .child(self.composer.clone())
            .into_any_element()
    }
}
