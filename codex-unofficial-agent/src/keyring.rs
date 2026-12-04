//! The agent's keyring, as it declares it.

use diverge_sdk::shared::containers::dependencies::Template;
use diverge_sdk::shared::containers::request::{Image, Reference};
use serde_json::json;

/// Diverge's own registry, as an image reference names it.
const REGISTRY: &str = "registry.diverge.network";

/// Where the keyring's releases are published there.
const REPOSITORY: &str = "ronald/codex-unofficial-keyring";

/// The keyring this agent is for: the digest of the release of
/// `codex-unofficial-keyring` it was built against, every platform of
/// it. It is the agent's own to state, and no argument: an agent's
/// image and its keyring's are released as a pair, the keyring first,
/// and this is set to what that release published before the agent
/// is released.
///
/// NOT YET SET: no keyring has been released. An agent built with
/// this value declares an image no registry holds.
const KEYRING_DIGEST: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// The dependency the agent declares: the keyring's image, with
/// nothing beyond what the image needs, no mount, and as its one
/// argument the digest of the agent's own image, `own`, which the
/// agent is told at its registration.
///
/// The keyring is of scope `template`, so every agent that declares
/// it with the same argument shares one: every agent of this image,
/// whatever its template. That is what makes the credentials in it
/// shared. An agent of another image declares another.
///
/// The keyring's image is [`KEYRING_DIGEST`], named with where its
/// release is published, [`REGISTRY`] and [`REPOSITORY`]: so any
/// provider that pulls from Diverge's registry fetches it by its
/// digest.
pub fn dependency(own: &Image) -> Template {
    Template {
        image: Image { digest: KEYRING_DIGEST.to_owned(), references: vec![Reference { registry: REGISTRY.to_owned(), name: REPOSITORY.to_owned() }] },
        extra_memory: 0,
        extra_disk: 0,
        arguments: json!({ "codex_agent_digest": own.digest }),
        provider: None,
        fuse_file_mounts: Vec::new(),
        fuse_directory_mounts: Vec::new(),
        agent_fuse_file_mounts: Vec::new(),
        agent_fuse_directory_mounts: Vec::new(),
        expose: Vec::new(),
    }
}
