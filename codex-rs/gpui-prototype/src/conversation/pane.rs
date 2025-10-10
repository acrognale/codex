use crate::composer::ComposerBar;
use crate::controller::AppController;
use crate::messages::render_message;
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
use gpui_component::StyledExt;
use gpui_component::button::Button;
use gpui_component::button::ButtonVariants;
use gpui_component::h_flex;
use gpui_component::scroll::ScrollbarAxis;
use gpui_component::tag::Tag;
use gpui_component::v_flex;

pub struct ConversationPane {
    controller: Entity<AppController>,
    composer: Entity<ComposerBar>,
    inspector_visible: Entity<bool>,
}

impl ConversationPane {
    pub fn new(
        window: &mut Window,
        controller: Entity<AppController>,
        inspector_visible: Entity<bool>,
        cx: &mut App,
    ) -> Entity<Self> {
        let composer = ComposerBar::new(window, controller.clone(), cx);
        let composer_for_struct = composer.clone();
        let controller_for_subscription = controller.clone();
        let controller_for_struct = controller.clone();
        let inspector_visible_for_struct = inspector_visible.clone();

        cx.new(|cx| {
            cx.subscribe(&controller_for_subscription, |_, _, _, cx| cx.notify())
                .detach();

            Self {
                controller: controller_for_struct,
                composer: composer_for_struct,
                inspector_visible: inspector_visible_for_struct,
            }
        })
    }

    fn toggle_inspector(
        &mut self,
        _event: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector_visible.update(cx, |value, cx| {
            *value = !*value;
            cx.notify();
        });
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

        let inspector_visible = *self.inspector_visible.read(cx);
        let radius = cx.theme().radius;
        let theme = cx.theme().clone();

        let status_tag = record.conversation.status.clone().map(|status| {
            Tag::info()
                .small()
                .rounded(radius)
                .child(SharedString::from(status))
        });

        let header = h_flex()
            .id("conversation-header")
            .justify_between()
            .items_center()
            .p_4()
            .gap_4()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex().gap_1().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .rounded_full()
                                .size(px(32.))
                                .bg(theme.primary.opacity(0.2))
                                .text_color(theme.primary_foreground)
                                .items_center()
                                .justify_center()
                                .child(Icon::from(IconName::Bot)),
                        )
                        .child(
                            v_flex()
                                .gap_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.foreground)
                                        .child(SharedString::from(record.title.clone())),
                                )
                                .child(div().text_xs().text_color(theme.muted_foreground).child(
                                    SharedString::from(format!(
                                        "{} • {}",
                                        record.workspace, record.subtitle
                                    )),
                                )),
                        ),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when_some(status_tag, |this, tag| this.child(tag))
                    .child(
                        Button::new("toggle-inspector")
                            .label(if inspector_visible {
                                "Hide Inspector"
                            } else {
                                "Show Inspector"
                            })
                            .ghost()
                            .icon(IconName::Inspector)
                            .on_click(cx.listener(Self::toggle_inspector)),
                    ),
            );

        let transcript = v_flex()
            .gap_3()
            .children(
                record
                    .conversation
                    .messages
                    .iter()
                    .map(|message| render_message(message, radius, &theme)),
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
