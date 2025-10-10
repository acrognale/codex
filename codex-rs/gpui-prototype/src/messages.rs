use crate::model::CommandEntry;
use crate::model::ConversationContent;
use crate::model::ConversationEntry;
use crate::model::ConversationRole;
use crate::model::PatchChange;
use crate::model::PatchChangeKind;
use crate::model::PatchEntry;
use crate::model::ReasoningEntry;
use gpui::Pixels;
use gpui::SharedString;
use gpui::div;
use gpui::prelude::*;
use gpui::px;
use gpui_component::Sizable;
use gpui_component::Theme;
use gpui_component::h_flex;
use gpui_component::tag::Tag;
use gpui_component::v_flex;

const MAX_MESSAGE_WIDTH: f32 = 520.0;

pub fn render_entry(entry: &ConversationEntry, radius: Pixels, theme: &Theme) -> gpui::AnyElement {
    match (&entry.role, &entry.content) {
        (ConversationRole::User, ConversationContent::Text(text)) => {
            render_user_message(text, radius, theme)
        }
        (ConversationRole::Assistant, ConversationContent::Text(text)) => {
            render_assistant_message(text, radius, theme)
        }
        (
            ConversationRole::System | ConversationRole::Status | ConversationRole::Info,
            ConversationContent::Text(text),
        ) => render_system_message(text, radius, theme),
        (ConversationRole::Reasoning, ConversationContent::Reasoning(reasoning)) => {
            render_reasoning(reasoning, radius, theme)
        }
        (ConversationRole::Command, ConversationContent::Command(command)) => {
            render_command(command, radius, theme)
        }
        (ConversationRole::Patch, ConversationContent::Patch(patch)) => {
            render_patch(patch, radius, theme)
        }
        (_, ConversationContent::Text(text)) => render_assistant_message(text, radius, theme),
        _ => render_system_message("Unsupported entry", radius, theme),
    }
}

fn render_user_message(text: &str, radius: Pixels, theme: &Theme) -> gpui::AnyElement {
    h_flex()
        .justify_end()
        .child(
            v_flex()
                .gap_1()
                .max_w(px(MAX_MESSAGE_WIDTH))
                .p_3()
                .bg(theme.primary)
                .text_color(theme.primary_foreground)
                .rounded(radius)
                .shadow_md()
                .child(SharedString::from(text.to_string())),
        )
        .into_any_element()
}

fn render_assistant_message(text: &str, radius: Pixels, theme: &Theme) -> gpui::AnyElement {
    h_flex()
        .justify_start()
        .child(
            v_flex()
                .gap_1()
                .max_w(px(MAX_MESSAGE_WIDTH))
                .p_3()
                .bg(theme.secondary)
                .text_color(theme.foreground)
                .rounded(radius)
                .border_1()
                .border_color(theme.border)
                .child(SharedString::from(text.to_string())),
        )
        .into_any_element()
}

fn render_system_message(text: &str, radius: Pixels, _theme: &Theme) -> gpui::AnyElement {
    h_flex()
        .justify_center()
        .child(
            Tag::secondary()
                .small()
                .rounded(radius / 1.5)
                .child(SharedString::from(text.to_string())),
        )
        .into_any_element()
}

fn render_reasoning(entry: &ReasoningEntry, radius: Pixels, theme: &Theme) -> gpui::AnyElement {
    h_flex()
        .justify_start()
        .child(
            v_flex()
                .gap_1()
                .max_w(px(MAX_MESSAGE_WIDTH))
                .p_3()
                .bg(theme.sidebar.opacity(0.4))
                .text_color(theme.muted_foreground)
                .rounded(radius)
                .border_1()
                .border_color(theme.border)
                .child(SharedString::from(entry.text.clone())),
        )
        .into_any_element()
}

fn render_command(entry: &CommandEntry, radius: Pixels, theme: &Theme) -> gpui::AnyElement {
    let mut container = v_flex()
        .gap_2()
        .max_w(px(MAX_MESSAGE_WIDTH))
        .p_3()
        .bg(theme.secondary.opacity(0.12))
        .border_1()
        .border_color(theme.border)
        .rounded(radius);

    container = container.child(
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(SharedString::from(format!("$ {}", entry.command_line))),
            )
            .when_some(entry.working_directory.as_ref(), |this, cwd| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(SharedString::from(format!("in {}", cwd))),
                )
            })
            .when_some(entry.duration.as_ref(), |this, duration| {
                this.child(
                    Tag::secondary()
                        .small()
                        .rounded(radius / 2.0)
                        .child(SharedString::from(duration.clone())),
                )
            })
            .when_some(entry.exit_code, |this, code| {
                let tag = if code == 0 {
                    Tag::success()
                } else {
                    Tag::danger()
                };
                this.child(
                    tag.small()
                        .rounded(radius / 2.0)
                        .child(SharedString::from(format!("exit {code}"))),
                )
            }),
    );

    if let Some(stdout) = entry.stdout.as_ref() {
        container = container.child(render_shell_block("stdout", stdout, theme));
    }

    if let Some(stderr) = entry.stderr.as_ref() {
        container = container.child(render_shell_block("stderr", stderr, theme));
    }

    if let Some(output) = entry.formatted_output.as_ref() {
        container = container.child(render_shell_block("output", output, theme));
    }

    h_flex().justify_start().child(container).into_any_element()
}

fn render_shell_block(label: &str, content: &str, theme: &Theme) -> gpui::AnyElement {
    let heading = label.to_ascii_uppercase();
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(SharedString::from(heading)),
        )
        .child(
            div()
                .p_3()
                .bg(theme.sidebar.opacity(0.16))
                .text_color(theme.foreground)
                .rounded(px(6.0))
                .child(SharedString::from(content.to_string())),
        )
        .into_any_element()
}

fn render_patch(entry: &PatchEntry, radius: Pixels, theme: &Theme) -> gpui::AnyElement {
    let mut container = v_flex()
        .gap_2()
        .max_w(px(MAX_MESSAGE_WIDTH))
        .p_3()
        .bg(theme.secondary.opacity(0.08))
        .rounded(radius)
        .border_1()
        .border_color(theme.border);

    if !entry.changes.is_empty() {
        let changes = entry
            .changes
            .iter()
            .map(|change| render_patch_change(change, radius))
            .collect::<Vec<_>>();
        container = container.child(v_flex().gap_1().children(changes));
    }

    if let Some(stdout) = entry.stdout.as_ref() {
        container = container.child(render_shell_block("stdout", stdout, theme));
    }

    if let Some(stderr) = entry.stderr.as_ref() {
        container = container.child(render_shell_block("stderr", stderr, theme));
    }

    if !entry.diffs.is_empty() {
        for diff in &entry.diffs {
            container = container.child(render_shell_block("diff", diff, theme));
        }
    }

    if let Some(success) = entry.success {
        let tag = if success {
            Tag::success()
        } else {
            Tag::danger()
        };
        container = container.child(tag.small().rounded(radius / 2.0).child(SharedString::from(
            if success { "Applied" } else { "Failed" },
        )));
    }

    if entry.auto_approved {
        container = container.child(
            Tag::info()
                .small()
                .rounded(radius / 2.0)
                .child(SharedString::from("Auto-approved")),
        );
    }

    h_flex().justify_start().child(container).into_any_element()
}

fn render_patch_change(change: &PatchChange, radius: Pixels) -> gpui::AnyElement {
    let (label, tone) = match change.kind {
        PatchChangeKind::Add => ("A", Tag::success()),
        PatchChangeKind::Delete => ("D", Tag::danger()),
        PatchChangeKind::Update => ("M", Tag::secondary()),
    };

    let mut tag = tone
        .small()
        .rounded(radius / 2.0)
        .child(SharedString::from(format!("{} {}", label, change.path)));

    if let Some(move_path) = change.move_path.as_ref() {
        tag = tag.child(SharedString::from(format!(" → {}", move_path)));
    }

    tag.into_any_element()
}
