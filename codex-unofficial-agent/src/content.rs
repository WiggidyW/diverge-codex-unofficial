//! What this agent makes of a message's content blocks.
//!
//! A message is MCP content (text, an image, audio, an embedded
//! resource, a link to one), and Codex takes text, images and audio,
//! each as an input item of its own: images and audio as `data:` URLs.
//! A block it cannot take refuses the WHOLE message, at `/run` before
//! the run starts and at `/enqueue` before the message is taken, so
//! nothing is silently reduced to its text: Codex itself takes any
//! `data:` URL and replaces one it cannot read with a line of text
//! saying so. [`check`] is that judgment; [`input`] is what a checked
//! message becomes. Whether the model hears the audio is the run's to
//! judge, since only Codex's catalog says.

use base64::Engine as _;
use rmcp::model::{ContentBlock, ResourceContents};
use serde_json::{Value, json};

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

/// Refuse a message this agent cannot take whole. The rules:
///
/// 1. **A message has a block.**
/// 2. **An image is PNG, JPEG, GIF or WebP by its bytes**, which Codex
///    reads its type from, whatever type the block names; its data is
///    base64 that decodes, and is not empty.
/// 3. **Audio is WAV, MP3, M4A, WebM or Ogg by the type the block
///    names**, which Codex reads its type from; its data is base64 that
///    decodes, not empty, and at most 50 MiB.
/// 4. **A binary resource is an image or audio**, by the type it names,
///    and is held to the rule for that.
/// 5. **Anything else this crate does not know is refused.**
pub fn check(content: &[ContentBlock]) -> Result<(), Value> {
    // Rule 1.
    if content.is_empty() {
        return Err(refused("a message needs content".to_owned()));
    }
    for block in content {
        match block {
            ContentBlock::Text(_) | ContentBlock::ResourceLink(_) => {}
            // Rule 2.
            ContentBlock::Image(image) => image_data(&image.data).map(|_| ())?,
            // Rule 3.
            ContentBlock::Audio(audio) => audio_clip(&audio.mime_type, &audio.data)?,
            ContentBlock::Resource(embedded) => match &embedded.resource {
                ResourceContents::TextResourceContents { .. } => {}
                // Rule 4.
                ResourceContents::BlobResourceContents { mime_type, blob, .. } => match mime_type.as_deref().map(str::to_ascii_lowercase) {
                    Some(mime) if mime.starts_with("image/") => image_data(blob).map(|_| ())?,
                    Some(mime) if mime.starts_with("audio/") => audio_clip(&mime, blob)?,
                    _ => return Err(refused("binary resource content is not supported by this agent".to_owned())),
                },
                // Rule 5.
                _ => return Err(refused("unknown resource content is not supported by this agent".to_owned())),
            },
            _ => return Err(refused("unknown content is not supported by this agent".to_owned())),
        }
    }
    Ok(())
}

/// Base64 decoded: the standard alphabet, padded, as MCP carries bytes,
/// and Codex reads them.
fn decoded(base64: &str) -> Result<Vec<u8>, Value> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(base64.as_bytes()).map_err(|error| refused(format!("a block's data is not base64: {error}")))?;
    if bytes.is_empty() {
        return Err(refused("a block's data is empty".to_owned()));
    }
    Ok(bytes)
}

/// An image's type, read from its bytes, refused where Codex does not
/// read it: rule 2.
fn image_data(base64: &str) -> Result<&'static str, Value> {
    image_type(&decoded(base64)?).ok_or_else(|| refused("an image is not PNG, JPEG, GIF or WebP by its bytes".to_owned()))
}

/// An image's type, read from the first bytes its base64 carries: PNG,
/// JPEG, GIF or WebP, or none.
pub fn sniffed(base64: &str) -> Option<&'static str> {
    let head: String = base64.chars().take(16).collect();
    image_type(&base64::engine::general_purpose::STANDARD.decode(head.as_bytes()).unwrap_or_default())
}

/// An image's type, read from its first bytes: PNG, JPEG, GIF or WebP,
/// or none.
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// An audio clip, refused where Codex does not read its type, or its
/// data does not decode, or is empty, or too long: rule 3.
fn audio_clip(mime: &str, base64: &str) -> Result<(), Value> {
    let mime = mime.to_ascii_lowercase();
    if !AUDIO.contains(&mime.as_str()) {
        return Err(refused(format!("audio of type {mime} is not supported: WAV, MP3, M4A, WebM and Ogg are")));
    }
    if decoded(base64)?.len() > MOST_AUDIO {
        return Err(refused(format!("an audio clip is over {MOST_AUDIO} bytes")));
    }
    Ok(())
}

/// Whether a checked message has audio.
pub fn audio(content: &[ContentBlock]) -> bool {
    content.iter().any(|block| match block {
        ContentBlock::Audio(_) => true,
        ContentBlock::Resource(embedded) => {
            matches!(&embedded.resource, ResourceContents::BlobResourceContents { mime_type: Some(mime), .. } if mime.to_ascii_lowercase().starts_with("audio/"))
        }
        _ => false,
    })
}

/// A checked message as Codex's input: each block an item of its own,
/// in order. Text and a resource's text are text; a link is one line of
/// text; an image and audio are `data:` URLs, an image's under the type
/// its bytes are, audio's under the type it names.
pub fn input(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text_item(&text.text)),
            ContentBlock::ResourceLink(resource) => Some(text_item(&format!("{} <{}>", resource.name, resource.uri))),
            ContentBlock::Image(image) => Some(image_item(&image.data)),
            ContentBlock::Audio(audio) => Some(url_item("audio", &audio.mime_type.to_ascii_lowercase(), &audio.data)),
            ContentBlock::Resource(embedded) => match &embedded.resource {
                ResourceContents::TextResourceContents { text, .. } => Some(text_item(text)),
                ResourceContents::BlobResourceContents { blob, mime_type: Some(mime), .. } if mime.to_ascii_lowercase().starts_with("audio/") => {
                    Some(url_item("audio", &mime.to_ascii_lowercase(), blob))
                }
                ResourceContents::BlobResourceContents { blob, .. } => Some(image_item(blob)),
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

/// One image item, under the type its bytes are.
fn image_item(base64: &str) -> Value {
    url_item("image", sniffed(base64).unwrap_or("image/png"), base64)
}

/// One image or audio item, by its `data:` URL.
fn url_item(kind: &str, mime: &str, base64: &str) -> Value {
    json!({ "type": kind, "url": format!("data:{mime};base64,{base64}") })
}
