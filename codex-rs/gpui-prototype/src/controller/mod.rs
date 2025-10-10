use gpui::App;
use gpui::Context;
use gpui::Entity;
use gpui::EventEmitter;
use gpui::prelude::*;
use std::path::PathBuf;
use tracing::error;

use crate::app::AppCommand;
use crate::app::AppEvent;
use crate::model::ConversationState;
use crate::model::SessionDirectory;
use crate::model::SessionId;
use crate::model::SessionListEntry;
use crate::model::UsageSummary;
use crate::runtime::RuntimeContext;
use crate::runtime::RuntimeConversationHandle;
use crate::runtime::RuntimeOverrides;
use crate::runtime::SessionListPage;
use crate::runtime::SessionSummary;
use crate::runtime::format_timestamp;
use crate::workspace::WorkspaceDirectory;
use crate::workspace::WorkspaceEntry;
use crate::workspace::WorkspaceId;
use crate::workspace::canonicalize_path;
use codex_core::protocol::Event;
use codex_core::protocol::EventMsg;
use codex_core::protocol::UserMessageEvent;

const SESSION_PAGE_SIZE: usize = 40;

pub struct AppController {
    sessions: Vec<SessionRecord>,
    pub session_directory: SessionDirectory,
    pub active_session: Option<SessionId>,
    next_session_id: usize,
    pub workspaces: WorkspaceDirectory,
    next_workspace_id: usize,
    runtime: Option<RuntimeContext>,
    session_next_cursor: Option<String>,
    active_runtime: Option<RuntimeConversationHandle>,
    runtime_session_id: Option<SessionId>,
    active_runtime_generation: Option<u64>,
    next_runtime_generation: u64,
}

impl EventEmitter<AppEvent> for AppController {}

impl Default for AppController {
    fn default() -> Self {
        Self {
            sessions: Vec::new(),
            session_directory: SessionDirectory::default(),
            active_session: None,
            next_session_id: 0,
            workspaces: WorkspaceDirectory::default(),
            next_workspace_id: 0,
            runtime: None,
            session_next_cursor: None,
            active_runtime: None,
            runtime_session_id: None,
            active_runtime_generation: None,
            next_runtime_generation: 0,
        }
    }
}

impl AppController {
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self::default())
    }

    pub fn handle_command(&mut self, command: AppCommand, cx: &mut Context<Self>) {
        match command {
            AppCommand::StartNewSession => self.start_new_session(cx),
            AppCommand::SelectSession(session_id) => self.select_session(session_id, cx),
            AppCommand::SendDraft { text } => self.send_draft(text, cx),
            AppCommand::ClearDraft => self.clear_draft(cx),
            AppCommand::OpenWorkspace { path } => self.open_workspace(path, cx),
        }
    }

    pub fn active_record(&self) -> Option<&SessionRecord> {
        self.active_session
            .and_then(|id| self.sessions.iter().find(|record| record.id == id))
    }

    pub fn active_workspace(&self) -> Option<&WorkspaceEntry> {
        self.workspaces.selected_entry()
    }

    fn open_workspace(&mut self, raw_path: PathBuf, cx: &mut Context<Self>) {
        let canonical = canonicalize_path(&raw_path);

        let entry = WorkspaceEntry::new(WorkspaceId(self.next_workspace_id), canonical.clone());
        let id = self.workspaces.upsert(entry);
        if id == WorkspaceId(self.next_workspace_id) {
            self.next_workspace_id += 1;
        }

        self.workspaces.select(id);
        self.reset_sessions();
        self.runtime = None;
        self.session_next_cursor = None;
        self.active_runtime = None;
        self.runtime_session_id = None;
        self.active_runtime_generation = None;
        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);

        self.bootstrap_runtime_for_workspace(id, canonical, cx);
    }

    fn bootstrap_runtime_for_workspace(
        &mut self,
        workspace_id: WorkspaceId,
        workspace_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let controller = cx.weak_entity();
        let async_cx = cx.to_async();

        async_cx
            .spawn(async move |cx| {
                let overrides = RuntimeOverrides::new(Some(workspace_path.clone()));
                let runtime = match RuntimeContext::new(overrides) {
                    Ok(runtime) => runtime,
                    Err(err) => {
                        error!(
                            ?workspace_path,
                            "failed to initialize Codex runtime: {err:#}"
                        );
                        return;
                    }
                };

                let page = match runtime.list_sessions_for_workspace(SESSION_PAGE_SIZE, None) {
                    Ok(page) => page,
                    Err(err) => {
                        error!(?workspace_path, "failed to load Codex sessions: {err:#}");
                        return;
                    }
                };

                if let Some(controller) = controller.upgrade() {
                    let _ = controller.update(cx, |controller, cx| {
                        if controller.workspaces.selected != Some(workspace_id) {
                            return;
                        }

                        controller.runtime = Some(runtime);
                        controller.session_next_cursor = page.next_cursor.clone();
                        controller.apply_session_page(page);
                        controller.ensure_active_session(cx);
                        cx.emit(AppEvent::StateChanged);
                    });
                }
            })
            .detach();
    }

    fn apply_session_page(&mut self, page: SessionListPage) {
        let Some(workspace_id) = self.workspaces.selected else {
            return;
        };

        self.sessions = page
            .sessions
            .into_iter()
            .enumerate()
            .map(|(index, summary)| {
                SessionRecord::from_runtime_summary(SessionId(index), workspace_id, summary)
            })
            .collect();

        self.next_session_id = self.sessions.len();

        if self
            .active_session
            .is_some_and(|current| !self.sessions.iter().any(|record| record.id == current))
        {
            self.active_session = None;
        }

        if self.active_session.is_none() {
            self.active_session = self.sessions.first().map(|record| record.id);
        }

        self.rebuild_directory();
    }

    fn ensure_active_session(&mut self, cx: &mut Context<Self>) {
        if let Some(session_id) = self.active_session {
            self.start_session_runtime(session_id, cx);
        } else {
            self.active_runtime = None;
            self.runtime_session_id = None;
            self.active_runtime_generation = None;
        }
    }

    fn start_session_runtime(&mut self, session_id: SessionId, cx: &mut Context<Self>) {
        if self.runtime_session_id == Some(session_id) && self.active_runtime.is_some() {
            return;
        }

        let Some(runtime) = self.runtime.clone() else {
            return;
        };

        let Some(record_index) = self
            .sessions
            .iter()
            .position(|record| record.id == session_id)
        else {
            return;
        };

        let rollout_path = match self.sessions[record_index].rollout_path.clone() {
            Some(path) => path,
            None => {
                let conversation = &mut self.sessions[record_index].conversation;
                conversation.clear();
                conversation.status = Some("No transcript for this session yet.".to_string());
                self.rebuild_directory();
                cx.emit(AppEvent::StateChanged);
                return;
            }
        };

        let conversation = &mut self.sessions[record_index].conversation;
        conversation.clear();
        conversation.status = Some("Loading conversation…".to_string());
        self.rebuild_directory();
        cx.emit(AppEvent::StateChanged);

        let generation = self.next_runtime_generation;
        self.next_runtime_generation += 1;
        self.active_runtime_generation = Some(generation);
        self.active_runtime = None;

        let controller = cx.weak_entity();
        let async_cx = cx.to_async();

        async_cx
            .spawn(async move |cx| {
                let session = match runtime.resume_conversation(&rollout_path) {
                    Ok(session) => session,
                    Err(err) => {
                        error!(
                            ?rollout_path,
                            "failed to resume Codex conversation: {err:#}"
                        );
                        if let Some(controller) = controller.upgrade() {
                            let _ = controller.update(cx, |controller, cx| {
                                controller.handle_runtime_error(
                                    session_id,
                                    generation,
                                    format!("Failed to resume conversation: {err}"),
                                );
                                cx.emit(AppEvent::StateChanged);
                            });
                        }
                        return;
                    }
                };

                let (handle, mut events) = session.into_parts();

                if let Some(controller) = controller.upgrade() {
                    let _ = controller.update(cx, |controller, cx| {
                        controller.install_runtime_handle(session_id, generation, handle);
                        cx.emit(AppEvent::StateChanged);
                    });
                }

                while let Some(event) = events.recv().await {
                    if let Some(controller) = controller.upgrade() {
                        let continue_stream = controller
                            .update(cx, |controller, cx| {
                                controller.apply_runtime_event(session_id, generation, event, cx)
                            })
                            .unwrap_or(false);

                        if !continue_stream {
                            break;
                        }
                    } else {
                        break;
                    }
                }

                if let Some(controller) = controller.upgrade() {
                    let _ = controller.update(cx, |controller, _| {
                        if controller.active_runtime_generation == Some(generation) {
                            controller.active_runtime = None;
                            controller.runtime_session_id = None;
                            controller.active_runtime_generation = None;
                        }
                    });
                }
            })
            .detach();
    }

    fn install_runtime_handle(
        &mut self,
        session_id: SessionId,
        generation: u64,
        handle: RuntimeConversationHandle,
    ) {
        if self.active_runtime_generation != Some(generation) {
            return;
        }
        if self.active_session != Some(session_id) {
            return;
        }

        self.active_runtime = Some(handle.clone());
        self.runtime_session_id = Some(session_id);

        if let Some(record) = self
            .sessions
            .iter_mut()
            .find(|record| record.id == session_id)
        {
            if record.conversation.status.as_deref() == Some("Loading conversation…") {
                record.conversation.status = Some("Replaying conversation…".to_string());
            }
        }

        self.rebuild_directory();
    }

    fn handle_runtime_error(&mut self, session_id: SessionId, generation: u64, message: String) {
        if self.active_runtime_generation != Some(generation) {
            return;
        }

        if let Some(record) = self
            .sessions
            .iter_mut()
            .find(|record| record.id == session_id)
        {
            record.conversation.status = Some(message);
        }

        self.active_runtime = None;
        self.runtime_session_id = None;
        self.active_runtime_generation = None;
        self.rebuild_directory();
    }

    fn apply_runtime_event(
        &mut self,
        session_id: SessionId,
        generation: u64,
        event: Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active_runtime_generation != Some(generation) {
            return false;
        }

        let Some(record) = self
            .sessions
            .iter_mut()
            .find(|record| record.id == session_id)
        else {
            return false;
        };

        if let EventMsg::SessionConfigured(configured) = &event.msg {
            record.conversation_id = Some(configured.session_id.to_string());
            record.rollout_path = Some(configured.rollout_path.clone());
            // Clear the temporary loading banner once we have real data.
            record.conversation.status = None;
        }

        if let Some(summary) = record.conversation.apply_event(&event.msg, false) {
            record.usage = summary;
        }

        self.rebuild_directory();
        cx.emit(AppEvent::StateChanged);
        true
    }

    fn start_new_session(&mut self, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspaces.selected_entry().cloned() else {
            return;
        };

        let session_id = SessionId(self.next_session_id);
        self.next_session_id += 1;

        let record = SessionRecord {
            id: session_id,
            title: format!("Session {}", session_id.0 + 1),
            subtitle: workspace.path.display().to_string(),
            timestamp: String::new(),
            workspace_id: workspace.id,
            conversation: ConversationState::new(session_id),
            usage: UsageSummary::default(),
            rollout_path: None,
            conversation_id: None,
        };

        self.sessions.insert(0, record);
        self.active_session = Some(session_id);
        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);

        self.ensure_active_session(cx);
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

        self.ensure_active_session(cx);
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

        let event = EventMsg::UserMessage(UserMessageEvent {
            message: trimmed.to_string(),
            kind: None,
            images: None,
        });
        let _ = record.conversation.apply_event(&event, false);
        record.conversation.status = None;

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

        record.conversation.status = None;
        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);
        cx.emit(AppEvent::ComposerCleared);
    }

    fn rebuild_directory(&mut self) {
        self.session_directory.sessions = self
            .sessions
            .iter()
            .map(|session| {
                let workspace = session.workspace(&self.workspaces);
                session.to_entry(workspace)
            })
            .collect();
        self.session_directory.placeholder = self.placeholder_entry();
        self.session_directory.selected = self.active_session;
    }

    fn placeholder_entry(&self) -> Option<SessionListEntry> {
        if !self.sessions.is_empty() {
            return None;
        }

        let (title, subtitle) = if self.workspaces.selected_entry().is_some() {
            if self.runtime.is_none() {
                (
                    "Loading conversations...".to_string(),
                    "Fetching recent sessions.".to_string(),
                )
            } else {
                (
                    "No conversations yet".to_string(),
                    "Start a new chat to begin.".to_string(),
                )
            }
        } else {
            (
                "No workspace selected".to_string(),
                "Open a folder to connect Codex to your files.".to_string(),
            )
        };

        Some(SessionListEntry {
            id: SessionId(usize::MAX),
            title,
            subtitle,
            timestamp: String::new(),
            workspace: String::new(),
            status: None,
            is_placeholder: true,
        })
    }

    fn reset_sessions(&mut self) {
        self.sessions.clear();
        self.active_session = None;
        self.next_session_id = 0;
        self.session_next_cursor = None;
        self.active_runtime = None;
        self.runtime_session_id = None;
        self.active_runtime_generation = None;
    }
}

#[derive(Clone)]
pub struct SessionRecord {
    pub id: SessionId,
    pub title: String,
    pub subtitle: String,
    pub timestamp: String,
    pub workspace_id: WorkspaceId,
    pub conversation: ConversationState,
    pub usage: UsageSummary,
    pub rollout_path: Option<PathBuf>,
    pub conversation_id: Option<String>,
}

impl SessionRecord {
    fn to_entry(&self, workspace: Option<&WorkspaceEntry>) -> SessionListEntry {
        SessionListEntry {
            id: self.id,
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            timestamp: self.timestamp.clone(),
            workspace: workspace
                .map(|entry| entry.name.clone())
                .unwrap_or_default(),
            status: self.conversation.status.clone(),
            is_placeholder: false,
        }
    }

    pub fn from_runtime_summary(
        id: SessionId,
        workspace_id: WorkspaceId,
        summary: SessionSummary,
    ) -> Self {
        let SessionSummary {
            path,
            preview,
            timestamp,
            session_id,
            workspace_path,
        } = summary;

        let title = preview
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string())
            .unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(|stem| stem.to_string())
                    .unwrap_or_else(|| "Session".to_string())
            });

        let display_timestamp = timestamp
            .as_ref()
            .map(|value| format_timestamp(value))
            .unwrap_or_default();

        let subtitle = if !display_timestamp.is_empty() {
            display_timestamp.clone()
        } else if let Some(ref workspace_path) = workspace_path {
            workspace_path.display().to_string()
        } else {
            String::new()
        };

        Self {
            id,
            title,
            subtitle,
            timestamp: display_timestamp,
            workspace_id,
            conversation: ConversationState::new(id),
            usage: UsageSummary::default(),
            rollout_path: Some(path),
            conversation_id: session_id,
        }
    }

    pub fn workspace<'a>(
        &'a self,
        directory: &'a WorkspaceDirectory,
    ) -> Option<&'a WorkspaceEntry> {
        directory.entry(self.workspace_id)
    }
}
