use super::*;
/// Egui's modal owns input and focus traversal. The caller owns preview, validation and cancellation.
pub fn show(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> crate::ui::modal::Response {
    crate::ui::modal::show(ctx, id, title, contents)
}
/// A native subtask retains its parent window and the caller's unsaved form.
pub fn child(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    parent: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> crate::ui::modal::Response {
    crate::ui::modal::show_child(ctx, id, title, parent, contents)
}
pub fn with_parent(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    parent: Option<&str>,
    contents: impl FnOnce(&mut egui::Ui),
) -> crate::ui::modal::Response {
    match parent {
        Some(parent) => child(ctx, id, title, parent, contents),
        None => show(ctx, id, title, contents),
    }
}
pub fn close(ctx: &egui::Context, id: &str) {
    if let Some(Some(invoker)) =
        ctx.data_mut(|d| d.remove_temp::<Option<egui::Id>>(egui::Id::new(("dialog-invoker", id))))
    {
        ctx.memory_mut(|m| m.request_focus(invoker));
    }
}

/// Native utility windows already own a title, background and frame.
pub fn is_native(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("native-tool-window")))
        .unwrap_or(false)
}
/// Nonmodal viewport facts remain anchored to the model, without a second task host.
pub fn popover<'a>(_ctx: &egui::Context, title: impl Into<egui::WidgetText>) -> egui::Window<'a> {
    egui::Window::new(title)
        .frame(surface::Surface::Floating.frame())
        .collapsible(false)
}

/// Existing typed task forms share the same native host as welcome and Settings.
/// The egui window is retained only for deterministic offscreen qualification.
pub struct TaskWindow<'a> {
    fallback: egui::Window<'a>,
    title: String,
    identity: egui::Id,
    route: &'static str,
    parent: Option<&'static str>,
    open: Option<&'a mut bool>,
    viewport: bool,
}
pub fn task_window<'a>(ctx: &egui::Context, title: impl Into<String>) -> TaskWindow<'a> {
    let title = title.into();
    let viewport = ctx.viewport_rect();
    let compact = viewport.height() < 720.;
    let available = egui::Rect::from_min_max(
        egui::pos2(
            viewport.left() + 8.,
            viewport.top() + if compact { 8. } else { 104. },
        ),
        viewport.right_bottom() - egui::vec2(8., if compact { 8. } else { 40. }),
    );
    let height = (available.height() - 96.).max(240.);
    TaskWindow {
        fallback: egui::Window::new(title.clone())
            .constrain_to(available)
            .default_pos(egui::pos2(viewport.right() - 412., available.top() + 12.))
            .default_width(392.)
            .min_width(360.)
            .max_width(440.)
            .default_height(height.min(560.))
            .max_height(height)
            .resizable(true),
        identity: egui::Id::new(&title),
        title,
        route: "authoring-task",
        parent: None,
        open: None,
        viewport: false,
    }
}
/// Spatial authoring stays in the owning viewport; package and application tasks use task_window.
pub fn object_editor<'a>(ctx: &egui::Context, title: impl Into<String>) -> TaskWindow<'a> {
    TaskWindow {
        viewport: true,
        ..task_window(ctx, title)
    }
}
impl<'a> TaskWindow<'a> {
    pub fn route(mut self, route: &'static str) -> Self {
        self.route = route;
        self
    }
    pub fn parent(mut self, parent: &'static str) -> Self {
        self.parent = Some(parent);
        self
    }
    pub fn id(mut self, id: egui::Id) -> Self {
        self.identity = id;
        self.fallback = self.fallback.id(id);
        self
    }
    pub fn open(mut self, open: &'a mut bool) -> Self {
        self.open = Some(open);
        self
    }
    pub fn default_width(mut self, width: f32) -> Self {
        self.fallback = self
            .fallback
            .default_width(width)
            .max_width(width.max(440.));
        self
    }
    pub fn resizable(mut self, enabled: bool) -> Self {
        self.fallback = self.fallback.resizable(enabled);
        self
    }
    pub fn show(
        mut self,
        ctx: &egui::Context,
        contents: impl FnOnce(&mut egui::Ui),
    ) -> Option<egui::InnerResponse<Option<()>>> {
        // Viewport properties belong to their canvas or detached utility, never
        // to a native package task that happens to share the same domain route.
        if self.viewport && is_native(ctx) && !crate::ui::panels::native(ctx, self.route) {
            return None;
        }
        if self.viewport && (!is_native(ctx) || crate::ui::panels::native(ctx, self.route)) {
            return crate::ui::panels::object_window(
                ctx,
                self.route,
                self.identity,
                &self.title,
                self.open,
                contents,
            );
        }
        if is_native(ctx)
            || ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("native-modal-enabled")))
                .unwrap_or(false)
        {
            if self.open.as_deref().is_some_and(|open| !open) {
                return None;
            }
            let response = with_parent(ctx, self.route, &self.title, self.parent, contents);
            if response.should_close()
                && let Some(open) = self.open
            {
                *open = false;
            }
            // A separate OS task does not occlude the document camera's viewport.
            None
        } else {
            if let Some(open) = self.open.take() {
                self.fallback = self.fallback.open(open);
            }
            self.fallback.show(ctx, contents)
        }
    }
}

/// Reserve the action area outside the scrolling dialog body at every window scale.
pub fn body<R>(ui: &mut egui::Ui, id: &str, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    body_with_footer(ui, id, 48., contents)
}
pub fn body_with_footer<R>(
    ui: &mut egui::Ui,
    id: &str,
    footer_height: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    body_reserving_footer(
        ui,
        id,
        footer_height.max(48.) + 24.,
        footer_height,
        contents,
    )
}

pub(crate) fn compact_body_with_footer<R>(
    ui: &mut egui::Ui,
    id: &str,
    footer_height: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    body_reserving_footer(ui, id, footer_height.max(48.), footer_height, contents)
}

fn body_reserving_footer<R>(
    ui: &mut egui::Ui,
    id: &str,
    viewport_reserve: f32,
    footer_height: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    if crate::ui::panels::has_fitted_body(ui) {
        return crate::ui::panels::fitted_body(ui, id, viewport_reserve, contents);
    }
    if let Some(height) = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(egui::Id::new("object-editor-body-height")))
    {
        return ui
            .scope(|ui| {
                ui.spacing_mut().scroll = crate::ui::theme::solid_scroll_style();
                egui::ScrollArea::vertical()
                    .min_scrolled_height(16.)
                    .id_salt(id)
                    .auto_shrink([
                        false,
                        !ui.ctx()
                            .data(|d| {
                                d.get_temp::<bool>(egui::Id::new("object-editor-pinned-footer"))
                            })
                            .unwrap_or(false),
                    ])
                    .max_height((height - ui.cursor().top() - viewport_reserve).max(24.))
                    .show(ui, contents)
                    .inner
            })
            .inner;
    }
    if is_native(ui.ctx()) {
        return crate::ui::modal::body_reserving(ui, id, footer_height.max(48.) + 40., contents);
    }
    // Offscreen qualification retains its bounded workspace layout.
    let reserve = 190.;
    let height = (ui.ctx().viewport_rect().height() - reserve)
        .max(80.)
        .min((ui.available_height() - footer_height).max(0.));
    ui.scope(|ui| {
        // Task fields must stay clear of the scrollbar, including nested vector rows.
        // Floating bars otherwise cover the last field when a long task starts scrolling.
        ui.spacing_mut().scroll = crate::ui::theme::solid_scroll_style();
        ui.spacing_mut().scroll.bar_inner_margin = theme::GAP;
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(height)
            .show(ui, contents)
            .inner
    })
    .inner
}
/// Native tasks separate their actions from fields; offscreen references retain their compact form.
pub fn footer(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    crate::ui::modal::footer(ui, contents);
}

pub(crate) fn uses_compact_footer(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("compact-object-editor")))
        .unwrap_or(false)
}

/// A task identifies its subject and owner in the same order in native and viewport panels.
pub fn header(ui: &mut egui::Ui, icon: Icon, title: &str, context: &str) {
    header_with_icon(ui, title, context, |painter, center, color| {
        crate::ui::icons::paint(painter, center, icon, color);
    });
}

pub(crate) fn header_with_icon(
    ui: &mut egui::Ui,
    title: &str,
    context: &str,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) {
    ui.horizontal(|ui| {
        identity_icon_with(ui, 36., paint);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            ui.add(egui::Label::new(egui::RichText::new(title).size(17.).strong()).truncate())
                .on_hover_text(title);
            if !context.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(context).small().weak()).truncate())
                    .on_hover_text(context);
            }
        });
    });
    ui.add_space(theme::GAP);
    ui.separator();
    ui.add_space(theme::GAP);
}

pub(crate) fn identity_icon(ui: &mut egui::Ui, icon: Icon, size: f32) {
    identity_icon_with(ui, size, |painter, center, color| {
        crate::ui::icons::paint(painter, center, icon, color);
    });
}

fn identity_icon_with(
    ui: &mut egui::Ui,
    size: f32,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) {
    let (slot, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    ui.painter()
        .rect_filled(slot, 8., theme::TREE_SELECTION.color());
    paint(ui.painter(), slot.center(), theme::ACCENT.color());
}

pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(theme::GAP);
    ui.strong(title);
}

#[derive(Clone, Copy)]
pub enum Tone {
    Info,
    Success,
    Warning,
    Error,
}

pub fn notice(ui: &mut egui::Ui, tone: Tone, title: &str, detail: &str) {
    let (icon, color) = match tone {
        Tone::Info => (Icon::Info, theme::SECONDARY.color()),
        Tone::Success => (Icon::Check, theme::SUCCESS.color()),
        Tone::Warning => (Icon::Warning, theme::WARNING.color()),
        Tone::Error => (Icon::Error, theme::ERROR.color()),
    };
    surface::Surface::Inset
        .frame()
        .inner_margin(8.)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (slot, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(17.), egui::Sense::hover());
                crate::ui::icons::paint(ui.painter(), slot.center(), icon, color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.colored_label(color, egui::RichText::new(title).strong());
                    if !detail.is_empty() {
                        ui.weak(detail);
                    }
                });
            });
        });
}

pub struct Removal<'a> {
    pub label: &'a str,
    pub enabled: bool,
    pub help: &'a str,
}
pub struct Secondary<'a> {
    pub label: &'a str,
    pub enabled: bool,
}
pub struct Footer<'a> {
    pub accept: &'a str,
    pub enabled: bool,
    pub dismiss: &'a str,
    pub remove: Option<Removal<'a>>,
}
#[derive(Default)]
pub struct FooterResponse {
    pub accept: bool,
    pub secondary: bool,
    pub dismiss: bool,
    pub remove: bool,
    pub(crate) trigger: Option<egui::Id>,
}
impl Footer<'_> {
    pub fn show(self, ui: &mut egui::Ui) -> FooterResponse {
        self.show_with_secondary(ui, None)
    }

    pub fn show_with_secondary(
        self,
        ui: &mut egui::Ui,
        secondary: Option<Secondary<'_>>,
    ) -> FooterResponse {
        self.show_actions(ui, secondary, None)
    }

    pub(crate) fn show_with_status(
        self,
        ui: &mut egui::Ui,
        status: Option<&str>,
    ) -> FooterResponse {
        self.show_actions(ui, None, status)
    }

    fn show_actions(
        self,
        ui: &mut egui::Ui,
        secondary: Option<Secondary<'_>>,
        status: Option<&str>,
    ) -> FooterResponse {
        let mut result = FooterResponse::default();
        footer(ui, |ui| {
            ui.vertical(|ui| {
                let right = if self.accept.is_empty() {
                    0.
                } else {
                    button::action_size(ui, self.accept).x
                } + button::action_size(ui, self.dismiss).x
                    + ui.spacing().item_spacing.x
                    + secondary.as_ref().map_or(0., |extra| {
                        button::action_size(ui, extra.label).x + ui.spacing().item_spacing.x
                    });
                let left = self
                    .remove
                    .as_ref()
                    .map_or(0., |r| button::icon_action_size(ui, r.label).x)
                    + status.map_or(0., |text| {
                        ui.painter()
                            .layout_no_wrap(
                                text.into(),
                                egui::TextStyle::Small.resolve(ui.style()),
                                theme::WARNING.color(),
                            )
                            .size()
                            .x
                    });
                let stacked = left + right + 24. > ui.available_width();
                let leading = |ui: &mut egui::Ui, result: &mut FooterResponse| {
                    if let Some(status) = status {
                        ui.label(
                            egui::RichText::new(status)
                                .small()
                                .color(theme::WARNING.color()),
                        );
                    }
                    if let Some(removal) = &self.remove {
                        result.remove = button::icon_action(
                            ui,
                            Icon::Delete,
                            removal.label,
                            Action::Dangerous,
                            removal.enabled,
                        )
                        .on_hover_text(removal.help)
                        .clicked();
                    }
                };
                if stacked {
                    ui.horizontal(|ui| leading(ui, &mut result));
                }
                ui.horizontal(|ui| {
                    if !stacked {
                        leading(ui, &mut result);
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center)
                            .with_main_wrap(secondary.is_some()),
                        |ui| {
                            if !self.accept.is_empty() {
                                let button = action(ui, self.accept, Action::Primary, self.enabled);
                                result.accept = button.clicked();
                                if result.accept {
                                    result.trigger = Some(button.id);
                                }
                            }
                            if let Some(extra) = &secondary {
                                let button =
                                    action(ui, extra.label, Action::Ordinary, extra.enabled);
                                result.secondary = button.clicked();
                                if result.secondary {
                                    result.trigger = Some(button.id);
                                }
                            }
                            result.dismiss =
                                action(ui, self.dismiss, Action::Ordinary, true).clicked();
                        },
                    );
                });
            });
        });
        result
    }
}
/// Existing domain draft. Consumers retain validation, commit and rollback ownership.
/// A disclosure owns one explicit content-fit request. Ordinary window resizing remains manual.
pub fn refit(ctx: &egui::Context) {
    if ctx
        .data(|d| d.get_temp::<f32>(egui::Id::new("object-editor-body-height")))
        .is_some()
    {
        ctx.request_repaint();
        return;
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("native-modal-refit"), true));
    // Resolve changed disclosure contents within this frame before presenting it.
    ctx.request_discard("native task content changed");
}
pub fn disclosure<R>(
    ui: &mut egui::Ui,
    label: &str,
    id: egui::Id,
    default_open: bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::collapsing_header::CollapsingResponse<R> {
    disclosure_impl(ui, label.into(), id, default_open, None, contents)
}

pub(crate) fn disclosure_with_detail<R>(
    ui: &mut egui::Ui,
    title: &str,
    detail: &str,
    id: egui::Id,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::collapsing_header::CollapsingResponse<R> {
    let mut text = egui::text::LayoutJob::default();
    let font = egui::FontSelection::Style(egui::TextStyle::Button);
    egui::RichText::new(title).append_to(&mut text, ui.style(), font.clone(), egui::Align::Center);
    egui::RichText::new(format!("\n{detail}"))
        .small()
        .weak()
        .append_to(&mut text, ui.style(), font, egui::Align::Center);
    let width = ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x;
    let label = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        width.max(1.),
        egui::TextStyle::Button,
    );
    disclosure_impl(ui, label.into(), id, false, None, contents)
}

/// Keep the disclosure with the form when the form moves to another window.
pub(crate) fn tracked_disclosure<R>(
    ui: &mut egui::Ui,
    label: &str,
    id: egui::Id,
    open: &mut bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::collapsing_header::CollapsingResponse<R> {
    disclosure_impl(ui, label.into(), id, false, Some(open), contents)
}

fn disclosure_impl<R>(
    ui: &mut egui::Ui,
    label: egui::WidgetText,
    id: egui::Id,
    default_open: bool,
    open: Option<&mut bool>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::collapsing_header::CollapsingResponse<R> {
    let reveal = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<bool>(id.with("reveal")))
        .unwrap_or(false);
    let response = ui
        .push_id(id, |ui| {
            ui.style_mut().animation_time = 0.;
            let remembered = ui.make_persistent_id("tracked-header");
            let expanded = open.as_deref().copied();
            if let Some(expanded) = expanded
                && let Some(header) = ui.data(|data| data.get_temp::<egui::Id>(remembered))
                && let Some(mut state) =
                    egui::collapsing_header::CollapsingState::load(ui.ctx(), header)
            {
                state.set_open(expanded);
                state.store(ui.ctx());
            }
            let response = egui::CollapsingHeader::new(label.clone())
                .id_salt("header")
                .default_open(expanded.unwrap_or(default_open))
                .open(reveal.then_some(true))
                .show(ui, contents);
            if let Some(open) = open
                && let Some(state) = egui::collapsing_header::CollapsingState::load(
                    ui.ctx(),
                    response.header_response.id,
                )
            {
                *open = state.is_open();
                ui.data_mut(|data| data.insert_temp(remembered, response.header_response.id));
            }
            response
        })
        .inner;
    response.header_response.context_menu(|ui| {
        if super::button::icon_action(ui, Icon::Duplicate, "Copy title", Action::Ordinary, true)
            .clicked()
        {
            ui.ctx().copy_text(label.text().into());
            ui.close();
        }
    });
    if reveal {
        response
            .header_response
            .scroll_to_me(Some(egui::Align::Min));
    }
    if response.header_response.clicked() || reveal {
        if crate::ui::panels::has_fitted_body(ui) {
            ui.ctx().request_repaint();
        } else {
            refit(ui.ctx());
        }
    }
    response
}

/// Recovery reveals the exact section containing unfinished input before normal disclosure resumes.
pub fn reveal_disclosure(ui: &mut egui::Ui, id: egui::Id) {
    ui.ctx()
        .data_mut(|d| d.insert_temp(id.with("reveal"), true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_footer_places_removal_left_and_confirmation_right_at_compact_widths() {
        for width in [280., 392., 620.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 300.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    Footer {
                        accept: "Apply",
                        enabled: true,
                        dismiss: "Cancel",
                        remove: Some(Removal {
                            label: "Remove",
                            enabled: true,
                            help: "Undo restores this object.",
                        }),
                    }
                    .show(ui);
                },
            );
            let nodes = &out.platform_output.accesskit_update.as_ref().unwrap().nodes;
            let bounds = |label| {
                nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label))
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap()
            };
            let remove = bounds("Remove");
            let cancel = bounds("Cancel");
            let apply = bounds("Apply");
            assert!(remove.x0 < cancel.x0 && cancel.x1 <= apply.x0);
            assert!(apply.x1 <= f64::from(width) && remove.x0 >= 0.);
            out.drop_without_applying_deltas();
        }
    }
    #[test]
    fn viewport_editors_render_in_the_owner_with_reachable_actions_at_compact_sizes() {
        for size in [
            egui::vec2(1440., 900.),
            egui::vec2(800., 600.),
            egui::vec2(640., 480.),
        ] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let canvas =
                egui::Rect::from_min_max(egui::pos2(220., 96.), egui::pos2(size.x, size.y - 32.));
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("object-editor-canvas"), canvas));
            let mut actions = Vec::new();
            for _ in 0..3 {
                actions.clear();
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ui| {
                        crate::ui::modal::begin(ui.ctx());
                        let mut rendered = false;
                        object_editor(ui.ctx(), "Housing · Solid")
                            .route("solid-editor")
                            .show(ui.ctx(), |ui| {
                                rendered = true;
                                body(ui, "long-properties", |ui| {
                                    for index in 0..20 {
                                        ui.label(format!("Property {index}"));
                                    }
                                });
                                footer(ui, |ui| {
                                    actions.push(action(ui, "Apply", Action::Primary, true).rect);
                                    actions.push(action(ui, "Cancel", Action::Ordinary, true).rect);
                                });
                            });
                        assert!(rendered, "the native host must not capture a spatial task");
                    },
                )
                .drop_without_applying_deltas();
            }
            assert!(
                actions.iter().all(|r| canvas.contains_rect(*r)),
                "{size:?}: {actions:?} outside {canvas:?}"
            );
        }
    }

    #[test]
    fn disclosure_stays_open_when_status_or_feedback_adds_a_sibling() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let frame = |prefix: bool, events: Vec<egui::Event>| {
            let mut rect = egui::Rect::NOTHING;
            let mut open = false;
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    if prefix {
                        ui.label("Package sent to your editor");
                    }
                    let response = disclosure(
                        ui,
                        "Advanced",
                        egui::Id::new("stable-advanced"),
                        false,
                        |ui| ui.label("Callback period"),
                    );
                    rect = response.header_response.rect;
                    open = response.body_response.is_some();
                },
            )
            .drop_without_applying_deltas();
            (rect, open)
        };
        let (rect, _) = frame(false, vec![]);
        let at = rect.center();
        frame(
            false,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            false,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(frame(false, vec![]).1);
        assert!(
            frame(true, vec![]).1,
            "launch/check feedback must not collapse Advanced or lose its draft fields"
        );
        assert!(frame(false, vec![]).1);
    }

    #[test]
    fn scrolling_task_keeps_indented_numeric_fields_clear_of_its_bar() {
        for width in [320., 352., 400.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let id = egui::Id::new("scrolling-joint-frame");
            let mut values = [
                "0.12345678901234567".to_owned(),
                "0.02".into(),
                "-1.57".into(),
            ];
            let original = values.clone();
            let mut right = 0.;
            // Let the real ScrollArea discover its overflowing content and allocate its bar.
            for _ in 0..3 {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width + 16., 300.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        ui.set_width(width);
                        right = ui.max_rect().right();
                        body_with_footer(ui, "numeric-gutter", 64., |ui| {
                            ui.indent("reference-frames", |ui| {
                                super::super::vector::edit_with_spec(
                                    ui,
                                    id,
                                    "Translation",
                                    &mut values,
                                    &super::super::numeric::Spec::new("m", 0.01),
                                );
                            });
                            ui.add_space(800.);
                        });
                    },
                )
                .drop_without_applying_deltas();
            }
            for index in 0..3usize {
                let field = ctx
                    .read_response(if index == 0 { id } else { id.with(index) })
                    .unwrap();
                assert!(
                    field.rect.right() <= right - 12.,
                    "the numeric border must leave room for the bar and its gutter: {width}, {:?}, right {right}",
                    field.rect
                );
            }
            assert_eq!(values, original, "scrolling must not round exact drafts");
        }
    }
}
