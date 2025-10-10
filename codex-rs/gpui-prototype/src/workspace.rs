use std::env;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkspaceId(pub usize);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub id: WorkspaceId,
    pub name: String,
    pub path: PathBuf,
}

impl WorkspaceEntry {
    pub fn new(id: WorkspaceId, path: PathBuf) -> Self {
        let name = path
            .file_name()
            .and_then(|segment| segment.to_str())
            .map(|segment| segment.to_string())
            .filter(|segment| !segment.is_empty())
            .unwrap_or_else(|| path.display().to_string());

        Self { id, name, path }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WorkspaceDirectory {
    entries: Vec<WorkspaceEntry>,
    pub selected: Option<WorkspaceId>,
}

impl WorkspaceDirectory {
    pub fn selected_entry(&self) -> Option<&WorkspaceEntry> {
        self.selected.and_then(|id| self.entry(id))
    }

    pub fn entry(&self, id: WorkspaceId) -> Option<&WorkspaceEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn select(&mut self, id: WorkspaceId) {
        self.selected = Some(id);
        if let Some(position) = self.entries.iter().position(|entry| entry.id == id) {
            let entry = self.entries.remove(position);
            self.entries.insert(0, entry);
        }
    }

    pub fn upsert(&mut self, entry: WorkspaceEntry) -> WorkspaceId {
        if let Some(index) = self
            .entries
            .iter()
            .position(|existing| existing.path == entry.path)
        {
            let id = self.entries[index].id;
            self.entries[index] = WorkspaceEntry { id, ..entry };
            id
        } else {
            let id = entry.id;
            self.entries.insert(0, entry);
            id
        }
    }
}

pub fn canonicalize_path(path: &Path) -> PathBuf {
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
