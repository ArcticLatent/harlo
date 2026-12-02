//! MCP prompts as commands: each prompt a connected server offers is
//! listed beside the commands as `/<server>:<prompt>`, and running one
//! sends the text the server makes of it.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use rmcp::model::{GetPromptRequestParams, GetPromptResponse};
use serde_json::{Map, Value, json};

use super::{Link, Status, answer};
use crate::server::{Refusal, Server, lock};

/// Between a server's name and its prompt's in a command's name.
const SEPARATOR: char = ':';

impl Server {
    /// The prompts the connected MCP servers of `directory` offer, as
    /// commands: each one's name, `<server>:<prompt>`, and description.
    pub(crate) fn mcp_prompts(self: &Arc<Self>, directory: &str) -> Vec<(String, String)> {
        self.mcp_links(directory)
            .iter()
            .filter(|link| link.status() == Status::Connected)
            .flat_map(|link| {
                link.prompts().into_iter().filter_map(|prompt| {
                    let name = prompt["name"].as_str()?;
                    Some((
                        format!("{}{SEPARATOR}{name}", link.name),
                        described(&prompt),
                    ))
                })
            })
            .collect()
    }

    /// The text MCP prompt command `name` makes of `text`, the words typed
    /// after it, in `directory`; `None` when no connected server there
    /// offers it.
    pub(crate) async fn mcp_prompt(
        self: &Arc<Self>,
        directory: &str,
        name: &str,
        text: &str,
    ) -> Option<Result<String, Refusal>> {
        let (server, prompt) = name.split_once(SEPARATOR)?;
        let link = self
            .mcp_links(directory)
            .into_iter()
            .find(|link| link.name == server && link.status() == Status::Connected)?;
        let spec = link
            .prompts()
            .into_iter()
            .find(|spec| spec["name"] == prompt)?;
        Some(link.made(&spec, text).await.map_err(Refusal::Bad))
    }
}

impl Link {
    /// The prompts the server offers, as it listed them.
    fn prompts(&self) -> Vec<Value> {
        lock(&self.state).prompts.clone()
    }

    /// What the server makes of `prompt` with what was typed after it,
    /// `text`, as one message to send.
    async fn made(&self, prompt: &Value, text: &str) -> Result<String, String> {
        let name = prompt["name"].as_str().unwrap_or_default();
        let server = &self.name;
        let arguments = arguments(prompt, text)
            .map_err(|usage| format!("/{server}{SEPARATOR}{name} takes {usage}."))?;
        let peer = lock(&self.state)
            .peer
            .clone()
            .ok_or_else(|| format!("The MCP server {server} isn't connected."))?;
        let params = GetPromptRequestParams::new(name).with_arguments(arguments);
        let response = tokio::time::timeout(self.execution, peer.get_prompt_once(params))
            .await
            .map_err(|_elapsed| format!("{server}{SEPARATOR}{name} took too long."))?
            .map_err(|e| format!("The MCP server {server} couldn't give {name}: {e}"))?;
        let GetPromptResponse::Complete(result) = response else {
            return Err(format!(
                "The MCP server {server} asks for more before it gives {name}, which Harlo can't send."
            ));
        };
        let said = serde_json::to_value(result).map(|result| said(&result));
        match said {
            Ok(text) if !text.trim().is_empty() => Ok(text),
            _ => Err(format!(
                "The MCP server {server}'s {name} gave nothing to send."
            )),
        }
    }
}

/// What a prompt is for: its description, or else its title.
fn described(prompt: &Value) -> String {
    prompt["description"]
        .as_str()
        .or_else(|| prompt["title"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// The arguments for `prompt` from `text`, the words typed after its
/// name: a single argument takes all of them; with several, each takes
/// a word in turn and the last takes the rest.
///
/// # Errors
///
/// How it's used, such as `<topic> [style]`, when a required argument is
/// missing.
fn arguments(prompt: &Value, text: &str) -> Result<Map<String, Value>, String> {
    let wanted: Vec<&Value> = prompt["arguments"]
        .as_array()
        .map(|list| list.iter().collect())
        .unwrap_or_default();
    let mut given = Map::new();
    let mut rest = text.trim();
    for (at, argument) in wanted.iter().enumerate() {
        let Some(key) = argument["name"].as_str() else {
            continue;
        };
        let value = if at + 1 == wanted.len() {
            rest
        } else {
            let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            rest = after.trim_start();
            word
        };
        if !value.is_empty() {
            given.insert(key.to_owned(), json!(value));
        } else if argument["required"].as_bool() == Some(true) {
            return Err(usage(&wanted));
        }
    }
    Ok(given)
}

/// How a prompt with arguments `wanted` is used: `<required> [optional]`.
fn usage(wanted: &[&Value]) -> String {
    let words: Vec<String> = wanted
        .iter()
        .filter_map(|argument| {
            let name = argument["name"].as_str()?;
            Some(if argument["required"].as_bool() == Some(true) {
                format!("<{name}>")
            } else {
                format!("[{name}]")
            })
        })
        .collect();
    words.join(" ")
}

/// The text of a prompt's messages, as one message.
fn said(result: &Value) -> String {
    let blocks: Vec<Value> = result["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|message| message["content"].clone())
        .collect();
    match answer(&json!({ "content": blocks })) {
        Ok(Value::String(text)) | Err(text) => text,
        Ok(other) => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt() -> Value {
        json!({ "name": "review", "arguments": [
            { "name": "file", "required": true },
            { "name": "focus" },
        ] })
    }

    #[test]
    fn typed_words_fill_a_prompts_arguments_in_turn() {
        let given = arguments(&prompt(), "  src/main.rs  error handling please ").expect("given");
        assert_eq!(
            Value::Object(given),
            json!({ "file": "src/main.rs", "focus": "error handling please" })
        );
        let given = arguments(&prompt(), "src/main.rs").expect("given");
        assert_eq!(Value::Object(given), json!({ "file": "src/main.rs" }));
        assert_eq!(arguments(&prompt(), " "), Err("<file> [focus]".to_owned()));
        let one = json!({ "name": "ask", "arguments": [{ "name": "question", "required": true }] });
        let given = arguments(&one, "why is it slow?").expect("given");
        assert_eq!(
            Value::Object(given),
            json!({ "question": "why is it slow?" })
        );
        assert!(
            arguments(&json!({ "name": "plain" }), "ignored")
                .expect("given")
                .is_empty()
        );
    }

    #[test]
    fn a_prompts_messages_become_one_message() {
        let result = json!({ "messages": [
            { "role": "user", "content": { "type": "text", "text": "Review this file." } },
            { "role": "user", "content": { "type": "resource",
              "resource": { "uri": "file:///a.rs", "text": "fn main() {}" } } },
        ] });
        assert_eq!(said(&result), "Review this file.\nfn main() {}");
        assert_eq!(
            described(&json!({ "name": "x", "title": "Review" })),
            "Review"
        );
    }
}
