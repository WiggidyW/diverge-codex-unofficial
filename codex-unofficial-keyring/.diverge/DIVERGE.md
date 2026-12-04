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
comes with it, and they all share one.

This image is not made, endorsed or supported by OpenAI.

Source: [github.com/WiggidyW/diverge-codex-unofficial](https://github.com/WiggidyW/diverge-codex-unofficial),
in the folder [`codex-unofficial-keyring`](https://github.com/WiggidyW/diverge-codex-unofficial/tree/main/codex-unofficial-keyring).

## Its tools

| tool | what it does |
|---|---|
| `set_api_key` | Sets the OpenAI API key, in place of any set before. Takes `api_key`. |
| `list_access_tokens` | Lists the access tokens, oldest first: each one's `id`, the last four characters of the token as `ending`, and when it was `added`. |
| `add_access_token` | Adds one access token. Takes `access_token`, returns its `id`. A token already there is not added twice. |
| `delete_access_token` | Deletes one access token. Takes its `id`. |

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
