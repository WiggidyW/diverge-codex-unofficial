# diverge-codex-unofficial

An unofficial [Diverge](https://github.com/divergenetwork/Diverge) agent
that runs the OpenAI Codex CLI: each run is handed to Codex, whose tools
are the tools Diverge serves the agent.

This project is not made, endorsed or supported by OpenAI. OpenAI's own
terms apply to you. Codex is Apache-2.0, and is included in the image.

It began as a copy of the `codex` agent in the Diverge repository.

## Making one

The agent's template arguments:

```json
{
  "model": "the model to run",
  "auth": { "method": "api_key", "api_key": "your OpenAI API key" },
  "keyring_manager": false
}
```

| argument | what it is |
|---|---|
| `model` | The model to run. Required. |
| `auth` | How Codex signs in, tagged by `method`: `api_key`, `access_token`, `auth_file` (the whole `auth.json` of a ChatGPT sign-in) or `workload_identity`. Required. |
| `keyring_manager` | Whether the agent itself may change the credentials in its keyring. Required. |
| `effort` | How much effort the model spends reasoning. Optional. |
| `reasoning_summary` | How much of its reasoning the model says. Optional. |
| `verbosity` | How long the model's answers run. Optional. |
| `web_search` | Whether Codex may search the web. Absent is off. Optional. |
| `provider` | Another endpoint than OpenAI's own. Requires the `api_key` method. Optional. |
| `dependencies` | More tool containers the agent depends on, beside its keyring. Optional. |

The credential is an argument of the template, so whoever may read the
template's arguments may read it.

## How it works

- **Codex is in the agent's image**, pinned at 0.173.0 in the `Containerfile`, with its license and notice. A starting
  container needs no registry.
- **One `codex exec` per turn**, on a resumed thread.
- **One agent, one conversation.** The conversation is kept in the
  agent's `instance` database.
- **A ChatGPT sign-in's refreshed tokens are kept** in the agent's
  `instance` database, so the next run, and the next start of the
  container, finds the refreshed sign-in.
- **Chat only.** It takes text and images, and no structured decisions.

## Codex's version

The image pins one version of Codex, in the `Containerfile`. The
harness depends on four things of Codex's, which are what to compare
in Codex's source when the pin moves:

- **The `--json` events** (`codex-rs/exec/src/exec_events.rs`), which
  the agent's `src/response/` reads.
- **The `codex exec` options** the harness passes
  (`src/run/process.rs`).
- **The `config.toml` keys** it writes (`src/config.rs`).
- **How Codex signs in** (`src/auth.rs`): the variables it reads, and
  `auth.json`.

At 0.173.0 these were compared with 0.153.4, which the harness was
written against. The events gained one optional field, the web
search's `results`, and the effort levels gained four; both are taken
up. The rest was unchanged. None of it has been run against Codex.

## The two images

- **`codex-unofficial-agent`** is the agent: the harness that runs
  Codex. It declares the keyring as its dependency by itself.
- **`codex-unofficial-keyring`** is the agent's keyring: a dependency
  tool that holds one OpenAI API key and any number of Codex access
  tokens, in its template's database.

### The keyring

- **One for every agent of the agent's image.** The keyring is of
  scope `template`, and the agent declares it with one argument, the
  digest of the agent's own image. Every agent of that image declares
  the same keyring, whatever its own template, so they share its
  credentials.
- **Four tools keep the credentials:** `set_codex_api_key`,
  `list_codex_access_tokens`, `add_codex_access_token`,
  `delete_codex_access_token`. None returns a credential: the key is
  never read back, and a token is listed by its id and its last four
  characters.
- **Two more list runs:** `list_codex_access_token_runs` and
  `list_codex_api_key_runs`, newest first, by `limit` and an optional
  `before_index`. A run has an index, a time, and a status: `success`,
  `authorization_failure` or `usage_limited`, a failure also saying
  whether it was `partial` or up front. A credential's runs go with it
  for good: deleting a token deletes its runs, and setting the API key
  deletes the runs of the key it replaces.
- **A listed token carries its `usage`:** the fraction `used` in the
  current interval, when that interval ends as `resets_at`, when it
  was last `reported_at`, and the models it is `exhausted` for. Once
  `resets_at` has passed, the listing reads `used` 0, `resets_at`
  null and `exhausted` empty.
- **Tokens are told apart by their SHA-256**, so the same token added
  twice is one row, and a token too long for an index entry, as an
  Agent Identity JWT can be, still fits.
- **Who is served them.** Every request carries the caller the daemon
  attested. An agent whose image is the Codex agent's is served the
  tools only where its template's `keyring_manager` is `true`,
  which the keyring reads from the daemon. Every other caller is
  served them. So an agent can have the keyring and not be able to
  change what is in it.
- **Its API is how the agent signs in.** Two requests beneath `/api`,
  which the agent makes through the daemon, and which only an agent
  of the keyring's image is answered. `keyring_manager` plays no part
  in them.

  | request | body | answer |
  |---|---|---|
  | `POST /api/credentials` | `{"model"}` | `{"credentials": [{"kind", "id", "ending", "credential"}]}`, in the order to try |
  | `POST /api/reports` | `{"kind", "id", "model", "status", "partial", "usage": {"used", "resets_at"}}` | `204`; `404` where the credential is gone |

  The order is access tokens least used first, equal usage in random
  order, those exhausted for the model left out, and the API key
  last. The kinds are `codex_access_token` and `codex_api_key`. A
  report records a run of the credential, replaces a token's usage
  where it carries one, and on `usage_limited` adds the model to the
  token's `exhausted`. Where a token then has no reset still to come,
  its interval is taken to end in one hour.
- **What each side declares.** The keyring's image document states
  `"api": true`. The keyring asks for `get` and `arguments` over the
  templates of the agents attached to it, to read `keyring_manager`.
- **The agent does not use the API yet.** It still signs in with its
  own `auth` argument.

## Images

| image | where | version | digest |
|---|---|---|---|
| the keyring | [`registry.diverge.network/ronald/codex-unofficial-keyring`](https://diverge.network/registry/ronald/codex-unofficial-keyring) | 1.0.0 | not released yet |
| the agent | [`registry.diverge.network/ronald/codex-unofficial-agent`](https://diverge.network/registry/ronald/codex-unofficial-agent) | 1.0.0 | not released yet |

Each is built for `linux/amd64` and `linux/arm64`. Each image's
document states its arguments in full, with their schema:

- [The agent's](codex-unofficial-agent/.diverge/DIVERGE.md)
- [The keyring's](codex-unofficial-keyring/.diverge/DIVERGE.md)

## Building

The repository is one workspace, and each image is built from its
root. The crates take the Diverge SDK from crates.io, so a build needs
the network and nothing beside the repository:

```sh
podman build -f codex-unofficial-keyring/Containerfile .
podman build -f codex-unofficial-agent/Containerfile .
```

## Releasing

Each image has a workflow, run by hand: on GitHub, **Actions**, then
**release keyring** or **release agent**, then **Run workflow**.

- **The version** is the `version` in the image's own `Cargo.toml`.
- **The keyring first, then the agent.** The agent names its keyring
  by digest: release the keyring, read its digest from the run's
  summary, set `KEYRING_DIGEST` in
  `codex-unofficial-agent/src/keyring.rs`, commit, and release the
  agent. Until that is set, the agent declares an image no registry
  holds.
- **It signs in with no secret:** each registry repository lists this
  GitHub repository as a publisher.
- **The version of Diverge it is built for** is the version of the
  `diverge-sdk` dependency in the root's `[workspace.dependencies]`.
  The registry is told it of the image just published. The dependency
  must name one version, as `"1.0.2"` or `{ version = "1.0.2" }` do.

## License

MIT. See [LICENSE](LICENSE).
