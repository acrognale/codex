use gpui::App;
use gpui::Context;
use gpui::Entity;
use gpui::EventEmitter;
use gpui::prelude::*;

use crate::app::AppCommand;
use crate::app::AppEvent;
use crate::model::ConversationState;
use crate::model::Message;
use crate::model::MessageRole;
use crate::model::SessionDirectory;
use crate::model::SessionId;
use crate::model::SessionListEntry;
use crate::model::UsageSummary;

pub struct AppController {
    sessions: Vec<SessionRecord>,
    pub session_directory: SessionDirectory,
    pub active_session: Option<SessionId>,
    next_session_id: usize,
}

impl EventEmitter<AppEvent> for AppController {}

impl AppController {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let controller = Self::with_sample_data();
        cx.new(|_| controller)
    }

    pub fn handle_command(&mut self, command: AppCommand, cx: &mut Context<Self>) {
        match command {
            AppCommand::StartNewSession => self.start_new_session(cx),
            AppCommand::SelectSession(session_id) => self.select_session(session_id, cx),
            AppCommand::SendDraft { text } => self.send_draft(text, cx),
            AppCommand::ClearDraft => self.clear_draft(cx),
        }
    }

    pub fn active_record(&self) -> Option<&SessionRecord> {
        self.active_session
            .and_then(|id| self.sessions.iter().find(|record| record.id == id))
    }

    fn with_sample_data() -> Self {
        let sessions = Self::sample_sessions();
        let active_session = sessions.first().map(|session| session.id);
        let next_session_id = sessions.len();

        let mut controller = Self {
            sessions,
            session_directory: SessionDirectory::default(),
            active_session,
            next_session_id,
        };

        controller.rebuild_directory();
        controller
    }

    fn start_new_session(&mut self, cx: &mut Context<Self>) {
        let session_id = SessionId(self.next_session_id);
        self.next_session_id += 1;

        let conversation = ConversationState::new(session_id)
            .with_messages(vec![Message::new(
                MessageRole::System,
                "This is a fresh conversation. Type in the composer below to get started.",
            )])
            .with_status(Some("Waiting for first message".to_string()));

        let usage = UsageSummary::default().with_context_remaining_percent(100.0);

        let record = SessionRecord {
            id: session_id,
            title: format!("Untitled Chat {}", session_id.0 + 1),
            subtitle: "Draft conversation ready to start".to_string(),
            timestamp: "Just now".to_string(),
            workspace: "current workspace".to_string(),
            conversation,
            usage,
        };

        self.sessions.insert(0, record);
        self.active_session = Some(session_id);
        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);
    }

    fn select_session(&mut self, session_id: SessionId, cx: &mut Context<Self>) {
        if !self.sessions.iter().any(|session| session.id == session_id) {
            return;
        }

        if self.active_session == Some(session_id) {
            return;
        }

        self.active_session = Some(session_id);
        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);
    }

    fn send_draft(&mut self, text: String, cx: &mut Context<Self>) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }

        let Some(active_id) = self.active_session else {
            return;
        };

        let Some(record) = self
            .sessions
            .iter_mut()
            .find(|session| session.id == active_id)
        else {
            return;
        };

        record
            .conversation
            .messages
            .push(Message::new(MessageRole::User, trimmed));
        record.conversation.messages.push(Message::new(
            MessageRole::Assistant,
            "Here's where Codex would craft a response once the runtime is wired in.",
        ));
        record.conversation.status = Some("Reply sent just now".to_string());
        record.timestamp = "Just now".to_string();
        record.usage.last_turn_tokens = record.usage.last_turn_tokens.saturating_add(412);
        record.usage.session_total_tokens = record.usage.session_total_tokens.saturating_add(1_720);
        record.usage.usage_percent = (record.usage.usage_percent + 6.5).min(100.0);
        record.usage.context_remaining_percent =
            (record.usage.context_remaining_percent - 6.5).max(0.0);

        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);
        cx.emit(AppEvent::ComposerCleared);
    }

    fn clear_draft(&mut self, cx: &mut Context<Self>) {
        let Some(active_id) = self.active_session else {
            return;
        };

        let Some(record) = self
            .sessions
            .iter_mut()
            .find(|session| session.id == active_id)
        else {
            return;
        };

        record.conversation.status = Some("Draft cleared".to_string());
        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);
        cx.emit(AppEvent::ComposerCleared);
    }

    fn rebuild_directory(&mut self) {
        self.session_directory.sessions =
            self.sessions.iter().map(SessionRecord::to_entry).collect();
        self.session_directory.placeholder = None;
        self.session_directory.selected = self.active_session;
    }

    fn sample_sessions() -> Vec<SessionRecord> {
        let gpui_messages = vec![
            Message::new(
                MessageRole::System,
                "Codex is connected. Let me know how I can help in this workspace.",
            ),
            Message::new(
                MessageRole::User,
                "Generate a GPUI layout that mirrors our macOS shell.",
            ),
            Message::new(
                MessageRole::Assistant,
                "Sure thing! I'll scaffold the sidebar, conversation column, and inspector with Codex-flavoured components so we can iterate on styling.",
            ),
            Message::new(
                MessageRole::Assistant,
                "Once you're happy with the framing we can swap in the live Codex runtime wiring.",
            ),
        ];

        let release_messages = vec![
            Message::new(
                MessageRole::User,
                "Give me a quick summary of our latest release notes.",
            ),
            Message::new(
                MessageRole::Assistant,
                "Highlights:\n• Native Apply Patch re-entry\n• Improved workspace discovery\n• Experimental GPUI shell",
            ),
        ];

        let planning_messages = vec![
            Message::new(
                MessageRole::User,
                "Brainstorm onboarding tweaks for first-run.",
            ),
            Message::new(
                MessageRole::Assistant,
                "Consider a guided tour, quick start tasks, and inline explanations when users first connect a repo.",
            ),
        ];

        vec![
            SessionRecord {
                id: SessionId(0),
                title: "GPUI Shell Mock".to_string(),
                subtitle: "Sketching Codex desktop in Rust".to_string(),
                timestamp: "Just now".to_string(),
                workspace: "macdex-proto".to_string(),
                conversation: ConversationState::new(SessionId(0))
                    .with_messages(gpui_messages)
                    .with_status(Some("Streaming response…".to_string())),
                usage: UsageSummary::default()
                    .with_usage_percent(64.0)
                    .with_last_turn_tokens(1_238)
                    .with_session_total_tokens(18_440)
                    .with_context_remaining_percent(36.0),
            },
            SessionRecord {
                id: SessionId(1),
                title: "Release Notes Review".to_string(),
                subtitle: "Summarize the 0.44.0 updates".to_string(),
                timestamp: "16 min ago".to_string(),
                workspace: "codex-runtime".to_string(),
                conversation: ConversationState::new(SessionId(1))
                    .with_messages(release_messages)
                    .with_status(None),
                usage: UsageSummary::default()
                    .with_usage_percent(41.0)
                    .with_last_turn_tokens(802)
                    .with_session_total_tokens(11_284)
                    .with_context_remaining_percent(59.0),
            },
            SessionRecord {
                id: SessionId(2),
                title: "Workspace planning".to_string(),
                subtitle: "Draft the onboarding improvements".to_string(),
                timestamp: "Yesterday".to_string(),
                workspace: "design-docs".to_string(),
                conversation: ConversationState::new(SessionId(2))
                    .with_messages(planning_messages)
                    .with_status(None),
                usage: UsageSummary::default()
                    .with_usage_percent(24.0)
                    .with_last_turn_tokens(412)
                    .with_session_total_tokens(7_512)
                    .with_context_remaining_percent(76.0),
            },
        ]
    }
}

#[derive(Clone)]
pub struct SessionRecord {
    pub id: SessionId,
    pub title: String,
    pub subtitle: String,
    pub timestamp: String,
    pub workspace: String,
    pub conversation: ConversationState,
    pub usage: UsageSummary,
}

impl SessionRecord {
    fn to_entry(&self) -> SessionListEntry {
        SessionListEntry {
            id: self.id,
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            timestamp: self.timestamp.clone(),
            workspace: self.workspace.clone(),
            status: self.conversation.status.clone(),
            is_placeholder: false,
        }
    }
}
