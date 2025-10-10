use crate::model::Message;
use crate::model::MessageRole;
use gpui::Pixels;
use gpui::SharedString;
use gpui::prelude::*;
use gpui::px;
use gpui_component::Sizable;
use gpui_component::Theme;
use gpui_component::h_flex;
use gpui_component::tag::Tag;
use gpui_component::v_flex;

pub fn render_message(message: &Message, radius: Pixels, theme: &Theme) -> gpui::AnyElement {
    match message.role {
        MessageRole::User => h_flex()
            .justify_end()
            .child(
                v_flex()
                    .gap_1()
                    .max_w(px(520.))
                    .p_3()
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
                    .rounded(radius)
                    .shadow_md()
                    .child(SharedString::from(message.content.clone())),
            )
            .into_any_element(),
        MessageRole::Assistant => h_flex()
            .justify_start()
            .child(
                v_flex()
                    .gap_1()
                    .max_w(px(520.))
                    .p_3()
                    .bg(theme.secondary)
                    .text_color(theme.foreground)
                    .rounded(radius)
                    .border_1()
                    .border_color(theme.border)
                    .child(SharedString::from(message.content.clone())),
            )
            .into_any_element(),
        MessageRole::System => h_flex()
            .justify_center()
            .child(
                Tag::secondary()
                    .small()
                    .rounded(radius)
                    .child(SharedString::from(message.content.clone())),
            )
            .into_any_element(),
    }
}
