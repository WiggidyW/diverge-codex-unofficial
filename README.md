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
  "auth": { "method": "api_key", "api_key": "your OpenAI API key" }
}
```

| argument | what it is |
|---|---|
| `model` | The model to run. Required. |
| `auth` | How Codex signs in, tagged by `method`: `api_key`, `access_token`, `auth_file` (the whole `auth.json` of a ChatGPT sign-in) or `workload_identity`. Required. |
| `effort` | How much effort the model spends reasoning. Optional. |
| `reasoning_summary` | How much of its reasoning the model says. Optional. |
| `verbosity` | How long the model's answers run. Optional. |
| `web_search` | Whether Codex may search the web. Absent is off. Optional. |
| `provider` | Another endpoint than OpenAI's own. Requires the `api_key` method. Optional. |
| `dependencies` | The tool containers the agent depends on. Optional. |

The credential is an argument of the template, so whoever may read the
template's arguments may read it.

## How it works

- **Codex is in the image**, pinned at 0.173.0 in the `Containerfile`, with its license and notice. A starting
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
  `src/response/` reads.
- **The `codex exec` options** the harness passes
  (`src/run/process.rs`).
- **The `config.toml` keys** it writes (`src/config.rs`).
- **How Codex signs in** (`src/auth.rs`): the variables it reads, and
  `auth.json`.

At 0.173.0 these were compared with 0.153.4, which the harness was
written against. The events gained one optional field, the web
search's `results`, and the effort levels gained four; both are taken
up. The rest was unchanged. None of it has been run against Codex.

## Image

`registry.diverge.network/ronald/codex-unofficial-agent`, for
`linux/amd64` and `linux/arm64`.

| version | digest |
|---|---|
| 1.0.0 | not released yet |

[The image's document](.diverge/DIVERGE.md) states its arguments in
full, with their schema.

## Building

The crate takes the Diverge SDK from crates.io, so a build needs the
network and nothing beside this directory:

```sh
podman build -f Containerfile .
```

## Releasing

Change `version` in `Cargo.toml`, commit, and run the `release`
workflow by hand: Actions, release, Run workflow. It builds both
platforms on their own runners, pushes them, and tags the pair with the
version and `latest`. It signs in with no secret: the registry
repository lists this GitHub repository as a publisher.

The release also tells the registry which version of Diverge the image
is built for: the version of the `diverge-sdk` dependency in
`Cargo.toml`. The dependency must name one version, as `"1.0.2"` or
`{ version = "1.0.2" }` do: a range, or a `git` or `path` dependency
with no version, stops the run before the build.

## License

MIT. See [LICENSE](LICENSE).
