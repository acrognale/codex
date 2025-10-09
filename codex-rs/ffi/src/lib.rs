use codex_common::approval_presets::builtin_approval_presets;
use codex_common::model_presets::builtin_model_presets;
use codex_core::AuthManager;
use codex_core::CodexConversation;
use codex_core::ConversationItem;
use codex_core::ConversationManager;
use codex_core::ConversationsPage;
use codex_core::Cursor;
use codex_core::RolloutRecorder;
use codex_core::content_items_to_text;
use codex_core::config::Config;
use codex_core::config::ConfigOverrides;
use codex_core::config::ConfigToml;
use codex_core::config::find_codex_home;
use codex_core::config::load_config_as_toml;
use codex_core::terminal;
use codex_core::ModelClient;
use codex_core::Prompt;
use codex_core::ResponseEvent;
use codex_otel::otel_event_manager::OtelEventManager;
use codex_core::protocol::AskForApproval;
use codex_core::protocol::Event;
use codex_core::protocol::EventMsg;
use codex_core::protocol::Op;
use codex_core::protocol::SandboxPolicy;
use codex_core::protocol::SessionConfiguredEvent;
use codex_login::AuthMode;
use codex_login::CLIENT_ID;
use codex_login::LoginServer;
use codex_login::ServerOptions;
use codex_login::run_login_server;
use codex_protocol::ConversationId;
use codex_protocol::config_types::ReasoningEffort;
use codex_protocol::config_types::SandboxMode;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ReasoningItemReasoningSummary;
use codex_protocol::models::ResponseItem;
use codex_protocol::protocol::InputMessageKind;
use codex_protocol::protocol::SessionMetaLine;
use codex_protocol::protocol::SessionSource;
use codex_protocol::protocol::USER_MESSAGE_BEGIN;
use tokio_stream::StreamExt;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use std::cell::RefCell;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsString;
use std::ffi::c_void;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use tokio::runtime::Builder;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::timeout;

thread_local! {
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

struct RuntimeState {
    runtime: Runtime,
    auth_manager: Arc<AuthManager>,
    conversation_manager: Arc<ConversationManager>,
    codex_home: PathBuf,
}

struct EventStreamState {
    runtime: Arc<RuntimeState>,
    receiver: Mutex<UnboundedReceiver<Event>>,
}

struct ConversationState {
    runtime: Arc<RuntimeState>,
    conversation: Arc<CodexConversation>,
    event_tx: UnboundedSender<Event>,
    event_stream: Arc<EventStreamState>,
}

struct LoginSessionState {
    runtime: Arc<RuntimeState>,
    server: Mutex<Option<LoginServer>>,
    auth_url: CString,
}

#[derive(Serialize)]
struct SessionSummary {
    path: String,
    preview: Option<String>,
    timestamp: Option<String>,
    session_id: Option<String>,
    workspace_path: Option<String>,
}

#[derive(Serialize)]
struct SessionListPage {
    sessions: Vec<SessionSummary>,
    next_cursor: Option<String>,
    num_scanned_files: usize,
    reached_scan_cap: bool,
}

#[derive(Serialize)]
struct CompletionResponse {
    text: String,
    reasoning: Option<String>,
}

#[repr(C)]
pub struct CodexRuntimeHandle {
    state: *const c_void,
}

#[repr(C)]
pub struct CodexConversationHandle {
    state: *const c_void,
}

#[repr(C)]
pub struct CodexEventStreamHandle {
    state: *const c_void,
}

#[repr(C)]
pub struct CodexLoginSessionHandle {
    state: *const c_void,
}

#[repr(C)]
pub enum CodexAuthMode {
    Unknown = 0,
    ApiKey = 1,
    ChatGpt = 2,
}

#[repr(C)]
pub struct CodexAuthStatus {
    pub is_authenticated: bool,
    pub mode: CodexAuthMode,
}

#[repr(C)]
pub struct CodexRuntimeOverrides {
    pub cwd: *const c_char,
    pub approval: CodexApprovalPolicy,
    pub sandbox: CodexSandboxMode,
}

impl CodexRuntimeHandle {
    fn new(codex_home_override: Option<PathBuf>) -> Result<Self, String> {
        let codex_home = match codex_home_override {
            Some(path) => path,
            None => {
                find_codex_home().map_err(|err| format!("failed to resolve codex home: {err}"))?
            }
        };

        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|err| format!("failed to construct tokio runtime: {err}"))?;

        let auth_manager = AuthManager::shared(codex_home.clone(), false);
        let conversation_manager = Arc::new(ConversationManager::new(
            auth_manager.clone(),
            SessionSource::Cli,
        ));

        let state = Arc::new(RuntimeState {
            runtime,
            auth_manager,
            conversation_manager,
            codex_home,
        });

        Ok(Self {
            state: Arc::into_raw(state) as *const c_void,
        })
    }
}

impl Drop for CodexRuntimeHandle {
    fn drop(&mut self) {
        if self.state.is_null() {
            return;
        }

        unsafe {
            drop(Arc::from_raw(self.state as *const RuntimeState));
        }

        self.state = ptr::null();
    }
}

impl Drop for CodexConversationHandle {
    fn drop(&mut self) {
        if self.state.is_null() {
            return;
        }

        unsafe {
            drop(Arc::from_raw(self.state as *const ConversationState));
        }

        self.state = ptr::null();
    }
}

impl Drop for CodexEventStreamHandle {
    fn drop(&mut self) {
        if self.state.is_null() {
            return;
        }

        unsafe {
            drop(Arc::from_raw(self.state as *const EventStreamState));
        }

        self.state = ptr::null();
    }
}

impl Drop for CodexLoginSessionHandle {
    fn drop(&mut self) {
        if self.state.is_null() {
            return;
        }

        unsafe {
            drop(Arc::from_raw(self.state as *const LoginSessionState));
        }

        self.state = ptr::null();
    }
}

fn set_last_error(msg: String) {
    LAST_ERROR.with(|slot| {
        let cstring = CString::new(msg).unwrap_or_else(|_| {
            CString::new("error message contained NUL byte").expect("static string is valid")
        });
        *slot.borrow_mut() = Some(cstring);
    });
}

fn clear_last_error() {
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

fn optional_path(ptr: *const c_char) -> Result<Option<PathBuf>, String> {
    if ptr.is_null() {
        return Ok(None);
    }

    let c_str = unsafe { CStr::from_ptr(ptr) };
    let raw = c_str
        .to_str()
        .map_err(|err| format!("string argument was not valid UTF-8: {err}"))?;

    if raw.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(raw)))
    }
}

fn runtime_state_from_handle(handle: *mut CodexRuntimeHandle) -> Result<Arc<RuntimeState>, String> {
    if handle.is_null() {
        return Err("runtime handle was null".to_string());
    }

    let runtime_handle = unsafe { &*handle };
    if runtime_handle.state.is_null() {
        return Err("runtime state was null".to_string());
    }

    unsafe {
        let state_ptr = runtime_handle.state as *const RuntimeState;
        Arc::increment_strong_count(state_ptr);
        Ok(Arc::from_raw(state_ptr))
    }
}

fn conversation_state_from_handle(
    handle: *mut CodexConversationHandle,
) -> Result<Arc<ConversationState>, String> {
    if handle.is_null() {
        return Err("conversation handle was null".to_string());
    }

    let conversation_handle = unsafe { &*handle };
    if conversation_handle.state.is_null() {
        return Err("conversation state was null".to_string());
    }

    unsafe {
        let state_ptr = conversation_handle.state as *const ConversationState;
        Arc::increment_strong_count(state_ptr);
        Ok(Arc::from_raw(state_ptr))
    }
}

fn event_stream_state_from_handle(
    handle: *mut CodexEventStreamHandle,
) -> Result<Arc<EventStreamState>, String> {
    if handle.is_null() {
        return Err("event stream handle was null".to_string());
    }

    let stream_handle = unsafe { &*handle };
    if stream_handle.state.is_null() {
        return Err("event stream state was null".to_string());
    }

    unsafe {
        let state_ptr = stream_handle.state as *const EventStreamState;
        Arc::increment_strong_count(state_ptr);
        Ok(Arc::from_raw(state_ptr))
    }
}

fn login_session_state_from_handle(
    handle: *mut CodexLoginSessionHandle,
) -> Result<Arc<LoginSessionState>, String> {
    if handle.is_null() {
        return Err("login session handle was null".to_string());
    }

    let session_handle = unsafe { &*handle };
    if session_handle.state.is_null() {
        return Err("login session state was null".to_string());
    }

    unsafe {
        let state_ptr = session_handle.state as *const LoginSessionState;
        Arc::increment_strong_count(state_ptr);
        Ok(Arc::from_raw(state_ptr))
    }
}

fn load_config(runtime_state: &RuntimeState) -> Result<Config, String> {
    load_config_with_overrides(runtime_state, ConfigOverrides::default())
}

fn load_config_with_overrides(
    runtime_state: &RuntimeState,
    overrides: ConfigOverrides,
) -> Result<Config, String> {
    let raw = runtime_state
        .runtime
        .block_on(load_config_as_toml(&runtime_state.codex_home))
        .map_err(|err| format!("failed to read config: {err}"))?;
    let config_toml: ConfigToml = raw
        .try_into()
        .map_err(|err| format!("failed to parse config: {err}"))?;

    Config::load_from_base_config_with_overrides(
        config_toml,
        overrides,
        runtime_state.codex_home.clone(),
    )
    .map_err(|err| format!("failed to materialize config: {err}"))
}

fn overrides_from_ptr(ptr: *const CodexRuntimeOverrides) -> ConfigOverrides {
    if ptr.is_null() {
        return ConfigOverrides::default();
    }

    let runtime_overrides = unsafe { &*ptr };

    let mut overrides = ConfigOverrides::default();

    if !runtime_overrides.cwd.is_null() {
        if let Ok(cwd_str) = string_from_ptr(runtime_overrides.cwd) {
            overrides.cwd = Some(PathBuf::from(cwd_str));
        }
    }

    overrides.approval_policy = runtime_overrides.approval.to_core();
    overrides.sandbox_mode = runtime_overrides.sandbox.to_core();

    overrides
}

fn encode_event(event: &Event) -> Result<*mut c_char, String> {
    let json = serde_json::to_string(event)
        .unwrap_or_else(|_| json!({ "error": "failed to serialize event" }).to_string());

    CString::new(json)
        .map_err(|_| "event JSON contained NUL byte".to_string())
        .map(|cstr| cstr.into_raw())
}

fn string_from_ptr(ptr: *const c_char) -> Result<&'static str, String> {
    if ptr.is_null() {
        return Err("string pointer was null".to_string());
    }

    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|err| format!("string argument was not valid UTF-8: {err}"))
}

fn cursor_from_token(token: &str) -> Result<Cursor, String> {
    let value = Value::String(token.to_string());
    serde_json::from_value::<Cursor>(value).map_err(|err| format!("invalid cursor token: {err}"))
}

fn conversations_page_to_list_page(page: ConversationsPage) -> SessionListPage {
    let sessions = page.items.iter().map(summary_from_item).collect();

    let next_cursor = page.next_cursor.as_ref().and_then(cursor_to_string);

    SessionListPage {
        sessions,
        next_cursor,
        num_scanned_files: page.num_scanned_files,
        reached_scan_cap: page.reached_scan_cap,
    }
}

fn summary_from_item(item: &ConversationItem) -> SessionSummary {
    SessionSummary {
        path: item.path.to_string_lossy().to_string(),
        preview: preview_from_head(&item.head),
        timestamp: timestamp_from_head(&item.head),
        session_id: session_id_from_head(&item.head),
        workspace_path: workspace_path_from_head(&item.head),
    }
}

fn workspace_path_from_head(head: &[Value]) -> Option<String> {
    head.iter().find_map(|value| {
        let meta: SessionMetaLine = serde_json::from_value(value.clone()).ok()?;
        Some(meta.meta.cwd.to_string_lossy().to_string())
    })
}

fn cursor_to_string(cursor: &Cursor) -> Option<String> {
    match serde_json::to_value(cursor).ok()? {
        Value::String(token) => Some(token),
        _ => None,
    }
}

async fn archive_session_file(
    conversation_manager: Arc<ConversationManager>,
    codex_home: PathBuf,
    conversation_id: ConversationId,
    rollout_path: PathBuf,
) -> Result<(), String> {
    let rollout_folder = codex_home.join(codex_core::SESSIONS_SUBDIR);

    let canonical_rollout_path = tokio::fs::canonicalize(&rollout_path)
        .await
        .map_err(|err| {
            format!(
                "failed to canonicalize rollout path `{}`: {err}",
                rollout_path.display()
            )
        })?;

    if !canonical_rollout_path.starts_with(&rollout_folder) {
        return Err(format!(
            "rollout path `{}` must be in sessions directory",
            rollout_path.display()
        ));
    }

    let file_name = canonical_rollout_path.file_name().map(OsString::from).ok_or_else(|| {
        format!(
            "rollout path `{}` missing file name",
            rollout_path.display()
        )
    })?;

    let required_suffix = format!("{conversation_id}.jsonl");
    if !file_name.to_string_lossy().ends_with(&required_suffix) {
        return Err(format!(
            "rollout path `{}` does not match conversation id {conversation_id}",
            rollout_path.display()
        ));
    }

    if let Some(conversation) = conversation_manager
        .remove_conversation(&conversation_id)
        .await
    {
        let _ = conversation.submit(Op::Shutdown).await;
    }

    let archive_folder = codex_home.join(codex_core::ARCHIVED_SESSIONS_SUBDIR);
    tokio::fs::create_dir_all(&archive_folder)
        .await
        .map_err(|err| {
            format!(
                "failed to ensure archive directory `{}`: {err}",
                archive_folder.display()
            )
        })?;

    let destination = archive_folder.join(&file_name);
    tokio::fs::rename(&canonical_rollout_path, &destination)
        .await
        .map_err(|err| format!("failed to archive conversation: {err}"))?;
    Ok(())
}

#[derive(Serialize)]
struct ApprovalPresetExport {
    id: &'static str,
    label: &'static str,
    description: &'static str,
    approval: AskForApproval,
    sandbox_mode: SandboxMode,
}

#[derive(Serialize)]
struct ModelPresetExport {
    id: &'static str,
    label: &'static str,
    description: &'static str,
    model: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    effort: Option<ReasoningEffort>,
}

fn sandbox_mode_from_policy(policy: &SandboxPolicy) -> SandboxMode {
    match policy {
        SandboxPolicy::DangerFullAccess => SandboxMode::DangerFullAccess,
        SandboxPolicy::ReadOnly => SandboxMode::ReadOnly,
        SandboxPolicy::WorkspaceWrite { .. } => SandboxMode::WorkspaceWrite,
    }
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

fn create_conversation_handle(
    runtime_state: Arc<RuntimeState>,
    conversation: Arc<CodexConversation>,
    session_configured: SessionConfiguredEvent,
) -> *mut CodexConversationHandle {
    let initial_event = Event {
        id: "session-configured".to_string(),
        msg: EventMsg::SessionConfigured(session_configured),
    };

    let (event_tx, event_rx) = unbounded_channel();
    let _ = event_tx.send(initial_event);

    let event_stream_state = Arc::new(EventStreamState {
        runtime: Arc::clone(&runtime_state),
        receiver: Mutex::new(event_rx),
    });

    let conversation_state = Arc::new(ConversationState {
        runtime: runtime_state,
        conversation,
        event_tx: event_tx.clone(),
        event_stream: Arc::clone(&event_stream_state),
    });

    spawn_event_forwarder(&conversation_state);

    let handle = CodexConversationHandle {
        state: Arc::into_raw(conversation_state) as *const c_void,
    };

    Box::into_raw(Box::new(handle))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_new(
    codex_home_override: *const c_char,
) -> *mut CodexRuntimeHandle {
    clear_last_error();

    let codex_home_override = match optional_path(codex_home_override) {
        Ok(path) => path,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    match CodexRuntimeHandle::new(codex_home_override) {
        Ok(handle) => Box::into_raw(Box::new(handle)),
        Err(err) => {
            set_last_error(err);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_free(handle: *mut CodexRuntimeHandle) {
    if handle.is_null() {
        return;
    }

    unsafe {
        drop(Box::from_raw(handle));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn codex_last_error_message() -> *const c_char {
    LAST_ERROR.with(|slot| match &*slot.borrow() {
        Some(err) => err.as_ptr(),
        None => ptr::null(),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_reload_auth(handle: *mut CodexRuntimeHandle) -> bool {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    runtime_state.auth_manager.reload()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_auth_status(
    handle: *mut CodexRuntimeHandle,
    out_status: *mut CodexAuthStatus,
) -> bool {
    clear_last_error();

    if out_status.is_null() {
        set_last_error("status pointer was null".to_string());
        return false;
    }

    let runtime_state = match runtime_state_from_handle(handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    let status = if let Some(auth) = runtime_state.auth_manager.auth() {
        CodexAuthStatus {
            is_authenticated: true,
            mode: match auth.mode {
                AuthMode::ApiKey => CodexAuthMode::ApiKey,
                AuthMode::ChatGPT => CodexAuthMode::ChatGpt,
            },
        }
    } else {
        CodexAuthStatus {
            is_authenticated: false,
            mode: CodexAuthMode::Unknown,
        }
    };

    unsafe {
        out_status.write(status);
    }

    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_list_sessions(
    runtime_handle: *mut CodexRuntimeHandle,
    page_size: usize,
    cursor_token: *const c_char,
) -> *mut c_char {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let cursor = if cursor_token.is_null() {
        None
    } else {
        match string_from_ptr(cursor_token) {
            Ok(token) if token.is_empty() => None,
            Ok(token) => match cursor_from_token(token) {
                Ok(cursor) => Some(cursor),
                Err(err) => {
                    set_last_error(err);
                    return ptr::null_mut();
                }
            },
            Err(err) => {
                set_last_error(err);
                return ptr::null_mut();
            }
        }
    };

    let page = match runtime_state.runtime.block_on(async {
        RolloutRecorder::list_conversations(
            &runtime_state.codex_home,
            page_size,
            cursor.as_ref(),
            &[],
        )
        .await
    }) {
        Ok(page) => page,
        Err(err) => {
            set_last_error(format!("failed to list sessions: {err}"));
            return ptr::null_mut();
        }
    };

    let list_page = conversations_page_to_list_page(page);
    let json = match serde_json::to_string(&list_page) {
        Ok(json) => json,
        Err(err) => {
            set_last_error(format!("failed to serialize session list: {err}"));
            return ptr::null_mut();
        }
    };

    match CString::new(json) {
        Ok(cstr) => cstr.into_raw(),
        Err(_) => {
            set_last_error("session list contained embedded NUL byte".to_string());
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_start_conversation(
    runtime_handle: *mut CodexRuntimeHandle,
    _config_path_override: *const c_char,
) -> *mut CodexConversationHandle {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let config = match load_config(&runtime_state) {
        Ok(cfg) => cfg,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let manager = Arc::clone(&runtime_state.conversation_manager);
    let new_conversation = match runtime_state
        .runtime
        .block_on(manager.new_conversation(config))
    {
        Ok(conversation) => conversation,
        Err(err) => {
            set_last_error(format!("failed to start conversation: {err}"));
            return ptr::null_mut();
        }
    };

    let conversation = new_conversation.conversation;
    let session_configured = new_conversation.session_configured;

    create_conversation_handle(runtime_state, conversation, session_configured)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_resume_conversation(
    runtime_handle: *mut CodexRuntimeHandle,
    rollout_path: *const c_char,
) -> *mut CodexConversationHandle {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let rollout_str = match string_from_ptr(rollout_path) {
        Ok(path) => path,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    if rollout_str.is_empty() {
        set_last_error("rollout path was empty".to_string());
        return ptr::null_mut();
    }

    let config = match load_config(&runtime_state) {
        Ok(cfg) => cfg,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let manager = Arc::clone(&runtime_state.conversation_manager);
    let auth_manager = Arc::clone(&runtime_state.auth_manager);
    let rollout_path = PathBuf::from(rollout_str);

    let resumed = match runtime_state
        .runtime
        .block_on(manager.resume_conversation_from_rollout(config, rollout_path, auth_manager))
    {
        Ok(conversation) => conversation,
        Err(err) => {
            set_last_error(format!("failed to resume conversation: {err}"));
            return ptr::null_mut();
        }
    };

    let conversation = resumed.conversation;
    let session_configured = resumed.session_configured;

    create_conversation_handle(runtime_state, conversation, session_configured)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_archive_session(
    runtime_handle: *mut CodexRuntimeHandle,
    conversation_id: *const c_char,
    rollout_path: *const c_char,
) -> bool {
    unsafe {
        codex_runtime_archive_session_with(
            runtime_handle,
            conversation_id,
            rollout_path,
            ptr::null(),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_archive_session_with(
    runtime_handle: *mut CodexRuntimeHandle,
    conversation_id: *const c_char,
    rollout_path: *const c_char,
    overrides: *const CodexRuntimeOverrides,
) -> bool {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    let conversation_id_raw = match string_from_ptr(conversation_id) {
        Ok(value) => value,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    if conversation_id_raw.is_empty() {
        set_last_error("conversation id was empty".to_string());
        return false;
    }

    let conversation_id = match ConversationId::from_string(conversation_id_raw) {
        Ok(id) => id,
        Err(err) => {
            set_last_error(format!(
                "conversation id `{conversation_id_raw}` was invalid: {err}"
            ));
            return false;
        }
    };

    let rollout_raw = match string_from_ptr(rollout_path) {
        Ok(value) => value,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    if rollout_raw.is_empty() {
        set_last_error("rollout path was empty".to_string());
        return false;
    }

    let config_overrides = overrides_from_ptr(overrides);
    let config = match load_config_with_overrides(&runtime_state, config_overrides) {
        Ok(cfg) => cfg,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    let conversation_manager = Arc::clone(&runtime_state.conversation_manager);
    let codex_home = config.codex_home.clone();
    let rollout_path = PathBuf::from(rollout_raw);

    match runtime_state.runtime.block_on(archive_session_file(
        conversation_manager,
        codex_home,
        conversation_id,
        rollout_path,
    )) {
        Ok(()) => true,
        Err(err) => {
            set_last_error(err);
            false
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_start_conversation_with(
    runtime_handle: *mut CodexRuntimeHandle,
    overrides: *const CodexRuntimeOverrides,
) -> *mut CodexConversationHandle {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let config_overrides = overrides_from_ptr(overrides);
    let config = match load_config_with_overrides(&runtime_state, config_overrides) {
        Ok(cfg) => cfg,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let manager = Arc::clone(&runtime_state.conversation_manager);
    let new_conversation = match runtime_state
        .runtime
        .block_on(manager.new_conversation(config))
    {
        Ok(conversation) => conversation,
        Err(err) => {
            set_last_error(format!("failed to start conversation: {err}"));
            return ptr::null_mut();
        }
    };

    let conversation = new_conversation.conversation;
    let session_configured = new_conversation.session_configured;

    create_conversation_handle(runtime_state, conversation, session_configured)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_resume_conversation_with(
    runtime_handle: *mut CodexRuntimeHandle,
    rollout_path: *const c_char,
    overrides: *const CodexRuntimeOverrides,
) -> *mut CodexConversationHandle {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let rollout_str = match string_from_ptr(rollout_path) {
        Ok(path) => path,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    if rollout_str.is_empty() {
        set_last_error("rollout path was empty".to_string());
        return ptr::null_mut();
    }

    let config_overrides = overrides_from_ptr(overrides);
    let config = match load_config_with_overrides(&runtime_state, config_overrides) {
        Ok(cfg) => cfg,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let manager = Arc::clone(&runtime_state.conversation_manager);
    let auth_manager = Arc::clone(&runtime_state.auth_manager);
    let rollout_path = PathBuf::from(rollout_str);

    let resumed = match runtime_state
        .runtime
        .block_on(manager.resume_conversation_from_rollout(config, rollout_path, auth_manager))
    {
        Ok(conversation) => conversation,
        Err(err) => {
            set_last_error(format!("failed to resume conversation: {err}"));
            return ptr::null_mut();
        }
    };

    let conversation = resumed.conversation;
    let session_configured = resumed.session_configured;

    create_conversation_handle(runtime_state, conversation, session_configured)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_list_sessions_with(
    runtime_handle: *mut CodexRuntimeHandle,
    cursor_token: *const c_char,
    page_size: i32,
    overrides: *const CodexRuntimeOverrides,
) -> *mut c_char {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let cursor = if cursor_token.is_null() {
        None
    } else {
        match string_from_ptr(cursor_token) {
            Ok(token) if token.is_empty() => None,
            Ok(token) => match cursor_from_token(token) {
                Ok(cursor) => Some(cursor),
                Err(err) => {
                    set_last_error(err);
                    return ptr::null_mut();
                }
            },
            Err(err) => {
                set_last_error(err);
                return ptr::null_mut();
            }
        }
    };

    let _config_overrides = overrides_from_ptr(overrides);

    let page = match runtime_state.runtime.block_on(async {
        RolloutRecorder::list_conversations(
            &runtime_state.codex_home,
            page_size as usize,
            cursor.as_ref(),
            &[],
        )
        .await
    }) {
        Ok(page) => page,
        Err(err) => {
            set_last_error(format!("failed to list sessions: {err}"));
            return ptr::null_mut();
        }
    };

    let list_page = conversations_page_to_list_page(page);
    match serde_json::to_string(&list_page) {
        Ok(json) => match CString::new(json) {
            Ok(cstring) => cstring.into_raw(),
            Err(_) => {
                set_last_error("result JSON contained NUL byte".to_string());
                ptr::null_mut()
            }
        },
        Err(err) => {
            set_last_error(format!("failed to serialize result: {err}"));
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_generate_completion(
    runtime_handle: *mut CodexRuntimeHandle,
    prompt_text: *const c_char,
    overrides: *const CodexRuntimeOverrides,
) -> *mut c_char {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let prompt = match string_from_ptr(prompt_text) {
        Ok(value) => value.to_owned(),
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    if prompt.trim().is_empty() {
        set_last_error("prompt was empty".to_string());
        return ptr::null_mut();
    }

    let config_overrides = overrides_from_ptr(overrides);
    let config = match load_config_with_overrides(&runtime_state, config_overrides) {
        Ok(cfg) => cfg,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let auth_manager = Arc::clone(&runtime_state.auth_manager);
    let completion = match runtime_state.runtime.block_on(async move {
        let config = Arc::new(config);
        let conversation_id = ConversationId::new();
        let prompt_text = prompt;

        let auth_snapshot = auth_manager.auth();
        let account_id = auth_snapshot
            .as_ref()
            .and_then(|auth| auth.get_account_id());
        let auth_mode = auth_snapshot.as_ref().map(|auth| auth.mode);

        let otel_event_manager = OtelEventManager::new(
            conversation_id,
            config.model.as_str(),
            config.model_family.slug.as_str(),
            account_id,
            auth_mode,
            config.otel.log_user_prompt,
            terminal::user_agent(),
        );

        let client = ModelClient::new(
            config.clone(),
            Some(auth_manager.clone()),
            otel_event_manager,
            config.model_provider.clone(),
            config.model_reasoning_effort,
            config.model_reasoning_summary,
            conversation_id,
        );

        let mut prompt_payload = Prompt::default();
        prompt_payload.base_instructions_override = config.base_instructions.clone();
        prompt_payload.input.push(ResponseItem::Message {
            id: None,
            role: "user".to_string(),
            content: vec![ContentItem::InputText { text: prompt_text }],
        });

        let mut stream = client
            .stream(&prompt_payload)
            .await
            .map_err(|err| format!("failed to stream completion: {err}"))?;

        let mut assistant_responses: Vec<String> = Vec::new();
        let mut reasoning_parts: Vec<String> = Vec::new();
        let mut reasoning_delta_buffer = String::new();
        let mut delta_fallback = String::new();

        while let Some(event) = stream.next().await {
            let event = event.map_err(|err| format!("stream error: {err}"))?;
            match event {
                ResponseEvent::OutputItemDone(item) => match item {
                    ResponseItem::Message { role, content, .. } if role == "assistant" => {
                        if let Some(text) = content_items_to_text(&content) {
                            if !text.is_empty() {
                                assistant_responses.push(text);
                            }
                        }
                    }
                    ResponseItem::Reasoning { summary, .. } => {
                        let mut texts = Vec::new();
                        for ReasoningItemReasoningSummary::SummaryText { text } in summary {
                            if !text.is_empty() {
                                texts.push(text);
                            }
                        }
                        if !texts.is_empty() {
                            reasoning_parts.push(texts.join("\n"));
                        }
                    }
                    _ => {}
                },
                ResponseEvent::OutputTextDelta(delta) => {
                    if !delta.is_empty() {
                        delta_fallback.push_str(&delta);
                    }
                }
                ResponseEvent::ReasoningSummaryDelta(delta)
                | ResponseEvent::ReasoningContentDelta(delta) => {
                    if !delta.is_empty() {
                        reasoning_delta_buffer.push_str(&delta);
                    }
                }
                ResponseEvent::ReasoningSummaryPartAdded => {
                    reasoning_delta_buffer.push('\n');
                }
                ResponseEvent::Completed { .. } => break,
                _ => {}
            }
        }

        if !reasoning_delta_buffer.trim().is_empty() {
            reasoning_parts.push(reasoning_delta_buffer);
        }

        let text = if assistant_responses.is_empty() {
            if delta_fallback.is_empty() {
                return Err("model returned no assistant message".to_string());
            }
            delta_fallback
        } else {
            assistant_responses.join("\n")
        };

        let reasoning = if reasoning_parts.is_empty() {
            None
        } else {
            Some(reasoning_parts.join("\n"))
        };

        Ok::<CompletionResponse, String>(CompletionResponse { text, reasoning })
    }) {
        Ok(payload) => payload,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    match serde_json::to_string(&completion) {
        Ok(json) => match CString::new(json) {
            Ok(cstring) => cstring.into_raw(),
            Err(_) => {
                set_last_error("completion JSON contained NUL byte".to_string());
                ptr::null_mut()
            }
        },
        Err(err) => {
            set_last_error(format!("failed to serialize completion: {err}"));
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_builtin_approval_presets_json() -> *mut c_char {
    clear_last_error();

    let presets: Vec<ApprovalPresetExport> = builtin_approval_presets()
        .into_iter()
        .map(|preset| ApprovalPresetExport {
            id: preset.id,
            label: preset.label,
            description: preset.description,
            approval: preset.approval,
            sandbox_mode: sandbox_mode_from_policy(&preset.sandbox),
        })
        .collect();

    let json = match serde_json::to_string(&presets) {
        Ok(json) => json,
        Err(err) => {
            set_last_error(format!("failed to encode presets: {err}"));
            return ptr::null_mut();
        }
    };

    match CString::new(json) {
        Ok(cstring) => cstring.into_raw(),
        Err(_) => {
            set_last_error("preset JSON contained NUL byte".to_string());
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_builtin_model_presets_json() -> *mut c_char {
    clear_last_error();

    let presets: Vec<ModelPresetExport> = builtin_model_presets(None)
        .into_iter()
        .map(|preset| ModelPresetExport {
            id: preset.id,
            label: preset.label,
            description: preset.description,
            model: preset.model,
            effort: preset.effort,
        })
        .collect();

    let json = match serde_json::to_string(&presets) {
        Ok(json) => json,
        Err(err) => {
            set_last_error(format!("failed to encode model presets: {err}"));
            return ptr::null_mut();
        }
    };

    match CString::new(json) {
        Ok(cstring) => cstring.into_raw(),
        Err(_) => {
            set_last_error("model preset JSON contained NUL byte".to_string());
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_conversation_free(handle: *mut CodexConversationHandle) {
    if handle.is_null() {
        return;
    }

    unsafe {
        drop(Box::from_raw(handle));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_conversation_submit(
    conversation_handle: *mut CodexConversationHandle,
    submission_json: *const c_char,
) -> bool {
    clear_last_error();

    let conversation_state = match conversation_state_from_handle(conversation_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    let payload = match string_from_ptr(submission_json) {
        Ok(json) => json,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    let op: Op = match serde_json::from_str(payload) {
        Ok(op) => op,
        Err(err) => {
            set_last_error(format!("failed to parse submission: {err}"));
            return false;
        }
    };

    let conversation = Arc::clone(&conversation_state.conversation);
    let runtime = Arc::clone(&conversation_state.runtime);

    match runtime.runtime.block_on(conversation.submit(op)) {
        Ok(_) => true,
        Err(err) => {
            set_last_error(format!("failed to submit operation: {err}"));
            false
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_conversation_event_stream_new(
    conversation_handle: *mut CodexConversationHandle,
) -> *mut CodexEventStreamHandle {
    clear_last_error();

    let conversation_state = match conversation_state_from_handle(conversation_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let event_stream = Arc::clone(&conversation_state.event_stream);

    let handle = CodexEventStreamHandle {
        state: Arc::into_raw(event_stream) as *const c_void,
    };

    Box::into_raw(Box::new(handle))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_event_stream_free(handle: *mut CodexEventStreamHandle) {
    if handle.is_null() {
        return;
    }

    unsafe {
        drop(Box::from_raw(handle));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_event_stream_poll(
    stream_handle: *mut CodexEventStreamHandle,
    timeout_ms: u64,
) -> *mut c_char {
    clear_last_error();

    let stream_state = match event_stream_state_from_handle(stream_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let mut receiver = stream_state
        .receiver
        .lock()
        .expect("event receiver mutex poisoned");

    let runtime = Arc::clone(&stream_state.runtime);

    let recv_future = receiver.recv();

    let event_opt = if timeout_ms == 0 {
        runtime.runtime.block_on(recv_future)
    } else {
        let duration = Duration::from_millis(timeout_ms);
        match runtime
            .runtime
            .block_on(async { timeout(duration, recv_future).await })
        {
            Ok(event) => event,
            Err(_) => {
                set_last_error("timed out while waiting for event".to_string());
                return ptr::null_mut();
            }
        }
    };

    let Some(event) = event_opt else {
        set_last_error("event stream closed".to_string());
        return ptr::null_mut();
    };

    match encode_event(&event) {
        Ok(ptr) => ptr,
        Err(err) => {
            set_last_error(err);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_runtime_start_login_server(
    runtime_handle: *mut CodexRuntimeHandle,
    open_browser: bool,
) -> *mut CodexLoginSessionHandle {
    clear_last_error();

    let runtime_state = match runtime_state_from_handle(runtime_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null_mut();
        }
    };

    let mut options = ServerOptions::new(runtime_state.codex_home.clone(), CLIENT_ID.to_string());
    options.open_browser = open_browser;
    options.port = 0;

    let login_server = match runtime_state
        .runtime
        .block_on(async { run_login_server(options) })
    {
        Ok(server) => server,
        Err(err) => {
            set_last_error(format!("failed to start login server: {err}"));
            return ptr::null_mut();
        }
    };

    let auth_url = match CString::new(login_server.auth_url.clone()) {
        Ok(url) => url,
        Err(_) => {
            set_last_error("login auth URL contained NUL byte".to_string());
            return ptr::null_mut();
        }
    };

    let session_state = Arc::new(LoginSessionState {
        runtime: runtime_state,
        server: Mutex::new(Some(login_server)),
        auth_url,
    });

    let handle = CodexLoginSessionHandle {
        state: Arc::into_raw(session_state) as *const c_void,
    };

    Box::into_raw(Box::new(handle))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_login_session_auth_url(
    session_handle: *mut CodexLoginSessionHandle,
) -> *const c_char {
    clear_last_error();

    let session_state = match login_session_state_from_handle(session_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return ptr::null();
        }
    };

    session_state.auth_url.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_login_session_cancel(session_handle: *mut CodexLoginSessionHandle) {
    if let Ok(session_state) = login_session_state_from_handle(session_handle) {
        if let Some(server) = session_state
            .server
            .lock()
            .expect("login session mutex poisoned")
            .as_ref()
        {
            server.cancel();
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_login_session_block_until_done(
    session_handle: *mut CodexLoginSessionHandle,
) -> bool {
    clear_last_error();

    let session_state = match login_session_state_from_handle(session_handle) {
        Ok(state) => state,
        Err(err) => {
            set_last_error(err);
            return false;
        }
    };

    let login_server = {
        session_state
            .server
            .lock()
            .expect("login session mutex poisoned")
            .take()
    };

    let Some(login_server) = login_server else {
        set_last_error("login session already completed".to_string());
        return false;
    };

    match session_state
        .runtime
        .runtime
        .block_on(login_server.block_until_done())
    {
        Ok(()) => {
            session_state.runtime.auth_manager.reload();
            true
        }
        Err(err) => {
            set_last_error(format!("login failed: {err}"));
            false
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_login_session_free(handle: *mut CodexLoginSessionHandle) {
    if handle.is_null() {
        return;
    }

    unsafe {
        drop(Box::from_raw(handle));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn codex_string_free(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }

    unsafe {
        drop(CString::from_raw(ptr));
    }
}

fn spawn_event_forwarder(conversation_state: &Arc<ConversationState>) {
    let runtime = Arc::clone(&conversation_state.runtime);
    let conversation = Arc::clone(&conversation_state.conversation);
    let event_tx = conversation_state.event_tx.clone();

    runtime.runtime.spawn(async move {
        loop {
            match conversation.next_event().await {
                Ok(event) => {
                    if event_tx.send(event).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use codex_core::ConversationItem;
    use codex_core::ConversationsPage;
    use pretty_assertions::assert_eq;
    use serde_json::json;
    use std::ffi::CString;
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[test]
    fn runtime_new_and_free_with_override() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("codex_home");
        std::fs::create_dir_all(&path).expect("create codex home");
        let path_c = CString::new(path.to_string_lossy().as_bytes()).expect("to cstring");

        let handle = unsafe { codex_runtime_new(path_c.as_ptr()) };
        assert_eq!(handle.is_null(), false, "runtime should be created");

        unsafe { codex_runtime_free(handle) };
    }

    #[test]
    fn runtime_new_and_free_without_override() {
        let handle = unsafe { codex_runtime_new(ptr::null()) };
        assert_eq!(
            handle.is_null(),
            false,
            "runtime should be created with default home"
        );
        unsafe { codex_runtime_free(handle) };
    }

    #[test]
    fn invalid_utf8_path_sets_error() {
        let bytes = [0xffu8, 0x00];
        let ptr = bytes.as_ptr() as *const c_char;
        let handle = unsafe { codex_runtime_new(ptr) };
        assert_eq!(handle.is_null(), true, "invalid utf-8 should fail");
        let err_ptr = codex_last_error_message();
        assert_eq!(err_ptr.is_null(), false, "error message should be set");
    }

    #[test]
    fn starting_conversation_without_auth_sets_error_or_succeeds() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("codex_home");
        std::fs::create_dir_all(&path).expect("create codex home");
        let path_c = CString::new(path.to_string_lossy().as_bytes()).expect("to cstring");

        let runtime = unsafe { codex_runtime_new(path_c.as_ptr()) };
        assert_eq!(runtime.is_null(), false, "runtime should be created");

        let conversation = unsafe { codex_runtime_start_conversation(runtime, ptr::null()) };
        if conversation.is_null() {
            let err_ptr = codex_last_error_message();
            assert_eq!(err_ptr.is_null(), false, "error message should be set");
        } else {
            unsafe { codex_conversation_free(conversation) };
        }

        unsafe { codex_runtime_free(runtime) };
    }

    #[test]
    fn conversations_page_is_serialized_for_ui() {
        let head = vec![
            json!({
                "id": "01997d0d-a54c-74e0-8c26-1bd5a6065e21",
                "timestamp": "2025-01-01T12:00:00Z",
                "cwd": "/tmp",
                "originator": "codex-cli",
                "cli_version": "1.0.0",
                "instructions": null
            }),
            json!({
                "type": "message",
                "role": "user",
                "content": [
                    { "type": "input_text", "text": "Hello world" }
                ]
            }),
        ];

        let page = ConversationsPage {
            items: vec![ConversationItem {
                path: PathBuf::from("/tmp/rollout.jsonl"),
                head,
            }],
            next_cursor: None,
            num_scanned_files: 1,
            reached_scan_cap: false,
        };

        let list_page = conversations_page_to_list_page(page);
        assert_eq!(
            list_page.sessions.len(),
            1,
            "one summary should be produced"
        );

        let summary = &list_page.sessions[0];
        assert_eq!(summary.path, "/tmp/rollout.jsonl");
        assert_eq!(summary.timestamp.as_deref(), Some("2025-01-01T12:00:00Z"));
        assert_eq!(summary.preview.as_deref(), Some("Hello world"));
        assert_eq!(
            summary.session_id.as_deref(),
            Some("01997d0d-a54c-74e0-8c26-1bd5a6065e21"),
        );
        assert_eq!(list_page.next_cursor, None);
        assert_eq!(list_page.num_scanned_files, 1);
        assert_eq!(list_page.reached_scan_cap, false);
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub enum CodexApprovalPolicy {
    ApprovalUnspecified = 0,
    ApprovalUnlessTrusted = 1,
    ApprovalOnFailure = 2,
    ApprovalOnRequest = 3,
    ApprovalNever = 4,
}

impl CodexApprovalPolicy {
    fn to_core(self) -> Option<AskForApproval> {
        match self {
            CodexApprovalPolicy::ApprovalUnspecified => None,
            CodexApprovalPolicy::ApprovalUnlessTrusted => Some(AskForApproval::UnlessTrusted),
            CodexApprovalPolicy::ApprovalOnFailure => Some(AskForApproval::OnFailure),
            CodexApprovalPolicy::ApprovalOnRequest => Some(AskForApproval::OnRequest),
            CodexApprovalPolicy::ApprovalNever => Some(AskForApproval::Never),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub enum CodexSandboxMode {
    SandboxUnspecified = 0,
    SandboxReadOnly = 1,
    SandboxWorkspaceWrite = 2,
    SandboxDangerFullAccess = 3,
}

impl CodexSandboxMode {
    fn to_core(self) -> Option<SandboxMode> {
        match self {
            CodexSandboxMode::SandboxUnspecified => None,
            CodexSandboxMode::SandboxReadOnly => Some(SandboxMode::ReadOnly),
            CodexSandboxMode::SandboxWorkspaceWrite => Some(SandboxMode::WorkspaceWrite),
            CodexSandboxMode::SandboxDangerFullAccess => Some(SandboxMode::DangerFullAccess),
        }
    }
}
