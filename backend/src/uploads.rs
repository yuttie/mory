//! A file sent through MCP, which carries it as base64 in a tool call's arguments: what `upload_file`
//! decodes, and what it refuses before the file is committed as the web app's upload commits one.
//!
//! The bytes reach the tool through a model, which writes them out character by character, so the
//! likely faults are a payload cut short and one whose characters went wrong on the way. Neither
//! shows in a commit: the file is there, under its name, and only fails to draw. So a file of a
//! kind whose shape can be checked is checked here, and refused rather than stored broken. The web
//! app's upload sends the file's own bytes and is not checked this way.

use base64::Engine;

/// The most `upload_file` takes, decoded. Far more than a tool call carries in practice: the
/// limit is there so that a mistake is refused as one, not to say what is reasonable to send.
pub const MAX_BYTES: usize = 1024 * 1024;

/// The bytes `text` holds in base64, padded or not, with any white space in it left out.
pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    let compact: String = text.chars().filter(|character| !character.is_ascii_whitespace()).collect();
    if compact.is_empty() {
        return Err("The content is empty.".to_owned());
    }
    // Before decoding, so that a payload far over the limit is not held twice.
    if compact.len() / 4 * 3 > MAX_BYTES + 3 {
        return Err(format!("The file is over the {} KiB this tool takes.", MAX_BYTES / 1024));
    }
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    let bytes = engine
        .decode(compact)
        .map_err(|error| format!("The content is not base64 (RFC 4648, the standard alphabet): {error}."))?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("The file is over the {} KiB this tool takes.", MAX_BYTES / 1024));
    }
    Ok(bytes)
}

/// Why `upload_file` does not put a file at `path`, if it does not: the places whose files are
/// read as notes, tasks, events or settings each have the tool that checks what it writes there.
pub fn misplaced(path: &str) -> Option<String> {
    // A note is what the listing types as Markdown, which is what the web app's note tree takes
    // for one: `.markdown` as well as `.md`, in any case.
    if crate::guess_mime_from_path(path) == "text/markdown" {
        return Some(format!(
            "{path:?} is a note. Write one with create_note, or create_task for a task, which take \
             its text as it is.",
        ));
    }
    let reserved = [crate::tasks::TASKS_DIR, ".events/", ".mory/"];
    reserved.iter().find(|directory| path.starts_with(**directory)).map(|directory| {
        format!(
            "{path:?} is under {directory}, which holds what mory itself reads. Put the file \
             beside the notes instead, and link it from the note it belongs to.",
        )
    })
}

/// How a note names the file at `path`, wherever the note is: from the root, as GitHub and the web
/// app's `linkedFile` read a link, with each character percent-encoded that would end the link or
/// change what it names. A space ends one, `#` and `?` start what follows the path, `%` starts an
/// escape, `&` an entity, and a parenthesis or bracket can close the destination. Letters in any
/// script are left as written, which every reader takes, so a link stays legible in the note.
pub fn link_of(path: &str) -> String {
    let mut link = String::with_capacity(path.len() + 1);
    link.push('/');
    for character in path.chars() {
        let kept = character.is_ascii_alphanumeric()
            || "/-._~!$'*+,;=:@".contains(character)
            || !(character.is_ascii() || character.is_control());
        if kept {
            link.push(character);
            continue;
        }
        let mut bytes = [0; 4];
        for byte in character.encode_utf8(&mut bytes).bytes() {
            link.push_str(&format!("%{byte:02X}"));
        }
    }
    link
}

/// Whether `bytes` are a whole file of the kind `name` says, for the kinds whose shape says so.
/// A kind not known here is not checked.
pub fn check(name: &str, bytes: &[u8]) -> Result<(), String> {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    let fault = match extension.as_deref() {
        Some("png") => png_fault(bytes),
        Some("jpg" | "jpeg") => {
            (!bytes.starts_with(&[0xff, 0xd8]) || !bytes.ends_with(&[0xff, 0xd9])).then_some("it does not begin and end as a JPEG does")
        },
        Some("gif") => {
            (!(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) || bytes.last() != Some(&0x3b))
                .then_some("it does not begin and end as a GIF does")
        },
        Some("webp") => {
            let sized = bytes.len() >= 12
                && &bytes[..4] == b"RIFF"
                && &bytes[8..12] == b"WEBP"
                && u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize + 8 == bytes.len();
            (!sized).then_some("it is not as long as its WebP header says")
        },
        Some("pdf") => {
            let tail = &bytes[bytes.len().saturating_sub(1024)..];
            (!bytes.starts_with(b"%PDF-") || !tail.windows(5).any(|window| window == b"%%EOF"))
                .then_some("it does not begin and end as a PDF does")
        },
        _ => None,
    };
    match fault {
        Some(fault) => Err(format!(
            "The bytes are not a whole {} file: {fault}. A base64 payload is easily cut short or \
             altered on its way through a tool call, so nothing was written.",
            extension.unwrap_or_default().to_uppercase(),
        )),
        None => Ok(()),
    }
}

/// What is wrong with `bytes` as a PNG: every chunk carries a checksum of its own, so one altered
/// character anywhere in the payload is found, as a payload cut short is.
fn png_fault(bytes: &[u8]) -> Option<&'static str> {
    let Some(mut rest) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return Some("it does not begin as a PNG does");
    };
    loop {
        if rest.len() < 12 {
            return Some("it ends before its last chunk does");
        }
        let length = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let Some(end) = length.checked_add(12).filter(|end| *end <= rest.len()) else {
            return Some("it ends before a chunk does");
        };
        let stored = u32::from_be_bytes([rest[end - 4], rest[end - 3], rest[end - 2], rest[end - 1]]);
        if crc32(&rest[4..end - 4]) != stored {
            return Some("a chunk does not match its checksum");
        }
        let last = &rest[4..8] == b"IEND";
        rest = &rest[end..];
        if last {
            return (!rest.is_empty()).then_some("something follows its last chunk");
        }
    }
}

/// The CRC-32 a PNG chunk carries (ISO 3309), bit by bit: the files this checks are small.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1x1 PNG, as `convert xc:white` writes one.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";

    #[test]
    fn base64_is_read_padded_or_not_and_across_lines() {
        assert_eq!(decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode("aGVsbG8").unwrap(), b"hello");
        assert_eq!(decode("aGVs\n  bG8=\n").unwrap(), b"hello");
        assert_eq!(decode(" \n"), Err("The content is empty.".to_owned()));
        assert!(decode("aGVsbG8*").unwrap_err().starts_with("The content is not base64"));
        // The URL-safe alphabet is another encoding, and is said to be rather than guessed at.
        assert!(decode("_-8=").is_err());
    }

    #[test]
    fn a_file_over_the_limit_is_refused() {
        let engine = base64::engine::general_purpose::STANDARD;
        assert_eq!(decode(&engine.encode(vec![0u8; MAX_BYTES])).unwrap().len(), MAX_BYTES);
        let over = decode(&engine.encode(vec![0u8; MAX_BYTES + 1])).unwrap_err();
        assert_eq!(over, "The file is over the 1024 KiB this tool takes.");
        assert_eq!(decode(&"A".repeat(4 * MAX_BYTES)), Err(over));
    }

    #[test]
    fn a_file_goes_beside_the_notes_and_is_no_note() {
        assert_eq!(misplaced("plot.png"), None);
        assert_eq!(misplaced("papers/2026/plot.png"), None);
        assert_eq!(misplaced(".attachments/plot.png"), None);
        assert!(misplaced("ideas.md").unwrap().contains("create_note"));
        assert!(misplaced("ideas.MD").is_some());
        // The listing types these as Markdown too, and the web app's note tree takes them for
        // notes, reading their frontmatter, `created_at` included, as it reads a `.md` file's.
        assert!(misplaced("ideas.markdown").unwrap().contains("create_note"));
        assert!(misplaced("ideas.Markdown").is_some());
        // Its own type, which the note tree does not take for a note.
        assert_eq!(misplaced("ideas.mkd"), None);
        assert!(misplaced(".tasks/00000001-0000-4000-8000-000000000000/plot.png").unwrap().contains("under .tasks/"));
        assert!(misplaced(".events/plot.png").is_some());
        assert!(misplaced(".mory/calendars.yaml").is_some());
    }

    /// As a note writes the link, and as `linkedFile` in `frontend/src/note-links.ts` reads it
    /// back: percent-decoded, and split at the first `#` or `?`.
    #[test]
    fn a_link_names_the_file_whatever_its_name_holds() {
        assert_eq!(link_of("figures/plot.png"), "/figures/plot.png");
        // A space ends a link's destination, so `![Plot](/my plot.png)` is no image at all.
        assert_eq!(link_of("figures/my plot.png"), "/figures/my%20plot.png");
        // Unencoded, these would name `a` with `#1.png` after it, and `b` with `?.png`.
        assert_eq!(link_of("a#1.png"), "/a%231.png");
        assert_eq!(link_of("b?.png"), "/b%3F.png");
        // A `%` the reader would take for an escape, a parenthesis or bracket that would close
        // the destination, and `&`, which begins an entity there.
        assert_eq!(link_of("50%20off.png"), "/50%2520off.png");
        assert_eq!(link_of("a(.png"), "/a%28.png");
        assert_eq!(link_of("a<b>.png"), "/a%3Cb%3E.png");
        assert_eq!(link_of("R&D.pdf"), "/R%26D.pdf");
        // A name in another script is kept as written, which every reader takes.
        assert_eq!(link_of("図/プロット 1.png"), "/図/プロット%201.png");
    }

    #[test]
    fn the_checksum_of_a_png_chunk_is_the_standard_one() {
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn a_png_is_taken_only_whole_and_unaltered() {
        let png = decode(PNG).unwrap();
        assert_eq!(check("dot.png", &png), Ok(()));
        assert_eq!(check("DOT.PNG", &png), Ok(()));
        let refused = |bytes: &[u8]| check("dot.png", bytes).unwrap_err();
        // Cut short, as a payload a model stopped writing is.
        assert!(refused(&png[..png.len() - 5]).contains("ends before"));
        assert!(refused(&png[..40]).contains("ends before"));
        // One byte altered, in the image data.
        let mut altered = png.clone();
        altered[45] ^= 1;
        assert!(refused(&altered).contains("does not match its checksum"));
        let mut followed = png.clone();
        followed.push(0);
        assert!(refused(&followed).contains("something follows"));
        assert!(refused(b"GIF89a;").contains("does not begin as a PNG"));
    }

    #[test]
    fn other_kinds_are_checked_by_how_they_begin_and_end() {
        assert_eq!(check("a.jpg", &[0xff, 0xd8, 0, 0xff, 0xd9]), Ok(()));
        assert!(check("a.jpeg", &[0xff, 0xd8, 0]).is_err());
        assert_eq!(check("a.gif", b"GIF89a\x00;"), Ok(()));
        assert!(check("a.gif", b"GIF89a\x00").is_err());
        assert_eq!(check("a.webp", b"RIFF\x04\x00\x00\x00WEBP"), Ok(()));
        assert!(check("a.webp", b"RIFF\x08\x00\x00\x00WEBP").is_err());
        assert_eq!(check("a.pdf", b"%PDF-1.7\n...\n%%EOF\n"), Ok(()));
        assert!(check("a.pdf", b"%PDF-1.7\n...").is_err());
        // A kind whose shape is not known here is taken as it is.
        assert_eq!(check("a.csv", b"\x00"), Ok(()));
        assert_eq!(check("a", b"\x00"), Ok(()));
        assert!(check("a.png", b"").unwrap_err().starts_with("The bytes are not a whole PNG file"));
    }
}
