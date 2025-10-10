use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use anyhow::Result;
use codex_core::AuthManager;
use codex_core::ConversationItem;
use codex_core::ConversationManager;
use codex_core::ConversationsPage;
use codex_core::Cursor;
use codex_core::INTERACTIVE_SESSION_SOURCES;
use codex_core::RolloutRecorder;
use codex_core::config::find_codex_home;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseItem;
use codex_protocol::protocol::InputMessageKind;
use codex_protocol::protocol::SessionMetaLine;
use codex_protocol::protocol::SessionSource;
use codex_protocol::protocol::USER_MESSAGE_BEGIN;
use serde_json::Value;
use time::OffsetDateTime;
use time::UtcOffset;
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use tracing::debug;
use tracing::warn;

#[derive(Clone)]
pub struct RuntimeContext {
    inner: Arc<RuntimeState>,
}

struct RuntimeState {
    codex_home: PathBuf,
    auth_manager: Arc<AuthManager>,
    conversation_manager: Arc<ConversationManager>,
    overrides: RuntimeOverrides,
}

#[derive(Clone, Debug)]
pub struct RuntimeOverrides {
    pub workspace_path: Option<PathBuf>,
    pub approval: AskForApproval,
    pub sandbox: SandboxMode,
}

use codex_core::protocol::AskForApproval;
use codex_protocol::config_types::SandboxMode;

impl RuntimeOverrides {
    pub fn new(workspace_path: Option<PathBuf>) -> Self {
        Self {
            workspace_path,
            approval: AskForApproval::OnRequest,
            sandbox: SandboxMode::WorkspaceWrite,
        }
    }
}

impl RuntimeContext {
    pub fn new(overrides: RuntimeOverrides) -> Result<Self> {
        let codex_home =
            find_codex_home().context("failed to resolve Codex home directory for runtime")?;

        let auth_manager = AuthManager::shared(codex_home.clone(), false);
        let conversation_manager = Arc::new(ConversationManager::new(
            auth_manager.clone(),
            SessionSource::Cli,
        ));

        let state = RuntimeState {
            codex_home,
            auth_manager,
            conversation_manager,
            overrides,
        };

        Ok(Self {
            inner: Arc::new(state),
        })
    }

    pub fn overrides(&self) -> &RuntimeOverrides {
        &self.inner.overrides
    }

    pub fn conversation_manager(&self) -> Arc<ConversationManager> {
        Arc::clone(&self.inner.conversation_manager)
    }

    pub fn auth_manager(&self) -> Arc<AuthManager> {
        Arc::clone(&self.inner.auth_manager)
    }

    pub async fn list_sessions_page(
        &self,
        page_size: usize,
        cursor: Option<&str>,
    ) -> Result<SessionListPage> {
        let cursor = cursor.map(cursor_from_token).transpose()?;

        let page = RolloutRecorder::list_conversations(
            &self.inner.codex_home,
            page_size,
            cursor.as_ref(),
            INTERACTIVE_SESSION_SOURCES,
        )
        .await
        .with_context(|| "failed to list Codex sessions")?;

        Ok(page_to_list_page(page))
    }

    pub async fn list_sessions_for_workspace(
        &self,
        page_size: usize,
        cursor: Option<&str>,
    ) -> Result<SessionListPage> {
        let mut cursor_token = cursor.map(|s| s.to_string());
        let workspace = self.inner.overrides.workspace_path.clone();

        loop {
            let page = self
                .list_sessions_page(page_size, cursor_token.as_deref())
                .await?;
            let SessionListPage {
                mut sessions,
                next_cursor,
                num_scanned_files,
                reached_scan_cap,
            } = page;

            if let Some(workspace_path) = workspace.as_ref() {
                sessions.retain(|summary| summary.matches_workspace(workspace_path));
            }

            let should_return =
                workspace.is_none() || !sessions.is_empty() || next_cursor.is_none();

            if should_return {
                return Ok(SessionListPage {
                    sessions,
                    next_cursor,
                    num_scanned_files,
                    reached_scan_cap,
                });
            }

            cursor_token = next_cursor;
            if cursor_token.is_none() {
                return Ok(SessionListPage {
                    sessions,
                    next_cursor: None,
                    num_scanned_files,
                    reached_scan_cap,
                });
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct SessionListPage {
    pub sessions: Vec<SessionSummary>,
    pub next_cursor: Option<String>,
    pub num_scanned_files: usize,
    pub reached_scan_cap: bool,
}

#[derive(Clone, Debug)]
pub struct SessionSummary {
    pub path: PathBuf,
    pub preview: Option<String>,
    pub timestamp: Option<String>,
    pub session_id: Option<String>,
    pub workspace_path: Option<PathBuf>,
}

impl SessionSummary {
    pub fn matches_workspace(&self, workspace: &Path) -> bool {
        let Some(candidate) = self.workspace_path.as_ref() else {
            return false;
        };
        paths_equivalent(candidate, workspace)
    }
}

fn page_to_list_page(page: ConversationsPage) -> SessionListPage {
    let sessions = page
        .items
        .iter()
        .filter_map(|item| summary_from_item(item).ok())
        .collect();

    SessionListPage {
        sessions,
        next_cursor: page.next_cursor.as_ref().and_then(cursor_to_string),
        num_scanned_files: page.num_scanned_files,
        reached_scan_cap: page.reached_scan_cap,
    }
}

fn summary_from_item(item: &ConversationItem) -> Result<SessionSummary> {
    let path = item.path.clone();
    let preview = preview_from_head(&item.head);
    let timestamp = timestamp_from_head(&item.head);
    let session_id = session_id_from_head(&item.head);
    let workspace_path = workspace_path_from_head(&item.head).map(canonicalize_lossy);

    Ok(SessionSummary {
        path,
        preview,
        timestamp,
        session_id,
        workspace_path,
    })
}

fn timestamp_from_head(head: &[Value]) -> Option<String> {
    let first = head.first()?;
    first
        .get("timestamp")
        .and_then(Value::as_str)
        .map(|s| s.to_string())
}

fn session_id_from_head(head: &[Value]) -> Option<String> {
    head.iter().find_map(|value| {
        let meta: SessionMetaLine = serde_json::from_value(value.clone()).ok()?;
        Some(meta.meta.id.to_string())
    })
}

fn preview_from_head(head: &[Value]) -> Option<String> {
    head.iter()
        .filter_map(|value| serde_json::from_value::<ResponseItem>(value.clone()).ok())
        .find_map(|item| match item {
            ResponseItem::Message { role, content, .. } if role == "user" => {
                let preview = content
                    .into_iter()
                    .filter_map(|content| match content {
                        ContentItem::InputText { text }
                            if matches!(
                                InputMessageKind::from(("user", text.as_str())),
                                InputMessageKind::Plain
                            ) =>
                        {
                            let text = match text.find(USER_MESSAGE_BEGIN) {
                                Some(idx) => {
                                    text[idx + USER_MESSAGE_BEGIN.len()..].trim().to_string()
                                }
                                None => text,
                            };
                            Some(text)
                        }
                        _ => None,
                    })
                    .collect::<String>();

                if preview.is_empty() {
                    None
                } else {
                    Some(preview)
                }
            }
            _ => None,
        })
}

fn workspace_path_from_head(head: &[Value]) -> Option<PathBuf> {
    head.iter().find_map(|value| {
        let meta: SessionMetaLine = serde_json::from_value(value.clone()).ok()?;
        Some(meta.meta.cwd)
    })
}

fn canonicalize_lossy(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        std::fs::canonicalize(&path).unwrap_or(path)
    } else if let Ok(canonical) = std::fs::canonicalize(&path) {
        canonical
    } else {
        path
    }
}

fn paths_equivalent(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }

    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        (Err(err_a), Err(err_b)) => {
            debug!(
                ?err_a,
                ?err_b,
                "failed to canonicalize paths for comparison"
            );
            false
        }
        (Err(err), _) | (_, Err(err)) => {
            warn!(?err, "failed to canonicalize path for comparison");
            false
        }
    }
}

fn cursor_from_token(token: &str) -> Result<Cursor> {
    let value = Value::String(token.to_string());
    serde_json::from_value::<Cursor>(value)
        .with_context(|| "invalid session pagination cursor".to_string())
}

fn cursor_to_string(cursor: &Cursor) -> Option<String> {
    match serde_json::to_value(cursor).ok()? {
        Value::String(token) => Some(token),
        _ => None,
    }
}

pub fn format_timestamp(timestamp: &str) -> String {
    let Ok(parsed) = OffsetDateTime::parse(timestamp, &Rfc3339) else {
        return timestamp.to_string();
    };

    let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
    let localized = parsed.to_offset(offset);

    let format = format_description!(
        "[month repr:short] [day padding:space], [year] [hour repr:12]:[minute] [period]"
    );

    localized
        .format(&format)
        .unwrap_or_else(|_| timestamp.to_string())
}
