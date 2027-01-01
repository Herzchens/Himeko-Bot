//! Pictures for a model that can see: files, and a still of what moves.

use std::io::Cursor;
use std::time::Duration;

use base64::Engine as _;
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder as _, DynamicImage, ImageDecoder as _, ImageFormat, Limits};
use serenity::all::{Attachment, Context, Message, StickerFormatType};

use crate::app::App;
use himeko_core::reaction;

const LARGEST: usize = 4 * 1024 * 1024;
const MOST: usize = 2;
/// The first frame of a GIF is often empty or fades in.
const FRAME: usize = 8;
const STILL: u32 = 512;

fn address(kind: &str, bytes: &[u8]) -> String {
    format!(
        "data:{kind};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// Decides by what is in it, not by what it is called.
fn kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        _ => None,
    }
}

/// One frame of a GIF as a small PNG.
fn still(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    decoder.set_limits(limits).ok()?;
    let frame = decoder
        .into_frames()
        .map_while(Result::ok)
        .take(FRAME)
        .last()?;
    let picture = DynamicImage::ImageRgba8(frame.into_buffer());
    let picture = if picture.width().max(picture.height()) > STILL {
        picture.thumbnail(STILL, STILL)
    } else {
        picture
    };
    let mut png = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(png)
}

async fn load(app: &App, url: &str) -> Option<String> {
    let bytes = match crate::web::attachment(&app.web, url, LARGEST).await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::debug!(%error, "cannot load a picture");
            return None;
        }
    };
    match kind(&bytes)? {
        "image/gif" => {
            let png = tokio::task::spawn_blocking(move || still(&bytes))
                .await
                .ok()??;
            Some(address("image/png", &png))
        }
        kind => Some(address(kind, &bytes)),
    }
}

/// Pictures somebody attached, as the model wants them.
pub async fn pictures(app: &App, attachments: &[Attachment]) -> Vec<String> {
    let mut pictures = Vec::new();
    for file in attachments {
        let kind = file
            .content_type
            .as_deref()
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default();
        if pictures.len() < MOST
            && matches!(
                kind,
                "image/png" | "image/jpeg" | "image/webp" | "image/gif"
            )
        {
            pictures.extend(load(app, &file.url).await);
        }
    }
    pictures
}

/// Whether the message has a picture that was sent to be looked at, rather
/// than a reaction.
pub fn shows_something(message: &Message) -> bool {
    message.attachments.iter().any(|file| {
        file.content_type
            .as_deref()
            .is_some_and(|kind| kind.starts_with("image/") && kind != "image/gif")
    })
}

/// Everything in a message that can be seen: files first, then the sticker, the
/// emoji or the GIF of a link.
pub async fn at(app: &App, context: &Context, message: &Message) -> Vec<String> {
    let files = pictures(app, &message.attachments).await;
    if !files.is_empty() {
        return files;
    }
    if let Some(sticker) = message.sticker_items.first() {
        let url = match sticker.format_type {
            StickerFormatType::Png | StickerFormatType::Apng => {
                format!("https://cdn.discordapp.com/stickers/{}.png", sticker.id)
            }
            StickerFormatType::Gif => {
                format!("https://media.discordapp.net/stickers/{}.gif", sticker.id)
            }
            // Drawn by the client; there is no picture.
            _ => return Vec::new(),
        };
        return load(app, &url).await.into_iter().collect();
    }
    if let Some(id) = reaction::first_emoji(&message.content) {
        let url = format!("https://cdn.discordapp.com/emojis/{id}.webp?size=128&animated=false");
        return load(app, &url).await.into_iter().collect();
    }
    if !reaction::has_gif_link(&message.content) {
        return Vec::new();
    }
    let preview = |message: &Message| {
        message
            .embeds
            .iter()
            .find_map(|embed| embed.thumbnail.as_ref()?.proxy_url.clone())
    };
    let mut url = preview(message);
    if url.is_none() {
        // Discord looks the link up after the message is there.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        url = context
            .http
            .get_message(message.channel_id, message.id)
            .await
            .ok()
            .and_then(|message| preview(&message));
    }
    match url {
        Some(url) => load(app, &url).await.into_iter().collect(),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Frame, Rgba, RgbaImage};

    fn gif(frames: u8, size: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = GifEncoder::new(&mut bytes);
        for at in 0..frames {
            let picture = RgbaImage::from_pixel(size, size, Rgba([at * 20, 0, 0, 255]));
            encoder.encode_frame(Frame::new(picture)).unwrap();
        }
        drop(encoder);
        bytes
    }

    #[test]
    fn a_gif_becomes_one_small_picture() {
        for (frames, size) in [(1, 20), (3, 20), (12, 900)] {
            let png = still(&gif(frames, size)).unwrap();
            assert_eq!(kind(&png), Some("image/png"));
            let picture = image::load_from_memory(&png).unwrap();
            assert!(picture.width() == size.min(STILL), "{}", picture.width());
        }
        let shown = image::load_from_memory(&still(&gif(12, 20)).unwrap()).unwrap();
        assert!(shown.to_rgb8().get_pixel(5, 5)[0] > 100, "a later frame");
    }

    #[test]
    fn broken_files_are_no_pictures() {
        let whole = gif(3, 20);
        for bytes in [&b"GIF89a"[..], &whole[..15], b"", b"<html>"] {
            assert!(still(bytes).is_none());
        }
        assert_eq!(kind(b"<svg/>"), None);
    }
}
