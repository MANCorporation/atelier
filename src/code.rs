//! Writes the Rust lines that belong to a design.
use crate::design::Element;
use crate::elements::{event, rust_type};

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The variable of `let NAME… =` in the line around `at`.
fn variable(code: &str, at: usize) -> Option<&str> {
    let line = code[..at].rfind('\n').map_or(0, |i| i + 1);
    let rest = code[line..at].trim_start().strip_prefix("let ")?.trim_start();
    let rest = rest.strip_prefix("mut ").unwrap_or(rest);
    let name = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
    (!name.is_empty()).then_some(name)
}

/// Where the code for an element is, writing it if it is new: the whole text, and the
/// place for the cursor. `None`: this file does not load the design.
pub fn handler(code: &str, ui: &str, e: &Element) -> Option<(String, usize)> {
    let load = code.find(&format!("include_str!(\"{ui}\")"))?;
    let design = variable(code, load)?;
    let got = code.find(&format!("{design}.get(\"{}\")", e.id));
    let name = got.and_then(|i| variable(code, i)).unwrap_or(&e.id);
    let listen = event(&e.class);
    if let Some((f, _)) = listen {
        if let Some(i) = code.find(&format!("{name}.{f}(")) {
            // Into the first line of the closure.
            let i = code[i..].find('\n').map_or(i, |n| i + n + 1);
            let i = i + code[i..].len() - code[i..].trim_start_matches(' ').len();
            return Some((code.into(), i));
        }
    }
    if let (Some(i), None) = (got, listen) {
        return Some((code.into(), i));
    }
    // Just before the design is handed over, or else after it is loaded.
    let after = load + code[load..].find('\n').map_or(0, |n| n + 1);
    let at = code[load..].find(&format!("{design}.content()")).map(|i| load + i).map_or(after, |i| code[..i].rfind('\n').map_or(0, |n| n + 1));
    let start = code[..load].rfind('\n').map_or(0, |i| i + 1);
    let pad: String = code[start..].chars().take_while(|c| *c == ' ').collect();
    let mut new = String::new();
    if got.is_none() {
        new += &format!("{pad}let {name}: {} = {design}.get(\"{}\");\n", rust_type(&e.class), e.id);
    }
    let cursor = match listen {
        Some((f, args)) => {
            new += &format!("{pad}{name}.{f}(move |{args}| {{\n{pad}    ");
            let c = new.len();
            new += &format!("\n{pad}}});\n\n");
            c
        }
        None => new.len() - 1,
    };
    let mut out = code.to_owned();
    out.insert_str(at, &new);
    Some((out, at + cursor))
}

/// The element has a new name: the code asks for that one.
pub fn rename(code: &str, old: &str, new: &str) -> String {
    code.replace(&format!(".get(\"{old}\")"), &format!(".get(\"{new}\")"))
}

/// Can this be the name of an element?
pub fn good_name(n: &str) -> bool {
    const WORDS: &str = " as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self static struct super switch_ trait true type unsafe use where while abstract become box do final gen macro override priv try typeof unsized virtual yield ";
    n.starts_with(|c: char| c.is_ascii_lowercase()) && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') && (n == "switch_" || !WORDS.contains(&format!(" {n} ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: &str = include_str!("../../satchel-sdk/templates/window/src/main.rs");

    #[test]
    fn writes_and_finds_the_code() {
        let e = Element { class: "GtkSwitch".into(), id: "night".into(), ..Default::default() };
        let (code, at) = handler(MAIN, "window.ui", &e).unwrap();
        assert!(code.contains("        let night: gtk::Switch = design.get(\"night\");\n        night.connect_active_notify(move |switch| {\n            \n        });\n\n        design.content()"), "{code}");
        assert!(code[..at].ends_with("|switch| {\n            "));
        // The second time it is only found.
        assert_eq!(handler(&code, "window.ui", &e), Some((code, at)));
        let hello = Element { class: "GtkButton".into(), id: "hello".into(), ..Default::default() };
        let (same, at) = handler(MAIN, "window.ui", &hello).unwrap();
        assert_eq!(same, MAIN);
        assert!(same[at..].starts_with("title.set_label"));
        assert!(handler(MAIN, "other.ui", &hello).is_none());
        assert!(rename(MAIN, "hello", "bye").contains("design.get(\"bye\")"));
        assert!(good_name("my_button2") && !good_name("fn") && !good_name("2x") && !good_name("a b"));
    }
}
