//! Asking an existing language model through its inference interface.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::Snapshot;
use crate::config::Config;
use crate::speech::session::Future_;

/// A function the model may propose to call.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: String,
    pub description: String,
    /// JSON Schema.
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub id: String,
    pub name: String,
    /// As the model wrote it; not to be trusted.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    System(String),
    /// With pictures as data addresses.
    User(String, Vec<String>),
    Assistant(String, Vec<Proposal>),
    Result {
        id: String,
        text: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub messages: Vec<Message>,
    pub functions: Vec<Function>,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    pub text: String,
    pub proposals: Vec<Proposal>,
    pub tokens: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ModelError {
    #[error("no model is configured")]
    Off,
    #[error("the free allowance of today is used up")]
    Exhausted,
    #[error("the credentials were refused")]
    Refused,
    #[error("the service answered {0}")]
    Status(u16),
    #[error("the service cannot be reached: {0}")]
    Network(String),
    #[error("the answer cannot be understood")]
    Malformed,
}

impl ModelError {
    /// Whether another model of the same account may do better.
    const fn is_about_the_model(&self) -> bool {
        matches!(self, Self::Status(_) | Self::Network(_) | Self::Malformed)
    }
}

/// Replaceable in tests.
pub trait Model: Send + Sync {
    fn complete<'a>(&'a self, request: &'a Request) -> Future_<'a, Result<Completion, ModelError>>;
}

const TIMEOUT: Duration = Duration::from_secs(25);
const LONGEST_ANSWER: usize = 1024 * 1024;

/// Cloudflare Workers AI, through an AI Gateway if one is configured.
pub struct Cloudflare {
    web: reqwest::Client,
    config: Arc<Snapshot<Config>>,
    endpoint: String,
}

impl Cloudflare {
    pub fn new(web: reqwest::Client, config: Arc<Snapshot<Config>>) -> Self {
        Self {
            web,
            config,
            endpoint: "https://api.cloudflare.com/client/v4/accounts".into(),
        }
    }

    async fn ask(&self, model: &str, request: &Request) -> Result<Completion, ModelError> {
        let config = self.config.get();
        let ai = &config.intelligence;
        let network = |error: reqwest::Error| ModelError::Network(error.without_url().to_string());
        let mut asked = self
            .web
            .post(format!(
                "{}/{}/ai/v1/chat/completions",
                self.endpoint, ai.account_id
            ))
            .bearer_auth(ai.api_token.expose())
            .timeout(TIMEOUT)
            .json(&body(model, request));
        if let Some(gateway) = &ai.gateway {
            asked = asked.header("cf-aig-gateway-id", gateway);
        }
        let mut answer = asked.send().await.map_err(network)?;
        let status = answer.status();
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(network)? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > LONGEST_ANSWER {
                return Err(ModelError::Malformed);
            }
        }
        if status.is_success() {
            read(&bytes)
        } else {
            Err(refusal(status.as_u16(), &bytes))
        }
    }
}

impl Model for Cloudflare {
    fn complete<'a>(&'a self, request: &'a Request) -> Future_<'a, Result<Completion, ModelError>> {
        Box::pin(async move {
            let config = self.config.get();
            let ai = &config.intelligence;
            if !ai.enabled || ai.account_id.is_empty() || ai.api_token.is_empty() {
                return Err(ModelError::Off);
            }
            let first = self.ask(&ai.model, request).await;
            let pictures = request.messages.iter().any(
                |message| matches!(message, Message::User(_, pictures) if !pictures.is_empty()),
            );
            match (&first, &ai.fallback_model) {
                // The second model cannot see.
                (Err(error), Some(second)) if error.is_about_the_model() && !pictures => {
                    tracing::warn!(%error, "the first model failed, asking the second");
                    self.ask(second, request).await
                }
                _ => first,
            }
        })
    }
}

fn body(model: &str, request: &Request) -> Value {
    let messages: Vec<Value> = request
        .messages
        .iter()
        .map(|message| match message {
            Message::System(text) => json!({"role": "system", "content": text}),
            Message::User(text, pictures) if pictures.is_empty() => {
                json!({"role": "user", "content": text})
            }
            Message::User(text, pictures) => {
                let mut parts = vec![json!({"type": "text", "text": text})];
                parts.extend(
                    pictures
                        .iter()
                        .map(|url| json!({"type": "image_url", "image_url": {"url": url}})),
                );
                json!({"role": "user", "content": parts})
            }
            Message::Assistant(text, proposals) if proposals.is_empty() => {
                json!({"role": "assistant", "content": text})
            }
            Message::Assistant(text, proposals) => json!({
                "role": "assistant",
                "content": text,
                "tool_calls": proposals.iter().map(|proposal| json!({
                    "id": proposal.id,
                    "type": "function",
                    "function": {"name": proposal.name, "arguments": proposal.arguments},
                })).collect::<Vec<_>>(),
            }),
            Message::Result { id, text } => {
                json!({"role": "tool", "tool_call_id": id, "content": text})
            }
        })
        .collect();
    let mut body = json!({
        "model": model,
        "messages": messages,
        "max_completion_tokens": request.max_tokens,
        // Thinking would use up the free allowance many times faster.
        "chat_template_kwargs": {"enable_thinking": false},
    });
    if !request.functions.is_empty() {
        body["tools"] = request
            .functions
            .iter()
            .map(|function| json!({
                "type": "function",
                "function": {"name": function.name, "description": function.description, "parameters": function.parameters},
            }))
            .collect();
    }
    body
}

#[derive(Deserialize)]
struct Answer {
    choices: Vec<ChoiceBody>,
    #[serde(default)]
    usage: Used,
}

#[derive(Deserialize)]
struct ChoiceBody {
    message: MessageBody,
}

#[derive(Deserialize)]
struct MessageBody {
    content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<CallBody>>,
}

#[derive(Deserialize)]
struct CallBody {
    #[serde(default)]
    id: String,
    function: FunctionBody,
}

#[derive(Deserialize)]
struct FunctionBody {
    name: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Default, Deserialize)]
struct Used {
    #[serde(default)]
    total_tokens: u64,
}

fn read(bytes: &[u8]) -> Result<Completion, ModelError> {
    let answer: Answer = serde_json::from_slice(bytes).map_err(|_| ModelError::Malformed)?;
    let message = answer
        .choices
        .into_iter()
        .next()
        .ok_or(ModelError::Malformed)?
        .message;
    let proposals = message
        .tool_calls
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(at, call)| Proposal {
            id: if call.id.is_empty() {
                format!("call-{at}")
            } else {
                call.id
            },
            name: call.function.name,
            // Some models send an object instead of text.
            arguments: match call.function.arguments {
                Value::String(text) => text,
                Value::Null => "{}".into(),
                other => other.to_string(),
            },
        })
        .collect();
    let text = without_thoughts(&message.content.unwrap_or_default());
    Ok(Completion {
        text,
        proposals,
        tokens: answer.usage.total_tokens,
    })
}

/// Some models show their thinking in front of the answer.
fn without_thoughts(text: &str) -> String {
    match text.rsplit_once("</think>") {
        Some((_, answer)) => answer.trim().to_owned(),
        None if text.trim_start().starts_with("<think>") => String::new(),
        None => text.trim().to_owned(),
    }
}

/// Error 3036 says that the free allowance of the day is gone.
fn refusal(status: u16, bytes: &[u8]) -> ModelError {
    let body: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let code = |code: u64| {
        body["errors"]
            .as_array()
            .is_some_and(|errors| errors.iter().any(|error| error["code"] == code))
    };
    match status {
        _ if code(3036) || code(4006) => ModelError::Exhausted,
        401 | 403 => ModelError::Refused,
        status => ModelError::Status(status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_and_proposals_are_read() {
        let answer = r#"{"choices":[{"message":{"content":"<think>hm</think> Chào","tool_calls":[
            {"id":"a","function":{"name":"ping","arguments":"{}"}},
            {"function":{"name":"team_make","arguments":{"teams":2}}}]}}],"usage":{"total_tokens":42}}"#;
        let read = read(answer.as_bytes()).unwrap();
        assert_eq!((read.text.as_str(), read.tokens), ("Chào", 42));
        assert_eq!(
            read.proposals[1],
            Proposal {
                id: "call-1".into(),
                name: "team_make".into(),
                arguments: r#"{"teams":2}"#.into()
            }
        );
        for bad in ["", "{}", r#"{"choices":[]}"#, "<html>"] {
            assert_eq!(super::read(bad.as_bytes()), Err(ModelError::Malformed));
        }
        assert_eq!(
            super::read(br#"{"choices":[{"message":{"content":null}}]}"#).unwrap(),
            Completion::default()
        );
    }

    #[test]
    fn a_used_up_allowance_is_not_a_reason_to_ask_another_model() {
        let gone = refusal(
            429,
            br#"{"errors":[{"code":3036,"message":"daily free allocation"}]}"#,
        );
        assert!(gone == ModelError::Exhausted && !gone.is_about_the_model());
        assert!(!refusal(403, b"").is_about_the_model());
        assert!(
            refusal(429, b"busy").is_about_the_model() && refusal(500, b"").is_about_the_model()
        );
    }

    #[test]
    fn the_request_has_the_documented_form() {
        let request = Request {
            messages: vec![
                Message::System("s".into()),
                Message::User("u".into(), vec!["data:image/png;base64,AA==".into()]),
                Message::Assistant(
                    String::new(),
                    vec![Proposal {
                        id: "1".into(),
                        name: "ping".into(),
                        arguments: "{}".into(),
                    }],
                ),
                Message::Result {
                    id: "1".into(),
                    text: "ok".into(),
                },
            ],
            functions: vec![Function {
                name: "ping".into(),
                description: "d".into(),
                parameters: json!({"type": "object"}),
            }],
            max_tokens: 9,
        };
        let body = body("m", &request);
        assert_eq!(
            body["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AA=="
        );
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["name"],
            "ping"
        );
        assert_eq!(body["messages"][3]["tool_call_id"], "1");
        assert_eq!(
            (
                &body["tools"][0]["function"]["name"],
                &body["max_completion_tokens"]
            ),
            (&json!("ping"), &json!(9))
        );
    }

    /// `HIMEKO_AI_CONFIG=config.yml cargo test live_model -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "asks the real service with the owner's credentials"]
    async fn live_model() {
        crate::ensure_crypto_provider();
        let path =
            std::env::var("HIMEKO_AI_CONFIG").expect("a configuration with Cloudflare credentials");
        let config = Config::load(path.as_ref()).unwrap();
        let model = Cloudflare::new(reqwest::Client::new(), Arc::new(Snapshot::new(config)));
        let mut request = Request {
            messages: vec![Message::User(
                "Đo ping giúp mình bằng công cụ.".into(),
                Vec::new(),
            )],
            functions: vec![Function {
                name: "ping".into(),
                description: "Measure the connection".into(),
                parameters: json!({"type": "object", "properties": {}}),
            }],
            max_tokens: 200,
        };
        let first = model.complete(&request).await.unwrap();
        assert_eq!(first.proposals[0].name, "ping");
        request
            .messages
            .push(Message::Assistant(first.text, first.proposals.clone()));
        request.messages.push(Message::Result {
            id: first.proposals[0].id.clone(),
            text: "42 ms".into(),
        });
        let second = model.complete(&request).await.unwrap();
        println!(
            "{} ({} + {} tokens)",
            second.text, first.tokens, second.tokens
        );
        assert!(second.text.contains("42"));
    }
}
