//! Slack can read `<…>` in a message as a link or a mention, and `&` as the start of an entity.
//! It asks for `&`, `<` and `>` as entities wherever they are meant as written.

use super::outbound_chunks::split_pieces;
use std::borrow::Cow;

/// For CCCC's own replies, which hold no markup but can repeat what someone typed.
pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Escapes a message and splits it to fit the limit, without cutting an entity in two. Quotes,
/// links that fit and mentions of one user keep working. `<!channel>`, `<!here>` and user groups
/// do not: repeating one must not notify all of its members.
pub(super) fn chunks(text: &str, max_chars: usize) -> Vec<String> {
    split_pieces(pieces(text, max_chars), max_chars, None)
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

/// Splits off the link (`<https://…>`, `<#C1>`) or mention of a user (`<@U1>`) the text starts with.
fn split_link(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix('<')?;
    let end = inner.find(['<', '>', '\n'])?;
    let is_url = ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| end > scheme.len() && inner.starts_with(scheme));
    let is_id = ["@U", "@W", "#C"].iter().any(|kind| {
        inner[..end].strip_prefix(kind).is_some_and(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        })
    });
    ((is_url || is_id) && inner[end..].starts_with('>')).then(|| text.split_at(end + 2))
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
                "<!here> <!subteam^S1> <@User> <@U>",
                "&lt;!here&gt; &lt;!subteam^S1&gt; &lt;@User&gt; &lt;@U&gt;",
            ),
            ("<https://", "&lt;https://"),
        ] {
            assert_eq!(escape(text), escaped);
            assert_eq!(chunks(text, 100), [escaped]);
        }
    }

    #[test]
    fn keeps_links_quotes_and_mentions_of_one_user_in_messages() {
        for (text, sent) in [
            ("<https://example.org|label>", "<https://example.org|label>"),
            ("<http://a.test/?a=1&b=2>", "<http://a.test/?a=1&amp;b=2>"),
            ("<@U012AB3CD> <@W1> <#C1>", "<@U012AB3CD> <@W1> <#C1>"),
            ("> quoted\n>> twice > x", "> quoted\n>> twice &gt; x"),
        ] {
            assert_eq!(chunks(text, 100), [sent]);
        }
    }

    #[test]
    fn splits_by_the_escaped_length_without_cutting_an_entity() {
        assert_eq!(chunks("ab<cd", 4), ["ab", "&lt;", "cd"]);
        assert_eq!(chunks("ab<http://a>c", 10), ["ab", "<http://a>", "c"]);
        let text = "see <http://a|b c> then";
        assert_eq!(chunks(text, 20), ["see <http://a|b c> ", "then"]);
        assert_eq!(chunks(text, 17), ["see ", "<http://a|b c> ", "then"]);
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
