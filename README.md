# diverge-codex-unofficial

An unofficial [Diverge](https://github.com/divergenetwork/Diverge) agent
that runs the OpenAI Codex CLI: each run is handed to Codex, whose tools
are the tools Diverge serves the agent.

This project is not made, endorsed or supported by OpenAI. OpenAI's own
terms apply to you. Codex is Apache-2.0, and is included in the image.

It began as a copy of the `codex` agent in the Diverge repository.

## Making one

The agent's template arguments, every one required:

```json
{
  "model": "the model to run",
  "keyring_manager": false,
  "effort": "medium",
  "reasoning_summary": true,
  "verbosity": "medium",
  "web_search": "disabled",
  "sub_agents": false,
  "image_generation": false,
  "dependencies": []
}
```

| argument | what it is |
|---|---|
| `model` | The model to run. |
| `keyring_manager` | Whether the agent itself may change the credentials in its keyring. |
| `effort` | How much effort the model spends reasoning: Codex's `model_reasoning_effort`. |
| `reasoning_summary` | Whether the model's reasoning is shown: Codex's `model_reasoning_summary`, `auto` when `true` (the most detailed summary OpenAI gives for the model) and `none` when `false`. |
| `verbosity` | How long the model's answers run: `model_verbosity`. |
| `web_search` | Whether Codex may search the web: `web_search`. |
| `sub_agents` | Whether the model may start sub-agents. |
| `image_generation` | Whether the model may make images. Codex offers it only under an access token of a paid ChatGPT plan, to a model that takes images in. |
| `dependencies` | The tool containers the agent depends on, beside its keyring. |

No credential is an argument. What Codex signs in with is in the
agent's keyring: see "Credentials, and how a run chooses one".

## How it works

- **Codex is in the agent's image**, pinned at 0.173.0 in the
  `Containerfile`, with its license and notice. A starting container
  needs no registry. The image links Codex's native binary at
  `/usr/local/bin/codex-native`, and the harness starts it directly.
- **One `codex app-server` per run**, driven over its stdio: started
  once the keyring has answered, replaced when a credential fails, and
  stopped, its exit waited for, when the run ends. Nothing stays up
  between runs.
- **One agent, one conversation.** The conversation is a Codex thread,
  kept as its rollout files in the agent's compartment of the scope
  `instance`, and
  every run resumes it. Codex keeps its SQLite state in its home, one
  for the container's life; the first app-server after the container
  starts rebuilds it from the rollouts.
- **`config.toml` is written for every run**: the agent's knobs,
  approval `never` and full access (the container is the sandbox),
  credentials kept in memory only, sub-agents and image generation as
  the arguments say, apps, plugins, the sleep tool and memories off,
  the credential variables hidden from the model's commands, and the
  proxy's MCP server, required.
- **Messages arriving mid-run are steered into the running turn**,
  without cutting off the answer being written, or begin a turn where
  none runs. Each message's user parts are said when Codex echoes it
  into the conversation. One arriving while no app-server is up, as
  the run starts or changes credential, waits for the next.
- **The run ends when nothing runs and nothing is waiting**: no turn
  on the conversation's thread or a sub-agent's, no message held, and
  every message in the conversation.
- **Chat only.** It takes text, images and audio, and no structured
  decisions. Audio is taken only for a model whose Codex catalog says
  it hears audio, and refused otherwise, since Codex would leave it
  out.
- **What Codex makes is said whole**: the model's words, reasoning and
  images when each completes; tool calls when they begin and their
  results when they end; a sub-agent's work under the call that
  started it. No usage chunk is sent.

## Credentials, and how a run chooses one

The agent holds no credential. Its keyring holds them: any number of
Codex access tokens, each a ChatGPT plan's, and at most one OpenAI API
key. A plan has a usage limit, so runs are spread over the tokens.

- **A run asks the keyring what to try, at its start.** It names its
  model, and is handed the credentials in the order to try them:
  tokens lowest usage first, equal usage in random order; a token
  exhausted for the model left out while its interval runs; the API
  key last.
- **Each app-server is given exactly one credential**: an access token
  as `CODEX_ACCESS_TOKEN` in its environment, or the API key by
  `account/login/start`, which with the `ephemeral` store Codex holds
  in memory alone. The app-server does not read `CODEX_API_KEY`.
- **A token's usage is its plan's general limit** (`codex`), read from
  Codex's rate-limit notices: the fullest of its windows that has a
  reset. A model may have a limit of its own beside it; when that one
  refuses, the keyring is told the model is exhausted until that limit
  resets, and the token goes on serving other models.
- **A turn that fails is judged when it ends**, from the kind Codex
  gives the failure and never from its wording:

  | failure | what happens |
  |---|---|
  | out of usage: `usageLimitExceeded`, or an API key, project or organization spend limit | the keyring is told `usage_limited`, a token's with the usage seen; a notification says so; the next credential is tried |
  | authorization refused: `unauthorized`, or HTTP `401` or `403` | the keyring is told `authorization_failure`; a notification says so; the next credential is tried |
  | anything else, throttling and an unknown model among it | the run's own failure; the keyring is told nothing, and nothing else is tried |

- **The same at the start of a run and in the middle of one.** A
  credential that failed is not tried again in that run. With none
  left, the last credential's notification is fatal, and the run ends.
- **A run that ends well tells the keyring `success`**, with a token's
  usage, for the credential it finished on.
- **Reports are sent in the background**, each tried once, and all
  waited for when everything else of the run is done.
- **A notification names a credential by its kind and its id in the
  keyring**, with a token's last four characters, such as
  `codex_access_token 3 (…a1b2)`. Never its value.

### Carrying a run to another credential

The app-server is stopped, its exit waited for, and another started,
signed in with the next credential, on the same thread.

- **The thread is resumed**, holding everything said so far: a message
  that was in flight entered it before the model was asked.
- **Messages not yet in the conversation are written to the new
  app-server**, and the first of them begins a turn. With none, an
  empty turn has the model answer what the thread holds. Nothing is
  sent twice, and no text is put in anyone's mouth.
- **A thread the run began, which nothing entered**, is left, and the
  run's message is written to a new one.
- **Messages enqueued meanwhile wait** and are written to the new
  app-server. An enqueue is refused only once the whole run has ended,
  as it is when the credential that failed was the last.

## Codex's version

The image pins one version of Codex, in the `Containerfile`. The
harness depends on three things of Codex's, which are what to compare
in Codex's source when the pin moves:

- **The app-server protocol** (`codex-rs/app-server-protocol`): the
  requests, notifications and items in `src/appserver/protocol.rs`.
- **The `config.toml` keys** it writes (`src/config.rs`).
- **How Codex signs in** (`src/credentials/`): `CODEX_ACCESS_TOKEN`,
  and the API key's login with the `ephemeral` store.

## The two images

- **`codex-unofficial-agent`** is the agent: the harness that runs
  Codex. It declares the keyring as its dependency by itself.
- **`codex-unofficial-keyring`** is the agent's keyring: a dependency
  tool that holds one OpenAI API key and any number of Codex access
  tokens, in its compartment of the scope `template`.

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
  `"api": true`. The agent asks the daemon for `api` over the
  dependency tools attached to it. The keyring asks for `get` and
  `arguments` over the templates of the agents attached to it, to read
  `keyring_manager`.

## Images

| image | where | version | digest |
|---|---|---|---|
| the keyring | [`registry.diverge.network/ronald/codex-unofficial-keyring`](https://diverge.network/registry/ronald/codex-unofficial-keyring) | 1.0.0 | `sha256:4d8411f0c90c2b388faba508d5b2f379d3cb955c7ad62d723f251e4d4966d8be` |
| the agent | [`registry.diverge.network/ronald/codex-unofficial-agent`](https://diverge.network/registry/ronald/codex-unofficial-agent) | 1.0.0 | `sha256:6bc70e11cbfa58b3bce24bed085853739616ae261470fcf40461e15f0d969bdd` |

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
