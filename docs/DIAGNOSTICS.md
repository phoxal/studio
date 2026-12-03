# Application diagnostics

Studio installs its tracing subscriber after parsing desktop arguments and before opening source.
Application, source, import, and build diagnostics go to stderr, the session file, and Console history.
`RUST_LOG` selects verbosity; an invalid filter reports a warning and uses the default.

Validation errors appear beneath the affected field and disable its submission action.
Backend form errors remain in that form; Driver action failures remain beside the corresponding command.
Failures without an active form use a modal with access to the Console.
There is no separate Problems panel.
The Console restores severity/category filters, search, repeated-message collapse, Clear and expandable structured details.
All filters begin enabled.
Workers request repaints through the shared log notification.

History retains at most 500 events and 1 MiB of message/field data, with visible omission counts.
Session files live in `~/Library/Logs/Phoxal Studio/` on macOS and have bounded retention.
Logging failure preserves terminal and Console diagnostics and reports the failed sink.
Open **Driver logs** in runtime inspection to see records scoped to the selected captured object.
Driver records retain their message, fields, severity, and callback context.
See [SDK logging](https://github.com/phoxal/phoxal/blob/main/docs/LOGGING.md) for transport bounds and trap limitations.

Driver source monitoring tracks changes in local package inputs.
Automatic checks can validate those changes without launching a Run.
Refreshing authored source preserves captured software until Restart succeeds.
