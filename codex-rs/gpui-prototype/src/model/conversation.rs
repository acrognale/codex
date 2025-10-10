use std::collections::HashMap;
use std::time::Duration;

use codex_core::protocol::AgentMessageDeltaEvent;
use codex_core::protocol::AgentMessageEvent;
use codex_core::protocol::ErrorEvent;
use codex_core::protocol::EventMsg;
use codex_core::protocol::ExecCommandBeginEvent;
use codex_core::protocol::ExecCommandEndEvent;
use codex_core::protocol::ExecCommandOutputDeltaEvent;
use codex_core::protocol::ExecOutputStream;
use codex_core::protocol::PatchApplyBeginEvent;
use codex_core::protocol::PatchApplyEndEvent;
use codex_core::protocol::StreamErrorEvent;
use codex_core::protocol::TaskCompleteEvent;
use codex_core::protocol::TaskStartedEvent;
use codex_core::protocol::TokenCountEvent;
use codex_core::protocol::TurnAbortReason;
use codex_core::protocol::TurnAbortedEvent;
use codex_core::protocol::TurnDiffEvent;
use codex_core::protocol::UserMessageEvent;
use codex_protocol::parse_command::ParsedCommand;
use codex_protocol::protocol::FileChange;

use super::session::SessionId;
use super::usage::UsageSummary;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ConversationEntryId(u64);

#[derive(Clone, Debug)]
pub struct ConversationEntry {
    pub id: ConversationEntryId,
    pub role: ConversationRole,
    pub content: ConversationContent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversationRole {
    User,
    Assistant,
    System,
    Info,
    Reasoning,
    Status,
    Command,
    Patch,
}

#[derive(Clone, Debug)]
pub enum ConversationContent {
    Text(String),
    Command(CommandEntry),
    Patch(PatchEntry),
    Reasoning(ReasoningEntry),
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct CommandEntry {
    pub call_id: String,
    pub command_line: String,
    pub working_directory: Option<String>,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
    pub aggregated_output: Option<String>,
    pub formatted_output: Option<String>,
    pub exit_code: Option<i32>,
    pub duration: Option<String>,
    pub parsed_commands: Vec<ParsedCommand>,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PatchEntry {
    pub call_id: String,
    pub auto_approved: bool,
    pub changes: Vec<PatchChange>,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
    pub success: Option<bool>,
    pub diffs: Vec<String>,
}

impl Default for PatchEntry {
    fn default() -> Self {
        Self {
            call_id: String::new(),
            auto_approved: false,
            changes: Vec::new(),
            stdout: None,
            stderr: None,
            success: None,
            diffs: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PatchChange {
    pub kind: PatchChangeKind,
    pub path: String,
    pub move_path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchChangeKind {
    Add,
    Delete,
    Update,
}

#[derive(Clone, Debug, Default)]
pub struct ReasoningEntry {
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TurnActivity {
    #[default]
    None,
    StreamingAssistant,
    StreamingReasoning,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ConversationState {
    pub session_id: SessionId,
    pub entries: Vec<ConversationEntry>,
    pub status: Option<String>,
    pub activity: TurnActivity,
    next_entry_index: u64,
    active_assistant: Option<ConversationEntryId>,
    active_reasoning: Option<ConversationEntryId>,
    command_entries: HashMap<String, ConversationEntryId>,
    patch_entries: HashMap<String, ConversationEntryId>,
    last_patch_entry: Option<ConversationEntryId>,
}

impl ConversationState {
    pub fn new(session_id: SessionId) -> Self {
        Self {
            session_id,
            entries: Vec::new(),
            status: None,
            activity: TurnActivity::None,
            next_entry_index: 0,
            active_assistant: None,
            active_reasoning: None,
            command_entries: HashMap::new(),
            patch_entries: HashMap::new(),
            last_patch_entry: None,
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.status = None;
        self.activity = TurnActivity::None;
        self.next_entry_index = 0;
        self.active_assistant = None;
        self.active_reasoning = None;
        self.command_entries.clear();
        self.patch_entries.clear();
        self.last_patch_entry = None;
    }

    pub fn apply_event(&mut self, event: &EventMsg, from_replay: bool) -> Option<UsageSummary> {
        match event {
            EventMsg::SessionConfigured(configured) => {
                if let Some(initial) = &configured.initial_messages {
                    for msg in initial {
                        let _ = self.apply_event(msg, true);
                    }
                }
                None
            }
            EventMsg::UserMessage(payload) => {
                self.handle_user_message(payload);
                None
            }
            EventMsg::AgentMessageDelta(payload) => {
                self.handle_agent_message_delta(payload);
                None
            }
            EventMsg::AgentMessage(payload) => {
                self.handle_agent_message(payload);
                None
            }
            EventMsg::AgentReasoningDelta(payload) => {
                self.handle_reasoning_delta(payload.delta.as_str());
                if !from_replay {
                    self.activity = TurnActivity::StreamingReasoning;
                }
                None
            }
            EventMsg::AgentReasoning(payload) => {
                self.handle_reasoning_final(payload.text.as_str());
                if !from_replay {
                    self.activity = TurnActivity::None;
                }
                None
            }
            EventMsg::AgentReasoningRawContentDelta(payload) => {
                self.handle_reasoning_delta(payload.delta.as_str());
                if !from_replay {
                    self.activity = TurnActivity::StreamingReasoning;
                }
                None
            }
            EventMsg::AgentReasoningRawContent(payload) => {
                self.handle_reasoning_final(payload.text.as_str());
                if !from_replay {
                    self.activity = TurnActivity::None;
                }
                None
            }
            EventMsg::AgentReasoningSectionBreak(_payload) => {
                if let Some(id) = self.active_reasoning {
                    if let Some(entry) = self.entry_mut(id) {
                        if let ConversationContent::Reasoning(reasoning) = &mut entry.content {
                            reasoning.text.push_str("\n\n");
                        }
                    }
                }
                None
            }
            EventMsg::TaskStarted(payload) => {
                self.handle_task_started(payload, from_replay);
                None
            }
            EventMsg::TaskComplete(payload) => {
                self.handle_task_complete(payload, from_replay);
                None
            }
            EventMsg::Error(payload) => {
                self.handle_error(payload);
                None
            }
            EventMsg::StreamError(payload) => {
                self.handle_stream_error(payload);
                None
            }
            EventMsg::ExecCommandBegin(payload) => {
                self.handle_exec_begin(payload);
                None
            }
            EventMsg::ExecCommandOutputDelta(payload) => {
                self.handle_exec_delta(payload);
                None
            }
            EventMsg::ExecCommandEnd(payload) => {
                self.handle_exec_end(payload);
                None
            }
            EventMsg::PatchApplyBegin(payload) => {
                self.handle_patch_begin(payload);
                None
            }
            EventMsg::PatchApplyEnd(payload) => {
                self.handle_patch_end(payload);
                None
            }
            EventMsg::TurnDiff(payload) => {
                self.handle_turn_diff(payload);
                None
            }
            EventMsg::TurnAborted(payload) => {
                self.handle_turn_aborted(payload, from_replay);
                None
            }
            EventMsg::TokenCount(payload) => self.handle_token_count(payload, from_replay),
            EventMsg::BackgroundEvent(payload) => {
                self.append_banner("Info", &payload.message, ConversationRole::Info);
                None
            }
            EventMsg::PlanUpdate(_update) => {
                self.append_banner(
                    "Plan update",
                    "Codex refreshed its plan for the current turn.",
                    ConversationRole::Info,
                );
                None
            }
            // Events not yet surfaced in the prototype UI.
            _ => None,
        }
    }

    fn handle_user_message(&mut self, payload: &UserMessageEvent) {
        if payload.message.trim().is_empty() {
            return;
        }
        self.active_assistant = None;
        self.activity = TurnActivity::None;
        self.status = None;
        self.append_entry(
            ConversationRole::User,
            ConversationContent::Text(payload.message.trim().to_string()),
        );
    }

    fn handle_agent_message_delta(&mut self, payload: &AgentMessageDeltaEvent) {
        let delta = payload.delta.as_str();
        if delta.is_empty() {
            return;
        }
        let id = self.ensure_assistant_entry();
        if let Some(entry) = self.entry_mut(id) {
            if let ConversationContent::Text(text) = &mut entry.content {
                text.push_str(delta);
            }
        }
        self.activity = TurnActivity::StreamingAssistant;
    }

    fn handle_agent_message(&mut self, payload: &AgentMessageEvent) {
        let message = payload.message.trim();
        if message.is_empty() {
            return;
        }
        let id = self.ensure_assistant_entry();
        if let Some(entry) = self.entry_mut(id) {
            if let ConversationContent::Text(text) = &mut entry.content {
                *text = message.to_string();
            }
        }
        self.active_assistant = None;
        self.activity = TurnActivity::None;
        self.status = None;
    }

    fn handle_reasoning_delta(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let id = self.ensure_reasoning_entry();
        if let Some(entry) = self.entry_mut(id) {
            if let ConversationContent::Reasoning(reasoning) = &mut entry.content {
                reasoning.text.push_str(delta);
            }
        }
    }

    fn handle_reasoning_final(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.active_reasoning = None;
            return;
        }
        let id = self.ensure_reasoning_entry();
        if let Some(entry) = self.entry_mut(id) {
            if let ConversationContent::Reasoning(reasoning) = &mut entry.content {
                reasoning.text = trimmed.to_string();
            }
        }
        self.active_reasoning = None;
    }

    fn handle_task_started(&mut self, _payload: &TaskStartedEvent, from_replay: bool) {
        if from_replay {
            return;
        }
        self.status = Some("Codex started working on your request.".to_string());
        self.activity = TurnActivity::None;
    }

    fn handle_task_complete(&mut self, payload: &TaskCompleteEvent, from_replay: bool) {
        if from_replay {
            return;
        }

        if let Some(last) = payload.last_agent_message.as_ref() {
            if !last.trim().is_empty() {
                self.append_entry(
                    ConversationRole::Assistant,
                    ConversationContent::Text(last.trim().to_string()),
                );
            }
        }

        self.status = Some("Codex finished responding.".to_string());
        self.activity = TurnActivity::None;
    }

    fn handle_error(&mut self, payload: &ErrorEvent) {
        self.append_entry(
            ConversationRole::System,
            ConversationContent::Text(payload.message.clone()),
        );
        self.status = Some(format!("Error: {}", payload.message));
        self.activity = TurnActivity::None;
    }

    fn handle_stream_error(&mut self, payload: &StreamErrorEvent) {
        self.append_entry(
            ConversationRole::System,
            ConversationContent::Text(payload.message.clone()),
        );
        self.status = Some(payload.message.clone());
        self.activity = TurnActivity::None;
    }

    fn handle_exec_begin(&mut self, payload: &ExecCommandBeginEvent) {
        let command_line = format_command(&payload.command);
        let working_directory = if payload.cwd.as_os_str().is_empty() {
            None
        } else {
            Some(payload.cwd.display().to_string())
        };

        let entry = CommandEntry {
            call_id: payload.call_id.clone(),
            command_line,
            working_directory,
            stdout: None,
            stderr: None,
            aggregated_output: None,
            formatted_output: None,
            exit_code: None,
            duration: None,
            parsed_commands: payload.parsed_cmd.clone(),
        };

        let id = self.append_entry(
            ConversationRole::Command,
            ConversationContent::Command(entry),
        );
        self.command_entries.insert(payload.call_id.clone(), id);
        self.activity = TurnActivity::None;
    }

    fn handle_exec_delta(&mut self, payload: &ExecCommandOutputDeltaEvent) {
        let id = match self.command_entries.get(&payload.call_id) {
            Some(id) => *id,
            None => return,
        };

        let delta = decode_chunk(&payload.chunk);
        if delta.is_empty() {
            return;
        }

        if let Some(entry) = self.entry_mut(id) {
            if let ConversationContent::Command(command) = &mut entry.content {
                match payload.stream {
                    ExecOutputStream::Stdout => append_text(&mut command.stdout, &delta),
                    ExecOutputStream::Stderr => append_text(&mut command.stderr, &delta),
                }
            }
        }
    }

    fn handle_exec_end(&mut self, payload: &ExecCommandEndEvent) {
        let id = match self.command_entries.remove(&payload.call_id) {
            Some(id) => id,
            None => return,
        };

        if let Some(entry) = self.entry_mut(id) {
            if let ConversationContent::Command(command) = &mut entry.content {
                if !payload.stdout.trim().is_empty() {
                    append_text(&mut command.stdout, payload.stdout.trim());
                }
                if !payload.stderr.trim().is_empty() {
                    append_text(&mut command.stderr, payload.stderr.trim());
                }
                if !payload.aggregated_output.trim().is_empty() {
                    append_text(
                        &mut command.aggregated_output,
                        payload.aggregated_output.trim(),
                    );
                }
                if !payload.formatted_output.trim().is_empty() {
                    append_text(
                        &mut command.formatted_output,
                        payload.formatted_output.trim(),
                    );
                }
                command.exit_code = Some(payload.exit_code);
                command.duration = Some(format_duration(payload.duration));
            }
        }
    }

    fn handle_patch_begin(&mut self, payload: &PatchApplyBeginEvent) {
        let entry = PatchEntry {
            call_id: payload.call_id.clone(),
            auto_approved: payload.auto_approved,
            changes: payload
                .changes
                .iter()
                .map(|(path, change)| PatchChange {
                    kind: match change {
                        FileChange::Add { .. } => PatchChangeKind::Add,
                        FileChange::Delete { .. } => PatchChangeKind::Delete,
                        FileChange::Update { .. } => PatchChangeKind::Update,
                    },
                    path: path.display().to_string(),
                    move_path: match change {
                        FileChange::Update { move_path, .. } => {
                            move_path.as_ref().map(|p| p.display().to_string())
                        }
                        _ => None,
                    },
                })
                .collect(),
            stdout: None,
            stderr: None,
            success: None,
            diffs: Vec::new(),
        };

        let id = self.append_entry(ConversationRole::Patch, ConversationContent::Patch(entry));
        self.patch_entries.insert(payload.call_id.clone(), id);
        self.last_patch_entry = Some(id);
    }

    fn handle_patch_end(&mut self, payload: &PatchApplyEndEvent) {
        let id = match self.patch_entries.get(&payload.call_id) {
            Some(id) => *id,
            None => {
                self.last_patch_entry = None;
                return;
            }
        };

        if let Some(entry) = self.entry_mut(id) {
            if let ConversationContent::Patch(patch) = &mut entry.content {
                if !payload.stdout.trim().is_empty() {
                    append_text(&mut patch.stdout, payload.stdout.trim());
                }
                if !payload.stderr.trim().is_empty() {
                    append_text(&mut patch.stderr, payload.stderr.trim());
                }
                patch.success = Some(payload.success);
            }
        }
    }

    fn handle_turn_diff(&mut self, payload: &TurnDiffEvent) {
        if let Some(id) = self.last_patch_entry {
            if let Some(entry) = self.entry_mut(id) {
                if let ConversationContent::Patch(patch) = &mut entry.content {
                    let diff = payload.unified_diff.trim();
                    if !diff.is_empty() {
                        patch.diffs.push(diff.to_string());
                    }
                }
            }
        } else {
            self.append_entry(
                ConversationRole::Info,
                ConversationContent::Text(payload.unified_diff.clone()),
            );
        }
    }

    fn handle_turn_aborted(&mut self, payload: &TurnAbortedEvent, from_replay: bool) {
        if from_replay {
            return;
        }
        let message = match payload.reason {
            TurnAbortReason::Interrupted => "Codex cancelled the current turn.",
            TurnAbortReason::Replaced => "Codex replaced the active turn.",
            TurnAbortReason::ReviewEnded => "Exited review mode.",
        };
        self.append_entry(
            ConversationRole::Status,
            ConversationContent::Text(message.to_string()),
        );
        self.activity = TurnActivity::None;
        self.status = Some(message.to_string());
    }

    fn handle_token_count(
        &mut self,
        payload: &TokenCountEvent,
        from_replay: bool,
    ) -> Option<UsageSummary> {
        if from_replay {
            return None;
        }

        let summary = usage_from_token_event(payload)?;
        self.status = None;
        Some(summary)
    }

    fn append_entry(
        &mut self,
        role: ConversationRole,
        content: ConversationContent,
    ) -> ConversationEntryId {
        let id = ConversationEntryId(self.next_entry_index);
        self.next_entry_index += 1;
        self.entries.push(ConversationEntry { id, role, content });
        id
    }

    fn append_banner(&mut self, label: &str, text: &str, role: ConversationRole) {
        if text.trim().is_empty() {
            return;
        }
        let formatted = format!("{label}: {text}");
        self.append_entry(role, ConversationContent::Text(formatted));
    }

    fn ensure_assistant_entry(&mut self) -> ConversationEntryId {
        if let Some(id) = self.active_assistant {
            return id;
        }
        let id = self.append_entry(
            ConversationRole::Assistant,
            ConversationContent::Text(String::new()),
        );
        self.active_assistant = Some(id);
        id
    }

    fn ensure_reasoning_entry(&mut self) -> ConversationEntryId {
        if let Some(id) = self.active_reasoning {
            return id;
        }
        let id = self.append_entry(
            ConversationRole::Reasoning,
            ConversationContent::Reasoning(ReasoningEntry::default()),
        );
        self.active_reasoning = Some(id);
        id
    }

    fn entry_mut(&mut self, id: ConversationEntryId) -> Option<&mut ConversationEntry> {
        self.entries.iter_mut().find(|entry| entry.id == id)
    }
}

fn format_command(command: &[String]) -> String {
    command
        .iter()
        .map(|segment| {
            if segment.contains(char::is_whitespace) {
                format!("\"{segment}\"")
            } else {
                segment.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_chunk(chunk: &[u8]) -> String {
    String::from_utf8_lossy(chunk).to_string()
}

fn append_text(target: &mut Option<String>, delta: &str) {
    if delta.is_empty() {
        return;
    }
    match target {
        Some(existing) => {
            if !existing.is_empty() && !existing.ends_with('\n') && !delta.starts_with('\n') {
                existing.push('\n');
            }
            existing.push_str(delta);
        }
        None => {
            *target = Some(delta.to_string());
        }
    }
}

fn format_duration(duration: Duration) -> String {
    if duration.as_secs() >= 60 {
        format!("{:.1}m", duration.as_secs_f32() / 60.0)
    } else if duration.as_secs() >= 1 {
        format!("{:.1}s", duration.as_secs_f32())
    } else {
        format!("{}ms", duration.as_millis())
    }
}

fn usage_from_token_event(event: &TokenCountEvent) -> Option<UsageSummary> {
    let info = event.info.as_ref()?;
    let total_tokens = info.total_token_usage.total_tokens as u32;
    let last_tokens = info.last_token_usage.total_tokens as u32;

    let context_window = info.model_context_window.unwrap_or_default();
    let usage_percent = if context_window == 0 {
        0.0
    } else {
        ((info.total_token_usage.total_tokens as f32 / context_window as f32) * 100.0)
            .clamp(0.0, 100.0)
    };
    let remaining_percent = if context_window == 0 {
        100.0
    } else {
        (1.0 - (info.total_token_usage.total_tokens as f32 / context_window as f32)).clamp(0.0, 1.0)
            * 100.0
    };

    Some(
        UsageSummary::default()
            .with_last_turn_tokens(last_tokens)
            .with_session_total_tokens(total_tokens)
            .with_usage_percent(usage_percent)
            .with_context_remaining_percent(remaining_percent),
    )
}
