use gpui::App;
use gpui::Context;
use gpui::Entity;
use gpui::EventEmitter;
use gpui::prelude::*;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::app::AppCommand;
use crate::app::AppEvent;
use crate::model::ConversationState;
use crate::model::Message;
use crate::model::MessageRole;
use crate::model::SessionDirectory;
use crate::model::SessionId;
use crate::model::SessionListEntry;
use crate::model::UsageSummary;
use crate::workspace::{WorkspaceDirectory, WorkspaceEntry, WorkspaceId};

pub struct AppController {
    sessions: Vec<SessionRecord>,
    pub session_directory: SessionDirectory,
    pub active_session: Option<SessionId>,
    next_session_id: usize,
    pub workspaces: WorkspaceDirectory,
    next_workspace_id: usize,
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
        self.rebuild_directory();

        cx.emit(AppEvent::StateChanged);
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
            (
                "No conversations yet".to_string(),
                "Start a new chat to begin.".to_string(),
            )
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

    pub fn workspace<'a>(
        &'a self,
        directory: &'a WorkspaceDirectory,
    ) -> Option<&'a WorkspaceEntry> {
        directory.entry(self.workspace_id)
    }
}

fn canonicalize_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else if let Ok(canonical) = fs::canonicalize(path) {
        canonical
    } else if let Ok(current_dir) = env::current_dir() {
        current_dir.join(path)
    } else {
        path.to_path_buf()
    }
}
