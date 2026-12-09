//! Model discovery for custom providers.
//!
//! Instead of making the user type model IDs by hand, the settings UI can ask
//! the provider what it serves. OpenAI-compatible endpoints expose
//! `GET {base}/models` (Bearer auth) and Anthropic-compatible endpoints expose
//! `GET {base}/models` with `x-api-key` + `anthropic-version` headers. Both
//! answer with a `data` array of objects carrying at least an `id`, which is
//! exactly the value `models.json` wants.
//!
//! The payload shapes differ wildly between gateways (OpenRouter, LiteLLM,
//! vLLM, Ollama, ...), so [`parse_models_payload`] is deliberately forgiving and
//! tolerates `data`, `models`, `result`, or a bare array, string entries as well
//! as objects, and several spellings for both id and context window.

use anyhow::{anyhow, Result};
use serde_json::Value;
use std::time::Duration;

/// A single model advertised by a provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredModel {
    /// The id to write into `models.json`.
    pub id: String,
    /// Human friendly label when the endpoint provides one.
    pub display_name: Option<String>,
    /// Advertised context window, when the endpoint reports one.
    pub context_window: Option<u64>,
}

impl DiscoveredModel {
    /// Text shown on the model chip: the label when it adds information.
    pub fn chip_label(&self) -> &str {
        match self.display_name.as_deref() {
            Some(name) if name != self.id && !name.is_empty() => name,
            _ => &self.id,
        }
    }
}

/// Strip trailing slashes so segments can be appended safely.
fn trim_base(base_url: &str) -> &str {
    base_url.trim().trim_end_matches('/')
}

/// Build the models listing URL for a base URL.
///
/// Accepts `https://host/v1`, `https://host/v1/`, and full
/// `https://host/v1/models` alike; everything else gets `/models` appended.
pub fn models_url(base_url: &str) -> String {
    let base = trim_base(base_url);
    if base.is_empty() {
        return String::new();
    }
    if base.ends_with("/models") {
        return base.to_string();
    }
    format!("{base}/models")
}

/// Fetch the model list of a provider.
///
/// `api` is the `models.json` protocol string (`openai-completions`,
/// `anthropic-messages`, `openai-responses`); it only decides which auth header
/// dialect to use. A `None`/empty API key is allowed so local gateways that need
/// no auth still work.
pub async fn fetch_models(
    base_url: &str,
    api_key: Option<&str>,
    api: Option<&str>,
) -> Result<Vec<DiscoveredModel>> {
    let url = models_url(base_url);
    if url.is_empty() {
        return Err(anyhow!("Base URL 为空"));
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("pi-desktop/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|err| anyhow!("无法创建 HTTP 客户端：{err}"))?;

    let anthropic = matches!(api, Some("anthropic-messages") | Some("anthropic"));
    let mut request = client.get(&url).header("accept", "application/json");
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        request = if anthropic {
            request
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
        } else {
            request.bearer_auth(key)
        };
    }

    let response = request
        .send()
        .await
        .map_err(|err| anyhow!("请求 {url} 失败：{err}"))?;

    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|err| anyhow!("读取响应失败：{err}"))?;

    if !status.is_success() {
        let detail = body.trim();
        let detail: String = detail.chars().take(200).collect();
        return Err(anyhow!(
            "服务端返回 HTTP {}{}",
            status.as_u16(),
            if detail.is_empty() {
                String::new()
            } else {
                format!("：{detail}")
            }
        ));
    }

    let payload: Value = serde_json::from_str(&body)
        .map_err(|err| anyhow!("响应不是合法 JSON：{err}"))?;
    let models = parse_models_payload(&payload);
    if models.is_empty() {
        return Err(anyhow!(
            "{url} 未返回任何模型（可能需要 API Key，或该服务商不支持 /models）"
        ));
    }
    Ok(models)
}

/// Parse a `/models` payload into a deduplicated, sorted model list.
pub fn parse_models_payload(payload: &Value) -> Vec<DiscoveredModel> {
    let entries: Vec<&Value> = if let Some(arr) = payload.as_array() {
        arr.iter().collect()
    } else {
        ["data", "models", "result", "items", "available_models"]
            .iter()
            .find_map(|key| payload.get(*key).and_then(Value::as_array))
            .map(|arr| arr.iter().collect())
            .unwrap_or_default()
    };

    let mut models: Vec<DiscoveredModel> = entries
        .into_iter()
        .filter_map(parse_entry)
        .collect();

    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    models
}

fn parse_entry(entry: &Value) -> Option<DiscoveredModel> {
    if let Some(id) = entry.as_str() {
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        return Some(DiscoveredModel {
            id: id.to_string(),
            display_name: None,
            context_window: None,
        });
    }

    let obj = entry.as_object()?;
    let id = ["id", "model", "name", "slug"]
        .iter()
        .find_map(|key| obj.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    let display_name = ["display_name", "displayName", "name", "title"]
        .iter()
        .find_map(|key| obj.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != id)
        .map(str::to_string);

    let context_window = [
        "context_window",
        "contextWindow",
        "context_length",
        "contextLength",
        "max_context_length",
        "max_input_tokens",
        "input_token_limit",
        "max_model_len",
    ]
    .iter()
    .find_map(|key| obj.get(*key).and_then(as_u64))
    .or_else(|| {
        obj.get("top_provider")
            .and_then(|p| p.get("context_length"))
            .and_then(as_u64)
    })
    .or_else(|| {
        obj.get("meta")
            .and_then(|m| m.get("n_ctx_train"))
            .and_then(as_u64)
    })
    .filter(|value| *value > 0);

    Some(DiscoveredModel {
        id: id.to_string(),
        display_name,
        context_window,
    })
}

fn as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().map(|f| f.max(0.0) as u64))
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

/// Parse a comma separated model id list the way the form field stores it.
pub fn split_model_ids(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Render model ids back into the comma separated form field value.
pub fn join_model_ids(ids: &[String]) -> String {
    ids.join(", ")
}

/// Toggle `id` in a comma separated model id list, preserving order.
pub fn toggle_model_id(raw: &str, id: &str) -> String {
    let mut ids = split_model_ids(raw);
    if let Some(pos) = ids.iter().position(|existing| existing == id) {
        ids.remove(pos);
    } else {
        ids.push(id.to_string());
    }
    join_model_ids(&ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn models_url_handles_v1_and_existing_models_suffix() {
        assert_eq!(models_url("https://api.x.com/v1"), "https://api.x.com/v1/models");
        assert_eq!(models_url("https://api.x.com/v1/"), "https://api.x.com/v1/models");
        assert_eq!(
            models_url("http://127.0.0.1:18800/v1/models"),
            "http://127.0.0.1:18800/v1/models"
        );
        assert_eq!(models_url("  "), "");
    }

    #[test]
    fn parses_openai_style_data_array() {
        let payload = json!({
            "object": "list",
            "data": [
                {"id": "gpt-4o", "context_window": 128000},
                {"id": "o3-mini", "context_length": "200000"}
            ]
        });
        let models = parse_models_payload(&payload);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gpt-4o");
        assert_eq!(models[0].context_window, Some(128000));
        assert_eq!(models[1].context_window, Some(200000));
    }

    #[test]
    fn parses_openrouter_and_ollama_shapes() {
        let openrouter = json!({
            "data": [{
                "id": "anthropic/claude-sonnet-4",
                "name": "Claude Sonnet 4",
                "top_provider": {"context_length": 200000}
            }]
        });
        let models = parse_models_payload(&openrouter);
        assert_eq!(models[0].id, "anthropic/claude-sonnet-4");
        assert_eq!(models[0].display_name.as_deref(), Some("Claude Sonnet 4"));
        assert_eq!(models[0].context_window, Some(200000));

        let ollama = json!({"models": [{"name": "llama3.2:latest"}, "qwen2.5:7b"]});
        let models = parse_models_payload(&ollama);
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["llama3.2:latest", "qwen2.5:7b"]
        );
    }

    #[test]
    fn parse_models_payload_dedupes_and_sorts() {
        let payload = json!({"data": [{"id": "b"}, {"id": "a"}, {"id": "b"}]});
        let models = parse_models_payload(&payload);
        assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
    }

    #[test]
    fn toggling_model_ids_round_trips() {
        assert_eq!(toggle_model_id("", "a"), "a");
        assert_eq!(toggle_model_id("a", "b"), "a, b");
        assert_eq!(toggle_model_id("a, b", "a"), "b");
        assert_eq!(split_model_ids("  a ,, b , "), vec!["a", "b"]);
    }
}
