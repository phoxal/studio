//! Colored user labels. Hue alone never conveys assignment or an action.
use super::*;
#[derive(Clone, Copy)]
pub struct Tag<'a> {
    pub name: &'a str,
    pub color: u8,
}
#[derive(Clone, Copy)]
pub enum Action {
    Add,
    Remove,
    Assigned,
}
pub fn color(index: u8) -> egui::Color32 {
    let [r, g, b] = theme::TAG_COLORS[index as usize % theme::TAG_COLORS.len()];
    if theme::is_dark() {
        egui::Color32::from_rgb(r, g, b)
    } else {
        egui::Color32::from_rgb(r / 2, g / 2, b / 2)
    }
}
fn fill(c: egui::Color32) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 28)
}
fn fitted(
    ui: &egui::Ui,
    name: &str,
    font: &egui::FontId,
    color: egui::Color32,
    width: f32,
) -> String {
    if ui
        .painter()
        .layout_no_wrap(name.into(), font.clone(), color)
        .size()
        .x
        <= width
    {
        return name.into();
    }
    let mut text = name.to_string();
    while !text.is_empty() {
        text.pop();
        let shown = format!("{text}…");
        if ui
            .painter()
            .layout_no_wrap(shown.clone(), font.clone(), color)
            .size()
            .x
            <= width
        {
            return shown;
        }
    }
    String::new()
}
/// Whole chips wrap as one control and keep useful accessible action names.
pub fn chip(ui: &mut egui::Ui, tag: Tag<'_>, action: Action) -> egui::Response {
    let c = color(tag.color);
    let font = crate::ui::typography::semibold(12.);
    let width = ui
        .painter()
        .layout_no_wrap(tag.name.into(), font.clone(), c)
        .size()
        .x
        + 48.;
    let width = width.min(ui.max_rect().width());
    let visible = fitted(ui, tag.name, &font, c, (width - 48.).max(0.));
    let (icon, label, enabled) = match action {
        Action::Add => (Icon::Plus, format!("Add tag {}", tag.name), true),
        Action::Remove => (Icon::Close, format!("Remove tag {}", tag.name), true),
        Action::Assigned => (
            Icon::Check,
            format!("Tag {} already assigned", tag.name),
            false,
        ),
    };
    let output = ui
        .allocate_ui_with_layout(
            egui::vec2(width, 30.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let glyph = ui.next_auto_id().with("tag-action");
                let atoms = egui::Atoms::new((
                    egui::RichText::new(visible).font(font).color(c),
                    egui::Atom::custom(glyph, egui::vec2(16., 16.)),
                ));
                let output = ui
                    .add_enabled_ui(enabled, |ui| {
                        egui::Button::new(atoms)
                            .wrap_mode(egui::TextWrapMode::Extend)
                            .fill(fill(c))
                            .stroke(egui::Stroke::new(1., c.gamma_multiply(0.55)))
                            .min_size(egui::vec2(width, 30.))
                            .gap(8.)
                            .atom_ui(ui)
                    })
                    .inner;
                if let Some(rect) = output.rect(glyph) {
                    icons::paint(ui.painter(), rect.center(), icon, c);
                }
                output.response
            },
        )
        .inner;
    output.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &label));
    theme::focus(ui, &output);
    output.on_hover_text(&label).on_disabled_hover_text(label)
}
/// Read-only inline tags cannot consume the containing row's activation.
/// Show three readable labels where practical, then use extra width for more.
pub fn summary(ui: &mut egui::Ui, tags: &[Tag<'_>], width: f32) {
    if tags.is_empty() || width < 24. {
        return;
    }
    let font = crate::ui::typography::semibold(11.);
    let painter = ui.painter().clone();
    let measure = |text: &str| {
        painter
            .layout_no_wrap(text.into(), font.clone(), theme::TEXT.color())
            .size()
            .x
    };
    let gap = measure(", ");
    let counter = measure(&format!("+{}", tags.len())) + 8.;
    let target = tags
        .len()
        .min(3)
        .min((width / 44.).floor().max(1.) as usize);
    let cap =
        ((width - if tags.len() > target { counter } else { 0. } - gap * (target - 1) as f32)
            / target as f32)
            .clamp(20., 120.);
    let widths: Vec<_> = tags.iter().map(|tag| measure(tag.name).min(cap)).collect();
    let mut used = 0.;
    let mut shown = 0;
    for (i, w) in widths.iter().enumerate() {
        let next = used + if i > 0 { gap } else { 0. } + w;
        let reserve = if i + 1 < tags.len() { counter } else { 0. };
        if next + reserve > width {
            break;
        }
        used = next;
        shown += 1;
    }
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 20.), egui::Sense::hover());
    let mut x = rect.left();
    for (i, tag) in tags.iter().take(shown).enumerate() {
        if i > 0 {
            ui.painter().text(
                egui::pos2(x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                ", ",
                font.clone(),
                theme::SECONDARY.color(),
            );
            x += gap;
        }
        let text = fitted(ui, tag.name, &font, color(tag.color), widths[i]);
        ui.painter().text(
            egui::pos2(x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            font.clone(),
            color(tag.color),
        );
        x += widths[i];
    }
    if shown < tags.len() {
        x += if shown > 0 { 8. } else { 0. };
        let count = format!("+{}", tags.len() - shown);
        let count_rect = egui::Rect::from_min_size(
            egui::pos2(x, rect.top()),
            egui::vec2(measure(&count).min(rect.right() - x), 20.),
        );
        ui.painter().text(
            count_rect.left_center(),
            egui::Align2::LEFT_CENTER,
            &count,
            font,
            theme::SECONDARY.color(),
        );
        let hidden = tags[shown..]
            .iter()
            .map(|t| t.name)
            .collect::<Vec<_>>()
            .join("\n");
        let more = ui.interact(
            count_rect,
            response.id.with("more-tags"),
            egui::Sense::hover(),
        );
        more.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Label,
                ui.is_enabled(),
                format!(
                    "{} more tags: {}",
                    tags.len() - shown,
                    hidden.replace('\n', ", ")
                ),
            )
        });
        more.on_hover_text(hidden);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Label,
            ui.is_enabled(),
            format!(
                "Tags: {}",
                tags.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
            ),
        )
    });
    response.on_hover_text(tags.iter().map(|t| t.name).collect::<Vec<_>>().join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colored_tag_chips_wrap_without_hiding_actions_or_taking_card_activation() {
        for width in [240., 340., 488.] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            for _ in 0..3 {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 500.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        let bounds = ui.available_rect_before_wrap();
                        ui.horizontal_wrapped(|ui| {
                            let long = "W".repeat(48);
                            for (name, mode) in [
                                (long.as_str(), Action::Remove),
                                ("Robotics", Action::Add),
                                ("Research lab", Action::Assigned),
                            ] {
                                let response = chip(ui, Tag { name, color: 3 }, mode);
                                assert!(
                                    bounds.contains_rect(response.rect),
                                    "{width}: {name} at {:?}",
                                    response.rect
                                );
                            }
                        });
                    },
                );
                output.drop_without_applying_deltas();
            }
        }
    }
}
