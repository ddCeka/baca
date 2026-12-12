pub const ITALIC_SENTINEL: char = '\x01';
pub const BOLD_SENTINEL: char = '\x02';

pub fn strip_sentinels(text: &str) -> String {
    text.replace([ITALIC_SENTINEL, BOLD_SENTINEL], "")
}

pub fn process_html_content(content: &str) -> String {
    let mut out = String::with_capacity(content.len() / 2);
    let mut first_paragraph = true;
    let mut in_style_or_head = false;
    let mut last_was_space = true;
    let mut bytes = content.as_bytes();

    while !bytes.is_empty() {
        match bytes[0] {
            b'<' => {
                let Some(end) = bytes.iter().position(|&b| b == b'>') else {
                    break;
                };
                let offset = content.len() - bytes.len();
                let tag_raw = &content[offset + 1..offset + end];
                bytes = &bytes[end + 1..];

                let tag = tag_raw.trim();
                let is_closing = tag.starts_with('/');
                let name_part = tag.trim_start_matches('/').trim_end_matches('/').trim();
                let tag_name = name_part
                    .split(|c: char| c.is_ascii_whitespace() || c == '/')
                    .next()
                    .unwrap_or("");

                if tag_name.eq_ignore_ascii_case("style") || tag_name.eq_ignore_ascii_case("head") {
                    in_style_or_head = !is_closing;
                    continue;
                }
                if in_style_or_head {
                    continue;
                }

                if tag_name.eq_ignore_ascii_case("p") && !is_closing {
                    if !first_paragraph {
                        push_newline(&mut out);
                        out.push_str("    ");
                    }
                    first_paragraph = false;
                    last_was_space = true;
                } else if tag_name.eq_ignore_ascii_case("br")
                    || (tag_name.len() == 2
                        && tag_name.as_bytes()[0].eq_ignore_ascii_case(&b'h')
                        && (b'1'..=b'6').contains(&tag_name.as_bytes()[1]))
                {
                    push_newline(&mut out);
                    last_was_space = true;
                } else if tag_name.eq_ignore_ascii_case("blockquote") {
                    push_newline(&mut out);
                    if !is_closing {
                        out.push_str("    ");
                    }
                    last_was_space = true;
                } else if tag_name.eq_ignore_ascii_case("em") || tag_name.eq_ignore_ascii_case("i")
                {
                    out.push(ITALIC_SENTINEL);
                } else if tag_name.eq_ignore_ascii_case("strong")
                    || tag_name.eq_ignore_ascii_case("b")
                {
                    out.push(BOLD_SENTINEL);
                }
            }
            b'&' if !in_style_or_head => {
                let rest = &content[content.len() - bytes.len()..];
                if let Some(semi) = rest.as_bytes().iter().take(10).position(|&b| b == b';') {
                    let entity = &rest[1..semi];
                    if let Some(decoded) = decode_entity(entity) {
                        if decoded == " " {
                            if !last_was_space && !out.ends_with('\n') {
                                out.push(' ');
                                last_was_space = true;
                            }
                        } else {
                            out.push_str(decoded);
                            last_was_space = false;
                        }
                        bytes = &bytes[semi + 1..];
                        continue;
                    }
                }
                out.push('&');
                last_was_space = false;
                bytes = &bytes[1..];
            }
            b'\n' | b'\r' | b'\t' | b' ' if !in_style_or_head => {
                if !last_was_space && !out.ends_with('\n') {
                    out.push(' ');
                    last_was_space = true;
                }
                bytes = &bytes[1..];
            }
            _ => {
                let rest = &content[content.len() - bytes.len()..];
                let Some(ch) = rest.chars().next() else {
                    break;
                };
                let ch_len = ch.len_utf8();
                if !in_style_or_head && ch != ITALIC_SENTINEL && ch != BOLD_SENTINEL {
                    out.push(ch);
                    last_was_space = false;
                }
                bytes = &bytes[ch_len..];
            }
        }
    }

    let trimmed = out.trim();
    if let Some(stripped) = trimmed.strip_prefix("    ") {
        stripped.to_string()
    } else {
        trimmed.to_string()
    }
}

fn push_newline(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn decode_entity(entity: &str) -> Option<&'static str> {
    match entity {
        "nbsp" | "#160" => Some(" "),
        "amp" | "#38" => Some("&"),
        "lt" | "#60" => Some("<"),
        "gt" | "#62" => Some(">"),
        "quot" | "#34" => Some("\""),
        "apos" | "#39" => Some("'"),
        "mdash" | "#8212" => Some("—"),
        "ndash" | "#8211" => Some("–"),
        "hellip" | "#8230" => Some("..."),
        "ldquo" | "#8220" => Some("\u{201C}"),
        "rdquo" | "#8221" => Some("\u{201D}"),
        "lsquo" | "#8216" => Some("\u{2018}"),
        "rsquo" | "#8217" => Some("\u{2019}"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strips_style_and_decodes_entities() {
        let html = r"<html><head><style>body { color: red; }</style></head>
            <body><p>First &ldquo;quoted&rdquo; &amp; <em>italic</em>.</p>
            <p>Second <strong>bold</strong>&mdash;line.</p></body></html>";

        let out = process_html_content(html);
        assert_eq!(
            out,
            "First \u{201C}quoted\u{201D} & \x01italic\x01.\n    Second \x02bold\x02—line."
        );
        assert_eq!(
            strip_sentinels(&out),
            "First \u{201C}quoted\u{201D} & italic.\n    Second bold—line."
        );
    }
}
