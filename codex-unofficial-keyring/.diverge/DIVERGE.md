---
{
  "type": "tool",
  "name": "codex-unofficial-keyring",
  "description": "Holds the OpenAI API key and Codex access tokens that Codex agents sign in with, and the tools that keep them.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Arguments",
    "description": "The arguments the tool is made with.\n\nThe tool holds the credentials Codex signs in with: one OpenAI API\nkey, and any number of Codex access tokens. It is a dependency\ntool, one for every agent that declares it with the same\narguments, and it serves its tools to whoever declares it; except\nthat an agent of the Codex agent's own image is served them only\nwhere its template says it may be. See [`caller`](crate::caller).\n\nA Codex agent declares the tool itself, and gives its own image's\ndigest, which it is told at its registration.",
    "type": "object",
    "properties": {
      "codex_agent_digest": {
        "description": "The image of the Codex agent: its manifest digest,\n`<algorithm>:<hex>`. An agent of this image is served the\ntool's tools only where its template's `keyring_manager` is\n`true`. Every other caller is served them.",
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

The tool that holds what the **Codex agent** signs in with: one OpenAI
API key, and any number of Codex access tokens. Every Codex agent
comes with it, they all share one, and each run signs in from it.

This image is not made, endorsed or supported by OpenAI.

An access token here is a Codex personal access token (`at-…`) or an
Agent Identity JWT, either of a ChatGPT plan.

Source: [github.com/WiggidyW/diverge-codex-unofficial](https://github.com/WiggidyW/diverge-codex-unofficial),
in the folder [`codex-unofficial-keyring`](https://github.com/WiggidyW/diverge-codex-unofficial/tree/main/codex-unofficial-keyring).

## Its tools

| tool | what it does |
|---|---|
| `set_codex_api_key` | Sets the OpenAI API key, in place of any set before. Takes `codex_api_key`. The runs of the key it replaces are deleted for good. |
| `list_codex_access_tokens` | Lists the access tokens, oldest first. |
| `add_codex_access_token` | Adds one access token. Takes `codex_access_token`, returns its `id`. A token already there is not added twice. |
| `delete_codex_access_token` | Deletes one access token. Takes its `id`. Its runs are deleted with it, for good. |
| `list_codex_access_token_runs` | Lists the runs made on one access token. Takes the token's `id`, a `limit`, and optionally `before_index`. |
| `list_codex_api_key_runs` | Lists the runs made on the API key. Takes a `limit`, and optionally `before_index`. |

A listed token looks like this:

```json
{
  "id": 3,
  "ending": "a1b2",
  "added": "2026-12-03T20:00:00Z",
  "usage": {
    "used": 0.49,
    "resets_at": "2026-12-06T09:00:00Z",
    "reported_at": "2026-12-03T23:10:00Z",
    "exhausted": ["gpt-6.2-sol"]
  }
}
```

- **`used`** is the fraction of the plan's usage limit used in the
  current interval, as the agents last reported it. Where the plan has
  more than one limit, it is the fullest.
- **`resets_at`** is when that interval ends.
- **`exhausted`** is the models the token is out of usage for, in that
  interval.
- **Once `resets_at` has passed**, `used` is 0, `resets_at` is null and
  `exhausted` is empty.

The agents keep the usage up to date as they run. A run starts on the
token with the most usage left, and leaves out a token that is
exhausted for its model.

## Runs

The two run tools list newest first, at most `limit` (1 to 1000). To
read further back, give the `index` of the oldest run you have as
`before_index`. A run looks like this:

```json
{ "index": 812, "at": "2026-12-03T23:10:00Z", "status": "usage_limited", "partial": true }
```

| `status` | what happened |
|---|---|
| `success` | the run worked |
| `authorization_failure` | the credential was refused |
| `usage_limited` | out of usage: a token's plan at its limit, or the account out of credits or over a spend limit. For the API key, always credits or a spend limit |

A failure also has `partial`: `true` if the run had gone some way
before it failed, `false` if it failed up front.

**No tool shows a credential.** The API key is never returned, and an
access token is listed only by its `id` and its last four characters.

## Who gets the tools

- **A Codex agent** gets them only if its template has
  `keyring_manager: true`. Otherwise it has the keyring and none of
  its tools.
- **Anything else that declares the keyring** gets them.

## Giving another agent the keyring

A Codex agent declares the keyring by itself. To let another agent
manage the same credentials, declare the keyring in that agent's
template with the same argument: the Codex agent image's digest.

```json
{
  "image": {
    "digest": "the digest of this keyring image",
    "references": [{ "registry": "registry.diverge.network", "name": "ronald/codex-unofficial-keyring" }]
  },
  "extra_memory": 0,
  "extra_disk": 0,
  "arguments": { "codex_agent_digest": "the digest of the Codex agent image" }
}
```

The keyring is one for everything that declares it with the same
argument. A different `codex_agent_digest` is a different keyring, with
credentials of its own.
