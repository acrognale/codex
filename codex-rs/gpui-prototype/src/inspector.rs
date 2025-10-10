use crate::controller::AppController;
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
use gpui_component::Sizable;
use gpui_component::StyledExt;
use gpui_component::description_list::DescriptionList;
use gpui_component::group_box::GroupBox;
use gpui_component::progress::Progress;
use gpui_component::scroll::ScrollbarAxis;
use gpui_component::tag::Tag;
use gpui_component::v_flex;

#[allow(dead_code)]
pub struct InspectorPanel {
    controller: Entity<AppController>,
}

impl InspectorPanel {
    #[allow(dead_code)]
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
}

impl Render for InspectorPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controller = self.controller.read(cx);
        let Some(record) = controller.active_record() else {
            return div().into_any_element();
        };

        let workspace = record.workspace(&controller.workspaces);
        let workspace_name = workspace
            .map(|entry| entry.name.clone())
            .unwrap_or_else(|| "Not set".to_string());
        let workspace_path = workspace
            .map(|entry| entry.path.display().to_string())
            .unwrap_or_default();
        let usage = &record.usage;
        let theme = cx.theme().clone();
        let radius = theme.radius;
        let remaining = usage.context_remaining_percent.max(0.0);

        v_flex()
            .id("inspector")
            .w(px(320.))
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .p_5()
            .gap_4()
            .scrollable(ScrollbarAxis::Vertical)
            .child(
                GroupBox::new().fill().title("Session").child(
                    DescriptionList::horizontal()
                        .bordered(false)
                        .label_width(px(120.))
                        .child(
                            SharedString::from("Workspace"),
                            SharedString::from(workspace_name),
                            1,
                        )
                        .child(
                            SharedString::from("Location"),
                            SharedString::from(workspace_path),
                            1,
                        )
                        .child(
                            SharedString::from("Model"),
                            SharedString::from("gpt-5.5-preview"),
                            1,
                        )
                        .child(
                            SharedString::from("Reasoning"),
                            SharedString::from("Enabled"),
                            1,
                        ),
                ),
            )
            .child(
                GroupBox::new().fill().title("Token usage").child(
                    v_flex()
                        .gap_3()
                        .child(
                            DescriptionList::horizontal()
                                .bordered(false)
                                .label_width(px(140.))
                                .child(
                                    SharedString::from("Last turn"),
                                    SharedString::from(format!(
                                        "{} tokens",
                                        usage.last_turn_tokens
                                    )),
                                    1,
                                )
                                .child(
                                    SharedString::from("Session total"),
                                    SharedString::from(format!(
                                        "{} tokens",
                                        usage.session_total_tokens
                                    )),
                                    1,
                                )
                                .child(
                                    SharedString::from("Context remaining"),
                                    SharedString::from(format!("{remaining:.0}%")),
                                    1,
                                ),
                        )
                        .child(Progress::new().value(usage.usage_percent)),
                ),
            )
            .child(
                GroupBox::new().fill().title("Sandbox").child(
                    DescriptionList::horizontal()
                        .bordered(false)
                        .label_width(px(140.))
                        .child(
                            SharedString::from("Approval"),
                            SharedString::from("Auto-run trusted"),
                            1,
                        )
                        .child(
                            SharedString::from("Mode"),
                            SharedString::from("Full access"),
                            1,
                        ),
                ),
            )
            .child(
                GroupBox::new().fill().title("In-flight operations").child(
                    v_flex()
                        .gap_2()
                        .child(
                            Tag::secondary()
                                .small()
                                .rounded(radius / 1.5)
                                .child(SharedString::from("git status")),
                        )
                        .child(
                            Tag::secondary()
                                .small()
                                .rounded(radius / 1.5)
                                .child(SharedString::from("apply patch")),
                        )
                        .child(
                            Tag::secondary()
                                .small()
                                .rounded(radius / 1.5)
                                .child(SharedString::from("format swift module")),
                        ),
                ),
            )
            .into_any_element()
    }
}
