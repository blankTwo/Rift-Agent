import io

p = 'src/app.rs'
s = io.open(p, encoding='utf-8', newline='').read()

start = s.index('fn chat_items_from_rpc_messages(messages: &[serde_json::Value]) -> Vec<ChatItem> {')
end = s.index('/// First line of `text`, truncated to `max_chars` characters.')
old = s[start:end]
assert 'fn chat_items_from_rpc_messages' in old and old.count('fn ') == 1

new = '''/// Project pi's `get_messages` into chat items.
///
/// Only `text` parts used to be kept, so every reload deleted the tool cards
/// and thinking blocks — and `/compact` reloads the transcript, i.e. the
/// history disappeared at the moment it is most wanted. Tool results arrive as
/// separate `toolResult` messages, so they are collected first and folded back
/// into the card of the call they answered.
fn chat_items_from_rpc_messages(messages: &[serde_json::Value]) -> Vec<ChatItem> {
    let mut results: HashMap<String, (String, bool)> = HashMap::new();
    for msg in messages {
        if msg.get("role").and_then(|v| v.as_str()) != Some("toolResult") {
            continue;
        }
        let Some(tool_call_id) = msg.get("toolCallId").and_then(|v| v.as_str()) else {
            continue;
        };
        let content = msg.get("content").cloned().unwrap_or(serde_json::Value::Null);
        let is_error = msg
            .get("isError")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        results.insert(tool_call_id.to_string(), (format_tool_result(&content), is_error));
    }

    let mut items = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
        let id = msg
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("msg-{idx}"));

        let parts: Vec<&serde_json::Value> = match msg.get("content") {
            Some(serde_json::Value::Array(parts)) => parts.iter().collect(),
            _ => Vec::new(),
        };
        let text = match msg.get("content") {
            Some(serde_json::Value::String(s)) => s.clone(),
            _ => parts
                .iter()
                .filter(|part| part.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\\n"),
        };

        match role {
            "user" => {
                if !text.trim().is_empty() {
                    items.push(ChatItem::User {
                        id,
                        text,
                        timestamp: None,
                    });
                }
            }
            "assistant" => {
                let thinking = parts
                    .iter()
                    .find(|part| {
                        matches!(
                            part.get("type").and_then(|t| t.as_str()),
                            Some("thinking") | Some("reasoning")
                        )
                    })
                    .map(|part| ThinkingBlock {
                        text: part
                            .get("thinking")
                            .or_else(|| part.get("text"))
                            .and_then(|t| t.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        duration_secs: None,
                        is_streaming: false,
                        expanded: false,
                    })
                    .filter(|block| !block.text.trim().is_empty());

                let tool_calls: Vec<ToolCallItem> = parts
                    .iter()
                    .filter(|part| part.get("type").and_then(|t| t.as_str()) == Some("toolCall"))
                    .map(|part| {
                        let tool_id = part
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let args = part.get("arguments").cloned().unwrap_or_default();
                        let result = results.get(&tool_id);
                        ToolCallItem {
                            id: tool_id,
                            name: part
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("tool")
                                .to_string(),
                            args_summary: summarize_args(&args),
                            args_pretty: serde_json::to_string_pretty(&args).unwrap_or_default(),
                            output: result.map(|(out, _)| out.clone()).unwrap_or_default(),
                            duration_ms: None,
                            // No recorded result: the call happened, nothing came
                            // back to show. `Running` would be a lie forever.
                            status: match result.map(|(_, is_error)| *is_error) {
                                Some(true) => ToolStatus::Error,
                                _ => ToolStatus::Done,
                            },
                            expanded: false,
                        }
                    })
                    .collect();

                if text.trim().is_empty() && thinking.is_none() && tool_calls.is_empty() {
                    continue;
                }
                items.push(ChatItem::Assistant {
                    id,
                    thinking,
                    tool_calls,
                    text,
                    is_streaming: false,
                });
            }
            _ => {}
        }
    }

    items
}

'''

s = s[:start] + new + s[end:]
io.open(p, 'w', encoding='utf-8', newline='').write(s)
print('patched')
