use crate::model::SessionId;

#[derive(Clone, Debug)]
pub enum AppCommand {
    StartNewSession,
    SelectSession(SessionId),
    SendDraft { text: String },
    ClearDraft,
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    StateChanged,
    ComposerCleared,
}
