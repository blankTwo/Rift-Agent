import io

p = 'src/app.rs'
s = io.open(p, encoding='utf-8', newline='').read()


def rep(old, new):
    global s
    assert s.count(old) >= 1, old[:80]
    s = s.replace(old, new, 1)


# --- helpers + ensure_streaming_assistant -----------------------------------
old = '''fn ensure_streaming_assistant(tab: &mut TabSession) {
    let needs_new = !matches!(tab.messages.last(), Some(ChatItem::Assistant { .. }));
    if needs_new {
        let msg_id = Uuid::new_v4().to_string();
        tab.streaming_msg_id = Some(msg_id.clone());
        tab.messages.push(ChatItem::Assistant {
            id: msg_id,
            thinking: None,
            tool_calls: Vec::new(),
            text: String::new(),
            is_streaming: true,
        });
    }
}'''
new = '''/// The assistant bubble the stream is writing into.
///
/// Found by id, not by `messages.last_mut()`: a 转向/排队 appends a user item
/// mid-turn and a model error appends a notice, so "the last item" stops being
/// the streaming bubble while the turn is still running. Every `last_mut()`
/// that assumed otherwise silently dropped its event.
fn live_assistant_mut(tab: &mut TabSession) -> Option<&mut ChatItem> {
    if let Some(live) = tab.streaming_msg_id.clone() {
        if let Some(item) = tab
            .messages
            .iter_mut()
            .find(|item| matches!(item, ChatItem::Assistant { id, .. } if *id == live))
        {
            return Some(item);
        }
    }
    // No usable id (a reload replaced the transcript): newest bubble wins.
    tab.messages
        .iter_mut()
        .rev()
        .find(|item| matches!(item, ChatItem::Assistant { .. }))
}

fn live_tools_mut(tab: &mut TabSession) -> Option<&mut Vec<ToolCallItem>> {
    match live_assistant_mut(tab)? {
        ChatItem::Assistant { tool_calls, .. } => Some(tool_calls),
        _ => None,
    }
}

/// A tool card, wherever it is.
///
/// A steered turn spans two assistant bubbles: tools started before the steer
/// live in the earlier one, so a card must be looked up by id, not by position.
fn tool_call_mut<'a>(tab: &'a mut TabSession, tool_call_id: &str) -> Option<&'a mut ToolCallItem> {
    tab.messages.iter_mut().rev().find_map(|item| match item {
        ChatItem::Assistant { tool_calls, .. } => {
            tool_calls.iter_mut().find(|tc| tc.id == tool_call_id)
        }
        _ => None,
    })
}

/// Stop the live bubble claiming to stream, and release the id.
fn close_live_assistant(tab: &mut TabSession) {
    if let Some(ChatItem::Assistant { is_streaming, .. }) = live_assistant_mut(tab) {
        *is_streaming = false;
    }
    tab.streaming_msg_id = None;
}

/// A turn reached a terminal event: spinner off, timers off, nothing dangling.
fn end_stream(tab: &mut TabSession) {
    close_live_assistant(tab);
    tab.is_streaming = false;
    tab.stream_tool_slots.clear();
    tab.thinking_started_at = None;
}

fn ensure_streaming_assistant(tab: &mut TabSession) {
    // A live bubble is still there: reuse it. Creating a second one would
    // abandon the first mid-stream, leaving a permanent spinner.
    let has_live = tab.streaming_msg_id.as_deref().is_some_and(|live| {
        tab.messages
            .iter()
            .any(|item| matches!(item, ChatItem::Assistant { id, .. } if id == live))
    });
    if has_live {
        return;
    }
    // The newest bubble may still be flagged as streaming (a steer, an error
    // notice): close it before opening the next one so the transcript stays in
    // order and no old spinner is left behind.
    close_live_assistant(tab);
    let msg_id = Uuid::new_v4().to_string();
    tab.streaming_msg_id = Some(msg_id.clone());
    tab.messages.push(ChatItem::Assistant {
        id: msg_id,
        thinking: None,
        tool_calls: Vec::new(),
        text: String::new(),
        is_streaming: true,
    });
}'''
rep(old, new)

# --- AgentStart: a new turn closes whatever was still streaming --------------
rep(
    '''                AgentEvent::AgentStart { .. } => {
                    tab.is_streaming = true;
                    tab.stream_tool_slots.clear();''',
    '''                AgentEvent::AgentStart { .. } => {
                    close_live_assistant(tab);
                    tab.is_streaming = true;
                    tab.stream_tool_slots.clear();
                    tab.thinking_started_at = None;''',
)

# --- MessageUpdate: error branch ends the stream, bubble found by id ---------
rep(
    '''                    if let AssistantMessageEvent::Error { reason, .. } = assistant_message_event {
                        tab.messages.push(ChatItem::SystemNotice {
                            id: Uuid::new_v4().to_string(),
                            text: format!("Model error: {}", reason),
                            is_error: true,
                        });
                        return;
                    }

                    ensure_streaming_assistant(tab);
                    let Some(ChatItem::Assistant {
                        thinking,
                        tool_calls,
                        text,
                        ..
                    }) = tab.messages.last_mut()
                    else {
                        return;
                    };''',
    '''                    if let AssistantMessageEvent::Error { reason, .. } = assistant_message_event {
                        // The notice lands after the bubble, so stopping the
                        // spinner has to happen on the bubble itself first —
                        // otherwise it spins forever with no message actions.
                        end_stream(tab);
                        tab.messages.push(ChatItem::SystemNotice {
                            id: Uuid::new_v4().to_string(),
                            text: format!("Model error: {}", reason),
                            is_error: true,
                        });
                        return;
                    }

                    ensure_streaming_assistant(tab);
                    let Some(ChatItem::Assistant {
                        thinking,
                        tool_calls,
                        text,
                        ..
                    }) = live_assistant_mut(tab)
                    else {
                        return;
                    };''',
)

# --- ToolExecutionStart ------------------------------------------------------
rep(
    '''                    ensure_streaming_assistant(tab);
                    if let Some(ChatItem::Assistant { tool_calls, .. }) = tab.messages.last_mut() {
                        let args_pretty''',
    '''                    ensure_streaming_assistant(tab);
                    if let Some(tool_calls) = live_tools_mut(tab) {
                        let args_pretty''',
)

# --- ToolExecutionUpdate -----------------------------------------------------
rep(
    '''                    if let Some(ChatItem::Assistant { tool_calls, .. }) = tab.messages.last_mut() {
                        if let Some(tc) = tool_calls.iter_mut().find(|t| t.id == tool_call_id) {
                            tc.output = format_tool_result(&partial_result);
                        }
                    }''',
    '''                    if let Some(tc) = tool_call_mut(tab, &tool_call_id) {
                        tc.output = format_tool_result(&partial_result);
                    }''',
)

# --- ToolExecutionEnd --------------------------------------------------------
rep(
    '''                    if let Some(ChatItem::Assistant { tool_calls, .. }) = tab.messages.last_mut() {
                        if let Some(tc) = tool_calls.iter_mut().find(|t| t.id == tool_call_id) {
                            tc.status = if is_error {
                                ToolStatus::Error
                            } else {
                                ToolStatus::Done
                            };
                            tc.duration_ms = duration_ms;
                            let formatted = format_tool_result(&result);
                            if !formatted.is_empty() {
                                tc.output = formatted;
                            }
                        }
                    }''',
    '''                    if let Some(tc) = tool_call_mut(tab, &tool_call_id) {
                        tc.status = if is_error {
                            ToolStatus::Error
                        } else {
                            ToolStatus::Done
                        };
                        tc.duration_ms = duration_ms;
                        let formatted = format_tool_result(&result);
                        if !formatted.is_empty() {
                            tc.output = formatted;
                        }
                    }''',
)

# --- terminal arms -----------------------------------------------------------
rep(
    '''                AgentEvent::AgentEnd { .. } | AgentEvent::AgentSettled { .. } => {
                    tab.is_streaming = false;
                    tab.streaming_msg_id = None;
                    tab.stream_tool_slots.clear();
                    if let Some(ChatItem::Assistant { is_streaming, .. }) = tab.messages.last_mut()
                    {
                        *is_streaming = false;
                    }
                    let id = tab.id.clone();''',
    '''                AgentEvent::AgentEnd { .. } | AgentEvent::AgentSettled { .. } => {
                    end_stream(tab);
                    let id = tab.id.clone();''',
)

rep(
    '''                AgentEvent::CompactionEnd { .. } => {
                    tab.is_streaming = false;
                    let id = tab.id.clone();''',
    '''                AgentEvent::CompactionEnd { .. } => {
                    // Same reset as every other terminal arm: a compaction that
                    // lands inside a thinking block would otherwise leave the
                    // timer running into the next turn's 已思考 Ns.
                    end_stream(tab);
                    let id = tab.id.clone();''',
)

rep(
    '''            RpcNotification::Disconnected => {
                tab.is_streaming = false;
                tab.client = None;
                tab.stream_tool_slots.clear();
                if let Some(ChatItem::Assistant { is_streaming, .. }) = tab.messages.last_mut() {
                    *is_streaming = false;
                }''',
    '''            RpcNotification::Disconnected => {
                end_stream(tab);
                tab.client = None;''',
)

# --- reconnect paths ---------------------------------------------------------
rep(
    '''            tab.reconnect_attempt = 0;
            tab.stream_tool_slots.clear();
            if let Some(client) = tab.client.take() {''',
    '''            tab.reconnect_attempt = 0;
            end_stream(tab);
            if let Some(client) = tab.client.take() {''',
)

rep(
    '''                            tab.reconnect_attempt = 0;
                            tab.stream_tool_slots.clear();''',
    '''                            tab.reconnect_attempt = 0;
                            end_stream(tab);''',
)

io.open(p, 'w', encoding='utf-8', newline='').write(s)
print('patched app.rs')
