//! What this agent makes of a message's content blocks.
//!
//! A message is MCP content (text, an image, audio, an embedded
//! resource, a link to one), and Codex takes text, images and audio,
//! each as an input item of its own: images and audio as `data:` URLs.
//! A block it cannot take refuses the WHOLE message, at `/run` before
//! the run starts and at `/enqueue` before the message is taken, so
//! nothing is silently reduced to its text. [`check`] is that judgment;
//! [`input`] is what a checked message becomes. Whether the model hears
//! the audio is the run's to judge, since only Codex's catalog says.

use rmcp::model::{ContentBlock, ResourceContents};
use serde_json::{Value, json};

/// The image types Codex reads (`utils/image/src/lib.rs`).
const IMAGES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// The audio types Codex reads, with the names it takes for them
/// (`utils/audio/src/lib.rs:129-150`).
const AUDIO: [&str; 11] = [
    "audio/wav",
    "audio/x-wav",
    "audio/wave",
    "audio/vnd.wave",
    "audio/mpeg",
    "audio/mp3",
    "audio/mp4",
    "audio/m4a",
    "audio/x-m4a",
    "audio/webm",
    "audio/ogg",
];

/// The most audio Codex takes in one clip, decoded
/// (`protocol/src/models.rs:1921-1924`).
const MOST_AUDIO: usize = 50 * 1024 * 1024;

/// The most characters of text Codex takes in one message
/// (`protocol/src/user_input.rs:11`).
const MOST_TEXT: usize = 1 << 20;

/// A refusal of a message.
fn refused(error: String) -> Value {
    json!({ "kind": "content", "error": error })
}

/// Refuse a message this agent cannot take whole: one with no block, or
/// one with an image or audio of a type Codex does not read, audio too
/// long, a binary resource that is neither, or a block this crate does
/// not know.
pub fn check(content: &[ContentBlock]) -> Result<(), Value> {
    if content.is_empty() {
        return Err(refused("a message needs content".to_owned()));
    }
    for block in content {
        match block {
            ContentBlock::Text(_) | ContentBlock::ResourceLink(_) => {}
            ContentBlock::Image(image) => image_type(&image.mime_type)?,
            ContentBlock::Audio(audio) => audio_clip(&audio.mime_type, &audio.data)?,
            ContentBlock::Resource(embedded) => match &embedded.resource {
                ResourceContents::TextResourceContents { .. } => {}
                ResourceContents::BlobResourceContents { mime_type, blob, .. } => match mime_type.as_deref() {
                    Some(mime) if mime.starts_with("image/") => image_type(mime)?,
                    Some(mime) if mime.starts_with("audio/") => audio_clip(mime, blob)?,
                    _ => return Err(refused("binary resource content is not supported by this agent".to_owned())),
                },
                _ => return Err(refused("unknown resource content is not supported by this agent".to_owned())),
            },
            _ => return Err(refused("unknown content is not supported by this agent".to_owned())),
        }
    }
    Ok(())
}

/// An image's type, refused where Codex does not read it.
fn image_type(mime: &str) -> Result<(), Value> {
    if IMAGES.contains(&mime) {
        return Ok(());
    }
    Err(refused(format!("images of type {mime} are not supported: PNG, JPEG, GIF and WebP are")))
}

/// An audio clip, refused where Codex does not read its type or it is
/// too long.
fn audio_clip(mime: &str, base64: &str) -> Result<(), Value> {
    if !AUDIO.contains(&mime) {
        return Err(refused(format!("audio of type {mime} is not supported: WAV, MP3, M4A, WebM and Ogg are")));
    }
    if base64.len() / 4 * 3 > MOST_AUDIO {
        return Err(refused(format!("an audio clip is over {MOST_AUDIO} bytes")));
    }
    Ok(())
}

/// Whether a checked message has audio.
pub fn audio(content: &[ContentBlock]) -> bool {
    content.iter().any(|block| match block {
        ContentBlock::Audio(_) => true,
        ContentBlock::Resource(embedded) => {
            matches!(&embedded.resource, ResourceContents::BlobResourceContents { mime_type: Some(mime), .. } if mime.starts_with("audio/"))
        }
        _ => false,
    })
}

/// A checked message as Codex's input: each block an item of its own,
/// in order. Text and a resource's text are text; a link is one line of
/// text; an image and audio are `data:` URLs.
pub fn input(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text_item(&text.text)),
            ContentBlock::ResourceLink(resource) => Some(text_item(&format!("{} <{}>", resource.name, resource.uri))),
            ContentBlock::Image(image) => Some(url_item("image", &image.mime_type, &image.data)),
            ContentBlock::Audio(audio) => Some(url_item("audio", &audio.mime_type, &audio.data)),
            ContentBlock::Resource(embedded) => match &embedded.resource {
                ResourceContents::TextResourceContents { text, .. } => Some(text_item(text)),
                ResourceContents::BlobResourceContents { blob, mime_type: Some(mime), .. } if mime.starts_with("audio/") => {
                    Some(url_item("audio", mime, blob))
                }
                ResourceContents::BlobResourceContents { blob, mime_type: Some(mime), .. } => Some(url_item("image", mime, blob)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Refuse a message whose text is longer than Codex takes: every text
/// item of `input` counted together.
pub fn length(input: &[Value]) -> Result<(), Value> {
    let characters: usize = input.iter().filter_map(|item| item.get("text").and_then(Value::as_str)).map(|text| text.chars().count()).sum();
    if characters > MOST_TEXT {
        return Err(refused(format!("a message's text is {characters} characters, and Codex takes at most {MOST_TEXT}")));
    }
    Ok(())
}

/// One text item.
fn text_item(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

/// One image or audio item, by its `data:` URL.
fn url_item(kind: &str, mime: &str, base64: &str) -> Value {
    json!({ "type": kind, "url": format!("data:{mime};base64,{base64}") })
}
