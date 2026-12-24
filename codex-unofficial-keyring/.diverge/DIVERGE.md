---
{
  "type": "tool",
  "name": "codex-unofficial-keyring",
  "description": "Holds the OpenAI API key and Codex access tokens that Codex agents sign in with, and the tools that keep them.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Arguments",
    "description": "Which Codex agents the keyring is for.",
    "type": "object",
    "properties": {
      "codex_agent_digest": {
        "description": "The digest of the Codex agent image whose agents sign in from\nthis keyring, as `sha256:…`. A different digest is a different\nkeyring, with credentials of its own.",
        "type": "string"
      }
    },
    "additionalProperties": false,
    "required": [
      "codex_agent_digest"
    ]
  },
  "memory": 134217728,
  "disk": 268435456,
  "mode": "lazy",
  "scope": "template",
  "api": true
}
---
# Codex keyring (unofficial)

Holds what the **Codex agents** sign in with: one OpenAI API key, and
any number of Codex access tokens. Every agent of one Codex agent image
shares one keyring, and each run signs in from it.

This image is not made, endorsed or supported by OpenAI.

An access token here is a Codex personal access token (`at-…`) or an
Agent Identity JWT, either of a ChatGPT plan.

## Setting it up

Make the keyring for your Codex agent image, and give it to the agent
you will keep it through: one that may use its tools (see "Who can use
its tools"), such as a Citizen.

```bash
diverge run tools templates create '{
  "image": {"digest": "sha256:<the keyring digest the agent's page names>",
            "references": [{"registry": "registry.diverge.network", "name": "ronald/codex-unofficial-keyring"}]},
  "extra_memory": 0,
  "extra_disk": 0,
  "arguments": {"codex_agent_digest": "sha256:<the Codex agent image's digest>"}
}'
# {"created":"<keyring template id>"}
diverge run agents edit '{"agent":{"name":"<that agent>"},"patch":[{"op":"add","path":"/tools/<keyring template id>","value":{}}]}'
```

- **`codex_agent_digest`** is the digest of the Codex agent image your
  agents are made from. It is the keyring's one argument.
- **Copy the template as it is, and add nothing.** The agents find
  their keyring by this template: one that differs is another keyring,
  which no agent signs in from.
- **Once is enough.** Every agent of that image signs in from it,
  whether or not you gave it the keyring yourself.

## Using it

Its tools are used by the agent you gave it to, which sees each as
`codex-unofficial-keyring_<tool>`. To put in an access token, or the API
key, or both, send that agent the credential in a message and ask it to
call `codex-unofficial-keyring_add_codex_access_token` or
`codex-unofficial-keyring_set_codex_api_key` with it:

```bash
diverge run agents message '{"agent":{"name":"<that agent>"},"type":"chat","watch":true,
  "content":[{"type":"text","text":"Call codex-unofficial-keyring_add_codex_access_token with codex_access_token set to <the credential>."}]}'
```

The credential is then in that agent's messages and its log, and in your
shell's history.

| tool | what it does |
|---|---|
| `set_codex_api_key` | Sets the OpenAI API key, in place of any set before. Takes `codex_api_key`. The record of runs made on the key it replaces is deleted. |
| `add_codex_access_token` | Adds one access token. Takes `codex_access_token`, answers its `id`. A token already there is not added twice. |
| `list_codex_access_tokens` | Lists the access tokens, oldest first. |
| `delete_codex_access_token` | Deletes one access token, by its `id`, and the record of its runs. |
| `list_codex_access_token_runs` | Lists the runs made on one access token. Takes its `id`, a `limit`, and optionally `before_index`. |
| `list_codex_api_key_runs` | Lists the runs made on the API key. Takes a `limit`, and optionally `before_index`. |

**No tool shows a credential.** The API key is never returned, and an
access token is listed only by its `id` and its last four characters.

A listed token:

```json
{"id": 3, "ending": "a1b2", "added": "2026-12-03T20:00:00Z",
 "usage": {"used": 0.49, "resets_at": "2026-12-06T09:00:00Z", "reported_at": "2026-12-03T23:10:00Z", "exhausted": ["gpt-6.2-sol"]}}
```

| member | what it tells you |
|---|---|
| `used` | the fraction of the plan's usage limit used in the current interval, as the agents last reported it. Where the plan has more than one limit, the fullest |
| `resets_at` | when that interval ends. Once it has passed, `used` is 0 and `exhausted` is empty |
| `exhausted` | the models the token is out of usage for, until then |

A run starts on the token with the most usage left, and leaves out one
that is exhausted for its model. The API key is tried last.

A listed run, newest first, at most `limit` of them (1 to 1000). To
read further back, give the `index` of the oldest you have as
`before_index`:

```json
{"index": 812, "at": "2026-12-03T23:10:00Z", "status": "usage_limited", "partial": true}
```

| `status` | what happened |
|---|---|
| `success` | the run worked |
| `authorization_failure` | the credential was refused: replace it |
| `usage_limited` | out of usage: a token's plan at its limit, or the account out of credits or over a spend limit. For the API key, always credits or a spend limit |

A failure also has `partial`: `true` if the run had gone some way
before it failed.

## Who can use its tools

- **A Codex agent**, only where its template says
  `"keyring_manager": true`. It sees them as
  `codex-unofficial-keyring_add_codex_access_token` and so on.
  Otherwise it signs in from the keyring and cannot change it.
- **Any other agent you give the keyring to**, with the same
  `agents edit` as above. Give it only to an agent you would trust
  with the credentials' upkeep.

## What it is allowed to do

It asks to read the templates, arguments included, of the agents that
have it. It reads one thing there: a Codex agent's `keyring_manager`.

It has an API, which the Codex agents use by themselves to sign in.
There is nothing in it for you to call.

## What it keeps

The credentials, and the record of the runs made on each, until the
keyring's template is deleted.

A keyring belongs to one digest of the Codex agent image. Agents made
from another digest, a new release among them, have another keyring,
which starts empty.

Source: [github.com/WiggidyW/diverge-codex-unofficial](https://github.com/WiggidyW/diverge-codex-unofficial),
in the folder [`codex-unofficial-keyring`](https://github.com/WiggidyW/diverge-codex-unofficial/tree/main/codex-unofficial-keyring).
