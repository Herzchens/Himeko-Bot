//! Asking an existing language model through its inference interface.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::router::Backend;
use crate::app::Snapshot;
use crate::config::{AiProvider, Config, Data, ProviderKind, ServedModel};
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
    /// What the messages contain; decides who may get them.
    pub data: BTreeSet<Data>,
    /// Discord ID of who asks. Never sent as it is.
    pub person: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    pub text: String,
    pub proposals: Vec<Proposal>,
    pub tokens: u64,
    /// The end is missing, because it became too long.
    pub cut: bool,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum ModelError {
    #[error("no model is configured")]
    Off,
    #[error("no provider may get this kind of information")]
    Withheld,
    #[error("no permitted provider can do what is needed")]
    Unable,
    #[error("the free allowance of today is used up")]
    Exhausted,
    #[error("too many requests, wait {0} s")]
    Limited(i64),
    #[error("the service asks for money")]
    Unpaid,
    #[error("the credentials were refused")]
    Refused,
    #[error("the service answered {0}")]
    Status(u16),
    #[error("the service cannot be reached: {0}")]
    Network(String),
    #[error("the filter of the service blocked it")]
    Blocked,
    #[error("the answer cannot be understood")]
    Malformed,
}

impl ModelError {
    /// Whether other models of the same account would fail too.
    pub const fn is_about_the_account(&self) -> bool {
        matches!(
            self,
            Self::Exhausted | Self::Limited(_) | Self::Unpaid | Self::Refused
        )
    }
}

/// Replaceable in tests.
pub trait Model: Send + Sync {
    fn complete<'a>(&'a self, request: &'a Request) -> Future_<'a, Result<Completion, ModelError>>;

    /// The condition of whoever answers, for the bot owner.
    fn report(&self) -> Vec<String> {
        Vec::new()
    }
}

const TIMEOUT: Duration = Duration::from_secs(40);
const LONGEST_ANSWER: usize = 1024 * 1024;

const CLOUDFLARE: &str = "https://api.cloudflare.com/client/v4/accounts";
const KADO: &str = "https://api.kado.so/v1";

/// Asks the configured services over the network.
pub struct Http {
    web: reqwest::Client,
    config: Arc<Snapshot<Config>>,
}

impl Http {
    pub fn new(config: Arc<Snapshot<Config>>) -> Self {
        // Who gets a request was decided before; nobody may pass it on.
        let web = crate::app::web_client(reqwest::redirect::Policy::none());
        Self { web, config }
    }

    async fn send(
        &self,
        provider: &AiProvider,
        model: &ServedModel,
        request: &Request,
    ) -> Result<Completion, ModelError> {
        let network = |error: reqwest::Error| ModelError::Network(error.without_url().to_string());
        let base = match provider.kind {
            ProviderKind::Cloudflare => {
                format!("{CLOUDFLARE}/{}/ai/v1", provider.account_id)
            }
            ProviderKind::Kado => KADO.to_owned(),
            ProviderKind::Compatible => provider.base_url.trim_end_matches('/').to_owned(),
        };
        let mut body = body(provider.kind, &model.id, request);
        let mut asked = self
            .web
            .post(format!("{base}/chat/completions"))
            .timeout(TIMEOUT);
        if !provider.api_key.is_empty() {
            asked = asked.bearer_auth(provider.api_key.expose());
        }
        if let (ProviderKind::Cloudflare, Some(gateway)) = (provider.kind, &provider.gateway) {
            asked = asked.header("cf-aig-gateway-id", gateway);
        }
        if provider.kind == ProviderKind::Kado {
            let config = self.config.get();
            body["safety_identifier"] = pseudonym(config.bot.token.expose(), request.person).into();
            asked = asked.header("x-kado-web-search", "off");
        }
        let mut answer = asked.json(&body).send().await.map_err(network)?;
        let status = answer.status();
        let wait = answer
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok()?.trim().parse().ok());
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(network)? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > LONGEST_ANSWER {
                return Err(ModelError::Malformed);
            }
        }
        if !status.is_success() {
            return Err(refusal(status.as_u16(), wait, &bytes));
        }
        let mut completion = read(&bytes)?;
        if provider.kind == ProviderKind::Kado {
            completion.text = without_previews(&completion.text);
        }
        Ok(completion)
    }
}

impl Backend for Http {
    fn ask<'a>(
        &'a self,
        provider: &'a AiProvider,
        model: &'a ServedModel,
        request: &'a Request,
    ) -> Future_<'a, Result<Completion, ModelError>> {
        Box::pin(self.send(provider, model, request))
    }
}

/// The same for one person every time, and useless to anybody without the key.
fn pseudonym(key: &str, person: u64) -> String {
    use hmac::{Hmac, KeyInit as _, Mac as _};
    let Ok(mut mac) = Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()) else {
        unreachable!("HMAC takes keys of any length");
    };
    mac.update(format!("himeko person {person}").as_bytes());
    let hash = mac.finalize().into_bytes();
    hash.iter().take(16).fold("usr_".to_owned(), |text, byte| {
        text + &format!("{byte:02x}")
    })
}

/// Puts links in angle brackets, so that Discord does not open them. Kado
/// forbids that for its offers.
fn without_previews(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(at) = [rest.find("https://"), rest.find("http://")]
        .into_iter()
        .flatten()
        .min()
    {
        let (before, link) = rest.split_at(at);
        let end = link
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | ')' | ']' | '"'))
            .unwrap_or(link.len());
        let (link, after) = link.split_at(end);
        out.push_str(before);
        if before.ends_with('<') {
            out.push_str(link);
        } else {
            let end = link.trim_end_matches(['.', ',', '!', '?', ';', ':', '*', '_']);
            out.push_str(&format!("<{end}>{}", &link[end.len()..]));
        }
        rest = after;
    }
    out + rest
}

fn body(kind: ProviderKind, model: &str, request: &Request) -> Value {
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
    });
    if kind == ProviderKind::Cloudflare {
        body["max_completion_tokens"] = request.max_tokens.into();
        // Thinking would use up the free allowance many times faster.
        body["chat_template_kwargs"] = json!({"enable_thinking": false});
    } else {
        // Older, and so understood by more services.
        body["max_tokens"] = request.max_tokens.into();
    }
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
    #[serde(default)]
    finish_reason: Option<String>,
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
    let choice = answer
        .choices
        .into_iter()
        .next()
        .ok_or(ModelError::Malformed)?;
    let (message, reason) = (choice.message, choice.finish_reason.unwrap_or_default());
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
        .collect::<Vec<_>>();
    let text = without_markup(&without_thoughts(&message.content.unwrap_or_default()));
    if reason == "content_filter" || proposals.is_empty() && is_filter_notice(&text) {
        return Err(ModelError::Blocked);
    }
    Ok(Completion {
        text,
        proposals,
        tokens: answer.usage.total_tokens,
        cut: reason == "length",
    })
}

/// Vireonix answers with this instead of an error.
fn is_filter_notice(text: &str) -> bool {
    text.len() < 120 && text.to_lowercase().contains("due to internal guardrails")
}

/// Some models write calls into the text when no function is offered any more.
fn without_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, call)) = rest.split_once("<tool_call>") {
        out.push_str(before);
        rest = call
            .split_once("</tool_call>")
            .map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    // `<function=name>...</function>` and marks such as `<|im_end|>`.
    while let Some(start) = out.find("<function=") {
        let end = out[start..]
            .find("</function>")
            .map_or(out.len(), |at| start + at + "</function>".len());
        out.replace_range(start..end, "");
    }
    while let Some(start) = out.find("<|") {
        let Some(length) = out[start..].find("|>").filter(|length| *length <= 32) else {
            break;
        };
        out.replace_range(start..start + length + 2, "");
    }
    out.trim().to_owned()
}

/// Some models show their thinking in front of the answer.
fn without_thoughts(text: &str) -> String {
    match text.rsplit_once("</think>") {
        Some((_, answer)) => answer.trim().to_owned(),
        None if text.trim_start().starts_with("<think>") => String::new(),
        None => text.trim().to_owned(),
    }
}

/// Cloudflare tells with codes that the free allowance of the day is gone (3036
/// and 4006), or that only this model is busy (3040).
fn refusal(status: u16, wait: Option<i64>, bytes: &[u8]) -> ModelError {
    let body: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let code = |code: u64| {
        body["errors"]
            .as_array()
            .is_some_and(|errors| errors.iter().any(|error| error["code"] == code))
    };
    let filtered = body["choices"][0]["finish_reason"] == "content_filter"
        || body["error"]["code"] == "content_filter";
    match status {
        _ if filtered => ModelError::Blocked,
        _ if code(3036) || code(4006) => ModelError::Exhausted,
        401 | 403 => ModelError::Refused,
        402 => ModelError::Unpaid,
        429 if !code(3040) => ModelError::Limited(wait.unwrap_or(60)),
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
    fn filters_and_missing_ends_are_noticed() {
        let answer = |text: &str, reason: &str| {
            read(
                json!({"choices": [{"message": {"content": text}, "finish_reason": reason}]})
                    .to_string()
                    .as_bytes(),
            )
        };
        let notice = "Unable to answer question due to internal guardrails";
        assert_eq!(answer(notice, "stop"), Err(ModelError::Blocked));
        assert_eq!(answer("", "content_filter"), Err(ModelError::Blocked));
        assert!(answer("int main() {", "length").unwrap().cut);
        assert!(!answer("xong", "stop").unwrap().cut);
    }

    #[test]
    fn a_filter_may_also_answer_with_an_error() {
        let kado = br#"{"choices":[{"message":{"role":"assistant","content":""},"finish_reason":"content_filter"}]}"#;
        assert_eq!(refusal(400, None, kado), ModelError::Blocked);
        let azure = br#"{"error":{"code":"content_filter","message":"m"}}"#;
        assert_eq!(refusal(400, None, azure), ModelError::Blocked);
        let other = br#"{"error":{"code":"invalid","message":"m"}}"#;
        assert_eq!(refusal(400, None, other), ModelError::Status(400));
    }

    #[test]
    fn calls_written_as_text_are_not_shown() {
        for (text, left) in [
            (
                "<tool_call>\n<function=time_now>\n</function>\n</tool_call>",
                "",
            ),
            ("Để mình xem. <tool_call>{}</tool_call>", "Để mình xem."),
            ("a <tool_call>x</tool_call> b <tool_call>y", "a  b"),
            ("bình thường", "bình thường"),
        ] {
            assert_eq!(without_markup(text), left);
        }
    }

    #[test]
    fn refusals_are_told_apart() {
        let code = |code: u32| format!(r#"{{"errors":[{{"code":{code},"message":"x"}}]}}"#);
        for (status, wait, body, error) in [
            (429, None, code(3036), ModelError::Exhausted),
            (429, Some(9), code(3040), ModelError::Status(429)),
            (429, Some(9), "busy".into(), ModelError::Limited(9)),
            (429, None, String::new(), ModelError::Limited(60)),
            (402, None, String::new(), ModelError::Unpaid),
            (403, None, String::new(), ModelError::Refused),
            (307, None, String::new(), ModelError::Status(307)),
        ] {
            assert_eq!(refusal(status, wait, body.as_bytes()), error);
        }
    }

    #[test]
    fn people_are_known_by_a_stable_pseudonym() {
        let name = pseudonym("key", 929_418_213_593_342_032);
        assert_eq!(name, pseudonym("key", 929_418_213_593_342_032));
        assert!(name.len() == 36 && !name.contains("929418213593342032"));
        assert_ne!(name, pseudonym("other key", 929_418_213_593_342_032));
        assert_ne!(name, pseudonym("key", 1));
    }

    #[test]
    fn links_of_offers_are_not_opened_and_the_rest_stays() {
        for (text, quiet) in [
            (
                "> **Sponsored** — Shop has it for $89 with [this link](https://a.example/x?y=1).",
                "> **Sponsored** — Shop has it for $89 with [this link](<https://a.example/x?y=1>).",
            ),
            ("xem https://a.example.", "xem <https://a.example>."),
            ("<https://a.example> ừ", "<https://a.example> ừ"),
            ("không có gì", "không có gì"),
        ] {
            assert_eq!(without_previews(text), quiet);
        }
    }

    /// One answer to one request, and the request as it arrived.
    async fn served(kind: &str, answer: &'static str) -> (Result<Completion, ModelError>, String) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        crate::ensure_crypto_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut got = Vec::new();
            loop {
                let mut part = [0; 4096];
                let read = stream.read(&mut part).await.unwrap();
                got.extend_from_slice(&part[..read]);
                let text = String::from_utf8_lossy(&got).into_owned();
                let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    head.to_lowercase()
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok())
                        .is_some_and(|length: usize| body.len() >= length)
                });
                if whole || read == 0 {
                    stream.write_all(answer.as_bytes()).await.unwrap();
                    return text;
                }
            }
        });
        let config = Config::parse(&format!(
            "bot:\n  token: aaa.bbb.ccc\n  owner_id: 42\nintelligence:\n  providers:\n    a: {{kind: {kind}, base_url: \"http://{address}/v1/\", api_key: k3y, models: [{{id: m}}], data: [question]}}\n"
        ))
        .unwrap();
        let provider = config.intelligence.providers["a"].clone();
        let http = Http::new(Arc::new(Snapshot::new(config)));
        let request = Request {
            messages: vec![Message::User("chào".into(), Vec::new())],
            person: 929_418_213_593_342_032,
            ..Request::default()
        };
        let result = http.ask(&provider, &provider.models()[0], &request).await;
        (result, server.await.unwrap())
    }

    #[tokio::test]
    async fn a_compatible_service_is_asked() {
        let (result, asked) = served(
            "compatible",
            "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"hi\"}}]}",
        )
        .await;
        assert_eq!(result.unwrap().text, "hi");
        assert!(asked.starts_with("POST /v1/chat/completions "), "{asked}");
        assert!(asked.contains("Bearer k3y") && asked.contains("\"max_tokens\""));
        assert!(!asked.contains("929418213593342032"));
    }

    #[tokio::test]
    async fn a_request_is_never_passed_on() {
        let (result, _) = served(
            "compatible",
            "HTTP/1.1 307 Moved\r\nlocation: http://127.0.0.1:9/\r\nconnection: close\r\ncontent-length: 0\r\n\r\n",
        )
        .await;
        assert_eq!(result, Err(ModelError::Status(307)));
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
            ..Request::default()
        };
        let body = body(ProviderKind::Cloudflare, "m", &request);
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

    /// Asks every configured provider by itself, with invented data only.
    /// `HIMEKO_AI_CONFIG=config.yml cargo test live_model -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "asks the real services with the owner's credentials"]
    async fn live_model() {
        crate::ensure_crypto_provider();
        let path = std::env::var("HIMEKO_AI_CONFIG").expect("a configuration with providers");
        let config = Config::load(path.as_ref()).unwrap();
        let http = Http::new(Arc::new(Snapshot::new(config.clone())));
        let mut failed = Vec::new();
        for (name, provider) in &config.intelligence.providers {
            if !provider.enabled {
                continue;
            }
            for model in provider.models() {
                let started = std::time::Instant::now();
                let result = conversation(&http, provider, &model).await;
                println!("{name} {}: {result:?} in {:?}", model.id, started.elapsed());
                if result.is_err() {
                    failed.push(format!("{name} {}", model.id));
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    async fn conversation(
        http: &Http,
        provider: &AiProvider,
        model: &ServedModel,
    ) -> Result<String, String> {
        let mut request = Request {
            messages: vec![
                Message::System("You are Himeko. Answer in Vietnamese, briefly.".into()),
                Message::User("Đo ping giúp mình bằng công cụ.".into(), Vec::new()),
            ],
            functions: vec![Function {
                name: "ping".into(),
                description: "Measure the connection".into(),
                parameters: json!({"type": "object", "properties": {}}),
            }],
            max_tokens: 700,
            ..Request::default()
        };
        let ask = |request: Request| async move {
            http.ask(provider, model, &request)
                .await
                .map_err(|error| error.to_string())
        };
        let first = ask(request.clone()).await?;
        let Some(proposal) = first.proposals.first().filter(|call| call.name == "ping") else {
            return Err(format!("did not call the function: {}", first.text));
        };
        let id = proposal.id.clone();
        request
            .messages
            .push(Message::Assistant(first.text, first.proposals));
        request.messages.push(Message::Result {
            id,
            text: "42 ms".into(),
        });
        let second = ask(request).await?;
        if second.text.contains("42") {
            Ok(second.text)
        } else {
            Err(format!("ignored the result: {}", second.text))
        }
    }
}
