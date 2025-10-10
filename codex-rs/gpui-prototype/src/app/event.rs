use crate::model::SessionId;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum AppCommand {
    StartNewSession,
    SelectSession(SessionId),
    SendDraft { text: String },
    ClearDraft,
    OpenWorkspace { path: PathBuf },
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    StateChanged,
    ComposerCleared,
}
