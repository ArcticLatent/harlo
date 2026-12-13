//! Progress updates: the short notes some Anthropic models write between
//! tool calls, shown in place of summaries of their reasoning.
//!
//! Anthropic's Messages API returns them under `thinking.display:
//! "updates"`, a beta that needs a header of its own: reasoning blocks
//! come back empty, and only the notes carry text. It's asked for when the
//! config turns it on (`experimental.progressUpdates`) and the model writes
//! such notes. A server between Harlo and Anthropic may drop the header or
//! not know the value; the request is then refused, and Harlo asks for
//! summaries instead until it's restarted.

// Rust guideline compliant 2026-10-09

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::Error;
use crate::catalog::Wire;
use crate::chat::Endpoint;

/// The beta the display belongs to.
const BETA: &str = "thinking-display-updates-2026-08-18";

/// The header betas are named in, separated by commas.
const BETA_HEADER: &str = "anthropic-beta";

/// Whether a request for the display was refused since the server started.
///
/// One for the process: what refused it is a server on the way, which a
/// restart with other settings may have changed. It only saves asking
/// again for what was just refused.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether `model` writes progress updates: Opus and Sonnet from 5.5,
/// Fable from 5 and Mythos from 5.1.
///
/// The name may come with a provider's prefix, a date or a suffix, and
/// with a dot or a dash in its version: `claude-opus-5-5`,
/// `anthropic/claude-sonnet-5.5`, `us.anthropic.claude-fable-5-1-v1:0`.
#[must_use]
pub(crate) fn written_by(model: &str) -> bool {
    let name = model.to_ascii_lowercase();
    let Some((_, rest)) = name.split_once("claude-") else {
        return false;
    };
    let Some((family, version)) = rest.split_once('-') else {
        return false;
    };
    // A date or a build number has more digits than a version's part.
    let mut parts = version
        .split(['-', '.', '@', ':'])
        .map_while(|part| part.parse::<u32>().ok().filter(|_| part.len() <= 2));
    let Some(major) = parts.next() else {
        return false;
    };
    let version = (major, parts.next().unwrap_or(0));
    match family {
        "opus" | "sonnet" => version >= (5, 5),
        "fable" => version >= (5, 0),
        "mythos" => version >= (5, 1),
        _ => false,
    }
}

/// Asks for progress updates in the request `body` to `endpoint`, when
/// `model` writes them, the request thinks, and none was refused before;
/// whether it did.
pub(crate) fn ask(endpoint: &mut Endpoint, body: &mut Value, model: &str) -> bool {
    if endpoint.wire != Wire::Messages || !written_by(model) || REFUSED.load(Ordering::Relaxed) {
        return false;
    }
    let Some(fields) = body.as_object_mut() else {
        return false;
    };
    match fields.get_mut("thinking") {
        // These models think unless told not to.
        None => {
            fields.insert(
                "thinking".to_owned(),
                json!({ "type": "adaptive", "display": "updates" }),
            );
        }
        Some(thinking) if matches!(thinking["type"].as_str(), Some("adaptive" | "enabled")) => {
            thinking["display"] = json!("updates");
        }
        // Thinking that is off, or a kind that takes no display.
        Some(_) => return false,
    }
    match endpoint
        .headers
        .iter_mut()
        .find(|(name, _)| name.eq_ignore_ascii_case(BETA_HEADER))
    {
        Some((_, betas)) => {
            betas.push(',');
            betas.push_str(BETA);
        }
        None => endpoint
            .headers
            .push((BETA_HEADER.to_owned(), BETA.to_owned())),
    }
    true
}

/// Whether `error` is the API refusing the display: a request it calls
/// invalid, over `thinking.display`.
#[must_use]
pub(crate) fn refused(error: &Error) -> bool {
    error.status() == Some(400) && error.to_string().contains("display")
}

/// Stops asking for progress updates until the server is restarted.
pub(crate) fn give_up() {
    REFUSED.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(wire: Wire) -> Endpoint {
        Endpoint {
            base_url: "http://127.0.0.1:9".to_owned(),
            api_key: None,
            headers: vec![("Anthropic-Beta".to_owned(), "other-beta".to_owned())],
            wire,
            signer: ("anthropic".to_owned(), "claude-opus-5-5".to_owned()),
        }
    }

    #[test]
    fn the_models_that_write_updates_are_told_by_family_and_version() {
        for model in [
            "claude-opus-5-5",
            "claude-sonnet-5-5-20261101",
            "claude-fable-5",
            "claude-fable-5-2",
            "claude-mythos-5-1",
            "anthropic/claude-sonnet-5.5",
            "us.anthropic.claude-opus-5-5-v1:0",
            "claude-opus-6",
        ] {
            assert!(written_by(model), "{model}");
        }
        for model in [
            "claude-opus-5",
            "claude-sonnet-5-20260601",
            "claude-opus-4-8",
            "claude-mythos-5",
            "claude-haiku-5-5",
            "claude-mythos-preview",
            "gpt-6.2",
        ] {
            assert!(!written_by(model), "{model}");
        }
    }

    #[test]
    fn a_thinking_request_asks_for_updates_with_the_beta_beside_the_others() {
        let mut to = endpoint(Wire::Messages);
        let mut body = json!({ "thinking": { "type": "adaptive", "display": "summarized" } });
        assert!(ask(&mut to, &mut body, "claude-opus-5-5"));
        assert_eq!(body["thinking"]["display"], "updates");
        assert_eq!(to.headers[0].1, format!("other-beta,{BETA}"));

        // A request that says nothing of thinking thinks by default.
        let mut plain = json!({});
        assert!(ask(
            &mut endpoint(Wire::Messages),
            &mut plain,
            "claude-fable-5-2"
        ));
        assert_eq!(
            plain["thinking"],
            json!({ "type": "adaptive", "display": "updates" })
        );
    }

    #[test]
    fn other_requests_are_left_as_they_are() {
        let asked = json!({ "thinking": { "type": "adaptive", "display": "summarized" } });
        // A model that writes none, another API, and thinking turned off.
        let mut body = asked.clone();
        assert!(!ask(
            &mut endpoint(Wire::Messages),
            &mut body,
            "claude-opus-5"
        ));
        assert!(!ask(
            &mut endpoint(Wire::Chat),
            &mut body,
            "claude-opus-5-5"
        ));
        assert_eq!(body, asked);
        let mut off = json!({ "thinking": { "type": "disabled" } });
        let mut to = endpoint(Wire::Messages);
        assert!(!ask(&mut to, &mut off, "claude-opus-5-5"));
        assert_eq!(off, json!({ "thinking": { "type": "disabled" } }));
        assert_eq!(to.headers.len(), 1, "no beta for what isn't asked");
    }

    #[test]
    fn only_a_refusal_over_the_display_counts() {
        let over_display = Error::refused(
            400,
            "thinking.display: Input should be 'summarized' or 'omitted'",
            None,
        );
        assert!(refused(&over_display));
        assert!(!refused(&Error::refused(
            400,
            "max_tokens: too large",
            None
        )));
        assert!(!refused(&Error::refused(529, "display overloaded", None)));
    }
}
