use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub usize);

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionListEntry {
    pub id: SessionId,
    pub title: String,
    pub subtitle: String,
    pub timestamp: String,
    pub workspace: String,
    pub status: Option<String>,
    pub is_placeholder: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionDirectory {
    pub sessions: Vec<SessionListEntry>,
    pub placeholder: Option<SessionListEntry>,
    pub selected: Option<SessionId>,
}

impl SessionDirectory {
    pub fn entries(&self) -> impl Iterator<Item = &SessionListEntry> {
        self.placeholder.iter().chain(self.sessions.iter())
    }

    pub fn entry(&self, id: SessionId) -> Option<&SessionListEntry> {
        if self
            .placeholder
            .as_ref()
            .is_some_and(|entry| entry.id == id)
        {
            return self.placeholder.as_ref();
        }

        self.sessions.iter().find(|entry| entry.id == id)
    }

    pub fn active_workspace(&self) -> Option<&str> {
        self.selected
            .and_then(|id| self.entry(id))
            .map(|entry| entry.workspace.as_str())
    }
}
