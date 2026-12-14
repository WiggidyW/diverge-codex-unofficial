# diverge-codex-unofficial

An unofficial [Diverge](https://github.com/divergenetwork/Diverge) agent
that runs the OpenAI Codex CLI: each run is handed to Codex, whose tools
are the tools Diverge serves the agent.

This project is not made, endorsed or supported by OpenAI. OpenAI's own
terms apply to you. Codex is Apache-2.0, and is included in the image.

Two images, each with a page of its own that says how to set it up and
use it:

| image | what it is |
|---|---|
| [`codex-unofficial-agent`](codex-unofficial-agent/.diverge/DIVERGE.md) | The agent. You give it a model and say how it reasons, how long it answers, and what it may do. It takes chat, with text, images and audio. |
| [`codex-unofficial-keyring`](codex-unofficial-keyring/.diverge/DIVERGE.md) | The agent's keyring: the tool that holds what Codex signs in with, one OpenAI API key and any number of Codex access tokens. Every agent of the image shares one. |

What to know first:

- **No credential is an argument.** You put an access token, or an API
  key, in the keyring once, and every agent of the image signs in from
  it.
- **Several access tokens are spread over.** Each run starts on the
  token with the most usage left, and moves to the next when one runs
  out, the API key last.
- **Codex's version is fixed by the image.** A newer Codex comes with a
  newer image.

## Images

What follows is for building and releasing the images. Using them
takes nothing below this line but the table of digests.

| image | where | version | digest |
|---|---|---|---|
| the keyring | [`registry.diverge.network/ronald/codex-unofficial-keyring`](https://diverge.network/registry/ronald/codex-unofficial-keyring) | 1.0.2 | `sha256:108815877d67675259b6937ee1b8c8b2046462f49933173701d0d1ce4adad214` |
| the agent | [`registry.diverge.network/ronald/codex-unofficial-agent`](https://diverge.network/registry/ronald/codex-unofficial-agent) | 1.0.2 | `sha256:1cf3b1726ed4a155c1f03046c2a5f401cc5a6b46a705d6d02825e60aa0d0f1b3` |

Each is built for `linux/amd64` and `linux/arm64`. Each image's
document states its arguments in full, with their schema:

- [The agent's](codex-unofficial-agent/.diverge/DIVERGE.md)
- [The keyring's](codex-unofficial-keyring/.diverge/DIVERGE.md)

## Codex's version

The image pins one version of Codex, in the `Containerfile`. The
harness depends on three things of Codex's, which are what to compare
in Codex's source when the pin moves:

- **The app-server protocol** (`codex-rs/app-server-protocol`): the
  requests, notifications and items in `src/appserver/protocol.rs`.
- **The `config.toml` keys** it writes (`src/config.rs`).
- **How Codex signs in** (`src/credentials/`): `CODEX_ACCESS_TOKEN`,
  and the API key's login with the `ephemeral` store.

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
  agent. Then put the same digest in the keyring template the agent's
  own `DIVERGE.md` shows.
- **It signs in with no secret:** each registry repository lists this
  GitHub repository as a publisher.
- **The version of Diverge it is built for** is the version of the
  `diverge-sdk` dependency in the root's `[workspace.dependencies]`.
  The registry is told it of the image just published. The dependency
  must name one version, as `"1.0.4"` or `{ version = "1.0.4" }` do.

## License

MIT. See [LICENSE](LICENSE).
