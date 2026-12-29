//! One time cursor for every view of the free simulation.
use super::*;
use widgets::button::toolbar_icon;

const SECOND: u64 = 1_000_000_000;
pub(super) fn panel(root: &mut egui::Ui, editor: &mut Editor) {
    let replay = &editor.run.replay;
    let Some((start, end)) = replay.bounds() else {
        return;
    };
    let now = replay.time().unwrap_or(end);
    let playing = replay.playing();
    let active = replay.active();
    let mut seek = None;
    let mut events: Vec<_> = replay
        .marks
        .iter()
        .filter(|(t, _)| *t >= start && *t <= end)
        .cloned()
        .collect();
    if let Some(trace) = editor
        .run
        .state
        .observation
        .as_ref()
        .and_then(|o| o.trace.as_ref())
    {
        let entries = trace
            .recent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries();
        events.extend(
            entries
                .iter()
                .rev()
                .filter(|e| {
                    e.time_ns >= start
                        && e.time_ns <= end
                        && (e.log
                            || !matches!(
                                e.diagnostic,
                                Some(crate::run_observation::Diagnostic::PortTransfer(_))
                            ))
                })
                .take(128)
                .map(|e| (e.time_ns, e.message.clone())),
        );
    }
    events.sort_by_key(|e| e.0);
    let seconds = |t: u64| format!("{:.2} s", t as f64 / 1e9);
    widgets::transport::panel(root, "recording", |ui| {
        let wide = ui.available_width() > 550.;
        if toolbar_icon(
            ui,
            Icon::Back,
            "Back one second",
            "Review the previous second",
            None,
            now > start,
        )
        .clicked()
        {
            seek = Some((now.saturating_sub(SECOND), false));
        }
        let label = if playing {
            "Pause replay"
        } else {
            "Replay to latest"
        };
        if toolbar_icon(
            ui,
            if playing { Icon::Pause } else { Icon::Play },
            label,
            "Catch up at twice the running speed or play the paused recording at normal speed",
            None,
            active,
        )
        .clicked()
        {
            seek = Some((now, !playing));
        }
        if toolbar_icon(
            ui,
            Icon::Forward,
            "Forward one second",
            "Advance one second",
            None,
            active,
        )
        .clicked()
        {
            seek = Some((now.saturating_add(SECOND), false));
        }
        if wide {
            ui.weak(seconds(start));
        }
        let width =
            (ui.available_rect_before_wrap().width() - if wide { 288. } else { 148. }).max(48.);
        let (r, response) =
            ui.allocate_exact_size(egui::vec2(width, 24.), egui::Sense::click_and_drag());
        let r = r.shrink2(egui::vec2(6., 0.));
        let x = |t: u64| {
            r.left()
                + r.width() * (t.saturating_sub(start) as f64 / (end - start) as f64).min(1.) as f32
        };
        let y = r.center().y;
        let paint = ui.painter();
        let accent = if active {
            theme::WARNING.color()
        } else {
            theme::ACCENT.color()
        };
        paint.hline(
            r.x_range(),
            y,
            egui::Stroke::new(4., theme::DIVIDER.color()),
        );
        paint.hline(r.left()..=x(now), y, egui::Stroke::new(3., accent));
        for (t, _) in &events {
            paint.vline(
                x(*t),
                y - 6. ..=y + 6.,
                egui::Stroke::new(1.5, theme::SECONDARY.color()),
            );
        }
        paint.circle_filled(egui::pos2(x(now), y), 5., accent);
        if let Some(p) = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
        {
            let t = start
                + (((p.x - r.left()) / r.width()).clamp(0., 1.) as f64 * (end - start) as f64)
                    as u64;
            if response.dragged() || response.clicked() {
                seek = Some((t, false));
            }
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(seconds(t));
        }
        ui.monospace(seconds(now));
        if wide {
            let button = widgets::button::dropdown_action(
                ui,
                Icon::List,
                "Events",
                widgets::Action::Toolbar,
                true,
            );
            widgets::submenu::popup_above(&button, |ui| {
                ui.set_width(314.);
                if events.is_empty() {
                    ui.weak("No actions or messages in this recording.");
                }
                egui::ScrollArea::vertical()
                    .max_height(280.)
                    .show(ui, |ui| {
                        for (t, s) in events.iter().rev() {
                            if ui
                                .selectable_label(false, format!("{}   {s}", seconds(*t)))
                                .clicked()
                            {
                                seek = Some((replay.at_event(*t), false));
                                ui.close();
                            }
                        }
                    });
            });
        }
        let running = editor.run.state.mode == Mode::Running;
        let label = if active && wide {
            if running {
                "Back to live"
            } else {
                "Go to latest"
            }
        } else if running {
            "Live"
        } else {
            "Latest"
        };
        if ui.add_enabled(active, egui::Button::new(label)).clicked() {
            seek = Some((end, false));
        }
    });
    if let Some((target, play)) = seek
        && let Err(e) = editor.run.review(target, play)
    {
        editor.fail(e);
    }
    if playing {
        root.ctx().request_repaint();
    }
}
