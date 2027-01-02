//! `fathommodem manual`: the project's own pages, held in the program, so
//! that they can be read and searched without a network.

/// Name on the page, and the page.
const PAGES: [(&str, &str); 5] = [
    ("FathomModem", include_str!("../../../README.md")),
    ("KISS port", include_str!("../../../docs/kiss.md")),
    (
        "On-air format",
        include_str!("../../../docs/on-air-format.md"),
    ),
    ("Waveform", include_str!("../../../docs/waveform.md")),
    (
        "On-air format, draft of version 4",
        include_str!("../../../docs/on-air-format-v4.md"),
    ),
];

struct Section {
    page: &'static str,
    title: &'static str,
    text: &'static str,
}

/// Every heading of the pages with what is under it, up to the next heading.
fn sections() -> Vec<Section> {
    let mut out = Vec::new();
    for (page, text) in PAGES {
        let mut code = false;
        let mut starts = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            if line.trim_start().starts_with("```") {
                code = !code;
            }
            if !code && line.starts_with('#') {
                starts.push((at, at + line.len()));
            }
            at += line.len();
        }
        for (n, (from, body)) in starts.iter().enumerate() {
            let end = starts.get(n + 1).map_or(text.len(), |next| next.0);
            let title = text[*from..*body].trim_start_matches('#').trim();
            // The first page begins with a picture.
            let title = if title.starts_with('<') { page } else { title };
            let text = text[*body..end].trim();
            if !text.is_empty() {
                out.push(Section { page, title, text });
            }
        }
    }
    out
}

/// What to print for `words`: the list of topics, one topic, or the places
/// where every word is found.
///
/// # Errors
///
/// Nothing in the manual has all the words.
pub fn answer(words: &[String]) -> Result<String, String> {
    let all = sections();
    let words: Vec<String> = words
        .iter()
        .flat_map(|w| w.split_whitespace())
        .map(str::to_lowercase)
        .collect();
    let whole = |s: &Section| format!("{}: {}\n\n{}\n", s.page, s.title, s.text);
    if words.is_empty() {
        let mut out = String::from("Topics. Read one with `fathommodem manual NUMBER`, or search with `fathommodem manual WORD...`.\n");
        let mut page = "";
        for (n, s) in all.iter().enumerate() {
            if s.page != page {
                page = s.page;
                out += &format!("\n{page}\n");
            }
            out += &format!("{:4}  {}\n", n + 1, s.title);
        }
        return Ok(out);
    }
    if let [word] = &words[..] {
        if let Some(s) = word
            .parse::<usize>()
            .ok()
            .and_then(|n| all.get(n.wrapping_sub(1)))
        {
            return Ok(whole(s));
        }
    }
    let has = |s: &Section| {
        let text = format!("{} {}", s.title, s.text).to_lowercase();
        words.iter().all(|w| text.contains(w.as_str()))
    };
    let found: Vec<(usize, &Section)> = all.iter().enumerate().filter(|(_, s)| has(s)).collect();
    match &found[..] {
        [] => Err(format!("nothing in the manual has \"{}\"", words.join(" "))),
        [(_, only)] => Ok(whole(only)),
        many => {
            let mut out = format!(
                "{} topics have \"{}\". Read one with `fathommodem manual NUMBER`.\n\n",
                many.len(),
                words.join(" ")
            );
            for (n, s) in many {
                out += &format!("{:4}  {}: {}\n", n + 1, s.page, s.title);
                if let Some(line) = excerpt(s.text, &words) {
                    out += &format!("      {line}\n");
                }
            }
            Ok(out)
        }
    }
}

/// The first place with one of the words, about a line of it.
fn excerpt(text: &str, words: &[String]) -> Option<String> {
    let line = text
        .lines()
        .find(|l| words.iter().any(|w| l.to_lowercase().contains(w.as_str())))?;
    let chars: Vec<char> = line.trim().chars().collect();
    let lower: String = chars.iter().map(char::to_ascii_lowercase).collect();
    let at = words.iter().find_map(|w| lower.find(w.as_str()))?;
    let at = lower[..at].chars().count();
    let from = at.saturating_sub(30);
    let part: String = chars[from..].iter().take(90).collect();
    let dots = |yes: bool| if yes { "…" } else { "" };
    Some(format!(
        "{}{}{}",
        dots(from > 0),
        part.trim(),
        dots(chars.len() - from > 90)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(words: &[&str]) -> Result<String, String> {
        answer(&words.iter().map(ToString::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn every_topic_is_listed_and_can_be_read() {
        let list = ask(&[]).unwrap();
        for (n, s) in sections().iter().enumerate() {
            assert!(list.contains(s.title), "{}", s.title);
            assert!(ask(&[&(n + 1).to_string()]).unwrap().contains(s.text));
        }
        assert!(list.contains("Radio") && !list.contains("<h1>"));
    }

    #[test]
    fn a_search_needs_every_word_in_any_case() {
        let found = ask(&["KISS", "port"]).unwrap();
        assert!(found.contains("topics have") && found.contains("KISS port"));
        assert!(ask(&["kiss xyzzy"]).unwrap_err().contains("kiss xyzzy"));
        // A number that is no topic is searched for.
        assert!(ask(&["2300"]).unwrap().contains("2300"));
    }
}
