use crate::app::AppCommand;
use crate::app::AppEvent;
use crate::controller::AppController;
use gpui::App;
use gpui::Context;
use gpui::Entity;
use gpui::Render;
use gpui::SharedString;
use gpui::Window;
use gpui::prelude::*;
use gpui::px;
use gpui_component::ActiveTheme;
use gpui_component::Disableable;
use gpui_component::IconName;
use gpui_component::button::Button;
use gpui_component::button::ButtonGroup;
use gpui_component::button::ButtonVariants;
use gpui_component::group_box::GroupBox;
use gpui_component::h_flex;
use gpui_component::input::InputState;
use gpui_component::input::TextInput;
use gpui_component::v_flex;

pub struct ComposerBar {
    controller: Entity<AppController>,
    input_state: Entity<InputState>,
    pending_clear: bool,
}

impl ComposerBar {
    pub fn new(
        window: &mut Window,
        controller: Entity<AppController>,
        cx: &mut App,
    ) -> Entity<Self> {
        let input_state = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line()
                .auto_grow(2, 6)
                .placeholder("Ask Codex anything…")
        });

        let input_state_for_struct = input_state.clone();
        let controller_for_subscription = controller.clone();
        let controller_for_struct = controller.clone();

        cx.new(|cx| {
            cx.subscribe(
                &controller_for_subscription,
                |this: &mut Self, _, event: &AppEvent, cx| match event {
                    AppEvent::StateChanged => cx.notify(),
                    AppEvent::ComposerCleared => {
                        this.pending_clear = true;
                        cx.notify();
                    }
                },
            )
            .detach();

            Self {
                controller: controller_for_struct,
                input_state: input_state_for_struct,
                pending_clear: false,
            }
        })
    }

    fn clear_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self
            .input_state
            .update(cx, |state, input_cx| state.set_value("", window, input_cx));
        self.pending_clear = false;
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let draft = self.input_state.read(cx).value();
        let trimmed = draft.trim();
        if trimmed.is_empty() {
            return;
        }

        self.controller.update(cx, |controller, cx| {
            controller.handle_command(
                AppCommand::SendDraft {
                    text: trimmed.to_string(),
                },
                cx,
            );
        });
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.controller.update(cx, |controller, cx| {
            controller.handle_command(AppCommand::ClearDraft, cx)
        });
    }

    fn handle_action(
        &mut self,
        action: ComposerAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ComposerAction::Send => self.send(cx),
            ComposerAction::Cancel => self.cancel(cx),
        }
    }
}

enum ComposerAction {
    Send,
    Cancel,
}

impl Render for ComposerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pending_clear {
            self.clear_input(window, cx);
        }

        let has_active_session = {
            let controller = self.controller.read(cx);
            controller.active_session.is_some()
        };

        let draft = self.input_state.read(cx).value();
        let draft_is_empty = draft.trim().is_empty();
        let send_disabled = draft_is_empty || !has_active_session;

        v_flex()
            .gap_3()
            .p_4()
            .bg(cx.theme().background)
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                GroupBox::new().fill().title("Compose").child(
                    TextInput::new(&self.input_state)
                        .h(px(140.))
                        .cleanable()
                        .bordered(true)
                        .focus_bordered(true),
                ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(
                        "⌘⏎ send · Esc cancel · Shift+Enter new line",
                    ))
                    .child(
                        ButtonGroup::new("composer-actions")
                            .compact()
                            .children([
                                Button::new("compose-cancel")
                                    .label("Cancel")
                                    .ghost()
                                    .disabled(draft_is_empty),
                                Button::new("compose-send")
                                    .label("Send")
                                    .primary()
                                    .icon(IconName::ArrowUp)
                                    .disabled(send_disabled),
                            ])
                            .on_click(cx.listener(
                                move |view, selection: &Vec<usize>, window, cx| {
                                    if selection.iter().any(|ix| *ix == 0) {
                                        view.handle_action(ComposerAction::Cancel, window, cx);
                                    } else if selection.iter().any(|ix| *ix == 1) {
                                        view.handle_action(ComposerAction::Send, window, cx);
                                    }
                                },
                            )),
                    ),
            )
    }
}
