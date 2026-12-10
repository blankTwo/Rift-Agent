import io

# ---------------------------------------------------------------- rpc/client
p = 'src/rpc/client.rs'
s = io.open(p, encoding='utf-8', newline='').read()


def rep(old, new):
    global s
    assert s.count(old) >= 1, old[:80]
    s = s.replace(old, new, 1)


rep(
    '''    /// Send an [`RpcCommand`] with a generated correlation `id` and await its [`RpcResponse`].
    pub async fn request(&self, command: RpcCommand) -> Result<RpcResponse, RpcClientError> {
        let id = Uuid::new_v4().to_string();''',
    '''    /// Send an [`RpcCommand`] with a generated correlation `id` and await its [`RpcResponse`].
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
        let id = Uuid::new_v4().to_string();''',
)

rep(
    '''        let resp = match tokio::time::timeout(self.config.request_timeout, rx).await {
            Ok(Ok(resp)) => resp,
            Ok(Err(_)) => {
                return Err(RpcClientError::Disconnected);
            }
            Err(_) => {
                let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                map.remove(&id);
                return Err(RpcClientError::Timeout(self.config.request_timeout));
            }
        };''',
    '''        let resp = match timeout {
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
        };''',
)

rep(
    '''    /// Send an [`RpcCommand`] and deserialize `response.data` into `T`.
    pub async fn request_typed<T: DeserializeOwned>(
        &self,
        command: RpcCommand,
    ) -> Result<T, RpcClientError> {
        let resp = self.request(command).await?;
        Ok(resp.parse_data::<T>()?)
    }''',
    '''    /// Send an [`RpcCommand`] and deserialize `response.data` into `T`.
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
    }''',
)

rep(
    '''        self.request_typed(RpcCommand::Compact {
            custom_instructions,
        })
        .await''',
    '''        // Compaction summarises the whole context: seconds to minutes.
        self.request_typed_with_timeout(
            RpcCommand::Compact {
                custom_instructions,
            },
            None,
        )
        .await''',
)

io.open(p, 'w', encoding='utf-8', newline='').write(s)

# ---------------------------------------------------------------- app.rs
p = 'src/app.rs'
s = io.open(p, encoding='utf-8', newline='').read()

rep(
    '''                client
                    .request_typed::<BashResult>(RpcCommand::Bash {
                        command,
                        exclude_from_context: Some(false),
                    })
                    .await,''',
    '''                // No deadline: the response carries the output, and a long
                // `!npm test` must not be badged as failed while it runs.
                client
                    .request_typed_with_timeout::<BashResult>(
                        RpcCommand::Bash {
                            command,
                            exclude_from_context: Some(false),
                        },
                        None,
                    )
                    .await,''',
)

rep(
    '''                client
                    .request_typed::<crate::rpc::ExportHtmlData>(RpcCommand::ExportHtml {
                        output_path: None,
                    })
                    .await,''',
    '''                client
                    .request_typed_with_timeout::<crate::rpc::ExportHtmlData>(
                        RpcCommand::ExportHtml {
                            output_path: None,
                        },
                        None,
                    )
                    .await,''',
)

# --- steer/follow-up mid-turn: close the bubble so the next delta lands after
#     the user's message (otherwise the reply appears above it) --------------
rep(
    '''        let rt = self.tokio_rt.clone();
        let tab = self.active_tab_mut();
        tab.messages.push(ChatItem::User {
            id: Uuid::new_v4().to_string(),
            text: trimmed.clone(),
            timestamp: None,
        });

        if let Some(client) = tab.client.clone() {
            rt.spawn(async move {
                let res = match mode {
                    PromptDispatch::Prompt => client.prompt(trimmed, None, None).await.map(|_| ()),
                    PromptDispatch::Steer => client.steer(trimmed, None).await.map(|_| ()),
                    PromptDispatch::FollowUp => client.follow_up(trimmed, None).await.map(|_| ()),
                };
                if let Err(e) = res {
                    warn!(error = %e, "failed to dispatch prompt");
                }
            });
        } else {''',
    '''        let rt = self.tokio_rt.clone();
        let tab_id = self.active_tab_id.clone();
        let tab = self.active_tab_mut();
        // 转向/排队 arrive mid-turn: close the live bubble, or the reply that
        // follows lands in the bubble *above* the message just added.
        if mode != PromptDispatch::Prompt && tab.is_streaming {
            close_live_assistant(tab);
        }
        tab.messages.push(ChatItem::User {
            id: Uuid::new_v4().to_string(),
            text: trimmed.clone(),
            timestamp: None,
        });

        if let Some(client) = tab.client.clone() {
            // The dispatch result was fire-and-forget: pi answers a rejected
            // prompt with a real error ("Agent is already processing…"), the
            // optimistic bubble stayed in the transcript and the user got no
            // reply and no reason.
            let (tx, rx) = tokio::sync::oneshot::channel();
            rt.spawn(async move {
                let res = match mode {
                    PromptDispatch::Prompt => client.prompt(trimmed, None, None).await.map(|_| ()),
                    PromptDispatch::Steer => client.steer(trimmed, None).await.map(|_| ()),
                    PromptDispatch::FollowUp => client.follow_up(trimmed, None).await.map(|_| ()),
                };
                let _ = tx.send(res);
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Err(err)) = rx.await {
                    let _ = this.update(cx, |app, cx| {
                        let text = format!("这条消息没能送出：{err}");
                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                            tab.messages.push(ChatItem::SystemNotice {
                                id: Uuid::new_v4().to_string(),
                                text: text.clone(),
                                is_error: true,
                            });
                        }
                        app.show_toast(text, true, cx);
                    });
                }
            })
            .detach();
        } else {''',
)

io.open(p, 'w', encoding='utf-8', newline='').write(s)
print('patched')
