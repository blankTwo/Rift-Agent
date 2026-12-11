use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use tokio::task::JoinHandle;
use tracing::{debug, trace, warn};
use uuid::Uuid;

use super::process::{PiProcess, PiStdio, ProcessError, SpawnOptions};
use super::types::{
    AgentEvent, AvailableModelsData, AvailableThinkingLevelsData, CancelledData, CommandsData,
    CompactionResult, ExtensionUiRequest, ExtensionUiResponse, ImageContent, MessagesData,
    ModelInfo, PromptResponseData, QueuedInputResponseData, RpcCommand, RpcCommandEnvelope,
    RpcResponse, RpcSessionState, RpcSlashCommand, RpcStdoutMessage, SessionStats,
    StreamingBehavior, ThinkingLevel,
};

#[derive(Debug, Error)]
pub enum RpcClientError {
    #[error("process error: {0}")]
    Process(#[from] ProcessError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("RPC command `{command}` failed: {message}")]
    CommandFailed { command: String, message: String },
    #[error("RPC request timed out after {0:?}")]
    Timeout(Duration),
    #[error("RPC process disconnected")]
    Disconnected,
}

impl RpcClientError {
    /// The message pi itself produced, without this client's framing.
    ///
    /// Callers that need to react to a specific refusal (a compaction of a
    /// session that is too short, say) must not match on the wrapper text.
    pub fn server_message(&self) -> Option<&str> {
        match self {
            Self::CommandFailed { message, .. } => Some(message),
            _ => None,
        }
    }
}

/// Configuration for [`RpcClient`].
#[derive(Debug, Clone)]
pub struct RpcClientConfig {
    /// Default timeout for request-response commands.
    pub request_timeout: Duration,
    /// Capacity of the broadcast channel for streaming events & extension UI requests.
    pub event_channel_capacity: usize,
    /// Capacity of the outbound stdin write queue.
    pub write_channel_capacity: usize,
}

impl Default for RpcClientConfig {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(30),
            event_channel_capacity: 512,
            write_channel_capacity: 128,
        }
    }
}

/// Notifications emitted by [`RpcClient`] to subscribers.
#[derive(Debug, Clone)]
pub enum RpcNotification {
    Event(AgentEvent),
    ExtensionUiRequest(ExtensionUiRequest),
    /// Uncorrelated response (when `id` was absent or unknown).
    UncorrelatedResponse(RpcResponse),
    /// Emitted when the child stdout stream closes.
    Disconnected,
}

type PendingMap = Arc<StdMutex<HashMap<String, oneshot::Sender<RpcResponse>>>>;

/// Async NDJSON RPC client over a managed `pi --mode rpc` child process.
pub struct RpcClient {
    process: Arc<Mutex<Option<PiProcess>>>,
    write_tx: mpsc::Sender<String>,
    /// Signals the writer task to close the child's stdin. `pi` leaves RPC mode
    /// on EOF, so this is what makes the graceful-shutdown grace period real:
    /// without it `wait()` could never return in time and every close was a hard
    /// tree kill with the session file possibly mid-write.
    close_tx: StdMutex<Option<oneshot::Sender<()>>>,
    pending: PendingMap,
    events_tx: broadcast::Sender<RpcNotification>,
    config: RpcClientConfig,
    tasks: StdMutex<Vec<JoinHandle<()>>>,
}

impl RpcClient {
    /// Spawn a `pi --mode rpc` process and start background NDJSON reader/writer tasks.
    pub fn spawn(options: SpawnOptions, config: RpcClientConfig) -> Result<Self, RpcClientError> {
        let (process, stdio) = PiProcess::spawn(options)?;
        Ok(Self::from_stdio(process, stdio, config))
    }

    fn from_stdio(process: PiProcess, stdio: PiStdio, config: RpcClientConfig) -> Self {
        let (write_tx, mut write_rx) = mpsc::channel::<String>(config.write_channel_capacity);
        let (close_tx, mut close_rx) = oneshot::channel::<()>();
        let (events_tx, _) = broadcast::channel::<RpcNotification>(config.event_channel_capacity);
        let pending: PendingMap = Arc::new(StdMutex::new(HashMap::new()));

        let mut stdin = stdio.stdin;
        let writer_handle = tokio::spawn(async move {
            loop {
                let line = tokio::select! {
                    biased;
                    // Sender dropped or asked to close: fall through to EOF.
                    _ = &mut close_rx => break,
                    line = write_rx.recv() => match line {
                        Some(line) => line,
                        None => break,
                    },
                };
                if let Err(e) = stdin.write_all(line.as_bytes()).await {
                    warn!(error = %e, "failed to write to pi stdin");
                    break;
                }
                if let Err(e) = stdin.write_all(b"\n").await {
                    warn!(error = %e, "failed to write newline to pi stdin");
                    break;
                }
                if let Err(e) = stdin.flush().await {
                    warn!(error = %e, "failed to flush pi stdin");
                    break;
                }
            }
            let _ = stdin.shutdown().await;
            debug!("pi stdin writer task exited");
        });

        let pending_reader = Arc::clone(&pending);
        let events_reader = events_tx.clone();
        let stdout = stdio.stdout;
        let reader_handle = tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            loop {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<serde_json::Value>(trimmed) {
                            Ok(val) => match RpcStdoutMessage::from_value(val) {
                                Ok(RpcStdoutMessage::Response(resp)) => {
                                    if let Some(id) = resp.id.as_deref() {
                                        let tx = {
                                            let mut map = pending_reader
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner());
                                            map.remove(id)
                                        };
                                        if let Some(tx) = tx {
                                            let _ = tx.send(resp);
                                            continue;
                                        }
                                    }
                                    let _ = events_reader
                                        .send(RpcNotification::UncorrelatedResponse(resp));
                                }
                                Ok(RpcStdoutMessage::ExtensionUiRequest(req)) => {
                                    let _ = events_reader
                                        .send(RpcNotification::ExtensionUiRequest(req));
                                }
                                Ok(RpcStdoutMessage::Event(ev)) => {
                                    let _ = events_reader.send(RpcNotification::Event(ev));
                                }
                                Ok(RpcStdoutMessage::Unknown(val)) => {
                                    trace!(?val, "ignoring unknown rpc stdout message");
                                }
                                Err(e) => {
                                    warn!(error = %e, line = trimmed, "failed to decode rpc stdout message");
                                }
                            },
                            Err(e) => {
                                warn!(error = %e, line = trimmed, "invalid JSON line from pi stdout");
                            }
                        }
                    }
                    Ok(None) => {
                        debug!("pi stdout EOF");
                        break;
                    }
                    Err(e) => {
                        warn!(error = %e, "error reading pi stdout");
                        break;
                    }
                }
            }

            // Fail any in-flight requests so callers don't hang until timeout.
            {
                let mut map = pending_reader.lock().unwrap_or_else(|e| e.into_inner());
                map.clear();
            }
            let _ = events_reader.send(RpcNotification::Disconnected);
        });

        let mut tasks = vec![writer_handle, reader_handle];

        if let Some(stderr) = stdio.stderr {
            let stderr_handle = tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if !line.trim().is_empty() {
                        debug!(target: "pi_stderr", "{}", line);
                    }
                }
            });
            tasks.push(stderr_handle);
        }

        Self {
            process: Arc::new(Mutex::new(Some(process))),
            write_tx,
            close_tx: StdMutex::new(Some(close_tx)),
            pending,
            events_tx,
            config,
            tasks: StdMutex::new(tasks),
        }
    }

    /// Subscribe to streaming [`RpcNotification`]s (agent events, extension UI requests, disconnect).
    pub fn subscribe(&self) -> broadcast::Receiver<RpcNotification> {
        self.events_tx.subscribe()
    }

    /// Send an [`RpcCommand`] with a generated correlation `id` and await its [`RpcResponse`].
    pub async fn request(&self, command: RpcCommand) -> Result<RpcResponse, RpcClientError> {
        self.request_with_timeout(command, Some(self.config.request_timeout))
            .await
    }

    /// Same, with an explicit deadline.
    ///
    /// `None` waits as long as the command takes. `bash`, `compact` and
    /// `export_html` block inside pi for the duration of real work and the
    /// response is the only place their output arrives, so the 30s default
    /// reported failure for a command that then kept running (and threw the
    /// output away).
    pub async fn request_with_timeout(
        &self,
        command: RpcCommand,
        timeout: Option<Duration>,
    ) -> Result<RpcResponse, RpcClientError> {
        let id = Uuid::new_v4().to_string();
        let envelope = RpcCommandEnvelope {
            id: Some(id.clone()),
            command,
        };
        let payload = serde_json::to_string(&envelope)?;

        let (tx, rx) = oneshot::channel::<RpcResponse>();
        {
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(id.clone(), tx);
        }

        if self.write_tx.send(payload).await.is_err() {
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&id);
            return Err(RpcClientError::Disconnected);
        }

        let resp = match timeout {
            Some(limit) => match tokio::time::timeout(limit, rx).await {
                Ok(Ok(resp)) => resp,
                Ok(Err(_)) => {
                    return Err(RpcClientError::Disconnected);
                }
                Err(_) => {
                    let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                    map.remove(&id);
                    return Err(RpcClientError::Timeout(limit));
                }
            },
            None => match rx.await {
                Ok(resp) => resp,
                Err(_) => return Err(RpcClientError::Disconnected),
            },
        };

        if !resp.success {
            return Err(RpcClientError::CommandFailed {
                command: resp.command,
                message: resp
                    .error
                    .unwrap_or_else(|| "unknown RPC error".to_string()),
            });
        }

        Ok(resp)
    }

    /// Send an [`RpcCommand`] and deserialize `response.data` into `T`.
    pub async fn request_typed<T: DeserializeOwned>(
        &self,
        command: RpcCommand,
    ) -> Result<T, RpcClientError> {
        self.request_typed_with_timeout(command, Some(self.config.request_timeout))
            .await
    }

    /// Same, with an explicit deadline (`None` = no deadline).
    pub async fn request_typed_with_timeout<T: DeserializeOwned>(
        &self,
        command: RpcCommand,
        timeout: Option<Duration>,
    ) -> Result<T, RpcClientError> {
        let resp = self.request_with_timeout(command, timeout).await?;
        Ok(resp.parse_data::<T>()?)
    }

    /// Send an [`ExtensionUiResponse`] back to `pi` on stdin.
    pub async fn send_extension_ui_response(
        &self,
        response: ExtensionUiResponse,
    ) -> Result<(), RpcClientError> {
        self.send_raw(&response).await
    }

    async fn send_raw<T: Serialize>(&self, msg: &T) -> Result<(), RpcClientError> {
        let payload = serde_json::to_string(msg)?;
        self.write_tx
            .send(payload)
            .await
            .map_err(|_| RpcClientError::Disconnected)
    }

    /// Gracefully shut down the `pi` process and clean up the process tree.
    pub async fn shutdown(&self) {
        // Close stdin first: `pi` exits RPC mode on EOF, which is the only way
        // the grace period below can actually be used.
        let close = self
            .close_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(tx) = close {
            let _ = tx.send(());
        }
        if let Some(mut proc) = self.process.lock().await.take() {
            proc.shutdown(Duration::from_secs(2)).await;
        }
        self.abort_tasks();
    }

    fn abort_tasks(&self) {
        if let Ok(mut tasks) = self.tasks.lock() {
            for handle in tasks.drain(..) {
                handle.abort();
            }
        }
    }

    // ------------------------------------------------------------------------
    // Typed Convenience Methods
    // ------------------------------------------------------------------------

    pub async fn prompt(
        &self,
        message: impl Into<String>,
        images: Option<Vec<ImageContent>>,
        streaming_behavior: Option<StreamingBehavior>,
    ) -> Result<PromptResponseData, RpcClientError> {
        self.request_typed(RpcCommand::Prompt {
            message: message.into(),
            images,
            streaming_behavior,
        })
        .await
    }

    pub async fn steer(
        &self,
        message: impl Into<String>,
        images: Option<Vec<ImageContent>>,
    ) -> Result<QueuedInputResponseData, RpcClientError> {
        self.request_typed(RpcCommand::Steer {
            message: message.into(),
            images,
        })
        .await
    }

    pub async fn follow_up(
        &self,
        message: impl Into<String>,
        images: Option<Vec<ImageContent>>,
    ) -> Result<QueuedInputResponseData, RpcClientError> {
        self.request_typed(RpcCommand::FollowUp {
            message: message.into(),
            images,
        })
        .await
    }

    pub async fn abort(&self) -> Result<(), RpcClientError> {
        self.request(RpcCommand::Abort).await?;
        Ok(())
    }

    pub async fn get_state(&self) -> Result<RpcSessionState, RpcClientError> {
        self.request_typed(RpcCommand::GetState).await
    }

    pub async fn set_model(
        &self,
        provider: impl Into<String>,
        model_id: impl Into<String>,
    ) -> Result<ModelInfo, RpcClientError> {
        self.request_typed(RpcCommand::SetModel {
            provider: provider.into(),
            model_id: model_id.into(),
        })
        .await
    }

    pub async fn get_available_models(&self) -> Result<Vec<ModelInfo>, RpcClientError> {
        let data: AvailableModelsData = self.request_typed(RpcCommand::GetAvailableModels).await?;
        Ok(data.models)
    }

    pub async fn set_thinking_level(&self, level: ThinkingLevel) -> Result<(), RpcClientError> {
        self.request(RpcCommand::SetThinkingLevel { level }).await?;
        Ok(())
    }

    pub async fn get_available_thinking_levels(
        &self,
    ) -> Result<Vec<ThinkingLevel>, RpcClientError> {
        let data: AvailableThinkingLevelsData = self
            .request_typed(RpcCommand::GetAvailableThinkingLevels)
            .await?;
        Ok(data.levels)
    }

    pub async fn get_session_stats(&self) -> Result<SessionStats, RpcClientError> {
        self.request_typed(RpcCommand::GetSessionStats).await
    }

    pub async fn get_messages(&self) -> Result<Vec<serde_json::Value>, RpcClientError> {
        let data: MessagesData = self.request_typed(RpcCommand::GetMessages).await?;
        Ok(data.messages)
    }

    pub async fn get_commands(&self) -> Result<Vec<RpcSlashCommand>, RpcClientError> {
        let data: CommandsData = self.request_typed(RpcCommand::GetCommands).await?;
        Ok(data.commands)
    }

    #[allow(dead_code)]
    pub async fn switch_session(
        &self,
        session_path: impl Into<String>,
    ) -> Result<bool, RpcClientError> {
        let data: CancelledData = self
            .request_typed(RpcCommand::SwitchSession {
                session_path: session_path.into(),
            })
            .await?;
        Ok(data.cancelled)
    }

    pub async fn new_session(
        &self,
        parent_session: Option<String>,
    ) -> Result<bool, RpcClientError> {
        let data: CancelledData = self
            .request_typed(RpcCommand::NewSession { parent_session })
            .await?;
        Ok(data.cancelled)
    }

    pub async fn compact(
        &self,
        custom_instructions: Option<String>,
    ) -> Result<CompactionResult, RpcClientError> {
        // Compaction summarises the whole context: seconds to minutes.
        self.request_typed_with_timeout(
            RpcCommand::Compact {
                custom_instructions,
            },
            None,
        )
        .await
    }

    #[allow(dead_code)]
    pub async fn set_session_name(&self, name: impl Into<String>) -> Result<(), RpcClientError> {
        self.request(RpcCommand::SetSessionName { name: name.into() })
            .await?;
        Ok(())
    }
}

impl Drop for RpcClient {
    fn drop(&mut self) {
        self.abort_tasks();
        if let Ok(mut guard) = self.process.try_lock() {
            if let Some(mut proc) = guard.take() {
                proc.kill_tree();
            }
        }
    }
}
