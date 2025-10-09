#ifndef CODEX_FFI_H
#define CODEX_FFI_H

#pragma once

#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

typedef enum CodexApprovalPolicy {
  ApprovalUnspecified = 0,
  ApprovalUnlessTrusted = 1,
  ApprovalOnFailure = 2,
  ApprovalOnRequest = 3,
  ApprovalNever = 4,
} CodexApprovalPolicy;

typedef enum CodexAuthMode {
  Unknown = 0,
  ApiKey = 1,
  ChatGpt = 2,
} CodexAuthMode;

typedef enum CodexSandboxMode {
  SandboxUnspecified = 0,
  SandboxReadOnly = 1,
  SandboxWorkspaceWrite = 2,
  SandboxDangerFullAccess = 3,
} CodexSandboxMode;

typedef struct CodexRuntimeHandle {
  const void *state;
} CodexRuntimeHandle;

typedef struct CodexAuthStatus {
  bool is_authenticated;
  enum CodexAuthMode mode;
} CodexAuthStatus;

typedef struct CodexConversationHandle {
  const void *state;
} CodexConversationHandle;

typedef struct CodexRuntimeOverrides {
  const char *cwd;
  enum CodexApprovalPolicy approval;
  enum CodexSandboxMode sandbox;
} CodexRuntimeOverrides;

typedef struct CodexEventStreamHandle {
  const void *state;
} CodexEventStreamHandle;

typedef struct CodexLoginSessionHandle {
  const void *state;
} CodexLoginSessionHandle;

struct CodexRuntimeHandle *codex_runtime_new(const char *codex_home_override);

void codex_runtime_free(struct CodexRuntimeHandle *handle);

const char *codex_last_error_message(void);

bool codex_runtime_reload_auth(struct CodexRuntimeHandle *handle);

bool codex_runtime_auth_status(struct CodexRuntimeHandle *handle,
                               struct CodexAuthStatus *out_status);

char *codex_runtime_list_sessions(struct CodexRuntimeHandle *runtime_handle,
                                  uintptr_t page_size,
                                  const char *cursor_token);

struct CodexConversationHandle *codex_runtime_start_conversation(struct CodexRuntimeHandle *runtime_handle,
                                                                 const char *_config_path_override);

struct CodexConversationHandle *codex_runtime_resume_conversation(struct CodexRuntimeHandle *runtime_handle,
                                                                  const char *rollout_path);

bool codex_runtime_archive_session(struct CodexRuntimeHandle *runtime_handle,
                                   const char *conversation_id,
                                   const char *rollout_path);

bool codex_runtime_archive_session_with(struct CodexRuntimeHandle *runtime_handle,
                                        const char *conversation_id,
                                        const char *rollout_path,
                                        const struct CodexRuntimeOverrides *overrides);

struct CodexConversationHandle *codex_runtime_start_conversation_with(struct CodexRuntimeHandle *runtime_handle,
                                                                      const struct CodexRuntimeOverrides *overrides);

struct CodexConversationHandle *codex_runtime_resume_conversation_with(struct CodexRuntimeHandle *runtime_handle,
                                                                       const char *rollout_path,
                                                                       const struct CodexRuntimeOverrides *overrides);

char *codex_runtime_list_sessions_with(struct CodexRuntimeHandle *runtime_handle,
                                       const char *cursor_token,
                                       int32_t page_size,
                                       const struct CodexRuntimeOverrides *overrides);

char *codex_runtime_generate_completion(struct CodexRuntimeHandle *runtime_handle,
                                        const char *prompt_text,
                                        const struct CodexRuntimeOverrides *overrides);

char *codex_builtin_approval_presets_json(void);

char *codex_builtin_model_presets_json(void);

void codex_conversation_free(struct CodexConversationHandle *handle);

bool codex_conversation_submit(struct CodexConversationHandle *conversation_handle,
                               const char *submission_json);

struct CodexEventStreamHandle *codex_conversation_event_stream_new(struct CodexConversationHandle *conversation_handle);

void codex_event_stream_free(struct CodexEventStreamHandle *handle);

char *codex_event_stream_poll(struct CodexEventStreamHandle *stream_handle, uint64_t timeout_ms);

struct CodexLoginSessionHandle *codex_runtime_start_login_server(struct CodexRuntimeHandle *runtime_handle,
                                                                 bool open_browser);

const char *codex_login_session_auth_url(struct CodexLoginSessionHandle *session_handle);

void codex_login_session_cancel(struct CodexLoginSessionHandle *session_handle);

bool codex_login_session_block_until_done(struct CodexLoginSessionHandle *session_handle);

void codex_login_session_free(struct CodexLoginSessionHandle *handle);

void codex_string_free(char *ptr);

#endif  /* CODEX_FFI_H */
