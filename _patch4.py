import io

p = 'src/app.rs'
s = io.open(p, encoding='utf-8', newline='').read()

old = '''#[cfg(test)]
mod tests {
    use super::parse_rift_status;
'''
new = '''#[cfg(test)]
mod tests {
    use super::{chat_items_from_rpc_messages, parse_rift_status};
    use crate::ui::chat_view::{ChatItem, ToolStatus};

    #[test]
    fn reloading_the_transcript_keeps_tool_cards_and_thinking() {
        // The shape pi's `get_messages` returns: content parts for the call, a
        // separate toolResult message for the answer.
        let raw = serde_json::json!([
            { "role": "user", "content": [{ "type": "text", "text": "看看这个文件" }] },
            {
                "role": "assistant",
                "content": [
                    { "type": "thinking", "thinking": "先读文件" },
                    { "type": "text", "text": "我读一下。" },
                    { "type": "toolCall", "id": "call-1", "name": "read", "arguments": { "path": "a.txt" } }
                ]
            },
            {
                "role": "toolResult",
                "toolCallId": "call-1",
                "isError": false,
                "content": [{ "type": "text", "text": "文件内容" }]
            }
        ]);
        let items = chat_items_from_rpc_messages(
            raw.as_array().expect("array of messages"),
        );

        // One user item and one assistant item — the toolResult is folded into
        // the card, not rendered as a message of its own.
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0], ChatItem::User { text, .. } if text == "看看这个文件"));

        let ChatItem::Assistant {
            thinking,
            tool_calls,
            text,
            is_streaming,
            ..
        } = &items[1]
        else {
            panic!("second item must be the assistant turn");
        };
        assert_eq!(text, "我读一下。");
        assert!(!is_streaming);
        assert_eq!(
            thinking.as_ref().map(|t| t.text.as_str()),
            Some("先读文件"),
            "思考块在重载后必须还在"
        );
        assert_eq!(tool_calls.len(), 1, "工具卡片在重载后必须还在");
        let card = &tool_calls[0];
        assert_eq!(card.id, "call-1");
        assert_eq!(card.name, "read");
        assert_eq!(card.args_summary, "a.txt");
        assert_eq!(card.output, "文件内容");
        assert_eq!(card.status, ToolStatus::Done);
    }

    #[test]
    fn a_tool_call_without_a_recorded_result_is_not_left_running() {
        // Truncated history: the call is there, its result was dropped.
        let raw = serde_json::json!([
            {
                "role": "assistant",
                "content": [
                    { "type": "toolCall", "id": "call-9", "name": "bash", "arguments": { "command": "make" } }
                ]
            }
        ]);
        let items = chat_items_from_rpc_messages(raw.as_array().unwrap());
        let ChatItem::Assistant { tool_calls, .. } = &items[0] else {
            panic!("tool-only assistant turns must survive the projection");
        };
        assert_eq!(tool_calls[0].status, ToolStatus::Done);
        assert_eq!(tool_calls[0].args_summary, "make");
        assert!(tool_calls[0].output.is_empty());
    }
'''
assert old in s
s = s.replace(old, new, 1)
io.open(p, 'w', encoding='utf-8', newline='').write(s)
print('patched')
