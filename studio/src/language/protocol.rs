//! Bounded JSON-RPC over the isolated builder's VirtIO stream.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Position {
    pub line: usize,
    pub character: usize,
}

impl Position {
    pub fn byte(self, text: &str) -> Option<usize> {
        let mut offset = 0;
        for (n, line) in text.split('\n').enumerate() {
            if n == self.line {
                let mut units = 0;
                for (i, c) in line.char_indices() {
                    if units == self.character {
                        return Some(offset + i);
                    }
                    units += c.len_utf16();
                }
                return (units == self.character).then_some(offset + line.len());
            }
            offset += line.len() + 1;
        }
        None
    }

    pub fn from_byte(text: &str, byte: usize) -> Self {
        let prefix = &text[..byte];
        Self {
            line: prefix.bytes().filter(|c| *c == b'\n').count(),
            character: prefix
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .encode_utf16()
                .count(),
        }
    }

    pub fn cursor(self, text: &str) -> Option<(usize, usize)> {
        let byte = self.byte(text)?;
        Some((
            self.line + 1,
            text[..byte].rsplit('\n').next()?.chars().count() + 1,
        ))
    }
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Range {
    pub start: Position,
    pub end: Position,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TextEdit {
    pub range: Range,
    pub new_text: String,
}

/// Apply all edits against one revision. The first edit determines the completion caret.
pub(crate) fn apply_edits(
    source: &str,
    edits: &[TextEdit],
) -> Result<(String, Option<Position>), String> {
    let mut ranges = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        let start = edit.range.start.byte(source).ok_or("Invalid edit start.")?;
        let end = edit
            .range
            .end
            .byte(source)
            .filter(|end| *end >= start)
            .ok_or("Invalid edit end.")?;
        ranges.push((start, end, index, &edit.new_text));
    }
    ranges.sort_by_key(|(start, end, index, _)| (*start, *end, *index));
    let mut text = String::new();
    let mut last = 0;
    let mut caret = None;
    for (start, end, index, insert) in ranges {
        text.push_str(
            source
                .get(last..start)
                .ok_or("Language server returned overlapping edits.")?,
        );
        text.push_str(insert);
        if index == 0 {
            caret = Some(text.len());
        }
        last = end;
    }
    text.push_str(&source[last..]);
    if text.len() > phoxal_project::MAX_SOURCE_BYTES {
        return Err("Edited source exceeds the 1 MiB editor limit.".into());
    }
    let position = caret.map(|i| Position::from_byte(&text, i));
    Ok((text, position))
}

pub(super) fn file_uri(path: &Path) -> Result<String, String> {
    url::Url::from_file_path(path)
        .map(String::from)
        .map_err(|_| format!("Invalid source path: {}", path.display()))
}

const MAX_MESSAGE: usize = 16 * 1024 * 1024;
type Message = Result<Value, String>;

fn read_message(input: &mut impl BufRead) -> Message {
    let mut header = Vec::new();
    let mut size = None;
    loop {
        let previous = header.len();
        let count = input
            .by_ref()
            .take((8192 - header.len()) as u64)
            .read_until(b'\n', &mut header)
            .map_err(|e| e.to_string())?;
        if count == 0 || header.len() >= 8192 {
            return Err(
                "The managed rust-analyzer connection ended or returned an invalid header.".into(),
            );
        }
        let line = std::str::from_utf8(&header[previous..])
            .map_err(|e| e.to_string())?
            .trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("Content-Length")
        {
            size = value.trim().parse::<usize>().ok();
        }
    }
    let size = size
        .filter(|s| *s <= MAX_MESSAGE)
        .ok_or("Invalid language server message length.")?;
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

pub(super) struct Connection {
    child: Child,
    writer: ChildStdin,
    messages: Mutex<mpsc::Receiver<Message>>,
    serial: u64,
    idle: bool,
    pub(super) inputs: crate::powered::build::ReviewedInputs,
    _directory: tempfile::TempDir,
}
impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Connection {
    pub fn open(
        owner: &Path,
        progress: &crate::software_check::CheckProgress,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
        let (mut command, package, inputs) =
            crate::powered::build::language_server(owner, directory.path(), progress, cancel)?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| e.to_string())?;
        let writer = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (sender, receiver) = mpsc::sync_channel(16);
        std::thread::spawn(move || {
            loop {
                let message = read_message(&mut reader);
                let stop = message.is_err();
                if sender.send(message).is_err() || stop {
                    break;
                }
            }
        });
        let mut connection = Self {
            child,
            writer,
            messages: Mutex::new(receiver),
            serial: 0,
            idle: false,
            inputs,
            _directory: directory,
        };
        let uri = file_uri(&package)?;
        connection.request("initialize",json!({"processId":null,"rootUri":uri,"workspaceFolders":[{"uri":uri,"name":"Phoxal"}],
            "capabilities":{"experimental":{"serverStatusNotification":true},"general":{"positionEncodings":["utf-16"]},"textDocument":{"completion":{"completionItem":{"snippetSupport":false}}}},
            "initializationOptions":{"linkedProjects":[package.join("Cargo.toml")],"checkOnSave":false,"cargo":{"offline":true},"cachePriming":{"enable":false},"completion":{"autoimport":{"enable":false}}}
        }),cancel)?;
        connection.notify("initialized", json!({}))?;
        let deadline = Instant::now() + Duration::from_secs(120);
        while !connection.idle {
            let message = connection.receive(deadline, cancel)?;
            connection.service(&message)?;
        }
        Ok(connection)
    }

    fn send(&mut self, mut message: Value) -> Result<(), String> {
        message["jsonrpc"] = json!("2.0");
        let body = serde_json::to_vec(&message).map_err(|e| e.to_string())?;
        write!(self.writer, "Content-Length: {}\r\n\r\n", body.len())
            .and_then(|_| self.writer.write_all(&body))
            .and_then(|()| self.writer.flush())
            .map_err(|e| e.to_string())
    }
    pub fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send(json!({"method":method,"params":params}))
    }

    fn receive(&mut self, deadline: Instant, cancel: &AtomicBool) -> Message {
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("Rust analysis cancelled.".into());
            }
            if Instant::now() >= deadline {
                return Err("Managed rust-analyzer timed out. Retry the Rust action.".into());
            }
            match self
                .messages
                .get_mut()
                .unwrap()
                .recv_timeout(Duration::from_millis(100))
            {
                Ok(message) => return message,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Managed rust-analyzer stopped.".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
    fn service(&mut self, message: &Value) -> Result<(), String> {
        if message["method"] == "experimental/serverStatus" {
            self.idle = message["params"]["quiescent"] == true;
            if self.idle && message["params"]["health"] == "error" {
                return Err(message["params"]["message"]
                    .as_str()
                    .unwrap_or("Rust workspace loading failed.")
                    .into());
            }
        }
        if message.get("method").is_some()
            && let Some(id) = message.get("id")
        {
            self.send(
                json!({"id":id,"error":{"code":-32601,"message":"Unsupported client request"}}),
            )?;
        }
        Ok(())
    }
    pub fn request(&mut self, method: &str, params: Value, cancel: &AtomicBool) -> Message {
        self.serial += 1;
        let id = self.serial;
        self.send(json!({"id":id,"method":method,"params":params}))?;
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            let message = self.receive(deadline, cancel)?;
            if message.get("method").is_none() && message["id"] == id {
                if let Some(error) = message.get("error") {
                    return Err(format!(
                        "Rust analysis: {}",
                        error["message"].as_str().unwrap_or("Request failed.")
                    ));
                }
                return Ok(message["result"].clone());
            }
            self.service(&message)?;
        }
    }
}
