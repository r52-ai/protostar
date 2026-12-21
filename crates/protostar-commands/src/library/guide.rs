// SPDX-License-Identifier: MIT OR Apache-2.0
//! The guide of a lesson file: a small part of markdown with a fixed shape.
//! Written from the creator's fields, and read back into them.

use super::package::{Trouble, builtins, is_node_name, is_picture_name};
use crate::lessons::Plan;

/// A guide's parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guide {
    pub title: String,
    /// What stands before the ideas.
    pub intro: String,
    pub ideas: Vec<Idea>,
    pub task: String,
    /// What the same thing is called in other apps; may be empty.
    pub others: String,
    /// The questions to think about.
    pub question: String,
}

/// One idea: a page of the Learn column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Idea {
    pub title: String,
    pub text: String,
    pub pictures: Vec<Shown>,
}

/// A picture as the guide shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub file: String,
    pub caption: String,
}

/// The parts, in the order they come.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Part {
    Title,
    Ideas,
    Try,
    Others,
    Check,
}

const SHAPE: &str = "After its title a guide has The ideas {#ideas} with a ### for each, Try it {#try}, \
                     In other apps {#aka} if it likes, and Check yourself {#check}.";

/// Reads a guide.
///
/// # Errors
/// What of it a lesson can't have, or lacks, by line.
pub fn read(markdown: &str) -> Result<Guide, Vec<Trouble>> {
    let mut found = Vec::new();
    let mut g = Guide::default();
    let mut part = None;
    let mut seen: Vec<Part> = Vec::new();
    let mut anchors: Vec<&str> = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    for (i, line) in markdown.lines().enumerate() {
        let mut say = |text: &str, hint: Option<&str>| {
            found.push(Trouble::new(format!("guide, line {}", i + 1), text, hint));
        };
        if !line.starts_with('#') {
            if let Some((caption, file)) = picture(line) {
                match g.ideas.last_mut().filter(|_| part == Some(Part::Ideas)) {
                    Some(idea) if is_picture_name(file) && refused(caption).is_none() => {
                        idea.pictures.push(Shown { file: file.to_owned(), caption: caption.to_owned() });
                    }
                    Some(_) => say("A picture's name is like before.jpg, with no folder or address.", None),
                    None => say("Pictures go in an idea.", None),
                }
                continue;
            }
            if let Some(why) = refused(line) {
                say(why, Some("A lesson shows plain words, lists, **strong** words and `names`."));
            }
            body.push(line);
            continue;
        }
        keep(&mut g, part, &mut body);
        let level = line.chars().take_while(|c| *c == '#').count();
        let Some(words) = line[level..].strip_prefix(' ').map(str::trim).filter(|w| !w.is_empty()) else {
            say("A heading has a space and words after its #.", None);
            continue;
        };
        let (words, anchor) = match words.split_once(" {#") {
            Some((w, a)) => (w.trim(), a.strip_suffix('}')),
            None => (words, None),
        };
        if let Some(a) = anchor {
            let letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            if !(1..=40).contains(&a.len()) || !a.chars().all(letter) || anchors.contains(&a) {
                say("A heading's {#name} is small letters, digits and -, and used once.", None);
            }
            anchors.push(a);
        }
        if let Some(why) = refused(words) {
            say(why, None);
        }
        let at = match (level, anchor) {
            (1, _) => Part::Title,
            (2, Some("ideas")) => Part::Ideas,
            (2, Some("try")) => Part::Try,
            (2, Some("aka")) => Part::Others,
            (2, Some("check")) => Part::Check,
            (3, _) if part == Some(Part::Ideas) => {
                g.ideas.push(Idea { title: words.to_owned(), ..Idea::default() });
                continue;
            }
            _ => {
                say("A lesson has no such heading.", Some(SHAPE));
                continue;
            }
        };
        if seen.last().is_some_and(|s| *s >= at) {
            say("This heading is there twice, or out of order.", Some(SHAPE));
        }
        if at == Part::Title {
            words.clone_into(&mut g.title);
        }
        seen.push(at);
        part = Some(at);
    }
    keep(&mut g, part, &mut body);
    let mut lacks = |what: &str| found.push(Trouble::new("guide", what, None));
    for (p, what) in [
        (Part::Title, "It has no title: a first line beginning with #."),
        (Part::Ideas, "It has no ideas: ## The ideas {#ideas}."),
        (Part::Try, "It has no task: ## Try it {#try}."),
        (Part::Check, "It has no question: ## Check yourself {#check}."),
    ] {
        if !seen.contains(&p) {
            lacks(what);
        }
    }
    if seen.contains(&Part::Ideas) && g.ideas.is_empty() {
        lacks("It explains no idea: a ### heading and some words.");
    }
    if let Some(i) = g.ideas.iter().find(|i| i.text.is_empty()) {
        lacks(&format!("The idea {:?} says nothing.", i.title));
    }
    if seen.contains(&Part::Check) && g.question.is_empty() {
        lacks("Check yourself asks nothing.");
    }
    if g.ideas.len() > 12 {
        lacks("It has more than 12 ideas.");
    }
    if found.is_empty() { Ok(g) } else { Err(found) }
}

/// Gives the lines since the last heading to what they belong to.
fn keep(g: &mut Guide, part: Option<Part>, body: &mut Vec<&str>) {
    let text = body.join("\n").trim().to_owned();
    body.clear();
    let to = match part {
        Some(Part::Title) => &mut g.intro,
        Some(Part::Ideas) => match g.ideas.last_mut() {
            Some(i) => &mut i.text,
            None => return,
        },
        Some(Part::Try) => &mut g.task,
        Some(Part::Others) => &mut g.others,
        Some(Part::Check) => &mut g.question,
        None => return,
    };
    *to = text;
}

/// A line that is a picture: its caption and file.
fn picture(line: &str) -> Option<(&str, &str)> {
    let (caption, file) = line.trim().strip_prefix("![")?.split_once("](")?;
    let file = file.strip_suffix(')')?;
    let odd = |s: &str| s.contains(['[', ']', '(', ')']);
    (!odd(caption) && !odd(file)).then_some((caption, file))
}

/// Why a lesson can't show a line of words.
pub(crate) fn refused(line: &str) -> Option<&'static str> {
    let tag = line
        .match_indices('<')
        .any(|(i, _)| line[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')));
    let t = line.trim_start();
    if tag {
        Some("A lesson can't hold HTML.")
    } else if line.contains("](") || line.contains("://") {
        Some("A lesson can't hold links.")
    } else if t.starts_with("```") || t.starts_with("~~~") {
        Some("A lesson can't hold blocks of code.")
    } else if t.starts_with('|') {
        Some("A lesson can't hold tables.")
    } else if t.starts_with('>') {
        Some("A lesson can't hold quotations.")
    } else if line.len() - t.len() > 12 {
        Some("This line is set in too far.")
    } else {
        None
    }
}

impl Guide {
    /// The guide as a lesson file holds it.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = vec![format!("# {}", self.title.trim())];
        let mut add = |s: &str| {
            if !s.trim().is_empty() {
                out.push(s.trim().to_owned());
            }
        };
        add(&self.intro);
        add("## The ideas {#ideas}");
        for (i, idea) in self.ideas.iter().enumerate() {
            add(&format!("### {} {{#idea-{}}}", idea.title.trim(), i + 1));
            add(&idea.text);
            add(&idea.pictures.iter().map(|p| format!("![{}]({})", p.caption, p.file)).collect::<Vec<_>>().join("\n"));
        }
        add("## Try it {#try}");
        add(&self.task);
        if !self.others.trim().is_empty() {
            add("## In other apps {#aka}");
            add(&self.others);
        }
        add("## Check yourself {#check}");
        add(&self.question);
        out.join("\n\n") + "\n"
    }
}

/// The words in backticks that look like a node's name and name none, in
/// the guide and the hints: often a node that was renamed.
pub(crate) fn unknown_names(markdown: &str, plan: &Plan, nodes: &[&str]) -> Vec<Trouble> {
    let labels: Vec<&str> = builtins().latest_all().map(|m| m.label.as_str()).collect();
    let hints = plan.hints.iter().enumerate().map(|(i, h)| (format!("plan.hints[{i}]"), h.as_str()));
    let mut out: Vec<Trouble> = Vec::new();
    for (at, text) in std::iter::once(("guide".to_owned(), markdown)).chain(hints) {
        for code in text.split('`').skip(1).step_by(2) {
            let name = is_node_name(code) && code.starts_with(char::is_uppercase);
            if name && !nodes.contains(&code) && !labels.contains(&code) {
                let t = Trouble::new(at.clone(), format!("It speaks of {code}, which the comp doesn't have."), None);
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide() -> Guide {
        Guide {
            title: "A title".into(),
            intro: "What it is for.".into(),
            ideas: vec![Idea {
                title: "One".into(),
                text: "Some **strong** words.\n\n- a list\n- of two".into(),
                pictures: vec![Shown { file: "before.jpg".into(), caption: "Before".into() }],
            }],
            task: "Do `This`.".into(),
            others: String::new(),
            question: "Why?".into(),
        }
    }

    #[test]
    fn a_guide_is_read_back_as_it_was_written() {
        let mut g = guide();
        assert_eq!(read(&g.markdown()).unwrap(), g);
        g.others = "Nuke: Glow".into();
        g.ideas.push(Idea { title: "Two".into(), text: "1 < 2 and 3 > 2.".into(), pictures: Vec::new() });
        assert_eq!(read(&g.markdown()).unwrap(), g);
    }

    #[test]
    fn what_a_lesson_cant_show_is_named_by_its_line() {
        let why = |from: &str, to: &str| {
            let text = guide().markdown();
            assert!(text.contains(from));
            let found = read(&text.replace(from, to)).unwrap_err();
            found.into_iter().map(|t| format!("{}: {}", t.at, t.text)).collect::<Vec<_>>().join("\n")
        };
        assert!(why("Some", "<script>x</script>").starts_with("guide, line 9: A lesson can't hold HTML"));
        assert!(why("Some", "[a](https://x.y)").contains("links"));
        assert!(why("Some", "see https://x.y").contains("links"));
        assert!(why("before.jpg", "../x.jpg").contains("no folder"));
        assert!(why("before.jpg", "https://x.y/a.jpg").contains("no folder"));
        assert!(why("## Try it {#try}", "## For developers {#dev}").contains("no such heading"));
        assert!(why("Why?", "").contains("asks nothing"));
        assert!(why("### One {#idea-1}", "").contains("no idea"));
        assert!(why("## Try it {#try}", "## Try it {#try}\n\nx\n\n## Try it {#try}").contains("twice"));
    }
}
