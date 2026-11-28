//! Member avatars: the initials badge rules and the image check shared by every writer.
use cccc_contracts::{ACTOR_AVATAR_COLORS, ActorAvatarBadge};
use std::fmt;

/// Largest avatar image accepted from any entry.
pub const MAX_AVATAR_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarError {
    /// The badge text is empty, too long, or holds spaces or control characters.
    InvalidInitials,
    /// The colour is not one of the palette's names.
    InvalidColor,
    TooLarge,
    /// The bytes are not a raster image format the Web can show.
    UnsupportedType,
}

impl AvatarError {
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidInitials | Self::InvalidColor => "invalid_args",
            Self::TooLarge => "avatar_too_large",
            Self::UnsupportedType => "avatar_unsupported_type",
        }
    }
}

impl fmt::Display for AvatarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidInitials => "avatar initials must be one or two characters without spaces",
            Self::InvalidColor => "avatar color must be one of the palette colors",
            Self::TooLarge => "avatar images can be at most 2 MiB",
            Self::UnsupportedType => "avatar images must be PNG, JPEG, GIF, WebP, BMP, AVIF or ICO",
        })
    }
}

impl std::error::Error for AvatarError {}

/// The first two visible characters of the title, or of the id when there is no title.
#[must_use]
pub fn derive_initials(title: &str, actor_id: &str) -> String {
    let source = if title.trim().is_empty() {
        actor_id
    } else {
        title
    };
    source
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take(2)
        .collect()
}

/// A palette colour chosen from the id, so the same member keeps it until someone picks one.
#[must_use]
pub fn default_color(actor_id: &str) -> &'static str {
    // FNV-1a: stable across builds and platforms, unlike the standard hasher.
    let hash = actor_id
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    ACTOR_AVATAR_COLORS[(hash % ACTOR_AVATAR_COLORS.len() as u64) as usize]
}

/// Checks a badge someone chose. Lengths count Unicode scalar values, the same unit the Web uses.
pub fn validate_badge(badge: &ActorAvatarBadge) -> Result<ActorAvatarBadge, AvatarError> {
    let text = badge.text.trim();
    let count = text.chars().count();
    if !(1..=2).contains(&count) || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AvatarError::InvalidInitials);
    }
    if !ACTOR_AVATAR_COLORS.contains(&badge.color.as_str()) {
        return Err(AvatarError::InvalidColor);
    }
    Ok(ActorAvatarBadge {
        text: text.to_owned(),
        color: badge.color.clone(),
    })
}

/// A badge from optional choices, filling what was left out from the member's title and id.
pub fn badge_for(
    initials: Option<&str>,
    color: Option<&str>,
    title: &str,
    actor_id: &str,
) -> Result<ActorAvatarBadge, AvatarError> {
    let text = initials
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map_or_else(|| derive_initials(title, actor_id), str::to_owned);
    let color = color
        .map(str::trim)
        .filter(|color| !color.is_empty())
        .unwrap_or_else(|| default_color(actor_id));
    validate_badge(&ActorAvatarBadge {
        text,
        color: color.to_owned(),
    })
}

/// The image type named by the file's first bytes, for the raster formats the Web shows.
#[must_use]
pub fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"avif" | b"avis")
    {
        Some("image/avif")
    } else if bytes.len() >= 6 && bytes[..4] == [0, 0, 1, 0] && bytes[4..6] != [0, 0] {
        Some("image/x-icon")
    } else {
        None
    }
}

/// Size and format check every avatar image passes before it is stored.
pub fn validate_image(bytes: &[u8]) -> Result<&'static str, AvatarError> {
    if bytes.len() > MAX_AVATAR_BYTES {
        return Err(AvatarError::TooLarge);
    }
    detect_image_mime(bytes).ok_or(AvatarError::UnsupportedType)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn badge(text: &str, color: &str) -> ActorAvatarBadge {
        ActorAvatarBadge {
            text: text.into(),
            color: color.into(),
        }
    }

    #[test]
    fn initials_take_two_visible_characters_and_keep_case() {
        assert_eq!(derive_initials("Fe", "iron"), "Fe");
        assert_eq!(derive_initials(" 铁匠 ", "x"), "铁匠");
        assert_eq!(derive_initials("", "claude-1"), "cl");
        assert_eq!(derive_initials("H", "h"), "H");
    }

    #[test]
    fn default_color_is_stable_and_in_the_palette() {
        let color = default_color("claude-1");
        assert_eq!(color, default_color("claude-1"));
        assert!(ACTOR_AVATAR_COLORS.contains(&color));
    }

    #[test]
    fn badges_are_checked() {
        assert_eq!(
            validate_badge(&badge(" Fe ", "amber"))
                .expect("trimmed")
                .text,
            "Fe"
        );
        assert_eq!(
            validate_badge(&badge("铁", "teal")).expect("one CJK").text,
            "铁"
        );
        assert_eq!(
            validate_badge(&badge("", "amber")),
            Err(AvatarError::InvalidInitials)
        );
        assert_eq!(
            validate_badge(&badge("Fee", "amber")),
            Err(AvatarError::InvalidInitials)
        );
        assert_eq!(
            validate_badge(&badge("F e", "amber")),
            Err(AvatarError::InvalidInitials)
        );
        assert_eq!(
            validate_badge(&badge("Fe", "#ff0000")),
            Err(AvatarError::InvalidColor)
        );
    }

    #[test]
    fn badge_for_fills_what_was_left_out() {
        let filled = badge_for(None, None, "Cobalt", "co").expect("filled");
        assert_eq!(filled.text, "Co");
        assert_eq!(filled.color, default_color("co"));
        let chosen = badge_for(Some("Ni"), Some("rose"), "Cobalt", "co").expect("chosen");
        assert_eq!(
            (chosen.text.as_str(), chosen.color.as_str()),
            ("Ni", "rose")
        );
    }

    #[test]
    fn images_are_recognised_by_their_first_bytes() {
        assert_eq!(validate_image(b"\x89PNG\r\n\x1a\nrest"), Ok("image/png"));
        assert_eq!(validate_image(b"\xff\xd8\xff\xe0"), Ok("image/jpeg"));
        assert_eq!(validate_image(b"GIF89a.."), Ok("image/gif"));
        assert_eq!(validate_image(b"RIFF\0\0\0\0WEBPVP8 "), Ok("image/webp"));
        assert_eq!(validate_image(b"\0\0\0\x1cftypavif"), Ok("image/avif"));
        assert_eq!(validate_image(&[0, 0, 1, 0, 1, 0]), Ok("image/x-icon"));
        assert_eq!(
            validate_image(&[0, 0, 1, 0, 0, 0]),
            Err(AvatarError::UnsupportedType)
        );
        assert_eq!(
            validate_image(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
            Err(AvatarError::UnsupportedType)
        );
        assert_eq!(validate_image(b""), Err(AvatarError::UnsupportedType));
        let big = vec![0x89; MAX_AVATAR_BYTES + 1];
        assert_eq!(validate_image(&big), Err(AvatarError::TooLarge));
    }
}
