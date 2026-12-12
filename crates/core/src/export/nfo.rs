//! The Kodi movie `.nfo` that Plex's NFO agent reads (FR-E6).
//!
//! Plex reads an mp4's embedded tags only when it first adds the item, and never reads
//! `info.json`, so the title, date and description travel in this file too. Its shape matches
//! the one written for the operator's other downloads.

use super::naming::JstTime;
use std::fmt::Write as _;

/// Seconds in a minute, for `runtime`.
const SECONDS_PER_MINUTE: f64 = 60.0;
/// `uniqueid`'s `type`.
const UNIQUE_ID_TYPE: &str = "dalsegno";

/// What an export's `.nfo` is built from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NfoParts<'a> {
    /// The `title` tag: the name without its year.
    pub title: &'a str,
    /// The `description` tag.
    pub description: &'a str,
    /// The `artist` tag.
    pub artist: &'a str,
    /// The moment the name refers to, in Unix seconds.
    pub named_at: i64,
    /// The exported length, in seconds.
    pub duration: f64,
    /// The stream's video ID.
    pub video_id: &'a str,
    /// The first fragment of the cut.
    pub sq_first: u64,
}

/// Renders the `.nfo`. Empty values are left out.
pub fn render_nfo(parts: &NfoParts<'_>) -> String {
    let time = JstTime::from_unix(parts.named_at);
    let date = format!("{:04}-{:02}-{:02}", time.year, time.month, time.day);
    let title = parts.title.trim();
    let elements = [
        ("title", title.to_string()),
        ("sorttitle", format!("{date} {title}")),
        ("premiered", date.clone()),
        ("year", time.year.to_string()),
        ("plot", parts.description.trim().to_string()),
        ("director", parts.artist.trim().to_string()),
        ("runtime", runtime_minutes(parts.duration).to_string()),
    ];
    let mut body = String::new();
    for (tag, value) in elements.iter().filter(|(_, value)| !value.is_empty()) {
        let _ = writeln!(body, "  <{tag}>{}</{tag}>", escape(value));
    }
    let _ = writeln!(
        body,
        "  <uniqueid type=\"{UNIQUE_ID_TYPE}\" default=\"true\">{}-{}</uniqueid>",
        escape(parts.video_id),
        parts.sq_first
    );
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<movie>\n{body}</movie>\n"
    )
}

/// Whole minutes, rounded, and at least one.
fn runtime_minutes(seconds: f64) -> u64 {
    let minutes = (seconds / SECONDS_PER_MINUTE).round();
    if minutes.is_finite() && minutes >= 1.0 {
        minutes as u64
    } else {
        1
    }
}

/// Escapes text for an element, and drops what XML 1.0 cannot hold.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| is_xml_char(*c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || !(c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-21 00:30 JST, which is still 2026-11-20 in UTC.
    const NAMED_AT: i64 = 1_795_188_600;

    fn parts() -> NfoParts<'static> {
        NfoParts {
            title: "Example TV 20261121-0030 追加分",
            description: "Only the part added to the loop, 43:05 long.",
            artist: "The Channel",
            named_at: NAMED_AT,
            duration: 2_585.0,
            video_id: "AAAAAAAAAAA",
            sq_first: 12_345,
        }
    }

    #[test]
    fn a_whole_nfo_is_written_in_order() {
        assert_eq!(
            render_nfo(&parts()),
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <movie>\n\
             \x20 <title>Example TV 20261121-0030 追加分</title>\n\
             \x20 <sorttitle>2026-11-21 Example TV 20261121-0030 追加分</sorttitle>\n\
             \x20 <premiered>2026-11-21</premiered>\n\
             \x20 <year>2026</year>\n\
             \x20 <plot>Only the part added to the loop, 43:05 long.</plot>\n\
             \x20 <director>The Channel</director>\n\
             \x20 <runtime>43</runtime>\n\
             \x20 <uniqueid type=\"dalsegno\" default=\"true\">AAAAAAAAAAA-12345</uniqueid>\n\
             </movie>\n"
        );
    }

    #[test]
    fn the_date_is_the_jst_date() {
        let nfo = render_nfo(&parts());

        assert!(nfo.contains("<premiered>2026-11-21</premiered>"), "{nfo}");
    }

    #[test]
    fn text_is_escaped() {
        let nfo = render_nfo(&NfoParts {
            title: "A & B <live>",
            description: "\"quoted\" </plot><evil/>",
            ..parts()
        });

        assert!(
            nfo.contains("<title>A &amp; B &lt;live&gt;</title>"),
            "{nfo}"
        );
        assert!(
            nfo.contains("<plot>&quot;quoted&quot; &lt;/plot&gt;&lt;evil/&gt;</plot>"),
            "{nfo}"
        );
    }

    #[test]
    fn characters_xml_cannot_hold_are_dropped() {
        let nfo = render_nfo(&NfoParts {
            description: "one\u{0}two\u{1b}three\nfour",
            ..parts()
        });

        assert!(nfo.contains("<plot>onetwothree\nfour</plot>"), "{nfo}");
    }

    #[test]
    fn empty_values_are_left_out() {
        let nfo = render_nfo(&NfoParts {
            description: "  ",
            artist: "",
            ..parts()
        });

        assert!(!nfo.contains("<plot>"), "{nfo}");
        assert!(!nfo.contains("<director>"), "{nfo}");
    }

    #[test]
    fn runtime_is_rounded_to_whole_minutes_and_never_zero() {
        assert_eq!(runtime_minutes(89.0), 1);
        assert_eq!(runtime_minutes(90.0), 2);
        assert_eq!(runtime_minutes(6.0), 1);
        assert_eq!(runtime_minutes(f64::NAN), 1);
    }
}
