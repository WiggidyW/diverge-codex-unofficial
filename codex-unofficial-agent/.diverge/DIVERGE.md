---
{
  "type": "agent",
  "name": "codex-unofficial-agent",
  "description": "An unofficial agent that runs the OpenAI Codex CLI, signed in from its keyring.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Agent",
    "description": "What the agent runs: the model, how it reasons and answers, and\nwhat it may do. Every argument is required. No credential is an\nargument.",
    "type": "object",
    "properties": {
      "model": {
        "description": "The model to run, as OpenAI names it.",
        "type": "string"
      },
      "keyring_manager": {
        "description": "Whether the agent itself may change the credentials it signs\nin with: set the API key, list, add and delete access tokens,\nand list the runs made on each. With `false` it signs in from\nits keyring and cannot change what is in it.",
        "type": "boolean"
      },
      "effort": {
        "description": "How much effort the model spends reasoning.",
        "$ref": "#/$defs/Effort"
      },
      "reasoning_summary": {
        "description": "Whether the model's reasoning is shown: with `true`, the most\ndetailed summary OpenAI gives of it; with `false`, none.",
        "type": "boolean"
      },
      "verbosity": {
        "description": "How long the model's answers run.",
        "$ref": "#/$defs/Verbosity"
      },
      "web_search": {
        "description": "Whether, and how, the model may search the web.",
        "$ref": "#/$defs/WebSearch"
      },
      "sub_agents": {
        "description": "Whether the model may start sub-agents: other Codex agents it\nhands work to, on threads of their own, whose work the stream\nshows under the call that started them.",
        "type": "boolean"
      },
      "image_generation": {
        "description": "Whether the model may make images. Codex offers it only signed\nin with an access token of a paid ChatGPT plan, and only to a\nmodel that takes images in; signed in with the API key, the\nmodel has no way to make one.",
        "type": "boolean"
      }
    },
    "additionalProperties": false,
    "required": [
      "model",
      "keyring_manager",
      "effort",
      "reasoning_summary",
      "verbosity",
      "web_search",
      "sub_agents",
      "image_generation"
    ],
    "$defs": {
      "Effort": {
        "description": "How much effort the model spends before answering: Codex's\n`model_reasoning_effort`, its named rungs as Codex 0.173.0 spells\nthem. A model takes the rungs it has: one it has not is the model's\nto refuse or to move to the nearest.",
        "oneOf": [
          {
            "description": "No reasoning.",
            "type": "string",
            "const": "none"
          },
          {
            "description": "Least.",
            "type": "string",
            "const": "minimal"
          },
          {
            "description": "Little.",
            "type": "string",
            "const": "low"
          },
          {
            "description": "Balanced.",
            "type": "string",
            "const": "medium"
          },
          {
            "description": "More.",
            "type": "string",
            "const": "high"
          },
          {
            "description": "More again.",
            "type": "string",
            "const": "xhigh"
          },
          {
            "description": "The most of the ordinary rungs.",
            "type": "string",
            "const": "max"
          },
          {
            "description": "Beyond `max`, where a model has it.",
            "type": "string",
            "const": "ultra"
          },
          {
            "description": "Reasoning that persists, where a model has it.",
            "type": "string",
            "const": "persistent"
          }
        ]
      },
      "Verbosity": {
        "description": "How long the model's answers run: Codex's `model_verbosity`,\nhonored by the models that take it.",
        "oneOf": [
          {
            "description": "Terse.",
            "type": "string",
            "const": "low"
          },
          {
            "description": "Balanced.",
            "type": "string",
            "const": "medium"
          },
          {
            "description": "Expansive.",
            "type": "string",
            "const": "high"
          }
        ]
      },
      "WebSearch": {
        "description": "Whether, and how, the model may search the web: Codex's\n`web_search`, its four values as Codex spells them. Codex performs\nthe search itself: it is a capability of the upstream, not a tool\nthe caller serves. The stream shows each search as a call of the\ntool `web_search`.",
        "oneOf": [
          {
            "description": "No search at all.",
            "type": "string",
            "const": "disabled"
          },
          {
            "description": "Search over a cached index.",
            "type": "string",
            "const": "cached"
          },
          {
            "description": "Search over the live index.",
            "type": "string",
            "const": "indexed"
          },
          {
            "description": "Live fetches of the pages themselves.",
            "type": "string",
            "const": "live"
          }
        ]
      }
    }
  },
  "memory": 536870912,
  "disk": 1073741824,
  "mode": "lazy",
  "chat": {
    "prompt_modalities": {
      "image": true,
      "audio": true,
      "file": false
    }
  },
  "structured_decisions": false
}
---
# Codex agent (unofficial)

An agent that runs the **OpenAI Codex CLI**, with the tools Diverge
serves the agent.

This image is not made, endorsed or supported by OpenAI. OpenAI's own
terms apply to you. Codex is included in the image, under its Apache
2.0 license.

## Before you start

A way for Codex to sign in, one or both of:

- a ChatGPT plan's Codex access token: a personal access token, which
  starts `at-`, or an Agent Identity JWT;
- an OpenAI API key.

## Setting it up

### 1. Make the agent

```bash
diverge run agents templates create '{
  "image": {"digest": "sha256:<this image's digest>",
            "references": [{"registry": "registry.diverge.network", "name": "ronald/codex-unofficial-agent"}]},
  "extra_memory": 0,
  "extra_disk": 0,
  "arguments": {
    "model": "<the model to run>",
    "keyring_manager": false,
    "effort": "medium",
    "reasoning_summary": true,
    "verbosity": "medium",
    "web_search": "disabled",
    "sub_agents": false,
    "image_generation": false
  }
}'
# {"created":"<agent template id>"}
diverge run agents create '{"template":"<agent template id>","name":"<name>"}'
```

Every argument is required.

| argument | what it is |
|---|---|
| `model` | The model to run, as OpenAI names it. |
| `keyring_manager` | `true` or `false`: whether the agent itself may change the credentials it signs in with. |
| `effort` | How much effort the model spends reasoning: `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`, `ultra` or `persistent`. A model takes the ones it has. |
| `reasoning_summary` | `true` or `false`: whether you see the model's reasoning. `true` shows the most detailed summary OpenAI gives for the model. |
| `verbosity` | How long the model's answers run: `low`, `medium` or `high`. |
| `web_search` | Whether Codex may search the web: `disabled`, `cached`, `indexed` or `live`. |
| `sub_agents` | `true` or `false`: whether the model may start sub-agents, other Codex agents it hands work to. Their work appears under the call that started them. |
| `image_generation` | `true` or `false`: whether the model may make images. Codex offers it only when signed in with an access token of a paid ChatGPT plan, and only to a model that takes images in. Signed in with the API key, the model cannot make images. |

### 2. Put a credential in its keyring

Every agent made from this image signs in from one shared keyring, a
tool of its own image. An agent cannot run until the keyring holds a
credential, so make the keyring and fill it before the first message.

The keyring is filled through an agent that may use its tools: give it
to one, such as a Citizen. A Codex agent may use them only where its
template says `"keyring_manager": true`. Make the keyring, and give it
to that agent:

```bash
diverge run tools templates create '{
  "image": {"digest": "sha256:0ced38f2afd021d149118e169925ecc1bd9216ed27d6843ad52f23b70ebc3e63",
            "references": [{"registry": "registry.diverge.network", "name": "ronald/codex-unofficial-keyring"}]},
  "extra_memory": 0,
  "extra_disk": 0,
  "arguments": {"codex_agent_digest": "sha256:<this image's digest>"}
}'
# {"created":"<keyring template id>"}
diverge run agents edit '{"agent":{"name":"<that agent>"},"patch":[{"op":"add","path":"/tools/<keyring template id>","value":{}}]}'
```

Then have that agent put in an access token, or the API key, or both:
send it the credential and ask it to call
`codex-unofficial-keyring_add_codex_access_token` or
`codex-unofficial-keyring_set_codex_api_key` with it.

```bash
diverge run agents message '{"agent":{"name":"<that agent>"},"type":"chat","watch":true,
  "content":[{"type":"text","text":"Call codex-unofficial-keyring_add_codex_access_token with codex_access_token set to <the credential>."}]}'
```


- **Copy the keyring's template as it is**, with the same digest of
  this image you gave the agent. The agent finds its keyring by that
  template: one that differs is another keyring, which no agent signs
  in from.
- **This is done once.** Every later agent of this image shares the
  same keyring, and needs no step 2.
- **The credential is then in that agent's messages and its log**, and
  in your shell's history.

The keyring's other tools, which list and delete what it holds, are on
its own page.

### 3. Give it more tools

The agent is served every tool its record lists. Add one with the
tool's template id:

```bash
diverge run agents edit '{"agent":{"name":"<name>"},"patch":[{"op":"add","path":"/tools/<tool template id>","value":{}}]}'
```

## Using it

```bash
diverge run agents message '{"agent":{"name":"<name>"},"type":"chat","watch":true,
  "content":[{"type":"text","text":"hello"}]}'
```

- **One agent is one conversation.** Each message continues it.
- **It takes text, images and audio.** Images may be PNG, JPEG, GIF or
  WebP. Audio may be WAV, MP3, M4A, WebM or Ogg, up to 50 MB a clip,
  and is taken only where Codex lists the agent's model as hearing
  audio; otherwise the message is refused. It takes no files and no
  structured decisions.
- **A message sent while the agent is working joins what it is
  doing.** The model reads it at its next step, without stopping what
  it is writing.
- **Images the model makes come out as images.**

## Several access tokens

Put more than one access token in the keyring and the agents spread
their runs over them, starting each run on the one with the most usage
left.

When a credential cannot be used, the agent moves on to the next one,
and to the API key last, even in the middle of a run. You see a
notification each time, naming the credential by its kind, its id in
the keyring and, for a token, its last four characters. When it was
the last one left to try, the run has failed.

| notification | what it means | what to do |
|---|---|---|
| `"kind": "credential"`, `"problem": "usage"` | That token's plan is out of usage for the agent's model, or that credential's account is out of credits or over its spend limit | Nothing: it is left out until its usage resets. Add another token to keep running meanwhile |
| `"kind": "credential"`, `"problem": "authorization"` | That token or key was refused | Replace it in the keyring: it is tried again at the start of every run |

## What it is allowed to do

It asks to use the API of the tools it has, which is how it signs in
from its keyring. It asks the civilization for nothing else.

With `keyring_manager: true` the agent can also set the API key, and
list, add and delete tokens. It is never shown a credential.

## What it keeps

The conversation, for as long as the agent exists.

## What to know before you rely on it

- **Codex's version is fixed by the image.** A newer Codex comes with
  a newer image.
- **After a switch of credential in the middle of a run, the agent
  goes on from the conversation as it stands.** It may repeat the step
  it was on.
- **A new release of this image is a new keyring.** Agents made from
  another digest of this image do not share this one's credentials:
  do step 2 again for them.

## If it does not run

| what you see | why | what to do |
|---|---|---|
| The run fails with "the keyring holds no credential to try for this model" | Nothing was added, or it was added to a keyring made from another template | Step 2 again, exactly as written. `diverge run agents get '{"agent":{"name":"<name>"}}'` shows, under `dependencies`, the id of the keyring template you made, when it is right |
| The same, with credentials in the keyring | Every token is out of usage for the model, and there is no API key | Wait for a token's usage to reset, or add another |
| Every run ends with an `authorization` notification | The token or the key was revoked or has expired | Add a new one to the keyring |
| The agent does not start, and the error names an argument | An argument is missing, or is one the agent does not take | Give all eight arguments, and no other |

Source: [github.com/WiggidyW/diverge-codex-unofficial](https://github.com/WiggidyW/diverge-codex-unofficial).
