//! The Codex agent.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Effort, Verbosity, WebSearch};

/// What the agent runs: the model, how it reasons and answers, and
/// what it may do. Every argument is required. No credential is an
/// argument.
//
// What Codex signs in with is in the agent's keyring, a tool the
// agent names. See [`keyring`](crate::keyring).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    /// The model to run, as OpenAI names it.
    pub model: String,
    /// The keyring the agent signs in from, by its tool template's
    /// id.
    #[schemars(length(equal = 64), pattern(r"^[0-9a-f]{64}$"))]
    pub keyring: String,
    /// How much effort the model spends reasoning.
    pub effort: Effort,
    /// Whether the model's reasoning is shown: with `true`, the most
    /// detailed summary OpenAI gives of it; with `false`, none.
    pub reasoning_summary: bool,
    /// How long the model's answers run.
    pub verbosity: Verbosity,
    /// Whether, and how, the model may search the web.
    pub web_search: WebSearch,
    /// Whether the model may start sub-agents: other Codex agents it
    /// hands work to, on threads of their own, whose work the stream
    /// shows under the call that started them.
    pub sub_agents: bool,
    /// Whether the model may make images. Codex offers it only signed
    /// in with an access token of a paid ChatGPT plan, and only to a
    /// model that takes images in; signed in with the API key, the
    /// model has no way to make one.
    pub image_generation: bool,
}

impl Agent {
    /// What is wrong with the agent as it is written, or `None` where
    /// nothing is.
    pub fn refused(&self) -> Option<String> {
        let id = &self.keyring;
        let written = id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        (!written).then(|| format!("`keyring` is a tool template's id, 64 lowercase hexadecimal characters, and {id:?} is not"))
    }
}

/// An agent for the tests, that signs in from `keyring`.
#[cfg(test)]
pub fn example(keyring: &str) -> Agent {
    Agent {
        model: "gpt-6.2-sol".to_owned(),
        keyring: keyring.to_owned(),
        effort: Effort::Medium,
        reasoning_summary: true,
        verbosity: Verbosity::Medium,
        web_search: WebSearch::Disabled,
        sub_agents: false,
        image_generation: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyring_is_named_by_its_template_id() {
        assert_eq!(example(&"a1".repeat(32)).refused(), None);
        for id in ["", "my-keyring", &"a".repeat(63), &"a".repeat(65), &"A1".repeat(32), &"g".repeat(64), &format!("sha256:{}", "a".repeat(57))] {
            assert!(example(id).refused().is_some(), "{id}");
        }
    }

    #[test]
    fn the_keyring_is_required_and_keyring_manager_is_not_taken() {
        let whole = serde_json::to_value(example(&"a1".repeat(32))).expect("JSON");
        assert!(serde_json::from_value::<Agent>(whole.clone()).is_ok());
        let mut without = whole.clone();
        without.as_object_mut().expect("an object").remove("keyring");
        assert!(serde_json::from_value::<Agent>(without).is_err());
        let mut former = whole;
        former["keyring_manager"] = true.into();
        assert!(serde_json::from_value::<Agent>(former).is_err());
    }
}
