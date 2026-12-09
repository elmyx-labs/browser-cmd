//! What an invocation says: its text as it comes, or under `--json` one object
//! at the end, for a program that wraps the CLI.

use std::fmt::Display;
use std::path::PathBuf;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::Result;
use crate::session::Page;

/// The object's fields while they gather; none when the text is printed.
pub(crate) struct Report(Option<Map<String, Value>>);

/// Whether the object was asked for: `BROWSER_CMD_JSON`, or `--json` among the
/// output flags that lead or trail the arguments, which is taken out of them.
pub(crate) fn asked(argv: &mut Vec<String>) -> Result<bool> {
    let flag = |word: &String| matches!(word.as_str(), "--brief" | "--raw" | "--json");
    let leading = argv.iter().take_while(|word| flag(word)).count();
    let trailing = argv.len() - argv.iter().rev().take_while(|word| flag(word)).count();
    let (words, mut at) = (argv.len(), 0);
    argv.retain(|word| {
        at += 1;
        word != "--json" || (at > leading && at <= trailing)
    });
    Ok(argv.len() < words || crate::env::flag("JSON")?.unwrap_or(false))
}

impl Report {
    pub(crate) fn new(json: bool) -> Self {
        Self(json.then(Map::new))
    }

    /// Whether the daemon is to answer with the page as data.
    pub(crate) fn detailed(&self) -> bool {
        self.0.is_some()
    }

    /// A report of its own for one line of a batch.
    pub(crate) fn step(&self) -> Self {
        Self::new(self.detailed())
    }

    /// Text the command prints: now, or as the object's `output`.
    pub(crate) fn say(&mut self, text: &str) {
        let Some(fields) = &mut self.0 else { return println!("{text}") };
        match fields.get_mut("output") {
            Some(Value::String(output)) => *output += &format!("\n{text}"),
            _ => drop(fields.insert("output".into(), json!(text.trim_start_matches('\n')))),
        }
    }

    pub(crate) fn set(&mut self, field: &str, value: impl Serialize) {
        if let Some(fields) = &mut self.0 {
            fields.insert(field.into(), json!(value));
        }
    }

    /// Why it failed, where that is known closer than the error that ends it.
    pub(crate) fn fail(&mut self, code: &str, message: impl Display) {
        self.set("error", json!({ "code": code, "message": message.to_string() }));
    }

    /// Files the invocation wrote, each by its whole path.
    pub(crate) fn files(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let Some(fields) = &mut self.0 else { return };
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            let files = fields.entry("files").or_insert_with(|| json!([]));
            files.as_array_mut().expect("files is a list").push(json!(path));
        }
    }

    /// The page as the daemon gave it: each part a field of its own.
    pub(crate) fn page(&mut self, page: Option<Page>) {
        let Some(mut page) = page else { return };
        self.files(std::mem::take(&mut page.files));
        if let (Some(fields), Value::Object(page)) = (&mut self.0, json!(page)) {
            fields.extend(page);
        }
    }

    /// A batch line's object, and its failure as the batch's own.
    pub(crate) fn result(&mut self, step: Option<Value>) {
        if let (Some(fields), Some(step)) = (&mut self.0, step) {
            if let Some(error) = step.get("error") {
                fields.insert("error".into(), error.clone());
            }
            let results = fields.entry("results").or_insert_with(|| json!([]));
            results.as_array_mut().expect("results is a list").push(step);
        }
    }

    /// The object, once the invocation has ended as `done`: named for the
    /// command, and failed with the error's own code unless one was given.
    pub(crate) fn finish(mut self, command: &str, done: &Result<()>) -> Option<Value> {
        if let Err(error) = done
            && self.0.as_ref().is_some_and(|fields| !fields.contains_key("error"))
        {
            self.fail(error.code(), error);
        }
        let mut fields = self.0?;
        fields.insert("ok".into(), json!(done.is_ok()));
        fields.entry("command").or_insert_with(|| json!(command));
        Some(Value::Object(fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::session::Element;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_flag_is_taken_from_either_end_of_the_arguments_and_left_where_it_is_text() {
        for (typed, left) in [
            ("--json click Go", "click Go"),
            ("click Go --json", "click Go"),
            ("--brief --json click Go --raw", "--brief click Go --raw"),
            ("click Go --json --brief", "click Go --brief"),
            ("--json", ""),
            ("--json --version", "--version"),
        ] {
            let mut argv = words(typed);
            assert!(asked(&mut argv).unwrap(), "{typed}");
            assert_eq!(argv, words(left), "{typed}");
        }
        let mut typed = words("type --json into the box");
        assert!(!asked(&mut typed).unwrap(), "a word between the arguments is the text it was typed as");
        assert_eq!(typed, words("type --json into the box"));
    }

    #[test]
    fn text_is_gathered_as_output_and_a_report_of_text_is_no_object() {
        let mut report = Report::new(true);
        report.say("\nfirst");
        report.say("second");
        report.set("version", "1.2.3");
        assert_eq!(
            report.finish("version", &Ok(())).unwrap(),
            json!({ "ok": true, "command": "version", "version": "1.2.3", "output": "first\nsecond" })
        );
        let mut text = Report::new(false);
        text.set("version", "1.2.3");
        text.fail("tool", "no");
        assert_eq!(text.finish("version", &Ok(())), None);
    }

    #[test]
    fn a_page_is_fields_of_the_object_with_its_files_beside_the_callers_own() {
        let mut report = Report::new(true);
        report.page(None);
        report.page(Some(Page {
            tab: Some("t1".into()),
            url: Some("http://a.test/".into()),
            title: Some("Shop".into()),
            elements: Some(vec![Element {
                reference: "@e1a.1".into(),
                role: "button".into(),
                name: "Buy".into(),
            }]),
            files: vec!["/work/browser-0001.png".into()],
        }));
        report.files(Some("/work/.browser-cmd/traces/1.txt".into()));
        assert_eq!(
            report.finish("click", &Ok(())).unwrap(),
            json!({
                "ok": true,
                "command": "click",
                "tab": "t1",
                "url": "http://a.test/",
                "title": "Shop",
                "elements": [{ "ref": "@e1a.1", "role": "button", "name": "Buy" }],
                "files": ["/work/browser-0001.png", "/work/.browser-cmd/traces/1.txt"],
            })
        );
        let mut pageless = Report::new(true);
        pageless.page(Some(Page::default()));
        assert_eq!(
            pageless.finish("console", &Ok(())).unwrap(),
            json!({ "ok": true, "command": "console" }),
            "a part that is not known is not a field"
        );
    }

    #[test]
    fn a_failure_has_the_code_it_was_given_or_else_its_errors_own() {
        let failed = Err(Error::Unacknowledged("click".into()));
        let object = Report::new(true).finish("click", &failed).unwrap();
        assert_eq!((&object["ok"], &object["error"]["code"]), (&json!(false), &json!("unacknowledged")));
        assert!(object["error"]["message"].as_str().unwrap().starts_with("outcome unknown: click"));
        let mut told = Report::new(true);
        told.fail("element-not-found", "Error: tool error: nothing is named \"Go\"");
        assert_eq!(
            told.finish("click", &failed).unwrap()["error"],
            json!({ "code": "element-not-found", "message": "Error: tool error: nothing is named \"Go\"" })
        );
    }

    #[test]
    fn a_batch_holds_each_lines_object_and_fails_as_the_line_that_failed() {
        let mut batch = Report::new(true);
        let mut first = batch.step();
        first.say("navigate: Navigated.");
        batch.result(first.finish("navigate", &Ok(())));
        let mut second = batch.step();
        second.fail("element-not-found", "Error: no");
        batch.result(second.finish("click", &Err(Error::Tool("click failed".into()))));
        let object = batch.finish("batch", &Err(Error::Tool("click failed".into()))).unwrap();
        assert_eq!(
            object["results"][0],
            json!({ "ok": true, "command": "navigate", "output": "navigate: Navigated." })
        );
        assert_eq!(object["results"][1]["ok"], false);
        assert_eq!(object["error"], object["results"][1]["error"]);
        assert_eq!(object["error"]["code"], "element-not-found");
    }
}
