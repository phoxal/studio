//! One managed rust-analyzer connection serves all language actions for an open package.
mod protocol;
use protocol::{Connection, file_uri};
pub(crate) use protocol::{Position, TextEdit, apply_edits};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Complete,
    Definition,
    References,
    Format,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Complete => "Complete code",
            Self::Definition => "Go to definition",
            Self::References => "Find references",
            Self::Format => "Format file",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Request {
    pub action: Action,
    pub path: PathBuf,
    pub position: Position,
    pub buffers: BTreeMap<PathBuf, String>,
}

pub(crate) struct Completion {
    pub label: String,
    pub detail: String,
    pub edits: Vec<TextEdit>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Location {
    pub uri: String,
    pub range: protocol::Range,
}
impl Location {
    pub fn path(&self) -> Option<PathBuf> {
        url::Url::parse(&self.uri).ok()?.to_file_path().ok()
    }
}

pub(crate) enum Answer {
    Completions(Vec<Completion>),
    Locations(Vec<Location>),
    Format(Vec<TextEdit>),
}

pub(crate) struct Client {
    connection: Connection,
    versions: BTreeMap<PathBuf, (u64, String)>,
}

impl Client {
    pub fn open(
        owner: &Path,
        progress: &crate::software_check::CheckProgress,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        Ok(Self {
            connection: Connection::open(owner, progress, cancel)?,
            versions: BTreeMap::new(),
        })
    }

    pub fn current(&self) -> bool {
        self.connection.inputs.verify_current().is_ok()
    }

    fn synchronize(&mut self, buffers: &BTreeMap<PathBuf, String>) -> Result<(), String> {
        for path in self
            .versions
            .keys()
            .filter(|p| !buffers.contains_key(*p))
            .cloned()
            .collect::<Vec<_>>()
        {
            self.connection.notify(
                "textDocument/didClose",
                json!({"textDocument":{"uri":file_uri(&path)?}}),
            )?;
            self.versions.remove(&path);
        }
        for (path, text) in buffers {
            let uri = file_uri(path)?;
            let version = match self.versions.get(path) {
                Some((_, previous)) if previous == text => continue,
                Some((previous, _)) => {
                    let version = previous + 1;
                    self.connection.notify("textDocument/didChange",json!({"textDocument":{"uri":uri,"version":version}, "contentChanges":[{"text":text}]}))?;
                    version
                }
                None => {
                    self.connection.notify("textDocument/didOpen",json!({"textDocument":{"uri":uri,"version":1,"languageId":"rust","text":text}}))?;
                    1
                }
            };
            self.versions.insert(path.clone(), (version, text.clone()));
        }
        Ok(())
    }

    pub fn request(&mut self, request: &Request, cancel: &AtomicBool) -> Result<Answer, String> {
        self.synchronize(&request.buffers)?;
        let document = json!({"uri":file_uri(&request.path)?});
        let mut params = json!({"textDocument":document, "position":request.position});
        let method = match request.action {
            Action::Complete => "textDocument/completion",
            Action::Definition => "textDocument/definition",
            Action::References => {
                params["context"] = json!({"includeDeclaration":true});
                "textDocument/references"
            }
            Action::Format => {
                params =
                    json!({"textDocument":document,"options":{"tabSize":4,"insertSpaces":true}});
                "textDocument/formatting"
            }
        };
        let response = self.connection.request(method, params, cancel)?;
        match request.action {
            Action::Complete => Ok(Answer::Completions(completions(response, request)?)),
            Action::Format => Ok(Answer::Format(decode_list(response)?)),
            _ => Ok(Answer::Locations(decode_list(response)?)),
        }
    }

    pub fn source(&mut self, location: &Location, cancel: &AtomicBool) -> Result<String, String> {
        let response = self.connection.request(
            "rust-analyzer/viewFileText",
            json!({"uri":location.uri}),
            cancel,
        )?;
        response
            .as_str()
            .filter(|text| text.len() <= phoxal_project::MAX_SOURCE_BYTES)
            .map(str::to_owned)
            .ok_or_else(|| {
                "The dependency source is unavailable or exceeds the editor limit.".into()
            })
    }
}

fn decode_list<T: serde::de::DeserializeOwned>(value: Value) -> Result<Vec<T>, String> {
    let list = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(_) => value,
        other => Value::Array(vec![other]),
    };
    serde_json::from_value(list).map_err(|e| format!("Invalid language server result: {e}"))
}

fn completions(value: Value, request: &Request) -> Result<Vec<Completion>, String> {
    let Some(items) = value.as_array().or_else(|| value["items"].as_array()) else {
        return Ok(Vec::new());
    };
    let text = &request.buffers[&request.path];
    let end = request
        .position
        .byte(text)
        .ok_or("Completion position changed.")?;
    let prefix = text[..end]
        .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    let start = Position::from_byte(text, end - prefix.len());
    let prefix = prefix.to_lowercase();
    let mut ranked = Vec::new();
    for item in items {
        let Some(label) = item["label"].as_str() else {
            continue;
        };
        if item["insertTextFormat"] == 2 {
            continue;
        }
        let filter = item["filterText"].as_str().unwrap_or(label).to_lowercase();
        let mut chars = filter.chars();
        if !prefix
            .chars()
            .all(|c| chars.by_ref().any(|candidate| candidate == c))
        {
            continue;
        }
        let edit = if item["textEdit"].is_object() {
            serde_json::from_value(item["textEdit"].clone())
                .map_err(|e| format!("Invalid completion edit: {e}"))?
        } else {
            TextEdit {
                range: protocol::Range {
                    start,
                    end: request.position,
                },
                new_text: item["insertText"].as_str().unwrap_or(label).into(),
            }
        };
        let mut edits = vec![edit];
        edits.extend(decode_list::<TextEdit>(
            item["additionalTextEdits"].clone(),
        )?);
        ranked.push((
            !filter.starts_with(&prefix),
            item["sortText"].as_str().unwrap_or(label),
            Completion {
                label: label.into(),
                detail: item["detail"].as_str().unwrap_or("").into(),
                edits,
            },
        ));
    }
    ranked.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    Ok(ranked
        .into_iter()
        .take(100)
        .map(|(_, _, item)| item)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_edits_use_utf16_and_apply_atomically() {
        let source = "µ🦊\nxyz";
        let p = Position {
            line: 0,
            character: 3,
        };
        assert_eq!(p.byte(source), Some("µ🦊".len()));
        assert!(
            Position {
                line: 0,
                character: 2
            }
            .byte(source)
            .is_none()
        );
        let edits = serde_json::from_value::<Vec<TextEdit>>(json!([
            {"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"newText":"ok"},
            {"range":{"start":{"line":0,"character":1},"end":{"line":0,"character":3}},"newText":""}
        ])).unwrap();
        let (result, caret) = apply_edits(source, &edits).unwrap();
        assert_eq!(result, "µ\nok");
        assert_eq!(caret.unwrap().byte(&result), Some(result.len()));
        assert!(apply_edits(source, &[edits[0].clone(), edits[0].clone()]).is_err());
    }

    #[test]
    #[ignore = "requires the managed Linux builder and a Rust Behavior"]
    fn real_behavior_lsp_completion_definition_references_and_format() {
        let owner = std::env::var_os("PHOXAL_TEST_BEHAVIOR")
            .map(PathBuf::from)
            .expect("PHOXAL_TEST_BEHAVIOR")
            .canonicalize()
            .unwrap();
        let path = owner.with_file_name("src/lib.rs");
        let text = std::fs::read_to_string(&path).unwrap()
            + "\nfn ide_value()->u32{42}\nfn ide_consumer()->u32{ide_value()}\n";
        let mut client =
            Client::open(&owner, &Default::default(), &AtomicBool::new(false)).unwrap();
        let stop = AtomicBool::new(false);
        let mut request = Request {
            action: Action::Definition,
            path: path.clone(),
            position: Position::from_byte(&text, text.rfind("ide_value").unwrap() + 3),
            buffers: BTreeMap::from([(path, text.clone())]),
        };
        let Answer::Locations(definitions) = client.request(&request, &stop).unwrap() else {
            panic!()
        };
        assert_eq!(definitions.len(), 1);
        assert_eq!(
            definitions[0].range.start,
            Position::from_byte(&text, text.find("ide_value").unwrap())
        );
        assert!(
            client.current(),
            "A language query must preserve the reusable workspace snapshot."
        );
        request.action = Action::References;
        let Answer::Locations(references) = client.request(&request, &stop).unwrap() else {
            panic!()
        };
        assert!(references.len() >= 2);
        request.action = Action::Complete;
        let Answer::Completions(items) = client.request(&request, &stop).unwrap() else {
            panic!()
        };
        assert!(items.iter().any(|i| i.label.contains("ide_value")));
        request.action = Action::Format;
        let Answer::Format(edits) = client.request(&request, &stop).unwrap() else {
            panic!()
        };
        assert!(
            apply_edits(&text, &edits)
                .unwrap()
                .0
                .contains("fn ide_value() -> u32 {")
        );
    }
}
