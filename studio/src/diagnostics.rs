//! Application-owned tracing sinks. The terminal, file and Console share one filter.
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::{self, Write as _},
    io::IsTerminal,
    sync::{Arc, Mutex},
};
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};
use tracing_subscriber::{EnvFilter, Layer, layer::Context, prelude::*, registry::LookupSpan};

const CAPACITY: usize = 500;
const BYTE_BUDGET: usize = 1024 * 1024;
const VALUE_LIMIT: usize = 16 * 1024;
type Fields = BTreeMap<String, serde_json::Value>;
#[derive(Clone, Debug)]
pub(crate) struct Message {
    pub id: u64,
    pub triggered_at: String,
    pub level: Level,
    pub target: String,
    pub message: String,
    pub fields: Fields,
}
impl Message {
    fn bytes(&self) -> usize {
        self.triggered_at.len()
            + self.message.len()
            + self.target.len()
            + self
                .fields
                .iter()
                .map(|(key, value)| key.len() + value.to_string().len())
                .sum::<usize>()
    }
}
#[derive(Default)]
struct State {
    messages: VecDeque<Message>,
    bytes: usize,
    next: u64,
    omitted: u64,
    capacity: usize,
    repaint: Option<bevy_egui::egui::Context>,
}
#[derive(Clone, Default)]
pub(crate) struct Log(Arc<Mutex<State>>);
impl Log {
    pub fn set_capacity(&self, capacity: usize) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.capacity = capacity.clamp(100, 10000);
        while state.messages.len() > state.capacity {
            if let Some(old) = state.messages.pop_front() {
                state.bytes -= old.bytes();
                state.omitted += 1;
            }
        }
    }
    pub fn watch(&self, ctx: &bevy_egui::egui::Context) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).repaint = Some(ctx.clone());
    }
    pub fn messages(&self) -> Vec<Message> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .messages
            .iter()
            .cloned()
            .collect()
    }
    pub fn omitted(&self) -> u64 {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).omitted
    }
    pub fn clear(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.messages.clear();
        state.bytes = 0;
        state.omitted = 0;
    }
    pub fn count(&self, level: Level) -> usize {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .messages
            .iter()
            .filter(|m| m.level == level)
            .count()
    }
    pub fn layer(&self) -> Capture {
        Capture(self.clone())
    }
}

pub(crate) fn application_log() -> Log {
    use std::sync::OnceLock;
    static LOG: OnceLock<Log> = OnceLock::new();
    LOG.get_or_init(Log::default).clone()
}

#[derive(Default)]
struct Values(Fields);
impl Values {
    fn insert(&mut self, field: &Field, value: serde_json::Value) {
        if self.0.len() < 64 || self.0.contains_key(field.name()) {
            self.0.insert(field.name().into(), value);
        }
    }
}
impl Visit for Values {
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field, value.into());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field, value.into());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field, value.into());
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.insert(field, serde_json::json!(value));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.insert(field, bounded(format_args!("{value}")).into());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.insert(field, bounded(format_args!("{value:?}")).into());
    }
}
fn bounded(args: fmt::Arguments<'_>) -> String {
    struct Text(String, bool);
    impl fmt::Write for Text {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            let mut end = text.len().min(VALUE_LIMIT.saturating_sub(self.0.len()));
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            self.0.push_str(&text[..end]);
            self.1 |= end < text.len();
            Ok(())
        }
    }
    let mut text = Text(String::new(), false);
    let _ = text.write_fmt(args);
    if text.1 {
        text.0.push_str(" [truncated]");
    }
    text.0
}
fn timestamp() -> String {
    use tracing_subscriber::fmt::{
        format::Writer,
        time::{FormatTime, SystemTime},
    };
    let mut text = String::new();
    SystemTime
        .format_time(&mut Writer::new(&mut text))
        .expect("format a UTC timestamp into a String");
    text
}
pub(crate) struct Capture(Log);
impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for Capture {
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id) {
            let mut values = Values::default();
            attrs.record(&mut values);
            span.extensions_mut().insert(values);
        }
    }
    fn on_record(&self, id: &Id, record: &Record<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(values) = span.extensions_mut().get_mut::<Values>()
        {
            record.record(values);
        }
    }
    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut values = Values::default();
        if let Some(scope) = ctx.event_scope(event) {
            let mut names = Vec::new();
            for span in scope.from_root() {
                names.push(span.name());
                if let Some(parent) = span.extensions().get::<Values>() {
                    values.0.extend(parent.0.clone());
                }
            }
            if !names.is_empty() {
                values.0.insert("span".into(), names.join(" / ").into());
            }
        }
        event.record(&mut values);
        let message = values
            .0
            .remove("message")
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string())
            })
            .unwrap_or_else(|| event.metadata().name().into());
        let mut remaining = 48 * 1024usize;
        let mut omitted_fields = 0u64;
        values.0.retain(|key, value| {
            let cost = key.len() + value.to_string().len();
            if cost > remaining {
                omitted_fields += 1;
                false
            } else {
                remaining -= cost;
                true
            }
        });
        if omitted_fields > 0 {
            values
                .0
                .insert("omitted_fields".into(), omitted_fields.into());
        }
        let mut state = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        let entry = Message {
            id: state.next,
            triggered_at: timestamp(),
            level: *event.metadata().level(),
            target: event.metadata().target().into(),
            message,
            fields: values.0,
        };
        state.next = state.next.saturating_add(1);
        state.bytes += entry.bytes();
        state.messages.push_back(entry);
        while state.messages.len()
            > if state.capacity == 0 {
                CAPACITY
            } else {
                state.capacity
            }
            || state.bytes > BYTE_BUDGET
        {
            if let Some(old) = state.messages.pop_front() {
                state.bytes -= old.bytes();
                state.omitted = state.omitted.saturating_add(1);
            } else {
                break;
            }
        }
        let repaint = state.repaint.clone();
        drop(state);
        if let Some(ctx) = repaint {
            ctx.request_repaint();
        }
    }
}
// The private management links use an unnamed Unix client socket and no gossip.
const DEFAULT_FILTER: &str = concat!(
    "warn,phoxal=info,phoxal_studio=info,phoxal_driver=trace,",
    "zenoh::net::routing::hat::peer=error,zenoh_link_unixsock_stream::unicast=error"
);
/// Bevy 0.20 removes the native window mapping before dropping its wrapper
/// (`bevy_winit::system::despawn_windows`). The resulting final Destroyed event
/// has no live window to route to. It is expected teardown, including AppExit.
/// Keep every other unknown-window event and all actual backend failures.
struct WindowLifecycle;
impl<S: Subscriber> Layer<S> for WindowLifecycle {
    fn event_enabled(&self, event: &Event<'_>, _: Context<'_, S>) -> bool {
        if event.metadata().target() != "bevy_winit::state"
            || *event.metadata().level() != Level::WARN
        {
            return true;
        }
        let mut values = Values::default();
        event.record(&mut values);
        let expected_destroy = values
            .0
            .get("message")
            .and_then(|v| v.as_str())
            .is_some_and(|message| {
                message
                    .strip_prefix("Skipped event Destroyed for unknown winit Window Id WindowId(")
                    .and_then(|id| id.strip_suffix(')'))
                    .is_some_and(|id| {
                        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
                    })
            });
        !expected_destroy
    }
}
pub(crate) fn welcome() {
    // Phoxal2's compact terminal wordmark, with build metadata owned by Cargo.
    tracing::info!(target: "phoxal_studio::startup",
        package = env!("CARGO_PKG_NAME"), version = env!("CARGO_PKG_VERSION"),
        license = env!("CARGO_PKG_LICENSE"),
        message = %format!("PHOXAL  Studio v{} · {}\n{}", env!("CARGO_PKG_VERSION"), env!("CARGO_PKG_LICENSE"), env!("CARGO_PKG_DESCRIPTION")));
}
pub(crate) fn install() {
    let requested = std::env::var("RUST_LOG").unwrap_or_else(|_| DEFAULT_FILTER.into());
    let (filter, invalid) = match EnvFilter::try_new(&requested) {
        Ok(filter) => (filter, None),
        Err(error) => (EnvFilter::new(DEFAULT_FILTER), Some(error.to_string())),
    };
    let directory = std::env::var_os("PHOXAL_STATE_DIR")
        .map(|path| std::path::PathBuf::from(path).join("logs"))
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| std::path::PathBuf::from(home).join("Library/Logs/Phoxal Studio"))
        });
    let (capacity, days) = (500, 7);
    application_log().set_capacity(capacity);
    if let Some(directory) = &directory {
        prune_sessions(directory, days);
    }
    let file = directory.as_ref().map(|directory| {
        std::fs::create_dir_all(directory).and_then(|()| {
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(directory.join(format!("session-{time}-{}.log", std::process::id())))
        })
    });
    let file_error = file
        .as_ref()
        .and_then(|file| file.as_ref().err())
        .map(ToString::to_string);
    let file_layer = file.and_then(Result::ok).map(|file| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(Mutex::new(file))
    });
    tracing_subscriber::registry()
        .with(filter)
        .with(WindowLifecycle)
        .with(application_log().layer())
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(std::io::stderr().is_terminal()),
        )
        .with(file_layer)
        .init();
    if let Some(error) = invalid {
        tracing::warn!(%error, "RUST_LOG is invalid; using the default diagnostic filter. Set RUST_LOG to a valid tracing filter and restart Studio.");
    }
    if let Some(error) = file_error {
        tracing::warn!(%error,"Cannot create the session log file. Diagnostics remain available in Console and the terminal; check free space and log-directory permissions.");
    }
}

fn prune_sessions(directory: &std::path::Path, days: u64) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("session-") || !name.ends_with(".log") {
            continue;
        }
        if let Ok(metadata) = entry.metadata()
            && metadata.is_file()
            && metadata
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > days * 86400)
            && let Err(error) = std::fs::remove_file(entry.path())
        {
            tracing::warn!(%error,"Cannot remove an expired Phoxal session log.");
        }
    }
}
