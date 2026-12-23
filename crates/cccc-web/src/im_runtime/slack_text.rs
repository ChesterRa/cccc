//! Slack can read `<…>` in a message as a link or a mention, and `&` as the start of an entity.
//! It asks for `&`, `<` and `>` as entities wherever they are meant as written.

use std::borrow::Cow;

/// For CCCC's own replies, which hold no markup but can repeat what someone typed.
pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Escapes a message and splits it to fit the limit, without cutting an entity in two. Quotes
/// and the links that fit keep working. Mentions do not: repeating one must not notify anyone.
pub(super) fn chunks(text: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut chunk = String::new();
    let mut chars = 0;
    for piece in pieces(text, max_chars) {
        let length = piece.chars().count();
        if chars + length > max_chars && !chunk.is_empty() {
            chunks.push(std::mem::take(&mut chunk));
            chars = 0;
        }
        chunk.push_str(&piece);
        chars += length;
    }
    if !chunk.is_empty() {
        chunks.push(chunk);
    }
    chunks
}

fn pieces(text: &str, max_chars: usize) -> impl Iterator<Item = Cow<'_, str>> {
    let mut rest = text;
    let mut quoting = true;
    std::iter::from_fn(move || {
        let character = rest.chars().next()?;
        if let Some((link, tail)) = split_link(rest)
            && let link = link.replace('&', "&amp;")
            && link.chars().count() <= max_chars
        {
            rest = tail;
            quoting = false;
            return Some(link.into());
        }
        let (piece, tail) = rest.split_at(character.len_utf8());
        rest = tail;
        let quote = quoting && character == '>';
        quoting = quote || character == '\n';
        Some(match character {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' if !quote => "&gt;".into(),
            _ => piece.into(),
        })
    })
}

/// Splits off the `<https://…>` link the text starts with.
fn split_link(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix('<')?;
    let end = inner.find(['<', '>', '\n'])?;
    let is_link = ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| inner[..end].len() > scheme.len() && inner.starts_with(scheme));
    (is_link && inner[end..].starts_with('>')).then(|| text.split_at(end + 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_what_is_meant_as_written() {
        for (text, escaped) in [
            ("if a < b && c > d", "if a &lt; b &amp;&amp; c &gt; d"),
            ("Vec<String>", "Vec&lt;String&gt;"),
            ("typed &lt;", "typed &amp;lt;"),
            (
                "<!here> <#C1> <@U1>",
                "&lt;!here&gt; &lt;#C1&gt; &lt;@U1&gt;",
            ),
            ("<https://", "&lt;https://"),
        ] {
            assert_eq!(escape(text), escaped);
            assert_eq!(chunks(text, 100), [escaped]);
        }
    }

    #[test]
    fn keeps_links_and_quotes_in_messages() {
        for (text, sent) in [
            ("<https://example.org|label>", "<https://example.org|label>"),
            ("<http://a.test/?a=1&b=2>", "<http://a.test/?a=1&amp;b=2>"),
            ("> quoted\n>> twice > x", "> quoted\n>> twice &gt; x"),
        ] {
            assert_eq!(chunks(text, 100), [sent]);
        }
    }

    #[test]
    fn splits_by_the_escaped_length_without_cutting_an_entity() {
        assert_eq!(chunks("ab<cd", 4), ["ab", "&lt;", "cd"]);
        assert_eq!(chunks("ab<http://a>c", 10), ["ab", "<http://a>", "c"]);
        let long = format!("x <https://example.org/?{}b=1>", "a=&".repeat(600));
        let short = "你<&🙂 <https://example.org>\n".repeat(400);
        for text in [short, long] {
            let split = chunks(&text, 4_000);
            assert!(split.iter().all(|chunk| chunk.chars().count() <= 4_000));
            let shown = split.concat().replace("&lt;", "<").replace("&gt;", ">");
            assert_eq!(shown.replace("&amp;", "&"), text);
        }
        assert!(chunks("", 10).is_empty());
    }
}
